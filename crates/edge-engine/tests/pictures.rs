//! Parts printed with a picture out of the project, from the filaments at hand
//! (`edge_engine`'s `picture`): which filament lies where, against what the
//! picture has there.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Chosen, ImageFill, Model, Overrides, PaintKind, Picture, Projecting, Saving, Unwatched,
};

const WHITE: [u8; 3] = [255; 3];
const RED: [u8; 3] = [224, 32, 32];
const BLUE: [u8; 3] = [32, 32, 224];
const YELLOW: [u8; 3] = [240, 224, 0];

/// A PNG file of `width` pixels across, the top row first.
fn png(width: usize, pixels: &[[u8; 3]]) -> Vec<u8> {
    let rows: Vec<u8> = (pixels.chunks(width))
        .flat_map(|row| std::iter::once(0).chain(row.iter().flatten().copied()))
        .collect();
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(&rows).unwrap();
    let mut shape = Vec::new();
    for size in [width, pixels.len() / width] {
        shape.extend((size as u32).to_be_bytes());
    }
    shape.extend([8, 2, 0, 0, 0]);
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [
        (b"IHDR", shape),
        (b"IDAT", packed.finish().unwrap()),
        (b"IEND", Vec::new()),
    ] {
        let mut check = flate2::Crc::new();
        check.update(kind);
        check.update(&data);
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(kind);
        file.extend(data);
        file.extend(check.sum().to_be_bytes());
    }
    file
}

/// Red on the left and blue on the right.
fn halves() -> Vec<u8> {
    png(2, &[RED, BLUE])
}

/// White and red over blue and yellow.
fn quarters() -> Vec<u8> {
    png(2, &[WHITE, RED, BLUE, YELLOW])
}

/// A project of four filaments, white, red, blue and yellow, with a block of
/// 12 x 12 x 2 mm in the first, and its fifth, which is laid by a picture.
struct Case<'a> {
    picture: &'a [u8],
    /// The line of the picture, after its name.
    line: &'a str,
    /// What the part sets for itself.
    part: &'a [(&'a str, &'a str)],
    /// Where the copies of the block stand, in the file's own way.
    items: &'a [&'a str],
    /// How many blocks stand side by side in each, every one a part.
    parts: usize,
    /// The mark of the paint on all of the block, or those its triangles have
    /// in turns.
    paint: &'a str,
    /// What the print is set to.
    set: &'a str,
}

const ROW: &str = "5";
const TOPS: &[(&str, &str)] = &[("wall_filament", ROW), ("solid_infill_filament", ROW)];
const WALLS: &[(&str, &str)] = &[("wall_filament", ROW)];
const HERE: &str = "1 0 0 0 1 0 0 0 1 100 100 0";

impl Default for Case<'_> {
    fn default() -> Self {
        Self {
            picture: &[],
            line: "proj=0;axis=2;rs=1",
            part: TOPS,
            items: &[HERE],
            parts: 1,
            paint: "",
            set: "{}",
        }
    }
}

/// A line of the file: its layer, kind, filament and ends.
#[derive(Clone, Debug)]
struct Line {
    layer: usize,
    kind: String,
    filament: usize,
    ends: [[f64; 2]; 2],
    /// How much is fed, in mm.
    fed: f64,
}

impl Line {
    fn middle(&self) -> [f64; 2] {
        [0, 1].map(|c| (self.ends[0][c] + self.ends[1][c]) / 2.0)
    }

    fn long(&self) -> f64 {
        (self.ends[1][0] - self.ends[0][0]).hypot(self.ends[1][1] - self.ends[0][1])
    }
}

