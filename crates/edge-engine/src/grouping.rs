//! Which nozzle each filament prints from on a printer of two nozzles of
//! different kinds (the Bambu Lab H2D) or with a nozzle rack (the H2C:
//! one nozzle on the left, six on the right; the H3C and P3C: one extruder,
//! whose rack hotends each keep a filament), worked out from a plate's settings
//! and the filaments each layer prints (ToolOrdering.cpp
//! `reorder_extruders_for_minimum_flush_volume`,
//! `get_recommended_filament_maps`, `build_filament_group_context`;
//! the grouping itself is `edge-group`'s).
//!
//! Refused here, where the reference would group differently from what is
//! ported: rack hotends taken as extruders on a printer of several, what
//! `crate::rack` refuses of racks set by hand and pins,
//! and a flush matrix of a
//! length the grouping cannot read (see `edge_group::prepare_flush_matrices`).
//! What lies where one nozzle does not reach is `crate::reach`'s.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::{Settings, reference_defaults};
use edge_group::{
    ChangeTimes, FlushMatrix, Input, Machine, Mode, NozzleInfo, Usage, VolumeType, nozzle_list,
    other_layers_sequences, prepare_flush_matrices, whole_manual_map,
};

use edge_gcode::NozzleMap;

use crate::Failure;

/// What the grouping worked out for a plate, and what it went by.
#[derive(Clone, Debug)]
pub struct Grouped {
    pub machine: Machine,
    pub input: Input,
    /// The answer: none where there was nothing to group.
    pub grouping: Option<edge_group::Grouping>,
    /// Each layer's filaments, from 0, in the order the layer prints them;
    /// with `preload_all_filaments`, the first layer loads every other
    /// filament ahead of its own (ToolOrdering.cpp
    /// `apply_preload_all_filaments`), as the slice does.
    pub orders: Vec<Vec<u32>>,
}

/// The project's settings over the reference's defaults, for the keys the
/// grouping reads.
fn merged(settings: &Settings) -> Settings {
    let mut merged = reference_defaults().clone();
    merged.overlay(settings);
    merged
}

fn numbers(settings: &Settings, key: &str) -> Result<Vec<f64>, Failure> {
    Ok((settings.floats(key)?.unwrap_or_default().into_iter())
        .map(|value| value.unwrap_or(0.0))
        .collect())
}

/// A nozzle diameter as the reference writes it for the grouping
/// (PrintConfig.cpp `format_diameter_to_str`): two decimals, trailing
/// zeros and point dropped.
fn diameter_text(diameter: f64) -> String {
    let text = format!("{diameter:.2}");
    let text = text.trim_end_matches('0');
    text.trim_end_matches('.').to_owned()
}

fn volume_type(name: &str) -> Result<VolumeType, Failure> {
    VolumeType::from_name(name.trim()).ok_or_else(|| {
        format!("nozzle_volume_type \"{name}\": not a nozzle kind the grouping knows").into()
    })
}

/// The printer, as the grouping sees it: one nozzle to each extruder
/// (ToolOrdering.cpp `build_nozzle_groups` and MultiNozzleUtils.cpp
/// `build_nozzle_list`), the main extruder, and how many filaments each
/// extruder takes before a grouping is the worse for it.
fn machine(settings: &Settings) -> Result<Machine, Failure> {
    let diameters = numbers(settings, "nozzle_diameter")?;
    let extruders = diameters.len();
    // Two nozzles of different sizes print each with a process of its own
    // size (`crate::nozzle_process`), which needs the filament map before
    // the walls are laid: only a map set by hand comes this far
    // (`nozzle_process::fill` refuses the others).
    let counts = numbers(settings, "extruder_max_nozzle_count")?;
    let count_of = |extruder: usize| counts.get(extruder).map_or(1, |c| (*c as i32).max(1));
    // Rack hotends taken one by one as extruders (Bambu Studio 2.9.1
    // `handle_hotend_as_extruder`; PrintConfig.cpp `hotend_as_extruder`
    // also says so of one extruder with a rack), the H3C and P3C: every
    // filament keeps a hotend of the one extruder's rack.
    if extruders != 1 && settings.flag("handle_hotend_as_extruder")? == Some(true) {
        return Err(
            "handle_hotend_as_extruder: a printer of several extruders whose rack hotends count \
             as extruders is not done yet; no G-code was written"
                .into(),
        );
    }
    // A nozzle rack (the H2C's right extruder, `extruder_max_nozzle_count`
    // above one): its nozzles as the project, the printer or the machine
    // names them (`crate::rack`), each a place a filament can be grouped
    // onto.
    let multi_nozzle = counts.iter().any(|count| *count > 1.0);
    let racks = crate::rack::racks(settings);
    let kinds = settings.texts("nozzle_volume_type").unwrap_or_default();
    let stats = settings.texts("extruder_nozzle_stats").unwrap_or_default();
    let mut groups = Vec::new();
    for (extruder, diameter) in diameters.iter().enumerate() {
        // A missing entry is a Standard nozzle (`nozzle_volume_type_at`).
        let kind = match kinds.get(extruder) {
            Some(name) => volume_type(name)?,
            None => VolumeType::STANDARD,
        };
        let text = diameter_text(*diameter);
        let e = extruder as i32;
        if kind == VolumeType::HYBRID
            && count_of(extruder) > 1
            && racks.get(extruder).is_none_or(Vec::is_empty)
        {
            return Err(format!(
                "a nozzle rack of mixed kinds (extruder {}, nozzle_volume_type Hybrid) whose \
                 places are not named: say what each place holds \
                 (extruder_rack_nozzle_override); no G-code was written",
                extruder + 1
            )
            .into());
        }
        // ToolSlots.cpp `rack_nozzle_groups`: an extruder with a rack has
        // one group of each size and kind of its rack's nozzles, in rack
        // order.
        if let Some(rack) = racks.get(extruder).filter(|rack| !rack.is_empty()) {
            let mut own: Vec<(String, VolumeType, i32, i32)> = Vec::new();
            for nozzle in rack {
                let size = diameter_text(nozzle.diameter);
                match (own.iter_mut()).find(|own| own.0 == size && own.1 == nozzle.kind) {
                    Some(group) => group.3 += 1,
                    None => own.push((size, nozzle.kind, e, 1)),
                }
            }
            groups.append(&mut own);
            continue;
        }
        // "Kind#count|Kind#count" (PrintConfig.cpp `get_extruder_nozzle_stats`).
        let mut stat: BTreeMap<VolumeType, i32> = BTreeMap::new();
        for entry in stats.get(extruder).map_or("", String::as_str).split('|') {
            let mut parts = entry.split('#');
            if let (Some(name), Some(count)) = (parts.next(), parts.next()) {
                let kind = VolumeType::from_name(name).unwrap_or(VolumeType::STANDARD);
                *stat.entry(kind).or_default() += count.trim().parse::<i32>().unwrap_or(0);
            }
        }
        if stat.is_empty() {
            groups.push((text, kind, e, 1));
        } else if kind == VolumeType::HYBRID {
            for (kind, count) in stat {
                groups.push((text.clone(), kind, e, count));
            }
        } else {
            groups.push((text, kind, e, stat.get(&kind).copied().unwrap_or(0)));
        }
    }
    // A printer with a rack numbers its nozzles by physical slot
    // (ToolSlots.cpp `grouping_nozzle_list`): an extruder's rack in rack
    // order, any other extruder's nozzles sorted (`build_nozzle_list`),
    // extruder 0 first; the numbers reach the G-code (`filament_nozzle_map`)
    // and the printer checks the hotend in that slot. Without a rack the
    // sorted list, as before.
    let nozzles = if racks.iter().all(Vec::is_empty) {
        nozzle_list(&groups)
    } else {
        let mut list = Vec::new();
        for extruder in 0..extruders {
            let own: Vec<NozzleInfo> = match racks.get(extruder).filter(|rack| !rack.is_empty()) {
                Some(rack) => (rack.iter())
                    .map(|nozzle| NozzleInfo {
                        diameter: diameter_text(nozzle.diameter),
                        volume_type: nozzle.kind,
                        extruder_id: extruder as i32,
                        group_id: 0,
                    })
                    .collect(),
                None => nozzle_list(
                    &(groups.iter())
                        .filter(|group| group.2 == extruder as i32)
                        .cloned()
                        .collect::<Vec<_>>(),
                ),
            };
            for mut nozzle in own {
                nozzle.group_id = list.len() as i32;
                list.push(nozzle);
            }
        }
        list
    };
    let one_each = (0..extruders).all(|extruder| {
        let on = nozzles
            .iter()
            .filter(|n| n.extruder_id == extruder as i32)
            .count();
        on == 1
            || racks
                .get(extruder)
                .is_some_and(|rack| on == rack.len() && on > 0)
    });
    if nozzles.is_empty() || !one_each {
        return Err(format!(
            "extruder_nozzle_stats {stats:?}: an extruder of other than one nozzle; grouping \
             filaments onto such nozzles is not done yet; no G-code was written"
        )
        .into());
    }
    let filaments = filament_count(settings) as i32;
    // The spools each extruder is fed from come from the printer, and the
    // command line has none to ask: one each (FilamentGroupUtils.cpp
    // `calc_max_group_size`), every filament with a filament switcher.
    let mut max_group_size = vec![1; 2];
    if settings.flag("has_filament_switcher")? == Some(true) {
        for size in &mut max_group_size {
            *size = (*size).max(filaments);
        }
    }
    let closed = (nozzles.iter().enumerate())
        .filter(|(_, nozzle)| {
            let extruder = nozzle.extruder_id.max(0) as usize;
            racks.get(extruder).is_some_and(|rack| !rack.is_empty())
                && crate::rack::closed(settings, extruder, nozzle.volume_type)
        })
        .map(|(place, _)| place)
        .collect();
    Ok(Machine {
        extruders,
        nozzles,
        closed,
        master_extruder: settings.integer("master_extruder_id")?.unwrap_or(1) as i32 - 1,
        max_group_size,
        // ToolOrdering.cpp `build_filament_group_context`.
        prefer_non_model: (0..extruders)
            .map(|at| {
                let texts = |key: &str| settings.texts(key).unwrap_or_default();
                edge_config::variants::is_bowden(texts, at)
            })
            .collect(),
        multi_nozzle,
    })
}

