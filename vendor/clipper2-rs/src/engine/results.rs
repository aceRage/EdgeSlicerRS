//! Turning output records into paths and trees.

use super::ClipperBase;
use super::types::*;
use crate::core::{Path64, PathD, Paths64, PathsD, get_bounds};
use crate::polytree::PolyTree64;

impl ClipperBase {
    /// The distinct points of a ring in output order, and the op the walk ended on.
    fn walk_ring(&self, op: Idx, reverse: bool, is_open: bool) -> Option<(Path64, Idx)> {
        if op == NONE
            || self.op(op).next == op
            || (!is_open && self.op(op).next == self.op(op).prev)
        {
            return None;
        }
        let mut path = Vec::new();
        let (start, mut op2, mut last_pt);
        if reverse {
            start = op;
            last_pt = self.op(op).pt;
            op2 = self.op(op).prev;
        } else {
            start = self.op(op).next;
            last_pt = self.op(start).pt;
            op2 = self.op(start).next;
        }
        path.push(last_pt);
        while op2 != start {
            if self.op(op2).pt != last_pt {
                last_pt = self.op(op2).pt;
                path.push(last_pt);
            }
            op2 = if reverse {
                self.op(op2).prev
            } else {
                self.op(op2).next
            };
        }
        Some((path, op2))
    }

    /// `BuildPath64`: `None` when the ring is degenerate.
    pub(crate) fn build_path64(&self, op: Idx, reverse: bool, is_open: bool) -> Option<Path64> {
        // EdgeSlicerRS: `clean_collinear` has judged the small ones, as in 3.0.0.
        self.walk_ring(op, reverse, is_open).map(|(path, _)| path)
    }

    /// `BuildPathD`. Unlike `BuildPath64` it drops very small triangles of open paths.
    pub(crate) fn build_path_d(
        &self,
        op: Idx,
        reverse: bool,
        is_open: bool,
        inv_scale: f64,
    ) -> Option<PathD> {
        let (path, end) = self.walk_ring(op, reverse, is_open)?;
        if is_open && path.len() == 3 && self.is_very_small_triangle(end) {
            return None;
        }
        Some(
            path.iter()
                .map(|p| p.with_xy(p.x as f64 * inv_scale, p.y as f64 * inv_scale))
                .collect(),
        )
    }

    pub(crate) fn check_bounds(&mut self, outrec: Idx) -> bool {
        if self.or(outrec).pts == NONE {
            return false;
        }
        if !self.or(outrec).bounds.is_empty() {
            return true;
        }
        self.clean_collinear(outrec);
        if self.or(outrec).pts == NONE {
            return false;
        }
        match self.build_path64(self.or(outrec).pts, self.reverse_solution, false) {
            Some(path) => {
                let o = self.orm(outrec);
                o.bounds = get_bounds(&path);
                o.path = path;
                true
            }
            None => false,
        }
    }

    /// `BuildPaths64`.
    pub(crate) fn build_paths(&mut self, closed: &mut Paths64, mut open: Option<&mut Paths64>) {
        closed.clear();
        // Cleaning can split a record and append new ones, which are visited too.
        let mut i: Idx = 0;
        while (i as usize) < self.outrecs.len() {
            i += 1;
            let i = i - 1;
            if self.or(i).pts == NONE {
                continue;
            }
            if let (Some(open), true) = (open.as_deref_mut(), self.or(i).is_open) {
                if let Some(path) = self.build_path64(self.or(i).pts, self.reverse_solution, true) {
                    open.push(path);
                }
            } else {
                self.clean_collinear(i);
                if let Some(path) = self.build_path64(self.or(i).pts, self.reverse_solution, false)
                {
                    closed.push(path);
                }
            }
        }
    }

    /// `BuildTree64`.
    pub(crate) fn build_tree(&mut self, tree: &mut PolyTree64, open: &mut Paths64) {
        tree.clear();
        open.clear();
        let mut i: Idx = 0;
        while (i as usize) < self.outrecs.len() {
            i += 1;
            let i = i - 1;
            if self.or(i).pts == NONE {
                continue;
            }
            if self.or(i).is_open {
                if let Some(path) = self.build_path64(self.or(i).pts, self.reverse_solution, true) {
                    open.push(path);
                }
                continue;
            }
            if self.check_bounds(i) {
                self.recursive_check_owners(i, tree);
            }
        }
    }
}

impl ClipperBase {
    /// `BuildPathsD`.
    pub(crate) fn build_paths_d(&mut self, closed: &mut PathsD, open: &mut PathsD, inv_scale: f64) {
        closed.clear();
        open.clear();
        let mut i: Idx = 0;
        while (i as usize) < self.outrecs.len() {
            i += 1;
            let i = i - 1;
            if self.or(i).pts == NONE {
                continue;
            }
            if self.or(i).is_open {
                if let Some(path) =
                    self.build_path_d(self.or(i).pts, self.reverse_solution, true, inv_scale)
                {
                    open.push(path);
                }
            } else {
                self.clean_collinear(i);
                if let Some(path) =
                    self.build_path_d(self.or(i).pts, self.reverse_solution, false, inv_scale)
                {
                    closed.push(path);
                }
            }
        }
    }

    /// The open-path part of `BuildTreeD` (closed paths go through [`Self::build_tree`]).
    pub(crate) fn build_tree_d(
        &mut self,
        tree: &mut PolyTree64,
        open: &mut PathsD,
        inv_scale: f64,
    ) {
        tree.clear();
        open.clear();
        let mut i: Idx = 0;
        while (i as usize) < self.outrecs.len() {
            i += 1;
            let i = i - 1;
            if self.or(i).pts == NONE {
                continue;
            }
            if self.or(i).is_open {
                if let Some(path) =
                    self.build_path_d(self.or(i).pts, self.reverse_solution, true, inv_scale)
                {
                    open.push(path);
                }
                continue;
            }
            if self.check_bounds(i) {
                self.recursive_check_owners(i, tree);
            }
        }
    }
}
