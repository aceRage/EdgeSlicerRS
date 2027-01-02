# Build and run

```bash
git submodule update --init
cargo test --workspace
export EDGE_PROFILES=reference/EdgeSlicer/resources/profiles
cargo run --release -p edge-cli -- inspect reference/EdgeSlicer/tests/mcbrim_test.3mf
cargo run --release -p edge-cli -- slice reference/EdgeSlicer/tests/mcbrim_test.3mf --plate 2 --svg layer.svg
cargo run --release -p edge-cli -- slice reference/EdgeSlicer/resources/handy_models/3DBenchy.3mf --gcode benchy.gcode
cargo run --release -p edge-cli -- slice model.stl --vendor Snapmaker --machine "Snapmaker U1 (0.4 nozzle)" \
  --process "0.20mm Standard @Snapmaker U1 (0.4 nozzle)" --filament "Snapmaker PLA @U1" --bed-type "Textured PEI Plate" --gcode model.gcode
cargo run --release -p edge-cli -- preset Snapmaker process "0.20mm Standard @Snapmaker U1 (0.4 nozzle)"
# slice arranges a model that is not a project of the reference's kind (an STL, OBJ, AMF, glTF or STEP file, a 3MF
# another program wrote or one without printer settings) before slicing it, as the reference's
# command line does; --arrange 0 leaves it where the file has it (--arrange takes the reference's
# 0 off, 1 on, else as it decides). The pile goes where the printer would rather have it
# (best_object_pos, the H2D's 0.3x0.5, the A1 mini's 0.7x0.5).
# --arrange 1 on a project with plates of its own arranges the plate that is sliced and leaves the
# others; a plate printed by object is arranged by itself when the printer chosen has a head that
# needs other room than the one the project was made for.
# A project arranged as the reference's Arrange does (every plate, or --plate N), saved, and where
# everything stands written as JSON, to compare with the reference's --arrange 1 --export-3mf
cargo run --release -p edge-cli -- arrange reference/EdgeSlicer/tests/mcbrim_test.3mf --out arranged.3mf --layout arranged.json
# Every copy turned the way up the reference's "Auto orient" turns it (or one plate's, --plate N);
# with --command-line, what the reference's --orient 1 finds for each object, in its own lines
cargo run --release -p edge-cli -- orient reference/EdgeSlicer/resources/handy_models/3DBenchy.3mf --command-line
# What stands beside the parts made geometry of them, for any slicer: support fins, fin walls and brim
# fins, or with --stabilizers those; --apart makes objects of their own, --one-line tines one line wide,
# --ears-off turns brim ears off with brim fins
cargo run --release -p edge-cli -- bake project.3mf --out baked.3mf
# A model or project saved as a project file the reference opens as its own: a 3MF keeps its own
# settings, an STL is saved without any; --vendor/--machine/--process/--filament save it with presets.
# What the file holds that would not be kept is listed and nothing is written, unless --accept-losses.
# A plate whose G-code paths cross (two parts in one another, one in the prime tower) is refused, and an
# object with empty layers between those it prints, unless --no-check.
# --timings says how long each stage of a slice took (on stdout, never in the G-code).
cargo run --release -p edge-cli -- save model.stl --out model.3mf --vendor Snapmaker --machine "Snapmaker U1 (0.4 nozzle)" \
  --process "0.20mm Standard @Snapmaker U1 (0.4 nozzle)" --filament "Snapmaker PLA @U1"
# Every object of a model as one STEP file of solids, as the reference's --export-step; a part that came from
# a STEP file keeps its exact surfaces, any other is the flat faces of its mesh ("Writing STEP files")
cargo run --release -p edge-cli -- export-step project.3mf --out project.step
```
