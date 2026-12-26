//! Parts of one object with dense layers of their own (the reference's
//! support groups: PrintObject.cpp `support_groups`, SupportCommon.cpp
//! `support_group_claims`): columns and branches are the whole object's,
//! built once, and each spot of their dense layers belongs to the part it
//! holds up, or the part it stands on, and is laid by that part's settings.

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, scaled};
use rayon::prelude::*;

use crate::tree::geometry::contains;
use crate::{SupportError, SupportSettings, settings::Style};

/// The parts of an object that agree in their supports' settings.
#[derive(Clone, Debug)]
pub struct PartGroup {
    /// The object's settings with the parts' own over them. Only what the
    /// dense layers are laid by is read: how many, their spacing, their
    /// loop and their filament.
    pub settings: SupportSettings,
    /// What of each layer is these parts', from the bed up.
    pub mask: Vec<Vec<ExPolygon>>,
}

/// The settings the supports as a whole are built by: the object's, with
/// as many dense layers as any of its parts has (`support_shared_config`).
/// The older tree styles go by the object's number for all its parts, as
/// the reference does and says (PrintObject.cpp
/// `has_support_group_interface_layer_override`).
pub(crate) fn shared(object: &SupportSettings, groups: &[PartGroup]) -> SupportSettings {
    if matches!(object.style, Style::OlderTree(_)) {
        return object.clone();
    }
    let most = |of: fn(&SupportSettings) -> usize| {
        (groups.iter().map(|group| of(&group.settings)))
            .max()
            .unwrap_or(0)
            .max(of(object))
    };
    SupportSettings {
        interface_top_layers: most(|own| own.interface_top_layers),
        interface_bottom_layers: most(|own| own.interface_bottom_layers),
        ..object.clone()
    }
}

/// Which parts' settings each spot of a support's dense layers is laid by.
/// The first group is the object's own and has what no other claims.
pub(crate) struct Claims {
    pub settings: Vec<SupportSettings>,
    /// By group and layer; of the first group, all that is others'.
    claims: Vec<Vec<Vec<ExPolygon>>>,
}

impl Claims {
    /// For one group: everything is the object's.
    pub fn whole(settings: &SupportSettings) -> Self {
        Self {
            settings: vec![settings.clone()],
            claims: Vec::new(),
        }
    }

    /// `groups` are the object's own and at least one more, their masks
    /// for the layers as the supports count them, `raft` of them a raft's:
    /// those are the object's.
    pub fn new(groups: &[PartGroup], layer_height: f64, raft: usize) -> Result<Self, SupportError> {
        let (settings, mut masks): (Vec<_>, Vec<_>) = (groups.iter())
            .map(|group| (group.settings.clone(), group.mask.clone()))
            .unzip();
        let object = &settings[0];
        let count = masks.iter().map(Vec::len).max().unwrap_or(0);
        for mask in &mut masks {
            mask.resize(count, Vec::new());
        }
        let flow = object.flow(layer_height, false)?;
        // How far a support's top reaches beyond the part it holds up.
        // Not as the reference, which adds half of
        // `tree_support_branch_diameter` for organic trees too: their
        // branches go by `tree_support_branch_diameter_organic`.
        let gap = object.xy_distance;
        let reach = gap
            + flow.width
            + match object.style {
                Style::Normal => object.base_spacing + flow.spacing,
                Style::Tree | Style::OlderTree(_) => 0.5 * object.tree_branch_diameter,
            };
        // The roof of a tree lies some layers under the part, where the
        // part itself is not: the part counts on those too.
        if object.style.is_tree() {
            let most = shared(object, groups).interface_top_layers;
            let down = most + (object.top_z_distance / layer_height).ceil() as usize + 2;
            for mask in &mut masks {
                *mask = (0..count)
                    .into_par_iter()
                    .map(|layer| {
                        let over: Vec<ExPolygon> = (mask[layer..].iter().take(down + 1))
                            .flatten()
                            .cloned()
                            .collect();
                        edge_clip::union_ex(&over)
                    })
                    .collect::<Result<_, _>>()?;
            }
        }
        for mask in &mut masks {
            mask.iter_mut().take(raft).for_each(Vec::clear);
        }
        let by_layer: Vec<Vec<Vec<ExPolygon>>> = (0..count)
            .into_par_iter()
            .map(|layer| -> Result<Vec<Vec<ExPolygon>>, SupportError> {
                let mut claims = vec![Vec::new(); masks.len()];
                let mut taken: Vec<ExPolygon> = Vec::new();
                for own in 1..masks.len() {
                    let mine = &masks[own][layer];
                    if mine.is_empty() {
                        continue;
                    }
                    let mut claim = edge_clip::offset(mine, scaled(reach), Join::MITER)?;
                    // Not over another's part or the gap beside it, but for
                    // where that gap is over a part of these.
                    let mut others = Vec::new();
                    for other in (0..masks.len()).filter(|other| *other != own) {
                        others.extend(edge_clip::offset(
                            &masks[other][layer],
                            scaled(gap),
                            Join::MITER,
                        )?);
                    }
                    if !others.is_empty() {
                        let others = edge_clip::difference(&edge_clip::union_ex(&others)?, mine)?;
                        claim = edge_clip::difference(&claim, &others)?;
                    }
                    if !taken.is_empty() {
                        claim = edge_clip::difference(&claim, &taken)?;
                    }
                    taken.extend(claim.iter().cloned());
                    claims[own] = claim;
                }
                claims[0] = edge_clip::union_ex(&taken)?;
                Ok(claims)
            })
            .collect::<Result<_, _>>()?;
        let mut claims = vec![Vec::with_capacity(count); masks.len()];
        for layer in by_layer {
            for (own, claim) in claims.iter_mut().zip(layer) {
                own.push(claim);
            }
        }
        Ok(Self { settings, claims })
    }

    /// Whether some parts have settings of their own.
    pub fn split(&self) -> bool {
        self.settings.len() > 1
    }

    /// The filament a tine at `at` under layer `layer` is laid in: that of the
    /// dense layers of the parts whose it is, 0 where that is the object's.
    pub fn filament_at(&self, at: Point2, layer: usize) -> usize {
        let object = &self.settings[0];
        (self.claims.iter().zip(&self.settings).skip(1))
            .rfind(|(claim, _)| (claim.get(layer)).is_some_and(|area| contains(area, at)))
            .map(|(_, own)| own.interface_filament)
            .filter(|own| *own != object.interface_filament)
            .unwrap_or(0)
    }

    /// What of `area`, there for the part's layer `layer`, is `group`'s
    /// (`support_group_piece`).
    pub fn piece(
        &self,
        area: &[ExPolygon],
        layer: usize,
        group: usize,
    ) -> Result<Vec<ExPolygon>, SupportError> {
        if !self.split() {
            return Ok(area.to_vec());
        }
        let claim = (self.claims[group].get(layer)).map_or(&[][..], Vec::as_slice);
        Ok(match (group, claim.is_empty() || area.is_empty()) {
            (0, true) => area.to_vec(),
            (0, false) => edge_clip::difference(area, claim)?,
            (_, true) => Vec::new(),
            (_, false) => edge_clip::intersection(area, claim)?,
        })
    }
}
