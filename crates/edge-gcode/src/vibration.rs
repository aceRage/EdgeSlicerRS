//! Sparse infill that makes a printer vibrate: honeycomb, 3D honeycomb and
//! gyroid are made of many short turns, laid fast (InfillVibration.cpp).
//! What is gathered is what is printed, at the acceleration in force for it
//! with every limit applied; saying it is the caller's.

/// The acceleration it is said from, in mm/s² (InfillVibration.hpp
/// `INFILL_VIBRATION_ACCELERATION`).
pub const VIBRATES_FROM: u32 = 10_000;

/// A pattern that is made of short turns, in the order they are named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortTurns {
    Honeycomb,
    Honeycomb3d,
    Gyroid,
}

impl ShortTurns {
    pub const ALL: [Self; 3] = [Self::Honeycomb, Self::Honeycomb3d, Self::Gyroid];

    /// The pattern of `sparse_infill_pattern`, if it is one of them.
    pub(crate) fn of(pattern: Option<&str>) -> Option<Self> {
        match pattern? {
            "honeycomb" => Some(Self::Honeycomb),
            "3dhoneycomb" => Some(Self::Honeycomb3d),
            "gyroid" => Some(Self::Gyroid),
            _ => None,
        }
    }

    /// What the settings page calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Honeycomb => "Honeycomb",
            Self::Honeycomb3d => "3D Honeycomb",
            Self::Gyroid => "Gyroid",
        }
    }
}

/// What of a print does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vibrates {
    laid: [bool; 3],
    /// The highest acceleration any of it is laid at, in mm/s².
    pub acceleration: u32,
}

impl Vibrates {
    /// A line of sparse infill in `pattern`, laid at `acceleration`.
    pub(crate) fn note(&mut self, pattern: ShortTurns, acceleration: f64) {
        let acceleration = acceleration.max(0.0).round() as u32;
        if acceleration >= VIBRATES_FROM {
            self.laid[pattern as usize] = true;
            self.acceleration = self.acceleration.max(acceleration);
        }
    }

    /// The patterns laid so; none where nothing is to be said.
    pub fn patterns(&self) -> impl Iterator<Item = ShortTurns> + '_ {
        (ShortTurns::ALL.into_iter()).filter(|pattern| self.laid[*pattern as usize])
    }
}
