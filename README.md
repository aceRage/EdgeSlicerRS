# EdgeSlicerRS

A from-scratch Rust slicing engine for EdgeSlicer, built for speed, with the
start of a Tauri desktop app. The C++ EdgeSlicer stays the shipping
product and the reference this engine is checked against; nothing here
replaces it until output matches on the printers we care about.

## Layout

| Path | What it is |
| --- | --- |
| `crates/edge-geom` | Fixed-point 2D geometry (nanometre `i64`, same scale as libslic3r): points, polygons, regions, convex hull |
| `crates/edge-mesh` | Indexed triangle mesh, transforms, STL read/write, OBJ and glTF 2.0 (`gltf`) with the colours of their materials and vertices and the pictures they are covered with (`covering`); the triangle selector (`selector`: paint on a mesh's triangles, split as finely as a stroke needs, and the codes a project stores them as, a port of the reference's `TriangleSelector`) and a tree of boxes for what a line of sight meets (`raycast`), which the desktop app's painting tools work with; the Airbrush's field of sprayed colour, gradients and patterns, its bake into paint and its way onto a mesh made of the part (`airbrush`); a mesh cut in two by a plane (`cut`: both halves closed, each capped over the edges the cut opened by ear cutting that keeps every corner and refuses no outline, one that crosses itself by a hair included, the reference's `cut_mesh` made watertight), and the shapes of a cut's connectors (`connector`: prisms, frustums, a dowel's two cones, a snap, solids of revolution and prisms over an outline, which the engine's push-fit pin, `edge_engine::pushfit`, is made of), which the desktop app's "Cut" works with; corners a hair apart welded into one with the mesh kept closed (`tidy`); solid booleans (`boolean`: union, difference, intersection of two closed meshes, and `csg` for a model's parts in order, through the Manifold library's pure-Rust port `manifold-rust`, which only this module names). An operand must bound a volume: not empty, finite, closed and consistently wound (welded along open edges first, turned outward if inside out); one that is not is refused ("does not bound a volume"). Shells that cross one another are united first; a shell that crosses itself is taken (or refused, on request) and the result then checked against its complement by volume. A result is always closed, consistently wound and free of zero-area triangles in single precision, or an error; the same input gives the same bytes. Where two parts of a result only touch, or a sliver is thinner than single precision, the library's exact test can still find the result touching itself, by no more than the rounding |
| `crates/edge-config` | Vendor presets resolved through `inherits`, `include` and `renamed_from`; a person's own presets (`user`), read, written, renamed and deleted in the reference's layout and format (`<data>/user/default/{machine,filament,process}/<name>.json` with `.info`, only what differs from the parent) and resolved through their chain into the vendor's; preset bundles imported and exported as the reference's "Import Configs" and "Export Preset Bundle" do (`bundle`: `.json`, `.zip`, `.orca_printer`, `.orca_filament`); the reference's defaults for every setting, and the text form it writes settings in |
| `crates/edge-step` | STEP files (ISO 10303-21; the exact shapes of AP203, AP214 and AP242, and AP242's ready triangles) read and cut into meshes, without Open CASCADE or any other library: units, products and assemblies, every elementary surface, splines, extrusions, revolutions and offsets, each edge cut once so that a closed solid is a closed mesh. And the other way, meshes written as solids of flat faces, or as the exact solids of the STEP files they came from. See "STEP files" and "Writing STEP files" |
| `crates/edge-3mf` | AMF files (`amf`), and 3MF projects: objects, parts and their roles, instances, plates, project settings, and colours painted onto triangles; and writing a project back in the reference's own layout (`write`), keeping what was read and not changed (every kind of paint, per-object and per-part settings, layer ranges and heights, cut information and the recipes of cuts kept editable, a plate's settings and pictures, every other entry) and leaving out print-host addresses and keys; the G-code set at each plate's layers (pauses, custom G-code, filament changes), read and written as the reference does |
| `crates/edge-fuzzy` | Fuzzy skin: walls roughened by moving their points or changing their width, with the noise it is drawn from (a port of the reference's FuzzySkin and of the libnoise modules it uses) |
| `crates/edge-avoid` | Travel routed round the inside of a part's walls where a straight move would cross them: what a layer's moves are routed by, and the way round for each (a port of the reference's AvoidCrossingPerimeters) |
| `crates/edge-arachne` | Walls of changing width: a region's skeleton, how many lines fit along it and where that number changes, and the lines themselves (a port of the reference's Arachne) |
| `crates/edge-paint` | Which filament prints what where colours are painted on: each layer shared out from its painted outline, and paint on top and bottom faces carried through the shell |
| `crates/edge-clip` | Polygon union, difference, intersection, offset, an inner offset with a distance of its own for every vertex, and gap closing (wraps clipper2-rs; closed outlines are offset by a port of the reference's own); Minkowski sums and no-fit polygons of convex outlines, for arranging |
| `crates/edge-arrange` | Arranging objects on the bed as the reference does: each object's outline and the room kept round it, libnest2d's no-fit-polygon placer and first-fit selection over several beds with the objective of the reference's `Arrange.cpp`, and NLopt's subplex on one variable, ported step for step; and filling a bed with copies of one object, packed or in a grid |
| `crates/edge-extrusion` | Extruded line cross-section (flow) and extrusion loops |
| `crates/edge-parity` | `edge-parity`: runs the reference slicer and this engine on one project and compares time and G-code; with `--random`, on many with settings changed at random |
| `crates/edge-perimeter` | Walls, the lines that fill the gaps between them, and the infill area inside (classic constant-width generator) |
| `crates/edge-medial` | The centre line of a narrow region and how wide it is along it (wraps boostvoronoi), what part of the plane lies nearest each of a set of edges, the whole Voronoi diagram of a set of edges as plain data, and lines of changing width as extrusions. The same edges give the same diagram on every run and thread: the library's skip list has its levels from a generator each list owns, not from the thread's random numbers (`vendor/cpp_map`). And wherever they lie: all three are swept in coordinates of the edges' own, the whole diagram about the middle of the box round them, which is handed back with it |
| `crates/edge-adhesion` | Skirt and brim, with the automatic brim width |
| `crates/edge-contour` | Z contouring: a top surface, its ironing and the walls round it laid at the height of the model's surface under each point, within the layer (a port of the reference's ContourZ.cpp) |
| `crates/edge-head` | The print head as a body: the nozzle's outline and the boxes of what is round it, by printer, and whether it meets what is already laid (PrintHeadClearance.cpp) |
| `crates/edge-support` | Supports under overhangs, normal (grid) and tree, with dense tops and feet |
| `crates/edge-gcode` | Print order, seams, travel, retraction, wipe and lift, cooling, overhangs, and extrusion, written as G-code |
| `crates/edge-visibility` | How much of a part's outside can be seen from each place on its surface, which is where a seam shows least: points scattered over the mesh, rays cast from each, and the measure at any place taken from the points round it (a port of the visibility measure of the reference's SeamPlacer); and where the parts of an object meet, points on each part's surface that touch another part, which seams are moved to (its `gather_part_joints`) |
| `crates/edge-infill` | Top, bottom, bridge, solid, bridged-over-infill and sparse surfaces, and the lines that fill them, with loops for the narrow parts of solid fill; and ironing: which areas are gone over again, and the lines that do it |
| `crates/edge-text` | Text as flat shapes from a TrueType font, as the reference's embosser makes them (Emboss.cpp `text2shapes`): outlines read with `ttf-parser` and flattened as the pin's stb_truetype flattens them (checked point for point against it), laid out by advance widths with no kerning, united and healed; a character the font lacks taken from the fallback symbol font, else left out. For the ironing flow calibration's labels and the Text tool; with the style's gaps, boldness and skew, and a scan of a font file that reads only its names (`scan_file`) |
| `crates/edge-svg` | An SVG drawing as flat shapes, as the reference's reader and embosser make them (nanosvg.h, NSVGUtils.cpp): shapes with their transforms and styles, fills by the drawing's rule, strokes with joins, ends and dashes, and what of it is not made as drawn; a drawing taken apart into what is seen of each shape, with its colour (`split.rs`, SvgSplit.cpp), and circles, squares, stars, rings and the like made without a file (`simple.rs`, SimpleShape.cpp); and outlines written as a DXF file (`dxf.rs`, Format/DXF.cpp). A reader of its own, bounded in size, shapes and points; nothing in a file is run or fetched |
| `crates/edge-measure` | What can be picked on a mesh and measured, and how one part is put to another, as the reference's Measure and Assemble tools do it (Measure.cpp, UltraFitGeometry.hpp): corners, edges, circles, flat faces and curved patches; distances and angles between them; and the turns and moves that lay a face on a face, with the roll that fits their outlines |
| `crates/edge-devices` | The connections to printers, without a window and without the engine: what each family's printer shows and can be told on its Device page, sending to print hosts, the Snapmaker account, Bambu Lab printers through the UltraNet bridge, and the store of their passwords. The desktop app uses it, and a hub for phones can without the rest of the app. Its mock printers are behind the feature `mock`, for tests only |
| `apps/hub` | `edge-hub`, the Mobile Hub as a program of its own, for a computer without a window: see "The Mobile Hub" |
| `crates/edge-hub` | The Mobile Hub (RemoteHub.cpp): the small web server on the network that the EdgeSlicer phone apps pair with, with its link and QR code, its key, and its announcement by multicast DNS; the printers' state, events, controls and MJPEG cameras for the phones. No window and no engine. The desktop app has it under View > Mobile Hub, off until it is turned on; every route but the pairing ones needs the link's token |
| `crates/edge-edit` | A part's mesh edited by its faces and edges, as the reference's Edit tool does (MeshEdit.cpp): the flat or gently curved face a triangle is of, the chain an edge is of, a face pushed or pulled, and a chain cut or rounded. The reference sews strips and corner patches into the surface; here one body is laid along the chain and taken off by the exact boolean, or put to the part in an inside corner, which the reference leaves alone |
| `crates/edge-sculpt` | A part's mesh shaped by a brush, as the reference's Sculpt tool does (MeshSculpt.cpp): eleven brushes, what no brush moves (the area on the bed, sharp edges, a painted mask), and each triangle cut in four |
| `crates/edge-split` | How a model too large for the printer is cut into parts that fit, as the reference's Split to Fit plans it (SplitToVolume.cpp, SplitLabels.cpp): the box a part may take on the bed, a grid of planes with the pieces between them, the planes moved a little to better places, where dowels go and what is written on each pair of faces, and how a part is best laid on a cut face. Only the plan: `edge_engine`'s `split_to_fit.rs` carries it out |
| `crates/edge-texture` | Relief from images, as the reference's Texture displacement bakes it (TextureDisplacement.cpp, TextureBake/): the painted surface cut finely enough, each corner moved out by how bright the layers' images are there, and the triangles it can do without taken away again. Images laid from three sides, round a cylinder, round a sphere, from a view, through a frame, or on the surface laid flat (`unwrap/`: cut into pieces at sharp edges or marked seams, each flattened by least squares conformal maps, joined into a net), tiled, turned, blended; a reader and writer of its own for the height images (PNG), bounded in size |
| `crates/edge-outline` | A printable object from a picture's outline, as the reference's "Image to object..." makes it (ImageTrace.cpp, OutlineObjects.cpp, ImageObjectRecipe.cpp): a PNG or JPEG read (its size looked at first, nothing of its metadata kept) and traced into one shape or a few colours, the silhouette sized and cleaned up, and of it a cookie cutter, a box with a lid or the body and cap of a clicker round a keyboard switch, each a closed mesh on the bed; and the text a project keeps them by. The traced colours can also be parts of their own (`levels.rs`), each a drawing with the trace's settings, its place and in the first a small copy of the picture in its metadata |
| `crates/edge-template` | The placeholder language of custom G-code: `{expression}`, `{if}`, `[variable]`, and scripts, with the reference's functions (`one_of`, `digits`, `random`, `interpolate_table` …), lists and regular expressions |
| `crates/edge-time` | How long a G-code file takes, with acceleration: the file is read as a printer reads it and planned as the reference's estimator plans, or as Klipper does |
| `crates/edge-tower` | The prime tower a nozzle is primed on after a tool change |
| `crates/edge-slice` | Mesh to per-layer contours, with the model's corners and not its triangles', then to regions with holes; parallel across layers. Elephant foot compensation of the first layers; round holes made polygons of few sides, and round outlines and holes resized by what the filament prints them off by; the last layers' heights tuned so a part comes out its exact height, and layers grown downward under overhangs so they can be printed |
| `crates/edge-engine` | The whole pipeline behind one call, for whatever drives it: open a model and list its plates, settle its settings, slice with progress and cancel, G-code, a layer's lines for drawing, a vendor's presets by printer, arranging the plates (`arrange.rs`), auto orient (`orient.rs`, the reference's Orient.cpp with its cost and weights, and `orient_job.rs`, what its OrientJob orients and how the turn is put back), its printer models with the presets, picture and sizes of each; picks that stay on their part, parts and objects put together by them (`measure.rs`) and several objects made one (`assembled.rs`), what a file's model is made before it is put on a plate (`brought_in.rs`: taken for inches or metres, its objects or several files' made one object, one far larger than the bed made to fit), what stands on the plates moved with their middles when another printer has another bed (`other_bed.rs`), parts read from their files again, their mesh replaced by another file's, and made an object of their own (`reloaded.rs`), the colours an OBJ or glTF file has, those of its pictures too, put together in groups and printed in the filaments chosen for them (`file_colours.rs`), what a project's objects keep of their settings when they are brought into another (`import_mode.rs`), objects and parts sunk into the bed and dropped on it again (`sunk.rs`); and, for a set of settings, which of them a slice reads and what it notes (`followed`); where a setting may be set for one object, part or height range and whether it is followed there (`settable`), and the regions a plate is shared out among (`regions.rs`); the model's cuts (`cut.rs`: by a plane, a dovetail, with connectors and push-fit pins (`pushfit`), by a curved surface (`curved`) and by a surface swept along a line drawn on the model (`drawn`, a port of the reference's DrawCut.cpp), the connectors on either standing on the surface (`standing`), with the fork's print-in-place Flexi joints (`flexi`, FlexiJoint.cpp) and its TAC Joint (`tac`, TacJoint.cpp, its reference meshes in `tac_data.rs`), each kept editable in the project's recipe); a model too large for the printer cut into parts that fit, with dowels, pins and labels between them and each part laid out on a plate (`split_to_fit.rs`, SplitToVolume.cpp and SplitToFitJob.cpp, each cut the Cut tool's own); and text made into a part (`emboss.rs`, the reference's Emboss tool), raised flat or, with "Use surface", following the surface it stands on (`emboss_surface.rs`: the reference's CutSurface.cpp, the model's surface cut along the text's outline by one boolean through `edge_mesh::boolean` and made a solid as its `cut2model` does); and an SVG drawing made into a part the same way (`emboss_svg.rs`, GLGizmoSVG.cpp), whole or one part for each shape with a filament for each colour, kept editable in the project; and texture on a part (`textured.rs`): its layers and their paint, kept in the project as the reference keeps them, and the bake that makes relief of them, what else is painted staying where it was |
| `crates/edge-cli` | The `edge` command line |
| `tools/make_defaults.py` | Asks the reference for its default of every setting and writes the table `edge-config` carries; run again when the pin moves |
| `tools/make_settings_pages.py` | Reads the reference's process, filament and printer pages and option definitions from its source and writes the data the desktop app draws its settings pages from; run again when the pin moves, after `make_defaults.py` |
| `tools/make_placeholders.py` | Reads the placeholders of custom G-code, what each is, and the comments a G-code may not hold from the reference's source, for the desktop app's "Edit Custom G-code"; run again when the pin moves, after `make_settings_pages.py` and `make_preset_options.py` |
| `tools/make_ranges.py` | Reads the least and greatest value of every setting from the reference's source and writes the table `edge-config` refuses a value past its limits by; run again when the pin moves |
| `tools/make_names.py` | Reads the names every choice setting may have (`support_type`, `seam_position`...) from the reference's source and writes the table `edge-config` knows them by; run again when the pin moves |
| `tools/make_translations.py` | Reads the reference's gettext catalogs (`localization/i18n/<language>/*.po`) and writes the desktop app's table of each language, English included, only the entries gettext would use; run again when the pin moves |
| `tools/make_fixture.py` | Writes small test 3MFs (parts that need supports or a brim, a plain cube, two blocks in two filaments, two posts with a deck in a second filament between their tops, a post with two shelves and a low plate under one, four parts of one object (`shelves`), a plate with posts and a bar that carry a deck with a post of its own (`table`), a comb with thin teeth on the bed, three tiers with a top surface on each, bars over a base for small bridges over infill, a slab with round holes for the hole options, a slab with holes that narrow on the way up for bridging them, a slab with pockets underneath, three round ones for arc fitting: a post, a post with a hole, a slab with a wide curve and tight ones, a post that widens as it rises for scarf seams, two of two parts for seams where parts meet: a round post cut in two, and a block with a post pushed half into it, and two with seams painted on: a post with a strip painted to have them, and a cube with two sides painted to keep them off, a plate on a frame with walls wholly over air, a plate of posts a line or two across, and for Z contouring a wedge of 4 degrees, a shallow dome, a ramp meeting a flat, and the wedge with a hole down through it; and for regions, settings set on the object, a part, a height range (`object:`, `partN:`, `range:LOW:HIGH:` before a setting, or `second:` for a second object of the shape behind the first), a cube with a modifier box through its right half and with a second through its front half, a mushroom with a support blocker under half its cap, and a block leaning out 50 degrees with a support enforcer over its leaning side or that side's near half painted to have supports) to compare with the reference on |
| `tools/make_odd_plates.py` | Writes plates of odd shapes at random (open, thin, sunk, tiny, touching, mirrored, with modifiers, height ranges and settings of their own) into copies of a project, to compare with the reference on: `OUT_DIR SETTINGS_FROM.3mf FIRST_SEED COUNT`; from seed 1000 on without the kinds the reference is known to get wrong |
| `tools/make_app.sh` | Builds the desktop app and wraps it in a macOS `.app` that opens with a double click (macOS only) |
| `tools/make_project.py` | Writes one of those parts as a project whose settings are named presets, with as many filaments as are named, each list holding the value each filament reads at standard flow: how the test prints for a printer are made |
| `reference/EdgeSlicer` | Pinned submodule of the C++ slicer: profiles, test models, behaviour to match. Read-only here |
| `vendor/cpp_map` | A copy of the `cpp_map` crate (MIT or Apache-2.0), the skip list under the Voronoi library, changed so that a list is the same shape on every run; patched in for the published crate by both workspaces. Its README says what was changed. Not a member of the workspace, and kept in its own formatting |
| `vendor/boostvoronoi` | A copy of `boostvoronoi` 0.12.1 (Boost Software License), the Voronoi library itself, with quicker sums and products of the long integers it settles close cases with, which was more than half of a diagram's time. The numbers are the same to the last chunk and the diagrams to the last bit. Patched in like `vendor/cpp_map`, and its README says what was changed |
| `vendor/clipper2-rs` | A copy of `clipper2-rs` 0.3.0 (Boost Software License), the clipping library, changed so that its unions, differences and intersections are those of the reference's later version in every coordinate. Only `edge-clip` uses it. Patched in like `vendor/cpp_map`, and its README says what was changed |
| `apps/desktop` | The desktop app (Tauri): several projects open at once, each prepared, sliced, looked through layer by layer and exported, in the C++ application's tabs. A workspace of its own |

## Build and run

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

## The desktop app

```bash
cd apps/desktop
cargo run                      # the window
cargo run -- model.3mf         # the window, with a model open
cargo run -- --serve 4710      # no window: the same page at http://127.0.0.1:4710/
cargo test
```

`--mcp --datadir <folder>` starts a copy for an agent to drive: an MCP
endpoint of the reference's own kind (docs in its `tools/mcp`) at
127.0.0.1, its address and token in `<folder>/mcp/server.json`, which only
the user can read. With `--serve` too there is no window at all; without,
the window is made but never shown, brought forward or given the focus.
Such a copy runs in a test mode that stops at the places where the app
would leave it: no printer, network discovery, cloud, sign-in, update, web
page, browser or other program, and no system keychain. It refuses to start
without `--datadir`, or on a real profile folder of this app, EdgeSlicer or
Bambu Studio. Without `--mcp` none of it is there. The reference's client
works on it: `edge_mcp.py call --datadir <folder> app_state`. The tools
have its names, arguments and answers: the copy's state, log and jobs;
projects, undo and redo, printers and presets, settings of the presets, the
project, a plate, an object, a part or a height range, what stands on the
plates, layer heights, painting, slicing, layer commands, G-code and its
layers, and export, into `<folder>/mcp/out` only. Those that need the page
list its elements and click, fill and answer them, open its menus, set the
view, click and drag in the 3D view, and picture the window, a dialog or one
element: the page draws the picture itself, so nothing is read from the
screen and the window stays out of sight.
A pretend Bambu Lab printer (X1C, A1, H2D or H3C) can stand in the Device
tab: it lives inside the copy, reports what a tool gives it, and notes what
the app would have sent. Four of the reference's 80 tools are left out, as
the app has no phone hub and no Skip Objects window.

`tools/mcp/agent_copy.py` starts such a copy, calls its tools and ends it,
on a Mac, Windows or Linux; `agent_copy.py check` drives a copy of its own
through a whole round and says what held.

On a Mac, `tools/make_app.sh` builds the release app and wraps it in
`target/EdgeSlicerRS.app` (or the path given), which opens as a window with
a double click or `open target/EdgeSlicerRS.app`. The bundle finds the
profiles in `reference/EdgeSlicer` of the source tree it was built from, so
it works while that tree stays where it is; build it again after pulling.

`tools/package.py --version <name>` packs the app with the resources it
reads (profiles, fonts, calibration models, HMS texts), so that it runs
anywhere: a zip with the bundle on a Mac, with the program and its folder on
Windows. `tools/check_package.py <zip>` starts one from a new folder, slices
with it and opens its window. `.github/workflows/nightly.yml` does both each
night `main` has changed, after the tests on both systems, and replaces the
files of the `nightly` pre-release. It signs them once that is set up
(`.github/SIGNING.md`). They hold no UltraNet bridge.

A first pass at the C++ application's main window, not yet the
application: `apps/desktop/UI_PARITY.md` lists, for each of its tabs and
for the project strip, what the C++ offers, what is here, and what is
not yet.
How the page looks is the app's own (dark first, spare); the tokens and
the controls it is built from are described in `apps/desktop/ui/STYLE.md`.

- **The project strip**, at the far left: several projects open at once
  (eight at most), each with its own file, plate, presets, slices and
  Preview. New, open, switch (a click, Ctrl+PgDn / Ctrl+PgUp), drag to
  reorder, close; a dot on a project whose choices would be lost, a tick
  on one that is sliced. A slice goes on while another project is looked
  at or sliced. With "Reopen the open projects at the next start"
  (Preferences, off unless asked for) the app starts with the projects
  that were open when it was closed.
- **Prepare**: the printer, picked as in the C++ application from the
  printers added (one row for each model, its nozzles under "Diameter"),
  or the project's own; a filament preset for each filament the file
  prints in and the process, which follow a change of printer as the
  C++ application's do; the bed type the printer takes, remembered for
  each printer; the C++ application's six pages of process settings
  ("Quality" to "Others", 433 options, drawn from data made from its
  source), any of which is set over the preset for the project, with a
  mark on each option the engine does not read and the engine's note on
  each it follows in part; the filament's and the printer's pages too, with the
  number of extruders of a printer of one's own (1 to 64); the speeds for Standard and for High flow
  nozzles apart ("Standard flow", "High flow", "Both", and each nozzle
  where the process has values for each), an object's own too; the scene in 3D: the printer's bed (the vendor's model
  and picture of it where its profile has them), every plate of the
  project where the C++ application stands it, each object in its
  filaments' colours, painted colours included, or seen through
  ("X-Ray"), or with what automatic supports would hold up marked
  ("Show Overhang"); a click selects an
  object, one of its parts, or a plate. Objects and their parts are
  edited there as in the C++ application (moved, turned, scaled,
  mirrored, split, deleted, renamed, given filaments; parts changed in
  kind and added; copies made objects of their own; a part split by the
  colours painted on it, each a solid of its own; section 13 of
  `UI_PARITY.md`). An STL, OBJ, STEP, glTF, AMF or 3MF file opens
  as a project; "Save Project" and "Save Project as..." write it as a
  3MF the C++ application opens as its own, asking first about anything
  its file held that would not be kept (section 15). Each plate's "Print
  history", when, where and as what it was sent or written to a file, is
  kept in the project, and either application reads the other's.
- **Preview**: going there slices the plate. The print in 3D, read back
  from its G-code as the C++ application's is: every line as wide and
  as high as it is laid, by line type, filament, speed, acceleration,
  jerk, layer height, line width, flow, the time its layer takes, fan
  speed, temperature or pressure advance, and by the speed and flow it
  really gets to between speeding up and slowing down, with the legend
  to hide and show features, travels, wipes, retractions, seams and
  filament changes and to say what time and filament each takes, and to
  mark what hangs over, held up by supports or not; the
  layers under the one looked at darkened, if asked for; a slider with two thumbs for the layers shown and one along
  the bottom for how far the print has got, with the nozzle and where
  it is; what the print comes to, in filament, time and money: at the
  presets' prices or your own, a filament's and an hour of the printer's,
  with fees and a markup to a selling price ("Costs..."; yours stay on the
  computer, and are in G-code only where Preferences say so); and, kept
  apart,
  what is wrong with this print, what was settled without being asked,
  and the settings the profile turns on that this engine does not follow
  yet. A G-code file, or a sliced file without a model in it, is opened
  there to be looked at the same way. "Compare Slices" sets two of the
  last slices, or files, against each other: settings, features, and each
  layer line by line. "Show Center of Mass" marks where each plate,
  object and piece balances, of the model and of the print as far as it
  has got, and "Show Surface Collision" where the surfaces of two parts
  touch or cross; "Realistic View" lights the objects as glossy plastic,
  with shadows and darker creases if asked for. "Slice plate" or "Slice all", or by itself a while after each
  change ("Auto slice after changes"); and the print button: "Export
  G-code file", which writes the file the command line writes, or
  "Print", which sends those same bytes to the printer ("Upload" or
  "Upload and Print", and the "Print host upload queue").
- **Sending to a printer**: "Connect to printer" on the Printer card lists
  the printers of that model ("Devices": "Add", "Edit", "Remove", "Test")
  and sets where each is ("Host Type", "Hostname, IP or URL", "Device UI",
  "API Key / Password", "HTTPS CA File"), kept for the model in the
  app's data folder, the key in the store the Bambu codes are in (below).
  "Printer:" on Device and in the send dialog picks among them. Built:
  OctoPrint's API ("Octo/Klipper"), a Snapmaker U1 over its Moonraker,
  and the Elegoo Centauri Carbon ("Elegoo Link"); `crates/edge-devices/src/hosts/`, with a
  mock of each printer in the tests. Nothing is asked of a printer
  unless the person asks. "Upload and Print" to a U1 reads what its four
  toolheads hold, offers each filament the slice prints in (a support's,
  raft's or brim's too) the toolhead nearest its colour (to be changed by
  hand), refuses an empty toolhead unless told to go
  on, and sends the U1's own "Print Preferences" (Auto Leveling,
  Extrusion Flow Calibration, Time-lapse Camera). With multiACE on the
  U1, "Read from multiACE" fills the project's filaments from its loaded
  spools by tool number, and Device shows its units, slots and heads and the
  file waiting for its preflight; "Check and print" has multiACE say which
  spool each filament gets, and starts the print once that is confirmed. A
  Bambu Lab printer's
  plate goes to the person's own Bambu Connect ("Send to Bambu
  Connect") or to Bambu Studio ("Export Bambu 3MF", "Export && Open in
  Bambu Studio"); the app itself talks to no Bambu printer but
  through the UltraNet bridge (`apps/desktop/ULTRANET_BRIDGE.md`), whose
  access codes the app keeps in the system's store (macOS Keychain,
  Windows Credential Manager, the Secret Service: one item for every
  printer, read at the first Connect or send of a run and not before),
  else, saying so in Device, in a file readable by the user alone.
- **Device**: one native page for every printer family, on the Bambu
  monitor's layout ("Status": progress with Pause / Resume / Stop, the
  camera (a Snapmaker U1's and a Centauri Carbon's own too),
  temperatures, fans, speed, lamp, axes and extruder, the AMS, the
  toolheads or a Centauri Carbon's CANVAS (the first Carbon's looked at only); Bambu's
  "HMS" and "Update"), drawn from what each family's API has: Bambu
  through UltraNet, a Snapmaker U1 and any Klipper printer (Moonraker),
  OctoPrint, the Elegoo Centauri Carbon (SDCP), the Centauri Carbon 2
  (its own MQTT: readings, its camera, the CANVAS and what its slots hold, nozzle and bed heat,
  the axes, the lamp, pause, stop and resume; not tried on a real one; no print is
  sent to it yet), PrusaLink (readings only). The Elegoo printers of a model stand in a list at the left, as
  Bambu's do. A Bambu printer with two extruders or a nozzle rack, or
  both (H2C), shows each nozzle, unit and spool holder. What a Bambu
  printer last reported can be taken for the project: its AMS slots as
  the filaments, its nozzles and rack as the project's (the sync buttons
  of "Filament Management" and "Printer"). Every command but the lamp's is
  asked first.
  The printer's own page stays as
  "Printer page" in an isolated frame, without the key, and its files
  as "Storage" (sort, print time, filament, "Print", "Delete"); without
  a connection, the printer of the project shown as its preset
  describes it.
- **Printers**: every printer added, of whichever model, at a glance: a
  card each with its state, file, progress, time left, temperatures and
  what it holds, and Pause / Resume / Stop, asked first. Each is asked by
  itself, while the page is looked at, so one that is off holds up none
  of the others.

- **Printer Selection** ("Select/Remove printers (system presets)" in
  the printer list, or the gear beside "Printer"): every printer model
  of every vendor in one table, with its picture, bed and toolheads, to
  search, filter, sort and tick. It opens by itself while no printer is
  added. Removing a printer moves the open projects that were on it to
  one that is still added, and says so.

The two views share a camera, the C++ application's: the left button
turns the view, the right or the middle one moves it, the wheel zooms at
the pointer; Ctrl+0 to Ctrl+6 and the cube at the bottom left are its
views, Z fits, and the "View" menu has perspective and orthographic.
They are drawn on WebGL2 by the page's own code (`ui/gl`, no library);
a browser without WebGL2 gets the plate and one layer at a time from
above instead. Meshes and moves come from the session as bytes, each
object once and a print a stretch at a time (`src/api/scene.rs` has the
layouts).

It has no editing or saving of presets (a setting changed is the open
project's) and no installer. The
vendor profiles are those packed with the app, else found in
`reference/EdgeSlicer` beside the source, or wherever `EDGE_PROFILES` points; the folder can be changed in the window,
and is then kept.

What the app keeps between runs is in a file of its own, `settings.json`:
the profiles folder, the printers added, the printer last selected, and
the process, filaments and bed type last used with each printer. It is
in `~/Library/Application Support/EdgeSlicerRS` on macOS,
`%APPDATA%\EdgeSlicerRS` on Windows and `$XDG_CONFIG_HOME/EdgeSlicerRS`
(or `~/.config/EdgeSlicerRS`) elsewhere; `EDGE_DESKTOP_DATA` names another
folder for it. The C++ application's own settings are never read or
written.

`apps/desktop` is a Cargo workspace of its own, so `cargo test --workspace`
at the top builds no web view. The page (`ui/`) is plain HTML, CSS and
JavaScript with no build step, and asks the engine for everything through
one function (`src/api.rs`; its twin there answers the 3D views' meshes
and moves in bytes), which does not know about Tauri and holds
every open project. `--serve`
puts the same page and the same function behind a local web server, for
working on the page in a browser and for checking it where a window
cannot be seen; it listens on the loopback address only and takes calls
only from the page it served. `EDGE_DESKTOP_TRACE=1` notes each call the
page makes on standard error.

Checked so far, on the Mac mini: in a browser through `--serve`, in light
and dark, three projects were open at once (a three-plate project of
seven filaments, a bare STL with presets, a small project): opened,
switched, reordered, closed and refused past the eighth; plates sliced
one at a time and all at once, cancelled, looked through in each view
and exported. With an empty settings folder (`EDGE_DESKTOP_DATA`), again
in a browser, light and dark: Printer Selection opening by itself,
searched, filtered and sorted; printers of three vendors added and one
removed while a project was on it; a three-plate project and a bare STL
moved between printers and nozzles, and sliced on one; the bed type and
the last printer found again after the page was loaded anew and after
the server was started again. The 3D views, in the app's own browser
pane (WebGL2 on the Mac's graphics card), light and dark, wide and
narrow: the three-plate project, a Benchy and a 20 mm cube turned, moved
and zoomed, the views and their keys, objects and plates selected by a
click, each plate sliced and looked through in every view type with the
two-thumbed slider, the moves slider and the legend's switches; the
inventory has the sizes and times measured. The tabbed window itself (Tauri, WebKit on a Mac) was
opened again with the restyle, with the three-plate project, at its first
size (1280 × 820) and its least (900 × 560), dark and light, and looked at
(not driven: nothing was clicked in it); before that the owner ran it by
hand, and its file dialogs, slicing and layer view worked, with G-code
byte for byte the command line's but for the time in its first line. Not built on
Windows or Linux.

The Calibration menu (`edge_engine::calib`, `edge_gcode::calib`,
`apps/desktop/src/api/calib.rs`, `ui/calib.js`; UI_PARITY.md section 12,
"Calibration prints") makes the reference's test prints as projects of
their own: Temperature, Pressure advance (PA Tower, PA Line, PA Pattern),
Flow rate (Pass 1, Pass 2 and the two YOLO tests, each tile an object with
its own flow ratio), the Retraction test, and the vase-mode tests Max
flowrate (the outer wall's speed rising with the height, at any layer
height the nozzle prints, up to what the printer reaches; the height the
wall fails at is saved as the filament's flow for that layer height,
`filament_adaptive_flow_table`), VFA (its speed
stepped block by block), Input Shaping (frequency and damping: Klipper
`SET_INPUT_SHAPER`, RepRapFirmware and Marlin 2 `M593`) and Cornering
(`M205 J`, or the jerk: `SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY`,
`M205 X Y`), and EdgeSlicer's own Stringing (temp × retraction): a row
of two-pillar columns, each retracting its own length, printed in bands
of falling temperature (`M109` at each band, the column's length set as
its copy starts, printed copy by copy), and Ironing flow (its ironing's
flow ramped along two bands). Every item of the menu is built. The reference's command line cannot make them, so each is
checked by reading its G-code back against the reference's formulas,
layer by layer, on a Klipper and a Marlin printer (and a Bambu Lab one
where its form differs); the flow rate tiles and the vase-mode projects,
saved here, were also sliced by the reference as plain prints, with the
same layers and extruded lengths. Max flowrate's model is the
reference's STEP file as the pin's own reader tessellates it, kept in `crates/edge-engine/calib`. The stringing grid is
made of boxes as the reference makes it. Ironing flow (`calib/ironing_flow.rs`)
is a plate with two raised bands, a ruler marked with the flows and the
filament's name, the text cut from the reference's own font
(`resources/fonts/HarmonyOS_Sans_SC_Bold.ttf`, found beside the profiles as
the calibration models are) by `edge-text`; its ironing ramps the flow
along each band (`edge_infill::iron_ramped`, Fill.cpp
`extrusion_entities_append_calib_ironing_paths`), the band behind the
other way. Its project, sliced by the reference as a plain print, has the
same layers and every ironing line where the reference lays it.

## The Mobile Hub

The EdgeSlicer phone apps connect to a *hub*: a small web server on your network that shows them the printers, plays their cameras, keeps what happened and passes on pause, resume and stop. There are two ways to have one, and both are the same code (`crates/edge-hub`):

- **In the desktop app**: *View > Mobile Hub...*, "Let phones connect". It runs while the app does.
- **On its own**: `edge-hub` (`apps/hub`), a program without a window or the slicing engine, for a computer that is always on.

It is off until you turn it on, and nothing listens before. Then every device on your network can reach its port (13640, or the next free one up to 13659), but only a phone with the link gets an answer. The link opens everything: treat it as a key. All phones have the same link, so forgetting a phone does not shut it out. For a phone that was lost or given away, make a new link and forget the paired phones with it (`edge-hub new-link --forget`); without that, a paired phone may fetch the new link by itself.

```sh
cargo build --profile hub -p edge-hub-program     # target/hub/edge-hub
edge-hub add --name Shed --address 192.0.2.7 --key
edge-hub run
edge-hub link                                     # in another terminal: the code to scan
```

`edge-hub help` lists the other commands. Its files are in `~/.local/share/edge-hub` (macOS: `~/Library/Application Support/edge-hub`), readable by you alone; the printers' keys are in one of them, as such a computer has no keychain. Service files for systemd and launchd are in `apps/hub/service`.

The H.264 of a camera (Bambu Lab X1, H2, P2, X2D) goes to the phones as the printer coded it, only packed anew, so it needs no `ffmpeg` and little of the computer. The bridge plays one Bambu Lab camera at a time: a second one is refused, in plain words, until the first is left.

The link opened in a browser, and the Stream tab of the phone apps, show all cameras on one page.

The phones are notified when a print starts, pauses, runs out of filament, fails or ends, also when they are away from home. A phone registers for it by itself once its app may show notifications. Each notification is encrypted on this computer for the one phone it is for (RFC 8291), signed with the hub's own key and handed to EdgeSlicer's push service, which passes it on to Apple or Google; none of them can read it. They see the phone's push token, the size, when it was sent, how urgent it is and an id that does not tell the printer. Nothing is sent before a phone has registered; "Notify the phones of what happens on the printers" in the dialog, or `edge-hub notify off`, turns it off. A new link ends the notifications of every phone until it is paired again. If two hubs on one computer watch the same printer, the first that has something to tell does so. With the C++ application that holds for Bambu Lab printers alone: it knows a Snapmaker by its serial number, which this hub does not, so both would tell of the same U1. While the push service does not answer, up to 32 notifications wait in memory, each for half an hour at most.

Who turns it on in the app also has the progress of a print kept up to date while the app is closed: the Live Activity on an iPhone's lock screen, or the ongoing notification on Android. An iPhone's Live Activity cannot be encrypted, because the system reads it itself. So Apple and the push service see a state, how far the print is, the layer and when it will be done, with an id for the printer that tells nothing. They do not see the names of the printer and the file. Android's is encrypted like a notification. Progress goes out about once for each percent, and at least every three minutes.

*Skip objects* on the phone leaves out objects of the print that runs, on a Snapmaker U1 and any other Klipper printer with `[exclude_object]`, when the file was sliced with object labels. It cannot be undone, so the hub reads the printer again before each one and refuses an object that is not in this print, the last one left, and a choice made while another print was running; afterwards it asks the printer whether it did it. What a printer was told and does not show yet counts as gone from then on. On a Bambu Lab printer it works for plates this app sent there in the last week: such a printer knows its objects by numbers alone, so the app keeps their names and outlines from the file it sent. It takes a print for the file it sent only while it is the first one of that name since, with as many layers as the file has; for any other, and after the app was closed or away from the printer where the printer gives its prints no number, it says why nothing can be skipped.

*Remote access* lets your phone reach the hub from anywhere, through your own [Tailscale](https://tailscale.com) on this computer and on the phone, signed in to the same account. It is off until you turn it on, in the Mobile Hub window or with `edge-hub remote on`, and until then Tailscale is not even asked. The hub is published with `tailscale serve`, which only the devices in your own network there can reach; Tailscale Funnel, which opens an address to the internet, is never used, and where it is on for this computer the hub is not published. Such a phone needs the link like any other, and only devices of the account this computer is signed in with are let in. If you turn Funnel on for this computer's address later, what comes from the internet is still turned away, and the hub takes its address away the next time it looks: when it is opened, or when you open the Mobile Hub window or turn remote access on again. Remote access ends when the hub closes, with the app or with `edge-hub run`, and comes back when it is opened again; if Tailscale did not take the address away then, the window and `edge-hub status` say so, and the hub tries again. On Linux your user needs to be allowed to do this once: `sudo tailscale set --operator=$USER` (for the service, `--operator=edge-hub`).

Not there yet: slicing and reprinting from the phone. Bambu Lab printers need the separate UltraNet bridge and are shown by the desktop app's hub alone.

## Status

Working:

- Spiral vase mode (`spiral_mode`): the settings it forces (one wall, no
  top layers, no sparse fill, no retraction at a layer change), what it
  refuses in the reference's words, each part sliced above its bottom to
  its largest outline, solid only in the bottom layers (its object's own
  `bottom_shell_layers`, and more up to `bottom_shell_thickness`), and every layer
  of one loop and nothing else laid as a ramp by a port of the
  reference's post-processor (SpiralVase.cpp, `edge-gcode`'s
  `spiral_vase.rs`), read with its G-code reader in single precision:
  the bottom transition's flow ramp (`spiral_starting_flow_ratio`), the
  last layer laid again flat (`spiral_finishing_flow_ratio`) and
  `spiral_mode_smooth`. Relative moves (`G91`) in a person's own G-code
  are left as they are. Given the reference's own files (a cylinder, a
  cone, a twisted star and a holed cube on a U1 and an Ender-3 V3 SE),
  it writes every ramp again to within one in the last digit, the holed
  cube's 576 moves exactly; sliced here and there, layer counts, wall
  lengths and filament agree within 0.03 %. Several objects are each a
  vase, printed one after another (below).
- STL and 3MF in, per-layer regions out: outer boundaries counter-clockwise
  with their holes clockwise, overlapping parts united, negative parts
  subtracted from their own object, and cracks between flush parts closed by
  `slice_closing_radius` as the reference does. Objects that touch or overlap
  a little, as modelled or made larger by `xy_contour_compensation`, keep an
  outline and walls each, as there: modifiers, paint, printable overhangs,
  the size compensation and the elephant foot are done to each one's own
  (`crate::owners`). An object has the layers it has alone beside a taller one too: one
  whose top is the middle of a layer has none there. `slicing_mode` says what of
  a part's shells is material: by the way they run, "Even-odd" (models made
  of shells through one another) or "Close holes"; for a plate or one
  object, its modifiers and negative parts too, and not above a vase's
  bottom. Deterministic across thread
  counts. Every 3MF in the reference repository slices with no open contours.
  Where a mesh is not closed (a missing triangle, a seam that is off,
  corners that are not shared), the pieces of its outlines are joined as
  the reference joins them: on the mesh's own edges and corners first, then
  over gaps under 2 mm, first the way they run and then turned round
  (TriangleMeshSlicer.cpp `make_loops`). Pieces that end on one spot are
  joined before any gap is closed, and a short piece is not closed on
  itself while another fits it, so a 3MF whose triangles share no corners
  is printed (the reference's print of it is empty). Triangles that face
  the wrong way are turned first, the fewer of each shell, or a hole with
  some of its walls turned would be filled; the reference does that to an
  STL as it reads it, and so does this, and slicing does it for any other
  file. Of 104 small files (52 meshes, most of them bad in one way, each as
  STL and 3MF) filament is within 0.1 % of the reference on 81; on the
  others the reference loses the part, fills it or moves its corners, but
  for two shells overlapping with one inside out (+0.5 %, sparse infill)
  and a triangle standing by itself, which it takes out of an STL (-1.0 %,
  the part stands elsewhere). What a hole 2 mm wide or wider leaves open is
  not printed there either; here the object and the heights are named. An
  STL's corners that lie a hair apart (a 2000th of the part's size, at most
  0.05 mm) along edges that meet nothing else are made one as it is read, a
  triangle written twice is kept once and one that touches nothing is left
  out (`seams`), so such a part splits, cuts and is measured as one; the
  reference takes the mesh's shortest edge for a hair. Of 42 broken files
  (three solids with corners up to 0.005 mm off, a crack of 0.01 mm,
  triangles missing, doubled or turned, binary and ASCII) 40 print the same
  as the sound part in both, or are refused by both; on a ring of 15,120
  triangles with every corner off by up to 0.005 mm the reference lays 23 %
  too much, solid layers inside the part, and this what the sound part
  takes; and a cube of 14 triangles with some missing, turned and doubled
  prints up to its hole here (it says so) and not at all there.
  A binary STL whose count of triangles is 0, -1 or wrong is read by its
  size, as there; a few bytes after its last triangle are passed over
  (there the file is refused), a triangle with a corner that is no number
  is left out, and STL and OBJ lines may end with a carriage return alone.
  Vertices no triangle uses do not count in a part's size, which there has
  such a part off the bed or in the air. What a 3MF holds and is not
  printed is named on opening it: the beams of a lattice, an extension the
  file says a reader has to know, objects without triangles or flat.
- Copies of an object are sliced once (2026-12-25; `crates/edge-engine/src/copies.rs`),
  as in the reference (Print.cpp `process`, `is_print_object_the_same`):
  one goes through the stages, and its walls, fill, supports and ground
  are laid down for the others where they stand, moved by a whole number
  of nanometres; what the plate decides (seams, order, brims, tower) is
  still worked out for each. So are two objects of the same parts, sizes,
  turn, settings, filaments and paint. The reference does not look at
  their variable layer heights and gives both the first's; here they are
  sliced apart. Copies touching one another are sliced once too. Each is
  still sliced for itself on plates with a colour gradient or a mix in
  thinner layers, with nozzles of two sizes that merge layers or have
  supports, with objects of layer heights of their own, and with
  `make_overhang_printable` or `support_filament_matching` anywhere.
- Elephant foot compensation (`elefant_foot_compensation`, over
  `elefant_foot_compensation_layers`, the amount falling off evenly
  layer by layer): the first layers are printed smaller than modelled
  by an amount that follows how wide the part is at each point of its
  outline. Where the part is wider than an external wall and its
  spacing plus twice the compensation, the outline comes in by the
  whole of it; where it is no wider than the wall and its spacing, not
  at all; between the two by half of what the part has to spare, so a
  thin stroke is left exactly a wall wide, and the amount is evened out
  along the outline so there is no step where one case meets the next.
  A region too small to spare anything is left alone, and so is one
  the shrinking would part in two. The wall is the outer wall of the
  object's own first filament and nozzle, so a narrow part from a 0.8 mm
  nozzle keeps what that needs beside one from a 0.4 mm. A port of the
  reference's
  `elephant_foot_compensation` (ElephantFootCompensation.cpp: the
  outline resampled every 0.5 mm, the width measured across the part at
  each point, the smoothing, and an offset with a distance for every
  vertex), called as the reference calls it (PrintObjectSlice.cpp): a
  layer in one material is shrunk as it is; a layer in several is first
  closed by one and a half closing radii, so the seams between
  materials are not taken for outline, and each material keeps what it
  has inside the result. What a layer was before shrinking is kept as
  its modelled outline, which supports, brim, skirt and the layers
  above go by. Not as the reference, each marked in the code: a layer
  counts as being in several materials when more than one filament has
  a share of it, where the reference counts each object's regions; the
  two lengths arrive in whole nanometres, where the reference carries
  fractions of one. An outline edge of no length does not spoil the
  lengths measured along a ring, and a region that simplifying parts in
  two is shrunk piece by piece, as the reference does both since
  aceRage/EdgeSlicer#947. On a comb
  with teeth 0.5 to 2 mm wide (`tools/make_fixture.py`, `comb`) the
  first layer's outer wall lies within 0.011 mm of the C++ slicer's
  everywhere; it was up to 0.17 mm off while wide parts were shrunk by
  the whole amount and narrow ones not at all.
  The solid shell above goes by the layers as modelled where an object
  has more than one filament or kind of settings, fuzzy skin painted on
  among them, and by the walls as they are where it has one, as in the
  reference.
- Thinner solid fill over the first layer (`elefant_foot_layers_density`,
  from 50% to 100%; 100% is the default and leaves everything as it
  was): what the first layer is squeezed out by has somewhere to go when
  the layers resting on it hold less plastic. The second layer's solid
  fill inside the part is laid at the density set, and each layer after
  it nearer to full by an even step, over as many layers as
  `elefant_foot_compensation_layers` says (one, where it says less): at
  70% over three layers, 70%, 80% and 90%, and full from the fifth
  layer. The lines keep their width and lie that much further apart, on
  the grid through the middle of the object that sparse lines are laid
  on, not spread from the area's own edge; they are joined and ordered
  as solid lines are, and get none of the fill's own gap fill. Top and
  bottom surfaces, bridges and bridges over infill are left alone. A
  port of the reference's few lines in `Layer::make_fills` (Fill.cpp)
  and of what its line fill does with a density under one
  (FillRectilinear.cpp `fill_surface_by_lines`). A value outside 50% to
  100% is an error, as the reference refuses to slice with one. On a
  20 mm cube on the U1 and on the Centauri Carbon the lines are the
  reference's distance apart on every layer at 70% and at 50%, over one
  layer and over three (at 70% over three: 0.539, 0.471 and 0.419 mm
  where full fill is 0.377 mm), and on the U1 in the same places to
  the micron; the length laid is the reference's to 0.1 mm on every
  thinned layer (at 70% over three layers 632.7, 723.5 and 818.5 mm
  against 632.6, 723.5 and 818.5, and 907.1 against 907.0 at full; at
  50% over one layer 472.5 against 472.5), and on the three plates of
  `mcbrim_test.3mf` at 70% the solid fill is 2.92 m, 1.45 m and 1.45 m
  shorter than at 100% in the reference's files and 2.90 m, 1.46 m and
  1.45 m here. A part on a raft has none of this.
- A precise height (`precise_z_height`): layers are laid from the bed
  up for as long as the middle of one is still inside the part, so the
  last ends up to half a layer above or below the part's top; with this
  on, the last five layers share that difference out between them, each
  made a little thinner or thicker within what the nozzles in use allow
  (`min_layer_height`, `max_layer_height`), and are cut through their
  middles as they then lie. A port of the reference's
  `adjust_layer_series_to_align_object_height` (Slicing.cpp). Walls,
  fill, skirt, prime tower and supports on those layers are laid at the
  layer's own height. A layer that has reached the least or greatest
  height takes no further share, as in the reference since
  aceRage/EdgeSlicer#955 (before it, the reference gave it one, and
  overshot). On a 20 mm
  cube at 0.2 mm on a 0.25 mm first layer both slicers end at 20.05 mm
  without it and with it lay the last five layers at 0.19 mm, to
  19.24, 19.43, 19.62, 19.81 and 20.00 mm; on one 20.14 mm tall, at
  0.218 mm, to 20.14 mm. All 100 layers are at the C++ slicer's heights
  in both, walls and layer extents the same to 0.000 mm and plastic per
  millimetre the same on the changed layers, supports included. A shell
  is measured in the layers as tuned: five of 0.19 mm come to 0.95 mm,
  under the 1 mm of the U1's `top_shell_thickness`, so a sixth layer is
  made solid under the cube's top, as in the reference (5.56 m of
  internal solid fill there and 5.57 m here). Noted
  and not done, as in the reference: a part of fewer than six layers, or
  a difference the five cannot take up, is left as it was. Each object is
  tuned to its own height (since 2026-12-25; before, only the tallest),
  so objects of different heights are sliced apart from one another and
  a prime tower they share has the layers of them all. On 27 projects for
  the U1, Centauri Carbon, X1 Carbon, P2S and H2D with two to four objects
  of 0.93 to 7.9 mm (in one filament and in two over a tower, one by one,
  on a raft, with layer heights of their own) all have the reference's
  layers, where 23 had up to ten too few, and on each layer as much of
  every kind of line within 2%, but for the supports of one, which are as
  far from the reference's without a precise height.
- Overhangs made printable (`make_overhang_printable`, with
  `make_overhang_printable_angle` and
  `make_overhang_printable_hole_size`): from the top layer down, each
  layer is made to hold the layer above less what a layer may reach out
  past the one beneath at the angle set (measured from upright: 90
  changes nothing, 0 lets nothing overhang), so a slope grows under
  every overhang down to where it meets the part or the bed. The roof
  of a hole in the underside is not sloped but filled, hole and all,
  unless the hole is smaller than the size set. A port of the
  reference's `apply_conical_overhang` (PrintObjectSlice.cpp), done
  where the reference does it: on the layers as cut, before paint, size
  compensation and the elephant's foot; a brim goes round what the
  slope puts on the bed. On a layer in several filaments what is added
  goes to the filament above it. The reach is `tan(angle)` times the
  height of the layer that overhangs, as in the reference since
  aceRage/EdgeSlicer#955 (before it, the `layer_height` setting for
  every layer: with a precise height on as well, a slope under the
  changed layers lay up to 0.043 mm from the C++ slicer's). Not as the
  reference, marked in the code: everything on the plate is grown as
  one stack, which differs only where a part floats over nothing. Against the C++ slicer, same layers
  throughout: on the mushroom at the default 55° the wall length of a
  layer differs by 0.01% on average and 0.1% at most, layer extents by
  0.001 mm and 0.004 mm; at 30° by 0.02% and 0.005 mm at most; on the
  shelf by 0.00% and 0.002 mm; on the 3DBenchy, with a precise height
  as well, by 0.07% on average (as without either) and 0.013 mm at
  most. On a slab with two pockets underneath (`tools/make_fixture.py`,
  `pocket`) both are filled by default and the bridge over them
  (0.43 m in the C++ slicer's file, 0.46 m here) goes in both; with a
  hole size of 50 mm² the 16 mm² pocket is kept and the 100 mm² one
  filled, walls and extents the same to 0.000 mm. A part whose slope reaches the bed gets the same
  1.12 m of brim in both. Growing the layers is done one after another
  and takes about 0.2 s on the 3DBenchy's 240 layers. Noted and not
  done: on a part with colour painted on it, what is added is printed
  in the filament the part is made of. Not read: the option set for one
  part or modifier, as with every setting.
- Hollow parts (`hollow_interior`, `hollow_shell_thickness`): a part is
  printed as a shell of even thickness round a cavity that is filled as
  any inside is (`crates/edge-mesh/src/hollow.rs`,
  `crates/edge-engine/src/hollow.rs`; in the reference FDMHollowing.cpp
  and SLA/Hollowing.cpp). The cavity is every point within 2 mm of a
  point that lies the thickness and 2 mm deep, so its corners are round
  and what is less deep stays solid. A part that has no such point, or a
  body of one, is said in the reference's words, with the thickness that
  would do. The cavity comes out of the part's own outlines before these
  are shared out among the regions, so its walls, top and bottom layers
  and supports are made as for any other hole. Whether a part is hollow
  goes by its own settings, its object's, its lowest height range's or
  its nozzle's; a modifier's say nothing, as in the reference. The
  reference finds the cavity with OpenVDB; here it is the exact distance
  to the triangles, on the same grid of 5.75 points a millimetre (the
  whole slice of the bunny takes 49 s of processor time with a dev build,
  155 s in the reference). Against the C++ slicer on the U1, X1 Carbon and
  Centauri Carbon, plastic C++ / ours in mm³: a 30 mm block with 2 mm
  3078.7 / 3078.7, a ball with 1.5 mm 933.5 / 933.5, bunny with 2 mm
  within 0.17%, Voron cube with 2 mm within 0.12%, 3DBenchy with 1.2 mm
  1.05 to 1.41% more here: its hull is hardly deeper than the 3.2 mm a
  cavity needs, so a few hundredths in depth move the cavity's edge by
  tenths, and the cause of those hundredths (3.17 mm there, 3.23 mm
  here, 3.20 by the rule) is not traced. In 72 random settings with shells of 0.5 to
  4 mm the mean is 0.27% more here, 61 are within 1% and the farthest is
  3.8%. Not as the reference, whose shell is thinner than asked in two
  places: up to 0.3 mm where a leaning wall meets the floor (measured on
  the printed walls of the Voron cube with 2 mm asked: 1.81 mm at least,
  1.99 mm here), and 0.01 to 0.03 mm in shells under about 1 mm, which
  is enough to turn one wall into two. That is all that differs: the Voron
  cube with 1.3, 1.4 and 1.5 mm takes 2.3, 2.9 and 1.8% more here, and
  given to both already hollow the same to 0.02%. A layer cut at just the
  height of the cavity's floor may have it in one and not in the other.
- Every preset the reference ships resolves. `slice` takes layer heights and
  the closing radius from the command line, a process preset, or where none
  is named the 3MF's own settings. A preset named over a project takes the
  place of everything of its kind the project says: what its file leaves
  out is the reference's default, not the project's value, as a preset is
  complete in the reference's application (`edge_config::preset_options`,
  the lists of Preset.cpp by `tools/make_preset_options.py`, to be run
  again when the pin moves). The project keeps what is its own whatever
  the presets: the filaments' colours, the flushing volumes, the tower's
  place, the nozzles' sizes and flows. The reference's command line does
  otherwise (`update_full_config`): there a setting the preset's file
  leaves out keeps the project's value.
- Walls: the classic constant-width generator ported from the reference,
  with widths and counts from the same settings (`wall_loops`,
  `outer_wall_line_width`, `inner_wall_line_width`, `line_width`,
  `initial_layer_line_width`, `initial_layer_infill_line_width` for the
  first layer's fill, `infill_wall_overlap`, `resolution`), and the
  infill area left inside them. `slice --svg` draws each wall at its real width.
- Walls of changing width (`wall_generator` at `arachne`, the reference's
  default; the U1 and Elegoo presets set `classic`): as many lines as fit
  across a part wherever it is measured, each as wide as its share, so a
  thin part is one line and nothing is left to gap fill. A port of the
  reference's Arachne, tuned by the same settings (`min_bead_width`,
  `initial_layer_min_bead_width`, `min_feature_size`,
  `wall_transition_length`, `wall_transition_angle`,
  `wall_transition_filter_deviation`, `wall_distribution_count`,
  `min_length_factor`, `wall_maximum_resolution`, `wall_maximum_deviation`,
  and `min_odd_wall_line_width` and `min_even_wall_line_width` for where one
  line is made two and one is added between two).
- Fine detail (`fine_detail`: `balanced`, `fine_text`, or `custom` with
  `thin_feature_line_width` and `thin_feature_min_size`): a part thinner than
  a wall gets a line of its own width, down to a share of the nozzle (the
  printer's smallest, whichever lays it, as for `min_bead_width`) and never
  narrower than the layer is tall, where it is otherwise widened to
  `min_bead_width`; thicker walls stay as they are, and so does the first
  layer. With classic walls it brings `detect_thin_wall`. Such lines go no
  faster than `fine_detail_speed`.
- Warnings that stop nothing (`edge_engine`'s `Warning`), in the app
  among a print's problems and on the command line: how many thin features of
  an object got no line, or one wider than the model, and what would print
  them thinner (`edge-perimeter`'s `thin`; from 5 mm in all, as
  ThinFeatures.cpp); and on how many layers support is laid inside the object
  it holds up (`warnings.rs`; SupportOverlapCheck.cpp). Of an object printed
  without supports it is said when something of it starts in mid-air or
  reaches more than 6 mm out over nothing (`edge-support`'s `need`;
  PrintObject.cpp `is_support_necessary`). A modifier that lies beside its
  object, sets nothing new, or names a filament that paint goes over is named
  with the reason, and so is an object that floats, with its gap
  (`idle_modifiers.rs`; PrintObjectSlice.cpp `PrintObject::slice`). As there,
  nothing is said of an enforcer or a negative part that touches nothing. By
  the settings alone, as Print.cpp `validate` (`plate_warnings.rs`): support enforcers
  with supports off; acceleration, jerk or junction deviation above the
  printer's own limits, and a jerk of 1; filaments of different diameters on
  a prime tower; two walls on organic trees with a filled pattern; crossing
  infill of more than three lines; "Precise wall" with an order of walls it
  does not work with; a filament harder than the nozzle; a filament that
  holds badly, or too well, on the smooth or the graphic effect plate
  (FilamentHotBedNozzleRules.cpp); a Type 1 tower on a printer whose G-code
  never asks for the flush (GCode/RequiredPlaceholders.cpp); by object, on a
  printer with its gantry across the bed, a tall object close to one printed
  after it; a support interface temperature outside the range of its filament; and lines of
  custom G-code that read as the slicer's own tags (`reserved.rs`). Once the
  file is written, filaments that soften at the hottest the bed is told to
  be (`Gcode::warnings`); the app has this among its notes, since it is so
  of most PLA on a warm bed and the reference's window keeps it to itself.
  So is honeycomb, 3D honeycomb or gyroid infill laid at 10000 mm/s² or
  more, which can make a printer vibrate (InfillVibration.cpp), by the
  acceleration in force as it is printed; the app warns of it unless
  "Warn when infill can make the printer vibrate" is off.
- Refused as there: a prime tower with `use_relative_e_distances` off, and
  the layers' own G-code without, or with a wrong, `G92 E0`
  (`refusal.rs`, `check_extrusion_reset`).
- Post-processing scripts (`post_process`) are not run, G-code lines are not
  numbered (`gcode_add_line_number`: nothing that reads the file back would
  find its layers, settings or pictures) and no second time is given for
  silent mode (`silent_mode`, which the reference drops from every preset
  and project it opens); a note says so of a project that asks for it.
  `machine_prepare_time` counts in the time the
  print is said to take, not in the file's own figure, as there.
- Resin wells (`resin_well_mode`, `resin_rim_layers`,
  `resin_rim_wall_loops`; `edge_engine`'s `resin_wells`): flat tops are cut
  down by a number of layers, all but a wall round each, for resin to be
  poured in. The highest tops, those of the backdrop or all of them are
  lowered, a recess the model has is sealed as it is, or a border is put up
  round what stands on a backdrop; on the plate, an object, a part, a
  modifier or a height range. The walls along a well are as many as asked
  for and closed without a seam gap, the floor under it is solid and full
  whatever the shells are, and is ironed as a topmost layer is. A top that
  is too narrow, slopes, is too thin for a floor or drains through a hole is
  left out, and a warning counts them; a plate that asks for wells and gets
  none is refused with the reference's words. An object with wells is not
  contoured (`zaa_enabled`) nor laid in offset layers, and says so; a vase
  has none. On nozzles of two sizes the larger one's walls go by its own
  process, where the wells are off unless an object or part sets them, as
  there.
- An object's own values in place of its filament's (the "Filament" page's
  `obj_*`, GCode/ObjectFilamentOverrides.cpp), for one of its filaments or
  all: retraction, lift, wipe, the volumetric speed limit, pressure advance,
  the fans and how it is slowed down for the layer's time. They hold for the
  object's parts, its supports, its brim and its own skirt, and for the way
  to them; the prime tower, changes of filament and a skirt round everything
  keep the filament's. On a Bambu Lab printer a copy that is skipped takes
  nothing with it that the next one needs. The change of nozzle temperature
  (`obj_nozzle_temperature_delta`) is the filament's for the plate where all
  it prints asks for the same, a copy's own printing object by object, where
  the printer waits for it, and otherwise only made inside the layers where
  `obj_temperature_change_in_layers` asks for that, without waiting; a note
  says where it is not used, and another that visits to such objects are too
  short for the auxiliary fan to follow. The object's volumetric limit holds
  in the smoothing of layer times too.
- A precise outer wall (`precise_outer_wall`, with inner walls laid
  first, as the reference has it): the outer wall keeps clear of the
  wall behind it by their widths, not their spacings, so the wall behind
  does not push it outward. Both wall generators follow it.
- Walls over air (`extra_perimeters_on_overhangs`): where the fill of a
  layer hangs over nothing and cannot be bridged, it is covered with
  lines that start from what holds it up and work inward, each against
  the one before, laid as overhang walls ahead of the island's loops and
  slowed as such. A
  port of the reference's `generate_extra_perimeters_over_overhangs`.
- Bridges beside another region (`edge_engine`'s `neighbours`): a bridge
  that is a colour or a part of its own takes a strip of each region it
  hangs from, as wide as that one's outer wall, to hold on to, and is
  turned with those regions counted as holding it. It has no walls along
  them: its walls are laid round it and them together and then taken off
  them, and the same is done with the walls of a region that gave a
  strip. What is left of those walls follows the island's whole loops in
  the order of `wall_sequence`, begun at whichever end is nearer (the
  reference keeps each in its loop's place and direction). No strip is taken from a top surface, which would show it, nor
  on the last layer or on a plate that prints from nozzles of two sizes.
  A port of the reference's `anchor_bridges_in_neighbours` and
  `neighbours_along_overhangs`. Where bridges of two regions overlap the
  one over air has the ground; in the reference the one of the greater
  angle, which can take the strip away again (0.51 m of bridge there
  against 0.53 on `span` with the deck in the posts' filament and a
  sparse density of its own).
- Fuzzy skin (`fuzzy_skin` at `external`, `hole`, `all` or `allwalls`):
  a point every `fuzzy_skin_point_distance` or so along a wall, moved up
  to `fuzzy_skin_thickness` to one side (`displacement`), or the wall
  made wider and narrower there (`extrusion`, with walls of changing
  width), or both (`combined`). The noise is the reference's: `classic`
  (random), `perlin`, `billow`, `ridgedmulti`, `voronoi` and `ripple`,
  with `fuzzy_skin_scale`, `fuzzy_skin_octaves`,
  `fuzzy_skin_persistence` and the ripple settings; not on the first
  layer unless `fuzzy_skin_first_layer`; kept off walls with nothing
  near beneath them, and off every wall over air with
  `fuzzy_skin_skip_overhangs`. Fuzzy skin painted on
  (`paint_fuzzy_skin`) roughens the outer walls, and those of holes,
  where they lie in a band one outer wall wide along the painted sides,
  whatever `fuzzy_skin` says but `disabled_fuzzy`. Regions that differ in
  fuzzy skin alone, a modifier's or a painted one's, have one set of
  walls laid round them, and each piece is fuzzed by its own region's
  settings. An object with fuzzy skin painted on has no XY size
  compensation, as in the reference (a note says so).
- XY size compensation (`xy_contour_compensation`, `xy_hole_compensation`):
  outlines are moved out and holes made larger by what is set, or in
  and smaller, growing first and shrinking after, as the reference does
  it (`_shrink_contour_holes`). On a layer in several filaments the layer
  is resized as a whole and each filament keeps its share of it, the
  object's first part what two would both grow over. Holes made smaller
  are so in an object of several regions too (since 2026-12-26 on all its
  layers); the reference leaves those as they were. Not
  used on an object with colour painted on it, and a note says so, as in
  the reference; the others on its plate are resized. A brim lies against
  the outline so resized.
- What the plastic shrinks as it cools (`filament_shrink` across the bed,
  `filament_shrinkage_compensation_z` upwards): every copy is made larger
  by as much before anything is measured or cut, about its own middle and
  the bed, with what is painted on it, its cuts, its ranges of heights and
  its brim ears (`crate::shrinkage`; PrintApply.cpp
  `print_objects_from_model_object`). As in the reference it takes
  filaments that shrink alike: where those that print do not, nothing is
  made larger and a note says so. The reference grows a copy about its
  object's origin, so one whose origin is off its middle moves by as much
  of that offset, and leaves brim ears set by hand where they were
  (Brim.cpp), beside the corners they were set for.
  Whether copies printed object by object clear one another goes by them as
  they were placed, as there, so that a plate arranged with just that room
  is sliced.
- An object, or a copy of one, that stands wholly off the bed of the
  printer sliced for, or wholly under it, is left out and the rest of the
  plate is printed (`load.rs`; Model.cpp `calc_print_volume_state`, and
  `BuildVolume::object_state`). The reference does so without a word; here
  a note names each. One that is partly on the bed is refused, as there,
  and so is a plate with nothing on the bed. A round bed, or one with a
  corner cut off, ends at its own edge and not at the box round it
  (`bed_edge.rs`, since 2026-12-26: 14 printers, most of them deltas; the
  desktop app says so when the plate is sliced). Of a project whose object
  stands off the bed the filament comes to 148.30 mm on the U1, 239.48 on
  the X1 Carbon and 369.85 on the Centauri Carbon, on both sides; with
  more on the plate 714.92 against 714.95, 801.88 against 801.90 and
  914.09 on both.
- Polyholes (`hole_to_polyhole`): a round hole that runs up through
  the part is walled as a polygon of few sides with its flats on the
  circle, so the hole prints the size it is drawn (PrintObject.cpp
  `_transform_hole_to_polyholes` and `create_polyholes`). A hole is
  round when it has more than eight points, is convex, and its points
  and the middles of its sides keep within `hole_to_polyhole_threshold`
  (a length, or a share of the radius) of one distance from its middle;
  it is converted where it runs through two layers or more, or is on
  the first layer. The number of sides comes from the radius and the
  nozzle of the filament the hole is in (twice the diameter in mm for a
  0.4 mm nozzle, three at least, `hole_to_polyhole_max_edges` at most),
  and with `hole_to_polyhole_twisted` each layer's polygon is turned
  two fifths of a side from the one below. It is done last, as in the
  reference: round the hole as XY compensation, elephant foot
  compensation and the circle compensation left it, so the first
  layer's hole, which elephant foot compensation opens, gets a polygon
  of its own, and with that compensation spread over several layers
  the layers between the first and the last of them keep their round
  hole.
- Auto circle compensation (`enable_circle_compensation`): outlines and
  holes that are circles (eight points or more, all near one distance
  from the middle) are resized by `c1 * speed + c2 * diameter + c3`,
  held between two limits, with the filament's own
  `circle_compensation_speed`, `counter_coef_1` to `3`,
  `counter_limit_min` and `max` for outlines and `hole_coef_1` to `3`,
  `hole_limit_min` and `max` for holes (LayerRegion.cpp
  `auto_circle_compensation`, which the reference has from Bambu
  Studio); a filament that carries none has the reference's defaults.
  `circle_compensation_manual_offset` takes half of itself off either:
  positive makes holes larger and outlines smaller. It is done after
  XY compensation and elephant foot compensation, layer by layer. The
  walls round a circle under the filament's `diameter_limit` are told
  apart (every outline wall of a round island, and every wall round a
  round hole) and laid at the compensation speed in place of the
  walls' own, the first layer's speed, the hot end's flow and a small
  loop's lower speed still holding them, and they are not slowed to
  give a layer time to cool; a loop any of which is laid as an overhang
  wall is a wall like any other. They are joined with a scarf seam
  (`apply_scarf_seam_on_circles`, on unless turned off; scarf seams,
  below), whatever `seam_slope_type` says. Not written: the
  reference's "; Slow Down Start" and "; Slow Down End" comments round
  them, which only its own cooling stage reads.
- Every layer is cut without the points where the cutting plane
  crosses an edge inside a flat face, as the reference cuts them
  (TriangleMeshSlicer.cpp `coplanar_edges`): they are corners of the
  mesh's triangles, not of the model. Left in, such a point lies a unit
  or two off its flat, and closing the outline by `slice_closing_radius`
  leaves a kink there, up to some hundredths of a millimetre from where
  the corner beside it was; a round hole cut that way is not round
  enough to be told for one. (Until 2026-11-11 this was done only with
  one of the two hole options on.) Where the plane passes through a
  corner of the mesh the corner is kept, whichever triangle the contour
  starts on.
  Where blocks of one mesh touch along a face or an edge, one edge
  belongs to four triangles or more: they are taken two by two, as the
  reference numbers edges (TriangleMesh.cpp `its_face_edge_ids`), and each
  two are flat or not by themselves. (Until 2026-12-25 such an edge was
  taken for flat by its first and last triangle, and by their order in
  the file a block could lose a corner, and up to half of a part was
  missing.)
  Where such blocks meet at their corners round an empty place, closing
  gaps makes one outline of them and that place its hole; the clipping
  library may put the hole beside the outline, and by the way it runs it is
  still told for one (ClipperUtils.cpp `c2_attach_stray_holes`; until
  2026-12-25 the empty place was printed).
- Thin walls (`detect_thin_wall`, classic walls): a part too thin for a
  wall down each side gets one line down its middle, as wide as the
  part, laid as an outer wall; a fuzzy skin on the outer wall is on it
  too.
- Brick layers (`offset_layers`): the walls an odd number in from the
  outer one are laid half a layer above the layer they belong to and after
  the flat ones, by part, with either wall generator, so that no joint
  between layers goes through all the walls (`edge-engine/src/brick.rs`).
  An object of fewer than four layers has none. The second layer's raised
  walls are laid with half as much again, down to the flat first layer, and
  those of the last layer but one at the layer's height with half, up to the
  flat last one. That is what the reference has the two layers for, but it
  raises the walls of the first and last layer as well: there the first
  layer's hang half a layer above the bed and are filled under a second
  time, and the last layer's stand half a layer out of the top, over a gap.
  It counts a raft's layers in for the second layer and not for the last;
  here the object's own are counted. An outer wall between the inner ones
  is not had with it, as there. Walls that are not loops, down the middle
  of thin parts, stay flat, where the reference raises some of them.
  Contoured in height (`zaa_enabled`), a raised wall comes down to the same
  surface as a flat one, and those of the two layers laid with more or less
  are not contoured, as in the reference.
- Which way round and in what order walls go: every wall
  counter-clockwise, round a hole as round the part, or all clockwise
  with `wall_direction` at `cw`; inner wall first, outer wall first, or
  the outer wall between the inner ones (`wall_sequence` at
  `inner-outer-inner wall`, above the first layer), and on the bed the
  outer wall first, whatever that says, for an object with a brim outside
  alone (`brim_type` at `outer_only`), so that the nozzle goes on inward
  from it; one wall more on
  every other layer (`alternate_extra_wall`); and walls over a steep
  overhang turned about on every other layer (`overhang_reverse`, with
  its threshold and `overhang_reverse_internal_only`). A wall loop no
  longer than a circle of `small_perimeter_threshold` goes at
  `small_perimeter_speed`. With `unsupported_wall_last` a loop wholly
  over air goes after the island's other walls, innermost first, and
  one that comes within a wall spacing and a half of none of the
  anchored walls waits until the island's fill is down, as the
  reference has it (PerimeterGenerator.cpp `defer_unsupported_loops`);
  here the loop is told by the same cut against the layer beneath that
  makes its overhang walls, as it is laid. On the parts compared
  (`ledge`, `mushroom`, `shelf`, `bridge`, each wall order, classic and
  Arachne walls) the layers that change are the same in both files and
  their walls go down in the same order; with it off the files are what
  they were, to the byte.
- Gap fill: a gap between walls too narrow for another wall gets a line
  down its middle, as wide as the gap is at each point, found as the
  reference finds it (the medial axis of the gap). On whenever
  `gap_infill_speed` is above zero. One that goes all round between two
  walls, as in a tube, is begun where the nozzle is nearest and stops
  short of there by the seam gap, as a loop does there.
- The fill's own gap fill (`gap_fill_target` at `topbottom` or
  `everywhere`; `nowhere` is the reference's default and the U1's
  presets set `topbottom`): what the lines of a top or bottom surface
  leave bare inside the walls, at the points of corners and against
  slanting walls, gets lines of whatever width fits, found as the gaps
  between walls are; with `everywhere`, solid fill inside the part
  does too. A surface too thin for any of the fill's lines, as the edge
  of a slope printed without walls, gets none. A port of the
  reference's `_create_gap_fill` (FillBase.cpp).
  On the lettered plate with walls of changing width the C++ slicer
  lays 0.09 m of it and this engine 0.10 m, where it laid none. With
  classic walls, layer by layer: a layer with a top surface has 294 mm
  of gap fill in both (287 mm here before), another 357 mm against
  368 mm (319 mm before); the first layer has 52 mm in the C++
  slicer's file and 55 mm here (151 mm before the first layer was
  shrunk as the reference shrinks it: most of that was gaps between
  walls that should not have been there). Not as the reference: the gap lines of a surface swept from
  side to side follow that surface's lines as a group, where the
  reference slips each in among them wherever that saves travel
  (`insert_gap_fill`).
- Narrow solid areas (`detect_narrow_internal_solid_infill`, on by
  default and in the stock presets): the parts of the solid fill inside
  a part that straight lines would cross in strokes too short to be
  worth laying are told from the rest and filled with loops along their
  outline instead, of whatever width fits. A layer's solid fill is
  taken together, areas that touch as one. Where its lines would go is
  worked out much as the fill lays them (the area less what is under
  four spacings wide, half a spacing in from its edge, crossed by a
  line every spacing), and of those strokes the ones under 4 mm go
  where they follow one another: from the sixth of a run of them, and
  a run that neither began beside a long stroke nor leads into one.
  What the strokes left cover is the wide part, which is filled with
  lines as before; the rest is narrow, save a piece too thin for a
  line of its own that touches the wide part and goes with it, and a
  patch under three spacings across both ways and four spacings
  squared in area, which is left out. A narrow area is filled inside
  the walls, without the fill's overlap into them, by walls of
  changing width: as many loops as fit and a line down the middle
  where an odd number does, the first loop begun at its point nearest
  the middle of the object and each other nearest where the one before
  it ended (before 2026-12-25 the first began nearest the corner of the
  bed: of the solid fill's lines on 40 parts and plates, 87% begin
  where the reference's do, 65% then), each loop stopped `seam_gap`
  short of where it began and cut where its width changes; of points as
  near, as on any part that mirrors itself, it is begun at the one the
  reference takes, and the loops are chained by the shortest hops as
  there (`reorder_by_shortest_traverse`); they are solid fill
  in name, speed and cooling, a part of their own. Turned off, narrow areas are filled with the same lines as
  wide ones, as before. A port of the reference's `split_solid_surface`
  and `filter_vibrating_extrusions`, of where `group_fills` uses them
  (Fill/Fill.cpp) and of Fill/FillConcentricInternal.cpp. So a 20 mm
  cube gets a triangle of loops in one corner of every solid layer,
  the corner its slanting lines end in, and loops for the whole of the
  layer of strips that carries the edges of the bridge over its sparse
  fill: where the reference's file has them. The triangle is one
  stroke larger here, two loops, the outer 1.9 mm on a side, where
  the reference has one loop 1.3 mm on a side and a dot 0.16 mm long
  in the middle of it: where a run of short strokes began is asked of
  the stroke itself here (below), and of the short strokes running
  out into a corner the first stays a line, where the reference keeps
  two. Of the 64 lines of a solid layer of the cube 62 are the
  reference's, at the same places and of the same lengths to three
  microns, the last before the triangle is loops here and the one
  before it 0.24 mm longer; so with 24 of the 26 of a `mushroom`'s
  solid layer and 255 of the 257 of a `frame`'s. (Asked the
  reference's way the triangle's box was the reference's to the
  hundredth of a millimetre and the cube's lines its own, all 64.)
  On the U1's presets, reference against this engine, loops in metres
  by areas on layers: cube 0.164 against 0.182 (6 on 6 in both),
  `frame` 0.582 against 0.601 (6 on 6), `steps` 0.844 against 0.911
  (22 on 14), `comb` 0.191 against 0.210 (6 on 6), `fins` 0.017
  against 0.029 (3 on 3), `mushroom` 0.261 against 0.289 (8 on 8),
  `holes` 2.869 against 2.930 (126 areas against 124, on 47 layers);
  with the Centauri Carbon's the same to 0.001 m but for `steps`
  (0.848 against 0.904) and `holes` (2.895 against 2.904, 116 areas
  against 114). Pieces of solid fill under a millimetre long, dots:
  none here on the first six of those parts, where the reference lays
  3 to 14, one in each triangle, and 44 against 60 on `holes`. All
  the solid fill inside the part on those eight parts is within 0.2%
  of the reference's length on the U1 but for the `tube`, 0.5% under
  (before narrow areas were told apart it was 0.0% to 0.2% over, and
  1.0% under on the `tube`); with arcs fitted its solid fill had 140
  arcs against the reference's 137 on the cylinder (179 before), 337
  against 339 on the `tube` (476) and 7 against 7 on the `mushroom`
  (none), counted while a run's start was asked the reference's way;
  the `mushroom`'s seven were its dots, and are gone with them. On
  the three plates of `mcbrim_test.3mf` the reference lays 13.6 m, 5.3 m and 5.3 m of its
  solid fill as loops and this engine 12.3 m, 5.3 m and 5.3 m, where
  it laid none; solid fill in all is 49.53 m against 50.51 m on plate
  1 (1.9% under, from 1.0% over) and 24.58 m against 24.29 m on the
  other two (1.2% over, from 3.5%). Plate 1 is under because on four
  of its layers this engine has less solid area to fill, whatever it
  is filled with (with the option off in both, those layers are 2%,
  4%, 6% and 54% short: bridges over infill and sparse fill are
  sorted out differently there, as above), and the joins of short
  lines no longer make up for it; layer by layer the two files differ
  by 1.28 m in all where they differed by 2.00 m. Not as the reference,
  marked in the code: the loops of an area are laid each after the one
  that starts nearest, not in the reference's chain of nearest pairs.
  Each loop starts where the one before it ended, a line that is no
  loop is not shortened by the seam gap at its end, and the three
  mistakes there were in `filter_vibrating_extrusions` and in the
  tracing of the wide part are not made (a stroke reached by two runs
  of short strokes counting the first comer's run, not the deeper; a
  run taking the stroke beside it when it is taken; and the stroke a
  run begins with never asked where its run began), as in the
  reference since aceRage/EdgeSlicer#977; the figures above are from
  before it. Round a `tube` that is seen as one line: the last stroke
  against the round wall is a short one after a long one, the
  reference before that fix took it out and laid a line of 4.3 mm
  there by itself as a narrow area on each solid layer, and here it
  stays with the lines, which have none to lay there (strokes are
  counted half a spacing from where the fill puts its lines), as they
  have none in the same place on the other side of the tube in
  either.
  Solid fill inside the part is fitted to its area as top and bottom
  surfaces are, as in the reference (FillRectilinear.cpp
  `fill_surface_by_lines` fits all fill at full density but bridges,
  FillBase.cpp `_adjust_solid_spacing`). With the option off that is
  every area: a full layer of the cube is 67 lines 0.3795 mm apart and
  0.422 mm wide, 902.55 mm, each where the reference's is to the
  micrometre (68 lines at 0.377 and 907.87 mm before); 669.39 mm in
  both on the `tube`, 2136.36 on the `mushroom`, and the round boss of
  `holes` has the reference's 22 lines 0.429 mm wide. Over the whole
  part solid fill is then within 0.05% on the cube, the deck, the
  `frame`, the `mushroom`, the `tube` and `counterbore`, 0.1% under on
  `steps` and 0.2% under on `holes` (it was up to 0.9% over, and 0.4%
  under on the `tube`). With
  the option on what is fitted is the wide part, as there. That part
  is cut along its own lines a whole number of spacings from the
  area's edge, where there is nothing to spread, unless its last line
  reaches the far edge and it is the area's whole width: so a cube's
  solid layer keeps its pitch in both slicers, and a round one with
  nothing narrow in it is spread (`cylinder_drawcut.3mf`: 202 lines
  and 12112.63 mm a layer in both, from 201 and 12126.80). Still
  different: the boss of `holes`. Its lines end in two short strokes
  after a long one; the reference keeps both (as above), so the wide
  part is the whole boss and its lines are spread, 22 of them 0.429 mm
  wide, and here the second is loops, the wide part stops there and
  its 21 lines keep their 0.42 mm.
- Small area flow compensation (`small_area_infill_flow_compensation`,
  off by default, with its curve
  `small_area_infill_flow_compensation_model`): a small area fills with
  lines too short for the nozzle to get up to speed on and comes out
  overfilled, so a short move of solid fill is laid with a share of its
  plastic that falls with its length. The curve is given as points, a
  length in mm and a share (the reference's own: nothing at 0 mm, 44%
  at 0.2 mm, 76% at 0.8 mm, 92% at 3 mm, all of it from 10 mm), and
  drawn through them so that it never overshoots between two; the
  desktop app edits it on a graph and in a table. Each
  move of a top surface, a bottom surface or solid fill inside the
  part is thinned by its own length, where that kind of fill is set to
  a pattern of straight lines (`rectilinear`, `alignedrectilinear`,
  `monotonic`, `monotonicline`); nothing else is touched. A port of
  the reference's GCode/SmallAreaInfillFlowCompensator.cpp and
  GCode/PchipInterpolatorHelper.cpp and of where its writer applies
  them (GCode.cpp `_needSAFC`, `_extrude`); a model it refuses (lengths
  that do not start at 0 and rise, shares that do not rise to 1, fewer
  than two points) is an error here too. On a 20 mm cube, a frame and
  the three tiers of `steps`, on the U1 and the Centauri Carbon, the
  filament fed per mm of move is the reference's for every length of
  move on top surfaces, to the last figure its file gives (on the U1's
  cube: 0.02517 mm a mm on moves of 0.8 to 1.5 mm, 0.02924 on 3 to 5 mm,
  0.03104 on those over 10 mm), on bottom surfaces wherever the two lay
  the same moves, and for the lines and joins of solid fill inside the
  part (a join between two lines, 0.53 mm long: 0.02089 in both where
  it was 0.03073; lines of 3 to 5 mm 0.02887 against 0.02887; over
  10 mm 0.03064 against 0.03064). Turning it on takes 3.3 mm of
  filament off the U1's cube in the reference and 3.1 mm here, 22.2 mm
  and 21.9 mm off the `frame`, 11.2 mm and 9.8 mm off `steps`. Not as
  the reference, each where it goes against what it is for: it thins
  the loops a narrow solid area is filled with as if every stretch of
  a loop were a line (round a 20 mm tube, cut into chords of half a
  millimetre, such loops are laid at 68% to 74% of their plastic from
  end to end; on plate 1 of `mcbrim_test.3mf`, a quarter of whose
  solid fill is loops, it takes 160.6 mm of filament off where this
  engine takes 68.1 mm), and here a loop keeps its flow; and it takes
  a bottom surface for whatever is on the first layer, so one resting
  on supports is never compensated there, where here each kind of fill
  goes by its own pattern on every layer (which changes nothing yet:
  this engine lays a bottom surface only on the bed). A join that
  follows a curved wall is cut into more moves here than in the
  reference, each thinned by its own length: on a round tube the joins
  of a solid layer keep 57% of their plastic where the reference's
  keep 66% (0.84 mm of filament of 1.47 mm, against 1.06 mm of 1.59).

- Regions: settings that belong to one object, one part or one band
  of an object's height, and the parts that are not printed but change
  what is (`crates/edge-engine/src/regions.rs`, ported from
  PrintApply.cpp `generate_print_object_regions`, PrintObject.cpp
  `region_config_from_model_volume`, PrintObjectSlice.cpp
  `slices_to_regions`, Layer.cpp `make_perimeters`, Fill.cpp
  `group_fills`). Everything on a plate is sliced together, and each
  layer is shared out among keys, one a region: a filament's number for
  the plate's settings in that filament, as it always was, and a number
  from 2^20 up for a region with settings of its own: the plate's with
  the object's laid over them (object-level and region-level keys),
  then the part's (region-level), then a height range's, then each
  modifier's in turn. A part that sets back what its object changed is
  the plate's region again, as the reference finds regions by comparing
  configs, so a plate that sets nothing of its own slices exactly as
  before. Walls, surfaces and shells, fill, ironing and the bridges
  laid over an object's holes read their settings from the region; the
  G-code writer lays a region's walls and fill at its own speeds,
  accelerations, flow and wall order (`edge_gcode::Layer::region`).
  With the fill laid before the walls (`is_infill_first`), the walls still
  go first on the bed, where they stick better, unless
  `first_layer_infill_first` asks for the fill there too.
  Regions whose walls are alike (`is_perimeter_compatible`'s keys) have
  one set laid round all of them, by the settings of the densest (its
  speeds and seams too), each keeping its own part of the area inside and
  its own fuzzy skin;
  regions in one filament whose fill is laid alike and at the same
  speeds on a layer are filled as one where they meet, and each object's
  fill after its own walls. (So are the sparse lines that bridges over them
  are run out to, `generate_sparse_infill_polylines_for_anchoring`.) That
  goes by the kind of surface, as the
  reference's (Fill.cpp `group_fills`): a modifier that sets the sparse
  fill, or the walls' speeds, leaves the top and bottom surfaces and the
  solid fill over it whole. (Till 2026-12-25 any such modifier split them
  at its edge: on a U1, a top of 40 by 30 mm with a modifier of 40 % in one
  corner has 126 lines in both programs, and had 206 here; on the
  Centauri Carbon with one in the middle 126 and 236.) So is the sparse
  fill laid for several layers at once (`infill_combination`): 16.16 mm of
  filament a layer on an X1C block of 30 by 25 mm with a modifier, as in
  the reference, and 18.33 till then. Unlike the reference
  a modifier's own flow for bridges over sparse fill
  (`internal_bridge_flow`) is followed there: its groups leave that out,
  and the first region's is used for all. The single set of walls that tells walls
  between regions from the shell is as deep as the deepest walls of the
  object, on the layer or not (`discover_vertical_shells`): on a
  Centauri Carbon part of four boxes whose modifier of four walls ends at
  half its height, one bridge 3 mm above it has 14.0 mm of filament in the
  reference and 13.7 here, and had 10.3 till 2026-12-25. Tool order is
  worked out for tools. The regions a tool prints in a row are laid copy
  by copy and island by island (GCode.cpp `process_layer`; `edge-gcode`
  `together.rs`): on each the walls of every region, then the fill of
  every region. Till 2026-12-25 each region was laid by itself, so that
  the block's fill was down before the walls in a modifier with walls of
  its own were laid against it, and a copy was begun once for each region
  (`EXCLUDE_OBJECT_START`: 60 times on a U1 part with two modifiers, 19
  in the reference and now). So are the pieces paint cuts one region in: the walls of all of
  them on an island, then their fill.
  - Modifiers take what of their own object's parts lies inside them on
    each layer, every region they meet becoming one with the modifier's
    settings over its own, a later modifier laid over an earlier where
    they overlap; the regions are made in the reference's order
    (PrintApply.cpp `generate_print_object_regions`), as walls that
    several share are laid by the settings of the one made first: a U1
    block of 30 by 24 mm with an extra wall on every other layer in one
    modifier and another line width in a second half over it has 7.607 mm
    of filament a layer in its inner walls in both programs, and had 6.340
    here till 2026-12-25; one that sets nothing new leaves its parent's region,
    and one with a filament of its own prints what it takes in it.
    Height ranges (`Metadata/layer_config_ranges.xml`) give the object's
    parts their settings on the ranges' layers, before the modifiers.
    A range takes all of its object there: till 2026-12-26 it left slivers
    in the object's own filament, laid as walls, with a change of filament
    on every layer, where `xy_contour_compensation` made the outlines larger.
    Of two that overlap the lower has what they share, and a layer cut right
    at the edge of one goes by its middle as a float (PrintApply.cpp
    `LayerRanges::assign`, PrintObjectSlice.cpp).
    Those a "Color Pattern..." made (bands of the object by height) are
    ranges like any other; the record of what they were made from
    (`Metadata/edgeslicer_height_patterns.json`) is kept with the object.
    An object that "Image to object..." made keeps its settings and a small
    copy of the picture the same way
    (`Metadata/edgeslicer_image_objects.json`).
    What the reference asks of one object is asked of each by itself here
    too, though objects in the same settings share their regions: whether its
    walls are thought as one set when its shells are made (only with a
    modifier, a part or paint in settings of its own; PrintObject.cpp
    `discover_vertical_shells`), and whether a layer of it is solid right
    through (`ironing_type` `solid`; Fill.cpp `make_ironing`).
  - Support blockers and enforcers, and supports painted on or off
    (`paint_supports`, the downward faces projected onto the layers they
    hang over): normal supports take blockers out of the overhangs and
    hold up what of a layer an enforcer covers that the layer below does
    not; trees do the same, an enforced area grown by 0.8 mm, and
    organic ones keep their branches out of blocker volumes
    (TreeModelVolumes.cpp `m_anti_overhang`). An enforcer goes to its
    own object whole, and paint is cut with the layers' own arithmetic,
    so tips stand on the reference's corners. `normal(manual)` and
    `tree(manual)` hold up only what is enforced. With `enable_support`
    off nothing is supported, enforcers or not, as in the reference.
    `enforce_support_layers` holds up all that hangs over on so many of
    the first layers, whatever the angle, with manual supports too and
    with supports off. With supports off and a type that is "(auto)" the
    reference then holds up the whole object, which is not what the
    setting says and is not copied; nor are the tips its trees set
    against every upright wall on those layers
    (`tree_support_lower_layer_offset`), nor its trees being left out
    with supports off.
  - An object's own brim (`brim_type`, `brim_width`, `brim_object_gap`,
    which corners get an ear, and how much is laid, `brim_flow_ratio`).
  - What a slice reads for an object as a whole (`regions::object_wide`):
    its supports, on or off and every option of theirs the engine
    follows; its size and elephant foot compensation, closing radius,
    slicing mode,
    circle compensation; `make_overhang_printable_angle` and
    `_hole_size`; `interface_shells`; how it is bridged inside. Objects
    that agree in these (and in their layers) are sliced together, each
    other set by itself (`layering::Group`), and their layers laid
    together as those of objects of their own heights are. Their support
    lines go at their object's speeds (`edge_gcode::Layer::support_own`).
    A support option the engine does not do yet is found by asking
    `edge-support`, so one it learns is followed on an object with it.
    An object on a raft is a group of its own.
  - Supports in filaments of their own (`support_filament`,
    `support_interface_filament`), the plate's or an object's: those lines
    take their turn with that filament, and those any will do for go on in
    the tool in hand (`support_filaments`).
  - Support fins (`support_fins` and `support_fin_*`, the plate's or an
    object's; `edge-support`'s `fins`, Fins.cpp): thin upright walls beside
    a part that stands on an edge or leans, on the build plate and a gap
    off it, held to it by single lines ("tines") on layers of the part's
    own. By themselves, along the sides it could fall to, and where the
    part is painted for them (`paint_supports` states of the reference's
    own), with supports or without. The supports give way to them, they to
    support blockers; none stand on a raft or with spiral vase. A long
    painted face has one per `support_fin_spacing` also where it is two
    triangles, which the reference has two fins at most for.
  - Fin walls (`support_fin_walls`, `support_fin_wall_spacing`,
    `support_fin_wall_cutouts` and the fins' own thickness, gap and tines;
    `fins::walls`, FinWalls.cpp): upright walls under what hangs over, a gap
    of whole layers below it and one line thick at their top. Under a level
    underside they run along its free edge with rows across it; under a
    slope they run down it, held to the part at their low end by tines;
    under a cone they fan out round it. `auto` stands them on the build
    plate, `full` on the part too, but never in a hole under 6 mm;
    `diamond` cuts windows with steep roofs into them. A fin spot painted
    on a face that looks down asks for one there. What they hold gets no
    other support, supports are cut back from them and trees grow round
    them, and what they do not hold is said where supports are off.
  - Brim fins (`brim_fins` and `brim_fin_*`; `fins::brim`,
    BrimFins.cpp): low cones on the build plate at the corners of a part's
    first layer, sharp or rounded a little, that hold it down where it
    lifts first, a gap off it and tied to it on every layer by lines into
    the corner's tip, square to its sides, or both. `auto` has one at each
    corner that is sharp enough, and at each brim ear put by hand, one of
    that ear's size; `painted` at the ears alone. They give way to all
    other support, a brim stops at their feet, and what a foot reaches that
    is not to be under it, another object, the bed's edge or the prime
    tower, is said (`beside::brim_fins_reach`). What touches is laid as one
    piece, where the reference lists each web and wedge by itself and pulls
    back on the way from one to the other: 116 pull-backs here on a plate
    that has 151 there, with the same plastic.
  - Side stabilizers (`stabilizer_supports` and `stabilizer_*`, the plate's
    or an object's; `edge-support`'s `stabilizers`, Stabilizers.cpp): what
    keeps a tall, thin part from swaying while it is printed. Rings of thin
    struts that touch it every `stabilizer_ring_spacing` up, each from a
    post on the build plate, round or a rounded bar that may have walls and
    infill (straight lines, a grid, honeycomb or gyroid; any other pattern a
    file names is said, and straight lines are laid), and braced to its
    neighbours where it is long; or ribs, upright walls square to the part
    that hold it with tines. `auto` puts them
    round every island narrow enough, and where they are painted
    (`paint_supports`' own state); `manual` there alone. With supports or
    without, and out of the way of those; none on a raft, where the
    reference lays the posts partly beside it. What no strut or rib gets to
    is said.
  - Support anchors (`support_anchors` and `support_anchor_*`, the plate's
    or an object's; `edge-support`'s `anchors`, SupportAnchors.cpp): tines
    of the dense layers' filament over the gap between a support and the
    part, so that a part the bed does not hold is laid onto something it
    touches: dots under its lowest points, spread as far as they go, lines
    from a support beside a wall to that wall, or both. `auto` has them
    under a part that hangs over the bed or stands on next to nothing of
    it, and where they are painted, which also asks for the support they
    stand on; `painted` there alone. They change nothing of the supports.
  - Supports in the filament of what they touch
    (`support_filament_matching`, the plate's or an object's;
    `support_matching`, Print.cpp `chameleon_assign_support_interfaces`):
    each stretch of a line in that of the part's surface over it, painted
    or its own, or else of the nearest wall that can be seen; at most two
    filaments on a layer that would not be on it otherwise, and none for
    less than 12 mm of line. A filament chosen for supports counts only
    where there is nothing to match, and it is off, with a note, for an
    object one of whose parts names a filament for its own dense layers.
    Settled before the order of tools and the prime tower. With nozzles of
    two sizes a line goes only to a filament whose nozzle lays it as it is,
    and a note names the others; the reference warns and lays them anyway.
    Not as the reference, each a flaw there: how near a surface beside a
    support is goes by its edge and not its nearest corner; the most
    pieces a line is cut into (8) are for each line and not for all the
    lines of a layer joined end to end; and pieces that follow one another
    in one filament count as one, for brims too. A U1 cap in filaments 2 and 3, half each, front and back: 3098
    and 3104 mm of dense lines, 3783 and 2418 in the reference; its
    underside painted: 5776 of 6201 mm in the paint, 5149 there. Bodies
    are within 3 % of the reference's by filament on ten U1 and X1C plates,
    as many tool changes but on a hybrid tree, 8 for 16, which spares those
    for a layer's 22 mm of turns.
  - A temperature for a filament that prints nothing but support
    (`support_interface_nozzle_temperature`, `interface_temperature`): its
    own for the whole plate, with a note where it cannot be used.
  - Dense layers woven into the body in stripes of both filaments
    (`support_interface_interlock`, `edge_support::Interlock`), for normal
    supports and trees of every style.
  - A part's own dense layers of support (EdgeSlicer's support groups,
    PrintObject.cpp `support_groups`): how many above and below, their
    spacing, pattern, loop and filament, and whether and how their tops are
    ironed. The supports are built once for
    the object, and each spot of their dense layers goes by the part it
    holds up or stands on (`edge_support::PartGroup`). A part that asks for
    no gap over its supports has all of its object's touch, as there. What
    lies on supports without a gap is laid as a bottom and not as a bridge
    (`detect_surfaces_type`). Not as
    the reference: a part's loop is followed, which it leaves at the
    object's; a tree's dense layers are laid once where only one of two
    parts has some at that height, which it lays twice; and a part's
    interlaced lines turn from layer to layer in the older tree styles too,
    where there they only do if the object's are interlaced. What of a part
    lies on supports has its own flow and speed (`over_support_surfaces`).
    Threshold angle, style and a gap other than 0 stay the object's, as
    there, with a note.
  - An object's own seams (`seam_position`, `seam_prefer_part_joints`,
    Bambu Studio's `seam_placement_away_from_overhangs`,
    `staggered_inner_seams`; SeamPlacer.cpp `init`).
  - `edge_engine::settable(key)` says whether the reference reads a
    setting on an object, a part or modifier, a height range, and
    whether this engine follows it there; the desktop app's pages of an
    object's, a part's and a range's settings show it for each option.

  What is followed where (anything else set on an object, part,
  modifier or range that differs from the plate is a note naming it and
  what set it; a setting the reference itself ignores there is not):

  | Settings | Object | Part | Modifier | Height range |
  | --- | --- | --- | --- | --- |
  | wall count, wall order, line widths, wall generator (object), Arachne options (object), fine detail (its odd and even minimums: object) | yes | yes | yes | yes |
  | top and bottom shell layers and thicknesses, solid infill | yes | yes | yes | yes |
  | sparse infill density and pattern, infill direction, anchors | yes | yes | yes | yes |
  | speeds, accelerations, flow ratios of walls and fill | yes | yes | yes | yes |
  | fuzzy skin | yes | yes | yes | yes |
  | ironing | yes | yes | yes | yes |
  | the part's filament (`extruder`) | yes | yes | yes | yes |
  | filaments of walls, outer walls, sparse and solid infill, top and bottom surfaces, ironing | yes | yes | yes | yes |
  | brim filament (`brim_filament_id`) | yes | ignored (as the reference) | ignored | ignored |
  | brim type, width, gap and ears | yes | ignored (as the reference) | ignored | ignored |
  | `layer_height`, `precise_z_height` (object) | yes | ignored | ignored | yes (`layer_height`) |
  | supports on/off and their options with what stands beside them and holds them (as far as the engine does them), `seam_position`, elephant foot, XY and circle compensation, closing radius, `interface_shells`, bridges over sparse fill, `enable_extra_bridge_layer`, `bridge_no_support` | yes | ignored | ignored | ignored |
  | holes to polyholes, `make_overhang_printable`, `offset_layers`, Z contouring | yes | yes | yes | yes |
  | curved tops | yes | ignored | ignored | ignored (an object with ranges is refused) |
  | hollow parts | yes | yes | ignored (as the reference) | yes (the lowest range a part is in) |
  | seam gap, scarf seams, wipes on and before a wall, wall direction, small area flow | yes | yes | yes | yes |
  | jerks, first layer and travel accelerations, `overhang_ramp_acceleration`, `apply_scarf_seam_on_circles` | yes | ignored | ignored | ignored |
  | dense layers of supports: how many, spacing, pattern, loop, filament, ironing with its flow, spacing and pattern | yes | yes (how many: the object's in the older tree styles, noted, as the reference) | noted (`support_group`) | ignored |
  | gap over supports, threshold angle, style | yes | noted (the object's, as the reference; a gap of 0 is followed) | noted (`support_group`) | ignored |

  Not as the reference, each marked in the code: where parts of one
  object with settings of their own overlap, the region with the
  higher key keeps the overlap, where the reference gives it to the
  part later in the object's list; painted triangles that stand upright, which the reference
  hands tree supports as points to grow a tip from, are not followed
  (a note says so). An object is cut for Z contouring
  where the lowest `zaa_min_z` of its contoured regions asks
  (PrintObjectSlice.cpp `compute_slice_z`); not as the reference, one with
  a variable layer height profile, or with thinner layers for its mixes,
  which neither contours, is then cut
  through its layers' middles, and a modifier that only turns contouring
  on or off has the top surface it shares with its part filled apart,
  where the reference fills both as one and contours all of it or none.
  Regions of two objects have their walls laid together only where they
  are written alike in everything, the reference never doing it.
- Mixed filaments (`crates/edge-config/src/mixed.rs`, ported from
  MixedFilament.cpp): two or more loaded filaments laid in turns so that
  they look like one colour, numbered after the loaded ones. An object, a
  part, a modifier, a feature or paint in one prints each whole layer in
  the filament whose turn it is: by ratio, by a pattern (also wall by
  wall; such a layer then takes its filaments from the outermost wall in,
  as in the reference, beginning with the one in hand, and the walls of a
  thin part that are no loops go as the wall they are), by height, or as a
  gradient over the object's height (one of several filaments, or in thinner
  layers, over the layers that are in it). Adding or
  deleting a filament moves the rows and what prints in them. "Color Mixing
  Match" (`mixed/matching.rs`, ColorSolver.cpp) finds the mix of two or three
  that comes nearest to a colour. With
  `enable_mixed_color_sublayer` (`crates/edge-engine/src/sublayers.rs`,
  MixedSublayer.cpp) every layer has a thinner one of each filament over the
  other, where the mix is painted, in a gradient, and with
  `dithering_local_z_whole_objects` in any part: heights and filaments are
  those of the reference, but the tool goes on from the last one, where with
  a prime tower the reference goes back to its planned tool and makes about
  a change more for each layer. `dithering_local_z_mode` splits layers in
  turns between the least and the most height a mix may have
  (PrintObjectSlice.cpp `build_local_z_plan`): what is painted, or whole
  parts too, only the walls or with `dithering_local_z_infill` the fill.
  Other than there the first layer stays whole, bridges keep their plastic
  where the fill is split, and the whole fill of a painted gradient follows
  the gradient. All of it holds printing object by object too, each copy's
  layers from the lowest up, beside nozzles of two sizes and on a printer
  with a rack of nozzles. What a wider nozzle lays several layers of together
  is shared out too with `enable_mixed_color_sublayer`
  (`adapt_local_z_ratio_plan_to_merge_bands`): the slab has the thinner layers,
  the lowest of which has to reach above the layers under its top one. Where
  none does, whole slabs take turns, which is said; so it is with 0.4 and 0.6
  mm nozzles unless an object's layers differ in height, since only layers
  thinner than the wider one can lay are taken together. (0.2 and 0.4 mm are
  split from layers of 0.08 mm on, 0.4 and 0.8 mm from 0.16 mm.) A mix laid
  otherwise takes its turns layer by layer wherever its nozzle can lay one
  alone, as in the reference, painted patches counting from the first layer
  they are painted on, also where that is too narrow to be laid and goes to
  what is beside it; where it can't, what the nozzle lays as one is
  one turn, also with `dithering_local_z_mode`, and that is said. The reference
  counts the layers there, so that an even mix painted on may show one filament
  only, and lays a part in a mix, and what is split in turns, thinner than the
  nozzle can. An object with thinner layers is not contoured
  (`need_z_contouring`), one beside it is. Whole layers can go by the mix
  painted on an object too
  (`crates/edge-engine/src/mixed_heights.rs`, PrintObject.cpp
  `update_layer_height_profile`): all as thin as `dithering_z_step_size`,
  there or with `dithering_step_painted_zones_only` off everywhere, or with
  `mixed_filament_gradient_mode` each as thick as the part of the mix its
  filament has. A mix is counted as the loaded filaments it is made of
  wherever a plate's filaments are: the prime tower, the order of tools, the
  nozzles, supports that take after the part, interlocking beams and
  shrinkage. Its lines are made for the nozzle of the first of them, with
  that nozzle's process. An order set for later layers holds among what is
  laid at one height, and a skirt round each object is laid at the layer's
  own. A change of filament made at a layer's own top is flushed into the
  walls, fill and supports beside the thinner layers that are as thick as the
  layer (`flush_into_objects`, `flush_into_infill`, `flush_into_support`); one
  made for a thinner layer under it is flushed whole, and thinner
  layers take none. The reference flushes into the same lines, but lays the
  thinner layers of that print layer whole, in one filament. On Bambu's prime
  tower a filament changed to for a thinner layer is not primed, as in the
  reference: the printer's change G-code flushes it, and the layer's visit to
  the tower comes after the thinner layers under its top. Objects may have
  layer heights of their own beside them or in them, each mix laid in its own
  object's layers; not with a prime tower, which the reference refuses too
  beside a mix. Over a raft the thinner layers lie on it. The mixed slots of a
  Bambu Studio project are read as mixes. A mix of filaments on nozzles of
  two sizes (`TwoSizes` in `crates/edge-engine/src/mixed.rs`) is laid in whole
  layers in turns only, each as the nozzle of the filament whose turn it is
  lays any: on a U1 at 0.2 mm 0.45 mm wide lines from the 0.4 mm nozzle on one
  layer and 0.68 mm ones from the 0.6 mm nozzle on the next, on one outline
  and with no gap between layers. Of 126 such plates of the U1 (parts,
  paint, height ranges, supports, brims, the tower) each tool's plastic is
  within 1 % of the reference's on 105. The others differ by the bridges over
  sparse fill where paint meets the part and by the widths of supports, both
  seen without such a mix too; by set line widths, which the
  reference has the wider nozzle lay as the finer one's in a whole part; and
  where three or more layers of the finer nozzle go into one slab of the wider
  one (0.2 + 0.6 mm) by layers of a painted mix the reference leaves out
  without a word, up to 11 % of the plastic (`plan` in
  `crates/edge-engine/src/slabs.rs` lays them). Refused, by name and with
  what to change: such a mix with an order for each wall, in a gradient, laid
  by a picture, with a bias, split by `dithering_local_z_mode`,
  `enable_mixed_color_sublayer` or its own method, on a layer that one of its
  nozzles can't lay (the first and the height ranges' among them), and on a
  painted part whose resin wells have a border. The reference refuses
  `enable_mixed_color_sublayer` alone; it lays the rest, with lines too thin or
  too narrow for their nozzle, and leaves out every other layer of paint that
  is too thin for the wider one, without a word. On purpose the sparse
  fill of such a mix is not combined over layers (`infill_combination`, with a
  note): the reference lays all of it from the first filament's nozzle. On two
  nozzles of one size (the H2D) what lies at one height goes nozzle by nozzle.
  A mix's own limits are kept: how many thinner layers its turns take at most ("Max sublayers", `z` in its row), and its
  bias (`crates/edge-engine/src/mix_bias.rs`), which with
  `mixed_filament_component_bias_enabled` moves the object's surface in where
  one of its pair is laid, up to 0.35 mm or its nozzle's width. The bias is
  not used with `dithering_local_z_mode` or an order for each wall, as in the
  reference, and that is said. On purpose it goes by the filament that is
  laid, where the reference takes it from the number of the object's layer
  and so moves the other one's layers of paint and gradients in as well; it
  leaves no gap where the mix meets the rest of the object; and it is not used
  where a layer holds each filament of the mix. What is painted in one is
  drawn in, or spread out below 0, by `mixed_filament_surface_indentation`
  (`mix_indent.rs`, since 2026-12-30; neither program has a control for it).
  The desktop app lists them under the loaded filaments,
  makes and changes them, and offers them for objects, parts and paint in the
  colour they look like (filament_mixer_model.h).

- Pictures printed with the filaments at hand
  (`crates/edge-engine/src/picture.rs`, ImageFill.cpp, ImageRowWalls.cpp): a
  mixed filament that is laid by a picture of the project cuts the lines of a
  part's top surfaces (and their ironing), its walls, or both, where the
  picture changes, and gives each piece the filament nearest in colour, what
  that is off by carried on along the line. The picture lies flat, round the
  part or on its six sides, from the box and the turn the part was given it
  with (`image_fill_params`), and each copy has it its own way. A wall is cut
  from where its seam would be, the first wall inside backs the outer one, and
  what the picture leaves bare is in the part's own filament. The pieces count
  as lines of their filaments from there on: the order of tools, the prime
  tower, flushing, amounts and time follow. In each filament they go down as
  `wall_sequence` has the walls, and before the fill (the reference means to,
  but takes the nearest piece first). A picture is a PNG file of 8 bits
  a channel, at most 64 MB and 50 million pixels; what is wrong with one is
  said in a note and the part printed without. Not as the reference: a line
  keeps to the picture however often it changes (there each run is measured
  without the gap before it, so that a long line drifts off); a hole's wall
  faces the axis of a picture wrapped round the part, and is bare; over a raft
  the picture stays where it is on the part; each part has the picture its own
  way, not as the first in the same mix (parts that touch are walled and filled
  as one, as there); a top that is not in the picture is
  in the part's filament, not in whichever has the turn; and scaled parts are
  measured as they are printed. A part that is painted in bits under its
  picture is walled and filled as one. The desktop app puts a picture or a
  gradient on an object or a part ("Apply image fill...",
  `crates/edge-engine/src/image_fill.rs`, ImageFillDialog.cpp): it paints the
  part in the nearest filaments and makes the mixed filament, saved as the
  reference saves them. Walls may show the picture by their width instead
  ("Layer stripes", `wm`): each layer's stay in the filament whose turn it is,
  and the outer one is wider where the picture has more of it.
- "Image to object..." in the desktop app (`crates/edge-outline`,
  `apps/desktop/src/api/image_objects.rs`, ImageToObjectDialog.cpp): a cookie
  cutter, a box with a lid or a clicker for a keyboard switch from the outline
  of a PNG or JPEG, chosen or dropped, that prints without supports. "Edit
  image object..." changes it again, from the small copy of the picture the
  project keeps.
- "Trace to shapes" there (`apps/desktop/src/api/image_trace.rs`,
  ImageTraceDialog.cpp): the same picture as parts to emboss, one for each of
  its colours, side by side or in steps, flat or on an object's surface. They
  move and turn together, "Edit trace..." makes them again, and their outlines
  go into a DXF file, as those of any text or drawing do.

- An object's own layers (`crates/edge-engine/src/layering.rs`,
  `crates/edge-slice/src/layering.rs`, ported from Slicing.cpp and
  SlicingAdaptive.cpp): its own `layer_height`, its height ranges'
  `layer_height`, or its variable layer height profile
  (`Metadata/layer_heights_profile.txt`, read and written as bbs_3mf.cpp
  does: used where it ends at the object's top, else the profile its
  ranges give, `PrintObject::update_layer_height_profile`), each layer as
  thick as the profile asks at its middle (`generate_object_layers`, with
  `precise_z_height` tuning the object's own last five), held within the
  least and greatest height its nozzles allow
  (`SlicingParameters::create_from_config`). The adaptive profile from the
  slopes of the object's faces, its smoothing and a stroke of the layer
  height tool are ported for the desktop app. The objects that set nothing
  of their heights are sliced together at the plate's, as before, the
  tallest one's layers stopping where the reference's do: a layer only
  while its middle is below the top, so none whose middle falls on the
  top exactly (`generate_object_layers`, its count taken from its own
  sum of heights, `edge_slice::layer_planes_for`; 2026-11-16, before which
  such a layer was made: a 12 mm part at 0.08 mm had 149 layers, the
  reference 148; and the top taken as the reference has it, from corners
  rounded about the middle of their part, `SlicingMesh::top`: a 7 mm part
  that ends at 6.9999998 has 23 layers of 0.3 mm in both, not 24, and the
  "Variable layer height" tool shows 23 too since 2026-12-24). A shorter
  object ends by the same rule since 2026-12-25: 1.5 mm in 0.2 mm layers
  beside a taller part had a layer at 1.6 mm that it has not alone. Each set
  of objects whose layers agree is sliced by itself, everything up to the
  order of tools, the prime tower, skirt and brim; their layers are then
  laid together by their tops, tops within `EPSILON` as one, at their
  middle (GCode.cpp `collect_layers_to_print`). A layer's height in the
  G-code is the step from the one before, and each line's height is said
  where it changes; what lies under an object's layer is its own layer
  below; sparse fill is spaced by the object's layer height
  (Fill.cpp `group_fills`). Refused with the reference's words
  (`Print::validate`): a prime tower with objects of different raft
  layers, and organic tree supports with a variable layer height.
  Normal and tree supports judge what hangs over by how thick each layer
  is, not by the plate's `layer_height`, as the reference does (since
  2026-12-26: a height range of 0.28 mm layers had 44 % more tree support
  than there, one of 0.12 mm a third less).
  The air over and under a normal, slim, strong or hybrid support is
  measured by the thickness of the layers there too (`edge-support`'s `air`,
  SupportMaterial.cpp `sync_gap_with_object_layer`): the part's layers that
  come nearest to the distance asked for. The reference rounds the distance
  to whole layers of the object's `layer_height` first, so that 0.3 mm on an
  object of 0.2 mm layers are 0.4 mm there between layers of 0.08 mm too,
  and 0.32 mm here, on purpose. Until 2026-12-27 it was
  as many layers everywhere, so that a dense layer lay one or two layers off
  on an object with a height profile. Dense layers are counted in layers, as
  there. Organic trees count the gaps in layers of `layer_height` on height
  ranges, as the reference does; the slice says so.
  Slim, strong and hybrid trees lay their lines by the layer they are in
  (TreeSupport.cpp `generate_toolpaths`; since 2026-12-27, by `layer_height`
  before): how far apart the dense lines and those in a wide column are, and
  how far the walls keep from the edge. Between dense lines there is what
  `support_interface_spacing` asks for on every layer. The reference takes
  that as a share of the lines at `layer_height`: 0.47 mm for 0.5 where
  0.27 mm layers lie in an object of 0.16 mm ones, on purpose not here. On
  89 U1 plates of one nozzle size (45 with trees that stand on the part or
  the bed, 44 found before) supports were 0.42 and 0.76 % off the
  reference's by kind and layer and are 0.08 and 0.42 %; with that share and
  the reference's rounding of the gap below copied in a trial all but the
  four on a raft and one more are its own to 0.05 %. The lines of normal
  supports and organic trees go by `layer_height`, as there, but for solid
  dense layers (`support_interface_spacing` 0 or ironed ones; since
  2026-12-27): they are as near to one another as their own layer asks for.
  The reference spaces those by `layer_height` too, and so lays up to 7 %
  too much plastic in thinner layers and 8 % too little in thicker ones
  (measured on 21 U1 plates; here within 0.2 % of solid), on purpose not
  here. Lines with a gap between them lie each on the one below, as there.
  By the layer goes too what is measured in lines, as the shells under and
  over a slope, the reach of top and bottom surfaces and internal bridges
  (`LayerRegion::flow`; since 2026-12-26: under a height range of 0.12 mm
  layers with more walls the solid ring was 1 to 4 % too narrow).
  Objects of different layer heights share one prime tower of the
  reference's Type 2 (`edge-tower` `ladder.rs`, from
  MixedLayeringTower.cpp): it follows the finest object, and a layer that
  comes too soon above the tower's last is purged down there, at that
  height. What the reference refuses of such a plate is refused in its
  words (a raft, nozzles of two sizes, "No sparse layers", a smooth
  timelapse, combined sparse layers, Local-Z or a mixed filament in use,
  by object), and only where the plate has a tower: a plate in one filament
  prints, and one whose supports are in another is refused once there are
  supports (`wipe_tower_certain_before_slicing`). With a height range on the
  plate, objects whose last five layers `precise_z_height` tunes to heights
  of their own are such a plate too (since 2026-12-26). Layers of
  different objects less than the finest layer height apart print in one
  pass of each filament and share their tool changes
  (`mixed_layering_shared_pass`, with a tower or without; `edge-tower`
  `shared.rs`, `shared_pass.rs` in `edge-engine` and `edge-gcode`): where
  the objects have a filament in common and stand clear of each other and
  of the tower, and only if the print makes fewer changes for it. The
  nozzle goes from one to the next over the top of the pass. Bambu Lab's
  tower takes such a plate too, on one nozzle and on two (32 plates of
  the X1C, A1, H2D and H2C lay the reference's tower layer by layer,
  the brim's lines divided otherwise on some). Where a layer of the tower
  loads one filament twice, for two layers of the print, each change is
  done for the filament and nozzle it comes from, as in the reference
  since cff428bd5b.
  Not as the reference: `seam_slope_start_height` given in mm and the height a seam is placed
  at go by the step from the layer before where objects of their own
  heights share a layer. Parity (`edge-parity`, each object's layers and
  every Z the same as the reference's, feature lengths within 0.1% but
  sparse fill, which is 1% short here as on a plain cube): on the
  Snapmaker U1 and the Elegoo Centauri Carbon, two 10 mm cubes at 0.2 and
  0.12 mm (50 and 82 layers on the U1, 50 and 83 on the Carbon, 115 and
  116 layers of G-code); a 20 mm cube with a 5-10 mm range at 0.1 mm
  beside a plain one (125 and 50); a cone with a variable profile beside a
  cube (117 and 50).

- Filaments for features (`crates/edge-engine/src/features.rs`, ported
  from PrintRegion.cpp, PrintApply.cpp and ToolOrdering.cpp):
  `wall_filament`, `outer_wall_filament`, `sparse_infill_filament`,
  `solid_infill_filament`, `top_surface_filament`,
  `bottom_surface_filament` and `ironing_filament`, for the plate, an
  object, a part, a modifier or a height range, 0 being the filament of
  what they are set on. Each line goes to its filament's turn on the
  layer, with the prime tower and the flush volumes going by the turns
  there are. A project from before the surfaces had filaments prints them
  in its solid infill's. `brim_filament_id` lays an object's brim in the
  filament named; without it each object's brim goes with the first
  filament that prints the object, a line of brim being the object's whose
  outline it lies along: one may stand in another's hole. Printing object
  by object it is laid in the chosen filament's turn on its own object's
  first layer. Features may print from nozzles of
  two sizes, 0.4 mm walls round 0.8 mm sparse fill
  (`crates/edge-engine/src/nozzle_features.rs`): each line as wide as its
  own nozzle's process has it, each setting from the nozzle that prints
  what it is about, every layer at the plate's height. On 130 plates of
  the U1 and the H2D each tool's plastic is within 0.2 % of the
  reference's, the uncovered band between walls and fill the same. Not as
  the reference there: where the sparse fill's process makes the part
  solid, its solid layers go with it only if that process is the one
  followed (the reference asks the plate's density first, and then lays
  them from the walls' nozzle with the other's shells and bridges); and a
  wall over air has its own nozzle's `bridge_line_width`, not the solid
  fill's.
  A project that names the sparse infill's filament and not the solid
  infill's has both in it (`normalize_fdm`); one chosen on the process
  page is the sparse infill's alone.
  Not as the reference: a layer with only outer walls, in a filament of
  their own, has no turn of the walls' filament, where the reference
  changes to it and purges for nothing (gap fill, which is in the walls'
  filament, brings one). As the reference: paint goes over an outer wall with
  a filament of its own (`outer_wall_filament` of the process, the object
  or the part), as over the other walls, the solid infill and the surfaces;
  only sparse infill a filament was chosen for (the process's 1 is no
  choice) keeps its own. An object's paint is weighed against its own filaments (its
  first part's), whatever stands beside it.
  Parity (`edge-parity` on the Snapmaker U1 with its prime tower,
  reference and here, each feature's length in each filament alike): cube
  with walls in 2 and sparse infill in 3: 4774.8 and 4774.3 mm of
  filament, 102 tool changes; outer walls 2, top 3, bottom 4 and solid
  infill 2: 4796.3 and 4795.8 mm, 103 changes; a height range in filament
  2: 1708.5 and 1708.3 mm; two objects' brims in filaments 2 and 3:
  2602.1 and 2601.9 mm. With one wall on top surfaces, outer walls 2:
  4796.3 mm there and 4230.1 here, for the reason above.
  The cube with one side painted, all filaments the process's: outer
  walls 2 and paint 1, or outer walls 1, inner walls and paint 2: the paint
  has the side's outer wall, 3.79 m, and 7.85 m stay in the outer wall's
  filament, in both; walls 2 and paint 3, the 2.92 m of
  sparse infill behind the paint in 3 in both; walls and sparse infill 2
  and paint 3, all 12.89 m of sparse infill in 2 in both.
  A deck in filament 2 between two posts in filament 1 (`span`): every
  feature's length as the reference's to 10 mm, with walls of either
  kind (the bridge was 27% short before it was anchored on the posts).
  The internal bridge under a sloped top (the `wedge` of
  `tools/make_fixture.py`) is 1.63 m here against 1.66: the same to
  0.1 mm on the first three bridged layers, then up to a tenth longer or
  shorter from layer to layer, each bridge being cut from the lines
  beneath it. It starts where the lines beneath vote for two directions
  all but equally (`determine_bridging_angle`, 9.5 against 9.5 on one such
  layer): the two engines then add up fractions of a micron in another
  order and turn the bridge another way. With `internal_bridge_angle` set
  every layer is the reference's.

Known gap: typed settings (values are text until a stage needs them).

- Infill: each layer's inside is split into top, bottom, bridge, solid
  shell and sparse areas (`top_shell_layers`, `bottom_shell_layers`,
  `sparse_infill_density`, `minimum_sparse_infill_area`; a sparse patch
  too small to keep becomes one with the solid fill it touches, so a
  bridge over it is judged whole; a part one layer high keeps its top with
  `bottom_shell_layers` at 0, which the reference loses) and filled with
  lines, or for sparse areas one of nineteen patterns (below). Solid lines run to the edge of their
  area and, where one is joined to the next, turn half a line spacing
  inside it, as the reference's do. A row that a hole parts in two is
  laid as one line, round the side of the hole, where the outline
  leads from one part to the other without crossing another row: on
  the first row to meet the hole and on the last, always when the
  lines are swept in order, and otherwise when there is no row beside
  it left to go on to (FillRectilinear.cpp, the joins along the outline
  on one line). For solid fill such a join is no longer than three
  line spacings, and for a bridge as long as the side is, as the
  reference keeps it since aceRage/EdgeSlicer#968 (before it, Fill.cpp
  worked the limit out from a spacing not yet set, and nothing is no
  limit: a bottom surface with round holes in it was a little shorter
  here, 4.30 m against 4.32 on `holes` and 0.51 against 0.52 on the
  `tube`, which were the reference's length to the tenth of a
  millimetre with no limit kept, 4315.5 mm and 519.8 mm in both, from
  18.6 and 7.2 mm short before rows were joined round holes at all). Sparse lines round the
  holes of `holes` and `counterbore` are within 0.1% (`rectilinear`;
  1.4 and 1.7% short before). `top_surface_pattern`,
  `bottom_surface_pattern` and `internal_solid_infill_pattern` say whether
  lines are joined (`monotonic`, `rectilinear`) or left separate
  (`monotonicline`), keep one direction on every layer
  (`alignedrectilinear`), or are loops along the edge (`concentric`,
  `contourconcentric`, below), or those loops in one line that winds from
  each on into the next (`spiralinset`, below), or pieces of one curve
  (`archimedeanchords`, `octagramspiral`, `hilbertcurve`; FillPlanePath.cpp),
  as `undertop_surface_pattern` does: a spiral about the middle of the
  surface's own bounds, in chords that leave it by `resolution`, a Hilbert curve from their corner, a quarter turn on
  from `solid_infill_direction` on every layer, cut to the surface, its
  pieces in the order of `top_surface_fill_order` or
  `bottom_surface_fill_order` (a Hilbert curve has none) and joined along the
  edge up to half density, about each surface, each connected body or the
  object (`center_of_surface_pattern`), and a top's chords in
  the flow rate calibration's order where an object sets
  `calib_flowrate_topinfill_special_order` (the chords, then the spiral in
  the middle from the inside out). Both monotonic patterns are swept from one side of the area to
  the other, so that no line goes down between two already laid, which
  shows on a surface: the area falls into regions that can each be
  zigzagged in one go, and a region waits for everything beside its
  first row on the side already swept (FillRectilinear.cpp
  `generate_montonous_regions`). Rows are beside each other where the
  outline leads from an end of one to an end of the other, so a strip
  narrower than the rows are apart, crossed aslant, is one zigzag too. Of the two ends of its first row a
  region begins at the one from which the turns between its rows come
  out shorter, as the reference's order by length does; plain joined
  lines begin at the first row's far end. The writer lays such lines in the
  order given and never turns one round, not even where there is only one
  (`no_sort`). Top and bottom surfaces and solid fill inside the part are fitted to their area: the lines are
  spread, by up to a fifth, so that a whole number of them fills the
  width, and each is made as wide as its share. They overlap their walls
  by `top_bottom_infill_wall_overlap` on the first layer and the last, and
  over a top surface with a single wall on any layer: the reference leaves
  that out on the first, so that a flange one layer high is not held by its
  wall (PerimeterGenerator.cpp `process_classic`, `top_infill_peri_overlap`).
  Sparse fill is laid as the reference lays it. Its pattern passes
  through the middle of what is printed, so it sits the same way in a
  part wherever the part is on the bed; and it is worked out about that
  middle, to the reference's own nanometres, so that where two joins would
  be as long the same one is made (`crosshatch`, the U1's and the X1
  Carbon's own, is joined alike on 240 of 249 layers of eight parts, 110
  before 2026-12-25). A grid's lines are cut half a
  spacing inside the area, none within a spacing of the area's own edge,
  joined along the wall where two ends are closer than
  `infill_anchor_max`, and an end joined to nothing runs `infill_anchor`
  along the wall to hold on to it, stopping half a line short of the
  next end; nothing is joined or anchored along a wall a line already
  runs beside (FillBase.cpp `connect_infill`). Stretches of wall about as
  long are taken in the order that joins the most lines; where two orders
  are as good but for a fraction of a micron, the two engines can pick
  differently (nine layers of the benchy, bridges over them included).
  Lines in one direction
  (`rectilinear`, `zig-zag`) are one zigzag that turns half a
  spacing inside the wall, or each a line of its own where
  `infill_anchor_max` is under 0.05 mm (`dont_connect`). `line` is a
  pattern of its own (FillLine.cpp; `line.rs`): every other line leans
  from one gap to the next, and they are joined by straight steps, not
  along the wall. On six plates and two cylinders for the U1 and the
  Centauri Carbon no layer of it differs. The chain they are joined in is
  shortened by cutting it in two places as long as that helps. The first solid layer over sparse
  fill is laid as an internal bridge: round threads across the lines
  beneath, at `internal_bridge_speed`. What it lies over is taken from
  the whole layer beneath, whatever the filament, so a colour that
  starts part of the way up a part is bridged over the fill of the
  colour under it. Each patch is run out, the way its lines go, to the
  sparse lines that carry it, a thread's width past the first line at
  either end, into the sparse and solid fill beside it: the sparse
  lines of the layer beneath are laid for this as they will be laid,
  from that layer's sparse surfaces (the reference lays them again,
  `generate_sparse_infill_polylines_for_anchoring`; here they are laid
  only under layers with something to bridge, and are not printed).
  It stays within what is filled in the filament of its solid fill, where
  a part or a modifier has a filament of its own for that.
  A strip that a bridge over air and one over infill both cover is laid by
  the bridge over air, which holds on to it. The reference gives it to the
  bridge with the greater angle (Fill.cpp `group_fills`), so on a wide
  block over a narrower one 2 to 3 mm of filament go under the other name;
  the sum is the same. Two regions' bridges over infill that run the same
  way are laid at the flow of the first here, and there at the closer
  spacing of the two.
  Its direction is chosen by those lines: every 2 mm or so along its
  outline the nearest line votes for running square to itself, and a
  patch run out near one already made takes that one's direction; for
  a Hilbert curve or octagram spiral it is square to the pattern's
  direction, for 3D honeycomb and cross hatch 45° on from it, and
  `internal_bridge_angle` sets it or, with `relative_bridge_angle`,
  turns it. A patch is kept to where the sparse fill beneath is deep
  enough for a thick bridge's thread to sink into and not bridged
  within that depth already. Under the edge of such a bridge, where the
  edge runs along the walls of the layer below, a band of that layer's
  sparse fill is made solid to carry the ends of its lines
  (PrintObject.cpp `bridge_over_infill`).
  With `ensure_vertical_shell_thickness` at `ensure_all`, whatever of a
  layer's fill is not over and under the fill of the layers within a
  shell of it is made solid too, so a leaning wall stays as thick
  measured straight up as it is sideways; walls between two filaments
  inside a part do not count (`discover_vertical_shells`). The faces
  a shell is made from are first grown by a twentieth of a solid
  line's spacing, as the reference grows them, so that the faces of
  neighbouring layers on a slope, which meet a hair apart, make one
  shell and not strips each too narrow to keep; and a face that is its
  whole shell (`top_shell_layers` 1 with `top_shell_thickness` 0, or
  the same over a bottom) is held at its edges, the fill an outer
  wall's spacing round it on the layer over a top or under a bottom
  made solid. Bambu Studio's projects say `enabled` for `ensure_all`
  (older ones `1`), and are read so, as the reference reads them
  (Format/BambuKeyAliases.cpp). The other values lay the shell from what
  faces up or down, walls and all (`discover_horizontal_shells`):
  `ensure_moderate` (`partial`, `0`) makes the fill under or over it
  solid, and widens what is narrower than six solid lines by three;
  `ensure_critical_only` leaves out strips narrower than two fifths of an
  outer wall, and ends at the first layer with no fill there; `none`
  (`disabled`) leaves out those narrower than a whole outer wall, and
  widens what is narrower than two solid lines by one. Each region of a
  part goes by its own value (figures under Comparing with the
  reference). On a slope the reference's solid fill under these three
  falls into rings 10 nm apart, one for each layer above, and what lies
  over such rings is laid as a bridge right across the sparse fill; here
  they are one, and nothing is bridged that `ensure_all` would not.
  A shell is as many layers as `top_shell_layers` or
  `bottom_shell_layers` says, and as many more as it takes to measure
  `top_shell_thickness` or `bottom_shell_thickness`: a layer is shell
  under a top face while the layers from its top to the face's come to
  less than the thickness set, and over a bottom face or a bridge while
  those from its bottom to the face's do, each layer at the height it
  has. That is the reference's rule in both the places it makes shells
  (PrintObject.cpp `discover_vertical_shells` and
  `discover_horizontal_shells`). Zero leaves it to the count, and with
  no layers asked for there is no shell whatever the thickness. While
  only the count was followed, a 20 mm cube with the Snapmaker U1's
  0.16 mm process (six layers, 1 mm) got 6.34 m of internal solid fill
  where the C++ slicer lays 7.22 m; it gets 7.22 m now, on the same
  layers (more under Comparing with the reference). Where the count
  already makes the thickness, as five layers of 0.2 mm do with the
  U1's 0.2 mm process, the file is byte for byte what it was. Noted
  and not done: paint on a top or bottom face is carried as deep as
  the thickness takes in layers of the layer height, which is not the
  shell's depth where the first layer or the last five are of another
  height. Fill over air takes `bridge_flow`
  and `bridge_density` (10 to 125%, as `internal_bridge_density`), and runs along the edges it has nothing beside,
  so its lines go from one support to the other. A bridge's lines,
  over air or over infill, are laid as the reference lays them
  (Fill.cpp `group_fills` and `Layer::make_fills`, FillRectilinear.cpp
  `fill_surface_by_lines`): as solid lines are, running to the edge
  and turning half a spacing inside it, with no line that does not
  come half a spacing inside the area; at their own spacing over the
  density, never spread to fit the area; on the lines every pitch from
  the middle of the object, half a pitch off those at full density;
  joined, and swept in order where the top surface is
  (`top_surface_pattern` `monotonic` or `monotonicline`). On the
  `bridge` fixture with the U1's presets the deck's 21 bridge lines lie
  where the reference's do and end where they do, to the micrometre,
  666.2 mm in both; laid from edge to edge, as they were, there were
  22, each 0.14 mm longer at either end and 0.13 mm to one side, and
  703.6 mm. Bridges, bottoms and
  tops reach into the fill beside them, to have something to hold on
  to: a wall's spacing into sparse fill and the width of the walls
  times the square root of two into solid fill, grown in the
  reference's waves within each kind of fill, its touching pieces
  taken as one, so that a surface never jumps a wall into fill it does
  not touch, and bridges that grow into one another become one; the
  gaps closed in what has grown stay inside the walls, on an object of
  one region (LayerRegion.cpp `process_external_surfaces`,
  `expand_merge_surfaces`, `expand_bridges_detect_orientations`).
  The bridging options of the reference's Quality tab are followed.
  `bridge_line_width` gives bridges, bridges over infill and
  walls over air a width of their own: a round thread is that thick in
  place of the nozzle's bore, a flattened line that wide before
  `bridge_flow` thins it (a flat wall of changing width keeps its own);
  wider than the nozzle, or no wider than the
  layer is tall while either kind of bridge is flat, is an error, as in
  the reference (`LayerRegion::bridging_flow`, `Print::validate`).
  `bridge_expansion_extra` carries a bridge that many millimetres
  further onto solid fill and onto a top or bottom surface beside it,
  in the same waves (`expand_bridges_detect_orientations`,
  Algorithm/RegionExpansion.cpp); sparse fill beside a bridge is
  reached no further, in the reference either. `dont_filter_internal_bridges` at `limited` and `nofilter`
  lets smaller patches of solid fill over sparse fill be bridged (the
  first sorting-out of `bridge_over_infill` with one spacing where the
  default has three, and with no filter every patch found, four
  spacings round it), and run out as any other. `enable_extra_bridge_layer` lays a second layer of bridge
  over bridges over air (the same way as the first, and the bottom
  shell then starts from the second), over bridges over infill (square
  to the first), or both. `counterbore_hole_bridging` is for a hole
  that narrows on the way up, a counterbore printed wide end down,
  whose narrow part would start with walls laid in the air. On the
  first layer of the narrow part, what has nothing under it and has
  the narrow hole on its edge is taken out of what gets walls and laid
  as a bridge, resting a wall's width on the wide hole's edge, and the
  layer's walls go round the wide hole (PerimeterGenerator.cpp
  `process_no_bridge`, with a port of `BridgeDetector`, classic walls
  or Arachne). `partiallybridge` bridges only what lines can span from
  one side of the wide hole to the other, the way that spans most: a
  slot as wide as the narrow hole stays open right across, the rest of
  that layer over the wide hole is not printed, and the layer above
  closes the slot down to the hole. `sacrificiallayer` bridges all of
  it, the narrow hole covered over as well, to be drilled out, where
  the wide hole's outline is convex. With `bridge_angle` set every
  such bridge is laid that way, or turned by it from the direction
  found (`relative_bridge_angle`). Each is off by default and changes
  nothing then.

- Ironing (`ironing_type`): a finished surface gone over again with
  lines close together and next to no plastic, the nozzle smoothing
  what is there. A port of the reference's `Layer::make_ironing`
  (Fill.cpp). `top` irons wherever a layer faces up with nothing over
  it, at whatever height; `topmost` the last layer of each object;
  `solid` every layer that is solid right through, walls and all, and
  on any other layer what faces up, what lies on the bed and whatever
  of its fill is solid (never a bridge). A layer whose sparse fill is
  laid with another (`infill_combination`) is no more solid for it. The
  ironed area is kept `ironing_inset` from the edge of the layer, half a
  nozzle when that is left at zero, and from nothing else: a top surface
  is ironed right up to what stands on it, and over its own walls. Lines are
  `ironing_spacing` apart (never under 0.05 mm) and carry
  `ironing_flow` percent of a layer's plastic shared out over that
  spacing: with the U1's presets a line 0.0075 mm tall and 0.402 mm
  wide, 0.003 mm³ a millimetre. `ironing_pattern` is `rectilinear`,
  straight lines swept from one side of the area to the other and
  joined along its edge where that is no more than three spacings, or
  `concentric`, loops that follow the edge from the outside in. Straight
  lines run along the top surface's own (`solid_infill_direction`, a
  quarter turn on every other layer, or `top_layer_direction` on every
  layer) turned by `ironing_angle`, or with `ironing_angle_fixed` at
  that angle itself on every layer, and with the model where
  `align_infill_direction_to_model` asks, and lie on a grid through the
  middle of their object. A filament's own `filament_ironing_flow`,
  `_spacing`, `_inset` and `_speed` are used in place of the process's
  where it sets them. Each filament irons its own share of a layer.
  The writer lays an island's ironing last, when its walls and fill
  are down, as `;TYPE:Ironing`, at `ironing_speed` and the default
  acceleration, each area swept from the side it was made to start
  from, and with `ironing_fan_speed` set the fan runs at that for as
  long as the ironing lasts. With `ironing_type` at `no ironing` a
  file is byte for byte what it was.
- Z contouring (`zaa_enabled`, "Z anti-aliasing"): top surfaces,
  their ironing and the walls round them are laid not flat at their
  layer's top but at the height of the model's own surface under each
  point, within the layer, so a shallow slope or a curved top prints
  without its stair steps. A port of the reference's ContourZ.cpp
  (`edge-contour`). Every layer but the first is sliced `zaa_min_z`
  above its bottom rather than through its middle (a `zaa_min_z` over
  the layer height is refused, as the reference refuses it). An object
  still ends with the last layer whose middle is in it, however high the
  objects beside it: a torus on a plate with a taller cylinder had one
  layer more here, and walls where its top surface belongs. Once the
  fill and ironing are made, each top surface line, ironing line and
  wall of every layer but the first is cut into points 0.1 mm apart
  and a ray is cast straight up from each, from the slicing plane, to
  the parts' surface, the triangles in a tree and the layers on as
  many threads as there are. How far that is above or below the
  layer's top is the point's height: a top surface down to the
  slicing plane and up by `zaa_min_z`, fading to nothing over the
  0.03 mm above that; ironing a layer either way; a wall never up,
  and on a surface sloped more than `zaa_minimize_perimeter_height`
  degrees let down the slope by half its width, faded in over the
  20 degrees above. The heights are smoothed along the line (three
  points either side), a line that moves less than 10 µm all along is
  left flat, and points in line with the two before them in three
  dimensions are dropped. With `zaa_max_segment_rate` the points put
  between a line's own are first thinned, so that at its kind's speed
  the printer is never given more moves a second than that. (On a
  dome, 150 a second leaves 1787 moves of 4280 in the reference's file for
  the U1 and 1773 of 4223 in this engine's, and 3106 of 10037 and 3100 of
  9898 for the Centauri Carbon.) The writer lays a contoured line point to
  point with a height on every move and no arcs, leaves it unthinned,
  lays each move as much as the line is tall there (the mean of its
  two ends' heights; ironing keeps its flow) and, with
  `zaa_speed_scaling`, that much slower, never faster than the line's
  own speed nor slower than 10 mm/s, and held to the hot end's limit,
  a new speed only where the height has moved 5 % from the one that
  set the last. On a layer slowed to cool those moves are slowed by
  as much as its fastest other line is, down to `slow_down_min_speed`,
  and so keep the speeds their heights ask for among themselves
  (CoolingBuffer.cpp `zaa_proportional_factor`). With
  `zaa_dont_alternate_fill_direction` fill and ironing keep one
  direction on every layer. A wall of changing width is contoured as a whole loop, where the reference contours each of
  its pieces of one width by itself. As in the reference nothing is
  contoured with `spiral_mode` or `dithering_local_z_mode` on, and
  each says so. A contoured wall is closed with the seam gap and no
  scarf, ironing keeps its speed, and a wipe after a contoured line
  goes back along it at the heights it was laid at, as in the
  reference since aceRage/EdgeSlicer#974 (before it, each a mistake
  there: the joint laid twice, ironing slowed to 10 mm/s, the wipe at
  the height the line ended at). One thing is not as in the
  reference, a mistake there: a travel never goes down on the way,
  the nozzle coming down to a line that starts lower once it is there
  (the reference travels straight from one height to the other,
  GCode.cpp `_extrude`). One is noted: where a layer
  is slowed to cool, a contoured move slowed for its height is held to
  the layer's cap like any other line, where the reference slows such
  moves in proportion. With `zaa_enabled` off a file is byte for byte
  what it was. The finished file is gone through with the print head's
  own shape, and moves that would bring it into material already laid are
  told as a warning, as in the reference; the file is written all the
  same.
- Curved tops (`curved_tops_enabled` and what stands under it; off by
  default and experimental, as in the reference): gentle top surfaces
  are laid as `curved_tops_layers` whole layers that follow the model,
  over a body printed that much lower (`crates/edge-engine/src/tops/`; in
  the reference CurvedTops.cpp and CurvedTopsPaths.cpp). A surface is
  curved as far as it is no steeper than `curved_tops_max_angle` and rises
  no more than the head allows; what is left stays flat layers, and the
  reference's words say how much and why. Lines are concentric,
  monotonic or one spiral. The head goes down beside plastic already
  laid, so the feature is as much its refusals as its paths:
  - The head's shape is known for the reference's printers. Only the
    X1 Carbon's and the Centauri Carbon's are checked by a curved print;
    on any other known one (the U1, H2D, X1E) nothing is curved until the
    risk is accepted: in the app by the reference's own question, asked
    when "Slice plate" is pressed and kept for that preset and those
    values; on the command line by `--curved-tops-accept-unverified`. A
    project cannot accept it. A printer whose head is not known is
    refused until its measures are entered.
  - Printed flat, with the reason: more than one object or copy, by
    object, more than one filament, a raft, supports in reach, spiral
    vase, Z contouring on the same object, a variable layer height or
    height ranges, local Z, a skirt over one layer, a top layer under
    which a negative part lies.
  - The finished file is gone through move by move with the head's shape
    against all that is laid by then. A move that would meet it stops the
    export, with the layer, the place and the depth of the deepest.
  - `curved_tops_dev_*` move those limits. They act only with
    `--curved-tops-dev-overrides`; the app leaves them out and says so.

  Against the C++ slicer, plastic C++ / ours in mm³: a domed puck on the
  X1 Carbon 1410.1 / 1409.9 as a spiral, 1408.2 / 1407.9 concentric,
  1409.1 / 1409.5 on the U1; the 3DBenchy (its roof) 3726.9 / 3725.2 on
  the X1 Carbon and 3714.8 / 3716.6 on the Centauri Carbon, and refused by
  both on the U1 (1229 / 1225 moves into the part). In 51 random cases
  with curved lines in both (14 shapes, three printers) the plastic of
  those lines is within 0.24 % and their height 0.0001 mm apart in the
  mean, 0.0023 mm in the farthest case. Not as the reference, each a
  mistake there: with its overrides off it lays a block that reaches below
  the first layer, into the bed (here refused), and a point that lies just
  on an edge of the mesh is laid at the block's lowest height, a dive of
  up to 1.4 mm in the middle of a line (here at the surface; in 6 of 72
  random cases its own check then refuses its file). A ridge narrower than
  0.01 mm gets no layer of its own.
- G-code: `slice --gcode out.gcode` orders each layer (skirt and brim,
  each part's brim whole before the next, then island by island: an
  island's walls from the inside out, each beside the last, then the
  gap fill and the fill that lie in it), holds speeds to the
  hot end's melt rate, sets acceleration by feature, and reports filament,
  weight and time. Following the reference:
  - Seams: every point of every outermost wall, as it is written
    (without arcs thinned to `resolution`, which is done to the walls
    of the whole print first), is weighed as a place
    for its seam before the file is written, as the reference's
    SeamPlacer weighs it, object by object and in each object's own
    coordinates. First, how far the wall's line hangs out over the
    layer beneath there (the middle of the line outside that layer's
    outline, with 0.65 of the line's width, less the layer's height):
    of two points either of which hangs out, the one that hangs out
    less is the better. Then whether the point lies hidden inside the
    layer's own outline, more than half a mm, which it can where two
    materials meet. Then a score of two parts. One is how much of the
    part's outside can be seen from there: 30000 points are scattered
    over each object's mesh, 25 rays are cast from each over the half
    of the sky it faces, and a point is seen less by a 25th for each
    ray that runs into the part; a place on a wall takes the measure
    of the points within reach of it (`edge-visibility`, parallel
    across the points and the same at any thread count; volumes cut
    out of an object, its negative parts, are let through). The other
    is the angle the wall turns through there, taken between the
    points an arm of the nozzle's width either side, least where it
    folds into the part and most on a straight run; it counts for 0.6
    beside the first, and whole for the nearest corner. With
    `seam_position` at `aligned` the best score takes the
    seam; at `nearest` the distance from where the nozzle is counts
    beside it, and the seam is picked as the wall is laid; at `back`
    the point furthest back takes it whatever its score (and nothing
    is measured of what is seen); `aligned_back`, `aligned_front`,
    `left` and `right` lean to that side of the bed, a point of the
    surface that faces the other way counting as easier seen by up to
    as much again; `random` picks a
    place along the stretches that set off from points about as good as
    the best, by a figure made from the wall's first point, the same on
    every run. Of points as good as each other the first is taken, and
    of a layer's the one that the reference's tree of them comes to
    first, so what the reference has them in decides: a classic wall's
    points are counted from the one after its lowest (its clipping
    library lists a polygon so), a wall of changing width's from where
    the generator begins it, and a layer's walls are in the order they
    are laid in there (`traverse_loops`), holes before what they are in.
    A wall partly over air is in pieces, what rests on the layer beneath
    and what does not, and one of changing width is in a piece for each
    width; each has its two ends, and the wall starts with the first
    that rests (`seam_pieces.rs`). A hole's corners count as the
    outside's do, turned the way every loop is laid. An inner wall starts
    beside the seam of the outer wall nearest it: at the point nearest
    the seam, or where the outer wall folds inward there, in its own
    corner; with `staggered_inner_seams` on round from that by its
    depth and no less than its own width, so the seams do not lie one
    behind another. Walls stop `seam_gap` short of their start. For
    every position but `nearest` and `random` the seams are then lined
    up as the reference lines them up: taken best first, each seam not
    yet in a line gathers one, upward and downward, of the seam or a
    point no worse by much (0.3 of the score, a tenth of the line's
    width of overhang, 1.5 mm at the back) within four line widths on
    each next layer; a line of six or more has a smooth curve fitted
    through it (a cubic B-spline of one stretch to every 4 mm of line,
    each seam counting for more the sharper its corner), and each seam
    is moved to the curve, the less the sharper its corner, a corner of
    55 degrees or more not at all. Where a line stops short of the top
    layer, the layer beneath the line's first seam is in the line, as in
    the reference since aceRage/EdgeSlicer#965 (SeamPlacer.cpp
    `find_seam_string`; before it, turning to look downward it stepped
    down twice and left that layer out). A line goes on to the object's
    own next layer, past those of the plate only an object of another
    layer height is on, and ends at a gap in the object. What differs by
    intent: slabs of several layers are lined up like any others, where
    the reference ends every line at the layers between them, which are
    empty there, and leaves their seams scattered; a wall is
    measured against everything on the layer beneath, not its own
    object's layer alone; a loop opened at a seam that is not one of
    its points is opened at the nearest point of the loop, where the
    reference takes the nearest of its stretches that rest; and where
    walls are laid clockwise a corner is still the corner it is, where
    the reference takes every outward one for a nook and every nook for
    an outward one (on every other layer, with overhangs reversed).
    The mesh is held in the object's coordinates to the same single
    precision and one of more than 16000 triangles is thinned to that
    many as there (`edge-visibility`, `coarse.rs`, from
    ShortEdgeCollapse.cpp), so the points scattered are the reference's
    own.
  - Seams where parts meet (`seam_prefer_part_joints`, on unless turned
    off), at the aligned positions (`aligned`, `aligned_back`,
    `aligned_front`, `left`, `right`; not `back`, `nearest` or
    `random`): an object of several parts (two bodies, a multi-colour
    model built of parts) has lines on its outside where one part meets
    another, and a seam hides in such a line. Each part's mesh is taken
    by itself (embossed text and pictures are left out), and every
    triangle of it that does not face up or down and comes within
    0.5 mm of another part is cut into pieces no wider than a spacing
    (0.15 mm, widened to keep to 300000 pieces); the middle of a piece
    is a point of the joint where it lies within 0.2 mm of the other
    part's surface, facing it, or just inside it. An object that is the
    only copy of its object on the plate, and that is not the same as
    another object, counts other objects stood against it as parts too.
    A point of an outer wall within a line's width and half the spacing
    of a joint point is on the joint, and an edge of the wall near one
    is given a place every 0.2 mm along it, since a joint crosses a long
    edge far from its corners. The middle of each run of joint points
    round a wall (a point hidden inside the print where the run has
    any, as where two materials meet, else a sharp inward corner, else
    the middle by length; a point that hangs out splits a run, and a
    wall on a joint all the way round has none) beats any other point,
    is followed from layer to layer when seams are lined up, counts
    three more in the curve fitted through a line of seams, and is
    moved to that curve by half a line's width at most. Points are
    found triangle by triangle and kept in order, so the joints are
    the same at any thread count; the search for them runs beside the
    visibility measure. A port of SeamPlacer.cpp `gather_part_joints`,
    `mark_part_joint_centers` and their place in the comparators and in
    `align_seam_points`; of two triangles of the other part equally near
    a point the one the reference's tree reaches first is taken
    (`nearest.rs`). Not as the reference: it also leaves
    other objects out when it prints object by object, which is not
    done here, and asks that two objects it takes for the same
    have the same settings, which are not read here.
  - Seams kept off overhangs (`seam_placement_away_from_overhangs`), a
    setting only Bambu Studio has and the reference does not follow: on
    purpose this goes beyond it. Where a project, an object or a preset
    of Bambu Studio's turns it on, a seam placed over a stretch of wall
    that hangs out goes along the wall to the nearest place that rests on
    the layer beneath, whatever `seam_position` is; one that is painted
    on stays, and so does one on a wall that rests nowhere. How far off
    Bambu Studio keeps it is not published, so the place need not be the
    same. Off, which is usual, nothing changes. The desktop app has no
    control for it.
  - Seams painted on or off (`paint_seam` on a project's triangles,
    read as colour paint is read, from any part of the object): at every
    position, a point of an outer wall with a triangle painted to keep
    seams off within a line's width of it is blocked, else one with a
    triangle painted to have them within that is wanted; an edge of the
    wall with a wanted triangle within its own length of its first point
    is given a place every 0.2 mm; and of each wall's longest stretch of
    wanted points the middle one, or the middle of its sharp corners,
    is marked. That point beats every other at the aligned positions; at
    every position a wanted point beats one not painted, which beats a
    blocked one, before anything else is weighed (joints, overhangs and
    the score), so a seam goes where it is painted on even at the back
    or anywhere at random. When seams are lined up the marked point is
    followed from layer to layer, and a wanted point counts three more
    in the fitted curve and is moved to it by at most three fifths of
    the way. A port of SeamPlacer.cpp `gather_enforcers_blockers`,
    `is_enforced`, `is_blocked`, the end of
    `process_perimeter_polygon`, and the paint's place in the
    comparators and in `align_seam_points`.
  - A filament's own scarf seam, as Bambu Studio has it
    (`filament_scarf_seam_type`, `filament_scarf_height`,
    `filament_scarf_length`; the reference reads none of them, and this
    goes beyond it on purpose): one that asks for a scarf has it in place
    of the process's `seam_slope_type`, `seam_slope_start_height` and
    `seam_slope_min_length`, unless the process overrides it
    (`override_filament_scarf_seam_setting`). One that asks for none
    leaves the process its own. `filament_scarf_gap` is only noted.
  - Scarf seams (`seam_slope_type`): a loop joined this way is laid
    whole, with no gap at its seam. Its first 20 mm
    (`seam_slope_min_length`, or all of it with
    `seam_slope_entire_loop`) climb from the top of the layer beneath,
    or from `seam_slope_start_height` above it, to the layer's own
    height, in moves no longer than a tenth of that length
    (`seam_slope_steps`), each laying as much of the line as the height
    it ends at; and when the loop comes round to its start it goes on
    over that stretch, level, laying what is left of the line, to two
    seam gaps short of where the slope ends. The joint is laid at
    `scarf_joint_speed` where that is slower than the wall (a
    percentage is of the wall's own speed, or of the compensation
    speed on a compensated circle, on a small loop as on any), with
    `scarf_joint_flow_ratio` of the plastic. `external` joins the loops
    round the part so and `all` those round holes too: outer walls,
    and with `seam_slope_inner_walls` inner ones, whose way up starts
    two fifths of the slope on, so the joints do not lie side by side;
    never on the first layer, nor a loop that starts over air. With
    `seam_slope_conditional` only loops with no corner sharper than
    `scarf_angle_threshold` whose seam is short of the layer beneath by
    less than `scarf_overhang_threshold` of the wall's width. The walls
    of a circle the auto circle compensation resized are joined so
    whatever those say (`apply_scarf_seam_on_circles`). A slope that
    crosses a stretch over air climbs on through it as an overhang
    wall. With arc fitting the slope is straight moves through the
    points its arcs were drawn by and the rest of the loop keeps its
    arcs, as in the reference; a wall of changing width has its slope
    run on from one width into the next. The nozzle comes down to the
    foot of the slope where it would come down to the layer, never
    lower than the layer's bottom, and is wiped on round the loop from
    where the slope came up. A slope of no length is a plain seam with
    its gap; an inner wall's way up starts two fifths on whatever the
    seam gap; `scarf_joint_speed` holds the joint on a small loop too
    (half of a 100 mm/s wall is 50 mm/s on a loop small enough to go at
    60); a joint speed of 0 is the wall's own speed (and said here);
    and how far a seam may hang out is a share of the wall's own width:
    all five as in the reference since aceRage/EdgeSlicer#958, each a
    mistake there before it (the loop closed with neither slope nor
    gap, nothing clipped with the gap at 0, `small_perimeter_speed` on
    a small loop, a joint as fast as the hot end melts, and the width
    as set, 0 when it follows the nozzle). One thing
    is different without being wrong there: the nozzle goes down to
    the foot of the slope as a move of its own after the travel, where
    the reference makes an unretracted travel's last leg the way down.
  - Moves at a wall's seam that hide it, none of which lays anything
    or is made where it would end off the bed (GCode.cpp
    `extrude_loop`). With `wipe_on_loops` an outer wall of a part set
    to have more than one wall ends with a move a fifth of the nozzle's
    width in from where it started, a third of the corner there round
    toward the part, at whatever speed the wall ended at; the nozzle
    leaves, or is wiped, from there. With `wipe_before_external_loop`
    an outer wall with another wall beside its seam is come at from
    inside the part: the travel ends a nozzle's width from the wall's
    start (or the line's width, if that is less), back the way the
    wall ends and a third of the corner in; the filament comes forward
    there, and the nozzle moves out to the start at the outer wall's
    speed. With `wipe_inward` the wipe after an outer wall goes over
    the inner walls behind it, `wipe_inward_distance` in from the wall
    (half the wall's width unless set; never more than its width, or
    half of it where the outer wall is laid first) and `wipe_distance`
    long, pulling back on the way as any wipe does and only where the
    next move needs it (till 2026-12-25 it was made after every outer
    wall, pulling nothing back, as the reference once did). The wipe's path is the reference's
    (GCode/WipePathHelpers.cpp, function for function, and it passes
    that file's own 36 tests): the wall moved in toward the nearest
    inner wall with its corners mitred, or moved bodily, or one short
    move in, whichever comes first that lies over walls already
    printed all along and on the inner wall's side of the outer one;
    with none of them, as when the outer wall goes down first, the
    nozzle is wiped along the wall as ever. All three go with either
    wall generator, walls laid either way round, every wall order,
    arcs and scarf seams (after a scarf they are made about where the
    loop's flat part begins and its way down ends, as in the
    reference). An outer wall is not looked for beside the point it is
    itself come at from, as in the reference since aceRage/EdgeSlicer#960
    (before it, the reference measured it, and on the part's side of a
    corner of 270 degrees or more found that point exactly a nozzle's
    width away, in reach or out of it by a rounding). One thing is not
    as in the reference, a mistake there: a filament whose own `wipe`
    is off gets no inward wipe, where the reference makes one if any
    filament's is on (GCode.cpp `set_extruders`). One thing is narrower: the walls looked for beside a seam are
    the island's loops, where the reference also has the walls of thin
    parts that are not loops among them.
  - Order of fill and supports: the lines of an island's fill are
    chained by their closest ends from where the nozzle is, the shortest
    hop between two ends first, whichever areas they fill: an area is
    left and come back to where that travels less (GCode.cpp
    `ObjectByExtruder::Island::Region::append` hands them on one by one,
    ShortestPath.cpp `chain_segments_greedy_constrained_reversals_`
    chains them). A grid's lines are never turned round, so the way they
    are laid changes from layer to layer as they are made. Where
    that chain would turn round a line that may not be turned, a swept
    surface or a tree branch's wall, the lines are taken nearest first
    instead, as there. The gap fill of a top or bottom surface whose
    lines may be reordered is one more line among them; that of a surface
    laid in turn (monotonic) goes in among the surface's lines. Supports
    are chained the same way, bodies and dense layers together.
    Holes side by side in an island are taken in the order that travels
    little between their seams, from the nozzle, on purpose: the reference
    chains them from the middle of the object by the first point of each
    loop (PerimeterGenerator.cpp `traverse_loops`, `zero_point`); on the
    U1's `holes` the nozzle travels 14.1 m where the reference's travels
    17.0 m. In a round part many joins between the fill lines are equally
    long, and nanometres of the outline decide which are taken (see
    "Clipping:", before "Comparing with the reference"): a 27 mm cylinder
    with a grid travels 47.5 m here and 48.2 there.
    Islands are taken nearest first from the nozzle, on purpose:
    the reference takes an object's islands in the order of its layer's
    `lslices` (GCode.cpp `process_layer`, "FIXME order islands?"), a
    chain of their outlines' first points that does not start from the
    nozzle (Layer.cpp `make_slices`); on the U1's stringing grid that
    order travels 113.4 m where nearest first travels 93.3 m, with the
    same retractions. The reference finds near points with a k-d
    tree; here every point is looked at and of two equally near the
    earlier wins, so equal hops can be taken in a different order.
  - Travel: retraction with wipe, and straight, ramped or spiral lifts
    (`z_hop_types`), at feedrates the Z axis can follow (a slanted move
    is held to `machine_max_speed_z`, worked out from the coordinates as
    written, and every step of a spiral has the one speed), after every
    line or only off top surfaces, on the first layer or both
    (`retract_lift_enforce`). A lift left to the slicer (`Auto Lift`) is a
    ramp, but goes round and up on the spot between layers and where the
    ramp would cross an overhang laid within the last 0.4 mm
    (`detect_overhangs_for_lift`, `is_through_overhang`; `edge-gcode`
    `hanging.rs`): on an X1C block that widens by 45 degrees 55 lifts are
    so in both programs, 28 here till 2026-12-25. To the reference's own prime tower the
    nozzle is lifted, and the filament pulled back, however near it is,
    an "Auto" lift turning on the spot (`z_hop_when_prime`; off on the
    U1, where that way is a travel like any other). The very first such
    move goes across before it goes up: from where the start G-code left
    the nozzle no height is known, and there the reference goes to the
    lift's height first, which may be down. Between two parts of a Type 2
    tower (from what the tool in use laid on it to where its ram begins,
    and between two pieces the new tool lays) the nozzle crosses at
    120 mm/s, pulled back and lifted straight up as for any travel of
    that length; only a banded tower's way off its own wall is pulled back
    for alone. With `reduce_infill_retraction_mode` a move to a fill line goes unretracted
    when it stays inside one piece of the layer that is neither a top
    face nor a bottom one, walls included
    (RetractWhenCrossingPerimeters.cpp), unless it leaves an outer or
    an overhanging wall. A move to a wall always pulls the filament back,
    to one that is no loop too, down the middle of a thin part.
    A move to a line of a support's body goes unretracted inside one
    island of support, dense layers and all, on any layer but those of a
    raft under its contact layer (`support_islands`); a move to a dense
    line always retracts, as there.
  - Travel round the walls (`reduce_crossing_wall`): every travel whose
    start is known is routed as the reference routes it
    (AvoidCrossingPerimeters.cpp, GCode.cpp `travel_to`). A move in the
    part that does not stay within one piece of the layer, clear of its
    outer wall, follows the layer's outline drawn in by one and a half
    wall spacings (by less where the part is too narrow for that, so
    that no piece is lost or parted), from where it first meets it to
    where it last leaves it, the shorter way about, and is then
    straightened as far as that outline lets it be. Top surfaces are
    gone round. Moves between supports are routed by the part's
    outline as well, and moves to, round and from a skirt, a brim or
    the prime tower go round holes only, in the hole's own wall. The
    first move of the print, the one from the first layer's skirt and
    the one from a brim go straight. A way round longer than
    `max_travel_detour_distance` allows, a length or a share of the
    straight move, is not taken. A move is as long as its way round
    when it is asked whether it retracts; with
    `reduce_infill_retraction_mode` a way round that stays inside the part
    goes unretracted; and the lift is made over the first stretch of
    the way. The move to another copy goes round holes only. Everything
    on a plate is sliced as one, so a move between two pieces of one object
    goes round what stands between them of another too, which the
    reference passes straight over.
    Layers are made ready to route on in parallel, a stretch of them at
    a time, ahead of being written, and a routed travel that would
    leave the bed is not made.
  - A filament's own overhang speeds (`override_process_overhang_speed`)
    replace the process's all at once: whether walls are slowed over air,
    the four steps in mm/s, a wall with nothing under it
    (`filament_overhang_totally_speed`) and bridges
    (`filament_bridge_speed`).
  - Adaptive volumetric speed (`filament_adaptive_volumetric_speed`): the
    most the hot end melts is taken from `volumetric_speed_coefficients`
    for the line's height and width, where that is less than
    `filament_max_volumetric_speed`; coefficients that can't be used, or
    come to nothing for a line, are left aside. A table of the filament's
    own (`filament_adaptive_flow_table`, the most it flows at each layer
    height) goes before them and holds the prime tower's lines too.
  - A filament's own fastest (`filament_max_print_speed`) holds whatever is
    printed in it, bridges, overhangs and the first layer too, wherever a
    speed is raised afterwards; not what is purged or rammed.
  - Height slowdown (`enable_height_slowdown`): from
    `slowdown_start_height` up the speed, acceleration and jerk of the
    part's lines and of the travel to them are held to a limit that runs
    evenly to the one at `slowdown_end_height` and stays there; not the
    skirt's, supports' or the prime tower's, nor the nozzle's way down
    onto the line (GCode.cpp `height_slowdown_limits`). Bambu Lab's
    printers are not told the jerk.
  - Cooling: a layer shorter than `slow_down_layer_time`, timed with
    acceleration from where the layer before ended (the way to a
    timelapse's photo and back counts), is laid out again with its fastest
    lines slowed, down to `slow_down_min_speed` (one of supports alone by itself, where the
    reference counts it with the next); the part
    fan follows layer time. On a layer of several filaments each has its
    own time, slowest speed and `dont_slow_down_outer_wall`: all are
    slowed together up to the shortest time asked for, then the others
    up to the next. Each filament's fans are its own from the
    change to it on, set ahead of the command that takes it up.
    Where the larger of two nozzles lays several layers as one, the layers
    between have the finer nozzle's lines alone to slow; fans count the
    plate's layers. Two filaments that ask for the same time are slowed to
    one speed, where the reference slows the second further (52 and 45
    mm/s on a U1 for 46.5 here), whatever the nozzles' sizes.
    On Klipper, tools with part fans of their own (`tool_part_fan_name`,
    Sovol M1D) hand the speed over at the change with `SET_FAN_SPEED`, and
    the other tools' fans stop.
    With `resonance_avoidance`, outer walls the slowdown would bring into
    the printer's range are held at the top of it and the rest of the layer
    is slowed more, or held at the bottom where that falls short.
  - The extra filament pushed on a restart (`retract_restart_extra`, less
    where negative), and after a change of filament
    `retract_restart_extra_toolchange`. With 0 for the change nothing extra
    is pushed after it, where the reference pushes the ordinary one's.
  - A start G-code that sets no temperature, on any firmware but Klipper:
    the bed is waited for, every nozzle in use set and the first
    filament's waited for ahead of it, as in the reference: on Bambu Lab's
    printers it is waited for after it, and not at all where the start
    G-code may heat it unseen (a macro, `START_PRINT`, `M116`). The
    reference waits for every other nozzle in use there too.
  - The bed is heated for the hottest filament printed on the first layer,
    of every copy's where they are printed one after another
    (`get_bed_temperature_max`; the start G-code's
    `bed_temperature_initial_layer_single`), whichever comes first there.
  - The chamber is heated only on a printer that can
    (`support_chamber_temp_control`), and not waited for on Bambu Lab's;
    a note says so where a filament asks for it. What the start G-code is
    told of it (`overall_chamber_temperature`, `chamber_cooling_mode`)
    goes by the filaments printed, not by all that are loaded.
  - Object by object, the head goes 3 mm over the tallest copy before the
    end G-code where the last one is lower.
  - The first travel after a timelapse picture that moves nothing goes
    round walls like any other (`reduce_crossing_wall`).
  - Auxiliary fans: the standard one (`M106 P2`) and, where the printer
    drives it by itself or along with the first
    (`aux_fan_independent_control`, `sync_auxiliary_fan_to_second_fan`),
    the optional one (`P10`), each with its speed on its first layers and
    a ramp up from there.
  - The part fan raised ahead of an overhang (`pre_start_fan_time`), where
    `fan_speedup_time` does not move every rise: so many seconds before
    it, to the line, not past a change of filament nor into another
    stretch with a fan speed of its own, and not for a bridge over
    sparse fill. The reference raises it at the same places ahead of
    overhanging walls, but never ahead of a bridge laid after fill,
    whatever the time asked for; why is not known, and it is raised
    there here.
  - Fan speed-up (`fan_speedup_time`, `fan_speedup_overhangs`,
    `fan_kickstart`, set on every Elegoo Centauri Carbon): each layer's
    finished text is read again as the reference's FanMover reads it. A
    part fan command that raises the fan is moved back by that many
    seconds of moves (only for an overhang wall, by default), splitting a
    `G1` where the moment falls inside it, never past the layer's start
    and never inside the printer's own tool-change G-code or a relative
    move (`G91`); with a
    kick-start the fan first runs at full speed for its share of
    `fan_kickstart`. A command repeating the speed the fan is at is
    dropped, as there. Not as the reference: an arc takes its time (the
    reference counts none, so after arcs it moved a command about 1.7 s
    back where 0.5 s was asked), and no empty line follows a kick-start.
  - Overhangs: every wall is measured against the outline of the layer
    beneath, as the reference measures it (ExtrusionProcessor.hpp). A
    stretch whose middle is further out than that outline grown by half
    a nozzle hangs clear of it and is an overhang wall, printed as a
    bridge (`detect_overhang_wall`), and is cut out of the wall where
    the reference cuts it. One partly supported slows between the four
    overhang speeds by how much of its width has something under it
    (`enable_overhang_speed`); an object's first layer over a raft does
    not, nor has it the overhang fan, as in the reference. It is measured at its own points, where
    it crosses the outline beneath, at probes inside a line of 2 mm or
    more and at up to two cuts beside the ends of such a line, and
    nowhere else; a line goes at the slower of its two ends, and a
    speed within 1 mm/s of the last one written is not written.
    With `overhang_ramp_acceleration` an outer wall has that lower
    acceleration, no lower than 500 mm/s², where it slows down for an
    overhang and where it speeds up again (`overhang_ramp.rs`;
    GCode/OverhangRamp.cpp): over the length the change of speed takes at
    it and a quarter more, ended by a corner that is taken no faster than
    the overhang. The wall's line, flow and speeds stay as they are. Three
    parts with a leaning side, on the U1, with either wall generator, arcs,
    a scarf seam and jerks, against the reference 6ebfe26d14: the outer
    wall laid at each acceleration within 0.1 mm of 4 to 9 m, as many
    changes of acceleration (265 to 735), and at 99.8 % of the way or more
    the same one in the same place.
    One of them on the H2D: the same lengths, 743
    changes there and 741 here, two of them there without the setting too.
    Bridges, overhang walls and stretches past `overhang_fan_threshold`
    get `overhang_fan_speed` where that is more than the layer's fan;
    a layer that ends on one leaves the fan as it is for the next to set;
    bridges over sparse infill get `internal_bridge_fan_speed` where it is
    set, more or less than the layer's. From an overhang straight to such a
    bridge the fan is told once (the reference sets it back to the layer's
    speed for a line of G-code between).
  - The first layer: with `initial_layer_fan_speed`, and the fan kept off
    for no layers, the part fan has that one speed for all of it, and the
    ramp to `full_fan_speed_layer` goes from there. Travel on it goes at
    `initial_layer_travel_speed`, up and down as well where
    `travel_speed_z` is not set. In a pressure advance pattern the layers
    above the first travel at `travel_speed` (the reference takes them all
    for the first).
  - Arcs (`enable_arc_fitting`): the stretches of a path that lie on a
    circle are written as one `G2` or `G3` each, with the reference's
    fitter (ArcFitter.cpp, Circle.cpp): walls, fill of every kind and
    gap fill within `resolution` of the path, sparse infill within
    0.04 mm and supports within 0.0375 mm. A wall loop is fitted whole
    and then opened at its seam, which cuts the arc there in two; a
    line is fitted as it was made and turned about with its arcs if it
    is laid from its far end. A stretch of wall whose speed or fan
    changes on the way over an overhang is straight moves, as there.
    Skirt and brim are never arcs, nor wipes and travel, but for the
    spiral lift, which is then one `G17` and `G3` in place of its many
    short moves. The prime tower's rounded ribs stay straight moves
    (the reference fits them within 0.1 mm). An arc counts by its
    bulge when the print is checked against the bed. A path's middle
    point is tried when the circle a path strays from least is looked
    for, an arc turned about keeps its own angle, and a
    counter-clockwise arc whose middle point is exactly due east of its
    centre is an arc, as in the reference since aceRage/EdgeSlicer#950
    (before it, each was a mistake there, the last cutting the arc of a
    round wall drawn square to the axes in two on every layer).
  - Paths without arcs: with arc fitting off, every wall, fill line
    and support line is thinned to `resolution` before it is written,
    as the reference thins them (PrintObject.cpp
    `simplify_extrusion_path`, with its own Douglas-Peucker,
    MultiPoint.cpp `_douglas_peucker`): a point within `resolution` of
    the line between those kept is left out, and with a `resolution`
    of nothing only a point exactly on that line. Sparse infill and
    supports are held to `resolution` like the rest; their looser
    limits are for arcs. A wall loop is thinned from its own first
    point round to that point again, which therefore always stays;
    the seam is chosen among the points left and the loop opened
    there, and nothing is thinned after that. A wall whose width
    changes is thinned piece by piece as it is cut into its widths.
    Skirt, brim and prime tower are written as made, as there. Two
    things are not as in the reference: a wall is thinned whole and
    then measured against the layer beneath, where the reference
    first cuts it where it hangs clear and thins each stretch; and a
    loop no wider than `resolution` is left as made, where the
    reference lays the two points left of it as a line out and back.
- Paths that cross (`crates/edge-engine/src/conflicts.rs`, for
  GCode/ConflictChecker.cpp): two parts whose outermost lines run through
  one another, a part in the prime tower or on its brim, supports or a raft
  that reach into another object. The command line writes nothing then and
  names both and the lowest layer, unless told `--no-check`; the desktop
  app slices the plate and shows it among what is wrong with the print, as
  the C++ application does. Not as there, on purpose: before such a plate
  is printed, or its G-code or sliced 3MF written, the app asks (OK or
  Cancel, Cancel the default), as the nozzle may hit what is already
  printed. Skirts, brims and two objects' supports among
  themselves do not count. The reference compares lines; here what is
  compared is where the objects' outermost lines would run. A raft that reaches under another
  object on a raft counts, as there. Of 5108 projects at hand 28 were
  refused, 25 of them by the reference too, which stops at another error
  in one and arranges the last two further apart; where both have the
  parts in one place no plate was refused here alone. Of 240 random plates
  of parts and rafts set close, all came out the same but one, a corner
  0.08 mm over a line. Two parts that overlap with all their edges in line, two in
  one place and a part inside any tower, turned or not, are found by both
  since pin 0fc0411ac8 (32 such plates of X1C, U1 and Voron, 30 refused and
  2 sliced by both). Not as the reference: a part whose first layer stands on
  the brim of a Bambu tower of plain rectangles is refused too, which it lets
  through, and plates with a variable layer height are checked.
- Arranging and filling a bed that is no box (round, six corners, corners cut
  off; `crates/edge-arrange/src/ground.rs`, for Arrange.cpp `call_with_bed`
  and FillBedPack.cpp): every part is kept inside the bed's own edge as it is
  placed, from the middle out. **Not as the reference**, which packs in the
  corner of the box round the bed and moves the pile to the middle: of 80
  blocks of 20 mm a round bed of 200 mm takes 45 here and 36 there (37 and 30
  with a skirt), of 20 printed by object 4 and 1, and beside a prime tower it
  leaves parts up to 3.4 mm off the bed. The tower itself is pulled onto such
  a bed (PartPlate.cpp `fit_prime_tower_onto_bed`) with room for its skirt,
  and clear of the parts, which the reference does not see to.
- Arranging a project's plate before slicing it
  (`crates/edge-engine/src/arrange_to_slice.rs`, for Snapmaker_Orca.cpp
  l.5327 and l.5784): `--arrange 1` sets out the plate that is sliced, locked
  or not, and leaves the others. The prime tower stays where the plate has it,
  or as near as leaves 15 mm to the bed's edges, and the parts go round it.
  What does not fit is refused in the reference's words, with the names of
  what is left over. Without `--arrange`, a plate printed by object is
  arranged when the printer it is sliced for has a wider head, or a rod or lid
  at another height, than the project's, on a bed of the same size. Room for
  supports is kept as there (5 mm more for normal, 23 for tree supports,
  where something would be supported); for a raft or a brim round it neither
  keeps any, so a plate of parts on rafts can be refused for crossing paths
  right after. The parts of 25 plates on the U1 (by layer, by object, with
  towers, supports, brims, skirts, a second plate) stand to 0.01 mm where the
  reference puts them, but on two: with the tower turned off it keeps
  the tower's ground all the same, and round a tower with ribs too little
  (30 mm for 31.3 mm), which is not followed. So do those of six of seven
  plates on the H2D; on the seventh, seven parts round a tower, one stands
  0.9 mm further along and the rest 0.1 mm, not explained. A
  tower is sized by the finest layers on the plate, without what objects of
  different layer heights add to it.
- Layers an object has nothing on (`crates/edge-engine/src/empty_layers.rs`,
  for GCode.cpp `collect_layers_to_print`). An object that gets no line on
  its first layer, nor a support or raft there, is refused in the app and on
  the command line, with its name and, where it does touch the bed, how
  narrow it is there and what helps. A foot thinner than a line, a cone's
  tip, one eaten up by XY compensation or cut away by a negative part all do
  it; a brim does not help; a part of an object above the bed, beside one
  that stands on it, is no matter. A gap higher up is named with its heights:
  the app slices the plate and shows it among what is wrong with the print,
  the command line refuses it unless told `--no-check`. A gap of no more than
  `support_top_z_distance`, in whole layers, passes, as there. Not as the
  reference: a `raft_contact_distance` of more than a layer and no multiple
  of one, as 0.3 at 0.2 mm, is printed, where it takes the raft's own gap for
  a fault. Of 5770 projects at hand that slice, 7 have a gap and none is
  refused wrongly; of 388 random plates, many with a thin foot or a gap, all
  came out as there but 4: three cones on their tips, held by supports here
  and by none there, and a second copy the reference reads without its
  object's settings.
- Skirt and brim: skirt loops around everything, or round each object
  with `skirt_type` "perobject" (those whose skirts would meet, or a
  prime tower in the way, have one together), as many as
  `min_skirt_length` of filament asks for if that is more, begun on the
  first layer where the `skirt_start_angle` of the object it goes round
  says (of several, or of all, the first on the plate), and up to the
  top of the print as a wall against draughts with `draft_shield` (at
  `support_speed` above the first layer where `skirt_speed` is 0, an
  object's own skirt at the object's); and a
  brim round
  each part, in its holes or both, of the width asked for or, with
  `brim_type` `auto_brim` (the default), round the outside as wide as the
  reference's rule of thumb says each object needs from its height,
  footprint, material and print speed. `brim_ears` puts a pad at each
  sharp corner instead, `painted` one wherever the project has a brim ear
  put by hand (the desktop app's "Brim Ears"), whole in a hole too, where
  the reference cuts it to `brim_width`. No brim is laid on the first layer of supports or rafts,
  nor inside a line of support that closes round it (the foot of a ball
  gets none, held up from close by, as in the reference),
  on ground the printer keeps clear or off the bed. An
  automatic brim is reckoned for each group of an object's parts that
  touch, on any layer, by itself (a thin post beside a broad block has the
  brim it needs), by the height of each copy, where the reference takes the
  first one's for copies of every scale, and with the plate's speeds, where
  the reference takes speeds set on the object. What only making overhangs
  printable put on the bed has no automatic brim and no part in how wide it
  is, as in the reference; a brim of a set width goes round that too. A shield is laid in the gap over a raft
  too, where the reference's next line is as thick as gap and layer together.
  One round everything is refused when several copies are printed one by
  one, as the head would have to pass over it. The skirts of a layer are
  laid at the start of the first filament that prints any of their objects
  there, like the brims, where the reference lays each just before its
  object.
- What hangs over, for the Preview (`crates/edge-support/src/hanging.rs`,
  `Sliced::hanging`; SupportOverhangHighlight.cpp `support_overhang_overlay`):
  on each layer what the supports hold up and what nothing does, with supports
  or without. Under a tree that is held which lies on it. Other than there a
  tree's top is found over the gap also where another beside it goes on higher,
  and nothing reaches past the layer's own edge. The desktop app lays both over
  the lines of their layer (`Sliced::overhangs`), from the legend of Preview.
- Supports (`enable_support`), in the reference's two styles. Both hold
  up what overhangs past `support_threshold_angle`, with the reference's
  air gap above, its gaps beside and below the part, and dense layers at
  the top and at a foot that stands on the part. Bridges get none where
  the settings say so: any with normal supports (`bridge_no_support`),
  those shorter than `max_bridge_length` both ways with trees, 10 mm unless
  set. The strip of some 0.02 mm that leaves along a deck's edge gets none. A bridge is a straight stretch of wall from one place of the layer
  below to another, and what the fill lays as one
  (`crates/edge-engine/src/support_bridges.rs`).
  - Normal (`normal(auto)`): a column down to the bed or to the part,
    squared off to the reference's grid, turned with the lines by
    `support_angle`, or with `support_style` `snug` kept to the outline of
    what it holds up, notches up to 4 mm wide filled (on the 3DBenchy half
    the plastic); with a wider, denser first layer
    that has an edge round it. The reference's snug supports also fill the
    bore of a narrow tube they go round; here that stays empty. A step of
    the part under a column gets a foot only where it is wide enough
    for a top surface, and that foot is body as wide as a dense one where
    no dense bottom layers are asked for. Feet and dense layers that meet
    on a layer are laid as one, and small overhangs are left out only when
    nothing they stand under or over is wider. `tree_support_wall_count` over 0 puts a
    wall round the rest of the column too, one whatever the number, as
    the reference does, and lays the lines within it on past its edge.
    With `top_z_overrides_xy_distance` the gap beside a column is no more
    than the one over it (0.2 mm at least).
    Where the body and the dense layers have a filament each, a foot or a
    top that no dense layers are asked for is laid by itself, in the body's
    filament, and else as part of the body; but on a plate of several
    nozzle sizes always as part of it.
    `support_expansion` grows it in steps that stop at the part's walls,
    the dense layers staying under the part, and with
    `support_on_build_plate_only` an enforcer over the part holds nothing
    up and no column comes down on a slope of the part. What starts in
    mid-air and stays narrow is held at every step (`tails.rs`), but not
    what stands on the bed itself on a narrow foot, a ball on its tip.
  - The lines of columns and dense layers are joined along the region's
    edge as the reference's support pattern joins them (FillBase.cpp
    `connect_base_support`, `crates/edge-infill/src/support_base.rs`).
  - Dense layers in every pattern of `support_interface_pattern`
    (`crates/edge-support/src/dense.rs`): straight lines, askew over a snug
    support where asked for by name; interlaced ones, across those of the
    dense layer beneath; a grid; loops, which are also what `auto` lays
    where the part rests on them without a gap; and spirals. A
    `support_top_z_distance` of 0 leaves no gap under a dense foot either.
    With `support_ironing` the tops are solid and gone over again, the last
    thing on their layer, with the flow, spacing, pattern, inset, direction
    and speed set for it. Not as the reference: every top is ironed the way
    `support_ironing_direction` says, which there is a quarter turn off on
    every other layer, and the older tree styles lay the dense layers under
    ironing solid too, which its comment promises and its code does not do.
  - Tree (`tree(auto)`, which the U1 profiles use): a port of the
    reference's organic trees (TreeSupport3D.cpp, TreeModelVolumes.cpp),
    what `tree(auto)` with the default style builds. A tip thinner than
    the support line, and a branch thinner than two of them or than its
    tip, are refused, as there (Print.cpp `validate`). Overhangs as
    TreeSupport::detect_overhangs finds them (sharp tails, cantilevers,
    small clusters dropped); roofs under them and tips along the lines a
    support fill would have there; every branch carried down as the whole
    area its centre could be in, kept out of the part and out of wherever
    it could not get down from (collision and avoidance for each radius,
    worked out up front), areas that meet merged; centres picked from
    the bed up, standing on the part where the bed is out of reach;
    centres smoothed and pushed clear of the part as balls; each branch
    built as a tube of circles with round ends and sliced, so it thickens
    towards the bed and spreads to 7.5 mm there. Branches are hollow
    loops, each started from a hook laid inside it
    (SupportCommon.cpp `tree_supports_generate_paths`) unless it is under
    four line widths across, with a second wall in a branch over 5 mm
    across; named another `support_base_pattern` than "default" or
    "hollow" they have one outline and that pattern within it; a foot on
    the part is dense; on the bed the trunks spread out in steps by
    `raft_first_layer_expansion`. The code is in
    `crates/edge-support/src/tree/`, one module a step.
  - The older tree styles, `tree_slim`, `tree_strong` and `tree_hybrid`
    (`crates/edge-support/src/tree/older/`, a port of the reference's
    TreeSupport.cpp): points under every overhang at its corners, along
    its outline and on a turned grid, each let down a layer at a time
    towards its neighbours and away from the part, those that meet
    merged; the branches straightened; then circles on every layer, dense
    layers over and under them, walls and, in the wide columns
    `tree_hybrid` puts under big overhangs, a fill. A hole in them goes on
    down so that its walls stand on walls; what of it lies in a notch of the
    outline is left empty (2026-12-25). A dense layer made as large as the
    hole it lies in stays clear of what else stands in there (2026-12-26). The gap over them is
    as many whole layers as `support_top_z_distance` takes: two at 0.12 mm
    layers and three at 0.08 for the 0.2 mm of the presets. The one under
    them, over what of the part they stand on, is the nearest number of
    whole layers (`support_bottom_z_distance`), as for every kind of
    support: one at 0.16 mm layers, where it was two (2026-12-25). They follow
    `tree_support_branch_angle`, `_diameter` and `_distance`,
    `tree_support_auto_brim`, `tree_support_brim_width` and
    `support_base_pattern` (below), and stand on a raft of their own kind.
    How
    many dense layers they have is the object's to say for all its parts,
    and stripes woven into them (`support_interface_interlock`) are in the
    object's interface filament, as in the reference; a part's own number
    is a note.
  - What a support's body is filled with (`support_base_pattern`), set for
    the plate or for one object. "default" is lines for normal supports and
    the wide columns of `tree_hybrid`, and hollow walls for other trees;
    "rectilinear" and "honeycomb" do for every kind; "rectilinear-grid"
    turns the lines a quarter from layer to layer in normal supports and
    organic trees, every layer of the support counted, the one on the bed
    and the dense ones too (since 2026-12-25; it ran the other way before);
    "hollow" is for trees and "lightning" (branches under
    the dense layers and wherever a body ends) for the older tree styles.
    Where a kind does not have the pattern it gets straight lines and a
    note, as in the reference. Filament of the bodies in mm, this engine /
    C++ slicer, `mushroom`, 2026-12-25 (the H2D's are the X1C's):

    | | Centauri Carbon | U1 | X1C |
    | --- | --- | --- | --- |
    | normal, lines | 734 / 734 | 783 / 783 | 757 / 757 |
    | normal, honeycomb | 859 / 859 | 912 / 912 | 886 / 886 |
    | organic, default | 525 / 525 | 702 / 703 | 680 / 681 |
    | organic, rectilinear | 712 / 712 | 938 / 939 | 915 / 916 |
    | organic, grid | 713 / 713 | 939 / 940 | 916 / 917 |
    | organic, honeycomb | 632 / 631 | 838 / 839 | 816 / 816 |
    | slim, default | 327 / 327 | 346 / 346 | 345 / 345 |
    | slim, rectilinear | 420 / 420 | 441 / 441 | 437 / 437 |
    | slim, honeycomb | 354 / 354 | 373 / 373 | 366 / 366 |
    | strong, default | 585 / 585 | 618 / 618 | 587 / 587 |
    | strong, rectilinear | 643 / 643 | 701 / 701 | 660 / 660 |
    | strong, honeycomb | 612 / 612 | 658 / 658 | 630 / 630 |
    | hybrid, lines | 630 / 630 | 670 / 670 | 650 / 650 |
    | hybrid, honeycomb | 716 / 716 | 759 / 759 | 738 / 738 |
    | hybrid, hollow | 537 / 537 | 574 / 574 | 554 / 554 |
    | hybrid, lightning | 656 / 657 | 697 / 698 | 676 / 678 |

    Which neighbour a branch joins hangs on the last nanometre, as tips lie
    on grids of even steps. The clipping library here rounds where two
    edges cross, as the reference's does ("Clipping:" below), and with that
    every organic tip of 54 test slices lay to the nanometre where the
    reference has it. An outline is still a nanometre off here and there,
    so on a part with many tips just as far apart (a cone, a round funnel)
    branches can join in another order than there. Of 1 214 test slices
    with trees 876 have each kind of support line within 0.5 mm of
    filament of the reference's, all layers together; 813 had with the
    library as published. Of what the reference does by a slip and this
    engine does not, two show: a branch here is pushed clear of the part
    below it as well as beside it, and an area is grown in steps no wider
    than the wall it must not cross.
    Lightning's branches come within 0.3 % of the reference's there, and
    with its slips in them mended ("Infill" names them) every layer of them
    is as it is here.
  - Rafts (`raft_layers`), with supports or without, on the whole plate
    or under one object while another stands on the bed beside it
    (`crates/edge-support/src/raft.rs`; Slicing.cpp, SupportCommon.cpp).
    A solid first layer, open base layers and dense layers under the
    object, each crossing the one below, then `raft_contact_distance` of
    air, in whole layers but where `independent_support_layer_height` is on
    and no prime tower is printed (2026-12-25). Where the supports would be organic trees, on or off, the open
    layers are outlined whatever `tree_support_wall_count` says. The
    object's first layer is as thick as the others and prints at
    the first layer's speeds; it has no elephant foot and no brim. Normal
    supports stand on the raft, trees go through it. Every layer has its
    own height here: the reference lays the columns beside the raft's gap
    in one layer with the contact's (0.5 mm from a 0.4 mm nozzle).
    A prime tower stands on every layer of the raft, and in the gap on as
    many as it takes for none of its own to be too thick, where the
    reference puts one half way. With nothing else on the bed the raft is
    laid in the filament that would go first there without it, and the fans'
    first layers are the object's and its raft's, not the tower's in the gap.
    `support_angle` turns every layer; there a raft of one layer, and the
    columns through one of two or three, keep their angle. `first_layer_acceleration_over_raft` does nothing in
    either.
- Placement: each plate of a 3MF is moved to bed coordinates, and a bare
  model is centred on the bed of the machine preset. A project of the
  reference's kind keeps the heights its objects stand at: what lies under
  the bed is cut away, an object wholly under it is left out, and one that
  hangs over it is refused unless supports hold it. Every object of any
  other 3MF is stood on the bed. Export refuses
  toolpaths that leave the bed, and writes the file whole or not at all.
- More than one filament, for a printer with a nozzle for each:
  - Each part's filament is read from the 3MF, and every layer is shared
    out among the filaments it is printed in. Each share gets its own
    walls and fill, so parts of different filaments that touch each have
    a wall along the join.
  - Tools are taken in the reference's order (ToolOrdering.cpp). On the
    first layer the tool whose smallest piece is largest goes first, or
    the plate's own order where it sets one
    (`first_layer_print_sequence`). Scraps with no room for a wall, left
    where narrow paint went to what is beside it, are no pieces there
    (2026-12-27). After that each layer starts with
    the tool in hand and takes the rest as the reference's solver does,
    but where the order is set: by the plate for ranges of layers
    (`other_layers_print_sequence`), or one for all of them with cyclic
    tool changes (`toolchange_ordering`). A filament such an order does
    not name goes last; where a range does not name one, the reference
    lays what it prints there in another filament.
    With a nozzle for each filament every order costs the tower the
    same, so which one comes out is a matter of how that solver breaks
    ties and of the order it is handed the tools in; both are ported as
    they stand, because the tower is a layer taller or shorter by it.
    Not where the layers above would have more changes from the tool the
    solver's pick ends with than from another it could end with for the
    same: then the other is taken (2026-12-30). The reference looks at one
    layer at a time, and a tie that falls wrong can be met again on every
    layer: a mix on one part beside two in a third filament had 414 changes
    for the 331 it needs. No layer costs more by it,
    but a tower is as deep all the way up as its fullest layer: of the 73
    test projects it changes one needs 6 % more plastic and one 0.5 %, for
    a change less each, and the rest up to 23 % less.
  - A tool change follows the reference: pull the filament well back, cool
    the tool being put away (with `ooze_prevention`, to its filament's
    `idle_temperature` where that is set, else by
    `standby_temperature_delta`, which at 0 cools none), run the printer's
    own tool-change G-code,
    heat and select the new tool, and push its filament back as far as it
    was pulled when last put away (on a printer of one nozzle, as far as
    the change pulled it back: the one retraction is shared, Extruder.cpp
    `m_share_retracted`; on a Bambu Lab printer with several filament paths
    the filaments of one path share it, a hotend on the H3C and P3C, an
    extruder on the H2D, H2C and X2D: `track_retraction_per_path`, as the
    reference does since C++ #1649 and #1652, where the change G-code tells
    the printer the same length, `new_extruder_retracted_length`). The
    change's retraction is one, the wipe within
    it (`retract_for_toolchange`), which `prime_tower_wipe_speed` and
    `prime_tower_wipe_distance` give a speed and a length of its own, with
    or without a tower. Where the tool is changed over the
    prime tower it is changed where the change's block starts, at the
    layer's height with the filament pushed back first, as the reference
    does (`append_tcr2`). On a U1 with multiACE, where a head's filaments
    are swapped, `multiace_purge_from_flush_volumes` tells multiACE how much
    to flush at each change from the project's flushing volumes
    (`ACE_SET_PURGE`, GCode/MultiAcePurge.cpp). The next tool starts warming
    `preheat_time`
    ahead by the file's own timing, looking back no further than the last
    time that tool was taken up, or at the start of the print as soon as
    its G-code no longer waits for a heater, by
    `delta_temperature` more or less than it prints at, in
    `preheat_steps` lines, the last ones nearer the change; on a Prusa XL
    (by its printer notes) they are its own `M104.1 T P S`, with the
    seconds left and the temperature it prints at, without the
    reference's `Q` for the quiet mode, whose time is not worked out here.
    With a `delta_temperature` a tool still printing is told no sooner
    than where it is put away, where the reference has it print at that
    temperature. A cooldown of it on the way is taken out (`; removed M104`), so a tool wanted
    again within `preheat_time` is not cooled at all (GCodeProcessor.cpp
    `process_line_T`); a tool not needed again is switched off, once no
    filament of its heater is (`physical_extruder_map`). After the
    change G-code the fans go back to the layer's speeds. Where the printer
    has more tools than heads and itself picks the head of each (the U1 with
    multiACE, `physical_extruder_map` longer than its nozzles), only the
    tool in use is given a temperature, none that waits is cooled, switched
    off or warmed ahead: it may be on the head that prints
    (`has_virtual_tools`). RepRapFirmware is
    told every nozzle temperature with `G10 S P`, waiting with `M116`.
  - `enable_pre_heating` with `ooze_prevention` on a printer with a nozzle
    for each filament (not Bambu's; `edge-gcode`'s `tower_cool.rs`,
    WipeTower2.cpp `toolchange_Unload`): once it stands over the prime
    tower the tool put away is told its filament's
    `filament_pre_cooling_temperature`, no lower than it is to wait at, and
    goes to and fro along the row of its ram for as long as its nozzle
    needs (`hotend_cooling_rate`, `tower_precool_max_time` at most; not on
    its last change) and `filament_ramming_travel_time` more; one with
    nothing to ram goes there for it. A time cut short, and what is missing
    for any of it, is said in a note. Not as there, on purpose: a tool that
    would not be cooler for it does not wait
  - `wait_for_temp_on_wipe_tower`: a new tool is told its temperature
    ahead of the change and waited for beside the prime tower, 2 mm clear
    of the wall and brim it has on that layer, on the nearer side, nearer
    where the bed ends sooner and on the other side where it ends at the
    tower; with room on neither it waits where its block starts
    (WipeTower2.cpp `wait_for_temp_park_x`). Nothing is pushed out of it
    before, nor pulled back in it: the reference pulls a tool back that is
    taken up for the first time, which Klipper refuses in a cold nozzle.
    The reference's spot lies on a ribbed tower's own wall on
    some layers.
  - `single_extruder_multi_material_priming`, with a prime tower that is
    not Bambu's and not printing object by object: every filament is primed
    along the front of the bed before the first layer, side by side and at
    most 60 mm wide, at the width its own nozzle lays, the one the print
    starts with last and with a whole
    change's purge (WipeTower2.cpp `prime`); on one nozzle each is pushed
    down, rammed and put away as over the tower. The printer starts with
    the first of them (`initial_extruder`), and templates are told by
    `has_single_extruder_multi_material_priming`. Marlin then waits ten
    seconds (`M1 S10`), or for the lines to be taken off where the print
    comes near them. Not as the reference in four places: the lines are
    laid at the first layer's speed and spacing, as it means to; a nozzle
    of its own is always waited for before its line, where the reference
    pushes filament through a cold one with `ooze_prevention` and no
    `tool_change_temperature_wait`; on a round bed they go by the bed's own
    middle; and lines off the bed or on a part kept free, or crossed by the
    first two layers on firmware that cannot stop, are refused, where the
    reference writes the file with a warning at most.
  - `use_firmware_retraction`: `G10` and `G11` (`G22` and `G23` for
    machinekit) in the place of every retraction and what gives it back,
    all of it before the wipe, whatever the profile's lengths.
  - After a change the head is taken to be at the height the change G-code's
    moves leave it at, never at the layer's. Left on the layer, by a plain
    tool command or a template that comes back down, it is lifted before
    it goes anywhere, by the lift of the retraction before the change
    (GCodeWriter.cpp `travel_to_xyz`, `m_to_lift`); left higher it goes
    across as it is, where the reference lifts it once more. Left below
    the layer it comes up to it first, lift or none, where the reference
    goes across below.
  - Filament presets are named one for each filament (`--filament`
    given again for filament 2, and so on). One alone is used for every
    filament, and a filament past the last named takes the last; a note
    says so either way. Many filament presets hold two values of a
    setting, one for a standard nozzle and one for a high-flow nozzle
    (`filament_flow_support`, or a Bambu preset's
    `filament_extruder_variant`); each filament takes its own preset's
    value for the flow it prints at (`filament_volume_type`, standard
    unless set), and every per-filament list comes out one entry per
    filament, as the reference's command line writes it given presets by
    name (`edge_config::variants`, whose doc says what the reference
    does). A project the reference's application saved with those
    values side by side (`filament_flow_step_size`) is read the same way,
    and a printer laid out per extruder and nozzle variant (Bambu's H2D)
    has each extruder read its own nozzle's retraction values. A
    process's speeds and accelerations listed per flow mode (the U1) or
    per extruder and nozzle variant (H2D, H2C) are read at the filament's
    flow mode, and at its own extruder's where the extruders have values
    of their own (`process_extruder_values`), never by the filament's
    number; the prime tower takes the first. A filament set to high flow
    whose preset has no high-flow values is noted.
  - A project of a Bambu printer with High Flow nozzles (`nozzle_volume_type`;
    H2S, P2S, H2D, H2D Pro, H2C, H3C, P3C) prints with the High Flow values
    of its process and filaments, as in the reference's window: each
    filament at the flow of its nozzle, whatever `filament_volume_type` the
    file has. The reference's command line leaves `nozzle_volume_type` alone
    there and slices the same file with the Standard values, so the two
    differ on such projects, on purpose. Checked against the command line
    given the flows outright (`filament_volume_type`, the lists laid out by
    flow): on six projects (P2S, H2S, H2C, and three of an H2D) every
    feature's speed, width, acceleration and fan is the same, and its length
    to 0.1%. Where the two nozzles of an H2D differ in flow and its
    filaments are shared out while slicing, each takes the flow of the
    nozzle the grouping puts it on, as in the reference: the same G-code as
    with that map set by hand (`crates/edge-engine/src/by_flow.rs`).
  - Settings under Bambu Studio's names and values, or those of an older
    version, are read as ours wherever they stand: a project, the presets
    inside it, an object, a part or a height range, and a preset, as the
    reference reads them whatever program the file names (PrintConfig.cpp
    `handle_legacy`, Format/BambuKeyAliases.cpp, BambuConfigCompat.cpp;
    `crates/edge-config/src/legacy.rs`). Our name wins where a file has
    both. "nil", which Bambu Studio writes for a nozzle a setting does not
    apply to, takes a value of the same list or, on an object, the
    project's. A value or a setting Bambu Studio alone has is named in a
    note, unless it asks for what is done here anyway or is followed here
    beyond the reference (`crates/edge-config/src/bambu/missing.rs`
    lists both), and goes back into the file "Export Bambu 3MF" writes. On the
    reference's own Bambu projects (A1, H2D, A1 mini) no setting differs
    any more for its name or its value's spelling, but `thumbnails`, listed
    without the picture's format. Not as the reference: it falls back to
    the option's default for a value it does not know, where the system
    preset's is used here if one is chosen; `sub_top_surface_pattern`,
    which is `undertop_surface_pattern` here, is only noted, as the
    reference does not read it either.
  - The lists Bambu Studio packs by filament and kind of nozzle
    (`filament_self_index`, `filament_extruder_variant`; some 45 settings,
    the volumetric speed, temperatures and flow ratio among them) are read
    at each filament's own entry for its flow, and move with it when a
    filament is added or taken away. The reference's command line reads
    entry n for filament n, so filament 2 prints with filament 1's High
    Flow values (40 mm³/s for 21 on a P2S), and differs on such projects.
    Its window reads the same entries, then puts the installed preset's
    value back for every setting the project does not list as changed: what
    it prints those with is what is read here. A setting the project lists
    as changed it reads at the wrong entry; that is not followed.
  - A model without a filament list, printed in a filament its settings
    say nothing of, gets no G-code and a sentence saying which. Printer
    scripts are given a bed temperature for every filament.
  - A filament whose temperature is 0 on the plate in use is refused on a
    Bambu Lab printer, whose profiles say so that it is not for that plate,
    and named among the remarks on another that takes several plates
    (`support_multi_bed_types`), where 0 can also mean a bed left cold.
    The refusal names the plate, the filament and its preset, and says to
    choose another bed type or filament. In the desktop app a new project
    starts on the plate the printer's model file names (Textured PEI on
    every Bambu printer), or on the one last used with that printer.
  - A project's filament list can be changed (`Model::add_filament`,
    `remove_filament`, `set_filament_colour`; the desktop app's "Add one
    filament", "Remove last filament", "Delete", "Merge with"). A filament
    added is the last one again (its preset and, for a project on its own
    settings, every one of its values; `edge_config::filaments::reslot`
    lays the project's lists out for the new list); one taken away
    renumbers what printed in the filaments after it, parts, objects,
    painted colours, plates' orders and filament changes at layers, as the
    reference's `on_filaments_delete` does. The desktop app says where a
    filament is used before it deletes it, and one Undo brings all of it
    back; the reference does neither. The flushing volumes are kept
    the size of the list, a new or recoloured filament's worked out from
    the colours (`edge_engine::flush`, FlushVolCalc.cpp). Whether there is
    a prime tower is the process's `enable_prime_tower`, as there: the
    reference turns nothing on when a second filament arrives.
    A project saved from presets lists every filament option once to each
    filament, with a colour to each, as the reference's app does
    (`edge_config::filaments::list_each`, PresetBundle.cpp
    `full_fff_config`): the reference finds a project's filaments by its
    colours, and one with a single colour it prints with the first
    filament alone. A file short of colours has the first again for the
    rest, in what is sliced and in what is saved.
  - An object of one part prints in the object's filament, whatever its file
    has on the part, and the filaments that part names for its walls, fills
    and surfaces are the object's, as the reference reads such a file
    (`sole_part.rs`). A filament set on a lone part here is the object's.
  - What asks for a filament the project does not have prints as in the
    reference, with a note that names it and the number (bbs_3mf.cpp as a
    project is read, PrintObject.cpp `clamp_exturder_to_default`,
    PrintApply.cpp). An object (set to filament 14 of 9) has none of its
    own then and prints in filament 1; a part or a modifier prints in its
    object's; a height range, walls, infill, supports and a filament
    change at a layer in filament 1. A filament for the outer wall, the
    top and bottom surfaces, ironing, the brim or the prime tower goes back
    to "Default", and a painted colour past the list prints as if it were
    not painted. Supports and rafts take filament 1's nozzle too, where the
    nozzles are of two sizes. What the desktop app says of a filament before
    it deletes it counts what prints in filament 1 for want of its own.
    Purging and the prime tower count what is printed. A model whose
    settings say nothing of filaments still has as many as it prints in.
  - A list with fewer entries than the project has filaments gives the
    rest its first entry (Config.hpp `get_at`; until 2026-12-25 the last,
    and a third filament with ramming lists for two was not rammed on the
    tower).
  - What a project does not say of its printer and process, because it was
    saved before the setting was there, comes from the system presets it
    names, as in the reference (`crates/edge-engine/src/project_fill.rs`,
    ProjectConfigFill.hpp), and is said: a U1's prime tower gets its
    material blocks, an X2D its auxiliary fan.
  - A filament change set at a layer is left out where the plate prints in
    several filaments, counted over the whole plate as the reference counts
    them, also where objects have other layer heights; printing several
    objects one by one it is not made and is said.
  - A printer of one nozzle (`single_extruder_multi_material`: the
    Centauri Carbon, Bambu Lab's A1) is given the flushing volume from
    the filament put away to the new one at each change (`flush_length`,
    `first_flush_volume`, `flush_length_1` to `_4`, GCode.cpp
    `set_extruder`), so its own G-code purges what the reference's does
    (`M6211 … L28.4374`, `M620.10 A1 … L137.614`), and changes filament
    as the reference's tower does there (WipeTower2.cpp, Print.cpp
    `_make_wipe_tower`): where the project purges in the tower
    (`purge_in_prime_tower`, off in the Centauri Carbon's profile and
    ignored on a Bambu Lab printer) each change lays down that volume
    times `flush_multiplier` (at least `filament_minimal_purge_on_wipe_tower`)
    and each block is planned from its own volume; otherwise the tower
    takes `prime_volume`, the printer's own G-code purging the flush. The
    tools on a layer are taken in the order that flushes least on one
    nozzle, whoever purges (as the reference orders them since
    aceRage/EdgeSlicer#1477; before it, only where the tower does), and on
    a Bambu Lab printer. Where `prime_volume_mode` is "Fast" on a printer
    with `support_fast_purge_mode` (the A2L) the multiplier is
    `flush_multiplier_fast` and the flush temperature
    `filament_flush_temp_fast` (PrintConfig.cpp
    `effective_flush_multiplier`), on two nozzles each nozzle's own. The
    new filament's temperature is set with `M104` and not waited for: in
    the tower before the change, on the first layer and wherever it
    differs from the last (`toolchange_Unload`), or after the
    change with no tower; a Bambu Lab printer's tower heats the nozzle
    back after its change G-code cooled it (`M104 T0 S220 N0`). The
    change G-code is given `max_layer_z` as the highest layer begun.
    The flushing volumes and multiplier are set in the desktop app's
    "Flushing volumes" dialog, and a project's own come over a printer
    profile's. A project that names its filaments' colours but holds no
    flushing volumes has them worked out from the colours, with the
    printer's multiplier (`printer_flush_multiplier`: 0.7 on the shipped
    Kobra X, 1 where the preset names none), as the reference's command
    line does (Snapmaker_Orca.cpp, "compute the flush volume"), and a
    model without a project takes that multiplier too; before, such a
    project was
    given the 280 mm³ default at 0.3, and an A1 mini's white and black
    project flushed 34.9 mm at each change where the reference flushes
    48.6 mm into black and 231.6 mm into white (9.44 g + 3.70 g of
    filament there, 3.39 g + 3.29 g here, now 9.35 g + 3.70 g). The desktop app's dialog shows such a
    project the volumes worked out and that multiplier, which a slice
    uses; an edit of its filaments starts from them and a save writes them
    (`flush_volumes_matrix`, `flush_multiplier`), as the command line's
    project export would. The reference's window instead gives such a
    project the 280 mm³ default when it opens it, and works volumes
    out only when a colour changes, a filament is added or "Re-calculate"
    is pressed; that under-purge is not followed.
  - What a change flushes goes into the supports of its layer first
    (`flush_into_support`, on by default, of the plate or an object;
    ToolOrdering.cpp `mark_wiping_extrusions`): supports and dense layers
    that name no filament are laid in the one the change brings, before
    anything else in it, over all the layers of a shared pass (those of
    every object before the walls of any since 2026-12-26: until then only
    before their own object's, and the old colour went into the walls of
    whichever object came first), and the
    printer's own purge, or the tower's block where the project purges in
    the tower, takes what is left. Neither soluble nor support filaments
    are flushed so, nor anything into a raft or with no prime tower, nor
    into stabilizers, fins and fin walls that stand without supports, nor
    into a support's slabs and dense layers planned for one of two nozzle
    sizes, nor into the body on a layer where it is woven into the dense layers, nor
    into the supports of an object with `support_filament_matching`.
    Thirteen plates (X1C, A1, H2D, H2C, Centauri Carbon): the same plastic of each
    filament and the same changes as the reference, each flush within
    0.03 mm of filament. Tree supports differ by their own few mm.
  - Walls and fill take a flush ahead of the supports, first of all those of
    an object that is there for it (`flush_into_objects`), then the sparse
    infill of any whose walls are down by then (`flush_into_infill`;
    `edge-engine` `flush_into_objects.rs`, ToolOrdering.cpp
    `WipingExtrusions`). Those of every copy are laid right after the
    change, before anything else in the new filament. In a mix the walls
    that are to be down are looked for in the layer's own filament. What
    may take a flush asks for no filament, beside the plate's
    prime tower: a layer that needs only one is printed in it without a
    change, and with `flush_into_objects` on every object the print has one
    filament. With no prime tower nothing is flushed, and everything keeps
    its own filament (since pin 0fc0411ac8, as in the reference: of 52
    plates of X1C, H2D, U1 and Voron, 12 had 68 to 100 % of their plastic in
    another filament than it has, now none). Beside a tower, what no change
    was flushed into is laid in a filament that keeps walls and infill in
    order, on a toolchanger, which flushes nothing, as well. Of several
    copies printed one by one neither takes a flush. 68 plates (U1, U1 with
    one nozzle for all filaments, P2S, H2D;
    infill first, a soluble filament, own layer heights, rafts, contoured
    tops, ironing): on 66 every filament lays the same to 0.6%, where up to
    59% was in another, with the same changes and tower. On one with three
    filaments the reference leaves the infill of some objects in their own,
    by a bracket in the wrong place (it asks whether the walls come before
    filament 2, not before the layer's last one). The last, a U1 with
    supports on nozzles of two sizes, has the changes of the reference since
    supports ask for no filament there either (2026-12-23, below; 32 before
    for 16), and is one step out in turn over the supports: there the
    reference gives a layer that needs no filament the last of the layer
    under it before that one's order is settled, here the one in hand lays
    it. Copies of an object that takes flushes were not compared.
    Outer walls with a filament of their own (`outer_wall_filament`) keep it
    on a layer that takes a flush, as in the reference since pin 0fc0411ac8.
  - Which prime tower a print gets is chosen as the reference chooses it
    (Print.cpp `wipe_tower_type`): a printer whose `printer_model` (or,
    failing that, preset name) starts "Bambu Lab", or one set to
    `wipe_tower_type` `type1`, gets the reference's Type1 tower,
    WipeTower.cpp, Bambu Studio's; every other printer the Type2 tower,
    WipeTower2.cpp, described below. The Type1 tower (`edge-tower`'s
    `bambu.rs`) is laid out as the reference's, in single precision as
    there: every tool change a block of whole rows across the tower
    holding `prime_volume` (the change G-code flushes; the tower only
    primes), in the order the changes come; the first layer's rows 15%
    fuller, and a row over the open part of the layer below laid as
    thick as a 0.2 mm layer's; each row faster than the one before up
    to 80 mm/s (`wipe_tower_max_purge_speed` at most), from a third of
    it, or of the first layer's speed; the wall laid by a layer's first
    change before its block, from a corner that goes round the tower a
    layer at a time, and after the block the frame round the depth no
    change uses and lines across it 10 mm apart (solid on the first
    layer); a layer with no change laid whole by the nozzle in hand, and
    a layer thinner than the nozzle's least joined to the one below;
    a ribbed tower squared to the purge area it had at the width set,
    and a tower too shallow for its height spread to depth, or with
    ribs, given longer ribs; the brim round the wall, a loop narrower
    each layer up to 3 mm, "auto" (-1) by the print's height; the wall
    and brim thinned to 0.1 mm, or fitted with arcs within it where
    `enable_arc_fitting` is on. Its moves are written as the reference's
    tower writer writes them: travel inside the tower at the speed in
    force, `G4 S0` when the new filament is in and when the block is
    done (not on Klipper), its lines marked as the printer's others are,
    no acceleration and no temperature of its own (the change
    G-code's, and its "reheat before wipe"; the cooling before it is ten
    degrees more where a filament switcher feeds a Bowden and a direct
    drive, `has_filament_switcher`), the filament changed where
    the nozzle is and the tower reached after. On a printer with a
    toolhead for each filament that is not Bambu's (2026-12-28; the
    Snapmaker U1, Prusa XL, Flashforge Creator 5) nothing is rammed, and
    each purges at its own nozzle's width inside a wall as wide as the
    finest nozzle a filament of the project is on lays; the reference
    counts empty toolheads in too, and before every purge heats the first
    toolhead, whichever is in hand. In a smooth timelapse it stands on every
    layer, for a print in one filament too (below). Above the first
    layer its lines take `prime_tower_acceleration` where one is set, and
    the ways between them the travel acceleration (WipeTower.cpp
    `acceleration_for`); the first line after a change too, which the
    reference lays at the travel acceleration, its tower not seeing what
    the change G-code set. Where the old filament lays something there
    before the change, the nozzle is wiped and goes straight up before it
    sets off for the tower, also where the change itself pulls nothing back
    (`retract_length_toolchange` 0, as on the H2 series: until 2026-12-26
    it went some 200 mm at the layer's own height). With
    `flush_into_prime_tower` (X1, P1, A1, H2S)
    what each change flushes, less what went into the print, is purged on
    the tower over what it primes, and the change G-code flushes only what
    the tower could not take; the A1's and H2S's firmware flushes by the
    volumes in the file as well, so they are written as zeros there and kept
    beside them. Edge's own tower interface options act on this tower as
    on the other (since 2026-12-30: `wipe_tower_interface_temp`, `_run_in`,
    `_extra_prime`; WipeTower.cpp `interface_before_wipe`), a run-in after
    every nozzle change too (`wipe_tower_run_in_trigger` at
    `nozzle_change`), with the room for it left in the brim and the wall.
    Where Bambu Studio's (`enable_tower_interface_features`) are on, as in
    the H2 profiles, those act instead, as in the reference. The nozzle is
    waited for wherever it has to heat up; the reference does not wait
    after `enable_tower_interface_cooldown_during_tower`. A
    plain (rectangle) wall is laid at the tower's wall speed, as the
    reference does at the pin (WipeTower.cpp `print_outer_wall`;
    before it, it wrote the wall with no speed, at whatever the change
    G-code left in force, 30 mm/s on an A1). Not as the reference, on
    purpose: a layer whose every change is to a soluble or support
    filament lays its frame and wall after its first block, where the
    reference lays them before the change with the nozzle put away.
  - A prime tower, on every layer up to the last tool change where an
    object has walls or fill (since 2026-12-26 not for a tip too fine for a
    line: the thin layer after it made the whole tower deep): a wall, a
    block for each change where the new nozzle lays down `prime_volume`,
    a frame and lines across the depth no change uses, a solid first
    layer and a brim. The skirt goes round it and no part's brim is laid
    on its ground. With `wipe_tower_wall_type` at `rib`, as the U1's
    profiles have it, the tower is made as wide as it is deep and has a
    rib along each diagonal that runs out past the corners, longest on
    the bed and gone at the top, with rounded corners
    (`wipe_tower_rib_width`, `wipe_tower_extra_rib_length`,
    `wipe_tower_fillet_wall`); a tower slight for its height gets longer
    ribs. It stands where the ends of its ribs put it, as the reference's
    does. The brim follows the wall, and above the first layer steps in
    a loop a layer from at most `prime_tower_brim_chamfer_max_width`
    (WipeTower2.cpp `finish_layer`, `generate_rib_polygon`). An
    automatic one (`prime_tower_brim_width` -1, as some Qidi and Flashforge
    processes have it) is as wide as the tower's height asks for (l.3840).
    The wall and fill are laid by the first filament a layer changes to
    that is neither soluble nor a support's (`first_toolchange_to_nonsoluble`),
    and the fill lies close under a soluble one. With
    `wipe_tower_material_blocks`, as the U1's processes have it, and
    filaments of more than one kind (PLA and PETG, say) each kind has a
    band of the tower's depth to itself, in the same place on every
    layer, so nothing is purged onto another kind: a rammed change
    between two kinds rams in the one's band and purges in the other's,
    a band's own filament fills what it has left, one filament lays the
    wall all the way up where it can, a band is laid only up to its last
    use, and a purge that lands on another kind all the same starts
    slowly (WipeTowerBands.hpp, WipeTower2.cpp `plan_material_blocks`).
    A filament set to be rammed (`filament_multitool_ramming`, as most
    of the U1's are) is, by the tool being put away and before the
    change: a line `ramming_line_width_ratio` tower lines wide holding
    `filament_multitool_ramming_volume`, laid at
    `filament_multitool_ramming_flow`, its rows one after the other with
    no retraction between them however far apart they are
    (`wipe_tower_extra_spacing`), after which that tool waits just
    clear of it and the new tool's first line carries on from where it
    stopped (`toolchange_Unload`, `set_toolchange`), pushed out at
    `ramming_pressure_advance_value` where `enable_change_pressure_when_wiping`
    asks (`SET_PRESSURE_ADVANCE`, `M572` or `M900` by the firmware, not
    set back by the tower, as there). After a ram the change pulls back
    `retract_length_toolchange` alone and with no wipe, and after any
    change the way off to the part tops that up to the filament's own
    (Extruder.cpp `retract`). On one nozzle with
    `enable_filament_ramming` (neither the U1's nor the Centauri Carbon's
    profiles, but many others') the old filament is rammed at the speeds of
    `filament_ramming_parameters`, a quarter of a second each, drawn up
    into the cooling tube, stamped and cooled there, and parked, and the
    new one is pushed down where it was before its rows begin
    (`toolchange_Unload`, `toolchange_Load`; `unload.rs`, `swap.rs`), with
    `high_current_on_filament_swap` and Prusa's MK4 with an MMU as there.
    On eleven Centauri Carbon plates made to ram (30 to 46 layers), every
    layer has the reference's swap moves and speeds and its tower lines, but
    for the gap in the wall: the reference guesses the side a ram ends on
    by counting its speeds, not by its length, and often opens the wall on
    the far side; here it is open where the ram ends. The line that leads
    into a ram goes at the ram's speed, there at the last one written. On
    other firmware than Klipper the reference's `G4 S0` (and a second
    `M907 E550`) at the end of each block, and everywhere its repeat of the
    pressure advance already set, are left out. The wall is left
    open for 2.5 mm where each new tool comes in, and the tool comes in
    that way (`wipe_tower_wall_gap`), lays 3 mm, is pulled back and irons
    the tower flat in a square spiral round where it is
    (`filament_tower_ironing_area`) before it lays its first row. Each
    row of a block goes down faster than the one before, from a third of
    the speed the tower is laid at (the first layer's, or
    `wipe_tower_max_purge_speed` held to the infill's) up to all of it
    (`toolchange_Wipe`); with `wipe_tower_stagger_toolchange_start` each
    change starts its rows somewhere else in its block, in turn (on
    Bambu's tower at the next of its block's four corners). The wall, the brim and
    the loops for a layer's time go at `inner_wall_speed`, what fills
    the tower at `sparse_infill_speed`, no faster than
    `wipe_tower_max_purge_speed`, each by the tool that lays it, where
    the reference takes one tool's for the whole tower.
    A change that purges onto another kind of material is a tower
    interface (`wipe_tower_interface_trigger`: every change, another
    material, or another family of materials; with bands judged by what
    lies under the purge), never on the first layer, and starts its rows
    unstaggered (`edge-tower`'s `interface.rs`; WipeTowerInterface.cpp,
    WipeTower2.cpp `plan_interfaces`, `interface_before_wipe`). With
    `wipe_tower_interface_temp` the nozzle is first taken to the
    filament's tower interface temperature and waited for (beside the
    tower with `wait_for_temp_on_wipe_tower`), and goes back to its own
    after the purge, or as it starts with
    `enable_tower_interface_cooldown_during_tower`; where that means
    heating up it is waited for before the part in both cases, where the
    reference does not wait in the second. With `wipe_tower_interface_run_in`
    and the gap in the wall the purge starts so many mm outside the tower,
    as far as every nozzle reaches, and is laid in through the gap, which
    is cut in the walls and brims of the three laid layers below as well;
    the tower is given that much more room, and no skirt or brim is laid
    there. With `wipe_tower_interface_extra_prime` 2 mm and the filament's
    own length more are pushed out first, and counted as used, where the
    reference leaves them out of its totals. On ten plates of two and
    three filaments, a U1's and a Centauri Carbon's with ribbed, square,
    cone and turned towers, with and without bands, sparse layers or the
    wait at the tower, all 233 interfaces have the reference's commands,
    temperatures and moves in its order, and the towers its filament to
    0.1 mm a tool. The
    tower's lines lay their own cross-section, no flow ratio applied, as
    the reference's tower writes them, at `initial_layer_acceleration` on
    the first layer and `prime_tower_acceleration` above it, or
    `default_acceleration` where that is 0. With `travel_acceleration` 0
    (the Centauri Carbon's profiles) the way off it is gone at what the
    part was laid at before it (GCode.cpp `append_tcr2`,
    `prev_print_accel`). A tower whose saved place no
    longer fits it is moved onto the bed as the reference's command line
    moves it (`estimate_wipe_tower_polygon`; by the first layer the
    project states, not one raised for its nozzle), and said in a note.
- Printer profiles: the machine's start, end and layer-change G-code and the
  filament's start and end G-code are expanded from their templates, with
  every filament-level retraction override applied
  (`filaments::RETRACTION_OVERRIDES`; a `nil` leaves the printer's value for
  that filament's own nozzle, where the reference takes the first nozzle's).
  On a printer with a nozzle for each filament every filament's end G-code
  is run at the end. What any filament asks for that is not done is noted,
  not the first's alone, and a test changes the second filament's value of
  each setting a filament has (`second_filament.rs`): the G-code or the
  notes must change, or the setting is on its list with the reason. For the Snapmaker U1 projects
  in the reference, the expanded start G-code is identical to the
  reference's on every line. A bare model exports with a printer's own
  G-code when `--machine`, `--process` and `--filament` name its presets.
  No shipped printer's template is refused, neither for its grammar nor
  for a variable: with their own default presets, 1,044 of the 1,048
  shipped machine presets slice a small box in one filament (the other
  four name a filament preset their vendor does not have), and 1,023 a
  plate in two (the Kobra X's own filament change: 30 of 31 the
  reference's to the line, the other but for one fan command; a CORE
  One's `M600`: all 31). Templates are told the presets' names, the
  model's (`input_filename_base`), the ground the bed's mesh is probed on
  (`adaptive_bed_mesh_min` and the like), the plastic each filament has
  laid (`extruded_weight`), where the nozzle is (`position`, `zhop`) and
  how far each filament is pulled back (`e_retracted`), and what one sets
  of the last three is gone on from. A variable that is not known where a
  template stands is refused with its name. `random()` gives the same
  numbers each time a print is sliced, where the reference's change with
  the clock, and `year` to `second` are the time in the file's first line,
  in UTC (so `SOURCE_DATE_EPOCH` sets them), not the computer's own.
- G-code set at layers (the layers slider's "Add Pause", "Add Custom
  G-code", "Add Custom Template" and "Change Filament", kept per plate in
  `Metadata/custom_gcode_per_layer.xml`): read, kept with the plate
  through edits, and written back in the reference's own layout, numbers
  at 17 digits as it writes them (the pressure advance pattern's file is
  written back to the byte). At the layer an item is set at (the layer
  whose top is nearest, the highest item where several are; ToolOrdering.cpp
  `assign_custom_gcodes`), after the layer change, the second layer's
  temperatures and before anything is printed, a pause writes
  `;PAUSE_PRINT` and the printer's `machine_pause_gcode`, a template
  `;CUSTOM_GCODE` and the printer's `template_custom_gcode`, both expanded
  with what the reference gives them (not the layer's own number or
  height, which a template is refused for naming, as there), and custom
  G-code `;CUSTOM_GCODE` and its text as it is (GCode.cpp
  `emit_custom_gcode_per_print_z`). A filament change, on a project of
  several filaments whose plate prints in one of them, prints every layer
  from it up in the filament named, with the tool change, temperatures
  and prime tower any change of filament has here (ToolOrdering.cpp's
  `extruder_override`); on a U1 and a Centauri Carbon the change comes at
  the reference's layer with the reference's `change_filament_gcode`.
  What the reference leaves out is left out and said in a note: a filament
  change on a plate of several filaments or a project of one, a colour
  change (the reference writes no `M600` and an empty `;CUSTOM_GCODE` in
  its place, which is not copied), an item below the
  first layer or beaten to a layer by a higher one; a pause on a printer
  with no pause G-code is written as the reference writes it and said.
  The time estimate stops the head at a pause, as the reference's does
  (`simulate_st_synchronize`); the pause itself takes no time a file can
  know. On a 20 mm cube with a pause, a custom line, a template and a
  filament change, on the U1 and on the Centauri Carbon, the lines written
  at each layer are the reference's; the reference's own files with them,
  timed here, come to its own time. Not as the reference: its G-code
  writer rewrites the feed rates inside a custom block (a `G1 F1800`
  already in force taken out, leaving an empty line); here custom G-code
  is written exactly as given. A Bambu Lab printer's file has Bambu
  Studio's tags (`; PAUSE_PRINTING`, `; CUSTOM_GCODE`), as it has for
  every part of the file (below).
- File layout: the G-code file is laid out as the reference lays its own
  out, because printers and their hosts read it by that layout: a header
  block, the line widths, the G-code between `EXECUTABLE_BLOCK` markers
  with progress (`M73`) at each layer, and on Bambu printers the filament
  changes left (`M73 E`) after each change, how evenly the layers take
  their time (`; layer time spread:`), what each of the project's filaments
  used and cost, in their order and 0.00 for one that prints nothing, every
  setting in a `CONFIG_BLOCK`, and totals with the time. The first line
  names OrcaSlicer and the reference's version, as the reference's does:
  the U1's host accepts files only from slicers on a fixed list. A setting
  the presets leave out takes the reference's default, both in what is
  printed and in the settings block, so a model sliced with named presets
  comes out as the same model in a project would. A print host's address and keys are left
  out of the settings. `SOURCE_DATE_EPOCH`
  fixes the date in the first line, for comparing two runs byte for byte.

**Changing filament on one nozzle, against the C++ slicer** (2026-11-12,
`edge-parity`, the reference's file read the same way). Before is the
engine as it was; after, this pass. Tower length is the prime tower's
path; flushed is the purge each file asks of the printer
(`M6211`/`M620.10 … L`, mm of filament per filament).

| project | tower m, reference / before / after | flushed mm, reference / after | temperatures at changes, before / after | time, reference / before / after |
| --- | --- | --- | --- | --- |
| `twotone` 2 filaments, Centauri Carbon (its own profile: the printer purges) | 15.39 / 15.72 / 15.72 | 284.4 + 521.4 / the same | `M109 S210 T1` at every change / `M104 S210` on the first layer only, as the reference | 23m 13s / 22m 29s / 22m 21s |
| the same, `purge_in_prime_tower` on | 29.76 / 15.72 / 30.23 | the same | as above | 26m 21s / 22m 29s / 25m 31s |
| cube grown to 2 filaments, Centauri Carbon | 34.27 / 35.10 / 35.10 | 710.9 + 1303.4 / the same | as above | 46m 56s / 45m 04s / 44m 39s |
| figurine, 4 filaments (3 used), Bambu Lab A1 | 296.37 / 313.04 / 313.61 | 30297.5 + 11422.0 + 7473.6 / the same (before: 29109.2 + 12688.8 + 8005.7) | 380 waits `M109 S220 Tn` / none; 380 `M104 T0 S220 N0` reheats, as the reference | 14h 45m / 15h 08m / 14h 41m |

The changes are now the reference's in number and order on all four
(the figurine had 380 against 381 and another order from the 190th on).
With the matrix changed in the "Flushing volumes" dialog (filament 1 to
2 doubled, the multiplier at 0.5) both slicers move together: `twotone`
with the tower purging, placed where it fits (`wipe_tower_y` 150),
29.76 → 73.77 m in the reference and 30.23 → 75.03 m here, 26m 04s →
41m 19s against 25m 12s → 40m 13s; the figurine's flush of filament 1
30297.5 → 14260.7 mm against → 14157.2, 14h 45m → 13h 16m against
14h 41m → 13h 06m (here 379 changes against 381: the order differs on
two layers). The gaps left then (rows and the way in, a one-nozzle
tower 2% too long, the totals, a tower that outgrew its place) are
closed in the next pass, below; the Bambu Lab tower (WipeTower.cpp),
then laid out as WipeTower2's and 6% longer, is its own since (below).

**The prime tower against the C++ slicer** (2026-11-12, `edge-parity`;
both files timed here, each the way its printer plans it). Before is
`main` at a6d0c69, after is this pass. Tower length and extrusion are
the tower's lines; tower time is what its moves take, the way in
included. The U1 fixtures are made with `tools/make_fixture.py` from
`mcbrim_test.3mf`'s settings (`halves`, `inset` with their second part in
filament 2; `twotone` again with the stagger on, and with every filament
rammed).

| project | tower m, ref / before / after | tower E mm, ref / before / after | tower time s, ref / before / after | print, ref / before / after |
| --- | --- | --- | --- | --- |
| lettered plate 1, U1 | 25.89 / 25.89 / 25.89 | 983.9 / 964.2 / 983.9 | 539 / 417 / 516 | 1h07m42 / 1h02m22 / 1h04m00 |
| lettered plate 2, U1 | 39.87 / 39.87 / 39.87 | 1515.5 / 1485.2 / 1515.5 | 892 / 646 / 840 | 43m38 / 41m03 / 44m17 |
| lettered plate 3, U1 | 39.87 / 39.87 / 39.87 | 1515.5 / 1485.2 / 1515.5 | 898 / 653 / 847 | 43m43 / 41m10 / 44m24 |
| `twotone`, U1 | 19.74 / 19.74 / 19.74 | 750.2 / 735.1 / 750.1 | 384 / 304 / 362 | 13m46 / 12m45 / 13m44 |
| `halves`, U1 | 41.84 / 41.84 / 41.84 | 1590.3 / 1558.3 / 1590.1 | 818 / 614 / 759 | 23m30 / 20m49 / 23m14 |
| `inset`, U1 | 35.23 / 35.23 / 35.23 | 1338.9 / 1312.0 / 1338.8 | 687 / 522 / 641 | 21m51 / 19m48 / 21m47 |
| `twotone`, U1, staggered | 19.71 / 19.74 / 19.71 | 749.1 / 735.1 / 749.0 | 395 / 304 / 368 | 13m57 / 12m45 / 13m51 |
| `twotone`, U1, rammed | 18.65 / 18.65 / 18.65 | 772.7 / 757.1 / 772.6 | 374 / 323 / 381 | 13m49 / 12m50 / 13m48 |
| `twotone`, Centauri Carbon | 15.39 / 15.72 / 15.39 | 584.8 / 567.8 / 584.8 | 293 / 234 / 286 | 23m25 / 22m21 / 23m13 |
| the same, purging in the tower | 29.76 / 30.23 / 29.76 | 1131.0 / 1092.3 / 1130.9 | 481 / 422 / 480 | 26m15 / 25m12 / 26m10 |
| cube grown to 2 filaments, CC | 34.27 / 35.10 / 34.27 | 1302.5 / 1268.0 / 1302.4 | 647 / 506 / 635 | 47m10 / 44m39 / 46m47 |
| figurine, Bambu Lab A1 | 296.37 / 313.61 / 313.61 | 11307.2 / 11680.8 / 11919.2 | 5194 / 4810 / 5721 | 14h43m / 14h41m / 14h56m |

Where the tower's time went, in order of size: the ironing as a nozzle
comes in through the gap (about 2.2 s a change: 58 s of lettered plate
1's 122 s, 102 s of plate 2's 246 s), the rows at the reference's rising
speeds (a third, three eighths, eleven twenty-fourths, seven eighths of
the speed, then 50 mm/min a row more: 41 s and 92 s), the one-nozzle ramming width
(the Centauri Carbon's tower a line wider and 2% longer), the flow ratio
the tower's lines were laid with (2% of the U1's tower plastic, 5% of
the Centauri Carbon's), and the staggered start where it is asked for.
On the three lettered plates nothing but the tower moves: every other
feature's lines are the same, line for line; travel grows 0.8 to 1.4 m
(the ironing and the way in), and the totals at the end of the file
with the tower's plastic. What is left of the time between the files on
those plates is outside the tower. The figurine's tower is now 10% slower
than the reference's: its rows are at Bambu Lab's speeds, but on
WipeTower2's layout, which is 6% longer (WipeTower.cpp lays a block a
filament, by each filament's `filament_prime_volume` and adhesion
category, with a perimeter round each, its rows into the wall by
`wipe_tower_wall_infill_overlap` and spaced by `prime_tower_infill_gap`,
first-layer rows 15% fuller and rows over the open part of the layer
below laid as a thick bridge; not ported, and said in a note).

The file's filament totals now count what the printer's own G-code
flushes, as the reference's do: the Centauri Carbon's `M6211` purges
and Bambu Lab's flush between `; FLUSH_START` and `; FLUSH_END`, and
what the templates draw while they move, a start G-code's purge line.
A flush is first what the filament put away left in the nozzle
(`nozzle_volume`), then the new one's. Three filaments on 4 mm blocks,
mm used: Centauri Carbon 4164.96, 3056.83, 6037.92 there and 4164.98,
3056.85, 6037.89 here; X1C 2203.10, 1622.45, 3032.47 and 2203.00,
1622.34, 3032.36; U1 482.53, 639.72, 851.19 and 482.52, 639.70, 851.13.
One filament: 494.73 / 494.74, 370.51 / 370.40 and 279.08 / 279.08. On
two nozzles (H2D, H2C) the reference books what was left in the nozzle to
the filament printed last, which is in the other nozzle; here it is the
one the nozzle held (four filaments on an H2D: 2264.40, 1874.46, 2479.63,
1748.94 there, 2318.35, 1874.36, 2425.47, 1748.84 here, 130 mm³ of
filament 1 being filament 3's there). The twotone cube purging in the tower with one
flush doubled and the multiplier at 0.5 was refused as off the bed; the
tower is now moved from 15 x 220 to 15 x 192.194, as there, and is the
reference's length (73.77 m). A tower that comes out larger than its
estimate and hangs over the bed for it is moved once more, now that its
size is known (four filaments in a picture on an FLSun T1: 60 x 56 mm
reckoned, 60 x 113 laid); the reference refuses such a plate ("Prime
Tower is partially outside the printable area"), and so does this where
no free place is left. Still not done: the tower turned end for end on
alternate layers.

**The prime tower turned end for end** (2026-11-18, Snapmaker U1 and
Elegoo Centauri Carbon, WipeTower2's tower). The tower is turned end for
end about its middle on every other layer, the first layer turned, as
the reference turns it (WipeTower2.cpp `generate`,
`m_internal_rotation`): blocks, rams, gaps and the way in through them,
fill, wall and brim. The nozzle comes in through a gap to a point a line
and a half inside it, and a ram starts from its block's corner, as
there (`gap_entry`, `toolchange_Unload`). The tower's points are worked
out as the reference writes them, in single precision and to the
micrometre in the tower's own frame before it is moved to its place
(`WipeTowerWriter2::rotate`, GCode.cpp `post_process_wipe_tower_moves`).
Against the pinned reference (`work/tower/tower_cmp.py`): every purge
starts within 0.01 mm on all thirteen U1 and Centauri Carbon inputs
(was the even layers only); the tower lines the same to 5 µm are
99.0-100% of the reference's (60-96% before), and every line of the
reference's is laid here to 3 µm, whole or as part of a longer line of
ours where the reference's rib wall carries a vertex more.

**Objects labelled for cancelling** (2026-11-13). Each copy on the plate
is labelled in the file so a printer can cancel it while printing, as the
reference labels them (GCode.cpp `process_layer`, `set_object_info`;
`edge-gcode`'s `labels.rs`): on a Bambu Lab printer always (the reference
turns it on there whatever `exclude_object` says), with `M624` and the
copy's bit in base 64, `M625`, the comments naming its number and the
numbers in the header (`; model label id:`), and the sliced file's
`label_object_enabled` true; elsewhere where `exclude_object` is on, as
the firmware takes it: Klipper's `EXCLUDE_OBJECT_DEFINE` (name, middle and
outline, the convex hull thinned by `exclude_object_tolerance` and rounded
to 0.1 mm), `_START` and `_END`; Marlin's `M486 S<n>`, `M486 A<name>`,
`M486 S-1`; RepRapFirmware's `M486 S<n> A"<name>"`. Copies are named
`<object>_id_<n>_copy_<m>`, numbered object by object in the project's
order; a Bambu Lab printer knows them by the sliced file's `identify_id`.
With labels on, each copy's brim (one it shares with another is printed
first, belonging to none), support, walls and fill are printed between its
start and stop, copy after copy; the skirt and the prime tower belong to
none. The start is written with the copy's first travel, after the
retraction; the stop with the next travel, at the layer change, or before
a tool change. The travel on to another copy is wiped and lifted as any
other, also where a filament's turn on the layer is laid in two parts
(since 2026-12-26; until then such a one was gone at the layer's own
height, on Bambu Lab printers: 24 of the ways on one H2D plate). The `; printing object` and `; stop printing object`
comments (`gcode_label_objects`) are written whenever that setting is on,
labels or not, as the reference writes them (GCode.cpp `process_layer`);
with them on and labels off the copies are printed copy after copy all the
same (2026-11-16). Where a tool is changed in place (the U1) the stop
comes before the change, so a printer skipping that copy does not skip
the retraction, wipe and lift before it, as in the reference since
aceRage/EdgeSlicer#1041 (GCode.cpp `append_tcr2`; before it, the stop
came after the change G-code). The
copies on a layer come in the reference's order (2026-11-16,
`chain_points.rs`): their middles chained as ShortestPath.cpp
`chain_print_object_instances` chains them, its k-d tree and heap ported
for the ties and, with no prime tower, for which end the chain starts
from. The middles are the project's to the unit (since 2026-12-27; those of
the boxes, a unit or so off for a turned object, now and then turned the
order round). And the copies a tool prints on a layer with a prime tower are
chained from the tower, as the reference does since
aceRage/EdgeSlicer#1041 (GCode.cpp `process_layer`, `wt_pos` scaled and
with the plate's origin; before it, the chain started from the first
plate's corner). With labels off
(`exclude_object` off, not a Bambu Lab printer) and `gcode_label_objects`
off, nothing changes.
A support line is its own object's, wherever it lies (2026-12-24). Before,
whose it was was told from its first point: a ball's support that began
nearer to the block beside it was written under the block's label, so that
whoever skipped the block lost it, and the block's brim was laid in the
filament that lays that support. Walls and fill go by the outline they lie
in, or else by the nearest outline.

A Bambu Lab printer skips a copy by dropping its blocks, `M624` to `M625`,
whole. What a block changes for the copies after it is therefore put right
outside it (2026-12-23, as the reference does since 827e151b7e;
`edge-engine`'s `tests/skipped_copies.rs` runs the finished file with each
copy skipped from several of its blocks on, and every line laid of the
others is that of the whole print):

- With several filaments (GCodeWriter.cpp `set_neutral_object_blocks`,
  there only without a prime tower) a block leaves the filament pulled back as
  far as it found it, and the travel after it names the height. By layer
  every change of filament is outside the blocks; printed one after
  another, a copy's own changes are in its blocks, but for those of the last
  layer with one, which the next copy counts on, so skipping a copy skips
  its flushing too. Before, every change was outside, and each skipped
  block could leave the filament further back than the next copy takes it
  for: by up to 6.4 mm over the five layers of the test plates, and 10 mm
  printed one after another. On 57
  plates (three small blocks in one to three filaments on an X1 Carbon)
  both files come through every skip whole, with as many blocks and as
  many changes in them.
- A fan that a block leaves at another speed is set again before the next
  copy, or before what is laid outside the blocks (`block_fans.rs`,
  ObjectBlockFans.hpp).
- On two nozzles, a heating of the idle one that falls into a block is
  written again after it (`pre_heating.rs`). Printed one after another, the
  coolings that go with a skipped copy's own changes are skipped with them,
  so the idle nozzle may stay warm, as there.

Not as the reference: a block starts pulled back also where no travel did
that, as before the print's first line; a retraction between two blocks
that has nothing left to pull back does not wipe and pull 0.1 to 0.3 mm
more; and the head goes up before it goes across to the next copy, not on
the way. And blocks beside a prime tower are kept neutral as well: what a
change pulls back beyond a travel's retraction follows the block, and
before a visit without a change the retraction is in it, as there. The
reference leaves the filament pulled back 0.4 to 0.8 mm less far than it
found it by each block before a change on one nozzle size (15 to 18 a
plate on ten plates); here none of 959 blocks on 12 plates does.

On two nozzles, printed one after another with no tower (2026-12-23): the
change that first takes up a filament goes outside the blocks as well, and
all of a copy's do where its filaments are not pulled back alike for a
change (`retract_length_toolchange`). Not as the reference, which reckons
with one nozzle: a copy skipped from its first block on leaves the other
nozzle 2 mm further on than the next copy takes it for, and with lengths of
2 and 3 mm four of the skips of three blocks leave one 1 to 3 mm off. The
cost is a change or more that a skipped copy still makes.

**Every filament loaded on the first layer** (`preload_all_filaments`, off in
the shipped profiles): on the printers that group filaments onto nozzles (H2S,
P2S, H2D, H2C, X2D) those the first layer does not print are purged into the
tower ahead of its own, extruder by extruder (ToolOrdering.cpp
`apply_preload_all_filaments`).

**A prime tower with its sparse layers combined**
(`wipe_tower_sparse_layers_combination`, off in the shipped profiles): on
the Type2 tower and Bambu Lab's a run of layers without a tool change is laid
by the last of them, as high as the run, up to the `max_layer_height` of the
nozzle in hand;
the tower's first layer and those with a change stay as they are, and each
line's height is said (`;HEIGHT:`). Not with a smooth timelapse, nor where
sparse layers are left out, as there. On six plates of 79 and 98 layers (U1
and Centauri Carbon, 0.1 and 0.08 mm, ribbed and plain walls, with and
without material blocks and ramming) the same layers are laid at the same
heights with the reference's lines; the few lines that differ on three of
them (a straight wall written as two halves, a speed after a wait) differ
the same way without the setting.

**A prime tower without sparse layers** (`wipe_tower_no_sparse_layers`,
2026-11-12). Both towers leave out the layers with no tool change and
stand only as tall as the layers they lay, each layer's top the sum of
the layers laid below (WipeTower.cpp `compute_compacted_wipe_tower_z`);
a smooth timelapse keeps every layer. Bambu's tower (WipeTower.cpp)
starts on the first layer with a change, which is solid and has the full
brim; the other (WipeTower2.cpp) keeps the print's first layer as its
own, laid or not, and lays its lines and frame at the first layer's
speed while no more than one change has been made, as there. The writer
takes the nozzle over the tower at the layer's height, straight down to
the tower's layer, back up before the change G-code and down after it,
and straight up before it leaves for the part (GCode.cpp `append_tcr`,
`append_tcr2`); a test checks that no move made below the layer crosses
the part. A plate where the toolhead would then meet what is printed is
refused with the reference's words, before slicing from the tower's
estimated size and each object's height, and after from what the tower
lays and how far each object rises above it (Print.cpp
`compacted_wipe_tower_clearance_valid`,
`validate_compacted_wipe_tower_clearance`): the nozzle's cone, the head's
radius, the rod in the tower's band across the bed and the lid.
`edge-parity` now reports how many layers each file lays the tower on,
how tall it stands and each layer's height. On `bands` (a post with two
bands of a second filament, `tools/make_fixture.py`) on a U1, a P1S and
a Voron 2.4 of one nozzle: the tower on 4 / 4 layers, up to 0.800 / 0.800
mm, each layer at the same height as the reference's; with the setting
off nothing changes. The U1 refused with the tower at x 222 and accepted
at 226, as the reference. The brim's chamfer steps a loop for each
layer of the tower laid, not for each of the print's layers; Bambu's
tower keeps its first laid layer solid; a row's or a ram's layer below
is the tower's layer laid last; and the spiral the clearance allows for
takes `travel_slope` in degrees, which makes the check 2.3 mm stricter
on a U1: all as in the reference since aceRage/EdgeSlicer#1019 and
#1020 (WipeTower.cpp `plan_layer_is_laid`, Print.cpp `deg2rad`; before
them, plain mistakes there, and the reference accepted the tower at
x 224 and 225).

**A prime tower for each object** (`prime_tower_per_object`, 2026-12-24;
`crates/edge-engine/src/object_towers.rs`, Print.cpp `plan_object_towers`).
Printed one after another, each object that changes filament gets a small
tower of its own beside it, at most four to a plate, printed with that
object: to the right, left, behind or in front, as far from the others as
there is room, or where it was dragged to (`prime_tower_offset_x`, `_y`);
`object_prime_tower` turns it off for one object. Object and tower count as
one for the clearance between objects and for their order; brims and skirts
go round both. Arranging, by the button or the command line, places an
object and its tower as one piece (ModelArrange.cpp
`reserve_object_prime_tower`), as the reference does to 0.03 mm; "Fill bed
with copies" keeps no room for towers, there or here. Where one has no room the reference's words say so. On the
U1, Centauri Carbon, X1C and H2D (100 plates: two to six objects, brims,
rafts, supports, heights to 60 mm, dragged and opted out) the towers stand
where the reference's do to 0.01 mm and take its plastic to 0.1 %, where the
filaments are changed in the same order (they are but where they differ
without the towers too). Not as the reference: a tower that would stand in its
own object's supports or raft, or whose skirt would leave the bed, is
placed clear of that; with `wipe_tower_no_sparse_layers` every layer is
laid, as the head would go down beside the finished object; and the check
for crossing paths takes the towers in.
In the app Prepare draws each tower where it is planned
(`planned_towers.rs`, the call `object_towers`), red where one was dragged
to and has no room; it moves along with its object. Dropped elsewhere, its
offset is kept on the object (`tower_move`), and its menu's "Reset
Position" gives it back to the plan, which the reference has only undo for.

**The way to the prime tower, and the retractions round it** (2026-11-13,
`edge-parity`). The reference's own tower (WipeTower2) lays its frame,
fill, wall and brim with moves of its own: straight, without pulling the
filament back or lifting, at the speed in force, each closed line from
its corner nearest the nozzle, the wall as one with the filament pulled
back only across each gap in it (WipeTower2.cpp `finish_layer`,
`generate_path`); this engine went from line to line as for any travel,
with a retraction and a lift each time, and now goes as the tower does.
The way to the tower goes round the box of its first layer, grown by
2 mm, to the gap in its wall (GCode.cpp `generate_path_to_wipe_tower`,
`travel_to_tower_gap`), for a tool changed in place, a tool going over
the tower to be changed, and onto the tower on a layer with no change;
Bambu's tower, whose nozzle the reference takes in straight, is not
routed. Not as the reference, on purpose: it goes in level with where the
block starts, not through the gap, so it crosses the printed wall beside
the gap (0.8 mm off it on `splitbands`' layer 15), and it takes the
shorter way round by the sum of the squares of the stretches; here it
goes in through the gap, the shorter way by length. A tool changed in
place keeps the height its change G-code left it at until it is over the
block (aceRage/EdgeSlicer#1109). A tool changed over
the tower (`tool_change_on_wipe_tower`, the first change on a layer, one
nozzle, a rammed filament) is changed where the reference changes it, in
the corner of the space its block cleans and at the layer's height, the
filament pushed back first (`append_tcr2`): it was changed 0.5 mm away,
at the first row's start, and 0.4 mm up, still lifted. The change's
retraction is one, the wipe within it, as there (it was a travel's and
then the rest), and with one nozzle it carries on to the filament taken
up (Extruder.cpp `m_share_retracted`). The next tool's preheat is placed
as the reference's post-processor places it, the cooldown of a tool
wanted again within `preheat_time` taken out (`; removed M104`), and the
fans after a change are the layer's (they were the layer below's: on a
P1S's second layer a change turned the part fan off for the rest of it).
Fixtures: `splitbands` (`tools/make_fixture.py`, mcbrim_test.3mf's U1
settings, ramming off) with `wipe_tower_no_sparse_layers` (ns) and
`tool_change_on_wipe_tower` (on) each 0 and 1; mcbrim_test.3mf plates 1
to 3; the P1S and A1 `twotone`. Retractions, travel to the tower (from
the part, the change included) and back, in m, and the print's time as
each file gives it, reference / `main` / now:

| project | retractions | to the tower, m | back, m | time | template lines differing, `main` / now |
| --- | --- | --- | --- | --- | --- |
| `splitbands`, ns0 on0 | 239 / 390 / 235 | 9.0 / 7.2 / 7.6 | 7.5 / 7.7 / 7.9 | 17m59 / 15m54 / 15m42 | 803 / 756 |
| `splitbands`, ns0 on1 | 248 / 400 / 244 | 9.0 / 7.2 / 7.6 | 7.5 / 7.7 / 7.9 | 18m00 / 15m54 / 15m43 | 709 / 670 |
| `splitbands`, ns1 on0 | 236 / 218 / 208 | 2.1 / 2.0 / 2.3 | 1.7 / 1.7 / 1.7 | 14m47 / 15m13 / 15m14 | 523 / 513 |
| `splitbands`, ns1 on1 | 245 / 228 / 218 | 2.1 / 2.0 / 2.3 | 1.7 / 1.7 / 1.7 | 14m48 / 15m13 / 15m15 | 439 / 429 |
| mcbrim_test plate 1 | 2188 / 2120 / 2081 | 4.6 / 5.0 / 5.8 | 2.6 / 2.6 / 2.6 | 1h05m01 / 1h06m59 / 1h06m59 | 8768 / 8791 |
| mcbrim_test plate 2 | 848 / 986 / 947 | 7.6 / 6.9 / 8.7 | 5.6 / 4.8 / 4.7 | 42m32 / 44m12 / 44m21 | 3396 / 3271 |
| mcbrim_test plate 3 | 846 / 987 / 948 | 7.8 / 8.6 / 10.3 | 8.3 / 6.4 / 6.2 | 42m37 / 44m19 / 44m27 | 3440 / 3317 |
| `twotone`, P1S | 185 / 206 / 185 | 27.7 / 27.7 / 27.7 | 2.8 / 2.8 / 2.8 | 50m47 / 50m21 / 50m20 | 292 / 143 |
| `twotone`, A1 | 227 / 228 / 227 | 23.1 / 23.1 / 23.1 | 2.8 / 2.9 / 2.9 | 52m02 / 51m42 / 51m42 | 679 / 572 |

By kind of move the retractions on the tower are now the reference's
(`splitbands` ns0: 20 / 175 before / 24 there, the 4 left being gaps
crossed there where the wall is begun elsewhere here; mcbrim plates
56 / 56 and 100 / 100), as are those to it, from it, between islands of
`splitbands` and round a change. What is left: on `splitbands` with no
sparse layers the reference's 27 more are its old descent over the
part, each with a retraction and a push back (not copied, and gone
from the reference since aceRage/EdgeSlicer#1020); on the mcbrim plates the rest is between the part's own
lines (gap fill, bottom surface, supports: 1949 here, 2056 there on
plate 1; 725 / 626 on plate 2), not near the tower, so plate 1's total
is further from the reference's though every kind of move at the tower
is nearer. The tower's lines are still laid nearest first, not in the
reference's order, and the tower is not turned end for end on alternate
layers as the reference's is (WipeTower2.cpp `m_internal_rotation`), so
on every other layer the nozzle comes in on the other side; with that,
the way round and the travel to the tower differ in length (longer here
on the mcbrim plates). The print times differ outside the tower (walls
and fill at other speeds); the reference's own files timed here are as
before (18m00, 14m48, 1h05m02, 42m32, 42m38, 51m21, 52m31), so the
P1S's 34 s and the A1's 29 s over the reference's own figure (about
1.5 s a change) are still not found.

**Bambu Lab's prime tower against the C++ slicer** (2026-11-12,
`edge-parity`; both files timed here, each the way its printer plans
it). Before is `main` at 76a7430, which laid every tower as WipeTower2's;
after is the Type1 tower (WipeTower.cpp). The A1 fixtures are made with
`tools/make_fixture.py` from the figurine's settings: `twotone`, and a
four-block `fourtone` (filaments 1 to 4, 8, 6, 4 and 10 mm tall), once
with its ribbed wall and once with a plain one; the U1's `twotone` is
set to `wipe_tower_type` `type1`. Tower length and plastic are the
tower's lines; tower time is what its moves take, the way in
included, which the reference counts from the end of the change G-code
and this engine from the tower's first line, so the two differ there by
the move from the printer's purge to the tower. Straight lines the same
is how many of the reference's straight tower lines this file has too,
end for end, at the same feed rate and plastic a millimetre.

| project | tower m, ref / before / after | tower E mm, ref / before / after | tower s, ref / before / after | print, ref / before / after | straight lines the same |
| --- | --- | --- | --- | --- | --- |
| figurine, A1, 380 changes | 296.37 / 313.61 / 296.26 | 11307.2 / 11919.2 / 11307.6 | 5194 / 5721 / 5056 | 14h43m27 / 14h56m10 / 14h39m33 | 19434 of 20138 |
| `twotone`, A1 | 13.97 / 15.46 / 13.96 | 541.1 / 587.5 / 541.1 | 244 / 286 / 236 | 44m03 / 44m27 / 43m17 | 1190 of 1222 |
| `fourtone`, A1 | 54.40 / 58.51 / 54.38 | 2082.6 / 2223.6 / 2082.5 | 1057 / 1116 / 989 | 2h57m28 / 2h57m09 / 2h54m12 | 3257 of 3371 |
| `fourtone`, A1, plain wall | 54.64 / 58.51 / 54.64 | 2085.4 / 2223.6 / 2085.4 | 1198 / 1116 / 1025 | 2h59m49 / 2h57m09 / 2h54m40 | 2714 of 2920 |
| `twotone`, U1 set to Type1 | 15.69 / 19.74 / 15.69 | 599.4 / 750.1 / 599.4 | 322 / 340 / 304 | 12m44 / 13m21 / 12m45 | 3448 of 4024 |

The rows, frames and lines across the open depth are the reference's
line for line on every layer of all five; the tower stands where the
reference's does (the four-filament A1 cube's moved from 15 x 220 to
15 x 217.415, as there) and takes its ground to the hundredth. What
differs: the wall's arcs on the A1 (fitted here from the corner the
nozzle starts at, there from the outline's own first corner, so the
same wall is cut into arcs a little differently; the brim's arcs bulge
a few hundredths further out there), a few thinned wall corners on the
U1 (the outline's first corner is not the same one in the two clipping
libraries), the plain wall laid at its speed, 90 mm/s, where the
reference's goes at the 30 mm/s the change G-code leaves in force (most
of the plain-wall cube's 173 s), and the figurine's first layer, where
the tower was laid at the first layer's acceleration until travel there
took `initial_layer_travel_acceleration` (6000 mm/s² on the A1). Taken
layer by layer, the time on the tower's own lines and the travel round
it agree to the second; the rest of the tower times above is the move in.
What is left of the whole print's time is in the change G-code: the
reference's A1 change pulls the filament back 18 mm before the cut and
pushes it on again (`M620.11 S1 ... E-18`, its filament's
`filament_long_retractions_when_cut`), which this engine's left out
(`M620.11 S0`), about 2 s a change; done since (below). Slicing is no slower: the G-code
stage of the figurine 0.94 to 1.23 s before, 1.10 to 1.19 s after, on a
busy machine, and the lettered plates' within the same spread.

**Bambu Lab's printers: the file and its templates** (2026-11-12,
`edge-parity`'s template check). A printer whose `printer_model` (or,
failing that, preset name) starts "Bambu Lab" gets its file in Bambu
Studio's form, as the reference writes it (GCode.cpp `_do_export`,
GCodeProcessor.cpp `Reserved_Tags`): the tags its firmware and Bambu
Handy read (`; FEATURE:`, `; CHANGE_LAYER`, `; Z_HEIGHT:`,
`; LAYER_HEIGHT:`, `; LINE_WIDTH:`, `; WIPE_START`, `; PAUSE_PRINTING`),
the time in the header (`; model printing time: …; total estimated time:
…`), the settings at the top, the spaghetti detector opened before the
first layer and closed after the last (`M981`), power-loss recovery from
the second layer (`M1003`, and Marlin 2's `M413` elsewhere, by
`enable_power_loss_recovery`), the first layer's scan where asked
(`scan_first_layer`, `M976`), a tool change on the tower framed as the
tower writes it (`; CP TOOLCHANGE START`, the material, `M220 S100`,
`; WIPE_TOWER_START` / `_END`, the filament's end G-code before the
filament is pulled back). On the other tower a change of filament puts the
speed override set on the printer's screen aside and takes it up again
after (`M220 B`, `M220 S100`, `M220 R`), so that ram and purge go at their
own speeds, on Marlin printers and Snapmaker's U1, which can. Elsewhere the
override is left alone, on both towers. Every Marlin or RepRapFirmware printer is told
its limits before the start G-code (`M201`, `M203`, `M204`, `M205`,
`emit_machine_limits_to_gcode`). Accelerations are said in the firmware's
own words (GCodeWriter.cpp `set_acceleration_internal`; 2026-11-16):
Klipper's `SET_VELOCITY_LIMIT ACCEL=`; on Marlin 2 and RepRapFirmware
`M204 P` for printing and `M204 T` for travel, on Repetier `M201 X Y` and
`M202 X Y`, each kept track of apart; elsewhere one `M204 S`. Printing is
held to `machine_max_acceleration_extruding` on Marlin, Marlin 2,
RepRapFirmware and Klipper (on Klipper also to the x and y limits), travel
to `machine_max_acceleration_travel` on Marlin 2 and RepRapFirmware and to
the printing limit on Klipper. The exhaust fan (`M106 P3`) is run as the
print's filaments ask (`activate_air_filtration`, with
`activate_air_filtration_during_print` / `_on_completion`): at the highest
`during_print_exhaust_fan_speed` they ask after the start G-code, at the
highest `complete_print_exhaust_fan_speed` after the end G-code, as the
reference does (GCode.cpp `_do_export`; 2026-11-16); like the reference it
does not ask the printer's `support_air_filtration` there, which the
printer's own templates read. A layer
with nothing to lay is not counted among the print's. Positions are taken back by `extruder_offset` (0x2 on the P1 and X1). The
timelapse G-code (`time_lapse_gcode`, dropped before) goes where the
reference puts it: as the layer starts, or on a bed-slinger such as the A1
before the first tower work of the layer, else once the first island with
fill has its walls, else at the layer's end, the filament pulled back
first and the nozzle put back at its height after, its moves counted in
the layer's time for cooling. Templates are given what Bambu's read:
`first_layer_center_no_wipe_tower`, `in_head_wrap_detect_zone`,
`min_vitrification_temperature`, `is_extruder_used`,
`travel_point_1_x` to `_3_y` (the way past the objects to the cutter,
`get_path_of_change_filament`), `first_layer_print_min`/`_size` from the
reference's first-layer hull (the skirt's, out to its last loop even with
no loops, the islands, the brim, the tower), `toolchange_count` counting
the first tool taken up, each filament's own retraction laid over the
printer's (`filament_long_retractions_when_cut` and the rest, so the A1
and X1 now pull the filament back before the cut, `M620.11 S1 … E-18`),
a list of choices as its number (`z_hop_types[…] == 0`), a point in
braces with a comma (`{extruder_offset[1]}`: `[25, 0]`), and every
number as a C++ stream writes it (six significant digits: `F523.843`).
The print modes of the Sovol M1D (`print_mode`, `print_mode_tool`; PrintMode.cpp,
`crates/edge-config/src/print_mode.rs`) are followed: Single prints everything
with one tool, Copy and Mirror with the left head while the right one, in the
slot named, lays the same beside it. Everything is in the one filament, with
no prime tower; both heads are heated, each for what its slot holds, and the
right one's part fan is told each speed the left one's is. On ten plates
(supports, brims, paint, two filaments, 0.4 + 0.6 mm nozzles) the plastic is
the reference's, 845.51 mm for 845.70 on two blocks, but for how tree supports
differ anyway; so are the lines that take up the tool, heat and cool. The
copy's part of the bed (`print_mode_copy_exclude_area`, `_mirror_`) is kept
clear: an object too near it is refused, a skirt or brim is cut off at its
edge, and at the edge of what its head reaches in every mode (the right one
starts at 60 mm), with a notice. Unlike the reference every other move is
held to it as well, and a printer that names no such part is refused in
these modes, as is a calibration. The desktop app marks that part on the bed
and arranges beside it; it has no choice of the mode yet and follows the
project's.
A Bambu Lab printer of two nozzles is sliced on the H2D (the filament
grouping, `crates/edge-group`, and Bambu's tower on two nozzles), and on
the H2C, whose right extruder has a rack of six hotends: changes between
rack hotends, racks set by hand (the project's
`extruder_rack_nozzle_override` over the printer's
`extruder_rack_nozzle_diameter` over the machine's own) and filaments
pinned to a rack size or slot (`crates/edge-engine/src/rack.rs`); a
rack may hold Standard and High Flow nozzles together
(`0.4,0.4:high_flow`, or a "Hybrid" extruder's counts), and each filament
prints with the process and filament values of the nozzle it lands on or is
kept to (`filament_volume_map`), where the reference goes by the
extruder's flow whatever the place holds, on purpose. A nozzle of a kind the
printer's presets have no values for (a TPU High Flow one on an H2C) may be
in the rack and prints nothing, where the reference prints from it at
Standard values. A nozzle for 2.85 mm
filament (`0.4:tpu285`, the H3C's eighth place) takes that alone. Filaments set to a rack nozzle of another
size than the extruder's print with the process for that size, on an H3C or
P3C as on the H2C, and one plate may print from several: each filament with
the widths, speeds and slabs of its nozzle and, on the H3C and P3C, a prime
tower in slabs too, its lines 0.8 mm wide (0.4 mm for a 0.2 mm nozzle). The
reference's warnings come with it: that nobody knows what the firmware makes
of it and, on the H2C, that its firmware refuses such a change during a
print. On 81 plates of the three printers (2 to 5 filaments; 0.4 mm with
0.2, 0.6 and 0.8 mm; by hand and automatic, with tower and without, paint,
parts, supports, object by object) the filament is the reference's to 0.05 %
(0.5 % where paint splits an object, whose walls along a colour border run
a little differently, as with one size), and so
are the width and height of each tool's lines and the time of each layer
(0.3 s; 1.5 s with paint). Where the H2C's two sides have nozzles of
different sizes or processes, an automatic filament map is made before
the walls are laid, as on the H2D (below), with the rack pins as limits;
where a pin could go to either side, a map with one nozzle size on the rack
is taken if there is one, and two sizes there are printed with the warning.
The H3C and P3C have one extruder,
each hotend of whose rack keeps its filament and counts as an extruder
(`Settings::hotends_as_extruders`): only a hotend that has to take another
filament is flushed, one put away rams nothing and may cool on its way over
the tower (`filament_idle_travel_cooling_enabled`), the end of a purge is
slowed (`crates/edge-tower/src/type1/tail.rs`) and a change takes
the time of the swap. On 34 plates of theirs (every nozzle size, 2 to 14
filaments, with and without tower and side scrape) the changes, their order,
the filament by kind of line and tool (0.1 mm; a tree support 0.6 %) and the
commands of every change are the reference's, but that it changes to the
first filament again after the prime line. An idle hotend cools in the
rack (`hotend_cooling_rate_on_rack`, no colder than
`min_temperature_when_ec`) and is heated ahead of its filament's next turn
(`crates/edge-gcode/src/pre_heating/hotends.rs`): the lines are the
reference's within 1 °C (3 °C with ten filaments) on 38 plates, but for a
heating at the end of a part, which on three falls on the other side of the
part's end. A hotend cooled for its ramming that has no time left is heated
at once, where the reference writes no heating. Printing
object by object the filaments are grouped over the layers of each object
in turn, and 2.85 mm filament goes on the rack's TPU285 nozzle; a rack
without one is refused, where the reference prints it from a 1.75 mm
nozzle on a P3C. On the H2D: the idle nozzle is cooled after
its use and heated back in time for its next (`enable_pre_heating`,
`crates/edge-gcode/src/pre_heating.rs`, the reference's
PreCoolingInjector, placed by the file's time: planned for the
reference's own file, 117 of its 119 lines come out the same, one 1 °C
off (41.9995 °C of cooling for 42) and one a move later; between the two
files, 1 °C in 2 to 9 of 34 to 47 coolings on four plates, some of it as
the reference lifts by `z_hop` once more after each change and so cools
for 0.05 s longer); copies printed one after
another take the plate's own `filament_map` (GCode.cpp `_do_export`,
`group_by_plate_map`), and that map, like one set by hand, is refused
where it gives a part to a nozzle that cannot reach it (Print.cpp
`extruder_reach_error`); on an automatic map a filament is kept off the
nozzle that does not reach something it lays, or does not print that high
(`crates/edge-engine/src/reach.rs`; Print.cpp `process`, PrintObject.cpp
`detect_extruder_geometric_unprintables`). On ten plates with parts at the
H2D's left and right edges, of one to four filaments and 322 mm high, the
maps are the reference's and each filament's plastic, kind of line by kind
of line, is within 0.1 mm of filament a part. On purpose not as there:
supports count too. What an object has of supports in any filament goes, on
each layer, to the filament the layer begins with if its nozzle reaches all
of it, else to the first that does, one that dissolves last
(`crates/edge-engine/src/support_filaments.rs`, SupportFilament.cpp): on 26
of 28 plates with supports and rafts at the H2D's and H2C's edges each
filament lays what it lays there; one has another map of the same cost, and
on one the reference lays a support where its nozzle does not go. A support
no nozzle of a map set by hand reaches is refused, where the reference writes it; nothing is flushed into what one nozzle does
not reach; an object wider than either nozzle's reach is printed where
each filament's own lines fit one, where the reference goes by the whole
object and refuses it. The finished plan is looked through once more, and
refused if a line lies where its nozzle does not go. Brims and skirts are
wishes, not limits, as in the reference (BrimSkirtReach.cpp,
`crates/edge-engine/src/reach_skirts.rs`): an automatic map is made once more
where that saves a brim; what still sticks out of its nozzle's reach is
cut there; a skirt round everything is laid on each layer by the first
filament whose nozzle reaches all of it, round each object where there is
none, and cut where that does not help either. Each of these is said. On 18
of 19 plates of the H2D with parts at its edges the plastic is the
reference's and skirts and brims end at the same places. On purpose not as
there: without a prime tower each brim, and each object's own skirt, stays
with its object's filament, where the reference lays them all in the first
and cuts them for that one's nozzle (the nineteenth plate); and a brim shared
out by the nearest wall asks for its own object's filament when the map is
made again, not for any on the layer. Fourteen filaments and more on two nozzles are
searched by k-medoids as there (`crates/edge-group/src/kmedoids.rs`),
always through all thirty starts where the reference stops after three
seconds, so that a plate comes out alike on every computer; on five plates
of 14 to 16 filaments the map is the reference's. A flush matrix to each
nozzle (2 × n × n) is read
per nozzle everywhere, and a matrix whose diagonal is not nought, as one
saved out of place by an earlier EdgeSlicer, is reported on the
command line, with the advice to have the flushing volumes worked out
again (2026-12-22; the reference's desktop app does that on loading); one
for fewer filaments than the project has is filled out from the
filaments' own volumes (`flush_volumes_vector`), with a note, where the
reference takes the largest volume the matrix has. What
the firmware flushes, here and on the H2S, P2S and A2L (`;VG1 E` between
`; VFLUSH_START` and `; VFLUSH_END`) is counted in the time, for the file's
total and not for when to pre-heat, and in the filament used; each extruder's
hotend cools and heats at the rate of its own nozzle variant
(`hotend_cooling_rate`, `hotend_heating_rate`: on the H2C the right
one's 3.4 and 13.3 °C/s), in the change G-code's waits (`SYNC T`), in the
pre-heating and on the tower. A nozzle that has no time to cool before its
turn and is colder than that turn needs is heated at once: the second nozzle
waits at the start G-code's 140 °C, and where its first turn was less than a
full heating away (27 s on an H2D test plate) the reference writes no heating
for it. Pre-cooling temperatures can differ from the reference's by 1 °C: the
rule is the same (read from the reference's own files it gives the
temperatures of an X2D and an H2D plate exactly and 146 of an H2C's 148), but
the idle times differ by up to 0.2 s, half of it a second 0.4 mm lift after
each change that is not made here, and the temperature is cut to a whole
degree. A temperature names the hotend by its
physical number (`M104 T`, `physical_extruder_map`), never the filament,
and before a copy printed after another only the hotend about to print is
heated (GCode.cpp `temperature_tool_for_filament`). On the H2C the templates read each rack
nozzle's own diameter and kind (`nozzle_diameter_at_nozzle_id`), and the
start G-code those of the nozzle the first filament prints from. A size set
for one nozzle in the project (`nozzle_diameter_override`,
`crates/edge-engine/src/nozzle_set.rs`) takes the printer preset's place.
Where all nozzles are of another size than the plate's process is made for
(`nozzle_diameter` changed in the project), each prints with the vendor's
process of its own size, as in the reference: a U1 part with 0.6 mm nozzles
and a process for 0.4 lays 12570 mm of solid infill, the reference 12573
(23919 before). That needs the vendor's profiles (`--profiles`); without
them it is said. A layer higher than a nozzle that prints it is refused in the
reference's words. So are, before anything is cut, a value past its
setting's limits (of the plate, a filament or the printer, and here of an
object, a part, a modifier or a height range too, which the reference takes
as it is), a kind of G-code neither program writes (`gcode_flavor`
`smoothie`, `teacup`...), the flow ratio 0 of a filament the plate prints, an object higher
than the printer prints with its raft and its shrinkage counted in, and a
line no wider than its layer is thick or more than twice as wide as the
nozzle that prints it, supports included
(`crates/edge-engine/src/refusal.rs`). A choice by a name neither program
knows (a `support_type` `organic(auto)`, from another slicer or a later
version) is the setting's default, as in the reference, and a note names the
setting, whose it is, the name and what is used
(`crates/edge-engine/src/unknown_names.rs`); what a filament sets over its
printer by such a name is left to the printer, where the reference has the
default of the printer's setting. Typed on the command line (`--bed-type`,
`--nozzle-set`) it is refused. A filament put on another tool of a toolchanger ("Print on nozzle",
`filament_nozzle_assignment`, `crates/edge-engine/src/tool_space.rs`) is
sliced for that tool, and the G-code names it; the filaments keep the order
they have by their own numbers, as in the reference; two filaments put on one tool
of another size than their own are refused, where the reference names each
filament's own tool. A filament kept on the left or the right nozzle of a
Bambu printer (`filament_side_pin`, `crates/edge-engine/src/side_pins.rs`)
stays there and the others are shared out around it, which the reference
does in its window only, once (its slicing of a file does not read the
setting). Nozzles
of two sizes (0.4 + 0.6) print each filament with a system process of its
nozzle's size (EdgeSlicer's per-nozzle processes,
`crates/edge-engine/src/nozzle_process.rs`), each filament by the nozzle
`filament_map` puts it on, on a toolchanger (the Snapmaker U1) by its own
tool; nozzles all set to another size than the preset's do the same. The
plate's process has to be one for the finest nozzle, whose layer height is
every nozzle's: one made for another size is replaced, and that is said, by
one of the same layer height made for that nozzle, else by the usual one of
the printer's preset for it. (The reference does so in its window; its
command line refuses the layers or lines, or lays them as they are.) Its
line widths in mm are that finest nozzle's, and each other nozzle's are
scaled from them. One
made for both sizes (the U1's 0.4+0.6) is every nozzle's, with widths that
are shares of the nozzle each filament prints from. A
nozzle's process is the one named for the nozzle (`nozzle_process_presets`; the
desktop app's "Process per nozzle"; one of another layer height has a larger
nozzle lay that many of the plate's layers at a time, 0.4 mm on 0.1 mm
layers four, where its size alone would say two; also one of the person's
own, which the desktop app hands to the slice; the command line knows only
the vendor's and says so), and for another size of its rack the one named for
that (`nozzle_slot_process_presets`), else one picked for its
size: by the plate's process, or by the one
a person's own process inherits. Single settings of one nozzle's process
(`nozzle_process_edits`; the nozzle's page in the desktop app's Process
section, `--nozzle-set T2 wall_loops=4` on the command line) lie over that,
with nozzles of one size over the plate's process: speeds, line widths, and
what walls, shells, infill and ironing are laid by, how far bridges over
infill are run out, Z contouring, and the width of supports in a filament of
that nozzle chosen for them (`support_filament`; for others it is a note).
What an object, a part, a range or a modifier sets goes before them, also
where it is what the plate has; a `line_width` they set is also that of
the widths the plate leaves at 0. On a Bambu printer that shares its
filaments out itself such a plate is sliced twice, once with the plate's
process for every nozzle, which shares them out, and then as if they were
put there by hand, to the same G-code. (The reference slices once, with the
process of the nozzle of each filament's own number, whichever prints it: a
filament on the 0.4 mm nozzle is laid 0.62 mm wide for the 0.6 beside it.)
So it is on the H2C, by the sizes of its rack and what is pinned to them:
on 64 plates (left and right nozzles of 0.4 and 0.6 mm either way round, or
alike with a pin to another size or a process of their own; 2 to 4 filaments,
by layer and object by object, also where one side does not reach; pins to
one size, to two, or to one both sides have) every map, nozzle and tool
change is the reference's, and the plastic to 0.05 % on all but one, whose
supports it lays with a 0.6 mm nozzle at the width for the 0.4. Values for single
nozzles go the same way (`crates/edge-engine/src/nozzle_values.rs`): a
filament's own for a nozzle size, a flow or a tool (`filament_nozzle_variants`,
"0.6: nozzle_temperature=230 | T2: …"; "Values per nozzle" on the filament's
page, in a table), line widths set for one (`process_nozzle_line_widths`, which
older projects have), and a process with values for each nozzle size or read by
tool (`print_extruder_nozzle_diameter`, `tool_slot_model`; "Edit by nozzle
size" over the "Speed" page makes one, `nozzle_split.rs`). An entry that
cannot be used is left out and told of in the reference's words. On 72 random
plates with two filaments or one (U1, H2D, X1C, Centauri Carbon; nozzles of one
size and of 0.4 + 0.6) the plastic is as near the reference's as without them
(0.10 % less on average, 1.7 % at most, all of it solid infill under bridges
that is there without them too), and so are the speeds of each tool's kinds of
line (0.25 % in 95 of 100) but for three things: with an automatic map the
reference takes a filament's values by the map of the slice before, and on a
printer that reads its process by tool a nozzle beside one with a process of
its own falls back to the first nozzle's values there, and it holds every
filament's flow limit against the first filament's flow ratio. A filament on a
rack nozzle of another size than its extruder's prints with that size's values
of a process that has values for each. Two
flaws of the reference are left out: its window writes the right nozzle's
speeds where its slice does not read them, and any change moves an H2D's
right nozzle to the process's speeds for that nozzle, which it does not
print at otherwise. A
toolchanger's prime tower on them is laid at the finest nozzle's width,
each filament's purge and ram in it at its own nozzle's
(WipeTower2.cpp `tool_line_width`). Bambu's prime tower on them lays each
filament's purge and ramming at its own nozzle's width over a structure
of the finest nozzle's (WipeTower.cpp `tool_line_width`, 100 % of the
reference's tower lines on the fixtures where the tool order agrees).
Where only the larger nozzle prints on the bed, the first layer is half
its diameter instead of the height set, or the highest from there down to a
quarter that the finer nozzle's parts clear (2026-12-22;
AdaptiveLayerMerge.cpp `mixed_plate_bed_first_layer`: 0.3 mm for a 0.6
nozzle under a 0.4's part, as the reference's file has it), and that is
said; so is a layer height outside the finest nozzle's range, or of which no
whole number falls in the larger's. With both nozzles on the bed
and a first layer too thin for the larger (under a fifth of its size), that
nozzle lays its first layers as one slab of about half its size, with the
first layer's lines, speeds, fans and temperature, and the bed cools down
only after it (`crates/edge-engine/src/bed_slabs.rs`; 2026-12-24). On 12
plates of the U1 and the H2D with 0.1 mm layers the plastic is the
reference's, kind by kind, to 0.1 mm of filament. Layers left over it that
are too thin for that nozzle are laid with it, as the reference does, and what
could be laid by nothing is told of by height (2026-12-25). The slab goes no
higher than its part stands straight and clear of the other nozzle's: the
reference leaves out a rim one layer high there. A painted part, whose colours
end a little further in on one layer than on the next, gets the slab all the
same while no more than 15 % of its ground changes (2026-12-27). The strip of
that ground which the finer nozzle's paint reaches on any of the slab's layers
is laid by the finer nozzle from the bed up, up to two of the larger's
diameters wide and at the edge of the ground alone; the reference leaves it
bare (2026-12-27). Where no slab
fits, the thin layer is printed as it
is, with a note that says what to change.
So does an object whose layers have heights of their own beside one of the finer
nozzle (2026-12-27; before, it kept the thin layer).
Printing object by object, an object of the larger nozzle begins with the
slab (2026-12-27): its brim and its skirt are laid with it, by the same
nozzle and as high. The reference leaves such a brim out, or lays brim and
skirt 0.25 mm wide and 0.1 mm high from the 0.8 mm nozzle. On 20 plates of
two to four objects each nozzle's lines are otherwise the reference's, layer
by layer, but for what the two differ in by layer too. Supports
begin with such a slab as well (2026-12-27), by layer and object by object,
where a filament of the larger nozzle is chosen for them or they stand by its
part: as wide, as dense and as slow and hot as a first layer, spread out by
`raft_first_layer_expansion`, which the reference drops there, and in that
nozzle's own width where no filament is chosen (the reference: the plate's,
0.5 mm from a 0.8 mm nozzle). Eight plates whose height for height supports
differed there now have the reference's rows and tool changes but for the
spread. Trees do too, laid as a first layer (2026-12-27); the
reference stands a slim tree on the walls of its trunk alone there, 34.8 mm of
line for 221.8. Supports in settings of a single part keep the thin layer,
with the note. On either kind of plate Bambu's tower is laid in slabs too
(2026-12-24; `crates/edge-tower/src/type1/merge.rs`, WipeTower.cpp
`set_multi_diameter_print`): each nozzle purges into blocks of its own, as
high at a time as it lays its parts and over empty layers left for it, and
the blocks' fill and the wall are drawn a slab at a time by a nozzle that
lays that height. On 12 H2D plates each nozzle's plastic in the tower is the
reference's to 0.2 mm of filament, and on 22 of 36 with random parts and tower
settings every line of it is the same. The others differ where the reference
plans a tower layer on a layer nothing prints on, and leaves it out of the
file (the port lays the tower whole), and in a line over a gap, which it lays
no higher than a thin layer (the port at the slab's height).
On a plate of two sizes each object's brim is as wide as the nozzle that
lays it asks, off the brims beside it, and every skirt as the one it is laid
from (`crates/edge-engine/src/brim_widths.rs`, `skirt_nozzles.rs`), round
everything or round each object, layer by layer and object by object; a
skirt of several layers
is laid from the finest nozzle on the first layer, all the way up, and so
is a draft shield. On a layer that nozzle does not print on (above its
part, or beside slabs of the larger alone) the finest that does and can lay
the height goes on, with as many lines of its own width as fill the strip
beneath; a skirt no nozzle there could lay is refused by name. An object
printed from both whose brim goes by the nearest wall
(`brim_filament_source`) has it cut once for each width, and each filament
takes its share of its own. An object in a hole of one of the other nozzle
has its brim there too. The reference cuts all brims for the first object's
nozzle and all skirts for filament 1's, whichever lays them, a 0.5 mm line
from a 0.8 mm nozzle and a 0.82 mm one from a 0.4 among them, and layer by
layer lays the skirts of all objects from the first. On 44 plates of a U1
with 0.4 + 0.6 and 0.8 + 0.4 mm nozzles (skirts of 1 and 3 layers and
shields, together and round each, brims, both orders of printing)
each tool's plastic in the parts, the layers and the tool changes are the
reference's.
A filament pinned to a rack nozzle of another size prints the same way,
with a process of that size (the reference's size tools, "T2:0.6").
Where the larger nozzle takes several layers at a time (0.4 + 0.8 mm at
0.2 mm layers: 0.4 mm slabs beside the finer nozzle's layers), objects,
and parts, modifiers and height ranges of one object, are laid that way
each by its own nozzle
(`crates/edge-engine/src/slabs.rs`, a port of AdaptiveLayerMerge.cpp): the
first layer as it is, then slabs as high as the nozzles' sizes and the
extruder's limits allow, a slab's walls and fill laid once at its whole
height, and what ends inside one, or starts there, at a height of its own.
On fifteen such plates every slab's height and place in the tool order is
the reference's, and the larger nozzle's plastic within 0.2 % on thirteen
(0.3 % on a ball; the other is the next sentence). Not as the reference: a
bridge over air under a slab fills the slab's height, where the reference
gives it one layer's plastic and leaves the rest of the slab empty (a 0.8 mm
nozzle at the top of a slab from 6.2 to 6.6 mm: 0.152 mm³ for each mm there,
0.196 of the 0.4 mm; 0.288 and 0.392 mm here, as the reference's own walls
round that bridge, and as it lays the same bridge with 0.4 mm layers); and how far
a slab's walls hang over is measured from the layer the slab lies on,
where the reference slows them by the layer below its top, which nobody
printed. How such a plate cools has not been matched: its print times are
within 2.5 % of the reference's. The prime tower stands on the finer
nozzle's layers there, every filament's purge as high as one of them, as
the reference lays it on such a plate (on the H2D and H2C 23 of 26 plates
of 0.4 + 0.8, 0.4 + 0.6, 0.2 + 0.8 and 0.2 + 0.6 mm nozzles have the
reference's tower line for line, and the other three are what the next
sentences say; on the U1 the plastic is the same and all but the first
layer's speed, which the reference takes from a tool that does not print
first); a height one of the nozzles does not lay well is said.
Where only slabs are left, above the finer nozzle's part, the file has a
layer and the tower a layer for each slab. The first of them is as high as
the slab: the reference lays it one layer high over a gap, since it means
to put the tower on the layer between and writes nothing there. Where a
part of the finer nozzle begins again further up, the tower keeps a layer
for each inside the slab, so that this nozzle purges no higher than it
prints. Objects, parts, modifiers and height ranges may have settings of
their own there. An object with a layer height of its own is laid in as many
of its own layers at a time as its nozzle takes, whatever the plate's
height, and measured by the finest nozzle that lays walls anywhere on the
plate, a modifier's or a height range's among them; parts of one object lie in the slabs of one ladder, each with its own
walls (the 0.8 and the 0.4 mm nozzle's plastic within 0.2 % of the
reference's on 50 plates, heights and tool changes the same, but for the
layer whose middle is exactly the edge of a height range, which the
reference gives to the lower side; it does so on any plate). Over a prime
tower the reference refuses objects of different layer heights on nozzles of
two sizes, and so does this. Supports and rafts on such a plate
(`crates/edge-support/src/nozzles.rs`, `support_nozzles.rs` beside
`slabs.rs`; SupportMergePlan.cpp) are laid by the object's own nozzle, or by
the filament chosen for them, at that nozzle's width for supports: the
larger one's in slabs that keep the gap to the part over their whole height,
dense layers of normal and organic supports too. Where no width is set, a
support's line is as wide as its nozzle, as in the reference (Flow.cpp
`auto_extrusion_width`; an eighth wider before 2026-12-29). The tips of
organic trees stand along the lines of the nozzle that lays their roofs, not
of the bodies', where the width is not set or in percent. Where such a nozzle
begins
the supports with a slab on the bed, what it prints of the part higher up is
laid on the layers that follow from it too (2026-12-27; before, it came round
twice as often on some plates). What hangs over, and how
near an organic branch comes to what it holds up (half the part's widest
outer wall), goes by the walls the object's own nozzles lay, not by the
first nozzle's (TreeSupportCommon.hpp). A line too thin for it (the
top of a support that ends inside a slab, what a slab leaves beside it) is
made for the finest nozzle that prints something on that layer. Lines of a
body no slab was planned for ask for no filament (2026-12-23): their own
nozzle lays them where it prints something else on the layer, else another
no finer that lays their height, at the width they were made, and a change
may be flushed into them by such a one; before, a change was made for them
alone (34% of the plastic of an H2D's 0.4 + 0.8 mm plate with
`flush_into_objects` in another filament than the reference's, now 0.5%, and
4.9%, now 0.5%, without it; eight plates in all, with the reference's changes
on each). A raft's
layers are no higher than a nozzle that lays them can (0.56 mm on a U1 with
a 0.8 mm nozzle first, where the reference has 0.6), and one higher than the
finer nozzle lays (0.3 mm on an H2D) is all the larger's. Not as the
reference, which leaves every line without a filament of its own to the tool
in hand at the first nozzle's width: the first layer (there all of it from
the first tool, on a U1 4% of a small plate's plastic), rafts (0.42 mm lines from the 0.8 mm nozzle), and chosen
filaments' thin lines. Nor does a support's column rise and fall between
both tools where only its dense layers have a filament, or the body right
over the gap to the part move up into it. Woven layers
(`support_interface_interlock`) are laid one by one and are in no slab, as
in the reference; both kinds of stripe are on the grid of the widest
nozzle's lines, and the finer nozzle lays as many lines as fill its stripes
(there one to each of the wider's, unless both are 0.42 mm as they come). No
stripe takes a flush (`flush_into_support`), so that each stays in its own
filament; the reference lays all of a woven layer in the interface's where
the body's filament is not on the layer. A
contact's loop (`support_interface_loop_pattern`) is as high and wide as
the slab it is laid with. Its ironing takes as much plastic as on a single
layer, whichever nozzle does it. Where a part has support
settings of its own the supports of its object are in no slab either, as in
the reference, with a note. With each nozzle laying every layer, and no filament chosen, supports are laid as
on a plate of one size, at the first nozzle's width by the tool in hand.
On 144 plates of the U1 and the H2D with parts from both nozzles in one
object (side by side, one on or in the other, modifiers, height ranges) the
heights and the tool changes are the reference's, and on 126 each tool's
plastic (0.4 %); the rest differ by the bridges, rafts and tower layers told of
here, or have lightning fill (2 %). Not as the reference: a part whose
own features print from both nozzles is laid no higher at a time than each of
them can, which is layer by layer at 0.2 mm, and that is said. The reference
goes by the nozzle of the walls inside the outer alone, and with those from the
0.8 mm nozzle has the 0.4 lay an outer wall 0.4 mm high (with the larger
nozzle's `max_layer_height` set to the finer's it does as this does, and the
plastic is the same). Nor does the larger nozzle, where it prints an object's
first region, say which bridges over sparse fill the finer one leaves out.
Refused by name with such slabs, until they are
done: Bambu Lab's prime tower in slabs for a TPU filament (every other tower,
a U1's among them, stands on the layers that print and is the reference's to
0.1 mm of filament on five plates), a rotation template for the fill, Z contouring, ironing and
counterbore bridging. Refused
there too: what else `nozzle_process.rs` and `rack.rs` list.
Under a smooth timelapse, and with "No sparse layers", the parts are laid in
slabs and Bambu Lab's tower is not: as in the reference each nozzle lays the
plate's layers there, at its own width, and that they are thin for the larger
is said.
The timelapse picture on two nozzles is taken as the reference
takes it (`crates/edge-gcode/src/timelapse.rs`, below). The time
estimate reads what the reference's does: `G28` as a move home, Bambu's
`G29` as 260 s once, `M191` above 40 °C as 720 s (on Klipper too, and
no time for the nozzle's or the bed's own heating), Bambu's own tool
commands (`T1000`, `T255`) as nothing, and the waits of a Bambu Lab
printer's end G-code as after the print.

The A2L, H2S and P2S (Bambu Studio 2.x templates) are given the names
the reference works out for them (2026-11-16; `crates/edge-gcode/src/bambu_vars.rs`):
`flush_temperatures` and `flush_volumetric_speeds` (each filament's
`filament_flush_temp`, or `_fast` with `prime_volume_mode` Fast, the top
of its `nozzle_temperature_range_high` where 0; its
`filament_flush_volumetric_speed`, its `filament_max_volumetric_speed`
where 0), and what the reference gives a printer of one nozzle:
`filament_map` all on nozzle 1, `nozzle_diameter_at_nozzle_id`,
`initial_filament_id`, `initial_no_support_filament_id`, the nozzle ids
0 and hotend ids -1, `is_all_bbl_filament`, the auxiliary fan ramp off,
and fixed values the reference gives where Bambu Studio works them out
(`has_tpu_in_first_layer`,
`hold_chamber_temp_for_flat_print` false, `max_print_z` 0, so the
check for obstacles under the bed is never written), listed in a note
where the start G-code uses them. `cooling_filter_enabled` is the
printer's setting (until 2026-12-30 it was always off here, whatever was
set, in an H2D's start G-code too). The spot Bambu Studio's picker chooses
for a timelapse (`has_timelapse_safe_pos`, `timelapse_pos_x`/`_y`) is
not given on one nozzle, where no Bambu template reads it, nor
`clear_to_x0` printing object by object, so a template that needs them
is refused there; on two nozzles they are given (below). A printer whose `extruder_variant_list`
names more than one variant (H2S, P2S) has its first filament marked
after the start G-code (`;VT0 H-1`), as the reference's grouping does.
A setting the reference declares as a decimal reads as one in a template
even when written as a whole number (`edge_config::float_number`): the
P2S's `filament_max_volumetric_speed[…]/2` of 21 is 10.5, not 10. On a
PLA cube the H2S's 306 and the P2S's 268 lines of start G-code are now
the reference's; `main` refused both (`cooling_filter_enabled`,
`initial_no_support_filament_id`).
A print that starts with a filament for support (`filament_is_support`)
has the start G-code load and purge with the first filament of the model
(`initial_no_support_extruder`, `initial_no_support_tool`), and the first
layer's is changed to after it (2026-12-25). The reference takes the first
of the last layer, where its search was to stop at the first.

The layer change G-code is told the mass on a bed-slinger's bed, as the
reference tells it (GCode.cpp `mass_load_limited_machine_acceleration`,
Bambu Studio's): `curr_accumulated_mass` (grams extruded so far),
`curr_layer_mass` (what the last layer added) and
`curr_y_acceleration_limit`, `machine_max_force_Y` (N) over
`machine_bed_mass_Y` plus that mass, at most the lowest
`machine_max_acceleration_y`; that lowest alone where either is 0. The
A2L writes it at each layer (`M201 N1 Y[curr_y_acceleration_limit]`),
and the two settings are listed in the file's settings when either is
set, as there. Not copied: the reference counts the whole print's prime
tower filament in from the first layer on; here what is extruded so far
counts. On the A2L cube with `machine_max_force_Y` lowered to 21.5 N
(so the limit falls below 8000) the 100 layers' limits are the
reference's to the sixth digit, 25 of them one in the last digit lower
(this engine's mass 3.4 mg higher from the second layer on); `main`
refused the A2L (`hold_chamber_temp_for_flat_print`, then
`curr_y_acceleration_limit`), and now its 268 lines of start G-code are
the reference's.

`farthest_point_timelapse` (Bambu Studio 2.8, set on the H2S, P2S and
the two-nozzle Bambu printers) is followed on a Bambu Lab printer of one
nozzle that is not a bed-slinger, in the traditional timelapse
(GCode.cpp `compute_farthest_point`, `check_and_insert_inline_timelapse`):
each layer's picture is taken the moment an extruding move ends within
0.5 mm of where the layer reaches farthest from the bed's origin (an
outer wall's point, or with none the sparse, solid and top fill's or the
support's), with nothing pulled back and the template told
`timelapse_inline_photo` and `farthest_point_timelapse_enabled`; on a
layer with nothing to measure from, before anything is laid; and where
no move gets there, at the layer's end. Nothing of it needs the prime
tower. An arc that passes the point is broken there for the picture. The
reference looks at where an arc ends only, so that a round part's is taken
there, on its near side as often as not; before, this engine left the
part for it, as no move ended close enough.

On Bambu's tower the nozzle can scrape on the tower's side before each
purge (`prime_tower_side_scrape` and its seven settings, on in the H3C's
and P3C's process presets; `crates/edge-tower/src/type1/scrape.rs`,
WipeTower.cpp `toolchange_side_scrape`): after the change it goes down
outside the wall with the filament still pulled back, no lower than 0.4 mm
above the last brim loop, up a slope to the wall, on along that and to
the purge, where the filament is pushed on again. The two walls of a pair
take turns and the starts go along them; where the corners the purges start
at are planned (a tower laid in slabs, or `wipe_tower_stagger_toolchange_start`)
the scrape on the left and right goes down the wall its purge starts at
(2026-12-25: 101 of 101 scrapes on two H2D plates in slabs). The tower keeps
its full depth on every layer, and its first layer is filled solid. Against the reference on
twelve plates (X1C, H2D, H2C; ribs, a square and a round tower, both pairs
of walls, layers left out, a contact interface, a smooth timelapse) all 398
scrapes are the same moves to 0.001 mm and the tower takes the same
filament. Not as the reference, on purpose: a tower whose brim is narrower
than the scrape's reach (2.2 mm as preset) is kept that far inside the bed,
or, on two nozzles, inside what both reach, where the reference sends the
nozzle past the edge; and no skirt or brim is laid in that ring.

In a smooth timelapse the photo is taken before the nozzle wipes on the
prime tower, which stands on every layer for it, in one filament as well
(Print.cpp `has_wipe_tower`, `_make_wipe_tower`): with nothing to purge it
is its wall, as small as its height allows, laid after the photo and
before the part. Against the reference, parts of 9 and 10 mm in one
filament: on the P2S 116.29 mm of filament on both sides, the X2D and the
H2C 90.54, the H2D 297.70, the A1 and the X1C 347.82, the H2S 104.49, the
U1 with this tower 169.70, the same on every layer, at the same place and
in the same turn. Where it is kept on the bed, Bambu's tower is now taken
to be as deep as the reference has it for its height (5 mm up to 5 mm
tall; it was the other tower's 20). Of the other tower (WipeTower2.cpp) the reference lays the
first layer and no more, under photos to the top of the print. Here it
stands on every layer as Bambu's does, where the printer has
`time_lapse_gcode`: its wall and brim, as small as its height allows (the
6 mm box: 361 mm of filament on a U1, 238 on a Centauri Carbon, 13.7 and
6.2 in the reference). In a print in several it ends with the last change,
as there. On Bambu's a layer that changes filament begins at the tower too
(since 2026-12-26; until then the nozzle went from the photo to the part
and to the tower only with the change). That, and vase mode, where there is none, is said in a note.

On a Bambu Lab printer of two nozzles (the H2D, 2026-11-19;
`crates/edge-gcode/src/timelapse.rs`, GCode.cpp `process_layer`,
`append_tcr`, `generate_timelapse_gcode`, GCode/TimelapsePosPicker.cpp,
Bambu Studio's picker) the photo is taken by the extruder that prints on
the most layers (the later of two used as much; each copy's own,
printing object by object), once a layer: inline at the farthest point
when that nozzle prints it; where the other nozzle prints it, parked
with that nozzle active, inside the change from the photo nozzle onto it
(after the change G-code, before the travel to the tower) or before a
change away from it (on the tower before its visit, or before the change
without one); in a timelapse without a farthest point, before a change
away from the photo nozzle; and at the layer's end where none was taken.
A smooth timelapse with its tower takes it as each layer starts, at one
spot for the whole print. After a photo inside a change the head goes to
the tower at the height the change left it at, and down only there. The
template is told the photo and active
nozzles (`most_used_physical_extruder_id`, `curr_physical_extruder_id`),
`timelapse_inline_photo`, `clear_to_x0` and the spot: the picker keeps
it off the objects' boxes grown by `extruder_clearance_max_radius`
(whole or half), out of the cone from the camera at the bed's origin to
each object, off the tower's mesh ground (`Plan::mesh_bottom`) and on
the active nozzle's `extruder_printable_area`, nearest the farthest
point, in whole millimetres; below the gap between the two
`extruder_printable_height`s, with both nozzles used, a photo nozzle
that cannot be lifted and the other one active, there is none (0, 0) and
the template parks the head itself. A layer whose photo was placed
before a change still gets one inside a later change from the photo
nozzle, as in Bambu Studio (the reference's `inserted_this_layer`): the
reference's m2b_plate_manual has four such layers, and so has ours. Not
as the reference: printing object by object the height gap is kept, as
in Bambu Studio, where the reference sets up its picker before its
by-object grouping and so never has the gap there (GCode.cpp 3965,
`m_timelapse_pos_picker.init`, against 4026, `set_nozzle_group_result`):
on a by-object print of filaments 2 and 1 (work/tower/tl `tl_seq_21`)
it places all 40 photos taken with the liftable nozzle active at
(262, 109) and (262, 225) while the layer is below the 5 mm gap, where
the photo nozzle, which hangs lower, can meet the printed parts; here
there is no spot then and the template parks the head itself.
Everything else of those photos matches when the gap is left out. On
every other printer a template that names the spot gets it too (until
2027-01-01 it was refused, and with it an A2L printing by object): on 24
prints of a U1, X1C, Centauri Carbon, H2D and H2C every spot matches;
`clear_to_x0`, which goes by where the head stands, differs on 21 layers
of two prints by object, where the paths end elsewhere. Bambu's
bed-slingers take no photo by object, as in the reference. On the H2S and P2S PLA cubes all 100
pictures now come after the same move as the reference's (none did:
they were taken as each layer started), and the template lines that
differ fell from 2615 to 514 (H2S) and from 2520 to 513 (P2S), what is
left being the objects' labels, `G17` and the order of a feature's tag
and its `M204`.

Projects made with `tools/make_project.py` from the BBL profiles, the
part centred where the reference's command line moves it and the
flushing volumes set to those it works out; lines of template G-code
that differ, of the layer changes, timelapse, tool changes, start and
end, before / after:

| project | template lines differing, `main` / now | print, reference / `main` / now | reference's file timed here |
| --- | --- | --- | --- |
| cube, P1S | 519 / 7 | 14m40 / 12m25 / 14m50 | 14m47 |
| cube, X1 Carbon | 625 / 7 | 15m46 / 15m26 / 15m56 | 15m53 |
| cube, A1 | refused (`first_layer_center_no_wipe_tower`) / 218 | 19m32 / - / 19m47 | 19m33 |
| `twotone`, P1S | 2198 / 292 | 50m47 / 48m07 / 50m21 | 51m21 |
| `twotone`, X1 Carbon | 2304 / 292 | 51m53 / 51m08 / 51m27 | 52m28 |
| `twotone`, A1 | refused / 679 | 52m02 / - / 51m52 | 52m31 |
| cube and `twotone`, H2D | refused (`min_vitrification_temperature`) / refused (two nozzles) | | |

What is left: on the cubes the order of a feature's tag and its `M204`;
around a tool change, the reference's own `z_hop` on the move to the
tower, over the 3 mm the change G-code already leaves the head at (`G1
Z3.6`, twice, where it stands at 3.2: the same lift once more, for 0.05 s
a change), and its wipe before the change at its
own speed and length (`G1 E-1.853 F12232.572` there, `E-1.88 F15000`
here); the tower's own comments on a layer with no change
(`; CP EMPTY GRID`); on the A1 the fan speeds the cooling
works out, and, above the tower, the timelapse picture the reference
leaves out (below). Not done, and listed by the check as left out:
progress at each change of the figure (`M73`, here at each layer). The
objects labelled for skipping are done since (below) and compared. The reference's
own files timed here come to within 7 s on the cubes and 35 s on the
two-filament prints (about 1.5 s a tool change, not yet found).

A C++ error this turned up at the old pin: above the prime tower's top
the reference marked every layer but the last as having a tower (ToolOrdering.cpp
`collect_extruders`' last pass, the loop that keeps tower layers within
`max_layer_height`, about line 1316), though the Type1 tower lays nothing
there, so the A1's timelapse picture, which is taken before the tower's
work on such a layer, was never taken: on `twotone` (30 layers, the
tower 20) layers 21 to 29 had none. Not copied: here every layer has its
picture, as in the reference since aceRage/EdgeSlicer#1014
(ToolOrdering.cpp `fill_wipe_tower_partitions` stops at the tower's top).

**On hardware so far:** a deck across a 30 mm gap printed on an Elegoo
Centauri Carbon on 2026-11-10 and the bridge held; the wall across the
gap came out a little pulled in, having been printed five times faster
than the profile asks, which is since put right. A 20 mm cube
printed on a Snapmaker U1 the same day. One was started on the Centauri
Carbon too; how it came out is not recorded here. A two-colour
test (two blocks side by side, 20 tool changes, a prime tower) printed on
the U1 that day too: the first print in more than one filament. It was
printed again with the tower as it now is (ribs, the brim stepping in,
each filament rammed before its tool is put away, the wall open where
the new tool comes in): the tower stood, its ribs and stepped brim came
out as drawn, and the owner saw no blobs to speak of. A photograph of
the tower shows a dark smear where the rams are laid and a wall end
by the gap a little out of line; the part itself was not looked at
against the first print. The
`mushroom` fixture with tree supports printed on the U1 as well, beside
the C++ slicer's file for the same project: both caps were carried and
both sets of supports came away. This engine's, as it was then, stood
on separate feet where the reference's first layer is one sheet, with
more and thinner trunks, and kept further from the stem (2.8 mm against 1.6 mm, taking
the middle layer's least distance). Its bridge under the cap runs across
the lines of the support's roof where the reference's runs along them,
and came out flatter with a few blobs; the two were printed in different
filaments, so the look of the surfaces is not a fair comparison. The
same fixture was printed again on the U1 with trees as they are now
(paired branches, hooked loops, a sheet on the bed), and the owner
judged it better than the first: the cap was carried, the first layer
went down as one sheet with a scalloped edge, the branches can be seen
joining in pairs on the way down, and the support came away in one
piece but for a small fragment. The underside of the cap was not
photographed, and the C++ slicer's file was not printed beside it this
time. Normal (grid) supports have not been on hardware. Without a printer
profile a generic preamble is written and the file is only good for viewing.

Multi-filament printing is a first working version. Where parts of
different filaments overlap, the higher-numbered filament has the overlap
(the reference gives it to the later part). A plate's own settings in a
project ("Customize current plate": its bed type, print sequence, vase
mode, skirt's start, later layers' order) are laid over the project's for
that plate's slice, as the reference lays a plate's config over the whole.

Printing object by object (`print_sequence` "by object", the plate's own
over the project's) prints each copy whole before the next starts
(`edge_engine::sequential`, `by_object`; GCode.cpp `_do_export`). The
copies go in the order the head's clearances allow (Print.cpp
`sequential_print_clearance_valid`): each copy's outline grown by half the
head's radius may not meet another's, nor its own outline an excluded
area; a copy that reaches above the rods goes after every copy level with
that part of it across the bed, and one above the lid last; a plate that
fails is an error in the reference's words, naming the copy ("Right is too
close to others, and collisions may be caused.", "TallA is too tall, and
collisions will be caused."). Between copies the filament is pulled back,
the tool changed there when the next copy starts with another, the nozzle
taken up to the highest layer printed so far and across to the middle of
the next copy's box, then `printing_by_object_gcode` and the first layer's
temperatures; layers are numbered on through the copies, and first-layer
speeds, fans and the second layer's temperatures go by each copy's own.
The filaments of a copy's layers go in the order the reference works out for
that object alone (ToolOrdering.cpp `ToolOrdering(const PrintObject&)`): the
first copy begins with the one whose smallest piece of that copy is largest,
each after it with the one in hand, and above the first layer they go in the
order that costs least, whatever the other objects have on the plate's layers
(without a prime tower for each copy only since 2026-12-27). Not as there where the first copy ends in the other
of two filaments than planned, or stands on a raft whose filament is open: the
reference then changes once for nothing (2026-12-26).
A skirt round everything goes with the first copy, one round each copy
with that copy and needs room between them (Print.cpp
`object_skirt_offset`); each brim with its own. Vase mode
prints several copies this way, each a vase, in a filament of its own if it
has one, with settings and layer heights of its own too. From nozzles of two
sizes each rises by what its nozzle lays, by 0.4 mm a turn in the slabs of a
0.8 mm nozzle; the reference takes the walls, tops and fill of the second
nozzle's own process there and prints a filled block, which its warning
says. Several copies have no prime
tower: the setting is turned off for the plate, as the reference turns it
off (PrintConfig.cpp `normalize_fdm_2`, for copies of one object too since
aceRage/EdgeSlicer#1075). Refused with it: smooth
timelapse, calibration prints and copies whose own skirts would meet; G-code set at layers is
left out with a note, as the reference leaves it out. Compared with the
reference on two objects and three copies on a U1, a tall and a short
object (the reference's order), two objects in two filaments, vases in one filament and in two,
and on an Ender-3 V3 SE: the same objects in the same order, the same
layers, filament within 0.4%; the travel within objects is short here by
what it is short by printing layer by layer. On the first layer two tools whose smallest pieces are the
same to a millionth count as the same, and the lower number goes first;
the reference compares exactly, so where it has identical parts in
several filaments its order among them can differ (plate 3 of
`mcbrim_test.3mf` starts 1, 5, 4, 3, 2 there and 1, 3, 4, 5, 2 here). The tower may
have a cone round it (`wipe_tower_wall_type` at `cone`,
`wipe_tower_cone_angle`; its foot filled on the first layer), and may be
turned about its corner (`wipe_tower_rotation_angle`); the bed check, the
arranging, the skirt, the brims and the ways round it go by what it covers
then. Bambu Lab's does neither, as there. With `wipe_tower_filament` every
layer of the tower changes to that filament, which lays its wall. The tower is
turned end for end on alternate layers, as the reference's is, and once the
print is done the last filament is unloaded over it as there (its final
purge: rammed on a layer of its own where the printer and filament ram and
the print leaves room, otherwise at the print's height, where a printer of
one nozzle still draws the filament out and parks it). A filament with no tool of its own (the fifth on a
four-tool printer) is written as the reference writes it, with a warning.

Painted colours are a first working version. A project's `paint_color`
is read, triangles cut up as the paint cuts them (a port of
`TriangleSelector::deserialize`), and each painted object is shared out
between filaments as the reference's `segmentation_by_painting` shares
it. The sides are a
port of the reference's stages, listed at the top of edge-paint's
`side` module: each painted triangle is cut by the layer's plane and
the cut put onto the edges of the outline within 5 micrometres and 30
degrees of it, each ring is cut into lines of one colour with short
runs given to the colours about them (`colorize_contours`,
`filter_colorized_polygon`), and the layer is divided along the edges
of the Voronoi diagram of those lines that part two colours, traced
through the reference's graph (`MMU_Graph`, `extract_colored_segments`).
Colour prints with the settings of what it is painted on: its object's,
its part's, and those of a modifier or a height range it runs through,
each of which gives the paint a region of its own (PrintApply.cpp, "add
painting regions"). It takes from painted parts alone: a plain part beside
or inside a painted one, in a filament or with settings of its own, keeps
all it has (`mm_paint_applies_to_parent_region`). A modifier with
"Override paint" (`override_paint`) that names a filament keeps the paint
off all it covers; without one it changes nothing. It is set from the menu of
a modifier. Where paint in small pieces lies beside paint in large
ones, the large are split at the small ones' corners first, as in the
reference (`get_facets_strict`), so that no hair is left between them to
be widened into a slot. What is painted on a top or bottom
face is carried through the shell
layers behind it, or as many layers as `top_color_penetration_layers` and
`bottom_color_penetration_layers` say (Bambu Lab's H2 and P2S processes
set them), in by a wall and a space, where it wins over what the
sides say; with classic walls, islands of paint on a face too narrow for
a wall's first loop are dropped. How deep a colour reaches follows
`paint_depth_mode` (`edge_paint::depth`): unlimited, the default, takes
all a painted surface is nearest; walls (`paint_depth_walls`) or
millimetres (`paint_depth_mm`) cut each colour back to a band along the
outline, a thin part keeping half of itself, with the band notched on
even layers (`mmu_segmented_region_interlocking_depth`), and carry paint
on a top or bottom face as deep as the band, a flat face no deeper than
its shell. Islands of the part's own filament left between two painted
claims too narrow to print go to the colour beside them. Where one
colour meets another above or below, each gets a solid skin of its own
(`paint_depth_solid_interfaces`, as `interface_shells`, which is
followed too); the reference does that for the painted object, here it
is done for the whole plate. The band is worked out from the widest
walls any region of the object has, the notch from the narrowest inner
ones; an area of paint too small to print is one too small for the
widest, where the reference asks the region it made last. A colour prints with the
settings of its own nozzle (another size, or changes of its own): its lines,
walls and shells, and on a larger nozzle its slabs, are that nozzle's.
Two things there are not as in the reference. Where classic walls leave a
colour, or what is left of the part beside it, too narrow for a line of its
nozzle, the filament beside it lays it, with a note: a stripe 0.6 mm wide in
a filament on a 0.8 mm nozzle, or 0.3 mm on a 0.4 mm one, is an empty slot
there, as deep as the paint goes (3 to 12 mm in a 25 mm cube). The part's own
filament takes such a piece where it is beside it already; it is not brought
to a layer for one, unless no colour there can lay it and its line is the
finer: a Benchy painted all over with a gradient changes filament 441 times,
as in the reference. A mix is taken as one there, whichever filament has the
layer. A piece goes whole, to its very point, so the walls beside it run
straight on, where the reference's go round a slit or leave a hole: up to 4 mm
wide in the middle of a ball painted in patches. Where a border crosses the
facets of a round part, two wedges of paint lie side by side: the lines the
reference lays at the outside stay, and behind them one filament takes both,
so its walls step across there (1.6 mm in, on a cylinder of 16 mm). What is
left at a line's end inside the part, no longer than some lines are wide, stays
empty, as there.
And paint carried through the shell leaves the part's own
outer wall room to stand in: the reference leaves that of the colour's
nozzle, and a part from the 0.8 mm nozzle with its top painted in a filament
on the 0.4 has no outer wall for the three layers below. With `paint_infill_override` off and a bounded depth
the sparse infill keeps the part's filament.
An old project's `mmu_segmented_region_max_width` is read as a depth in
millimetres. Two parts of an object rarely meet exactly: their meshes
follow the same curve with different corners, and cracks a few
micrometres wide are left between them. This engine closes those
cracks when it slices. The reference does not, so where paint makes
both sides of a crack one filament it
lays walls round the crack, a slit of two loops in the middle of a
solid area. That is not copied; nor is the hair of solid infill it lays
beside paint where another height of the object has more walls. With
`interlocking_beam` two filaments of an object, parts, modifiers and
painted colours alike, are keyed into each other where they touch by beams
of each that cross layer by layer (`edge_slice::interlock`), away from the
outside (`interlocking_boundary_avoidance`), as the whole process, or an
object for itself, asks, whatever stands beside it on the plate. Parts up to 0.1 mm apart count as touching, as the
reference means it; as it counts, only those a ten-thousandth apart do. Seams
painted on or off are followed (G-code, Seams, below), and so are
supports painted on or off (Regions, below) and fuzzy skin painted on
(Walls, below). Paint
is read through one reader of the codes (`edge_mesh::selector::code`),
and paint made with the desktop app's painting tools goes into the model
(`Model::set_paint`) and is saved as the reference saves it. The seams an
aligned position would have can be painted on an object
(`Sliced::planned_seams`, `seam_paint`), the app's "Auto-paint seam".

Parts that place seams are followed (Precise Seam, 2026-12-24;
`crates/edge-gcode/src/precise_seam.rs`, from GCode/PreciseSeam.cpp).
Such a part is not printed: where it cuts an outer wall it pins the seam
to the middle, the beginning or the end of the stretch in it ("Center",
"Left", "Right"), at any `seam_position`, or says of the stretch that
seams are wanted in it, kept out or neither, over what is painted. On 15
plates of blocks, posts and tubes on the U1 with every kind, at every
position but `nearest`, on a raft, turned and stretched, one object after
another, with scarf seams and with both kinds of walls, all 3990 outer
walls start within 0.02 mm of the reference's. Before, on the two of those
plates looked at, none did on the eleven objects whose seam a part moves.
At `nearest` 238 of 240 walls of the blocks do and 233 of 300 of the posts
and tubes; without such parts that position differs more (129 of 270).
As there, one
stretch of a wall counts where a part goes right through the body, and a
part that is hollow at some height or holds a whole wall is passed over
there; the file says so in the reference's words. Which stretch that is
where several have as many corners is the longest here, and there the
one its clipping library lists first. The desktop app shows such parts of
a project and slices with them, but makes only "Center" ones.

Not done in G-code: a template that needs a variable not provided stops
the export with the variable's name.

- Preview pictures: the ones a printer's screen shows, in the G-code
  itself, are those its preset asks for (`thumbnails`,
  `thumbnails_format`), in the reference's blocks and place, right after
  the header (`edge_engine::with_pictures`; GCode/Thumbnails.cpp): PNG,
  JPG, QOI, ColPic and BTT_TFT. The shipped presets name the first four:
  JPG on Creality's Ender-3 V2 Neo and Comgrow's T300; QOI on Prusa's
  and CONSTRUCT3D's; ColPic on Elegoo's Neptune 3 and 4 and OrangeStorm
  Giga and Qidi's 3 series; PNG on nearly all the others (the U1 48x48
  and 300x300, the Centauri Carbon 144x144). The page's 3D view draws
  them when the G-code leaves the desktop app, as "Export G-code file",
  to a printer or inside a `.gcode.3mf`: the plate's objects from the
  default view, as large as they go. They are put into the finished bytes
  and change nothing else there. One that could not be drawn is said, and
  so is a command line's file, which has none: the engine draws nothing,
  and the reference's command line writes none either. A list that can't
  be read stops the file, as in the reference. A Bambu Lab printer's
  G-code has none, as the reference's. Not as the reference: a ColPic
  picture larger than 512 is drawn smaller, where the reference cuts a
  sheared piece out of it; the colour behind a ColPic picture is the
  preset's where it names one ("200x200/COLPIC/#30394F"), which the
  reference drops; past 1024 colours the nearest is taken, not the one
  used most; and a BTT_TFT picture is ended wherever it stands in the
  list.
- Print time: with a printer profile the finished file is read back as a
  printer reads it and every move is planned with acceleration
  (`edge-time`). That time is the one in the file, the one progress
  (`M73`) is worked out from, and the one a waiting tool is warmed by.
  For a Klipper printer the moves are planned as Klipper plans them
  (klippy/toolhead.py): corners by the square corner velocity, and a look-ahead
  that holds the peak of a short move to what `minimum_cruise_ratio`
  allows, read from the file's own `SET_VELOCITY_LIMIT`. The reference's
  estimator has the first and not the second, so this engine's figure
  for a Klipper printer is longer than the reference would give the
  same file, by 1 to 5% on the parts compared; a line at the end of the
  file says which way it was timed. For any other firmware the reference's own
  estimator is used, ported from GCodeProcessor.cpp. Heating, homing,
  bed levelling and whatever a printer's macros do are in neither. The
  time at commanded speeds is kept on a line of its own. Cooling still
  slows a layer by its time at commanded speeds, as the reference's does.
- The filament can be counted up instead of said line by line
  (`use_relative_e_distances` off, `M82`; `crates/edge-gcode/src/absolute.rs`).
  Every stage works in relative extrusion and the finished text is turned
  into absolute, the count started again where the reference starts it
  again. On `steps` both files feed 1300.7 and 1301.0 mm, as they do in
  relative, and take as long. Not as the reference: it is done with a prime
  tower as well, and with a `G92 E0` in the layer change G-code, both of
  which the reference refuses; the first and last layers of a vase keep
  their tapering; and a template that leaves `M83` in force is followed by
  an `M82`, where the reference would extrude the whole count each line.
- A profile's own G-code where one kind of line follows another
  (`change_extrusion_role_gcode`, `filament_change_extrusion_role_gcode`,
  `process_change_extrusion_role_gcode`, in that order, told
  `extrusion_role`, `last_extrusion_role`, `layer_num` and `layer_z`): on
  `steps` 194 changes against 198, the four where fill is split otherwise.
  An acceleration or a jerk it sets holds for the path it was run for.
  Also `file_start_gcode` ahead of the header, `disable_m73`,
  `gcode_skip_config_block`, and `retract_after_outer_wall` (14 more
  retractions in both on `comb`, `retraction_minimum_travel` at 6 mm).
  `print_order` `as_obj_list` prints the copies on each layer as the
  project lists them: on `mcbrim_test.3mf` plate 1 the same 288 copies in
  the same order; the reference also labels 56 that lay nothing there.
- Extrusion rate smoothing (`max_volumetric_extrusion_rate_slope`, its
  piece length and "only on external features";
  `crates/edge-gcode/src/smoothing.rs`): lines laid within 3 mm of each
  other speed up and slow down so that the volume laid a second changes no
  faster than asked, over the layer change too. On `steps` with the outer
  wall at 40 mm/s and 20 mm³/s² a layer's three kinds of line come out in
  the same pieces at the same mean speeds (inner wall 52 pieces at 123.7
  mm/s, sparse infill 90 at 179.6), except where the travel between them is
  another; the largest step in rate goes from 21.0 to 0.96 mm³/s in both.
  It is worked out after the layer has been slowed to cool, not before, its
  time counted in, so a layer slowed much has fewer pieces than the
  reference's. Arcs are off with it, as the setting's own text says.
- Layer times evened out (`layer_time_speed_smoothing` and its five
  companions; `crates/edge-gcode/src/layer_time.rs`): long layers sped up,
  with or without their outer walls, or short ones slowed down, until no
  layer is further from the one beside it than asked, each layer headed by
  the reference's `; LAYER_TIME_SPEED_SMOOTH` line. Layers with nothing of
  an object on them, supports alone or the tower's in a raft's gap, count
  with the next. On `steps` at 10 % the
  times asked of the layers agree to 0.2 s where the layers took as long
  before; the whole print goes from 4m 48s at its speeds to 3m 19s against
  3m 18s sped up, and to 5m 38s against 5m 39s slowed down. A printer's own
  G-code is not retimed here. A print with
  absolute extrusion takes as long as one with relative.
- Every layer brought to one time (`consistent_layer_time` and its
  companions; `crates/edge-gcode/src/even.rs`), in prints of one filament:
  inner walls, sparse and solid fill and supports go faster or slower, the
  outer wall never, and what a layer still lacks is waited off the print.
  A layer that cannot reach the target sped up is left as it is. With no
  target set the layers are laid once to see what they can reach, and the
  target is worked out from that; where that takes too long it follows the
  layers down, 2 % a layer. On a cone on the U1 all 44 layers have the
  reference's status, their times within 0.05 s of its (0.24 s with no
  wait), and the targets worked out are the same. Three things differ.
  How much longer the print may take
  (`consistent_layer_time_max_time_increase`) is held against the print
  without the setting, which the reference counts too long: `steps` at
  most at 120 mm/s takes 10m 19s in its own print and 697 s in its count,
  605 s here, so it keeps one target (22m 50s) where the port follows the
  layers down (20m 24s); with a target set the two take 23m 29s and
  23m 15s. A layer short of the filament's minimum by less than a wait is worth is
  slowed for the rest (the reference leaves one of 7.86 s where 8 are
  asked); and on the U1's last layer the tower's wall is slowed with its
  loops (the reference lays it at full speed and ends 7 s short).
  With a prime tower switched on, what a layer lacks is first spent there
  (`consistent_layer_time_tower`), on either kind of tower: it stands on
  every layer, with `consistent_layer_time_tower_loops` loops inside its
  wall, slowed down to `consistent_layer_time_tower_min_speed`, and the
  last at what the outer walls take, so that the next layer starts with
  the nozzle as it was. In a long wait before those the nozzle may cool
  (`consistent_layer_time_dip`, `consistent_layer_time_dip_min_wait`; not
  on Bambu Lab printers): on `steps` with 60 s asked and 20 degrees, 31 of
  42 waits there and here. It ends the layer, after the wait, which is over
  it (on the U1's own tower going to and fro). On the P2S, A1, X2D, H2D
  and U1 the tower's filament is within 0.1 % of the reference's, and
  layer times within the tolerance. Over a raft the port also fills the
  gap under the object, where the reference's tower has a 0.2 mm hole.
  Which prints are of one filament is asked after the supports are
  matched to what they touch (`support_filament_matching`): an object in
  filament 1 with another chosen for its supports is one, and is given
  the tower too. The reference counts the filament chosen, which is laid
  nowhere, for the tower alone: it evens the layers and lays none.
- Acceleration limits for Klipper are written with both `ACCEL_TO_DECEL`
  and `MINIMUM_CRUISE_RATIO`, as the reference writes them: current
  Klipper reads only the second.

A top surface below the last layer
keeps only its outer wall, as the reference's `only_one_wall_top` does
(PerimeterGenerator.cpp `split_top_surfaces`); what stands on that surface
and is too narrow for two walls a side, such as lettering, has none laid
round it, and what goes on beside it without reaching over it covers none of
it (till 2026-12-25 a wedge with a higher block 0.3 mm beside it had inner
walls led round the block on an X1C). A wall too narrow for any top fill is laid as if nothing were
exposed: the reference takes the exposed part off all the same, which
leaves a hole of 1.5 mm in the line down a wall 1.1 mm thick beside a step.
The last layer of an object is its own, not the plate's: one
wall, fill over it by `top_bottom_infill_wall_overlap`, and the sparse
fill left for `infill_combination` laid together, whatever stands higher
beside it. With a `sparse_infill_density` of 100% it is the solid fill
inside that is laid once every few layers, thick (PrintObject.cpp
`combine_infill`). Such a file says each line's height where it changes
(`;HEIGHT:0.36` before infill laid for three layers of 0.12 mm), as the
reference does in every file, so that a viewer draws it as thick as it is.
`only_one_wall_bottom` does the same for a bottom surface above
the first layer, and both kinds can be grown (see "Surfaces grown over
what is beside them" below). Overhangs are measured as the reference
measures them, at the same places (see "Walls over overhangs" below), walls
and the lines of a bridge alike: a bridge line that ends half over the edge of its anchor is
slowed there. With `slowdown_for_curled_perimeters` both are slowed as well
over edges of the layer beneath that are expected to have curled up
(`edge-gcode` `curled.rs`; for one object or part too), and a wall with nothing under it goes at the last
overhang speed. The estimate is the reference's with three slips put right: it
looks for bends by lengths that are off by one piece of the wall, puts a
curl where a wall happens to start on a corner, and finds no bends in walls
laid clockwise (`wall_direction` at `cw`, every other layer with
`overhang_reverse`): on the Centauri Carbon a post that widens is not slowed
there at all then. How far a wall curls goes
by its own object's layer height, whatever the plate's others have. On `flare` (a square post
that widens; inner walls at 150 mm/s) the print takes 4m 00s there and
4m 03s here at the speeds written, against 2m 42s and 2m 41s with the
setting off; 131 and 88 mm of inner wall go at 11 mm/s, and with the slips
copied 131 and 131. Bridge lines slowed at their ends on `counterbore` with
18 mm/s for a line half supported: 398 mm there, 394 here, of 1546 and 1543.
With `over_support_surfaces` walls and undersides over air that come to lie
on support are laid as the wall or bottom they are part of, with
`over_support_flow` and `over_support_speed`: everywhere with automatic
supports but under blockers, only in enforcers with manual ones, and not
where the supports leave out a short bridge. On `mushroom` 1953 mm of fill
and 233 mm of wall are named so in both, at the same speeds, and on
`capblocker` and `capenforcer` (half the cap) 962 and 116 mm, and 976 and
117 mm, in both.
With `adaptive_pressure_advance` the filament's measurements give each wall
and line its own pressure advance, by its flow and acceleration
(`edge-gcode` `adaptive.rs`), once the layer's speeds are settled. On
`mushroom` with flow ratios of 1 every feature is laid at the reference's
values to 0.001; on a plate with tool changes (`mcbrim_test`) 3646 commands
there and 3776 here. Three things are not as there: a wall's average flow
counts the flow ratios (0.036 for 0.035 at a ratio of 0.98), a fan command
before a wall does not make it take the speed of the feature before,
and a vase gets it too. Measurements that can't be used leave the filament
its own value.
Infill is not all a port yet: solid lines are joined along
the walls in sweep order, each to its neighbour on the next row no
further than three spacings, as the reference's rectilinear fill joins
them since aceRage/EdgeSlicer#968 (before it, whatever the distance).
Monotonic lines follow the reference's
rule but not always its order: of the orders the rule allows the
reference looks for a short one with an ant colony run on random
numbers, and here the shortest is worked out exactly for up to twelve
regions and the best of the nearest-next orders is kept for more.
Where the reference tells two rows are beside each other by following
the outline between them, here they are when they overlap. A bridge reaches 0.4 mm onto each support where the reference's
reaches 0.8 mm, a bridge over infill is turned the other way from the
reference's where the vote between the two directions of a grid is close
(below, under Bridges over infill; 17 of 52 patches measured),
narrow parts of top and
bottom surfaces get no gap fill
(`gap_fill_target`), and eight of the
reference's sparse patterns are not laid (below). Gap closing runs across objects, so two separate objects closer than twice
the radius merge; the reference closes within one object only.

Clipping: clipper2-rs, a port of Clipper2 2.0.1, does it; the reference has 3.0.0
with changes of OrcaSlicer's. Outlines are moved outward and inward by a port
of the reference's own (`edge-clip/src/grow.rs`), since the older one leaves
corners that turn inward up to 0.05 µm along their side. That is nothing in
a print, but decides which points of a round outline are left out when it is
simplified and so which ends of its sparse lines are joined: a 27 mm cylinder on
the U1 took 1986.6 mm of filament for its grid against the reference's 1974.5,
and takes 1974.2 now. `vendor/clipper2-rs` is a copy of the crate with what
3.0.0 does otherwise in its booleans: a crossing goes to the nearest unit, two
lines that leave one point are put in order there, and a hole or an island that
rounding twists over stays where the input shows one. Of 45 957 random unions,
differences and intersections all come out as the reference's library has them
in every coordinate. Rings thinner than a nanometre, which the reference keeps,
are then left out here as rounding residue.
The ground round open lines is clipper2-rs's.
A line's width and spacing are counted in whole nanometres as the reference
counts them, in floats and with what is over dropped (0.42 mm is 419999; a
width given as 105% of a 0.4 mm nozzle comes to 420000, there and here), and
the walls are moved in by halves of those. That settles the same ties: with
`enable_arc_fitting`, where the outline is thinned only after the walls, the
cylinder's grid differed on 98 of 127 layers on the Centauri Carbon and does
on 11 now (102 and 7 on the U1).

Normal supports are laid as the reference lays them but for some of its
slips (body stops a layer low beside a contact with no dense part, layers
are left out under a part that starts in mid-air, and what hangs one layer
over the bed gets its support beside it instead of under it). The air over
them is the nearest number of whole layers, and one where
`support_top_z_distance` is less than half a layer but not 0, as 0.2 mm in
0.5 mm layers (2026-12-26). Tree supports
are a port of the reference's organic trees and of its older styles, read
against them line by line on 2026-12-25.
What still differs in the older ones: a branch that moves by more than half
a line on a layer has a second wall there whatever way the support line's
width is given; the reference reads one in per cent as so many mm and then
never lays it (TreeSupport.cpp l.2415; the U1's 105 %: 1 to 2 % of a small
print, 0.00 % apart with 0.42 mm); on a raft the body under their
feet is a line wider, which the reference means and does by a nanometre
(TreeSupport.cpp, `offset_ex(first_non_raft_base, ...)` in mm); they are
laid on the part's layers alone; and points painted to be held up on a
wall get no branch of their own. In all of them an enforcer over an
upright wall holds up only what hangs over: the reference also takes
slivers of no area there, where two layers' outlines were rounded apart,
and lays branches to them. The outline of an object in several regions
(a modifier, a height range, paint) lies ten nanometres outside its
walls' own, as `Layer::make_slices` leaves it: small, but trees stand by
it, and a plate of one with a modifier went from 1.2 % off to 0.03 %.
Paint is cut from the layers' own outline, simplified by 2.5 micrometres,
and not from the one before that (2026-12-30): where two colours met it
left steps of up to two micrometres, and each held a branch. Nor does the
outline keep the corners two regions have where they meet on a straight
edge. mm of support, ref / before / now: a 3DBenchy at 0.8 painted in
three on the CC2 980 / 888 / 988, on the H2D (hybrid) 838 / 922 / 834, in
four from the U1's 0.6 mm nozzle (hybrid) 1083 / 1054 / 1083.
The organic ones are the reference's to the unit through the tips, the
way down, the branches' tubes and their slices (in the reference's
single precision, where it has that): over 63 prints of 21 kinds the
filament of the supports is within 0.17 % on average and 1.2 % at most.
What still differs there is on purpose, three slips of the reference
that are not copied: a smallest feature size given in per cent is read
as so many mm; the smoothing of the branches never sees what of the part
lies below a ball; and of a notch between branches with one long side it
moves the wrong end of the cut. (With the three copied, for a trial,
0.04 % were left.) Layer by layer, 2026-12-27, the differences of every
layer added up: the 3DBenchy, the Stanford bunny and the Voron cube on
the U1 4.3, 0.34 and 0.84 %, the 3DBenchy and the cube on the X1 Carbon
0.20 and 1.0 %; with the three copied 0.01, 0.03, 0.16, 0.01 and 0.27 %.
Nearly all of the 3DBenchy's is the first of them, one branch that goes
another way round, and most of the cube's the second.
A second overhang on a layer joining a cluster is supported, as in the
reference since aceRage/EdgeSlicer#984 (TreeSupport.cpp
`detect_overhangs`; before it, never). The smoothing pushes a ball clear
of the part by the square of the distance, as the reference does (it
reads like a slip, but moved the distance itself the balls swing back
and forth instead of settling, and the support comes no further from the
part).

## Comparing with the reference

```bash
cargo build --release
target/release/edge-parity reference/EdgeSlicer/tests/data/cylinder_drawcut.3mf \
  --reference /path/to/EdgeSlicer.app/Contents/MacOS/EdgeSlicer --svg overlay.svg
```

It slices the project with both, reads both G-code files, and reports time,
filament, path length by feature, and how far walls and layer extents differ
layer by layer; `--svg` draws one layer of both toolpaths over each other.
It also sets side by side how each feature is printed: speed, line width,
plastic per millimetre, acceleration and fan, on the first layer and on
the rest, with a mark where the two differ; and the print time at the
speeds written, and the temperatures set along the way. A wall printed
five times too fast shows there and nowhere in the lengths.

Then the printer's templates, line for line, layer by layer
(`templates.rs`): the start and end G-code, the layer change, the
timelapse and a tool change on the tower up to its rows, the moves the
templates make kept and the toolpaths' left out, with the differing
stretches and how often each kind of line differs. Left out as different
by design or not done: progress (`M73`), the objects' labels for
skipping, the width and height tags, and a feed rate already in force
inside custom G-code, which the reference's writer drops.

Last it gives the print time each file states, and times both files with
this engine's estimator, each planned both ways. The reference's own
file planned the reference's way should come to the reference's own
figure: that is the standing check on the port. On 2026-11-10 it did, to
the second, on every file sliced with the U1's presets (13m 17s, 14m 59s
against 15m 00s, 19m 42s, 24m 38s, 42m 32s), and within 1% on the
Centauri Carbon's, whose files have arcs that were then cut up a little
differently here. An arc is now cut into the straight moves the
reference's estimator cuts it into (GCodeProcessor.cpp `process_G2_G3`:
chords within 0.0125 mm of the arc, or for Marlin 2 as its `plan_arc`
does), and on 2026-11-11 the Centauri Carbon's files came to the
reference's figure to the second as well, eight of them, box-shaped and
round (5m 15s to 23m 39s; the bridge was 7m 15s against 7m 14s before,
the shelf 10m 48s against 10m 42s). Planned as Klipper plans, an arc is
cut as Klipper cuts it, into moves a millimetre long (the default
`resolution` of its `[gcode_arcs]`). This engine's own files, planned the same way, came to
15m 02s against 15m 00s on the cube with the U1's presets, 7m 15s
against 7m 15s on the bridge with the Centauri Carbon's and 93m 51s
against 94m 14s on `cylinder_drawcut.3mf`. Planned as Klipper plans,
with the cruise ratio of a half that both printers' profiles set, the
same files take 0.4 to 2% longer; at a ratio of three quarters, 2 to 8%.
No figure has been checked against a clock on a printer yet.

### Random settings

```bash
target/release/edge-parity cube.3mf steps.3mf twotone.3mf --reference /path/to/EdgeSlicer \
  --random 100 --seed 1
```

With `--random` the projects are sliced that many times in all, each time
with one to three process settings (`--most`) changed at random, and what
comes out differently is listed by the settings it takes
(`crates/edge-parity/src/random.rs`, `judge.rs`). The settings, their
ranges and their choices are those of `settings_pages.json`; a number is
drawn near the one the project has, and half the cases take their settings
from one group of the pages, its switch among them, as most settings do
nothing until another is on. `--settings a,b,c` draws only those,
`--random-case N` runs one case of a seed again, and `--keep DIR` leaves
the project and both files of every case that differs. A case takes the
reference two to three seconds; a hundred, six side by side, came to 47 s.

A case that differs is made smaller first: every change the difference
does not need is put back. A setting this engine has a note about is taken
out of the draw and counted, and a project's differences with its own
settings are said once and left out. Before anything is drawn, five
mistakes are planted in each project's own G-code (a layer left out, 3%
too much plastic, speeds 10% up, lines 5% wider, outer walls called inner)
and the batch stops if one is not found. What it does not look at: where
lines lie, the templates' lines, and anything that depends on the filament
or printer presets, which are not drawn from. An unchanged result says the
amounts, speeds and times agree, not that the paths do.

Tried on an engine built with three settings held on purpose (`wall_loops`
at 2 at most, `skirt_loops` at 0, `bottom_shell_layers` at 3 at most): 36
cases over twelve settings named the first two and no setting that was
right. The third was not named, because no draw put it above 3: a batch
speaks only for the values it drew.

`--each-choice` in place of `--random` draws nothing: each project is
sliced once with every other choice of every setting that has choices, and
with every switch turned, of the process, the filament and the printer
alike. A setting with a number is not touched. It is for a choice that is
read and then does nothing, or the wrong thing, for one of its values.
Lengths and times count from 2 % on; what a project differs in already
counts again where a choice moves it by 2 % more; and a choice that changes
one slicer's commands and not the other's is listed whatever its size. What
changes neither is listed too: that project does not show it, and it was
not tried. So the part has to have what the setting is about:

```bash
python3 tools/make_fixture.py part.3mf u1.3mf sampler
python3 tools/make_fixture.py held.3mf u1.3mf mushroom enable_support=1
target/release/edge-parity part.3mf --each-choice --jobs 2
target/release/edge-parity held.3mf --each-choice --jobs 2 \
  --settings support_style,support_base_pattern,support_interface_pattern
```

`--each-number` is the same for what has a number: every width, speed,
share, count and angle once, at a value well off the project's (half as
much again, or six tenths where that is more than it takes; one that is off
is turned on), and `--settings wall_loops=4,seam_gap=30%` tries the values
given. `tools/make_number_parts.py OUT_DIR PROJECT.3mf` writes parts that
show the numbers no ordinary part does (`tools/number_parts.txt`: a shape,
what is set on it, the numbers and their values), with that project's
printer and presets; on such a part only its own numbers are tried, and one
the printer cannot print is left out. Both
also list the commands other than moves (temperatures, pressure
advance, limits) that a change brings to one slicer's file and not to the
other's.

The first two batches, 2026-12-22, ten small parts with the U1's presets,
250 cases: 221 the same. Mended since, which made it 227, and 226 with the
first of the two purposely different below:

- `sparse_infill_density` 0: solid fill over the empty inside is laid as an
  internal bridge, as in the reference; it was ordinary solid fill.
- `raft_layers` with supports off, and `timelapse_type` 1 (smooth) in one
  filament: the reference lays the raft, and a prime tower for the photos.
  Both are printed since, the tower on every printer that can take the
  photos; where it is not Bambu's the reference lays one layer.
- A wall over air was as wide as the inner walls, whatever laid it. With
  walls of changing width it now keeps its own, less what `bridge_flow`
  takes off, and a vase's is as wide as an inner wall would be, though it
  has none (0.013 to 0.024 mm on `mushroom`).
- On a plate of objects of unlike layer heights a wall over air was taken for
  a slab of several layers wherever the plate's step was smaller than the
  wall is high, and laid as wide as an outer wall. It is as wide as an inner
  one, or a round thread with `thick_bridges`, like any other (two shelves on
  the Centauri Carbon, layers of 0.28 and 0.2 mm: 3.378 mm of filament at
  z 3.28 in both, 3.118 before).

The prime tower on the first layer with `first_layer_travel_acceleration`
set went at that in the reference and at the first layer's own here; since
2611c93e95 the reference lays it at the first layer's own as well (500
against 500 mm/s2 on `mcbrim_test.3mf` with it at 6000).

A bridge over an empty inside runs the short way, where the walls nearest
the outline voted for the long one: found here, and since 827e151b7e the
reference turns it as well. On `steps` (U1, nothing inside) both lay 2776
mm of bridge over infill; the reference laid 4210 before.

Not mended:

- 2026-12-23, seed 9, 120 cases over eight plates with paint, modifiers,
  supports, High Flow and nozzles of two sizes: 104 the same and 6
  different, none of them new; two, the last layer of an object that is
  not the tallest and `flush_into_objects`, are mended since. The others:
  - `alternate_extra_wall` lays 14% less solid infill here on two objects in
    two filaments.
  - `default_acceleration` 0 on a P2S still has the walls' and surfaces' own
    accelerations written here, and none there.
  - `sparse_infill_density` 0: the layer time slows each filament's walls by
    other amounts. That is the reference's: where two filaments ask for the
    same `slow_down_layer_time` it slows the second further (CoolingBuffer.cpp
    `slow_down_to_feedrate` forgets the time its travels take). Two blocks on
    an H2D asking for 14 s go at 69 and 56 mm/s there and both at 63 here,
    and here at 68 and 56 with that put in.
  - `layer_time_speed_smoothing` on two shelves spreads a difference that is
    there without it: layers slowed for their time have walls and infill at
    other speeds. Since mended for the most part: it came of the seams, which
    were not lined up on objects of different layer heights, so that a loop
    begun at a corner took less time than one begun on a straight side. In
    layers of 4 s of short lines, which never get past speeding up, 0.03 s
    more on the way moves the speed by up to a quarter. On such a plate (0.2 and
    0.12 mm layers, 83 of them) 30 layers were apart in speed and 12 are; both
    sides take the 4 s asked for in every one, within 0.03 s, and what is
    left is the order islands and fill lines are taken in.
- Not looked into: speeds with `zaa_enabled` on `comb` and at a layer
  height of 0.23 mm on `twotone`, longer travel in the reference in three
  cases, and the print time (4%) at a `travel_speed` of 1 mm/s.
- With its own settings `bands` has walls at 42 mm/s in the reference and
  68 here, above the first layer. Not looked into.

The reference binary has to be built from the commit `reference/EdgeSlicer`
is pinned to, or the comparison is with something older than the source
this engine is written against. Until 2026-11-10 the Mac mini's build
was from 28 October (`cb41c97a2e`), 948 commits behind the pin. It has
been rebuilt at the pin (`156e9591fe`, which calls itself 2.4.9.0) and
every figure below is against that build, as is the table of defaults in
`edge-config`. Three things changed with it. The reference lists 33 more
settings. It prints bridges at the bridge speed when
`slowdown_for_curled_perimeters` is on, as this engine does, where the old
build used the last overhang speed. And plate 1 of `mcbrim_test.3mf` came
out differently (8.8 m of bottom surface where the old build laid 22.9 m,
and sparse fill where it had none). Nothing else moved: a cube, a deck
across two posts, a 6 mm tower and two supported parts, each with the U1's
and the Centauri Carbon's presets, gave the same lengths of every feature
from both builds.
The reference takes about two seconds to start and exit whatever it is asked
to do, so its time is also taken from its own log.

Results, 2026-11-10, Mac mini, reference build 2.4.9.0, best of 3:

| Project | Reference work | This engine | Walls, per layer | Filament |
| --- | --- | --- | --- | --- |
| `cylinder_drawcut.3mf` (389 layers) | 0.41 s | 0.086 s | under 0.01% apart | -0.3% |
| `stabilizer_v1.3mf` (499 layers) | 0.87 s | 0.163 s | 0.85% apart | -43% (no supports) |
| `twopart_groups.3mf` (60 layers) | 0.18 s | 0.010 s | under 0.01% apart | -2.7% |

Time from loading to the G-code written, best of 5 on all 18 cores,
2026-11-11, against the reference's own work as its log has it: the
3DBenchy (`benchy_u1.3mf`) 0.63 s against 2.77 s; `mcbrim_test.3mf`
plate 1 (16 layers, eight painted objects of 85,000 triangles, seven
filaments, supports, a prime tower) 1.65 s against 2.66 s, plates 2
and 3 0.57 s and 0.55 s against 1.31 s each. Plate 1 took 2.8 s before
a pass for speed, which measures in its stages (`edge slice --timings`)
the first island's offset of the layer above kept for the rest, travel
inside the part asked of the cells it is sorted into, every filament's
layers and every object's visibility worked out side by side, the
triangles' corners kept in the leaves of the ray tree, and the seams'
visibility measure made beside the slicing; none of it moves the
G-code. On one thread plate 1 takes 15.2 s (16.7 s before): painting
6 s, the visibility measure 3.4 s, finding where parts meet 1.2 s.

Whole runs, start to end, 2026-12-25, after a second pass for speed over
whatever went through a whole layer for each line, hole, island or piece
of paint (U1 where no printer is named; the reference takes 2.1 s to
start and end alone; other work was running):

| Project | CPU, 1 thread | | Wall clock, 18 threads | | Peak memory | |
| --- | --- | --- | --- | --- | --- | --- |
| | C++ | here | C++ | here | C++ | here |
| 220 x 200 x 60 mm, gyroid | 37.9 s | 17.1 s | 11.1 s | 4.6 s | 5391 MB | 1376 MB |
| The same with crosshatch | 30.6 s | 14.4 s | 8.1 s | 3.8 s | 3319 MB | 967 MB |
| 400 cells with walls of 0.6 mm | 23.1 s | 14.1 s | 11.2 s | 3.7 s | 1225 MB | 574 MB |
| 40 x 40 cells, Centauri Carbon | 3.32 s | 1.75 s | 3.1 s | 0.6 s | 410 MB | 162 MB |
| 256 small pins | 8.83 s | 5.56 s | 4.1 s | 1.9 s | 605 MB | 233 MB |
| 30 small parts | 17.4 s | 13.3 s | 5.1 s | 2.1 s | 792 MB | 369 MB |
| 2 million triangles | 11.2 s | 9.70 s | 5.1 s | 2.1 s | 952 MB | 1220 MB |
| The 3D bunny | 7.18 s | 5.23 s | 4.1 s | 0.9 s | 541 MB | 231 MB |
| The bunny, Arachne walls | 15.2 s | 11.6 s | 3.1 s | 1.4 s | 557 MB | 189 MB |
| The bunny, organic trees | 14.0 s | 14.6 s | 5.1 s | 2.4 s | 1048 MB | 440 MB |
| Four colours, prime tower | 8.84 s | 7.98 s | 3.1 s | 1.3 s | 404 MB | 198 MB |
| 3DBenchy, X1 Carbon | 2.59 s | 1.92 s | 2.1 s | 0.4 s | 183 MB | 172 MB |
| `mcbrim_test.3mf` plate 1 | 9.73 s | 8.67 s | 4.1 s | 2.0 s | 358 MB | 635 MB |
| 100 small boxes, copies of one | 0.60 s | 0.15 s | 2.1 s | 0.2 s | 219 MB | 45 MB |
| A vase painted with an airbrush | 18.9 s | 25.4 s | 6.1 s | 6.6 s | 1126 MB | 1086 MB |

Plate 1 and the hundred boxes are timed with copies sliced once: the
boxes took 2.17 s on one thread before and 145 MB, plate 1 of
`mcbrim_test.3mf`, where two of eight painted objects are copies, 11.6 s.
The vase took 49.9 s before the patches of a face were joined by their
sides, the shreds a steep side shows left out before they are opened, and
the refit kept to the islands round the piece it moves. It still is more
work than for the reference: this engine gives what no line fits in to a
colour that lays it (the reference leaves a slot).

By feature, in metres of extruded path, reference against this engine:

| Project | Overhang wall | Internal bridge | Internal solid fill | Gap fill |
| --- | --- | --- | --- | --- |
| `cylinder_drawcut.3mf` | none | 11.22 / 11.22 | 61.04 / 61.04 | 0.02 / 0.02 |
| `twopart_groups.3mf` | 0.16 / 0.16 | 1.16 / 1.16 | 6.38 / 6.38 | none |
| `mushroom` fixture | 0.23 / 0.23 | 1.99 / 1.99 | 10.93 / 10.93 | none |
| `mcbrim_test.3mf` plate 2 | | 2.60 / 2.66 | 24.29 / 24.58 | |
| `mcbrim_test.3mf` plate 1 | 0.10 / 0.06 | | | 8.28 / 9.98 |
| `mcbrim_test.3mf` plate 2 | 0.03 / 0.03 | | | 4.95 / 5.03 |

Supports and the automatic brim are compared on parts written by
`tools/make_fixture.py`, with normal supports turned on:

| Part | Support body | Dense layers | Brim |
| --- | --- | --- | --- |
| `mushroom` (a cap on a stem), normal | the same | the same | none in either |
| `shelf` (a shelf over a plate), normal | the same | the same | none in either |
| `tower` (6 x 6 x 80 mm) | | | same length, same reach (5.63 mm) |
| `bar` (200 x 10 x 30 mm, PLA) | | | same length, same reach (7.42 mm) |

Normal support lines come as close to the part as the reference's
(0.54 mm). They put support on the same layers as the reference,
with the same layers of air above and below. Tree supports are compared
below.

What hangs so low that the gap set leaves no room under it is not
supported. The reference leaves it too, but with
`independent_support_layer_height` off it lays a support on the bed that
touches it: 11.7 mm of filament on a Centauri Carbon under a plate of 24 by
24 mm on a foot one layer high, none here.

Under what hangs near the bed the dense layers go down to the bed itself
(2026-12-24; before, all of the first layer was body). They are as wide
and as far apart there as above it, and the body beside them spreads out,
but not over them (SupportCommon.cpp `generate_raft_base`). On a 27 mm
ball on a U1, support filament on the first layer in mm, reference /
before / now:

| | Body | Dense |
| --- | --- | --- |
| Threshold 44 | 47.87 / 58.44 / 47.88 | 5.73 / 0 / 5.73 |
| Threshold 30 | 27.61 / 38.45 / 27.62 | 5.73 / 0 / 5.73 |
| Threshold 50 | 53.89 / 64.77 / 53.89 | 5.73 / 0 / 5.73 |
| Snug | 27.36 / 37.37 / 27.37 | 4.73 / 0 / 4.73 |
| No dense layers | 58.14 / 58.44 / 58.20 | |

The layers above are the same to 0.01 mm, but for one. Where the highest
contact has no dense part, as on a slope that is only just held up, the
reference lays nothing on that contact's own layer, so that 0.4 mm are
left under the ball with a distance of 0.2 mm set
(`raft_and_intermediate_support_layers`: body only up to the contact's
bottom). Here the support goes up to the distance set: 3.65 mm against 3.45.

`support_interface_loop_pattern` (set by Bambu's "0.20mm Bambu Support W"
process) edges a normal support's top contact with a loop where it faces
the overhang, as the reference's `LoopInterfaceProcessor` does with one
loop (Support/SupportCommon.cpp; 2026-11-16, `crates/edge-support/src/loops.rs`):
hexagons 1.5 line widths across are set along each outline of the
contact that comes within half a line of the overhang, three radii
apart and at most one a stretch of outline, cut out of it, and what is
left within 1.5 mm of the overhang is laid as interface before the
contact's fill, which keeps 1.1 radii off it. The loop goes round the
dense part of the contact alone, and a ring's two outlines are cut as one
(2026-12-24; the ball above, interface over the first layer: reference
78.89 mm, before 95.91, now 78.61). With dense tops only, as
there; tree supports have none (the reference's trees carry no
overhang outline for it). On the X1 Carbon `mushroom` with that
process, both lay the loop round the stem on the contact layer
(z 10.2) with the same extents (x 122.44 to 133.56, y 120.44 to
131.56), and since 2026-12-25 the hexagons at the same places (support
interface 2.69 m there and 2.68 m here with the X1C's "0.20mm Standard"
process and the loop).

Under a thick bridge a normal support keeps its interface here. With
`thick_bridges` on and `independent_support_layer_height` off the
reference cuts it back wherever the bridge's round thread hangs into the
gap (`trim_support_layers_by_object`), which on `mushroom` leaves 0.79 m
of interface under the whole bridge; here it is 2.68 m, as without thick
bridges.

On `mcbrim_test.3mf`, printed in up to six filaments, tools are taken in
the reference's order on every layer of plates 1 and 2 (plate 2 sets its
own order on the first layer), and on every layer but the first of
plate 3, with the same number of tool changes (28 on plate 1, 50 on
plates 2 and 3). All three of its plates slice. It is a flat part
3 mm thick covered in lettering. The prime tower is the reference's
length on every one of its twelve layers on all three plates, to within
half a millimetre a layer (39.87 m against 39.87 m on plate 2), with the
same rows, frame and gaps in its wall; its top layer, which has one
change where those below have five, is as shallow as that needs and sits
in the middle, as the reference's does. Plates 2 and 3 carry 0.3% more
filament than the reference (they carried 7.9% less before the tower had
its ribs and stepped brim). On the two-colour test, whose filament is rammed,
the first layer of the tower is the reference's length to a tenth of a
millimetre (2251.4 mm) and stands on the same ground; the tower is 1.4%
under in all, the reference filling out each block where it starts
tool changes at different places. Top surface is within 1.3%, bridges
over infill 9% over (they were 78% under, when a colour that starts
part of the way up was not bridged over the colour beneath), solid fill
3% over and sparse fill 4% under.

The parts on plate 1 are painted as well as made of parts in different
filaments, and the paint is now read. The plate has the reference's 28
tool changes and its four filaments (it had both before, from the
parts alone), filament over the whole plate is 0.5% under (it was 0.8%
over) and the prime tower is the same to the centimetre. Layer by
layer and tool by tool, what each tool feeds is 9.2% away from the
reference's in all, where it was 11.3% before the paint was read: on
the middle layers the border between two colours has moved in from the
rim to where the reference has it, and the tool that prints the rim
feeds 1186 mm there against the reference's 1398 mm (it fed 1027 mm).
What is left: between the bottom shell and the inlays the reference
lays small loops of wall that are not here, 49 of them on the fifth
layer. They are walls round the cracks between parts described above:
each is as wide as two half walls and as long as its crack, they stand
on the border between two parts, they are there only with the paint
(with it stripped from the project the reference lays none), and they
start above the bottom shell, where the bottom face's paint keeps the
two sides different colours. And the reference fills narrow parts of
the top surface with gap fill (405 mm against 310 mm for the inlays'
tool on their top layer). The plate takes 1.4 s to slice on 18 threads (0.7 s of it
the painting: eight objects of 85,000 triangles each), and 1.65 s with
its G-code.

Top and bottom surfaces now come to the reference's length within 0.1%,
at the same pitch and width, on the cube, the deck, the tower and the
mushroom with both printers' presets and on the cylinder (they were 2 to
26% over). A full layer of solid fill inside the part does too: 907.9 mm
against 907.0 mm on the cube. Over a whole part solid fill is within
0.2% on the cube, the deck, the shelf, the mushroom, the two-part
project and the cylinder (it was 1 to 5% under, for want of the band
under the first bridged layer) and 2% over on the tower. Small gaps
left inside solid fill are not filled.

Monotonic surfaces are now swept in order. On the three plates of
`mcbrim_test.3mf`, counting the lines of a surface laid between two
already down on the layers looked at (the first, the eleventh and the
last): 13 on plate 2 and 10 on the eleventh layer of plate 3 before,
none now, as in the reference's files; 19 on the eleventh layer of
plate 1 before, none now. A blade's top surface comes out in the same
pieces as the reference's, with the same number of lines (190 against
189) and of long moves between them (6 each).

Sparse fill comes to the reference's length within 1.5% on the cube, the
deck, the tower and the two-colour test with both printers' presets
(the U1's grid and the Centauri Carbon's rectilinear), on
`cylinder_drawcut.3mf` (663.1 m against 663.4 m) and on
`twopart_groups.3mf`; it was 8 to 60% under on small parts with the
grid, and up to 25% out either way with rectilinear. On the tower and
the deck the paths are the reference's, line for line. On the cube two
joins of equal length are taken in another order, which leaves one path
as two. Filament over the whole part is now within 0.6% on the cube,
the deck and the tower for both printers (the tower with the U1's
presets was 18% under). Each object's pattern is laid through that
object's own middle, as in the reference; it used to be through the
middle of everything on the plate, which put the lines of every object
but a lone one somewhere else than the reference's.

Walls of changing width. `edge-arachne` is a port of the reference's
Arachne (src/libslic3r/Arachne): the outline is prepared as
`WallToolPaths` prepares it, cut into the trapezoids of its Voronoi
skeleton (`SkeletalTrapezoidation`), the number of lines that fit is
decided along the skeleton by the reference's beading strategies, each
change in that number is given a stretch of skeleton to happen over,
and the lines are laid across each trapezoid, joined end to end and
simplified. A diagram that comes out broken, or does not come out, is
built again for the outline turned by a few odd angles, as the
reference does. The reference's outlines are in their object's own
coordinates, measured from the middle of the object's box, and its
diagrams are made there; this engine's outlines are in the plate's, so
the diagram is made of the outline measured from the middle of its own
box, its vertices rounded to the grid there and then moved back, and
an outline is turned about that middle. Where on the plate an object
stands then makes no difference to a diagram. It did: the Voron design
cube's notched layers, 49 to 79 mm from the origin with two edges a
nanometre out of line, gave a broken first diagram (in Boost.Polygon's
library as well, fed the same numbers) and were built turned. Over the
reference projects and the parts compared here that was 27 outlines in
36 325, all but two of them that cube's; about their own middle all
36 325 come out sound the first time. On the cube the walls moved
nearer the C++ slicer's (with the U1's presets, over the layers that
changed, the walls' lengths are 0.50 mm from the reference's in all,
where they were 0.83 mm); elsewhere a wall here and there moved by a
few hundredths of a millimetre, as near the reference's after as
before. The rest of the skeleton is still worked out in the plate's
coordinates, and a node of it can lie a nanometre or two from where
the reference's arithmetic would put it. With the
U1's presets and `wall_generator` set to `arachne`, C++ slicer against
this engine, walls in metres:

| Part | Outer wall | Inner wall |
|---|---|---|
| 20 mm cube | 7.82 / 7.82 | 7.44 / 7.44 |
| tower | 8.90 / 8.90 | 7.63 / 7.63 |
| mushroom | 4.16 / 4.16 | 3.83 / 3.83 |
| shelf | 4.22 / 4.22 | 3.83 / 3.91 |
| `mcbrim_test.3mf` plate 2, lettered | 21.08 / 21.12 | 18.13 / 18.19 |
| `mcbrim_test.3mf` plate 1, painted | 44.18 / 42.34 | 37.18 / 36.28 |
| small posts (`tools/make_fixture.py`, `studs`) | 1.12 / 1.12 | 0.59 / 0.59 |

The posts are 0.4 to 1.3 mm across. A middle shorter than 0.02 mm that
runs up to the widest spot is no middle (`filterCentral`): the part gets
a dot there. The only line of an outline is kept however short, as a dot
where it is shorter than one (`removeSmallLines`,
`keep_last_printed_line`), so a nearly square post is not left out.

On the lettered plate a layer's walls are within half a percent of the
reference's in length on average, and laid over one another the two
engines' lines coincide through the thin strokes, where the widths
change. A loop is a loop whatever its widths: one whose width changes
carries its width at each point, is ordered and given its seam by the
writer as any wall is, and is laid from the seam as pieces end to end,
each of one width, cut where the width has drifted by 0.05 mm
(`thick_polyline_to_multi_path`). `only_one_wall_top` is followed as
the reference follows it: the
outer wall is made alone, the top surface inside it is found from the
layers above and below, and the inner walls go round what is left; on
the lettered plate the top surface is then 4.47 m against 4.54 m. The
painted plate's walls are 2 to 4% short of the reference's with classic
walls as well (44.38 m against 42.41 m): that is the painted regions
being split differently, not these walls. Not a port of the whole of
`process_arachne`, and what differs is said here:

- The walls that are not loops (lines down the middle of thin parts)
  are laid after the island's loops, whichever of walls and fill goes
  first, and begun where they happen to begin; where the inner walls go
  first, an inner one goes before the loops it lies against, so that it is
  not pressed in between walls that are down. The reference orders
  them among the loops by that rule and then by what is nearest
  (`getRegionOrder`). On `comb` with six walls 13 of 26 such lines went
  after the outer wall round them, on the U1, Centauri Carbon, X1C and H2D,
  and none does now or in the reference. Which of those that may be laid
  is the nearest the reference takes from the first point each has from
  the wall generator, where a loop is not begun: its seam is found later.
  On `comb` with four walls on the Centauri Carbon travel is 2.75 m there
  and 2.44 m here, the filament pulled back 99 times there and 100 here.
- An inner wall behind a seam in an inward corner begins in its own corner
  here. In the reference it misses it on such walls: the outer wall is
  held in paths of one width each, whose ends lie on each other, so the
  corner's next point is itself and gives no direction
  (SeamPlacer.cpp `extract_perimeter_polygons`, `place_seam`).
- With `inner-outer-inner` the reference first orders these walls by
  which lies against which (`reorderPerimetersByProximity`); here they
  are ordered by nesting, as the classic walls are, and then put in
  the same inner-outer-inner order.
- The check of a diagram that needs exact arithmetic
  (`is_voronoi_diagram_planar_angle`) is not here.

### Resin wells

`resin_well_mode`, the reference at 6ebfe26d14 against this engine: small
parts of boxes, 3 layers deep at 0.2 mm, compared by layer, tool and kind of
line (length, filament, and how far the lines reach). A line is off when its
length is off by more than 3 mm and either its filament by more than 3 % or
its reach by more than 0.15 mm. The cube of 30 mm with its highest top
lowered takes 1006.4 mm of filament in both.

| Printer and parts | Slices | With lines off | Filament, off by at most |
|---|---|---|---|
| U1, every mode on a cube, steps, a top with a hole, a plaque with a letter in one and two filaments, a tray, an inlay, a bar, thin plates | 29, and 13 refused by both | none | 0.02 % |
| U1, one setting more each: ironing, one wall on tops, fuzzy skin, a raft, both wall generators, Z contouring, offset layers, elephant foot, no top shell or density, locked zag, seam gap, scarf seam, compensations, supports, a prime tower and others | 52 | 4, all in internal bridges or fuzzy walls | 0.11 % |
| U1, wells on one of two objects, a part, a modifier, a height range; two objects nested; by object; a vase | 12 | 1, an internal bridge | 0.02 % |
| Centauri Carbon, X1 Carbon and H2D, five modes on four parts | 21 | none | 0.03 % |
| U1 and H2D with a 0.8 and a 0.4 mm nozzle, layers of 0.2 mm, and of 0.1 and 0.12 mm in slabs | 46 | 7, in internal bridges and what lies beside them | 0.27 % |
| U1, faces painted in a second filament or a mixed one, parts in a mixed one | 24, and 3 refused by both | none | 0.01 % |

### Fine detail

`fine_detail` and the two minimums of odd and even walls, reference against
this engine, `finetext` of `tools/make_fixture.py` (fins 0.08 to 0.8 mm
thick, a wedge, a tube with a wall of 0.25 mm and letters in strokes of 0.3
and 0.2 mm), walls in mm above and with lines under the usual narrowest
(0.383 mm wide with a 0.4 nozzle at 0.2 mm layers, 0.191 with 0.2 at 0.1):

| Printer, walls | `fine_detail` | Walls | Of them thin | Narrowest |
|---|---|---|---|---|
| U1 0.4, `arachne` | `off` | 3661.7 / 3661.7 | 0 / 31.7 | 0.383 / 0.377 |
| | `balanced` | 3661.7 / 3661.7 | 1742.0 / 1776.2 | 0.283 / 0.283 |
| | `fine_text` | 3748.1 / 3748.1 | 1831.2 / 1866.6 | 0.223 / 0.223 |
| U1 0.4, `classic` | `off` | 2235.3 / 2235.3 | 468.5 / 468.5 | 0.379 / 0.379 |
| | `balanced`, `fine_text` | 3739.6 / 3726.8 | 1647.4 / 1635.8 | 0.195 / 0.170 |
| U1 0.2, `arachne` | `fine_text` | 12229.9 / 12229.9 | 818.7 / 870.8 | 0.111 / 0.111 |
| Centauri Carbon 0.4, `arachne` | `fine_text` | 3749.6 / 3749.6 | 1831.4 / 1866.7 | 0.223 / 0.223 |
| Centauri Carbon 0.2, `arachne` | `fine_text` | 11890.8 / 11890.8 | 778.2 / 827.6 | 0.111 / 0.111 |
| X1 Carbon 0.4, `arachne` | `fine_text` | 3648.6 / 3648.6 | 1831.2 / 1865.9 | 0.223 / 0.223 |
| X1 Carbon 0.2, `arachne` | `fine_text` | 12012.9 / 12013.1 | 1814.2 / 1908.9 | 0.111 / 0.111 |

With fine detail on, thin lines go at 50 mm/s at the most in both. Set on an
object, on parts or on a height range, over a raft, and beside a second
filament with a prime tower the lengths agree as closely. A vase lays thin
parts too, with fine detail or `detect_thin_wall`, whatever `wall_generator`
says, and an object's own `wall_generator`, `min_bead_width` and the like
count when nothing else sets it apart from its neighbours. What differs:

- Where a wall goes over from one line to two its pieces are as wide as the
  line is on average there; the reference takes each piece at its wider end,
  0.02 mm more. 2% of the thin lines here (5 to 6% with a 0.2 nozzle) are such
  pieces, which come out under the usual narrowest and so go at
  `fine_detail_speed` too.
- Classic: 0.3% less, in the corners of the letters, where the middle of so
  thin a part branches; `detect_thin_wall` alone has the same difference.
- A wipe after an open line runs back over its last piece, not over all of
  it, so where the width changes near its end more of the pull-back is done
  standing still (with `fine_text` on the U1 99 of 329 retractions have such a
  rest, 60 of 320 in the reference).
- A wall over air goes by the line it is part of. The reference measures the
  thread over air, which is narrower than a wall's line whatever the wall, and
  holds every overhang wall to `fine_detail_speed` (`ledge`, `bridge_speed`
  90: 50 mm/s there, 90 here).
- The note of the percentages in millimetres on the process page is not here.

### Surfaces grown over what is beside them

`top_surface_expansion` carries top fill on under what rises from the
middle of a top surface, and `bottom_surface_expansion` a bottom or a
bridge over the parts it rests on, each `_direction` inward, outward or
both ways and with a `_margin` to the walls (PrintObject.cpp
`detect_surfaces_type`; `growth.rs` in `edge-infill`). A surface stays on
its island and inside the walls, and a bottom takes nothing from a top.
Where a surface keeps one wall and its fill takes the others' place (a
grown top one with `only_one_wall_top`, any with `only_one_wall_bottom`),
inner walls are not led round it: classic ones that run over it are left
out whole, and `arachne` ones are cut where it begins.

`table` in metres, C++ slicer / this engine (the bridge is over air):

| Set | Walls | Inner wall | Top surface | Bridge | Solid infill |
|---|---|---|---|---|---|
| one wall on tops | classic | 7.31 / 7.31 | 6.74 / 6.74 | 2.68 / 2.68 | 31.81 / 31.81 |
| the same, tops grown 3 mm | classic | 7.14 / 7.14 | 7.19 / 7.19 | 2.68 / 2.68 | 32.47 / 32.47 |
| | `arachne` | 7.61 / 7.61 | 7.19 / 7.19 | 2.67 / 2.67 | 32.48 / 32.48 |
| tops 2 mm inward with a margin of 0.3, bottoms 2 mm outward | classic | 7.75 / 7.75 | 6.40 / 6.40 | 2.68 / 2.68 | 32.37 / 32.37 |
| one wall on bottoms, grown 2 mm | classic | 7.75 / 7.75 | 6.22 / 6.22 | 3.10 / 3.12 | 32.42 / 32.43 |
| both kinds, one wall, grown 2 mm | classic | 7.14 / 7.14 | 7.10 / 7.10 | 3.10 / 3.12 | 32.90 / 32.90 |
| | `arachne` | 7.60 / 7.60 | 7.10 / 7.10 | 3.10 / 3.12 | 32.91 / 32.91 |

Walls are the reference's on every layer of these. With both kinds on, so
is every feature of `twotone` and `span`, with and without
`interface_shells`. Different on purpose: regions of which only some cut
their inner walls have walls of their own here, where the reference lays
all by the first one's setting; and where a bottom grown over a post meets
a bridge over that post's infill, the one over air has the ground (see the
overlapping bridges above), which is the whole of the 0.02 m in the table.

### Denser sparse fill below tops, and lines that turn back

`under_top_infill_layers` makes that many layers of sparse fill right
below each top shell as dense as `under_top_infill_density` asks, below
every exposed top or an object's highest alone (`under_top_infill_scope`),
passing over tops narrower than `under_top_infill_min_width`
(UnderTopInfill.hpp, `prepare_under_top_infill`; `reinforce.rs` in
`edge-infill`). Bridges over infill run out to the denser lines, and
`infill_combination` leaves those layers alone there. A pattern that sets
its own density gets none, as in the reference.

`sparse_infill_strategy` at `non_crossing` lays grid, triangles,
tri-hexagon, cubic and quarter cubic with lines that turn back where they
would cross (`fill_surface_trapezoidal`; `turning.rs`), their corners
rounded by `sparse_infill_smooth_factor`. Adaptive and support cubic lay
the outlines of their cells so too (`multiline_paths`; `bounce.rs`),
without rounding, as there.

`fill_multiline` lays 2 to 5 lines beside one another where a sparse
pattern has one, the walls so made as many times further apart
(`multiline_fill`, `fill_surface_by_multilines`, `multiline_outlines`;
`side_by_side.rs`): for every pattern laid here but `zigzag`, `crosszag`, `lockedzag`
and the plane-filling curves, which keep one line, with a note. Metres of
sparse fill on `steps` at 20%, and the share of ours by length within
0.01 mm of the reference's:

| Pattern | 2 lines | together | 3 lines | together |
|---|---|---|---|---|
| grid | 11.76 / 11.76 | 98.3% | 10.94 / 10.95 | 96.7% |
| grid, `non_crossing` | 10.28 / 10.28 | 98.9% | 9.64 / 9.64 | 98.1% |
| cubic | 10.85 / 10.87 | 99.4% | 10.98 / 10.98 | 99.8% |
| gyroid | 10.15 / 10.15 | 99.7% | 10.10 / 10.10 | 99.7% |
| honeycomb | 13.43 / 13.43 | 100% | 13.47 / 13.47 | 100% |
| 3D honeycomb | 9.76 / 9.76 | 99.8% | 9.52 / 9.51 | 96.0% |
| adaptive cubic | 7.64 / 7.64 | 100% | | |
| adaptive cubic, `crossing` | 7.53 / 7.64 | 94.7% | | |
| rectilinear | 10.56 / 10.59 | 93.1% | | |
| lateral lattice | 10.17 / 10.22 | 93.8% | | |
| crosshatch | 10.38 / 10.40 | 96.5% | | |
| quarter cubic | 12.49 / 12.01 | 53.3% | | |

Where they lie apart on rectilinear and the lateral lattice, walls are
joined along the opposite side of the part from the reference's, two ways
of the same length; the rest is not traced. Quarter cubic differs on
purpose: the reference leaves the shifts of its four sets of lines as they
are for one line, and its process page takes the setting back to 1 for this
pattern, but a project that holds more is sliced so: with 2 lines 8.5% of
its sparse fill lies on another line of the same layer, up to 60% of a
layer's, and 5.6% with 3; none does here, where the shifts grow with the
lines as OrcaSlicer's now do (#17547). Lightning's branches fall
elsewhere, as with one line (3.87 / 4.01, and 1.16 / 1.37 on `table`).

`gyroid_optimized` brings the gyroid's waves round sooner with height, up
to twice as fast, the sparser the fill (`compute_omega_factor`). The
reference draws them on a raster of 0.4 mm, this engine as the plain
gyroid's waves a quarter turn on, both to within 0.04 mm. Metres of sparse fill on `steps` at 10, 20 and 40%:
5.39 / 5.42, 9.98 / 10.01, 18.25 / 18.38; 97 to 99% of ours lies within
0.05 mm of the reference's.

`sparse_infill_rotate_template` and `solid_infill_rotate_template` turn
the fill from layer to layer in the reference's small language of angles,
ranges and curves (`calculate_infill_rotation_angle`; `turns.rs`), the
ironing and the bridges over the fill with it; the old switch
`rotate_solid_infill_direction`, which 128 of the library's profiles
still carry, is read as `0,90`. A share of the height (`+30/50%`) is of
each object's own. Metres of sparse fill on `steps` at 20%,
and the share of ours within 0.05 mm of the reference's:

| Pattern, template | C++ slicer / this engine | together |
|---|---|---|
| rectilinear, `+30` | 10.22 / 10.23 | 99.7% |
| the same on a raft of 3 | 10.22 / 10.23 | 99.7% |
| aligned rectilinear, `+360~100%` | 10.42 / 10.42 | 100% |
| zigzag, `0,25,50` | 10.14 / 10.14 | 100% |
| grid, `+30/50%` | 10.15 / 10.19 | 97.7% |
| gyroid, `+10/10` | 9.90 / 9.89 | 99.4% |
| honeycomb, `0,20` | 12.57 / 12.56 | 97.7% |
| crosshatch, `+15#5` | 10.03 / 10.04 | 97.7% |
| Hilbert curve, `0,30` | 10.61 / 10.60 | 99.7% |

Solid fill by `0,90` is 13.73 m on both sides and its ironing 7.19. Some
of the bridge over infill on the turned grid (2.75 / 2.59 m) runs in
another of the grid's directions, as on other near-square ones (below,
under Bridges over infill). Not as
the reference, which there does not do what its own description says: a
range counted in shell layers after a curve (`+45/B`), a range that is no
whole number of layers or runs past the top, and a repeated step after a
first layer of another height. A template with nothing left to lay
(`90!, +30*`) gives the reference's lines too (7.78 m of sparse fill on
both sides, all else within 0.1%). A bridge over 3D
honeycomb and crosshatch goes by the template's direction beneath it, not
by `infill_direction`; and the narrow parts of solid fill are told from
the wide along the lines as they are laid, where the reference takes
every odd layer a quarter turn off.

In metres, C++ slicer / this engine:

| Part, set | Sparse infill | Bridge over infill |
|---|---|---|
| `table`, 3 layers at 60% | 7.99 / 7.99 | 6.04 / 6.04 |
| `table`, 3 layers below the topmost, gyroid | 3.35 / 3.35 | 5.98 / 5.98 |
| `table`, 5 layers below tops over 9 mm, combined infill | 4.86 / 4.86 | 6.04 / 6.03 |
| `steps` twice, 3 layers below the topmost, the second at 75% | 15.57 / 15.57 | 5.48 / 5.49 |
| `steps`, `non_crossing`: grid | 7.59 / 7.59 | 2.74 / 2.75 |
| triangles | 7.86 / 7.86 | 2.66 / 2.66 |
| tri-hexagon | 7.62 / 7.64 | 2.79 / 2.69 |
| cubic | 7.63 / 7.63 | 2.60 / 2.60 |
| quarter cubic | 7.72 / 7.73 | 2.75 / 2.76 |

Of the lines that turn back, 99.3% or more by length lie within 0.01 mm of
the reference's. Not explained: on tri-hexagon the bridge over infill is
shorter than the reference's, more so with crossing lines (2.73 / 2.58).

Wall options, with the U1's presets, C++ slicer against this engine:

| Option, part | Feature | C++ slicer | This engine |
|---|---|---|---|
| `precise_outer_wall`, cube, classic | Inner wall | 7.40 m | 7.40 m |
| `precise_outer_wall`, cube, `arachne` | Inner wall | 7.42 m | 7.42 m |
| `extra_perimeters_on_overhangs`, shelf | Overhang wall | 0.62 m (0.10 m off) | 0.62 m |
| `extra_perimeters_on_overhangs`, mushroom | Overhang wall | 2.50 m (0.23 m off) | 2.49 m |
| `fuzzy_skin` `external`, cube, classic | Outer wall | 8.82 m (7.82 m off) | 8.83 m |
| `fuzzy_skin` `external`, cube, `arachne` | Outer wall | 8.89 m | 8.87 m |
| `fuzzy_skin` `all`, `perlin`, cube | Outer wall | 8.06 m | 8.05 m |
| `fuzzy_skin` `allwalls`, `extrusion`, cube, `arachne` | Outer wall | 7.88 m | 7.87 m |
| `fuzzy_skin` `external`, `ripple`, cube, `arachne` | Outer wall | 7.94 m | 7.96 m |
| `detect_thin_wall`, fins 0.5 to 1.1 mm thick | Outer wall | 1.85 m (2.08 m off) | 1.85 m |
| XY compensation, frame: hole +0.1, outline +0.08 | Outer / inner wall | 8.44 m / 8.16 m | 8.44 m / 8.16 m |
| XY compensation, frame: hole -0.1, outline -0.08 | Outer / inner wall | 8.35 m / 8.07 m | 8.35 m / 8.07 m |
| XY compensation, frame: hole +0.15, outline -0.1 | Outer / inner wall | 8.41 m / 8.13 m | 8.41 m / 8.13 m |
| `alternate_extra_wall`, cube, either generator | Inner wall | 10.96 m | 10.96 m |

And by what is laid which way and when: on a frame (a part with a
hole) all 60 outer and 58 inner loops are counter-clockwise in both
slicers' files, and all clockwise with `wall_direction` at `cw`, where
this engine used to lay the walls round a hole clockwise; on a cube
with four walls and `inner-outer-inner wall` the first layer and the
sixth lay their walls in the same order in both, with either
generator; on the mushroom with `overhang_reverse`, a threshold of 0
and the outer wall left alone, the inner wall of every odd layer is
clockwise in both, and at the default threshold no wall is, in both.

Brick layers, 2026-12-24 (`offset_layers`, four walls, layers of 0.2 mm
from the bed up), on the 20 mm cube with the U1's and the Centauri
Carbon's settings: every layer but the first lays the same walls at the
same heights with the same plastic in both, layer 2 its two raised walls
at +0.1 mm with 49.8 mm of filament a metre on the U1 where the flat one
beside them has 33.2, layer 99 at its own height with 22.1, all between at
+0.1 with 33.2; 708.6 mm of filament in the inner walls in both on the U1
and 687.6 on the Centauri Carbon. On the first layer the reference has the
two raised walls at +0.1 and this engine on the bed. On the last
both lay only the outer wall, the top surface taking the rest.

The hole options, on a part made for them (`tools/make_fixture.py`,
`holes`: a slab with round holes 2, 3, 5, 8 and 12 mm across, each in
64 sides, a hole that is nearly round, one of eight sides, a round boss,
a round tube, and a hole from front to back) with the U1's presets, 80
layers. Each of the 300 outer walls round a hole or a boss was found in
both files and measured from the middle it goes round: how many sides
it has, how far out its corners are, how far out its flats are, and
which way its first corner lies. The most any of them differs, and the
walls' length over the whole part (C++ slicer / this engine):

| Options | Sides | Corners | Flats | Turned | Outer wall, m | Inner wall, m |
|---|---|---|---|---|---|---|
| `hole_to_polyhole` | the same | under 0.0001 mm | 0.0009 mm | 0.03 deg | 16.53 / 16.53 | 16.42 / 16.42 |
| and not twisted | the same | under 0.0001 mm | 0.0004 mm | 0.03 deg | 16.53 / 16.53 | 16.42 / 16.42 |
| and 8 sides at most | the same | 0.0002 mm | 0.0013 mm | 0.03 deg | 16.57 / 16.63 | 16.54 / 16.54 |
| and a margin of 5% | the same | 0.0002 mm | 0.0009 mm | 0.02 deg | 16.62 / 16.62 | 16.51 / 16.51 |
| and XY compensation (hole +0.1, outline -0.05) | the same | 0.0002 mm | 0.0011 mm | 0.01 deg | 16.65 / 16.65 | 16.53 / 16.53 |
| and elephant foot over 3 layers | the same | under 0.0001 mm | 0.0009 mm | 0.03 deg | 16.52 / 16.52 | 16.42 / 16.42 |
| `enable_circle_compensation` | the same | 0.0002 mm | 0.0003 mm | | 16.59 / 16.59 | 16.44 / 16.44 |
| and a manual offset of 0.1 | the same | under 0.0001 mm | 0.0003 mm | | 16.65 / 16.65 | 16.50 / 16.50 |
| and a manual offset of -0.2 | the same | 0.0004 mm | 0.0003 mm | | 16.47 / 16.47 | 16.33 / 16.33 |
| and XY compensation | the same | under 0.0001 mm | 0.0003 mm | | 16.70 / 16.70 | 16.54 / 16.54 |
| both options | the same | 0.0001 mm | 0.0009 mm | 0.02 deg | 16.73 / 16.73 | 16.60 / 16.60 |

The polygons have 4, 6, 10, 16 and 24 sides for the five holes and 8
for the tube's (5, 7, 11, 17, 25 and 9 on the first layer, whose holes
elephant foot compensation has opened by 0.15 mm), turned 0, 2, 4, 1
and 3 fifths of a side on five layers running; the nearly round hole,
the eight-sided one and the hole from front to back are as drawn in
both. (The circle compensation rows are with
`apply_scarf_seam_on_circles` off. With it on, as it is unless turned
off, the outer walls come to 20.97 m in both and the inner walls to
19.78 m in the reference's file and 19.79 m here: the scarf seams lay
the start of each such loop twice. The loops themselves are the same.)
With eight sides at most the 0.06 m is
overhang: the corners of a 12 mm hole in eight sides stand out over the
layer beneath as it turns, and the two slicers cut a wall into overhang
and wall differently.

With the walls at 60 and 80 mm/s and the circle compensation on, the
walls round the round holes and bosses are written at 162 mm/s in the
reference's file and 159 here (the compensation speed of 200 mm/s, held
by the hot end's flow; the 3 mm/s between them is on every wall of this
part that goes at full speed, with no option on as well), and the wall
round the nearly round hole at 60 in both.
With the coefficients a filament ships with (a project of Bambu's
presets for an H2S and its PLA Basic, start G-code replaced, arcs off)
all 300 loops agree to 0.0004 mm in size and to the mm/s in speed. With
walls of changing width the corners agree to 0.0005 mm under the circle
compensation and to 0.013 mm as polyholes, the loops being cut into
points differently, as they are with no option on.

One thing does not match. At a margin of nothing
(`hole_to_polyhole_threshold = 0`, which both slicers take as a
ten-thousandth of a millimetre) this engine converts the tube's hole
below the tube and the reference does not: whether its points keep to
one distance within 0.0002 mm is decided by rounding that the two do not
share.

With both options off the same 300 walls were up to 0.17 mm from the
reference's: the kinks closing left in an outline cut with the
crossings in it, which every layer is now cut without (Status, above).
Measured again on 2026-11-11, each corner of a loop here against the
nearest corner of the reference's loop: above the first layer the
furthest is 0.0022 mm (the eight-sided hole; 290 of the 292 loops are
within 0.0015 mm), where it was 1.2 mm on that hole, which had a ninth
point part-way along one side, and over 0.01 mm on 274 of them. On the
first layer the furthest is 0.03 mm, on the eight-sided hole again, as
it was: the first layer alone is also shrunk for the elephant's foot,
and the cut does not move that. The walls'
length over the whole part is the reference's to the rounding of the
table (16.36 m of outer wall and 16.22 m of inner in both; the inner
was 16.23 m here), and every layer's is within 0.05% of the
reference's, where the first was 0.6% over.

With both options off the G-code of the parts made of boxes (the
`shelf`, `mushroom`, `tower` and `bridge` fixtures, with the U1's
presets and the Centauri Carbon's) is byte for byte what it was before
every layer was cut this way; the round parts' and 3DBenchy's is not.
With both on, the parts made of boxes are line for line what they are
with both off.

Scarf seams, 2026-11-11, on parts from `tools/make_fixture.py` with the
U1's presets (classic walls, a seam gap of 0.06 mm) but where the
Centauri Carbon's are named, which have arc fitting on and a seam gap
of 0.04 mm. `funnel` is new for this: a round post that widens as it
rises, each 0.2 mm layer lying 0.06, 0.12, 0.18 and at the top 0.24 mm
outside the one beneath. Lengths are the C++ slicer's and this
engine's; a way up or down is a run of moves that say a height as they
lay (two to a joint), counted over the whole file and paired by kind
and length, and the last column is the most any pair differs by.

| Options, part | Outer wall, m | Inner wall, m | Ways up and down | Furthest apart: length, height |
|---|---|---|---|---|
| `external`, cylinder | 4.04 / 4.04 | 2.89 / 2.89 | 98 / 98 | 0.001 mm, 0.004 mm |
| `external`, tube | 5.29 / 5.29 | 4.41 / 4.41 | 78 / 78 | 0.002 mm, 0.004 mm |
| `all`, tube | 6.06 / 6.06 | 4.41 / 4.41 | 156 / 156 | 0.001 mm, 0.004 mm |
| `all` and inner walls, tube | 6.06 / 6.06 | 5.31 / 5.31 | 308 / 308 | 0.001 mm, 0.004 mm |
| and outer wall first | 6.06 / 6.06 | 5.31 / 5.31 | 308 / 308 | 0.001 mm, 0.004 mm |
| and walls clockwise | 6.06 / 6.06 | 5.31 / 5.31 | 308 / 308 | 0.001 mm, 0.005 mm |
| and seams at the nearest point | 6.06 / 6.06 | 5.31 / 5.31 | 308 / 308 | 0.002 mm, 0.002 mm |
| and `arachne` | 6.06 / 6.06 | 5.31 / 5.31 | 308 / 308 | 0.001 mm, 0.006 mm |
| and the whole loop | 8.91 / 8.91 | 8.69 / 8.69 | 308 / 308 | |
| `external`, cube | 9.79 / 9.79 | 7.44 / 7.44 | 198 / 198 | none, none |
| and `arachne` | 9.79 / 9.79 | 7.44 / 7.44 | 198 / 198 | none, none |
| and 40 steps | 9.79 / 9.79 | 7.44 / 7.44 | 198 / 198 | none, none |
| and conditional | 7.82 / 7.82 | 7.44 / 7.44 | 0 / 0 | |
| `external` and conditional, cylinder | 4.04 / 4.04 | 2.89 / 2.89 | 98 / 98 | 0.001 mm, 0.004 mm |
| `external` and the whole loop, cylinder | 6.07 / 6.08 | 2.89 / 2.89 | 98 / 98 | |
| started at 50%, or at 0.1 mm, cylinder | 4.04 / 4.04 | 2.89 / 2.89 | 98 / 98 | 0.001 mm, 0.002 mm |
| 10 mm in 3 steps, cylinder | 3.55 / 3.55 | 2.89 / 2.89 | 98 / 98 | 0.001 mm, 0.010 mm |
| at 20 mm/s with 0.9 of the flow, cylinder | 4.04 / 4.04 | 2.89 / 2.89 | 98 / 98 | 0.001 mm, 0.004 mm |
| at 50% and inner walls, cylinder | 4.04 / 4.04 | 3.46 / 3.46 | 194 / 194 | 0.001 mm, 0.004 mm |
| `seam_position` `random`, cylinder | 4.04 / 4.04 | 2.89 / 2.89 | 98 / 98 | 0.001 mm, 0.007 mm |
| `all`, steps | 6.53 / 6.53 | 5.00 / 5.00 | 126 / 126 | none, 0.007 mm |
| `external`, mushroom | 5.51 / 5.51 | 3.83 / 3.83 | 136 / 136 | none, none |
| and conditional | 4.16 / 4.16 | 3.83 / 3.83 | 0 / 0 | |
| `external`, funnel | 3.36 / 3.36 | 2.19 / 2.19 | 98 / 98 | 0.001 mm, 0.005 mm |
| and conditional | 3.16 / 3.16 | 2.19 / 2.19 | 78 / 78 | 0.001 mm, 0.005 mm |
| with a threshold of 20% | 2.96 / 2.96 | 2.19 / 2.19 | 58 / 58 | 0.001 mm, 0.005 mm |
| with a threshold of 0 | 3.36 / 3.36 | 2.19 / 2.19 | 98 / 98 | 0.001 mm, 0.005 mm |
| and inner walls | 3.16 / 3.16 | 2.66 / 2.66 | 156 / 156 | 0.002 mm, 0.012 mm |
| `all`, seams at the back, holes | 23.06 / 23.07 | 16.22 / 16.23 | 792 / 792 | |
| `enable_circle_compensation`, holes | 20.97 / 20.97 | 19.78 / 19.79 | 1034 / 1034 | |
| and no scarf on circles | 16.59 / 16.59 | 16.44 / 16.44 | 0 / 0 | |
| arcs: `all`, curve | 3.66 / 3.66 | 2.90 / 2.91 | 58 / 58 | 0.001 mm, 0.002 mm |
| arcs: `all` and inner walls, tube | 6.07 / 6.07 | 5.32 / 5.33 | 308 / 308 | 0.002 mm, 0.012 mm |
| arcs: `external` and the whole loop, cylinder | 6.08 / 6.08 | 2.89 / 2.89 | 98 / 98 | |
| arcs: `all`, inner walls, `arachne`, curve | 3.65 / 3.65 | 3.24 / 3.24 | 114 / 114 | 0.001 mm, 0.005 mm |
| arcs: `enable_circle_compensation`, holes | 20.99 / 20.99 | 19.80 / 19.81 | 1034 / 1034 | |

Where the last column is empty the pairs cannot be told apart by
length: a slope the length of its loop, or a layer of many loops whose
seams the two slicers put in different places. The same loops are
joined in every row, and on the cube, whose loops are the same points
in both files, the joint is the reference's move for move: on the layer
at 5.05 mm the way up is 17 moves, 16 of 1.224 mm and a last of
0.42 mm, from Z 4.861 to 5.05, feeding 0.00188, 0.00440, 0.00672 mm
and so on to 0.03681, and the way down 17 moves feeding from 0.03529 mm
to 0.00003, the same figures in both to the last place. On the round parts the reference's walls have
half as many corners (its sides are 0.96 mm, this engine's 0.48), so a
way up has 21 moves there and 42 here, and since each move is laid at
the flow its far end is to have, the way up comes to 0.3200 mm of
filament there and 0.3127 here and the way down to 0.2918 and 0.2990:
0.6118 for the joint in both. Height along the slope agrees to the
0.01 mm of a move's difference in length. The joint's feed rate is the
wall's in both, with what a layer is slowed by to cool (which the two
reckon a few percent apart, as with no scarf); at a `scarf_joint_speed`
of 20 mm/s every way up and down is at F1200 in both files, and at 50%
the wipe after an outer wall is at F6000 in both. On the funnel a
conditional scarf stops where the wall leans out 0.24 mm a layer at the
default threshold and where it leans 0.18 mm at 20%, on the same layers
in both, and on the mushroom the cap's first layer, which starts over
air, has none in either. Where a slope crosses a stretch over air
(`holes`, seams at the back, over the hole that runs from front to
back) both files climb through it as an overhang wall at the bridge's
speed, 20 such moves in each.

The reference's own file, timed here as the reference plans it, comes
to within a second of the reference's own time on all 50 files (a move that
climbs as it lays was already read as the move it is: its length is
the slope's, and the Z axis's limits hold it). With `seam_slope_type` at
`none` and no compensated circles the G-code is byte for byte what it
was before any of this, on these parts and on 16 projects besides (the
two these take their settings from and 14 of the reference's test
data), and a file is the same on one thread as on all of them. Every extruding move in the 50 files is at its
layer's height or, on a scarf, between the layer's bottom and its top.

Three rows are left out of the table because they differed on purpose
when it was made (Status, above); the reference does as this engine in
all three since aceRage/EdgeSlicer#958. With `seam_slope_min_length` at 0, which the Centauri
Carbon's presets have, the reference closes each loop of the cylinder
with no gap at all, and here it stops a seam gap short as with no
scarf. With `seam_gap` at 0 the reference starts an inner wall's way up
at the seam, 5.89 m of inner wall on the tube, where here it starts two
fifths of the slope on as it does at any other gap, 5.28 m (5.31 m in
both at 0.06 mm). And with `small_perimeter_threshold` at 3 mm,
`small_perimeter_speed` at 60 mm/s and `scarf_joint_speed` at 20, the
reference lays the joints of the `holes` part's small loops at 60 mm/s
and this engine at 20: its file comes to 37m 33s and this engine's to
43m 9s (23m 32s and 24m 59s with no scarf). An inner wall's joint is a
fifth short of plastic in both: its way up, cut to three fifths, still
climbs from nothing, and the way down over it thins out over the whole
slope (on the tube with arcs, 0.203 and 0.311 mm of filament against
0.643 for 20 mm of line); that is how the reference has it, and it is
not changed here.

Z contouring, 2026-11-11, on parts from `tools/make_fixture.py` with the
U1's presets (a 0.2 mm layer, `zaa_min_z` 0.05 mm) but where the
Centauri Carbon's are named (arcs on), and on 3DBenchy with the U1's.
`wedge` rises 4 degrees, `dome` is a cap 3 mm high on a post, `ramp`
climbs 7.6 degrees to a flat and `holed` is the wedge with a hole down
through it. Lengths and filament are the C++ slicer's and this engine's;
a contoured move is an extruding move that says a height off its layer's
top. The heights compared are paired: each of the reference's moves of a
feature against the nearest of this engine's on the same layer, within
0.05 mm across, at the middle of the reference's move, the 95th centile
and the most; the plastic a millimetre likewise.

| Part, options | Top surface, m | Outer wall, m | Contoured moves, top and walls | Heights apart, 95% and most | Plastic a mm apart, 95% | Filament, mm | Time |
|---|---|---|---|---|---|---|---|
| wedge, off | 1.57 / 1.84 | 2.15 / 2.15 | | | | 611.5 / 610.9 | 5m 10s / 5m 41s |
| wedge | 1.57 / 1.87 | 2.17 / 2.17 | 3783 / 3783, 150 / 150 | 0, 0.0005 mm | 0.2% | 598.3 / 595.5 | 5m 6s / 5m 42s |
| and `zaa_min_z` 0.08 | 1.57 / 1.87 | 2.16 / 2.16 | 3795 / 3795, 150 / 150 | 0, 0.0005 mm | 0.1% | 609.4 / 604.1 | 5m 10s / 5m 41s |
| and fill in one direction | 1.57 / 1.87 | 2.17 / 2.17 | 3783 / 3783, 150 / 150 | 0, 0.0005 mm | 0.2% | 598.5 / 595.1 | 5m 7s / 5m 42s |
| and ironing | 1.57 / 1.87 | 2.17 / 2.17 | 3783 / 3783, 150 / 150; ironing 7869 / 7869 | 0, 0.0005 mm; ironing 0, 0 | 0.2% | 602.7 / 599.9 | 6m 59s / 7m 34s |
| dome, off | 0.40 / 0.43 | 1.46 / 1.46 | | | | 390.7 / 392.4 | 4m 9s / 4m 24s |
| dome | 0.43 / 0.47 | 1.48 / 1.48 | 1314 / 1315, 2638 / 2615 | 0.0005, 0.014 mm | 1.3% | 381.0 / 382.4 | 4m 21s / 4m 27s |
| and `zaa_min_z` 0.02 | 0.46 / 0.47 | 1.49 / 1.49 | 660 / 661, 2945 / 2936 | 0.0005, 0.016 mm | 1.0% | 377.7 / 379.8 | 4m 26s / 4m 29s |
| and walls let down past 10 degrees | 0.43 / 0.47 | 1.48 / 1.48 | 1314 / 1315, 2902 / 2871 | 0.0005, 0.019 mm | 1.3% | 375.3 / 376.7 | 4m 28s / 4m 27s |
| and no speed scaling | 0.43 / 0.47 | 1.48 / 1.48 | 1314 / 1315, 2638 / 2615 | 0.0005, 0.014 mm | 1.3% | 381.0 / 382.4 | 4m 13s / 4m 27s |
| and ironing | 0.43 / 0.47 | 1.48 / 1.48 | 1314 / 1315, 2638 / 2615; ironing 15986 / 14093 | 0.0005, 0.014 mm; ironing 0.0055, 0.023 | 1.3% | 383.4 / 384.7 | 5m 12s / 5m 23s |
| and `arachne` | 0.40 / 0.48 | 1.48 / 1.48 | 1581 / 1581, 2240 / 2231 | 0.0008, 0.008 mm | 3.4% | 381.8 / 382.9 | 4m 20s / 4m 28s |
| and the Centauri Carbon's, arcs | 0.85 / 1.57 | 1.50 / 1.50 | 5026 / 5022, 3865 / 3841 | | | 386.7 / 385.9 | 4m 42s / 5m 34s |
| ramp, off | 1.81 / 2.11 | 2.01 / 2.01 | | | | 653.8 / 653.3 | 4m 41s / 5m 9s |
| ramp | 1.84 / 2.11 | 2.01 / 2.01 | 4147 / 4150, 267 / 267 | 0, 0.0005 mm | 0.0% | 641.2 / 640.8 | 4m 43s / 5m 10s |
| and `arachne` | 1.84 / 2.11 | 2.01 / 2.01 | 4147 / 4150, 267 / 219 | 0.0083, 0.0085 mm | 9.9% | 641.5 / 641.0 | 4m 43s / 5m 11s |
| holed, off | 2.18 / 2.57 | 3.16 / 3.16 | | | | 882.1 / 881.6 | 6m 31s / 7m 19s |
| holed | 2.19 / 2.61 | 3.18 / 3.18 | 5263 / 5263, 272 / 272 | 0, 0.0005 mm | 0.3% | 863.6 / 864.4 | 6m 30s / 7m 24s |
| wedge, scarf seams on all | 1.57 / 1.87 | 2.64 / 2.43 | 3783 / 3783, 488 / 345 | | | 603.6 / 595.5 | 5m 8s / 5m 43s |
| 3DBenchy, off | 3.45 / 3.87 | 32.78 / 32.78 | | | | 3767.6 / 3774.1 | 38m 43s / 41m 48s |
| 3DBenchy | 3.54 / 3.83 | 32.59 / 32.73 | 6649 / 5339, 6992 / 7056 | 0.0023, 0.054 mm | 2.4% | 3737.4 / 3754.1 | 39m 4s / 42m 7s |

Where the top surface is the same lines in both files (the wedge, the
ramp, the holed wedge) every contoured move is the reference's to the
thousandth of a millimetre written, with the same plastic: the band, the
smoothing, the 10 µm the line must move and the points dropped come to
the same points. Where they differ it is the lines that differ, not
their heights: with contouring off the two already lay the top surfaces
of these parts differently (the reference's 1.57 m of the wedge's top
against 1.84 m here, and with the Centauri Carbon's presets on the dome
0.83 m against 1.52, too few lines alike to pair; since measured again
under Top surfaces on slopes, where they are the same), and on 3DBenchy the
reference contours 6649 top surface moves and this engine 5339 of a top
laid otherwise, the pairs within 0.0023 mm in 95 of 100. A wall of
changing width (`arachne`) is contoured here as a whole loop and in the
reference piece by piece, each piece of one width smoothed by itself, so
near where its pieces meet the two differ by up to 0.009 mm. With
`zaa_minimize_perimeter_height` at its 35 degrees the dome's walls, on a
slope of 28 degrees at most, are not let down (the same file as at 0);
at 10 degrees they are, in both, and take 6 mm less filament. With
`zaa_dont_alternate_fill_direction` the wedge's top lines run at 45
degrees on every layer in both files, and its solid fill never at 135.
No arc is fitted to a contoured move in either file.

Every extruding move in all of these files is between the slicing plane,
`zaa_min_z` above the layer beneath, and `zaa_min_z` above its own
layer's top, ironing a layer above it, in both slicers. On the wedge 27
of the reference's 109 wipes end lower than the line they wipe back over
was laid there, by up to 0.04 mm, and on the dome 32 of 286 by up to
0.10 mm; here none does. With scarf seams on all walls the reference
lays 71 mm of the wedge's contoured outer walls twice, the scarf's way
up and its way down both flat along the contour, over seven layers;
here those walls are closed with the seam gap and have no scarf (the
note says so). On the dome with ironing the reference irons 83 mm at
10 mm/s and more at other speeds between that and its own, where with
contouring off it irons all of it at the ironing speed; here all of it
is at the ironing speed. With speed scaling, a contoured move is slowed
in step with its height in both: with layers not slowed to cool
(`slow_down_for_layer_cooling` off) the speeds paired on the wedge and
the dome are within 4.4% in 95 of 100, as the speeds of the walls are
with contouring off. Where layers are slowed to cool they part: the
reference slows contoured moves by the layer's factor whatever their
speed, and this engine holds them to the layer's cap like any other
line (a note says so); on 3DBenchy's layers from 11 mm up the
reference's contoured top moves average about 4000 mm/min and this
engine's about 7200.

The reference's own file, timed here as the reference plans it, comes
to its own time to the second, or a second over, on every file (a
contoured move is read as the move it is, its length in three
dimensions). With `zaa_enabled` off the G-code is byte for byte what it
was before any of this on these parts, the other fixtures, 3DBenchy and
five of the reference's test projects (19 files), and with it on a file is the
same on one thread as on all of them and from one run to the next.
What it costs (`edge slice`, best of 7, off and on in turn, on a Mac
mini busy with other work, so the processor time is the steadier
figure): 3DBenchy 1.14 s and 1.24 s, 4.9 and 5.4 s of processor time;
the dome 0.17 s both, 0.49 and 0.51 s; the holed wedge 0.12 and 0.13 s,
0.26 and 0.28 s. Most of it is building the tree of the parts'
triangles (225,154 on 3DBenchy), which is now made on as many threads
as there are; the rays, cast no further than a surface could move a
point, take some 35 ms there.

Where seams are put, 2026-11-11, on twelve parts from
`tools/make_fixture.py` with the U1's presets (cube, cylinder, tube,
curve, holes, funnel, frame, fins, comb, steps, mushroom, twotone), each
sliced with `seam_position` at `aligned`, `aligned_back`, `nearest`,
`back` and `random`, and on the Benchy and the three plates of
`mcbrim_test.3mf` as they are (`aligned`). A script pairs every outer
wall loop of the reference's file with this engine's on the same layer
by the middle and size of its bounds and takes how far apart the two
start. The share of loops whose seams are within 0.05 mm and within
1 mm of the reference's, by stage of the work:

| | loops | before | overhangs | comparators | visibility | lined up |
| --- | --- | --- | --- | --- | --- | --- |
| `aligned` | 1021 | 2.6%, 12.3% | 3.2%, 12.9% | 14.8%, 25.7% | 34.5%, 39.5% | 40.0%, 56.4% |
| `aligned_back` | 1011 | 13.2%, 31.1% | 13.5%, 31.4% | 18.0%, 41.5% | 27.3%, 36.5% | 46.3%, 69.9% |
| `back` | 1011 | 69.8%, 91.6% | 70.1%, 91.9% | 71.2%, 87.4% | 71.2%, 87.4% | 72.5%, 94.0% |
| `nearest` | 1019 | 14.6%, 22.7% | 15.0%, 23.1% | 16.6%, 24.7% | 25.1%, 32.2% | 25.1%, 32.2% |
| `random` | 1016 | 0.0%, 7.4% | 0.1%, 7.4% | 23.2%, 30.0% | 23.2%, 30.0% | 23.2%, 30.0% |
| Benchy | 745 | 35.1%, 41.7% | 43.1%, 52.8% | 24.6%, 31.7% | 64.0%, 80.9% | 49.9%, 61.3% |
| every loop, with the three plates | 6235 | 20.6%, 31.9% | 21.9%, 33.5% | 26.6%, 38.3% | 37.4%, 46.7% | 39.8%, 53.6% |

Overhangs (a seam kept off what hangs out over the layer beneath):
the Benchy gains most, its worst seam 34 mm from the reference's where
it was 54; on the `holes` part 4 to 6 loops more are within 0.05 mm at
each setting, those beside the hole that runs from front to back as it
closes over; nothing else moves but two or three `random` seams round
holes, which are now picked going round the way the reference goes.
With scarf seams on (`seam_slope_type=all`, `seam_slope_inner_walls=1`)
the `holes` part's layer at 10.45 mm was 8.4% short of the reference's
wall: each side of the closing hole is an island 6.7 by 15.6 mm whose
side by the hole is an overhang wall, the reference's seams are at the
corners away from it and this engine's were at the corners by it, and a
loop that starts over air has no scarf in either slicer. Both seams are
now where the reference's are, to the micron, and wall length per layer
is off by 0.03% on average (0.14% before), the most 0.6% on the first
layer as with no scarf. Travel and retractions on the Benchy: 26.96 m
and 1520 in the reference's file, 27.78 m and 1685 here before, 26.24 m
and 1746 now.

Comparators (the reference's own way of telling two points apart, its
angles, points hidden where two materials meet, each object measured
from its own middle, walls counted from where the reference's start,
and inner walls started as it starts them): the cube at `aligned` goes
from none of its 100 seams to all of them, every corner of a box being
as good as another and the first then taken; `random` from none within
0.05 mm to 23%, 48% on the cube and 50% on the frame. A random seam is
put by the sine of a figure made from its wall's first point to the
nanometre, times 43758, so two slicers whose walls differ in the last
digit scatter their seams differently, and that is all the rest is:
on round walls the two never agree. The Benchy loses what it gained,
24.6% from 43.1%: with nothing known yet of what can be seen from
where, the best angle takes every seam, where the reference weighs
visibility beside it and the simpler rule before happened to follow
it more often. At the back the round parts (cylinder, tube, funnel)
are within 1.7 mm where they were within 1 mm: their seams follow the
one beneath from corner to corner, with no curve yet to draw them
straight.

Visibility (how much of the part's outside can be seen from each place,
by rays cast from 30000 points on its mesh): the Benchy goes from 24.6%
within 0.05 mm to 64.0% and from 31.7% within 1 mm to 80.9%, its mean
distance from the reference's seams from 5.3 mm to 1.4; the mushroom
and the fins at `aligned_back` from 27.5% and 62.5% to all of their
seams, the mushroom at `aligned` from none to 72.5%, the `holes` part
at `aligned` from none to 27.1% and at `nearest` from 18.5% to 32.4%.
The `back` and `random` do not go by what is seen and are as they
were. It costs time: 30000 points and 750000 rays an object, 0.17 s
more on the Benchy (0.48 s to 0.65 s for the whole run, best of 7),
0.54 s on plate 1 of `mcbrim_test.3mf` with its many objects (2.30 s to
2.85 s), 0.02 s on the `holes` part. Since 2026-12-25 the rays take a
third less (the tree is parted where its boxes are smallest, and a ray
looks in the nearer box first), with the same hits.

Lined up (the reference's lines of seams, each with its fitted curve):
the cube at `aligned_back` goes from the other back corner on every
layer to the reference's on all 100, as it does at `aligned_front`,
`left` and `right`; the mushroom at `aligned` from 72.5% to every seam;
the comb at `back` from 1 seam of 15 to all; the round parts come
within 1 mm where they were up to 10 mm off (tube at `aligned` and
`aligned_back`, cylinder at `aligned_back`, 100% each from none; the
funnel at `back` and `aligned_back` 70% and 74% from none), and within
0.05 mm on about half the tube's loops. They could not do better
then: this engine's round walls had twice the reference's corners, so
the points a seam may sit on were not the same points, and the
cylinder at `aligned`, whose every point is as good as another, had its
seam 10 mm round from the reference's (with main merged in they do;
see below). The same holds for the frame, the steps
and the `holes` slab, where the reference's seam is on a straight side
at a point of its outline that this engine's outline does not have
(where two of the boxes the part is built of meet; a seam can only
sit on a point of its wall or be drawn between such points, so the
reference's outline has one there). The two blocks of `twotone` are
two parts of one object, and there the reference puts both seams in
the middle of the side where the parts meet, which is
`seam_prefer_part_joints`, on unless turned off and not done then (it
is now: see below); the
plates of `mcbrim_test.3mf`, objects of several parts, are the same
case, and it is why they hardly agree (4.7%, 1.5% and 1.5% of their
loops within 0.05 mm).

The Benchy loses 14 points on the way, and that is a toss-up, not a
miss. It is its own mirror image, and of its 745 loops 457 have their
seam within 1 mm of the reference's, 196 within 1 mm of the mirror
image of the reference's, and 92 elsewhere (603, 53 and 89 before the
seams were lined up). Which of two mirrored places is taken is settled
by which has the better score, and the two differ only by the scatter
of the sample points; the Benchy's mesh has more than 16000 triangles,
so the points are not the reference's own (Status, above), and a whole
line of seams goes the way its best seam does. On a part of fewer
triangles the points are the reference's: the cube's four leaning
positions each pick the reference's corner of two.

The reference's skipped layer (Status, above; gone from the reference
since aceRage/EdgeSlicer#965) is in its files at the old pin, and the
figures show it: with the slip copied, for the measure only, `aligned`
comes to 49.2% and 60.8% (40.0% and 56.4% without), the steps at
`aligned` to 75.4% from 53.8%, the `holes` part at `aligned` to 36.3%
from 16.4%, and the Benchy to 51.9% and 63.8%. It is not copied.

At `aligned_front`, `left` and `right`, on the cube, the `holes` part,
the mushroom and the tube (651 loops each): 31.0% and 45.6%, 38.9% and
61.3%, 45.9% and 68.0%. Travel and retractions hardly move with any of
this: on the Benchy 26.96 m and 1520 in the reference's file, 26.49 m
and 1707 here; on the `holes` part at `aligned` 17.35 m and 747, 16.84 m
and 738. With scarf seams on, the `holes` part's wall length per layer
is off by 0.03% on average, the most 0.6% on the first layer, and both
loops of the layer at 10.45 mm still start where the reference's do.
Lining seams up costs no time that shows: the Benchy's run is 0.65 s
before it and after.

With main merged in (layers cut without flat crossings, so a ring is
its mesh's corners; walls thinned to `resolution` before they are
written, and the seams now planned on the thinned loops, so a seam's
candidates are the points that are written), 2026-11-11, on the same
parts and the bent `curve`, which the script now pairs (the reference
stands it 0.73 mm further back than the file has it, being centred by
its bounds; the script moves this engine's walls onto the reference's
where the two have the same size). Main as it was, against main with
the seams:

| | loops | main | with the seams |
| --- | --- | --- | --- |
| `aligned` | 1051 | 6.3%, 9.2% | 42.9%, 58.3% |
| `aligned_back` | 1051 | 12.3%, 28.9% | 52.7%, 69.9% |
| `back` | 1051 | 76.6%, 92.2% | 88.2%, 94.3% |
| `nearest` | 1051 | 22.7%, 30.0% | 42.8%, 46.7% |
| `random` | 1051 | 0.1%, 7.1% | 25.7%, 31.3% |
| `aligned_front`, `left`, `right` | 1953 | 25.0%, 27.1% | 46.1%, 64.3% |
| Benchy | 744 | 33.9%, 40.7% | 49.5%, 62.2% |
| the three plates | 412 | 1.9%, 1.9% | 2.4%, 5.1% |
| every loop | 8364 | 23.8%, 31.1% | 47.0%, 58.6% |

(On the old base with the same script the seams came to 39.4% and
54.9% of every loop.) The round parts gain most: the tube is within
0.05 mm on all 80 loops at every position but `nearest` and `random`,
where it was within 1 mm and on about half; the cylinder at `back` and
`aligned_back` on all 50, where it was within 0.5 mm. The cylinder at
`aligned` is 4.8 mm off on every layer, and that is the mirror image
of the reference's seam across the part's middle (10 mm off before):
every point of a round wall scores about the same, and which of the two
mirrored places wins is settled by the scatter of what can be seen.
The funnel is where it was, 76% and 72% within 1 mm at `aligned_back`
and `back`: both slicers line its seams up the back, but the
reference's line leans 2 mm across the part's 50 layers and this
engine's stands upright, the two crossing at about the 43rd layer
(within 0.05 mm there); at `aligned` its seams are elsewhere
altogether, 10 mm off on average. The `curve` is within 1 mm on every
loop at `aligned`, `aligned_back` and `back` (0.5 mm, 0.16 mm and
none), as on main. Travel and retractions on the Benchy: 26.96 m and
1520 in the reference's file, 29.00 m and 1708 on main, 27.39 m and
1727 with the seams; on the `holes` part at `aligned` 17.35 m and 747,
17.08 m and 752, 17.41 m and 754. With scarf seams on the `holes` part
(`seam_slope_type=all`, `seam_slope_inner_walls=1`) wall length per
layer is off by less than 0.005% on average and by less than 0.05% on
any layer, where main is off by 0.21% on average and 16.8% on the layer at
10.45 mm. Time, best of 5: the Benchy 0.49 s on main and 0.67 s with
the seams, plate 1 of `mcbrim_test.3mf` 2.54 s and 3.05 s, nearly all
of it the visibility measure.

Seams where parts meet, 2026-11-11, on the same parts with two more of
two parts each (`halves`, a round post cut in two, and `inset`, a block
with a post pushed half into its side) at every position: the parts of
`tools/make_fixture.py` but the round ones are boxes put together, and
so are objects of parts too. Main against main with the joints:

| | loops | main | with the joints |
| --- | --- | --- | --- |
| the three plates of `mcbrim_test.3mf` | 412 | 2.4%, 5.1% | 9.7%, 31.8% |
| `twotone`, every position | 250 | 43.2%, 44.4% | 76.8%, 78.0% |
| `halves` and `inset`, every position | 550 | 39.5%, 40.2% | 64.9%, 65.6% |
| parts of boxes and parts, the aligned positions | 2610 | 25.1%, 47.2% | 45.2%, 66.9% |
| every loop | 8914 | 46.6%, 57.5% | 52.8%, 64.5% |

At `aligned` and `aligned_back` the two blocks of `twotone` go from 16%
of their seams within 0.05 mm to all of them, the seams now in the
middle of the side where the blocks meet; `halves` from none to all,
`inset` from 67% to all, the comb from 60% and 33% to all, the frame
from 48% to 98% (all within 1 mm), the steps from 54% and 52% to 77%
and 99%, and the `holes` slab at its five aligned positions by 8 to 12
points each (25.1% from 16.4% at `aligned`). What is left on the steps
is a square hole whose four corners are as good as each other, and on
the `holes` slab what was left before. At `back`, `nearest` and
`random`, which the reference does not move to joints, and on every
part of one part (the Benchy, the cube, the round parts, the fins, the
mushroom) the file is byte for byte what it was on main.

The plates of `mcbrim_test.3mf` (objects of three parts, an arm and a
blade and an inlay, in three filaments) go from 4.1%, 1.5% and 1.5% of
their loops within 0.05 mm to 14.2%, 7.6% and 6.8%, and within 1 mm
from 8.8%, 3.0% and 3.0% to 45.3%, 24.2% and 24.2%. The rest is the
reference's cracks between parts (Status, above). On these plates the
blade's wall runs along the arm for most of its length, a joint run of
some 450 points whose middle is taken among the points hidden inside
the print; this engine closes the cracks, so all of them are hidden and
the middle is the run's, the same on every layer, where in the
reference's layers a crack here and there leaves stretches of the run
not hidden, and its middle is that of what is left, which wanders from
layer to layer (on plate 2, layer 1, 16 mm along the blade from this
engine's; on layer 3 at the blade's tip). The reference's 535 loops
against this engine's 262 on plate 1 are the walls it lays round those
cracks. Travel and retractions: plate 1 61.31 m and 2185 in the
reference's file, 56.78 m and 1972 on main, 58.95 m and 1978 with the
joints; plate 2 35.31 m and 843, 31.50 m and 945, 35.57 m and 991;
plate 3 37.89 m and 841, 34.64 m and 946, 38.76 m and 991; `twotone` at
`aligned` 8.54 m and 164, 7.58 m and 153, 7.59 m and 154; the `holes`
slab at `aligned` 17.35 m and 747, 17.54 m and 763, 17.54 m and 727.
Time, best of 5: the Benchy as it was (0.63 s to 0.67 s on either), plate 1 of
`mcbrim_test.3mf` 2.93 s and 3.07 s on main, 2.96 s and 2.97 s with the
joints (the 0.13 s search for its 24 parts' joints runs beside the
0.6 s visibility measure, and 0.05 s more goes on the walls' extra
places), the `holes` slab 0.12 s and 0.14 s (32 parts, 0.04 s of
joints, more than the visibility measure there).

Measured again, 2026-12-25, at the pin 6ebfe26d14: 36 parts and plates (boxes,
cylinders, a cone, tubes, plates with holes, the Benchy, the bunny, two
objects side by side, parts that touch, copies, painted seams) on the
presets of the U1, the X1 Carbon and the Centauri Carbon, each at some of
the positions, and 13 variants of them (`arachne`, a raft, overhangs
reversed, walls laid clockwise, inner before outer): 204 projects with
49119 outer loops. The share that starts within 0.05 mm of where the
reference's does:

| | Before | Now |
|---|---|---|
| `aligned` (110 projects) | 67.4% | 96.9% |
| `aligned_back` (18) | 66.3% | 99.5% |
| `back` (20) | 72.3% | 98.6% |
| `nearest` (20) | 61.4% | 71.5% |
| `random` (18) | 84.9% | 96.0% |
| scarf seams on all walls (18) | 77.7% | 99.3% |
| U1 / X1 Carbon / Centauri Carbon | 75.2 / 65.3 / 68.9% | 95.9 / 91.1 / 97.5% |
| all | 69.9% (all right on 84) | 94.8% (on 148) |

What was mended, the most ordinary first: the mesh a part's visibility is
measured on was not the reference's to the last digit (its parts are held
about their middle in single precision, and a big one is thinned), so that
places as good as each other fell out otherwise; walls were worked out in
the bed's coordinates and not the object's; the order of the places; walls
partly over air and of changing width, which have places at the ends of
their pieces; and joints looked for with another tree. What is left:
`nearest` goes from where the nozzle is, and here it takes islands and
holes in a nearer order on purpose (Status, above); walls laid clockwise
(44 to 66%; 99% with the reference's turned corners put in); and the order
of `arachne` walls within an island, which is the reference's own
(`getRegionOrder`) and not done, on two parts of five (72 and 79%).

Seams painted on or off, 2026-11-11: no project the reference carries
or tests with has seams painted, so `tools/make_fixture.py` paints two
(`enforced`: the round post with a strip of its side 20 degrees wide
painted to have the seam, toward the front left; `blocked`: the cube
with its right and back sides painted to keep it off), and the reference
follows the paint in both (its seams in the strip, and at the cube's
front left corner). At each of the five positions, main against the
joints alone against the paint:

| | loops | main | joints | paint |
| --- | --- | --- | --- | --- |
| `enforced`, `blocked` at `aligned`, `aligned_back`, `back` | 450 | none | none | all, to the micron |
| `enforced` at `nearest` | 50 | 0%, 2% | 0%, 2% | 14%, 14% (all within 2.9 mm) |
| `enforced` at `random` | 50 | 0%, 2% | 0%, 2% | 0%, 56% (all within 3.7 mm) |
| `blocked` at `nearest` | 100 | 1%, 1% | 1%, 1% | all |
| `blocked` at `random` | 100 | 0%, 2% | 0%, 2% | 48%, 54% |
| every loop, with these | 9664 | 43.0%, 53.1% | 48.7%, 59.5% | 55.0%, 66.1% |

At `nearest` on the post this engine's seams are at the strip's other
edge, 2.9 mm round, where the nozzle comes from elsewhere (its travel
1.39 m in the reference's file and 1.99 m here, 89 retractions and
112); at `random` they scatter within the strip as the reference's do,
but by a figure that differs in the last digit (Comparators, above).
Nothing else moves: on every other part the file is byte for byte what
it was with the joints. Travel and retractions at `aligned`: the post
1.46 m and 109 in the reference's file, 1.80 m and 113 on main, 2.08 m
and 111 with the paint; the cube 3.19 m and 201, 3.93 m and 200, 5.13 m
and 201; the travel here is not looked into. Time: none that shows (the Benchy 0.62 s and
0.65 s with the joints, 0.64 s and 0.66 s with the paint; plate 1 of
`mcbrim_test.3mf` 2.91 s and 3.01 s, 3.04 s and 3.09 s).

Moves at the seam (`wipe_on_loops`, `wipe_before_external_loop`,
`wipe_inward`), 2026-11-11, on parts from `tools/make_fixture.py` with
the U1's presets (classic walls, inner wall first, two walls, a seam gap
of 0.06 mm, a 2 mm wipe with none of the 1.5 mm retraction made before
it) but where the Centauri Carbon's are named, which have arc fitting
on, a seam gap of 0.04 mm and a 1.2 mm wipe. Neither printer's presets
turn any of the three on. Figures are the C++ slicer's and this
engine's. A script goes through both files and takes, for every outer
wall loop, the moves between the travel to it and its first line and
between its last line and the next: the move it is come at with, the
move in it ends with, and its wipe. "All" is the three options
together.

| Options, part | Outer loops | Come at from inside | End with a move in: loops, mean mm | Wiped: loops, mean mm | Wipe ends this far off the wall, mm | Retractions |
|---|---|---|---|---|---|---|
| none, cube | 100 / 100 | 0 / 0 | 0 / 0 | 99 / 100, 2.000 / 2.000 | 0.054 / 0.054 | 200 / 201 |
| `wipe_on_loops` | 100 / 100 | 0 / 0 | 100 / 100, 0.072 / 0.072 | 99 / 100, 2.000 / 2.000 | 0.036 / 0.036 | 200 / 201 |
| `wipe_before_external_loop` | 100 / 100 | 99 / 99 | 0 / 0 | 99 / 100, 2.000 / 2.000 | 0.054 / 0.054 | 200 / 201 |
| `wipe_inward` | 100 / 100 | 0 / 0 | 0 / 0 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 198 / 201 |
| at 100% | 100 / 100 | 0 / 0 | 0 / 0 | 99 / 100, 2.000 / 2.000 | 0.421 / 0.417 | 198 / 200 |
| at 0.1 mm | 100 / 100 | 0 / 0 | 0 / 0 | 99 / 100, 2.000 / 2.000 | 0.100 / 0.100 | 198 / 201 |
| all | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 198 / 201 |
| all, outer wall first | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 0 / 1 | | 102 / 102 |
| all, inner-outer-inner, three walls | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 200 / 201 |
| all, walls clockwise | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 199 / 195 |
| all, `arachne` | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 198 / 201 |
| all, scarf seams on all | 100 / 100 | 99 / 99 | 100 / 100, 0.177 / 0.177 | 100 / 99, 2.000 / 2.000 | 0.209 / 0.210 | 201 / 200 |
| all, `wipe` off, or `wipe_distance` 0 | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 0 / 0 | | 200 / 201 |
| all, `wipe_distance` 8 | 100 / 100 | 99 / 99 | 100 / 100, 0.072 / 0.072 | 99 / 100, 8.000 / 8.000 | 0.210 / 0.209 | 106 / 101 |
| all, `seam_gap` 0 | 100 / 100 | 99 / 99 | 100 / 100, 0.080 / 0.080 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 198 / 201 |
| all, `seam_gap` 0.5 mm | 100 / 100 | 99 / 99 | 100 / 100, 0.465 / 0.465 | 99 / 100, 2.000 / 2.000 | 0.210 / 0.209 | 198 / 201 |
| all, Centauri Carbon | 100 / 100 | 99 / 99 | 100 / 100, 0.069 / 0.069 | 100 / 100, 1.200 / 1.200 | 0.209 / 0.209 | 202 / 201 |
| all, frame | 60 / 60 | 58 / 58 | 60 / 60, 0.130 / 0.106 | 60 / 60, 2.000 / 2.000 | 0.207 / 0.206 | 100 / 94 |
| all, steps | 65 / 65 | 61 / 62 | 65 / 65, 0.099 / 0.088 | 65 / 65, 2.000 / 2.000 | 0.201 / 0.204 | 118 / 124 |
| all, cylinder | 50 / 50 | 49 / 49 | 50 / 50, 0.119 / 0.121 | 50 / 50, 2.000 / 2.001 | 0.207 / 0.206 | 109 / 118 |
| all, scarf seams, cylinder | 50 / 50 | 49 / 49 | 50 / 50, 0.170 / 0.173 | 50 / 50, 2.000 / 2.000 | 0.206 / 0.207 | 109 / 123 |
| all, tube | 80 / 80 | 78 / 77 | 80 / 80, 0.122 / 0.122 | 80 / 80, 2.000 / 1.976 | 0.206 / 0.205 | 156 / 165 |
| all, outer wall first, tube | 80 / 80 | 78 / 77 | 80 / 80, 0.122 / 0.122 | 2 / 1 | | 120 / 122 |
| all, walls clockwise, tube | 80 / 80 | 78 / 78 | 80 / 80, 0.122 / 0.122 | 80 / 80, 2.000 / 2.000 | 0.206 / 0.206 | 141 / 164 |
| all, `arachne`, tube | 80 / 80 | 78 / 78 | 80 / 80, 0.122 / 0.122 | 80 / 80, 2.000 / 2.000 | 0.206 / 0.206 | 154 / 158 |
| all, scarf seams on all, tube | 80 / 80 | 78 / 77 | 80 / 80, 0.174 / 0.174 | 80 / 80, 2.000 / 1.976 | 0.206 / 0.205 | 158 / 159 |
| all, `wipe_distance` 8, tube | 80 / 80 | 78 / 77 | 80 / 80, 0.122 / 0.122 | 80 / 80, 8.000 / 7.901 | 0.206 / 0.205 | 121 / 113 |
| all, holes | 402 / 407 | 390 / 391 | 402 / 406, 0.116 / 0.111 | 402 / 402, 2.000 / 1.953 | 0.205 / 0.226 | 736 / 760 |
| all, `arachne`, holes | 402 / 402 | 390 / 388 | 402 / 401, 0.116 / 0.112 | 402 / 402, 2.000 / 2.000 | 0.205 / 0.205 | 722 / 723 |
| all, Centauri Carbon, cylinder | 50 / 50 | 49 / 49 | 50 / 50, 0.104 / 0.105 | 50 / 50, 1.200 / 1.200 | 0.207 / 0.212 | 108 / 108 |
| all, Centauri Carbon, tube | 80 / 80 | 78 / 68 | 80 / 80, 0.106 / 0.102 | 80 / 80, 1.200 / 1.091 | 0.205 / 0.202 | 172 / 149 |
| all, arcs, tube | 80 / 80 | 78 / 71 | 80 / 80, 0.122 / 0.118 | 80 / 80, 2.000 / 1.881 | 0.206 / 0.201 | 154 / 163 |

The two slicers put the cube's seam on different corners, so its loops
are paired by what a corner is like, not where it is: a move is
measured in its own loop's frame, along the way the loop sets off and
across it. In every cube row all 100 loops pair, and the move a loop
is come at with (0.400 mm, 30 degrees in behind its last edge), the
move in (0.072 mm, a third of the corner round), and the wipe (its
length, and how far from the wall it ends) are the same in both files
to the last place written. With `wipe_on_loops` alone the wipe sets
off from the move in and runs back onto the wall, ending 0.036 mm off
it in both; inward it runs 0.21 mm inside the wall, half its width,
0.42 at 100% and 0.10 at 0.1 mm. What is pulled back agrees as it did
before any of this: with `retract_before_wipe` at 0% and at 70%, 1.130
and 0.370 mm before and during the wipe in the reference and 1.123 and
0.377 here (the wipe's speed, the wall's, is F9742 there and F9540
here, as it was), at 100% the whole 1.5 mm before it in both, and
after an inward wipe the whole 1.5 mm in one move in both whatever
that setting. Retraction counts move as they do without the options,
with the seams' places: on the cube the reference's inward wipe ends
within a millimetre of where its first two layers' fill starts, and
those two moves go unretracted.

On round parts the reference's walls have half as many corners, so
no loop pairs point for point; of the tube's 80 loops 51 have seams
that turn alike in the two files, and on those the two moves differ
by at most 0.002 mm and 2 degrees, and the wipe's length and its
distance from the wall by 0.002 mm (68 loops with `arachne`, 61 laid
clockwise, 36 with scarf seams, to the same figures or within 0.3
degrees of them). Where a row's
means differ the seams do: on the frame the reference starts its
outer loop on a straight edge and this engine at a corner, and the 29
loops round the hole, where both start at a corner, are move for move
the same; on `holes` this engine has five outer loops more than the
reference with classic walls, as it had.

Fewer loops are come at from inside, or wiped their whole length, in
three kinds of row, each for the shape of the wall there and not for
these moves. The tube's first layer: this engine's hole has a notch
0.16 mm deep in its inner wall there, the seam is put at it, and the
point to come from has no wall beside it (one loop, wiped 0.12 mm
straight in where the reference wipes 2 mm). And with arc fitting on,
the wall round the tube's hole has a hook 0.05 mm long in it on some
layers, the seam goes to that as the sharpest corner, and a seam that
doubles back is not come at from inside, and most such are wiped by
the one short move in: 10 of 78 loops with the Centauri Carbon's
presets and 7 of 78 with the U1's. The notch and the hook are in the
files from before this work.

The reference's own file, timed here as the reference plans it, comes
to within a second of the reference's own time on all 45 files (a
move that lays nothing was already read as travel, and a wipe that
pulls nothing back as a wipe). With the three options off, as both
printers' presets have them, the G-code is byte for byte what it was
before, on one thread and on seven, on 56 files: seven parts with each
printer's presets as they are, with `arachne`, with scarf seams on all
loops and with the outer wall first.

Two things differed from the reference on purpose when this was
measured (Status, above). On the frame, the reference comes at the wall
round the square hole from past its corner on all 29 layers that have
one, and so does this engine; but at the old pin the point was exactly
0.4 mm from the wall it belongs to, and the reference only counted a
wall nearer than 0.4 mm, so it was the rounding of that point's
coordinates that let the move be made. Here the wall is not looked for
beside its own point, as in the reference since aceRage/EdgeSlicer#960.
And the reference makes
the inward wipe for a filament whose own `wipe` is off, if any other
filament's is on (found by reading; the two-filament fixture's
settings name one filament, and the reference prints it in one).

Fuzzy skin differs from the reference in two ways, on purpose (a third,
the Voronoi noise below, is gone since aceRage/EdgeSlicer#945):

- The reference's fuzz is random and comes out differently every time
  it slices. Here each wall's random numbers are seeded from the wall
  itself (its layer's height, its first point, how many points it has),
  so a file is the same on every run and at any thread count, which is
  why the lengths above only agree to a fraction of a percent.
- `voronoi` noise is libnoise's as written, as in the reference since
  aceRage/EdgeSlicer#945, which patches libnoise to do its sum in
  `unsigned int`. Before it the reference's result depended on what
  compiled it: libnoise's value noise overflows a signed integer on
  purpose, and a compiler that takes that for impossible (clang, so the
  macOS build) dropped a mask and returned noise from -3 to 1 where
  libnoise documents -1 to 1, pushing walls out by up to three times
  the thickness set. On the mushroom the macOS build laid 1.24 m of
  overhang wall with `voronoi` fuzz where this engine lays 0.23 m, as
  both do with any other noise.
- A wall is cut where fuzz starts and stops by plain geometry, not
  through the clipping library the reference uses for it.

Fuzzy skin painted on a model, or set for one part by a modifier, is
not read: the settings fuzz every part alike.

Classic walls are untouched: every file that sets `classic` is byte for
byte what it was.

Ironing. With the U1's presets (lines 0.15 mm apart, 10% flow,
30 mm/s) on parts from `tools/make_fixture.py` (`cube`; `steps`, three
tiers with a top surface on each, the lowest with a hole through it;
`twotone`, in two filaments) and on plate 2 of `mcbrim_test.3mf`, the
lettered plate. C++ slicer against this engine: the layers ironed, the
ironing laid, and the time ironing adds, which is each slicer's file
timed here as the reference plans, less the same slicer's file with
ironing off.

| Part, `ironing_type` | Layers ironed | Ironing, m | Time added |
|---|---|---|---|
| cube, `top` | 1 / 1, the same | 2.561 / 2.561 | 85 s / 85 s |
| cube, `topmost` | 1 / 1, the same | 2.561 / 2.561 | 85 s / 85 s |
| cube, `solid` | 8 / 8, the same | 18.284 / 18.284 | 574 s / 614 s |
| steps, `top` | 3 / 3, the same | 7.251 / 7.251 | 243 s / 243 s |
| steps, `topmost` | 1 / 1, the same | 1.254 / 1.254 | 40 s / 40 s |
| steps, `solid` | 18 / 18, the same | 51.346 / 51.303 | 1601 s / 1724 s |
| twotone, `top` | 2 / 2, the same | 5.148 / 5.148 | 173 s / 173 s |
| twotone, `topmost` | 1 / 1, the same | 2.561 / 2.561 | 86 s / 86 s |
| twotone, `solid` | 13 / 13, the same | 36.827 / 36.855 | 1167 s / 1248 s |
| lettered plate, `top` | 3 / 3, the same | 13.457 / 14.557 | 486 s / 520 s |
| lettered plate, `topmost` | 1 / 1, the same | 2.257 / 2.256 | 88 s / 88 s |
| lettered plate, `solid` | 16 / 16, the same | 136.78 / 143.37 | 4754 s / 5220 s |

On the three made parts the ironing of a layer is the reference's to a
tenth of a millimetre of path on every layer of `top` and `topmost`,
with the lines in the same places and swept from the same corner (on
the cube and the two-colour part the box round a layer's ironing and
the point it starts at agree to 0.001 mm on every layer; on the top
tier of `steps` the first line is laid from its other end, which moves
the turns to the other side and the box by 0.07 mm), at the same width
(0.40 mm), plastic (0.003 mm³ a millimetre), speed (30 mm/s) and
acceleration, and last in its island in both. Every
other feature is what this engine lays without ironing, to the
millimetre and the filament fed. The same holds with the options
changed, on `steps` with `top`: an inset of 0.6 mm with lines 0.1 mm
apart at 15% flow (9.929 m in both), `ironing_angle` at 30 (7.244 m),
that angle fixed (7.252 m), `concentric` (7.138 m, the same loops,
begun at the same corner or, where two corners are as near the middle
of the object, at the other of them), `ironing_speed` at 15 (the time added is 483 s in both),
`top_layer_direction` at 20, and with `only_one_wall_top` off and the
top surface `monotonic`.

Where the two differ, and why:

- A first layer that is ironed (`solid`): ironing never goes faster
  than its own speed, and on the first layer no faster than that
  layer's fill either, as in the reference since aceRage/EdgeSlicer#948
  (GCode.cpp `_extrude`; before it, the reference ironed the first
  layer at `initial_layer_infill_speed`, 105 mm/s with the U1's presets
  where ironing is set to 30). That was the whole of the 7% by which
  `solid` took longer here on the made parts against the old pin: with
  `initial_layer_infill_speed` set to 30 the time added is 612 s
  against 614 s on the cube and 1724 s in both on `steps`.
- On two layers of `steps` with `solid` the ironing is 4.7% short of
  the reference's (519 mm against 545 mm, 381 mm against 398 mm): those
  are the layers whose only solid fill is the band under a bridge's
  edge, which this engine draws a little narrower (206 mm of solid
  fill there against 217 mm), and ironing follows the fill.
- Two filaments' shares of a layer meet 0.05 mm from where the
  reference's regions do, so on `twotone` with `solid` one filament
  irons 0.25% more and the other as much less.
- On the lettered plate this engine irons 8% more with `top` and 5%
  more with `solid`, all of it on the layers where parts in different
  filaments lie side by side, and all of it within 0.2 mm of where they
  meet. The reference keeps ironing the inset back from the edge of the
  layer's outline, and its outline has cracks a few micrometres wide
  where two parts of an object do not meet exactly, so it keeps the
  inset back from those as well; this engine closes such cracks when it
  slices (see the painted plate above), and irons up to where the parts
  meet, as the reference itself does where they meet exactly (on
  `twotone`, flush, both iron to the join; with the second block moved
  3 micrometres away the reference stops 0.2 mm short of it, 2561 mm on
  that layer where it laid 2587 mm, and this engine lays 2587 mm). The
  last layer, all one filament, is the reference's to 0.04%.

Not as the reference besides: the fan is set for ironing before the
move to it and given back straight after, where the reference changes
it as the first ironing line begins and as the next line of another
kind does; the file has no `;HEIGHT:` comment under `;TYPE:Ironing`
(this engine writes a layer's height once, at its start, unless the
print has lines of other heights: see `infill_combination`); where the
loops of a `concentric` area fall into several nests each is taken
nearest first; and the reference's dithering of ironing
through an image is not here. The ironing flow calibration's ramp is
`iron_ramped`.

Sparse patterns. Of the reference's twenty-seven these are laid:
`grid`, `rectilinear`, `alignedrectilinear`,
`triangles`, `tri-hexagon`, `cubic`, `quartercubic`, `crosshatch` (the
reference's default, and what 130 of the 184 Elegoo process profiles
set), `gyroid`, `honeycomb`, `3dhoneycomb`, `lateral-honeycomb`,
`lateral-lattice`, `zigzag`, `crosszag`, `hilbertcurve`,
`archimedeanchords`, `octagramspiral`, `tpmsd`, `tpmsfk` and, below,
`lockedzag`. The first nine are
every pattern the Snapmaker
and Elegoo profiles in the reference ask for. The six made of straight
lines are the sets of lines FillRectilinear.cpp hands to
`fill_surface_by_multilines`, each set's direction and sideways move
taken from there (cubic and quarter cubic move with the layer's
height); the lateral lattice and lateral honeycomb are two more such
sets, leaning by `lateral_lattice_angle_1` and `_2` and by
`infill_overhang_angle`. `zigzag` and `crosszag` are rectilinear lines
joined only to the row after, from alternate ends row by row, so the
joins fall on the same side layer after layer (`has_consistent_pattern`);
a cross zag's lines move `infill_shift_step` every second layer. The
rest are laid over the area, cut to it, and their ends joined and
anchored along the outline as the crossing lines' are: cross hatch
(FillCrossHatch.cpp), gyroid (`make_gyroid_waves` in FillGyroid.cpp),
honeycomb (FillHoneycomb.cpp), 3D honeycomb (Fill3DHoneycomb.cpp),
TPMS-D (FillTpmsD.cpp), TPMS-FK (FillTpmsFK.cpp; traced through squares
of 0.4 mm, `marching.rs`) and the three curves that fill a plane with one
line (FillPlanePath.cpp), which are laid over the whole object and are
joined only up to half density, as there. On a 20 mm cube with the U1's
presets, C++ slicer against this engine, sparse fill in metres and how
much of each file's sparse plastic lies within 0.3 mm of the other's:

| Pattern | At 15% | Lies together | Also at |
|---|---|---|---|
| `grid` | 14.51 / 14.36 | 95% | |
| `rectilinear` | 14.06 / 14.06 | | |
| `alignedrectilinear` | 14.06 / 14.06 | | |
| `triangles` | 12.97 / 12.97 | 97% | |
| `tri-hexagon` | 12.97 / 12.97 | | 30%: 24.49 / 24.49, 100% |
| `cubic` | 13.10 / 13.10 | 99.8% | 35%: 28.30 / 28.29, 99.4% |
| `quartercubic` | 13.79 / 13.81 | | 10%: 9.76 / 9.73, 93% |
| `crosshatch` | 14.18 / 14.20 | 98.6% | 40%: 31.90 / 31.72, 99.4% |
| `gyroid` | 13.29 / 13.29 | 99.9% | 5%: 5.37 / 5.37, 99.6% |
| `honeycomb` | 16.81 / 16.89 | 98.5% | |
| `3dhoneycomb` | 12.62 / 12.69 | 94% | |
| `lateral-honeycomb` | 14.52 / 14.56 | 94% | |
| `lateral-lattice` | 13.84 / 13.93 | 97% | |
| `zigzag` | 14.06 / 14.06 | 99.9% | |
| `crosszag` | 14.11 / 14.11 | 99.9% | |
| `hilbertcurve` | 13.59 / 13.59 | 98% | |
| `archimedeanchords` | 14.16 / 14.16 | 99.8% | |
| `octagramspiral` | 14.21 / 14.21 | 98% | |
| `tpmsd` | 14.41 / 14.42 | 92% | |
| `tpmsfk` | 13.87 / 13.85 | 99.5% | 30%: 25.72 / 25.73, 99.8% |

`adaptivecubic` and `supportcubic` (FillAdaptive.cpp; `octree.rs` and
`hooks.rs` in `edge-infill`) fill a part with cubes standing on a corner,
halved where the part's surface or a bridge over infill passes through
them (support cubic: only where the surface faces up). Bodies of an
object that never touch each have their own tree. Lines that end on
another are joined or hooked beside it. Metres of sparse fill, C++
slicer / this engine, and how much of ours lies within 0.01 mm of a line
of the reference's:

| Part, set | Adaptive cubic | Support cubic |
|---|---|---|
| `steps`, 15% | 6.04 / 6.06, 99.4% | 6.04 / 6.06, 99.4% |
| `steps`, 40% | 14.27 / 14.28, 99.4% | 14.27 / 14.28, 99.3% |
| `steps`, 2.5 times as large | 116.21 / 116.28, 99.8% | 116.85 / 116.92, 99.8% |
| `table` | 2.47 / 2.47, 99.9% | 2.47 / 2.47, 99.9% |
| Benchy | 12.60 / 12.55, 97.7% | 12.60 / 12.55, 97.8% |

A bridge over such infill is cut into flat triangles to find the cubes it
passes through (`edge_infill::flat_triangles`), whatever its outline is
like: with one wall it often ends in a sliver that crosses itself by a
nanometre, and until 2026-12-23 the plate was refused for that.

Each region has cubes of its own density (`steps` at 30% with a height
range at 60%: 16.00 / 16.01 m), and on a raft the lines are measured from
the part's foot, as its cubes are (on a raft of 3: 6.05 / 6.04 m); the
reference does both since cff428bd5b. The cubes, and the branches of
`lightning`, are spaced for the width a sparse line has on the nozzle that
lays it: `sparse_infill_line_width`, at 0 `line_width`, at 0 the nozzle's
own (0.8 and 0.4 mm nozzles on one plate: within 0.05 %). Not explained: where a bridge over
infill is about
square, its direction can be another of the pattern's three, as with
tri-hexagon (`steps`, 15%: 2.99 / 2.72 m of bridge).

`lightning` (Fill/Lightning; `lightning.rs`) grows branches from the top of
each object down, only under what has no sparse fill above it and is further
from a wall or another branch than a line's width over the density. From
layer to layer loose ends draw back and bends straighten
(`lightning_overhang_angle`, `lightning_prune_angle`,
`lightning_straightening_angle`). Its lines do not lie on the C++ slicer's,
and cannot: the order the points are held up in is shuffled by a hash of
their exact place, so that an outline a millionth of a millimetre off gives
other trees. Given the reference's own outlines, and with its slips mended
in a test build, this engine grows every branch from the same place and in
the same order on seven small parts of eight, and all but two of 47 on the
eighth. Filament of the sparse fill on the U1 in mm, C++ slicer / the same
without its slips / this engine: `steps` at 15% 129.3 / 130.4 / 126.9 and at
40% 236.0 / 236.2 / 234.4, `table` 58.4 / 59.3 / 57.4, Benchy 199.3 / 182.9
/ 192.6, the bunny 829.6 / 870.9 / 798.8. The slips are not kept: a tree cut
off by a wall should grow from that wall, and the reference hardly ever
finds the one in between (it gives a function that wants a point and a
direction two points, that function has a sign the wrong way round, and the
distance is measured from a value not yet set); and it leaves out some
points a new branch already holds up. Nor is it kept that every layer counts
as `layer_height` high. Each region has trees by its own density and angles,
and on a raft each layer its own branches, as in the reference since
cff428bd5b.

Where less than everything lies together the pattern's own lines are
in the same places, checked line by line; what differs is which wall a
join or an anchor runs along (for `tpmsd`, `3dhoneycomb` and
`lateral-honeycomb` that is most of the difference there is). On plate
2 of `mcbrim_test.3mf`, four
objects of several parts each, cross hatch, gyroid, cubic and grid lie
98% together and come to within 1% of the reference's length (they lay
45 to 50% together before each object had its own middle), and
honeycomb, 3D honeycomb, the Hilbert curve and the lateral lattice
come to within 0.5% of its length. `rectilinear` is 1% from it there and
lies 79% together: its lines are at the reference's offsets, but in areas as
small as a letter's the runs along the walls that join them are much of
the plastic, and they are not always taken along the same wall. `crosszag`,
`lockedzag` and `tpmsfk` lie 99% to 100% together there and within 0.2% of
the length; `zigzag` is 2.6% longer, joined on every second layer round one
letter where the reference breaks off (not looked into).

A zigzag begins its rows from alternate ends, counted from the edge of a
box round the object (`extended_object_bounding_box`), not from its middle:
at 25% and 30% every join lay at the other end of its row before (88% to 90%
together; 99.9% and more now, on `cube` and `holes`). Sparse fill on the
first layer, as with no bottom shell, lies as far apart as on the rest, not
by the first layer's wider lines, and so under the next layer's.

`lockedzag` (`FillLockedZag` in FillRectilinear.cpp; `locked_zag.rs`) lays
a skin `skin_infill_depth` wide along the walls, which moves from layer to
layer as a cross zag does, and square to it a skeleton inside that reaches
`infill_lock_depth` into the skin; each has its density, its line width
and, where `locked_skin_infill_pattern` or `locked_skeleton_infill_pattern`
says so, another pattern. With `infill_instead_top_bottom_surfaces` the
solid surfaces are laid as skin, bridges among them, which are then held up
by supports whatever `bridge_no_support` and `max_bridge_length` say, as in
the reference. Laid for several layers at once (`infill_combination`) and in
a 0.8 mm nozzle's slabs each band keeps its own width. U1, metres of sparse
fill, reference / here, and how much lies within 0.1 mm of the other's:

| Part | Sparse, m | Together |
|---|---|---|
| `cube` | 28.81 / 28.81 | 100% |
| `holes` | 50.42 / 50.46 | 99.6% |
| `holes`, 30% and 10%, lines 0.5 and 0.6 mm, 4 and 2 mm deep | 43.65 / 43.62 | 99.6% |
| `holes`, skin `rectilinear`, skeleton `gyroid` | 48.98 / 48.84 | 98.4% |
| `steps`, instead of solid | 22.57 / 22.55 | 99.8% |
| `holes`, instead of solid | 62.32 / 62.33 | 99.8% |
| Three parts, skin `line` | 51.57 / 51.60 | 99.3% |
| Three parts, skeleton `line` | 51.12 / 51.12 | 100% |
| Three parts, both `line` | 50.13 / 50.17 | 99.3% |
| Three parts, both `line`, 40% and 12%, 0.5 and 0.6 mm wide, 4 and 2 mm deep | 50.29 / 50.29 | 100% |

A project that says nothing of the bands' widths has them as wide as the
nozzle (100%). Where its nozzles print with processes of their own the
list for each filament had 0 for it, the width of lines nobody sets
(0.45 mm), and the fill came out 14% too thick, until 2026-12-24.

Not as there: a bridge over a locked zigzag runs across the skeleton's
lines. The reference looks for the lines a bridge ends on as if the fill
were one zigzag that runs as the skin does
(`generate_sparse_infill_polylines_for_anchoring`), and so lays the bridge
along the skeleton's lines, where each of its own lies between two of them
from wall to wall. The two bands of regions that differ on one layer are
laid each by its own settings. In a slab of two layers the skin in place of
a solid surface is as high as the slab; there it has one layer's height
(`set_outlook_range` leaves out how thick the surface was) and fills half.
With `infill_combination` as well the reference also lays the fill it has
left out of the lower layers, for it takes their empty areas as solid ones:
1214 mm of filament there and 938 here on two small blocks.

`concentric` is laid as sparse fill, on top and bottom surfaces and as
solid fill inside (FillConcentric.cpp; `concentric.rs`): loops of one
width where they lie apart, walls of changing width where the area is
filled full, on top and bottom in the order of `top_surface_fill_order`
and `bottom_surface_fill_order`. Metres, C++ slicer / this engine, and
the share of ours within 0.05 mm of the reference's, all four patterns
`concentric`:

| | `steps`, 20% | together | `benchy`, 15% | together |
|---|---|---|---|---|
| top surface | 2.89 / 2.89 | 100% | 3.50 / 3.50 | 99.8% |
| bottom surface | 2.16 / 2.16 | 100% | 0.46 / 0.46 | 99.0% |
| solid fill inside | 13.79 / 13.76 | 100% | 21.44 / 21.46 | 99.3% |
| sparse fill | 10.42 / 10.48 | 98.7% | 19.03 / 19.01 | 98.2% |
| bridge over infill | 2.71 / 2.46 | | 3.63 / 3.57 | |

The bridges over infill of `steps` run along the other pair of the loops'
sides on two layers, where the area is near square; not explained. Not as
the reference: a wall that is no loop keeps its whole length, where there
it loses the seam gap; and a bottom surface on supports takes the order
set for bottoms, which there it does not.

`contourconcentric`, on top and bottom surfaces and as solid fill inside,
lays loops along the outer edge alone and stops them at the holes, as near
as straight lines end there. The reference does not offer it for sparse fill.
A bridge over air may be laid in such loops or in the spiral that insets
from its edge (`bridge_pattern`), from the edge in or the middle out
(`bridge_fill_order`), fitted to the area at any `bridge_density`. On
`bridge`, `table` and `ledge` of `tools/make_fixture.py`, either pattern, at
80, 100 and 120 %, thick or not, as much bridge as in the reference to
0.01 m, at its speeds. After such a line, and after one of a bridge laid
with its own order, the nozzle is not wiped back over it; after any other
bridge it is (GCode.cpp `extrude_infill`).

Or in waves (`wave`, `wavezigzag`; FillWave.cpp, `edge-infill` `wave.rs`):
lines that follow the edge that holds the bridge and go out from it one
after another, each held by the one before, laid before the layer's walls
at `wave_bridge_speed`, round and 0.8 of their width apart whatever
`thick_bridges` says (`thick_wave_bridges`). `auto` lays a bridge held on
two sides in straight lines and one held on one in waves, unless supports
are on, and `cantilever_bridge_pattern` gives those held on one side a
pattern of their own; `onewayrectilinear` lays straight lines that all start
where the bridge is held. On a ledge, a span, an inner corner and a plate on
a column, each of the nine choices, against the reference 6ebfe26d14: the
filament within 0.01 %, every wave on the reference's to 0.06 mm, laid the
same way round and in its order (on the plate with `thick_wave_bridges` off
7 % of them the other way round). Where two directions are equally good, as
across a square, straight lines may take the other.

`top_surface_global_fill` and `bottom_surface_global_fill` lay a surface in
one sweep across its holes (FillRectilinear.cpp
`polylines_from_global_sweep`), and `bridge_global_fill` the straight lines
of a bridge over air: `monotonicline`, `rectilinear` and
`alignedrectilinear` row after row, each the other way from the one before;
`contourconcentric` from the edge in and `archimedeanchords` from the middle
out, where no order is set. Other patterns are left as they are. As the
orders do, both hold here on a bottom surface over supports too. `holes` of
`tools/make_fixture.py`, U1 or Centauri Carbon, 0.4 mm; the lines of top and
bottom surfaces, reference / here, how many of the reference's are the same
line here, and how many the same line in the same place in the order:

| Pattern | Order | Top | Same | In order | Bottom | Same | In order |
|---|---|---|---|---|---|---|---|
| `monotonicline` | one sweep | 526 / 526 | 526 | 466 | 281 / 281 | 281 | 281 |
| `rectilinear` | one sweep | 220 / 220 | 220 | 200 | 126 / 126 | 126 | 126 |
| `alignedrectilinear` | one sweep | 196 / 196 | 196 | 194 | 126 / 126 | 126 | 126 |
| `contourconcentric` | one sweep | 228 / 228 | 221 | 221 | 127 / 127 | 126 | 126 |
| `contourconcentric` | default | 233 / 233 | 220 | 2 | 127 / 127 | 127 | 5 |
| `archimedeanchords`, tops | one sweep | 420 / 419 | 412 | 411 | | | |
| `archimedeanchords`, tops | `inward` | 420 / 419 | 412 | 411 | | | |

Where the straight lines are out of order they are the last layer's, whose
islands are taken in another order, or a line alone on its surface laid from
its other end. In the default order the pieces of
`contourconcentric` are chained by the shortest hops as there, but from
another first piece.

`spiralinset` (FillSpiralInset.cpp; `spiral_inset.rs`) joins the loops of
`concentric` where the next lies inside the one just laid and can be reached
without leaving the surface, from the middle out unless the order is
`inward`; walls that are no loop go at the middle of the spiral nearest. On
all solid surfaces, reference / here, and how much of the lines lies within
0.1 mm of the other's (at the least of both ways):

| Part | Whole print, m | Top | Bottom | Solid inside |
|---|---|---|---|---|
| `cube` | 37.12 / 37.12 | 99.6% | 99.2% | 99.6% |
| `holes` | 100.79 / 100.80 | 99.9% | 99.9% | 99.8% |
| `holes`, `inward` | 100.80 / 100.80 | 99.9% | 99.9% | 99.8% |
| `holes`, top 50%, bottom 70% | 96.48 / 96.48 | 93.7% | 94.7% | 99.8% |

A spiral may begin at another corner than there and `holes` falls into 66
lines on top for 67 and 41 for 36 at the bottom: the reference never begins
at the first corner of a loop, whose point it has twice (with that corner
passed over the cube is the same to the line), and nests side by side are
taken in another order.

The curves on `holes`, U1, 0.4 mm, top, bottom and solid fill inside all of
one pattern, reference / here:

| Pattern | Top | Same | Bottom | Same | Whole print, m |
|---|---|---|---|---|---|
| `archimedeanchords` | 420 / 419 | 412 | 259 / 260 | 256 | 99.16 / 99.20 |
| `octagramspiral` | 533 / 533 | 533 | 255 / 255 | 255 | 99.01 / 99.05 |
| `hilbertcurve` | 539 / 539 | 539 | 290 / 290 | 290 | 99.10 / 99.13 |

`steps` with a Hilbert curve on tops at half density, where the pieces are
joined, 37.99 / 38.00 m; on `holes` thinned so, an octagram spiral's joined
top is 52 / 49 lines, 34 of them the same (which ends are joined differs;
not looked into). Solid fill inside laid with loops or a curve is told
narrow or wide after what the reference fills before it is taken out of it
(Fill.cpp `group_fills`): the rings round the holes are two lines wide to
ten units, and were told wide before.

Not laid, and printed as a grid with a note: `spiralinset`, which the
reference offers for solid surfaces alone.

`adaptive_infill_mode` lays gyroid, TPMS-D and TPMS-FK denser near the
part's surface than deep inside it, down to
`adaptive_infill_interior_density` along `adaptive_infill_gradient`
(AdaptiveInfillField.cpp; `graded.rs`): from a grid of how deep each point
of the object lies, by that depth (`stepped_shells`, `smooth_blend`) or
about the middle of each lobe of a body (`distance_warp`, `lobes`,
`normal_x`, `normal_y`, `normal_z`). U1, 25% at the surface and 5% inside
where nothing is said, metres of sparse fill, reference / here, and the
lesser share within 0.1 mm of the other's:

| Part and settings | Sparse, m | Together |
|---|---|---|
| `cube`, gyroid, `distance_warp` | 15.96 / 15.96 | 99.8% |
| the same, `smooth_blend` | 18.53 / 18.57 | 99.2% |
| the same, `stepped_shells` | 18.86 / 18.86 | 99.9% |
| the same, `lobes` | 16.12 / 16.12 | 99.7% |
| the same, `normal_z` | 15.17 / 15.16 | 99.6% |
| the same, `normal_x` | 10.60 / 10.58 | 99.4% |
| `holes`, gyroid, `lobes` | 26.71 / 26.69 | 99.7% |
| `holes`, TPMS-D, `distance_warp`, `quadratic` | 35.52 / 35.50 | 99.1% |
| `holes`, TPMS-FK, `lobes`, `exponential` | 24.86 / 24.87 | 99.7% |
| `holes` turned 45 degrees, TPMS-D, `normal_z` | 24.82 / 24.79 | 98.7% |
| `islands` separated, gyroid, `normal_y`, two lines | 5.10 / 5.10 | 100% |
| `funnel` on a raft, gyroid, `distance_warp` | 2.91 / 2.91 | 100% |
| `steps`, TPMS-D 30%, `stepped_shells` to 8% | 12.23 / 12.22 | 95.1% |

On `steps` TPMS-D is off with the mode off as well (15.47 / 15.49 m,
97.4%; not looked into). Where a wall runs through points of the grid the
last digits say whether they are inside, and with that where a lobe's
middle is: an outline is taken to a tenth of a micron for it here, the
nanometres the cutting leaves having moved the pattern on `holes` (73%
together).

What the fill is laid about (2026-12-23, U1): `infill_complete_top` closes
the square tops of 3D honeycomb's cells (`addTops`);
`symmetric_infill_y_axis` mirrors a zigzag's areas about the object's
middle and its lines back; `align_infill_direction_to_model` turns fill,
ironing and the bridges over infill that go by an angle by how far the
object is turned (`Project::instance_turns`); `separated_infills` lays
sparse and inner solid fill about the middle of each connected body, and
`center_of_surface_pattern` a top's or a bottom's curve about the body or
the object (`connected.rs`, PrintObject.cpp `prepare_infill`, Fill.cpp
`infill_body`). Metres, reference / here, and the lesser share of either's
lines within 0.1 mm of the other's; `islands` is three blocks apart:

| Part and settings | Lines | m | Together |
|---|---|---|---|
| `cube`, 3D honeycomb, closed | sparse | 13.67 / 13.65 | 97.2% |
| `holes`, 3D honeycomb, closed | sparse | 23.97 / 23.82 | 94.8% |
| the same, left open | sparse | 22.50 / 22.35 | 94.5% |
| `holes`, zigzag mirrored | sparse | 23.76 / 23.80 | 99.7% |
| `holes`, crosszag mirrored | sparse | 23.77 / 23.75 | 99.6% |
| `cube`, locked zigzag mirrored | sparse | 28.81 / 28.81 | 100% |
| `holes` turned 30 degrees, grid | sparse | 22.16 / 22.16 | 99.9% |
| | ironing | 14.94 / 14.94 | 100% |
| the same, octagram spiral | internal bridge | 5.30 / 5.31 | 99.9% |
| `islands` separated, grid | sparse | 7.94 / 7.94 | 95.9% |
| `islands` separated, gyroid | sparse | 8.12 / 8.12 | 99.8% |
| `islands`, octagram spiral about each body | top | 2.43 / 2.43 | 100% |
| `islands`, octagram spiral about the object | top | 2.41 / 2.41 | 100% |

The grid's lines on `islands` are the reference's; which ends are joined
differs in places (not looked into). Not as there: a mirrored locked zigzag
on a part that is not symmetric is filled whole, where the reference cuts
its bands with areas it did not mirror and leaves parts bare (`holes`:
36.92 m there, 50.56 here); and the fixed direction of bridges over 3D
honeycomb and cross hatch turns with the model as the lines under them do.
The longest stretch of bridge with nothing under it on `holes`, in mm:

| Under it | Turned, degrees | There | Here |
|---|---|---|---|
| 3D honeycomb | 20 / 45 / 70 | 8.7 / 40.6 / 8.9 | 4.3 |
| the same, 20% | 20 / 45 | 6.8 / 40.1 | 3.0 |
| cross hatch | 20 / 45 / 70 | 3.0 / 2.7 / 3.0 | 3.5 |
| the same, 20% | 20 / 45 | 5.4 / 39.6 | 2.8 |

An object of several parts that touch is laid about the middle of the box
of its layers when its bodies are told apart, as there, not about its own
middle: `abutting` (a sloping post against a block) with grid comes to
5.80 / 5.80 m and 99.9% within 0.02 mm, where it was 27.5%.

`bridge_angle` lays bridges that way, or turned by it from the way found
(`relative_bridge_angle`), and turns with the model where the fill does:
`bridge` at 30 degrees 0.722 / 0.722 m, `shelf` turned 30 degrees and set
to 70 0.457 / 0.457 m, all of both together.

`non_crossing` for adaptive and support cubic, metres and share within
0.1 mm: `holes` adaptive, one line 17.87 / 17.85, 99.7%, two lines 16.67 /
16.63, 99.6%; `steps` support cubic, two lines 5.07 / 5.00, 97.9%. What is
left there is mirrored: which of two equally long ways round a symmetric
outline is taken.

Tree supports, 2026-11-11, after the port of the organic trees, against
the C++ slicer (U1 presets unless said; support and dense layers in m,
from the G-code; "overlap" is the intersection over union of the support
area, every layer rasterised at 0.1 mm, the part placed alike):

| Part | Reference | Before the port | Now | Dense, ref / now | Overlap |
| --- | --- | --- | --- | --- | --- |
| owner's figurine (1.4 M triangles, A1) | 111.09 | 163.4 | 123.74 | 2.18 / 1.38 | 0.42 (0.33 before) |
| `mushroom` | 22.85 | 21.67 | 23.89 | 1.91 / 1.79 | 0.38 |
| `mushroom`, Centauri Carbon | 14.18 | 10.90 | 15.16 | 1.83 / 1.72 | 0.32 |
| `shelf` | 4.00 | 4.16 | 4.57 | 0.62 / 0.57 | 0.25 |
| `shelf`, Centauri Carbon | 3.83 | 2.68 | 3.85 | 0.54 / 0.52 | 0.26 |
| `shelf`, build plate only | 6.74 | 0.00 | 6.95 | 0.30 / 0.28 | 0.37 |
| `shelf`, no interface layers | 3.93 | 9.31 | 3.92 | 0 / 0 | 0.23 |
| `shelf`, gaps of 0.4 mm | 3.88 | 4.03 | 4.28 | 0.62 / 0.59 | 0.41 |
| `bridge` | 7.97 | 7.17 | 8.97 | 0.69 / 0.69 | 0.50 |
| `funnel`, 45 degrees | 11.86 | 15.25 | 11.03 | 0 / 0 | 0.42 |
| 3DBenchy | 40.57 | 81.07 | 39.92 | 0.65 / 0.56 | 0.28 |
| `mcbrim_test.3mf` plate 1 | 1.34 | 2.10 | 0.95 | 0 / 0.13 | 0.58 |
| `ledge` | 6.83 | 1.16 | 1.75 | 0.19 / 0.15 | 0.19 |

On the figurine the number of separate support outlines is the
reference's within one or two on every layer looked at (9 and 9 on the
first, 16 and 17 a hundred layers up, 19 and 21 at two hundred), and
per layer the support is mostly 5 to 20% over it, more near the top
(175 against 122 mm 360 layers up). No support line lies
over any of the part's lines in any of these; lines come within 0.25 mm
of an outer wall less often than the reference's (3260 pixels against
5143 on the figurine, 2026-11-12). Support with nothing under it (no support or part
within 0.3 mm on the layer below) is 62.8 mm2 over the figurine's 381
layers against the reference's 41.9 (668.5 before the port). The foot of
a branch on the part is dense on its own layer and the one above; the
reference prints the same two layers, its foot a layer lower and left
unprinted. Feet on the part are 0.2 mm over it (the bottom gap set) on
the 3DBenchy, `shelf` (U1 and Centauri Carbon) and `slopeshelf` (U1)
with two dense bottom layers and with none; the reference's are too with
two, and with none sit on the part on the 3DBenchy and `shelf`
(2026-11-12). With `tree_support_branch_distance_organic` 3 or 5 the
`shelf` is unchanged in both, as its tips are set along its roof's lines.

The support stage on the figurine takes 784 ms against 1084 ms before
the port (best of five, the two builds taking turns on a busy machine),
and 93 against 109 ms on `mcbrim_test.3mf` plate 1 with supports on.
`EDGE_TREE_TIMES` set prints each step's time.

Supports again, 2026-12-22, against the reference at 2611c93e95 (U1
presets, metres of line; "before" is this engine before it followed what
that version turns on for everyone: tips that reach out further, no hook
in a small loop, expansion that stops at walls, enforcers held to the
build plate, and the support pattern's own way of joining lines):

| Part | Support, ref / before / now | Dense, ref / before / now |
| --- | --- | --- |
| `mushroom`, tree | 21.80 / 23.89 / 22.63 (+3.8%) | 1.91 / 1.79 / 1.90 |
| `shelf`, tree | 3.81 / 4.57 / 3.84 (+0.8%) | 0.62 / 0.58 / 0.62 |
| `shelf`, tree, no dense bottom | 3.92 / 4.71 / 3.95 (+0.8%) | 0.48 / 0.46 / 0.48 |
| `shelf`, tree, build plate only | 6.59 / 6.95 / 6.50 (-1.4%) | 0.30 / 0.28 / 0.30 |
| `bridge`, tree | 7.55 / 8.99 / 8.23 (+9.1%) | 0.69 / 0.69 / 0.69 |
| `ledge`, tree | 6.68 / 6.15 / 7.46 (+11.8%) | 0.19 / 0.15 / 0.19 |
| `funnel`, tree, 60 degrees | 14.26 / 14.11 / 15.02 (+5.4%) | none |
| `mushroom`, normal | 24.14 / 23.75 / 24.14 | 2.68 / 2.58 / 2.68 |
| `shelf`, normal | 5.54 / 5.46 / 5.54 | 1.32 / 1.25 / 1.32 |
| `bridge`, normal | 7.17 / 7.27 / 7.17 | 0.89 / 0.84 / 0.89 |
| `ledge`, normal | 4.17 / 2.93 / 4.17 | 0.57 / 0.53 / 0.57 |
| `funnel`, normal, 60 degrees | 13.10 / 11.28 / 13.27 (+1.3%, one layer) | none |

The normal rows were measured again on 2026-12-25 against 6ebfe26d14,
when every step of the normal supports had been read against the
reference's. On whole models (U1, millimetres of filament of support /
dense layers, reference, before and now; "off" is how many layers differ
by over 2%):

| Model, normal supports | Reference | Before | Now | Off, before / now |
| --- | --- | --- | --- | --- |
| 3DBenchy | 1933.4 / 180.5 | 1951.8 / 181.7 | 1933.4 / 180.5 | 46 / 0 |
| 3DBenchy, snug | 1098.8 / 119.2 | 1111.6 / 117.9 | 1099.7 / 119.3 | 25 / 0 |
| Stanford bunny | 3831.7 / 469.8 | 3795.3 / 466.1 | 3837.9 / 466.3 | 156 / 2 |
| Voron cube | 730.0 / 155.8 | 754.4 / 164.6 | 730.1 / 155.8 | 78 / 0 |
| Voron cube, snug | 226.7 / 145.0 | 227.3 / 144.0 | 225.7 / 144.5 | 41 / 0 |

The bunny's two layers are the lowest, where the reference puts support
beside what hangs one layer over the bed and none under it.

Rafts, 2026-12-22, the same way (`raft_layers` in the name; "base" is
every open line, the supports standing on the raft with it):

| Part | Layers, ref / here | Base, ref / here | Dense, ref / here |
| --- | --- | --- | --- |
| `cube`, 1 | 101 / 101 | none | 0.63 / 0.63 |
| `cube`, 3 | 103 / 103 | 1.49 / 1.49 | 1.31 / 1.32 |
| `cube`, 5 | 105 / 105 | 1.82 / 1.77 (-2.5%) | 2.00 / 2.00 |
| two filaments with a tower, 3 | 34 / 34 | 2.50 / 2.50 | 2.41 / 2.41 |
| `mushroom`, normal supports, 1 | 71 / 72 | 24.19 / 24.61 (+1.7%) | 3.06 / 3.06 |
| `mushroom`, normal supports, 3 | 74 / 74 | 25.62 / 25.92 (+1.2%) | 3.47 / 3.48 |
| `mushroom`, tree, 3 | 74 / 74 | 22.31 / 22.77 (+2.1%) | 2.43 / 2.43 (-0.2%) |

What is on the raft has the reference's own length feature for feature,
and the tower its 21.45 m. Of two cubes with one on a raft each is as it
is alone, at the reference's heights; the reference has to be told not
to check for crossing paths to print that plate, though the two are far
apart. Branches that pass right by the object's footing on the raft are
dense there, a line's spacing out from it, as under any roof. In 24
random cases of the raft's and the supports' settings on three of these,
14 came out the same but for what the projects differ in already.

Tree supports of every style, 2026-12-25, against 6ebfe26d14, when all of
their steps had been read against the reference's (these take the place of
the trees' figures above; millimetres of filament of support / dense
layers; "off" is how many layers differ by over 2%):

| Model, tree supports | Reference | Before | Now | Off, before / now |
| --- | --- | --- | --- | --- |
| 3DBenchy, U1, organic | 1214.4 / 19.8 | 1288.0 / 19.9 | 1201.8 / 19.9 | 132 / 55 |
| 3DBenchy, U1, slim | 1382.7 / 38.7 | 1441.0 / 38.4 | 1382.8 / 38.7 | 87 / 0 |
| 3DBenchy, U1, strong | 2209.5 / 41.3 | 2245.8 / 41.6 | 2212.4 / 41.3 | 67 / 2 |
| 3DBenchy, U1, hybrid | 1489.8 / 38.7 | 1465.4 / 38.4 | 1489.8 / 38.7 | 88 / 0 |
| 3DBenchy, Centauri Carbon, organic | 1126.1 / 48.2 | 1116.3 / 47.4 | 1127.4 / 48.0 | 43 / 23 |
| 3DBenchy, Centauri Carbon, slim | 1279.9 / 36.0 | 1247.2 / 35.9 | 1280.5 / 36.0 | 65 / 3 |
| 3DBenchy, Centauri Carbon, strong | 1989.1 / 37.5 | 2002.1 / 37.7 | 1994.3 / 37.5 | 22 / 1 |
| 3DBenchy, Centauri Carbon, hybrid | 1313.1 / 36.0 | 1313.3 / 35.8 | 1313.7 / 36.0 | 65 / 7 |
| Voron cube, U1, organic | 572.4 / 11.6 | 580.6 / 10.7 | 580.1 / 11.2 | 74 / 36 |
| Voron cube, U1, slim | 713.7 / 15.1 | 740.9 / 15.0 | 712.7 / 15.1 | 52 / 3 |
| Voron cube, U1, strong | 856.2 / 15.5 | 936.0 / 15.3 | 855.0 / 15.5 | 62 / 0 |
| Voron cube, U1, hybrid | 752.1 / 15.1 | 803.9 / 15.0 | 751.0 / 15.1 | 70 / 3 |
| Voron cube, Centauri Carbon, organic | 366.7 / 50.5 | 365.4 / 50.2 | 366.4 / 50.4 | 20 / 16 |
| Voron cube, Centauri Carbon, slim | 494.4 / 9.3 | 493.4 / 9.3 | 494.4 / 9.3 | 0 / 0 |
| Voron cube, Centauri Carbon, strong | 583.3 / 9.2 | 591.4 / 9.2 | 596.2 / 9.2 | 12 / 35 |
| Voron cube, Centauri Carbon, hybrid | 529.7 / 9.3 | 529.0 / 9.3 | 529.7 / 9.3 | 0 / 0 |
| Stanford bunny, U1, organic | 2963.8 / 14.5 | 2819.0 / 15.1 | 2905.2 / 15.0 | 365 / 253 |
| Stanford bunny, U1, slim | 2384.9 / 120.1 | 2364.8 / 120.7 | 2375.3 / 120.1 | 117 / 98 |
| Stanford bunny, U1, strong | 4247.9 / 123.2 | 4195.8 / 123.9 | 4210.0 / 123.2 | 155 / 144 |
| Stanford bunny, U1, hybrid | 2418.3 / 122.5 | 2401.1 / 123.2 | 2408.5 / 122.5 | 111 / 98 |
| Stanford bunny, Centauri Carbon, organic | 2680.1 / 304.4 | 2554.5 / 303.5 | 2700.7 / 303.8 | 404 / 179 |
| Stanford bunny, Centauri Carbon, slim | 2222.8 / 117.0 | 2218.5 / 117.4 | 2223.7 / 117.1 | 25 / 5 |
| Stanford bunny, Centauri Carbon, strong | 4032.8 / 118.9 | 4000.6 / 119.3 | 4014.0 / 119.0 | 119 / 53 |
| Stanford bunny, Centauri Carbon, hybrid | 2242.8 / 119.4 | 2238.6 / 119.8 | 2243.4 / 119.4 | 14 / 2 |

The small parts of `tools/make_fixture.py` with slim, strong and hybrid
trees come within 0.6 mm (the table by style and pattern is under
"Status"), and with organic ones within 1.5%, mostly 0.2%, but for the
round ones, the cone and the funnel. What is left on
these models is which neighbour a branch joins. That goes by the last
nanometre: the clipping library here cuts the point where two edges cross
toward zero, the reference's rounds it. With a copy of the library that
rounds, the bunny's slim trees on the U1 come to 2384.9 mm and the Voron
cube's strong ones on the Centauri Carbon to 583.3, the reference's own
figures. Organic trees are touchier still: the reference's own code, with
every tip moved by no more than one nanometre, five times over, takes
1222 to 1243 mm on the U1's 3DBenchy where it takes 1214 untouched, with
78 to 94 layers off.

One more difference is left on purpose: a strong tree's body keeps every
hole it hands down to the layers below. The reference remembers them by
where they lie in memory, which moves, and loses some (6882 mm of support
on a large model, and 6967 with room set aside so that nothing moves, as
here).

Under enforcers and paint, 2026-12-25: of 42 small parts with either or a
blocker, in every style and on the three printers, 31 are the reference's
on every layer. In the other eleven 143 layers differ by more than 2%
(327 before enforcers were taken whole and paint was cut as the layers
are). Half of those are `ballup`'s, a ball with an upright belt, along
which the reference finds overhangs without any area and grows them by
0.8 mm. A painted overhang on a round part is where the clipping library
shows most: its edges run along the layers' own, it comes out with a few
corners more here, and the reference grows an overhang by the gap to the
part only up to a hundred corners. On a cone that is 1.2% of the dense
lines.

Of 40 random cases over twelve tree and support settings 33 came out the
same, four had 3 to 7% more or less support, and three the reference
refuses: a tip thinner than the support's line, which is laid here.

Normal supports, 2026-12-23, against the reference at 827e151b7e (metres
of line; "before" is this engine before columns for the build plate alone
kept clear of the whole part below them, the grid's squares were worked
out exactly, the small-overhang rule let cantilevers and tails through and
an expanded support kept its dense layers under the part; `slopeshelf` is
a shelf over a slope, `tail` a fin, a stud and a block that start in
mid-air):

| Part | Support, ref / before / now | Dense, ref / before / now |
| --- | --- | --- |
| 3DBenchy, U1, build plate only | 29.43 / 29.76 / 29.33 (-0.3%) | 2.07 / 2.22 / 2.09 |
| 3DBenchy, Centauri Carbon, build plate only | 28.69 / 29.28 / 28.63 (-0.2%) | 2.35 / 2.62 / 2.40 |
| `slopeshelf`, U1, build plate only | 14.71 / 15.77 / 14.89 (+1.2%) | 0.87 / 1.23 / 0.87 |
| `slopeshelf`, Centauri Carbon, build plate only | 15.27 / 16.55 / 15.52 (+1.6%) | 1.22 / 1.81 / 1.25 |
| 3DBenchy, U1 | 61.56 / 61.78 / 62.10 (+0.9%) | 5.87 / 6.42 / 5.91 |
| 3DBenchy, Centauri Carbon | 63.27 / 63.97 / 64.13 (+1.4%) | 7.30 / 8.08 / 7.45 |
| `slopeshelf`, U1 | 25.08 / 25.11 / 25.14 (+0.2%) | 3.39 / 3.51 / 3.40 |
| `slopeshelf`, Centauri Carbon | 26.67 / 26.76 / 26.76 (+0.3%) | 4.53 / 4.64 / 4.55 |
| `tail`, U1 | 57.18 / 57.19 / 57.19 (+0.0%) | 2.57 / 2.53 / 2.53 |
| `tail`, U1, snug | 54.93 / 54.98 / 54.94 (+0.0%) | 2.18 / 2.04 / 2.14 |
| 3DBenchy, U1, snug | 35.12 / 34.74 / 34.88 (-0.7%) | 3.88 / 3.77 / 3.87 |
| `slopeshelf`, U1, snug | 18.33 / 18.32 / 18.32 (-0.0%) | 3.58 / 3.52 / 3.50 |
| 3DBenchy, U1, expanded by 0.9 mm | 66.93 / 65.72 / 67.15 (+0.3%) | 6.89 / 9.57 / 7.05 |
| the same, build plate only | 34.54 / 33.79 / 34.27 (-0.8%) | 2.57 / 4.00 / 2.67 |
| the same, snug | 48.17 / 48.37 / 48.28 (+0.2%) | 6.71 / 6.63 / 6.40 |
| `table`, U1, expanded by 0.9 mm | 8.39 / 8.24 / 8.41 (+0.2%) | 5.80 / 6.34 / 5.80 |
| 3DBenchy, U1, drawn in by 0.4 mm | 19.16 / 20.62 / 19.47 (+1.6%) | 1.92 / 2.02 / 1.90 |

Three are a little further off than before: the open lines of the 3DBenchy
on both printers, and the dense ones under the snug `slopeshelf` (-2.1%)
and the expanded snug 3DBenchy (-4.6%).
How far an overhang reaches out is measured to the edge it starts from;
the reference measures to that edge's nearest corner, so by its code a
long step 1 mm wide with a corner halfway along its outer side counts as
a cantilever. No part here shows a difference.

Bridges left without support, 2026-12-23, the same way ("before" is this
engine holding them up like any overhang; `gates` is three beams over gaps
of 6, 9 and 14 mm, the last going on 10 mm past its post, and a plate on
four posts 8 mm apart; mm of line):

| Part | Support, ref / before / now | Dense, ref / before / now |
| --- | --- | --- |
| `mcbrim_test.3mf` plate 1, trees | 1027 / 874 / 1018 | 0 / 184 / 0 |
| plate 2, trees | 513 / 437 / 510 | 0 / 92 / 0 |
| plate 3, trees | 513 / 437 / 510 | 0 / 92 / 0 |
| `gates`, U1, trees, up to 10 mm | 15307 / 14016 / 15001 | 1256 / 1370 / 1251 |
| the same, Centauri Carbon | 11613 / 14911 / 11624 | 1524 / 1786 / 1524 |
| `gates`, U1, trees, up to 20 mm | 12016 / 14016 / 11761 | 91 / 1370 / 91 |
| `gates`, U1, slim trees, up to 10 mm | 11307 / 11090 / 11260 | 1395 / 1691 / 1396 |
| `gates`, U1, normal | 3768 / 23808 / 3764 | 337 / 2265 / 337 |
| the same, Centauri Carbon | 4006 / 25538 / 4003 | 504 / 3480 / 503 |
| `gates`, U1, snug | 2509 / 18010 / 2504 | 92 / 1414 / 92 |
| 3DBenchy, U1, normal | 53777 / 61780 / 54295 | 4701 / 6420 / 4783 |
| `table`, U1, normal | 2553 / 4810 / 2561 | 2359 / 5432 / 2266 |

A wall counts from its sharpest corner round, so that no bridge of it is
cut in two; the reference starts where the loop does. What lies on the
layer below at both ends is no cantilever however long it is, which both go
by. From nozzles of two sizes a slab's bridges are left out the same
whichever of its layers they begin on. The reference looks for them on that
layer alone, and where a slab begins there it finds none and holds all of
it up: `gates` from the 0.8 mm nozzle has 139 / 139 mm of dense lines with
the beams' undersides at 10.0 mm and 805 / 139 at 9.8.

Overhangs too small to need support are told from others by groups that all
but touch. The reference puts one that touches several groups in the first
of them; here it joins them. On `flare`, held up from an overlap of 50 %,
four corners alike are four groups until a ring joins them, and the
reference lays the interface under one: 3807 / 4642 mm on the U1 and
3781 / 4617 on the Centauri Carbon. Without `support_remove_small_overhang`
it is 4630 / 4642.

Woven layers and loops on a plate of two nozzle sizes, 2026-12-23: `gates`
twice, from the 0.8 and the 0.4 mm nozzle of an H2D (mm of filament, ref /
now; refused before):

| Supports, dense layers in | Dense | Body |
| --- | --- | --- |
| normal, woven, 0.8 mm | 284 / 328 | 2087 / 2101 |
| normal, woven, 0.4 mm | 284 / 279 | 2087 / 2103 |
| organic, woven, 0.8 mm | 164 / 190 | 267 / 252 |
| organic, woven, 0.4 mm | 164 / 163 | 267 / 248 |
| slim trees, woven, 0.4 mm | 210 / 205 | 195 / 193 |
| normal, loop, either | 147 / 142 | 2030 / 2049 |
| normal, loop, 0.8 mm | 158 / 149 | 2030 / 2049 |
| normal, loop, 0.4 mm | 136 / 136 | 2030 / 2049 |

From the 0.8 mm nozzle the reference lays 0.42 mm lines where a layer is in
no slab, and its loops in slabs too; here they are 0.82 mm, with the same
gap between them. Where a stripe's edge is narrower than such a line, as on
the tips of slim trees, it stays empty (41 mm for 59 on one layer).

One part's dense layers laid its own way, 2026-12-23, the same way:
`shelves`, four parts of one object, a post with a shelf on either side,
the right one 2 mm higher and over a low plate (mm of filament under the
left / the right shelf; the bodies and what is not set within 0.5%, with
organic trees within 3.4%):

| Set on one part | Normal, ref / now | `tree_hybrid`, ref / now | Organic, ref / now |
| --- | --- | --- | --- |
| left, `concentric` | 66.2 / 66.2 | 59.7 / 59.7 | 83.3 / 55.6 |
| left, `rectilinear_interlaced` | 66.5 / 66.5 | 61.1 / 61.1 | 84.5 / 56.3 |
| left, `grid` | 67.6 / 67.6 | 60.4 / 60.3 | 84.2 / 56.1 |
| right, ironed: dense | 208.2 / 208.1 | 73.7 / 145.8 | 138.3 / 136.6 |
| right, ironed: ironing | 31.0 / 31.0 | 27.9 / 27.9 | 26.2 / 26.2 |

The X1 Carbon's and the Centauri Carbon's normal supports are within 0.1%
so. The third less under the left shelf's organic trees is what the
reference lays twice in one place, and the twice as much under an ironed
`tree_hybrid` is that its top is solid here. Each of these settings alone
(105 slices on the three printers) and 36 random sets of two to five of
them, all tree styles among them, show two other differences over 5%,
besides those of organic trees' bodies and feet, which have been read and
mended since: an older tree with a single dense layer is ironed here and is
not there; and a part without dense layers gets none here where the object
has `support_interface_loop_pattern`, and the loop alone there. Ironing's speed, fan and line
width are the reference's.

Normal supports called for by paint are dense at the top wherever the
overhang goes more than 0.6 of a line past the layer below, as any are.
`painted` leans 50 degrees from upright, a hair short of that, and the
reference lays two small squares of dense lines at the ends of the wall
on every layer, because it squares corners off when it measures. This
engine does the same since 2026-12-22 (support 4.25 / 4.36 m, dense
1.32 / 1.29; none before). Leaning 55, 60 and 70 degrees the dense lines
are within 2.5% of the reference's and the open ones within 5.2%.

Arcs, 2026-11-11, on three round parts from `tools/make_fixture.py`
(`cylinder`, `tube`, `curve`) with the Centauri Carbon's presets, which
have arc fitting on. The length of every feature is what it was as
straight moves, to the rounding of the table, and the spiral lifts are
as many (49, 39 and 29). Fill agrees arc for arc where the two engines
fill alike: sparse infill 252 arcs against the reference's 252 on the
cylinder and 382 against 382 on the tube, the bottom surface 22 against
22 and 63 against 63, and each of the cylinder's layers of solid fill 27
or 28 in both. That took one correction besides the
arcs: with arc fitting on, what is left for infill was outlined at a
fifth of `resolution` like the walls, where the reference outlines it at
`resolution` itself, so the fill's turns along a round wall had twice
the corners and every one of them became an arc. Walls are arcs for the
same share of their length (98 to 99% on the round parts, 56% on the
`curve`), and in as many pieces wherever the reference's fitter makes
no mistake: 198 against 198 on the cylinder, 239 against 278 on the
tube, 295 against 325 on the `curve`.
On the `curve` the arcs are the reference's own, centre for centre (the
80 mm bow, the half-round end, the 1.5 mm corners), bar one: on every
layer the reference has the outer wall's half-round end in two arcs,
the first stopping two corners short of the end, which is where its
mistake with a middle point due east stops an arc. The 39 it has more
on the tube are the same mistake: the inner wall round the hole is cut
in two due north of its middle on 39 of the 40 layers. On the
cylinder and the tube the walls were in more pieces than the
reference's (277 and 404) until every layer was cut without the
crossings inside flat faces (Status, above; these figures are from
after it). A sliced ring kept one point that was no corner, where its
outline started, between two corners of the mesh, and lost the corner
next to it; an arc cannot be carried round past such a point, so a ring
was two arcs, or three, before its seam cut one of them. A ring is now
its corners and nothing else and starts at the reference's corner: one
arc and one straight side, the arc cut in two by the seam. The seam of
a round wall is not where the reference puts it, which cuts the arc
somewhere else but into as many pieces, unless it falls on the ring's
start and cuts nothing: on the `holes` fixture that happens here on
49 loops (the 12 mm hole on 29 layers, the tube on 20), and with the
reference's mistake on 48 loops of the boss and the tube that part's
outer walls are 581 arcs against 678. The reference does not make that
mistake since aceRage/EdgeSlicer#950; these figures are from before it.
Tree supports are arcs for 94% of their length
against 90% (1825 against 2719 on the `shelf`, whose supports are 30%
shorter here, as above). On the box-shaped parts nothing changed but
the spiral lifts, and four arcs on the `mushroom` where a support's
outline turns a corner; the reference has five to eight arcs there,
each a dot of narrow solid fill it lays as a loop, which this engine
does not lay: its triangle of loops there is a stroke larger and has
a second loop where the reference's has the dot (Narrow solid areas,
above).

The reference still does more in that time (time planning, ironing out
its fill order), so the speed gap will narrow as stages are added;
measuring overhangs took this engine from seven times faster to five on
the cylinder. Arcs are fitted a stretch of layers at a time on every
thread, ahead of the writer. On the `tube` fixture with the Centauri
Carbon's presets, whose round walls are the fitter's worst case (128
sides, each just too far from the circle for its first guess to hold),
the G-code is written in 14 ms where it took 19 ms as straight moves,
and in 77 ms on one thread; the `curve` and `shelf` fixtures take 5 and
9 ms on any number (9 and 12 ms before).
Closed since the first run: elephant-foot compensation, one wall on the
last layer, fill lines joined along the walls, seam gaps, wipe, ramped and
spiral lifts, and plate placement (outer walls land where the reference
puts them on all three plates of `mcbrim_test.3mf`), the prime tower, gap
fill between walls, overhang walls with their speeds and fan, and
internal bridges, one wall under top surfaces below the last layer,
vertical shells, the solid band under a bridge's edge, and the prime
tower's ribs, stepped brim, ramming and the gap in its wall, the
order tools are taken in, the order within a layer with where a
move may go unretracted, and the monotonic order of surface lines.

The first layer of the lettered plates, in millimetres of path (C++
slicer, this engine while it shrank wide parts by the whole
compensation and narrow ones not at all, this engine now), plate 2
with plate 3 in brackets where it differs:

| First layer | C++ slicer | before | now |
|---|---|---|---|
| Outer wall | 1371.0 | 1391.4 (1391.7) | 1372.6 (1372.4) |
| Inner wall | 1313.5 | 1323.2 (1324.5) | 1313.6 |
| Gap infill | 52.3 | 151.1 (131.8) | 55.4 (55.1) |
| Bottom surface | 4388.7 | 4458.4 (4456.9) | 4416.5 (4416.8) |
| Brim | 7489.0 | 7718.2 (7730.7) | 7718.2 (7730.7) |
| Support | 219.2 | 416.1 (418.2) | 415.1 (418.6) |

The outer wall now lies as far from the reference's on the first layer
as on the second, which is not shrunk (0.024 mm on average on both,
0.057 mm on the first before). The brim does not go by the shrunk
outline in either slicer (`brim_use_efc_outline` is off; turned on, it
is not followed here yet) and has not moved: all of its 229 mm over is
in the four notches at the ends of the two blades, where a support
stands on the bed and the reference lays no brim under it, and away
from those it is within 0.2%. That and the support's own length are
the first layer's supports, not its outline.

Retractions on the lettered plates were 41% over the reference's and
are now within 2% (plate 2: 854 against 848, from 1199; plate 3: 856
against 846), with 15% and 12% less travel than the reference. Four
things did it: an island is finished, walls and fill, before the next
is begun, where every island's walls used to be laid first and each
kind of fill then took another trip round the layer; moves between
fill lines are sheltered over the whole inside of the part, not just
inside its walls; solid lines round a curved outline stay one zigzag
(the body of a blade's first layer was in ten pieces and is in one, as
in the reference); and each part's brim is laid whole. On the plain
parts the count moved by four at most and is within 1% of the
reference's on the cube, the tower and the bridge with either
printer's presets and on the shelf with the U1's. What is left on plate 2 is
supports (a support's lines are not sheltered, and there is twice the
support the reference lays under these parts), and seams: where an
outer wall's seam sits on a sharp tip the inner wall ends 1.7 mm from
it and the move retracts, and the reference puts those seams elsewhere.

Chaining fill and supports by their closest ends, as the reference
does, took 2 m of travel and 38 retractions off the painted plate 1
(57.30 m and 1703, from 59.25 m and 1741; the reference has 64.44 m
and 2188) and 0.3 m of travel off plates 2 and 3, whose retractions
moved by two at most. The mushroom with tree supports has 14 more
retractions (1722 against the reference's 1741) and 0.1 m less travel.
The plain parts are what they were.

The bridging options, each turned on against the C++ slicer with the
same option on, in metres of path (C++ slicer / this engine). The parts
are `tools/make_fixture.py`'s with the Snapmaker U1's presets
(`bridge_flow` 0.8, flat bridges, thick bridges over infill, 15% grid,
two walls); `gaps` is a base with five bars across it 1, 2, 3 and 5 mm
apart, so that the solid layers under the strips of top between them
are small bridges over infill of different sizes. With every option
off bridges and bridges over infill are the reference's length to
0.1% (laid from edge to edge, as they were, bridges were 2 to 6% over
and bridges over infill up to 5%); `gaps`, whose bridges over infill
are small and are run out to the sparse lines that carry them, was 33%
under until they were run out here too, and is now the reference's
length to 0.1 mm. Besides the
features shown only the solid and sparse fill a bridge takes the place
of moves, in either slicer, and with the options off the file is byte
for byte what it was.

| Option | Part | Feature | Off | On |
| --- | --- | --- | --- | --- |
| `bridge_line_width` 0.3 | `bridge` | Bridge | 0.67 / 0.67 | 1.05 / 1.05 |
| | | Bridge over infill | 1.01 / 1.01 | 1.30 / 1.30 |
| | `shelf` | Bridge | 0.42 / 0.42 | 0.66 / 0.66 |
| `bridge_expansion_extra` 2, 6, 50 | `bridge`, all solid (`top_shell_layers=16`) | Bridge | 0.69 / 0.69 | 0.77 / 0.77, 0.94 / 0.94, 1.02 / 1.02 |
| `bridge_expansion_extra` 3 | `mushroom`, all solid | Bridge | 2.02 / 2.02 | 2.14 / 2.14 |
| `dont_filter_internal_bridges` `limited` | `gaps` | Bridge over infill | 2.58 / 2.58 | 2.58 / 2.58 |
| `dont_filter_internal_bridges` `nofilter` | `gaps` | Bridge over infill | 2.58 / 2.58 | 2.88 / 2.88 |
| | a wedge 2 to 9.5 mm tall, top at 14° | Bridge over infill | 0.00 / 0.00 | 4.16 / 4.10 |
| `enable_extra_bridge_layer` `external_bridge_only` | `bridge` | Bridge | 0.67 / 0.67 | 1.33 / 1.33 |
| | `mushroom` | Bridge | 1.97 / 1.97 | 3.94 / 3.94 |
| `enable_extra_bridge_layer` `internal_bridge_only` | `cube` | Bridge over infill | 0.84 / 0.84 | 1.68 / 1.68 |
| | `gaps` | Bridge over infill | 2.58 / 2.58 | 5.14 / 5.13 |

Where the two columns agree they agree to a tenth of a millimetre or
two in a metre (the deck's bridge 666.2 mm in both, doubled 1332.3;
the mushroom's 1969.9 and 3939.9; the cube's bridge over infill 838.8
and 1677.7).

With `bridge_line_width` the width and the plastic per millimetre are
the reference's for all three features (a 0.3 mm width with these
presets: bridges and walls over air 0.25 mm wide and 0.040 mm³/mm,
bridges over infill a 0.27 mm thread at 0.055). With
`bridge_expansion_extra` the solid fill gives up what the bridge gains
in both (on the deck's first layer, with 0, 6 and 50 mm set, 351, 68
and 0 mm of solid lines in the reference and 353, 83 and 0 here), and
on the plain `bridge`, where
sparse fill is what lies beside the bridge, neither slicer's toolpaths
change at all. A second layer over a bridge over air is the first
layer's length again in both, on the next layer, laid the same way,
with the bottom shell one layer higher; over infill it is laid square
to the first in both. Everything that is not second bridge stays what
it was, as in the reference since aceRage/EdgeSlicer#952 (before it,
the reference dropped whatever of a surface it cut that was narrower
than two lines and printed nothing in its place: going by the lengths
of line laid, 7 to 21 mm² less was filled on each such layer of a
sloping part than with the option off).

With no filter the bridges over infill appear on the same layers as
the reference's (every second layer under a sloping top: a bridge is
not laid over one just beneath it) and are its length to 1.5% (the
wedge's 4.10 m against 4.16 m; 2.42 m before they were run out to the
sparse lines that carry them). `limited` adds nothing on `gaps` in
either slicer now: the bridges on the first solid layer, run out,
already cover what it would find on the next. On the plain parts
(cube, deck, mushroom) neither value changes anything in either
slicer.

Bridges over infill, before and after they were run out to the sparse
lines that carry them and turned as the reference turns them
(PrintObject.cpp `bridge_over_infill`), in metres of path, C++ slicer /
this engine before / after, with the Snapmaker U1's presets but where
`_cc` says the Centauri Carbon's; the Benchy and `mcbrim_test.3mf`
plates as saved:

| Part | Bridge over infill | Internal solid fill | Sparse fill | Filament, mm |
| --- | --- | --- | --- | --- |
| `gaps` | 2.58 / 1.73 / 2.58 | 11.29 / 11.25 / 11.30 | 10.22 / 10.38 / 10.22 | 1423.3 / 1393.0 / 1423.8 |
| `holes` | 5.41 / 4.73 / 5.40 | 29.67 / 29.61 / 29.65 | 22.16 / 22.29 / 22.16 | 3314.1 / 3287.4 / 3311.5 |
| `steps` | 2.74 / 2.36 / 2.74 | 13.83 / 13.82 / 13.84 | 7.35 / 7.41 / 7.35 | 1300.5 / 1287.1 / 1300.8 |
| `shelf` | 2.29 / 2.10 / 2.29 | 12.06 / 12.07 / 12.07 | 2.93 / 2.96 / 2.93 | 981.3 / 975.1 / 981.5 |
| `gaps_cc` | 2.35 / 1.80 / 2.36 | 11.30 / 11.28 / 11.32 | 11.16 / 11.31 / 11.17 | 1400.2 / 1378.4 / 1401.6 |
| `holes_cc` | 4.86 / 4.52 / 4.87 | 29.73 / 29.57 / 29.60 | 23.85 / 24.04 / 23.98 | 3238.2 / 3225.1 / 3240.6 |
| `steps_cc` | 2.47 / 2.25 / 2.46 | 13.83 / 13.83 / 13.85 | 8.27 / 8.30 / 8.27 | 1275.1 / 1265.5 / 1275.2 |
| Benchy | 3.48 / 2.43 / 3.63 | 21.35 / 20.23 / 20.80 | 16.24 / 16.56 / 16.23 | 3767.6 / 3718.4 / 3773.4 |
| `mcbrim_test.3mf` plate 1 | 3.02 / 3.01 / 3.59 | 50.51 / 49.41 / 48.85 | 5.62 / 6.93 / 6.89 | 6886.5 / 6809.0 / 6814.2 |
| `mcbrim_test.3mf` plate 2 | 2.60 / 2.66 / 2.66 | 24.29 / 24.52 / 24.52 | 2.72 / 2.72 / 2.72 | 4462.7 / 4463.3 / 4463.3 |

`cube`, `frame`, `tube`, `mushroom` and `counterbore` (whose bridges over
infill cover whole layers, with nothing to run out) are unchanged and
the reference's length to 0.1%, as are `cylinder_drawcut.3mf` and
`twopart_groups.3mf`. Bridge over infill, `gaps` / `holes`, with one
setting changed:

| Setting | `gaps` | `holes` |
| --- | --- | --- |
| `sparse_infill_pattern` rectilinear | 2.28 / 1.73 / 2.29 | 5.18 / 4.74 / 5.17 |
| gyroid | 2.18 / 1.73 / 2.18 | 5.33 / 4.73 / 5.29 |
| cubic | 2.70 / 1.73 / 2.70 | 5.39 / 4.73 / 5.39 |
| honeycomb | 2.75 / 1.73 / 2.74 | 5.26 / 4.73 / 5.25 |
| `sparse_infill_density` 10% | 2.75 / 1.73 / 2.75 | 5.55 / 4.73 / 5.53 |
| 40% | 2.23 / 1.73 / 2.22 | 5.14 / 4.73 / 5.14 |
| `dont_filter_internal_bridges` `limited` | 2.58 / 1.85 / 2.58 | 5.43 / 4.86 / 5.42 |
| `nofilter` | 2.88 / 2.42 / 2.88 | 6.81 / 6.02 / 6.71 |
| `thick_internal_bridges` 0 | 3.50 / 2.34 / 3.48 | 7.29 / 6.39 / 7.29 |
| `enable_extra_bridge_layer` `internal_bridge_only` | 5.14 / 3.46 / 5.13 | 10.79 / 9.46 / 10.77 |
| `top_shell_layers` 1, `top_shell_thickness` 0 | 0.00 / 0.00 / 0.00 | 0.22 / 0.00 / 0.00 |
| `layer_height` 0.12 | 2.62 / 1.72 / 2.63 | 5.37 / 4.73 / 5.39 |

Patch by patch, on the layers where the solid fill beneath them is the
same in both, the bridges cover the reference's area: on `gaps` at
z = 5.25 one patch of 560.6 mm² in both (it was four strips, 214.9 mm²
in all) at 135° in both, its lines' ends on the reference's to 0.3 mm
on average; at z = 8.25 five patches of 490.5 mm² in both. `holes` at
z = 5.25 is 1847.2 mm² against 1848.0 (1645.7 before), the ends 0.04
mm from the reference's on average; `shelf`, `steps` (z = 9.25) and the
Benchy's at z = 5.65, 7.65 and 19.65 the same to 0.3%.

Which way a patch is bridged is voted on along its outline, and that is
not as in the reference, on purpose. There the edge back to the
outline's first point has no vote (`determine_bridging_angle` ends its
loop one short), and a point as near two lines votes for whichever its
search tree finds first. Over a near-square area both decide the way:
over `concentric` fill the reference bridges every box taller than wide
the long way. Here every edge votes, and a point as near several lines
(to 0.1 mm) shares its vote between them. On eight such boxes from 20 x
21 to 33 x 35 mm the bridges now go the short way, their lines free over
9.1 mm on average where it was 12.7, and all 29 tried that are wider
than tall stay as they were. Over a grid either way is as good (4.2 mm
free in both). Of the 128 patches in the test projects 6 are turned, 3
of them for the better and none for the worse. Over `gyroid`, whose
lines have no direction of their own, 13 of 60 are turned, 8 a little
for the better and 4 a little for the worse. On 31 parts of
`tools/make_fixture.py` the direction is the reference's on 35 patches
of 52, and was on 44 with its way of voting.

Where the surfaces differ the bridges follow: on the Benchy
the reference has a band of solid fill one layer lower (14.05 against
14.25 mm, 213 against 266 mm of bridge) and a different top surface
round the cabin roof; on plate 1 the sparse fill beneath, 23% more of
it here, gives its bridges other directions and 19% more length;
with `top_shell_layers` 1 `holes` has half the reference's solid fill
under its tops (39 against 78 mm at z = 5.85) and none of it is
bridged where the reference bridges 220 mm, and `steps` has a sliver
of solid fill the reference has not, which is bridged here (167 mm).

It costs 10 ms of the Benchy's 100 ms of telling surfaces apart and 24
of plate 1's 241 (best of seven); a whole slice of either is within
the noise of what it was (0.64 to 0.70 s and 3.0 to 3.15 s, best of
five, before and after). Layers whose bridges cannot lie on one
another are worked on at once, and each patch grows and cuts only the
fill near it.

`counterbore_hole_bridging`, against the C++ slicer with the same
settings (C++ slicer / this engine). The part is `tools/make_fixture.py`'s
`counterbore` with the Snapmaker U1's presets: a slab of eight cells,
each with a hole that is wide for the first 3 mm and narrow above
(round in round 3 in 6, 4 in 8 and 5 in 12 mm, 4 in 12 off the middle,
round over hexagonal, square over round, hexagonal over square) and one
plain hole straight through. The layers are the first of the narrow
part and the one above it, cut at 3.15 mm where nothing else is said
(the first layer is 0.25 mm, so 0.2 mm layers do not divide the 3 mm),
at 3.10 mm with a 0.2 mm first layer, which does, and at 3.19 mm with
0.28 mm layers. Lengths are of line laid over all eight cells; the
last column is in how many of the seven holes that narrow the bridges
run the same way in both, within a degree.

| | walls on that layer, mm | bridge on it, mm | solid fill on the layer above, mm | bridges the same way |
| --- | --- | --- | --- | --- |
| off | 753 / 753 | 1540 / 1535 | 1464 / 1467 | |
| `partiallybridge` | 1060 / 1060 | 838 / 847 | 1717 / 1719 | 7 |
| `sacrificiallayer` | 1035 / 1035 | 1771 / 1771 | 1765 / 1790 | 3 |
| `partiallybridge`, Arachne | 1039 / 1039 | 838 / 841 | 1680 / 1689 | 6 |
| `sacrificiallayer`, Arachne | 1033 / 1033 | 1771 / 1771 | 1755 / 1774 | 3 |
| `partiallybridge`, `hole_to_polyhole` | 1062 / 1060 | 854 / 871 | 1711 / 1711 | 4 |
| `sacrificiallayer`, `hole_to_polyhole` | 1040 / 1040 | 1783 / 1778 | 1764 / 1775 | 1 |
| `partiallybridge`, 0.2 mm first layer | 1060 / 1060 | 838 / 847 | 1717 / 1719 | 7 |
| `sacrificiallayer`, 0.2 mm first layer | 1035 / 1035 | 1771 / 1771 | 1765 / 1790 | 3 |
| `partiallybridge`, 0.28 mm layers | 1056 / 1060 | 882 / 879 | 1783 / 1757 | 5 |
| `sacrificiallayer`, 0.28 mm layers | 1033 / 1033 | 1840 / 1840 | 1825 / 1827 | 3 |

The solid fill on the layer above is the roofs over the wide holes,
each an area of its own, and with a sacrificial layer round ones with
nothing narrow in them: their lines are fitted as the reference's are
(on that layer 343, 131 and 77 mm of line 0.424, 0.430 and 0.450 mm
wide in the reference and 349, 131 and 87 mm of 0.424, 0.430 and 0.43
to 0.47 here, all of it 0.42 before), each line where the reference's
is. The lines themselves come to 1270 mm against the reference's 1280;
the 1.4% the layer is over is in the joins along the roofs' edges and
round the narrow holes, which the two go about in different orders,
and in the loops of the narrow parts: 520 mm against 485 (515 before
the lines were fitted).

The walls of that layer are the reference's: they go round the wide
hole, stepping in a wall's width where a bridge rests on its edge.
With a sacrificial layer they come to the same length in every cell of
every row, to 0.05 mm; partly bridged to within 0.5 mm, but for the
six-sided wide hole with 0.28 mm layers, where a bridge reaches a
corner of the hexagon here and stops a detector's strip short of it
there (82.3 mm against 78.9), and two polyholes whose slot runs
another way (1.1 mm). Over the whole file no layer's walls are off by more than 0.4%,
and the walls over air that the option is there to be rid of (243 mm
on that layer with it off) are gone in both. The plain hole is
untouched. The layers next to that one change in both slicers the same
way, their fill now lying under or over its walls round the wide hole
and being made solid: a ring round the wide hole on the four layers
under it (224 mm a layer in the reference and 256 here, partly
bridged) and more solid fill on the two above (253 and 742 mm more
than with the option off in the reference, 243 and 735 here). Further
up only where the seams fall on the narrow holes' walls changes, and
further down nothing does. With `enable_extra_bridge_layer` on as well
both lay the second bridge on the layer above in the six cells whose
roof is wide enough for one, the same way in five of them (2.50 m of
bridge in the file against 2.52 m partly bridged, 3.49 against 3.49
with a sacrificial layer). On 3DBenchy with the same presets one layer
changes in both, at 34.25 mm, the same in either mode: 43.9 mm more
bridge and 39.3 mm less wall over air in the reference, 43.9 and 38.4
here.

The bridges are laid as the reference lays them, and where they run
the same way they come to its length: with a sacrificial layer 1771.3 mm
in both (the roof is covered whole, whichever way), and with the option
off 1535.4 mm against 1540.4, cell by cell within 0.15 mm in six
(231.4, 131.2, 182.0, 304.0, 273.4 and 332.8 mm in the reference) and
4.7 mm short in the seventh, the 3 mm hole in the 6 mm one, which the
two span different ways (22.5° here, 112.5° there). A row that the
narrow hole parts is laid round the side of the hole on the first row
to meet it and the last, as there. Partly bridged they are 1.1% over
(847.4 mm against 838.2): five cells are within 0.8 mm, and in two (the
round hole over the hexagonal one and the square one over the round)
one of the two strips beside the slot runs a degree off the
reference's and the lines in it fall differently (106.7 mm against
100.7, 103.1 against 99.1). They were 12% over partly bridged, 4% with
a sacrificial layer and 5.5% with the option off, when every bridge
line that was inside the area at all was laid, from edge to edge:
eight lines where the reference has seven in each of the two beside
the hexagonal hole in the square one.

Partly bridged, the bridges run along the slot in both slicers, and
the slot runs the same way in all seven cells with the presets as they
are and with a 0.2 mm first layer, and in four to six of the seven in
the other rows. Where it does not, the two ways span the same: a round
hole in a round one is spanned as well any way round, wherever in it
the hole is, and a square or six-sided one as well along any of its
sides. The choice between equals is made by the last nanometre of the
outline, in the reference as here, and the two clippers do not share
that. With a sacrificial layer the cover is held all round and is laid
the short way across, and a round, square or six-sided cover has none,
so there the last column says little; a wide hole 14 by 6 mm, tried
apart, is covered across the 6 mm in both, and partly bridged across
the 6 mm in both.

Different from the reference at the old pin, on purpose; both are as
in the reference since aceRage/EdgeSlicer#963 (PerimeterGenerator.cpp
`unsupported_with_a_hole_on_the_edge`, `counterbore_outline_is_convex`),
and what follows is the reference as it was. The reference did this to every part of a region
with nothing under it that can be spanned, so long as the region had a
hole anywhere (`!surface->expolygon.holes.empty()`); here the hole has
to be on the edge of that part, which is what makes it a hole that
narrows. A deck across two posts with a small hole drilled into one
post lost the walls of its first layer in the reference (118 mm of wall over air
with the option off, none with it on, in either mode) and keeps them
here; a table top on four legs with such a hole has, partly bridged,
only the strips from leg to leg printed in its first layer in the
reference (1179 mm of bridge where 3472 mm is laid with the option
off, or with it on and no hole), the layer after going down on air
between them, and is left as it was here. And a sacrificial layer is
made only where the wide hole's outline is convex, which the reference
told by whether any corner of the outline, simplified, turned the
wrong way at all: simplifying keeps the outline's first point, and
where that is in the middle of a straight side rounding leaves it a
nanometre off, to either side. The hexagonal hole's first point lies a
nanometre inside here; a corner counts as turning the wrong way only
from a tenth of a micron.

Travel round the walls (`reduce_crossing_wall`), against the C++
slicer with the same settings (C++ slicer / this engine). The parts are
`tools/make_fixture.py`'s with the Snapmaker U1's presets (0.4 mm z-hop,
wipe, `reduce_infill_retraction_mode` on): `frame` and the same with two
skirt loops and a brim, `holes`, `tube`, `steps` and `comb`; then
3DBenchy with those presets and the three plates of `mcbrim_test.3mf`
(plate 1 painted, plates 2 and 3 four objects each in three filaments,
with supports and a prime tower). Each is sliced with the option off,
on, on with `max_travel_detour_distance` 10 mm, and on with it at 50%.
A travel is counted as crossing an outer wall when it goes right
through one on its own layer: within 1.5 mm of travel either side of
the crossing it gets a quarter of a millimetre or more from the wall's
centre line, on opposite sides. Setting off from a wall just laid,
arriving on the one about to be laid, running along a wall and the
spiral of a lift are not crossings.

| Part | | Travel, m | Retractions | Travels across an outer wall |
| --- | --- | --- | --- | --- |
| `frame` | off | 4.27 / 4.07 | 100 / 94 | 62 / 59 |
| | on | 5.62 / 5.21 | 121 / 122 | 3 / 4 |
| | 10 mm | 4.43 / 4.21 | 127 / 123 | 60 / 59 |
| | 50% | 5.47 / 5.07 | 95 / 93 | 3 / 4 |
| `frame`, skirt and brim | off | 4.32 / 4.08 | 102 / 96 | 61 / 58 |
| | on | 5.69 / 5.22 | 123 / 124 | 3 / 3 |
| | 10 mm | 4.47 / 4.22 | 129 / 125 | 60 / 58 |
| | 50% | 5.53 / 5.08 | 97 / 95 | 3 / 3 |
| `holes` | off | 18.72 / 17.81 | 747 / 737 | 394 / 393 |
| | on | 19.46 / 18.46 | 643 / 643 | 102 / 85 |
| | 10 mm | 19.24 / 18.35 | 648 / 647 | 105 / 89 |
| | 50% | 19.24 / 18.19 | 648 / 671 | 104 / 116 |
| `tube` | off | 2.97 / 2.33 | 156 / 166 | 84 / 26 |
| | on | 3.25 / 2.39 | 152 / 160 | 4 / 3 |
| | 10 mm | 3.25 / 2.39 | 152 / 160 | 4 / 3 |
| | 50% | 3.14 / 2.39 | 152 / 160 | 20 / 3 |
| `steps` | off | 3.01 / 3.31 | 126 / 123 | 33 / 28 |
| | on | 3.17 / 3.55 | 138 / 138 | 7 / 6 |
| | 10 mm | 3.14 / 3.54 | 138 / 138 | 10 / 6 |
| | 50% | 3.10 / 3.48 | 125 / 124 | 10 / 6 |
| `comb` | off | 1.37 / 1.51 | 69 / 54 | 47 / 36 |
| | on | 1.79 / 1.89 | 37 / 23 | 12 / 5 |
| | 10 mm | 1.43 / 1.54 | 63 / 49 | 39 / 31 |
| | 50% | 1.43 / 1.53 | 62 / 49 | 38 / 31 |
| 3DBenchy | off | 29.55 / 30.11 | 1520 / 1734 | 992 / 985 |
| | on | 33.41 / 34.66 | 1555 / 1717 | 475 / 391 |
| | 10 mm | 32.20 / 33.51 | 1572 / 1746 | 537 / 437 |
| | 50% | 31.27 / 32.38 | 1464 / 1529 | 622 / 526 |
| `mcbrim_test.3mf` plate 1 | off | 64.44 / 58.02 | 2185 / 1921 | 1493 / 1105 |
| | on | 67.00 / 60.46 | 2126 / 1877 | 1372 / 948 |
| | 10 mm | 65.77 / 60.07 | 2145 / 1905 | 1390 / 968 |
| | 50% | 66.36 / 60.27 | 2126 / 1848 | 1372 / 977 |
| plate 2 | off | 36.33 / 31.54 | 843 / 915 | 434 / 431 |
| | on | 37.61 / 32.32 | 803 / 922 | 365 / 404 |
| | 10 mm | 36.84 / 32.16 | 812 / 922 | 373 / 408 |
| | 50% | 37.33 / 32.24 | 795 / 903 | 365 / 404 |
| plate 3 | off | 38.91 / 34.85 | 841 / 917 | 434 / 441 |
| | on | 40.21 / 35.66 | 801 / 922 | 365 / 410 |
| | 10 mm | 39.43 / 35.49 | 810 / 922 | 373 / 414 |
| | 50% | 39.99 / 35.56 | 793 / 901 | 365 / 410 |

On the single parts the crossings fall as the reference's do, travel
grows by about as much (1.35 m and 1.14 m on `frame`, 0.74 and 0.65 on
`holes`, 3.9 and 4.6 on the Benchy) and retractions move the same way:
up where short hops to an outer wall become longer than
`retraction_minimum_travel` by going along it, down where a way round
stays inside the part (`holes`, `comb`). The ways themselves are the
reference's: on `frame` both run at the same 0.61 mm inside the
outline, to the micrometre. What is left crossing with the option on
is the same in both: the print's first move, the top layer, which is
all top surface and so has nothing to go along, and thin parts whose
drawn-in outline is the outline itself. A cube, two blocks in two
filaments (`twotone`), a part on supports (`mushroom`) and thin fins
are hardly changed by the option in either slicer: travel within
0.06 m, retractions within one, and the same travels crossing.

On the plates of several objects it does less here than there
(plate 2: 69 fewer travels cross in the reference, 27 fewer here, and
its retractions fall by 40 where here they rise by 7). Two things make
that, neither of them the routing. The reference's aligned seams on
those parts lie on the walls between two filaments, inside the part,
where the hop from the wall behind stays clear of the outline and goes
straight; here the seams are on the outside, at an inside corner of
the part, and the same hop is taken along the drawn-in outline and
round its corner: 0.40 mm straight and 1.27 mm that way, which is over
`retraction_minimum_travel` (19 of 72 such hops on plate 2). And fill
that belongs to no island is laid last, with long moves from object to
object that the reference, printing object by object, does not make.

Five errors of the reference that this engine did not copy are fixed
there since aceRage/EdgeSlicer#959 (AvoidCrossingPerimeters.cpp), so
here and there alike: the shorter way round a ring is taken (it picked
it from lengths corrected twice over, by up to the length of the two
edges a move meets the ring on); the outline moves are routed by is
made again for the part's moves after the supports' (it was made on a
layer's first such move and kept, so on a layer with supports moves in
the part crossed top surfaces); a move that was to go straight (from a
brim, say) stays straight after a wipe; a point met at the start of an
edge is stepped a tenth of a micrometre off the ring; and the width of
a part is judged rightly across from the edge that closes a ring. The
figures above are from before the fix. With `max_travel_detour_distance` at 50% the
two differ more than without it (`tube` 20 travels crossing against 3,
`holes` 104 against 116): whether a way round is within the limit goes
by where the move starts, and the seams are not in the same places.

The reference's own file, timed here as the reference plans, comes to
the reference's own time with the option on as with it off (Benchy 40m
00s, plate 1 65m 44s, `holes` 23m 46s, each to the second). With the
option off the file is byte for byte what it was, and with it on it is
the same at any number of threads. What it costs: making the layers
ready is most of it and is done in parallel, the routing itself is in
the writer. Plate 1 of `mcbrim_test.3mf`, the largest of these, slices
in 2.44 s with it on against 2.13 s off on 18 threads (4.04 against
3.65 on four), and the Benchy in 0.67 s against 0.43 s (2.80 against
2.04 on one thread), each the best of five taken turn about.

Shells as thick as asked (`top_shell_thickness`,
`bottom_shell_thickness`), against the C++ slicer on
`tools/make_fixture.py`'s parts: metres of internal solid fill (C++
slicer / this engine), what this engine laid while it followed the
count alone, and the layers with solid fill inside them, counted from
0, which are the same in both slicers in every row. The first eight
rows are whole stock processes; the rest are the U1's 0.2 mm process
(five top layers and 1 mm, three bottom layers and no thickness, a
first layer of 0.25 mm) with what is named changed. Top and bottom
surfaces are the same length in both to 0.01 m in every row, and each
file is the same made on one thread and on many.

| Part and settings | Solid fill, m | By count | Layers solid inside |
| --- | --- | --- | --- |
| `cube`, U1 0.08 mm (9 layers, 0.8 mm) | 11.93 / 11.95 | 11.10 | 1-6, 238-247 of 249 |
| `cube`, U1 0.10 mm Color Mixing (5, 0.6 mm) | 6.96 / 6.97 | 6.12 | 1-4, 193-198 of 200 |
| `cube`, U1 0.12 mm (5, 0.6 mm) | 6.18 / 6.19 | same file | 1-4, 160-164 of 166 |
| `cube`, U1 0.16 mm (6, 1 mm) | 7.22 / 7.22 | 6.34 | 1-3, 117-123 of 125 |
| `cube`, U1 0.20 mm (5, 1 mm) | 4.68 / 4.68 | same file | 1-2, 94-98 of 100 |
| `cube`, U1 0.24 mm (4, 1 mm) | 4.80 / 4.80 | 3.87 | 1-2, 78-82 of 84 |
| `cube`, U1 0.28 mm (4, 1 mm) | 3.96 / 3.96 | same file | 1-2, 67-70 of 72 |
| `cube`, Centauri Carbon 0.16 mm (5, 1 mm; bottom 3, 0.6 mm) | 7.22 / 7.22 | 4.57 | 1-3, 117-123 of 125 |
| `cube`, `layer_height` 0.16, 0.12, 0.08 | 6.33 / 6.34, 7.91 / 7.92, 11.09 / 11.10 | 4.57, 4.46, 4.36 | 1-2 and 116-122, 156-164, 234-246 |
| `cube`, 0.16, `top_shell_thickness=0` | 4.56 / 4.57 | same file | 1-2, 118-122 |
| `cube`, 0.16, `top_shell_layers=0` | 1.77 / 1.77 | same file | 1-2; no top surface in either |
| `cube`, `bottom_shell_thickness=1` | 6.49 / 6.50 | 4.68 | 1-4, 94-98 |
| `cube`, 0.12, `bottom_shell_thickness=0.8` | 10.50 / 10.51 | 4.46 | 1-5, 156-164 |
| the same with `bottom_shell_layers=0` | 6.18 / 6.19 | 2.73 | 156-164; no bottom surface in either |
| `steps`, 0.16 | 18.74 / 18.76 | 13.53 | 1-2, 10-16, 29-35, 54-60 |
| `steps`, 0.12, `bottom_shell_thickness=0.8` | 31.04 / 31.08 | 13.22 | 1-5, 14-22, 39-47, 72-80 |
| `mushroom`, 0.16 | 14.88 / 14.88 | 10.68 | 1-2, 63-64, 79-85 |
| `mushroom`, 0.12, `bottom_shell_thickness=0.8` | 26.68 / 26.70 | 10.43 | 1-5, 83-88, 106-114 |
| `cube`, `precise_z_height=1` | 5.56 / 5.57 | 4.66 | 1-2, 93-98 |
| `cube`, 0.16, `ensure_vertical_shell_thickness=none` | 6.33 / 6.34 | 4.57 | 1-2, 116-122 |

The lowest layer of each run under a top is the band of sparse fill
made solid under the edge of a bridge over infill, not shell. The
shell over the underside of the mushroom's cap, a bridge, is made up
to the thickness as the one over the bed is. One
part differs, and did before: `steps` with the U1's own 0.16 mm
process has the top of its lowest tier, at 3 mm, exactly where layer
18 is cut; the reference takes that layer for part of the tier and
this engine does not, so the tier's top and the shell under it lie a
layer lower here (10-16 against 11-17), each as deep as the other's.

Paths thinned to `resolution`, 2026-11-11, with the U1's presets (arcs
off, `resolution` 0.012) on parts from `tools/make_fixture.py`, a
Benchy and the three plates of `tests/mcbrim_test.3mf`. Until now a
path was thinned only while arcs were fitted to it, and otherwise
written with every point it was made with. Counted are the extruding
`G1` moves of each file: the reference's, this engine's before and
after.

| part | wall moves: reference / before / after | all extruding moves | wall length a layer, most it differs by, mm: before / after | file, kB |
|---|---|---|---|---|
| `cylinder` | 6343 / 12449 / 6431 | 8774 / 15139 / 8915 | 0.036 / 0.002 | 393 / 581 / 388 |
| `tube` | 15215 / 15157 / 15140 | 19830 / 20912 / 19715 | 0.296 / 0.295 | 731 / 767 / 728 |
| `curve` | 4143 / 4705 / 4109 | 6432 / 7585 / 6632 | 0.554 / 0.539 | 297 / 322 / 289 |
| `holes` | 28803 / 28713 / 28670 | 45428 / 49302 / 47110 | 4.925 / 4.920 | 1857 / 1919 / 1847 |
| `funnel` | 7275 / 7466 / 7213 | 10487 / 13447 / 12094 | 0.037 / 0.003 | 458 / 529 / 487 |
| Benchy | 49982 / 64729 / 61185 | 75299 / 108530 / 91290 | 19.308 / 19.287 | 3438 / 4332 / 3780 |
| `mcbrim_test.3mf` plate 1 | 85037 / 82041 / 79974 | 172588 / 191458 / 164570 | 859.4 / 859.5 | 6298 / 6448 / 5604 |
| plate 2 | 40733 / 41888 / 40816 | 89823 / 106818 / 91187 | 12.490 / 12.393 | 3181 / 3586 / 3099 |
| plate 3 | 40733 / 41917 / 40817 | 89823 / 106774 / 91162 | 12.653 / 12.519 | 3184 / 3587 / 3101 |
| `cylinder`, `resolution=0.05` | 3174 / 3261 / 3252 | 4903 / 5268 / 5069 | 0.007 / 0.007 | 261 / 260 / 252 |
| `curve`, `resolution=0.05` | 2114 / 2228 / 2094 | 4092 / 4760 / 4387 | 0.025 / 0.017 | 217 / 222 / 209 |
| `cylinder`, `resolution=0` | 12679 / 12768 / 12768 | 16406 / 16742 / same file | 0.001 / 0.001 | 685 / 778 / 778 |
| `curve`, `resolution=0` | 8439 / 11201 / 11201 | 11397 / 15038 / same file | 0.642 / 0.642 | 484 / 630 / 630 |
| `cylinder`, Arachne | 6360 / 6336 / 6336 | 8783 / 9036 / 8816 | 0.111 / 0.111 | 394 / 394 / 385 |
| `curve`, Arachne | 3383 / 3477 / 3412 | 5648 / 6234 / 5905 | 0.021 / 0.021 | 275 / 277 / 267 |
| `holes`, Arachne | 20708 / 20797 / 20497 | 36203 / 40453 / 38217 | 0.232 / 0.231 | 1573 / 1632 / 1559 |
| Benchy, Arachne | 57778 / 71697 / 69180 | 84068 / 116149 / 104415 | 7.503 / 7.499 | 3880 / 4616 / 4241 |
| `cylinder`, `seam_slope_type=all` | 7365 / 14507 / 7460 | 9796 / 17197 / 9944 | 0.037 / 0.002 | 434 / 672 / 433 |
| `funnel`, scarf seams | 8841 / 9174 / 8903 | 12053 / 15155 / 13784 | 0.049 / 0.049 | 520 / 602 / 559 |
| `curve`, scarf seams | 5084 / 5834 / 4983 | 7373 / 8714 / 7506 | 0.506 / 0.540 | 329 / 361 / 321 |
| Benchy, scarf seams | 72399 / 91267 / 86980 | 97712 / 135068 / 117085 | 19.804 / 19.810 | 4384 / 5524 / 4936 |
| `cube` | 796 / 796 / 796 | 3729 / 4069 / same file | 0 / 0 | 328 / 314 / 314 |
| `cube`, Arachne | 796 / 796 / 796 | 3739 / 4069 / same file | 0 / 0 | 331 / 315 / 315 |
| `cube`, scarf seams | 4063 / 4063 / 4063 | 6996 / 7336 / same file | 0 / 0 | 443 / 438 / 438 |
| `frame` | 561 / 501 / 501 | 6083 / 7007 / same file | 0 / 0 | 331 / 316 / 316 |
| `steps` | 556 / 526 / 526 | 4896 / 5711 / 5707 | 0 / 0 | 330 / 302 / 302 |
| `mushroom`, supports | 556 / 556 / 556 | 5484 / 5650 / 5648 | 0 / 0 | 353 / 338 / 337 |

The cylinder's rings are 64 or 65 moves in the reference and 65 here,
where they were 128: a corner of its outer wall, 9.79 mm out, is
11.8 µm from the line between its neighbours, so every other one goes.
(The tube's outer rings lie further out, where a corner stands 14 µm
off, and both engines keep them all; the rings of its hole, and the
Arachne walls of all these parts, came thinned already.)
Fill moved most: on the Benchy gap fill is 6680 moves against the
reference's 6501 (it was 12967), sparse infill 4630 against 4594
(6612) and the inner walls 21255 against 20866 (23270); on the tube
solid fill is 1400 against 1409 (1952) and sparse infill 2659 against
2684 (3133); with gyroid fill the cylinder is 14871 moves against
14680 (21400). On plates 2 and 3 of the lettered project the walls
are 40816 and 40817 moves against 40733 (41888 and 41917). With
`resolution` at nothing no point of a round part lies
exactly on a line and the files are the same as before. With arc
fitting on, every file is byte for byte what it was (five of the
parts above, the Benchy and the three plates).

On the parts made of boxes the walls do not move. `cube` and `frame`
are the same file; `steps` and `mushroom` lose four moves and two,
each where a fill line or a support line turns through a stub 2 to
19 µm long, whose first corner goes as it does in the reference. (In
`steps` the fan also dips to 99% on four layers, and in other files
on other layers than before. That is an error of this engine's, there
before this and not in the reference: the fan's place between its
two speeds is worked out in double precision here and in single
there, and with both speeds at 100% the sum here can land a hair
under and be cut to 99. Which layers it lands on moves with any
change in a layer's time; `main` has it on eight layers of the
Benchy.) What is left between the two engines is upstream of this. On the Benchy the outer wall is 39659
moves against 28799 because a wall measured against the layer beneath
is laid in the pieces it was measured in, also where neighbouring
pieces run on at one speed; with `enable_overhang_speed` off it is
27304 against 27686. (Since closed: 28525 against 28799, under "Walls
over overhangs" below.) On plate 1 the engines lay different lengths of
wall on ten layers of sixteen, which is where its 859 mm comes from;
on the other six the walls are 16055 moves against 16074 (16334).
And a sliced ring here keeps a point that is no corner, as under
"Arcs" above, so a ring is one move longer than the reference's, the
wrong one of two corners is sometimes kept beside that point (the
tube's layer extents differ by up to 0.014 mm on six layers, where
they differed by up to 0.004), and the ring is thinned from a different corner:
of the cylinder's 128 this engine keeps the even ones and the
reference the odd, which is the 0.012 mm their layer extents still
differ by. Tried with the layers cut so that a ring is exactly its
mesh corners (a change not yet merged), the cylinder's walls are 6336
moves against 6343 and with scarf seams 7365 against 7365, the tube's
15205 against 15215, and the layer extents of both agree to the
micron.

Slicing is no slower, to what could be measured with other work
running on the machine: thinning takes about what writing fewer moves
saves. Plate 1 of `mcbrim_test.3mf`, best of 7: 3.63 s before and
3.60 s after on all cores, 15.32 s and 15.40 s of processor time on
one thread; the Benchy 2.94 s and 2.91 s on one thread.

Walls over overhangs, 2026-11-11, with the U1's presets (arcs off) on
a Benchy, plate 1 of `tests/mcbrim_test.3mf`, parts from
`tools/make_fixture.py` and five larger ones made for this, whose
layers are long enough that neither slicer slows them to cool: `lean`
(a square post 80 mm across whose sides lean out 0.06 to 0.30 mm a
layer), `twist` (square plates each turned 1.5 degrees on the last),
`overstep` (plates each reaching 0.05 to 0.8 mm further out on one
side), `notch` (a plate over a block with notches in its side) and a
funnel 60 mm across. Until now a wall was probed against the layer
beneath every 2 mm and halved down to 0.25 mm wherever its two ends
printed differently, and written in those pieces. Where a hull leans
out a little all the way round every line of it printed differently
at its two ends, so it was written in quarter-millimetre moves: four
for each line of a Benchy's hull. The reference measures a wall at its
own points and adds a point only where the wall crosses the outline
beneath, where a probe inside a line of 2 mm or more prints
differently from what is either side of it, and beside the end of
such a line that hangs out (ExtrusionProcessor.hpp
`estimate_points_properties`); each line then goes at the slower of
its two ends, and the writer leaves a speed alone that is within
1 mm/s of the last (GCode.cpp `_extrude`). That is ported, in the
reference's single precision, with the cut between wall and overhang
wall made where the reference makes it (PerimeterGenerator.cpp: at
the layer beneath grown by half a nozzle with mitred corners, where
this engine went by the distance, which rounds them; the places are
found from the lines that grown outline is made of, without growing
it) and each stretch measured as a path of its own: an overhang wall
by the bridge's width and against the inner walls' speed, a wall by
its own. Till 2026-12-25 a corner a few micrometres beyond such a cut
left a move of that length at each end of the overhang wall, as on any
block that leans out: 60 of 1595 moves on a U1 part, and none now, as in
the reference (1534 and 1535 moves).

| part | outer wall moves: reference / before / after | inner wall moves | overhang wall moves | overhang wall, mm |
|---|---|---|---|---|
| Benchy | 28799 / 39659 / 28525 | 20866 / 21279 / 21110 | 317 / 269 / 348 | 193.3 / 174.1 / 192.5 |
| Benchy, Arachne walls | 26706 / 38140 / 26517 | 30771 / 30760 / 30586 | 301 / 241 / 321 | 191.8 / 173.0 / 191.4 |
| Benchy, scarf seams | 51126 / 65281 / 50336 | 20866 / 21279 / 21110 | 407 / 328 / 433 | 232.0 / 205.0 / 227.2 |
| Benchy, arcs fitted | 20867 / 31626 / 20891 | 9486 / 9840 / 9744 | 210 / 192 / 220 | 193.9 / 173.7 / 192.5 |
| Benchy, `enable_overhang_speed` off | 28705 / 27585 / 28420 | 20862 / 21065 / 21106 | 317 / 259 / 348 | 193.3 / 173.4 / 192.5 |
| `mcbrim_test.3mf` plate 1 | 47638 / 44149 / 44155 | 37343 / 35772 / 35742 | 56 / 39 / 46 | 101.0 / 70.5 / 75.8 |
| `holes` | 14527 / 14450 / 14456 | 14266 / 14154 / 14154 | 10 / 6 / 9 | 36.4 / 34.9 / 36.3 |
| `shelf` | 303 / 301 / 303 | 299 / 299 / 299 | 6 / 8 / 6 | 96.0 / 95.7 / 96.0 |
| `twist` | 385 / 1504 / 384 | 493 / 1493 / 492 | 112 / 224 / 112 | 915.1 / 895.8 / 914.3 |
| `lean` | 409 / 390 / 373 | 258 / 236 / 236 | 0 / 0 / 0 | |
| `overstep` | 238 / 233 / 237 | 222 / 221 / 221 | 6 / 4 / 6 | 120.1 / 119.6 / 120.0 |
| `notch` | 419 / 420 / 417 | 415 / 431 / 428 | 10 / 13 / 10 | 34.0 / 31.7 / 34.0 |

With the overhang speeds off the reference still cuts a wall where
the overhang fan comes on and goes off, which is why that row moves
too. `cube`, `steps`, `frame`, `cylinder`, `tube` and `curve`, which
overhang nowhere, are the files they were to the byte, also with
Arachne walls, scarf seams and arcs; so is `mushroom`, whose cap
hangs clear all the way round. The small `funnel`, every layer of
which is slowed to cool to one speed in both files, is 3723 outer
wall moves against 3767 (3753).

Where the speed changes, and to what. A run is a stretch of a wall
loop written at one feed rate under one name; loops are paired by
layer and place, and a run's end counts as the same in both files
when it is within 0.3 mm with feed rates within 3% either side. The
last two columns walk every paired loop in steps of 0.2 mm and
compare the feed rates there, whatever points each file has, over the
length that goes slower than the wall's own speed in either file.

| part | runs: reference / before / after | run ends at the same place with the same speeds: before / after | same place, other speeds | only in the reference | only here | overhanging length within 3% of the reference's feed rate: before / after | laid under another name, mm |
|---|---|---|---|---|---|---|---|
| Benchy | 4136 / 7356 / 4003 | 735 / 1461 | 1402 / 664 | 542 / 554 | 3765 / 424 | 40.3% / 81.0% | 18.2 / 0.6 |
| `twist` | 683 / 3005 / 695 | 0 / 588 | 513 / 16 | 91 / 0 | 2413 / 12 | 61.2% / 99.1% | 20.3 / 0.0 |
| `lean`, seam at the back | 252 / 269 / 252 | 0 / 133 | 0 / 0 | 133 / 0 | 150 / 0 | 93.1% / 100.0% | 0.0 / 0.0 |
| `overstep`, seam at the back | 139 / 134 / 139 | 1 / 30 | 10 / 0 | 19 / 0 | 14 / 0 | 97.4% / 100.0% | 0.6 / 0.0 |
| `notch` | 93 / 102 / 93 | 2 / 44 | 22 / 0 | 20 / 0 | 29 / 0 | 56.7% / 100.0% | 2.3 / 0.0 |
| `shelf` | 161 / 161 / 161 | 0 / 12 | 8 / 0 | 4 / 0 | 4 / 0 | 95.3% / 100.0% | 0.4 / 0.0 |
| `holes` | 828 / 825 / 826 | 2 / 12 | 17 / 18 | 13 / 2 | 10 / 0 | 91.0% / 94.4% | 1.5 / 0.0 |

On the parts made of boxes, where both slicers have the same walls to
measure, the files now agree move for move along every overhang, to
the micron and the feed rate: `shelf`, `notch`, and `lean` and
`overstep` with `seam_position` at `back`, which puts both slicers'
seams at one corner. On layer 52 of `lean`, for one: 91.296 mm of
three sides at F1980, the side that ends at the seam at F1920, and
0.967 mm either side of each corner, where the wall is further from
the layer beneath, at F1260, in both. What is left on the others
comes from outside this:

- The wall's own speed. This engine used to leave the flow ratios out
  of what the hot end can melt and to write a measured wall's speed as
  a whole number of mm/s (F9540 against F9741.893). Both now follow
  the reference (below, under "Print time against the reference").
- Cooling. 218 of the Benchy's 240 layers are slowed to cool in the
  reference's file and 223 in this engine's, and a slowed layer's top
  speed is a few per cent lower here, because the reference counts a
  slowed layer as longer than it is (below), so a move held by cooling
  in one file and by an overhang in the other differs by that. On the
  20 layers neither slows, 88.7% of the overhanging length is within
  3% (42.1% before).
- The points a loop has. A round outline is thinned from another
  corner here (above), and the reference thins each stretch of a wall
  between the cuts by itself where this engine thins the loop whole,
  so a hull's lines begin and end in other places: each still goes at
  the slower of its ends, by the same rule, but the ends are not the
  same points, which is most of the Benchy's "other speeds". Where a
  wall runs alongside the outline beneath at about half a nozzle out,
  as the Benchy's stern does on layer 45, ten microns either way move
  the cut between wall and overhang wall by half a millimetre.
- The seam. A loop's last move stops short of the seam by the seam's
  gap, and the reference may start a loop where a wall turns into an
  overhang wall, which is a point of the loop there and not here. The
  line that ends at the seam is measured to where it stops, so its
  speed goes by where the seam is.
- Arachne walls with `thick_bridges` off. The reference lays an
  overhang wall of an Arachne loop at the wall's own width and flow
  (VariableWidth.cpp `thick_polyline_to_multi_path` keeps the bridge's
  line only when it is a round thread), where its classic walls get
  the bridge's 0.369 mm at `bridge_flow`; and since a wall is measured
  by its width, the first and last move of such a stretch go at
  43 mm/s where the bridge speed is 50. Here an overhang wall is the
  bridge's line whichever way the walls were made, so `twist` with
  Arachne walls is 94.1% within 3% where it is 99.1% with classic.
- Arcs. With arcs fitted the files agree as without (`twist` 99.5%,
  `notch` 100% with the Centauri Carbon's presets), but for the wall
  beside the seam on a part that overhangs all round: the reference
  moves the point either side of the seam 7 µm out onto the arc it
  cut there, and on a funnel 60 mm across that is 74 mm/s against 82
  for 2 mm each side.

Two things the reference did were not copied, and both are fixed there
since aceRage/EdgeSlicer#964. After an overhang its first move back at
full speed was written at the whole number of mm/s its measuring rounds
to (F9720) and only the next at the wall's speed (F9741.893), because
it asked whether the speed had changed by more than 1 mm/s before it
asked whether the wall was back at its own; here, and now there
(GCode.cpp `_extrude`), it is back at its own speed at once. And where
it compared a crossing with the point before it, it read that point
through a reference into a list it was adding to
(ExtrusionProcessor.hpp `prev_point`), which is freed memory once the
list has grown; here, and now there, it is a copy of the point.

Print time does not move by more than seconds: the speeds along an
overhang were near enough before, in pieces. The Benchy is 41 m 13 s
as the reference plans it and 42 m 33 s as Klipper does, before and
after, against the reference's 38 m 43 s (its file timed here: 38 m
43 s and 39 m 51 s); `twist` 35 m 00 s before and 35 m 08 s after
against 32 m 53 s, `lean` 53 m 04 s and 53 m 06 s against 48 m 29 s,
plate 1 62 m 37 s both against 65 m 01 s. Those gaps are not in the
walls over overhangs, which agree on `lean` to the move. Where they are is below, under "Print time against the
reference".

Writing is no slower, to what can be measured with other work running
on the machine: measuring a wall at its own points asks less of the
layer beneath than probing it did, and telling where it hangs clear
asks a little more. On one thread, best of 8, the Benchy's G-code is
written in 131 ms before and 137 ms after, of 1.92 s of processor
time for the whole of it both times; `holes` in 36 ms and 42 ms;
plate 1 of `mcbrim_test.3mf` in 554 ms and 550 ms. The files are the
same at 1, 4 and 18 threads.

### Shells under leaning walls

Filament in mm laid as solid fill inside the part, and in all, for the
values of `ensure_vertical_shell_thickness` other than `ensure_all`: the
reference, this engine while it noted them and did not follow them, and
now. The Benchy without supports, on the Centauri Carbon (CC) and the U1:

| | walls | value | solid inside | in all |
|---|---|---|---|---|
| CC | 1 | none | 688 / 706 / 691 | 2964 / 2977 / 2966 |
| CC | 1 | critical only | 902 / 706 / 900 | 3156 / 2977 / 3151 |
| CC | 1 | moderate | 1398 / 706 / 1395 | 3544 / 2977 / 3537 |
| CC | 2 | none | 390 / 452 / 387 | 3547 / 3597 / 3552 |
| CC | 2 | critical only | 560 / 452 / 565 | 3710 / 3597 / 3700 |
| CC | 2 | moderate | 600 / 452 / 600 | 3723 / 3597 / 3722 |
| CC | 3 | none | 323 / 396 / 321 | 3851 / 3905 / 3851 |
| CC | 3 | critical only | 468 / 396 / 464 | 3988 / 3905 / 3991 |
| CC | 3 | moderate | 487 / 396 / 486 | 3989 / 3905 / 3990 |
| U1 | 1 | none | 693 / 728 / 701 | 2808 / 2836 / 2817 |
| U1 | 1 | critical only | 940 / 728 / 943 | 3023 / 2836 / 3032 |
| U1 | 1 | moderate | 1444 / 728 / 1443 | 3458 / 2836 / 3446 |
| U1 | 2 | none | 481 / 482 / 486 | 3513 / 3520 / 3529 |
| U1 | 2 | critical only | 609 / 482 / 608 | 3631 / 3520 / 3635 |
| U1 | 2 | moderate | 644 / 482 / 643 | 3668 / 3520 / 3660 |
| U1 | 3 | none | 351 / 426 / 352 | 3800 / 3865 / 3796 |
| U1 | 3 | critical only | 518 / 426 / 518 | 3952 / 3865 / 3955 |
| U1 | 3 | moderate | 521 / 426 / 520 | 3948 / 3865 / 3950 |

A shelf on a slope, whole or in three parts with the value on the object
or on one part only, has its solid and sparse fill to the millimetre.
What is left on the Benchy is which layer of a slope gets a bridge over
its sparse fill, as with `ensure_all`.

### Regions

Fixtures from `tools/make_fixture.py` on the U1 presets, against the C++
slicer: metres of each feature, the reference's, then this engine's
before regions were followed and after; those with an enforcer, a
blocker or paint as of 2026-12-25, at 6ebfe26d14.

| Fixture | Feature | Reference | Before | After |
| --- | --- | ---: | ---: | ---: |
| cube, object: 4 walls, 40% | inner wall / sparse | 21.34 / 27.18 | 7.44 / 14.36 | 21.34 / 27.17 |
| block and post, post: 5 walls, 50% gyroid | inner wall / sparse | 8.72 / 5.94 | 3.72 / 5.42 | 8.75 / 5.93 |
| block and post, post's speeds | filament mm | 750.0 | 696.9 | 749.4 |
| cube, object: brim 8 mm | brim | 1.66 | 0 | 1.66 |
| modifier, right half 50% | sparse / outer wall | 27.03 / 7.82 | 14.36 / 7.82 | 27.03 / 7.82 |
| modifier, right half 4 walls | inner / outer wall / sparse | 20.85 / 11.65 / 11.93 | 7.44 / 7.82 / 14.36 | 20.85 / 11.65 / 12.34 |
| two modifiers overlapping | inner wall / sparse | 20.85 / 21.69 | 7.44 / 14.36 | 20.85 / 21.69 |
| height range 5-10 mm: 3 walls, 60% | inner wall / solid / sparse | 9.23 / 5.10 / 21.99 | 7.44 / 4.68 / 14.36 | 9.23 / 5.11 / 21.86 |
| modifier, right half speeds | filament mm | 1415.9 | 1206.9 | 1416.3 |
| mushroom, blocker, normal | support | 24.14 | 23.75 | 24.14 |
| mushroom, blocker, tree | support / interface | 10.72 / 0.93 | 23.89 / 1.79 | 10.71 / 0.93 |
| leaning block, enforcer, normal | support | 3.23 | 0 | 3.26 |
| leaning block, enforcer, tree | support / interface | 2.70 / 1.49 | 0 / 0 | 2.71 / 1.49 |
| leaning block, enforcer, slim tree | support / interface | 2.28 / 1.37 | 0 / 0 | 2.28 / 1.37 |
| leaning block, painted, normal | support / interface | 4.25 / 1.32 | 0 / 0 | 4.29 / 1.30 |
| leaning block, painted, tree | support / interface | 5.98 / 3.25 | 0 / 0 | 5.25 / 3.25 |
| leaning block, enforcer, `tree(manual)` | support / interface | 2.70 / 1.49 | 0 / 0 | 2.71 / 1.49 |

Two of a shape on one plate, the second setting something for itself
(`tools/make_fixture.py`, `second:`), against the C++ slicer at
2611c93e95 (2026-12-22); beside each what the same setting gives on the
whole plate, so that what is left is seen to be the feature's, not the
object's:

| Fixture | Feature | Reference | Here | The setting on the whole plate |
| --- | --- | ---: | ---: | --- |
| mushrooms, supports on the second alone, 0.4 mm gap, 40 mm/s (before 2026-12-22) | support / interface | 23.67 / 2.68 | 23.30 / 2.58 | then -1.6% / -3.6% there too |
| mushrooms, supports off on the second | support / interface | 24.14 / 2.68 | 23.75 / 2.58 | the same |
| mushrooms, tree supports on the second alone (before 2026-12-22) | support / interface | 21.80 / 1.91 | 23.89 / 1.79 | then +9.6% / -6.0% there too |
| cubes, the second 0.15 mm larger, elephant foot 0.3 mm | inner / outer wall / sparse | 14.99 / 15.77 / 29.55 | 14.99 / 15.77 / 29.55 | |
| holes, the second's 0.1 mm larger and circles made up for | inner / outer wall | 36.21 / 37.55 | 36.22 / 37.55 | |
| cubes, the second bridged at 60% in two layers, unfiltered | internal bridge / solid | 1.87 / 8.45 | 1.87 / 8.45 | 2.07 / 7.54 both |
| steps, the second with three walls | internal bridge / solid / sparse | 5.35 / 26.75 / 14.29 | 5.35 / 26.75 / 14.29 | |
| cubes, seams aligned, the second's at the back | seam, both cubes | 200 starts | within 0.001 mm | |
| mushrooms, the second's overhangs made printable | inner / outer wall / sparse | 9.13 / 9.80 / 16.50 | 9.13 / 9.80 / 16.21 | 10.61 / 11.28 / 21.06, 10.60 / 11.27 / 20.87 |
| holes, polyholes in the second | inner / outer wall | 32.64 / 32.88 | 32.64 / 32.88 | 32.85 / 33.05 both |
| wedges, the second contoured | outer wall / top surface; filament mm | 4.32 / 3.13; 1209.8 | 4.32 / 3.13; 1209.2 | 1196.1 / 1193.8 |
| cube, scarf seams in a modifier over its right half | outer wall; of it sloped | 13.61; 3.936 | 13.61; 3.936 | |
| cube, three walls, a wipe on loops and a 60% seam gap in the same | inner / outer wall; filament mm | 16.01 / 11.63; 1539.1 | 16.01 / 11.63; 1539.1 | |

Walls are the reference's to the metre on every layer of every
modifier and range fixture; on the height range the solid fill the
range's deeper walls ask of the layers next to it is there layer by
layer. Left: with four walls in a narrow modifier region, sparse lines
there are joined along the region's edge where the reference leaves
them apart (+3.4% of sparse); travel between regions is up to a fifth
shorter here, the order of regions within a layer being this engine's;
the painted block stands on fewer branches with trees, as part of its
paint is on an upright wall, where none is grown here. The
reference's shipped projects with modifiers or part settings either do
not slice in the reference from the command line (`override_paint_*`,
`post_process_project`), stop here on a printer template variable not
yet known (`auto_pa_line_*`), or set nothing this engine follows
(EdgeSlicer support groups in `support_corpus`, noted; `stabilizer_v1`,
stabilizers, followed since): their output is what it was. One of them,
`support_corpus/twopart_groups_oversupport.3mf`, has a part that sets
`over_support_*`, region-level, so the part is a region of its own: its
walls are now the reference's on every layer (3.82% apart before, 0.00%
now), filament 615.3 mm against 615.1 (606.5 before).

Its seam was at the back corner where the reference has it at the front
one, and travel 1.95 m against 2.92 m, until 2026-12-24. Its two upper
parts stand face to face, and a ray that looks for what hides a place
meets both faces at the same distance: the reference takes the one its
tree of triangles comes to first, the port took the one of the lower
number. The order of the reference's tree settles it now
(`crates/edge-visibility/src/bvh.rs`), the outer walls of all 60 layers
start where the reference's do, at layers of 0.12 to 0.28 mm too, and
travel is 2.94 m against 2.92. A ray whose distance to both came out
lower once rounded to single precision could still miss the one that
counts, until 2026-12-25: of 12 parts made of eight to twelve blocks
that touch, 8 had every seam where the reference has it, now all 12.
Those are one mesh. Blocks that are parts of their own are not settled:
of 20 objects of five slabs with one outline 15 have every seam where
the reference has it. It moves each part's mesh to its own middle when it
loads it and back in single precision, so that two faces that meet may
lie the last bit apart; here they are taken as they are in the file.
At 0.12, 0.18, 0.22, 0.24 and 0.28 mm
travel is 45 to 59% longer than the reference's: at 0.24 mm the sparse
infill of its square column is joined from the other end, a mirror image
of the reference's and as long. That is not followed. On a square the
arcs of the outline between the ends of the lines come in pairs as long
as each other, and which of two is taken first is a matter of a few
nanometres (6.616966 and 6.616975 mm there). Neither another first
corner of the outline nor taking arcs 20 or 100 nm apart for equal gives
the reference's pick. The same is behind the filament of Bambu Lab files
that differ by 0.01% or so: on two 20 mm cubes with cross hatch on the
H2D 12 of 100 layers have more or less infill, 1.4 mm of 882 in all,
where a pair is joined another way. On a printer with nozzles of two
sizes the walls add to it: `seam_gap` in percent is of the nozzle that
lays the wall here, and there of the entry of `nozzle_diameter` with the
filament's number, which is another nozzle's where `filament_map` crosses
them (0.04 mm for 0.06, and the other way round). With the map uncrossed
every loop stops at the same place in both.

### Top surfaces on slopes

2026-11-11, on parts from `tools/make_fixture.py` with the U1's presets
(and the Centauri Carbon's where `_cc` is named; with one option changed
where it is named: `oowt0` is `only_one_wall_top` off, `tsl1_t0`
`top_shell_layers` 1 with `top_shell_thickness` 0, `lh012` a 0.12 mm
layer), 3DBenchy, the lettered plates and the owner's figurine. Each cell
is the C++ slicer / this engine before / this engine now, in millimetres
of path; the time is as each file states it (this engine's as Klipper
plans it, above).

| Part | Top surface | Bottom surface | Internal solid | Sparse | Bridge | Internal bridge | Filament, mm | Time |
|---|---|---|---|---|---|---|---|---|
| wedge | 1567 / 1836 / 1567 | 1135 / 1135 / 1135 | 7431 / 7090 / 7420 | 2407 / 2431 / 2428 |  | 1667 / 1678 / 1679 | 611.5 / 610.9 / 612.4 | 5m 10s / 5m 31s / 5m 20s |
| holed | 2185 / 2566 / 2184 | 1582 / 1575 / 1575 | 10561 / 10008 / 10480 | 3709 / 3753 / 3753 |  | 2269 / 2341 / 2306 | 882.1 / 881.6 / 882.5 | 6m 31s / 7m 3s / 6m 46s |
| ramp | 1810 / 2110 / 1810 | 1339 / 1339 / 1339 | 8334 / 7957 / 8333 | 2440 / 2444 / 2444 |  | 1819 / 1828 / 1824 | 653.8 / 653.3 / 654.2 | 4m 41s / 4m 59s / 4m 48s |
| dome | 398 / 427 / 399 | 851 / 850 / 850 | 5929 / 5869 / 5914 | 1607 / 1608 / 1607 |  | 210 / 216 / 211 | 390.7 / 392.4 / 392.3 | 4m 9s / 4m 21s / 4m 20s |
| mushroom | 2280 / 2280 / 2280 | 143 / 143 / 143 | 10930 / 10932 / 10935 | 5972 / 5776 / 5775 | 1970 / 1970 / 1970 | 1993 / 1993 / 1993 | 1002.2 / 995.8 / 995.8 | 10m 32s / 10m 34s / 10m 34s |
| steps | 2874 / 2874 / 2874 | 2159 / 2159 / 2159 | 13832 / 13839 / 13840 | 7345 / 7345 / 7345 |  | 2740 / 2740 / 2745 | 1300.5 / 1300.8 / 1301.0 | 10m 11s / 10m 29s / 10m 29s |
| holes | 5962 / 5966 / 5962 | 4316 / 4297 / 4297 | 29671 / 29649 / 29651 | 22162 / 22164 / 22160 | 162 / 162 / 162 | 5407 / 5397 / 5407 | 3314.1 / 3311.5 / 3311.9 | 23m 32s / 24m 22s / 24m 22s |
| cube | 983 / 983 / 983 | 728 / 728 / 728 | 4676 / 4680 / 4680 | 14509 / 14357 / 14357 |  | 839 / 839 / 839 | 1211.9 / 1206.9 / 1206.9 | 14m 59s / 15m 18s / 15m 18s |
| frame | 1608 / 1608 / 1608 | 962 / 962 / 962 | 7062 / 7066 / 7066 | 4250 / 4250 / 4250 |  | 1204 / 1204 / 1204 | 1034.4 / 1034.5 / 1034.5 | 7m 19s / 7m 31s / 7m 31s |
| tube | 803 / 803 / 803 | 520 / 512 / 512 | 3591 / 3567 / 3567 | 3194 / 3194 / 3194 |  | 624 / 624 / 624 | 577.9 / 578.1 / 578.1 | 6m 46s / 7m 2s / 7m 2s |
| funnel | 1112 / 1112 / 1112 | 175 / 175 / 175 | 4216 / 4150 / 4150 | 2657 / 2657 / 2657 |  | 773 / 774 / 774 | 440.5 / 441.4 / 441.4 | 6m 56s / 7m 4s / 7m 4s |
| curve | 1596 / 1596 / 1596 | 1211 / 1211 / 1211 | 7689 / 7642 / 7642 | 4617 / 4619 / 4619 |  | 1385 / 1386 / 1386 | 744.3 / 744.4 / 744.4 | 5m 49s / 5m 55s / 5m 55s |
| wedge_cc | 1452 / 1752 / 1452 | 1098 / 1098 / 1098 | 7593 / 7260 / 7578 | 2700 / 2700 / 2700 |  | 1447 / 1508 / 1508 | 595.5 / 597.5 / 597.8 | 5m 20s / 5m 50s / 5m 30s |
| holed_cc | 2058 / 2482 / 2058 | 1533 / 1528 / 1528 | 10696 / 10243 / 10670 | 3818 / 3808 / 3808 |  | 2038 / 2101 / 2101 | 850.3 / 851.8 / 852.3 | 6m 52s / 7m 42s / 7m 14s |
| ramp_cc | 1701 / 2000 / 1701 | 1283 / 1283 / 1283 | 8606 / 8282 / 8617 | 2575 / 2571 / 2571 |  | 1492 / 1527 / 1527 | 628.3 / 629.7 / 630.1 | 5m 3s / 5m 33s / 5m 13s |
| dome_cc | 832 / 1524 / 832 | 829 / 829 / 829 | 5843 / 4925 / 5769 | 1624 / 1624 / 1624 |  | 98 / 98 / 98 | 390.5 / 389.4 / 389.8 | 4m 37s / 5m 29s / 4m 51s |
| holes_cc | 5803 / 5859 / 5803 | 4176 / 4169 / 4169 | 29732 / 29598 / 29665 | 23849 / 23978 / 23978 | 166 / 166 / 166 | 4861 / 4868 / 4868 | 3238.2 / 3240.6 / 3240.7 | 20m 43s / 22m 30s / 22m 26s |
| cube_cc | 975 / 975 / 975 | 699 / 699 / 699 | 4676 / 4680 / 4680 | 14061 / 14061 / 14061 |  | 760 / 760 / 760 | 1155.3 / 1155.4 / 1155.4 | 9m 51s / 10m 6s / 10m 6s |
| wedge_oowt0 | 1649 / 1649 / 1649 | 1135 / 1135 / 1135 | 7131 / 7088 / 7111 | 2407 / 2431 / 2428 |  | 1664 / 1670 / 1672 | 608.2 / 608.0 / 608.6 | 5m 7s / 5m 16s / 5m 16s |
| wedge_tsl1_t0 | 1566 / 1567 / 1567 | 1135 / 1135 / 1135 | 2796 / 2797 / 2797 | 3395 / 3395 / 3395 |  |  | 433.8 / 433.8 / 433.8 | 4m 30s / 4m 37s / 4m 37s |
| wedge_tsl3_t0 | 1567 / 1836 / 1567 | 1135 / 1135 / 1135 | 4631 / 4293 / 4617 | 2838 / 2862 / 2859 |  | 1667 / 1678 / 1679 | 540.0 / 539.9 / 540.8 | 5m 1s / 5m 21s / 5m 10s |
| wedge_arachne | 1572 / 1869 / 1572 | 1135 / 1135 / 1135 | 7446 / 7105 / 7437 | 2417 / 2423 / 2428 |  | 1677 / 1681 / 1672 | 612.3 / 611.8 / 612.3 | 5m 10s / 5m 32s / 5m 19s |
| wedge_lh012 | 1557 / 2015 / 1557 | 1135 / 1135 / 1135 | 12419 / 11983 / 12517 | 4057 / 4038 / 4050 |  | 1367 / 1375 / 1401 | 602.6 / 603.0 / 605.5 | 7m 29s / 7m 58s / 7m 41s |
| wedge_lh028 | 1614 / 1826 / 1614 | 1135 / 1135 / 1135 | 7856 / 7638 / 7855 | 1345 / 1345 / 1345 |  | 1470 / 1481 / 1477 | 689.0 / 689.0 / 689.4 | 4m 22s / 4m 39s / 4m 30s |
| dome_tsl1_t0 | 267 / 262 / 267 | 851 / 850 / 850 | 2194 / 2086 / 2168 | 2206 / 2237 / 2218 |  | 58 / 0 / 23 | 283.1 / 279.1 / 282.0 | 4m 1s / 4m 12s / 4m 12s |
| dome_arachne | 377 / 445 / 377 | 851 / 850 / 850 | 5970 / 5869 / 5961 | 1616 / 1608 / 1607 |  | 210 / 217 / 214 | 391.1 / 392.9 / 393.1 | 4m 9s / 4m 23s / 4m 20s |
| dome_lh028 | 966 / 1020 / 965 | 851 / 850 / 850 | 5730 / 5504 / 5598 | 906 / 920 / 917 |  | 313 / 394 / 388 | 459.5 / 459.5 / 460.0 | 3m 33s / 3m 47s / 3m 46s |
| holes_tsl1_t0 | 5880 / 5874 / 5880 | 4316 / 4297 / 4297 | 12041 / 12019 / 12020 | 25642 / 25691 / 25689 | 162 / 162 / 162 | 220 / 0 / 0 | 2671.9 / 2662.9 / 2663.1 | 20m 32s / 21m 13s / 21m 13s |
| holes_arachne | 5888 / 5948 / 5888 | 4329 / 4310 / 4310 | 29029 / 28946 / 29016 | 22569 / 22569 / 22565 | 162 / 162 / 162 | 5411 / 5437 / 5448 | 3298.5 / 3297.4 / 3297.7 | 23m 35s / 24m 20s / 24m 17s |
| steps_tsl1_t0 | 2874 / 2867 / 2874 | 2159 / 2159 / 2159 | 5329 / 5342 / 5330 | 9025 / 9001 / 9025 |  | 0 / 167 / 0 | 983.5 / 989.8 / 983.5 | 9m 8s / 9m 29s / 9m 24s |
| wedge_zaa | 1567 / 1866 / 1567 | 1135 / 1135 / 1135 | 7481 / 7048 / 7383 | 2492 / 2481 / 2472 |  | 1517 / 1551 / 1561 | 598.3 / 595.5 / 596.8 | 5m 6s / 5m 31s / 5m 19s |
| dome_zaa | 427 / 467 / 426 | 851 / 850 / 850 | 5749 / 5670 / 5758 | 1677 / 1677 / 1653 |  | 146 / 152 / 216 | 381.0 / 382.4 / 385.5 | 4m 21s / 4m 24s / 4m 22s |
| benchy | 3453 / 3867 / 3445 | 460 / 517 / 517 | 21347 / 20801 / 21423 | 16244 / 16233 / 16181 | 1599 / 1611 / 1608 | 3480 / 3630 / 3490 | 3767.6 / 3773.3 / 3772.1 | 38m 43s / 40m 50s / 40m 26s |
| mc1 | 8965 / 9025 / 9016 | 8776 / 8773 / 8773 | 50507 / 48846 / 48872 | 5623 / 6891 / 6891 | 220 / 362 / 354 | 3020 / 3586 / 3586 | 6886.5 / 6814.2 / 6814.4 | 1h 5m 1s / 1h 2m 54s / 1h 2m 54s |
| mc2 | 4450 / 4507 / 4507 | 4389 / 4415 / 4415 | 24290 / 24524 / 24525 | 2721 / 2718 / 2718 | 190 / 191 / 190 | 2598 / 2657 / 2657 | 4462.7 / 4463.3 / 4463.3 | 42m 32s / 41m 18s / 41m 18s |
| owner's figurine, m | 0.48 / 0.39 / 0.46 | 2.88 / 2.88 / 2.88 | 69.35 / 26.95 / 69.33 | 111.24 / 114.16 / 111.32 | 1.06 / 0.97 / 1.09 | 0.67 / 1.10 / 0.72 | | |

What moved, in the order it was found:

- A top surface was grown into the fill beside it by its whole reach at
  once, and so jumped the inner wall between a strip of top under
  `only_one_wall_top` and the solid fill inside that wall: on every
  layer of a slope a second strip of top was laid over the inner wall
  (30 mm a layer on the wedge, 17% of its top). Tops, bottoms and
  bridges now grow in the reference's waves, within each kind of fill
  taken whole.
- Bambu Studio's `enabled` for `ensure_vertical_shell_thickness` was
  taken for a value not ported, and the figurine got no vertical shells.
- With walls kept thick the faces a shell is made from are grown by a
  twentieth of a line first; without it the faces of a slope's layers,
  a hair apart, were opened away as strips, and the solid under a
  sloped top began a layer higher (3DBenchy's deck at z 14.05).
- A face that is its own whole shell is held at its edges.
- Each front of a wave is thinned of points within a tenth of a micron
  of the line through their neighbours before it grows again. The
  clipping library here leaves the two ends of a corner that hardly
  turns a nanometre apart where the reference's leaves one point, and
  each wave rounded those scraps again: the Benchy's second layer came
  to 61,000 points and the whole Benchy took 11 s instead of 0.6 s.
  Lengths move by under a millimetre (the Benchy's internal solid
  21422 to 21423 mm, the dome's 5913 to 5914). A test in
  `edge-infill` fails if a round bridge grown in waves comes back
  heavier than its curve; `edge slice --timings` shows the stages.

The wedge's contoured top (`zaa_enabled`) is now the reference's move
for move: 3783 top surface moves in both files where there were 4113
here, every one paired with the reference's at the same height.

What still differs. On 3DBenchy's roof, between z 37.6 and 39.3, the
bridges over infill fall on alternate layers from the reference's (the
totals over those layers agree within 1%). With `top_shell_layers` 1 the
reference lays the fill under the boss on the `holes` slab as an internal
bridge (220 mm) and this engine as sparse fill. With `zaa_enabled` on the
dome, the layers being sliced 0.05 mm off, a band of internal bridge falls
a layer lower than the reference's (216 mm against 146), where without
contouring it falls on the same layer. On lettered plate 1, whose walls
under the lettering are not the reference's (below), internal solid is
3% short and sparse fill 23% over on the layers under the letters.

### Auto orient

`edge orient <model> --command-line` measures each object as the
reference's `--orient 1` does and prints its lines ("orientation: …, cost:
…", "best: …"), to set beside the reference's own. On 3DBenchy, the seven handy models, the 16
turned and mirrored arms of `mcbrim_test.3mf` and eight shapes made for it
(a tilted box, an L standing up and lying, a T on its post, a mushroom
upright and tilted, a wedge, a cube on its edge) the directions tried are
the reference's, and every cost but one is its own to the bit (checked
against the reference's expressions built with its Eigen); the one is the
area of the convex hull on the bed, whose triangles are this engine's hull
and not qhull's, which moves it by up to a few mm² on some directions.
The direction chosen is the reference's for every object but those where
two directions cost exactly the same (a T on either side, a box on its top
or its bottom), where the reference's pick is the order of its hash map and
this engine takes the first found. Benchy is oriented in about 18 ms here
(56 ms on one thread); the reference's command line takes about 150 ms.

### STEP files

`edge-step` reads STEP files and cuts their solids into triangles. The
reference has Open CASCADE 7.6 do that (Format/STEP.cpp); nothing of the
library is here. What is the same: a body for each product with a shape,
named and split as `getNamedSolids` does, and the two deflections (0.003 mm
and 0.5 rad), edges cut twice as fine as faces. The triangles are others.
`edge slice`, `edge save` and `edge_engine::open` open .step and .stp as
the reference's command line does (Snapmaker_Orca.cpp l.2407): one object
named after the file, a part for each body, stood on the bed, at the
defaults above. The app asks for the deflections and the split first
(the reference's "Step file import parameters"), counts the triangles as
they change, and keeps what was chosen.

Read: units (metric, inch, degrees), assemblies (occurrences and mapped
items), names in every encoding of the format; planes, cylinders, cones,
spheres, tori (spindles too), splines, extrusions, revolutions, offsets and
trimmed surfaces; lines, conics, splines, trimmed, composite and offset
curves and curves drawn on a surface; faceted solids and AP242's triangles.
Not read, and an error that names the entity: solids of construction
(blocks, booleans, extruded areas), a loop that winds around a torus both
ways, a surface that is torn or folds back on itself, a face of more than a
million triangles, edges more than 0.05 mm (and 5 %) beside their curve or
surface. A shell that is not closed is opened with a note. Colours are not
read, nor does the reference.

`tools/make_step.py` writes 39 files, one for each kind of surface, unit
and assembly, with their volume and area by formula. At the defaults, every
one is closed and within 0.13 % of its volume (what chords cut off):

| | formula mm³ | here | triangles | reference | triangles |
| --- | --- | --- | --- | --- | --- |
| `cylinder_seam` | 942.5 | -0.040 % | 512 | -0.040 % | 512 |
| `cone_cut` | 217.8 | -0.028 % | 4700 | -0.063 % | 3240 |
| `sphere_seam` | 904.8 | -0.064 % | 23352 | -0.073 % | 19950 |
| `sphere_bitten` | 469.1 | -0.071 % | 15602 | -88.413 % | 2788 |
| `torus_seams` | 1421.2 | -0.065 % | 38714 | -0.084 % | 38196 |
| `torus_boss` | 1427.7 | -0.074 % | 37154 | -99.549 % | 838 |
| `apple` | 1537.7 | -0.063 % | 27482 | -3.783 % | 47532 |
| `spheroid` | 603.2 | -0.096 % | 16046 | -0.048 % | 68248 |
| `sphere_spline` | 904.8 | -0.060 % | 24314 | -0.043 % | 42748 |
| `sphere_offset` | 904.8 | -0.062 % | 23990 | +3.117 % | 900 |
| `window` | 1686.0 | -0.011 % | 3182 | -0.015 % | 1400 |
| `bracket` | 6127.8 | +0.001 % | 1672 | +0.001 % | 1672 |
| `assembly` | 1426.2 | -0.015 % | 660 | -0.015 % | 660 |

The reference's `apple` (a torus wider than its ring), `sphere_offset`,
`sphere_bitten` (a cut sphere without a seam) and `torus_boss` (a torus with
a boss, the same) are wrong meshes that say nothing. Bodies without a formula agree to 0.01 %: a plate with 1600 holes,
a coil of splines, a cross-drilled bar. Of real files only three programs'
were at hand: the reference's own SpeedTestStructure from Rhino 7 (`.stp`,
3 187 276 mm³ here, 3 187 271 there with 22 open sides) and from Autodesk's
Translation Framework (`.step`), and two of Euclid's from Open CASCADE's
sources; all are read. No file known to come from Fusion, SolidWorks,
Onshape, FreeCAD or Creo was: how those write is covered only by the files
made here.

Sliced by both from the .step file (U1, 0.20mm Standard, Snapmaker PLA),
filament in mm of line, here and there: `bracket` 1594.3 and 1595.0,
`window` 686.8 and 686.7, `lofted` 262.9 in both, `assembly` 413.3 in both,
`countersunk` 521.9 and 521.5, `elbow` 110.5 and 110.4, Euclid's screw
837.5 and 837.2, a cross-drilled bar 1413.1 and 1413.7. Layers are the same
and so is every kind of line, to less than a mm, but for gap infill in
walls of just 2 mm (a strainer: 434.9 and 445.4), where the corners of the
two meshes decide; with one mesh for both it is the same.

A file of 73 MB (30 solids, 17 160 faces) takes 2.4 s on four threads, 1.1 s of it
reading; one of 33 MB (420 bodies, 4.1 million triangles) 2.1 s, and 71 s
in the reference. A face with very many holes is slow: 1600 take 1.1 s, 10 000 take
45 s. Files cut short or garbled (560 000 tried) end in a mesh or an
error, none in a panic, the slowest in under 20 s.

### Writing STEP files

`edge export-step`, and the app's "Export as STEP...", write a model's
objects as solids (ISO 10303-21, AP214, millimetres), as the reference's
`--export-step` does with Open CASCADE (Format/STEPExport.cpp,
BRep/MeshToBRep.cpp); here `edge_step::write` does it, without a library.
Each printed part is a solid by its name in its filament's colour, an object
of several parts an assembly of them, each copy an object ("name #2"),
several objects an assembly by the file's name, all where they stand.
Triangles in one plane are one face with its holes, a straight run of sides
is one edge, a closed piece that faces inward is a cavity of the solid around
it. Negative parts are not cut out, and they, the modifiers and the support
and seam parts are left out with a note. An open mesh is a surface, with a
note. The file holds no time, user or folder, and is the same bytes on every
run; it is written beside its place and put there when it is whole.

**A part that came from a STEP file keeps its exact surfaces**: the file is
read again and its solid is written with its own entities, in its own unit
and as exactly as the file says, turned and moved to where the part stands
(`edge_step::Source`). Nothing else is taken from the file: no name, person,
company, date or path, and a curve that is given in space and on its surfaces
too is written once. Every other part is the flat faces of its mesh: a
cylinder is as many strips as that has.

The file is the one the part keeps as its source, as "Reload from disk" has
it; a saved project names it with its folder. A part is that file's solid
still when

- every corner of the solid is a vertex of the mesh, to 0.0002 mm (and the
  precision of the mesh), and the mesh is closed;
- every triangle of the mesh stands over a face of the solid that faces the
  same way, its corners on that face's exact surface, its middle no farther
  off than a deflection comes to, and no part of the solid is without mesh;
- both have as many pieces and holes, and hold as much;
- the solid is sound by itself: closed, its faces the right way round, its
  edges on its surfaces to 0.02 mm, a surface that closes on itself cut open
  along a line of its own, made of entities this reader knows;
- other programs read it as it is meant, as far as is known. Open CASCADE,
  which many are built on, takes the wrong side of some faces without a seam;
- the part was only turned and moved. A mirrored or scaled one is flat faces.

Where one of these fails the part is flat faces, with a note of which. It is
found by its name first and then by its shape, and written where its mesh is,
so two solids of one name or one shape are not taken for each other. A piece
of a part (a cut, a split) has no source any more, and no note.

Of the 39 files of `tools/make_step.py` 32 come back exact however finely they
were meshed (0.003 mm and 0.5, 0.01 and 0.1, 0.1 and 1 radian), to the same
bytes. Turned and moved, the reference reads each with the volume its source
has there, to 0.002 %. The other seven are flat: triangles without a surface
(`tessellated`), flat faces that do not say their plane (`facets`), faces the
wrong way round (`spheroid`) and the four the reference reads wrong in the
table of "STEP files". The
reference's calibration model (572 faces, 67,000 triangles) takes 0.4 s. Of
39,000 sources spoiled at random after the part was made (`hostile.rs`) none
gave another solid than the part's, as read here; one took 20 s. They came to
3,048 different files. The reference reads 3,042 of them as the part's solid
too, to 0.06 %. Of the other six two have a number in a form that is refused
now, and in four a knot of a spline was moved, which leaves the solid as it is
but not the reference's mesh of it.

What differs on purpose, on the 3DBenchy (225,154 triangles, a closed mesh of
15,550.53 mm³), both files read back here and by the reference:

| | here | reference |
| --- | --- | --- |
| written in | 0.7 s | 13 s |
| faces | 185,211 | 174,582 |
| of them with a corner more than 0.0001 mm off their plane | 0 | 11,082 (by up to 0.024 mm) |
| read back | one closed solid, 15,550.53 mm³ | open at 62 sides, 15,539.62 mm³ |
| read by the reference in | 117 s | 125 s |

- A triangle without width stays, as a part of the face beside it. The
  reference drops it, which tears the surface there.
- Where more than two triangles meet in a side, those with material between
  them are joined, so two boxes that touch along an edge are two solids. The
  reference writes one open surface.
- All corners of a face are in its plane to 0.0001 mm (or the precision of
  the mesh, where that is coarser). The reference asks it of one corner of
  each triangle, which is how it comes to fewer faces.
- A shell's faces are written so that each joins on to one before it. Open
  CASCADE puts a shell together in the order of the file and goes over all
  the faces left again for one that does not fit yet (`GetShells`): with its
  faces by size the same Benchy took it 26 minutes.

Only this reader and the reference have read the files; no other CAD program
was tried.

### Simplify and Repair/Remesh

`edge_mesh::simplify` is the reference's quadric edge collapse
(QuadricEdgeCollapse.cpp) to the bit. It was checked against the
reference's own file built on its own at the pinned commit with the
reference's flags (`-O3`, the bundled Eigen, clang's default
`-ffp-contract=on`), fed the same raw mesh: frog legs (to 5 % and at errors
0.1, 0.001 and 1), the reference's trouble case, 3DBenchy (to 50 %, to
2 000 triangles, at Medium, Extra high and Extra low), the Stanford Bunny
and a Benchy subdivided twice (3.6M triangles) all came out byte for byte
the same. Two things had to be matched for that: Eigen sums a `float`
3-vector as `a0 + (a1 + a2)` (its four-wide packet does not fit), and clang
fuses `a * b + c` within one expression into a fused multiply-add, which
the port writes out with `mul_add` where the reference's expressions are
fused. The runs of triangles round each corner are moved to the end of
their array when they outgrow it instead of shifting every later run,
which keeps the result and the time on many small even triangles.

Seconds, this engine / the reference's code (one thread each; the
reference works out normals and errors on several, a small part):

| Mesh | Settings | Here | Reference's code |
| --- | --- | --- | --- |
| 3DBenchy, 225 154 triangles | Medium (0.1) | 0.34 | 0.39 |
| 3DBenchy | to 50 % | 0.19 | 0.25 |
| Benchy subdivided, 3 602 464 | to 50 % | 5.8 | 195 |
| Benchy subdivided | Medium | 10.0 | 283 |

`edge_mesh::remesh` is the reference's "Repair/Remesh" (MeshRemesh.cpp:
flat base, sharp edges, its clamps), with the signed distance field and
its surface done here rather than by OpenVDB, so its triangles are not
the reference's (apps/desktop/UI_PARITY.md, section 13). On 3DBenchy at
its own voxel size (0.276 mm) it takes 2.6 s and gives 296 058 triangles,
closed, its base the Benchy's own, 13 379 corners snapped to sharp edges,
the volume 15 550.5 mm³ to 15 540.4; on the subdivided Benchy 6.2 s.

## Print time against the reference

2026-11-11, U1 presets unless said. Each file is timed here by
`edge-time` the way the reference's estimator plans (the reference's
own file comes to its own time that way), and the difference is put
down to where it is spent: `cargo run --release -p edge-time --example
lines -- file.gcode` gives the seconds of every line, which are then
summed by layer and by kind (extruding by feature, travel, wipe,
retraction, the step down after a lift, tool changes). Seconds,
reference / before / after, and retractions in brackets:

| Part | Reference | Before | After |
| --- | --- | --- | --- |
| Benchy | 2322.8 (1519) | 2432.6, +4.73% (1709) | 2381.2, +2.51% (1524) |
| cube | 899.5 (199) | 908.8, +1.03% | 907.7, +0.90% |
| cube, Centauri Carbon | 591.3 (200) | 591.8, +0.09% | 593.6, +0.39% |
| `lean` | 2909.4 (120) | 2945.4, +1.24% | 2903.0, -0.22% |
| `twist` | 1973.8 (106) | 2012.6, +1.97% (102) | 1974.5, +0.04% (102) |
| `tower` (6 mm square, 80 mm tall) | 1478.4 (800) | 1487.5, +0.62% | 1485.4, +0.47% |
| `mcbrim_test.3mf` plate 1 | 3901.4 (2188) | 3689.6, -5.43% (1976) | 3615.4, -7.33% (1843) |

What moved it, largest first:

- Gap fill between walls was laid as a stage of its own before the
  fill, the nozzle going from one gap to the next across the part. In
  the reference each line of it is a fill area of its own, chained
  with the others (Fill.cpp `make_fills`, `thin_fills`): the Benchy's
  retractions 1709 to 1524 against 1520, 28 s.
- Travel acceleration. The reference sets it for every travel, short
  hops too, and before the retraction, so the wipe goes at it; only a
  short travel into an outer or overhang wall keeps that wall's
  (GCode.cpp `travel_to`). Here short hops kept whatever was set: the
  Benchy's hops between top surface lines went at 2000 mm/s², 31 s of
  them. 22 s on the Benchy, 14 s on `twist`.
- What the hot end can melt is worked out with the flow ratios
  (GCode.cpp `_extrude`, `_mm3_per_mm`), and a measured wall's own
  speed is written as it is, not to the whole mm/s: the outer wall at
  F9742 against F9540, and on `lean` every feature's feed rate the
  reference's. 38 s on `lean`, 24 s on `twist`, little on the Benchy
  and the cube, most of whose layers are slowed to cool.
- A layer slowed to cool leaves the prime tower at its speed, as the
  reference does (none of the parts above slows a layer with a tower).

What is left:

- Cooling. The reference at the old pin counted a slowed layer as
  longer than it is. CoolingBuffer.cpp `parse_layer_gcode` copied the
  last position, extruder included, before it zeroed the extruder for
  relative E, so a line that sets only the feed rate (the `G1 F` that
  starts every path) was read as the previous line's extrusion again:
  after a deretraction, a 1.5 mm move at the path's speed. The layers
  it slowed came out short of `slow_down_layer_time`, the cube's 7.91 s
  of 8 (its counting, done over in a script, gives 8.009 with the extra
  moves, 7.912 without), the Benchy's upper layers about 7.4 s. Not
  copied: here a slowed layer takes `slow_down_layer_time`, as in the
  reference since aceRage/EdgeSlicer#973 (the extruder zeroed first). On the
  Benchy that is 51 s of the reference's layer time at the speeds
  written, which is most of what is left on it (its walls, gap fill
  and sparse fill are 42 s longer here), and all of the cube's 8 s.
- Cooling, timed with acceleration. Since the pin of 2611c93e95 the
  reference takes a layer's time from its own estimator, acceleration
  and all (CoolingBuffer.cpp `slow_down_layer`), and so does this
  engine (`crates/edge-gcode/src/clock.rs`, over `edge_time::Moves`):
  from the limits the printer has been told so far, planned as the
  reference plans even where the print's own time is planned as Klipper
  does. Small layers are slowed far less for it, or not at all. Without
  a printer profile, whose limits it needs, a layer is still timed at
  its lines' speeds. As each file gives it, reference / before / now:

  | Part | Reference | Before | Now | Now, planned alike |
  |---|---|---|---|---|
  | cube | 14m 14s | 15m 16s | 14m 22s | 14m 14s / 14m 15s |
  | steps | 9m 48s | 10m 29s | 10m 03s | 9m 49s / 9m 52s |
  | dome | 3m 51s | 4m 18s | 3m 57s | 3m 52s / 3m 51s |
  | funnel | 6m 46s | 7m 04s | 6m 51s | 6m 46s / 6m 45s |

  The walls' top speed is within 2% on every layer of the cube, the
  steps and a spiral vase, and the fan's is the same on every layer of
  all of them. On the dome and the funnel it is up to a fifth off on 11
  layers of 25 and 3 of 50: the search for the speed ends on any layer
  from 0.2% short to 1% long, and where the moves hardly reach their
  speed that is a wide range of speeds.
- Plates of three and four filaments that ask for 8, 40, 25 and 60 s a
  layer and go no slower than 20, 30, 10 and 15 mm/s; the times are
  those the file gives, before and after each filament was slowed by its
  own settings, and the pairs of a layer and a filament whose top speed
  is within 2% of the reference's:

  | plate | before | now | reference | pairs |
  |---|---|---|---|---|
  | U1, no tower | 16m 06s | 21m 15s | 21m 36s | 39 of 85 |
  | U1, tower | 29m 46s | 31m 04s | 30m 52s | 90 of 100 |
  | U1, seven filaments, tower | 68m 56s | 69m 10s | 66m 26s | 41 of 43 |
  | Centauri Carbon, no tower | 42m 48s | 42m 51s | 42m 39s | 96 of 100 |
  | Centauri Carbon, tower | 57m 46s | 57m 46s | 57m 34s | 100 of 100 |

  The pairs that differ are of two kinds. The reference
  forgets what a slowed filament's travels take when it comes to the
  filament that asks for the next longer time, and slows that one too
  much: to 10 mm/s where 11 will do. And it lifts the U1's head 2 mm
  more than needed after a change made in place, which takes time that
  the layer's first filament is then not slowed for: 99 mm/s there, 92
  here.
- The Benchy's surfaces: 3445 mm of top surface against 3453 and
  3490 mm of internal bridge against 3480 (3867 and 3630 before the
  top surfaces were made the reference's, under Top surfaces on slopes
  above, which took 24 s off its time); what is left is its roof from
  layer 184 to 198, where bridges over infill fall on other layers;
  and on layer 212 a run of short open inner walls laid end to end in
  the reference and back and forth here (3 s).
- The parts of `mcbrim_test.3mf` are lettering whose walls are not the
  reference's, so its time is no measure of this.
- The time written in this engine's file for a Klipper printer is
  Klipper's plan of it (above, under Print time), which is longer than
  the reference's estimate of the same file: the Benchy is 39 m 41 s
  as the reference plans it and 40 m 50 s as Klipper does (the
  reference's file 38 m 43 s and 39 m 51 s), so its file says 40 m 50 s
  where the reference's says 38 m 43 s.
- A jerk of 0 in a Marlin printer's profile (nine of Volumic's, with every
  limit at 0) is one nobody told: the setting's default is taken (10 mm/s,
  2.5 for the extruder), not a stop at every corner. The reference times
  the lines of such a printer at full speed throughout (the Voron cube on a
  VS20MK2: 55 m there, 1 h 41 m here before, 1 h 5 m now).

### Loads, changes and the header's figures (2026-12-23)

The reference's own files, timed here, against the time it wrote in
them, and the files of this engine beside them. 20 mm cubes from the
shipped presets, one filament, the same on the second filament, and two
cubes in two filaments with a tower; "motion" is the two files under one
estimator:

| | reference, first / second filament | here, either | two filaments: reference / here | motion of the two |
| --- | --- | --- | --- | --- |
| A1 | 11m 15s / 11m 53s | 11m 41s / 11m 54s | 1h 24m 42s / 1h 25m 36s | -0.5 s |
| A1 mini | 10m 39s / 11m 22s | 11m 08s / 11m 24s | 1h 30m 41s / 1h 31m 43s | -0.5 s |
| X1 Carbon | 10m 38s / 11m 21s | 11m 09s / 11m 24s | 1h 24m 40s / 1h 25m 45s | -1.5 s |
| P1S | 9m 32s / 10m 15s | 10m 03s / 10m 17s | 1h 23m 33s / 1h 24m 39s | -1.4 s |
| H2D | 8m 35s / 9m 01s | 9m 01s / 9m 01s | 56m 51s / 57m 42s | -1.3 s |
| U1 | 3m 54s / 3m 55s | 3m 55s / 3m 55s | 18m 23s / 18m 27s | +3.5 s |

(The U1's are by the reference's estimator; its files say what Klipper's
plan takes.) So the machines do the same, and what differs is counting:

- The first filament picked is loaded, whichever it is, and that is no
  change (`process_T`, `first_selection`). Before, a print that started
  on any filament but the first counted a whole change here: 29 s too
  much on the A1, 34 on the A1 mini, 28 on the X1 and P1, 26 on the H2D,
  5 on the U1.
- Not as the reference: it starts out with filament 1 picked, so a print
  that starts on it is given no load, and its first change no unloading.
  The same A1 cube is 25 s longer on filament 2 than on filament 1 for
  that alone (the rest of the 38 s is the flush its start then has).
- Not as the reference: `M221 S`, with which the start G-code of the X1,
  P1 and A1 mini saves the soft endstops, is read there as a flow of 0 %,
  and the extruder has no limits from there on: 12 s of 11 minutes on a
  pressure advance pattern, 9 s of 85 minutes on the X1's two cubes.
- `; estimated first layer printing time` counts from the start of the
  file to the second layer, on every printer (Orca #17328); before, a
  Bambu Lab file had the time before the first layer there, and other
  files the layer alone. A sliced file's `first_layer_time` is the layer
  alone; before, on a Bambu Lab printer, it was the time before it. On
  the X1 Carbon and P1S the reference's note leaves out the 260 s of bed
  levelling (2m 50s of 7m 43s).
- A Bambu Studio project with values for Standard and High Flow nozzles
  is read there by the filament's number, so that filament 2 is flushed at
  filament 1's High Flow rate: 19 s over seven changes on an H2D.

What is left of the motion: walls slowed to cool are 1 to 6 % slower here
(above), and sparse infill is gone round in another order (1 to 2 s).

## Licence

AGPL-3.0, the same as EdgeSlicer, so algorithms may be ported from it.
`vendor/cpp_map` is another's work under MIT or Apache-2.0 and
`vendor/boostvoronoi` another's under the Boost Software License 1.0,
which this licence can take in; the texts are kept beside them.

The desktop app's translations (`apps/desktop/src/api/i18n/*.json`) are
made by `tools/make_translations.py` from the reference's catalogs
(`reference/EdgeSlicer/localization/i18n/<language>/*.po`), the work of
EdgeSlicer's, OrcaSlicer's, Bambu Studio's and PrusaSlicer's translators.
The catalogs carry no licence of their own: their headers say they are
"distributed under the same license as the PACKAGE package", which is
EdgeSlicer's AGPL-3.0 (`reference/EdgeSlicer/LICENSE.txt`), this
repository's own.
