//! Bed-local geometry shared by candidate placement, the drawing brief and replay.
use crate::{P, Res, geometry::Piece, layout::Zone, library, media, scenes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Single,
    Double,
}

impl Size {
    pub fn automatic(z: &Zone) -> Self {
        // A user-pinned bed takes precedence over the automatic area estimate.
        if let Some(size) = library::targets(z).find_map(|t| Self::of(t.key)) {
            return size;
        }
        if z.cells.len() < 49 || (z.b[3] - z.b[0] + 1).min(z.b[5] - z.b[2] + 1) < 6 {
            Self::Single
        } else {
            Self::Double
        }
    }
    pub fn of(key: &str) -> Option<Self> {
        match library::base(key) {
            "single_bed" => Some(Self::Single),
            "bed" | "quilt_bed" => Some(Self::Double),
            _ => None,
        }
    }
    pub fn max_stands(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Double => 2,
        }
    }
    pub fn brief(self) -> Value {
        json!({"bed_size":self,"nightstands":[1,self.max_stands()],"one_per_side":true,
            "head_rows_from_end":[0,1],"matching_required":false,
            "prefer_different_lamps":true,"lamp_emission":0})
    }
}

// Pillow support is measured for these two bundled mattresses only.
pub fn pillow_support(key: &str) -> bool {
    matches!(key, "quilt_bed" | "single_bed")
}

// Local +Z points toward the headboard. Slots follow the selected model,
// even when the width is even or its origin is not the layout centre.
pub fn slots(bed: Piece) -> [[P; 2]; 2] {
    let [width, _, depth] = bed.size();
    [-1, width].map(|x| [bed.at(x, 0, depth - 2), bed.at(x, 0, depth - 1)])
}

pub fn lamp(key: &str) -> Option<&'static str> {
    match library::base(key) {
        "nightstand" => Some("linen_shade"),
        "nightstand_opal" => Some("opal_globe"),
        _ => None,
    }
}

