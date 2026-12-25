//! Two settings with an editor of their own: "Max flow by layer height"
//! (FlowTableField.cpp), rows of a layer height, a flow and the speed that
//! flow is, and "Flow Compensation Model" (CurveEditorDialog.cpp with
//! SmallAreaInfillFlowCompensationModel.cpp and CurveModel.cpp), a curve
//! through points. Neither call changes a project: each answers with the
//! setting's text as an edit makes it, which the page then sets as any
//! other setting.

use std::path::Path;

use edge_config::Settings;
use edge_gcode::{FlowTable, ShareCurve};
use serde_json::{Value, json};

use super::{Book, Session, filament_rules, lock, overrides, pages, plain};
use crate::api::{
    i18n::{fill, tr},
    menu, needed,
};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 2] = ["flow_table", "flow_curve"];

/// What a person types as a number, with a point or a comma.
fn typed(text: &str) -> Option<f64> {
    let text: String = text.split_whitespace().collect();
    let number: f64 = text.replace(',', ".").parse().ok()?;
    number.is_finite().then_some(number)
}

/// A text given, an empty one too.
fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    (args.get(key).and_then(Value::as_str)).ok_or_else(|| format!("{key} was not given"))
}

/// A number with at most this many places.
pub(in crate::api) fn short(number: f64, places: i32) -> String {
    let scale = 10f64.powi(places);
    plain((number * scale).round() / scale)
}

/// The section of a line this wide at a layer height; one no wider than high
/// is taken as an ellipse (`extrusion_line_area`).
pub(in crate::api) fn line_area(width: f64, height: f64) -> f64 {
    let round = std::f64::consts::FRAC_PI_4;
    if width > height {
        height * (width - height * (1.0 - round))
    } else {
        round * width * height
    }
}

/// What a filament's table is shown against: the outer wall's line and the
/// filament's flow ratio, which make a flow a speed, and the rows shown
/// while it has none (Tab.cpp `update_adaptive_flow_table`).
struct Beside {
    width: f64,
    ratio: f64,
    without: FlowTable,
}

impl Beside {
    fn of(settled: &Settings, filament: usize) -> Self {
        let own = |key: &str| filament_rules::entry(settled, filament, key);
        let number = |key: &str| own(key).parse::<f64>().unwrap_or(0.0);
        let nozzle = (settled.floats("nozzle_diameter").ok().flatten())
            .and_then(|all| all.first().copied().flatten())
            .unwrap_or(0.4);
        let width = ["outer_wall_line_width", "line_width"]
            .iter()
            .filter_map(|key| settled.float_or_percent(key).ok().flatten())
            .map(|width| width.resolve(nozzle))
            .find(|width| *width > 0.0)
            .unwrap_or_else(|| edge_extrusion::Flow::auto_width(nozzle));
        let ratio = Some(number("filament_flow_ratio")).filter(|ratio| *ratio > 0.0);
        let height = settled.float("layer_height").ok().flatten().unwrap_or(0.2);
        Self {
            width,
            ratio: ratio.unwrap_or(1.0),
            without: FlowTable::of_filament(
                own("volumetric_speed_coefficients"),
                number("filament_max_volumetric_speed"),
                height,
                width,
                nozzle,
            ),
        }
    }

    /// The plastic of a mm of line at this layer height.
    fn area(&self, height: f64) -> f64 {
        line_area(self.width, height) * self.ratio
    }

    fn shown<'a>(&'a self, table: &'a FlowTable) -> &'a FlowTable {
        if table.rows().is_empty() {
            &self.without
        } else {
            table
        }
    }

