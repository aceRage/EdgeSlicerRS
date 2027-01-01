//! Room for each copy's own prime tower when arranging what is printed
//! object by object (`crate::object_towers`; ModelArrange.cpp
//! `reserve_object_prime_tower`): the arranger is given the copy and its
//! tower as one piece.

use std::collections::BTreeSet;

use edge_arrange::Piece;
use edge_config::{Settings, Value};
use edge_geom::{Point2, Polygon, scaled};

use super::super::{Model, ModelObject};
use super::Config;
use crate::Failure;

/// What the towers of a plate's copies are sized by.
pub(super) struct Reserve {
    settings: Settings,
    tower: edge_tower::TowerSettings,
    first_layer_height: f64,
    scrape: f64,
    rod: f64,
    bed: [f64; 4],
}

impl Reserve {
    /// None where the copies get no towers of their own: `printable` is how
    /// many there are, and one alone has the plate's.
    pub(super) fn of(
        config: &Config<'_>,
        bed: &super::Bed,
        by_object: bool,
        printable: usize,
        filaments: &[usize],
    ) -> Result<Option<Self>, Failure> {
        let Some(own) = config.own.filter(|_| by_object && printable > 1) else {
            return Ok(None);
        };
        let mut settings = own.clone();
        // A plate may be printed so where the project is not.
        settings.insert("print_sequence", Value::One("by object".into()));
        if !crate::object_towers::requested(&settings, filaments.len())?
            || crate::object_towers::hindered(&settings)?.is_some()
        {
            return Ok(None);
        }
        let tower = crate::object_towers::settings_for(&settings, 0, filaments)?;
        Ok(Some(Self {
            tower,
            first_layer_height: config.number("initial_layer_print_height"),
            scrape: edge_tower::type1::scrape_reach(&settings)?,
            rod: config.number("extruder_clearance_height_to_rod"),
            bed: [bed.min[0], bed.min[1], bed.max[0], bed.max[1]],
            settings,
        }))
    }

    /// Makes `piece`, a copy of `object`, one with the tower it will have:
    /// where it was dragged to, else in the middle of the right or the back
    /// side, whichever is the smaller; the plan slides it along every side.
    /// One that would not go on the bed with its tower prints without, and
    /// stays as it is.
    pub(super) fn beside(
        &self,
        model: &Model,
        object: &ModelObject,
        piece: &mut Piece,
    ) -> Result<(), Failure> {
        let own = object.settings();
        let text = |key: &str| -> Option<&str> {
            (own.iter().find(|(name, _)| name == key))
                .map(|(_, value)| value.as_str())
                .or_else(|| self.settings.text(key))
        };
        let number =
            |key: &str| text(key).map_or(0.0, |value| value.trim().parse::<f64>().unwrap_or(0.0));
        if matches!(text("object_prime_tower"), Some("0" | "false")) {
            return Ok(());
        }
        let brim = match text("brim_type") {
            Some("no_brim") => 0.0,
            _ => number("brim_width").max(0.0),
        };
        let filaments = filaments(model, object, piece, brim > 0.0);
        if filaments.len() < 2 || piece.outline.points.len() < 3 {
            return Ok(());
        }
        let size = edge_tower::estimated_size(
            &self.settings,
            &self.tower,
            &edge_tower::Ground {
                bed: self.bed,
                nozzles: crate::nozzle_process::rack_sizes(&self.settings, &filaments)?,
                filaments,
                layer_height: Some(number("layer_height"))
                    .filter(|height| *height > 0.0)
                    .unwrap_or(0.2),
                first_layer_height: self.first_layer_height,
                height: piece.height,
                purge_factor: 1.0,
            },
        )?;
        let Some(size) = size else { return Ok(()) };
        let tower = size.outline((0.0, 0.0), 0.0);
        let skirt = match text("skirt_type") {
            Some("perobject") if number("skirt_loops") > 0.0 => {
                number("skirt_distance") + 0.5 * number("skirt_loops")
            }
            _ => 0.0,
        };
        // As the plan keeps, and 1 mm more, so that the side kept here is
        // clear for it too.
        let foot = brim.max(crate::object_towers::support_reach(&text));
        let gap = scaled((self.scrape + 2.0).max(3.0) + foot + skirt + 1.0);
        let (low, high) = reach(&piece.outline);
        let (near, far) = reach(&tower);
        let middle = |low: i64, high: i64| (low + high) / 2;
        let dragged = [
            number("prime_tower_offset_x"),
            number("prime_tower_offset_y"),
        ];
        let mut corners = Vec::new();
        if dragged.iter().any(|by| by.abs() > 1e-4) {
            corners.push(Point2 {
                x: middle(low.x, high.x) + scaled(dragged[0]),
                y: middle(low.y, high.y) + scaled(dragged[1]),
            });
        } else {
            corners.push(Point2 {
                x: high.x + gap - near.x,
                y: middle(low.y, high.y) - middle(near.y, far.y),
            });
            // One that reaches above the rods has it beside it in X: behind
            // it, it would widen the band that keeps the others lower.
            if self.rod <= 0.0 || piece.height <= self.rod {
                corners.push(Point2 {
                    x: middle(low.x, high.x) - middle(near.x, far.x),
                    y: high.y + gap - near.y,
                });
            }
        }
        let mut best: Option<(f64, Polygon)> = None;
        for corner in corners {
            let moved = Polygon {
                points: (tower.points.iter())
                    .map(|p| Point2 {
                        x: p.x + corner.x,
                        y: p.y + corner.y,
                    })
                    .collect(),
            };
            let whole = crate::sequential::unit(piece.outline.clone(), Some(&moved));
            let (low, high) = reach(&whole);
            let (wide, deep) = ((high.x - low.x) as f64, (high.y - low.y) as f64);
            let room = |axis: usize| scaled(self.bed[axis + 2] - self.bed[axis]) as f64;
            if best.as_ref().is_none_or(|(area, _)| wide * deep < *area)
                && wide <= room(0)
                && deep <= room(1)
            {
                best = Some((wide * deep, whole));
            }
        }
        if let Some((_, whole)) = best {
            piece.outline = whole;
        }
        Ok(())
    }
}

