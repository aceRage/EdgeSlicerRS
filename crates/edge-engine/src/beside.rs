//! What is said of the things laid as support beside a part: fins, walls
//! under what hangs over, and fins at the corners of the first layer
//! (PrintObject.cpp `generate_support_material`, Print.cpp
//! `check_brim_fin_neighbours`).

use edge_config::Settings;
use edge_geom::ExPolygon;
use edge_support::Beside;

use crate::Failure;
use crate::warnings::Warning;

/// The settings that have something stand beside a part, laid as support
/// without any being on (`has_support_addons`), those this engine follows.
pub(crate) const ASKED_BY: [&str; 4] = [
    "stabilizer_supports",
    "support_fins",
    "support_fin_walls",
    "brim_fins",
];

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

/// Whether an object hangs over the bed on purpose and does not lie on it,
/// its lowest point off it (AutoDrop.hpp `AUTO_DROP_FLOATING_Z`).
pub(crate) fn hangs(own: Option<&crate::OwnObject>) -> bool {
    (own.and_then(|own| own.solid.bounds())).is_some_and(|(low, _)| low[2] >= 0.05)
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
    /// Stabilizers, and none stand, as the object is on a raft: ribs, or
    /// struts and pillars.
    StabilizersOnRaft {
        ribs: bool,
    },
    /// So many of all stabilizer ribs do not stand on the bed, and so many
    /// tines are left out.
    RibsLost {
        ribs: usize,
        of: usize,
        tines: usize,
    },
    /// So many painted stabilizer points no rib gets to, or no strut, the
    /// first at this height.
    RibsOutOfReach {
        spots: usize,
        from: f64,
    },
    StrutsOutOfReach {
        spots: usize,
        from: f64,
    },
    /// Ribs that reach so many mm past an object printed by itself.
    RibsBeyond {
        by: f64,
    },
    /// Support fins, and none stand, as the object is on a raft.
    FinsOnRaft,
    /// So many painted spots no fin gets to, the first at this height.
    FinsOutOfReach {
        spots: usize,
        from: f64,
    },
    /// So many fins and tines left out for the stabilizers.
    FinsLost {
        fins: usize,
        tines: usize,
    },
    /// Fins that reach so many mm past an object printed by itself.
    FinsBeyond {
        by: f64,
    },
    /// Walls under overhangs, and none stand, as the object is on a raft.
    WallsOnRaft,
    /// With no supports, so many mm² hang over that no wall holds, from this
    /// height on: the walls stand on the bed alone, or in full on the part
    /// too.
    WallsLeave {
        area: f64,
        from: f64,
        full: bool,
    },
    /// So many walls and tines left out for the stabilizers and the fins.
    WallsLost {
        walls: usize,
        tines: usize,
    },
    /// So many painted spots no wall gets to, the first at this height.
    WallsOutOfReach {
        spots: usize,
        from: f64,
    },
    /// Walls that reach so many mm past an object printed by itself.
    WallsBeyond {
        by: f64,
    },
    /// So many branches of trees that walls left with nothing under them,
    /// the lowest at this height.
    WallsCutTree {
        branches: usize,
        from: f64,
    },
    /// Brim fins, and none stand, as the object is on a raft.
    BrimFinsOnRaft,
    /// So many of all brim fins left out for what else takes their ground.
    BrimFinsLost {
        fins: usize,
        of: usize,
    },
    /// So many lines of their webs left out.
    BrimFinWebsLost {
        webs: usize,
    },
    /// They print in a filament of another type than the part.
    BrimFinsOfAnother {
        theirs: String,
        part: String,
    },
    /// Brim fins that reach so many mm past an object printed by itself.
    BrimFinsBeyond {
        by: f64,
    },
    /// One stands on something else, or off the bed.
    BrimFinsReach(Reached),
}

/// What a brim fin's foot reaches that is not to be under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reached {
    Object,
    BedEdge,
    Tower,
}