pub fn audit(items: &[(&str, P, usize)], required: Option<Size>) -> Res<Value> {
    let Some(expected) = required else {
        return Ok(Value::Null);
    };
    let mut beds = items
        .iter()
        .copied()
        .filter(|(key, ..)| scenes::family(key) == "bed");
    let (key, p, n) = beds.next().ok_or("missing bed")?;
    if beds.next().is_some() || Size::of(key) != Some(expected) {
        return Err(format!("expected one {expected:?} bed"));
    }
    let bed = Piece::new(key, p, n);
    let sides = slots(bed);
    let mut occupied = BTreeSet::new();
    let mut stands = vec![];
    for &(k, pos, turn) in items {
        let family = scenes::family(k);
        if family != "nightstand" {
            // Do not let an extra end table or dresser impersonate another
            // nightstand in the free headboard strip.
            if matches!(
                family,
                "endtable" | "sideboard" | "console" | "wardrobe" | "books" | "tower" | "display"
            ) && sides
                .iter()
                .flatten()
                .any(|cell| media::get(k).is_ok_and(|a| a.volume(pos, turn).contains(cell)))
            {
                return Err(format!("unassigned bedside storage {k} at {pos:?}"));
            }
            continue;
        }
        let side = sides
            .iter()
            .position(|pair| pair.contains(&pos))
            .ok_or_else(|| format!("nightstand at {pos:?} is away from headboard"))?;
        if turn != n || !occupied.insert(side) {
            return Err(format!(
                "duplicate side or misoriented nightstand at {pos:?}"
            ));
        }
        stands.push(
            json!({"key":k,"position":pos,"side":(["left","right"][side]),
            "inset":usize::from(sides[side][0]==pos),"lamp":lamp(k)}),
        );
    }
    if !(1..=expected.max_stands()).contains(&stands.len()) {
        return Err(format!(
            "{expected:?} bed at {p:?} has {} nightstands",
            stands.len()
        ));
    }
    Ok(
        json!({"bed":key,"master":p,"bed_size":expected,"facing":media::DIR[n],
        "nightstands":stands,"count":stands.len()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Cells, rugs, scoring::Config};

    #[test]
    fn single_has_exactly_one_cabinet_and_two_clear_runners() {
        for n in 0..4 {
            let bed = Piece::new("single_bed", [8, 1, 8], n);
            let mattress = (bed.key, bed.p, n);
            let a = ("nightstand_opal", bed.at(-1, 0, 2), n);
            let b = ("nightstand", bed.at(2, 0, 3), n);
            for item in [a, b] {
                let info = audit(&[mattress, item], Some(Size::Single)).unwrap();
                assert_eq!(info["count"], 1);
            }
            assert!(audit(&[mattress], Some(Size::Single)).is_err());
            assert!(audit(&[mattress, a, b], Some(Size::Single)).is_err());
            assert!(audit(&[mattress, a, ("endtable", b.1, n)], Some(Size::Single)).is_err());
            let runners = rugs::attached(bed.key, bed.p, n).unwrap().cells();
            assert_eq!(
                runners,
                Cells::from([
                    bed.at(-1, 0, 0),
                    bed.at(-1, 0, 1),
                    bed.at(2, 0, 0),
                    bed.at(2, 0, 1)
                ])
            );
            assert!(runners.is_disjoint(&bed.cells()));
            assert!(slots(bed).iter().flatten().all(|p| !runners.contains(p)));
        }
    }
    #[test]
    fn mixed_lamps_and_offset_positions_are_valid_in_every_orientation() {
        for n in 0..4 {
            let bed = Piece::new("quilt_bed", [10, 1, 11], n);
            let mattress = (bed.key, bed.p, n);
            let left = ("nightstand", bed.at(-1, 0, 2), n);
            assert!(audit(&[mattress, left], Some(Size::Double)).is_ok());
            for right in ["nightstand_opal", "nightstand_books", "nightstand"] {
                let info = audit(
                    &[mattress, left, (right, bed.at(3, 0, 3), n)],
                    Some(Size::Double),
                )
                .unwrap();
                assert_eq!(info["count"], 2);
                assert_eq!(info["nightstands"][1]["lamp"], json!(lamp(right)));
                assert_ne!(
                    info["nightstands"][0]["inset"],
                    info["nightstands"][1]["inset"]
                );
                assert_eq!(media::get(right).unwrap().light, 0);
            }
        }
    }
    #[test]
    fn cabinet_count_does_not_excuse_bad_positions() {
        let bed = Piece::new("bed", [5, 2, 3], 1);
        let mattress = (bed.key, bed.p, bed.n);
        let stand = ("nightstand", bed.at(-1, 0, 2), 1);
        for bad in [
            ("nightstand", bed.at(-1, 0, 3), 1),
            ("nightstand", bed.at(3, 0, 0), 1),
            ("nightstand", bed.at(3, 0, 2), 2),
            ("nightstand", bed.at(3, 1, 2), 1),
        ] {
            assert!(audit(&[mattress, stand, bad], Some(Size::Double)).is_err());
        }
        assert!(audit(&[mattress, stand], Some(Size::Single)).is_err());
        let cabinet = Piece::new(stand.0, stand.1, stand.2);
        assert!(
            cabinet
                .access(&Cells::from([cabinet.at(-1, 0, 0)]), 2)
                .is_none()
        );
        let front = cabinet.at(0, 0, -1);
        assert_eq!(cabinet.access(&Cells::from([front]), 2), Some(front));
    }
    #[test]
    fn capacity_uses_sleep_zone_and_explicit_choice() {
        let zone = |w: i32, d: i32| Zone {
            id: "guest.1".into(),
            kind: "sleep".into(),
            b: [1, 1, 1, w, 5, d],
            cells: (1..=w)
                .flat_map(|x| (1..=d).map(move |z| [x, 1, z]))
                .collect(),
        };
        assert_eq!(Size::automatic(&zone(6, 8)), Size::Single);
        assert_eq!(Size::automatic(&zone(7, 7)), Size::Double);
        assert_eq!(Size::automatic(&zone(5, 11)), Size::Single);
        let config: Config =
            serde_json::from_value(json!({"bed_sizes":{"*":"double","guest.1":"single"}})).unwrap();
        let mut large = zone(9, 9);
        assert_eq!(config.resolve("住宅", &large).bed_size, Some(Size::Single));
        large.id = "main.1".into();
        assert_eq!(config.resolve("住宅", &large).bed_size, Some(Size::Double));
        large.kind = "study".into();
        assert_eq!(config.resolve("住宅", &large).bed_size, None);
        assert!(config.check_beds(&[]).is_err());
    }
}
