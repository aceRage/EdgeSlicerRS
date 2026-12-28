//! Where the lines are that prime every filament along the front of the
//! bed (`single_extruder_multi_material_priming`): on the bed, and clear
//! of the print's first two layers (GCode.cpp `_do_export`, `prime`).

use edge_gcode::{Layer, PrimedFilament, PrimedRam, Priming, PrintSettings};
use edge_geom::{Point2, unscaled};

use crate::Failure;

type Reach = [f64; 4];

/// The box round points, in mm.
fn reach(points: impl Iterator<Item = Point2>) -> Option<Reach> {
    points.fold(None, |reach, at| {
        let (x, y) = (unscaled(at.x), unscaled(at.y));
        let [a, b, c, d] = reach.unwrap_or([x, y, x, y]);
        Some([a.min(x), b.min(y), c.max(x), d.max(y)])
    })
}

fn overlap(a: Reach, b: Reach) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Whether the line from `a` to `b` comes into the box (Liang-Barsky).
fn comes_into(a: Point2, b: Point2, inside: Reach) -> bool {
    let (from, to) = (
        [unscaled(a.x), unscaled(a.y)],
        [unscaled(b.x), unscaled(b.y)],
    );
    let (mut enters, mut leaves) = (0.0_f64, 1.0_f64);
    for axis in 0..2 {
        let far = to[axis] - from[axis];
        let (low, high) = (inside[axis] - from[axis], inside[axis + 2] - from[axis]);
        if far == 0.0 {
            if low > 0.0 || high < 0.0 {
                return false;
            }
            continue;
        }
        let (one, other) = (low / far, high / far);
        enters = enters.max(one.min(other));
        leaves = leaves.min(one.max(other));
    }
    enters <= leaves
}

/// The lines a layer lays, each as its points, closed where it is a loop.
fn runs<'a>(layer: &'a Layer<'_>) -> impl Iterator<Item = Vec<Point2>> + 'a {
    let loops = (layer.around.iter().chain(layer.loops)).map(|wall| {
        let mut points = wall.polygon.points.clone();
        points.extend(wall.polygon.points.first().copied());
        points
    });
    let ram = layer.ram.iter().flat_map(|ram| ram.lines);
    let before = layer.before.iter().flat_map(|before| before.lines);
    let paths = (layer.tower.iter())
        .chain(layer.support)
        .chain(layer.paths)
        .chain(ram)
        .chain(before)
        .map(|line| line.points.clone());
    let wipe = layer.wipe.iter().map(|wipe| {
        let laid = wipe.strokes.iter().filter_map(|stroke| match stroke {
            edge_extrusion::TowerStroke::Lay(to, _) | edge_extrusion::TowerStroke::Move(to, _) => {
                Some(*to)
            }
            _ => None,
        });
        std::iter::once(wipe.start).chain(laid).collect()
    });
    loops.chain(paths).chain(wipe)
}

