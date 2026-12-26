//! A choice typed on the command line by a name its setting does not have
//! is refused, as the reference's command line refuses it.

use std::process::Command;

fn refused(set: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_edge"))
        .args(["slice", "no such file.stl"])
        .args(set)
        .output()
        .unwrap();
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_name_the_setting_does_not_have_is_refused() {
    let said = refused(&["--bed-type", "Glass"]);
    assert!(
        said.contains("Invalid value for option --bed-type: Glass (it can be Default Plate, "),
        "{said}"
    );
    let said = refused(&["--nozzle-set", "T2", "wall_sequence=outside in"]);
    assert!(
        said.contains("Invalid value for option --nozzle-set T2 wall_sequence: outside in ("),
        "{said}"
    );
    // One it has gets as far as the file.
    let said = refused(&["--bed-type", "Textured PEI Plate"]);
    assert!(!said.contains("Invalid value"), "{said}");
}
