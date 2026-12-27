//! Brim and skirt on a plate printed from nozzles of two sizes: each line
//! as wide as the nozzle that lays it asks.
//!
//! The reference cuts every brim for the first region's wall filament and
//! the skirt for the first object's support filament or filament 1
//! (Print.cpp `brim_flow`, `skirt_flow`), whichever nozzle then lays them:
//! an object of the 0.4 mm nozzle beside one of the 0.8 gets a brim of
//! 0.82 mm lines from it. Here an object's brim is cut for the filament
//! that lays it, and the skirt for the one that lays that.

use std::collections::BTreeMap;

use edge_adhesion::{AdhesionSettings, Footing};
use edge_clip::Join;
use edge_config::{Settings, Value};
use edge_extrusion::{ExtrusionLoop, Flow};
use edge_geom::{ExPolygon, scaled};

use crate::Failure;

/// The widths and nozzle size of each filament, from 1, where they are not
/// the plate's.
pub(crate) struct Widths(Vec<BTreeMap<String, String>>);

/// What of a filament's own settings the lines round the parts read.
const KEYS: [&str; 4] = [
    "line_width",
    "initial_layer_line_width",
    "inner_wall_line_width",
    "nozzle_diameter",
];

impl Widths {
    pub(crate) fn of(settings: &Settings) -> Result<Self, Failure> {
        let own = crate::nozzle_process::filament_overrides(settings)?;
        Ok(Self(own.unwrap_or_default()))
    }

    /// `settings` as `filament` lays them.
    pub(crate) fn laid_by(
        &self,
        settings: &Settings,
        filament: usize,
    ) -> Result<AdhesionSettings, Failure> {
        let mut own = settings.clone();
        for (key, value) in (self.0.get(filament.wrapping_sub(1)).into_iter().flatten())
            .filter(|(key, _)| KEYS.contains(&key.as_str()))
        {
            own.insert(key, Value::One(value.clone()));
        }
        Ok(AdhesionSettings::from_settings(&own)?)
    }
}

/// Filaments that lay a brim's line equally wide.
pub(crate) struct Kind {
    pub(crate) flow: Flow,
    pub(crate) filaments: Vec<usize>,
}

/// `filaments` by the line of brim each lays, in their order.
pub(crate) fn kinds(
    filaments: impl Iterator<Item = usize>,
    settings: &Settings,
    widths: &Widths,
    height: f64,
) -> Result<Vec<Kind>, Failure> {
    let mut kinds: Vec<Kind> = Vec::new();
    for filament in filaments {
        if kinds.iter().any(|kind| kind.filaments.contains(&filament)) {
            continue;
        }
        let flow = widths.laid_by(settings, filament)?.brim_flow(height)?;
        match kinds.iter_mut().find(|kind| kind.flow == flow) {
            Some(kind) => kind.filaments.push(filament),
            None => kinds.push(Kind {
                flow,
                filaments: vec![filament],
            }),
        }
    }
    Ok(kinds)
}