/// The priming as the writer takes it. Refused off the bed, and where the
/// print crosses it on a printer that cannot stop for the lines to be taken
/// away: the reference writes such a file, with a warning.
pub(crate) fn placed(
    primed: &[edge_tower::Primed],
    print: &PrintSettings,
    plan: &[Layer<'_>],
    stops: bool,
) -> Result<Priming, Failure> {
    let lines: Vec<PrimedFilament> = (primed.iter())
        .map(|one| PrimedFilament {
            filament: one.filament,
            start: one.wipe.start,
            load: one.wipe.load.clone(),
            strokes: one.wipe.strokes.clone(),
            flow: one.wipe.flow,
            ram: one.ram.as_ref().map(|ram| PrimedRam {
                lines: ram.lines.clone(),
                speed: ram.speed,
                moves: ram.moves.clone(),
                park: ram.park,
            }),
        })
        .collect();
    let off = (lines.iter().flat_map(PrimedFilament::points))
        .map(|at| [unscaled(at.x), unscaled(at.y)])
        .find(|at| !print.over_bed(*at));
    if let Some([x, y]) = off {
        return Err(format!(
            "single_extruder_multi_material_priming: the lines that prime the filaments come to \
             {x:.1} x {y:.1} mm, off the bed or on a part of it kept free; turn the setting off to \
             slice this print; no G-code was written"
        )
        .into());
    }
    // Half a line more each way, and the reference's half a millimetre.
    let boxes: Vec<Reach> = (lines.iter())
        .filter_map(|line| {
            let own = line.flow.width / 2.0 + 0.5;
            reach(line.points()).map(|[a, b, c, d]| [a - own, b - own, c + own, d + own])
        })
        .collect();
    let mut tops: Vec<f64> = plan.iter().map(|layer| layer.z).collect();
    tops.sort_by(f64::total_cmp);
    tops.dedup();
    let second = tops.get(1).or(tops.first()).copied().unwrap_or(0.0);
    let low: Vec<Vec<Point2>> = (plan.iter())
        .filter(|layer| layer.z <= second)
        .flat_map(runs)
        .collect();
    let crossed = low.iter().any(|run| {
        run.windows(2)
            .any(|ends| boxes.iter().any(|own| comes_into(ends[0], ends[1], *own)))
    });
    if crossed && !stops {
        return Err(
            "single_extruder_multi_material_priming: the print or its prime tower crosses the \
             lines that prime the filaments along the front of the bed, and this printer's \
             firmware cannot stop for them to be taken off; move them back or turn the setting \
             off; no G-code was written"
                .into(),
        );
    }
    let near = reach(low.iter().flatten().copied())
        .is_some_and(|print| boxes.iter().any(|own| overlap(*own, print)));
    Ok(Priming {
        lines,
        stop: stops.then_some(near),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_config::Settings;
    use edge_extrusion::{ExtrusionPath, Flow, Role};

    /// Two filaments primed on a bed of 200 mm, with a line laid from `a`
    /// to `b` on the first layer.
    fn with_a_line(a: [f64; 2], b: [f64; 2], stops: bool, kept: &str) -> Result<Priming, Failure> {
        let settings = Settings::from_json(&format!(
            r#"{{"printable_area": ["0x0", "200x0", "200x200", "0x200"],
                "bed_exclude_area": [{kept}]}}"#
        ))
        .unwrap();
        let print = PrintSettings::from_settings(&settings).unwrap();
        let tower = edge_tower::TowerSettings::default();
        let primed = edge_tower::priming(&tower, &[1, 0], 0.2, &print.bed_outline).unwrap();
        let line = [ExtrusionPath {
            points: vec![Point2::from_mm(a[0], a[1]), Point2::from_mm(b[0], b[1])],
            role: Role::SolidInfill,
            flow: Flow::new(0.45, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        }];
        let layer = Layer {
            z: 0.2,
            height: 0.2,
            filament: 0,
            given: None,
            ram: None,
            enter: &[],
            before: None,
            wipe: None,
            tower: &[],
            tower_z: None,
            tower_first: false,
            time_tower: None,
            visits: &[],
            around: &[],
            support: &[],
            support_own: &[],
            support_of: &[],
            support_islands: &[],
            ahead: false,
            loops: &[],
            islands: &[],
            paths: &line,
            shelter: &[],
            below: &[],
            held_by: None,
            slabs: false,
            hanging: &[],
            outline: &[],
            landing: None,
            region: None,
            pass: None,
        };
        placed(&primed, &print, &[layer], stops)
    }

    #[test]
    fn a_print_across_the_primed_lines_is_refused_unless_the_printer_can_stop() {
        // Clear of them behind: laid, and a Marlin printer waits a little.
        let clear = with_a_line([20.0, 100.0], [80.0, 100.0], false, "").unwrap();
        assert_eq!(clear.stop, None);
        assert_eq!(clear.lines.len(), 2);
        let clear = with_a_line([20.0, 100.0], [80.0, 100.0], true, "").unwrap();
        assert_eq!(clear.stop, Some(false));
        // Straight across, with neither end on them.
        let across = |stops| with_a_line([30.0, -5.0], [30.0, 100.0], stops, "");
        assert!(across(false).unwrap_err().to_string().contains("crosses"));
        assert_eq!(across(true).unwrap().stop, Some(true));
        // Round them, and not over: only the boxes overlap.
        let past = |stops| with_a_line([150.0, 0.5], [2.0, 100.0], stops, "");
        assert_eq!(past(false).unwrap().stop, None);
        assert_eq!(past(true).unwrap().stop, Some(true));
    }

    #[test]
    fn lines_on_a_part_of_the_bed_kept_free_are_refused() {
        let kept = r#""0x0", "18x0", "18x28", "0x28""#;
        let refused = with_a_line([20.0, 100.0], [80.0, 100.0], true, kept);
        assert!(refused.unwrap_err().to_string().contains("kept free"));
    }
}