/// The filaments, from 1, that print the plate's objects and those chosen
/// for their supports (Print.cpp `get_filament_usage_type`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Printing {
    pub(crate) objects: Vec<usize>,
    pub(crate) supports: Vec<usize>,
}

impl Printing {
    fn of(&self, filament: usize) -> Usage {
        let supports = self.supports.contains(&filament);
        match (supports, self.objects.contains(&filament)) {
            (true, true) => Usage::Hybrid,
            (true, false) => Usage::SupportOnly,
            (false, _) => Usage::ModelOnly,
        }
    }
}

/// The grouping for a plate on a printer the reference groups filaments
/// onto two nozzles for. `layers` is each layer's filaments, from 0, in
/// the order the layer lists them before it is put in order; `orders` the
/// order each layer prints them in; `barred` for each extruder the
/// filaments (from 0) that print where it does not reach
/// (`crate::reach::Reach::barred`), `tower` the prime tower's box, if any.
/// `by_plate_map`: the plate's own `filament_map` is taken whatever
/// `filament_map_mode` says, as the reference groups copies printed one
/// after another (GCode.cpp `_do_export`, ToolOrdering.cpp
/// `group_by_plate_map`: the manual mode, nothing unprintable); `bodies`,
/// each printed body's filament (from 0), outline points, top and object
/// (from 0), for the reach of that map and of one set by hand; `usage` what
/// the filaments print.
pub(crate) fn group(
    settings: &Settings,
    layers: Vec<Vec<u32>>,
    barred: &crate::reach::Barred,
    tower: Option<[f64; 4]>,
    by_plate_map: bool,
    bodies: &[(u32, Vec<[f64; 2]>, f64, usize)],
    usage: &Printing,
) -> Result<Grouped, Failure> {
    let mut settings = merged(settings);
    let before_the_walls = crate::nozzle_process::true_sizes(&mut settings);
    // A rack pin on an automatic map: the pinned filament's extruder one
    // that can take its pin (`crate::rack::settle_automatic`, done before
    // the walls are laid too; it changes nothing a second time).
    crate::rack::settle_automatic(&mut settings);
    let settings = &settings;
    let used: Vec<u32> = (layers.iter().flatten().copied())
        .collect::<BTreeSet<u32>>()
        .into_iter()
        .collect();
    // Print.cpp l.3442: a rack the slice cannot honour is refused first,
    // a pin no extruder can take on an automatic map before that.
    crate::rack::check_automatic(settings, &used)?;
    crate::rack::validate(settings, &used)?;
    let machine = machine(settings)?;
    let filament_count = filament_count(settings);
    // A map set by hand, "Nozzle Manual" too, is grouped as "Manual"
    // (`crate::rack::hand_set`, review change R3): on purpose not the
    // pinned reference, whose grouping regroups a Nozzle Manual map for
    // flush (ToolOrdering.cpp `get_recommended_filament_maps` tests
    // `fmmManual` alone) while its checks take it as binding.
    let reach = crate::reach::Reach::of(settings)?;
    let hand = settings
        .text("filament_map_mode")
        .is_some_and(crate::rack::hand_set);
    let mode_name = match settings
        .text("filament_map_mode")
        .unwrap_or("Auto For Flush")
    {
        _ if by_plate_map => "Manual",
        own if crate::rack::hand_set(own) => "Manual",
        own => own,
    };
    let mode = Mode::from_name(mode_name).ok_or_else(|| {
        format!("filament_map_mode \"{mode_name}\": not a grouping mode the reference knows")
    })?;
    let flush_values = for_as_many(
        numbers(settings, "flush_volumes_matrix")?,
        filament_count,
        machine.extruders,
    );
    let flush_multiplier = numbers(settings, "flush_multiplier")?
        .first()
        .copied()
        .unwrap_or(1.0);
    let flush_fast = (settings.flushes_fast()).then(|| -> Vec<f64> {
        (0..machine.extruders)
            .map(|nozzle| (settings.flush_multiplier_on(nozzle)).unwrap_or(flush_multiplier))
            .collect()
    });
    let flush: Vec<FlushMatrix> = prepare_flush_matrices(
        &flush_values,
        machine.extruders,
        filament_count,
        flush_multiplier,
        flush_fast.as_deref(),
    )?;
    let whole = |key: &str| -> Result<Vec<i64>, Failure> {
        Ok(numbers(settings, key)?
            .into_iter()
            .map(|n| n as i64)
            .collect())
    };
    let sequences = other_layers_sequences(
        settings
            .integer("other_layers_print_sequence_nums")?
            .unwrap_or(0),
        &whole("other_layers_print_sequence")?,
    );
    let float = |key: &str| -> Result<f64, Failure> { Ok(settings.float(key)?.unwrap_or(0.0)) };
    let input = Input {
        mode,
        filament_count,
        layer_filaments: layers,
        flush,
        // Counts on an extruder that would rather print support (see
        // `machine`).
        usage: (1..=filament_count)
            .map(|filament| usage.of(filament))
            .collect(),
        diameters: numbers(settings, "filament_diameter")?
            .into_iter()
            .map(|d| d as f32)
            .collect(),
        kinds: (0..filament_count)
            .map(|filament| crate::rack::kind_pin(settings, filament))
            .collect(),
        geometric: {
            let mut sets = vec![BTreeSet::new(); machine.extruders];
            if let Some(reach) = reach.as_ref().filter(|_| mode != Mode::Manual) {
                for (set, lines) in sets.iter_mut().zip(&barred.lines) {
                    set.clone_from(lines);
                }
                reach.refuse_out_of_all(&sets)?;
                reach.bar_for_tower(tower, &used, &mut sets);
            }
            // Rules P and P2: on an automatic map, filaments barred from
            // the extruders the pins keep them off (`rack::pin_bars`).
            if mode != Mode::Manual {
                let bars = crate::rack::pin_bars(settings, &used, machine.extruders, &sets)?;
                for (set, bar) in sets.iter_mut().zip(&bars) {
                    set.extend(bar.iter().map(|f| *f as i32));
                }
                crate::side_pins::bar(settings, &used, &mut sets)?;
            }
            sets
        },
        sequences,
        times: ChangeTimes::from_machine(
            float("machine_load_filament_time")?,
            float("machine_unload_filament_time")?,
        ),
        manual_map: {
            let mut map: Vec<i32> = whole("filament_map")?
                .into_iter()
                .map(|e| e as i32)
                .collect();
            if by_plate_map && machine.extruders == 2 && !hand {
                crate::side_pins::over_map(settings, &used, &mut map);
            }
            if mode == Mode::Manual {
                let master = machine.master_extruder;
                map = whole_manual_map(map, filament_count, &used, master, machine.extruders);
            }
            // Objects one after another on an automatic map (RULE.md): the
            // pin bars of P and P2 over the plate's map, and every used
            // filament barred from its extruder there moved to the lowest
            // not barred; nothing moved where the bars give an error.
            if by_plate_map
                && let Ok(bars) = crate::rack::pin_bars(settings, &used, machine.extruders, &[])
            {
                for filament in &used {
                    let Some(entry) = map.get_mut(*filament as usize) else {
                        continue;
                    };
                    let barred = |e: usize| bars.get(e).is_some_and(|bar| bar.contains(filament));
                    if *entry >= 1
                        && barred(*entry as usize - 1)
                        && let Some(free) = (0..machine.extruders).find(|e| !barred(*e))
                    {
                        *entry = free as i32 + 1;
                    }
                }
            }
            // A rack pin and a side pin that ask for different nozzles.
            if by_plate_map && machine.extruders == 2 && !hand {
                crate::side_pins::check(settings, &used, &map)?;
            }
            map
        },
    };
    if let Some(reach) = &reach
        && (by_plate_map || mode == Mode::Manual)
    {
        reach.on_map(&input.manual_map, bodies)?;
    }
    // ToolOrdering.cpp l.1985 and l.2155: on a printer with a rack, every
    // filament onto a nozzle of the size it prints with and of the slot
    // it is pinned to, and checked so.
    let grouped = |input: &Input| -> Result<Option<edge_group::Grouping>, Failure> {
        let mut grouping = edge_group::group_filaments(&machine, input)?;
        if machine.multi_nozzle
            && let Some(grouping) = &mut grouping
        {
            if crate::rack::pin(settings, &mut grouping.result) > 0 {
                grouping.filament_map = grouping.result.extruder_map(false);
            }
            crate::rack::check_thick(settings, &grouping.result)?;
            crate::rack::check_kinds(settings, &grouping.result)?;
            // Nothing is cut yet for the map that is only made here.
            if !before_the_walls {
                crate::rack::check(settings, &grouping.result)?;
            }
        }
        Ok(grouping)
    };
    let mut grouping = grouped(&input)?;
    if let Some(first) = &grouping
        && let Some(again) = steered(
            settings,
            &machine,
            &input,
            &barred.demands,
            first,
            &grouped,
            before_the_walls,
        )?
    {
        grouping = Some(again);
    }
    if before_the_walls
        && let Some(first) = &grouping
        && let Some(again) = one_size_on_the_rack(
            settings,
            &used,
            &input,
            first,
            &|input| {
                let Some(first) = grouped(input)? else {
                    return Ok(None);
                };
                let again = steered(
                    settings,
                    &machine,
                    input,
                    &barred.demands,
                    &first,
                    &grouped,
                    true,
                )?;
                Ok(Some(again.unwrap_or(first)))
            },
            &barred.demands,
        )
    {
        grouping = Some(again);
    }
    if let (Some(reach), Some(grouping)) = (&reach, &grouping) {
        reach.check_grouped(&grouping.filament_map, &used, &barred.lines, tower)?;
    }
    Ok(Grouped {
        machine,
        input,
        grouping,
        orders: Vec::new(),
    })
}