/// The filaments a copy of `object` prints in, from 0: those the arranger
/// goes by, what its settings, parts, modifiers and height ranges name, and
/// its brim's (`append_object_plate_filament_ids`).
fn filaments(model: &Model, object: &ModelObject, piece: &Piece, brim: bool) -> Vec<usize> {
    use crate::pipeline::named_filaments;
    let mut found: Vec<usize> = (piece.filaments.iter())
        .filter_map(|filament| usize::try_from(*filament).ok())
        .collect();
    let own = object.settings();
    let features: Vec<(String, String)> = (own.iter())
        .filter(|(key, _)| key != "extruder")
        .cloned()
        .collect();
    found.extend(named_filaments(None, &features));
    if brim {
        let chosen = (own.iter()).filter(|(key, _)| key == "brim_filament_id");
        found.extend(chosen.filter_map(|(_, value)| value.trim().parse::<usize>().ok()));
    }
    for part in object.shape.parts.iter() {
        let own = (part.kept.as_deref()).map_or(Vec::new(), edge_3mf::PartKept::settings);
        found.extend(match part.kind {
            edge_3mf::PartKind::Modifier => named_filaments(part.own_filament, &own),
            edge_3mf::PartKind::Normal => named_filaments(None, &own),
            _ => Vec::new(),
        });
    }
    for range in object.layer_ranges() {
        found.extend(named_filaments(None, &range.settings));
    }
    found.retain(|filament| *filament > 0);
    let loaded: BTreeSet<usize> = model.loaded_of(found).into_iter().collect();
    loaded.into_iter().map(|filament| filament - 1).collect()
}

/// The least and greatest corner of an outline's box.
fn reach(outline: &Polygon) -> (Point2, Point2) {
    let mut points = outline.points.iter();
    let first = points.next().copied().unwrap_or(Point2 { x: 0, y: 0 });
    points.fold((first, first), |(low, high), p| {
        (
            Point2 {
                x: low.x.min(p.x),
                y: low.y.min(p.y),
            },
            Point2 {
                x: high.x.max(p.x),
                y: high.y.max(p.y),
            },
        )
    })
}
