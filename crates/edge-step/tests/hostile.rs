//! Files that are cut short, garbled or made to do harm: an answer or an
//! error, soon, and never a panic. `EDGE_STEP_FUZZ=<rounds>` looks for longer.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use edge_step::{Fineness, StepError, StepFile};

const FILES: [&str; 14] = [
    "block",
    "cone_cut",
    "sphere_point",
    "sphere_seam",
    "sphere_bitten",
    "torus_seams",
    "elbow",
    "apple",
    "sphere_offset",
    "lofted",
    "window",
    "countersunk",
    "assembly",
    "tessellated",
];

fn text(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("files")
        .join(format!("{name}.step"));
    std::fs::read(path).unwrap()
}

/// Reads and cuts; says what went wrong beyond an error.
fn read(what: &str, bytes: &[u8]) -> Result<usize, StepError> {
    let coarse = Fineness {
        linear: 0.1,
        angular: 0.8,
    };
    let start = Instant::now();
    let answer = catch_unwind(AssertUnwindSafe(|| {
        StepFile::parse(bytes)?.parts(coarse, false)
    }));
    let took = start.elapsed();
    if answer.is_err() || took > Duration::from_secs(20) {
        let path = std::env::temp_dir().join("edge-step-hostile.step");
        std::fs::write(&path, bytes).unwrap();
        panic!("{what}: {took:?}, kept as {}", path.display());
    }
    (answer.unwrap()).map(|parts| parts.iter().map(|part| part.mesh.triangles.len()).sum())
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % sides
    }
}

fn rounds(few: usize) -> usize {
    (std::env::var("EDGE_STEP_FUZZ").ok())
        .and_then(|text| text.parse().ok())
        .unwrap_or(few)
}

#[test]
fn files_cut_short() {
    for name in FILES {
        let whole = text(name);
        // Without its closing words a file still has all its data.
        let end = whole.iter().rposition(|&c| c == b')').unwrap();
        for k in 0..rounds(25) {
            let to = whole.len() * k / rounds(25);
            // What was cut off is missed: nothing is made from the rest.
            assert!(
                read(name, &whole[..to]).is_err() || to > end,
                "{name} up to {to}"
            );
        }
    }
}

#[test]
fn files_with_changes() {
    let numbers: [&[u8]; 12] = [
        b"0",
        b"-1",
        b"1e308",
        b"-1e308",
        b"1e-308",
        b"1e9",
        b"0.5",
        b"$",
        b"*",
        b"99999999999999999999",
        b"()",
        b"''",
    ];
    let mut dice = Dice(20261224);
    for name in FILES {
        let whole = text(name);
        let places: Vec<(usize, usize)> = tokens(&whole);
        for round in 0..rounds(60) {
            let mut bytes = whole.clone();
            match round % 3 {
                // Any bytes.
                0 => {
                    for _ in 0..1 + dice.roll(4) {
                        let at = dice.roll(bytes.len());
                        bytes[at] = dice.roll(256) as u8;
                    }
                }
                // One value for another of the file, or an odd one.
                1 => {
                    let (from, to) = places[dice.roll(places.len())];
                    let other = places[dice.roll(places.len())];
                    let new = whole[other.0..other.1].to_vec();
                    bytes.splice(from..to, new);
                }
                _ => {
                    let (from, to) = places[dice.roll(places.len())];
                    bytes.splice(from..to, numbers[dice.roll(numbers.len())].iter().copied());
                }
            }
            let _ = read(&format!("{name} {round}"), &bytes);
        }
    }
}

/// Where the numbers and links of a file's data are.
fn tokens(bytes: &[u8]) -> Vec<(usize, usize)> {
    let data = bytes.windows(5).position(|w| w == b"DATA;").unwrap() + 5;
    let mut found = Vec::new();
    let mut at = data;
    while at < bytes.len() {
        let part = |c: u8| c.is_ascii_digit() || matches!(c, b'#' | b'.' | b'-' | b'+' | b'E');
        let start = at;
        while at < bytes.len() && part(bytes[at]) {
            at += 1;
        }
        if at > start {
            found.push((start, at));
        }
        at += 1;
    }
    found
}

