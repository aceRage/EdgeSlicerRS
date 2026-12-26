//! Nesting the rings of a result (`RecursiveCheckOwners` and what it asks).
//!
//! EdgeSlicerRS: as in Clipper2 3.0.0, which goes by where the sweep closed a ring when the
//! rings overlap by less than a unit; the crate was made from 2.0.1, which tests points only.

use super::ClipperBase;
use super::types::*;
use crate::core::{Point64, PointInPolygonResult};
use crate::polytree::PolyTree64;

/// Input whose heights overlap, and whether all of it is within 2^44.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SweepBand {
    top: i64,
    bottom: i64,
    is_small: bool,
}

impl ClipperBase {
    /// `CheckSplitOwner`, over the splits of `holder`.
    fn check_split_owner(&mut self, outrec: Idx, holder: Idx, skip_owner: Idx) -> bool {
        // The list can grow in the loop (#1029).
        let mut idx = 0;
        while let Some(&s) = self.or(holder).splits.as_ref().and_then(|v| v.get(idx)) {
            idx += 1;
            if self.or(s).pts == NONE && self.or(s).splits.is_some() {
                if self.or(s).recursive_split == outrec {
                    continue;
                }
                // Emptied OutRecs can reference each other.
                self.orm(s).recursive_split = outrec;
                if self.check_split_owner(outrec, s, skip_owner) {
                    return true; // #942
                }
            }
            let disposed = self.or(s).is_disposed;
            let split = self.get_real_out_rec(s);
            // A disposed split leads on to its source's owner, which is no piece of the source.
            if split == NONE
                || split == outrec
                || (disposed && split == skip_owner)
                || self.or(split).recursive_split == outrec
            {
                continue;
            }
            self.orm(split).recursive_split = outrec; // prevents infinite loops
            if self.or(split).splits.is_some() && self.check_split_owner(outrec, split, skip_owner)
            {
                return true;
            }
            if !self.check_bounds(split)
                || !self.or(split).bounds.contains_rect(&self.or(outrec).bounds)
                || !self.path2_contains_path1_op(self.or(outrec).pts, self.or(split).pts)
            {
                continue;
            }
            if !self.is_valid_owner(outrec, split) {
                // split is owned by outrec (#957)
                let owner = self.or(outrec).owner;
                let o = self.orm(split);
                o.owner = owner;
                o.is_sweep_ring = false;
            }
            self.orm(outrec).owner = split;
            return true;
        }
        false
    }

    /// `HasVertexClearlyOn`: a vertex near the boundary can change sides when rounded.
    fn has_vertex_clearly_on(&self, op1: Idx, op2: Idx, side: PointInPolygonResult) -> bool {
        let mut op = op1;
        loop {
            let p = self.op(op).pt;
            if [(0, 0), (-2, -2), (2, -2), (-2, 2), (2, 2)]
                .iter()
                .all(|&(x, y)| {
                    self.point_in_op_polygon(Point64::new(p.x + x, p.y + y), op2) == side
                })
            {
                return true;
            }
            op = self.op(op).next;
            if op == op1 {
                return false;
            }
        }
    }

    /// `IsInputSmall`: beyond 2^44 the sweep's rounding has nested rings where they do not lie.
    fn is_input_small(&mut self, outrec: Idx) -> bool {
        const LIMIT: i64 = 1 << 44;
        if self.sweep_bands.is_empty() {
            let mut bands: Vec<SweepBand> = Vec::with_capacity(self.minima.len());
            for lm in &self.minima {
                let mut v = lm.vertex;
                let y = self.v(v).pt.y;
                let mut band = SweepBand {
                    top: y,
                    bottom: y,
                    is_small: true,
                };
                loop {
                    let p = self.v(v).pt;
                    band.top = band.top.min(p.y);
                    band.bottom = band.bottom.max(p.y);
                    band.is_small &= p.x.abs() <= LIMIT && p.y.abs() <= LIMIT;
                    v = self.v(v).next;
                    if self.v(v).flags & VF_LOCAL_MIN != 0 {
                        break;
                    }
                }
                // The edge into the next minimum spans up to it.
                band.bottom = band.bottom.max(self.v(v).pt.y);
                bands.push(band);
            }
            bands.sort_by_key(|b| b.top);
            for band in bands {
                match self.sweep_bands.last_mut() {
                    Some(last) if band.top <= last.bottom => {
                        last.bottom = last.bottom.max(band.bottom);
                        last.is_small &= band.is_small;
                    }
                    _ => self.sweep_bands.push(band),
                }
            }
        }
        let top = self.or(outrec).bounds.top;
        let after = self.sweep_bands.partition_point(|b| b.top <= top);
        after > 0 && self.sweep_bands[after - 1].is_small
    }