    /// The table after an edit: `edit` a cell (`row`, `column`, `value`),
    /// `add` a row above the highest, or `remove` one. An edit that makes
    /// no table leaves it as it is, as the reference's cell shows its row
    /// again.
    fn edited(&self, table: &FlowTable, args: &Value) -> Result<FlowTable, String> {
        let mut next = self.shown(table).clone();
        let rows = next.rows().to_vec();
        let place = |row: &Value| {
            let row = row.as_u64().and_then(|row| usize::try_from(row).ok());
            row.filter(|row| *row < rows.len())
                .ok_or("there is no such row")
        };
        if let Some(edit) = args.get("edit").filter(|edit| !edit.is_null()) {
            let row = place(&edit["row"])?;
            let [height, flow] = rows[row];
            let Some(value) = typed(text(edit, "value")?) else {
                return Ok(table.clone());
            };
            let done = match needed(edit, "column")? {
                "height" => {
                    next.remove(row);
                    next.find(value).is_none() && next.set(value, flow)
                }
                "flow" => next.set(height, value),
                "speed" => next.set(height, value * self.area(height)),
                other => return Err(format!("there is no column {other}")),
            };
            // The same rows are no edit: a table is not made of them.
            if !done || next.rows() == rows {
                return Ok(table.clone());
            }
        } else if args["add"].as_bool() == Some(true) {
            // A step like the last one, with the highest row's flow: the
            // table still says the same.
            let [last, flow] = rows[rows.len() - 1];
            let step = match rows.len().checked_sub(2) {
                Some(before) => (last - rows[before][0]).max(0.01),
                None => 0.04,
            };
            if !next.set(last + step, flow) || next.rows().len() == rows.len() {
                return Ok(table.clone());
            }
        } else if let Some(row) = args.get("remove").filter(|row| !row.is_null()) {
            // The one row shown without a table is the limit itself.
            if table.rows().is_empty() && rows.len() < 2 {
                return Ok(table.clone());
            }
            next.remove(place(row)?);
        } else {
            return Ok(table.clone());
        }
        Ok(next)
    }
}

/// A point as it is typed: a length and a share.
type Row = [String; 2];

/// How near two points may be put, and the most there can be.
const APART: f64 = 0.0001;
const MOST: usize = 50;
const COLUMNS: [&str; 2] = ["extrusion_length", "flow_correction_factor"];

/// A place in the curve, in the places a point is written to.
fn place(number: f64) -> String {
    short(number, 4)
}

/// The points of a model's text, a line for each, blank ones left out
/// (`CurveModel::decode_rows`). A preset, and the reference's table of
/// defaults, has the line break before a point written out.
fn rows_of(text: &str) -> Vec<Row> {
    let text = text.replace("\\n", "\n").replace("\\r", "\n");
    (text.lines().map(str::trim))
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut cells = line.split(',').map(|cell| cell.trim().to_owned());
            [(); 2].map(|()| cells.next().unwrap_or_default())
        })
        .collect()
}

/// The points' numbers, or what is wrong and on which row
/// (`read_points`, `validate_points`).
fn points(rows: &[Row]) -> Result<Vec<[f64; 2]>, (&'static str, Option<usize>)> {
    let mut points: Vec<[f64; 2]> = Vec::new();
    for (at, [length, share]) in rows.iter().enumerate() {
        let (Some(length), Some(share)) = (typed(length), typed(share)) else {
            return Err(("Enter a finite number in each cell.", Some(at)));
        };
        points.push([length, share]);
    }
    if points.len() == 1 {
        return Err(("The model must contain at least two points.", None));
    }
    for (at, &[length, share]) in points.iter().enumerate() {
        let before = at.checked_sub(1).map(|before| points[before]);
        let wrong = match before {
            None if length != 0.0 => "The first extrusion length must be 0.",
            Some([last, _]) if length <= last => "Extrusion lengths must strictly increase.",
            Some([_, last]) if share <= last => "Flow correction factors must strictly increase.",
            _ if at + 1 == points.len() && share != 1.0 => {
                "The last flow correction factor must be 1."
            }
            _ => continue,
        };
        return Err((wrong, Some(at)));
    }
    Ok(points)
}

