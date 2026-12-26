//! What is said of the things laid as support beside a part: fins
//! (PrintObject.cpp `generate_support_material`).

use edge_config::Settings;
use edge_support::Beside;

/// The settings that have something stand beside a part, laid as support
/// without any being on (`has_support_addons`), those this engine follows.
pub(crate) const ASKED_BY: [&str; 1] = ["support_fins"];

/// Whether anything is to stand beside an object, by its own settings over
/// the plate's.
pub(crate) fn any(plate: &Settings, own: Option<&crate::OwnObject>) -> bool {
    ASKED_BY.iter().any(|key| {
        (own.and_then(|own| own.settings.iter().find(|(name, _)| name == key)))
            .map(|(_, value)| value.as_str())
            .or_else(|| plate.text(key))
            .is_some_and(is_on)
    })
}

/// Whether one of them says so.
fn is_on(value: &str) -> bool {
    !matches!(value.trim(), "" | "0" | "off")
}

/// The same of the settings an object is sliced with.
pub(crate) fn asked(settings: &Settings) -> bool {
    (ASKED_BY.iter()).any(|key| settings.text(key).is_some_and(is_on))
}

/// Something about them to look at before printing, of one object.
#[derive(Clone, Debug, PartialEq)]
pub enum BesideNotice {
    /// Support fins, and none stand, as the object is on a raft.
    FinsOnRaft,
    /// So many painted spots no fin gets to, the first at this height.
    FinsOutOfReach { spots: usize, from: f64 },
    /// So many fins and tines left out for the stabilizers.
    FinsLost { fins: usize, tines: usize },
    /// Fins, or fin walls, that reach so many mm past an object printed by
    /// itself.
    FinsBeyond { by: f64 },
}

impl BesideNotice {
    /// All there is to say of `beside`; `by_object` where the objects are
    /// printed one after the other.
    pub(crate) fn of(beside: &Beside, by_object: bool) -> Vec<Self> {
        let mut said = Vec::new();
        if let Some(fins) = &beside.fins {
            if fins.on_raft {
                said.push(Self::FinsOnRaft);
            }
            if let Some(first) = fins.unreachable.first() {
                said.push(Self::FinsOutOfReach {
                    spots: fins.unreachable.len(),
                    from: first[2],
                });
            }
            if fins.fins_lost > 0 || fins.tines_lost > 0 {
                said.push(Self::FinsLost {
                    fins: fins.fins_lost,
                    tines: fins.tines_lost,
                });
            }
            if by_object && fins.beyond > 1e-4 {
                said.push(Self::FinsBeyond { by: fins.beyond });
            }
        }
        said
    }

    /// The reference's words, by its message, and what goes into them after
    /// the object's name.
    pub(crate) fn text(&self) -> (&'static str, Vec<String>) {
        let tenths = |mm: f64| ((mm * 10.0).round() / 10.0).to_string();
        match self {
            Self::FinsOnRaft => (
                "Object %1%: support fins can't stand on a raft, so none were generated. \
                 Set the raft layers to 0, or turn the fins off.",
                Vec::new(),
            ),
            Self::FinsOutOfReach { spots, from } => (
                "Object %1%: %2% painted fin spot(s) cannot get a fin standing on the build plate beside them \
                 (the first at a height of %3% mm). Paint them on a side of the part, lower down, or with more \
                 room around them.",
                vec![spots.to_string(), tenths(*from)],
            ),
            Self::FinsLost { fins, tines } => (
                "Object %1%: its side stabilizers print where its support fins would stand, so %2% fin(s) and %3% tine(s) \
                 were left out (fins never print over a stabilizer, and tines stay on the part's own layers). \
                 Move the stabilizers away from the fins, or turn one of them off.",
                vec![fins.to_string(), tines.to_string()],
            ),
            Self::FinsBeyond { by } => (
                "Object %1%: its support fins reach up to %2% mm beyond the object. Arrange and the print-by-object \
                 clearance do not see them, so leave that much more room around it.",
                vec![tenths(*by)],
            ),
        }
    }
}