/// The brim of `objects`, each laid by the filament of `laid_by` beside it:
/// as high as `heights` says, those of one nozzle together, as [`edge_adhesion::brim`] lays a plate's,
/// and those of the next off what is there already.
pub(crate) fn brim(
    objects: &[Footing<'_>],
    laid_by: &[usize],
    taken: &[ExPolygon],
    settings: &Settings,
    widths: &Widths,
    heights: &[f64],
) -> Result<Vec<ExtrusionLoop>, Failure> {
    // The filaments by the line they lay, in the objects' order.
    let mut kinds: Vec<(AdhesionSettings, f64, Vec<usize>)> = Vec::new();
    for (at, filament) in laid_by.iter().enumerate() {
        let own = widths.laid_by(settings, *filament)?;
        let height = heights[at];
        let flow = own.brim_flow(height)?;
        let mut same = None;
        for (index, (other, theirs, _)) in kinds.iter().enumerate() {
            if other.brim_flow(*theirs)? == flow {
                same = Some(index);
            }
        }
        match same {
            Some(index) => kinds[index].2.push(at),
            None => kinds.push((own, height, vec![at])),
        }
    }
    let mut taken = taken.to_vec();
    let mut all = Vec::new();
    for (own, height, members) in &kinds {
        let mut keep_off = taken.clone();
        let others: Vec<Footing<'_>> = (objects.iter().enumerate())
            .filter(|(at, _)| !members.contains(at))
            .map(|(_, object)| *object)
            .collect();
        let spacing = own.brim_flow(*height)?.spacing;
        keep_off.extend(edge_adhesion::kept_off(&others, own, spacing)?.0);
        let mine: Vec<Footing<'_>> = members.iter().map(|at| objects[*at]).collect();
        let loops = edge_adhesion::brim(&mine, &keep_off, own, *height)?;
        taken.extend(under(&loops)?);
        all.extend(loops);
    }
    Ok(all)
}

/// The ground some loops of one width cover, with the strips between them
/// that are too narrow for another: a pair of lines leaves up to 1.6 of
/// their width open ([`edge_adhesion::brim`] stops where 1.3 from either
/// side leave nothing).
fn under(loops: &[ExtrusionLoop]) -> Result<Vec<ExPolygon>, Failure> {
    let half = loops.first().map_or(0.0, |line| line.flow.spacing / 2.0);
    let join = Join::Round {
        tolerance: scaled(0.0125),
    };
    Ok(edge_clip::closing(
        &covered(loops)?,
        scaled(1.6 * half),
        join,
    )?)
}

/// What some loops themselves cover.
fn covered(loops: &[ExtrusionLoop]) -> Result<Vec<ExPolygon>, Failure> {
    let join = Join::Round {
        tolerance: scaled(0.0125),
    };
    let mut all = Vec::new();
    for line in loops {
        let mut contour = line.polygon.clone();
        if !contour.is_ccw() {
            contour.points.reverse();
        }
        let ring = [ExPolygon {
            contour,
            holes: Vec::new(),
        }];
        let half = scaled(line.flow.spacing / 2.0);
        all.extend(edge_clip::difference(
            &edge_clip::offset(&ring, half, join)?,
            &edge_clip::offset(&ring, -half, join)?,
        )?);
    }
    Ok(edge_clip::union_ex(&all)?)
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon};

    use super::*;

    fn block(x: f64) -> [ExPolygon; 1] {
        [ExPolygon {
            contour: Polygon {
                points: [(x, 0.0), (x + 20.0, 0.0), (x + 20.0, 20.0), (x, 20.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }]
    }

    /// Two blocks 2.2 mm apart, one of the 0.8 mm nozzle and one of the
    /// 0.4: each brim is as wide as its own nozzle lays, and no line lies
    /// on another or over a block.
    #[test]
    fn each_nozzle_lays_its_own_brim_off_the_others() {
        let settings = Settings::from_json(
            r#"{"brim_type": "outer_only", "brim_width": "5", "brim_object_gap": "0.1",
                "nozzle_diameter": ["0.4"], "initial_layer_line_width": "0.5"}"#,
        )
        .unwrap();
        let own = [
            ("initial_layer_line_width", "0.82"),
            ("nozzle_diameter", "0.8"),
        ];
        let own = own.map(|(key, value)| (key.to_owned(), value.to_owned()));
        let widths = Widths(vec![BTreeMap::from(own), BTreeMap::new()]);
        let (left, right) = (block(0.0), block(22.2));
        let objects = [&left, &right].map(|footprint| Footing {
            footprint,
            height: 5.0,
            own: None,
            outline: None,
            ears: &[],
            groups: &[],
            materials: &[],
        });
        let brim = brim(&objects, &[1, 2], &[], &settings, &widths, &[0.2, 0.2]).unwrap();
        let of = |width: f64| -> Vec<ExtrusionLoop> {
            (brim
                .iter()
                .filter(|line| (line.flow.width - width).abs() < 1e-9))
            .cloned()
            .collect()
        };
        let (wide, fine) = (of(0.82), of(0.5));
        assert_eq!(wide.len() + fine.len(), brim.len());
        let area = |of: &[ExPolygon]| of.iter().map(ExPolygon::area_mm2).sum::<f64>();
        for lines in [&wide, &fine] {
            let laid = area(&covered(lines).unwrap());
            assert!(laid > 250.0, "{laid}");
        }
        let over = edge_clip::intersection(&covered(&wide).unwrap(), &covered(&fine).unwrap());
        let over = area(&over.unwrap());
        assert!(over < 0.05, "{over}");
        for island in [&left, &right] {
            for lines in [&wide, &fine] {
                let on = edge_clip::intersection(&covered(lines).unwrap(), island).unwrap();
                assert!(area(&on) < 0.05, "{}", area(&on));
            }
        }
    }

    /// A block of the 0.4 mm nozzle in the hole of a frame of the 0.8, with
    /// 14 mm between them: both have their brims there, each off the
    /// other's part, and a frame with none in its hole keeps a line of it
    /// clear.
    #[test]
    fn a_block_in_a_frames_hole_has_a_brim_of_its_own() {
        let square = |low: f64, high: f64| Polygon {
            points: [(low, low), (high, low), (high, high), (low, high)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        };
        let mut hole = square(8.0, 52.0);
        hole.points.reverse();
        let frame = [ExPolygon {
            contour: square(0.0, 60.0),
            holes: vec![hole],
        }];
        let inside = [ExPolygon {
            contour: square(22.0, 38.0),
            holes: Vec::new(),
        }];
        let laid = |kind: &str, width: f64| {
            let settings = Settings::from_json(&format!(
                r#"{{"brim_type": "{kind}", "brim_width": "{width}", "brim_object_gap": "0.1",
                    "nozzle_diameter": ["0.4"], "initial_layer_line_width": "0.5"}}"#
            ))
            .unwrap();
            let own = [
                ("initial_layer_line_width", "0.82"),
                ("nozzle_diameter", "0.8"),
            ];
            let own = own.map(|(key, value)| (key.to_owned(), value.to_owned()));
            let widths = Widths(vec![BTreeMap::from(own), BTreeMap::new()]);
            let objects = [&frame, &inside].map(|footprint| Footing {
                footprint,
                height: 5.0,
                own: None,
                outline: None,
                ears: &[],
                groups: &[],
                materials: &[],
            });
            let brim = brim(&objects, &[1, 2], &[], &settings, &widths, &[0.2, 0.2]).unwrap();
            let area = |of: &[ExPolygon]| of.iter().map(ExPolygon::area_mm2).sum::<f64>();
            for part in [&frame, &inside] {
                let on = edge_clip::intersection(&covered(&brim).unwrap(), part).unwrap();
                assert!(area(&on) < 0.05, "{}", area(&on));
            }
            [0.82, 0.5].map(|width: f64| {
                let own = |line: &&ExtrusionLoop| (line.flow.width - width).abs() < 1e-9;
                let lines: Vec<ExtrusionLoop> = brim.iter().filter(own).cloned().collect();
                area(&covered(&lines).unwrap())
            })
        };
        // Ten lines of 0.457 mm round a block of 16: 4 x 16 x 4.57 and four
        // quarters of a circle.
        let [_, fine] = laid("outer_and_inner", 5.0);
        assert!((fine - 358.0).abs() < 5.0, "{fine}");
        let [_, fine] = laid("outer_only", 5.0);
        assert!((fine - 358.0).abs() < 5.0, "{fine}");
        // With room for more than there is, it stops a line before the
        // frame, 43.08 mm square there; 1540 mm² are whole lines.
        let [_, fine] = laid("outer_only", 30.0);
        assert!((1500.0..1600.0).contains(&fine), "{fine}");
    }
}