/// Another grouping where `first` leaves filaments of two sizes on one
/// extruder's rack beside a rack pin: one with a single size there, tried
/// size by size in the order of the filaments, the others kept off the
/// extruder (FilamentMapDecision.cpp `decide_filament_map`). The grouping
/// itself knows nothing of sizes, and a filament pinned to a size both
/// extruders have may go to either (rule P2 bars only what a pin with one
/// extruder to go to decides). None where no such map can be made, or it
/// leaves more lines out of reach: the plate is then printed with two
/// sizes, with a warning (`crate::rack::two_sizes_on_one_rack`).
fn one_size_on_the_rack(
    settings: &Settings,
    used: &[u32],
    input: &Input,
    first: &edge_group::Grouping,
    regroup: &dyn Fn(&Input) -> Result<Option<edge_group::Grouping>, Failure>,
    demands: &[crate::reach::Demand],
) -> Option<edge_group::Grouping> {
    let extruders = input.geometric.len();
    if input.mode == Mode::Manual || extruders != 2 || !crate::rack::any_pins_of(settings, used) {
        return None;
    }
    let sizes = |map: &[i32], extruder: usize| {
        let on = |filament: u32| map.get(filament as usize) == Some(&(extruder as i32 + 1));
        let mut sizes: Vec<f64> = Vec::new();
        for (_, size) in crate::rack::sizes_on(settings, used, extruder, on) {
            if !sizes.iter().any(|known| crate::rack::same(*known, size)) {
                sizes.push(size);
            }
        }
        sizes
    };
    let missed = |map: &[i32]| demands.iter().filter(|own| !own.met(map)).count();
    let mut best: Option<edge_group::Grouping> = None;
    for extruder in 0..extruders {
        let map = &best.as_ref().unwrap_or(first).filament_map;
        let found = sizes(map, extruder);
        if found.len() < 2 {
            continue;
        }
        let one = found.into_iter().find_map(|size| {
            let others: BTreeSet<i32> = crate::rack::sizes_on(settings, used, extruder, |_| true)
                .into_iter()
                .filter(|(_, other)| !crate::rack::same(size, *other))
                .map(|(filament, _)| filament as i32)
                .collect();
            // Only filaments the other extruder can take.
            if (others.difference(&input.geometric[extruder]))
                .any(|filament| input.geometric[1 - extruder].contains(filament))
            {
                return None;
            }
            let mut limited = input.clone();
            limited.geometric[extruder].extend(others);
            // One that cannot be made: a pin holds a filament there.
            let other = regroup(&limited).ok().flatten()?;
            (sizes(&other.filament_map, extruder).len() < 2
                && missed(&other.filament_map) <= missed(map))
            .then_some(other)
        });
        best = one.or(best);
    }
    best
}