/// The least and the most a point can be moved to (`drag_bounds`): the
/// first stays at no length, the last at the whole share, any other between
/// its neighbours.
fn bounds(points: &[[f64; 2]], row: usize) -> [[f64; 2]; 2] {
    let (first, last) = (row == 0, row + 1 == points.len());
    let below = |axis: usize| match row.checked_sub(1) {
        Some(before) => points[before][axis] + APART,
        None => f64::MIN,
    };
    let above = |axis: usize| {
        points
            .get(row + 1)
            .map_or(f64::MAX, |next| next[axis] - APART)
    };
    [
        if first {
            [0.0; 2]
        } else {
            [below(0), above(0)]
        },
        if last { [1.0; 2] } else { [below(1), above(1)] },
    ]
}

fn moved(rows: &mut [Row], row: usize, to: [f64; 2]) {
    let Ok(mut all) = points(rows) else { return };
    if row >= all.len() {
        return;
    }
    let bounds = bounds(&all, row);
    let mut next = rows[row].clone();
    for axis in [0, 1] {
        let [least, most] = bounds[axis];
        // One the pointer has not moved stays as it is written.
        if to[axis] == all[row][axis] || least > most {
            continue;
        }
        let text = place(to[axis].clamp(least, most));
        let number: f64 = text.parse().unwrap_or(f64::NAN);
        if number >= least - APART / 100.0 && number <= most + APART / 100.0 {
            all[row][axis] = number;
            next[axis] = text;
        }
    }
    let was = std::mem::replace(&mut rows[row], next);
    if points(rows).is_err() {
        rows[row] = was;
    }
}

/// A point more, half way between two: after `row`, or in the nearest gap
/// with room for one (`insert_point`). Where it went.
fn added(rows: &mut Vec<Row>, row: usize) -> Option<usize> {
    let two = |a: &str, b: &str| [a.to_owned(), b.to_owned()];
    if rows.is_empty() {
        *rows = vec![two("0", "0"), two("10", "1")];
        return Some(0);
    }
    if rows.len() >= MOST {
        return None;
    }
    if rows.len() == 1 {
        // Beside a lone point: the end it is not (`insert_beside_point`).
        let [length, share] = [typed(&rows[0][0])?, typed(&rows[0][1])?];
        let longer = if length < 10.0 { 10.0 } else { length + 1.0 };
        for (at, point) in [
            (1, two(&place(longer), "1")),
            (0, two("0", &place((share - APART).min(0.0)))),
        ] {
            let mut next = rows.clone();
            next.insert(at, point);
            if points(&next).is_ok() {
                *rows = next;
                return Some(at);
            }
        }
        return None;
    }
    let all = points(rows).ok()?;
    let wanted = (row + 1).clamp(1, all.len() - 1);
    (0..all.len())
        .flat_map(|away| [wanted.checked_add(away), wanted.checked_sub(away)])
        .flatten()
        .filter(|at| (1..all.len()).contains(at))
        .find_map(|at| {
            let half = [0, 1].map(|axis| place((all[at - 1][axis] + all[at][axis]) / 2.0));
            let roomy = [0, 1].iter().all(|&axis| {
                let number: f64 = half[axis].parse().unwrap_or(f64::NAN);
                number - all[at - 1][axis] > APART * 0.99 && all[at][axis] - number > APART * 0.99
            });
            roomy.then(|| {
                rows.insert(at, half);
                at
            })
        })
}

/// The cells of a line of CSV, quoted ones too; none unless there are two
/// (`split_csv_row`).
fn csv_cells(line: &str, separator: char) -> Option<Row> {
    let mut cells: Vec<String> = Vec::new();
    let mut rest = line;
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        let mut cell = String::new();
        if let Some(quoted) = rest.strip_prefix('"') {
            rest = quoted;
            loop {
                let end = rest.find('"')?;
                cell.push_str(&rest[..end]);
                rest = &rest[end + 1..];
                match rest.strip_prefix('"') {
                    Some(more) => {
                        cell.push('"');
                        rest = more;
                    }
                    None => break,
                }
            }
            rest = rest.trim_start_matches([' ', '\t']);
            if !rest.is_empty() && !rest.starts_with(separator) {
                return None;
            }
        } else {
            let end = rest.find(separator).unwrap_or(rest.len());
            if rest[..end].contains('"') {
                return None;
            }
            cell.push_str(&rest[..end]);
            rest = &rest[end..];
        }
        cells.push(cell.trim().to_owned());
        match rest.strip_prefix(separator) {
            Some(more) => rest = more,
            None => break,
        }
    }
    cells.try_into().ok()
}

