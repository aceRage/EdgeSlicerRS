//! The same for a rack whose hotends count as extruders (the H3C and P3C,
//! `handle_hotend_as_extruder`; PreCoolingInjector.cpp
//! `build_by_filament_chains`, `inject_hotend_cooling_heating_command`):
//! several filaments may share a hotend, so what idles is a filament, from
//! its use to its next. A hotend in the rack cools slower than one on the
//! toolhead (`hotend_cooling_rate_on_rack`) and no further than
//! `min_temperature_when_ec`; one not used yet is cold, and one never used
//! again is left to cool. A cooling goes in front of the change G-code, which
//! binds the hotends `M104 I<filament>` finds, and a heating never into it.

use std::collections::BTreeMap;

use super::{ExtruderBlock, FilamentBlock, FreeBlock, Injector, Usage};

/// The idle stretches of each filament (`build_by_filament_chains`).
pub(super) fn by_filament_chains(usage: &Usage) -> Vec<FreeBlock> {
    let mut free = super::by_filament_blocks(usage, |block| block.filament);
    let uses = &usage.filament_blocks;
    for idle in &mut free {
        let before = (uses.iter())
            .find(|used| used.filament == idle.last_filament && used.upper == idle.lower);
        let after = (uses.iter())
            .find(|used| used.filament == idle.next_filament && used.lower == idle.upper);
        across_a_nozzle_change(idle, before, after, usage);
    }
    free.sort_by_key(|b| (b.lower, b.upper));
    free
}

/// `attach_nc_bounds_if_gap_crosses_nozzle_change`: a filament put away
/// through a nozzle change cools from there on and not from the `T`, and only
/// one that comes back through a nozzle change may stop short of its
/// temperature.
fn across_a_nozzle_change(
    idle: &mut FreeBlock,
    before: Option<&FilamentBlock>,
    after: Option<&FilamentBlock>,
    usage: &Usage,
) {
    let left = |change: &&ExtruderBlock| {
        before.is_some_and(|used| {
            change.end_filament == used.filament
                && change.end < usage.end_start
                && change.start < used.upper
                && change.end > used.lower
        })
    };
    if let Some(change) = usage.extruder_blocks.iter().find(left) {
        if change.post_start < change.post_end {
            idle.partial_lower = change.post_start;
            idle.partial_upper = change.post_end;
        }
        if change.end < idle.upper {
            idle.lower = change.end;
        }
        if change.end_nozzle >= 0 {
            idle.last_nozzle = change.end_nozzle;
        }
    }
    let from = before.map_or(usage.start_end, |used| used.upper);
    let came = |change: &&ExtruderBlock| {
        after.is_some_and(|used| {
            change.start_filament == used.filament
                && change.start > usage.start_end
                && change.start >= from
                && change.start < used.lower
                && change.end >= used.lower
        })
    };
    if let Some(change) = usage.extruder_blocks.iter().find(came) {
        idle.ignore_cooling_before_tower = change.ignore_cooling_before_tower;
    }
}

