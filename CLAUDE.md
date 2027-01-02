# CLAUDE.md

EdgeSlicerRS is a clean-slate Rust slicing engine for EdgeSlicer. Performance
is the goal; a Tauri + web UI comes second. See docs/LAYOUT.md for
the crates and docs/ENGINE.md for what is done. README.md is the page for
people who use the app: keep it short, put technical notes in `docs/`, and
add to its "What's New" or "Known Issues" when a change is one they notice.

## Commands

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo run --release -p edge-cli -- slice <model.stl|project.3mf> [--plate N] [--svg out.svg] [--gcode out.gcode]
cargo run --release -p edge-cli -- inspect <project.3mf>
cargo run --release -p edge-cli -- preset <vendor> <kind> <name> --profiles reference/EdgeSlicer/resources/profiles
(cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings)   # the desktop app, a workspace of its own
(cd apps/desktop && cargo run -- --serve 4710)                                 # its page in a browser, no window
```

Five test files (`edge-config/tests/reference_profiles.rs` and a
`tests/reference_projects.rs` in each of `edge-3mf`, `edge-perimeter`,
`edge-infill` and `edge-gcode`) run against everything in the
submodule; a new stage should add its own and keep all of them at zero failures.

On the Mac mini cargo comes from Homebrew rustup: `/opt/homebrew/opt/rustup/bin`.

`edge-parity <project.3mf> --reference <EdgeSlicer executable>` compares this
engine with the C++ slicer (or set `EDGE_REFERENCE_BIN`). The executable has
to be built from the commit `reference/EdgeSlicer` is pinned to; a working
checkout of the C++ slicer is often at another commit, so its build does not
do by itself.
`tools/make_fixture.py` writes small parts to compare on (supports, brim).
With `--random 100 --seed N` it slices the projects given over and over with
process settings changed at random and lists what differs (docs/COMPARING.md, "Random
settings"); `--settings a,b` keeps to the settings a change is about.
The tool gives the reference its own empty data directory and `--no-hub`, so
it does not touch the user's settings or a running hub. Before trusting a
difference, check the commit the executable was built from against the pin
(`git ls-tree HEAD reference/EdgeSlicer`), and read the pinned source when
they disagree. Run it after a change to a stage and say in the PR what moved.

## Rules

- `reference/EdgeSlicer` is a pinned submodule of the C++ slicer. Never edit
  it from here; C++ changes go through the EdgeSlicer repo. Bump the pin
  deliberately, in its own commit. The pin follows the C++ main, with at most
  one bump a day, to keep it steady. After a bump run
  `tools/make_defaults.py <EdgeSlicer executable>`, which rewrites the
  table of the reference's defaults in `edge-config`, and then
  `tools/make_settings_pages.py`, which rewrites the data the desktop
  app draws its process, filament and printer settings pages from, and
  `tools/make_ranges.py`, which rewrites the limits of every setting in
  `edge-config` (`reference_ranges.txt`), `tools/make_names.py`, which
  rewrites the names its choices may have (`reference_names.txt`), and
  `tools/make_placeholders.py`, which rewrites the placeholders "Edit Custom G-code" lists.
  Then run `tools/make_translations.py`, which rewrites the desktop
  app's table of each language (`apps/desktop/src/api/i18n/*.json`)
  from the reference's catalogs (`localization/i18n`), and run the
  desktop app's tests, whose wording test reads the reference's
  `Snapmaker_Orca.pot` and `apps/desktop/src/api/i18n/wording.txt`.
  Then run `tools/make_bambu_keys.py`, which rewrites the table "Export
  Bambu 3MF" translates settings with, and opening a Bambu Studio file
  back (`crates/edge-config/src/bambu/known.rs`, from the reference's
  `Format/BambuKnownKeys.cpp`, `BambuKeyAliases.cpp`, `BambuUiKeys.cpp`
  and `PrintConfig.cpp`). A setting only Bambu Studio has that a new pin
  brings fails a test of `bambu/missing.rs` until it is looked at. `--check` on it, `make_ranges.py`, `make_names.py`, `make_placeholders.py`,
  `make_settings_pages.py` and
  `make_translations.py` says whether their files are what the pin gives.
- The C++ application shows its strings through gettext, English
  included: its English catalog changes hundreds of them ("Advance" is
  shown as "Advanced"). In the desktop app a string that comes from the
  C++ is written as its message id, exactly as in the C++ source, and
  passed through the layer (`t()` in the page, `tr()` in the session);
  wording of the app's own is listed in `wording.txt`.
- The reference slicer defines correct output. Where this engine differs on
  purpose, say so in the code and in the PR.
- That does not extend to the reference's own mistakes. A workaround it
  carries for an obvious flaw or bug is not ported, unless the workaround
  is the only way the feature can be done at all; and an obvious bug is
  not copied to match it. Do what the code is plainly for, and say in the
  code and in the PR what was left out and what the reference does there.
- An error in the reference that porting turns up is also fixed where it
  is: open a fix PR on the C++ slicer (aceRage/EdgeSlicer) with the fix,
  a test and the check made, and name it in this repo's PR. Opening it
  needs no asking; merging it does.
- Output must be deterministic: same input gives byte-identical results at
  any thread count. Parity testing depends on it.
  The G-code's first line carries the time it was made; set
  `SOURCE_DATE_EPOCH` when comparing two runs.
- Only `edge-clip` may depend on the clipping library; every other crate
  goes through its API, so the library can be replaced in one place.
  The same holds for `edge-medial` and the Voronoi library.
  And for `edge-mesh`'s `boolean` module and the mesh boolean library
  (`manifold-rust`): everything else goes through `edge_mesh::boolean`.
- G-code is headed for a real printer. Anything a profile asks for that the
  engine cannot do yet (an unknown template variable, an unsupported
  setting) is an error or a listed note, never a silent default.
  A G-code file is written whole or not at all, and never with toolpaths
  off the bed.
- Engine crates stay UI-free and take no dependency on Tauri; the desktop
  app calls into them, through `edge-engine`. The pipeline lives there, not
  in the CLI: after changing it, check the CLI's output is still what it
  was.
- In `apps/desktop`, everything the page can ask for goes through
  `Session::call` in `src/api.rs` (or `Session::call_bytes` beside it, for
  the meshes and moves that are answered in bytes), which stays free of
  Tauri so the window and `--serve` share it and it can be tested without
  either. The page has no build step and loads nothing from the network.
- The desktop app's look is its own. What the C++ application offers
  (its controls, options, behaviour and wording) is what parity means;
  how it looks is not copied. Design for dark mode first, with light
  kept working; modern web styling, streamlined and spare, nearer the
  newer PrusaSlicer look than Bambu Studio's. Not a reason to restyle
  what is built, but new UI is made this way. The page's own code is
  preferred to a library; that is a preference, not a rule.
- The time in a file comes from `edge-time`, which reads the finished
  G-code back. Anything new the writer emits that takes time or changes
  how moves are planned (a wait, a limit, a macro) has to be read there
  too. `edge-parity` ends with the check on it: the reference's file,
  planned the reference's way, should come to the reference's own time.
- `unsafe` is denied workspace-wide. A crate that needs it opts in locally
  with the reason and a benchmark showing the gain.
- Tests also run on Windows: no hard-coded path separators or Unix-only APIs.
- Hosted CI builds the nightlies only (`.github/workflows/nightly.yml`); run
  tests and clippy locally and quote the counts in PRs. A folder of the
  reference's resources the app newly reads goes in `RESOURCES` of
  `tools/package.py`.
- Licence is AGPL-3.0, so porting from libslic3r is allowed; note the source
  file in a comment when you do.
