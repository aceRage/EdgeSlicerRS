//! The bias of a pair: how far the surface moves in where one of the two is
//! laid, so that the other shows more (MixedFilament.cpp, "component surface
//! offset"). One number says it: above 0 the second filament's is moved in,
//! below 0 the first one's.

use super::{Mixed, Row};

/// The reference's `EPSILON`.
const NOTHING: f32 = 1e-4;

/// The most a bias is where the pair's nozzles are `width` mm wide
/// (`max_pair_bias_mm`).
pub fn most(width: f64) -> f32 {
    (width as f32).abs().clamp(0.05, 0.35)
}

impl Row {
    /// Its bias in mm as the row holds it (`canonical_signed_bias_value`): the
    /// second filament's where both are said, and 0 for next to nothing.
    pub fn bias(&self) -> f32 {
        let [a, b] = [self.inset_a, self.inset_b].map(|own| own.clamp(-2.0, 2.0));
        if b.abs() > NOTHING {
            b
        } else if a.abs() > NOTHING {
            -a
        } else {
            0.0
        }
    }

    /// Its bias on nozzles `width` mm wide (`bias_ui_value_from_surface_offsets`).
    pub fn bias_within(&self, width: f64) -> f32 {
        let most = most(width);
        self.bias().clamp(-most, most)
    }

    /// Gives it a bias, as far as nozzles `width` mm wide allow
    /// (`surface_offset_pair_from_signed_bias`).
    pub fn set_bias(&mut self, bias: f32, width: f64) {
        let most = most(width);
        let bias = if bias.is_nan() { 0.0 } else { bias };
        let bias = bias.clamp(-most, most);
        (self.inset_a, self.inset_b) = if bias > NOTHING {
            (0.0, bias)
        } else if bias < -NOTHING {
            (-bias, 0.0)
        } else {
            (0.0, 0.0)
        };
    }

    /// Whether a bias changes the colour the row is shown in: that of a pair by
    /// its shares (`mixed_filament_supports_bias_apparent_color`).
    pub fn is_seen_by_shares(&self) -> bool {
        self.stops.is_empty() && self.pattern.is_empty() && self.ids.len() < 3 && self.a != self.b
    }

    /// How much of a hundred each of the pair looks like with its bias, on
    /// nozzles `width` mm wide (`apparent_mix_b_percent`).
    pub fn apparent(&self, width: f64) -> (i32, i32) {
        let shift = -100.0 * self.bias_within(width) / (width as f32).abs().max(0.05);
        let second = (self.mix_b.clamp(0, 100) as f32 + shift).round() as i32;
        let second = second.clamp(0, 100);
        (100 - second, second)
    }
}

impl Mixed {
    /// [`Mixed::colour`] where the project has the bias of its mixes used and
    /// the pair's nozzles are `width` mm wide: a pair is then shown by the shares
    /// it looks like (`compute_mixed_filament_display_color`).
    pub fn colour_with_bias(
        &self,
        number: usize,
        colours: &[String],
        walls: usize,
        width: f64,
    ) -> Option<String> {
        let row = self.row(number)?;
        if !row.is_seen_by_shares() || row.bias().abs() <= NOTHING {
            return self.colour(number, colours, walls);
        }
        let (first, second) = row.apparent(width);
        let parts = vec![(row.a, first as usize), (row.b, second as usize)];
        super::colour::blend(parts, colours)
    }
}
