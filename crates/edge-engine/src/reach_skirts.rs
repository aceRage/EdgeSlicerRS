//! Skirts on a printer whose two nozzles do not reach the same (the Bambu
//! Lab H2D, H2C and X2D): which filament lays one on each of its layers
//! (BrimSkirtReach.cpp `skirt_layer_filament`; GCode.cpp `process_layer`;
//! Print.cpp `_make_skirt`, `combined_skirt_within_reach`).
//!
//! It is laid by the first filament of the layer whose nozzle reaches all of
//! it. Where a layer has none, a skirt round everything gives way to one round
//! each object; and where that is not to be, or one of those is out of reach
//! too, it is laid as it would be, cut to what the nozzle reaches.

/// Who lays a skirt on each of its layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LaidBy {
    /// The filament on each layer; none where nothing it goes round is
    /// printed.
    pub(crate) filaments: Vec<Option<usize>>,
    /// Whether its nozzle reaches all of it on every one of them.
    pub(crate) reached: bool,
}

/// `layers` are the filaments that print what the skirt goes round, in their
/// order; `reaches` whether a filament's nozzle reaches what is laid of the
/// skirt on a layer, from 0.
pub(crate) fn laid_by(layers: &[Vec<usize>], reaches: &dyn Fn(usize, usize) -> bool) -> LaidBy {
    let mut reached = true;
    let filaments = (layers.iter().enumerate())
        .map(|(layer, filaments)| {
            let there = filaments.iter().copied().find(|own| reaches(layer, *own));
            reached &= there.is_some() || filaments.is_empty();
            there.or(filaments.first().copied())
        })
        .collect();
    LaidBy { filaments, reached }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Filament 1 is on a nozzle that reaches the skirt, 2 on one that does
    /// not.
    #[test]
    fn the_first_that_reaches_it_lays_it() {
        let reaches = |_: usize, filament: usize| filament == 1;
        let by = |layers: &[&[usize]]| {
            let layers: Vec<Vec<usize>> = layers.iter().map(|own| own.to_vec()).collect();
            let LaidBy { filaments, reached } = laid_by(&layers, &reaches);
            (filaments, reached)
        };
        assert_eq!(by(&[&[2, 1], &[1, 2]]), (vec![Some(1), Some(1)], true));
        // Cut where filament 2 is alone; nothing where nothing prints.
        assert_eq!(
            by(&[&[2, 1], &[2], &[]]),
            (vec![Some(1), Some(2), None], false)
        );
        assert_eq!(by(&[&[1], &[]]), (vec![Some(1), None], true));
    }

    /// Above the first layer only its innermost loop may be laid.
    #[test]
    fn each_layer_is_asked_for_by_itself() {
        let reaches = |layer: usize, _: usize| layer > 0;
        let laid = laid_by(&[vec![1], vec![1]], &reaches);
        assert_eq!(laid.filaments, [Some(1), Some(1)]);
        assert!(!laid.reached);
    }
}
