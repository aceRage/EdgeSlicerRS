//! "Color Mixing Match" (MixedFilamentBatchDialog.cpp, Plater.cpp
//! `m_btn_batch_match`): each colour the project has, of a loaded filament or
//! of a mix, printed by the few filaments chosen, alone or mixed by twos and
//! threes, whichever comes nearest.
//!
//! The reference works on the filaments, the model and its paint in turn and
//! has no undo for it; here it is one `filament_edit`, `match`, and a step of
//! the history like the others. What it makes is worked out anew from the
//! same choice of filaments when it is taken over, not read from the page.

use std::collections::BTreeMap;

use edge_config::Kind;
use edge_config::mixed::{Match, Matcher, Row, Turns, colour_distance};
use edge_engine::{Bed, Failure, FlushBasis, Model};
use rayon::prelude::*;
use serde_json::{Value, json};

use super::filaments::FilamentChoices;
use super::i18n::tr;
use super::{Choices, File, Session, lock};

/// "Auto" prints with this many (`kFullSpectrumSlotCount`).
const SLOTS: usize = 4;
/// The filaments made to be mixed (MixedColorMatchHelpers.cpp
/// `kFullSpectrumBase`), and whose they are.
const SPECTRUM: &str = "Snapmaker PLA Full Spectrum @U1";
const VENDOR: &str = "Snapmaker";
/// Their colours where the profiles list none (`FULL_SPECTRUM_FALLBACK_COLORS`).
const SPARE: [(&str, &str); SLOTS] = [
    ("#08ABFB", "Cyan"),
    ("#D93B90", "Magenta"),
    ("#F9ED3D", "Yellow"),
    ("#9199A4", "Gray"),
];

/// At most this many colours are matched (`kMaxColors`).
const MOST_COLOURS: usize = 64;
/// A colour no further than this from a filament's is printed in it alone.
const SAME: f64 = 1.0;
/// Shares that print well: of two filaments, and the most of one of three
/// (MixedFilament.hpp `kMixedColorMatch…ComponentPercent`).
const LEAST: i32 = 15;
const MOST: i32 = 85;
const MOST_OF_THREE: i32 = 70;

/// The filaments to print with.
pub(super) enum With {
    /// "Manual": some of the loaded ones, any shares.
    Loaded(Vec<usize>),
    /// "Auto": four of these colours put into the first four, shares that
    /// print well.
    Colours(Vec<[u8; 3]>),
}

/// One colour of the project and what prints it.
pub(super) struct Found {
    /// The filaments and mixes that have this colour now.
    pub(super) from: Vec<usize>,
    pub(super) colour: [u8; 3],
    /// The filaments by number, with their shares; one alone where it has
    /// the colour itself.
    pub(super) parts: Vec<(usize, i32)>,
    pub(super) looks: [u8; 3],
    pub(super) distance: f64,
}

impl Found {
    /// Whether its shares are outside those that print well.
    fn is_uneven(&self) -> bool {
        let most = if self.parts.len() > 2 {
            MOST_OF_THREE
        } else {
            MOST
        };
        self.parts.len() > 1
            && (self.parts.iter()).any(|(_, share)| *share < LEAST || *share > most)
    }
}

/// `#RRGGBB`, whatever follows it.
pub(super) fn read(colour: &str) -> Option<[u8; 3]> {
    let digits = colour.strip_prefix('#').unwrap_or(colour);
    let two = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some([two(0)?, two(2)?, two(4)?])
}

pub(super) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// A colour, and the filaments that have it.
type Asked = ([u8; 3], Vec<usize>);

/// The project's colours, each once, with the numbers that have it.
fn asked(model: &Model) -> (Vec<Asked>, bool) {
    let mut asked: Vec<Asked> = Vec::new();
    for (at, colour) in super::mixed::colours(model).iter().enumerate() {
        let Some(colour) = read(colour) else { continue };
        match asked.iter_mut().find(|(held, _)| *held == colour) {
            Some((_, numbers)) => numbers.push(at + 1),
            None => asked.push((colour, vec![at + 1])),
        }
    }
    let over = asked.len() > MOST_COLOURS;
    asked.truncate(MOST_COLOURS);
    (asked, over)
}

