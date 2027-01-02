//! How long the Library takes on a folder of made-up files:
//! `cargo run --release -p edge-library --example library_times -- <folder> [files]`.
//! The folder is made and filled where it is not there yet, and the index is
//! kept beside it, in `<folder>.data`.

use std::{
    collections::HashSet,
    error::Error,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};

use edge_library::{Folder, Index, Listing, Query, Sort, scan};
use zip::{ZipWriter, write::SimpleFileOptions};

/// A box as a binary STL.
fn stl(side: f32) -> Vec<u8> {
    let corner = |at: usize| [(at & 1) as f32, (at >> 1 & 1) as f32, (at >> 2) as f32];
    let faces = [
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    let mut out = vec![0; 80];
    out.extend((faces.len() as u32).to_le_bytes());
    for face in faces {
        out.extend([0; 12]);
        for value in face.into_iter().flat_map(corner) {
            out.extend((value * side).to_le_bytes());
        }
        out.extend([0; 2]);
    }
    out
}

/// A project with its settings, two plates and their pictures.
fn project(number: usize) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), Box<dyn Error>> {
        zip.start_file(name, SimpleFileOptions::default())?;
        Ok(zip.write_all(bytes)?)
    };
    let vertices: String = (0..3000)
        .map(|at| {
            format!(
                "<vertex x=\"{at}.25\" y=\"{}\" z=\"{}.5\"/>",
                at * 7 % 101,
                at % 13
            )
        })
        .collect();
    let model = format!(
        "<?xml version=\"1.0\"?><model><metadata name=\"Title\">Model {number}</metadata>\
         <metadata name=\"Designer\">Maker {}</metadata><resources><object id=\"1\"><mesh>\
         <vertices>{vertices}</vertices></mesh></object></resources></model>",
        number % 40
    );
    add("3D/3dmodel.model", model.as_bytes())?;
    add(
        "Metadata/model_settings.config",
        b"<config><plate><metadata key=\"plater_id\" value=\"1\"/>\
          <metadata key=\"plater_name\" value=\"Body\"/></plate>\
          <plate><metadata key=\"plater_id\" value=\"2\"/></plate></config>",
    )?;
    let settings = "\"some_setting\": \"0.2\",\n".repeat(700);
    add("Metadata/project_settings.config", settings.as_bytes())?;
    let mut picture = b"\x89PNG".to_vec();
    picture.extend((0..20_000_u32).map(|at| (at.wrapping_mul(2_654_435_761) >> 24) as u8));
    for plate in 1..=2 {
        add(&format!("Metadata/plate_{plate}.png"), &picture)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn fill(folder: &Path, files: usize) -> Result<(), Box<dyn Error>> {
    for number in 0..files {
        let dir = folder.join(format!("group {}/set {}", number % 20, number % 200));
        fs::create_dir_all(&dir)?;
        if number % 2 == 0 {
            fs::write(dir.join(format!("part {number}.3mf")), project(number)?)?;
        } else {
            fs::write(dir.join(format!("part {number}.stl")), stl(number as f32))?;
        }
    }
    Ok(())
}

fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let begun = Instant::now();
    let out = work();
    println!(
        "{what:<28} {:>9.2} ms",
        begun.elapsed().as_secs_f64() * 1000.0
    );
    out
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().ok_or("name a folder")?);
    let files = args.next().map_or(Ok(10_000), |files| files.parse())?;
    if !folder.exists() {
        fill(&folder, files)?;
    }
    let folders = [Folder::new(folder.to_str().ok_or("not a name in UTF-8")?)];
    let data = folder.with_extension("data");
    let stop = AtomicBool::new(false);
    let look = |previous: &Index| scan(&folders, previous, 1, &stop, |_| {}).ok_or("stopped");

    let index = timed("first scan", || look(&Index::default()))?;
    println!("{:?}", index.folders[0]);
    let again = timed("second scan", || look(&index))?;
    assert_eq!(index.entries, again.entries);
    timed("keeping the index", || index.save(&data))?;
    println!(
        "{:<28} {:>9} bytes",
        "its size",
        fs::metadata(data.join(edge_library::INDEX))?.len()
    );
    let (loaded, _) = timed("reading it back", || Index::load(&data));
    assert_eq!(loaded, index);
    let listing = timed("listing", || {
        Listing::new(&loaded, &folders, &HashSet::new(), 1)
    });
    for (what, text, sort) in [
        ("all, newest first", "", Sort::Newest),
        ("all, by name", "", Sort::Name),
        ("search \"maker 8\"", "maker 8", Sort::Name),
        ("search \"part 77\"", "part 77", Sort::Newest),
        ("search without a match", "no such thing", Sort::Name),
    ] {
        let query = Query {
            text: text.into(),
            sort,
            ..Query::default()
        };
        let found = timed(what, || {
            std::hint::black_box(listing.find(std::hint::black_box(&query)))
        });
        println!("{:<28} {:>9}", "", found.rows.len());
    }
    Ok(())
}
