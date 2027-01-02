# Comparing with the reference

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

## Random settings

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

## Resin wells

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

## Fine detail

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

## Surfaces grown over what is beside them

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

## Denser sparse fill below tops, and lines that turn back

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

## Shells under leaning walls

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

## Regions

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

## Top surfaces on slopes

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

## Auto orient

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

## STEP files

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

## Writing STEP files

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

## Simplify and Repair/Remesh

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