/// An automatic grouping that leaves a brim out of reach of every filament
/// that may lay it, made again, once, with those brims' filaments kept off the
/// nozzles that do not reach them (ToolOrdering.cpp `steer_grouping_to_reach`):
/// the new one where more brims are within reach on it and no filament comes
/// where it cannot be, else none. `regroup` groups by an input.
fn steered(
    settings: &Settings,
    machine: &Machine,
    input: &Input,
    demands: &[crate::reach::Demand],
    first: &edge_group::Grouping,
    regroup: &dyn Fn(&Input) -> Result<Option<edge_group::Grouping>, Failure>,
    before_the_walls: bool,
) -> Result<Option<edge_group::Grouping>, Failure> {
    // Two nozzle sizes: the lines were cut for the nozzle the map gave, so
    // nothing here may move a filament, unless the map is still to be made.
    let sizes = numbers(settings, "nozzle_diameter")?;
    let one_size = sizes.len() == 2 && (sizes[0] - sizes[1]).abs() <= 1e-4;
    let one_size = one_size || before_the_walls;
    if input.mode == Mode::Manual || machine.extruders != 2 || !one_size {
        return Ok(None);
    }
    let missed = |map: &[i32]| demands.iter().filter(|own| !own.met(map)).count();
    let before = missed(&first.filament_map);
    if before == 0 {
        return Ok(None);
    }
    let Some(limits) = crate::reach::kept_off_for(demands, &input.geometric) else {
        return Ok(None);
    };
    let wished = Input {
        geometric: limits,
        ..input.clone()
    };
    // One that cannot be made (a rack pin ties the filament to the other
    // nozzle) leaves the first.
    let Some(again) = regroup(&wished).ok().flatten() else {
        return Ok(None);
    };
    let moved_where_it_cannot_be = (again.filament_map.iter().zip(&first.filament_map))
        .enumerate()
        .any(|(filament, (now, was))| {
            now != was
                && usize::try_from(now - 1)
                    .ok()
                    .and_then(|on| input.geometric.get(on))
                    .is_some_and(|barred| barred.contains(&(filament as i32)))
        });
    let better = missed(&again.filament_map) < before && !moved_where_it_cannot_be;
    Ok(better.then_some(again))
}

/// Each layer's filaments in the order the layer prints them, put in
/// `grouped` once the layers are put in order (which reads the grouping):
/// with `preload_all_filaments`, the first layer loads every other
/// filament ahead of its own (ToolOrdering.cpp `apply_preload_all_filaments`).
pub(crate) fn set_orders(
    settings: &Settings,
    grouped: &mut Grouped,
    mut orders: Vec<Vec<u32>>,
) -> Result<(), Failure> {
    let settings = &merged(settings);
    if let Some(grouping) = &grouped.grouping
        && settings.flag("preload_all_filaments")? == Some(true)
        && settings.flag("enable_prime_tower")? == Some(true)
        && let Some(first) = orders.iter_mut().find(|order| !order.is_empty())
    {
        let extruders = grouping.result.extruder_map(true);
        *first = edge_group::preload_first_layer_tool_order(first, &grouping.result.used, |f| {
            extruders.get(f as usize).copied().unwrap_or(0)
        });
    }
    grouped.orders = orders;
    Ok(())
}

/// How many filaments the settings are for: as many as have a colour, as
/// the reference counts them, or as presets were named for, which on the
/// command line come without one.
pub(crate) fn filament_count(settings: &Settings) -> usize {
    let long = |key: &str| settings.texts(key).map_or(0, <[String]>::len);
    long("filament_colour").max(long("filament_diameter"))
}

/// `flush_volumes_matrix` for `filaments`. Where neither a project nor a
/// preset gives it, it is the reference's default, the same volume between
/// any two of four filaments, and so it is for any other number of them.
/// Every other list stays as it is.
fn for_as_many(values: Vec<f64>, filaments: usize, extruders: usize) -> Vec<f64> {
    let square = filaments * filaments;
    let side = values.len().isqrt();
    let fits = values.len() == square || values.len() == square * extruders;
    let volume = values.get(1).copied().unwrap_or(0.0);
    let one_volume = side * side == values.len()
        && (values.iter().enumerate())
            .all(|(at, value)| *value == if at % (side + 1) == 0 { 0.0 } else { volume });
    if fits || !one_volume {
        return values;
    }
    (0..square)
        .map(|at| {
            if at % (filaments + 1) == 0 {
                0.0
            } else {
                volume
            }
        })
        .collect()
}