/// The points of a CSV file, or of the pairs a preset writes ("0,0;10,1"),
/// or what is wrong with it (`read_csv`).
fn read_csv(text: &str) -> Result<Vec<Row>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let alone = !text.trim().contains('\n');
    let refused = |line: Option<usize>, why: &str| match line {
        Some(line) => fill(&tr("CSV line %d: %s"), &[&line, &tr(why)]),
        None => tr(why),
    };
    let numbers = |row: &Row| typed(&row[0]).is_some() && typed(&row[1]).is_some();
    // The separator, and whether the lines are pairs with ";" after each.
    let mut form: Option<(char, bool)> = None;
    let mut found: Vec<(Row, usize)> = Vec::new();
    let mut header = false;
    for (at, line) in text.lines().map(str::trim).enumerate() {
        if line.is_empty() {
            continue;
        }
        let (separator, pairs) = *form.get_or_insert_with(|| {
            if !line.contains(';') {
                return (',', false);
            }
            let trial = csv_cells(line, ';').filter(numbers);
            let mut pairs = line.contains(',') && trial.is_none();
            // Two pairs on the only line read as one row with decimal
            // commas too; they are the pairs unless that row is a curve.
            if alone && trial.is_some_and(|row| row.iter().all(|cell| cell.contains(','))) {
                pairs = true;
            }
            (if pairs { ',' } else { ';' }, pairs)
        });
        let records: Vec<&str> = if pairs {
            line.split(';')
                .filter(|pair| !pair.trim().is_empty())
                .collect()
        } else {
            vec![line]
        };
        for record in records {
            let row = csv_cells(record, separator).ok_or_else(|| {
                refused(
                    Some(at + 1),
                    "CSV must contain exactly two columns per line.",
                )
            })?;
            let named = |names: [&str; 2]| {
                (row.iter().zip(names)).all(|(cell, name)| cell.eq_ignore_ascii_case(name))
            };
            if found.is_empty() && !header && (named(COLUMNS) || named(["x", "y"])) {
                header = true;
                continue;
            }
            if found.len() >= MOST {
                return Err(refused(Some(at + 1), "The curve contains too many points."));
            }
            found.push((row, at + 1));
        }
    }
    if found.is_empty() && !header {
        return Err(refused(None, "The CSV file contains no points."));
    }
    let rows: Vec<Row> = found.iter().map(|(row, _)| row.clone()).collect();
    match points(&rows) {
        Ok(_) => Ok(rows),
        Err((why, row)) => Err(refused(row.map(|row| found[row].1), why)),
    }
}

/// The lines of the points, each with `start` before it.
fn lines(rows: &[Row]) -> String {
    (rows.iter())
        .map(|row| {
            row.clone()
                .map(|cell| cell.trim().replace(',', "."))
                .join(",")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The curve through the points as it is drawn: a point every so often
/// between each two.
fn drawn(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    const STEPS: u32 = 16;
    if points.len() < 2 {
        return Vec::new();
    }
    let curve = ShareCurve::through(
        points.iter().map(|point| point[0]).collect(),
        points.iter().map(|point| point[1]).collect(),
    );
    let mut line = vec![points[0]];
    for pair in points.windows(2) {
        for step in 1..STEPS {
            let length =
                pair[0][0] + (pair[1][0] - pair[0][0]) * f64::from(step) / f64::from(STEPS);
            line.push([length, curve.share(length)]);
        }
        line.push(pair[1]);
    }
    line
}

impl Session {
    pub(in crate::api) fn flow_curves_json(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "flow_table" => self.flow_table(args),
            _ => flow_curve(args),
        }
    }

    /// A filament's "Max flow by layer height" as rows, after an edit when
    /// one is given.
    fn flow_table(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, file, filaments) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
            )
        };
        let filament = Self::asked(args, Book::Filament, filaments)?.filament;
        let (choices, basis) = self.fitted(id, choices, file.as_deref())?;
        let set = overrides(&choices, &basis);
        let settled = edge_engine::settled(&basis.chosen, &set, basis.project.as_deref())
            .unwrap_or_else(|_| set.settings.clone());
        let beside = Beside::of(&settled, filament);
        let own = filament_rules::entry(&settled, filament, "filament_adaptive_flow_table");
        let kept = FlowTable::read(own);
        // Both slicers go on as if there were none; the reference shows the
        // rows for that without a word.
        let unread = (kept.rows().is_empty() && !own.is_empty()).then(|| {
            fill(
                &tr("This table cannot be read and is not used: \"%1%\""),
                &[&own],
            )
        });
        let table = beside.edited(&kept, args)?;
        let rows = beside.shown(&table).rows();
        Ok(json!({
            "value": table.to_string(),
            "own": !table.rows().is_empty(),
            "unread": unread,
            "line_width": short(beside.width, 2),
            "rows": rows.iter().map(|&[height, flow]| [
                short(height, 3),
                short(flow, 2),
                short(flow / beside.area(height), 1),
            ]).collect::<Vec<_>>(),
        }))
    }
}

