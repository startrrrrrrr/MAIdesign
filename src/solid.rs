//! Native static part in model units or in world blocks. Immersive Furniture
//! 0.5.0 rotates about (From + To) / 2 on the declared positive axis.
//! Use a tight envelope for optical acceleration and invert the rotation
//! for the actual segment test. Never turn the envelope into a solid.
use crate::{
    Res,
    geometry::{Box3, Piece, Vec3},
    media,
    nbt::NbtVal as V,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct Solid {
    pub hull: Box3,
    straight: Box3,
    axis: usize,
    angle: f64,
    sin: f64,
    cos: f64,
}
fn vector(f: &BTreeMap<String, V>, key: &str) -> Res<Vec3> {
    let a = f
        .get(key)
        .and_then(V::as_list)
        .filter(|v| v.len() == 3)
        .ok_or("invalid model corners")?;
    let mut p = [0.; 3];
    for (v, out) in a.iter().zip(&mut p) {
        *out = v
            .as_f64()
            .or_else(|| v.as_i32().map(f64::from))
            .filter(|x| x.is_finite() && x.abs() <= 1e6)
            .ok_or("invalid coordinate")?;
    }
    Ok(p)
}
impl Solid {
    pub fn plain(b: Box3) -> Self {
        Self::new(b, 1, 0.)
    }
    fn new(b: Box3, axis: usize, angle: f64) -> Self {
        let mut hull = b;
        let (sin, cos) = match angle.rem_euclid(360.) {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            _ => angle.to_radians().sin_cos(),
        };
        if sin != 0. {
            let center = b.point();
            for i in 0..3 {
                if i != axis {
                    let j = 3 - axis - i;
                    let radius =
                        ((b.hi[i] - b.lo[i]) * cos.abs() + (b.hi[j] - b.lo[j]) * sin.abs()) / 2.;
                    hull.lo[i] = center[i] - radius;
                    hull.hi[i] = center[i] + radius;
                }
            }
        }
        Self {
            hull,
            straight: b,
            axis,
            angle,
            sin,
            cos,
        }
    }
    // A sprite or a zero-thickness face is a sheet, never a reason to
    // invalidate the enclosing item. Use a thin slab for optical tests only.
    pub fn optical(e: &BTreeMap<String, V>) -> Option<Self> {
        let mut s = Self::native(e).ok()?;
        if s.straight.lo == s.straight.hi {
            return None;
        }
        let mut b = s.straight;
        for i in 0..3 {
            if b.hi[i] == b.lo[i] {
                b.hi[i] += 1. / 128.;
                b.lo[i] -= 1. / 128.;
            }
        }
        s = Self::new(b, s.axis, s.angle);
        Some(s)
    }
    fn native(e: &BTreeMap<String, V>) -> Res<Self> {
        let a = vector(e, "From")?;
        let c = vector(e, "To")?;
        let b = Box3 {
            lo: std::array::from_fn(|i| a[i].min(c[i])),
            hi: std::array::from_fn(|i| a[i].max(c[i])),
        };
        let axis = match e.get("Axis") {
            None => 1,
            Some(v) => match v.as_str() {
                Some("x" | "X") => 0,
                Some("y" | "Y") => 1,
                Some("z" | "Z") => 2,
                _ => return Err("unsupported element axis".into()),
            },
        };
        let angle = match e.get("Rotation") {
            None => 0.,
            Some(v) => v
                .as_f64()
                .or_else(|| v.as_i32().map(f64::from))
                .filter(|x| x.is_finite() && x.abs() <= 36000.)
                .ok_or("invalid part rotation")?,
        };
        if angle != 0. {
            for k in ["Origin", "Pivot", "RotationOrigin"] {
                if e.contains_key(k) && vector(e, k)? != b.point() {
                    return Err("unverified noncentral pivot".into());
                }
            }
        }
        Ok(Self::new(b, axis, angle))
    }
    pub fn point(self) -> Vec3 {
        self.straight.point()
    }
    pub fn rotated(self) -> bool {
        self.sin != 0. && self.cos != 0.
    }
    pub fn angle(self) -> f64 {
        self.angle
    }
    pub fn axis(self) -> usize {
        self.axis
    }
    pub fn in_blocks(self) -> Self {
        Self::new(
            Box3 {
                lo: self.straight.lo.map(|x| x / 16.),
                hi: self.straight.hi.map(|x| x / 16.),
            },
            self.axis,
            self.angle,
        )
    }
    pub fn transform(self, o: Piece) -> Self {
        let mut dir = [0; 3];
        dir[self.axis] = 1;
        let dir = media::rot(dir, o.n);
        let axis = dir.iter().position(|&v| v != 0).unwrap();
        Self::new(
            self.straight.transform(o),
            axis,
            self.angle * f64::from(dir[axis]),
        )
    }
    fn local(self, mut p: Vec3) -> Vec3 {
        let c = self.point();
        let i = (self.axis + 1) % 3;
        let j = (self.axis + 2) % 3;
        let (u, v) = (p[i] - c[i], p[j] - c[j]);
        p[i] = c[i] + u * self.cos + v * self.sin;
        p[j] = c[j] - u * self.sin + v * self.cos;
        p
    }
    pub fn blocks(self, from: Vec3, to: Vec3, cell: Option<Box3>) -> bool {
        let mut b = self.hull;
        if let Some(c) = cell {
            for i in 0..3 {
                b.lo[i] = b.lo[i].max(c.lo[i]);
                b.hi[i] = b.hi[i].min(c.hi[i]);
                if b.lo[i] >= b.hi[i] {
                    return false;
                }
            }
        }
        let Some(span) = b.clip(from, to, (0.00001, 0.99999)) else {
            return false;
        };
        !self.rotated()
            || self
                .straight
                .clip(self.local(from), self.local(to), span)
                .is_some()
    }
    pub fn digest(self, out: &mut Vec<u8>) {
        for x in self
            .straight
            .lo
            .into_iter()
            .chain(self.straight.hi)
            .chain([self.axis as f64, self.angle])
        {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagonal_body_not_opaque_envelope() {
        let b = Box3 {
            lo: [0., 0.45, 0.],
            hi: [1., 0.55, 1.],
        };
        let s = Solid::new(b, 2, 45.);
        assert!(s.hull.blocks([0.2, 0.8, -1.], [0.2, 0.8, 2.]));
        assert!(!s.blocks([0.2, 0.8, -1.], [0.2, 0.8, 2.], None));
        assert!(s.blocks([0.2, 0.2, -1.], [0.2, 0.2, 2.], None));
        let above = Box3 {
            lo: [0., 0.8, 0.],
            hi: [1., 1., 1.],
        };
        assert!(!s.blocks([0.2, 0., 0.5], [0.2, 1., 0.5], Some(above)));
        for n in 0..4 {
            let obj = Piece::new("probe", [0, 0, 0], n);
            let tr = |p| Box3 { lo: p, hi: p }.transform(obj).point();
            let w = s.transform(obj);
            assert!(w.blocks(tr([0.2, 0.2, -1.]), tr([0.2, 0.2, 2.]), None));
            assert!(!w.blocks(tr([0.2, 0.8, -1.]), tr([0.2, 0.8, 2.]), None));
        }
    }
    #[test]
    fn quarter_turn_is_exact_and_preserves_center() {
        let s = Solid::new(
            Box3 {
                lo: [-1., 1., 6.],
                hi: [17., 4., 10.],
            },
            1,
            90.,
        );
        assert_eq!(s.hull.lo, [6., 1., -1.]);
        assert_eq!(s.hull.hi, [10., 4., 17.]);
    }
}
