//! Bambu's prime tower (the reference's Type 1, WipeTower.cpp): planned and
//! laid by edge-tower's `type1`, and handed to the writer as the visits its
//! writer wrote ([`edge_gcode::TowerVisit`]), with the tower's lines for
//! everything else that looks at the tower (the toolhead clearance, the
//! preview, the tower's ground).

use edge_config::Settings;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_gcode::TowerVisit;
use edge_geom::{Point2, Polygon};
use edge_tower::{Block, Change, Stand, Tower, TowerLayer, TowerSettings, type1};

use crate::nozzle_process::Laying;
use crate::{Failure, Names};

/// The tower planned and laid: its layers, as the other towers give
/// them, and each layer's visits in the order they are made.
pub(crate) struct Laid {
    pub tower: Tower,
    pub visits: Vec<Vec<TowerVisit>>,
}

/// The tower in slabs of a plate printed in layers of `layer_height`:
/// `laying` is what each filament's nozzle lays as one, and `beside` whether
/// anything else prints on its first layer (Print.cpp `_make_wipe_tower`).
pub(crate) fn slabs(laying: &[Laying], layer_height: f64, beside: bool) -> type1::Slabs {
    type1::Slabs {
        grid: layer_height as f32,
        foundation: beside,
        ladders: (laying.iter())
            .map(|own| type1::Ladder {
                min: own.range.min as f32,
                max: own.range.max as f32,
                band: own.size.max(1),
            })
            .collect(),
    }
}

/// Whether each nozzle lays the tower in slabs of its own: not where it is
/// laid on every layer for the photos of a smooth timelapse, nor where the
/// layers with no change are left out ("No sparse layers"). There every
/// nozzle lays the plate's layers, at its own widths (WipeTower.cpp
/// `merged_fill_active`).
pub(crate) fn merges(settings: &Settings) -> bool {
    settings.text("timelapse_type") != Some("1")
        && settings.flag("wipe_tower_no_sparse_layers").ok().flatten() != Some(true)
}

/// Refuses by its name what the tower is not laid right with in slabs:
/// `tools` are the filaments (from 1) that print.
pub(crate) fn check_slabs(
    settings: &Settings,
    laying: &[Laying],
    tools: &[usize],
    layer_height: f64,
    names: Names,
) -> Result<(), Failure> {
    let all: Vec<usize> = (1..=laying.len()).collect();
    let types = settings.texts("filament_type").unwrap_or_default();
    let soft = |tool: &usize| {
        (tool.checked_sub(1).and_then(|at| types.get(at))).is_some_and(|kind| kind.contains("TPU"))
    };
    if !merges(settings) || !tools.iter().any(soft) {
        return Ok(());
    }
    Err(crate::nozzle_process::not_with_slabs(
        laying,
        &all,
        layer_height,
        "a Bambu Lab prime tower for a TPU filament",
        names,
    ))
}

