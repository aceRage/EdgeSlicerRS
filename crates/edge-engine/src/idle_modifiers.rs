//! Modifiers that do nothing, and objects that stand over the bed: what a
//! person set, or placed, and finds nothing of in the print
//! (PrintObjectSlice.cpp `PrintObject::slice`; PrintObject.cpp
//! `modifiers_without_overrides`, `modifiers_without_parent`,
//! `modifier_paint_notes` and `floating_gap`).

use edge_3mf::Body;

use crate::features::Features;
use crate::warnings::Warning;
use crate::{OwnObject, OwnVolume};

/// How high an object's lowest point is, in mm, for it to float: any less
/// and it rests on the bed by a sliver (Model.hpp `SINKING_MIN_Z_THRESHOLD`).
pub(crate) const FLOATS: f64 = 0.05;

/// Why a modifier does nothing, or less than it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// It sets nothing that is not so already.
    NoSettings,
    /// It lies beside every part of its object.
    Beside,
    /// Its filament is that of the part it is on, and paint goes over it.
    SameFilament,
    /// Its filament gives way where the part is painted.
    Painted,
}

impl Idle {
    /// The reference's words: %1% the modifiers, %2% the object.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::NoSettings => "Modifier %1% on \"%2%\" changes no settings and has no effect.",
            Self::Beside => "Modifier %1% does not overlap any part of \"%2%\" and has no effect.",
            Self::SameFilament => {
                "Modifier %1% on \"%2%\" uses the same filament as the object, and painted areas \
                 override modifier filaments, so it has no effect. To print it in its own colour, \
                 make it a part (or paint over it)."
            }
            Self::Painted => {
                "Painted areas of \"%2%\" override the filament of modifier %1% where they overlap."
            }
        }
    }
}

type Bounds = ([f32; 3], [f32; 3]);

fn meet((low, high): &Bounds, (other_low, other_high): &Bounds) -> bool {
    (0..3).all(|axis| low[axis] <= other_high[axis] && other_low[axis] <= high[axis])
}

fn round((low, high): &Bounds, (other_low, other_high): &Bounds) -> Bounds {
    (
        std::array::from_fn(|axis| low[axis].min(other_low[axis])),
        std::array::from_fn(|axis| high[axis].max(other_high[axis])),
    )
}

/// What a modifier may lie on: a part, or a modifier laid before it.
struct Lying {
    bounds: Bounds,
    key: usize,
    /// The part's place among the bodies.
    part: Option<usize>,
}

/// An object's parts, and what its modifiers come to one after another.
#[derive(Default)]
pub(crate) struct Ground(Vec<Lying>);

impl Ground {
    /// The parts among `bodies` that are the object's at `at`, by region.
    pub(crate) fn of(bodies: &[Body], keys: &[usize], at: usize) -> Self {
        let own = (bodies.iter().zip(keys).enumerate())
            .filter(|(_, (body, _))| body.part.is_some_and(|(of, _)| of == at))
            .filter_map(|(part, (body, key))| {
                Some(Lying {
                    bounds: body.solid.bounds()?,
                    key: *key,
                    part: Some(part),
                })
            });
        Self(own.collect())
    }

    /// The parts are other regions from `low` to `high`, in mm.
    pub(crate) fn range(
        &mut self,
        (low, high): (f64, f64),
        becomes: impl Fn(usize) -> Option<usize>,
    ) {
        let made: Vec<Lying> = (self.0.iter())
            .filter_map(|one| {
                let (mut from, mut to) = one.bounds;
                from[2] = from[2].max(low as f32);
                to[2] = to[2].min(high as f32);
                (from[2] < to[2]).then_some(())?;
                Some(Lying {
                    bounds: (from, to),
                    key: becomes(one.key)?,
                    part: one.part,
                })
            })
            .collect();
        self.0.extend(made);
    }

    /// Lays a modifier in `bounds` on them, that makes of each region what
    /// `becomes` says.
    ///
    /// Told by their boxes, as there (PrintApply.cpp
    /// `generate_print_object_regions`), but that one whose box meets only
    /// an earlier modifier's, and no part's, lies beside the object: there
    /// it counts as on it, though a modifier takes nothing but of parts.
    pub(crate) fn lay(
        &mut self,
        bounds: Option<Bounds>,
        becomes: impl Fn(usize) -> Option<usize>,
        features: impl Fn(usize) -> Features,
    ) -> Laid {
        let mut laid = Laid::default();
        let Some(bounds) = bounds else {
            return laid;
        };
        let mut made = Vec::new();
        for one in self.0.iter().filter(|one| meet(&one.bounds, &bounds)) {
            laid.parts.extend(one.part);
            let Some(child) = becomes(one.key).filter(|child| *child != one.key) else {
                continue;
            };
            laid.changes = true;
            laid.filaments |= !features(one.key).prints_as(&features(child));
            made.push(Lying {
                bounds: round(&bounds, &one.bounds),
                key: child,
                part: None,
            });
        }
        self.0.extend(made);
        laid
    }
}

/// What laying a modifier over its object's parts came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Laid {
    /// The object by its place among those with parts of their own, and the
    /// modifier by its place among the object's volumes.
    pub(crate) object: usize,
    pub(crate) modifier: usize,
    /// The parts it lies on, by their place among the bodies.
    pub(crate) parts: Vec<usize>,
    /// Whether anything prints otherwise where it lies, and whether in
    /// another filament.
    pub(crate) changes: bool,
    pub(crate) filaments: bool,
}

/// Why `modifier` does nothing, if it does; `painted` tells whether a part
/// it lies on is, by its place among the bodies.
fn why(modifier: &OwnVolume, laid: &Laid, painted: &dyn Fn(usize) -> bool) -> Option<Idle> {
    let sets = |key: &str| {
        (modifier.settings.iter()).find_map(|(own, value)| (own == key).then_some(value.trim()))
    };
    if laid.parts.is_empty() {
        return Some(Idle::Beside);
    }
    let names_filament = crate::features::names_filament(modifier.filament, &modifier.settings);
    let over = sets("override_paint") == Some("1");
    if names_filament && !over && laid.parts.iter().any(|part| painted(*part)) {
        return match (laid.changes, laid.filaments) {
            (false, _) => Some(Idle::SameFilament),
            (true, true) => Some(Idle::Painted),
            (true, false) => None,
        };
    }
    // One that names a group of supports is there for those.
    let grouped = sets("support_group").is_some_and(|group| !group.is_empty());
    (!laid.changes && !grouped).then_some(Idle::NoSettings)
}

/// The modifiers of the object at `at` in `own` that do nothing, called
/// `name`, those that do for one reason together.
pub(crate) fn modifiers(
    own: &[OwnObject],
    at: usize,
    name: &str,
    laid: &[Laid],
    painted: &dyn Fn(usize) -> bool,
) -> Vec<Warning> {
    let mut found: Vec<(Idle, Vec<String>)> = Vec::new();
    for one in laid.iter().filter(|one| one.object == at) {
        let modifier = &own[at].volumes[one.modifier];
        let Some(why) = why(modifier, one, painted) else {
            continue;
        };
        let named = format!("\"{}\"", modifier.name);
        match found.iter_mut().find(|(own, _)| *own == why) {
            Some((_, names)) => names.push(named),
            None => found.push((why, vec![named])),
        }
    }
    (found.into_iter())
        .map(|(why, names)| Warning::IdleModifiers {
            name: name.to_owned(),
            modifiers: names.join(", "),
            why,
        })
        .collect()
}