/// What the G-code writer is told of a grouping: each of the project's
/// filaments' extruder from 1 (GCode.cpp `_do_export`: the grouping's
/// `get_extruder_map(false)`, 1 where it names none), nozzle (`get_nozzle_map`)
/// and, for the file's settings, the kind of nozzle each filament the plate
/// uses landed on over the project's `filament_volume_map`
/// (`grouping_header_maps`).
pub(crate) fn nozzle_map(settings: &Settings, grouping: &edge_group::Grouping) -> NozzleMap {
    let count = filament_count(settings)
        .max(grouping.filament_map.len())
        .max(1);
    let extruders = (0..count)
        .map(|filament| match grouping.filament_map.get(filament) {
            Some(extruder) if *extruder >= 1 => *extruder as u32,
            _ => 1,
        })
        .collect();
    let mut volumes: Vec<i32> = (settings.texts("filament_volume_map").unwrap_or_default())
        .iter()
        .map(|value| value.trim().parse::<i32>().unwrap_or(0))
        .collect();
    let filaments = filament_count(settings);
    volumes.resize(filaments.max(1), VolumeType::STANDARD.0);
    let result = &grouping.result;
    for filament in &result.used {
        if let (Some(slot), Some(nozzle)) = (
            volumes.get_mut(*filament as usize),
            result.nozzle_for(i64::from(*filament)),
        ) {
            *slot = nozzle.volume_type.0;
        }
    }
    // Only a rack's nozzles are asked for by number: with one nozzle to each
    // extruder the number is the extruder's (`group_result_g`, null there).
    let racked = settings
        .texts("extruder_max_nozzle_count")
        .unwrap_or_default()
        .iter()
        .any(|count| count.trim().parse::<f64>().is_ok_and(|count| count > 1.0));
    let rack = (result.nozzles.iter())
        .filter(|_| racked)
        .map(|nozzle| {
            (
                nozzle.diameter.clone(),
                nozzle.volume_type.name().to_string(),
            )
        })
        .collect();
    NozzleMap {
        extruders,
        hotends: settings.hotends_as_extruders().unwrap_or(false),
        nozzles: result.nozzle_map(),
        volumes,
        rack,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach::Barred;

    const NONE: Barred = Barred {
        lines: Vec::new(),
        demands: Vec::new(),
    };

    /// Where what the filaments print does not matter.
    fn group(
        settings: &Settings,
        layers: Vec<Vec<u32>>,
        barred: &Barred,
        tower: Option<[f64; 4]>,
        by_plate_map: bool,
        bodies: &[(u32, Vec<[f64; 2]>, f64, usize)],
    ) -> Result<Grouped, Failure> {
        let usage = Printing::default();
        super::group(
            settings,
            layers,
            barred,
            tower,
            by_plate_map,
            bodies,
            &usage,
        )
    }

    /// An X2D's second nozzle is fed through a Bowden tube, and what only
    /// prints supports goes there where the flushing leaves the choice
    /// (ToolOrdering.cpp l.2226, FilamentGroup.cpp `prefer_non_model_filament`).
    #[test]
    fn a_filament_for_supports_goes_to_the_bowden_nozzle() {
        let map = |drive: Option<(&str, [&str; 2])>, supports: &[usize]| {
            let mut settings = h2d();
            settings.insert("master_extruder_id", edge_config::Value::One("1".into()));
            if let Some((key, drives)) = drive {
                settings.insert(key, many(&drives));
            }
            let objects = (1..=2).filter(|own| !supports.contains(own)).collect();
            let usage = Printing {
                objects,
                supports: supports.to_vec(),
            };
            let layers = vec![vec![0, 1]; 3];
            let grouped = super::group(&settings, layers, &NONE, None, false, &[], &usage);
            grouped.unwrap().grouping.unwrap().filament_map
        };
        let listed = [
            "Direct Drive Standard,Direct Drive High Flow",
            "Bowden Standard,Bowden High Flow",
        ];
        for bowden in [
            ("extruder_variant_list", listed),
            ("extruder_type", ["Direct Drive", "Bowden"]),
        ] {
            assert_eq!(map(Some(bowden), &[1]), [2, 1]);
            assert_eq!(map(Some(bowden), &[2]), [1, 2]);
        }
        assert_eq!(map(None, &[1]), map(None, &[2]));
    }

    #[test]
    fn diameters_are_written_short() {
        assert_eq!(diameter_text(0.4), "0.4");
        assert_eq!(diameter_text(0.25), "0.25");
        assert_eq!(diameter_text(1.0), "1");
    }

    fn h2d() -> Settings {
        Settings::from_json(
            r##"{"nozzle_diameter": ["0.4", "0.4"], "printable_area": ["0x0", "350x0", "350x320", "0x320"],
                "extruder_printable_area": ["0x0,325x0,325x320,0x320", "25x0,350x0,350x320,25x320"],
                "extruder_printable_height": ["320", "325"], "master_extruder_id": "2",
                "filament_colour": ["#FFFFFF", "#202020"],
                "flush_volumes_matrix": ["0", "199", "639", "0"], "flush_multiplier": "1",
                "machine_load_filament_time": "26", "machine_unload_filament_time": "26"}"##,
        )
        .unwrap()
    }

    #[test]
    fn the_tower_stands_where_both_nozzles_reach() {
        // PartPlate.cpp `prime_tower_placement_box`: the H2D's left nozzle
        // reaches 0-325 mm, its right 25-350.
        let bed = [0.0, 0.0, 350.0, 320.0];
        assert_eq!(
            edge_tower::placement_box(&h2d(), bed).unwrap(),
            [25.0, 0.0, 325.0, 320.0]
        );
        let mut one = h2d();
        one.insert(
            "nozzle_diameter",
            edge_config::Value::Many(vec!["0.4".into()]),
        );
        assert_eq!(edge_tower::placement_box(&one, bed).unwrap(), bed);
    }

    /// What the writer is told: every filament of the project, an unused
    /// one on the first extruder; the nozzles from 0; the kind of nozzle a
    /// used filament landed on, the project's own for the rest.
    #[test]
    fn the_writer_is_told_each_filaments_extruder_and_nozzle() {
        let mut settings = h2d();
        settings.insert(
            "filament_colour",
            edge_config::Value::Many(vec!["#FFFFFF".into(), "#202020".into(), "#C12E1F".into()]),
        );
        settings.insert(
            "flush_volumes_matrix",
            edge_config::Value::Many(
                ["0", "1", "2", "3", "0", "4", "5", "6", "0"]
                    .map(str::to_owned)
                    .to_vec(),
            ),
        );
        settings.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        settings.insert(
            "filament_map",
            edge_config::Value::Many(vec!["2".into(), "1".into(), "2".into()]),
        );
        settings.insert(
            "nozzle_volume_type",
            edge_config::Value::Many(vec!["Standard".into(), "High Flow".into()]),
        );
        settings.insert(
            "filament_volume_map",
            edge_config::Value::Many(vec!["0".into(), "0".into(), "5".into()]),
        );
        let grouped = group(&settings, vec![vec![0, 1]; 2], &NONE, None, false, &[]).unwrap();
        let map = nozzle_map(&settings, grouped.grouping.as_ref().unwrap());
        assert_eq!(map.extruders, [2, 1, 2]);
        assert_eq!(map.nozzles, [1, 0, 1]);
        // Filament 0 on the High Flow nozzle, 1 on the Standard one, 2
        // unused keeps its own.
        assert_eq!(map.volumes, [1, 0, 5]);
        assert_eq!(map.extruder(2), 1);
        assert_eq!(map.extruder(7), 0);
    }

    #[test]
    fn two_filaments_on_an_h2d_go_one_to_each_nozzle() {
        let grouped = group(&h2d(), vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        // Either way round costs the same, and the first tried wins:
        // filament 1 on the right nozzle. The reference, reading the one
        // matrix as half a matrix to each nozzle, gives [1, 2]
        // (work/bambu/h2d_two.3mf).
        assert_eq!(grouped.grouping.unwrap().filament_map, [2, 1]);
    }

    /// A model on the printer's presets, with no volumes of its own: the
    /// reference's default is for four filaments.
    /// A brim the filaments' nozzle does not reach has them grouped again:
    /// one filament, on the right by default, goes left for it, but not
    /// where what it prints keeps it right.
    #[test]
    fn a_brim_out_of_reach_has_its_filament_moved() {
        let settings = h2d();
        let map = |barred: &Barred| {
            let grouped = group(&settings, vec![vec![0]], barred, None, false, &[]);
            grouped.unwrap().grouping.unwrap().filament_map[0]
        };
        assert_eq!(map(&NONE), 2);
        let mut barred = NONE;
        barred.demands.push(crate::reach::Demand {
            reached_by: vec![true, false],
            own: [0].into(),
            may_lay: [0].into(),
        });
        assert_eq!(map(&barred), 1);
        barred.lines = vec![[0].into(), Default::default()];
        assert_eq!(map(&barred), 2);
    }

    #[test]
    fn default_flushing_volumes_are_for_any_number_of_filaments() {
        let mut settings = h2d();
        let default = edge_config::reference_defaults().get("flush_volumes_matrix");
        settings.insert("flush_volumes_matrix", default.unwrap().clone());
        let grouped = group(&settings, vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().filament_map, [2, 1]);
        settings.insert("filament_colour", many(&["#FFFFFF"]));
        group(&settings, vec![vec![0]; 3], &NONE, None, false, &[]).unwrap();
        // A project's own of the wrong size is still refused.
        settings.insert("flush_volumes_matrix", many(&["0", "1", "0"]));
        assert!(group(&settings, vec![vec![0]; 3], &NONE, None, false, &[]).is_err());
    }

    fn many(values: &[&str]) -> edge_config::Value {
        edge_config::Value::Many(values.iter().map(|v| (*v).to_owned()).collect())
    }

    #[test]
    fn the_h2c_rack_is_grouped_onto() {
        let mut rack = h2d();
        rack.insert("extruder_max_nozzle_count", many(&["1", "6"]));
        // The machine's own rack: the left nozzle and six on the right.
        let machine = machine(&merged(&rack)).unwrap();
        assert!(machine.multi_nozzle);
        assert_eq!(machine.nozzles.len(), 7);
        assert!(machine.nozzles[1..].iter().all(|n| n.extruder_id == 1));
        // One filament on each side prints as on two nozzles.
        rack.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        rack.insert("filament_map", many(&["1", "2"]));
        let grouped = group(&rack, vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().result.nozzle_map(), [0, 1]);
        // Both on the right with a flush between them: the grouping puts
        // them on two of the rack's nozzles, which with the tower off are
        // changed between by the change G-code alone.
        rack.insert("filament_map", many(&["2", "2"]));
        rack.insert(
            "flush_volumes_matrix",
            many(&["0", "199", "639", "0", "0", "199", "639", "0"]),
        );
        rack.insert("enable_prime_tower", edge_config::Value::One("0".into()));
        let grouped = group(&rack, vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().result.nozzle_map(), [2, 1]);
        // With the tower on too, which rams the outgoing filament first.
        let mut tower = rack.clone();
        tower.insert("enable_prime_tower", edge_config::Value::One("1".into()));
        let grouped = group(&tower, vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().result.nozzle_map(), [2, 1]);
        // Rack hotends taken as extruders are refused on two extruders.
        let mut two = rack.clone();
        two.insert(
            "handle_hotend_as_extruder",
            edge_config::Value::One("1".into()),
        );
        let said = group(&two, vec![vec![0]], &NONE, None, false, &[])
            .unwrap_err()
            .to_string();
        assert!(said.contains("handle_hotend_as_extruder"), "{said}");
    }

    /// The H3C: one extruder, a hotend for every filament, none of 1.75 mm
    /// on the eighth, which is TPU's (`default_nozzle_volume_type`).
    #[test]
    fn each_filament_has_a_hotend_of_its_own_on_the_h3c() {
        let mut h3c = h2d();
        for (key, values) in [
            ("nozzle_diameter", &["0.4"][..]),
            ("nozzle_volume_type", &["Standard"]),
            ("extruder_max_nozzle_count", &["8"]),
            ("filament_diameter", &["1.75", "1.75"]),
            ("flush_volumes_matrix", &["0", "199", "639", "0"]),
            ("filament_map", &["1", "1"]),
        ] {
            h3c.insert(key, many(values));
        }
        let mut slots = vec!["Standard"; 7];
        slots.push("TPU285");
        h3c.insert("default_nozzle_volume_type", many(&slots));
        let grouped = group(&h3c, vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        assert_eq!(
            crate::rack::default_text(&h3c, 0),
            "0.4,0.4,0.4,0.4,0.4,0.4,0.4,0.4:tpu285"
        );
        let grouping = grouped.grouping.unwrap();
        let on = grouping.result.nozzle_map();
        assert!(
            on[0] != on[1] && on.iter().all(|nozzle| (0..7).contains(nozzle)),
            "{on:?}"
        );
        let map = nozzle_map(&h3c, &grouping);
        assert!(map.hotends && map.extruders == [1, 1], "{map:?}");
        assert!(!nozzle_map(&h2d(), &grouping).hotends);
        // Set by hand, the TPU slot is where the text has it, and still no
        // place for these.
        h3c.insert(
            "extruder_rack_nozzle_override",
            many(&["0.4:tpu285,0.4,0.4"]),
        );
        let by_hand = |h3c: &Settings| {
            crate::rack::validate(h3c, &[0, 1])?;
            group(h3c, vec![vec![0, 1]; 3], &NONE, None, false, &[])
        };
        let on = (by_hand(&h3c).unwrap().grouping.unwrap().result).nozzle_map();
        assert!(
            on[0] != on[1] && on.iter().all(|nozzle| (1..3).contains(nozzle)),
            "{on:?}"
        );
        // One set to it is refused, not printed.
        h3c.insert("filament_rack_nozzle_slot", many(&["0", "1"]));
        let why = by_hand(&h3c).err().unwrap().to_string();
        assert!(
            why.contains("The TPU285 nozzle can not print filament 2 (1.75 mm)"),
            "{why}"
        );
        h3c.insert("filament_rack_nozzle_slot", many(&["0", "3"]));
        let on = (by_hand(&h3c).unwrap().grouping.unwrap().result).nozzle_map();
        assert_eq!(on[1], 2);
        // Of two nozzles of its size, one of 1.75 mm goes on the one made for
        // it, though the other stands first.
        let mut pair = h3c.clone();
        pair.remove("filament_rack_nozzle_slot");
        pair.insert(
            "extruder_rack_nozzle_override",
            many(&["0.6:tpu285,0.4,0.6"]),
        );
        pair.insert("filament_rack_nozzle_diameter", many(&["0", "0.6"]));
        let on = (by_hand(&pair).unwrap().grouping.unwrap().result).nozzle_map();
        assert_eq!(on, [1, 2]);
        // Both on the 0.6 mm nozzle print with it, or one of them.
        let mut sized = h3c.clone();
        sized.remove("filament_rack_nozzle_slot");
        sized.insert(
            "extruder_rack_nozzle_override",
            many(&["0.4,0.6,0.4:tpu285"]),
        );
        assert!(!crate::rack::of_another_size(&sized));
        assert_eq!(
            crate::rack::physical_nozzles(&sized).unwrap(),
            "0.4-standard,0.6-standard,0.4-tpu285"
        );
        sized.insert("filament_rack_nozzle_diameter", many(&["0.6", "0.6"]));
        let tools = crate::nozzle_process::mixed(&sized).unwrap().unwrap();
        assert_eq!(tools.sizes, [0.6, 0.6]);
        let on = (by_hand(&sized).unwrap().grouping.unwrap().result).nozzle_map();
        assert_eq!(on, [1, 1]);
        sized.insert("filament_rack_nozzle_diameter", many(&["0.6", "0"]));
        let on = (by_hand(&sized).unwrap().grouping.unwrap().result).nozzle_map();
        assert_eq!(on, [1, 0]);
        // The same where the printer names no such place itself (the H3C with
        // 0.2 mm nozzles). One it has no values for stays in the rack with
        // nothing printed from it.
        h3c.insert("default_nozzle_volume_type", many(&["Standard"]));
        assert!(by_hand(&h3c).is_ok());
        h3c.insert(
            "extruder_rack_nozzle_override",
            many(&["0.4:high_flow,0.4,0.4"]),
        );
        h3c.remove("filament_rack_nozzle_slot");
        crate::rack::validate(&h3c, &[0, 1]).unwrap();
        let on = (by_hand(&h3c).unwrap().grouping.unwrap().result).nozzle_map();
        assert!(on == [1, 2] || on == [2, 1], "{on:?}");
        h3c.insert("filament_rack_nozzle_slot", many(&["0", "1"]));
        let why = by_hand(&h3c).err().unwrap().to_string();
        assert!(
            why.contains("Filament 2 would print from a High Flow nozzle"),
            "{why}"
        );
        h3c.insert(
            "extruder_rack_nozzle_override",
            many(&["0.4:high_flow,0.4:high_flow"]),
        );
        assert!(crate::rack::validate(&h3c, &[0, 1]).is_err());
    }

    /// An H2C's rack as the printer reports it, with a TPU High Flow nozzle
    /// its presets have no values for: on an automatic map too no filament
    /// goes there, at one size or two (the reference groups onto it).
    #[test]
    fn no_filament_goes_to_a_kind_there_are_no_values_for() {
        let mut rack = h2d();
        for (key, values) in [
            ("extruder_max_nozzle_count", &["1", "6"][..]),
            ("nozzle_volume_type", &["Standard", "Standard"]),
            (
                "extruder_variant_list",
                &["Direct Drive Standard,Direct Drive High Flow"; 2],
            ),
            (
                "extruder_rack_nozzle_override",
                &["", "0.4:tpu_high_flow,0.4,0.4:high_flow"],
            ),
            ("filament_colour", &["#FFFFFF", "#202020", "#C12E1F"]),
            ("filament_diameter", &["1.75"; 3]),
            ("filament_map", &["2", "2", "2"]),
        ] {
            rack.insert(key, many(values));
        }
        let flush: Vec<&str> = (0..9)
            .map(|at| if at % 4 == 0 { "0" } else { "199" })
            .collect();
        rack.insert("flush_volumes_matrix", many(&flush));
        for mode in ["Auto For Flush", "Manual"] {
            rack.insert("filament_map_mode", edge_config::Value::One(mode.into()));
            for places in [
                "0.4:tpu_high_flow,0.4,0.4:high_flow",
                "0.4:tpu_high_flow,0.6,0.4:high_flow,0.4",
            ] {
                rack.insert("extruder_rack_nozzle_override", many(&["", places]));
                crate::rack::validate(&rack, &[0, 1, 2]).unwrap();
                let grouped = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, false, &[]);
                let on = (grouped.unwrap().grouping.unwrap().result).nozzle_map();
                assert!(!on.contains(&1), "{mode} {places}: {on:?}");
            }
        }
    }

    /// A rack of Standard and High Flow places, map and kinds set by hand:
    /// the reference's own map, 0,1,5,4 (an H2C's, four objects side by
    /// side), puts the two filaments kept to High Flow on such places, and
    /// the writer is told each place's kind.
    #[test]
    fn filaments_kept_to_a_kind_go_to_places_of_it() {
        let mut rack = h2d();
        for (key, values) in [
            ("extruder_max_nozzle_count", &["1", "6"][..]),
            ("nozzle_volume_type", &["Standard", "Standard"]),
            (
                "extruder_variant_list",
                &[
                    "Direct Drive Standard",
                    "Direct Drive Standard,Direct Drive High Flow",
                ],
            ),
            (
                "extruder_rack_nozzle_override",
                &["", "0.4,0.4,0.4,0.4:high_flow,0.4:high_flow,0.4:high_flow"],
            ),
            (
                "filament_colour",
                &["#FFFFFF", "#202020", "#C12E1F", "#0000FF"],
            ),
            ("filament_diameter", &["1.75"; 4]),
            ("filament_map", &["1", "2", "2", "2"]),
            ("filament_volume_map", &["0", "0", "1", "1"]),
        ] {
            rack.insert(key, many(values));
        }
        rack.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        let flush: Vec<&str> = (0..16)
            .map(|at| if at % 5 == 0 { "0" } else { "199" })
            .collect();
        rack.insert("flush_volumes_matrix", many(&flush));
        let layers = || vec![vec![0, 1, 2, 3]; 3];
        let grouped = |rack: &Settings| group(rack, layers(), &NONE, None, false, &[]);
        let grouping = grouped(&rack).unwrap().grouping.unwrap();
        assert_eq!(grouping.filament_map, [1, 2, 2, 2]);
        let on = grouping.result.nozzle_map();
        assert_eq!(on[0], 0);
        assert!((1..=3).contains(&on[1]), "{on:?}");
        assert!(
            (4..=6).contains(&on[2]) && (4..=6).contains(&on[3]),
            "{on:?}"
        );
        assert_ne!(on[2], on[3]);
        let told = nozzle_map(&rack, &grouping);
        assert_eq!(told.volumes, [0, 0, 1, 1]);
        let kinds: Vec<&str> = told.rack.iter().map(|(_, kind)| kind.as_str()).collect();
        assert_eq!(kinds[..4], ["Standard"; 4]);
        assert_eq!(kinds[4..], ["High Flow"; 3]);
        // The left nozzle is Standard: a filament put on it is not kept to
        // High Flow without a word.
        rack.insert("filament_volume_map", many(&["1", "0", "1", "1"]));
        let said = grouped(&rack).unwrap_err().to_string();
        assert!(
            said.starts_with("Filament 1 is set to print from a High Flow nozzle"),
            "{said}"
        );
    }

    /// A rack set by hand: the project's text over the printer's, its
    /// nozzles numbered by physical slot (ToolSlots.cpp `grouping_nozzle_list`),
    /// each filament moved onto a nozzle of the size it is pinned to
    /// (work/tower/h2c3: h2c3_mix2_211_pn, the reference's map 2,0,0).
    #[test]
    fn a_rack_set_by_hand_is_grouped_onto_by_slot_and_size() {
        let mut rack = h2d();
        rack.insert("extruder_max_nozzle_count", many(&["1", "6"]));
        rack.insert("extruder_rack_nozzle_diameter", many(&["", "0.4,0.4"]));
        rack.insert(
            "extruder_rack_nozzle_override",
            many(&["", "0.4,0.6,0.4,0.6"]),
        );
        let machine = machine(&merged(&rack)).unwrap();
        let sizes: Vec<&str> = machine
            .nozzles
            .iter()
            .map(|n| n.diameter.as_str())
            .collect();
        assert_eq!(sizes, ["0.4", "0.4", "0.6", "0.4", "0.6"]);
        let ids: Vec<i32> = machine.nozzles.iter().map(|n| n.group_id).collect();
        assert_eq!(ids, [0, 1, 2, 3, 4]);
        rack.insert("filament_colour", many(&["#FFFFFF", "#202020", "#C12E1F"]));
        rack.insert("filament_diameter", many(&["1.75", "1.75", "1.75"]));
        rack.insert(
            "flush_volumes_matrix",
            many(&["0", "199", "199", "639", "0", "199", "639", "639", "0"]),
        );
        rack.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        rack.insert("filament_map", many(&["2", "1", "1"]));
        rack.insert("filament_rack_nozzle_diameter", many(&["0.6", "0", "0"]));
        let grouped = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, false, &[]).unwrap();
        let grouping = grouped.grouping.unwrap();
        assert_eq!(grouping.result.nozzle_map(), [2, 0, 0]);
        assert_eq!(grouping.filament_map, [2, 1, 1]);
        // Both sizes on the right: each on a place of its own size.
        rack.insert("filament_map", many(&["2", "2", "1"]));
        let grouped = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, false, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().result.nozzle_map(), [2, 1, 0]);
        // A pin on an automatic map (rules P and P2): the saved map puts
        // filament 1 on the left, which has no 0.6; it goes right, onto a
        // 0.6, the others kept off the right (RULE.md example 4).
        rack.insert(
            "filament_map_mode",
            edge_config::Value::One("Auto For Flush".into()),
        );
        rack.insert("filament_map", many(&["1", "2", "1"]));
        let grouped = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, false, &[]).unwrap();
        let grouping = grouped.grouping.unwrap();
        assert_eq!(grouping.filament_map, [2, 1, 1]);
        assert_eq!(grouping.result.nozzle_map(), [2, 0, 0]);
        // Objects one after another: the plate's map, filament 1 put right
        // and filament 2 moved off the right to the left.
        let grouped = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, true, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().filament_map, [2, 1, 1]);
        // So is a filament the plate's map has no entry for yet.
        let mut short = rack.clone();
        short.insert("filament_map", many(&["2", "1"]));
        let grouped = group(&short, vec![vec![0, 1, 2]; 3], &NONE, None, true, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().filament_map, [2, 1, 1]);
        // ... where the moved map is checked for reach (review change R1):
        // filament 1, moved right (x 25-350), prints a part at x 10-50.
        let part = |x: f64| vec![[x, 100.0], [x + 40.0, 100.0], [x + 40.0, 120.0], [x, 120.0]];
        let inside = [(0, part(100.0), 20.0, 0), (1, part(10.0), 20.0, 1)];
        group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, true, &inside).unwrap();
        let outside = [(0, part(100.0), 20.0, 0), (0, part(10.0), 20.0, 1)];
        let said = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, true, &outside)
            .unwrap_err()
            .to_string();
        assert!(
            said.starts_with(
                "Filament 1 is assigned to the right nozzle, but object 2 is outside what that \
                 nozzle can reach (X:25-350, Y:0-320, Z:0-325)."
            ),
            "{said}"
        );
        // Its pin holds it there: the other nozzle is no way out.
        assert!(said.contains("or remove the filament's rack nozzle size."));
        // So is a map set by hand, one after another or not, as the
        // reference checks it; one that keeps the part left is taken.
        let mut manual = rack.clone();
        manual.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        manual.insert("filament_map", many(&["2", "1", "1"]));
        for by_object in [true, false] {
            let layers = vec![vec![0, 1, 2]; 3];
            let said = group(&manual, layers.clone(), &NONE, None, by_object, &outside)
                .unwrap_err()
                .to_string();
            assert!(said.contains("object 2 is outside"), "{said}");
            group(&manual, layers, &NONE, None, by_object, &inside).unwrap();
        }
        // Nozzle Manual is a map set by hand (review change R3): grouped as
        // Manual, the pin read through it, not regrouped.
        let mut nozzle_manual = manual.clone();
        nozzle_manual.insert(
            "filament_map_mode",
            edge_config::Value::One("Nozzle Manual".into()),
        );
        let grouped = group(
            &nozzle_manual,
            vec![vec![0, 1, 2]; 3],
            &NONE,
            None,
            false,
            &[],
        )
        .unwrap();
        assert_eq!(grouped.grouping.unwrap().result.nozzle_map(), [2, 0, 0]);
        nozzle_manual.insert("filament_map", many(&["1", "2", "1"]));
        let said = group(
            &nozzle_manual,
            vec![vec![0, 1, 2]; 3],
            &NONE,
            None,
            false,
            &[],
        )
        .unwrap_err()
        .to_string();
        assert!(said.contains("but the Left extruder has none"), "{said}");
        // Two filaments (h2c4_two_auto_pn).
        rack.insert(
            "filament_map_mode",
            edge_config::Value::One("Auto For Flush".into()),
        );
        rack.insert("filament_map", many(&["1", "1", "1"]));
        let grouped = group(&rack, vec![vec![0, 1]; 3], &NONE, None, false, &[]).unwrap();
        let grouping = grouped.grouping.unwrap();
        assert_eq!(grouping.filament_map[0], 2);
        assert_eq!(grouping.result.nozzle_map()[0], 2);
        // A pin no extruder can take: refused (E1).
        rack.insert("filament_rack_nozzle_diameter", many(&["0.8", "0", "0"]));
        let said = group(&rack, vec![vec![0, 1]; 3], &NONE, None, false, &[])
            .unwrap_err()
            .to_string();
        assert!(said.contains("but no extruder has one"), "{said}");
    }

    /// Before the walls are laid an automatic map goes by the sizes the
    /// nozzles really have: a 0.4 on the left, a rack of 0.6 and 0.4 on the
    /// right. Whichever filament is pinned to 0.4, which either side has,
    /// the right is left with one size (FilamentMapDecision.cpp
    /// `decide_filament_map`); kept there by a slot, the two sizes stay, as
    /// one filament has to go left.
    #[test]
    fn one_nozzle_size_is_left_on_the_rack_where_it_can_be() {
        let mut rack = h2d();
        for (key, values) in [
            ("nozzle_diameter", &["0.4", "0.4"][..]),
            ("filament_nozzles_true_sizes", &["0.4", "0.6"]),
            ("extruder_max_nozzle_count", &["1", "6"]),
            ("extruder_rack_nozzle_diameter", &["", "0.4,0.4"]),
            ("extruder_rack_nozzle_override", &["", "0.6,0.6,0.4,0.4"]),
            ("filament_colour", &["#FFFFFF", "#202020", "#C12E1F"]),
            ("filament_diameter", &["1.75", "1.75", "1.75"]),
            (
                "flush_volumes_matrix",
                &["0", "199", "199", "639", "0", "199", "639", "639", "0"],
            ),
        ] {
            rack.insert(key, many(values));
        }
        let mut on_the_right = 0;
        for pinned in 0..3 {
            let mut pins = ["0"; 3];
            pins[pinned] = "0.4";
            rack.insert("filament_rack_nozzle_diameter", many(&pins));
            let grouped = group(&rack, vec![vec![0, 1, 2]; 3], &NONE, None, false, &[]).unwrap();
            let grouping = grouped.grouping.unwrap();
            let sizes: BTreeSet<String> = (grouping.result.nozzle_map().iter())
                .map(|place| &grouping.result.nozzles[*place as usize])
                .filter(|nozzle| nozzle.extruder_id == 1)
                .map(|nozzle| nozzle.diameter.clone())
                .collect();
            assert_eq!(sizes.len(), 1, "{pinned}: {:?}", grouping.filament_map);
            on_the_right += (grouping.filament_map.iter())
                .filter(|extruder| **extruder == 2)
                .count();
        }
        assert!(on_the_right >= 3);
    }

    /// Copies printed one after another take the plate's own map, the
    /// grouping mode notwithstanding (work/tower/h2, h2_seq_auto: the
    /// reference writes `filament_map = 1,1` with Auto For Flush).
    #[test]
    fn objects_one_after_another_take_the_plates_map() {
        let mut settings = h2d();
        settings.insert(
            "filament_map",
            edge_config::Value::Many(vec!["1".into(), "1".into()]),
        );
        let grouped = group(&settings, vec![vec![0, 1]; 3], &NONE, None, true, &[]).unwrap();
        let grouping = grouped.grouping.unwrap();
        assert_eq!(grouping.filament_map, [1, 1]);
        assert_eq!(nozzle_map(&settings, &grouping).nozzles, [0, 0]);
        // A part that map gives to a nozzle that cannot reach it is refused:
        // the right one starts at x 25. With the tower, or layer by layer,
        // the grouping keeps the filament off that nozzle.
        settings.insert(
            "filament_map",
            edge_config::Value::Many(vec!["1".into(), "2".into()]),
        );
        let part = |x: f64| vec![[x, 100.0], [x + 40.0, 100.0], [x + 40.0, 120.0], [x, 120.0]];
        let layers = vec![vec![0, 1]; 3];
        for (filament, x, refused) in [(1, 10.0, true), (1, 30.0, false), (0, 10.0, false)] {
            let parts = [(filament, part(x), 20.0, 0)];
            let grouped = group(&settings, layers.clone(), &NONE, None, true, &parts);
            assert_eq!(grouped.is_err(), refused, "filament {filament} at {x}");
        }
    }

    /// Nozzles of two sizes with a map set by hand group as the map says
    /// (`crate::nozzle_process` gives each nozzle its own size's process).
    #[test]
    fn nozzles_of_two_sizes_keep_the_map_set_by_hand() {
        let mut mixed = h2d();
        mixed.insert(
            "nozzle_diameter",
            edge_config::Value::Many(vec!["0.4".into(), "0.6".into()]),
        );
        mixed.insert(
            "filament_map_mode",
            edge_config::Value::One("Manual".into()),
        );
        mixed.insert(
            "filament_map",
            edge_config::Value::Many(vec!["2".into(), "1".into()]),
        );
        let grouped = group(&mixed, vec![vec![0, 1]], &NONE, None, false, &[]).unwrap();
        assert_eq!(grouped.grouping.unwrap().filament_map, [2, 1]);
    }

    #[test]
    fn the_default_flushing_volumes_do_for_any_number_of_filaments() {
        let four: Vec<f64> = (0..16)
            .map(|at| if at % 5 == 0 { 0.0 } else { 280.0 })
            .collect();
        assert_eq!(for_as_many(four.clone(), 1, 2), [0.0]);
        assert_eq!(for_as_many(four.clone(), 2, 2), [0.0, 280.0, 280.0, 0.0]);
        assert_eq!(for_as_many(four.clone(), 4, 2), four);
        // One that says something of its own is not cut to fit.
        let mut own = four;
        own[1] = 199.0;
        assert_eq!(for_as_many(own.clone(), 2, 2), own);
    }

    #[test]
    fn filaments_without_colours_are_counted_too() {
        let count = |json: &str| filament_count(&Settings::from_json(json).unwrap());
        assert_eq!(count(r#"{"filament_diameter": ["1.75", "1.75"]}"#), 2);
        assert_eq!(
            count(r##"{"filament_colour": ["#FFFFFF"], "filament_diameter": ["1.75", "1.75"]}"##),
            2
        );
    }
}