/// The lines a visit lays, in mm on the bed: every extruding move of its
/// text, an arc by its ends. With `by_tags` they are as wide and high as the
/// text says, for a tower in slabs, else as `flow` is.
fn lines_of(gcode: &str, origin: [f64; 2], flow: Flow, by_tags: bool) -> Vec<ExtrusionPath> {
    let word = |line: &str, letter: char| -> Option<f64> {
        line.split_whitespace()
            .skip(1)
            .find_map(|w| w.strip_prefix(letter).and_then(|n| n.parse().ok()))
    };
    let mut paths: Vec<ExtrusionPath> = Vec::new();
    let mut at: Option<(f64, f64)> = None;
    let mut run: Vec<Point2> = Vec::new();
    let point = |(x, y): (f64, f64)| Point2::from_mm(x + origin[0], y + origin[1]);
    let (mut flow, mut width) = (flow, flow.width);
    let close = |run: &mut Vec<Point2>, paths: &mut Vec<ExtrusionPath>, flow: Flow| {
        if run.len() >= 2 {
            paths.push(ExtrusionPath {
                points: std::mem::take(run),
                role: Role::PrimeTower,
                flow,
                in_turn: false,
                part: 0,
            });
        }
        run.clear();
    };
    for line in gcode.lines() {
        let tag = |name: &str| -> Option<f64> {
            let value = line.strip_prefix(name).filter(|_| by_tags)?;
            value.trim().parse().ok().filter(|value| *value > 0.0)
        };
        let new_width = tag("; LINE_WIDTH: ");
        let new_height = tag("; LAYER_HEIGHT: ");
        if new_width.is_some() || new_height.is_some() {
            close(&mut run, &mut paths, flow);
            width = new_width.unwrap_or(width);
            let height = new_height.unwrap_or(flow.height);
            flow = Flow::new(width, height, flow.nozzle_diameter).unwrap_or(flow);
        }
        let code = line.split(';').next().unwrap_or("").trim();
        if !(code.starts_with("G1 ") || code.starts_with("G2 ") || code.starts_with("G3 ")) {
            if line == "[change_filament_gcode]" {
                close(&mut run, &mut paths, flow);
                at = None;
            }
            continue;
        }
        let (x, y) = (word(code, 'X'), word(code, 'Y'));
        if x.is_none() && y.is_none() {
            continue;
        }
        let here = at.unwrap_or((0.0, 0.0));
        let to = (x.unwrap_or(here.0), y.unwrap_or(here.1));
        if word(code, 'E').is_some_and(|e| e > 0.0) {
            if run.is_empty()
                && let Some(from) = at
            {
                run.push(point(from));
            }
            run.push(point(to));
        } else {
            close(&mut run, &mut paths, flow);
        }
        at = Some(to);
    }
    close(&mut run, &mut paths, flow);
    paths
}