/// "Flow Compensation Model"'s points (`rows`, or a setting's `value`)
/// after an edit: a point `add`ed after a row, one `move`d, those of the
/// `reset` or of a CSV file (`load`, or its `csv` text). `save` writes
/// them to a file.
fn flow_curve(args: &Value) -> Result<Value, String> {
    let index = |row: &Value| row.as_u64().and_then(|row| usize::try_from(row).ok());
    let mut rows: Vec<Row> = match args.get("rows") {
        Some(rows) if !rows.is_null() => serde_json::from_value(rows.clone())
            .map_err(|_| "rows is not a list of two texts each".to_owned())?,
        _ => rows_of(text(args, "value")?),
    };
    let mut chosen = None;
    if let Some(row) = args.get("add").filter(|row| !row.is_null()) {
        chosen = added(&mut rows, index(row).unwrap_or(0));
    } else if let Some(to) = args.get("move").filter(|to| !to.is_null()) {
        let number = |key: &str| to[key].as_f64().ok_or("x or y is not a number");
        let row = index(&to["row"]).ok_or("row is not a number")?;
        moved(&mut rows, row, [number("x")?, number("y")?]);
        chosen = Some(row);
    } else if args["reset"].as_bool() == Some(true) {
        let stock =
            &pages(Book::Process).json["options"]["small_area_infill_flow_compensation_model"];
        rows = rows_of(stock["default"].as_str().unwrap_or_default());
    } else if let Some(text) = args.get("csv").and_then(Value::as_str) {
        rows = read_csv(text)?;
    } else if let Some(path) = args.get("load").and_then(Value::as_str) {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{} {error}", tr("Could not read the CSV file.")))?;
        rows = read_csv(&text)?;
    }
    let read = points(&rows);
    if let Some(path) = args.get("save").and_then(Value::as_str) {
        if let Err((why, _)) = read {
            return Err(tr(why));
        }
        let text = format!("{}\n{}\n", COLUMNS.join(","), lines(&rows));
        menu::write_whole(Path::new(path), text.as_bytes())
            .map_err(|error| format!("{} {error}", tr("Could not write the CSV file.")))?;
    }
    let (points, error, wrong) = match read {
        Ok(points) => (points, None, None),
        Err((why, row)) => {
            let why = tr(why);
            let why = match row {
                Some(row) => fill(&tr("Table row %d: %s"), &[&(row + 1), &why]),
                None => why,
            };
            (Vec::new(), Some(why), row)
        }
    };
    let empty = rows.is_empty();
    Ok(json!({
        "rows": rows,
        "row": chosen,
        "points": points,
        "line": drawn(&points),
        "error": error,
        "error_row": wrong,
        "note": empty.then(|| tr("The model is empty. No flow compensation will be applied.")),
        "most": MOST,
        "value": lines(&rows),
    }))
}

#[cfg(test)]
mod tests;
