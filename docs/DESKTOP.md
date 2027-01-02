# The desktop app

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
- **Home**, where the app starts ("Default Page" in Preferences; a file it
  is opened with, or last time's projects, are shown on Prepare): the
  recent projects, each with the picture its file carries, and the last one
  with its printer, plates and filaments. Search, sort, show in folder, take
  off the list; a file that was moved can be found again. Its second page is
  the **Library**: the 3MF, STL, STEP, OBJ and AMF files of the folders
  picked there, with pictures, filters, search and sorting; a file's details
  show its plates, and it is opened or added to the current project. The
  folders are only read. What was found (`library/index.json`) and the
  pictures (`library/covers`, 256 MB at most) are in the app's own folder; a
  folder that cannot be reached shows the files last seen there. Its third
  page is the **Print History**: everything sent to a printer, by day, with
  a button for each printer, the sum of what is shown, search and sorting. A
  print whose G-code was kept opens in Preview again. Recent shows the last
  four of them beside the last project.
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
  its file held that would not be kept (section 15). The file has a
  picture of each plate, which other slicers and file managers show it
  by; only a plate that changed is drawn again, some 40 ms each. Each
  plate's "Print history", when, where and as what it was sent or written
  to a file, is kept in the project, and either application reads the
  other's.
- **What was sent** (`src/api/sent.rs`): a list of every print sent to a
  printer, from all projects, in the data folder: `sent/list.jsonl`, a
  line for each, with a small cover in `sent/covers`. Lines are only added,
  so several windows write at once; one this build cannot read stays as it
  is. The latest 100 prints are kept, or as many as "Prints to keep" says
  (Preferences > Printers & Network, "Unlimited" among them). With "Store G-Code Files" on (there too, off at first) a
  copy of the G-code is kept too, in `gcode_archive` in the data folder or a
  folder of the person's: the oldest copies go once there are more than
  "Maximum Retention". A print whose copy is there stays on the list. A send never waits for any of it and
  never fails by it. No address, serial number or code is written.
- **Preview**: going there slices the plate. The print in 3D, read back
  from its G-code as the C++ application's is: every line as wide and
  as high as it is laid, by line type, filament, speed, acceleration,
  jerk, layer height, line width, flow, the time its layer takes, fan
  speed, temperature or pressure advance, and by the speed and flow it
  really gets to between speeding up and slowing down, with the legend
  to hide and show features, travels, wipes, retractions, seams and
  filament changes and to say what time and filament each takes, drawn
  finely once the view stands still, without the rings that lines two or
  three pixels wide make of a curved surface; and to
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
  with shadows and darker creases unless Preferences say no (the
  reference has both off until asked for), and darkens the creases of a
  print in Preview. "Slice plate" or "Slice all", or by itself a while after each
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
  the Elegoo Centauri Carbon ("Elegoo Link"), and a Flashforge printer in
  LAN-only mode ("Flashforge": Creator 5 and 5 Pro, and by the same
  interface the Adventurer 5M, 5M Pro and AD5X; the sliced file with its
  options and the slot of each filament; the check code is kept as the
  other keys are; not tried on a real one yet), and a Creality K3, K2 or
  K1 ("CrealityPrint": no key; a K3 starts a file only once its own list
  names it; each filament's slot of the CFS, checked against the nozzles
  a K3 says it has; not tried on a real one yet);
  `crates/edge-devices/src/hosts/`, with a
  mock of each printer in the tests. Nothing is asked of a printer
  unless the person asks, and the network is searched only by "Search" in
  a Flashforge or Creality printer's connection. "Sync filaments from CFS"
  fills the project's filaments from a Creality printer's CFS.
  "Upload and Print" to a U1 reads what its four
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
  sent to it yet), a Flashforge Creator 5 or 5 Pro over the local interface
  it is sent to by (readings, the heat of each nozzle, the bed and the
  Pro's chamber, fans, speed, lamp, pause, stop and resume, "Plate
  cleared" after a print, its camera, its four slots and what they hold;
  no moves, since it has no command for them; not tried on a real one),
  a Creality K3, K2 or K1 by its WebSocket (readings, the CFS with its
  humidity, pause, stop and resume, bed heat, speed, lamp, "Go Home"; a
  K3's four nozzles, every printer's fans and the slots are looked at
  only, since how they are set is not known for certain; its camera only
  where it is a plain stream on port 8080, not WebRTC; not tried on a real
  one),
  PrusaLink (readings only). The Elegoo, Flashforge and Creality printers of a model stand in a list at the left, as
  Bambu's do. A Bambu printer with two extruders or a nozzle rack, or
  both (H2C), shows each nozzle, unit and spool holder. What a Bambu
  printer last reported can be taken for the project: its AMS slots as
  the filaments, its nozzles and rack as the project's (the sync buttons
  of "Filament Management" and "Printer"). Every command but the lamp's is
  asked first. Why one did nothing is said under the progress; a
  Flashforge printer answers "Success" to what it ignores too, and a
  Creality answers nothing, so their readings are looked at after each
  command.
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
