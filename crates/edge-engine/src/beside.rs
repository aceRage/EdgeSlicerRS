//! What is said of the things laid as support beside a part: fins, and
//! walls under what hangs over (PrintObject.cpp `generate_support_material`).

use edge_config::Settings;
use edge_support::Beside;

/// The settings that have something stand beside a part, laid as support
/// without any being on (`has_support_addons`), those this engine follows.
pub(crate) const ASKED_BY: [&str; 2] = ["support_fins", "support_fin_walls"];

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
    /// Fins that reach so many mm past an object printed by itself.
    FinsBeyond { by: f64 },
    /// Walls under overhangs, and none stand, as the object is on a raft.
    WallsOnRaft,
    /// With no supports, so many mm² hang over that no wall holds, from this
    /// height on: the walls stand on the bed alone, or in full on the part
    /// too.
    WallsLeave { area: f64, from: f64, full: bool },
    /// So many walls and tines left out for the stabilizers and the fins.
    WallsLost { walls: usize, tines: usize },
    /// So many painted spots no wall gets to, the first at this height.
    WallsOutOfReach { spots: usize, from: f64 },
    /// Walls that reach so many mm past an object printed by itself.
    WallsBeyond { by: f64 },
    /// So many branches of trees that walls left with nothing under them,
    /// the lowest at this height.
    WallsCutTree { branches: usize, from: f64 },
}

impl BesideNotice {
    /// All there is to say of `beside`; `supported` where there are supports
    /// too, and `by_object` where the objects are printed one after the
    /// other.
    pub(crate) fn of(beside: &Beside, supported: bool, by_object: bool) -> Vec<Self> {
        let mut said = Vec::new();
        if let Some(walls) = &beside.walls
            && let Some(from) = walls.floating_from
        {
            said.push(Self::WallsCutTree {
                branches: walls.floating,
                from,
            });
        }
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
        if let Some(walls) = &beside.walls {
            if walls.on_raft {
                said.push(Self::WallsOnRaft);
            }
            if !supported
                && walls.bare >= 1.0
                && let Some(from) = walls.bare_from
            {
                said.push(Self::WallsLeave {
                    area: walls.bare,
                    from,
                    full: walls.full,
                });
            }
            if walls.walls_lost > 0 || walls.tines_lost > 0 {
                said.push(Self::WallsLost {
                    walls: walls.walls_lost,
                    tines: walls.tines_lost,
                });
            }
            if let Some(first) = walls.unreachable.first() {
                said.push(Self::WallsOutOfReach {
                    spots: walls.unreachable.len(),
                    from: first[2],
                });
            }
            if by_object && walls.beyond > 1e-4 {
                said.push(Self::WallsBeyond { by: walls.beyond });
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
            Self::WallsOnRaft => (
                "Object %1%: fin walls can't stand on a raft, so none were generated. \
                 Set the raft layers to 0, or turn the fin walls off.",
                Vec::new(),
            ),
            Self::WallsLeave { area, from, full } => (
                match full {
                    true => {
                        "Object %1%: fin walls (Full) could not reach %2% mm2 of its overhangs (the lowest at a height of \
                         %3% mm; holes and slots under 6 mm get none), and supports are off, so those print over air. \
                         Turn supports on to support the rest."
                    }
                    false => {
                        "Object %1%: fin walls standing on the build plate do not reach %2% mm2 of its overhangs (the lowest \
                         at a height of %3% mm), and supports are off, so those print over air. Turn supports on to \
                         support the rest."
                    }
                },
                vec![area.round().to_string(), tenths(*from)],
            ),
            Self::WallsLost { walls, tines } => (
                "Object %1%: its side stabilizers or support fins print where its fin walls would stand, so %2% wall(s) \
                 and %3% tine(s) were left out, and the overhang above them gets no support. Move the stabilizers or \
                 fins away from the walls, or turn one of them off.",
                vec![walls.to_string(), tines.to_string()],
            ),
            Self::WallsOutOfReach { spots, from } => (
                "Object %1%: %2% fin spot(s) painted under an overhang cannot get a fin wall standing on the build \
                 plate under them (the first at a height of %3% mm). Paint them where the bed is below, or turn \
                 supports on.",
                vec![spots.to_string(), tenths(*from)],
            ),
            Self::WallsBeyond { by } => (
                "Object %1%: its fin walls reach up to %2% mm beyond the object. Arrange and the print-by-object \
                 clearance do not see them, so leave that much more room around it.",
                vec![tenths(*by)],
            ),
            Self::WallsCutTree { branches, from } => (
                "Object %1%: its fin walls cut through tree support branches, leaving %2% branch section(s) with \
                 nothing under them (the lowest at a height of %3% mm). Use organic tree supports, which route \
                 around the walls, or normal supports.",
                vec![branches.to_string(), tenths(*from)],
            ),
        }
    }
}
