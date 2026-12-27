//! How many layers of the part lie in the air above and below its supports.
//!
//! A gap is a height, and a support ends where one of the part's layers
//! does, on the one nearest to it. Where all layers are alike that is a
//! number of layers, the same all over; on a part whose layers vary (a
//! height profile, height ranges) it goes by what lies there. From
//! SupportMaterial.cpp `sync_gap_with_object_layer`.

/// The layers of air at each layer of a part, those under it (its raft's)
/// included.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Air {
    /// Under each layer, over a support that holds it up.
    under: Vec<usize>,
    /// Over each layer, under a support that stands on it.
    over: Vec<usize>,
    /// Over a support that ends with each layer, and under one that begins
    /// with it: where the part keeps away from it by a hair only.
    above: Vec<usize>,
    below: Vec<usize>,
}

impl Air {
    /// Layers of one height: `above` and `below` layers of air everywhere.
    pub fn even(count: usize, above: usize, below: usize) -> Self {
        Self {
            under: vec![above; count],
            over: vec![below; count],
            above: vec![above; count],
            below: vec![below; count],
        }
    }

    /// Layers `heights` mm thick with gaps of `above` and `below` mm.
    pub fn of(heights: &[f64], above: f64, below: f64) -> Self {
        let count = heights.len();
        let under: Vec<usize> = (0..count)
            .map(|layer| nearest(heights[..layer].iter().rev(), above))
            .collect();
        let over: Vec<usize> = (0..count)
            .map(|layer| nearest(heights[layer + 1..].iter(), below))
            .collect();
        // A support that ends with a layer has over it the air under the
        // lowest layer that a support ending there or higher is made for.
        let over_it = (0..count)
            .map(|index| {
                (index + 1..count)
                    .find(|&held| held > index + under[held])
                    .map_or(count - 1 - index, |held| held - 1 - index)
            })
            .collect();
        // And one that begins with a layer has under it the air over the
        // highest that a support beginning there or lower stands on.
        let under_it = (0..count)
            .map(|index| {
                (0..index)
                    .rev()
                    .find(|&stood| stood + 1 + over[stood] <= index)
                    .map_or(index, |stood| index - 1 - stood)
            })
            .collect();
        Self {
            under,
            over,
            above: over_it,
            below: under_it,
        }
    }

    /// Layers of air under `layer`, over what holds it up.
    pub fn under(&self, layer: usize) -> usize {
        self.under.get(layer).copied().unwrap_or(0)
    }

    /// Layers of air over `layer`, under what stands on it.
    pub fn over(&self, layer: usize) -> usize {
        self.over.get(layer).copied().unwrap_or(0)
    }

    /// Layers of air over a support that ends with layer `index`.
    pub fn above(&self, index: usize) -> usize {
        self.above.get(index).copied().unwrap_or(0)
    }

    /// Layers of air under a support that begins with layer `index`.
    pub fn below(&self, index: usize) -> usize {
        self.below.get(index).copied().unwrap_or(0)
    }
}

/// How many of the layers met first come nearest to `gap` mm, the more of
/// two as near.
fn nearest<'a>(heights: impl Iterator<Item = &'a f64>, gap: f64) -> usize {
    let (mut layers, mut deep) = (0, 0.0);
    for height in heights {
        if deep >= gap - 1e-6 {
            break;
        }
        if gap - deep < deep + height - gap - 1e-6 {
            break;
        }
        deep += height;
        layers += 1;
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_layers_have_as_much_air_everywhere() {
        let air = Air::of(&[0.2; 12], 0.4, 0.2);
        let even = Air::even(12, 2, 1);
        for index in 3..9 {
            assert_eq!(air.under(index), even.under(index));
            assert_eq!(air.over(index), even.over(index));
            assert_eq!(air.above(index), even.above(index));
            assert_eq!(air.below(index), even.below(index));
        }
    }

    /// Layers of 0.1 mm to layer 5, of 0.3 mm from there on, a gap of
    /// 0.2 mm above and below.
    #[test]
    fn varying_layers_have_the_nearest_to_the_gap() {
        let heights = [[0.1; 6], [0.3; 6]].concat();
        let air = Air::of(&heights, 0.2, 0.2);
        // Two thin layers, or one thick one: 0.3 is nearer to 0.2 than 0.
        assert_eq!(air.under(4), 2);
        assert_eq!(air.under(6), 2);
        assert_eq!(air.under(7), 1);
        assert_eq!(air.under(8), 1);
        assert_eq!(air.over(1), 2);
        // One thin layer and then a thick one: 0.1 and 0.4 are off by 0.1
        // and 0.2.
        assert_eq!(air.over(4), 1);
        assert_eq!(air.over(5), 1);
        // A support that ends with layer 3 holds up layer 6, one that ends
        // with layer 5 layer 7; none ends with layer 4, whose 0.2 mm of air
        // reach into layer 6.
        assert_eq!(air.above(3), 2);
        assert_eq!(air.above(4), 2);
        assert_eq!(air.above(5), 1);
        assert_eq!(air.below(4), 2);
        assert_eq!(air.below(6), 1);
        assert_eq!(air.below(7), 1);
    }

    #[test]
    fn a_layer_much_thicker_than_the_gap_leaves_none() {
        // Half a layer and more counts as one, less as none.
        assert_eq!(nearest([0.2, 0.2].iter(), 0.1), 1);
        assert_eq!(nearest([0.28, 0.28].iter(), 0.1), 0);
        assert_eq!(nearest([0.2].iter(), 0.0), 0);
    }
}