    /// `IsSweepSibling`: whether an owner adds no level between a ring and what is around both.
    fn is_sweep_sibling(&self, owner: Idx, outrec: Idx) -> bool {
        let (o, r) = (self.or(owner), self.or(outrec));
        (o.is_sweep_ring
            && o.is_sweep_outer == r.is_sweep_outer
            && (o.polypath == NONE || o.nests_as_sweep))
            || o.is_joined
    }

    /// `CheckSweepOwner`: where a ring closes, what is right of the hot edge before it is the
    /// ring's outside, which says what holds it where testing points cannot.
    fn check_sweep_owner(&mut self, outrec: Idx, sweep_owner: Idx, tree: &mut PolyTree64) {
        if !self.or(sweep_owner).is_sweep_ring {
            return;
        }
        let at_root = self.or(sweep_owner).polypath == NONE
            && self.or(sweep_owner).owner == NONE
            && self.check_bounds(sweep_owner);
        let s = self.or(sweep_owner);
        if !at_root && (s.polypath == NONE || !s.nests_as_sweep) {
            return;
        }
        let inside = s.is_sweep_outer != self.or(outrec).is_sweep_outer;
        let expected = if inside { sweep_owner } else { s.owner };
        if self.or(outrec).owner != expected {
            let side = if inside {
                PointInPolygonResult::IsOutside
            } else {
                PointInPolygonResult::IsInside
            };
            if (!inside && self.or(outrec).owner != sweep_owner)
                || !self.is_input_small(outrec)
                || self.has_vertex_clearly_on(
                    self.or(outrec).pts,
                    self.or(sweep_owner).pts,
                    side,
                )
            {
                return;
            }
            self.orm(outrec).owner = expected;
            if expected != NONE && self.or(expected).polypath == NONE {
                self.recursive_check_owners(expected, tree);
            }
        }
        self.orm(outrec).nests_as_sweep = true;
    }

    pub(crate) fn recursive_check_owners(&mut self, outrec: Idx, tree: &mut PolyTree64) {
        if self.or(outrec).polypath != NONE || self.or(outrec).bounds.is_empty() {
            return;
        }
        let mut sweep_chain = self.or(outrec).is_sweep_ring;
        let mut sweep_owner = if sweep_chain {
            self.or(outrec).owner
        } else {
            NONE
        };
        while sweep_owner != NONE && self.or(sweep_owner).is_joined {
            sweep_owner = self.or(sweep_owner).owner;
        }
        let mut chain_end = NONE;
        let mut skip_disposed = true;

        // A twist's owner was checked when it was kept.
        while self.or(outrec).owner != NONE && !self.or(outrec).is_twist {
            let owner = self.or(outrec).owner;
            if self.or(owner).splits.is_some() {
                let skip = if skip_disposed {
                    self.get_real_out_rec(self.or(owner).owner)
                } else {
                    NONE
                };
                if self.check_split_owner(outrec, owner, skip) {
                    break;
                }
            }
            let owner = self.or(outrec).owner;
            if self.or(owner).pts != NONE
                && self.check_bounds(owner)
                && self.or(owner).bounds.contains_rect(&self.or(outrec).bounds)
            {
                if self.path2_contains_path1_op(self.or(outrec).pts, self.or(owner).pts) {
                    chain_end = owner;
                    break;
                }
                skip_disposed = false;
            }
            sweep_chain = sweep_chain && self.is_sweep_sibling(owner, outrec);
            let next = self.or(owner).owner;
            self.orm(outrec).owner = next;
        }

        let owner = self.or(outrec).owner;
        if owner != NONE && self.or(owner).polypath == NONE {
            self.recursive_check_owners(owner, tree);
        }

        // The chain ends at the root or in a ring of the other type, as the sweep has it if that
        // ring nests so.
        let owner = self.or(outrec).owner;
        let is_outer = self.or(outrec).is_sweep_outer;
        let end = (chain_end != NONE).then(|| self.or(chain_end));
        let nests = sweep_chain
            && (owner == NONE
                || (owner == chain_end
                    && end.is_some_and(|e| {
                        e.is_sweep_ring && e.is_sweep_outer != is_outer && e.nests_as_sweep
                    })));
        // Past siblings of its type, the ring found is the one the sweep puts the ring beside.
        if sweep_chain && end.is_some_and(|e| e.is_sweep_ring && e.is_sweep_outer == is_outer) {
            sweep_owner = chain_end;
        }
        self.orm(outrec).nests_as_sweep = nests;
        if sweep_owner != NONE {
            self.check_sweep_owner(outrec, sweep_owner, tree);
        }

        let owner = self.or(outrec).owner;
        let path = self.or(outrec).path.clone();
        let (parent, is_hole) = if owner == NONE {
            (None, false)
        } else {
            (
                Some(self.or(owner).polypath as usize),
                !self.or(owner).is_hole,
            )
        };
        let node = tree.add_child(parent, path);
        let o = self.orm(outrec);
        o.polypath = node as Idx;
        o.is_hole = is_hole;
    }
}
