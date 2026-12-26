//! "Split" "By painted colour": a part's painted colours made parts of the
//! object ([`crate::by_colour`]; ColorSplit.cpp `apply_color_split`).

use std::sync::Arc;

use edge_3mf::{ObjectKept, PaintKind, Part, PartKept, PartKind};
use edge_config::Settings;

use super::{Bed, Failure, Model, Shape, fresh, refused};
use crate::by_colour::{self, Depths};

impl Shape {
    /// Whether a part can be split by its colours: a printed one that has
    /// some painted on it.
    pub fn part_is_painted(&self, at: usize) -> bool {
        self.parts.get(at).is_some_and(|part| {
            part.kind == PartKind::Normal
                && part.paint.as_deref().is_some_and(|paint| !paint.is_empty())
        })
    }
}

impl Model {
    /// Splits a printed part by the colours painted on it: each becomes a
    /// part in its filament, "`<name> F<n>`", as deep as `depth` says in mm
    /// (none: as deep as the process lets paint go), and what is left stays
    /// the part. They take its place in the list, the rest first. `global`
    /// are the settings the plate prints with. Gives what a person
    /// should know of how it went.
    pub fn split_by_colour(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        depth: Option<f64>,
        global: &Settings,
    ) -> Result<Vec<String>, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let held = &shape.parts[index];
        if held.kind != PartKind::Normal {
            return Err(refused("Only a printed part can be split by its colours."));
        }
        let paint = held.paint_codes(PaintKind::Color);
        if paint.is_empty() {
            return Err(refused("The part has no painted colours."));
        }

        let of_object = (self.objects[at].kept.as_deref())
            .map(ObjectKept::settings)
            .unwrap_or_default();
        let of_part = held.settings();
        let pairs = of_object.iter().chain(&of_part);
        let settings = crate::regions::laid_over(global, pairs.map(|(key, value)| (key, value)));
        let filaments = crate::mixed::numbers(global);
        let mut laid: Vec<usize> = (held.paint.iter().flat_map(|facets| facets.iter()))
            .map(|facet| usize::from(facet.filament))
            .filter(|filament| (1..=filaments).contains(filament))
            .collect();
        laid.push(held.filament);
        laid.sort_unstable();
        laid.dedup();
        let depths = Depths::of(&settings, &laid, depth)?;

        let copies: Vec<_> = (self.objects[at].copies.iter())
            .map(|copy| held.transform.then(&copy.local))
            .collect();
        let placed = copies.first().unwrap_or(&held.transform);
        let mut split = by_colour::split(&held.mesh, &paint, placed, depths, filaments)?;
        let mut notes = std::mem::take(&mut split.notes);
        if split.pieces.is_empty() {
            notes.insert(
                0,
                "Nothing painted on the part can be made solid.".to_owned(),
            );
            return Err(refused(notes.join("\n")));
        }
        if !(copies.iter()).all(|copy| by_colour::stand_alike(copy, placed)) {
            notes.push(
                "The copies are tilted or scaled differently: the depth is right for the first one."
                    .to_owned(),
            );
        }
        let others = [PaintKind::Supports, PaintKind::Seam, PaintKind::FuzzySkin]
            .into_iter()
            .chain((0..PaintKind::TEXTURES as u8).map(PaintKind::Texture))
            .any(|kind| !held.paint_codes(kind).is_empty());
        if others || held.airbrush().is_some() {
            notes.push(
                "What else was painted on the part (supports, seams, fuzzy skin, texture or airbrush) is gone."
                    .to_owned(),
            );
        }

        let bounded = depths.is_bounded();
        let flag = |key: &str| -> Result<bool, Failure> { Ok(settings.flag(key)?.unwrap_or(true)) };
        // Only the walls change colour, as when the painted part is sliced.
        let keeps_infill = bounded && !flag("paint_infill_override")?;
        let shells_apart = bounded && flag("paint_depth_solid_interfaces")?;

        let name = (held.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.name_of(at));
        let piece = |name: String, mesh| Part {
            name: Some(name),
            mesh: Arc::new(mesh),
            paint: None,
            seam: None,
            kept: held.kept.as_deref().map(|kept| Arc::new(kept.piece())),
            text: None,
            svg: None,
            decoration: false,
            ..held.clone()
        };
        let mut pieces = Vec::new();
        pieces.extend(split.body.map(|mesh| piece(name.clone(), mesh)));
        for (filament, mesh) in split.pieces {
            let mut part = piece(format!("{name} F{filament}"), mesh);
            part.filament = usize::from(filament);
            part.own_filament = Some(part.filament);
            if keeps_infill {
                let kept = part.kept.as_deref().cloned();
                let kept = kept.unwrap_or_else(PartKept::made_here);
                let base = held.filament.max(1).to_string();
                part.kept = Some(Arc::new(
                    kept.with_own_setting("sparse_infill_filament", Some(&base)),
                ));
            }
            pieces.push(part);
        }

        self.settle(bed);
        let mut list = shape.parts.clone();
        let mut ids = shape.ids.clone();
        let count = pieces.len();
        list.splice(index..=index, pieces);
        ids.splice(index..=index, (0..count).map(|_| fresh()));
        if shells_apart {
            let kept = self.object_kept(at);
            self.objects[at].kept = Some(Arc::new(
                kept.with_own_setting("interface_shells", Some("1")),
            ));
        }
        self.last_part_to_object(at, &mut list);
        self.reshape(bed, at, list, ids);
        Ok(notes)
    }
}