/// The ground the brim fins of one object take, on the plate.
#[derive(Clone, Debug)]
pub(crate) struct BrimFeet {
    /// The object's number and name.
    pub(crate) object: (usize, String),
    pub(crate) foot: Vec<ExPolygon>,
    /// The object's own first layer.
    pub(crate) own: Vec<ExPolygon>,
}

/// What the first of `feet` that stands where it is not to reaches, of the
/// first layer of all there is, `ground`, of what is `off` the bed, and of
/// the prime `tower`'s (`Print::check_brim_fin_neighbours`).
pub(crate) fn brim_fins_reach(
    feet: &[BrimFeet],
    ground: &[ExPolygon],
    off: &[ExPolygon],
    tower: &[ExPolygon],
) -> Result<Option<(usize, Warning)>, Failure> {
    // More than what is left of an edge two outlines share.
    let meet = |a: &[ExPolygon], b: &[ExPolygon]| -> Result<bool, Failure> {
        let met = edge_clip::intersection(a, b)?;
        Ok(met.iter().map(ExPolygon::area_mm2).sum::<f64>() > 1e-3)
    };
    for BrimFeet { object, foot, own } in feet {
        let others = edge_clip::difference(ground, own)?;
        let reached = [
            (&others[..], Reached::Object),
            (off, Reached::BedEdge),
            (tower, Reached::Tower),
        ];
        for (there, what) in reached {
            if meet(foot, there)? {
                let (number, name) = object.clone();
                let what = BesideNotice::BrimFinsReach(what);
                return Ok(Some((number, Warning::Beside { name, what })));
            }
        }
    }
    Ok(None)
}

