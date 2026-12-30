//! A sliced plate's G-code: its layers, its text, and a file of it
//! (PreviewTools.cpp, ExportTools.cpp).

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Stand, index, out_file};
use crate::mcp::{
    Fail, Mcp, Reply,
    catalogue::{Entry, Guard},
    jobs::Job,
};

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "get_gcode_layers",
        guard: Guard::Look,
        run: get_gcode_layers,
        here: "Different here: include_roles gives `role_mm`, how long the lines of each kind are, not their time.",
    },
    Entry {
        name: "get_gcode_text",
        guard: Guard::Look,
        run: get_gcode_text,
        here: "",
    },
    Entry {
        name: "export_gcode",
        guard: Guard::Change,
        run: export_gcode,
        here: "Different here: a `.gcode.3mf` holds no pictures of the plate, which the page draws.",
    },
];

/// The plate asked for, once it has G-code to read.
fn ready(mcp: &Mcp, args: &Value) -> Result<(usize, Value), Fail> {
    let stand = Stand::of(mcp)?;
    let (at, id) = stand.plate(index(args, "plate"))?;
    if stand.project["preview_only"] != true
        && !(stand.plates().get(at))
            .map_or(&stand.project["sliced"], |plate| &plate["sliced"])
            .eq(&json!(true))
    {
        let text = format!("Plate {at} is not sliced: call plate_slice first");
        return Err(Fail::new("not_sliced", text));
    }
    Ok((at, id))
}

fn failed(why: String) -> Fail {
    Fail::new("not_sliced", why)
}

fn get_gcode_layers(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, id) = ready(mcp, args)?;
    let (layers, time) = (mcp.session)
        .agent_layers(&json!({ "plate": id }), args["include_roles"] == true)
        .map_err(failed)?;
    let first = index(args, "first_layer").unwrap_or(0);
    if first >= layers.len() {
        let text = format!("There is no layer {first}: the plate has {}", layers.len());
        return Err(Fail::new("no_such_layer", text));
    }
    let end = (first + index(args, "max_layers").unwrap_or(100)).min(layers.len());
    let mut reply = json!({
        "plate": at,
        "layer_count": layers.len(),
        "total_time_s": time,
        "layers": layers[first..end],
    });
    if end < layers.len() {
        reply["next_layer"] = json!(end);
    }
    Ok(reply.into())
}

/// Whether a line of a file's settings can hold what reaches a printer or
/// an account (`kSecretKeys`).
fn secret(line: &str) -> bool {
    let line = line.trim_start_matches([';', ' ']).to_ascii_lowercase();
    let Some((key, _)) = line.split_once('=') else {
        return false;
    };
    let key = key.trim();
    key.starts_with("printhost_")
        || key.starts_with("print_host")
        || [
            "access_code",
            "password",
            "apikey",
            "api_key",
            "token",
            "serial",
            "user_name",
        ]
        .iter()
        .any(|word| key.contains(word))
}