/// What prints each colour of the project with these filaments, and whether
/// there were more colours than are matched.
pub(super) fn found(model: &Model, with: &With) -> Result<(Vec<Found>, bool), String> {
    let (numbers, palette, least, most) = match with {
        With::Loaded(numbers) => {
            let colours = model.filament_colours();
            let palette = (numbers.iter())
                .map(|number| {
                    (number.checked_sub(1).and_then(|at| colours.get(at)))
                        .and_then(|colour| read(colour))
                        .ok_or_else(|| format!("filament {number} has no colour to mix"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            (numbers.clone(), palette, 0, 100)
        }
        With::Colours(colours) => ((1..=colours.len()).collect(), colours.clone(), LEAST, MOST),
    };
    let mut chosen = numbers.clone();
    chosen.sort_unstable();
    chosen.dedup();
    if chosen.len() < 2 || chosen.len() != numbers.len() {
        return Err(tr("A mix needs two different filaments."));
    }
    let matcher = Matcher::new(&palette, least, most)
        .ok_or_else(|| tr("A mix needs two different filaments."))?;
    let (asked, over) = asked(model);
    let found: Vec<Option<Found>> = asked
        .into_par_iter()
        .map(|(colour, from)| {
            let alone = (palette.iter().enumerate())
                .map(|(at, held)| (at, colour_distance(colour, *held)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, distance)| *distance < SAME);
            if let Some((at, distance)) = alone {
                return Some(Found {
                    from,
                    colour,
                    parts: vec![(numbers[at], 100)],
                    looks: palette[at],
                    distance,
                });
            }
            let Match {
                parts,
                colour: looks,
                distance,
            } = matcher.best(colour)?;
            // The numbers of the project's filaments, not of those chosen.
            let parts = parts
                .iter()
                .map(|(at, share)| (numbers[*at], *share))
                .collect();
            Some(Found {
                from,
                colour,
                parts,
                looks,
                distance,
            })
        })
        .collect();
    let found: Vec<Found> = found.into_iter().flatten().collect();
    if found.is_empty() {
        return Err("no mix of these filaments comes near the project's colours".into());
    }
    Ok((found, over))
}

/// The row of a mix (`populate_mixed_filaments_from_mappings`), made of `held`
/// where a mix of the project's is made anew.
fn row(parts: &[(usize, i32)], held: Option<&Row>) -> Row {
    let share = |at: usize| f64::from(parts[at].1);
    let of_b = (100.0 * share(1) / (share(0) + share(1))).round() as i32;
    let mut row = Row::pair(parts[0].0, parts[1].0, of_b.clamp(1, 99));
    if parts.len() > 2 {
        row.ids = parts.iter().map(|(filament, _)| *filament).collect();
        row.weights = parts.iter().map(|(_, share)| *share).collect();
        row.turns = Turns::Cycle;
    }
    // The page of the reference's window it belongs to, `MODE_MATCH`.
    row.page = 2;
    if let Some(held) = held {
        row.id = held.id;
        row.way = held.way;
        row.in_order = held.in_order;
    }
    row
}

/// The project's mixes with those found among them, and the number each old
/// filament and mix prints in after (that of filament 1 first): a mix made by
/// hand behind a colour is made anew where it stands, any other is added.
/// `left` counts the colours there was no room for, which print as they did.
pub(super) struct Taken {
    pub(super) rows: Vec<Row>,
    pub(super) to: Vec<usize>,
    pub(super) left: usize,
}

pub(super) fn taken(model: &Model, found: &[Found], most: usize) -> Taken {
    let mixed = model.mixed();
    let loaded = model.filament_count();
    let mut rows = mixed.rows().to_vec();
    let mut on = mixed.count();
    let mut to: Vec<usize> = (1..=on).collect();
    // Equal mixes are one.
    let mut made: BTreeMap<Vec<(usize, i32)>, usize> = BTreeMap::new();
    // By the row's place: numbers are counted once all rows are there.
    let mut wanted: Vec<(&Found, Option<usize>)> = Vec::new();
    let mut left = 0;
    for one in found {
        if one.parts.len() < 2 {
            wanted.push((one, None));
            continue;
        }
        if let Some(at) = made.get(&one.parts) {
            wanted.push((one, Some(*at)));
            continue;
        }
        let held = (one.from.iter())
            .filter_map(|number| mixed.row(*number))
            .find(|row| row.custom)
            .and_then(|row| rows.iter().position(|other| other.id == row.id));
        let at = match held {
            Some(at) => {
                rows[at] = row(&one.parts, Some(&rows[at]));
                at
            }
            None if on >= most => {
                left += 1;
                continue;
            }
            None => {
                rows.push(row(&one.parts, None));
                on += 1;
                rows.len() - 1
            }
        };
        made.insert(one.parts.clone(), at);
        wanted.push((one, Some(at)));
    }
    let number = |at: usize| loaded + rows[..=at].iter().filter(|row| row.is_on()).count();
    for (one, at) in wanted {
        let target = at.map_or(one.parts[0].0, number);
        for from in &one.from {
            if let Some(slot) = to.get_mut(from - 1) {
                *slot = target;
            }
        }
    }
    Taken { rows, to, left }
}

/// What the page is told (`filament_match`): each colour with what prints it.
pub(super) fn told(model: &Model, with: &With) -> Result<Value, String> {
    let (found, over) = found(model, with)?;
    let rows: Vec<Value> = (found.iter())
        .map(|one| {
            json!({
                "from": one.from,
                "colour": hex(one.colour),
                "parts": one.parts,
                "looks": hex(one.looks),
                "distance": one.distance,
                "uneven": matches!(with, With::Loaded(_)) && one.is_uneven(),
            })
        })
        .collect();
    let left = taken(model, &found, MOST_COLOURS).left;
    Ok(json!({ "rows": rows, "over": over, "left": left }))
}

impl With {
    /// The choice the page sends: `mode` "manual" with `filaments`, or "auto"
    /// with four `colours`.
    pub(super) fn asked(args: &Value) -> Result<Self, String> {
        let list = |key: &str| {
            (args.get(key).and_then(Value::as_array))
                .ok_or_else(|| format!("{key}: a list is needed"))
        };
        match super::needed(args, "mode")? {
            "manual" => (list("filaments")?.iter())
                .map(|number| {
                    number
                        .as_u64()
                        .map(|number| number as usize)
                        .ok_or("filaments: numbers are needed")
                })
                .collect::<Result<_, _>>()
                .map(Self::Loaded)
                .map_err(str::to_owned),
            "auto" => {
                let colours: Vec<[u8; 3]> = (list("colours")?.iter())
                    .map(|colour| {
                        colour
                            .as_str()
                            .and_then(read)
                            .ok_or("colours: #RRGGBB is needed")
                    })
                    .collect::<Result<_, _>>()?;
                if colours.len() != SLOTS {
                    return Err("colours: four are needed".into());
                }
                Ok(Self::Colours(colours))
            }
            other => Err(format!("there is no way to match named {other}")),
        }
    }
}

/// Takes a match over (Plater.cpp l.3300 to 3690): the colours printed in what
/// comes nearest to them, and what nothing prints in any more taken out.
/// Answers what each old number is now, 0 for one that is gone.
pub(super) fn apply(
    model: &mut Model,
    wanted: &mut FilamentChoices,
    with: &With,
    presets: &[Option<String>],
    bed: Option<&Bed>,
    basis: &dyn Fn(usize) -> FlushBasis,
) -> Result<Vec<usize>, String> {
    let failed = |error: Failure| error.to_string();
    let (mut found, _) = found(model, with)?;
    let before = model.filament_count();
    let old = model.mixed().count().max(before);
    let mut now: Vec<usize> = (1..=old).collect();
    let mut kept: Vec<usize> = match with {
        With::Loaded(numbers) => numbers.clone(),
        With::Colours(colours) => {
            // The first four are these from here on; there are as many at least.
            let count = before.max(SLOTS);
            let basis = basis(count);
            for colour in colours.iter().take(count).skip(before) {
                model
                    .add_filament(bed, &hex(*colour), &basis)
                    .map_err(failed)?;
            }
            for (at, colour) in colours.iter().enumerate() {
                model
                    .set_filament_colour(bed, at + 1, &hex(*colour), Some(&basis))
                    .map_err(failed)?;
            }
            let more = count - before;
            let on = |number: usize| {
                if number > before {
                    number + more
                } else {
                    number
                }
            };
            now.iter_mut().for_each(|number| *number = on(*number));
            for one in &mut found {
                one.from.iter_mut().for_each(|number| *number = on(*number));
            }
            if let Some(last) = wanted.presets.last().cloned() {
                wanted.presets.resize(count, last);
                for (held, preset) in wanted.presets.iter_mut().zip(presets) {
                    if let Some(preset) = preset {
                        held.clone_from(preset);
                    }
                }
            }
            // What was set over a filament's preset is not the new one's.
            wanted.over.iter_mut().take(SLOTS).for_each(BTreeMap::clear);
            (1..=SLOTS).collect()
        }
    };
    let Taken { rows, to, .. } = taken(model, &found, MOST_COLOURS);
    model.set_mixed(bed, rows).map_err(failed)?;
    model.print_in(bed, &to);
    // A colour with no place among them prints as it did: in its filament, or
    // its mix with all it is made of.
    let matched: Vec<usize> = found
        .iter()
        .flat_map(|one| one.from.iter().copied())
        .collect();
    let used = |number: usize| {
        to.iter()
            .enumerate()
            .any(|(at, target)| *target == number && now.contains(&(at + 1)))
    };
    let mixed = model.mixed();
    let mixes: Vec<(usize, Row)> = mixed
        .numbered()
        .map(|(number, row)| (number, row.clone()))
        .collect();
    for number in
        (1..=model.filament_count()).filter(|number| used(*number) && !matched.contains(number))
    {
        kept.push(number);
    }
    let rows: Vec<Row> = (mixed.rows().iter())
        .filter(|row| {
            (mixes.iter().find(|(_, held)| held.id == row.id))
                .is_none_or(|(number, _)| used(*number))
        })
        .cloned()
        .collect();
    for (number, _) in mixes.iter().filter(|(number, _)| used(*number)) {
        kept.extend(mixed.made_of(*number));
    }
    let after = |now: &mut Vec<usize>, table: &[usize]| {
        for number in now.iter_mut().filter(|number| **number > 0) {
            *number = table.get(*number - 1).copied().unwrap_or(0);
        }
    };
    after(&mut now, &to);
    let table = model.renumbered_by_mixing(&rows);
    model.set_mixed(bed, rows).map_err(failed)?;
    after(&mut now, &table);
    for gone in (1..=model.filament_count())
        .rev()
        .filter(|number| !kept.contains(number))
    {
        let table = model.renumbered_by_removing(gone, None);
        model.remove_filament(bed, gone, None).map_err(failed)?;
        after(&mut now, &table);
        if gone <= wanted.presets.len() {
            wanted.presets.remove(gone - 1);
        }
        if gone <= wanted.over.len() {
            wanted.over.remove(gone - 1);
        }
    }
    Ok(now)
}

/// One colour of a filament made to be mixed.
pub(super) struct Official {
    colour: [u8; 3],
    name: String,
    family: String,
}

/// The colours in a vendor's `filaments_colours.json` of filaments made to be
/// mixed, by name (FilamentColorLibrary.cpp `BuildFullSpectrumPalette`).
fn listed(text: &str) -> Vec<Official> {
    let list: Value = serde_json::from_str(text).unwrap_or_default();
    let mut found = Vec::new();
    let of = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    for filament in list["filaments"].as_array().into_iter().flatten() {
        let spectrum = (of(filament, "filament_type").to_lowercase()).contains("full spectrum");
        if !spectrum || filament["enabled"] == json!(false) {
            continue;
        }
        for kind in filament["filament_color"].as_array().into_iter().flatten() {
            // One of two colours, or running from one to another, is no colour to mix.
            let [Value::String(colour)] = kind["filament_color"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
            else {
                continue;
            };
            if let Some(colour) = read(colour).filter(|_| kind["enabled"] != json!(false)) {
                found.push(Official {
                    colour,
                    name: of(&kind["color_name"], "en"),
                    family: of(filament, "filament_name"),
                });
            }
        }
    }
    let key =
        |one: &Official| format!("{} {} {}", one.family, one.name, hex(one.colour)).to_lowercase();
    found.sort_by_key(key);
    found
}

/// Which of them the four are at first: a cyan, a magenta, a yellow and a white
/// one, else the first not taken (`DefaultFullSpectrumSelections`).
fn first_four(palette: &[Official]) -> Vec<usize> {
    let mut slots: Vec<Option<usize>> = Vec::new();
    for word in ["cyan", "magenta", "yellow", "white"] {
        let fits = |at: &usize| {
            !slots.contains(&Some(*at)) && palette[*at].name.to_lowercase().contains(word)
        };
        let all = || (0..palette.len()).filter(fits);
        slots.push(
            all()
                .find(|at| palette[*at].family == SPECTRUM)
                .or_else(|| all().next()),
        );
    }
    let mut spare = (0..palette.len()).filter(|at| !slots.contains(&Some(*at)));
    let rest: Vec<Option<usize>> = spare.by_ref().map(Some).collect();
    let mut rest = rest.into_iter();
    (slots.into_iter())
        .filter_map(|slot| slot.or_else(|| rest.next().flatten()))
        .collect()
}

impl Session {
    /// `filament_match`: what a match would do (`mode` "manual" or "auto"), or
    /// what "Auto" has to choose from ("palette").
    pub(super) fn filament_match(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let Some(file) = stage.file.as_deref() else {
            return Err(tr(
                "No model detected. Import a multi-color model to continue.",
            ));
        };
        if args.get("mode").and_then(Value::as_str) == Some("palette") {
            let palette = self.official(&choices, Some(file));
            let entries: Vec<Value> = (palette.iter())
                .map(|one| {
                    json!({
                        "colour": hex(one.colour),
                        "name": one.name,
                        "family": one.family,
                        "preset": self.preset_of(&choices, &one.family),
                    })
                })
                .collect();
            return Ok(json!({ "palette": entries, "slots": first_four(&palette) }));
        }
        let with = With::asked(args)?;
        // Not to be had with this choice: said where it is made.
        Ok(told(&file.model, &with).unwrap_or_else(|error| json!({ "error": error })))
    }

    /// The colours "Auto" can print with: none where the vendor has no such
    /// filament for the printer's nozzle
    /// (`full_spectrum_preset_exists_for_current_nozzle`).
    fn official(&self, choices: &Choices, file: Option<&File>) -> Vec<Official> {
        let nozzle = (self.sliced_with(choices, file))
            .and_then(|settled| settled.floats("nozzle_diameter").ok()??.first().copied()?);
        let made = nozzle.is_some_and(|nozzle| {
            let name = format!("{SPECTRUM} {nozzle:.1} nozzle");
            (self.shelf(VENDOR)).is_ok_and(|shelf| shelf.knows(Kind::Filament, &name))
        });
        if !made {
            return Vec::new();
        }
        let list = (lock(&self.state).library.as_ref()).map(|library| {
            library
                .dir()
                .join(VENDOR)
                .join("filament/filaments_colours.json")
        });
        let palette = list
            .and_then(|list| std::fs::read_to_string(list).ok())
            .map_or_else(Vec::new, |text| listed(&text));
        if palette.len() >= SLOTS {
            return palette;
        }
        (SPARE.iter())
            .filter_map(|(colour, name)| {
                Some(Official {
                    colour: read(colour)?,
                    name: (*name).to_owned(),
                    family: SPECTRUM.to_owned(),
                })
            })
            .collect()
    }

    /// The preset the project's printer is offered for filaments of `family`
    /// (`find_selectable_full_spectrum_family_preset`).
    fn preset_of(&self, choices: &Choices, family: &str) -> Option<String> {
        let shelf = self.shelf(choices.vendor.as_deref()?).ok()?;
        let offered = self.offered_in(&shelf, choices.machine.as_deref()?, &choices.inside);
        let size = |name: &String| {
            (name.strip_prefix(family)).is_some_and(|rest| rest.ends_with(" nozzle"))
        };
        offered.filaments.into_iter().find(size)
    }

    /// The presets of the colours chosen for "Auto", none for one that has none.
    pub(super) fn presets_with(
        &self,
        choices: &Choices,
        file: Option<&File>,
        with: &With,
    ) -> Vec<Option<String>> {
        let With::Colours(colours) = with else {
            return Vec::new();
        };
        let palette = self.official(choices, file);
        (colours.iter())
            .map(|colour| {
                let one = palette.iter().find(|one| one.colour == *colour)?;
                self.preset_of(choices, &one.family)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
