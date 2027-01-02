# Print time against the reference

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

## Loads, changes and the header's figures (2026-12-23)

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