fn get_gcode_text(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    const LONGEST: usize = 500;
    const MOST: usize = 64 << 10;
    let (at, id) = ready(mcp, args)?;
    let (text, layers) = (mcp.session.agent_gcode(&json!({ "plate": id }))).map_err(failed)?;
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = layers.iter().map(|(line, _)| *line as usize).collect();
    // The first to follow the last layer: the settings behind the print.
    let end = (starts.last())
        .and_then(|last| {
            let behind = |line: &&str| {
                line.starts_with("; CONFIG_BLOCK_START")
                    || line.starts_with("; EXECUTABLE_BLOCK_END")
            };
            lines[last.saturating_sub(1)..]
                .iter()
                .position(behind)
                .map(|at| last + at)
        })
        .unwrap_or(lines.len() + 1);
    // The layer a line is in, 1-based; 0 before the first.
    let layer_of = |line: usize| match line < end {
        true => json!(starts.partition_point(|start| *start <= line)),
        false => Value::Null,
    };
    let (mut from, mut to) = (
        index(args, "first_line").unwrap_or(1).max(1),
        index(args, "last_line").unwrap_or(lines.len()),
    );
    to = to.min(lines.len());
    let mut reply = json!({ "plate": at, "line_count": lines.len(), "layer_count": layers.len() });
    if let Some(layer) = index(args, "layer") {
        if layer > layers.len() {
            let text = format!("There is no layer {layer}: the plate has {}", layers.len());
            return Err(Fail::new("no_such_layer", text));
        }
        let first = if layer == 0 { 1 } else { starts[layer - 1] };
        let last = starts.get(layer).map_or(end - 1, |next| next - 1);
        reply["layer_lines"] = json!([first, last]);
        if layer > 0 {
            reply["layer_z"] = json!(layers[layer - 1].1);
        }
        (from, to) = (from.max(first), to.min(last));
    }
    let search = args["search"].as_str().map(str::to_lowercase);
    let column = index(args, "column").unwrap_or(1).max(1) - 1;
    let most = index(args, "max_lines").unwrap_or(200);
    let (mut given, mut matching, mut hidden, mut bytes, mut next) = (Vec::new(), 0, 0, 0, None);
    for number in from..=to {
        let line = lines[number - 1];
        if secret(line) {
            hidden += 1;
            continue;
        }
        if search
            .as_ref()
            .is_some_and(|search| !line.to_lowercase().contains(search))
        {
            continue;
        }
        matching += 1;
        if given.len() >= most || bytes > MOST {
            next = next.or(Some(number));
            continue;
        }
        let rest = line
            .char_indices()
            .find(|(at, _)| *at >= column)
            .map_or("", |(at, _)| &line[at..]);
        let cut: String = rest.chars().take(LONGEST).collect();
        bytes += cut.len();
        let mut one = json!({ "n": number, "layer": layer_of(number), "text": cut });
        if cut.len() < rest.len() {
            one["cut"] = json!(true);
            one["length"] = json!(line.len());
        }
        given.push(one);
    }
    reply["lines"] = json!(given);
    reply["matching"] = json!(matching);
    reply["hidden_lines"] = json!(hidden);
    reply["truncated"] = json!(next.is_some());
    if let Some(next) = next {
        reply["next_line"] = json!(next);
    }
    Ok(reply.into())
}

fn export_gcode(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    let (at, id) = ready(mcp, args)?;
    let name = args["name"].as_str().unwrap_or_default();
    let archive = name.to_lowercase().ends_with(".gcode.3mf");
    let endings = if archive { [".gcode.3mf"] } else { [".gcode"] };
    let path = out_file(mcp, name, &endings, args["overwrite"] == true)?;
    // Paths that cross are asked about first, as by the page (app.js
    // `callOut`).
    let mut asked = json!({ "plate": id, "path": path, "replace": true, "pictures": [] });
    let call = if archive { "export_sliced" } else { "export" };
    let written = loop {
        let answer = mcp.ask(call, asked.clone())?;
        let crossing = &answer["crossing"];
        if crossing.is_null() {
            break answer;
        }
        let question = json!({ "title": crossing["title"], "text": crossing["text"], "yes": crossing["ok"], "no": crossing["cancel"] });
        if !mcp.question(&question)? {
            return Err(Fail::new(
                "cancelled",
                "The export was called off at the app's question",
            ));
        }
        asked["crossing"] = crossing["slice"].clone();
    };
    Ok(json!({
        "plate": at,
        "name": std::path::Path::new(&path).file_name().map(|name| name.to_string_lossy()),
        "path": path,
        "format": if archive { "gcode.3mf" } else { "gcode" },
        "bytes": std::fs::metadata(&path).map_or(0, |file| file.len()),
        "notes": written["notes"],
    })
    .into())
}

#[cfg(test)]
mod tests {
    use super::secret;

    #[test]
    fn lines_with_a_printers_secrets_are_left_out() {
        for line in [
            "; printhost_apikey = x",
            "; print_host = 1.2.3.4",
            ";access_code=1",
            "; printhost_password =",
        ] {
            assert!(secret(line), "{line}");
        }
        for line in [
            "G1 X1 Y2 E.3",
            "; layer_height = 0.2",
            ";TYPE:Outer wall",
            "M117 token",
        ] {
            assert!(!secret(line), "{line}");
        }
    }
}
