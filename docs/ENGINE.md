# Status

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
and a fixed value the reference gives where Bambu Studio works it out
(`hold_chamber_temp_for_flat_print` false), listed in a note where the
start G-code uses it. Two it fixes too are worked out here, on purpose:
`max_print_z`, the top of the print (there 0, so the check for obstacles
under the bed, `G3811`, which the H2, P2S, X2D and H3C make for a print
of 145 mm or more, is never written), and `has_tpu_in_first_layer`,
whether a TPU is printed on the bed, which is then measured another way
(there false). `cooling_filter_enabled` is the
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