impl Injector<'_> {
    /// The skippable block `line` is in: a timelapse's or a change's.
    fn skipped(&self, line: usize) -> Option<(usize, usize)> {
        let after = self.skippable.partition_point(|(start, _)| *start <= line);
        let block = self.skippable[after.checked_sub(1)?];
        (line <= block.1).then_some(block)
    }

    /// The line itself, or the last one in front of the skippable block it
    /// is in.
    fn in_front(&self, mut line: usize) -> Option<usize> {
        while let Some((start, _)) = self.skipped(line) {
            line = start.checked_sub(1)?;
        }
        Some(line)
    }

    /// The line itself, or the first one behind the skippable block it is in.
    fn behind(&self, mut line: usize) -> usize {
        while let Some((_, end)) = self.skipped(line) {
            line = end + 1;
        }
        line
    }

    /// `inject_hotend_cooling_heating_command`.
    pub(super) fn inject_hotend(
        &self,
        out: &mut BTreeMap<usize, Vec<String>>,
        block: &FreeBlock,
        mut current: f64,
        target: f64,
        pre_cooling: bool,
        pre_heating: bool,
    ) {
        let p = self.params;
        let moves = self.moves;
        if (!pre_cooling && !pre_heating) || block.upper <= block.lower {
            return;
        }
        let last = usize::try_from(block.last_filament).ok();
        let degrees = |list: &[i32]| last.and_then(|f| list.get(f).copied()).unwrap_or(0);
        let (hot, cool) = (degrees(&p.temperatures), degrees(&p.pre_cooling));
        let while_ramming =
            pre_cooling && cool > 0 && cool < hot && block.partial_upper > block.partial_lower;
        let (mut free_from, mut cool_at) = (block.lower, block.lower);
        if pre_cooling {
            free_from = self.behind(block.lower);
            if free_from >= block.upper {
                return;
            }
            cool_at = self.in_front(block.lower).unwrap_or(free_from);
        }
        let lower = self.move_at(free_from);
        let Some(upper) = self.move_at(block.upper).checked_sub(1) else {
            return;
        };
        let since = |at: usize| at.checked_sub(1).map_or(0.0, |before| moves[before].1);
        if lower == moves.len() || lower >= upper {
            return;
        }
        let gap = moves[upper].1 - since(lower);
        let ramming = match self.move_at(block.partial_upper).checked_sub(1) {
            Some(to) => moves[to].1 - since(self.move_at(block.partial_lower)),
            None => 0.0,
        };

        let extruder = (self.group)
            .extruder_of_nozzle(block.last_nozzle)
            .unwrap_or(0);
        let rate = |rates: &[f64]| rates.get(extruder).copied().unwrap_or(2.0);
        let heating_rate = rate(&p.heating_rate);
        let rack_rate = rate(&p.rack_cooling_rate);
        let floor = (last.and_then(|f| p.idle_floor.get(f).copied())).unwrap_or(0.0);

        let mut add = |line: usize, lines: &[String]| {
            out.entry(line).or_default().extend_from_slice(lines);
        };
        // A filament with no next use names itself.
        let named = |filament: i32| match filament {
            -1 => block.next_filament,
            own => own,
        };
        let cooling = |temperature: i32, comment: &str| {
            let filament = named(block.last_filament);
            [
                // Only a cooling waits for the moves before it.
                "M400\n".to_owned(),
                format!("M104 I{filament} S{temperature} N0 C ;{comment}\n"),
            ]
        };
        let heating = || {
            let next = block.next_filament;
            let rack = match p.nozzle_count.get(extruder) {
                Some(count) if *count > 1 => " N R",
                _ => "",
            };
            [
                format!("M632 S{next}{rack} W\n"),
                format!(
                    "M104 I{next} S{} N0 W ;Multi extruder pre heating\n",
                    target as i32
                ),
                "M633\n".to_owned(),
            ]
        };

        if while_ramming {
            // PVA starts to cool with the ramming, so that it breaks low in
            // the hotend, however short that is.
            let brittle = last.is_some_and(|f| p.brittle.get(f) == Some(&true));
            let mut budget = f64::from(hot - cool);
            if !brittle {
                budget = budget.min(ramming * rate(&p.cooling_rate));
            }
            current = floor.max(current - current.min(budget));
            add(
                block.partial_lower,
                &cooling(
                    current as i32,
                    "Multi extruder pre cooling in post extrusion",
                ),
            );
            if brittle {
                // The change G-code turns the fan back off.
                add(
                    block.partial_lower,
                    &["M106 S255 ;Multi extruder pre cooling fan on\n".to_owned()],
                );
            }
        }
        const COOLING: &str = "Multi extruder pre cooling";
        if !pre_heating {
            // Not heated by the clock: it cools for as long as it idles, and
            // all the way where it is not needed again.
            let mut temperature = floor as i32;
            if usize::try_from(block.next_filament).is_ok_and(|f| f < p.temperatures.len()) {
                temperature = temperature.max(current as i32 - (gap * rack_rate) as i32);
            }
            if temperature < current as i32 {
                add(cool_at, &cooling(temperature, COOLING));
            }
            return;
        }
        // The last move at `time`, among those of the idle stretch.
        let end = moves[upper].1;
        let move_until = |time: f64| {
            let after = lower + moves[lower..=upper].partition_point(|(_, at)| *at <= time);
            (after > lower).then(|| after - 1)
        };
        if !pre_cooling {
            if target <= current {
                return;
            }
            let from = match move_until(end - (target - current) / heating_rate) {
                Some(at) => moves[at].0,
                None => block.lower,
            };
            if let Some(line) = self.in_front(from).filter(|line| *line >= block.lower) {
                add(line, &heating());
            }
            return;
        }
        // Down first, then up in time for the next use.
        let middle = floor.max(
            (current * heating_rate + target * rack_rate - gap * rack_rate * heating_rate)
                / (rack_rate + heating_rate),
        );
        let line = (move_until(end - (target - middle) / heating_rate))
            .and_then(|at| self.in_front(moves[at].0))
            .filter(|line| *line > free_from);
        let after = |line: usize| moves[lower..=upper].partition_point(|(id, _)| *id <= line);
        let Some((line, after)) =
            (line.map(|line| (line, lower + after(line)))).filter(|(_, after)| *after > lower)
        else {
            // No time to cool any further. What cooled while it rammed is
            // heated at once, where the reference writes no heating at all.
            if current < target {
                add(free_from, &heating());
            }
            return;
        };
        // Where the heating really goes says how long it cools.
        let seconds = moves[after - 1].1 - moves[lower].1;
        let temperature = (floor as i32).max(current as i32 - (seconds * rack_rate) as i32);
        add(cool_at, &cooling(temperature, COOLING));
        add(line, &heating());
    }
}
