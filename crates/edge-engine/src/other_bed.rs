//! Another printer under what stands on the plates (Plater.cpp
//! `set_bed_shape`, PartPlate.cpp `reset_size`, `set_pos_and_size`): the
//! plates take its bed's size, and every copy keeps its place about the
//! middle of its plate.
//!
//! Not as the reference: it moves by half of what the bed grew, in whole
//! millimetres, wherever the bed's own corner is, so that a layout goes off
//! the middle of a bed whose coordinates start elsewhere, as a delta
//! printer's do. Nor does what then stands off its plate go to the next one
//! where that comes to lie under it: it stays its own plate's, and is said
//! to stand off it ([`Model::strays`]).

use edge_mesh::Transform;

use super::{Bed, Model};

impl Model {
    /// Moves every copy from where it stands on the bed `from` to the same
    /// place about the middle of the bed `to`, those on no plate with the
    /// place beside the plates, and answers whether one had to be moved.
    /// What has no place of its own yet is left: slicing finds it one on any
    /// bed.
    pub fn move_to_bed(&mut self, from: &Bed, to: &Bed) -> bool {
        if self.bare || (self.settings.is_none() && !self.placed) {
            return false;
        }
        let middle = |bed: &Bed| [0, 1].map(|k| (bed.min[k] + bed.max[k]) / 2.0);
        let (was, now) = (middle(from), middle(to));
        let by = [now[0] - was[0], now[1] - was[1]];
        let count = self.plates.len();
        let ((old_x, old_y), (new_x, new_y)) = (from.aside(count), to.aside(count));
        let mut moved = false;
        for object in 0..self.objects.len() {
            for copy in 0..self.objects[object].copies.len() {
                let held = &self.objects[object].copies[copy];
                let plate = self.plate_of(held.id);
                let [x, y] = match plate {
                    Some(_) => by,
                    None => [by[0] + new_x - old_x, by[1] + new_y - old_y],
                };
                if x == 0.0 && y == 0.0 {
                    continue;
                }
                let local = held.local.then(&Transform::translation([x, y, 0.0]));
                self.stand((object, copy), plate, local);
                moved = true;
            }
        }
        moved
    }
}