impl BesideNotice {
    /// All there is to say of `beside`; `supported` where there are supports
    /// too, and `by_object` where the objects are printed one after the
    /// other. `types` are those of the filaments supports and part are
    /// printed in, where a filament is chosen for supports.
    pub(crate) fn of(
        beside: &Beside,
        supported: bool,
        by_object: bool,
        types: Option<(&str, &str)>,
    ) -> Vec<Self> {
        let mut said = Vec::new();
        if let Some(walls) = &beside.walls
            && let Some(from) = walls.floating_from
        {
            said.push(Self::WallsCutTree {
                branches: walls.floating,
                from,
            });
        }
        if let Some(own) = &beside.stabilizers {
            if own.on_raft {
                said.push(Self::StabilizersOnRaft { ribs: own.ribs });
            }
            let lost = own.ribs_planned.saturating_sub(own.ribs_standing) + own.ribs_lost;
            if lost > 0 || own.tines_skipped > 0 {
                said.push(Self::RibsLost {
                    ribs: lost,
                    of: own.ribs_planned,
                    tines: own.tines_skipped,
                });
            }
            if let Some(first) = own.unreachable.first() {
                let (spots, from) = (own.unreachable.len(), first[2]);
                said.push(match own.ribs {
                    true => Self::RibsOutOfReach { spots, from },
                    false => Self::StrutsOutOfReach { spots, from },
                });
            }
            if by_object && own.beyond > 1e-4 {
                said.push(Self::RibsBeyond { by: own.beyond });
            }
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
        if let Some(fins) = &beside.brim_fins {
            if fins.on_raft {
                said.push(Self::BrimFinsOnRaft);
            }
            if fins.lost > 0 {
                said.push(Self::BrimFinsLost {
                    fins: fins.lost,
                    of: fins.planned,
                });
            }
            if fins.webs_lost > 0 {
                said.push(Self::BrimFinWebsLost {
                    webs: fins.webs_lost,
                });
            }
            if let Some((theirs, part)) = types.filter(|(theirs, part)| theirs != part)
                && fins.standing > 0
            {
                said.push(Self::BrimFinsOfAnother {
                    theirs: theirs.to_owned(),
                    part: part.to_owned(),
                });
            }
            if by_object && fins.beyond > 1e-4 {
                said.push(Self::BrimFinsBeyond { by: fins.beyond });
            }
        }
        said
    }

    /// The reference's words, by its message, and what goes into them after
    /// the object's name.
    pub(crate) fn text(&self) -> (&'static str, Vec<String>) {
        let tenths = |mm: f64| ((mm * 10.0).round() / 10.0).to_string();
        match self {
            Self::StabilizersOnRaft { ribs: true } => (
                "Object %1%: rib stabilizers can't stand on a raft, so none were generated. \
                 Set the raft layers to 0, or choose another column shape.",
                Vec::new(),
            ),
            // The reference lays these, in the air beside the raft.
            Self::StabilizersOnRaft { ribs: false } => (
                "Object %1%: side stabilizers can't stand on a raft, so none were generated. \
                 Set the raft layers to 0, or turn the stabilizers off.",
                Vec::new(),
            ),
            Self::RibsLost { ribs, of, tines } => (
                "Object %1%: %2% of its %3% stabilizer rib(s) do not stand on the build plate (no room beside the part, \
                 or other support prints there), and %4% rib tine(s) were left out (the part too far from the rib \
                 for a tine to bridge, or other support printing there).",
                vec![ribs.to_string(), of.to_string(), tines.to_string()],
            ),
            Self::RibsOutOfReach { spots, from } => (
                "Object %1%: %2% painted stabilizer point(s) cannot be reached by a rib standing on the build plate \
                 (the first at a height of %3% mm). Move the paint lower, onto a side of the part with room \
                 beside it, or choose another column shape.",
                vec![spots.to_string(), tenths(*from)],
            ),
            Self::StrutsOutOfReach { spots, from } => (
                "Object %1%: %2% painted stabilizer point(s) cannot be reached by a printable strut (the first at a height of %3% mm). \
                 Move the paint higher, away from the bed or out of recesses, or give the struts more room.",
                vec![spots.to_string(), tenths(*from)],
            ),
            Self::RibsBeyond { by } => (
                "Object %1%: its stabilizer ribs reach up to %2% mm beyond the object. Arrange and the print-by-object \
                 clearance do not see them, so leave that much more room around it.",
                vec![tenths(*by)],
            ),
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
            Self::BrimFinsOnRaft => (
                "Object %1%: brim fins can't stand on a raft, so none were generated. \
                 Set the raft layers to 0, or turn the brim fins off.",
                Vec::new(),
            ),
            Self::BrimFinsLost { fins, of } => (
                "Object %1%: %2% of its %3% brim fin(s) were left out, because other support, a support \
                 blocker or the part itself takes more than half of their foot.",
                vec![fins.to_string(), of.to_string()],
            ),
            Self::BrimFinWebsLost { webs } => (
                "Object %1%: %2% brim fin web section(s) were left out, where the part draws away from \
                 its fin by more than a web bridges or other support is in the way, so those fins hold less.",
                vec![webs.to_string()],
            ),
            Self::BrimFinsOfAnother { theirs, part } => (
                "Object %1%: its brim fins print in the support filament (%2%), which is not the part's \
                 material (%3%), so their webs may not weld to the part and hold. Set the support \
                 filament to Default or to the part's filament.",
                vec![theirs.clone(), part.clone()],
            ),
            Self::BrimFinsBeyond { by } => (
                "Object %1%: its brim fins reach up to %2% mm beyond the object. Arrange and the print-by-object \
                 clearance do not see them, so leave that much more room around it.",
                vec![tenths(*by)],
            ),
            Self::BrimFinsReach(_) => (
                "Object %1%: a brim fin's foot reaches %2%. Arrange does not leave room for brim fins: move the \
                 object, or turn its brim fins off.",
                Vec::new(),
            ),
        }
    }

    /// What of those words is translated by itself, and comes last.
    pub(crate) fn word(&self) -> Option<&'static str> {
        let Self::BrimFinsReach(what) = self else {
            return None;
        };
        Some(match what {
            Reached::Object => "another object",
            Reached::BedEdge => "the edge of the build plate",
            Reached::Tower => "the prime tower",
        })
    }
}
