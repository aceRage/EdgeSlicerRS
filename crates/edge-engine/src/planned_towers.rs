//! Where the copies' own prime towers will stand, before anything is
//! sliced, for the plate they are drawn on (PartPlate.cpp
//! `update_object_tower_previews`, GLCanvas3D.cpp `reload_scene`).

use crate::object_towers::Wish;
use crate::pipeline::{as_copies, printing, tower_wish, wall_filaments};
use crate::{Failure, Job};

/// A copy's own prime tower as planned. The slice sees to supports and
/// rafts, and places a tower that would stand in its own object's anew.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedTower {
    /// The copy: its object's place in the project and its own in that.
    pub object: usize,
    pub copy: usize,
    /// The tower's front left corner on the plate, in mm: where it will
    /// stand, or where it was dragged to when it can't stand there.
    pub corner: [f64; 2],
    /// Whether that place is not clear, so that it will not stand there.
    pub rejected: bool,
    /// The corners of its walls and of the ground with its brim, on the
    /// plate, and how high it is, in mm.
    pub walls: Vec<[f64; 2]>,
    pub ground: Vec<[f64; 2]>,
    pub height: f64,
    /// The middle of the copy's box on the plate, which
    /// `prime_tower_offset_x` and `_y` are measured from.
    pub middle: [f64; 2],
}

/// The towers of a plate's copies, in the project's order; none where the
/// plate is not printed so.
pub fn planned_towers(job: Job) -> Result<Vec<PlannedTower>, Failure> {
    let settings = &job.settings;
    let loaded = &job.loaded;
    let layer_height = job.layer_height.0;
    let first_layer_height = job.first_layer_height.0;
    let mut copies_at: Vec<usize> = (0..loaded.labels.len().min(loaded.objects.len())).collect();
    if copies_at.len() < 2 {
        return Ok(Vec::new());
    }
    copies_at.sort_by_key(|at| (loaded.labels[*at].object, loaded.labels[*at].copy));
    let on_plate = || {
        let mut used: Vec<usize> =
            (printing(settings, &loaded.own, &loaded.bodies, &loaded.painted).iter())
                .flat_map(|one| one.filaments.iter().copied())
                .collect();
        used.sort_unstable();
        used.dedup();
        crate::nozzle_process::OnPlate {
            used,
            walls: wall_filaments(settings, &loaded.own, &loaded.bodies, &loaded.painted),
        }
    };
    let used = on_plate().used;
    if !crate::object_towers::requested(settings, used.len())?
        || crate::object_towers::hindered(settings)?.is_some()
    {
        return Ok(Vec::new());
    }
    let mut beside = settings.clone();
    crate::layering::settle_support_heights(&mut beside, used.len(), copies_at.len())?;
    let lifts: Vec<f64> = (0..loaded.objects.len())
        .map(|at| {
            let own = loaded.own.iter().find(|own| own.object == at);
            crate::layering::lift_of(&beside, &on_plate, own, layer_height, first_layer_height)
        })
        .collect::<Result<_, _>>()?;
    let copies = as_copies(
        &copies_at,
        &loaded.labels,
        &loaded.objects,
        &lifts,
        &loaded.middles,
        1.0,
    );
    let wishes: Vec<Wish> = (copies_at.iter())
        .map(|at| {
            tower_wish(
                settings,
                &loaded.own,
                &loaded.bodies,
                &loaded.painted,
                *at,
                layer_height,
            )
        })
        .collect();
    let tower = crate::object_towers::settings_for(settings, loaded.plate, &used)?;
    let plan = crate::object_towers::plan(settings, &tower, &copies, &wishes, first_layer_height)?;
    Ok((plan.towers.into_iter())
        .filter_map(|placed| {
            let corner = placed.asked.or(placed.at)?;
            let at = (corner[0], corner[1]);
            let mm = |outline: edge_geom::Polygon| -> Vec<[f64; 2]> {
                (outline.points.iter())
                    .map(|p| [edge_geom::unscaled(p.x), edge_geom::unscaled(p.y)])
                    .collect()
            };
            let label = &loaded.labels[copies_at[placed.copy]];
            Some(PlannedTower {
                object: label.object,
                copy: label.copy,
                corner,
                rejected: placed.asked.is_some(),
                walls: mm(placed.size.outline(at, -placed.size.brim)),
                ground: mm(placed.size.outline(at, 0.0)),
                height: placed.height,
                middle: placed.middle,
            })
        })
        .collect())
}