/// Plans and lays Bambu's tower for the print's tool changes, `changes`
/// on each layer (the pipeline's), whose tops are `tops`; `stands` says
/// which of them the tower has layers of its own for, and which join the
/// one below ([`Stand`]). `in_hand` is the filament in hand as the tower is
/// come to on each layer, where it was changed since away from the tower. `start_tool` is the filament the print starts with.
/// `nozzles` is the plate's filament grouping on a printer of two nozzles
/// (the H2D): which nozzle each filament prints from, so that a change
/// onto the other one rams the outgoing filament on the tower first.
/// `flush`, with `flush_into_prime_tower`, is what each layer's changes from
/// one filament to another flush, in mm³, which the tower then takes
/// (Print.cpp `_make_wipe_tower`, `plan_toolchange_flush`). With `slabs`
/// each nozzle lays it in slabs of its own (`set_multi_diameter_print`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan(
    settings: &Settings,
    plate: usize,
    tower_settings: &TowerSettings,
    changes: &[Vec<Change>],
    in_hand: &[Option<usize>],
    tops: &[f64],
    stands: &[Stand],
    start_tool: usize,
    nozzles: Option<&edge_gcode::NozzleMap>,
    flush: Option<&[Vec<f32>]>,
    slabs: Option<type1::Slabs>,
) -> Result<Laid, Failure> {
    let count = changes.len();
    let mut tower = Tower {
        corners: None,
        run_ins: Vec::new(),
        layers: vec![TowerLayer::default(); count],
        footprint: None,
        outline: None,
        envelope: None,
        mesh_bottom: None,
        body: None,
        banded: false,
        timed: tower_settings.time_loops.is_some(),
        primed: Vec::new(),
    };
    let mut visits = vec![Vec::new(); count];
    if !tower_settings.idle && changes.iter().all(Vec::is_empty) {
        return Ok(Laid { tower, visits });
    }
    let mut t1 = type1::Settings::from_settings(settings, plate)?;
    t1.slabs = slabs;
    // Its loops for the time they take, where one filament prints.
    t1.time_loops = tower_settings.time_loops;
    // Where the pipeline put the tower (moved onto the bed when its
    // place no longer fits it).
    t1.x = tower_settings.x as f32;
    t1.y = tower_settings.y as f32;
    // Its speeds are the ones the first filament's nozzle prints with
    // (WipeTower.cpp's constructor, `initial_tool`).
    let own = edge_config::variants::process_for(settings, start_tool);
    let started = type1::Settings::from_settings(&own, plate)?;
    t1.first_layer_speed = started.first_layer_speed;
    t1.travel_speed = started.travel_speed;
    // Each filament at the size of nozzle it prints with: a toolhead's own,
    // or the rack size it is pinned to (`crate::rack`).
    let sizes: Vec<f32> = (crate::nozzle_process::filament_sizes(settings)?)
        .unwrap_or_default()
        .into_iter()
        .map(|size| size as f32)
        .collect();
    // The grouping's nozzles, over the project's `filament_map` (Print.cpp
    // sets the map from the grouping before the tower).
    let extruders: Vec<usize> = (t1.filaments.iter().enumerate())
        .map(|(filament, own)| nozzles.map_or(own.extruder, |map| map.extruder(filament)))
        .collect();
    if nozzles.is_some() || !sizes.is_empty() {
        t1.map_nozzles(&extruders, &sizes);
    }
    // Print.cpp `_make_wipe_tower` (Bambu Studio's `is_need_ramming`): a
    // change between filaments on different nozzles of a Bambu Lab
    // printer rams the outgoing one first; a different extruder rams
    // `filament_change_length`, another hotend of one extruder `_nc`.
    let nozzle_change = |old: usize, new: usize| -> Option<type1::NozzleChange> {
        let map = nozzles?;
        if !t1.bambu {
            return None;
        }
        let nozzle = |filament: usize| map.nozzles.get(filament).copied().unwrap_or(-1);
        let (old_nozzle, new_nozzle) = (nozzle(old), nozzle(new));
        if old_nozzle < 0 || new_nozzle < 0 || old_nozzle == new_nozzle {
            return None;
        }
        Some(type1::NozzleChange {
            extruder_change: t1.hotend_as_extruder || map.extruder(old) != map.extruder(new),
            old_nozzle,
            new_nozzle,
            old_extruder: map.extruder(old),
        })
    };
    // The tower's layers: the print's that make each up, the first of them
    // at its height.
    let members = edge_tower::members(stands);
    let mut below = 0.0;
    let heights: Vec<f64> = (members.iter())
        .map(|on| {
            let height = tops[on[0]] - below;
            below = tops[on[0]];
            height
        })
        .collect();
    let input: Vec<type1::LayerIn> = (members.iter().zip(&heights))
        .map(|(on, height)| type1::LayerIn {
            z: tops[on[0]] as f32,
            height: *height as f32,
            in_hand: in_hand.get(on[0]).copied().flatten(),
            changes: (on.iter())
                .flat_map(|index| {
                    (changes[*index].iter())
                        .filter_map(|change| Some((change.old?, change.filament)))
                        .enumerate()
                        .map(|(nth, (old, new))| type1::ChangeIn {
                            old,
                            new,
                            purge_volume: 0.0,
                            tower_flush: (flush.and_then(|all| all.get(*index)?.get(nth).copied()))
                                .unwrap_or(0.0),
                            nozzle_change: nozzle_change(old, new),
                        })
                })
                .collect(),
        })
        .collect();
    let planned = type1::plan(&t1, &input, start_tool)?;
    let laid = type1::lay(&planned, &t1)?;
    let origin = [f64::from(planned.origin.0), f64::from(planned.origin.1)];
    let bed =
        |p: (f32, f32)| Point2::from_mm(f64::from(p.0) + origin[0], f64::from(p.1) + origin[1]);
    // Where a change G-code takes the head beside the tower on its way back
    // (GCode.cpp `bambu_wipe_avoid_pos_x` on `bambu_wipe_tower_plate_bbx`):
    // 3 mm right of the tower's first layer, brim included, else 3 mm left
    // of it, within X 100 to 250 (Bambu's numbers for its 350 mm beds),
    // else X 110.
    let (x, y) = (f64::from(t1.x), f64::from(t1.y));
    let stands: Vec<(f64, f64)> = (planned.mesh_bottom()?.into_iter())
        .map(|(along, up)| (x + along, y + up))
        .collect();
    tower.mesh_bottom = Some(stands.iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[a, b, c, d], (x, y)| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)],
    ));
    // The skirt and the first layer's hull go round the same.
    tower.corners = Some(Polygon {
        points: (stands.iter())
            .map(|(x, y)| Point2::from_mm(*x, *y))
            .collect(),
    });
    // The brim as laid, whole loops and half a spacing, or the room of the
    // run-ins from outside, if more (`get_brim_width`).
    let brim = f64::from(planned.laid_brim());
    let wipe_avoid_x = {
        let (width, _) = planned.footprint();
        let right = origin[0] + f64::from(width) + brim + 3.0;
        let left = origin[0] - brim - 3.0;
        if right > 100.0 && right < 250.0 {
            right
        } else if left > 100.0 && left < 250.0 {
            left
        } else {
            110.0
        }
    };
    let mut stacked = 0.0;
    // The top of the tower's first layer, where it is lower than the print.
    let mut base = None;
    for (index, layer) in laid.iter().enumerate() {
        let on = &members[index];
        if planned.laid(index) || !planned.skip_sparse {
            stacked += heights[index];
        }
        // It is planned whole all the same, and what is left out is not
        // written (GCode.cpp `wipe_tower_layer_is_sparse`).
        if !planned.laid(index) {
            continue;
        }
        for (nth, member) in on.iter().enumerate() {
            let out = &mut tower.layers[*member];
            out.z = if planned.skip_sparse {
                Some(stacked)
            } else {
                (nth > 0).then_some(tops[on[0]])
            };
            out.first_speed = if index == planned.first_layer {
                usize::MAX
            } else {
                0
            };
        }
        // Whose each change is; with none, the last lays what there is
        // (`wipe_tower_layer_ends`).
        let mut changing = (on.iter()).flat_map(|member| {
            let own = changes[*member]
                .iter()
                .filter(|change| change.old.is_some());
            own.map(move |_| *member)
        });
        let rest = if (on.iter()).all(|member| changes[*member].is_empty()) {
            on[on.len() - 1]
        } else {
            on[0]
        };
        // A run of layers with no tool change laid as one is as thick as
        // they are together.
        let height = match t1.combine_sparse || planned.merged.active {
            true => {
                let own = planned.layers[index].height;
                f64::from(planned.merged.layer_height(index, own))
            }
            false => heights[index],
        };
        let flow = Flow::new(
            f64::from(planned.line_width),
            height,
            f64::from(t1.nozzle_diameter),
        )?;
        // The ramming before a change onto another nozzle, at its own
        // width.
        let ramming_flow = Flow::new(
            f64::from(planned.nozzle_change_width),
            height,
            f64::from(t1.nozzle_diameter),
        )?;
        let base = *base.get_or_insert(stacked);
        for visit in layer {
            // On a tower laid lower than the print the scrape goes down as
            // far below its top, and stays as far above its first layer
            // (GCode.cpp `append_tcr`).
            let scrape = visit.scrape.map(|scrape| {
                if planned.skip_sparse {
                    let low = stacked - f64::from(scrape.depth);
                    [low.max(base + f64::from(scrape.above_base)), stacked]
                } else {
                    [f64::from(scrape.low), f64::from(visit.print_z)]
                }
            });
            let member = if visit.is_tool_change {
                changing.next().unwrap_or(rest)
            } else {
                rest
            };
            let out = &mut tower.layers[member];
            let mut lines = visit
                .nozzle_change
                .as_ref()
                .map(|ramming| {
                    // From where it starts, which its text does not say.
                    let from = format!(
                        "G1 X{} Y{}\n{}",
                        ramming.start_pos.0, ramming.start_pos.1, ramming.gcode
                    );
                    lines_of(&from, origin, ramming_flow, t1.slabs.is_some())
                })
                .unwrap_or_default();
            lines.extend(lines_of(&visit.gcode, origin, flow, t1.slabs.is_some()));
            if visit.is_tool_change {
                out.changes.push(Block {
                    lines,
                    ..Block::default()
                });
            } else {
                out.finish.extend(lines);
            }
            visits[member].push(TowerVisit {
                gcode: visit.gcode.clone(),
                origin,
                start: bed(visit.start_pos),
                change_start: bed(visit.tool_change_start_pos),
                change_start_mm: [
                    f64::from(visit.tool_change_start_pos.0 + planned.origin.0),
                    f64::from(visit.tool_change_start_pos.1 + planned.origin.1),
                ],
                end: bed(visit.end_pos),
                wipe_path: visit.wipe_path.iter().map(|p| bed(*p)).collect(),
                flow: f64::from(visit.flow),
                finish_first: visit.is_finish_first,
                tool_change: visit.is_tool_change,
                flush: None,
                chute: (flush.is_some() && visit.is_tool_change)
                    .then(|| f64::from(visit.purge_volume)),
                reheats_after_cooling: visit.reheats_after_cooling,
                is_contact: visit.is_contact,
                wipe_avoid_x,
                scrape,
                primed: f64::from(visit.primed),
                run_in: visit.run_in.map(|run_in| edge_gcode::TowerRunIn {
                    start: bed(run_in.start),
                    end: [f64::from(run_in.end.0), f64::from(run_in.end.1)],
                    filament: f64::from(run_in.e),
                }),
                nozzle_change: visit.nozzle_change.as_ref().map(|ramming| {
                    edge_gcode::TowerRamming {
                        gcode: ramming.gcode.clone(),
                        start: bed(ramming.start_pos),
                        end: bed(ramming.end_pos),
                        wipe_path: ramming.wipe_path.iter().map(|p| bed(*p)).collect(),
                        cools: ramming.cools,
                    }
                }),
            });
        }
    }
    // The ground it takes: its first layer's lines, out to their edges. In
    // slabs the wall on the bed may be drawn on a layer above.
    let on_bed = planned.first_layer..=planned.base_wall().unwrap_or(planned.first_layer);
    let half = planned.wall_widths.get(*on_bed.end()).copied();
    let half = f64::from(half.unwrap_or(planned.line_width)) / 2.0;
    let first = (on_bed.filter_map(|index| members.get(index)).flatten())
        .map(|member| &tower.layers[*member]);
    tower.footprint = first
        .flat_map(|layer| {
            (layer.finish.iter()).chain(layer.changes.iter().flat_map(|block| &block.lines))
        })
        .flat_map(|path| &path.points)
        .map(|p| (edge_geom::unscaled(p.x), edge_geom::unscaled(p.y)))
        .fold(None, |ground: Option<[f64; 4]>, (x, y)| {
            Some(match ground {
                None => [x, y, x, y],
                Some([a, b, c, d]) => [a.min(x), b.min(y), c.max(x), d.max(y)],
            })
        })
        .map(|[a, b, c, d]| [a - half, b - half, c + half, d + half]);
    // Where the nozzle goes down beside it further out than its brim is.
    let brim = f64::from(planned.brim_loops_width());
    let reach = (t1.side_scrape).map_or(0.0, |scrape| f64::from(scrape.reach()));
    let reach = reach.max(f64::from(planned.run_in_room));
    if reach > brim
        && planned.layers.iter().any(|layer| !layer.changes.is_empty())
        && let Some([a, b, c, d]) = tower.footprint
    {
        let by = reach - brim;
        let ring = [
            (a - by, b - by),
            (c + by, b - by),
            (c + by, d + by),
            (a - by, d + by),
        ];
        tower.run_ins.push(edge_geom::Polygon {
            points: ring.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
        });
    }
    Ok(Laid { tower, visits })
}
