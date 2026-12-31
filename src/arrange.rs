//! Candidate sites are derived from the current zone after each placement.
//! There are no coordinate lists of kitchens or bathrooms.
use super::*;

impl Set<'_> {
    pub(super) fn reject(&self, code: &'static str) -> bool {
        *self.rejections.borrow_mut().entry(code).or_default() += 1;
        false
    }
    pub(super) fn accent_count(&self) -> usize {
        self.objects
            .iter()
            .filter(|o| crate::decor::accent(o.key))
            .count()
    }
    pub(super) fn check_top(&self, key: &str, p: P) -> Result<(), &'static str> {
        let base_pos = plus(p, [0, -1, 0]);
        let Some(top) = self.objects.iter().find(|o| {
            media::tabletop(o.key) && Piece::new(o.key, o.p, o.n).cells().contains(&base_pos)
        }) else {
            return Err("carrier_mismatch");
        };
        if !crate::decor::carrier(&self.z.kind, key, top.key) {
            return Err("carrier_mismatch");
        }
        let surface = Piece::new(top.key, top.p, top.n).cells();
        let mut used = 0.;
        let mut heights = vec![];
        for other in &self.objects {
            if Piece::new(other.key, other.p, other.n).layer() == "tabletop"
                && surface.contains(&plus(other.p, [0, -1, 0]))
            {
                used += crate::aesthetic::table_fraction(other.key);
                if let Ok(a) = media::get(other.key) {
                    heights.push(a.height_px)
                }
                if scenes::meal(&self.z.kind).is_none() && distance(p, other.p) <= 1 {
                    return Err("carrier_spacing");
                }
            }
        }
        crate::decor::table_check(surface.len(), used, key, &heights)
    }
    pub(super) fn restrained_addition(&self, wall: bool) -> bool {
        // Only discretionary details can stop. Work surfaces, sight lines,
        // mandatory greenery and audit minima take precedence.
        let area = self.z.cells.len();
        if self.raised().len() < scenes::minimum(&self.z.kind, area)
            || !self
                .objects
                .iter()
                .any(|o| o.role == "wall_detail" && crate::decor::accent(o.key))
            || (scenes::meal(&self.z.kind).is_some()
                && scenes::meal_audit(&self.z.kind, &self.native()).is_err())
        {
            return false;
        }
        let mut centers = vec![];
        for o in self.objects.iter().filter(|o| crate::decor::accent(o.key)) {
            crate::decor::cluster(&mut centers, o.p);
        }
        if centers.len() < 2 {
            return false;
        }
        let margin = crate::decor::quota(&self.z.kind, area, self.scoring.restrained)
            .saturating_sub(self.accent_count());
        let gain = margin + usize::from(centers.len() < 3) + usize::from(!wall);
        if gain < if self.scoring.restrained { 3 } else { 2 } {
            self.reject("restraint_stop");
            return true;
        }
        false
    }

    pub(super) fn draw(&self, purpose: &str, p: P, n: usize) -> u64 {
        let mut state = scenes::rank(self.seed, purpose);
        for v in [p[0], p[2], n as i32] {
            state = (state ^ u64::from(v as u32)).wrapping_mul(1099511628211);
        }
        scenes::rank(state, "site")
    }

    // A broad phase only. exact() validates the actual rotated model, spaces,
    // lighting, sight lines, rugs, collisions, reachability and pinned objects.
    fn usable(&self, p: P) -> bool {
        self.walk.contains(&p)
            && !self.volume.contains(&p)
            && !self.access.contains(&p)
            && !self.protected.contains(&p)
            && !self.soft.contains(&p)
            && !self.intent.through.contains(&p)
            && !self.intent.windows.contains(&p)
            && self.shell.writable(p)
            && self.shell.clearance(p)
    }

    pub(super) fn wall_goal(&self, key: &str) -> P {
        self.walk
            .iter()
            .copied()
            .filter(|&p| self.usable(p) && crate::aesthetic::perimeter(self.z, p))
            .min_by_key(|&p| self.draw(key, p, 0))
            .unwrap_or(self.focal)
    }

    fn fixture(&mut self, family: &'static str, role: &'static str) -> bool {
        let models = if family == "endtable" {
            vec![family]
        } else {
            self.ranked("floor", Some(family))
        };
        let mut sites = vec![];
        let bath = self.z.kind == "wash";
        let private = matches!(family, "wc" | "shower");
        let nearest = |p: P, f: &str| {
            self.objects
                .iter()
                .filter(|o| scenes::family(o.key) == f)
                .map(|o| distance(p, o.p))
                .min()
        };
        let centre = layout::center(self.z.b);
        let first_basin = bath && family == "sink";
        for &p in &self.walk {
            if !self.usable(p) {
                continue;
            }
            let radius = distance(p, self.focal);
            let central = (p[0] * 2 - centre[0]).abs() <= 3 && (p[2] * 2 - centre[1]).abs() <= 3;
            let door = self
                .intent
                .portals
                .iter()
                .map(|&q| distance(q, p))
                .min()
                .unwrap_or(16)
                .min(16);
            let outside = crate::aesthetic::perimeter(self.z, p);
            let mut cost = if first_basin {
                radius + door / 2 + i64::from(!central) * 7
            } else {
                10 * i64::from(!outside) + 8 * i64::from(radius < 4)
            };
            if private {
                cost += 16 - door;
                if let Some(d) = nearest(p, "sink") {
                    cost += 2 * (6 - d).max(0)
                }
                if let Some(d) = nearest(p, "shower") {
                    cost += 2 * (5 - d).max(0)
                }
            }
            if !bath {
                // Keep cooking, washing and cold storage near one another
                // while reserving the work faces. A low sink can borrow light.
                for other in ["sink", "oven", "fridge"] {
                    if let Some(d) = nearest(p, other) {
                        cost += (d - 17).max(0) + 3 * (4 - d).max(0);
                    }
                }
                cost += (radius - 12).max(0);
                if family == "sink" {
                    cost += self
                        .intent
                        .windows
                        .iter()
                        .map(|&v| distance(v, p))
                        .min()
                        .unwrap_or(0)
                        .min(8);
                }
            } else if family == "endtable" {
                cost += nearest(p, "sink").unwrap_or(0).min(16) / 2;
            }
            for n in 0..4 {
                let front = shift(p, 0, 0, -1, n);
                if !self.walk.contains(&front) {
                    continue;
                }
                let back = shift(p, 0, 0, 1, n);
                let face = if first_basin {
                    i64::from(n != self.turn) * 4
                } else {
                    i64::from(distance(front, self.focal) > radius) * 7
                };
                let wall = if style::wall(&self.shell.grid, back) {
                    0
                } else {
                    5
                };
                let roll = self.draw(family, p, n);
                let priority = cost + wall + face + (roll % 14) as i64;
                sites.push((priority, roll, p, n));
            }
        }
        sites.sort_unstable();
        // Try the preferred model at multiple sites before switching to a
        // compact alternative. Exact pins are tried first regardless of cost.
        if let Some(t) = crate::library::targets(self.z).find(|t| scenes::family(t.key) == family) {
            let [w, _, d] = Piece::new(t.key, t.p, t.n).size();
            let centre = shift(t.p, (w - 1) / 2, 0, (d - 1) / 2, t.n);
            return self.exact(t.key, role, centre, t.n);
        }
        for chunk in sites.chunks(12) {
            for &key in &models {
                for &(_, _, p, n) in chunk {
                    if self.exact(key, role, p, n) {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(super) fn wet_core(&mut self) -> bool {
        let bath = self.z.kind == "wash";
        if !bath && !self.item("island", "island", 0, 0, 0) {
            return false;
        }
        let mut rest = if bath {
            [("shower", "bathing"), ("wc", "toilet")]
        } else {
            [("oven", "range"), ("sink", "sink")]
        };
        if self.draw("order", self.focal, self.turn) & 1 != 0 {
            rest.reverse()
        }
        // Bounded retries vary only the constraints search order. Failed
        // attempts cannot leak footprint, mats or access into the next one.
        for attempt in 0..3 {
            let mut t = self.clone();
            t.seed = self.seed.wrapping_add(attempt);
            if attempt == 1 {
                rest.reverse()
            }
            if bath && !t.fixture("sink", "basin") {
                continue;
            }
            // The refrigerator is a full-height cabinet. Search for a solid
            // wall with every front cell free before filling the work run.
            if !bath && !t.wall_storage("fridge", "refrigerator", t.wall_goal("cold")) {
                continue;
            }
            if !rest.iter().all(|&(key, role)| t.fixture(key, role)) {
                continue;
            }
            let complete = if bath {
                t.fixture("endtable", "linen")
            } else {
                t.wall_storage("sideboard", "pantry", t.wall_goal("dry"))
            };
            if complete {
                *self = t;
                return true;
            }
        }
        false
    }

    pub(super) fn available_tops(&self, key: &str) -> Vec<(P, usize)> {
        let mut choices = vec![];
        for top in self
            .objects
            .iter()
            .filter(|o| media::tabletop(o.key) && scenes::supports(key, o.key))
        {
            let surface = media::get(top.key).unwrap().volume(top.p, top.n);
            let used: f64 = self
                .objects
                .iter()
                .filter(|o| surface.contains(&plus(o.p, [0, -1, 0])))
                .map(|o| crate::aesthetic::table_fraction(o.key))
                .sum();
            if used + crate::aesthetic::table_fraction(key) > surface.len() as f64 * 0.60 {
                continue;
            }
            for pos in surface {
                let p = plus(pos, [0, 1, 0]);
                if self.volume.contains(&p) || self.intent.windows.contains(&p) {
                    continue;
                }
                choices.push((p, top.n));
            }
        }
        choices.sort_by_cached_key(|&(p, n)| (distance(p, self.focal) / 6, self.draw(key, p, n)));
        choices
    }

    // Only contiguous clear cells in the *rotated* model count. A long but
    // broken wall or an equivalent area split across corners cannot host it.
    pub(super) fn display_sites(&self, key: &str) -> Vec<(P, usize)> {
        let mut sites = vec![];
        let [w, _, d] = Piece::new(key, self.focal, 0).size();
        let area = self.z.cells.len();
        let added = (w * d) as usize;
        if 100 * (self.floor.len() + added) > 45 * area
            || self.walk.len().saturating_sub(added) * 100 < area * scenes::bounds(&self.z.kind)[0]
        {
            return vec![];
        }
        for &p in &self.walk {
            if !self.usable(p) || !crate::aesthetic::perimeter(self.z, p) {
                continue;
            }
            for n in 0..4 {
                let piece = Piece::centered(key, p, n);
                if !(0..w).all(|x| (0..d).all(|z| self.usable(piece.at(x, 0, z))))
                    || piece.cells().iter().any(|&v| {
                        !inside(self.z.b, v)
                            || self.volume.contains(&v)
                            || self.intent.windows.contains(&v)
                            || !self.shell.writable(v)
                            || !self.shell.clearance(v)
                    })
                    || !self.walk.contains(&piece.at(0, 0, -1))
                {
                    continue;
                }
                let backing = piece.backing(&self.shell.grid);
                if crate::library::base(key) == "hearth"
                    && !scenes::hearth_wall(&self.shell.grid, piece.p, n)
                {
                    continue;
                }
                let gap = self
                    .floor
                    .iter()
                    .map(|&v| distance(p, v))
                    .min()
                    .unwrap_or(0);
                sites.push((
                    backing,
                    n != self.facing(p),
                    std::cmp::Reverse(gap),
                    self.draw(key, p, n),
                    p,
                    n,
                ));
            }
        }
        sites.sort_unstable();
        sites.into_iter().map(|(_, _, _, _, p, n)| (p, n)).collect()
    }
}