fn file(data: &str) -> Vec<u8> {
    format!(
        "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n{data}\nENDSEC;\nEND-ISO-10303-21;\n"
    )
    .into_bytes()
}

#[test]
fn what_is_no_step_file() {
    assert!(matches!(read("", b""), Err(StepError::NotStep)));
    assert!(matches!(
        read("", b"solid x\nendsolid x\n"),
        Err(StepError::NotStep)
    ));
    assert!(matches!(read("", &file("")), Err(StepError::Empty)));
}

#[test]
fn lists_in_lists_without_end() {
    let deep = format!("#1=A({}{});", "(".repeat(1_000_000), ")".repeat(1_000_000));
    assert!(read("deep", &file(&deep)).is_err());
    assert!(read("deep", &file(&format!("#1=A({}", "(".repeat(1_000_000)))).is_err());
}

#[test]
fn things_made_of_themselves() {
    // A curve, a surface and a shell that link to themselves, in the place of
    // each such thing of a real file.
    let whole =
        String::from_utf8(text("lofted")).unwrap() + &String::from_utf8(text("elbow")).unwrap();
    assert!(whole.contains("ADVANCED_FACE"));
    for name in ["cone_cut", "lofted", "elbow", "assembly", "sphere_offset"] {
        let whole = String::from_utf8(text(name)).unwrap();
        for line in whole.lines().filter(|line| line.starts_with('#')) {
            let Some((id, record)) = line.split_once('=') else {
                continue;
            };
            // Its first link becomes one to itself.
            let Some(from) = record.find('#') else {
                continue;
            };
            let to =
                from + 1 + (record[from + 1..].find(|c: char| !c.is_ascii_digit())).unwrap_or(0);
            let own = format!("{id}={}{}{}", &record[..from], id.trim(), &record[to..]);
            let _ = read(
                &format!("{name} {id}"),
                whole.replacen(line, &own, 1).as_bytes(),
            );
        }
    }
}

#[test]
fn an_assembly_that_doubles_at_every_step() {
    // Thirty products, each holding the next one twice: a thousand million
    // blocks from a few lines.
    let mut data = String::from(
        "#1=APPLICATION_CONTEXT('');#2=PRODUCT_CONTEXT('',#1,'');\
         #3=PRODUCT_DEFINITION_CONTEXT('',#1,'');\
         #4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#5))REPRESENTATION_CONTEXT('',''));\
         #5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\
         #6=CARTESIAN_POINT('',(0.,0.,0.));#7=AXIS2_PLACEMENT_3D('',#6,$,$);\
         #8=TRIANGULATED_SURFACE_SET('',#9,3,((0.,0.,1.)),$,((1,2,3)));\
         #9=COORDINATES_LIST('',3,((0.,0.,0.),(1.,0.,0.),(0.,1.,0.)));\n",
    );
    let steps = 30;
    for k in 0..steps {
        let at = 100 + 20 * k;
        let item = if k + 1 == steps { "#7,#8" } else { "#7" };
        data += &format!(
            "#{}=PRODUCT('p{k}','p{k}','',(#2));#{}=PRODUCT_DEFINITION_FORMATION('','',#{at});\
             #{}=PRODUCT_DEFINITION('','',#{},#3);#{}=PRODUCT_DEFINITION_SHAPE('','',#{});\
             #{}=SHAPE_REPRESENTATION('',({item}),#4);#{}=SHAPE_DEFINITION_REPRESENTATION(#{},#{});\n",
            at,
            at + 1,
            at + 2,
            at + 1,
            at + 3,
            at + 2,
            at + 4,
            at + 5,
            at + 3,
            at + 4,
        );
        if k + 1 < steps {
            for twice in 0..2 {
                data += &format!(
                    "#{}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#{},#{},$);\n",
                    at + 6 + twice,
                    at + 2,
                    at + 22,
                );
            }
        }
    }
    assert!(matches!(
        read("bomb", &file(&data)),
        Err(StepError::TooMuch)
    ));
}