impl Case<'_> {
    fn row(&self) -> String {
        let name = edge_3mf::sha256(self.picture);
        let line = format!("v=1;img={name};{}", self.line);
        line.bytes().fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        })
    }

    fn sliced(&self) -> (Vec<Line>, Vec<String>) {
        self.sliced_with(&format!("1,2,1,1,50,0,g1234,m3,u7,ir{}", self.row()))
    }

    /// The lines of the object, and what is said of the mixed filaments.
    fn sliced_with(&self, rows: &str) -> (Vec<Line>, Vec<String>) {
        sliced(&self.model(rows), self.set)
    }

    fn model(&self, rows: &str) -> Model {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("picture.3mf");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let corners = [
            [0, 0, 0],
            [12, 0, 0],
            [12, 12, 0],
            [0, 12, 0],
            [0, 0, 2],
            [12, 0, 2],
            [12, 12, 2],
            [0, 12, 2],
        ];
        let sides = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        // Each part's mesh, its components and its settings.
        let mut parts = [String::new(), String::new(), String::new()];
        for nth in 0..self.parts {
            let mut mesh = String::from("<vertices>");
            for [x, y, z] in corners {
                let x = x + 12 * nth;
                write!(mesh, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#).unwrap();
            }
            mesh += "</vertices><triangles>";
            for ([a, b, c], mark) in sides.into_iter().zip(self.paint.split(' ').cycle()) {
                let paint = match mark {
                    "" => String::new(),
                    mark => format!(r#" paint_color="{mark}""#),
                };
                write!(mesh, r#"<triangle v1="{a}" v2="{b}" v3="{c}"{paint}/>"#).unwrap();
            }
            mesh += "</triangles>";
            let id = if nth == 0 { 1 } else { 100 + nth };
            write!(
                parts[0],
                r#"<object id="{id}" type="model"><mesh>{mesh}</mesh></object>"#
            )
            .unwrap();
            write!(parts[1], r#"<component objectid="{id}"/>"#).unwrap();
            let set: String = (self.part.iter())
                .map(|(key, value)| format!(r#"<metadata key="{key}" value="{value}"/>"#))
                .collect();
            write!(
                parts[2],
                r#"<part id="{id}" subtype="normal_part">{set}</part>"#
            )
            .unwrap();
        }
        let [meshes, components, part] = parts;
        let (mut objects, mut items, mut own) = (String::new(), String::new(), String::new());
        for (at, item) in self.items.iter().enumerate() {
            let id = at + 2;
            write!(
                objects,
                r#"<object id="{id}" type="model"><components>{components}</components></object>"#
            )
            .unwrap();
            write!(items, r#"<item objectid="{id}" transform="{item}"/>"#).unwrap();
            write!(
                own,
                r#"<object id="{id}"><metadata key="extruder" value="1"/>{part}</object>"#
            )
            .unwrap();
        }
        let model = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>{meshes}{objects}</resources><build>{items}</build></model>"#
        );
        let colours = r##"["#FFFFFF", "#E02020", "#2020E0", "#F0E000"]"##;
        let settings =
            format!(r#"{{"filament_colour": {colours}, "mixed_filament_definitions": "{rows}"}}"#);
        let own = format!(r#"<?xml version="1.0" encoding="UTF-8"?><config>{own}</config>"#);
        for (name, bytes) in [
            ("3D/3dmodel.model", model.as_bytes()),
            ("Metadata/project_settings.config", settings.as_bytes()),
            ("Metadata/model_settings.config", own.as_bytes()),
            ("Metadata/image_fill/picture.png", self.picture),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        Model::open(&path).unwrap()
    }
}

fn sliced(model: &Model, set: &str) -> (Vec<Line>, Vec<String>) {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20 Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Snapmaker PLA SnapSpeed @U1"); 4],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        profiles: Some(profiles),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let mut said = job.remarks.clone();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    said.extend(sliced.remarks.iter().chain(sliced.notes()).cloned());
    said.retain(|remark| remark.contains("mixed") || remark.contains("picture 'of"));
    (lines(&String::from_utf8(gcode.text).unwrap()), said)
}

fn lines(gcode: &str) -> Vec<Line> {
    let mut all = Vec::new();
    let (mut filament, mut layer, mut kind) = (1, 0, String::new());
    let mut at = [0.0; 2];
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layer += 1;
        } else if let Some(own) = line.strip_prefix(";TYPE:") {
            own.clone_into(&mut kind);
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            filament = number + 1;
        } else if line.starts_with("G1 ") || line.starts_with("G0 ") {
            let word = |letter: char| {
                (line.split(' ')).find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
            if let Some(fed) = word('E').filter(|fed| to != at && *fed > 0.0) {
                all.push(Line {
                    fed,
                    layer,
                    kind: kind.clone(),
                    filament,
                    ends: [at, to],
                });
            }
            at = to;
        }
    }
    all
}

/// Of the lines of a kind, how much lies in the filament that `wanted` gives
/// for the middle of each: 1 for all.
fn right(lines: &[Line], kind: &str, wanted: impl Fn([f64; 2]) -> usize) -> f64 {
    let own: Vec<&Line> = lines.iter().filter(|line| line.kind == kind).collect();
    assert!(!own.is_empty(), "no {kind}");
    let all: f64 = own.iter().map(|line| line.long()).sum();
    let right = own
        .iter()
        .filter(|line| line.filament == wanted(line.middle()));
    right.map(|line| line.long()).sum::<f64>() / all
}

fn filaments(lines: &[Line], kind: &str) -> BTreeSet<usize> {
    let own = lines.iter().filter(|line| line.kind == kind);
    own.map(|line| line.filament).collect()
}

/// The filament the picture in quarters has at a place of the block at 100 mm.
fn quarter([x, y]: [f64; 2]) -> usize {
    match (x < 106.0, y > 106.0) {
        (true, true) => 1,
        (false, true) => 2,
        (true, false) => 3,
        (false, false) => 4,
    }
}

#[test]
fn a_top_surface_has_the_picture() {
    let (lines, said) = Case {
        picture: &quarters(),
        ..Case::default()
    }
    .sliced();
    assert_eq!(said, Vec::<String>::new());
    let share = right(&lines, "Top surface", quarter);
    assert!(share > 0.98, "{share}");
    // All else is in the part's own filament.
    for kind in ["Bottom surface", "Sparse infill", "Inner wall"] {
        assert_eq!(filaments(&lines, kind), BTreeSet::from([1]), "{kind}");
    }
    // The rim seen from above goes with the picture, and no wall under it.
    let walls: Vec<Line> = (lines.iter())
        .filter(|line| line.kind == "Outer wall")
        .cloned()
        .collect();
    let last = walls.iter().map(|line| line.layer).max().unwrap();
    let (rim, under): (Vec<Line>, Vec<Line>) =
        walls.into_iter().partition(|line| line.layer == last);
    assert!(right(&rim, "Outer wall", quarter) > 0.98);
    assert_eq!(filaments(&under, "Outer wall"), BTreeSet::from([1]));
}

/// One long line all over the top keeps to the picture as well: the reference,
/// which measures each run without the gap before it, is off by more with each.
#[test]
fn a_long_line_does_not_drift_from_the_picture() {
    let (lines, _) = Case {
        picture: &quarters(),
        set: r#"{"top_surface_pattern": "archimedeanchords"}"#,
        ..Case::default()
    }
    .sliced();
    let share = right(&lines, "Top surface", quarter);
    assert!(share > 0.95, "{share}");
}

const FROM_BEHIND: &str = "proj=0;axis=1;rs=2";

#[test]
fn a_wall_has_the_picture_and_its_seam_stays() {
    let halves = halves();
    let case = Case {
        picture: &halves,
        line: FROM_BEHIND,
        part: WALLS,
        ..Case::default()
    };
    let (lines, said) = case.sliced();
    assert_eq!(said, Vec::<String>::new());
    let wanted = |[x, y]: [f64; 2]| match (y > 111.0, x < 106.0) {
        (false, _) => 1,
        (true, true) => 2,
        (true, false) => 3,
    };
    for kind in ["Outer wall", "Inner wall"] {
        // The first wall inside backs the outer one.
        let share = right(&lines, kind, wanted);
        assert!(share > 0.97, "{kind}: {share}");
    }
    for kind in ["Top surface", "Bottom surface", "Sparse infill"] {
        assert_eq!(filaments(&lines, kind), BTreeSet::from([1]), "{kind}");
    }
    // Where the wall of a part without the picture starts, a piece starts too.
    let starts = |lines: &[Line]| {
        let mut starts: BTreeMap<usize, Vec<[f64; 2]>> = BTreeMap::new();
        let mut before: Option<&Line> = None;
        for line in lines {
            if line.kind == "Outer wall"
                && before.is_none_or(|before| {
                    before.kind != line.kind
                        || before.filament != line.filament
                        || before.layer != line.layer
                        || before.ends[1] != line.ends[0]
                })
            {
                starts.entry(line.layer).or_default().push(line.ends[0]);
            }
            before = Some(line);
        }
        starts
    };
    let (plain, _) = Case { part: &[], ..case }.sliced();
    let (plain, own) = (starts(&plain), starts(&lines));
    assert_eq!(plain.len(), own.len());
    for (layer, seam) in &plain {
        let near = |at: &[f64; 2]| (at[0] - seam[0][0]).hypot(at[1] - seam[0][1]) < 0.02;
        assert!(
            own[layer].iter().any(near),
            "layer {layer}: {seam:?} {own:?}"
        );
    }
    // And each goes round as the wall does, from the right to the left at the
    // back.
    for line in lines.iter().filter(|line| line.kind == "Outer wall") {
        let [from, to] = line.ends;
        let back = from[1].min(to[1]) > 111.0;
        assert!(!back || from[0] > to[0] - 0.3, "{line:?}");
    }
}

#[test]
fn a_wall_named_by_itself_is_backed_too() {
    let (lines, _) = Case {
        picture: &halves(),
        line: FROM_BEHIND,
        part: &[("outer_wall_filament", ROW)],
        ..Case::default()
    }
    .sliced();
    for kind in ["Outer wall", "Inner wall"] {
        assert_eq!(filaments(&lines, kind), BTreeSet::from([1, 2, 3]), "{kind}");
    }
}

#[test]
fn each_copy_has_the_picture_its_own_way() {
    let (lines, _) = Case {
        picture: &quarters(),
        // The second is turned a quarter about its corner, which is then at
        // 162 x 100 mm.
        items: &[HERE, "0 1 0 -1 0 0 0 0 1 162 100 0"],
        ..Case::default()
    }
    .sliced();
    let share = right(&lines, "Top surface", |[x, y]| {
        if x < 130.0 {
            quarter([x, y])
        } else {
            quarter([y, 262.0 - x])
        }
    });
    assert!(share > 0.98, "{share}");
}

#[test]
fn paint_beside_the_picture_is_what_it_leaves_bare() {
    let (lines, _) = Case {
        picture: &halves(),
        line: FROM_BEHIND,
        part: WALLS,
        // All of it in the fourth.
        paint: "1C",
        ..Case::default()
    }
    .sliced();
    let wanted = |[x, y]: [f64; 2]| match (y > 111.0, x < 106.0) {
        (false, _) => 4,
        (true, true) => 2,
        (true, false) => 3,
    };
    let share = right(&lines, "Outer wall", wanted);
    assert!(share > 0.97, "{share}");
}

/// Each layer's walls stay in the filament whose turn it is, and the outer one
/// is wide where the picture has it and narrow where it has not.
#[test]
fn a_wall_in_stripes_shows_the_picture_by_its_width() {
    let line = format!("{FROM_BEHIND};wm=1");
    let case = Case {
        picture: &halves(),
        line: &line,
        part: WALLS,
        ..Case::default()
    };
    let (lines, said) = case.sliced();
    assert_eq!(said, Vec::<String>::new());
    let high = lines.iter().map(|line| line.layer).max().unwrap();
    let mut met = BTreeSet::new();
    for layer in 1..=high {
        let of = |kind: &str| -> Vec<&Line> {
            (lines.iter())
                .filter(|line| line.layer == layer && line.kind == kind)
                .collect()
        };
        let (outer, inner) = (of("Outer wall"), of("Inner wall"));
        let filament = outer[0].filament;
        met.insert(filament);
        assert!(
            outer
                .iter()
                .chain(&inner)
                .all(|line| line.filament == filament)
        );
        // One line round the part, from its seam.
        assert!(outer.windows(2).all(|two| two[0].ends[1] == two[1].ends[0]));
        let much = |on: &dyn Fn([f64; 2]) -> bool| -> f64 {
            let own = || {
                outer
                    .iter()
                    .filter(|line| line.long() > 0.5 && on(line.middle()))
            };
            own().map(|line| line.fed).sum::<f64>() / own().map(|line| line.long()).sum::<f64>()
        };
        let left = much(&|[x, y]| y > 111.0 && x < 105.0);
        let right = much(&|[x, y]| y > 111.0 && x > 107.0);
        let front = much(&|[_, y]| y < 101.0);
        // The left is red, the right blue; the front has no picture.
        let wider = |own: f64| own > 1.3 * front;
        let narrower = |own: f64| own < 0.7 * front;
        match filament {
            2 => assert!(wider(left) && narrower(right), "{left} {right} {front}"),
            3 => assert!(narrower(left) && wider(right), "{left} {right} {front}"),
            _ => assert!(narrower(left) && narrower(right), "{left} {right} {front}"),
        }
    }
    assert_eq!(met, BTreeSet::from([1, 2, 3, 4]));
}

/// The window that lays a picture on a part paints the part in it too, a bit
/// here and a bit there: the walls and the solid fill are laid round and over
/// all of it at once, and not round each bit.
#[test]
fn a_part_painted_in_bits_is_laid_as_one() {
    let (lines, _) = Case {
        picture: &halves(),
        line: "proj=0;axis=1;rs=3",
        // One triangle of each side in the second, the other in the fourth.
        paint: "8 1C",
        ..Case::default()
    }
    .sliced();
    let inside = |[x, y]: [f64; 2]| x.min(y) > 101.5 && x.max(y) < 110.5;
    for line in &lines {
        assert!(
            !line.kind.ends_with("wall") || !inside(line.middle()),
            "{line:?}"
        );
    }
    let wanted = |[x, y]: [f64; 2]| match (y > 111.0, x < 106.0) {
        (true, true) => Some(2),
        (true, false) => Some(3),
        (false, _) => None,
    };
    let walls: Vec<Line> = (lines.iter())
        .filter(|line| line.kind == "Outer wall")
        .cloned()
        .collect();
    let (back, others): (Vec<Line>, Vec<Line>) =
        (walls.into_iter()).partition(|line| wanted(line.middle()).is_some());
    let share = right(&back, "Outer wall", |at| wanted(at).unwrap());
    assert!(share > 0.97, "{share}");
    // What the picture leaves bare is in the paint of each place: in front
    // there is more of the second the lower it is.
    let front = |layer: usize, filament: usize| -> f64 {
        (others.iter())
            .filter(|line| line.middle()[1] < 101.0)
            .filter(|line| line.layer == layer && line.filament == filament)
            .map(Line::long)
            .sum()
    };
    let high = lines.iter().map(|line| line.layer).max().unwrap();
    assert!(front(2, 2) > 8.0 && front(2, 4) > 0.5, "{others:?}");
    assert!(front(high - 1, 4) > 8.0 && front(high - 1, 2) > 0.5);
    // What is not seen is in one.
    assert_eq!(filaments(&lines, "Internal solid infill").len(), 1);
}

/// Parts of one object with the same picture are walled and filled as one where
/// they touch, as they are without it, and each has the whole picture.
#[test]
fn parts_that_touch_are_laid_as_one_with_a_picture_each() {
    for line in ["proj=0;axis=2;rs=3", "proj=0;axis=1;rs=2"] {
        let (lines, _) = Case {
            picture: &quarters(),
            line,
            parts: 2,
            ..Case::default()
        }
        .sliced();
        let between = |[x, y]: [f64; 2]| (110.5..113.5).contains(&x) && y > 101.5 && y < 110.5;
        for line in &lines {
            assert!(
                !line.kind.ends_with("wall") || !between(line.middle()),
                "{line:?}"
            );
        }
        if line.contains("axis=2") {
            let own = |[x, y]: [f64; 2]| quarter([if x > 112.0 { x - 12.0 } else { x }, y]);
            let share = right(&lines, "Top surface", own);
            assert!(share > 0.9, "{share}");
        } else {
            // On the back of each the right half, seen from there, is the left
            // one of the other.
            for (from, wanted) in [
                (100.0, [1, 3]),
                (106.0, [2, 4]),
                (112.0, [1, 3]),
                (118.0, [2, 4]),
            ] {
                let back: Vec<&Line> = (lines.iter())
                    .filter(|line| line.kind == "Outer wall" && line.middle()[1] > 111.0)
                    .filter(|line| (from + 1.0..from + 5.0).contains(&line.middle()[0]))
                    .collect();
                assert!(
                    back.iter().all(|line| wanted.contains(&line.filament)),
                    "{from} {back:?}"
                );
            }
        }
    }
}

/// A part keeps the box and the turn the picture was laid on it with, told from
/// the middle of its mesh, whatever is left of it now.
#[test]
fn a_part_keeps_where_the_picture_was_laid() {
    let laid = |own: &str| {
        let (lines, _) = Case {
            picture: &quarters(),
            part: &[TOPS, &[("image_fill_params", own)]].concat(),
            ..Case::default()
        }
        .sliced();
        lines
    };
    // Twice as wide and as deep: the part has its lower left quarter.
    let lines = laid("v=1;bx=-6,-6,-1,18,18,1");
    assert_eq!(filaments(&lines, "Top surface"), BTreeSet::from([3]));
    // A quarter of a turn on.
    let lines = laid("v=1;bx=-6,-6,-1,6,6,1;fr=0,1,0,0,-1,0,0,0,0,0,1,0");
    let share = right(&lines, "Top surface", |[x, y]| quarter([y, 212.0 - x]));
    assert!(share > 0.98, "{share}");
}

/// The picture goes up a part as it does without a raft: the reference has it
/// lower by the raft's height.
#[test]
fn a_raft_does_not_move_the_picture() {
    let first_blue = |set: &str| {
        let (lines, _) = Case {
            // Blue over red.
            picture: &png(1, &[BLUE, RED]),
            line: FROM_BEHIND,
            part: WALLS,
            set,
            ..Case::default()
        }
        .sliced();
        let walls = || lines.iter().filter(|line| line.kind == "Outer wall");
        let blue = walls().filter(|line| line.filament == 3);
        let first = walls().map(|line| line.layer).min().unwrap();
        blue.map(|line| line.layer).min().unwrap() - first
    };
    // Over 1 mm: the fifth layer after a first of 0.25 mm, the sixth where the
    // first, on the raft, is 0.2 mm as the rest.
    assert_eq!(first_blue("{}"), 4);
    assert_eq!(first_blue(r#"{"raft_layers": "2"}"#), 5);
}

/// A picture comes with the file, from whoever made it. What is wrong with it
/// is said, and the part is printed without.
#[test]
fn what_is_wrong_with_a_picture_is_said() {
    let quarters = quarters();
    let cut = &quarters[..quarters.len() - 30];
    let mut huge = quarters.clone();
    huge[16..24].fill(0xff);
    let said = |picture: &[u8]| {
        let (lines, said) = Case {
            picture,
            ..Case::default()
        }
        .sliced();
        assert_eq!(filaments(&lines, "Top surface"), BTreeSet::from([1]));
        assert_eq!(said.len(), 1, "{said:?}");
        said.concat()
    };
    for broken in [&b"no picture"[..], cut, &huge] {
        assert!(said(broken).contains("picture"), "{}", said(broken));
    }
    let case = Case {
        picture: &quarters,
        ..Case::default()
    };
    for (rows, told) in [
        // None named, no line that can be read, no filaments to lay it in.
        ("1,2,1,1,50,0,g1234,m3,u7".to_owned(), "picture"),
        ("1,2,1,1,50,0,g1234,m3,u7,ir7g".to_owned(), "picture"),
        (
            format!("1,2,1,1,50,0,g1234,m3,u7,ir{}", "763d313b696d673d6162"),
            "picture",
        ),
    ] {
        let (lines, said) = case.sliced_with(&rows);
        assert!(!lines.is_empty());
        assert!(said.concat().contains(told), "{rows}: {said:?}");
    }
}

// ---- putting one on ("Apply image fill") ----

/// A project with its block alone, and the block's object and part.
fn plain() -> (Model, u64, u64) {
    let model = Case {
        part: &[],
        ..Case::default()
    }
    .model("");
    let object = &model.objects()[0];
    let (object, part) = (object.id(), object.shape().part_ids()[0]);
    (model, object, part)
}

fn own(model: &Model, key: &str) -> Option<String> {
    let part = &model.objects()[0].shape().parts()[0];
    let settings = part.settings();
    (settings.into_iter()).find_map(|(own, value)| (own == key).then_some(value))
}

#[test]
fn a_picture_put_on_a_part_is_painted_printed_and_saved() {
    let (mut model, object, part) = plain();
    let now = model.image_fill(object, part).unwrap();
    assert_eq!(now.fill.filaments, [1, 2, 3, 4]);
    assert!(!now.fill.tops && !now.fill.walls && now.painted.is_empty());
    let picture = Picture::read(&quarters()).unwrap();
    let fill = ImageFill {
        picture: Some(picture.name().to_owned()),
        tops: true,
        ..now.fill
    };
    let done = (model.set_image_fill(None, object, part, &fill, Some(&picture))).unwrap();
    // Two triangles with a longest edge of 17 mm, cut in four five times.
    assert_eq!((done.facets, done.filaments), (2048, 4));
    let paint = model.objects()[0].shape().parts()[0].paint_codes(PaintKind::Color);
    let on: Vec<u32> = paint.iter().map(|(at, _)| *at).collect();
    assert_eq!(on, [2, 3]);
    // The mixed filament that carries it, and what is printed in it.
    let mixed = model.mixed();
    let row = mixed.row(5).unwrap();
    assert_eq!((row.a, row.b, &row.ids[..]), (1, 2, &[1, 2, 3, 4][..]));
    for key in ["wall_filament", "solid_infill_filament"] {
        assert_eq!(own(&model, key).as_deref(), Some(ROW), "{key}");
    }
    let line = own(&model, "image_fill_params").unwrap();
    let name = picture.name();
    assert_eq!(
        line,
        format!("v=1;img={name};proj=0;axis=2;pf=0;sub=5;det=1;rs=1;bx=-6,-6,-1,6,6,1;f=1,2,3,4")
    );
    let (lines, said) = sliced(&model, "{}");
    assert_eq!(said, Vec::<String>::new());
    let share = right(&lines, "Top surface", quarter);
    assert!(share > 0.98, "{share}");
    assert_eq!(filaments(&lines, "Bottom surface"), BTreeSet::from([1]));

    // In a file of its own it is all there, and it is laid the same.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.3mf");
    model.save(&path, &Saving::Own, None).unwrap();
    let again = Model::open(&path).unwrap();
    let held = again.objects()[0].shape();
    let (object, part) = (again.objects()[0].id(), held.part_ids()[0]);
    let now = again.image_fill(object, part).unwrap();
    assert_eq!(now.fill, fill);
    assert_eq!(now.painted, [1, 2, 3, 4]);
    assert_eq!(held.parts()[0].paint_codes(PaintKind::Color), paint);
    assert_eq!(again.picture(name).unwrap().unwrap().file(), picture.file());
    let (other, _) = sliced(&again, "{}");
    assert_eq!(format!("{lines:?}"), format!("{other:?}"));
}

#[test]
fn putting_it_on_again_keeps_the_mixed_filament_and_drops_the_old_picture() {
    let (mut model, object, part) = plain();
    let (first, second) = (
        Picture::read(&quarters()).unwrap(),
        Picture::read(&halves()).unwrap(),
    );
    let mut fill = model.image_fill(object, part).unwrap().fill;
    fill.picture = Some(first.name().to_owned());
    (fill.tops, fill.walls) = (true, true);
    model
        .set_image_fill(None, object, part, &fill, Some(&first))
        .unwrap();
    fill.picture = Some(second.name().to_owned());
    (fill.tops, fill.filaments) = (false, vec![2, 3]);
    model
        .set_image_fill(None, object, part, &fill, Some(&second))
        .unwrap();
    let mixed = model.mixed();
    assert_eq!(mixed.rows().len(), 1);
    assert_eq!((mixed.rows()[0].a, mixed.rows()[0].b), (2, 3));
    assert_eq!(own(&model, "solid_infill_filament"), None);
    assert_eq!(own(&model, "wall_filament").as_deref(), Some(ROW));
    let names: Vec<String> = model.pictures().into_keys().collect();
    assert_eq!(names, [second.name()]);
    // With neither the paint stays, and the row for whatever else has it.
    fill.walls = false;
    fill.picture = None;
    fill.gradient = Some(false);
    model
        .set_image_fill(None, object, part, &fill, None)
        .unwrap();
    assert_eq!(own(&model, "wall_filament"), None);
    assert_eq!(model.mixed().rows().len(), 1);
    // The row has the picture still.
    assert_eq!(model.pictures().len(), 1);
    assert_eq!(model.image_fill(object, part).unwrap().painted, [2, 3]);
}

#[test]
fn a_part_brought_in_from_another_project_has_its_picture() {
    let (mut other, object, part) = plain();
    let picture = Picture::read(&quarters()).unwrap();
    let mut fill = other.image_fill(object, part).unwrap().fill;
    fill.picture = Some(picture.name().to_owned());
    other
        .set_image_fill(None, object, part, &fill, Some(&picture))
        .unwrap();
    let mut model = Model::new();
    model.import(None, &other, None).unwrap();
    assert!(model.picture(picture.name()).unwrap().is_ok());
}

#[test]
fn what_cannot_be_put_on_is_said() {
    let (mut model, object, part) = plain();
    let picture = Picture::read(&quarters()).unwrap();
    let fill = ImageFill {
        picture: Some(picture.name().to_owned()),
        ..model.image_fill(object, part).unwrap().fill
    };
    let before = own(&model, "image_fill_params");
    let mut says = |change: &dyn Fn(&mut ImageFill), picture: Option<&Picture>| {
        let mut fill = fill.clone();
        change(&mut fill);
        let failed = model.set_image_fill(None, object, part, &fill, picture);
        failed.unwrap_err().to_string()
    };
    for (said, wanted) in [
        (
            says(&|fill| fill.filaments.clear(), Some(&picture)),
            "No filaments were allowed for the image fill.",
        ),
        (
            says(&|fill| fill.picture = None, None),
            "No image and no gradient was chosen.",
        ),
        (says(&|_| (), None), "The image could not be decoded."),
        (
            says(
                &|fill| fill.projecting = Projecting::Texture,
                Some(&picture),
            ),
            "This part has no texture coordinates to project through.",
        ),
        (
            says(&|fill| fill.only = 2, Some(&picture)),
            "Nothing is painted with the selected filament.",
        ),
    ] {
        assert_eq!(said, wanted);
    }
    assert_eq!(own(&model, "image_fill_params"), before);
    assert!(model.mixed().rows().is_empty());
}
