//! Prints what the bodies of STEP files come to, and writes them as STL.
//!
//! `measure [--linear mm] [--angular rad] [--split] [--stl folder] file...`

use std::path::PathBuf;
use std::time::Instant;

use edge_step::{Fineness, StepFile};

fn main() {
    let mut fine = Fineness::default();
    let mut split = false;
    let mut folder: Option<PathBuf> = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut number = || arguments.next().and_then(|text| text.parse().ok());
        match argument.as_str() {
            "--linear" => fine.linear = number().expect("a number"),
            "--angular" => fine.angular = number().expect("a number"),
            "--split" => split = true,
            "--stl" => folder = arguments.next().map(PathBuf::from),
            file => measure(file, fine, split, folder.as_deref()),
        }
    }
}

fn measure(file: &str, fine: Fineness, split: bool, folder: Option<&std::path::Path>) {
    let start = Instant::now();
    let read = match StepFile::open(file) {
        Ok(read) => read,
        Err(error) => return println!("{file}\terror\t{error}"),
    };
    let opened = start.elapsed();
    let parts = match read.parts(fine, split) {
        Ok(parts) => parts,
        Err(error) => return println!("{file}\terror\t{error}"),
    };
    let took = start.elapsed();
    let stem = PathBuf::from(file);
    let stem = stem.file_stem().unwrap_or_default().to_string_lossy();
    for (at, part) in parts.iter().enumerate() {
        let area: f64 = (0..part.mesh.triangles.len())
            .map(|k| {
                let [a, b, c] = part.mesh.triangle(k).map(|p| p.map(f64::from));
                let (p, q) = (
                    [0, 1, 2].map(|c| b[c] - a[c]),
                    [0, 1, 2].map(|k| c[k] - a[k]),
                );
                let cross = [
                    p[1] * q[2] - p[2] * q[1],
                    p[2] * q[0] - p[0] * q[2],
                    p[0] * q[1] - p[1] * q[0],
                ];
                0.5 * cross.iter().map(|c| c * c).sum::<f64>().sqrt()
            })
            .sum();
        let (low, high) = part.mesh.bounds().expect("a part has points");
        println!(
            "{stem}\t{}\t{}\t{:.5}\t{:.5}\t{:?}\t{:?}\t{}",
            part.name,
            part.mesh.triangles.len(),
            part.mesh.signed_volume(),
            area,
            low,
            high,
            part.notes.join("; "),
        );
        if let Some(folder) = folder {
            let name = folder.join(format!("{stem}_{at}.stl"));
            std::fs::write(name, edge_mesh::stl::to_binary(&part.mesh)).expect("a folder");
        }
    }
    eprintln!("{stem}: read in {opened:.2?}, all in {took:.2?}");
}
