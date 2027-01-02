# UI parity with the C++ EdgeSlicer

What the C++ application offers in its main tabs and its project strip, what
this app had, and what it has now. It is the map later passes work from: the
C++ side is listed whole, including what is not built here.

The C++ source read is the pinned `reference/EdgeSlicer` (156e9591fe, the
merge of PR 920 "feat/multi-project-strip"). Paths are under
`src/slic3r/GUI/` unless they start with `libslic3r/`, `libvgcode/` or
`Utils/`. Strings in "quotes" are the C++ application's own English as
its source writes them (its message ids); the C++ shows them through its
catalog of the language chosen, English included, and so does this app
(section 16).

This app's `src/device`, `src/hosts`, `src/snapmaker`, `src/ultranet` and
`src/secrets.rs`, as the rows below name them, are in `crates/edge-devices`
since they became a library of their own.

The last column reads:

- **had** — the app did this before the pass.
- **added** — built in the pass that wrote the row (first pass: Prepare,
  Preview, Device, the project strip; second pass: the sidebar's printer
  block, "Sidebar: Printer" in section 2, and section 8; third pass: the 3D
  views, sections 9 to 11; fourth pass: the process pages, "Sidebar:
  Process" in section 2 and section 12; fifth pass: Prepare as an editor,
  section 13; sixth pass: the filament's and the printer's pages, section
  14; seventh pass: "Lay on face", "Mirror", "Split to objects" and
  "Split to parts", in section 13; eighth pass: saving projects, the
  "Files" rows of section 2, the strip's saving in section 5, and
  section 15; ninth pass: the parts of an object, "Parts" in section 13,
  and what a saved project holds of them in section 15; tenth pass: plates
  as plates, the "Plates" rows of section 2, "Plates" in section 13 and
  what a saved project holds of them in section 15; eleventh pass: the
  G-code window and what is set at layers, in sections 3, 10 and 15;
  twelfth pass: sending to printers, the print button's "Print", the
  Device tab with the printer's own page, in sections 2, 4, 7 and 8;
  thirteenth pass: the list of filaments, "Sidebar: Filament" in section 2,
  `filament_edit` in section 7, the undo history in section 13 and what
  a saved project holds of them in section 15; fourteenth pass: wording
  and languages, section 16, and the rows that point to it; fifteenth
  pass: the menu bar, section 17, recent projects, importing OBJ and
  exporting STL in section 2 "Files", and the keys of section 6;
  sixteenth pass: user presets, the preset rows of section 2, the calls of
  section 7, "User presets" in section 8, and the marks of sections 12
  and 14);
  seventeenth pass: the painting tools, "The painting tools" in section 13,
  with the rows of sections 2, 6, 7, 9, 11 and 15 that point to it);
  eighteenth pass: settings of an object, a part and a height range,
  "Sidebar: Process" in section 2, sections 7, 12 ("On an object, a part,
  a height range"), 13 (`scene_edit`, undo, "The object list", "Parts"),
  15 and 16);
  nineteenth pass: "Cut", in section 13 ("Cut"), with the rows of
  sections 2, 6, 7, 9, 15 and 17 that point to it;
  twentieth pass: the sliced file and "Export Generic 3MF", in
  section 2 ("Slice and export", "Files"), section 15 ("The sliced file")
  and section 17; and Preferences, section 18; setup pass: "Filament
  Selection", the Filament manager, "Create Printer/Nozzle", "Create
  Filament" and deleting a printer of one's own with its presets, in
  section 8, with the rows of sections 2, 7 and 9 that point to them.
  Checked in the browser at 1280 dark English and 900 light German,
  screenshots in `~/Dev/EdgeSlicerRS-shots/setup/`); device pass: a
  print on a U1 from the plate to its end (the toolhead map, the U1's
  print preferences, the printer's state in Device), Storage for every
  Octo/Klipper printer, and a Bambu Lab printer's ways out of the app
  ("Send to Bambu Connect", "Export Bambu 3MF", "Export && Open in Bambu
  Studio"), in sections 2, 4, 15 and 17; everything that talks to a
  printer checked against mock printers on 127.0.0.1 only, never a real
  one (screenshots in `~/Dev/EdgeSlicerRS-shots/device/`).
- **differs** — built, but on purpose not as the C++ does it; the cell says how.
- **not yet** — not built, with what it waits for. Nothing in this column is
  shown in the page as a control that does nothing.

  **The menu bar's exception.** The menu bar (section 17) holds every
  entry of the reference's menus, as the entry points the features will
  be reached by. An entry whose feature is not built is **shown, off**:
  it can never be chosen (nor its key used), its tooltip in the page's own
  bar says "not yet: " and what it waits for, and it is listed in section
  17. It is never on and doing nothing. Anywhere else the rule stands.

Parity here is of function: what can be done, with which options, and in
which words. It is not of looks. The app is designed dark mode first, with
light kept working, in a modern web style that is streamlined and spare,
nearer the newer PrusaSlicer look than Bambu Studio's. A row's "Here"
column says what is offered, never that it is styled as the C++ styles it.
How it is styled (the tokens, the controls, the dos and don'ts) is in
`ui/STYLE.md`, and the whole page follows it: the project strip, the tab
bar, the sidebar, Printer Selection, the stage and what lies over it in
Prepare and Preview, Device and the dialogs. The restyle changed no
control, wording, call or key; the sidebar's sections now stand in the
order Printer, Filament Management, Objects, Process (the object list was
after the process pages), with each section's title, and the Process
section's head, kept in sight as the sidebar scrolls.

Everything the page asks for goes through `Session::call` (`src/api.rs`), or
through its twin `Session::call_bytes` for what is answered in bytes. The
calls are listed in section 7.

## 1. The tab bar

| C++ | Where | Here |
| --- | --- | --- |
| A notebook along the top: Home (icon only), "Prepare", "Preview", "Showcase", "Device", "Stream", "Printers", "Project", "Calibration" (and "Layerling" when installed). Order fixed in `MainTabs::Position` | `MainFrame::init_tabpanel`, `MainFrame::update_layout`, `MainTabs.hpp` | **added**: Home (a house, no word), "Prepare", "Preview", "Device", with the C++ tab icons (`resources/images/tab_3d_active.svg`, `tab_preview_active.svg`, `tab_monitor_active.svg`), and "Printers" (section 4). **not yet**: Showcase, Project, Calibration; Stream waits for a later pass (the owner's decision of 2026-11-13, section 4) |
| Prepare, Preview and Showcase are one panel (the plater) added three times: the sidebar stays, the canvas changes | `MainFrame::update_layout` (`InsertPage` ×3), `MainTabs::hosts_plater` | **added**: Prepare and Preview share the sidebar and the stage |
| The page opened at startup is Home or Prepare ("Default Page" preference, `default_page` 0 or 1) | `GUI_App.cpp` l.1628, `Preferences.cpp` l.1995 | **added**: Home unless the preference says Prepare. **differs** (the owner's choice): Prepare all the same when the app is opened with a file, or last time's projects are open again or restored |
| Selecting Preview slices the plate by itself when it holds printable objects and has no valid result; a plate that is slicing is shown as it is; an empty plate shows an empty bed with no message | `Plater::priv::set_current_panel` → `do_reslice` (Plater.cpp l.18070) | **added**: the same, on going to Preview and on picking another plate there. A plate whose slice failed is not sliced again by itself; its error is shown |
| The slice button always ends in Preview, cancelled or not | `Plater::priv::on_action_slice_plate` l.19328, `on_action_slice_all` l.19361 | **added** |
| Tab on the canvas switches between Prepare and Preview | `GLCanvas3D::on_key` l.5729 (`EVT_GLCANVAS_TAB`), KBShortcutsDialog "Switch between Prepare/Preview" | **added**: while the stage has the keys (it was clicked); elsewhere Tab moves focus as usual. So with Shift+Tab, "Collapse/Expand the sidebar"; a button at the stage's edge brings it back too. Ctrl+Tab and Ctrl+Shift+Tab ("Switch table page") go round Prepare, Preview and Device, with Control on a Mac too; a browser keeps them for its own tabs |
| Leaving Prepare disables undo and redo in the title bar | `init_tabpanel` page-changed handler | **added**: undo and redo are Prepare's (section 13); in Preview and Device their buttons are not shown and their keys do nothing |
| In a G-code-only or exported-file session Prepare is refused with a warning | `MainFrame::preview_only_hint` | **added**: the question, "Yes" closing the file for a new project (section 3, "A G-code file") |
| Entering and leaving Device tells the device web view "active" / "inactive"; entering Home refreshes it | `init_tabpanel` page-changed handler | **added** for Home: its list and its files are asked about anew. **differs**: the printer's page is a frame (section 4) that is first pointed at the printer when Device is looked at, and then left as it is; there is nothing to tell it |
| Right of the tabs: the slice button with its menu, and the print button with its menu | `MainFrame::create_side_tools` l.2482 | **added**: see section 2, "Slice and export" |
| The menu bar: on macOS the system's, at the top of the screen; on Windows and Linux a dropdown in the custom title bar ("File", "Edit", "View", "Preferences", "Help", calibration's menu) | `init_menubar_as_editor` l.3385, `BBLTopbar` | **added** (fifteenth pass): the system's own in the window, on every system; in a browser (`--serve`) a slim bar of the page's over the strip and the tab bar. Section 17 |
| Ctrl+1..4 for Home, Prepare, Preview, Device | `MainTabs::tab_for_field_shortcut` (no longer bound in the C++ either) | not built, as in the C++ |
| What each tab keeps: the project's own view (Prepare or Preview) is remembered per project; Home, Device and the rest are the window's | `ProjectSlot::main_tab`, `ProjectStrip::after_switch` | **added**: `tab` is kept with each project in the session; Home and Device are the window's |

### Home

The C++ shows a web page there (`GUI/HomePanel.cpp`, `resources/web/home/home.js`) with a column of sections. Here the
page is the app's own (`ui/home.js`, `ui/home.css`, `src/api/home.rs`; for the Library `ui/library.js`, `ui/library.css`,
`src/api/library.rs` and `crates/edge-library`; for Print History `ui/history.js`, `ui/history.css` and `src/api/sent.rs`)
and the sections are a row of words: "Recent", "Library" and "Print History". The one last shown is kept.

| C++ | Where | Here |
|---|---|---|
| "Recent": a card for each recent project: the cover from the 3MF, name, folder, the file's date; the latest first | `HomePanel.cpp` `send_recent` l.769, `home.js` `renderRecent` l.248 | **added**; when it was last opened or saved (this app's own `recent_opened`) in place of the file's date, which a list without it still shows; the cover without the room round it |
| The list asks each file for its date on the main thread | `MainFrame::get_recent_projects` l.5714 | **differs**: on threads of their own, for the cards near the screen; a drive that does not answer holds up nothing |
| "File is missing" on the card; opening it says "The project is no longer available." and takes it off the list | `home.js`, `MainFrame::open_recent_project` l.5777 | **differs**: the card says so too, with "Find..." (the entry goes by the file picked from now on, in its place) and "Remove" |
| Open, Show in folder, Remove from list | `home.js` l.224 | **added**, from a right click, the three dots or the menu key |
| Search in name and folder; "Newest first", "Oldest first", "Name" | `home.js` l.80, l.252 | **added**: "Last opened", "Oldest first", "Name"; the order is kept |
| New Project, Open Project | `home.js` | **added**, in the same row |
| | | **new**: "Last project", a large card: the cover, the printer and its nozzles, the process, plates, objects, filaments, and the other plates' pictures |
| "Library": every 3MF, STL, STEP, OBJ and AMF in the folders picked, with its cover, title, folder, "Sliced", number of plates | `HomePanel.cpp` `library_*` l.1004, `LibraryIndex.cpp`, `home.js` l.510 | **added**; designer, tags, size and date stand in the details of the file picked, not on each card. No folder is there until one is added, as in the C++ |
| A click opens; "Details" in the menu | `home.js` `libraryCard` | **differs** (the owner's choice): a click picks and shows the details at the right, a double click or Enter opens |
| Details: a picture of each plate, designer, size, date, folder, license | `openLibDetail` | **added** |
| Open, Add to current project, Show in folder, Hide from Library, "Show them again" | `libActions`, `library_open` l.1164 | **added**; a mesh is put on the plate, as in the C++ |
| Folders: add, remove, "Include subfolders", Category, Vendor, License | `library_add_folder` l.1215 | **added**, in a dialog |
| Filters by category, vendor, license, designer, type, folder and when added, with counts; "More filters", "Clear filters" | `libGroups`, `renderLibraryFilters` | **added**, in a column at the left in place of rows over the cards |
| "Newest first", "Oldest first", "Recently added", "Name", "Largest first"; search also in the names of plates | `renderLibrary` | **added**; the order is kept. **differs**: each word of the search is looked for, in any order |
| A scan when the Library is shown and the last is older than two minutes; "Scanning..." with the number of files | `library_refresh` l.1041 | **added**; also the number of files read |
| A folder that cannot be reached shows the files of the last scan | `LibraryIndex.cpp` `scan` | **added**: "Offline". **differs**: a folder read only in part keeps the files of the rest too and says so, the limit of 100,000 files is said, links are not followed, and a drive that hangs is given up after 30 s |
| Covers are copied from each 3MF and drawn for each mesh during the scan | `scan`, `MeshThumbnail.cpp` | **differs**: made when a card comes near the screen, two at a time, and kept up to 256 MB; the first scan does not wait for them |
| Print History: what it shows (GcodeArchive.cpp `archive`, `enforce_retention`) | each upload's file, details and preview, once "Store G-Code Files" is on | **added**, the list and the copies (`sent.rs`), and the page below. Every send that went through puts one entry on a list in the data folder (`sent/list.jsonl`, `sent/covers`): project and its file, plates, printer and its model, the way, what was done, time, weight, filament colours, a small cover drawn by the page (`covers`). `sent_list`, `sent_open`, `sent_project`, `sent_cover` and `sent_delete` read it and take an entry off, by its id alone. A copy of the G-code only with "Store G-Code Files". **differs**: the list is kept with the copies off too (the reference then records nothing); the limit deletes the oldest copies and leaves their entries; a copy whose length changed is the person's and is neither counted nor deleted; an address, serial number or access code is never written, where the reference writes the printer's id; "Uploaded only" and "Sent and started" in place of "Uploaded" and "Printed". A file of several plates is one entry. Sends from a phone are not on it |
| Print History: the page (home.js `renderHistory`) | cards, a button for each printer with its count, a search, three orders; "Open in preview", "Open source project", "Show in folder", "Delete" | **added** (`history.js`), with the same choices in a row's menu. **new**: a table by day, and the sum of what is shown (the slicer's estimates). "Delete" asks first. Only the rows near the screen are made. **differs**: a print without a copy stays and says "No copy of the G-code"; with the copies off one line says where they are turned on. **not yet**: sending a copy again |
| | | **new**: "Last prints" on Recent, the last four beside the last project, in a window over 1100 px; left out while there are none |
| Vendors, Vaults, Models, Plugins | the column of sections | left out (the owner's choice) |
| Enter and Space open a card | `home.js` l.223 | **added**; also `/` or Ctrl+F (Cmd+F) for the search, Escape to end it, the arrows, Home and End over the cards, Delete to take one off the list |

## 2. Prepare

### Sidebar: Printer

Read from `Sidebar::Sidebar` and `Sidebar::update_all_preset_comboboxes` in
Plater.cpp, `PlaterPresetComboBox` in PresetComboBoxes.cpp, `Tab::select_preset`
in Tab.cpp, and `PresetBundle.cpp` / `Preset.cpp` / `AppConfig.cpp` under
`libslic3r/`. How printers are added and removed, and what is kept between
runs, is section 8.

| C++ | Where | Here |
| --- | --- | --- |
| Section "Printer", folded and unfolded by its title bar (chevron, printer icon, "Printer"; "Click to collapse / expand") | `Sidebar::Sidebar` l.2385–2403, l.2614 | **had** |
| The sidebar (Printer, Filament, Objects, Process) has a width of the window's choosing; it cannot be dragged wider or narrower | `Sidebar::Sidebar`, `ParamsPanel` | **differs** (the owner's choice): its right edge is dragged (or given the keys: Left, Right, Home, End; Enter or a double-click for the usual width) from 300 to 640 px, never leaving the stage less than 420 px; the stage follows it as it is dragged, and the width is kept between runs in `settings.json` (`layout_set`, section 8). `ui/STYLE.md`, "The sidebar's edge" |
| Title bar, right: the gear "settings", which opens Printer Selection (`run_wizard(RR_USER, SP_PRINTERS)`) | l.2588–2591 | **added**: the gear, with the same tooltip |
| Title bar, right: "Synchronize nozzle information" (a U1 or a Bambu printer only): reads the nozzles of the connected printer; "Printer not connected. Please go to the home page or the device page to connect the printer.", "Set Nozzle Diameter", "Nozzle settings synchronized successfully" | l.2406–2577, l.4668, `sync_nozzle_sizes_from_bambu_printer` | **added** (`nozzles/sync.rs`), one step of the history: a Bambu Lab printer's extruders, their sizes and flows, and its rack's nozzles; a U1's toolheads, asked over its Moonraker (`extruder<N>`, else `machine/system_info`): one size, or a mix the model has a preset for, picks that preset, any other mix asks for the preset's size and sets each toolhead's over it. **differs**: each U1 toolhead's flow is taken too; a preset with changes or of the person's own stays, with the sizes over it; a U1 that does not answer is said to |
| The printer row: a framed panel (green frame on hover), a 48 px picture of the printer, the preset list; a click anywhere on it opens the list | l.2637–2705 | **added**: the picture, the model's name and the build volume as the head of one card for the printer; a click anywhere on it opens the list |
| The picture: `<printer_model>_cover.png` from the vendor's profiles folder (Snapmaker's from `resources/images` by the preset's name), "printer_placeholder" when there is none | `Sidebar::update_printer_thumbnail` l.12170 | **added**: the cover from the profiles folder for every vendor (`printer_cover`), a grey box when there is none. A project on its own settings shows its printer's picture when that model is among those added |
| The list holds every visible printer preset, in groups with these titles, in this order: "Project-inside presets", "User presets", "System presets". Each group is in order of name (`std::map`: by code unit, capitals first). A system printer is listed once for each `printer_model`, under the model's name, whatever its nozzles | `PlaterPresetComboBox::update`, PresetComboBoxes.cpp l.1528–1749 | **added**: one list (`printers`), the same groups, titles and order; "System presets" has a row for each model added, by model name. Before: "Vendor" and "Printer", listing every preset of every vendor. **added** (sixteenth pass): "User presets", the person's printer presets (section 8, "User presets") whose system printer is of a model added, each by its name with the model's picture; picked, the project goes on it (`printer_select` with `machine`). The group is left out while it is empty, as in the C++ |
| "Project-inside presets": the presets a project file carries that are not the vendor's own | l.1656–1663, l.1722–1730 | **differs**: the row is the printer the project was saved with (`printer_settings_id`) and stands for the project's own settings as a whole, which is how this engine slices a project its presets cannot say all of. One opened, restored after a crash or reopened at the start stands on the presets it was saved with, what was changed in them set over them and marked, wherever those are known and a slice gets the very same settings from them (`src/api/printers/standing.rs`, PresetBundle.cpp `load_config_file_config`); picking a printer preset for one on its own settings takes its process changes along, the same printer's too. It replaces the first pass's "Sliced with: the project's own settings / presets chosen here". Picking it goes back to those settings, the project's own bed type among them; picking a row of "System presets" slices with presets. **added** (setup pass 4): the project's printer presets kept inside it are listed in the group after that row, each by its name (section 8) |
| A preset is listed only if visible; a system printer is visible only when its vendor, model and nozzle are among the printers added (`AppConfig` "models"); with one nozzle of a model added, all of them are | `Preset::set_visible_from_appconfig` Preset.cpp l.1060, `PresetBundle::load_installed_printers` l.2127, `install_missing_variants_for_enabled_models` l.2100 | **added** (section 8). A printer a project is on that is not among those added is listed while it is in force, as the C++ makes a preset visible when it is selected (Plater.cpp l.18619) |
| The row shown as selected; the list's tooltip is the preset's own name; a modified preset has "* " before its name; typing filters the list | l.1595–1599, l.1769–1778, `Preset::label` Preset.cpp l.899 | **added**: the selection and the tooltip. **added** (sixteenth pass): "* " before the preset in force while something is set over it (the `*` message id and a space, as GUI_App.cpp l.8490 sets the suffix), in the printer list, each filament's and the process's. Typing jumps to a row, as a list of the system's does. The list is the page's own (`listbox` in `app.js`), so that it can show the groups, each printer's picture and the entry at its foot; its keys are those of a system list (arrows, Home, End, typing, Enter, Escape) |
| Two vendors with a model of the same name are one row (the group is keyed by name) | l.1636–1641 | **differs**: a row each, the vendor in the row's tooltip. One row that picks whichever preset comes first is not what a list of printers is for |
| Picking a model: the preset of that model for the nozzle the project is on, else for 0.4, else the first by name; when the model changes, the nozzles last used on its rack | `Plater::priv::on_select_preset` l.18536–18648, `PresetBundle::get_similar_printer_preset` l.3141, `printer_preset_for_remembered_nozzles` l.4047 | **added** (`printer_select`). The nozzles set on a printer, its rack among them, are there again when it is chosen again |
| At the foot of the list: "Select/Remove printers (system presets)" opens Printer Selection; "Create printer" opens "Create Printer/Nozzle". Picked, they leave the list on the printer it was on | l.1751–1762, `OnSelect` l.1188–1222, Plater.cpp l.18547 | **added**: "Select/Remove printers (system presets)". **added** (setup pass): "Create printer" (section 8, "Creating and deleting printers, creating filaments") |
| In the list's own row: the edit icon (opens the printer's settings), "Connect to printer" (opens "Devices"), "The machine has been connected and is currently in working mode" | Plater.cpp l.2659–2686, PresetComboBoxes.cpp l.1907–1985 | **added**: the edit icon at the right of the printer card's head, "Click to edit preset", opens the printer's pages (section 14). **not yet**: "Connect to printer" and the working-mode mark, which need a printer connection (section 4) |
| Leaving a printer, filament or process preset with unsaved changes: where the changes can go over the preset picked (a process; a filament of the same `filament_type`) the pinned reference carries them over without asking ("Ultra: don't nag") and says "Kept %1% modified process settings from \"%2%\" (revertable)." (or filament); a printer (`no_transfer`) or a filament of another type asks: "Transfer or discard changes", "You have changed some settings of preset \"%1%\"." with "\nYou can save or discard the preset values you have modified.", the list of the options changed with "Old Value" and "New Value" by page and group, "Discard", "Save" (the save dialog, then the new preset) and the close box. Nothing shown is changed: nothing asked | `Tab::select_preset` Tab.cpp l.9009–9105, `may_discard_current_dirty_preset` l.9441–9527, UnsavedChangesDialog.cpp l.808–1100 (`ShowModal` l.826–862) | **added** (sixteenth pass; `preset_changes`, `ui/presets.js`). **changed** (presets pass): `preset_changes` with `to` answers whether the changes are carried (`transfer`) and the sentence (`note`); carried, nothing is asked and the sentence is in the status line; else the dialog has "Discard", "Save" and "Cancel" (the close box), no "Transfer". Before: the dialog was asked every time, with "Transfer". A layer height set by hand is not carried to another process nor counted (NozzleProcess.cpp `process_switch_carries_option`, l.1734). For each of the three lists, a filament's for its own slot. "Remember my choice." is not there, as in the reference (its tick is shown only with `REMEMBER_CHOISE`; a preset switch passes `TRANSFER | SAVE`, UnsavedChangesDialog.hpp l.327). **differs**: the reference's process switch also checks the filament against the new process (`is_compatible_with_print`), which nothing here limits. Closing a project or the window asks nothing of presets, as in the reference (MainFrame.cpp l.594–600, "never prompt about modified presets on exit"; each project of the strip keeps its own edits, as here): closing asks only to save the project (section 5) |
| **Another printer, the process**: the one its settings first came from, or the one the project was last on with that printer, where they fit; else the one last used with that printer ("Remember printer configuration", on unless turned off); else the one of the same name (alias: the name up to "@") cut for it; else the printer's `default_print_profile`; else the first that fits | `PresetBundle::update_selections` l.2432, `update_compatible` l.7171 (`PreferedPrintProfileMatch` l.7213), Tab.cpp l.9196–9306 | **added** (`printer_select`), in that order, a process that still fits staying before the search by name. **not yet**: the profile remembered for each layer height, the preference itself |
| **Another printer, the process settings** go along: all that the process the project was on says and what was set over it, set over the new one: "Kept %1% process settings from "%2%" (revertable)."; each stays marked as changed and can be reverted. The printer's own (its prime tower, idle tools, firmware) stay the new preset's, so do accelerations and travel on another model, and "Line widths and layer heights follow the new nozzle size." Never a combination the page would rewrite; what was held back for that is tried again on the next printer. Back on a printer the process came from, the project is on that process again | `carry_print_settings`, `capture_print_settings_carry`, `select_print_carry_target`, `apply_print_settings_carry` PresetBundle.cpp l.7421–7900, Tab.cpp l.10696 | **added** (`edge_config::carry`, `src/api/printers/taken.rs`), each given back with its own reset or all with the reset in the Process title bar |
| **Another printer or nozzle size, the filaments** it has no preset for | `PresetBundle::update_compatible` | **added**, and said where the reference is silent: "Filament %1% now uses "%2%": there is no "%3%" for %4%."; the filament comes back when a printer that has it is chosen again, unless another was picked meanwhile |
| **Another printer, the filaments**: each one that fits stays; one that does not is replaced by the one of the same name cut for the new printer, else by one of the same `filament_type`, the printer's `default_filament_profile` before others. The filaments last used with the printer are read back and then put aside again for the project's (Tab.cpp l.9251) | `update_compatible` l.7275–7357, Tab.cpp l.9235–9306 | **added**, the same rule for each slot (`Shelf::filament_type` gives the material). A slot with nothing in it yet, as in a new project, takes what was last used in it with that printer, else the printer's usual. **differs**: every slot's usual filament is the printer's first `default_filament_profile`, the engine handing out one |
| **Another printer, the number of filaments**: the larger of the printer's nozzles and the project's filaments; it never shrinks | `TabPrinter::extruders_count_changed` Tab.cpp l.7355, l.3005 | **added** (`src/api/printers.rs` `put_on`, `src/api/filaments.rs` `filament_for_each_nozzle`): a printer with another number of nozzles than the one before (and whose filaments do not share a nozzle, `single_extruder_multi_material` off: U1, J1, H2D, XL) gives each nozzle its filament, the last one's preset in the next colours; none is taken away, and another nozzle size of the same printer leaves the list alone. A project starts with as many as the printer was left with (`load_selections`), with their colours and flushing volumes; on a printer never used before with one for each nozzle. **differs**: what is flushed to and from the new ones is worked out from their colours, as for "Add one filament", where the C++ leaves 280 mm³ each way; a switch that adds filaments is one step of the history ("Add one filament"), where the C++ takes no snapshot |
| **Another printer, the bed**: the plate takes the printer's bed and height, objects are moved to keep their place on it, every plate's slice is dropped | Plater.cpp `on_config_change` l.29200, `set_bed_shape` l.22227; PartPlate.cpp `reset_size`, `set_pos_and_size` | **added**: the bed and height (`plate_view`), fitted to the stage anew; the slices are dropped (**had**); every copy keeps its place about the middle of its plate (`crates/edge-engine/src/other_bed.rs`), and one beside the plates its place there. Undo then brings back a layout on the bed there is. **differs**: by the beds' middles, where the reference moves by half of what the bed grew in whole millimetres, which is not the middle of a delta printer's bed; what then stands off its plate stays that plate's and is said to, where the reference gives it to the plate it comes to lie on |
| "Bed type", a label that opens the wiki page on bed types, and a list: the six plates ("Smooth Cool Plate", "Engineering Plate", "Smooth High Temp Plate", "Textured PEI Plate", "Textured Cool Plate", "Cool Plate (SuperTack)"); a Snapmaker U1's own four ("Textured PEI Plate", "Smooth PEI Plate", "Graphic Effect Plate", "Cool Plate"); or a U1's seven with `support_multi_bed_types` | l.2725–2786, `update_all_preset_comboboxes` l.4464–4487, `libslic3r/PrintConfig.cpp` l.1284–1327 | **had**: the same lists and labels (`settled`, `bed_types`). **added**: "Graphic Effect Plate" (the engine reads its `graphic_effect_plate_temp`). **not yet**: the link (the page loads nothing from the network) |
| The list is enabled for a Bambu printer, a U1, or `support_multi_bed_types`. Any other printer is on its own default, shown greyed | l.4503, l.4555–4559 | **had** the rule. **added**: such a printer is put on its default when it is selected |
| A printer's default bed type: the preset's `default_bed_type`, by name or number; else by model: Cool Plate for `BL-P001`, `BL-P002`, `C13`, Textured PEI Plate for `SM_U1`, else High Temp Plate | `Preset::get_default_bed_type` Preset.cpp l.1168 | **added**: the model's own file is read for `default_bed_type` too, after the preset, as the C++ does for Bambu machines since aceRage/EdgeSlicer#949 (before it, never, so its Bambu printers started on the High Temp Plate). **differs**: here for every vendor's model; the C++ leaves the key unread in the twenty model files of other vendors that carry it |
| The bed type is remembered for each printer preset, by its name (`orca_presets[].curr_bed_type` in the app's config, and once more under `app`): saved when it is picked and whenever the selection is written; read when a printer is selected, unless a project is being loaded, whose own bed type then holds. The first time a printer is used its default is saved at once | l.4508–4554, `on_select_bed_type` l.18515, `PresetBundle::export_selections` l.2718, `load_selections` l.2566 | **added**: kept for each printer preset in the app's settings (section 8), read back when the printer is selected, in this run or a later one; a project opened with its own settings keeps its own. Before: not remembered. **differs**: kept by name ("Cool Plate"), not by the number of the C++ list; no second copy under `app`, which the C++ keeps for what reads it elsewhere; a default is not written until the printer is selected by hand |
| A bed type remembered for a U1 that is not one of its four is brought to one of them: Cool Plate for the SuperTack, Textured PEI Plate for the rest | l.4531–4537 | **added**. For any other printer a remembered plate that is not in its list gives the printer's default, as the C++ does since aceRage/EdgeSlicer#949 (before it, it showed the first row and sliced with the plate that is not listed) |
| Picking a bed type marks the project modified and drops the slices of the plates without one of their own | `Plater::priv::on_select_bed_type` l.18465 | **had** (`project_set`): every slice is dropped, a plate having no bed type of its own here |
| A bed type for one plate ("Same as Global Plate Type" and the printer's plates), reset with a notice when another printer does not take it ("Plate bed types reset") | `PartPlate::get_bed_type` PartPlate.cpp l.196, PlateSettingsDialog.cpp l.394, `Plater::normalize_bed_types` l.21433 | **added** (tenth pass): "Bed type" in "Plate Settings" (section 13, "Plates"), its bed temperatures and `curr_bed_type` the plate's in its slice. Another printer takes away what it does not take (PlateBedTypes.cpp: any type on a Bambu printer or one with `support_multi_bed_types`, a U1's own four on a U1, none on the rest), with the reference's box and words. **differs**: the reset is a step of the undo history ("Plate bed types reset"); the reference takes no snapshot for it |
| Nozzles. One nozzle: "Nozzle" with "Diameter", a list of the sizes the model has presets for ("0.4mm"), which picks the preset; off with fewer than two. Two: "Left Nozzle" / "Right Nozzle". "Flow": "Standard" / "High Flow". "Rack": "Edit" / "Add", "Sync" | `update_nozzle_settings` l.11606–11959 | **added**: "Nozzle", "Diameter" with the sizes of the model's presets, picking among them (`printer_select` with `variant`); off with fewer than two, and for a project's own printer. Before: the size as text. "Flow" (`nozzle_set` with `flow`; two and more have it on their tiles): off where the printer takes Standard nozzles only. A printer with a rack (H2C, H3C, P3C) has a tile for each of its places instead of "Flow" and "Rack" (next row), as the reference's strip replaces those; "Settings ›" beside the title opens "Extruder settings", where a rack's places are set at once, each a size and a flow, "Empty" among the sizes (ExtruderSettingsDialog.cpp). Where a change takes a size, a flow or a slot from under a filament, it asks first. Saved with the project and kept with the printer. The size a printer of one extruder (H3C, P3C) prints with is its preset's, so a rack without a nozzle of it is refused, saying "Diameter" changes that. A place for 2.85 mm filament (the H3C's eighth) is "TPU285"; the H3C with 0.2 mm nozzles offers it only once its rack has one, where the reference looks at all the model's presets. |
| Several nozzles that may differ (a U1's T1 to T4, a Bambu H2D's L and R): "Nozzles", a tile for each with its size and flow ("0.4", "Std"), "Settings ›"; a tile's menu sets that tool's size in the project and the printer preset stays | l.5720–5819, `Widgets/NozzleStrip.cpp` l.336, `libslic3r/NozzleStripModel.cpp` | **added** (`settled`'s `nozzles`, `nozzle_set`; src/api/nozzles.rs): "Nozzles", a tile for each with its size and flow and a dot for each filament that prints from it; its menu sets the size (0.2 to 0.8 and those of the model's presets) and "Standard" or "High Flow", in the project; the preset stays, and a size of the project's own is in the accent colour. All of one size the model has a preset for picks that preset (Plater.cpp `follow_nozzle_sizes_with_printer_variant`). Kept with the printer. The engine prints each nozzle of another size with a process of its size and each filament at its nozzle's flow. **differs**: "Diameter" is there for these printers too and picks the model's preset for that size, all tools alike; on a U1 whose nozzles differ in flow each filament prints at its nozzle's, where the C++ prints all at Standard flow unless mapped in its grouping dialog; the plate's process is not replaced by one for the finest nozzle: a layer too high for a nozzle is refused when slicing. "Extruder settings…" on the printer's "Extruder" pages sets all of them at once (section 12). A rack has a tile for each place it can hold, "R1" to "R6", "1" to "9" (`placeTile` in printers.js, NozzleStripModel.cpp): its size and flow ("HF", "TPU285"), a dashed one where it is empty; the menu sets either, or "Empty slot", which closes up the places after it; every tile's menu ends with "Extruder settings…" and, on a Bambu printer, "Sync from printer". The extruder's own flow is that of the first nozzle of its size (`nozzle_strip_edit_set_rack`). **differs**: a filament's dot is on a place only where it is known before slicing that it prints there (set to the slot, or the only place of its size and flow); the reference shows all it will share out on the first place that fits. **differs**: a nozzle the printer reports of a kind its presets have no values for (an H2C's TPU High Flow) is taken into the rack and no filament is grouped onto it; the reference prints from it at Standard values. **not yet**: the note on a tile whose size no process fits, which is said under "Process per nozzle" |
| — | — | The build volume ("270 × 270 × 270 mm") is this app's own line (**had**), now under the printer's name |

### Sidebar: Filament

| C++ | Where | Here |
| --- | --- | --- |
| Section "Filament Management" ("Pellet Configuration" for pellet printers), sub-title "Filaments" | l.2882, l.3515, l.4450 | **added** |
| One row for each filament of the project: a numbered colour swatch ("Click to select filament color"), the filament preset list, the tool badge, the row menu ("Edit", "Delete", "Merge with", "Print on nozzle", "Rack slot"…) | `init_filament_combo` l.4135, `GUI_Factories.cpp::create_filament_action_menu` l.2600 | **added**: a row for each filament the project has: as many as its settings describe, at least the highest anything prints in (`Model::filament_count`; before: up to the highest the file printed in), its number on its colour, its preset list (with the project's own settings, the saved names). The row's edit icon ("Click to edit preset", sixth pass). **added** (thirteenth pass): the swatch is a button, "Click to select filament color", opening a picker of the page's own (the reference's palette with white, greys and black, a square of saturation and brightness over a strip of hue, the colour typed; OK / Cancel); the row menu on the right button or the menu key: "Edit", "Delete" ("Delete this filament", off with one filament), "Merge with" (the other filaments, each by its preset's name and colour). **differs**: the reference's colour dialog also takes several colours to a filament, their make-up and a filament library's colours; one colour here. "Print on nozzle" on a toolchanger (T1 to T4 with their sizes, its own marked) and "Print on" (Auto, Left, Right) on a printer with two nozzles (`filament_edit` `nozzle`), undone like any edit; the nozzle tiles show who is where. **differs**: with some filaments on a side and some on "Auto" the reference freezes the latter where the last grouping had them; here they are shared out anew at each slice. A side whose rack holds several sizes has each under "Print on" with its slots ("Right 0.6 (slots 5, 6)", "slot 5"); with two sizes of one rack in a plate slicing is refused, as the printer refuses to change between them, where the reference warns. **not yet**: the tool badge, the same for a printer with one extruder (H3C) One extruder with a rack has "Print on" with "Auto", the sizes when there are several, and each slot (`append_filament_rack_menu`). With every filament of a plate on one other size, the plate prints with the process for that size; two sizes on a plate are refused, where the reference slices them as experimental. A filament that would print from a nozzle it does not fit (1.75 mm on the TPU285 place) is refused by the slice; the reference looks only whether the rack has one that fits (`validate_tpu285_nozzles`). |
| "Add one filament" (at most 64, `MAXIMUM_FILAMENT_NUMBER`), "Remove last filament" (shown with more than one) | l.3508–3600, `Sidebar::add_filament`, `delete_filament` l.10223 | **added**, in the list's head, the same words (`filament_edit` `add`, `remove_last`). The new filament is the last one again: its preset (`filament_presets.back()`), what is set over it, and with the project's own settings all its values; its colour the next of the reference's sixteen (`get_next_color_for_filament`, one counter for the window as the reference's is static); what is flushed to and from it worked out from the colours (below). Nothing is asked, as in the reference (it asks only about mixed filaments, which are not read here). A printer with fewer tools takes a fifth filament as the reference does: `T4` is written, with the engine's warning |
| "Delete" of any filament; "Merge with" | `Sidebar::delete_filament` with an index, `change_filament` l.10069, `Plater::on_filaments_delete` l.28076, `PartPlate::on_filament_deleted` l.6798, MixedFilamentConfigRemap.hpp | **added** (`delete`, `merge`): the filaments after it are numbered one less wherever they are named: a part's and an object's filament, the colours painted on (`paint_color`, the triangles' codes rewritten), an object's, a part's and a height range's feature filaments (`wall_filament`, `support_filament`…), the project's own process settings that name one, a plate's first-layer and later-layers orders (the filament taken out of them) and its `filament_maps` entry, a filament change at a layer (one to it taken out; merged, to the filament merged into). What was in it prints in its object's filament (a part), filament 1 (an object), unpainted (a colour); merged, in the filament merged into. Its flushing volumes go with it. The flushing volumes are taken out by row and column, and a filament change merged goes to the right filament, as in the reference since aceRage/EdgeSlicer#983 (before it, see "Errors found in the C++"). **differs**: a range of later layers whose order is left empty is taken away, where the reference keeps it empty and its dialog then refuses it. A feature filament set by hand over a process preset, or named by the preset itself, is numbered anew too (the project then holds it as set over the preset). **differs**: a filament that is in use is not taken away without asking: a box ("Delete filament 3?", OK, Cancel) says where it is used now (objects, parts, modifiers and height ranges by name, painted objects, process and object settings, filament changes at layers) and what each prints with afterwards; more than five of a line are cut with "and 2 more". The reference asks only where a mixed filament is made with it (`Sidebar::delete_filament`). "Merge with" does not ask, as the person names the filament there. **differs**: the whole of it is one Undo step here; the reference takes no snapshot |
| "Apply All" with "Filament preset to apply to all filaments", "Set all filaments to the selected preset" | l.3624 | **added** while presets are chosen here (a project on its own settings has none to choose), its list starting at filament 1's preset. **differs** (the owner's choice): it stands above the list of filaments, between the list's head and its first row, where the reference has it under the list; behaviour, undo step and words are the reference's. **differs**: on a printer whose heads carry nozzles of different sizes the reference lists families and gives each slot the variant for its nozzle; the engine has one nozzle size for all tools, so the plain list is offered |
| Each filament's preset list in the reference's groups ("User presets", then "System presets"), compatible filaments only, "* " before one with something set over it | `PlaterPresetComboBox::update`, Preset.cpp `is_compatible_with_printer` l.943 | **added** (sixteenth pass): the person's filament presets that go with the printer (their `compatible_printers` name it or a printer it is made from; none named and no condition: every printer) before the vendor's made for it. Picking another with something set over the slot's preset asks first (above, "Sidebar: Printer"). Saving one from the slot's pages ("Save current Filament") puts the slot on it, and every other slot on the same preset with nothing of its own set, as `update_presets_from_to` moves the plater's slots. **differs**: a preset with a `compatible_printers_condition` and no list is offered where the system preset it is made from is offered: the condition is not worked out, as the vendor's own lists here go by `compatible_printers` alone |
| "Flushing volumes" (shown with more than one filament): `WipingDialog` ("Flushing volumes for filament change") with the matrix, "Re-calculate", the multiplier | l.2903, `WipeTowerDialog.cpp` | **added** (`flush_volumes`, `flush_calc`, `filament_edit` `flush`): in the list's head with more than one filament; a box for each pair from a row's filament to a column's, numbered swatches in the filaments' colours, "From"/"To" in the corner; boxes show the volume times the multiplier, cut to a whole number, as there; "Re-calculate" from the colours; "Flushing volume (mm³) for each filament pair.", "Suggestion: Flushing Volume in range [%d, %d]" (the least any filament flushes, 800); "Multiplier" with two decimals, from 0 to 3, put back with "The multiplier should be in range [%.2f, %.2f]." ("Warning"); a box under its least or over 20000, and the suggestion, in the danger colour. OK is one step ("Flushing volumes"), saved (`flush_volumes_matrix`, `flush_multiplier`), lets the slices go; a project's own volumes and multiplier come over a printer profile's (`project_config`). A project that names its filaments' colours but holds no flushing volumes is shown the volumes a slice works out from the colours and the multiplier 1 (`edge_engine::prepare`, as the reference's command line, Snapmaker_Orca.cpp l.3785); an edit of its filaments starts from them (a colour changed recalculates its own row and column), OK on them unchanged is no step, and a save writes them; session test `a_project_without_flushing_volumes_shows_slices_and_saves_those_worked_out`. **differs** there: the reference's window gives such a project the defaults when it opens it (`project_config` from `FullPrintConfig::defaults()`, PresetBundle.cpp l.5305: 280 mm³ each way) and shows, slices and saves those until a colour changes, a filament is added (`auto_calc_flushing_volumes`, Plater.cpp l.3592, l.19798) or "Re-calculate" is pressed: an under-purge, not followed. Seen at 900 × 560 with seven filaments, dark and light, English and German. A box not touched keeps its volume and a box is measured against the least of the filament flushed out, as the C++ does since aceRage/EdgeSlicer#998 (see "Errors found in the C++"). **differs**: the multiplier at 0 makes the boxes read-only and keeps the volumes; the C++ since that fix keeps the stored volumes and never divides by 0. The multiplier goes with the printer (`src/api/flushing.rs`; PresetBundle.cpp `resolve_flush_multiplier`, Tab.cpp l.10636): OK keeps it with the printer the project is on (`flush_multiplier`, let go of where it is the printer preset's `printer_flush_multiplier`), a project that comes to a printer takes the one kept with it, else the preset's, else 1, and a project on its own settings keeps the one it was saved with. **differs**: back on its own settings after another printer, the project has its file's again. A project's volumes are read as the dialog edits them (PrintConfig.cpp `normalize_loaded_flush_matrix`): a table for each nozzle, as Bambu Studio writes, is made one with the larger volume of each pair; one with volumes from a filament to itself is worked out again from the colours, told in a box (a notification there) and the project unsaved. Damaged volumes kept with a printer are not taken. A colour changed works out its row and column again, and so does another preset chosen for a filament (Plater.cpp `on_filament_color_changed`, `on_select_preset`), each while its preference is on ("Flushing volumes: Auto-calculate every time …", section "Preferences"); a filament that becomes a support filament or stops being one does so in any case. The dialog says so above its table ("Orca would re-calculate your flushing volumes …") while either is on. **differs**: volumes a slice works out from the colours by itself follow a colour whatever the preference says. **not yet**: multi-colour filaments' several colours in "Re-calculate" (AMS) |
| "Color Mixing Match": each colour of the project, of a loaded filament or a mix, printed by the few filaments chosen, alone or mixed by twos and threes | Plater.cpp l.3262–3690, MixedFilamentBatchDialog.cpp, MixedColorMatchHelpers.cpp, ColorSolver.cpp | **added** (`filament_match`, `filament_edit` `match`; `edge_config::mixed::Matcher`, `ui/matching.js`): an icon in the list's head; "Auto" with four colours of the filaments made for it (15 to 85 %, three 15 to 70 %), "Manual" with the loaded ones ticked; "Color Mapping" with the filaments, their shares and Good, Fair or Poor by the distance (CIEDE2000 under 4, under 8); what is over 64 left out; objects, parts, height ranges, paint and the settings that name a filament go along, and filaments and mixes nothing prints in any more go. **differs**: found anew at each change of the choice, so no "Start Matching" and "Stop Matching"; one step of the history, where the reference has none; with all filaments chosen in another order the mixes are still of the right ones (there they are not); "Auto" where the printer has no preset for them says so in the dialog, not in a box after it. **not yet**: the pictures "Original" and "Matched" (the plate shows the colours once confirmed), a page to change a mix of three |
| "Sync Filament Information" (a Snapmaker U1's toolheads) | l.11640, l.12024, SyncFilamentColorDialog.cpp, FilamentSyncAlgorithm.cpp, FilamentSyncMatch.cpp | **added** (`filament_sync`, and `filament_edit` op `sync`), the button in the title of "Filament Management" while the project is on a U1; a project on its own settings is told to take a printer preset first, as with "Apply All". "Match Mapping" gives each filament the toolhead of its type nearest in colour (CIEDE2000), which can be chosen otherwise, and adds the other toolheads on request; "Direct Override" makes the toolheads the list, deletes the mixed filaments and says so first; a project without a model takes the toolheads as they are. One undo step; nothing is sent to the printer. **Differs**: each row says which preset it comes to, and no preset of the person's own is made for another maker's spool: it prints with the "Generic" one of its type |
| "Read from multiACE": the spools on the multiACE of a Snapmaker U1 into the project's filaments, by tool number (T4 + 4 × unit + slot is a changer's slot, T0 to T3 the heads fed by hand or by their side feeder) | Plater.cpp `show_multiace_sync_dialog`, MultiAceSyncDialog.cpp, Utils/MultiAceLoadout.cpp | **added** (`multiace_sync`, and `filament_edit` op `sync` with `multiace`; `src/hosts/multiace/loadout.rs`, `src/api/multiace_sync.rs`, `ui/filaments.js`): the sync button of a printer with more tools than nozzles. Three GETs (`version`, `preflight/livedata`, `state`) to the address typed last or that of a printer known, read at once where there is one; a row for each tool with what it holds, how multiACE knows it and the preset it comes to; labels of an earlier print start unticked. A project with objects grows to the highest tool taken and never shrinks, an empty one gets exactly that many; tools not ticked keep their filament. One step of undo. **Differs**: what an answer says that is not understood is told by its place, where the reference passes over it (and takes a number too large for its `int` for another slot); that `/api/state` did not come is always said; a project with mixed filaments may grow, its mixes numbered anew, where the reference refuses; each filament added gets a colour of its own; a head on its feeder that does not say what it holds is not called "fed by multiACE"; a spool with neither a colour nor a preset cannot be ticked; a 409 is explained. Device's multiACE card is step 3a |
| "Synchronize filament list from AMS" (a Bambu Lab printer): the filaments of the printer picked in Device, its question ("drop all current selected filament presets", or "Sync" / "Resync" after a first time), unknown ones on the Generic preset and said | l.2936, l.11427, PresetBundle.cpp l.3216 | done, in the same button; the slots and what they come to are shown before it is done, those left out with why. **Differs**: a printer of another model is refused, mixes stay, a slot emptied does not shift the presets kept (`ams_sync.rs`). With no printer connected, what the slots held when one was last seen is offered ("%s as of %s", BambuConnectStatus.cpp `pick_snapshot`): the one picked in Device, else the one seen last of the project's model; kept as `ams_seen` when its reports are read. **Differs**: the nozzles it had then are not taken along |
| "Spool Manager": the spools of the person's own Spoolman server ("Spool", "Material", "Color", "Remaining", "Location", "Bound to"), a spool bound to each filament slot, "Deduct last slice", "Refresh"; the weight taken off after a send | l.3870, l.30323, SpoolmanDialog.cpp, Spoolman.cpp, SSWCP.cpp l.2451 | **added** (`spoolman`, `spoolman_spools`, `spoolman_bind`, `spoolman_deduct`, `spoolman_said`; `src/hosts/spoolman.rs`, `src/api/spoolman.rs`, `ui/spoolman.js`), its button in the title of "Filament Management", always there as in the reference; its settings are in Preferences > Extras. The bindings belong to the slots, for every project, under the reference's keys (`spoolman_bindings`), and nothing else is taken over from a spool, as there. After a print was **started** (a print host, a U1, a Bambu Lab printer over the LAN) the weight of the plate that was sent, by the densities it was sliced with, comes off the spools bound as it left, once, on a thread of its own; a file only uploaded (also to multiACE or handed to Bambu Connect) takes nothing off. **Differs**: a slot can be set to "None"; a row's slot is picked in its cell, not by a double click and a menu; the window does not freeze while the server is asked; what could not be taken off is said, where the reference only logs it; the reference deducts the plate shown when the send is over, a U1's before the printer answered, and nothing at all for a print host (from the phone, also for an upload alone); an answer that is no list of spools is refused; a user and password in the address are kept with the other secrets; an HTTPS certificate that is not trusted is refused |
| "Manage filament presets" | l.3862 | **added**: the list button in the head of "Filament Management", and "Add/Remove filaments" at the foot of each filament's list, open the Filament manager |
| "Mixed Filaments": "Add Gradient", "Add Pattern", "Add Color"; "Edit Mix", "Delete mixed filament" | l.3794, MixedFilamentDialog.cpp | **added** as one list under the loaded ones and one dialog ("Add Mix": Ratio, Cycle, Gradient) with the blended colour, "Method" (Auto, Cadence, Subdivide, Ratio) and "Bambu Studio order", and what each does to the layers, "Enable per-part gradient"; numbered after the loaded ones and offered for objects, parts and paint, and by number for a feature; each edit is one step of the history. The question before a filament is deleted names the mixes that go with it. A pair has "Bias" (Plater.cpp l.8030) with the filament it moves in and, in the list too, the shares it then looks like ("~75 : 25"), and the colour is that of those shares; a mix of three or more by weight has it as well, with its method and "Limit Local-Z" / "Max sublayers" (l.8094), its weights only shown. **Differs**: "Enable mixed filament bias", without which no bias is used, is on none of the reference's pages; here it is in this dialog, one step of the history with the edit, and under "Color Mixing (Experimental)". **Not yet**: changing the weights of a mix of three or more, a gradient of several colours (listed, chosen and deleted, not changed; a row with a picture is changed where the reference changes it, in "Apply image fill...", section 19); a colour to match, the blend curve, reordering, the estimate of tool changes |

### Sidebar: Process

The pages are drawn from data, not written: `src/api/settings_pages.json`
(its `process` part), made from the pinned source by
`tools/make_settings_pages.py` (Tab.cpp
`TabPrint::build` for the pages, groups and lines; `libslic3r/PrintConfig.cpp`
for each option; the defaults table of `tools/make_defaults.py`). After a pin
bump: `tools/make_defaults.py <EdgeSlicer executable>`, then
`tools/make_settings_pages.py`. Section 12 has the numbers and what the engine
does with each option.

| C++ | Where | Here |
| --- | --- | --- |
| Section "Process" with the process preset list | `ParamsPanel::ParamsPanel` l.210, `Tab.cpp` l.300 | **added** as its own section (first pass) |
| Pages "Quality", "Strength", "Speed", "Support", "Multimaterial", "Others", each a page of option groups; a row of tabs picks the page | `TabPrint::build`, Tab.cpp l.3441 | **added**: the six pages with every group and every option in the C++ order, 433 options. A page's controls are built when it is first opened. Before: four settings ("Layer height", "Initial layer height", "Slice gap closing radius", "Wall loops") |
| "Use Bambu defaults" in the Prime tower group, on a Bambu Lab printer while its tower is on: the tower's 46 settings as the vendors' process has them, ribs for its wall, the changes named in a question first | `TabPrint::on_tower_defaults`, Tab.cpp l.5250–5418, PrimeTowerDefaults.cpp | **added** (`tower_defaults.rs`). **differs**: without such a process the button says so when it is pressed, where the reference greys it out |
| An option's label, its tooltip with "parameter name: key" under it, its unit after the field | `libslic3r/PrintConfig.cpp`, Field.cpp `get_formatted_tooltip_text` l.109 | **added**, the C++ strings, kept as message ids in the data and shown in the language (section 16). **differs**: a length that may be a percentage ("mm or %") shows "mm" after a plain number and nothing after one typed with its %. **not yet**: the wiki link behind a label (the page loads nothing from the network) |
| Controls by kind: a tick box (`coBool`), a number with its unit (`coInt`, `coFloat`, `coPercent`), a length or a percentage (`coFloatOrPercent`), a list (`coEnum`), a list that also takes a typed value (`i_enum_open`, `f_enum_open`: the infill anchors, the support interface layers), text, a box of text for G-code, scripts and notes | Field.cpp, OptionsGroup.cpp | **added**: the controls of `ui/STYLE.md`; a list is the page's own listbox; a list that takes a typed value is a field with a chevron that opens the values as a menu |
| One line with several options under one label: "Overhang speed" with its four ranges, "Bridge" with external and internal | Tab.cpp l.3703–3714 | **differs**: the line's label and tooltip, then a row for each option under it; four fields do not fit beside a label in a sidebar |
| A value for each nozzle flow variant (the speeds, accelerations and jerks: `coFloats`), picked by the variant selector at the top of the tab | `register_flow_variant_view`, Tab.cpp l.3670 | **added**, over the "Speed" page, the one that holds them: "Standard flow", "High flow" and "Both", and the nozzle ("Left" / "Right", "T1"…) where the process has values for each. Each value is set, marked, given back, undone and saved for itself, in the entry a slice reads for that flow (`process_flow_support`; on a Bambu process the variants' names, BambuFlowSupport.cpp `derive`). "Both" asks which values to keep where they differ, and "Copy Standard to High flow" asks before it overwrites, in the reference's words. A dot in a filament's colour marks the flow whose values it prints with; in an opened project of a Bambu printer that is its nozzle's, as in the reference (FlowTypeHelper.cpp `sync_filament_volume_types_for_slice`). **differs**: objects, parts and height ranges have "Standard flow" and "High flow" too, where the reference sets their Standard value only, which one printing at High Flow never reads; and what is read once for the whole print ("Number of slow layers" and the three of extrusion rate smoothing) is one value whichever flow is shown, where the reference shows a High flow one that nothing reads. |
| "Edit nozzles separately" / "Link nozzles" beside them, on a printer with several nozzles: each nozzle its own speeds, accelerations and jerk in the one process, starting from what it prints with; linked, all take those of the nozzle shown, asked first where another's would be lost ("Use the %1% values for all nozzles?") | `on_apply_nozzle_to_all`, `refresh_nozzle_controls` Tab.cpp l.1348, l.1490; NozzleProcess.cpp `split_process_per_nozzle` l.908, `link_process_nozzles` l.982 | **added** (`edge_engine::split_nozzles`, `link_nozzles`; `flows.rs` `switched`; `process_set` with `separate`): on a U1 a place for each toolhead and flow. Kept with the project, in a preset saved from it, and in the project file as the reference reads it. Off while the process has values by nozzle size, with its reason; a nozzle that prints with a process of its own says so. **differs**: on another printer with several nozzles they stay apart and each value goes to the nozzle of its number, where the reference carries the switch without the places. |
| "Edit by nozzle size" / "Link nozzle sizes" beside them, on a printer with nozzles of two sizes or more (heads or rack) and for a process that has values by size: each size its own speeds, accelerations and jerk, starting from what it prints with; linked, all take those of the size shown, asked first where another's would be lost | `on_split_by_nozzle_size`, `refresh_nozzle_controls` Tab.cpp l.1514–1590; NozzleProcess.cpp `printer_nozzle_sizes`, `split_process_per_diameter`, `link_process_diameters` l.1372–1494 | **added** (`edge_engine::split_sizes`, `link_sizes`; `process_set` with `by_size`): the sizes are picked over the page as the nozzles are, in the reference's words. Kept with the project, in a preset saved from it and in the project file as the reference reads it; one of nozzles and sizes at a time, the other's button off with its reason. **added** beyond the reference: the note under them names a nozzle of the size shown that prints with a process of its own now, and a size the process has no values for, which prints with those of the smallest. **differs**: on another printer the values stay with their sizes; where all sizes are alike they are linked without a question |
| A changed option is marked (its label orange) with an arrow that puts it back: "Click to drop current modify and reset to saved value." | Tab.cpp l.10523, `OG_CustomCtrl` | **added**: a bar of the accent on the control, the label in bold, and the arrow with the same tooltip. Here a change is the project's own over the preset (`process_set`): the preset's value is what the arrow goes back to and what an emptied field shows in grey. That is the reference's "dirty" preset (`get_edited_preset` against `get_selected_preset`, `current_is_dirty`): what is set over a preset is what "Save current …" writes into a preset of one's own, what "Transfer or discard changes" lists, and what puts "* " before the preset in its list (sixteenth pass). The C++ edits one preset for the whole window; here each project has its own changes over its presets, kept with the project, as before. **not yet**: the lock beside an option of a preset of one's own whose value is not the system preset's ("Click to reset current value and attach to the global value.") |
| How many options are changed | the preset's "* " mark, the tab's orange title | **added**: a count on each page's tab ("2 settings changed") |
| A page's groups of options ("Layer height", "Line width", "Seam", …) are always open, one under another | `TabPrint::build` (`new_optgroup`), `ConfigOptionsGroup` | **differs** (the owner's choice): each titled group folds from its title (a disclosure button with `aria-expanded`, the keys too), with the number of its settings set by hand on its title, open or folded; "Expand all groups" and "Collapse all groups" beside the search act on the page shown. Folded groups keep their rules and resets; a setting searched for opens its group for the while. Kept between runs in `settings.json` by kind, page and group by their message ids (`layout_set`, section 8); a group never folded or unfolded by hand starts as `src/api/layout.rs` `FOLDED_AT_FIRST` has it (the rarely touched: advanced groups, G-code and notes, "Special mode", experimental and per-nozzle groups, "Tree supports"). The same on a filament's, the printer's and an item's pages (`ui/STYLE.md`, "Groups that fold") |
| The pages' tabs in one row (a notebook's tabs; the pages' tree on a filament's or the printer's tab) | `TabPrint::build`, `Tab::create_preset_tab` | **differs** (the owner's choice): each tab a bounded control on a sunk track, the open one in the accent; where they do not all fit on one row at the sidebar's width they wrap onto two (or more, as few as hold them), shared out evenly and filled to the width, never scrolled or cut; the counts stay on them; Left and Right go along them in reading order across the rows. The same on a filament's, the printer's and an item's pages (`ui/STYLE.md`, "The pages' tabs") |
| "Click to reset all settings to the last saved preset." | Tab.cpp l.2229 | **added**: the arrow in the Process title bar, there while anything is changed |
| A change marks the project modified and drops the slices | `Tab::on_value_change`, `Plater::on_config_change` | **added** (**had** for the four) |
| A value out of range or not a number: "Invalid numeric.", "Value is out of range.", "Value %s is out of range. The valid range is from %d to %d.", "%s can't be a percentage"; the field goes back | Field.cpp l.386–498 | **added**, said in the status line before anything is sent, with the limit; the session holds to the same limits (`process_set`). **differs**: a length over `max_literal` is refused with its range, where the C++ asks whether a percentage was meant. **added** beyond the C++: a value in range that the engine would stop at (a 5 mm layer on a 0.4 nozzle) is refused with the engine's own reason, found by asking it |
| Options shown, hidden and greyed out by what the others are set to | `ConfigManipulation::toggle_print_fff_options` l.803–1740 | **added**: the whole function as it is at the pin, every page's rules (`src/api/settings/rules.rs`, in the C++ order; `toggle_line` hides, `toggle_field` greys out); a test reads the C++ function and fails on an option it names that has no rule. The printer's side of them (G-code flavor, Bambu or not, tower type, extruder variants) is read from the settings a slice gets; the number of filaments is the project's; what is only an object's ("flush into objects", its own way out of the towers) shows on the "Objects" side. The values the C++ changes by itself while toggling (arc fitting off under extrusion rate smoothing, a multi-line fill back to one line, the reverse threshold to 0%, the smoothing's segment length) are changed with the edit that calls for them. **differs**: they are not changed by looking at a preset. **not yet**: "Brim ear radius" as the label of "Brim width" with brim ears; Low RAM mode, which this app has not The two infill fields of "Consistent layer time" stay open where one plate is printed layer by layer, or not as a vase, by its own settings (ConsistentLayerTimeInfill.cpp `consistent_layer_time_infill_page_blocks`) |
| Settings that need one another: "Spiral mode only works when…", "Change these settings automatically?" and the rest | `ConfigManipulation::update_print_fff_config` l.373–777, `check_layer_height`, `offer_support_top_z_zero`, `check_support_interlock_*`; the process settings' part of `Tab::on_value_change` l.2656 | **added** (`src/api/settings/needs.rs`), on the "Global" and the "Objects" side: vase mode, alternate extra wall, offset layers, fuzzy skin and Arachne, a cone wall on the first tower, the prime tower with a smooth timelapse, "No sparse layers" and precise Z height, printing by object on an I3 printer, the layer heights against the printer's limits ("Adjust" / "Ignore"), no gap under an interface of its own filament (a No is kept for that pair of filaments while the project is open), interlock and filament matching, overhangs made printable, a turned infill; the notices with one "OK" (spacings, compensations, the scarf's start height, the lock depth); and what is changed without a word (overhang walls with supports, a support style of the other type, a filament the project has not, the fine detail level and its values). An edit is made whole or not at all: see `process_set`. **differs**, where the C++ is plainly mistaken: the smooth timelapse question comes once, not twice; vase mode asks about fin walls and brim fins too, which its slicer refuses with a vase; the turned infill's question does not end twice with the same sentence. **added** (ui3 lane): what "Subdivide Mixing Layers" sets ("Apply subdivision to infill" on with it, that and "Full domain" off with it), its notices at a layer height of 0.1 mm or less and beside a variable layer height, there and as "Variable layer height" is opened (Tab.cpp l.2802, l.3067, Plater.cpp `notify_vhl_dithering_conflict`). **added** (ui8 lane): the layer height is held to the finest nozzle the plate shown prints with where sizes differ, and to a rack nozzle's own window, which the question names (`edge_engine::height_limits`). A change of the support type puts the style back to Default while "Advanced" is off, as in the reference's Simple mode |
| "Advance" switch: off, the simple options; on, the advanced ones too; a page with nothing to show in the mode is not among the tabs. Developer options with "Develop mode" (Preferences) | ParamsPanel.cpp l.229, `ConfigOptionMode`, GUI_App.cpp l.8520, `Tab::update_visibility` | **added**: the switch, off to start with as in the C++, kept by the page; it reads "Advanced", as the C++ shows it through the `en` catalog (section 16); 54 options without it (no Speed page), 428 with. **added** (setup pass 4): with Preferences' "Develop mode" on (`developer_mode`, the settings' mode "develop") and the switch on, the developer options are shown too (14 of the pages' options are the reference's developer mode's) |
| Search ("Search in preset"): finds options by label, jumps to the page and the option | Tab.cpp l.382–420, `Search.cpp` | **differs** (the owner's choice): the field reads "Search for setting" in English (this app's own words, `wording.txt`), here and on a filament's and the printer's pages; in any other language it reads the catalog's words for "Search in preset" ("In Profilen suchen"), and "Search for setting" where a catalog has none (`i18n::search_words`, handed to the page with the language). **added**: every word typed must be in the label, the name (`seam_slope_type`), the group or the page; the list shows label, page › group and name; Enter or a click opens the page, goes to the row and marks it for a moment; Escape clears. An option the rules hide is listed greyed, and its group is gone to |
| What the slicer does with an option | — | this app's own (**added**): a quiet ring beside an option the engine does not read with the settings as they are, a dot beside one it follows with a note, each said in the label's tooltip; nothing is hidden for it and every option can still be set (section 12) |
| The support sets row ("Support set": apply, edit, save, delete) | Tab.cpp l.5095, `support_set_create_widget`, libslic3r/SupportSet.cpp, SupportSetEditDialog.cpp | **added** (`src/api/settings/support_sets.rs`, `ui/support-sets.js`): the row at the head of the process's Support page, its list ("- none -"), "Apply" with what came of it under the list, the window "Edit Support Set - …" with the C++'s three groups and the interface's filament by its type, the questions before a set is replaced or deleted. The sets are the C++'s own files (`user/default/support_set/*.json`, the same text), so each application reads the other's. After "Apply" what the settings need of one another is asked as after any edit. "Groups" opens the "Support groups" window of the object selected, else of the first with parts to group; "Apply to Groups" in the edit window, ticked each time, gives the set's values to every group of it once it is saved. Not shown for one nozzle's own process, and nothing is listed as "(shared)": this app has one account folder. "support_interface_loop_pattern", which the C++ leaves off its pages, is kept in a set but not applied |
| "Support groups": the "Support group" sub-menu of a part, "Support groups..." of an object, the window, the group's name after a part's | GUI_Factories.cpp `append_menu_items_support_group`, `assign_support_group`; SupportGroupsDialog.cpp; ObjectDataViewModel.cpp `support_group_badge` | **added** (`src/api/settings/support_groups.rs`, `ui/support-groups.js`): "None (object settings)", each group, the support sets under "New group from support set", "New group"; the window's table (its eight columns) with "New", "Rename" (in the row, F2 or a double click too), "Delete", "Re-apply set", "Select members", what there is to say of the groups under it. It stays open while parts are picked, as the C++'s does. A group's values are the parts' own settings, the same keys in the project's file as the C++'s; a part that becomes a helper leaves its group. **differs**: the sets are listed in the sub-menu itself (menus here go one deep); a group made with "New" is not said to be of a missing support set (the C++ says it of all). **not yet**: a modifier's group does not act on the slice (the engine's gap; the window and a slice both say so) |
| "Global" / "Objects" switch (`SwitchButton`, `_L("Global")`, `_L("Objects")`); in "Objects" the pages of what the object list has selected: an object (`TabPrintObject`), a part or a modifier (`TabPrintPart`), a height range (`TabPrintLayer`); nothing selected, the panel is hidden | ParamsPanel.cpp l.222, `set_active_tab` l.581, Tab.cpp l.5027–5579, GUI_ObjectSettings.cpp `update_settings_list` l.189 | **added** (eighteenth pass, `ui/objsettings.js`, `src/api/settings/items.rs`): the switch at the head of the section, the pages of the item selected, its name beside the switch. The options an item may set are the reference's (section 12, "On an object, a part, a height range"), the reference's "Frequent" page first; the value shown is the item's own, else its parent's (part and range: the object's; object: the project's); its own is marked as a value set by hand (`.set`), with the arrow "Click to reset current value and attach to the global value."; a change makes it the item's own even when it equals the parent's (Tab.cpp l.5217, `set = true`); the rules are the global pages' (`rules.rs`) on the item's settings. Each change is one step of the history ("Change Option wall_loops", untranslated as the reference's `boost::format`); the reset of all "Reset Options". "Objects" carries the dot of what is set by hand while anything has settings of its own, as the reference colours its word. **differs**: with nothing selected, or several objects or parts, the section says so ("Select an object, a part or a height range…") where the reference hides it; several items at once (the reference's blank fields for values that differ) are not offered; the switch starts on "Global" for every project, where the reference turns to "Objects" by itself after opening a project with settings of objects (`switch_to_object_if_has_object_configs`); the preset row and its cog are hidden in "Objects": an item's own values are not edits of the preset, so they put no "* " on the list, are not what "Save current Process" saves (it saves what is set over the preset, the global pages' alone) and are not asked about when another preset is picked ("Transfer or discard changes"); the reset arrows keep their two meanings (an item's: back to what is over it; the global pages': back to the preset). What the engine does with each option set there is shown as on the global pages, from the engine's own answer (section 12): walls, shells, infill, speeds and the rest followed on an object, a part, a modifier and a height range; an object's supports, seam and size compensation and a layer height on an object or a range too; the feature filaments noted as not followed, with the engine's note. **not yet**: the tool selector |
| "View all object's settings" (the table icon, `ObjectTableDialog` "Object/Part Setting": a grid of every object and part with "Plate", "Name", "Printable", "Filament", "Layer height", "Wall loops", "Infill density(%)", "Support", "Brim", "Outer wall speed", each with a reset), and the menus' "Edit in Parameter Table" | ParamsPanel.cpp l.248, GUI_ObjectTable.cpp (3 350 lines), GUI_Factories.cpp l.3280 | **added** (`ui/object-table.js`, `object_table`): the table icon beside "Global" / "Objects" opens it, "Edit in Parameter Table" in the object's and the part's menu opens it at that row. A row for each object and, where it has more than one, each of its parts, with the reference's columns; what only an object has is empty on a part. A value set is every nozzle flow's; one that is the item's own is marked and has the arrow back, and the value over it typed in is no value of its own. "Plate", "Name" and "Filament" sort, parts staying under their object and "Outside" last. A cell is copied (Ctrl+C) into those picked in its column (Ctrl or Shift with a click, Ctrl+V), with the reference's two refusals. Each change is one step of the history; selecting a cell selects the item. Filaments sort by number (the reference compares them as text, 10 before 2), and opening the table changes nothing (the reference writes filament 1 into every object without one). **not yet**: the side window with the item's other settings of the column's page ("Objects" shows them all) |
| The tool selector at the top of the tab ([Plate] [T1 0.4] …): "Process per nozzle", "Reset choices", "Use one process" | `create_tool_selector` l.4470, `use_one_process`, PresetBundle.cpp `set_nozzle_process`, `prune_nozzle_processes`, `begin_nozzle_tool_view` | **added** in part (`src/api/settings/nozzle_page.rs`, `ui/settings.js` `showTools`; `src/api/nozzles.rs`, `ui/printers.js` `showNozzleProcesses`): over the pages the plate and each nozzle, behind "Process per nozzle…" while the nozzles are of one size and nothing is set for one; on a nozzle's pages a setting is changed for it alone, one the nozzles share is marked "(Plate)" and changes the plate's, and a changed nozzle has a dot. The changes are saved with the project (`nozzle_process_edits`), come along to another printer, and go when another process is chosen for the nozzle. Under the process list a row for each nozzle, there while nozzles of more than one size are fitted, or "Process per nozzle…" is open, or one has a process of its own: what the slice takes by itself first ("The plate's process", or the one picked for its size, said under the list), then every process made for the nozzle at any layer height, in the C++'s groups (`nozzle_process_candidates`: "Favorite process presets", "Project-inside presets", "User presets", "System presets"); "No process fits this nozzle size" where there is none. One chosen by name with a layer height other than the plate's says what the nozzle makes of it: beside a finer nozzle it lays that many of the plate's layers at a time, else it prints the plate's. Kept with the printer, saved with the project, "Reset choices". **differs**: a choice can be undone and redone (the C++ takes no snapshot of it), with the changes it let go of; a choice that no longer fits its nozzle, or whose process is deleted, is taken off with a note, where the C++ puts another in its place with a notification; the plate's process is replaced by one made for the finest nozzle as in the C++ (Plater.cpp `replace_incompatible_nozzle_processes`, PresetBundle.cpp `replace_incompatible_plate_process`), said in the same words here instead of in a notification, and the process list then offers those made for that nozzle; once the nozzles are the preset's again the process it was comes back with its changes, where the C++ leaves the one for the finer nozzle. A project sliced with its own settings has them shown as they are and is sliced with the replacement, as the same note says; an H2D with two sizes says there that every filament has to be put on a nozzle by hand, as a slice is refused until then. With a nozzle rack that shares its filaments out itself a nozzle's process and changes are not used, which its page says. Each other size of a nozzle rack has a row and a process of its own too ("T1 0.6"; `nozzle_slot_process_presets`), on a printer of one extruder (H3C, P3C) once a filament prints from it; it goes with "Reset choices", undo, the printer and the project as the others do. **not yet**: single settings changed for one size of a rack (no page of its own) |
| "Compare presets", save ("Save current …") and delete preset, favourites, "Manage process presets" | ParamsPanel.cpp l.238, Tab.cpp l.300–420 | **added** (sixteenth pass): a cog beside the process list (and in the head of a filament's or the printer's pages) opens "Save current %s", "Rename" (setup pass; before: "Rename preset", the reference's newer words, in none of its catalogs, so English on every page) and "Delete this preset" (both for one's own preset only, as the C++ hides its delete button for a system one) and "Compare presets" (section 8, "User presets"). **differs**: the C++ has save and delete as icons in the tab's head and compare in the title bar; here they are one menu, the head being shared with the "Global / Objects" switch. A project sliced with its own settings has nothing to save: the C++ makes a preset of the project's own settings, which are one whole here (this row's "Project-inside presets" above). **added** (setup pass 3): favourites ("Favorite process presets" at the head of the list, the star in the open list and the list's menu entry) and "Manage process presets" (the Process manager, section 8). **added** (setup pass 4): "Preset Inside Project" and "Detach from parent" in the save dialog (section 8), and the cog's "Delete this preset" for a preset inside the project |
| The filament's and the printer's own pages of settings | `TabFilament::build`, `TabPrinter::build` | **added**: section 14, from the same tool, drawn by the same code |

### The bed

| C++ | Where | Here |
| --- | --- | --- |
| A 3D view of every plate with the objects on it, orbit / pan / zoom, selection | `View3D`, `GLCanvas3D` | **added**, in 3D: section 9. Where the browser has no WebGL2, the view from above the first pass built is kept: the bed of the printer chosen with its grid and each object's outline (its convex hull), name and size, drag to move, wheel to zoom, "Fit part" [Z] and "Fit bed" |
| Main toolbar: "Add" [Ctrl+I], "Add plate", "Auto orient all/selected objects" [Q], "Arrange all objects" [A] with its options, "Split to objects", "Split to parts", "Variable layer height", "Assembly View" | `GLCanvas3D::_init_main_toolbar` l.9274 | **added**: "Add", "Add plate", "Auto orient all/selected objects" [Q] and Shift+Q (section 13, "Auto orient": the reference's orienter, ported), "Arrange all objects" with its options (section 13, "Arrange": the reference's arranger, ported), "Split to objects", "Split to parts" and "Variable layer height" (section 13). **not yet**: the assembly view |
| Gizmos: "Move" [M], "Rotate" [R], "Scale" [S], "Lay on face" [F], "Cut" [C], "Mesh Boolean" [B], "Support Painting" [L], "Seam painting" [P], "Paint-on fuzzy skin" [H], "Color Painting" [N], "Texture displacement", "Emboss" [T], "SVG", "Measure" [U], "Assemble" [Y], "Simplify", "Brim Ears" [E], "Sculpt", "Edit", "Fillet / chamfer (CAD)" | `Gizmos/GLGizmosManager.cpp::init` l.224 | **added**: "Move", "Rotate" and "Scale" with their number fields, and "Lay on face" [F] (section 13); "Support Painting" [L], "Seam painting" [P], "Paint-on fuzzy skin" [H] and "Color Painting" [N] (section 13, "The painting tools"); "Cut" [C]: "Planar" on a flat surface, "Pick face", a part given to the other side, "Dovetail", "Keep cut editable" / "Edit cut..." / "Copy cut to..." (section 13, "Cut"); "Mesh Boolean" [B] (section 13, "Mesh Boolean"); "Simplify", opened from the menus as the reference's is (section 13, "Simplify"). "Emboss" [T] (section 13, "Emboss (the Text tool)"). "Brim Ears" [E] (section 13, "Brim Ears"). "SVG", opened from the menus as the reference's is (section 13, "SVG"). "Measure" [U] and "Assemble" [Y] (section 13, "Measure and Assemble"); "Texture displacement" (section 13, the same name), "Edit" and "Sculpt" (section 13, the same names). **not yet**: "Cut"'s curved and drawn surfaces and connectors (section 13, "Cut"): each waits for the engine to do what it does. "Fillet / chamfer (CAD)" works on an exact CAD body with OpenCASCADE's own fillets; the engine has triangles only, whose edges "Edit" cuts and rounds |
| Object list: plates, objects, parts, instances, layer ranges; columns "Name", printable, "Fila.", paint marks; the object, part and plate menus | `GUI_ObjectList.cpp`, `GUI_Factories.cpp` | **added**: plates, objects, parts and instances with "Name", printable and "Fila.", and the object's, the part's and the plate's menus (section 13); the mark of an item with settings of its own, "Layers" and its height ranges (eighteenth pass, section 13). **not yet**: the paint marks |
| The prime tower on every plate that will have one | `GLCanvas3D::reload_scene` l.5067, `load_wipe_tower_preview`, 3DScene.cpp | **added** (`src/api/plate_towers.rs`, `ui/plate-towers.js`): where the slice lays it (`plate_tower`, the slice's own reckoning, stopped before it lays anything), in the plate's filaments front to back, with its brim, turned as set; it comes and goes with the settings, the filaments used and what stands on the plate. **Differs**: a cone is drawn narrowing upwards, and a plate once sliced shows the tower as it was laid, ribs and all, where the C++ keeps to its estimate |
| The prime tower dragged to another place, for each plate its own (`wipe_tower_x`, `_y`) | `Selection::translate` l.1323, `GLCanvas3D::do_move` l.7398 | **added** (the edit `plate_tower_move`): held to the bed, and on a machine of two nozzles to where both reach, by the slice's own rule (`edge_tower::room`), so that it is printed where it is let go of; one step of the history; that plate's slice alone goes. **Differs**: the brim stays on the bed on every side, where the C++ lets it over the left and front edge. "Wipe tower rotation angle" set in the process turns it about its corner |
| The prime tower turned with "Rotate" (`wipe_tower_rotation_angle`, one for all plates) | `GLCanvas3D::do_rotate` l.7621, `Plater::set_wipe_tower_rotation_angle` l.23217, `wipe_tower_rotation_supported` | **added** (the edit `plate_tower_turn`): a click selects a tower, the ring round it, Page Up and Page Down or the degrees typed turn it about its middle, held to the bed; angle and places are one step of the history. Not for Bambu's kind of tower (Type 1), which the button says. **Differs**: every plate's tower turns about its own middle, where the C++ keeps only the middle of the one held and the others turn about their corners |
| What is said of where the prime tower stands: in an object, on ground the printer keeps clear, moved as it no longer fits | `layered_print_cleareance_valid`, Print.cpp l.3275; `settle_wipe_tower`, PartPlate.cpp l.4505 | **added**: the tower turns red and the words stand over the stage, by the rule the slice goes by. In an object it is only told, and "Slice" stays on; on ground kept clear the slice would refuse the plate, so "Slice" is off. That it was moved is said once for each place, where the project says one. The rings of "No sparse layers" stand round the tower as it is drawn. **Differs**: the project keeps the place it says until the tower is moved by hand |
| Each plate's tower goes with its plate: a plate added, deleted, moved to the front, duplicated, arranged, put on another printer | `PartPlateList` l.4414, l.4754, l.4890, l.5250; `ArrangeJob::prepare_wipe_tower` | **added** (`Model::change_tower_places`): a new plate's goes to the default place, a deleted plate takes its own along, one moved to the front keeps its own; "Arrange" goes round the tower where it stands (**had**), and on another printer it is held to that one's bed. **Differs**: a duplicated plate has its tower where the first one's stands, where the C++ puts it at the default place, which may be in an object |
| View options: "Realistic View", "X-Ray", "Center of Mass", "Show 3D Navigator", Ctrl+0..6 views | `GLCanvas3D.cpp` l.8297, View menu | **added**: the navigator and the views (section 9), "X-Ray" and "Show Overhang" (section 17, the View menu), "Center of Mass", "Surface Collision" and "Realistic View" (below) |

### Plates

| C++ | Where | Here |
| --- | --- | --- |
| Every plate shown on the canvas; a click selects it | `PartPlateList`, `Plater::select_plate_by_hover_id` l.30481 | **added**: in the 3D scene, every plate where it stands, a click selecting it (section 9); and the column of plate numbers of the first pass (two plates or more), in Prepare and in Preview |
| Per plate: delete, orient, arrange, lock, "Customize current plate" (bed type, print sequence, spiral vase, filament sequences), name, "Move plate to the front", "Print history" | `PartPlate::render_icons` l.1173, `PlateSettingsDialog.cpp` | **added** (tenth pass): delete, arrange, lock, "Customize current plate", the name and "Move plate to the front", as tools beside the plate shown, in its menu (its tile, its row, the plate in the scene) and kept by a save (section 13, "Plates"); orient since the auto orient pass (section 13, "Auto orient"); "Print history" since the print history pass (section 4) |
| "Add plate", "Duplicate Current Plate", the plate menu ("Select All", "Delete All", "Arrange", "Reload All", "Auto Rotate", "Delete Plate") | toolbar, `create_plate_menu` l.2831 | **added**: "Add plate", "Duplicate Current Plate" (in the plate's menu, there being no Edit menu), and of the menu "Select All", "Delete All", "Arrange", "Auto Rotate", "Delete Plate", "Lock" / "Unlock", "Edit Plate Name", and "Reload All" (every plate's objects, as there) |

### Slice and export

| C++ | Where | Here |
| --- | --- | --- |
| "Slice plate", with a menu: "Slice all", "Slice plate" (and "Filament arrangement..." on dual-nozzle Bambu printers, below); the button keeps the mode picked | `create_side_tools` l.2482 | **added**: the button and its menu, in the tab bar. Before: one "Slice" button in the sidebar. "Slice all" slices every plate that holds something and is not sliced yet, one after another (`slice` with `all`) |
| "Filament arrangement..." of a printer with a left and a right nozzle: a column for each, the plate's filaments to drag across, the AMS slot each prints from, "Auto", "Swap the two extruders", "Confirm & Slice"; kept with the plate, and asked about again when the plate or the printer is not as it was confirmed | DualNozzleSliceDialog.cpp, DualNozzleState.cpp, BambuDualNozzleSync.cpp | **added** (`arrangement`, `arrangement_due`, `scene_edit` `plate_arrange`; `src/api/arrangement.rs`, `ui/arrangement.js`). A step of the history, saved and read as the reference does (`filament_maps`, `edgeslicer_dual_nozzle_confirm`). A filament is kept off the nozzle that does not reach what it prints, or cannot take its pin (`edge_engine::kept_off`); put there by hand it cannot be confirmed, for the reason the slice gives. Supports that name no filament count too: where they may stick out of what a nozzle reaches, the plate is sliced once with everything on it, and refused in the window as the slice would (`edge_engine::kept_off_with_supports`); a brim is cut there and refuses nothing. **differs**: a plate never arranged is sliced by the automatic grouping without the window coming up first; "Use automatic grouping" gives a plate back to it; the printer is the one picked in Device, and "Sync from printer" is left to "Sync nozzle information" and the AMS's own; the slots confirmed fill in the send dialog (below) |
| "Slice plate" is off while slicing, when the plate's result is valid, or when the plate cannot be sliced; "Slice all" when no plate can be | `MainFrame::get_enable_slice_status` l.2672 | **added**: the same three rules, and off for a plate that is held back (`held`, `src/api/held.rs`), each reason said over the stage in the reference's words, and by `slice`, which refuses it: a filament of no flow (`check_flow_ratio_zero`), filaments of high and of low temperature (`check_filament_temp_mixing`, by `filament_is_high_temperature`, which Snapmaker's profiles have) unless Preferences allows them (then it is said, in the warning's colour), a filament without a temperature on the Cool Steel Plate (`get_cold_plate_compat_state`; TPU there is said to be hard to remove), one a Bambu Lab printer's plate has no heat for (`edge_engine::unheated`, what a slice refuses), an object over the plate's edge or one higher than the printer prints. Which filaments a plate prints in is the engine's (`Model::filaments_printed`: parts, colours, features, supports, tower, brim). **differs**: a plate with a bed type of its own is judged by that, where the reference goes by the project's; and a tower's or a brim's filament counts only where there is one |
| "Curved tops on an unverified print head": asked when "Slice plate" or "Slice all" is pressed and curved tops run on a head no curved print has checked; "I understand the risk, continue" is kept for that preset and those values, "Cancel" slices nothing. Slicing by itself after a change does not ask and waits | **added**: `curved_tops_risk`, `curved_tops_accept` (`src/api/head_risk.rs`), Plater.cpp l.31160. The `curved_tops_dev_*` lines are shown in Develop mode as there but do not act: the engine says so (**differs**) |
| Progress as a notification on the canvas with the stage's text, a percentage and a cancel; "Slice ok." when done, "Slicing Canceled" when called off | `SlicingProgressNotification.cpp`, Plater.cpp l.18718, l.19108 | **added**: a note on the stage with the engine's stage, a bar, "Cancel", then "Slice ok." or "Slicing Canceled" (before: a bar in the sidebar). Cancel takes effect between stages, as before |
| The print button and its menu: "Print plate", "Print all", "Print" (send to a print host), "Send", "Send all", "Export plate sliced file" [Ctrl+G], "Export all sliced file", "Export G-code file", "Send to Multi-device", "Send to Bambu Connect"; the last one used is remembered | `print_select_type_label` l.2378, `available_print_actions` l.2397 | **added**: "Export G-code file" for the plate shown (**had** as "Export G-code…"), on when the plate is sliced and its G-code was written. **added** (twelfth pass): the button with its menu, as the reference offers it for a printer that is not Bambu's: "Print" (send to the printer's host, section 4) and "Export G-code file"; the last one picked is remembered (by the page), "Print" not brought back for a printer that cannot be sent to (as the fork's `get_remembered_print_select`). "Print" opens "Send G-code to printer host" for the plate shown. A Bambu Lab printer is offered "Print plate" and not "Print" as well. **differs**: "Print host upload queue" is in the button's menu while an upload is going (the reference has it in no menu). File > Export > "Export G-code..." is the same export (section 17). **added** (twentieth pass): "Export plate sliced file" and "Export all sliced file" in the button's menu, in the reference's order (Print, the two sliced files, Export G-code file), as the fork offers them to every printer not Bambu Lab's (`available_print_actions`); "Export all sliced file" is on when every plate that holds something is sliced (`can_export_all_gcode`). **added** (device pass): for a Bambu Lab printer "Send to Bambu Connect" after "Export G-code file" (MainFrame.cpp l.2581), File > Export's send (section 17) for the plate shown. **added** (UltraNet pass): "Print plate" for a Bambu Lab printer, first in the menu and its default, opening "Send print job to" (section 4, "A Bambu Lab printer through UltraNet"). **added**: "Send" and "Send all" for a Bambu Lab printer (section 4, "Send to Printer SD card"). "Print all" the fork never offers (`available_print_actions`). **not yet**: "Send to Multi-device" (Bambu's cloud) |
| Ctrl+R slices the plate | `MainFrame` char hook l.771 | **added** |
| Warnings and errors of a slice as notifications | `NotificationManager` | **had**, moved to Preview: "About this print" on the stage keeps the three kinds apart (what is wrong with this print; what was settled without being asked; the settings this engine does not follow yet) |

### Files

| C++ | Where | Here |
| --- | --- | --- |
| "New Project" [Ctrl+N], "Open Project..." [Ctrl+O], "Recent projects" | `MainFrame::init_menubar_as_editor` l.3385 | **added** through the strip (section 5) and the File menu (section 17) |
| "Recent projects": wxFileHistory's list in the File menu, the full path of each ("1 /path/file.3mf"), the latest first; at most `max_recent_count` (18 unless set; MainFrame.cpp l.268, AppConfig.cpp l.533); kept as `recent_projects` in `app_config`, numbered "01", "02", …; a project file goes in when it is opened or saved (`set_project_filename`), a model only with the "recent_models" preference; off while the project slices or when it is empty; a file no longer there: "The project is no longer available." ("Error") | MainFrame.cpp l.3416–3434, `add_to_recent_projects` l.5024, `open_recent_project` l.5169 | **added**: kept in `settings.json` (section 8) as `recent_projects`, laid out as the reference lays it out; 18, the latest first, two spellings of one path one entry; a 3MF opened (not one open already) or saved goes first; an STL opened as a project does not (there is no "recent_models" preference). The submenu shows each path, cut at its start where it is long so its file name shows, whole in its tooltip; a file no longer there is struck through and, chosen, says "The project is no longer available." and, the box answered, is taken off the list. **differs**: the reference's box has one button, OK, but removes the entry only on Yes, so it never removes it (section 17, errors). No "Clear": the reference's menu has none (its Home page removes entries one at a time, there being no Home here) |
| "Save Project" [Ctrl+S] ("Save current project to file"), "Save Project as..." [Ctrl+Shift+S] ("Save current project as"): to the project file it was opened from, else (an STL, a new project, a project opened from a ZIP) through the save dialog, "Save file as:", "3MF files", "Untitled.3mf"; written as `SplitModel \| ShareMesh \| FullPathSources`; the project is then that file and saved; "Failed to save the project.\nPlease check whether the folder exists online or if other programs open the project file." | MainFrame.cpp l.3444–3458, Plater.cpp `save_project` l.21961, `get_export_file` l.15728 | **added** (`project_save`, `ui/save.js`): the keys and a project tile's "Save" / "Save as..." (below, section 5), the same rules and words; the file is the reference's project file (section 15). An STL opened as a project is saved as a 3MF beside it, its name offered. And (fifteenth pass) File > "Save Project" / "Save Project as..." (section 17). **differs**: in `--serve` the dialog is the page's own (a path is typed). What the file held that the save would not keep is listed and asked about first (this app's own question, the reference keeping all it reads). Each plate's pictures (`Plater::export_3mf` l.30124: lit, small, unlit, from above, to pick by) are saved with it, drawn by the 3D view (`coverPictures`): **differs**: only those of a plate that changed since its picture was made, the reference drawing all for every save; a save with no 3D view (the command line) keeps the pictures that still show their plates and leaves the others out |
| "Import 3MF/STL/STEP/SVG/OBJ/AMF/GLB..." [Ctrl+I] adds geometry to the project shown; dropping files on the window; "Open as project" / "Import geometry only" | l.3385, `PlaterDropTarget::OnDropFiles` l.13122 | **added**: File > Import > "Import 3MF/STL/STEP/SVG/OBJ/AMF/GLB..." and "Add" [Ctrl+I] put a 3MF's, an STL's or (fifteenth pass) an OBJ's geometry in the project shown (section 13). An SVG is made an object of its own (section 13, "SVG"), and one dropped on the view goes on the object under the pointer. The dialog's filter offers 3MF, STL, OBJ, STEP, GLB/glTF, AMF and SVG, what the engine reads. An AMF file (`edge-3mf`, `amf`; Format/AMF.cpp), plain or zipped, comes in with its objects where it puts them; differing from the C++, all of its units count, its rotations are in degrees unless Slic3r or an offspring wrote it, and its modifiers and support blockers come in as such. A STEP file (`edge-step`), opened, added or loaded as a part, first asks "Step file import parameters" (`ui/step.js`, `src/api/step.rs`; StepMeshDialog.cpp): "Linear Deflection" 0.001 to 0.1 (0.003), "Angle Deflection" 0.01 to 1 (0.5), "Split compound and compsolid into multiple objects", "Number of triangular facets" counted as they change, "Don't show again" (Preferences: "Show the step mesh parameter setting dialog."); all of it is kept (the reference puts both deflections back at every start), a count that fails says why, and a file whose names are not UTF-8 or whose solids are not closed says so. The strip's Open still opens a file as a project of its own (**had**), an OBJ too. Dropped on the window (`takeFiles`, `ui/scene-edit.js`): 3MF, STL, OBJ and STEP files, in the order of their names, the first 3MF before all; it is opened as a project of its own, or, with something in the project already, asked about first ("Drop project file": "Open as project" / "Import geometry only" / "Import with object settings", by "Load Behaviour"); further 3MFs give their models. File > Import asks it too of a project whose objects have settings ("Import project file"); with their geometry only the objects keep their filaments and paint, with their settings what a file from elsewhere may not set (scripts, hosts) goes and a filament there is not becomes the first, both said. A browser tells the page no path, and says so. The window takes several files at once, as a drop does, and they are put on the plate in one step. **differs**: with the geometry only, height ranges go too (the reference leaves them on, though its words say settings are not kept). **not yet**: AMF (XML, rarely used); dropping a ZIP or G-code |
| What is asked about files brought in: "Objects with zero volume removed"; "Object too small" ("… maybe in meters or inches"); "Multi-part object detected" for one file's objects at several heights; "Object with multiple parts was detected" for several files; "Object too large" | Plater.cpp `load_files` l.16515–16620, l.16762, `load_model_objects` l.16921 | **added** (`src/api/bringing.rs`, `crates/edge-engine/src/brought_in.rs`), for "Import", a drop and "Open project" with a file that is no project. **differs**: all of it is asked before anything is in the project, and one Undo takes all of it back; "Object too large" is asked once for an object, not for each copy; parts made of several files' objects keep their own names; a file that cannot be read is said after the others are in |
| A printer that has everything imported turned ("Preferred orientation"); "Auto-Drop imported models" off keeps the height in the file, never under the bed | `rotate_and_center_objects`, Preferences.cpp l.2793 | **added** |
| A project made for another printer goes on the one last selected or sliced with ("Keep my printer when opening project files", on unless turned off): its process settings go along, and what would reach over the edge of a smaller bed goes to its middle, plate by plate; not where it uses presets saved into it that the printer cannot use, which is said; "Keep project values" brings its own printer back | Plater.cpp `load_files` l.16290, l.16812, PresetBundle.cpp `project_presets_lost_on_printer`, PartPlate.cpp `center_layout_of_overflowing_plates` | **added** (`kept_printer`, called by the page once a project is open). **differs**: a printer counts as sliced with only when it is one of those added; an object with "Auto-Drop" on comes down to the bed when it is moved so |
| "Convert from inches" / "Restore to inches", "Convert from meters" / "Restore to meters" in the object's and the part's menu | GUI_Factories.cpp l.1556, Model.cpp `convert_units` | **added**: from a unit while no part selected was, back while all were; a copy's middle stays where it is |
| "Reload from disk" in the object's and the part's menu, "Reload All" in the plate's: the parts' files read again, a file that moved found beside the project or beside one picked, else asked for ("Please select a file"), another file taken in its place when wanted ("Do you want to replace it"); "Unable to reload:" | Plater.cpp `reload_from_disk` l.19110, `reload_all_from_disk` l.19568, Model.cpp `find_reload_from_disk_match` l.5020 | **added** (`src/api/reloading.rs`, `crates/edge-engine/src/reloaded.rs`): one Undo step. A part keeps its settings, its name, its filament, its place and its paint (laid on the new surface by place). **differs**: one that is alone in its object keeps the middle it stood about, one among others stands where the file has it; a file that cannot be read is told with the rest read; paint that cannot be laid on the new surface is told |
| "Replace with STL" in both menus ("Select a new file"): another file's one part in the place of the one selected; "Unable to replace with more than one volume" | Plater.cpp `replace_volume_with_stl` l.18966 | **added**, also from a STEP, OBJ or 3MF file. **differs**: painted triangles are laid out by place, not by number |
| "Separate" of a part, "Assemble Separately" of several: an object of their own where they stood | GUI_ObjectList.cpp `assemble_separately` l.3377 | **added**; off while no printed part would be left, and for an object of a cut. **differs**: every copy keeps what it had, each with an object beside it; the new object keeps the settings of the one it came from. "Auto-Drop" goes off for what stands over the bed, and that is said |
| OBJ: `v` and `f` (texture and normal numbers read past, a negative number counted back), a quad cut in two along its first corner, a face of five corners or more refused ("The file contains polygons with more than 4 vertices."), a solid wound inside out turned round; colours from `usemtl`/`mtllib` and vertex colours | `Format/OBJ.cpp` `load_obj`, `objparser.cpp` | **added** (`edge-mesh::obj`): the geometry, as the reference reads it; checked against the C++ slicer's `--info` on all 21 OBJs of its own tests (triangles and bounds, `crates/edge-mesh/tests/reference_obj.rs`). **differs**: a convex face of five corners or more is cut into a fan, as the quad is (only a concave one is refused); a face naming vertex 0 is refused (the reference takes it as its end-of-face mark and reads the faces after it wrongly); the colours are read too (next row) |
| "Obj file Import color", asked for an OBJ whose corners or materials have colours or whose materials are covered with a picture (`map_Kd`): "Specify number of colors:" (alike ones put together, 15 at most), "Cluster colors" each with a filament ("Map Filament"), "Quick set:" "Append" (a new filament for each), "Color match" (the one that looks most like it), "Reset"; "Keep color" adds one new filament; 16 in all at most | ObjColorDialog.cpp, ObjColorUtils.hpp, Model.cpp `paint_volume_from_face_colors` l.4180, `paint_volume_from_vertex_colors` l.3992, GLTF.cpp `sample_obj_textures` | **added** (`ui/file-colours.js`, `src/api/file_colours.rs`, `crates/edge-engine/src/file_colours.rs`), for "Import", a drop and "Open project": a part prints in the filament most of it takes and the rest is painted on (the reference: the first colour's); between corners of unlike colours a triangle is cut as the reference cuts it; one Undo step, new filaments with it. **differs**: asked once the model is on the plate, which stays plain when it is called off; the groups are the same each time for the same file (the reference's begin at random) and colours are rounded, not cut down; a face without a known material stays in the part's filament (the reference refuses the file); a material file is read from the model's own folder only, and so are the pictures. A picture (`edge-mesh::covering`) gives each of sixteen pieces of a triangle its colour, as there; the page reads it, so it may be of any kind the browser knows (there PNG and JPEG); the pieces' own colours are put together and each prints in its group's filament (there the triangles' colours are, and each piece takes the nearest of the filaments); `-s` and `-o` are followed (there passed over); one that cannot be read is named in the question |
| GLB / glTF 2.0: one object named after the scene or the file, a part for each primitive where its nodes put it, Z up; corners split at seams joined; colours of materials and corners; points and lines left out; nothing read off the network or outside the file's folder | `Format/GLTF.cpp` `load_gltf` | **added** (`edge-mesh::gltf`, `crates/edge-engine/src/gltf.rs`): the same meshes and the reference's own words for what it cannot read; the colours are asked about as an OBJ's are, all parts at once, with the pictures of materials (`baseColorTexture`), packed in the file or beside it; a length in metres is asked about ("Object too small"). **differs**: colours on corners and a picture go together, as the format has it (there the corners' alone count, so that a scan with white ones is white); a picture moved or sized by `KHR_texture_transform` is (there not). **not yet**: a picture turned by it (named as not read), files compressed with meshopt (refused, said) |
| Export: "Export all objects as one STL...", "Export all objects as STLs...": every object, every copy, its printed parts (no modifier, blocker, enforcer), placed in the project's coordinates, in mm, binary; negative parts cut out (CGAL), else the printed parts alone with "Unable to perform boolean operation on model meshes. Only positive parts will be exported."; "as STLs": into a folder ("Choose a directory"), a file for each object named by it, "(1)", "(2)" after a name taken | Plater.cpp `export_stl` l.25936, `get_export_file` (FT_STL, "Export STL file:") | **added** (`export_stl`, `export_stls`, `edge-engine::export`): the same meshes; written whole or not at all, never over a file without being told (the window's save dialog asks; in a browser the page asks, "Confirm Save As" / "The file %s already exists\nDo you want to replace it?"); a failure says why. Checked against the C++ slicer: its `--export-stl` of `mcbrim_test.3mf` and our "as STLs" give the same 16 objects, each with the same triangle count (85,046) and bounds to 0.001 mm, and its `--info` reads our one STL as 1,360,736 triangles, the sum. **differs**: an object whose negative parts cannot be cut out (a part that does not bound a volume) is named with the reference's sentence; a part that crosses itself is taken as it is and the boolean checked to add up, where CGAL's check refuses it (`edge-engine::export`); an object's name is made a file name (what a file system refuses put as `_`), where the reference writes `name` as it is and fails silently on "a/b" (section 17, errors); the copies stand where the project has them, the reference also taking each object's `origin_translation` off in "as STLs" |
| Export: "Export plate sliced file..." [Ctrl+G], "Export all plate sliced file..." (the sliced file, `.gcode.3mf`): the project without its model (`SplitModel \| WithGcode \| SkipModel`), each plate's G-code and its MD5, the pictures of every plate, the first layer's boxes, what the slice came to, the order filaments are taken up in; "Save Sliced file as:", "Gcode 3MF files", ".3mf" put on a name without it | Plater.cpp `export_gcode_3mf` l.25588, `export_3mf` l.26546 | **added** (twentieth pass, `export_sliced`, `edge-3mf::write_sliced`, `edge-engine::sliced_file`): the entries the reference writes, in its order (section 15, "The sliced file"); the pictures drawn by the page's 3D view. Also `edge slice --gcode-3mf` (without pictures) |
| Export: "Export Generic 3MF...": the project with every mesh in `3D/3dmodel.model` and without the production extension (`export_3mf` with `Silence` alone), "Save file as:" | Plater.cpp `export_core_3mf` l.25682 | **added** (`export_generic`, `edge_3mf::Layout::Core`): the project file's entries, but no `3D/Objects/` files, no `3D/_rels`, no `p:UUID`, each part a mesh of its own; the project stays the file it was. Also `edge save --generic`. Checked: the reference's `--info` reads our generic file of `mcbrim_test.3mf` (16 objects, 85,046 triangles each) exactly as it reads the project itself (all 208 lines alike) |
| Export: "Export as STEP..." [main menu; "File" of the objects' menus and of a part's]: the objects selected, or those on the plate shown, as a file of solids by name and colour; "Exporting STEP..."; what was written, open parts and parts left out are said | Plater.cpp `export_step`, Format/STEPExport.cpp `store_step` | **added** (`export_step`, `edge_engine::export_step`, `edge_step::write`; docs/COMPARING.md "Writing STEP files"). A part from a STEP file has that file's exact surfaces, while the file is where it was and the part was only turned and moved; the note says how many parts are exact and how many from their meshes, and why one from a STEP file is not exact. **Differs**: a mirrored or scaled one is flat faces, where the reference scales the surfaces too; one part alone can be written ("Export part as STEP..."); all notes are in the box, not four and a log |
| Export: Bambu 3MF, "Export && Open in Bambu Studio", preset bundles | the same | **not yet**: the Bambu exports (section 17 says what each waits for); preset bundles **added** (sixteenth pass). `edge save` (the command line) writes the same project file as "Save Project" |

## 3. Preview

| C++ | Where | Here |
| --- | --- | --- |
| The sliced toolpaths in 3D over transparent shells of the objects | `Preview::load_print_as_fff` (GUI_Preview.cpp l.659), `GCodeViewer` | **added**, in 3D: section 10, from the moves of the G-code (`toolpath`, `toolpath_moves`). Without WebGL2: one layer from above, drawn from the engine's own lines (`layer`), as before |
| View type list, in this order: "Line Type", "Filament", "Speed", "Actual Speed", "Acceleration", "Jerk", "Layer Height", "Line Width", "Flow", "Actual Flow", "Layer Time", "Layer Time (log)", "Fan Speed", "Temperature", "Pressure Advance" | `GCodeViewer::update_by_mode` l.1272, `get_view_type_string` l.106 | **added**: "Line Type", "Filament", "Layer Height", "Line Width" (first pass), and in 3D the rest, where the print was read back from its G-code (section 10) |
| The view type a print opens in: "Automatic" (Filament with several filaments, else Line Type) or "Last used" ("Default preview view type") | `apply_default_view_type` l.1248, Preferences.cpp l.2038 | **added**; the one picked in a project stays with it. A calibration opens in the view of what it varies, whatever is chosen (`calibration_view_type`): Pressure Advance, Temperature, Flow ("Max flowrate"), Speed ("VFA") or Jerk ("Cornering") |
| Legend, top right: fold button, G-code window button, the list | `render_legend` l.4120 | **added**: fold button and list; the G-code window's button (eleventh pass), "On/Off G-code window [C]" as its tooltip, the reference's button having none |
| "Line Type" rows in the order of the roles, only those in the print, each with the C++ colour; columns "Line Type", "Time", "%", "Usage", "Display"; a click on a row hides or shows it | l.4300–4645, `libvgcode/src/ViewerImpl.cpp` l.302 | **added**: the C++ order and colours (before: this app's own), a "Display" mark on each row, a click on the row toggles it (**had** as checkboxes). **not yet**: "Time", "%" and "Usage" for each feature; the roles the engine never makes ("Ironing", "Custom", "Support transition", "Wall over support", "Bottom surface over support") |
| "Supported overhangs" / "Unsupported overhangs" overlays | l.4802, `render_support_overhang_overlay` l.3274 | **added** in 3D (section 10) |
| Option rows: "Travel", "Wipe", "Retract", "Unretract", "Seams", "Filament changes" | l.4624, `append_option_item` l.4497 | **added** in 3D (section 10) |
| "Filament" view: a row for each filament used with "Model", "Support", "Flushed", "Tower", "Total"; "Filament change times" | l.4417–4864 | **added**: a row for each filament with its colour, to hide or show (**had**), and "Filament change times:". What each filament went into stands in lines under its row ("Total:", and "Model:", "Support:", "Flushed:", "Tower:" where it is more than one of them), not in columns, the legend being narrow |
| "Total estimation": "Total Filament:", "Model Filament:", "Cost:", "Prepare time:", "Model printing time:", "Total time:", "Show stealth mode" | l.5277–5390 | **added** in the legend: "Total Filament:" (m and g) and "Total time:", with how the time was worked out (**had** in the sidebar, as "Filament", "Time", "Travel"); "Model Filament:" where some of it is support, flushed or on the tower; "Cost:" in the "Line Type" and "Filament" views, as there, its [+] opening each filament's part (price a kilogram, and the split) and the machine's time at the printer's "Time cost" (`ui/costs.js`, `src/api/costs.rs`). **not yet**: prepare time, stealth mode. Each price says when it is yours ("your price", "your rate"); then "Assembly", "Object fee", "Part fee", "Setup fee", "Packaging", "Total cost" and "Markup", each where there is any, and "Selling price" under it all (`src/api/costs/pricing.rs`). By what is set now, whenever the plate was sliced. A file that does not say what it cost reads "not in file", or what the machine time and the fees come to |
| Vertical layer slider at the right: two thumbs (a range of layers), the layer's number over its height beside the thumb, hover shows a layer's time | `IMSlider.cpp` l.890–1230, `get_label` l.1723 | **added** in 3D: two thumbs, the same labels, one layer mode [L] (section 10). Without WebGL2, the first pass's slider: one thumb, always one layer. The pointer over the 3D slider says the layer's time (as the track's tooltip) |
| Up / Down move a layer; five with Shift or Ctrl; the mouse wheel over the slider likewise | `GLCanvas3D` l.5866, `IMSlider.cpp` l.1636 | **added** (before: arrows by one, PageUp / PageDown by ten; those two keys now go round the projects with Ctrl, as in the C++) |
| "Jump to Layer" (the slider's menu; Shift+G): "Please enter the layer number (min - max):" | `IMSlider::render_add_menu` l.1512 | **added**: the slider's menu and Shift+G |
| The slider's other menu entries, for the layer of the thumb taken up: "Add Pause" ("Insert a pause command at the beginning of this layer."), "Add Custom G-code" ("Insert custom G-code at the beginning of this layer."), "Add Custom Template" (only when the printer has `template_custom_gcode`), "Change Filament" with "Filament 1"… in their colours (with more than one filament; off unless the plate prints in one of them and is neither printed by object nor a spiral vase); greyed when printed by object | `render_add_menu` l.1512, GUI_Preview.cpp `update_layers_slider_mode` l.490 | **added** (eleventh pass; `layer_codes`, `layer_code_set`), the same entries, conditions and words. The item made is the reference's (`add_code_as_tick`, `add_custom_gcode`): a pause or a template only where nothing is set, custom G-code in place of whatever is there, a filament change over a filament change |
| A tick where something is set: marks across the track, the kind's label beside it ("Pause", "Custom", "Template", "Color"), its tooltip ("Pause: \"M600\"", "Custom G-code: \"…\"", "Custom Template: \"…\"", "Change Filament"), a delete icon at the selected tick; the slider's menu on a tick: "Delete Pause"; "Delete Custom Template"; "Edit Custom G-code", "Delete Custom G-code"; "Change Filament" and "Delete Filament Change" | `draw_ticks` l.703, `draw_custom_label_block`, `show_tooltip` l.817, `render_edit_menu` l.1569 | **added**: the same, with the reference's words. **differs**: a filament change's mark is in the filament's colour where the reference colours the track above it; the estimated time before a tick's tooltip is not shown (no layer times, see "Actual Speed"); a colour change or an unknown item (read from a file; the reference makes none) gets "Jump to Layer" alone where the reference's menu is empty |
| "Custom G-code": "Enter Custom G-code used on current layer:", a box of six lines, "OK" (off while empty) and "Cancel" | `render_input_custom_gcode` l.1323 | **added**, a dialog of the page's own (`#custom-gcode`); "Edit Custom G-code" opens it with the text that is there |
| What an edit of the ticks does: the plate's items set as a whole, the project modified, the plate's slice made invalid; not a step of the undo history (the handler takes no snapshot, and the undo stack keeps the objects, not `plates_custom_gcodes`) | Plater.cpp l.13532 (`EVT_CUSTOMEVT_TICKSCHANGED`), Model.hpp l.1727 | **added**: the same (`layer_code_set`, `layer_code_delete`); undo and redo leave the items as they are. **differs**: the plate is sliced again at once, so the change is seen; the reference waits for the slice button |
| "Compare slices (A/B)": a button at the slider | IMSlider.cpp l.1368 | **added** as an entry of the slider's menu, and in the View menu ("Compare Slices", below) |
| Horizontal move slider, the tool marker, the position window with its properties | `update_moves_slider` l.2331, GCodeViewer.cpp l.393–760 | **added** in 3D: the slider, the marker (an arrow) and the window's two lines (section 10). **not yet**: the table of a move's properties, a vendor's hotend model |
| G-code window [C]: the lines round the move the moves slider is on, that line framed, each with its number, the command, its words and the comment in colours of their own, a line over 55 characters cut to 52 and "..."; under the legend at the right; shown to start with and remembered (`show_gcode_window`); not scrolled, the wheel over the moves slider moving it | `GCodeWindow::render` l.877, `load_gcode` l.839, GUI_App.cpp l.1364, AppConfig.cpp l.297 | **added** (eleventh pass): the same lines, split and cut the same way, the line found by the move as the reference finds it (the move's own line, `gcode_id`); C and the legend's button; remembered by the page. The colours are the page's (`STYLE.md`). The wheel over the window moves the moves slider as over the slider. **differs**: where the legend leaves too little room under it (fewer than eight lines), the window stands at its left; it stops above "About this print" rather than covering it. How it stays quick: section 11 |
| "Select Plate" bar at the top left: a tile for each plate with its state (not sliced, slicing, sliced, failed); a click selects the plate and slices it if it is not sliced | `GLCanvas3D::_render_imgui_select_plate_toolbar` l.11656 | **added**: the same column of plates as in Prepare, with a tick for sliced, "…" for slicing and "!" for failed; a click selects and, in Preview, slices |
| Its first tile: "Slice all" with sliced/total while some are not sliced, then "All Plates" / "Stats", which opens "Statistics of All Plates" (each filament's use, "Total time:", "Total cost") | l.11656–11730, `render_all_plates_stats` l.3295 | **added**: the tile in both states; the statistics list each plate's filament and time and their totals, then each filament's use over the plates and "Total cost:", which opens as "Cost:" does |
| Canvas warnings: paths beyond the plate, beyond the height, conflicting paths | GLCanvas3D.cpp l.12998 | **differs**: the engine refuses to write G-code with toolpaths off the bed; the reason is shown under "About this print" |
| Printing a plate whose paths cross | the reference only shows it in red over the canvas (`_set_warning_notification`, `GCodeConflict`) and prints | **differs** (the owner's choice): "Print" in all its forms, and exporting the G-code or a sliced 3MF, first ask with OK and Cancel, Cancel the default, naming the two objects, or the prime tower, the layer and its height. The session asks (`src/api/crossing.rs`): `export`, `export_sliced`, `bambu_connect_send`, `bambu_send` and `print_send` answer `{ crossing }` until they are given its `slice`, a number each slice has of its own |
| "Auto slice after changes", with its delay in seconds | Preferences.cpp l.2891; Plater.cpp `schedule_auto_reslice_if_needed` l.17740 | **added** (`auto-slice.js`; off until asked for): while Preview is shown, the plate shown is sliced again when something it is sliced with has changed (`changed` in the strip's lines counts that), changes within the delay making one slice; a slice still running is given up first. **better**: a pause or a filament change set on the layer slider, and Undo, count as changes too; the C++ goes by the settings alone |
| "Dim lower layers in the G-code preview", "Dimmed layer brightness" | Preferences.cpp l.2656 | **added** in 3D (section 10) |
| "Color set": the default colours, or a set for eyes weak in green, red or blue, of the preview's scales, the axes, the pairs of the measure and cut tools, and the painting tools' brushes and overhangs | Preferences.cpp l.2584; `GUI_Colors.cpp` | **added** (`gl/colour-sets.js`); the pictures of plates and the prime tower's colours do not go by it, as in the reference |
| "Export Toolpaths as OBJ..." | MainFrame.cpp l.4950, GCodeViewer.cpp `ToolpathsObjExporter` l.2515 | **added** (`export_toolpaths`, `crates/edge-engine/src/toolpath_obj.rs`), in File > Export while Preview shows a print: the lines shown, from the layers and moves of the sliders, in the colours of the view, with the materials beside the model (`.mtl`). **differs**: for a slice too, where the reference has it in its G-code viewer's window alone; kinds of lines and filaments hidden in the legend are left out (the reference writes them all the same); lower layers dimmed in the view are not grey in the file; a line that turns right back on itself ends there (the reference's tube goes on twisted) |

### Compare Slices

Read in full: libslic3r `SliceCompare/Snapshot.cpp` and `Diff.cpp`, GUI
`SliceCompare/SliceCompareFrame.cpp` and `CompareCanvas.cpp`; Plater.cpp
l.20680. Here `crates/edge-engine/src/compare.rs`, `src/api/compare.rs`,
`ui/compare.js`.

| What | Where in the C++ | Here |
| --- | --- | --- |
| Every slice that ends is kept, the last eight of the session, as "P<plate> · <printer> · <time>" | `SnapshotStore`, Plater.cpp l.20680 | **added**; the project's name stands in it too once slices of more than one are kept. A slice outlives its project |
| "A:", "B:", a button between them ("Swap A and B"), "Browse..." at the end of each list ("Select a G-code or 3MF file"); "Slice something (or Browse…) to compare" with fewer than two slices | `build_ui`, `rebuild_pickers` | **added**. Of a 3MF the first plate's G-code, as there. The last eight files stay in the lists |
| "Compare with Previous Slice": the last two of the plate shown, else of the session, the older as A | `preselect_last_two` | **added**: of the plate of the project shown |
| "Estimated Time", "Filament", "Layers", "Max Speed", "Average Layer Time", each "a -> b  (delta)" | `update_header` | **added** as a table: A, B and the difference |
| "Settings Changes": "Key", "A", "B", "(none)" for one that is absent, a long value cut after 100 characters; without what only names a preset or a printer | `diff_configs` | **added**; a long value is read in full in its tooltip |
| "By Feature": "Feature", "Δ Time", "Δ Grams", "B Time", the most time first; the time is that of the lines at the speed they are written with | `diff_features` | **added**. **differs**: each line weighs as its own filament, not as the first |
| Layers go together up to 0.05 mm apart; one is changed when it takes 0.5 mm of filament or 0.5 s more or less, or lies over less than 85 % of the same ground; RELOCATED, GEOMETRY-CHANGED, SUPPORT-CHANGED, MATERIAL-ADDED-NEW-REGION | `diff_layers` | **added** |
| The layer picked, from above: in both, moved by up to 0.3 mm, in A alone, in B alone; the wheel zooms at the pointer, dragging moves | `diff_segments`, `CompareCanvas` | **added**, with what the colours mean under it; a double click shows the whole layer again |
| The strip of layers beside it, a mark for each that is not the same or has no counterpart; a slider beside that | `LayerTickStrip` | **added** as one control: click, drag, wheel, arrow keys, Page Up and Down, Home, End |
| "z=…", "Δt=… Δe=… overlap=…" and the marks; "Layer only in A", "Layer only in B", "Layer heights differ — showing coincident layers only; see Settings/Feature tabs" | `update_status_line` | **added** |
| "Show Biggest Change" (also where it opens), "Side By Side" | `jump_to_biggest_change`, `draw_side_by_side` | **added** |

### Center of Mass

Read in full: GLCanvas3D.cpp l.1290–1650 (`CenterOfMass`), libslic3r
`ConnectedBodies.cpp` (`solid_bodies`), GCodeProcessor.cpp l.6032–6100
(`add_object_mass`) and GCode.cpp l.3400–3560 (which object a line is of);
MainFrame.cpp l.4410. Here `crates/edge-engine/src/mass.rs`,
`src/api/masses.rs`, `ui/gl/masses.js`.

| What | Where in the C++ | Here |
| --- | --- | --- |
| "Show Center of Mass" in the View menu, for Prepare and Preview, off until turned on and remembered (`show_center_of_mass`) | MainFrame.cpp l.4412 | **added**, in the scene's View menu too; the page remembers it |
| Prepare: a ball in quarters at the centre of mass of each plate, each copy, and each piece of an assembly that nothing joins to the rest; always seen, through what it lies in, each kind of its own size and colours | `model_markers`, `render` | **added** |
| Each part weighs by its filament's density, 1.245 g/cm³ where it has none. An object of several parts, or with some cut out, is cut into 500 slabs: where parts overlap the later one prints | `model_markers`, `solid_bodies` | **added**. **differs**: while something is dragged the markers stay, and follow when it is let go; the C++ works them out on 100 slabs meanwhile |
| Not shown while a tool works on the surface: painting, cutting and the like | `render` | **added** |
| Preview: of the plate, with brim, raft and supports; of each copy's own lines; of what holds it up; of its pieces. The finished print faint, and full what is printed up to the top layer shown | `add_object_mass`, `render` | **added**. Of a G-code file opened, the plate alone |
| Skirt, prime tower and custom G-code count for nothing, the brim for the plate alone | `add_object_mass` | **added** |
| A marker pressed: "Plate center of mass", "Object …", "Assembly …", "Part …", "Support …", then "Finished print" or "Printed up to layer %1%", "Weight", "Volume", "Center in bounding box", "Bounding box size", "Moment of inertia" about the axes through the centre | `render_details` | **added**, on a card beside the marker |

### Surface Collision

Read in full: libslic3r `SurfaceCollision.cpp`, GUI `SurfaceCollisionView.cpp`;
MainFrame.cpp l.4422. Here `crates/edge-mesh/src/touching.rs`,
`src/api/touching.rs`, `ui/gl/touching.js`.

| What | Where in the C++ | Here |
| --- | --- | --- |
| "Show Surface Collision" in the View menu, for Prepare alone, off until turned on and remembered | MainFrame.cpp l.4422 | **added**, in the scene's View menu too ("Surface Collision"); the page remembers it |
| Every printed part of every copy against every other; no modifiers, negative parts or support blockers and enforcers | `SurfaceCollisionView::render` | **added** |
| Faces that lie on one another within 0.02 mm and 1°, facing each other: filled, seen from either part | `test_triangles`, `build_models` | **added** |
| Any other triangles that meet: a line, red where each part reaches more than 0.02 mm into the other there, else blue. The pieces are put together, a stretch of one kind under 1 mm within the other takes its neighbours', and points within 0.002 mm of the line are left out | `test_triangles`, `chain_segments` | **added** |
| Lines 2.5 pixels wide however near they are looked at | `add_strip` | **added**; corners are not mitred |
| Nothing drawn while a part is moved, until it is worked out again; nor while a tool works on the surface | `render`, `_render_surface_collision` | **added** |

### Realistic View

Read in full: GLCanvas3D.cpp l.10660–11110 and l.11404–11550,
Preferences.cpp l.2707, `resources/shaders/140/phong.fs`, `ssao.fs` and
`printbed_shadow.fs`; MainFrame.cpp l.4399. Here `ui/gl/shaders.js`,
`renderer.js` (`creases`, `seenByLight`), `scene.js` (`castShadows`).

| What | Where in the C++ | Here |
| --- | --- | --- |
| "Realistic View" in the View menu, for Prepare and Preview, and in the Preferences; off until turned on (`opengl_realistic_mode`) | MainFrame.cpp l.4400, Preferences.cpp l.2709 | **added**, in the scene's View menu too |
| "Phong shading", on: objects lit pixel by pixel, glossier, with a soft round window reflected | `phong.fs` | **added**, with the same lights and strengths |
| "SSAO ambient occlusion", off: the finished scene, in Preview too, darker in its creases | `ssao.fs`, `_render_ssao_pass` | **added** |
| "Shadows", off: on the plate, on other objects and on the object itself, from the light over the viewer's shoulder; Prepare alone; what is not printed casts none | `_render_shadows`, `printbed_shadow.fs` | **added**. **differs**: shadows fall on every plate, in the C++ on the one its bed is at; and there are none while a tool works on the surface, where the C++ keeps those on the objects |
| "Environment map": a studio picture reflected | `phong.fs` `env_reflection` | **not yet** |

### A G-code file

Read in Plater.cpp (`load_gcode` l.25465, `load_files` l.16818 and l.26490),
Config.cpp (`load_from_gcode_file` l.1828) and MainFrame.cpp
(`preview_only_hint` l.2499, `get_enable_slice_status` l.3134,
`get_enable_print_status` l.3240).

| What | Where in the C++ | Here |
| --- | --- | --- |
| A `.gcode` file is opened to be looked at: by name at the start, by "Open Project", or dropped on the window (one alone: "Only one G-code file can be opened at the same time.", "G-code files cannot be loaded with models together!", titled "G-code loading") | `load_gcode`, `load_files` | **added** (`src/api/gcode_file.rs`), a project of its own. Opened again it is shown, not read twice |
| A sliced file (`.gcode.3mf`) that holds no objects, only what was sliced: the same, on the first plate with something in it, each plate with its own G-code | `load_files`, `using_exported_file` | **added**; its pictures are not shown |
| Its settings are read from the block at its end and stand in for the presets: bed, filaments, colours, prices. Only what a file from elsewhere may set: no scripts, no other machine | `load_from_gcode_file` (80 settings at least, and a first line of EdgeSlicer, OrcaSlicer or Snapmaker), `UntrustedInput.cpp` | **added**; the block is enough, whichever slicer wrote it. **differs**: a file without one is shown too, on the chosen printer's bed, and it is said that what it takes and costs is not worked out |
| "The selected file:" … "does not exist." / "does not contain valid G-code." | `load_gcode` | **added**, in the status line |
| "Preview only mode: The loaded file contains G-code only, cannot enter the Prepare page." | `show_preview_only_hint` | **added**, in the status line |
| Prepare: "… will be closed before creating a new model. Do you want to continue?" (Yes, No) | `preview_only_hint` | **added** |
| Preview: every view, slider, figure and the G-code window as for a slice; the times are worked out anew from the moves; what it costs by the prices in the file alone, with your fees and markup | `reload_print` | **added** |
| Off: slicing, saving, the items added at a layer, "Supported overhangs" and "Unsupported overhangs" | l.2660, l.3134, IMSlider.cpp l.266, GCodeViewer.cpp l.97 | **added** |
| "Export G-code file" writes it again as it is | `get_enable_print_status` | **added** |
| "Print" / "Send": a file opened can be sent to the printer | `send_gcode` | **not yet**: export it and upload it on the printer's page |

## 4. Device

| C++ | Where | Here |
| --- | --- | --- |
| The tab "Device" holds one of three panels, by the printer preset selected: Bambu's monitor (`MonitorPanel`: "Status", "Storage", "Update", "HMS") for a Bambu printer on Bambu's network; Flashforge's own pages; for every other printer a web view (`PrinterWebView`) | `MainFrame::show_device` l.1906, `Sidebar::update_all_preset_comboboxes` (Plater.cpp l.4576), `libslic3r/PresetBundle.cpp::use_bbl_device_tab` l.723 | **added**: the tab follows the printer of the project shown (its preset, or the printer the project was saved with) |
| The web view loads the printer's own page: `print_host_webui` if the preset has it, else `print_host`, with `http://` put in front; a Snapmaker U1 gets Snapmaker's bundled device page, driven over MQTT or a websocket; a device picked from the per-model "Devices" list comes before the preset's address | Plater.cpp l.4304–4430, `MainFrame::load_printer_url` l.5286, `Utils/PrintHostDevices` | **added** (twelfth pass): the printer's page at "Device UI", else "Hostname, IP or URL", `http://` put in front, in a frame of its own (below, "The printer's page in the app"); the device picked, else the preset's. The frame is first pointed at the printer when Device is looked at. **differs**: a U1 shows its own page at its address, not Snapmaker's bundled page (that page and its MQTT pairing are not in the source). A device picked from "Devices" comes first (devices pass) |
| With no address: a page "Printer Connection" — "Please set up your printer connection to view the device." | `resources/web/orca/missing_connection.html` | **added**: the same words, the preset's facts, and "Connect to printer", which opens "Physical Printer" |
| The API key is put into every request of the page (`X-API-Key`) | `PrinterWebView::SendAPIKey` l.473 | **not yet**, on purpose: the key is never handed to a page the app does not control. What it would take: a page that needs the key (a Moonraker with keys on, for its own page) would be shown through the session, which would fetch the printer's page and its requests itself and add the header, a proxy for one origin; or in the window, a second web view of the printer alone with a request hook (Tauri's `on_web_resource_request`, not on every platform). The page is told only whether a key is set, never the key |
| Bar over the page: "Printer page" / "Storage" (the G-code files on the printer: "Name", "Print time", "Filament", "Size", "Modified"; "Print", "Delete"), and "Printer:" to pick among several printers of the model | `PrinterWebView.cpp`, `Utils/PrinterStorage.cpp` l.337, `PrinterStoragePanel.cpp` | **added** for a U1 (twelfth pass) and (device pass) for **every "Octo/Klipper" printer**, which the reference asks as a Moonraker (`target_for_host`: `octoprint`, `moonraker`): "Files on %s", "Sort by" ("Newest first", "Oldest first", "Name", "Size"), "Refresh", the columns "Name", "Print time", "Filament" (each file's `server/files/metadata`: `estimated_time`, `filament_total`, `filament_weight_total`, `filament_type`, written as `format_duration` and `format_filament` write them), "Size", "Modified"; the list as `parse_file_list` makes it (`.gcode`, `.g`, `.gco` printable, `.bgcode` and `.3mf` listed and not started, hidden folders left out). "Delete": "Delete file" / "Delete \"%s\" from %s?\nThis cannot be undone.", "Deleting %s...", "Deleted %s.", "%s was already gone from the printer." (404), "Could not delete \"%s\"."; "Print": "Asking the printer whether it is free...", then "The printer is printing." / "The printer has a paused print." with the file and "Finish or cancel that job before starting another one.", else "Start printing \"%s\" on %s?" with "Print time", "Filament" and "The file prints exactly as it was sliced. Make sure the build plate is clear and the filament the file was sliced for is loaded.", "Starting %s...", "Print started: %s. Follow it on the printer page." or "The print of \"%s\" did not start."; the printer is asked again just before it starts. An OctoPrint that is not a Moonraker answers 404: "Storage is not available for this printer."; another host type shows the tab with the reference's reason (Flashforge, PrusaLink, the rest). The address, a button to load the page again, and "Connect to printer" in the bar; and (device pass) the printer's state, next row. **added** (device-pages pass 2): the details pane, the pictures (`metadata`'s `thumbnails`, fetched by the session and handed over as data), the keys (Enter, Delete, F5), "Storage" for the Centauri Carbon (SDCP commands 258, 259, 128: `ElegooSdcpFiles.cpp`, with its CANVAS start check) and for a Bambu Lab printer (ULTRANET_BRIDGE.md section 15, proposed); below, "Storage, its details, and Bambu's later parts". **added** (devices pass): "Printer:", below |
| The printer's state: the reference's phone hub and Printers tab ask a Moonraker printer `printer/objects/query?print_stats&display_status&virtual_sdcard&heater_bed&extruder…`, work the percent out as the U1's own device page does (the share of the G-code body read, `gcode_start_byte`..`gcode_end_byte` of the file's metadata, else `display_status`, else `virtual_sdcard`) and the time left as the slicer's estimate scaled by it | `SnapmakerLan.cpp` `status` l.795, `Utils/MoonrakerProgress.cpp`, `RemoteControl.cpp` `describe_hosts` | **added** (device pass) in Device's bar, for a U1 and every "Octo/Klipper" printer, asked every 3 s while Device is looked at: "Idle", "Printing", "Paused", "Finished", "Canceled", "Error", the file, the percent, the time left, "Layer" n/m, "Bed" and the toolheads being heated, °C; "Offline" (and why, as its tooltip) when it does not answer. **differs**: the reference shows none of this on the desktop's Device tab for a print host (its U1 page is Snapmaker's bundled page over MQTT; another printer has its own page); it is what its Printers tab and phone show. Only asked, never told: no pause, resume or stop here (the reference's Printers tab offers them for the preset's own Moonraker host). **changed** (device-pages pass): a U1 and every Klipper or OctoPrint printer behind "Octo/Klipper" have the native Device page ("Status" first), and this line over its tabs |
| What the tab shows of the printer itself | the preset | **added**: name, vendor, model, nozzles, bed and height, G-code flavor, bed type in force, "Host Type" |
| Where the address is set: "Physical Printer" ("Print Host upload": "Host Type", "Hostname, IP or URL", "Device UI", "Authorization Type", "API Key / Password", "HTTPS CA File", "User", "Password", "Test", "Browse ..."), and the "Devices" list for several printers of one model | `PhysicalPrinterDialog.cpp` l.127, l.596, `PrintHostDevicesDialog.cpp` | **added** (twelfth pass, `ui/hosts.js`): "Physical Printer" with "Print Host upload": "Host Type" (the types this app can send to, "Octo/Klipper" and "Elegoo Link", and the one in force if it is another, marked "(not yet)"), "Hostname, IP or URL" with "Test", "Device UI", "API Key / Password" (a field that shows only that a key is set; "Clear"), "HTTPS CA File" with "Browse ..." and the reference's hint; the reference's tooltips; "Test" tries what is typed before it is kept and says "Success!" and the host's own sentence, or its failure. Opened by "Connect to printer" on the Printer card (the fork's icon, `set_connection_tooltip`) and from Device. **changed** (devices pass): the icon opens "Devices", as the fork's does, and these fields are a device's, with its "Name"; there is no "Edit connection", for a preset's own is not edited here. **not yet**: "Authorization Type", "User", "Password" (shown by the reference for PrusaLink only, which is not built), "Browse ..." for the address (Bonjour discovery), "Printer" (`printhost_port`, Repetier and Obico), "Ignore HTTPS certificate revocation checks" (Windows) |
| Where it is kept: the user's printer preset, and `<datadir>/hub/print_host_devices.json`; never the project (a saved 3MF has `print_host`, `print_host_webui`, `printhost_apikey` and the rest taken out, and they are ignored on load) | `libslic3r/Preset.cpp` l.1394, l.2710, `PresetBundle::full_config_secure` l.3220 | **differs**: kept for each printer model in this app's data folder (section 8), the key in the secret store; never in a project, which this app never writes them to. A model without a device uses its preset's (forty-seven vendor presets carry an address, for example Volumic's `192.168.0.60`) |
| Sending: "Send G-code to printer host" ("Upload", "Upload and Print", the file name, "Switch to Device tab after upload."), and "Print host upload queue" | `PrintHostDialogs.cpp` l.515, l.1532, l.2358 | **added** (twelfth pass): "Send G-code to printer host", "Upload to Printer Host with the following filename:", the name offered as the reference offers it (the printer's `filename_format` filled in, `{print_time}` with the slice's time, folded to ASCII, the stem selected), "Please do not include the special characters …", the two questions before sending ("The filename '%s' contains special characters …", "Upload filename doesn't end with \".gcode\". …"), "Unload filaments after print" for Snapmaker's tool changers (ticked as the preset's `unload_filaments_at_end`), the Centauri Carbon's "Time-lapse", "Heated Bed Leveling", "Textured Build Plate (Side A)" / "Smooth Build Plate (Side B)" (the side the project's bed type means, and "The selected bed type does not match the file. …" when another is picked; the two ticks remembered), "Switch to Device tab after upload." (remembered), "Upload", "Upload and Print", "Cancel". The bytes sent are those "Export G-code file" writes. The queue: "ID", "Progress", "Status" ("Queued", "Uploading", "Error", "Canceling", "Canceled", "Completed"), "Host", "Size", "Filename", "Message", "Cancel selected", "Show error message", "Close"; one file after another; an error is shown as it happens ("Error uploading to print host:"). **differs**: the Centauri Carbon's options are in the same dialog under its name, with the two buttons (the reference's Elegoo dialog has an "Upload and Print" tick and one button); the queue says when a print was started. **added** (2027-01): a Flashforge printer's "Leveling before print", "Time-lapse", "Flow dynamic control", "First layer inspection" and "Enable IFS" with the slot of each filament, and the sliced file (`.gcode.3mf`) in place of the G-code, below, "Flashforge". **added** (device pass), for "Upload and Print" to a U1: the toolhead of each filament, and the U1's own page's "Print Preferences" ("Auto Leveling", "Extrusion Flow Calibration" with its explanation, "Time-lapse Camera"), below, "A print on a U1". **not yet**: the "Group" and "Upload to storage" lists (Repetier, PrusaLink), the QIDI and Creality options; "Ongoing uploads" asked when the window closes **differs**: with a U1's nozzles not alike (sizes or flows) each filament is offered the toolhead it was sliced for, not the nearest colour, and one with another nozzle is refused |
| Bambu monitor: camera, "Printing Progress", "Pause" / "Resume" / "Stop", temperatures, AMS, speed; needs the network plug-in (Bambu's, or the owner's own UltraNet) | `Monitor.cpp`, `StatusPanel` | **added** (UltraNet pass), for a printer in LAN mode through the UltraNet bridge (below, "A Bambu Lab printer through UltraNet"): the printer picked among those added, "Printing Progress" (the file, the bar and percent, the state, "Layer: %d/%d", the time left as `get_bbl_monitor_time_dhm` writes it), "Pause" / "Resume" at once and "Stop" after "Cancel print" / "Are you sure you want to cancel this print?", nozzle, bed and chamber temperatures, the AMS trays (name, type, colour, the one in use). Re-dialled when the session is lost. **not yet**: the camera, speed, fans, lights, HMS, "Storage", "Update", the AMS's humidity and drying, the printer's parts. **added** (device-pages pass): speed, fans, lamp, temperatures set, axes, extruder, HMS, the versions of "Update", on the one Device page (below) **added** (monitor pass): the page has the reference's places, in this app's own look with icons of its own: "Camera" over "Printing Progress" (the bar with round "Pause" and "Stop", the stage, "Estimated finish time: "), and "Control" beside them with the temperatures, "Speed", "Lamp" and the fans as buttons, the ring of the axes, the bed, the extruder in the filament's colour, and the AMS as cans filled as high as there is left, "Load", "Unload" and "AMS Settings" under them. **not yet**: the plate's picture and the camera's own switches (recording, timelapse, resolution), as the bridge has no camera |
| Next to Device: "Stream" (cameras: `stream_center.html`, a page of the app's fed through the phone hub's relay: go2rtc for RTSP and ONVIF, MJPEG for Bambu P1, Elegoo's camera relay, Flashforge's `:8898/detail` probe) and "Printers" (every printer at a glance: the saved print-host devices of every model probed over Moonraker or PrusaLink, Elegoo's SDCP, the LAN Snapmakers, the Bambu printers of the device manager, with pause, resume and stop; `monitor.html`, `printer_cards.js`) | `StreamPanel.cpp`, `PrintersPanel.cpp`, `PrinterRowsBridge.cpp`, `RemoteAccess.cpp` `api_printers` l.2131 | "Printers" **added** (devices pass; `src/api/all_printers.rs`, `ui/all-printers.js`): a card for each device of every model, each Bambu printer added and the account's others, with its state, file, progress, layer, time left, temperatures, what it holds and its own message; "Pause" / "Resume" and "Stop", asked first with the printer's name; how many print, are paused, wrong or offline; sorted by "Status" (what wants a look first) or "Name", remembered. Each printer is asked on a thread of its own, only while the page is looked at, and one that did not answer is left alone for ten seconds, so it holds up none of the others. **differs**: what is read and sent is Device's own (`device_read`, `device_command` with `row`), so an OctoPrint is read and told what to do as well (the reference asks Moonraker, PrusaLink and Elegoo's printers there); UltraNet holds one Bambu session at a time, so one Bambu printer is live and the others have "Connect", an account's not added by address saying only whether it is online; a printer whose key is in the system's store is asked after "Connect", unless the store was read this run (looking at a page asks the person nothing). **not built, by decision**: printers found on the network, a Snapmaker account's. **not yet**: a Centauri Carbon 2 (Device has no page for it either; its card says so), the plate's picture, fans, a nozzle rack, groups, "Rename" and "Remove" on the card ("Devices" does both for a print host; Device's Bambu bar removes). "Stream" **not yet**: a later pass (the owner's decision of 2026-11-13) |
| The mobile hub (`RemoteHub.cpp`: phone access, its link, the hub's printer list and send) | `RemoteHub.cpp` | first stage under way (the owner's decision of 2026-12-30; before, not built): View > Mobile Hub turns it on and off, shows the code and the link, makes a new link, asks about a phone that wants in, and forgets phones; a paired phone sees the printers of "Printers", what happened, and the cameras that send single pictures, and pauses, resumes, stops and sets them (`crates/edge-hub`, `src/api/mobile_hub.rs`, `ui/mobile-hub.js`). Not yet: its pages for a browser, sending, reaching it from outside the network, notifications |
| The Snapmaker account: the Account menu's "Snapmaker: <name>" / "signed out", "Log in to Snapmaker Account...", "Log out of Snapmaker Account"; the sign-in dialog ("Login", 650 x 840, `id.snapmaker.com?from=orca`, `.cn` for China), whose `token=` is looked up before anybody is signed in; the account's U1s; the U1's cloud connect through Snapmaker's MQTT broker | MainFrame.cpp l.3815-3835; `WebSMUserLoginDialog.cpp`; `SnapmakerSilentLogin.cpp`; GUI_App.cpp `sm_finish_sign_in`, `sm_request_user_logout`; `SSWCP.cpp`; the bundled page (`resources/web/flutter_web`) for the list of printers | the sign-in, sign-out and the list **added** (the owner's decision of 2026-12-28, in place of that of 2026-11-13; `src/snapmaker`, `src/api/snapmaker_account.rs`, `ui/snapmaker.js`), in Device for a project on a U1. Signed in, the button at the left is the account's name, with "Refresh" and "Log out" in its menu; signed out it is "Log in", with nothing else said. The window goes to the sign-in host and to those its buttons sign in through (Google, Apple, Facebook, GitHub), and a token is not read from an address of theirs (the reference goes anywhere, and takes a `token=` from any address); a site it did not show is said once the window is closed without a sign-in. The token is kept in the system's store and used until the service refuses it; the window's cookies go with the window (**differs**: the reference signs in from its cookies at each start, with a preference for it). The region is picked beside the button, the app having none of its own. Status, control and the camera of one of them: **added**, with the page, the readings, the questions and the commands of a U1 on the local network: they stand in Device's "Printer:" after those added by their address (the first one online is shown where none is added), without the printer's time-lapses (a film is played from its own address); "Storage" and Status's "Files" are those of a U1 on the local network, listed by `server.files.list_page` with the pictures from `server.files.thumbnails_base64` and deleted by `server.files.delete_file`, as the bundled page and MoonRaker.cpp ask for them (what the slicer wrote is read for the newest 40), and their Moonraker calls go as JSON-RPC through the account's broker (`src/snapmaker/broker.rs`, `mqtt.rs`, `src/hosts/over_rpc.rs`), whose certificate is checked for its name as well (**differs**: the reference does not, MQTT.cpp l.213) and whose key stays in memory. A connection is made when a printer is asked, given up after two minutes unused, made again at once after the first break and then with a growing wait, and opened anew where a printer stays silent (the bundled page reconnects three times, 3 s apart); meanwhile Device says "Connecting...", then "Offline, trying again..." with "Try again" beside it, which waits for nothing. No question a printer was sent is sent again by itself. The camera's encrypted picture is opened where the printer says how (`src/device/sealed.rs`), once a second; older firmware does not, and is refused. Sending a plate to one of them: **added** (`src/snapmaker/send.rs`): the send dialog's "Printer:" has the account's after those added by their address, with the toolheads and the preferences as on the local network; the file goes to the storage Snapmaker's service names, in parts of 5 MiB when it is longer, and the printer is told to fetch it (firmware 1.3.0 and newer in one call with the toolheads in it, older with the G-code of the local network first). "Unload filaments after print" is refused for the newer firmware: what stands for it there is not known. The printer's own files through the account: **not built yet**. Tried against stand-ins only, never against Snapmaker's service or a printer |
| "Print history": each plate's sends and exports (time, "Sent to printer", "Sent and started", "Uploaded only", "Exported to file", the printer, the connection, the file), kept in the project (`print_history`), recorded by every send path when it succeeded (`PlateHistoryRecorder::record`), shown in "Print history - %s" with "Clear history", "Not printed yet" and "This plate was changed after it was last sent to a printer." | `PlatePrintHistoryRecorder.cpp`, `PlatePrintHistoryDialog.cpp`, `PlatePrintHistory.cpp`, Plater.cpp l.32931 | **added** (print history pass; `print_history.rs`, `plates.js`): on a plate's list go "Export G-code file", "Export plate sliced file" and "Export all plate sliced file" (each plate in it), a file sent to OctoPrint, Moonraker, Elegoo, a U1 and multiACE, a plate sent to a Bambu Lab printer over LAN, and one handed to Bambu Connect once that was opened. Kept in the project file as the C++ application writes and reads it (`edgeslicer_print_history`, the newest 50 of a plate), never in a sliced file or a Bambu 3MF; it goes with its plate when that is moved and when undo brings it back, and undo takes nothing off it. What a plate would be sliced from is told by the reference's own number (`plate_input_fingerprint`), so each application says rightly of the other's sends that the plate was changed. **differs**: a plate is taken down as it leaves, not as the send ends, so one moved or changed meanwhile gets its own entry; a printer's address or serial number is never put in a name's place (its model is); in a browser (`--serve`) Bambu Connect is not opened, so nothing is put down of it |
| "Devices": several printers of one model, by address ("Add", "Edit", "Remove", "Test", "(last used)", a "Status" column), kept per printer model in `<datadir>/hub/print_host_devices.json`, the send dialog and Device preselecting the one last sent to | `Utils/PrintHostDevices.cpp`, `PrintHostDevicesDialog.cpp`, `PrintHostSendDialog::build_device_ui`, `PrinterWebView::set_devices` | **added** (devices pass; `hosts::kept`, `ui/hosts.js`): the list of each `printer_model`, shared by every preset of it (a preset without a model has its own). "Connect to printer" opens "Devices"; "Add" and "Edit" open the connection with "Name" over it; "Remove" asks "Remove "%1%" from this printer's devices?"; "Test" tests the row. "Printer:" over Device's page and in the send dialog, where there are several; the one last sent to or picked is offered next ("(last used)"). Everything that reaches a printer names the device it is for (Device's page and commands, "Storage", the U1's toolheads, the send, multiACE's inbox, "Sync Filament Information"); one no longer in the list is refused, never replaced by another. A job in the queue keeps the device it was made for, whatever is picked, edited or removed after. **differs**: "Status" says what each printer is doing, each asked on its own (the reference's column always says "unknown"); the keys, and a user and password typed in an address, are in the secret store, not in the list's file; each device has its own "Device UI"; one address typed two ways is one printer; a preset's own address is used while its model has no device and is not put in the list (forty-seven vendor presets carry one nobody typed). **not yet**: "Authorization Type", "User", "Password", "Serial Number" (host types not built), "Capture Canvas data". **not built, by decision**: "Find on network" |

### One Device page for every printer family (device-pages pass)

**The owner's decision of 2026-11-15**: the Device tab gives every printer
family a native Device page, built on the Bambu monitor's layout, instead of
each family having something different. This goes beyond the reference for
every family but Bambu: the reference shows a print host its own web page
(`PrinterWebView`), a U1 Snapmaker's closed bundled page, a Flashforge its own
pages. It is a deliberate difference, said again for each family below. The
printer's own web page stays, as the tab "Printer page", wherever the
reference shows it (every print host), and the key is still never handed to
it.

**What the reference shows, by family, and where.**

- **Bambu** (`Monitor.cpp` `MonitorPanel`): tabs on the left, "Status"
  (`StatusPanel`), "Storage" (`MediaFilePanel`), "Update" (`UpgradePanel`),
  "HMS" (`HMSPanel`, the tab's name untranslated), the printer picked in the
  header above (`SideTools`, `SelectMachinePop`). Every command is MQTT JSON
  (`MachineObject::publish_json`; G-code as `{"print":{"command":"gcode_line","param":...}}`).
- **Flashforge** (`GUI/FlashForge/*`, `FFUtils.cpp`): a device list and a
  page per printer ("Info and Control", "Temperature & Control", lamp,
  filter, the IFS slots, "Local File List"); every command goes through the
  closed `FlashNetwork.dll` (`Com*` calls), whose HTTP paths are not in the
  source; its strings are not in the catalog. No jog, home or extrude is
  shown (the classes exist, nothing builds them).
- **Snapmaker U1**: `resources/web/flutter_web`, a closed Flutter page over
  MQTT through `SSWCP.cpp` (not run here; its English catalog
  `assets/assets/i10n/en.json` read): "Heated Bed Temp." (0-100 °C),
  "Extruder Temp." per toolhead, "Print Speed" (50-150 %), "Led", "Main
  Cooling Fan Speed", "Assist Cooling Fan Speed", the purifier, Pause /
  Resume / Cancel ("Cancel printing Do you want to cancel the printing task
  ?"), jog / home / extrude / park as G-code (`printer.gcode.script`),
  "Camera", "Local Files" / "U-disk Files" / "Time-lapse Videos". The
  fork's own C++ for a U1 on the LAN (`SnapmakerLan.cpp`, `RemoteSend.cpp`,
  `Utils/MoonrakerProgress.cpp`, the phone hub's `DeviceControls.hpp`)
  speaks Moonraker: `printer/print/pause|resume|cancel`,
  `SET_HEATER_TEMPERATURE HEATER= TARGET=` (U1 bed 100, toolhead 300),
  `M220 S` (10-300), `SET_LED LED=cavity_led WHITE=`, `M106 S`,
  `SET_FAN_SPEED FAN=cavity_fan SPEED=`.
- **Every other print host**: `PrinterWebView`, the printer's own page,
  with "Printer page" / "Storage" over it (`PrinterStoragePanel`, Moonraker
  hosts, the U1, the Centauri Carbon). The fork's Printers tab and phone hub
  read a status of Moonraker, PrusaLink (`PrusaLinkStatus.cpp`, read only),
  SDCP (`ElegooSdcpMonitor.cpp`: status, pause 129, stop 130, resume 131,
  fans and light 403, camera 386) and the Centauri Carbon 2.

**Every control and reading of the Bambu page, and what each needs.**

| The reference | Message ids | Data / command | Here |
| --- | --- | --- | --- |
| Header: printer, online / connecting / failure lines | "No printer", "Connecting...", "Failed to connect to the printer", "Access code refused: re-enter it" | the LAN session | the printer list, Add, Remove, Connect of the UltraNet pass, kept |
| Camera: live view, record, timelapse, storage icons, "Camera Setting", "Go Live", "Switch Camera View" | "Camera", "Timelapse", "Video", "Storage", "No Storage", "Go Live" | `bambu:///` URLs to Bambu's closed `BambuSource`; `ipcam_record_set`, `ipcam_timelapse`, `ipcam_resolution_set` | live view **built** (ULTRANET_BRIDGE.md section 15.1), JPEG or H.264, shown as data; with an older bridge the card says which method is missing. Record, timelapse and the camera settings not built |
| "Printing Progress": thumbnail, file, percent, "Layer: %d/%d", time left (`get_bbl_monitor_time_dhm`), "Estimated finish time: ", the stage (`get_stage_string`, 35 stages) | as named | `subtask_name`, `mc_percent`, `layer_num`, `total_layer_num`, `mc_remaining_time`, `stg_cur` | built; the thumbnail of a plate sent from here, or out of the 3MF on the card (section 15.2) |
| "Pause" / "Resume" (no question in the reference), "Stop" ("Cancel print" / "Are you sure you want to cancel this print?") | "Pause", "Resume", "Stop", "Cancel print" | `{"print":{"command":"pause"|"resume"|"stop"}}`; RUNNING / PAUSE / either | built; **differs**: Pause and Resume are asked too (owner's safety rule: everything that makes a printer act is confirmed) |
| Error line, "Clear" | "Clear" | `print_error` | built as a line; "Clear" only hides it (the reference sends nothing either) |
| Nozzle, bed, chamber: now and target, typed | (icons) | `M104 S`, `M140 S` as `gcode_line`; chamber `set_ctt` only with `support_chamber_temp_edit`; clamped to 300 / 120 / 60 | built (confirmed); chamber settable only when the printer reports `support_chamber_temp_edit` |
| Fans "Part", "Aux", "Cham", 0-100 % in tens | "Part", "Aux", "Cham" | `M106 P1|P2|P3 S0..255`; readings `cooling_fan_speed`, `big_fan1_speed`, `big_fan2_speed` (0-15 steps) | built; Aux / Cham drawn when `support_aux_fan` / `support_chamber_fan` |
| Speed: "Silent", "Standard", "Sport", "Ludicrous" | as named, "This only takes effect during printing" | `print_speed` `param` 1-4; `spd_lvl` | built |
| "Lamp" | "Lamp" | `ledctrl` `chamber_light` on/off; `lights_report` | built |
| Axes: ±1 / ±10 mm X, Y, "Bed"/"Z", home | "Bed", "Go Home", the RecenterDialog text | `G91 G1 ... F3000`, Z F900 as `command_axis_control` writes it; `G28`; `home_flag` | built; refused while printing and not paused |
| "Extruder" up / down, "Unload" | "Extruder", "Please heat the nozzle to above 170°C before loading or unloading filament.", "Still load", "Still unload" | `M83 G0 E±10 F900`; "Unload" `ams_change_filament` 255 | built (with the 170 °C question; "Unload" as `can_unload_filament` shows it) |
| "Calibration", "Print Options", "Printer Parts" | as named | `calibration`, `xcam_control_set`, `print_option`, `set_accessories` | **built** (below) |
| AMS: trays (type, colour, remain, active), humidity, "Load" / "Unload", "AMS Settings", drying | as named | `ams` block; `ams_change_filament`, `ams_user_setting`, `ams_filament_drying` | **built** ("The AMS on Device", below) |
| "HMS": level, text, code | "Fatal", "Serious", "Common", "Info", "Unknown" | `hms` [{attr, code}] in the report, the text from `resources/hms/hms_<lang>_<serial prefix>.json` | built (the contract carries it) |
| "Update": model, serial, versions, "Update firmware" | "Model:", "Serial:", "Version:", "Update firmware", "Updating", "Update failed", "Update successful", "Are you sure you want to update? This will take about 10 minutes. Do not turn off the power while the printer is updating." | `info.get_version` answer (`module`); `upgrade_state` of the reports; `upgrade_confirm` (`command_upgrade_confirm`) | versions built; "Update firmware" **built against the proposal** (section 15's `firmware_upgrade`): offered only when the printer reports it found a newer firmware (`dis_state` 1), the versions shown in the question, the version shown checked again, refused while a job is on the printer, never automatic; unavailable, with why, on a bridge of protocol 1.0. **differs**: the reference lets the button be pressed while printing (the printer decides); here it is refused. The cloud's firmware list (`upgrade` `start` with a URL) is not built |
| "Storage": timelapse, video, model files; "Delete", "Download", "Print" | as named, "Do you want to delete the file '%s' from printer?" | Bambu's closed `BambuSource` tunnel (port 6000) | list and "Delete" **built against the proposal** (section 15's `files_list`, `files_delete`), in the same Storage tab as the print hosts with a Timelapse / Video / Model choice; the file a print is on is not deleted; unavailable, with why, on a bridge of protocol 1.0. "Download" and "Print" not built (the reference itself says its storage browser needs BambuSource, which its plug-in does not include: MediaFilePanel.cpp l.464) |

**The design.** One page (`ui/device.js`), drawn from what the session says a
printer can do. The Rust side has one adapter trait (`src/device/`:
`Device`, with `caps` (what is drawn), `read` (the readings) and `command`),
and an adapter per family; `src/api/device.rs` is the session's side
(`device_info`, `device_read`, `device_command`). The page shows:
"Status" (progress and the Pause / Resume / Stop buttons, the camera where
the family's API gives one this page can show, temperatures, fans, speed, lamp,
axes and extruder, the AMS or the toolheads), "Storage", the family's extras
("HMS", "Update" for Bambu) and "Printer page" for a print host. A control
the family's API does not have is not drawn. Every command is refused by the
session unless it is confirmed, and in states where it cannot act (pause
when not printing, axes while printing, a printer offline); a temperature
above the printer's limit is brought down to it, as the reference does.

| Family | Reached by | Readings | Commands | Storage | Camera | Reference |
| --- | --- | --- | --- | --- | --- | --- |
| Bambu (UltraNet) | the bridge, `send_message_to_printer`; section 15's methods | as the table above, and `upgrade_state` | pause, resume, stop, temperatures, fans, speed, lamp, jog, home, extrude; "Update firmware" (section 15.3) | list, delete (section 15.3) | JPEG or H.264 as data (section 15.1) | the Bambu page itself |
| Snapmaker U1 | Moonraker | state, file, percent, time left, layer, bed and four toolheads, part and cavity fans, speed, cavity LED, the filament loaded in each toolhead (`print_task_config`), which toolhead is picked up, homed axes, its time-lapses | pause, resume, cancel, temperatures (bed 100, toolhead 300), fans, speed 50-150 %, LED, jog (10, 1, 0.1 mm), home all or X and Y, extrude, pick up and park a toolhead, what a toolhead holds | Moonraker (as before) | its own firmware's (`camera.start_monitor`, the picture fetched by the session), else the webcam an extended firmware lists (camera-streamer's WebRTC page, or MJPEG); below, "The camera of a U1" | **beyond the reference** (its page is closed) |
| Klipper (Moonraker) | Moonraker | what `printer/objects/list` holds: extruders, `heater_bed`, `heater_generic`, `fan`, `fan_generic`, `led`, `gcode_move`, `toolhead` | as the U1, limits from `configfile` | Moonraker | Moonraker's webcams (MJPEG, camera-streamer's WebRTC page) | **beyond the reference** (web view) |
| OctoPrint | OctoPrint's REST API (`api/job`, `api/printer`, `api/printer/*`, `api/files`, `api/settings`) | state, file, percent, time left, tool and bed (and chamber) temperatures | pause, resume, cancel, temperatures, part fan (`M106`), feed rate 50-200 %, jog, home, extrude | `api/files` | `webcam.streamUrl` | **beyond the reference**, whose code has only `api/version` and the upload: OctoPrint's own published API |
| Elegoo Centauri Carbon (SDCP) | its websocket | `ElegooSdcpMonitor.cpp`'s reading of command 0 | pause 129, resume 131, stop 130, fans and light 403 | list 258, delete 259, print 128 with the CANVAS start check (`ElegooSdcpFiles.cpp`), the CC1 only | command 386's URL | **beyond the reference** (web view and CANVAS card); its Storage is the reference's |
| PrusaLink | `api/v1/status`, `api/v1/job` | as `PrusaLinkStatus.cpp` reads them | none (the reference's code has none) | no: the reference refuses it, and its reason is shown ("PrusaLink and Prusa Connect printers are not supported by the Storage tab.", PrinterStorage.cpp l.370; the fork's newer main says the same) | no | **beyond the reference** (web view) |
| Duet / RepRapFirmware | `rr_gcode` / `machine/code` (`Duet.cpp`) | not in the reference's code | not built: the reference's code reads no status (PrintHostDeviceStatus.hpp l.45: Duet "is not probed"), and this app cannot send to a Duet either; a status page would be this app's own, from RepRapFirmware's documentation, which is not in the pinned source (see "Duet" below) | no | no | web view, as the reference |
| Flashforge (Creator 5, 5 Pro; the Adventurer 5M, 5M Pro and AD5X by the same interface) | its local HTTP interface, port 8898 (the reference's pages use the closed `FlashNetwork.dll`) | `POST /detail`: state, file, percent, time left, layer, each nozzle, bed, the Pro's chamber, part and chamber fans, speed, lamp, error code, the slots | `POST /control`: pause, resume, stop, the heat of one nozzle (the others left alone), bed and chamber within the printer profiles' limits, fans, speed 50-150 %, lamp, "Plate cleared", a slot's material and colour from the printer's own lists; `/detail` is read after each, and one that changed nothing is said, since the printer answers "Success" all the same | `/gcodeList`, `/gcodeThumb`, `/printGcode`; no delete, which it has no command for | its MJPEG stream, from its own address only | **beyond the reference**: made from the public notes of the interface, against a mock; no home, jog, extrude, load or unload, which it has no command for |
| Creality (K3; K2, K2 Plus, K2 Pro, SPARKX i7, K1 family by the same questions) | its WebSocket, port 9999 (the reference shows the printer's own page) | `ReqPrinterPara`, `boxsInfo`, on a K3 `nozzleState`, `nozzleList`, `nozzleFilament`: state, file, percent, time left, layer, each nozzle, bed, chamber, fans, speed, lamp, error number, the CFS with its humidity, warmth and slots, or a K3's spool holders; what it does not say is not drawn | `pause`, `stop`, `bedTempControl`, `setFeedratePct` 50-150 %, `lightSw`, `autohome` (X and Y, then Z; never with a print on it); `nozzleTempControl` for a printer with one nozzle, `boxTempControl` for a K2 Plus or Pro; within the limits of the K3 profiles' filaments and the printer's own. It answers no command, so it is asked after each, and one that changed nothing is said | `reqGcodeFile`, started as sliced and only at the path the list names; no delete, which is not known | MJPEG on port 8080 of its own address where one answers, else a note: WebRTC (port 8000) is not built | **beyond the reference**: made from public notes about K1 and K2 printers, against a mock. Looked at only, since how they are told is not known for certain: a K3's nozzles, the fans, moves of an axis, a slot's material, load and unload |

What was built of this, and how it was checked, is in "The Device page:
what is built", below.

### Storage, its details, and Bambu's later parts (device-pages pass 2)

All checked against mocks on 127.0.0.1 and the mock bridge only.

- **Storage for the Centauri Carbon** (`src/hosts/sdcp_files.rs`, the
  CC1 half of `src/hosts/elegoo.rs`; the reference's `Utils/ElegooSdcpFiles.cpp`
  and the parts of `ElegooCanvas.cpp` its start check reads): command 258
  with exactly `{"Url":"/local"}` lists the internal storage's root
  (`FileSize`, `TotalLayers`, `CreateTime` in seconds or milliseconds;
  folders, other storage, hidden and unlisted names skipped); 259 with
  exactly `{"FileList":["/local/<path>"]}` deletes, refused for the file a
  job is on, its `ErrData` read and the list asked again ("The printer
  acknowledged the delete, but it still lists the file."); "Print" asks
  command 0, then 324 for the CANVAS unless `AmsConnectStatus` says none,
  shows the reference's advice (bed leveling, timelapse, plate side of the
  last Elegoo send; "A CANVAS with loaded trays is attached. ..."), keeps
  that plan for one start, reads the printer again before command 128 and
  refuses when the plan changed ("The printer changed since you
  confirmed ..."); 128 carries an empty `slot_map` when a CANVAS answered.
  Only the model "Elegoo Centauri Carbon" (`canvas_capable_model`); another
  Elegoo Link printer gets the reference's reason. **differs**: a start
  needs every `CurrentStatus` idle (the reference starts over homing, a
  file check or a self-test, which it reads as "standby"); the plate side
  of the last send is remembered by the page as the reference's `bedType`
  is.
- **PrusaLink**: the reference refuses its Storage with a reason
  (PrinterStorage.cpp l.369-370), and the fork's newer main still does; the
  tab shows that reason.
- **The details pane and the keys** (PrinterStoragePanel.cpp): the rows are
  selected (the first when none), the picture column and a pane beside
  the list with the picture, the name, "Folder", "Print time", "Filament",
  "Filament type", "Layers", "Layer height", "Height", "Nozzle", "Size",
  "Modified" (`%Y-%m-%d %H:%M`), "Sliced with", "This file type cannot be
  started from here.", and Print / Delete; Enter or a double click prints,
  Delete deletes, the arrows move the selection, F5 lists again. Moonraker's
  `server/files/metadata` gives the facts and its `thumbnails`; the picture
  is `pick_thumbnail`'s (the smallest at least 300 wide), fetched by the
  session with the key (`printer_file_thumbnail`), checked to be a PNG or
  a JPEG of at most 4 MiB and handed to the page as a `data:` URL; a path
  out of the G-code folder is not asked for. The Centauri Carbon's list
  has no pictures (as the reference says). **differs**: the reference
  fetches the details of the rows on screen as they are shown; here the
  first hundred files' details come with the list and the pictures of the
  first sixty rows (the selected one first), one at a time.
- **Bambu's camera** (`src/ultranet/live.rs`, `ui/device-video.js`;
  ULTRANET_BRIDGE.md section 15.1, a bridge of minor 2): a P1's or A1's JPEGs as
  they come; the H.264 of an X1, H2 or P2S decoded by the web view (WebCodecs) and
  drawn at its own pace about 0.2 s after it came. A cut connection is made
  again by the bridge, said over the last picture meanwhile; live view off on
  the printer is said with the reference's sentence. **differs**: the
  reference plays it with Bambu's `BambuSource`, which is not used here. A web
  view without an H.264 decoder says so in the camera's place (Linux's
  WebKitGTK, by its build). Checked with a stand-in for the printer, not yet
  with a printer.
- **The picture of the plate being printed** (section 15.2): of a plate this app
  sent, the one it was sent with; of any other, read out of the job's 3MF on
  the printer's card by the bridge, once for each job. **differs**: the
  reference has one only for a job of Bambu's cloud. A job on the internal
  storage (H2, P2S without a drive) sent by something else has none, and the
  placeholder stays.
- **Bambu's Storage and "Update firmware"**: built against section 15.3 of
  ULTRANET_BRIDGE.md (proposed), drawn only when the bridge lists the
  methods; otherwise each says which method is missing. The firmware update is never sent through
  `send_message_to_printer`.
- **The extruder's feed**: Bambu F900 is the reference's own
  (`command_axis_control("E", 1.0, ±10, 900)`, StatusPanel.cpp
  l.3636-3662). Moonraker F300 is the U1's bundled page's
  (`resources/web/flutter_web/main.18a21b35cff8a197.js`: "M83", then
  `G1 E10 F300` / `G1 E-10 F300`; its jog X/Y F3600, Z F1800, which this
  app already used); it was this app's guess before, the same number.
- **Duet**: not built. The reference reads no status of a Duet (its
  Printers tab and phone hub do not probe one: PrintHostDeviceStatus.hpp
  l.45) and this app cannot send to one yet, so the whole page would be
  this app's own, from RepRapFirmware's own documentation (`rr_connect`'s
  session key, `rr_model`'s object model, `rr_gcode` M25 / M24 / M0, and
  the SBC's `machine/*` API beside it), none of which is in the pinned
  source to check against. Left for the owner to decide, as the pass's
  rule says.
- **Flashforge**: sent to over the printer's own local interface, without
  the closed library; see "Flashforge" in the device pass.

### The Device page: what is built

Every reading and command below was checked against mocks only: the mock
bridge (`ultranet::mock` in the tests; the Python twin
`EdgeSlicerRS-baselines/work/devpages/bridge` in the browser) and mock
printers on 127.0.0.1. None was ever sent to a printer.

- **The template** (`ui/device.js`, `device.css`; `src/device/mod.rs`;
  `src/api/device.rs`): Device's bar has "Status", "Storage", "HMS",
  "Update", "Printer page", each shown only where the family has it. Status
  is "Printing Progress" (file, bar, percent, the state or the Bambu stage,
  "Layer: %d/%d", time left as `get_bbl_monitor_time_dhm` writes it, the
  printer's message, "Pause" / "Resume", "Stop"), "Camera", "Control" (each
  heater: now and its target, typed as TempInput takes it, not written over
  while typed in; each fan in tens; "Speed"; "Lamp"), the axes (StatusPanel's
  ring: ±1 / ±10 mm, home in the middle; Z or "Bed"; the extruder, 10 mm
  up or down), and the AMS or the toolheads. The state is asked every
  2.5 s while Device is looked at. **differs**: every command is asked
  first, Pause and Resume included (the reference asks only before Stop),
  but for what a slot or toolhead holds, whose own dialog is the question;
  the question ends with what to look at on the printer before it moves or
  heats. The session refuses a command not confirmed, one the printer has
  not got, pause when not printing, resume when not paused, stop when idle,
  the axes and the extruder while printing; a target above the heater's
  limit is brought down to it (TempInput), a target between 0 and 20 °C up
  to 20; below 170 °C the extruder asks the reference's question with
  "Still load" / "Still unload"; a jog on an axis not homed adds the
  RecenterDialog's sentence.
- **A Snapmaker U1's page** (`ui/device-u1.js`, `device-u1.css`) has the
  panels, the kinds of icons and the controls of the reference's bundled one
  (`resources/web/flutter_web/main.18a21b35cff8a197.js`), in the same places,
  drawn anew in this app's look; no icon, picture or code of it is used.
  "Camera": the live picture and the time-lapses. "Control": each toolhead's
  and the bed's temperature, lamp, fans and speed, an icon each that opens its
  setting; "Tool1" to "Tool4", 10, 1 and 0.1 mm, home, "Extruder", the round
  pad ("XY" homes X and Y), "Heated Bed", "Pick Extruder" / "Park Extruder".
  "Printing Task": state, the plate's picture, file, percent, layers, time
  left, pause and stop; and the files, the 30 newest, one of which opens
  "Storage", where it is printed or deleted. "Filament": the toolheads drawn,
  with "Edit Filament" (its "Confirm" sends it, with no question after). Two by two from 700 px of page, one under the other
  below. The other families keep the template's layout.
  *Sent as that page sends it* (`src/device/klipper.rs`, `u1_filament.rs`,
  `u1_timelapse.rs`): `G91`, `G1 X0.1 F3600`; `G28 X Y`; `T<n> A0` to pick a
  toolhead up and `PARK_EXTRUDER` (the first) or `PARK_EXTRUDER<n>` where its
  `extruder<n>.state` is "ACTIVATE"; `SET_PRINT_FILAMENT_CONFIG
  CONFIG_EXTRUDER='0' FILAMENT_TYPE= FILAMENT_SUBTYPE= FILAMENT_COLOR_RGBA=
  SAVE='1' VENDOR=` with its own list of filaments and colours, where
  `print_task_config.filament_edit` allows it (a spool the printer has read
  is not changed); `camera.get_timelapse_instance` (`page_index`,
  `page_rows`, `thumbnail_direct`), a film played from
  `http://<printer>/server<video_local_url_suffix>` in a frame without
  scripts. *Assumed, not tried on a printer*: that Moonraker's websocket takes
  the time-lapse call, as with the camera (below). **differs**: every one of
  them is asked first; a toolhead is not picked up, parked or given another
  filament while a print is on the printer, paused too; the extruder's
  question names the toolhead in use, which is the one these commands move
  there too, whichever "Tool" is picked, and warns when that one is cold.
  **not yet**: deleting and saving time-lapses, the "Top Cover" fans. "Print
  Preferences" stand in "Send G-code to printer host" instead.
- **Bambu with two extruders (H2D, H2D Pro, X2D, H2C) or a rack (H3C,
  P3C)**: "Left extruder" and "Right extruder" with a target each
  (`set_nozzle_temp`, refused in the reference's words where no hotend is
  in), the nozzles of a rack that says how warm they are, looked at only as
  in the reference (BambuRackTemps.hpp), an H2C's by size and kind, since
  its report tells no temperature (the reference shows none), each AMS by its model and the
  extruder it feeds, a rack's slots by number, the spool holders, and the
  slot whose filament is in each extruder. The fans follow the air duct's
  report and take `set_fan`; without that report they are only shown.
  "Go Home" is `back_to_center` where the printer says it knows it.
  **differs**: the extruder's ±10 mm is left out, as `G0 E10` does not say
  which extruder or slot it moves (the reference sends it). Not here: what
  a rack's nozzles hold and their wear, the rack's own commands, drying.
- **Bambu** (`src/device/bambu.rs`), re-seated from the UltraNet pass's
  panel: the printer list, Add, Remove, Connect, the bridge's and the
  access codes' notes stay over the bar (`bambu.js`); the panel's
  progress, temperatures and AMS trays are the template's now, its Pause /
  Resume / Stop the template's (the same commands). Added: the stage
  (`stg_cur`), the fans (`cooling_fan_speed`, `big_fan1_speed`,
  `big_fan2_speed` or `fan_gear`, drawn by `support_aux_fan` /
  `support_chamber_fan`), the speed levels (`spd_lvl`), the lamp
  (`lights_report`), `home_flag`, nozzle and bed targets, the chamber's
  target only with `support_chamber_temp_edit`, jog / home / extrude as
  `gcode_line`, "HMS" (the printer's `hms` list with the reference's texts
  from `resources/hms`, by the serial's first three characters, in the
  language else English; "Fatal", "Serious", "Common", "Info"), "Update" (the
  modules' versions and serials from `get_version`; updating not built). A
  printer not in Developer Mode is refused every command with the
  reference's sentence before anything is sent. The camera and the plate's picture are
  built (ULTRANET_BRIDGE.md sections 15.1 and 15.2); "Storage" and firmware
  updating (pass 2) against section 15.3, proposed, and unavailable with why
  on a bridge without them.
- **The AMS on Device** (`src/device/bambu_ams.rs`, `src/api/bambu_ams.rs`;
  StatusPanel.cpp l.3264-3400 and l.3975-4130, AMSMaterialsSetting.cpp,
  FilamentCommands.hpp): a slot is picked with a click, an external spool
  too (a printer with one extruder shows its own now); under the slots
  "Load", "Unload" and "Edit", each off with why. The messages are the
  reference's (`ams_change_filament`, `ams_filament_setting`), on one and
  two extruders, the AMS HT and a rack's slots and holders (`extruder_id`
  0, unload as `255 - slot`). Off while printing; paused, only the external
  spool of a printer with one extruder moves; off while the AMS changes
  filament, for an empty slot, for the one loaded ("Load") or not loaded
  or without filament at the extruder ("Unload"). "Edit" is
  "AMS Materials Setting": the filament presets made for that printer and
  its nozzle, a person's own where the printer takes them
  (`support_user_preset`), the colour, "Reset"; not for a Bambu spool with a
  tag, nor while printing unless the firmware takes it (`flag3` bit 3); a
  filament on the reference's blacklist is off or warned of; the range of
  temperatures (the preset's, as there) must lie in 120-300 °C.
  **differs**: every one is asked first; what the printer has not told
  (the slot loaded, filament at the extruder, what the AMS does) leaves a
  button off with that reason, where the reference takes an unknown as
  yes; an external spool the printer has no filament for is not loaded;
  "Edit" on two extruders is of the spool picked and of the nozzle it feeds.
  "PA Profile" (`src/device/bambu_pa.rs`) is one of the printer's own flow
  dynamics results for the filament, asked for (`extrusion_cali_get`) as the
  dialog opens and set (`extrusion_cali_sel`) after what the slot holds; of a
  spool with a tag it is all that can be set. **differs**: the results are
  those of the nozzle the slot feeds; while the printer has not listed them
  the slot keeps the one it has; "Reset" leaves it too.
  "New" beside it is the reference's "New Flow Dynamic Calibration"
  (CaliHistoryDialog.cpp): a name (40 characters) and a "Factor K" (0 to 1)
  measured with the slot's filament, kept on the printer
  (`extrusion_cali_set`) once the question is confirmed, which says when one
  of that name is written over; the list is asked for again and the new one
  picked, for "Confirm" to give to the slot. **differs**: it is kept with
  the slot's extruder and nozzle, where the reference names extruder -1.
  **not here**: reading a tag again, typing a factor K for a P1P with old
  firmware (`extrusion_cali_set`).
- **"AMS Settings"** (`src/device/bambu_options.rs`; AMSSetting.cpp): a
  button on the AMS card, its switches drawn from what the printer reports:
  "Insertion update" (gone for an AMS lite that always reads, `ams_f1/0`
  from 00.00.07.89), "Power on update", "Update remaining capacity" where
  it says `support_update_remain`, "AMS filament backup" where it says
  `support_filament_backup`. Sent as `ams_user_setting` (all three values
  each time, for the AMS of the picked slot, else the first) and
  `print_option` `auto_switch_filament`. **differs**: each turn is asked
  first, and the switch stays as it is until the printer says otherwise; a
  switch the printer has not told the state of cannot be turned, nor one
  whose message would carry such a value. "Air Printing Detection" is off
  in the reference's code too.
- **"Calibration"** and **"Printer Parts"** (`src/device/bambu_service.rs`;
  Calibration.cpp, PrintOptionsDialog.cpp `PrinterPartsDialog`): buttons on
  the Control card. The steps the printer reports (Micro lidar with
  `support_ai_monitoring` and `support_lidar_calibration`, bed leveling with
  `support_auto_leveling`, motor noise; vibration always) go out as
  `calibration` `option`, or as the old G-code file to an X1 whose
  `rv1126` is older than 00.00.15.79; the stages (`stg`) are followed to
  "Completed". The nozzle's material and size go out as `set_accessories`.
  **differs**: asked first; no calibration while anything prints (the
  reference's button comes back on by a slip) or before the printer has
  told its state and firmware; the nozzle is sent once both are picked, not
  with each pick; on two extruders and on a rack it is off, for the message
  names no nozzle.
- **"Print Options"** (`src/device/bambu_options.rs`;
  PrintOptionsDialog.cpp): a button on the Control card, there when the
  printer reports one of them: AI monitoring with "Sensitivity of pausing
  is", the build plate's position, the first layer (`xcam_control_set`),
  step loss, prompt sound, filament tangle (`print_option`). Each by its own
  `support_*` or bit, as there; `cfg` and `fun` of the newer reports.
  **differs**: each is asked first; one whose state is not told cannot be
  turned; with "never pause" (which the reference's list has not) a
  sensitivity is picked first, where it would send "Low". Nozzle clumping
  detection is off in the reference's code too.
- **Drying** (`src/device/bambu_drying.rs`; AmsDrying.cpp,
  AMSDryCtrlDialog.cpp, uiAmsHumidityPopup.cpp): every unit shows its
  humidity (percent, else the level of 5; an AMS 3H the dampest zone's),
  its temperature, and what it dries. "Drying" on an AMS 2 Pro and an AMS
  HT opens "AMS Dryness Control": the filament with the reference's 32
  presets, 45-65 °C (AMS HT 85), 1-24 h, "Rotate spool when drying",
  "Start" / "Stop" (`ams_filament_drying`). Checked in Rust, again when it
  is confirmed: the bounds, the filament's heat distortion with a spool in
  the unit, the recommended temperature while the unit feeds a print, and
  the printer's own reasons (`dry_sf_reason`). Only with firmware that
  takes it (`fun2` bit 5). **differs**: a unit that has not said whether it
  dries, or whether it can, is not started; the question names a filament
  in the unit that softens below the temperature asked for.
- **Moonraker** (`src/device/klipper.rs`): a **Snapmaker U1** (the
  fork's test, "Snapmaker" and "U1" in `printer_model`) and **every other
  Klipper printer** behind "Octo/Klipper" that answers Moonraker's
  `server/info` (asked once for an address). What is drawn is what
  `printer/objects/list` holds: each extruder ("T1".."T4" on a printer with
  more than one, else "Nozzle"), `heater_bed` ("Bed"), each
  `heater_generic` ("Chamber" when its name says chamber), `fan` ("Part"),
  each `fan_generic` (the U1's `cavity_fan` as "Cham", another by its
  name), the first `led` ("Lamp"), the U1's `print_task_config` (the
  toolheads and what each holds: type, colour, loaded, vendor and
  sub-type). Limits: the U1's from the fork (`DeviceControls.hpp`: bed
  100 °C, toolheads 300 °C; speed 50-150 % as its own page has it), another
  Klipper's from its `configfile` (`max_temp`), speed 10-300 %. Readings: the
  state, file, percent and time left as before (MoonrakerProgress), the
  layer, each heater, fan (`speed`), `gcode_move.speed_factor`, the LED
  (`color_data`), `toolhead.homed_axes`. Commands: `printer/print/pause`,
  `resume`, `cancel`; `SET_HEATER_TEMPERATURE HEATER= TARGET=`, `M106 S`,
  `SET_FAN_SPEED FAN= SPEED=`, `M220 S`, `SET_LED LED= WHITE=` (the fork's
  own); the moves as the U1's page writes them (`G91`, `G1 X.. F3600`, Z
  `F1800`, `G90`), `G28`, `M83` / `G1 E.. F300`. The camera: the first
  enabled webcam of `server/webcams/list` that is `mjpegstreamer*`, in a
  frame with no scripts, or `webrtc-camerastreamer` at `/webcam/webrtc`
  (the two the reference's phone hub plays, RemoteHub.cpp l.3840), whose
  own page is shown in a frame with scripts, in the printer's origin, once
  it answered; only where the page may frame its address. The app's own
  security policy is as it was. **beyond the reference**: the reference
  shows a U1 Snapmaker's closed page and another Klipper printer its own web
  page; both keep "Printer page" and "Storage" here.
- **The camera of a U1** with its own firmware (`src/device/u1_camera.rs`),
  which lists no webcam. *From the reference*: its bundled page asks
  `camera.start_monitor` (`domain` "lan", `interval` 0, `expect_pw` true) and
  `camera.stop_monitor` (`domain`), passed on by SSWCP.cpp l.3474 and
  MoonRaker.cpp l.2377; the answer is `{ state: "success", url }` and the
  picture is at `http://<printer>/server<url>`
  (`/server/files/camera/monitor.jpg`), a JPEG fetched anew 100 ms after the
  last one came; the page asks again every 300 s, because the printer ends a
  monitor by itself. *Assumed, not tried on a printer*: that Moonraker's
  websocket at the printer's address takes the call. The reference sends its
  page's requests there as they are (U1WsRoute.hpp) and takes -32601 for a
  method it has not got, but added by address and code it asks over the
  printer's own MQTT, which this app does not speak; and that the monitor
  does not end with the connection that asked. A printer that refuses says
  so in the picture's place, with "Try again". Pictures are asked for only
  while "Status" is looked at; the printer is told to stop on leaving, on
  hiding the window and at the app's end, and by the session itself when no
  picture was asked for in 10 s, whatever became of the page. **differs**: the
  reference waits two minutes after its page is hidden
  (CameraMonitorGate.hpp). No picture for 6 s, or the very same one for
  20 s, is said as a camera that does not answer. An encrypted picture (the
  page's `.enc`, for the account's side) is refused.
- **OctoPrint** (`src/device/octo.rs`): an "Octo/Klipper" host that is not
  a Moonraker (`server/info` 404) and answers `api/version` as OctoPrint.
  Its published REST API: `api/printer` (the state's flags, `tool0`.., `bed`,
  `chamber`; 409 when no printer is connected to OctoPrint, said as
  "Offline" with why), `api/job` (file, `completion`, `printTimeLeft`),
  `POST api/job` (`pause` with `action` `pause` / `resume`, `cancel`),
  `api/printer/tool` (`target`, `extrude`), `api/printer/bed` and
  `chamber` (`target`), `api/printer/printhead` (`jog`, `home`, `feedrate`
  50-200 %), `api/printer/command` (`M106 S` for the part fan, whose speed
  OctoPrint does not report: "N/A"), `api/settings` (`webcam.streamUrl`,
  shown as Moonraker's is). "Storage" uses OctoPrint's `api/files/local`
  (`recursive`, `gcodeAnalysis`), `DELETE api/files/local/<path>` and
  `select` with `print` (refused while it prints) when Moonraker's file API
  answers 404. **beyond the reference**: its OctoPrint class has only
  `api/version` and the upload, and Device shows OctoPrint's own page; the
  calls here are OctoPrint's documentation's, checked against a mock of it
  only.
- **Elegoo Centauri Carbon** (the first; `src/device/sdcp.rs`, an "Elegoo
  Link" host whose model is not the Centauri Carbon 2): SDCP over its
  websocket (`ws://<host>:3030/websocket`, a connection for each question),
  as the fork's own C++ reads and drives it for its Printers tab and phone
  hub (`Utils/ElegooSdcp.cpp`, `ElegooSdcpMonitor.cpp`): command 0's status
  (`CurrentStatus`, `PrintInfo`: state as `hub_state`, file, `Progress`,
  layers, `TotalTicks - CurrentTicks` left; nozzle, bed and box
  temperatures with their targets; `CurrentFanSpeed` (`ModeFan` read too);
  `LightStatus.SecondLight`), pause 129, resume 131, stop 130 and their
  `Ack`, fans and light through 403 (`TargetFanSpeed`, `LightStatus` with
  `RgbLight`). Temperatures are readings only, as the fork leaves them
  (`caps`: the CC1's command table has them commented out); no axes (SDCP
  as the reference uses it has none). **not built**: the camera (command
  386 gives `http://<host>:3031/video`, another origin than the printer's
  page, which the page may not frame), the CANVAS card (324 is read only
  for Storage's start check). "Storage" (258, 259, 128) is built in pass 2. **beyond the reference**, whose Device tab shows the
  printer's own page and the CANVAS card.
- **PrusaLink** and Prusa Connect's local PrusaLink (`src/device/prusalink.rs`):
  read as the fork's Printers tab reads it (`Utils/PrusaLinkStatus.cpp`):
  `api/v1/status` (`printer.state` as `to_klipper_state`, nozzle and bed with
  their targets, the job's `progress` and `time_remaining`), and
  `api/v1/job` for the file (`display_name`, else `name`) only while a job
  is loaded; the key in `X-Api-Key` (`PrusaLink::set_auth`). Readings only:
  the reference's code sends PrusaLink no command, so none is drawn. **not
  built**: the digest login ("Authorization Type" user), "Storage". **beyond
  the reference** (its Device tab shows the printer's own page).
- **Duet / RepRapFirmware**: **not built**. The reference's `Duet.cpp`
  uploads and starts (`rr_connect`, `rr_upload`, `rr_gcode` with `M32`, or
  DSF's `machine/file`, `machine/code`) and reads no status; a status page
  would need the object model (`rr_model`, `machine/status`), which the
  reference's code does not read. Device keeps the printer's own page.
- **Flashforge**: **added**, a page of its own (device/flashforge.rs). The reference's pages
  go through the closed `FlashNetwork.dll`, but the printer's own local
  interface (HTTP, port 8898), which its upload host
  (`Utils/Flashforge.cpp`) uses, gives readings and commands as well.
  It has no web page, so "Printer page" is not offered. Not tried on a
  real printer.
- **Creality**: **added**, a page of its own (device/creality.rs) over the
  WebSocket the reference sends to (`Utils/CrealityPrint.cpp`); "Printer
  page" stays beside it. Not tried on a real printer.
- Every family keeps "Printer page" (the printer's own page, without the
  key) where it has an address, and "Storage" as before.

### Sending to a printer: what is built

The session talks to the printer; the page still talks only to the session
(option 1 of the plan this section held before; option 3, the printer's
page inside the app's page, was taken for the printer's own page alone,
isolated as below). The requests are made by `src/hosts/` in the desktop
app (not an engine crate), behind one trait (`Host`: `test`, `upload` with
a start and its progress, `files`, `delete`, `print`), by
`ureq` (HTTP, rustls) and `tungstenite` (a plain websocket). Nothing is
asked of a printer unless the person asks ("Test", "Upload", "Upload and
Print", Device), and "Search" for a Flashforge or Creality printer alone looks for
printers on the network, once for each click.

| Host type | Reached as | "Test" | "Upload" | "Upload and Print" | Ported from |
| --- | --- | --- | --- | --- | --- |
| "Octo/Klipper" (`octoprint`), a printer that is not a U1 | OctoPrint's API at the address, `X-Api-Key` | `GET api/version`: `api` in it, `text` (if any) starting "OctoPrint"; Moonraker's OctoPrint compatibility answers it | "Test", then `POST api/files/local`: `print`, `path`, `file` | the same with `print=true` | `Utils/OctoPrint.cpp` |
| "Octo/Klipper" with a printer model naming "Snapmaker" and "U1" | Moonraker's own API at the address (port 80 on a U1), `X-Api-Key` if a key is set | `GET server/info` (`result`), `GET access/info` (a printer that wants a login is refused) | `POST server/files/upload`: `print=false`, `root=gcodes`, `file` | the toolheads read and the map checked first (below), `GET printer/objects/query?print_stats` (printing or paused: refused, nothing sent), the upload, `GET server/files/metadata` (the size must be the file's), `print_stats` again, the toolhead map (`SET_PRINT_EXTRUDER_MAP CONFIG_EXTRUDER=<filament> MAP_EXTRUDER=<toolhead>` for each, `SET_PRINT_USED_EXTRUDERS` in the order of first use, `SET_PRINT_PREFERENCES BED_LEVEL= FLOW_CALIBRATE= TIME_LAPSE_CAMERA= [END_UNLOAD_FILAMENT=[…]]`) by `POST printer/gcode/script?script=`, then `POST printer/print/start?filename=` | `GUI/SnapmakerLan.cpp`, `GUI/RemoteSend.cpp` l.2390, `GUI/SnapmakerTaskConfig.cpp`. The fork's own desktop path for a U1 is Snapmaker's bundled page over MQTT (`send_flow_for`), whose upload code is not in the source |
| "Elegoo Link" (`elegoolink`), Centauri Carbon | its web server at the address; its websocket at `ws://<host>:3030/websocket` (SDCP) | OctoPrint's test, else `GET /` naming "ELEGOO" | OctoPrint's upload when it answers as OctoPrint; else `POST uploadFile/upload` in parts of 1 MiB (`Check`, `S-File-MD5`, `Offset`, `Uuid`, `TotalSize`, `File`), each answered `code: "000000"` | SDCP command 0 first (not idle: refused, nothing sent), the upload, command 0 each second while the printer checks the file (`CurrentStatus` 8, at most 60 s), command 128 (`Filename "/local/<name>"`, `Calibration_switch`, `PrintPlatformType`, `Tlp_Switch`), its `Ack` read (the reference's sentence for each) | `Utils/ElegooLink.cpp`, `Utils/ElegooStartPrint.hpp`. The Centauri Carbon 2 (`ElegooCc2`) is refused: not yet |
| "Flashforge" (`flashforge`), LAN-only mode on: Creator 5, Creator 5 Pro, and the Adventurer 5M, 5M Pro and AD5X by the same interface | its local HTTP interface, port 8898, with the serial number and the check code in every question | `POST /detail`; the `code` of the answer read, not the HTTP status: another serial number, another check code, LAN-only mode off and a busy printer each say what to do | `POST /detail` first (busy: refused, nothing sent), then `POST /uploadGcode` with the sliced file as `gcodeFile` and its choices as headers, every one off and no slots, since the printer keeps them for its next print | the slots checked, the same with `printNow: true`, the options and `materialMappings`; then `/detail` until the printer is at work (at most 60 s), since its "Success" alone proves nothing | `Utils/Flashforge.cpp`, `Utils/FlashforgeLocalApi.hpp`, `GUI/PrintHostDialogs.cpp` `FlashforgePrintHostSendDialog`. **differs**: two filaments of one material are offered two slots while there are two (the reference takes the nearest for each by itself); "Gear v1.5" keeps its ".5". **not built**: the older printers' console on port 8899, which has no serial number or check code. Tried against a mock only |
| "CrealityPrint" (`crealityprint`): K3, K2, K2 Plus, K2 Pro, SPARKX i7, K1, K1C, K1 SE, K1 Max | HTTP at the address; a WebSocket at `ws://<host>:9999/`, its heartbeat answered with `ok` | `GET /info`: a JSON object, at most 512 KiB | `GET /info`, then `POST /upload/<name>` with `file` (spaces as `_`; `path` only for a model that is not in the table of those with a CFS); nothing goes to the WebSocket | `boxsInfo`, and on a K3 `nozzleState`, `nozzleList` and `nozzleFilament`, read and the slots checked; printing or paused: refused, nothing sent; the upload; a K3 is asked for its list of files until it names this one (at most 60 s), and the path it names is started, any other model's is in its known folder; `opGcodeFile`, or with slots `colorMatch` and `multiColorPrint`; then `ReqPrinterPara` until the printer is at work (at most 60 s) | `Utils/CrealityPrint.cpp`, `Utils/CrealityPrintModel.hpp`, `Utils/CrealityHostDiscovery.cpp`, `GUI/PrintHostDialogs.cpp` `rebuild_creality_options`, `confirm_k3_start`. **differs**: a K3's file that its list never names is not started (the reference puts its name after another file's folder); a start is believed only when the printer says it is at work; a model nobody knows is uploaded to, not started; two filaments of one material are offered two slots while there are two; a filament without a slot is refused on a K2 too, and its spool holder feeds the whole print or nothing of it. What the printer says of its state is known from K1 and K2 printers alone. Tried against a mock only (`hosts/creality_mock.rs`) |

Everything is timed (10 s to connect, 15 s for a question, 60 s for each
write of a file and 120 s for the answer to it, 60 s for a print to
start); a file being sent is called off between pieces of 64 KiB.

The other host types of the reference (`PrintHost.cpp::make_print_host`),
not yet: PrusaLink and PrusaConnect (`OctoPrint.cpp`, digest
authorisation; about 600 lines), Duet (279), FlashAir (233), AstroBox
(175), Repetier (295, groups and printers), MKS (142, with `TCPConsole`),
ESP3D (175), CrealityPrint (604), Obico (219, a cloud),
SimplyPrint (492, a cloud with OAuth). None is used by the printers this
project is tested on; each is a class behind the same trait.

### A print on a U1, step by step

What the fork does from a sliced plate to a running print on a U1, and
what is built here. The fork's own desktop path is the print button's
"Print", then "Send G-code to printer host", then Snapmaker's bundled
device page (`WebPreprintDialog`, a Flutter page in
`resources/web/flutter_web` talking to the printer over MQTT through
SSWCP). The same steps over the U1's Moonraker on the local network are
the fork's phone route (`RemoteSend.cpp` `prepare_snapmaker`,
`SnapmakerLan.cpp`), which is what is ported. Everything here was
checked against a mock U1 on 127.0.0.1 (`hosts::mock::u1`: the U1's
Moonraker as the reference's own requests and its bundled page read it),
never against a printer.

| Step | The reference | Here |
| --- | --- | --- |
| 1. The connection | "Physical Printer": the U1's address (it asks for no key: `/access/info` answers `login_required: false`) | **built** (twelfth pass); "Test" says "Connection to Moonraker works correctly." or why not; a U1 that wants a login is refused |
| 2. Slice, then the print button's "Print" | `send_gcode_legacy` | **built** |
| 3. "Send G-code to printer host": the name (`filename_format`), the two questions about it, "Unload filaments after print" (the preset's `unload_filaments_at_end`), "Switch to Device tab after upload.", "Upload" / "Upload and Print" | `PrintHostSendDialog`, Plater.cpp l.27495 | **built** |
| 3a. With a multiACE printer preset: "Send to multiACE" (address, name), the plate as sliced to `/multiace/api/preflight/inbox` through the queue, then multiACE's preflight page; "Snapmaker print dialog" beside it | `MultiAceSendDialog.cpp`, `Utils/MultiAceSend.cpp`, Plater.cpp `send_gcode_legacy` | **built** (`hosts/multiace.rs`), against a mock inbox. **differs**: a plate that prints on T4 or up is refused by the toolhead map, where the reference only says "tools T0-T3 only"; the preflight page opens in Device's frame when the address is the connection's own, else its address is said. Beside it "Check and print…", which the reference does not have (`api/multiace_preflight.rs`, `hosts/multiace/preflight.rs`, `ui/multiace-print.js`): the add-on's own preflight asked by the app, which spool each filament gets, changeable among those of its material, on a head that is fed so and has the nozzle it was sliced for; a question that names the printer, the file and every spool; spools and state read again right before; one request that starts the print, never repeated, and "not known" when it has no answer. From multiACE 1.94 on; what is older is told so and has the inbox. The printer is kept from adding further spools of a colour by itself. On Device a card of the U1's page, "multiACE" (`MultiAceDevicePanel.cpp`, `Utils/MultiAceDevice.cpp`; `api/multiace_device.rs`, `ui/device-multiace.js`): each head with its nozzle, how it is fed and what it holds, each unit with its slots, humidity and dryer, the file waiting in the inbox, "Refresh", "Open preflight"; read with GETs only, every ten seconds while Status is looked at. **differs**: a card under the printer's panels, not a tab, at the address of the printer looked at (or the one last typed to send to it), without a field for it; a unit's temperature too; in head mode the heads that a unit feeds are `ace_heads`, as `head_ace` names a unit for the ones on a side feeder too; a filament that did not get through is not said to be in the head; what is not understood is told. Not shown for a printer of the Snapmaker account, which is reached over Snapmaker's service |
| 4. What the toolheads hold: `print_task_config` (`filament_type`, `filament_sub_type`, `filament_vendor`, `filament_color_rgba` else `filament_color`, `filament_exist`, `filament_official`) and each `extruder<N>.nozzle_diameter` | `SnapmakerLan.cpp` `toolheads_of` l.658 | **built**: read when the dialog opens ("Toolheads"), each toolhead as "n: vendor type sub-type" or "Empty" |
| 5. The map: each used filament to the nearest free loaded colour (redmean) whose nozzle fits, those with the fewest such toolheads first, a filament of the same colour sharing its toolhead, the rest on the first loaded toolhead; the person may change it | `SnapmakerLan::auto_match` l.1429; the bundled page's own map | **built**, a list for each filament the plate prints in, also those past the fourth on a plain U1, which share a toolhead; that is said under the map where they are not alike (the reference says nothing). **differs**: in the same dialog, where the reference opens its bundled page after it |
| 6. Checks before anything is sent: a used filament without a toolhead, a toolhead the printer has not got, an empty toolhead (refused unless sent anyway); a filament type other than the one loaded is a warning only; a printer printing or paused; one that does not answer or wants a login | `prepare_snapmaker` l.770–790, `status_for_send` | **built**: "Toolhead %d is empty: load it or pick another." asked as "Send it all the same?"; "Filament %d is %s but toolhead %d holds %s." under the map; the rest refuse with the reason and nothing is sent. A toolhead whose nozzle is not what the filament was sliced for (another size, or a High Flow slice on a Standard nozzle; `nozzle_misfit` l.1414) is refused, also "all the same". **not built**: a bed type check (the reference reads no bed sensor on the U1), a size limit (none in the reference) |
| 7. "Print Preferences": "Auto Leveling", "Extrusion Flow Calibration", "Time-lapse Camera", each off until ticked | the bundled page (`main.*.js`: `bed_level`, `flow_calibrate`, `time_lapse_camera`, all `false` and 0 at first) | **built**, off each time, as the page starts them. **differs from the reference's own LAN route**, which always sends the three as 0 (`SnapmakerLan.cpp` l.1372): here what is ticked is sent as 1, as the bundled page sends it. The bundled page leaves the macro out for a firmware of 1.3.0 or later under a condition its minified code does not name; the LAN route always sends it, and so does this |
| 8. The upload, in the "Print host upload queue" with its progress, "Cancel selected", errors as "Error uploading to print host:" and the printer's words | `PrintHostJobQueue`, `SnapmakerLan::upload` (`print=false`, so a failed start leaves the file) | **built** |
| 9. Proof the file landed (`server/files/metadata`, its size), the printer asked again whether it is free, the macros, then `printer/print/start` | `start_print_mapped` l.1376 | **built**; the macros refused: "the printer refused the toolhead mapping: …"; the start refused: "the printer refused the print start: …"; the file stays on the printer either way |
| 10. Confirmation: the start request answered (the reference waits for nothing more) | `start_print` | **built**: the queue's "Completed" with "The print was started.", and the status line's "… was uploaded to … and the print was started." |
| 11. Device after the send ("Switch to Device tab after upload."): the reference shows its bundled page (MQTT) with the progress | `select_tab(tpMonitor)` | **built**: the printer's own page in its frame, and over it the state line (state, file, percent, time left, layer, temperatures), to "Finished" |
| 12. Starting a file already on the printer again | Storage's "Print" (PrinterStoragePanel.cpp `on_print`, PrinterStorage.cpp `start_print`): the printer is asked whether it is free, twice; its nozzles and what its toolheads hold are not looked at, and no toolhead map is sent, only "The file prints exactly as it was sliced…" | **built** (above), the same |
| 13. Pause, resume, stop | the bundled page; the Printers tab | **built** (device-pages pass) on the native Device page, each asked first: `printer/print/pause`, `resume`, `cancel` |

### A Bambu Lab printer

What the fork offers a Bambu owner, and what is built here ("Send to
Bambu Connect", "Export Bambu 3MF" and "Export && Open in Bambu Studio"
are in sections 2, 15 and 17).

**What a Bambu owner can do from this app now.**

- Export a project Bambu Studio opens with its settings ("Export Bambu 3MF"), and hand it to Bambu
  Studio ("Export & Open in Bambu Studio", from the window). From Bambu Studio they print as usual (its
  own LAN, cloud or SD card paths, with Bambu's plug-in, which is Bambu Studio's, not ours).
- Hand a sliced plate (or all plates) to their own Bambu Connect ("Send plate/all plates to Bambu
  Connect"): Bambu Connect prints it with their Bambu account or over LAN. This needs the plate sliced
  here on a Bambu Lab printer's presets and Bambu Connect installed.
- Export the plate's sliced file (`.gcode.3mf`) or G-code and carry it on an SD card / USB stick to the
  printer (File > Export, print button). The printer prints a `.gcode.3mf` from its storage menu.

**What they cannot do.**

- Print over LAN directly (the reference's "Print plate" / "Send" through `NetworkAgent`
  `start_local_print`, `start_send_gcode_to_sdcard`), see the printer's status, AMS or camera on the
  Device tab, or use Bambu's cloud: in the reference every one of these goes through Bambu's closed
  network plug-in (`bambu_networking`, loaded by NetworkAgent.cpp l.361-410). This app loads no
  plug-in and talks to no Bambu printer.
  **Changed by the UltraNet pass**: with the owner's UltraNet bridge installed, printing over LAN,
  the printer's status and AMS, pause, resume and stop are built (below, "A Bambu Lab printer through
  UltraNet"), and the camera since; Bambu's cloud is not. This app still loads no plug-in itself.

The fork's own print to a Bambu printer ("Print plate" / "Send", the
Device tab's monitor, AMS, camera) goes through the network plug-in: a
native library loaded by `NetworkAgent.cpp` (`get_network_function`, 103
entry points named `bambu_network_*`). The fork never downloads Bambu's
plug-in; it ships its owner's own, **UltraNet**, a "clean-room
Bambu/multi-vendor network plugin (drop-in bambu_networking)"
(`src/CMakeLists.txt` l.97; built only when the private `src/ultranet`
folder is there, which it is not in the pinned source). How the
reference finds it: the library `bambu_networking` (`.dll`, `.dylib`,
`.so`, `network_library_name()`) in `<datadir>/plugins/` beside a marker
file `ultranet.txt` (`PluginGuard.cpp` `kUltraNetMarkerName`), copied
there at start from the app's sidecar (`Contents/Resources/ultranet` in
the macOS bundle, beside the exe on Windows, `bin/ultranet` in the
AppImage; `GUI_App.cpp` l.3811–3890; `ultranet_keep_foreign_plugin`
leaves a foreign one alone). `is_ultranet_plugin_installed()` then lets
the Bambu paths run, LAN only (`PrintJob.cpp` l.580,
`bambu_cloud_print_supported`).

The print cycle through it, as `PrintJob.cpp`, `SelectMachine.cpp` and
`DeviceManager.cpp` drive it, and where this app stands:

| Step | The plug-in's entry point (as NetworkAgent.hpp declares it) | Here |
| --- | --- | --- |
| Load it, its version, an agent | `bambu_network_get_version`, `create_agent(log_dir)`, `init_log` | **not built** (the binding, below) |
| Find printers on the LAN | `start_discovery`, `set_on_ssdp_msg_fn` | **added** (the owner's decision of 2026-12-29, in place of the earlier one that there is to be none): the app listens itself to what the printers announce of themselves (UDP 2021, group 239.255.255.250; `src/ultranet/nearby.rs`) and sends nothing. "Other Device" (SelectMachinePop.cpp `update_other_devices`, `other_devices_entry`) is a list on Device and a group in both printer lists, each printer with its name, model and address; "Connect" asks for the access code alone, the rest being filled in. An account's printer heard of is added with one click, its address and code being known. A printer added that announces another address is kept with it (`on_machine_alive`). **differs**: it listens from the first look at the Bambu Lab printers, not from the start, as the system may ask the person whether the app may use the local network; a printer connected is not moved; an address is taken only from the address it names; a printer silent for two minutes is taken off the list. "Refresh printers" and "Bind" ("Log in printer") are not there |
| Connect: the printer's serial, its IP, user `bblp`, the access code, TLS | `connect_printer(agent, dev_id, dev_ip, username, password, use_ssl)`, `set_on_local_connect_fn`, `set_on_local_message_fn` | **not built** |
| Status and AMS: the printer's pushed reports | `send_message_to_printer` (`pushall`), the `on_local_message` callback | **not built** |
| The send dialog: printer, plate, bed type, "Bed Leveling", "Flow Dynamics Calibration", "Timelapse", "Use AMS", the AMS map | `SelectMachineDialog`, then `PrintParams` (`task_bed_leveling`, `task_flow_cali`, `task_vibration_cali`, `task_layer_inspect`, `task_record_timelapse`, `task_use_ams`, `task_bed_type`, `ams_mapping`, `ams_mapping2`, `ams_mapping_info`, `nozzles_info`, `auto_bed_leveling`, `auto_flow_cali`, `auto_offset_cali`) | **not built** |
| The file: the plate's sliced `.gcode.3mf` | `params.filename`, `config_filename`, `plate_index`, `ftp_folder` | **built** as a file (section 15, "The sliced file"); not sent |
| Upload and start (LAN) | `start_local_print_with_record(agent, PrintParams, update, cancel, wait)`, else `start_local_print(agent, PrintParams, update, cancel)`; a file already on the printer `start_sdcard_print`; upload only `start_send_gcode_to_sdcard` | **not built** |
| Pause, resume, stop, progress | `send_message_to_printer` with `print` commands | **not built** |

**What loading it from this app would take (the owner's decision).**
The plug-in's interface is a C++ one, not a C one: every entry point
takes and returns `std::string` by value, the callbacks are
`std::function` (`OnUpdateStatusFn`, `WasCancelledFn`, `OnWaitFn`,
`OnMessageFn`…), and `PrintParams` is a struct of `std::string` and
`bool` fields (bambu_networking.hpp l.235). Rust cannot call that
directly: it needs the same C++ standard library and compiler the
library was built with, on each system. The ways: (1) a small C shim, a
C++ library built with UltraNet's toolchain that loads it and offers a
plain C interface (`const char*`, function pointers) which Rust loads
with `libloading`; that needs `unsafe`, denied workspace-wide, opted
into locally by one crate with the reason; (2) UltraNet offering a C
interface of its own; (3) UltraNet run as a separate process the app
talks to over a local socket, with no foreign code in the app's
process. Its licence and how it may be shipped are not in the pinned
source (it is a private component); the reference ships it inside its
own bundle. Nothing of it was loaded, copied or looked for on this
machine, and the owner's data folder was not read.

**What a direct LAN send without the plug-in would take** (read from the reference's source only; nothing was built, probed or fetched).

From the reference's source: the plug-in is given, per print (`BBL::PrintParams`,
bambu_networking.hpp l.235; RemoteSend.cpp l.417-440): the printer's serial (`dev_id`), its IP, user
`bblp` and the printer's access code as password, the FTP folder for the model
(`DeviceManager::get_ftp_folder`), whether to use TLS for FTP and for MQTT, the sliced `.gcode.3mf`, the
plate number, the AMS mapping (`ams_mapping`, `ams_mapping2`, `ams_mapping_info`), nozzle info, bed
type, and the task options (bed levelling, flow and vibration calibration, first-layer inspection,
timelapse, use AMS). The reference names the ports in its diagnosis texts (BambuSendDiagnosis.cpp
l.213-227): MQTT 8883 and FTPS 990; it dials the printer's broker at `<ip>:8883` with the access code
(DeviceManager.cpp l.7151, `MachineObject::connect` l.3096). It does none of this itself: the MQTT
session, the upload and the print command are the plug-in's. Its own rule on what a printer accepts
(BambuSendDiagnosis.cpp l.122-133, DeviceManager.cpp l.3296-3340): a printer not in "LAN Only +
Developer Mode" ("secured mode") rejects every unsigned command in the `print`, `upgrade` and `camera`
namespaces and every `system` command but `get_*`; "EdgeSlicer does not sign". Status requests
(`pushing`/`pushall`, `info`/`get_version`) are answered without a signature (BambuConnectStatus.hpp).

So, without the plug-in, a send would be: (1) upload the `.gcode.3mf` over implicit FTPS on port 990
(user `bblp`, the access code; the printer's own certificate, not one a system trusts) into the model's
FTP folder; (2) over MQTT on TLS port 8883 (user `bblp`, the access code), publish a `print` /
`project_file` command naming the file, the plate's G-code inside it and the task options to
`device/<serial>/request`, and read `device/<serial>/report` for the answer and status. The exact topic
names, the `project_file` fields and the certificate handling are not in the reference's source (they
are the plug-in's); they are described in public community documentation (OpenBambuAPI), not checked
here, and nothing was fetched. Step (2) is a `print` command, so it works only on a printer in LAN Only
+ Developer Mode: on a printer in the default (secured) mode it needs Bambu's signature, which only
Bambu's own software (the plug-in, Bambu Connect) has. That is why the reference's own answer for such
printers is Bambu Connect. Building it here would need: an FTPS client (implicit TLS, a certificate
pinned or accepted per printer), an MQTT 3.1.1 client over TLS, the printer's serial and access code
kept per printer (Rust-side, as API keys are), the AMS mapping from the plate's filaments, and tests
against a fake printer on 127.0.0.1 (the reference has `tests/fake_bambu_status.py` for status).

### A Bambu Lab printer through UltraNet: what is built

The owner's decision (2026-11-13): UltraNet runs as a separate process, a
bridge built in UltraNet's own repository, and this app talks to it over
the bridge's standard input and output (`ULTRANET_BRIDGE.md` is the
contract: transport, framing, versions, every request and event, the
access code, the security model, a C++ mapping of each message).
`src/ultranet/` is this app's side; `src/api/bambu_lan.rs` the session's
calls (`bambu_*`); `ui/bambu.js` the page. Everything here was checked
against a mock bridge only (`ultranet::mock` in the tests, a Python twin
for the browser), never against UltraNet or a printer.

| The reference | Where | Here |
| --- | --- | --- |
| Loading the plug-in: `<datadir>/plugins/`, `ultranet.txt`, the version pin (`is_compatible_version`, first 8 characters of "02.01.01.52"); "Network plug-in missing" and its reasons | NetworkAgent.cpp l.35-44, l.361; PluginGuard.cpp; GUI_App.cpp l.5490-5550 | **added**, as the bridge: found in `EDGE_ULTRANET_BRIDGE`, `<this app's data folder>/plugins/ultranet-bridge`, or beside the app; started only when something needs it; `hello` first; refused when too old, too new, without the methods it needs, without its plug-in, or with a plug-in it cannot use, each said. With none found: "Network plug-in missing" and that no bridge was found; nothing is started or sent. A bridge that dies ends every request and send waiting ("The UltraNet bridge stopped."), is started again by the next thing that needs it, and not after 3 deaths in a minute until "Retry" |
| "Connect the printer using IP and access code", "Manual Setup": IP, "Access Code", "SN", "Printer model", "Printer name", Step 1-3; "Connect" on only with a valid IP, eight letters or digits, fifteen characters of serial and a name; the serial upper-cased | ReleaseNote.cpp l.1709-2490 | **added** (Device's "Add"). The printer is kept in `bambu_printers.json` of the data folder (with whether it has a code), its code in the system's store (macOS Keychain, Windows Credential Manager, Secret Service; `src/secrets.rs`, one item for every printer), read only at the person's first Connect or send of the run and kept for the run, written only when a code is added, changed or removed; where the store is not there or refuses, in `bambu_printers_secrets.json` (mode 0600) and the Device panel says so ("... could not be used: <why>. Access codes are kept in a file on this computer instead, readable by your user account only."); codes left in that file by an earlier version move to the store on its first use, the file removed only once the store gave them back (ULTRANET_BRIDGE.md section 10). Never in a project, never answered to the page. **differs**: the reference keeps the code in `app_config` in plain text; Device dials the selected printer by itself, as the reference does, only when its code is at hand without asking the system's store (a store already read this run, or the file); otherwise "Connect" does, so that only the person's action can make macOS ask **differs**: no auto-detection (`bind_detect`): the reference's macOS path, manual entry, is the only one; the session says why a field is refused |
| Connecting: `connect_printer(serial, ip, "bblp", code, ssl)`, then `pushall` and `get_version`; "Incorrect password" on a refused code (the code forgotten), "Connect %s failed! [SN:%s, code=%s]" otherwise | DeviceManager.cpp l.3088; GUI_App.cpp l.2630-2720; LanAccessCodeWatch.hpp | **added**. A dial waits 20 s for the plug-in's answer ("Synchronizing device information time out") |
| The printer's reports | DeviceManager.cpp `parse_json` | **added** for what is shown and checked: `gcode_state`, `mc_percent`, `mc_remaining_time`, `layer_num`, `total_layer_num`, `subtask_name`, `job_id`, temperatures, `sdcard`, `fun` (Developer Mode), `fun2` (internal storage), `nozzle_diameter`, `nozzle_type`, the AMS (`ams_exist_bits`, `tray_exist_bits`, each tray's type, preset id, colour, remain), `project_file` refusals |
| "Send print job to": printer, "Refresh", the plate's bed ("Plate: ..."), each filament's AMS slot (auto-matched, changeable), "Print Options" ("Bed Leveling", "Flow Dynamics Calibration", "Timelapse", "Enable AMS"; the first three remembered), the status line, "Send" | SelectMachine.cpp | **added**. The status line in `update_show_status`'s order and words: empty plate, synchronizing / time out, refused code ("The printer refused the access code. Re-enter it", which asks for it again), incompatible model (`device_matches_profile_model` with `compatible_machine`), "The printer is busy on other print job", the two SD card messages, the timelapse SD card tip, "Filaments to AMS slots mappings have been established...", "Please click each filament above to specify its mapping AMS slot..." (Send off). **added** (stage 3, the account): the account's printers not added yet are listed after those added, under "Bambu Lab", each with "Connect the printer using IP and access code"; choosing one opens that dialog with the serial, name and model filled in and the code left to the account's (the cloud gives no address; nothing looks for one on the network), after which it is a printer added like any other and is dialled and sent to over the LAN (ULTRANET_BRIDGE.md section 16.5). A nozzle rack (H3C, P3C): the slots of its AMS 3H or 3P and its spool holders that feed a nozzle now (`rack_bound_slots`), called "1" to "9" and "1-Ext" to "9-Ext"; "Enable AMS" is not offered there, as every filament needs its slot; a slot whose nozzle is not the size, hardness or thickness (TPU285, 2.85 mm) the filament was sliced for blocks the send (the reference looks at the extruder's nozzle only, which a rack does not report); one of another flow than the nozzle the slice has the filament on is asked about, in a rack of several flows too. Two extruders (H2D, H2D Pro, X2D): each filament is matched to, and offered, only the slots and the spool holder ("Ext-L", "Ext-R") that feed the extruder the G-code prints it with (its `; filament_map`), a slot of the other side turns "Send" off in the reference's words, "Nozzle Offset Calibration" is there and remembered, both nozzles go out in `nozzles_info`, each side's nozzle size and hardness are checked, and its flow is warned of (the reference does not look). The H2C (two extruders, a rack on the right): as those, and `nozzle_mapping_request` carries `get_auto_nozzle_mapping` (BambuNozzleMappingRequest.cpp, V0) with the nozzle the slice has each filament on, for a plate that prints on the right; a size the printer has on neither place of that extruder, and more places set by number than it has nozzles of the size, block in the reference's words, a filament too hard for all that fit blocks too, and a kind (Standard, High Flow) it lacks there is asked about. One that names no nozzle of its rack is asked about and sent to, the printer being asked with the nozzles it did name or, naming none, the preset's (`build_v0_request`). With no AMS, two extruders print from their spool holders, matched and sent as beside an AMS (`task_use_ams` false, `use_ams`; the reference sends no mapping then). While the dialog is open the printer is asked the same (`check_nozzle_mapping`), with the reference's notes while it has not answered (15 s) and when it refuses; neither stops the send, as the bridge asks again and does without an answer. **differs**: refused in words, by the report, the printer's model or the plate's preset: a plate that does not say which nozzle prints each filament, a printer and a plate that do not both have two extruders or do not say which prints what, a rack that has not said what feeds its nozzles, a rack printer (H3C, P3C) fed by spool holders alone, an AMS of a kind not known, no thumbnail, no "Auto Refill", no timelapse slicing warnings (the engine writes none); "Send" sends nothing without one question answered (`send_ask` in `src/api/bambu_lan.rs`): when `on_ok_btn`'s "Please check the following:" warning has lines (the printer type, the AMS blacklist warnings, unknown filaments in the mapping, the nozzle diameter) and "Confirm" is pressed, that is the question and the plate is sent; otherwise "Print this plate on %s (%s)?" (the printer's name and address) is asked, as everything that makes a printer act is asked here (the reference sends on "Send" when there is no warning). A warning that appears after only that question was answered is asked as well (the owner's decision of 2026-11-27: not both questions) |
| "Send to Printer SD card": printer, "Refresh", the name, the status line, "Send"; the sliced file of the plate shown or of every plate put on the card, nothing started | SendToPrinter.cpp; Jobs/SendJob.cpp | **added** (`bambu_store.rs`, `bambu-store.js`; `bambu_store_prepare { project?, all?, dev_id?, connect? }`, `bambu_store { project?, all?, dev_id, name, pictures?, crossing? }` answering `{ task }` for `bambu_task`): refused for another model, while the printer updates or calibrates itself, and without a card; a printer that prints is given the file. The name loses the letters the printer cannot take (`sanitize_upload_filename`). In the plate's print history as "Uploaded only". **differs**: no small file goes first to try the access code, since the file itself tells; a printer that does not say whether it takes files is sent to. Tried against the mock bridge only |
| The send dialog of a printer with a left and a right nozzle: the AMS slots and spool holders confirmed under "Filament arrangement..."; "Change filament arrangement..." | SelectMachine.cpp l.470, l.1536, l.1567, `apply_confirmed_trays` l.1582 | **added** (`bambu_send_prepare` and `bambu_send`: `unslotted`, `arrange`; `Session::confirmed_slots`). The link closes the dialog, opens the window and slices the plate again by it; shown with the same statuses as there. **differs**: a slot is taken only where the printer is the one the plate was confirmed for, the slot holds the spool it held then (colour and type), and the filament is the one it was picked for; the reference takes any slot with any spool in it, on any printer. One that is not taken is matched by colour and type, which the dialog says with the reason, and "Send" asks about. A change to another slot or nozzle does not matter. "Send" goes by the slots the dialog showed (`shown`): reckoned otherwise by then, nothing is sent, it says so and the dialog is drawn anew; slots picked by hand stay to it |
| The auto-match | DeviceManager.cpp `ams_filament_mapping` l.948, `is_valid_mapping_result` l.1249; BambuSendMapping.cpp `compose` | **added**: nearest colour of the same type, a tray once (shared by the same colour), else the order mapping (never onto a rack's slots, which go out as 28 and on for an AMS 3H, 37 and on for an AMS 3P, a holder by its own id), else the colour matches kept; the three strings of the job. As the reference matches since aceRage/EdgeSlicer#1039 (`AmsMatch.cpp`): CIE76 on sRGB in 0..1, a pick keeping its own distance, the tie-break by that column's tray; its table of 360 choices is a test here (`the_auto_match_picks_as_the_reference_does_since_1039`) |
| Checks on "Send" (`on_ok_btn`): "Please check the following:", the printer type, the AMS blacklist warnings and prohibitions ("Errors"), unknown filaments in the mapping, nozzle diameter, nozzle hardness (blocks), then "Please click the confirm button..." / "Please fix the error above..." | SelectMachine.cpp l.2157-2430; DeviceManager.cpp `check_filaments_in_blacklist` | **added**. The blacklist as aceRage/EdgeSlicer#1039 decides it: vendors compared without case or spaces, so the entry for Bambu PET-CF and PA6-CF counts: a warning since the list changed, in the list's own words, as the reference has no sentence for it and its warning is empty; a "Third Party" entry (the TPU prohibition, the PVA and CF warnings) applies to every filament, Bambu Lab's included, as Bambu Studio does. **differs**: the hardness a filament needs is its own preset's `required_nozzle_HRC` (the reference looks it up by type among Bambu's presets); a prohibition is waived for a rack's spool holder, which does not feed through an AMS |
| The send (`PrintJob::process`, LAN): the access-code check (a small upload, `start_send_gcode_to_sdcard`, "verify_job"), `start_local_print`, progress by stage ("Sending print job over LAN(…)"), the printer watched 25 s for the job, the diagnosis's sentences on failure, "Successfully sent. Will automatically jump to the device page in %ss"; a secured printer said before anything is sent | Jobs/PrintJob.cpp; BambuSendDiagnosis.cpp | **added**. The sliced file is the one "Export plate sliced file" writes, in the system's temporary folder, removed when the send ends. "Cancel" during the send cancels the job. **differs** (stage 3): a failed access-code check is said by the cause the bridge proves (`job_done`'s `failure`, ULTRANET_BRIDGE.md section 17): a refused code as the diagnosis's "the printer rejected the access code" with "The printer refused the access code. Re-enter it"; a printer not reached as its "could not connect to the printer"; a broken transfer as its "uploading the file to the printer failed", with the app's own detail that the code was accepted; a failure with no cause named as "The access-code check failed: the printer did not take the small test file (error %1%).", its possible causes as possible, and "Input access code" offered. The reference asks for the address and code again after any failed check (section 4's C++ errors, #11); the print's own failed upload is said by the proven cause too. **not yet**: the log location line ("Details: ..."), print history, the G-code archive |
| Pause, resume, stop | MachineObject `command_task_pause` / `_resume` / `_abort`; StatusPanel.cpp l.2031-2063 | **added**, with the reference's question before "Stop" only; refused for a printer not in Developer Mode |
| The Bambu Lab account: the Account menu ("Bambu Lab: <name>" / "Bambu Lab: signed out", "Log in to Bambu Account...", "Log out of Bambu Account" and their tooltips), the sign-in dialog ("Login", 650 x 840, Bambu's `/sign-in` with the `BBL-Slicer/v02.08.02.61` User-Agent, its `user_ticket_login` and `user_login` messages, "Login failed. Please try again."), the account's printers ("My Device": name, model, online, the access code the cloud gives), sign-out, an expired session ("Login information expired. Please login again.") | MainFrame.cpp l.3297-3307; WebUserLoginDialog.cpp l.84-134, l.273-370; LoginUserAgent.cpp; GUI_App.cpp l.6445-6470, l.6873-6880; DeviceManager.cpp l.502-507, l.8393-8411, l.8669-8755 | **added** (the owner's decision of 2026-11-26; ULTRANET_BRIDGE.md section 16, through the bridge's `account_*` methods; `src/ultranet/account.rs`, `src/api/bambu_account.rs`, `ui/bambu.js`). The sign-in page opens in a window of its own (`bambu-sign-in`) that goes only to `https` pages of bambulab.com and its subdomains, opens no other window of the app's and has none of its commands; its `window.wx.postMessage` is a script of the app's that turns the message into a navigation the window's guard stops and reads, so the ticket goes to the Rust side and the bridge, never to the main page. The tokens and the account's codes are kept in the system's store item, in a versioned `account` field of their own (section 16.4); who is signed in and the account's printers (no codes) in `bambu_printers.json`. The account's printers are listed in Device's Bambu panel under the account, marked "Bambu Lab", with "Add" for one not added by hand (serial, name and model filled in; the address asked for, as the cloud gives none, and the code may be left empty: the account's is used). A code typed for a printer wins over the account's (`get_access_code`). Sign-out removes the account's printers and codes; a printer also added by hand stays with its own. **differs**: in Device's Bambu panel, not a menu of the title bar; the session is not restored when the app starts (`bambu_network_start`) but on the person's "Refresh", or when Device opens and the store is at hand, so starting the app never asks the system's store; the reference keeps a code the cloud gave in `app_config` (`access_code`, plain text) after the sign-out, here it goes with the account; the avatar and e-mail are not shown or kept. Google, Apple and Facebook (`get_localhost_url`, `thirdparty_login`) sign in in the system's browser, which comes back to a listener on `localhost:13650`, or another port where that is taken (`src/ultranet/callback.rs`; HttpServer.cpp `bbl_auth_handle_request`, `LoginTicketGate.hpp`); **differs**: it listens for 15 minutes and takes nothing before the page sent somebody to the browser, where the reference's stays until the app is closed. Links of the page to other sites (`new_webpage` too) and those that want a window of their own open in the system's browser; **differs**: the reference loads the latter in the sign-in window, with no way back. One button at the left is the account, "Log in to Bambu Account..." or the name with "Refresh" and "Log out of Bambu Account" under it; "signed out" is not said beside it. **not built**: printing through Bambu's cloud (by decision: account printers are printed to over the LAN). **added** (stage 3): the account's printers in "Send print job to" (above), printed to over the LAN with the account's code and the address the person typed; and in Device's printer list too, as the reference has one machine list for both (`SelectMachinePopup`, opened from Device's side bar in Monitor.cpp l.325-333 and from the send dialog): those not added yet after the printers added, under "Bambu Lab", sorted by name as `update_user_devices` sorts "My Device", the same list and the same choice as the send dialog's (`drawBambuPrinterChoices`, `pickBambuAccountPrinter` in `ui/bambu.js`), choosing one opening "Connect the printer using IP and access code" filled in, the code left to the account's, the printer then added, selected and dialled. **differs**: the reference's "My Device" selects an account printer at once and reaches it through the cloud (or the LAN where it is in LAN mode); here its address is asked first, as the cloud gives none, unless the printer was heard of on the network; no online, offline or busy state in the list (the panel's list under the account says online or offline) |
| Bambu's cloud printing | | **not built**, by decision: LAN only |

#### Errors found in the C++ (UltraNet pass), and what became of them

Each was found by reading the pin while porting; the C++ side measured
them against its main before changing anything.

| # | Where (at the pin) | What | Became |
| --- | --- | --- | --- |
| 1 | NetworkAgent.cpp l.1071-1072; Jobs/PrintJob.cpp l.608, l.621 | `connect_printer` logs `password=` on failure; the send formats the access code into `error_text` | **already fixed** for the log line by aceRage/EdgeSlicer#1010 (logs its length); `error_text` was **confirmed as dead code that never reached a log or a dialog** and removed in #1038, which also took the access code, the cloud tokens and the bind pin out of five other log lines a sweep found |
| 2 | DeviceManager.cpp l.891-898 | the AMS colour distance hands `RGB2Lab` 0..255, it expects 0..1 | **confirmed**, fixed in #1039 (CIE76 on 0..1; 13 of 360 test choices change). The port does the same |
| 3 | DeviceManager.cpp l.1170, l.1241 | a pick copies the tray's own, never set, `distance`; the 6000 fallback reads it | **confirmed**, fixed in #1039 (a pick keeps its own distance; the fallback drops only an opacity mismatch). The port does the same |
| 4 | DeviceManager.cpp l.1156 | the tie-break indexes the tray map by column | **confirmed**, fixed in #1039 (the column's tray). The port does the same |
| 5 | DeviceManager.cpp l.972 | the exclude list's `continue` excludes nothing | **holds as code, changes no pick** (no caller passes a list); written to exclude in #1039. The port has no exclude list |
| 6 | DeviceManager.cpp l.8691 | a "Third Party" entry's compare is always true, so it hits Bambu Lab filaments; "Bambu Lab" never equals the list's "Bambulab" | first part **kept on purpose** in #1039 (Bambu Studio applies those entries to every vendor), the port follows it; second part **confirmed**, fixed in #1039 (Bambu PET-CF and PA6-CF prohibited in an AMS slot), the port does the same |
| 7 | SelectMachine.cpp l.2190, l.2256 | `m_filaments[i].brand` where `fs.brand` is meant | **holds as code, changes no result** (the two lists are in the same order); changed in #1039 |
| 8 | DeviceManager.cpp l.3163 | `is_info_ready`'s 15 s freshness limit never applies | **confirmed, not changed** (#1040): enforcing it needs a printer to see how often an idle one pushes; for the owner. The port waits for a first report only |
| 9 | SelectMachine.cpp l.3605 | `is_show_timelapse` compares one word with "Snapmaker Orca" | **confirmed**, fixed in #1040 (reads the header's `; generated by` line); for G-code this build slices nothing changes, and the port shows Timelapse as before |
| 10 | ReleaseNote.cpp l.2452-2456 | the add-printer check returns before the buttons update on a non-alphanumeric code | **confirmed by reading**, fixed in #1040 (`break`). The port's dialog turns "Connect" off then |
| 11 | Jobs/PrintJob.cpp l.228-233; SelectMachine.cpp l.2729-2733 | the access-code check (`start_send_gcode_to_sdcard`) failing for any reason is logged "access code is invalid" and handled as a refused code: the send dialog is reset (`EVT_CLEAR_IPADDRESS`, which only calls `prepare_mode`, so the status line loses the error) and the address and code are asked for again with no reason given, so a printer that could not be reached, a full or write-protected card, or a broken transfer is said to have refused its code (and UltraNet answers -5010 for all of them) | **fix PR aceRage/EdgeSlicer#1224** (the owner's small fix: the failure is logged with its result and shown with every possible cause, the dialog is not reset; naming the proven cause in the C++ comes later). The port says the cause the bridge proves (ULTRANET_BRIDGE.md section 17: `access_code`, `unreachable`, `upload`), and a failure it does not prove without a cause |

### The printer's page in the app

What is allowed, and why. `CLAUDE.md` says the page "loads nothing from the
network": that is about the app's own code and assets, and stays so. The
printer's own page, at the address the person typed, is the feature, and is
the one thing from the network the page shows:

- It is a frame (`#device-frame`) of another origin than the app's page,
  so it cannot reach the page's document, its `call`, or the session's
  token; `sandbox="allow-scripts allow-same-origin allow-forms allow-popups
  allow-downloads"` (same-origin is the printer's own origin, which its page
  needs for its own requests and storage; never top navigation),
  `referrerpolicy="no-referrer"`.
- The app's own document keeps its policy: scripts, styles, connections
  and images from itself only. In `--serve` the policy is sent with the
  page and names, in `frame-src`, only the origins of the connections in
  force when the page is loaded (each kept connection and each open
  project's preset address); a connection saved to a new address loads the
  page again (`hosts.js` `framable`; the session keeps every project as it
  was). In the window the policy is Tauri's, fixed when the app is built,
  so it cannot name the printer: `frame-src http: https:` (no `data:`,
  `blob:` or other schemes), everything else as before. The window's
  commands are given to the window's own page only (`capabilities/default.json`
  names no remote URL), so a framed page cannot call them.
- The API key is never put into the frame (above, `X-API-Key`).
- The frame is pointed at the printer only when Device is looked at.

Not checked in the window itself (the macOS web view and the Windows one may
treat an `http:` frame in the app's page as mixed content); in a browser
through `--serve` it is checked.

## 5. The project strip

Read from `ProjectStrip.cpp/.hpp`, `ProjectSessions.hpp` and their uses in
`MainFrame.cpp`, `Plater.cpp`, `GUI_App.cpp` and `Preferences.cpp`.

| C++ | Where | Here |
| --- | --- | --- |
| A column at the far left of the window, beside every tab, always shown, listing the open projects | `MainFrame::update_layout` l.1123, ProjectStrip.hpp (D1, D9) | **added**. Before: one model at a time |
| Each project is live: its own plater, with its model, plate, presets, slice, Preview, selection, camera and undo history. A switch saves and loads nothing; a slice running in a project out of sight goes on | ProjectStrip.hpp (P4), `switch_to`, `stash_active`, `show_slot` | **added**: `Session` holds every open project with its file, plate, choices of presets and settings, the slice of each plate, the tab it was on and where its Preview was left (`view`). Each slice runs on a thread of its own, so another project is looked at, or sliced, meanwhile. The page keeps each project's camera and what is selected in it; each project has its own undo history in the session (section 13) |
| The window starts with one project, "Untitled" | `ProjectStrip::ProjectStrip` | **added** |
| "New project" (File menu, Ctrl+N, the strip's "+"): a new "Untitled" right after the one shown, then "Untitled 2", "Untitled 3" (the lowest number free), on the printer of the project it was started from; a project that is itself empty and untouched is simply started again; lands in Prepare | `new_project`, `ProjectSessions::add`, `next_untitled_name` | **added** (`project_new`) |
| "Open project" (File menu, Ctrl+O, the strip's folder button): a file open already is shown instead (two spellings of a path are one file); an empty untouched project takes the file itself; otherwise a new project right after the one shown; lands in Prepare | `open_project`, `find_by_origin`, `normalized_path` | **added** (`project_open`). An STL opens the same way, the C++ taking only project files there |
| A project saved with other versions of the vendors' profiles: what it does not say was changed (`different_settings_to_system`) is put to the installed presets' values, so that it is printed with their G-code and limits as they are now. Said in the stage: "%1% project value(s) were replaced by the system presets' values on open.", each preset with four of its settings, and "Keep project values" | Preset.cpp `load_external_preset`, PresetBundle.cpp `load_config_file_config`, Plater.cpp `notify_project_value_resets` | **added** (`edge_engine::Model::catch_up`, `put_back` in the strip's tile): the same settings, the same words. Only for a file opened by a person (`questions`); the command line slices a file as it is, as the reference's does. **differs**: keeping them is a step like any other, which Undo takes back; the lists by nozzle keep the project's layout, and the nozzles' own processes their values. A project saved here names the versions (`profile_vendor_versions`) and what a person's own preset has other than its parent, which the reference needs to leave it as it is |
| A project with a filament or printer preset that is no vendor's, or with G-code changed over one: named, with "Please confirm that ... is safe to prevent any damage to the machine!" | Plater.cpp l.16140, PresetBundle.cpp `validate_presets` | **added** (`own_code` in the strip's tile, `project_own_code_seen`). **differs**: no dialog to click away; the names stand in the stage's notice, with the values replaced (owner, 2027-01-01). The G-code changed over the last filament and over the printer counts too (the reference's loop stops short of them), and it is called by its setting's name. Its "Don't show again" is in Preferences |
| A click shows a project. On Prepare or Preview the window goes to the tab that project was on; on Home or Device it stays | `select_project`, `after_switch` | **added** (`project_select`). **differs** (the owner's choice): no tile is marked on Home, and a click there goes to the project, in the tab it was on |
| A switch is refused, with a notice, while a job or an open tool holds the project shown ("The project cannot be switched now.") | `can_leave_active`, `Plater::project_swap_blocker` | not needed: nothing here holds a project |
| Ctrl+PgDn / Ctrl+PgUp go to the next / previous project, round the ends; on macOS also Cmd+Shift+] / [ and the Window menu ("Next Project", "Previous Project", the projects by name) | `cycle`, `neighbour_id`, MainFrame.cpp l.799, l.4268 | **added**: the keys (`project_cycle`) and, on macOS, the Window menu (section 17). In a browser (`--serve`) Ctrl+N, Ctrl+O and Ctrl+PgDn belong to the browser; in the app's window they are the page's |
| At most 8 projects (2 to 16, "Maximum open projects" under Preferences > Project): at the limit, "Too many open projects" asks which to close | `make_room`, `ProjectSessions::default_max_open` | **added**: 8, with the same question (`full` in the answer of `project_new` / `project_open`). **not yet**: the preference |
| Tiles: a thumbnail of the plate the project is on, rendered again a moment after it changes; an empty bed for an empty plate; a page with a folded corner until there is a picture | `render_active_thumbnail`, `on_paint`, `classify_tile_render` | **added**: the plate from above (the bed in its own shape, also a round one, and outlines), drawn again when the plate or the printer changes; the empty bed and the page likewise |
| The name under the thumbnail on at most two lines, broken only after a space, `_`, `-` or `.`, cut short with an ellipsis; the name is the file's without folder and extension | `wrap_name_two_lines`, `name_from_path` | **added**, the rule ported |
| The active project has an accent frame | `on_paint` | **added** (this app's accent, orange, not the C++ green) |
| An orange dot (top left) marks unsaved changes | `on_poll` (`is_project_dirty`), `on_paint` | **added**: the dot marks a project whose model is not the one it was opened or last saved with (an edit taken back by undo is no change), or whose choices (presets in use, bed type, the settings set here) are no longer those it was opened or saved with. Saving clears it |
| A badge (bottom right): going round while the project slices, a tick once every plate that holds objects is sliced; also for projects out of sight | `slice_badge`, `on_poll` (every 500 ms) | **added**, from `projects`, asked for twice a second (more often while something slices) |
| Tooltip: the name, the file, "Unsaved changes", "Slicing" | `tooltip_for` | **added** |
| A cross (top right, on hover) and the middle mouse button close a project ("Close project") | `hit_test`, `on_left_down`, `on_middle_down` | **added** |
| Closing asks first: with unsaved changes, "\"%s\" has unsaved changes. Save them before closing it?" (Yes / No / Cancel); while slicing, "\"%s\" is slicing. Stop slicing and close it?" | `close_project` | **added** (`project_close`, which answers `ask` until told `discard` / `stop`), the three answers: Yes saves (asking where for a project with no project file; a save called off keeps it open) |
| Closing the project shown shows the next one, else the one before; closing one out of sight changes nothing on screen; closing the last one leaves a new empty "Untitled", so the strip always has one | `successor_on_close`, `close_project` | **added** |
| A tile dragged up or down moves to where the line shows | `on_motion`, `drop_index_at`, `ProjectSessions::move` | **added** (`project_move`) |
| More tiles than fit: the wheel scrolls the strip | `on_wheel` | **added** |
| Tile menu: "Save", "Save as...", "Send...", "Close", "Close others", "Reveal in Finder" / "Show in Explorer", "Open in new window" | `show_item_menu` | **added**: "Save", "Save as...", "Close", "Close others". **not yet**: sending, showing the file, a second window |
| Strip menu: "Show thumbnails" / "Show names only", "Default width", "Collapse the project strip" / "Show the project strip" | `show_strip_menu` | **added**. "Language", which the strip's menu held while there was no Preferences, is now in Preferences (section 16, 17) |
| The right edge is dragged to widen the strip: 88 to 200, names alone at least 120; remembered | `StripLayout`, `on_motion`, `project_strip_width` | **added**, remembered by the page |
| The chevron folds the strip to a 24 wide rail: New and Open stacked, a mark for each project (filled for the active one, a ring when sliced, the unsaved dot); remembered | `set_collapsed`, `on_paint` | **added** |
| Closing the window with several projects open: one dialog, "Unsaved projects", "These projects have unsaved changes. Save the ticked ones before closing?", every unsaved one ticked, "Save" / "Don't save" / "Cancel"; with one project, "EdgeSlicer - Save": "The current project has unsaved changes, save it before continue?" (Yes / No / Cancel) | `confirm_close_all`, MainFrame.cpp l.604, Plater.cpp `close_with_confirm` l.25050 | **added** in the window: it is held open while a project is unsaved (`unsaved`), the page asks in these words ("EdgeSlicerRS - Save"), saves what is ticked and then closes it. **not yet**: "Remember my choice."; in a browser (`--serve`) nothing is asked, the session outliving the page |
| "Reopen the open projects at the next start" (off unless asked for): the projects written out at exit and read back | `save_session_for_restart`, `restore_session`, `SessionManifest` | **added** (`reopening.rs`): as the window closes, every project with something in it is written to `session` beside the settings, unsaved changes and all; the next start opens them as they were (name, the file it saves to, whether changed, plate, order, the one shown) and lets go of the copies. The plates slice again, as there. A project opened meanwhile stays in front. **better**: one project alone comes back too (the C++ wants two); a copy that cannot be opened is named and left where it is (there: a line in the log, and the copy is deleted). Not with `--serve`, which nothing closes |
| Project files opened from Explorer / Finder go into the strip ("Open project files from Explorer / Finder in": "New project tab" / "The current project") | `open_files_from_shell`, GUI_App.cpp l.9202 | **added** for a file named when the app is started (`startup`, **had**). **not yet**: a file handed to an app that is already running |

## 6. Shortcuts

| C++ | Here |
| --- | --- |
| The keys are one table, the menu bar's (`src/api/menu.rs`), bound once (`ui/menu.js`): in the window the system's menu bar holds every key with Ctrl (Cmd on a Mac) but Cut, Copy and Paste, and sends its id; the page reads the rest, and in a browser all of them. A key typed into a text field is the field's, but New, Open, Save, Save as, Quit and the next and previous project; Cut, Copy and Paste are the field's, or the text's when text is selected. The bindings that were in `app.js`, `save.js`, `scene-edit.js` and `gl/stage.js` (N, O, S, Shift+S, Cmd+Shift+] / [, Z, Ctrl+Z, Y, I, C, V, K, Del, Ctrl+0..6, Ctrl+A, Ctrl+E, Esc, C) moved there. "Keyboard Shortcuts" [?] lists them (section 17) | **added** (fifteenth pass) |
| Ctrl+N "New Project", Ctrl+O "Open Project" | **added** |
| Ctrl+PgDn / Ctrl+PgUp, Cmd+Shift+] / [: next / previous project | **added** |
| Ctrl+R "Slice plate" | **added** |
| Tab: "Switch between Prepare/Preview" | **added** (on the stage) |
| Up / Down: the layer slider; Shift or Ctrl with them: five at a time | **added** (Up / Down by one **had**) |
| Shift+G: "Jump to Layer" | **added** |
| Z: zoom to the objects | **added**: "Fit in all view" in 3D (section 9); "Fit part" from above |
| Ctrl+S "Save Project", Ctrl+Shift+S "Save Project as..." | **added** (and Cmd on a Mac), anywhere in the page but in a dialog; in a browser they are taken from the browser's own |
| Ctrl+P (Cmd+, on a Mac): Preferences; "?": the list of shortcuts; Ctrl+D: "Delete all"; Ctrl+X: "Cut"; Ctrl+Q: Quit (Windows and Linux; Cmd+Q in the application menu on a Mac) | **added** (fifteenth pass) |
| Ctrl+G ("Export plate sliced file"), Ctrl+Shift+G ("Print plate") | **not yet**: the sliced file is not written; "Print plate" is Bambu's. Ctrl+G's entry is shown, off |
| Ctrl (Cmd on a Mac) and an arrow: "Movement in camera space"; Space: the one object or part selected is renamed in the list | **added** in Prepare. **differs**: the move is always 10 mm (1 mm with Shift) the way the arrow points; the reference drops the step's height and moves by what is left, nothing at all up or down from the front |
| Left / Right, Home / End (the move slider), L (one layer mode), C (G-code window) | **added** in 3D, C in the eleventh pass |
| A, Shift+A, Q, Shift+Q, the gizmo keys, Ctrl+0..6, Ctrl+A / D / Z / Y / C / V / X, Del, 1–9, arrows to move objects | **added** in 3D: Ctrl+0..7 (the views), Ctrl+A, Esc, I and O, Ctrl+E (section 9); A, Shift+A, M, R, S, F, C, Ctrl+Z, Ctrl+Y, Ctrl+C, Ctrl+V, Ctrl+K, Ctrl+I, Del and the arrows (section 13; C is "Cut" in Prepare and the G-code window in Preview, as in the reference, and Up / Down move the cut plane while "Cut" is open); L, P, H, N (the painting tools), and while one is open its own keys: C, S, F, T, H, G for its tools, 1–9 and 1 then 0–6 for the colour tool's filaments, Ctrl and Alt with the wheel (section 13, "The painting tools"; where each is bound, section 17). 1–9, 1 then 0–6, and 0 for the default (the filament of what is selected, with no painting tool open), Page Up and Page Down (a turn by 45°). **not yet**: the other gizmos' keys |

## 7. What the page asks for

Every call takes JSON and answers JSON, but the seven at the end of the table,
which answer bytes (`Session::call_bytes`; section 11); an error is a sentence
to show. A call about a project takes `project` (its id) and means the one
shown when it is left out; one about a plate takes `plate` and means the plate
the project is on.

| Call | Takes | Answers |
| --- | --- | --- |
| `startup` | — | `{ model }`: a file named when the app was started |
| `language` | `system?` (the system's preferred languages, the page's `navigator.languages`) | `{ language, catalog, languages: [{ code, name }], table, search }`: the language the page is shown in (chosen and kept at the first run, section 16), its table as `tools/make_translations.py` wrote it, and the words of the settings pages' search fields in it (section 16) |
| `language_set` | `language` (a code of `languages`) | as `language`; kept. An error for a code not listed |
| `layout` | — | `{ sidebar_width, sidebar_min, sidebar_max, stage_min, groups: [{ kind, page, group, open }], folded_at_first: [{ kind, page, group }] }`: the page's layout as it was left (the sidebar's width dragged to, null for the usual one; the settings pages' groups folded or unfolded by hand) and the limits and first folds it holds to (`src/api/layout.rs`) |
| `layout_set` | `sidebar_width?` (whole pixels from `sidebar_min` to `sidebar_max`, or null); `groups?` (`[{ kind, page, group, open }]`: `kind` process, filament, printer or item, `page` and `group` message ids of that kind's pages, `open` true, false or null for as at first) | as `layout`; kept at once. Refused out of range, or for a group the pages have not got, nothing changed |
| `library`, `set_profiles { dir }` | | `{ dir, vendors }`. The folder set is kept for the next run |
| `printers` | `project?` | `{ first_run, installed: [{ vendor, brand, model, name, cover, variants: [{ variant, machine }] }], selected: { source: "preset" \| "project", vendor, machine, model, variant, added } \| null, project_printer, last: { vendor, machine } \| null, settings: { file, problem }, user: [{ name, vendor, model, variant, base }] }` (the person's printer presets; `selected.user` says the one in force is one of them) |
| `printer_catalogue` | — | `{ models: [{ vendor, brand, model, name, nozzle_diameter, x, y, z, toolheads, cover, enabled }], unread }` |
| `printer_cover` | `vendor`, `model` | `{ data }`: the picture as a `data:` URL, or null |
| `printers_save` | `project?`, `models: [{ vendor, model }]`, `filaments?` (the names of the filament presets ticked, kept with them) | as `printers`, and `added`, `removed` (`[{ vendor, model }]`), `switched: [{ project, name, from, to }]`. An error with none: "At least one printer must be selected." |
| `printers_default` | `project?` | as `printers_save`: adds the Snapmaker U1 when no printer is added |
| `printer_select` | `project?` and `vendor` with `model` (one of those added), `variant?`; or `vendor` with `machine` (a printer preset of one's own); or `variant` alone (another nozzle of the model the project is on); or neither (the printer a project starts with); `initial?` | as `project`; and `notice { title, text }` when plates' own bed types the printer does not take were taken away ("Plate bed types reset"); so does `project_set` given `source`, `vendor` or `machine` |
| `machines { vendor }` | | `{ machines }` |
| `presets { vendor, machine }` | | `{ processes, filaments, user_processes, user_filaments, usual_process, usual_filament }`: the vendor's made for the printer (for a printer preset of one's own, for the system printer it is made from) and the person's that go with it |
| `projects` | — | the strip: `{ active, max_open, projects: [{ id, name, path, dirty, empty, plate, tab, revision, slicing, plates_with_objects, plates_sliced, run, memory }] }`. `revision` counts the edits to the project's model; `memory`, while the slice `run` is short of it, is what to ask (`title`, `text`, `ok`, `cancel`, `again`) or to say (`notice`) |
| `memory_continue` | `project?`, `run`, `quiet?` | —: the slice goes on; with `quiet` none is asked about again |
| `project` | `project?` | a strip entry and `file`, `plates: [{ id, name, filaments, objects, sliced, failed, locked, own { bed_type, print_sequence, spiral_mode, first_layer_sequence, other_layers_sequence: [{ begin, end (null: "End"), order }] } (null or empty: the project's), customized (whether it sets any of them) }]`, `sliced`, `failed`, `has_settings`, `used`, `filament_count` (as many filaments as its settings describe, at least the highest anything prints in), `colours` (each filament's; null for a model with no settings whose filaments were never changed), `placed` (the project's `filament_nozzle_assignment`, `filament_side_pin`, `filament_map_mode` and `filament_map`; null without settings), `saved { printer, process, filaments }`, `choices { source, vendor, machine, process, filaments, bed_type, over { key: value }, filament_over [{ key: value }], printer_over { key or key#n: value }, layer_height, first_layer_height, wall_loops, closing_radius }` (`over` is every process setting set over the preset, `filament_over` each filament's own from filament 1, `printer_over` the printer's; the four after them are four process settings under their older names), `view`, `edit { revision, undo, redo }` (what there is to take back and to make again, by name, or null), `status`. All of it is of the model as it stands, edits included |
| `project_new` | — | the strip and `id`; or the strip and `full: true` |
| `project_open` | `path`, `questions?` (ask what there is to ask of a model's file), `brought?` (the number of a file asked about) | the strip and `id` (`already: true` when it was open); or `full: true`; or `bring`, an answer of `bring_begin` |
| `project_keep_values` | `project?`, `keep?` (`false`: only put the notice aside) | the strip, `said` (what came of it): "Keep project values", a step that can be undone |
| `reload_files` | `project?`, and what `reload` takes | `{ missing }`: the first file that is not found (`from`, `name`), or null when the edit can be made |
| `bring_begin` | `project`, `files: [{ path, step? }]` | reads the files: `{ id, ask, nothing, failed }`: `ask` is the first question (`title`, `text`, `yes`, `no`; without `no` something to be told) or null, `nothing` when nothing is left of them, `failed` what could not be read; held until it is taken or others are brought in |
| `bring_answer` | `id`, `yes` | the answer put to the files, and the next question |
| `bring_drop` | `id` | lets go of the files |
| `project_select` | `id` | the strip |
| `project_cycle` | `step` (1 or -1) | the strip |
| `project_move` | `id`, `index` | the strip |
| `project_close` | `id`, `discard?`, `stop?` | the strip and `closed: true`; or `closed: false`, `ask: "unsaved" \| "slicing"`, `name` |
| `project_save` | `project?`, `path?`, `accept?`, `suggest?` | saves the project as a project file (section 15): to `path`, else to the 3MF it was opened from (`.3mf` is added to a path without it). The strip and `saved: true`, `path`; the project then goes by that file and is saved. Or the strip and `saved: false` with `ask: "path"`, `name`, `suggested` (it has no project file: ask where, offering that path), or with `ask: "losses"`, `name`, `losses` (sentences: what its file held that would not be kept; nothing was written; `accept: true` writes it all the same). With `suggest: true` only `{ suggested }`, for "Save as..." |
| `project_covers` | `project?`, `path?` | `{ plates, of }`: the plates with something to print that have no picture showing them as they are, and a name for how the project looks now; the page draws them and gives `project_save` `covers: { of, pictures }`, left out when the project looks otherwise by then. `later: true` when a save would ask for a path first |
| `unsaved` | — | `{ unsaved: [{ id, name, path }], projects }`: the projects with unsaved changes, for the question asked before the window closes |
| `project_set` (what is set for `bed_type`, `process` or `filaments` is kept with the printer the project is on) | `project?` and any of `plate`, `tab` (`prepare` / `preview`), `view` (a small object), `source` (`project` / `presets`), `vendor`, `machine`, `process`, `filaments`, `bed_type`, `layer_height`, `first_layer_height`, `wall_loops`, `closing_radius` (null to clear), `initial` (these are what it starts with) | as `project`. A change to what it is sliced with drops its slices and stops one that is running |
| `process_pages` | — | the process pages as the reference has them: `{ pages: [{ title, groups: [{ title, lines: [{ keys, label?, tooltip? }] }] }], options: { key: { label, tooltip, type (bool, int, float, percent, float_or_percent, enum, string, strings), unit?, min?, max?, max_literal?, values?, labels?, open?, mode (simple, advanced, developer), list?, multiline?, code?, full_width?, height?, default } } }`. The same for every project; asked for once |
| `process` | `project?`, `flow` ("standard", unless said; "high_flow" or "both") and `nozzle` (from 1): whose speeds are answered; `tool` (from 1): that nozzle's process instead of the plate's, with `tool: { nozzle, name, shared: [key], shared_out }` (or `refused`) in the answer | `{ project, source, name, values { key: value } (by the preset, or the project's own settings, or the default), set { key: value } (what is set over them), counts { page: number set }, changed, hidden: [key], off: [key] (the reference's rules), unread: [key] (what a slice with these settings does not read), notes { key: [sentence] } (the engine's notes), refused (why the engine would stop, or null), flows (null where one value is for all; else { flow, nozzle (shown), flows [{ flow, filaments (numbers, from 1, of those printing with its values), changed }], nozzles [{ label, changed }] (empty unless each has its own), differ (whether the two flows do) }), separate (null for one nozzle; else { on: each nozzle has its own values, refused: why it cannot, note: whose process the nozzle shown prints with instead }) }` |
| `process_set` | `project?` and `key` with `value` (null gives it back to the preset), or `reset: true` (gives all back), or `copy: "standard"` or `"high_flow"` (gives both flows that one's values), or `separate: true` (each nozzle values of its own) or `false` (all those of `nozzle`); `flow`, `nozzle` and `tool` as `process`: which value is set ("both": each; for `tool` that nozzle's alone, unless the nozzles share the setting); `answers`: "yes" or "no" for each question so far | as `process`; or `{ question: { key, title, text, yes, no } }` with nothing changed, where the settings need one another: the words, and its buttons (`no` null: a notice). The same call with one answer more goes on from there. An error, with nothing changed, for a value the option does not take or the engine would stop at. A change drops the project's slices |
| `settings_pages` | `kind` (`process`, `filament`, `printer`) | as `process_pages`, for that kind. A printer's page with `per: "extruder"` ("Extruder %d") stands for one page for each extruder; a page with `flavors` is shown for those G-code flavors only. An option may also have `vector` (a value for each filament or extruder), `modes` (a value for the normal mode, then the silent), `override` (`printer` or `process`) with `of` (a filament's own value of that option, "nil" while off), `widget` (set in a dialog of the reference's own), `own` (the tab's own, `extruders_count`); a line may have `full` (the row is named with the option's `full_label`) and `labels` (a name for an option on that line) |
| `settings` | `project?`, `kind`, `filament` (from 1; for `filament`) | as `process`, and for a filament or the printer: `filament`, `filaments`, `extruders`, `pages` (the titles as they stand, "Extruder 1" …), `away` (pages not shown for this G-code flavor), `labels` (a line's name by the rules, by its first option), `fallback` (what an override that is off stands for), `fixed` (why an option is not set here), `gcode_flavor`. An extruder's own option is named `key#n`, n from 0, in every list |
| `settings_set` | `project?`, `kind`, `filament?` (for a filament also `flow`: `both`, `standard`, `high_flow`, and `size` in mm: the nozzles it is for, any by default; `settings` takes the two as well and answers `nozzles`), and `key` (or `key#n`) with `value`, or `reset: true` (that kind's, and that filament's, all back) | as `settings`. Refused with the reason, nothing changed: a value the option does not take; an excluded bed area that crosses itself or takes no ground (Field.cpp 786); "nil" for what is not an override; an extruder or a filament the project has not got; an option set in a dialog of the reference's own, or that is the preset's and not a filament's; a value the engine would stop at with the block printed in that filament |
| `user_presets`, `presets_reload` | — | `{ dir, printer, process, filament: [{ name, inherits }], unread: [{ file, reason }] }`: the person's presets (section 8, "User presets"), as read at the start or read again from the disk; `unread` the files there that could not be taken as presets, left as they are |
| `preset_check` | `project?`, `kind` (`process`, `filament`, `printer`), `filament?` (from 1), `name?`, `preset?` (the one renamed), `rename?` | `{ kind, name, suggested, current, level (ok, warn, invalid), message, title }`: what the save or rename dialog says of a name as it is typed, in the reference's words and order (`validate_preset_name`); `suggested` is "<name> - Copy" for a system preset |
| `preset_save` | `project?`, `kind`, `filament?`, `name`, `accept?` | as `project`, and `saved: true`, `preset`: the project's preset of that kind with what is set over it, saved as one of the person's and chosen in its place with nothing over it. Or `{ saved: false, ask }` when the name is one of theirs (`accept: true` saves over it). Refused with the reason: a name that cannot be had, a project on its own settings, a session with no data folder |
| `preset_rename` | `project?`, `kind`, `preset`, `name` | as `project`: every open project and what is remembered with each printer name it so. Refused: a system preset ("System presets cannot be renamed."), a name taken |
| `preset_delete` | `project?`, `kind`, `preset`, `confirm?` | without `confirm`, `{ deleted: false, title, ask }` (the reference's question, "Used by:"); with it, as `project` and `deleted: true`. Refused: a system preset, one others inherit (the reference's message with their names) |
| `preset_changes` | `project?`, `kind`, `filament?`, `to?` | `{ kind, filament, name, count, pages: [{ title, extruder, groups: [{ title, rows: [{ key, label, old, new }] }] }], transfer, note }`: what is set over the preset, old and new, by page and group; with `to`, whether the reference carries them over to that preset without asking (`transfer`: a process, a filament of the same type) and the sentence it says (`note`) |
| `preset_compare` | `project?`, `kind`, `vendor?`, `all?`, `left?`, `right?` | `{ kind, vendor, system, user }` (what can be compared: those offered for the project's printer, or with `all` every one of the kind); with `left` and `right`, also `count` and `pages` as `preset_changes` (`old` the left's value, `new` the right's) |
| `preset_transfer` | `project?`, `kind`, `filament?`, `from`, `to`, `keys` | the project as `project` has it, with `transferred` (how many were set): the options `keys` of `from` set over `to`, which the project must be on ("You can only transfer to current active profile because it has been modified." when it is on another with changes); each through `settings_set`'s checks |
| `preset_import` | `path` or `paths` (`.json`, `.zip`, `.orca_printer`, `.orca_filament`), `overwrite?`, `keep_untrusted?` | `{ imported: true, printer, filament, process, passed, removed, title, message, presets }`; or `{ imported: false, title, ask, conflicts }` ("Overwrite config", before saving over one of theirs: `overwrite` true or false answers it), or `{ imported: false, title, ask, remove, keep, untrusted }` ("Untrusted settings in file": `keep_untrusted` answers it). For the menu bar to call: no entry of the page's own |
| `preset_export` | `path?` (a folder), `type` (`printer_bundle`, `filament_bundle`, `printer`, `filament`, `process`), `names?`, `replace?` | without `path`, the choices `{ types: [{ type, title, note }], printer_bundle, filament_bundle, printer, filament, process }`; with it, `{ exported: true, files, message }`, or `{ exported: false, file, ask }` when the zip is there (`replace` answers it). For the menu bar to call |
| `filament_selection` | `models?` (`[{ vendor, model, nozzles? }]`, the printers ticked; none: those added) | the guide's filament page: `{ printers: [{ model, nozzles }], types, vendors, filaments: [{ key, name, vendor, type, members, models, selected, default }] }` (section 8, "Filament Selection and the Filament manager") |
| `filament_selection_save` | `names` (the filament presets ticked) | `{ enabled }`; kept as the `filaments` section. Refused with none: "At least one filament must be selected." |
| `filament_manager` | `project?` | `{ rows: [{ key, name, members, vendor, type, source ("System", "User"), printers, enabled, in_use, lock ("", "in_use", "user") }] }` |
| `filament_enable` | `project?`, `changes: [{ key, on }]` | as `filament_manager`, the changes kept at once; a locked row is passed over |
| `create_printer_choices` | — | `{ vendors: [{ vendor, models }], nozzles, existing, template_vendors }`: the lists of "Create Printer/Nozzle" |
| `create_printer_models` | `vendor`, `nozzle` | `{ models }`: "<model> @ <nozzle> nozzle", the nearest first |
| `create_printer_presets` | `vendor`, `model`, `template` | `{ printer, filaments, processes }`: the presets the second page offers |
| `create_printer_check` | the first page (`type`, `custom`, `vendor`, `model`, `printer`, `nozzle`, `bed`, `origin`, `height`) | `{ ok: true }`, or refused with the reference's words |
| `create_printer_bed_file` | `kind` (`model`, `texture`), `path` | `{ path, name }`, or refused ("Invalid file format.", "The file exceeds %d MB, please import again.") |
| `create_printer` | the first page, `bed_model?`, `bed_texture?`, `preset_vendor`, `preset_model`, `template`, `filaments`, `processes`, `rewrite?`, `rewrite_presets?`, `project?` | as `project`, with `created: true`, `printer`, `presets` (the presets written); or `{ created: false, step, title, ask }` before anything is written over |
| `create_filament_choices` | — | `{ vendors, types }`: the lists of "Create Filament" |
| `create_filament_presets` | `project?`, `type` | `{ base: [{ name, printers: [{ printer, preset }] }], table: [{ printer, nozzles: [{ nozzle, machine, presets }] }], current: { machine, filament } }` |
| `create_filament` | `custom`, `vendor`, `custom_vendor`, `type`, `serial`, `presets: [{ printer, preset }]`, `continue_name?`, `rewrite?` | `{ created: true, name, filament_id, presets }`, or `{ created: false, step ("name", "rewrite"), title, ask }`; refused with the reference's words |
| `settled` | `project?` | `{ printer: { source, name, vendor, model, variant, nozzle_diameter, bed, excluded, height, gcode_flavor, host_type, print_host, print_host_webui, has_api_key, bed_types { enabled, in_force, choices } }, process: { name, layer_height, first_layer_height, wall_loops, closing_radius } }`, either null when nothing is chosen; and `nozzles`, null for a printer with one: `{ tiles, sizes, flows, automatic, sides, by_hand, by_hand_only, plate, replaced, dropped }`, `mixed` whether they are of more than one size, a tile's `process` being `{ name, plate, picked, chosen, favorites, inside, user, choices, layers, lays }` (`user` the person's own, `choices` the vendor's; `layers` the layer height of a chosen one where that is not the plate's, `lays` whether the nozzle lays such layers), null for a printer without presets, and `edited` whether single settings of its process are changed. Takes a chosen process off a nozzle it no longer fits (`dropped`: `nozzle`, `process`), and puts one made for the finest nozzle in the place of the plate's (`replaced`: what is said of it, else null; `plate`: the size it has to be for, null where that is the printer preset's) |
| `nozzle_set` | `project?`, `nozzle` (from 1), and `size` (mm), `flow` or both; or `rack`, the sizes in its rack by place (null for an empty one; "0.4:High Flow", "0.4:TPU285" for one of another kind than its extruder's); or `process`, the name of one the tile offers, "" for the plate's or the one picked for its size; or `nozzles` instead, `[{ size, flow }]` for every nozzle at once | the project |
| `nozzle_processes_reset` | `project?` | the project, with no process chosen for any nozzle and none of theirs changed |
| `plate_view` | `project?`, `plate?` | `{ project, plate, bed, height, objects: [{ name, outline, box, height }] }` |
| `slice` | `project?`, `plate?` or `all: true` | `{ project, run }`; `status` says how it goes. The model is sliced as it stands, not the file. A plate with an object over its edge is refused in the reference's words |
| `cancel` | `project?` | — |
| `status` | `project?` | `{ project, run, state, label, step, steps, plate, at, of, error }`, `state` being idle, slicing, done, failed or cancelled |
| `summary` | `project?`, `plate?` | as before, and `plate`, `widths`, `heights`, `filament_numbers` (the project's number of each of `filaments`, which go by the G-code's tools). `gaps` ends with each setting set by hand that the slice did not read. `gcode.costs`: `{ filaments: [{ filament, slot, price, total, model, support, flushed, tower }], hours, rate, material, machine, total }`, each part `{ m, g, cost }`; `yours` of a filament and `your_rate` where the price is the person's own; `prices_known`, `rate_known`, false for a file that does not say; and `priced`: `objects`, `parts`, each fee, `fees`, `total_cost`, `markup`, `selling_price`, and `by`, the fees and markup in force |
| `costs` | `project?` | the window "Costs": `filaments` and `machines`, a row each `{ vendor, maker, type, name, preset, presets, visible, least, most, yours }`; `default_rate`, `pricing` (your usual fees and markup), `own` (those of the project), `trouble` (why your file could not be read) |
| `costs_save` | `project?`, `filaments?`, `machines?` (rows `{ vendor, type, name, preset?, amount }`), `default_rate?`, `pricing?`, `own?` | sets them, all or none; an amount of null takes yours away. The strip, and `failed` where they could not be written |
| `cost_of` | `project?`, `kind` ("filament", "printer"), `filament?` | `note` (which price applies to that preset, and why), `applied`, `preset`, and yours for every such one (`all`) and for the preset alone (`preset_only`) |
| `cost_set` | the same, `preset_only?`, `amount` | sets one of them; as `costs_save` |
| `layer` | `project?`, `plate?`, `index` | as before |
| `export` | `project?`, `plate?`, `path` | `{ path, bytes }`; written whole or not at all (fifteenth pass; it was written in place) |
| `print_host` | `project?` | the connection of the project's printer: `{ printer (the preset's name), model, from ("kept", "preset"), connection { host_type, print_host, print_host_webui, printhost_cafile, has_api_key }, host_types [{ value, label, built }], built, can_send, why_not, can_start, storage, device_url, route ("octoprint", "snapmaker", "elegoolink", …), offers { elegoo, unload { default } \| null }, problem }`; `{ printer: null, host_types }` without a printer. Never the key. With `device?` for that one of the model's printers, as every call below that reaches a printer; also `device` (its id), `target` (its name) and `devices [{ id, name, print_host, host_type, has_api_key, last_used, .. }]` |
| `print_host_set` | `project?`, `device?` (the one to change; left out, the one in force, or the model's first) or `add: true`, `name`, `host_type`, `print_host`, `print_host_webui`, `printhost_cafile`, `apikey?` (a new key; "" or null clears it; left out keeps it); or `forget: true` (takes the device out of the list) | as `print_host`. Refused, nothing kept: a host type that is not one, an address that cannot be read or that the model's list has already |
| `all_printers` | `connect?` (the person agrees to the system's store being read for the keys) | `{ printers [{ row, kind ("host", "bambu", "account"), name, model, address, connect, waiting, answer, .. }] }`: every printer, `answer` what `device_read` last answered of it (null before the first). Waits for none; has those asked again whose answer is old. `device_read` and `device_command` take a `row` in place of a project's printer |
| `print_host_pick` | `project?`, `device` | as `print_host`: the device Device, the next send and a sync start with |
| `print_host_test` | `project?`, `device?` or `add: true`, and the fields of `print_host_set` (as typed; what is left out is as kept) | `{ ok, message }`: the host's own sentence ("Connection to OctoPrint is working correctly.", "Could not connect to Moonraker: HTTP 401: Unauthorized") |
| `print_send_name` | `project?`, `plate?`, `export?` | `{ name }`: the name "Send G-code to printer host" offers, and with `export: true` the one "Export G-code file" does (the plate's number in it where there are several) |
| `print_send` | `project?`, `device?`, `plate?`, `name`, `start`, `options { unload_at_end, timelapse, leveling, smooth_plate, mapping?, force?, bed_level, flow_calibrate, time_lapse }` (a U1's toolhead for each filament, -1 for one not used; `force` sends to an empty toolhead) | `{ id, queue }`: the plate's G-code (the bytes `export` writes) put in the queue |
| `print_queue` | — | `{ jobs: [{ id, name, host, printer, size, start, state (queued, uploading, error, canceling, canceled, completed), said, progress (0–100), stage, message }], busy }` |
| `print_cancel` | `id` | as `print_queue`: a job waiting is not sent, one going is stopped |
| `print_queue_clear` | — | as `print_queue`, without the jobs that are over |
| `printer_files` | `project?` | `{ files: [{ name, size, modified, printable, print_time, filament_mm, filament_g, filament_type }] }`, newest first; an error for a printer whose files cannot be listed here ("Storage is not available for this printer." for a 404) |
| `printer_file_delete` | `project?`, `name` | `{ gone }`: true when the file was not there any more (device pass; it answered the list) |
| `printer_file_check` | `project?`, `name` | `{ state, current, busy }`: what the printer is doing before Storage's "Print" (device pass) |
| `printer_file_print` | `project?`, `name` | `{ started: true }`; refused while the printer prints |
| `printer_toolheads` | `project?`, `plate?`, `mapping?`, `force?` | a U1's toolheads against the plate's filaments: `{ printer, state, toolheads [{ index, type, sub_type, vendor, color, loaded, official, nozzle }], filaments [{ index, color, type, used }], mapping (the reference's first offer, or the one given), warnings, problem }` (device pass) |
| `printer_status` | `project?` | `{ known, online, state, said, filename, message, percent, left, layer, total_layers, bed, nozzles }`, or `{ known: true, online: false, said: "Offline", error }`; `{ known: false }` for a printer this app cannot ask (device pass) |
| `scene` | `project?` | the project for Prepare in 3D: `{ project, key, bare, bed { box, shape, excluded, one_nozzle: [{ nozzle, pieces }], height, model, texture }, plates: [{ id, name, origin, locked }], plate, colours, objects: [{ id, name, mesh, vertices, triangles, bytes, filaments, filament, parts }], placings: [{ id, object, plate, printable, matrix (16 numbers, column by column), box, over }] }`. An object also has `own_filament` (the filament it is set to itself, or null: what its parts set to "default" print in), `part_list: [{ id, name, kind (part, negative, modifier, support_blocker, support_enforcer, precise_seam), filament, own (the part's own filament, or null for "default"), matrix (16 numbers, column by column: the part's own coordinates to the object's), box (round the part's own mesh), triangles ([first, how many] of the object's mesh, painted pieces counted), faces (how many triangles its own mesh has), split (whether "Split" can be done to the part), settings (how many settings of its own it has that a part's pages offer) }]`, `settings` (as many of the object's own that an object's pages offer), `ranges: [{ min_z, max_z, layer_height, settings (its own besides its layer height), pattern (whether it is a color pattern's as made) }]` (its height ranges, lowest first), `patterns` (how many color patterns it has: `color_patterns`) and `split: { objects, parts }` (whether "Split to objects" and "Split to parts" can be done to it). A part's `id` stays its own through every edit that leaves it there. An object's `id` and a copy's (a placing's) `id` stay theirs through every edit; `mesh` is the number of the object's mesh, the same for as long as the mesh is; `filament` is the object's own when its parts agree; `over` says a copy reaches over the edge of its plate |
| `primitive` | `project?`, `shape` | the dimensions a generic shape would be added in: `{ shape, sizes: [{ label, size }], ask }`, the size kept for it or its own by the bed; `ask`: whether to ask for them first |
| `flow_table` | `project?`, `filament`, one of `edit`: `{ row, column: "height"\|"flow"\|"speed", value }`, `add`: true, `remove`: row | a filament's "Max flow by layer height" after that edit, nothing changed: `{ value, own, unread, line_width, rows: [[height, flow, speed]] }`: `value` is the setting's text, `own` whether it has rows of its own, `unread` what to say of one that cannot be read |
| `max_flow_plan` | `project?`, `start?`, `end?`, `step?`, `layer_height?` | the layer height "Max flowrate" starts with, and what the printer reaches with the values typed: `{ layer_height, reach }` |
| `max_flow_tests` | `project?`, `slot?`: the filament that asked | the tests made and the filaments a result can go to: `{ tests: [{ layer_height, time, filament, high_flow, goes_to }], filaments, test, margin, none? }` |
| `max_flow_result` | `project?`, `test`, `filament`, `height` or `top`: true, `margin` | what that makes: `{ ok, text, note?, most?, stock, name?, replaces? }` |
| `max_flow_save` | as `max_flow_result`, `most?`: the max volumetric speed too, `name?`: for a vendor's filament | writes the row: `{ text, filament, undo, project }` |
| `max_flow_undo` | `project?` | the last such save put back: `{ project }` |
| `gcode_placeholders` | `key` | the tree of "Edit Custom G-code" for that G-code: `groups`, each `title`, `params` (`key`, `type`, `list`, `label`, `full_label`, `tooltip`) and `groups` within; `name` where the title names the G-code, `open` where it stands open |
| `gcode_check` | `project?`, `text` | `spans` (`[start, length, style]`), `issues` (`start`, `length`, `line`, `error`, `message`), `errors`, `status`, and `reserved`, the warning of the slicer's own comments, or null; positions in UTF-16 units |
| `support_sets` | none | the support sets kept: `sets` (names), `kept` (there is a folder for them), `note` (what a call has just done) |
| `support_set` | `project?`, `name` | the edit window of one: `title`, `groups`, `options`, `values`, `styles`, `filaments` (each `value`, `label`, `note`, `warns`), `filament` |
| `support_set_apply` | `project?`, `name`, `answers?` | copies a set into the project's process: `settings` (as `process`), `note`, `warns`, or a `question` |
| `support_set_save`, `support_set_change`, `support_set_delete` | `project?`, `name`, `answers?`; `values`, `filament` to change | keep the project's support settings as a set, write the edit window's back to one, delete one: as `support_sets`, or a `question`. `support_set_change` with `apply` answers `applied`, what to say once `support_group_apply` is made, where the project has groups of the set |
| `color_pattern` | `object`, `input` (`layers`, `start`, `band`, `gap`, `gap_uses` 0 the object's filament, 1 the sequence, 2 `gap_filament`; the same of `sequence_gap`; `repeat`, `to_top`, `sequence`, `snap`), or `pattern` for one the object has; `objects?` | what the window shows: `problem`, or `made` (`low`, `high`, `filament`, `gap`), `summary`, `changes`, `notes`, `edits`, `clash`, `ask` (what it would replace on the others). With `reset`: what there is to say or ask before `pattern_reset` |
| `color_patterns` | `project?` | the objects' patterns as the list shows them (`id`, `label`, `well`, `made`), and `unfit`, `stale` where some no longer fit the project |
| `support_groups` | `object` | the window "Support groups": `hint`, `rows` (`name`, `title`, `parts`, `cells` in the order of its columns after the first, `set` whether there is a support set of that name), `notices` |
| `flow_curve` | `value` (the setting's text) or `rows`: [[length, share], …] as typed; one of `add`: row, `move`: `{ row, x, y }`, `reset`: true, `csv`: text, `load`: path; `save`: path | "Flow Compensation Model"'s points after that edit, nothing changed: `{ value, rows, row, points, line, error, error_row, note, most }`: `line` the curve as it is laid, `error` what is wrong with the row `error_row` |
| `brim_ears` | `project?`, `copy` | what "Brim Ears" shows: `{ copy, object, ears: [[x, y, radius]], apart, longest, radius, painted }`: `apart` those that touch nothing, by their place; `longest` the most "Detection radius" can be; `radius` a new ear's; `painted`: whether the object's brim type is "painted" |
| `primitive_keep` | `project?`, `shape`, `size` | keeps a size for the shape from now on |
| `scene_edit` | `project?`, `op` and what it takes (section 13) | `{ project, scene, done, made, note, part }`: the project and its scene as they then are, the edit's name in the history, the copies it made, something to tell the person or null, and the part it made (`part_add`) or null |
| `item_settings` | `project?`, `object`, and `part` (a part's or a modifier's id) or `range` (a height range's place among the object's, from 0); `flow` ("standard" or "high_flow") and `nozzle` as `process` | the settings of that object, part or height range: `{ project, kind: "process", item { kind (object, part, range), object, part, range, name, heights { min_z, max_z } \| null }, keys (what it may set, in the pages' order), values { key: value } (in force from over it: the object's for a part or a range, the project's for an object), set { key: value } (its own), changed, hidden, off (the rules, on its own settings), unread, unread_note (one sentence for all: what the engine does with them), why { key: sentence } (when they differ), notes, flows (as `process`), counts { page: number set } ("Frequent" among them), refused }`. Its own are changed by `scene_edit` (`item_set` and the rest, section 13) |
| `item_needs` | as `item_settings`, with `key`, `value` and `answers` | what setting that option on the item brings with it: `{ question }` as `process_set`, or `{ with: { key: value } }`, the settings to give `scene_edit`'s `item_set` along as `with`, so that all of it is one step of the history |
| `layer_profile` | `project?`, `object` | the object's layers for "Variable layer height", in its own heights: `{ project, object, layer_height, first_layer_height, min_layer_height, max_layer_height, height, profile (pairs of height and layer height), own_profile, layers: [[bottom, top]], ranges: [[bottom, top, layer height]] }` |
| `object_table` | `project?` | "Object/Part Setting": `{ project, filaments, columns: [key], rows: [{ object, part?, cells: { key: { value, over, own } } }] }`, a row for each object and, where it has more than one, each part after it. A part has no cell in what only an object can set, and one that is not printed has `cells` null. Of a list with a value for each nozzle flow, the first |
| `undo`, `redo` | `project?` | `{ project, scene, done }`; an error when there is nothing to take back or to make again |
| `filament_edit` | `project?`, `op`: `add` (`colour?`, "#RRGGBB"; else the next of the reference's palette; `upto?`, how many there are to be, else one more), `remove_last`, `delete` (`filament`), `merge` (`filament`, `into`), `colour` (`filament`, `colour`), `apply_all` (`preset`), `nozzle` (`filament`, `nozzle`: the tool or side from 1, 0 for its own or "Auto") | as `scene_edit`: `{ project, scene, done }`, `done` the step's name ("Add one filament", "Remove last filament", "Delete this filament", "Merge with", "Change Filament Color", "Apply All", "Print on nozzle", "Print on", "Color Mixing Match"), or null when nothing changed. `match` takes what `filament_match` does and does it. Refused, nothing changed: the last filament, a 65th, a filament the project has not got, a merge into itself, a colour that is not `#RRGGBB`, "Apply All" on a project on its own settings |
| `multiace_sync` | `project?, typed?, address?` | "Read from multiACE", nothing changed. Without `address`: `{ addresses, count, bare, mixes }`, `typed` being the address used last. With it, what is loaded there: `{ version, notes, tools: [{ tool, where, name, colour, preset, standing, loaded, ticked }] }`. Or `{ problem }` |
| `multiace_review` | `project?, device?, plate?, name, address, gcode_pictures?, crossing?` | sends the plate to multiACE's preflight, which starts nothing: `{ review, printer, file, version, targets: [{ id, said, colour }], filaments: [{ t, number, type, colour, nozzle, target, why, missing, refused: { id: why } }], notes }`, or `{ problem, inbox }` |
| `multiace_start` | `review, assignment: { t: target }, confirmed?` | without `confirmed` the question, `{ confirm: { title, lines, ok } }`; with it, and the same assignment, the print started once: `{ run }`; or `{ problem, again }`, nothing started, `again` when the plate has to be checked anew |
| `multiace_became` | `run` | what is known of that start: `{ state ("working", "started", "handed", "failed", "unknown"), percent, said }` |
| `multiace_device` | `project?, device?, address?` | Device's multiACE card, nothing changed: `{ page, inbox, waiting, title, notes, heads: [{ name, nozzle, feed, material, colour, holds, failed }], units: [{ name, said, off, slots: [{ name, loaded, hint, empty, material, colour, detail }] }] }`; `problem` and `unreachable` in place of `title` to `units` where they could not be read. `address`: the printer's own without it |
| `filament_sync` | `project?` | "Sync Filament Information", nothing changed: `{ printer, toolheads: [{ index, name, type, colour, empty, preset }], filaments: [{ type, colour }], mapping: [toolhead or null], bare, mixes }`, or `{ problem }`. Taken over by `filament_edit` `{ op: "sync", filaments: [{ preset, colour }], override }` |
| `filament_match` | `project?`, `mode`: `palette`; `auto` with four `colours`; `manual` with `filaments` (numbers) | "Color Mixing Match", nothing changed. `palette`: `{ palette: [{ colour, name, family, preset }], slots }`, what "Auto" has to choose from (none where the nozzle has no such filament) and its first four. Else `{ rows: [{ from, colour, parts: [[filament, share]], looks, distance, uneven }], over, left }`: what prints each colour, whether there were over 64, how many have no room; or `{ error }` |
| `filament_uses` | `project?`, `filament?` (from 1; else the last) | where a filament is used and what each prints with once it is deleted: `{ filament, uses: [{ kind, names, to, new }] }`, `kind` "object", "part", "modifier", "range", "paint", "process", "setting" (an object's, a part's or a range's own) or "change" (a filament change at a layer), `names` as the box shows them (several of one name "name × 4"), `to` the filament it goes to by today's numbers, `new` by those after, both null where it follows what is round it. Nothing is changed |
| `fill_bed` | `project?`, `copy`, `values?` | the window "Fill bed with copies": `values` (`gap`, `rotate`, `grid`, `ignore_clearance`, `edge`, `keep_front`, `front`: those given, else what was last filled with, else Arrange's), `copies` (what they come to, in words) and `warnings` |
| `scene_faces` | `project?`, `copy` | the faces "Lay on face" offers for a copy, largest first: `{ project, copy, faces: [{ normal, area, drawn }] }`, `normal` outward in the object's own coordinates (what `lay_on_face` takes), `area` in mm² at the printed size, `drawn` the outline to draw over the face (rounded and lifted as the reference draws it), in the object's own coordinates |
| `scene_face_at` | `project?`, `copy`, `origin`, `direction` (a line of sight in the scene), `known?` | the flat face of the copy under the pointer: `{ project, copy, face }`, null or `{ key, normal, recessed, corners }` in the object's own coordinates; no `corners` where `known` is its key |
| `scene_surface_at` | `project?`, `copy`, `part?` (what is held), `own`, `unseen?` (copies), `origin`, `direction`, `known?` | the flat face first met, of what is held where `own`, else of everything else: `{ project, surface }`, null or `{ key, copy, part, name, point, normal, corners }` in the scene; `corners` null for the face `known`, and for `known: "point"` |
| `cut_section` | `project?`, `copy`, `plane` (sixteen numbers, column by column: the plane's x, y and normal, then its middle, in the scene) | `{ project, copy, lines, above, below, reach }`: where the plane cuts the copy's printed parts (six numbers a line, in the scene), how far the copy reaches over and under the plane along its normal (the grip's tooltip), and the box round it in the plane's own axes, least and greatest corners ("Build Volume"); with `cap: true`, `cap` too: the cut face as triangles (nine numbers each, in the scene), for the connectors. A bare model is measured where it is shown (section 13, "Cut") |
| `cut_pick` | `project?`, `copy`, `from`, `to` (a line of sight in the scene) | `{ point, normal, corners }` of the face of the copy's printed parts it meets first, or null ("Pick face") |
| `cut_parts` | `project?`, `copy`, `plane`, the cut's options | `{ count, upper, ranges, offset }`: the pieces the cut would make, the side each is on and its triangles in `cut_parts_mesh` (bytes, EDGM), for a piece to be given to the other side |
| `cut_place` | `project?`, `copy`, `plane`, `sheet` or `drawn`, `thickness?`, `thickness_from?`, `connectors` (as the cut takes them), `ray?` (`{ from, toward, index? }`, in the scene) | `{ point, stands }`: where the line of sight meets the cut face through the part (null for a miss), the connector at `index` put there first; how each connector stands on the surface, in the scene: `{ at, axes, inside, flat, clear, deviation, tilt, faces, relief, why }`, `why` what the cut would refuse it for |
| `cut_connector_mesh` | `type`, `style`, `shape`, `snap?` | bytes (EDGM): a connector's shape at unit size, as the cut makes it, for the tool to draw |
| `cut_draw_hits` | `project?`, `copy`, `plane`, `rays` (each `[x, y, z, dx, dy, dz]` in the scene) | `{ hits, snap }`: where each ray first meets the copy's printed parts, a sample `[x, y, z, nx, ny, nz, facet]` in the plane's frame, or null for a miss or a face met from inside (`draw_sample_at`); `snap` the radius a stroke closes the loop within |
| `cut_draw` | `project?`, `copy`, `plane`, `drawn` (the chain and the sweep, as `scene_edit` `cut` takes it), `thickness?`, `thickness_from?`, `op?` (`append` with `stroke` and `at`, `close` with `path`, `finish_open`, `points` with `points`) | `{ drawn, done, path, closed, valid, error, empty, folds, clipped, flips, snap, surface }`: the chain after the step, the finished line put back onto the copy, why there is no cut surface, which side it leaves empty, the panel's notes, and the surface's triangles in the plane's frame (`refresh_draw_stroke`) |
| `cut_recipe` | `project?`, `copy`, `onto?` | how the copy's object was cut when it was kept editable, set up on `onto` (the copy itself when not given): `{ plane, mode, thickness, thickness_from, keep_upper, keep_lower, to_parts, place_on_cut_upper, place_on_cut_lower, flip_upper, flip_lower, groove }` ("Copy cut to...") |
| `toolpath` | `project?`, `plate?` | a sliced plate's moves, before they are asked for: `{ source: "gcode" \| "lines", moves, move_size, at_once, layers { first, z, height }, features, filaments, counts { travel, line, wipe, retract, unretract, seam, tool_change }, box, plate, run, gcode_lines, pace }` (`pace`: `{ layers: [seconds], accelerations: [[first move, of lines, of retractions, of travel]] }`, null where the moves cannot be timed; `gcode_lines`: how many lines the G-code has, 0 without one) |
| `gcode_lines` | `project?`, `plate?`, `from` (a line, from 1), `count` (at most 2048) | `{ total, from, lines: [text] }`: the G-code's lines as the G-code window shows them (no new line; over 55 characters cut to 52 and "...") |
| `layer_codes` | `project?`, `plate?` | what is set at the plate's layers and what the slider offers there: `{ project, plate, items: [{ print_z, kind (pause, custom, template, filament, color, unknown), extruder, color, extra }], pause, template (the printer's `machine_pause_gcode` and `template_custom_gcode`, as text), colours (each filament's), change_filament (null with one filament, else whether it can be picked), sequential }` |
| `layer_code_set` | `project?`, `plate?`, `print_z` (a layer's top, as `toolpath` gives it), `kind` (`pause`, `custom` with `extra`, `template`, `filament` with `extruder`) | as `layer_codes`, and `detail` (as `project`). An item added or changed as the reference's slider does it; the project unsaved; the plate's slice let go. Refused, nothing changed: a layer the slice has none at, a pause or a template where something is set, custom G-code with no text, a template the printer has none of, a filament change not offered, a plate printed by object |
| `layer_code_delete` | `project?`, `plate?`, `print_z` | as `layer_code_set`; an error when nothing is set there |
| `clip_copy` | `project?`, `copies: [id]`, or `copy` and `parts: [id]` | "Copy": keeps the copies, or the parts, as they are now, for the step `paste` in any open project: `{ parts (whether it is parts), names }` |
| `menu` | what the page knows: `tab`, `selected`, `pasteable`, `window` (the app's window, not a browser), and the scene's `perspective`, `auto_perspective`, `gcode_window`, `navigator`, `labels` | the menu bar as it stands, in the language (section 17): `{ mac, menus: [{ id, label, enabled, items: [{ id, label, key (as shown), bind { command, shift, key }, accelerator (the window bar's, or null where the page binds the key), enabled, checked (null for none), radio, tip, waits } \| { line: true } \| a menu]}], recent: [{ path, missing }], preset_calls }`. In the window `call` also makes the system's menu bar of it (`src/menubar.rs`) |
| `shortcuts` | — | `{ title, sections: [{ title, rows: [{ key, does, built }] }] }`: "Keyboard Shortcuts", the reference's lists with the keys as this system shows them |
| `home_recent` | — | `{ recent: [{ path, name, folder, opened (seconds since 1970), project (the open project it is) }] }`, the latest first; no disk is asked |
| `home_recent_check` | `paths` (at most 60, of the list) | `{ files: { path: { here, saved, printer, process, nozzles, objects, plates: [{ plate, name, picture }], filaments: [{ colour, type }], cover } }, waiting }`: what is known after a moment; `waiting` are the paths to ask about again |
| `home_recent_find` | `path`, `to` | as `home_recent`: the entry goes by the file `to`, in its place |
| `home_cover` (bytes) | `path`, `plate?` | the picture the file is shown by, or a plate's; empty for none. Only for a file of the list |
| `recent_remove` | `path` | `{ recent }`: the recent projects without it, kept |
| `export_toolpaths` | `project?`, `plate?`, `path` (".obj" added), `first` (a move), `runs` (how many moves and the colour's place in `colours`, -1 for none, one after another), `colours` ([red, green, blue]), `replace?` | the lines shown in Preview as a model at `path` and its materials beside it: `{ path, materials, bytes, triangles }`; `{ exists: true, path }` when one of the two is there and `replace` was not given |
| `export_stl` | `project?`, `path` (".stl" added), `replace?`; or `suggest: true` | `{ path, bytes, triangles, uncut }`; `{ exists: true, path }` when a file is there and `replace` was not given; with `suggest`, `{ suggested }`. An error with no objects: "There are no objects in the project." |
| `export_stls` | `project?`, `dir` | `{ files, uncut }`: a file for each object, named by it, none written over |
| `export_step` | `project?`, `path` (".step" added unless it ends in that or ".stp"), `replace?`; or `suggest: true`; `copies` and `part` as for `export_stl`, else what is on `plate?` (the plate shown) | `{ path, parts, exact, open, solids, faces, warnings }` (`exact`: how many of the parts have the surfaces of their STEP files); `{ exists: true, path }` and `{ suggested }` as for `export_stl`. An error when there is nothing to write, or it could not be written: "The STEP export failed." and why |
| `shape_look` | `project?`, `origin` and `direction`, or `anchor`; `take`: `face` with `within`, `curved` with `step` and `total`, `chain` with `bend` and `on`, all in degrees | "Edit": the face or the chain of edges a line of sight meets, or an earlier pick stands for now: `{ anchor, is }`. `is` is null with nothing there or when the part has another mesh, else `{ triangles, area, normal, middle, lines, fill }` or `{ edges, closed, far, lines }`, where they are in the scene |
| `shape_push` | `project?`, `anchor`, `take` and its angles, `by` (mm, out of the part) | "Push / pull": the face moved, one step; answers as `scene_edit` |
| `shape_bevel` | `project?`, `anchor`, `bend`, `on`, `width` (mm), `segments` (1: a chamfer) | "Apply bevel": the chain cut or rounded, one step; answers as `scene_edit`, with a `note` when the faces beside it have no room for the width |
| `sculpt_look` | `project?`, `origin` and `direction`, `copy` and `part`, `radius`, `bed`, `sharp` (degrees or null) | "Sculpt": the printed part a line of sight meets and where, `hit`; and of the part named, `is`: `{ triangles, on_bed, masked, edges, most }`, `edges` the length of the edges under the pointer. Either is null when not asked or not there |
| `sculpt_keep` | `project?` | The button let go: the stroke becomes one step; answers as `scene_edit`, or null when nothing was moved |
| `sculpt_clear`, `sculpt_subdivide`, `sculpt_close` | `project?`, `copy`, `part` (none for the last) | "Clear mask"; "Subdivide to ...", one step, answered as `scene_edit`; the tool closed, what it held let go |
| `sculpt_press`, `sculpt_draw`, `sculpt_back`, `sculpt_held` (bytes) | `rays` (six numbers each); for the first the part, the brush (`tool`, `radius`, `strength`, `soft`, `keep`, `clay`), `forward`, `bed`, `sharp`, `turned` | A stroke begun, drawn on and taken back, and what no brush moves. Bytes: a length, that much JSON (`at`, `pressed`), blanks to a multiple of four, then stretches of triangles: the first one, how many, and 48 bytes each as in the object's mesh, the mark 255 where they are held |
| `texture_state` | `project?`, `copy`, `part?` | the layers of texture of a part of the copy's object (`part`, else the first with layers, else the first printed): `{ object, part, name, parts, mesh, triangles, text, svg, layers: [{ slot, name, painted, image, known, depth_mm, … }], most, edge, own_edge, budget, library }`; `known` and `image` say whether it can be baked here |
| `texture_edit` | `project?`, `object`, `part`, `op` (`add`, `remove`, `move`, `image`, `set`, `fineness`), `slot`, and `by`, `library` or `data` and `name`, `says`, or `edge` and `budget`; `merge?` | changes the layers, one step of the history; answers as `scene_edit`, with the `slot` of a layer added |
| `texture_bake` | `project?`, `object`, `part` | "Bake": the relief of every painted layer goes into the part's mesh, one step; answers as `scene_edit`; `mesh_progress` and `mesh_cancel` as for the other mesh tools |
| `bake_start` | `project?`, `object`, `what` (`fins` or `stabilizers`) | "Bake fins...", "Bake stabilizers...": what the window goes by: `mode`, which of them are on (`fins`, `walls`, `brim`, `ribs`), the gaps, `ears`, `as_part` (whether a part can be every copy's); refused where the object has none on |
| `bake` | `project?`, `object`, `what`, `apart?`, `wide?`, `ears_off?` | the object is sliced as far as its supports and what stands beside it becomes a part or, with `apart`, an object of its own, one step; answers as `scene_edit` with `said`, `part`, `copies`, or `{ cancelled }` after `bake_cancel` |
| `texture_image` (bytes) | `project?`, `object`, `part`, `slot`, or `library` (a name) | a layer's image, or one of the textures beside the profiles, a PNG |
| `paint_open` | `project?`, `copy`, `kind` (`supports`, `seam`, `fuzzy_skin`, `color`, `texture`), `filaments` (how many, for `color`), `part` and `slot` (which layer of which part, for `texture`) | opens a painting tool on the copy's object, its printed parts' paint read into the session's selectors: `{ project, object, parts: [{ id, triangles, filament }], max_state, ms }`. One tool at a time; an object with no printed part is refused |
| `paint_close` | — | `{}`: the tool's selectors let go |
| `scene_mesh` (bytes) | `project?`, `mesh` (its number in `scene`) or `object` (its place in the list) | an object's mesh, `EDGM`: 24 bytes of header, vertices (`f32` × 3), triangles (`u32` × 3), a mark byte for each triangle when they differ |
| `bed_model` (bytes) | `project?` | the vendor's model of the printer's bed, as `scene_mesh` |
| `bed_texture` (bytes) | `project?` | the vendor's picture of the bed: the SVG or PNG file as it is |
| `toolpath_moves` (bytes) | `project?`, `plate?`, `from`, `count` | a stretch of moves, `EDGT`: 24 bytes of header, then 32 bytes a move (where it ends, speed, height, width, turn, temperature, layer, what it is, feature, filament, fan) |
| `toolpath_paces` (bytes) | `project?`, `plate?`, `from`, `count` | how each of a stretch of moves is really made, `EDGP`: a header as `toolpath_moves`', then 16 bytes a move (the speed it starts at, gets to and ends at, and how much of it is behind when it gets there and when it leaves it; jerk; pressure advance). None where the printer's firmware is not known (`toolpath` says `pace: null`) |
| `toolpath_overhangs` (bytes) | `project?`, `plate?` | what of each layer hangs over, `EDGO`: 12 bytes of header (letters, version, how many layers), where the corners of each layer start and end for what supports hold up and then for what nothing does (`u32` each), then the corners, three to a triangle (`f32` × 3 on the plate, just over the layer's lines) |
| `toolpath_lines` (bytes) | `project?`, `plate?`, `from`, `count` | the line of the G-code each of a stretch of moves was read from, `EDGL`: 24 bytes of header as `toolpath_moves`', then a `u32` a move (from 1) |
| `paint_mesh` (bytes) | — | the painted parts' own triangles, unpainted, in the object's coordinates: a `u32` count and a `u32` number of parts, then 48 bytes a triangle (three vertices of `renderer.js`'s 16 bytes: `f32` x, y, z, the normal as three `i8`, a mark: the part's filament) |
| `arrangement` | `project?`, `plate?`, `map?`, `trays?`, `none?`, `act?` (`{ move, side }`, `{ slot, at }`, "swap", "auto") | "Filament arrangement..." of a plate, null where there is none: `{ project, plate, title, why, arranged, synced, status, map, trays, none, sides: [{ title, nozzles, trays }], filaments: [{ filament, colour, type, side, slot, off }], hint, said, wrong, unknown }`; without `map` as it opens, else what `act` makes of the one given |
| `arrangement_due` | `project?`, `plate?` or `all` | the first plate about to be sliced that was arranged and is not as it was confirmed: `{ plate }`, or null |
| `plate_towers` | `project?` | each plate's own prime tower: `{ project, towers: [{ plate, corner (on the bed), middle (what it is turned about by hand), turned (degrees), turns (whether it can be turned), offset, width, depth, brim, height, ground (the outline of its brim), slabs: [{ bottom, top, outline }], filaments (from 1), laid (whether it is as sliced), room (the least and the most its corner may be, in the scene; null without a bed), wrong (whether it stands where it cannot or may not be printed), moved (what is said of one that no longer fits its place, or null) }] }`; a plate that has none is left out |
| `clearances` | `project?`, `plate?`, `moved?` (`[{ id, matrix }]`, copies being dragged) | the room the head needs on a plate printed by object: `{ project, plate, rod, lid (their heights, null where there are no limits), by_object, copies: [{ id, outline, top, allowed, too_tall, meets }], rings, refused, advice, stands: [{ id, plate, over }] }`: with `refused` (why the plate would not be sliced as it stands) and `advice` (why it may not be), in words, `meets` of each copy, and `rings` round a prime tower that leaves out layers, on a plate that has one; `stands` of each of `moved`, on which plate it is there (null beside them all) and whether it is partly over the edge or higher than the printer prints |
| `overhang_angles` | `project` | `objects`: of each its id and the `angle` a face must be flatter than for automatic supports to hold it up, for "Show Overhang" |
| `overhang_rule` | `project?`, `object`, `angle` and `overlap` (degrees, percent; left out: the settings in force for the object) | what automatic supports would hold up: `{ angle, overlap, effective (a face flatter than this many degrees), by_overlap (whether the overlap counts), source, rule (both in words) }` |
| `overhang_layers` (bytes) | `project?`, `copy`, `angle?` and `overlap?` (in place of the settings'), `have?` (the number of the preview the page has) | "By layer (before slicing)", with the support tool open on the object: a `u32` length, that much JSON padded to four bytes, `{ number, count, tops (of each layer, mm over the bed), over (layers with anything), tree, ms, said }`, then `count` triangles as `paint_event`'s in the object's coordinates, marked 1 where supports hold them up and 2 where nothing does. `{ same: true }` where the one the page has is still good, `{ cancelled: true }` when another was asked for meanwhile, `{ too_many }` over 3 000 000 faces |
| `overhang_layer_cut` (bytes) | `number`, `layer` (from 1) | a `u32` count and that many such triangles: what hangs over on the layer, just over its top |
| `overhang_layers_cancel` | | calls the preview off and lets it go; so does `paint_close` |
| `seam_auto` | `project?`, `copy`, `mode` (`aligned`, `aligned_back`, `aligned_front`, `left`, `right`), `part_joints`, `width` (mm; null for two lines), `replace` | "Auto-paint seam", with the seam's tool open on the object (`paint_open` answers `auto`, what it starts at): answers when it is done, as `scene_edit` does, with `{ seams, said, from_plate }`, or `{ cancelled }` |
| `seam_auto_cancel` | | calls it off, as `paint_close` does |
| `spray_cost` | `project?`, `copy`, `matrix` | what the paint of an object adds to a print, estimated: `changes`, `grams` of purge, `seconds`, and `assumed` where the printer's profile has no time for a change |
| `paint_event` (bytes) | `project?`, `matrix` (the copy's), `eye`, `clip` (null or `{ normal, offset }`), `op` (`hover`, `paint`, `commit`, `erase_all`, `gap`, `gap_fill`, `remap` (`map`: `[[from, to], ...]`), `spread`, `spread_grow`, `spread_cancel`, `spray`, `spray_move`, `spray_hold`, `spray_end`, `spray_cancel`, `spray_settings`, `spray_reset`, `spray_fill` (`recipe`, as the project file writes one), `spray_fill_move`, `spray_fill_end`, `spray_fill_again`, `unmark`, `refresh`) and what it takes (`api/paint.rs`): `ray` / `rays` (origin and direction in the world, the newest first), `state`, `tool`, `radius`, `height`, `angle`, `highlight`, `area`, `name` | a `u32` length and that much JSON (`{ hit { part, facet, point, normal }, all, states, marked, note, done, edited, band, blocks, ms }`, padded to 4), then blocks of painted pieces: for each a `u32` part, a `u32` block (1024 of the part's triangles), a `u32` count and that many triangles of 48 bytes, their mark the state (128 more for what a fill has marked). A block sent replaces the page's; with `all` every block is sent. `commit` and the panel's buttons make the step of the history and answer `edited` (as `scene_edit` does) |

Replaced by these: `open` (now `project_open` and `project`), and the model,
plate and presets that `slice` used to take with each call (now the project's,
set with `project_set`).

## 8. Printers: adding, removing, and what is kept between runs

Read from `WebGuideDialog.cpp/.hpp` (`GuideFrame`), the pages under
`resources/web/guide/` (`24/`, `21/`, `22/`, `js/printer_table.js`,
`js/data_table.js`, `../data/text.js`), `GUI_App.cpp` (`run_wizard`,
`config_wizard_startup`), `libslic3r/AppConfig.cpp`, `libslic3r/PresetBundle.cpp`,
`libslic3r/PrinterModelSpecs.cpp`, `CreatePresetsDialog.cpp` and `Tab.cpp`.

### Where it is opened from

| C++ | Where | Here |
| --- | --- | --- |
| "Select/Remove printers (system presets)" at the foot of the printer list, the gear in the Printer title bar, and "Add/Remove presets" in the preset cog's menu all open the guide on its printer page alone (`BBL_MODELS_ONLY`, page `24`): a window of 1000 × 720 that can be resized, no title | PresetComboBoxes.cpp l.1207, l.1515, Plater.cpp l.2590, `GUI_App::run_wizard` l.9592–9643, WebGuideDialog.cpp l.227–280 | **added**: the list's entry and the gear open "Printer Selection". **added** (setup pass 3): it opens at 1000 × 720 within nine tenths of the window and is resized from its corner down to 720 × 520 (all of a window narrower than 760), anew each time it opens; the printer's cog opens the reference's menu (`show_edit_menu`, PresetComboBoxes.cpp l.1498): "Edit preset" (the printer's settings) and "Add/Remove presets" (this page). Before: the cog opened the settings at once |
| The whole guide (Help > "Setup Wizard", and the first run): "Welcome to EdgeSlicer" / "Get Started" (page `1`), "Please select your login region" (`11`), "Printer Selection" with "Back" / "Next" (`21`), "Filament Selection" with "Back" / "Finish" (`22`) | `GuidePage`, WebGuideDialog.hpp l.61, pages `1`, `11`, `21`, `22` | **differs**: the printer page, then (setup pass) the filament page: Help > "Setup Wizard" and the first run open Printer Selection with "Next" for "Confirm", and "Next" opens "Filament Selection" (below); nothing is kept until its "Finish", which keeps both, as the reference applies the guide only on its OK. "Back" goes back to the printer page with its ticks. The printer page alone (the gear, the list's entry) keeps its "Confirm". **not to be built** (the owner's decision of 2026-11-13: they belong to Snapmaker's own Orca variant): the welcome page and the login region |

### Printer Selection

| C++ | Where | Here |
| --- | --- | --- |
| Title "Printer Selection"; one table, a row for each printer model of every vendor, all its nozzles together; the body is drawn only where it is in sight | `24/index.html`, `js/printer_table.js` | **added**: the table, every row built at once (393 of them), the pictures fetched as their rows come into sight |
| The rows come from every vendor's `machine_model_list`: `model` (the name in the list), `name` (the model file's), `vendor`, `nozzle_diameter` ("0.2;0.4;0.6"), `cover` (`<model>_cover.png` in the vendor's folder), `materials`; a model whose file is missing is left out | `GuideFrame::LoadProfileFamily` l.1389–1435 | **added**: `Library::models` in `edge-engine` reads the same, and `printer_catalogue` hands it to the page |
| Vendors: the filament library, Snapmaker, then the user's installed vendors and the rest in the order the folder is read in | `GuideFrame::LoadProfileData` l.1169–1273; `VENDOR_PRIORITY` in printer_table.js | **differs**: Snapmaker's, then the others by vendor name: the same list, in the same order on every machine. The C++ reads the vendor files by name since aceRage/EdgeSlicer#949 (before it, in the order the folder lists them) |
| Columns "Enabled", the picture, "Brand" (`BBL` is "Bambu Lab", `Custom` "Custom Printer", `Other` "Orca colosseum"), "Model", "X mm", "Y mm", "Z mm", "Toolheads"; a value that is not known is "—" | printer_table.js l.23–77 | **added** |
| X, Y, Z and toolheads are those of the model's preset for a 0.4 nozzle, else for the first nozzle it lists, the shortest name among several ("Bed width, from the printer's default (0.4 mm nozzle) preset", "Bed depth, …", "Printable height, …", "Number of extruders / toolheads") | `MachinePresetIndex::specs_for_model`, `libslic3r/PrinterModelSpecs.cpp` l.135; WebGuideDialog.cpp l.1509 | **added** (`Library::models`: `bed`, `height`, `nozzles`), with the same tooltips |
| A printer that is added is ticked when the page opens; one tick stands for every nozzle of the model | `SaveProfileData` l.1283–1313, printer_table.js l.104 | **added**; an added model's name is also in bold |
| A click anywhere on a row ticks or unticks it | `onBodyClick`, data_table.js l.507 | **added** |
| Search box "Search brand or model": every word typed must be in the brand, the vendor or the model, capitals not counting | data_table.js l.110, l.182; printer_table.js l.106 | **added** |
| A funnel on each column ("Filter Brand"): a list of values to tick for "Enabled" ("Enabled" / "Not enabled"), "Brand" (with "Find…") and "Toolheads", with "Select all" / "Select none"; "Contains…" for "Model"; "At least" / "At most" for the sizes ("In mm. Printers without this value are hidden while a limit is set.") | data_table.js | **added**, each applied with "OK" or Enter. The "Enabled" filter keeps the rows it showed when it was set, so a row does not leave as it is ticked |
| A chip for each filter in force with ✕ ("Remove this filter"), and "Clear search and filters" | data_table.js l.258–289 | **added** |
| A click on a column's title sorts by it: up, down, then the order given ("Click to sort") | data_table.js | **added**; a printer without the value sorted by comes last |
| "{n} printers · {on} enabled", or "{shown} of {n} shown · {on} enabled"; "All / Clear all: every printer", or "All / Clear all: the {shown} shown" | data_table.js l.89–105 | **added** |
| "All" and "Clear all" tick and untick the rows shown ("Applies to the {shown} printers shown by the search and filters ({on} of them enabled)") | `setShown`, data_table.js l.417 | **added** |
| Nothing left: "No printer matches the search and filters." | data_table.js | **added** |
| "Confirm" and "Cancel". Confirm with nothing ticked: a notice "error", "At least one printer must be selected.", "ok" | `24/index.html`, `ConfirmSelect` 24.js l.68 | **added**. **differs**: the sentence is shown in the dialog, above the buttons, not in a notice of its own |
| Escape closes what is open, innermost first: a filter, the notice, the dialog (as Cancel) | 24.js l.93–102 | **added** |

### Confirm, Cancel and the first run

| C++ | Where | Here |
| --- | --- | --- |
| Confirm keeps the models ticked, every nozzle of each, as the printers added (`AppConfig::set_vendors`); the list is built anew from what the page sends | `SaveProfile` l.676–758, `apply_config` l.788–957 | **added** (`printers_save`). A printer added from another profiles folder was not on the page to be unticked, and stays added |
| The printer selected afterwards: the first model newly added (Snapmaker's before other vendors', then by name) on its 0.4 nozzle, or its smallest without one; with nothing added, the printer that was selected | `apply_config` l.854–897, `PresetBundle::default_printer_variant` l.297, `load_selections` l.2506–2563 | **added**, for the project shown. **differs**: a project sliced with its own settings stays on them (the C++, which has one selection, would move it) |
| The printer that was selected has been removed: another nozzle of its model that is still added, else the first printer added, by preset name; with none at all, "Default Printer". The open project simply goes to that printer; nothing is asked | `PresetCollection::select_preset_by_name` Preset.cpp l.4114–4161 | **added**, for every open project that was on a removed printer, each named in the status line afterwards (`switched`): the printer last selected if it is still added, else the first by preset name. **differs**: of that first model the 0.4 preset is taken, not the first by name, which is the 0.2 one; where the C++ picks a preset of a model elsewhere (`get_similar_printer_preset`) it says that is not wanted |
| With changes to a preset unsaved: "Configuration package changed" (keep or save) | `apply_config` l.821–828 | not needed: what is set over a preset is the project's, and stays with it through a change of printers added |
| Removing a vendor's last printer leaves its profiles on the disk | l.839–852 | the same: the profiles folder is only read |
| The guide opens by itself at startup when there is no config file, when only the default printers are there, or when it was never finished | `GUI_App::config_wizard_startup` l.9874, `Utils/StartupWizardLogic.hpp` l.40 | **added**: with no printer added, Printer Selection opens by itself when the page starts and when another profiles folder is chosen |
| No printer is ticked beforehand on a first run (but a model that is the only one there is) | `SaveProfileData` l.1315; no default in the page | **added**: none is |
| The first run's guide has no Cancel and no close box; closed all the same with only default printers there, the Snapmaker U1 with a 0.4 nozzle is added and selected, with "Snapmaker PLA SnapSpeed" | `GuideFrame::run` l.1037–1053, PresetBundle.cpp l.291–294 | **added** (`printers_default`): Cancel or Escape on a first run adds the Snapmaker U1 and starts the project on its 0.4 preset. **differs**: the dialog has its Cancel on a first run too; the filament is the one the U1's profile names as usual, there being no list of filaments added. Profiles without a Snapmaker U1 add nothing, and the list offers only "Select/Remove printers (system presets)" |

### What is kept, and where

| C++ | Where | Here |
| --- | --- | --- |
| One file, `EdgeSlicer.conf` (JSON), in the application's data folder: `~/Library/Application Support/EdgeSlicer`, `%APPDATA%\EdgeSlicer`, `~/.config/EdgeSlicer`, or `data_dir` beside the executable | `AppConfig::config_path` l.1916, GUI_App.cpp l.2927 | **added**: `settings.json` of this app's own (`src/api/store.rs`), in `~/Library/Application Support/EdgeSlicerRS` (macOS), `%APPDATA%\EdgeSlicerRS` (Windows), `$XDG_CONFIG_HOME/EdgeSlicerRS` or `~/.config/EdgeSlicerRS` (elsewhere), or in the folder `EDGE_DESKTOP_DATA` names. The C++ application's file is neither read nor written. Written whole or not at all; a file that cannot be read is said and set aside, not written over; what another build wrote in it is kept |
| The printers added: `"models": [{ "vendor", "model", "nozzle_diameter": "0.2;0.4" }]` | `AppConfig::save` l.1264–1281, `load` l.883 | **added**, in the same layout |
| The printer selected: `presets.machine`; what was last used with each printer: `orca_presets: [{ machine, process, filament, filament_01…, curr_bed_type, filament colours, flush volumes }]`, written whenever the selection changes | `PresetBundle::export_selections` l.2687–2786 | **added**: `presets { vendor, machine }` and `printers: [{ machine, vendor, process, filaments, curr_bed_type }]`, written when a printer is selected by hand and when a process, a filament or a bed type is chosen. **added** (setup pass 4; `store::Remembered`, `printers::Lists`): the filament colours (`filament_colors`, `filament_multi_colors`, `filament_colour_mode`, comma-joined; one colour each, its own one colour, mode "0", as `ToMultiColorsString` writes a plain colour) and flushing volumes (`flush_volumes_matrix`, `flush_volumes_vector`, six decimals joined by `|`) are written with the printer whenever its selection is (`export_selections` PresetBundle.cpp l.2733–2775: a printer picked, a preset, a filament edit), and given to a project when it first gets that printer and to a new project (`load_selections` l.2456–2468, which `Plater::new_project` runs again through `reset`): its model's colours, as many as it has, and the flushing volumes where they are of its size, nothing counted as a change; a model opened later without settings of its own takes them too. A printer switch keeps the project's own and writes them for the new printer (Tab.cpp l.9280–9303). A model with settings of its own keeps its file's. **differs**: written only from a project that holds colours and flushing volumes of its own (its file's, or its filaments changed); one that holds none slices with the presets' and leaves what was kept as it was, where the reference writes its project settings whatever they hold. Session tests: kept across a restart, given to a new project, kept through a switch, two printers apart |`-joined) the reference writes with each printer whenever its selection is written (`export_selections` PresetBundle.cpp l.2733–2775) and gives the project it starts with (`load_selections` l.2456–2468; a printer switch keeps the project's own, Tab.cpp l.9280–9303). They are the app's own settings, not the account's, so they are to be built (setup pass 4 stopped before them) |
| The filaments added: `"filaments": { name: "true" }`; process presets hidden; `firstguide.finish`; `app.region` | `AppConfig::save` l.1224, `SaveProfile` l.687 | **added** (setup pass): `filaments` in `settings.json`, laid out as the reference's section (`store::Data::filaments`), written by "Filament Selection" and the Filament manager. Without it every filament is shown, as the reference shows every one without the section. **added** (setup pass 3): `hidden_process_presets`, written by the Process manager; a hidden process is not offered in the list. **not to be built** (the owner's decision of 2026-11-13: they belong to Snapmaker's own Orca variant): `firstguide.finish` and the region |
| The profiles in use: the vendors installed into the data folder's `system`, else `resources/profiles` | `LoadProfileData` l.1194–1252 | **added**: the profiles folder chosen in the window is kept (`app.profiles_dir`); `EDGE_PROFILES` comes before it. Before: it was forgotten when the app closed |
| A printer's connection: in its physical printer preset (`print_host`, `print_host_webui`, `printhost_apikey`, `printhost_cafile`, …), and several printers of one model in `<datadir>/hub/print_host_devices.json`, keys and passwords there in plain text (PrintHostDevices.cpp l.173) | `PhysicalPrinterDialog::OnOK`, `Utils/PrintHostDevices.cpp` | **added** (devices pass): the devices of each printer model in `print_host_devices.json` beside `settings.json` (`src/hosts/kept.rs`, whose head says its layout). **differs**: the file says only whether a device has a key, or a user and password in its address; those are in the secret store (`src/secrets.rs`: the system's, else the file of the access codes, 0600), read when a request needs them and never answered to the page, logged, put in an error or in a project. What an older build kept for each preset (`print_hosts.json`, `print_host_secrets.json`) is taken over the first time it is seen, each preset still sent where it was; `print_hosts.json` is left for that build, a key is moved out of its file when it is first needed, and one removed here does not come back. Two presets at one address become one device, or stay two where their keys differ |
| The language: `app.language`, the canonical name of the one chosen ("de_DE"); at the first run the system's, written at once | GUI_App.cpp `load_language` l.8279, Preferences.cpp l.274 | **added**: `app.language` in `settings.json`, the same name. **differs**: a system language with no catalog is not kept (the reference keeps it and then shows the bare message ids); English is |
| The send dialog's choices: `recent` (`open_device_tab_post_upload`, `elegoolink_timelapse`, `elegoolink_heated_bed_leveling`, …) | `PrintHostDialogs.cpp` l.2998 | **differs**: kept by the page (`localStorage`), as the print button's last action |
| The recent projects: `recent_projects` | AppConfig.cpp `set_recent_projects` l.1642 | **added**: `recent_projects` in `settings.json`, `{ "01": path, "02": path, … }` as the reference keeps them, read back in the order of their numbers (section 2, "Files") |
| — | — | **differs** (the owner's choice; this app's own): the sidebar's width as it was dragged, `layout.sidebar_width` in `settings.json`, and the settings pages' groups folded or unfolded by hand, `layout.groups` (`{ kind: { page: { group: true or false } } }`, by message ids), kept by the session (`layout_set`) so the window and a browser (`--serve`) find them alike; nothing is kept for the usual width or a group never touched |
| The page's own: the strip's width and folding, the last file opened | — | **had**, kept by the page (`localStorage`). The printer, process and filaments last used were kept there too; they are in `settings.json` now, and the old entries are no longer read |

### User presets

Read from PresetBundle.cpp (`load_user_presets`, `import_presets`), Preset.cpp
(`PresetCollection::load_presets`, `save_current_preset`, `Preset::save`,
`save_info`, `load_info`, `rename_user_preset`, `delete_current_preset`,
`validate_preset_name`, `is_compatible_with_printer`), Tab.cpp (`save_preset`,
`delete_preset`, `may_discard_current_dirty_preset`), SavePresetDialog.cpp,
UnsavedChangesDialog.cpp (and its `DiffPresetDialog`), PresetComboBoxes.cpp,
PresetManagerDialog.cpp and CreatePresetsDialog.cpp (`ExportConfigsDialog`).

| C++ | Where | Here |
| --- | --- | --- |
| A person's presets live in the data folder: `user/<user id, or "default" without an account>/machine`, `filament`, `process`, each `<name>.json` with `<name>.info` beside it; one that inherits from nothing in `<kind>/base/` | `load_user_presets` PresetBundle.cpp l.1090, `path_from_name` Preset.cpp l.4402 | **added** (`edge_config::user`, `src/api/presets.rs`): the same layout and format under this app's data folder (`EDGE_DESKTOP_DATA`, else the folder `settings.json` is in), `user/default/`. A folder copied from the C++ application's data folder (its `user/default`), or into it, is read by both: checked with files written by the C++'s code as written out by hand in the tests, and the other way with the C++ build of the pinned commit (below). **differs**: only `default`; a folder of an account's id is not read (the Bambu Lab account signs in for its printers only, section 4; its presets are not synced) |
| A preset's JSON: only what differs from the preset it inherits (`Preset::save` with the parent's config, keys the reference does not know left out, a flow-variant list of more than one kept), its name twice (`name` and `print_settings_id` / `filament_settings_id` / `printer_settings_id`), `inherits`, `from: "User"`, `is_custom_defined: "0"`, `version` (the vendor's, "02.03.03.14" written "2.3.3.14"); every value text or a list of texts; the keys in order, four spaces a level, a new line at the end (nlohmann `dump(4)`) | `Preset::save` Preset.cpp l.797, `ConfigBase::save_to_json` Config.cpp l.1977 | **added**, written so; a test compares the text byte for byte with what the C++ writes. A text of several lines is written as the text (the reference writes a string option raw) |
| The `.info`: `sync_info`, `user_id`, `setting_id`, `base_id` (the parent system preset's `setting_id`), `updated_time`, a `key = value` line each; "null" reads as nothing; "hold" is not written | `save_info` l.754, `load_info` l.712 | **added**. **differs**: a new preset gets the time it is saved; the reference writes 0 and fills it in at its next start |
| A file is written beside and renamed over (`write_file_atomically`); one that does not parse is moved to a quarantine folder (upstream deleted it) | Preset.cpp l.1735, `PresetQuarantine.cpp` | **added**: written whole or not at all. **differs**: one that does not parse is left where it is and listed (`user_presets` `unread`); nothing is moved or deleted |
| A file of another kind in a folder, or a second file of a name already read, is passed over; a file with no version that reads is passed over too | l.1745–1766 | **added** for the first two, each listed as unread with why. **differs**: a file without a version is read |
| A preset of one's own is laid over the preset it inherits, which may be another of one's own; one of the name of a system preset is not loaded | l.1772–1822 | **added**: followed through any chain into the vendor's presets; a name the vendor has is the vendor's |
| Offered where its `compatible_printers` name the printer, or, for a printer of one's own, the system printer it was made from (one step up only: "FIXME only check the parent now"); none named and no condition: every printer | `is_compatible_with_printer` Preset.cpp l.943, `is_compatible_with_parent_printer` l.933 | **added**, the whole chain up. **differs**: a `compatible_printers_condition` is not worked out (the vendor's lists here go by the list alone): such a preset is offered where the system preset it is made from is |
| "Save preset": "Save %s as", the name ("<name> - Copy" for a system preset), checked as it is typed: "Name is invalid;" with "illegal characters:" and `<>[]:/\|?*"`, "Name is unavailable." (the default presets' names), "Overwriting a system profile is not allowed.", "Preset \"%1%\" already exists." (or "… and is incompatible with the current printer.") with "Please note that saving will overwrite this preset.", empty, a space first or last; OK off while it cannot be had | SavePresetDialog.cpp l.208–270, Preset.cpp `validate_preset_name` l.3488 | **added** (`preset_check`, `preset_save`), the same checks in the same order. A filament made from a system preset that names no printer is made for the printer it is saved on (Orca's rule). Saving over one of one's own keeps its file and its `.info` ("update"); every open project whose slice was made with it lets go of that slice (`forget_overtaken`), as after an import over it |
| "User Preset" / "Preset Inside Project", "Use for every printer", "Detach from parent" | SavePresetDialog.cpp l.108–254, Preset.cpp `save_current_preset` l.3136–3300, `set_project_preset_printers`, `get_preset_differed_for_save` l.1907 | **added** (setup pass 4; `preset_check` answers `existing`, `from`, `parent`, `every_printer`, `develop`; `preset_save` takes `inside`, `every_printer`, `detach`). The two choices, to start with where the preset saved from is; a name taken by a preset follows that one's place and the choice is off. "Preset Inside Project": the preset is the project's alone (`Choices::inside`), nothing is written to the data folder, it is not remembered with the printer; laid over the preset the one saved from is laid over, holding what differs from it; not made for the printer it is saved on (the Orca pin is a user preset's). "Use for every printer" (process, filament; on only for one inside the project): an empty `compatible_printers` and condition; unticked, it goes where its parent goes. "Detach from parent" (Preferences' "Develop mode"), with the parent's name or "Unique preset": laid over nothing, every value written; a person's preset so made goes to `base/`. **differs**: detached, a preset holds every value of its chain (the vendor's), not every option of the kind the reference writes; both fill the rest with the same defaults. Checked: a detached preset reads back without its parent and slices to the same moves (test) |
| Presets kept inside a project: listed first as "Project-inside presets" for their project alone, after the vendor's and the person's of the same name (which win: "Preset already present, not loading"); written with the project as `Metadata/process_settings_<n>.config`, `filament_settings_<n>.config`, `machine_settings_<n>.config` (process, filament, printer; each in order of name, from 1), each the preset's JSON with `from` "project"; read from a project opened, gone when it closes; a printer inside stands in for its parent (the process and filaments go with it) | bbs_3mf.cpp l.203–206, `_extract_project_embedded_presets_from_archive` l.3619, `_add_project_embedded_presets_to_archive` l.9272; PresetBundle.cpp `load_project_embedded_presets` l.844, `get_current_project_embedded_presets` l.879, `reset_project_embedded_presets` l.947; PresetComboBoxes.cpp l.1656, l.1722 | **added** (setup pass 4; `edge_3mf::InsidePreset`, `Model::inside_presets`, `set_inside`; the lists' `inside_processes`, `inside_filaments`, the printers' `inside`). Each open project has its own: two with a preset of one name do not mix (test). Saved, exported sliced and backed up with the project; an entry that cannot be read as one (the old INI `print_setting_`) goes as it was. Deleted from the cog menu ("Delete this preset", the usual question): what was on it goes to its parent. **How it was checked against the reference**: a project saved here with a process, a filament ("Use for every printer") and a printer inside it was rewritten by the pinned reference's command line (`--export-3mf`, its own empty data folder, no window): it read all three as project presets and wrote each entry back byte for byte the same; that rewritten file opened here gives the three presets again and they are offered (checked through the session); the session test writes, reopens in another session, slices to the same moves and writes the entries back unchanged. **differs**: a project opened stands on its presets only where they give a slice the same settings (section 2), else on its own settings with its presets there to pick. Not renamed (the reference renames a person's presets only), not exported in bundles, as in the reference. Where only a printer's name is known (not its project) a printer inside an open project is taken as the first such, the shown project's first |
| Renaming one's own preset (the managers): the same checks, refused for a system preset; written under the new name before the old files go; presets laid over it follow | `rename_user_preset` Preset.cpp l.3384, PresetManagerDialog.cpp l.441 | **added** (`preset_rename`), from the lists' cog menu ("Rename"). From the Filament and Process managers (section 8, setup passes) a person's filament family is renamed at once (`scope` "family") and a preset with something set over it in an open project is refused with the reference's ""%s" has unsaved changes. …"; the cog menu's "Rename" keeps what is set over it in a project, which follows the new name |
| Deleting (above, "Not built"'s row of printers, for every kind); a process or filament in use gives way to the next preset of its kind by name, the vendor's and the person's in one list, else the one before; one that does not go with the printer gives way to the printer's preferred preset (`update_compatible`) | `Tab::delete_preset`, `Tab::select_preset` with `delete_current` Tab.cpp l.8978–9005, l.9196–9210 | **added** (`preset_delete`). **changed** (presets pass): the next by name, then the printer's usual; before, always the usual. Every slot on it goes to the same one (PresetManagerDialog.cpp l.570–575). Rename keeps every preset laid over it on it (`inherits` rewritten in its file, `rename_user_preset` Preset.cpp l.3468–3478), checked in a test. A vendor's filament not enabled is passed over (setup pass; "Filament Selection and the Filament manager") |
| "Compare presets": a kind, two lists ("Show all presets (including incompatible)"), the options the two differ in by page and group, "Select presets to compare"; "Transfer values from left to right" ("If enabled, this dialog can be used for transfer selected values from left to right preset.") adds a tick (✔) before each option and "Transfer" ("Transfer the selected options from left preset to the right.\nNote: New modified presets will be selected in settings tabs after close this dialog."), off with nothing ticked or while the preset in force has changes and is not the right one ("You can only transfer to current active profile because it has been modified."); Transfer selects the right preset in its tab and sets the ticked options over it with the left one's values | DiffPresetDialog UnsavedChangesDialog.cpp l.1935–2492, `Tab::transfer_options` l.9797, MainFrame.cpp `bind_diff_dialog` l.872 | **added** (sixteenth pass): the comparison (`preset_compare`). **added** (presets pass): the transfer (`preset_transfer`, `ui/presets.js`): the tick and the button shown as the reference shows them, every option ticked to start with, the button's words on hover and the reason it is off in the line under the table; Transfer closes the dialog, puts the project's preset of the kind (a filament: the slot the dialog was opened from) on the right one (through the lists' own paths: `project_set`, `printer_select`) and sets the ticked options over it with the left one's values, each through the pages' checks; the "* " and the pages' marks follow. Checked in a test and in the page (1280 dark English, 900 light German). **differs**: one kind at a time (the reference's dialog opened from the title bar compares printer, process and filament at once); the "=" button that copies the left preset into the right list is not there; "Extruders count" is not a row of its own (a per-extruder page shows for each extruder) |
| Import ("Import Configs") and export ("Export Preset Bundle": `.orca_printer`, `.orca_filament`, zips of printer, filament or process presets) | PresetBundle.cpp `import_presets`, CreatePresetsDialog.cpp `ExportConfigsDialog` | **added** in the session (`preset_import`, `preset_export`, `edge_config::bundle`), for the menu bar to call. **differs**: asked once for the whole import (overwrite all or none), not for each preset; a file that is not a preset stops the import before anything is written. **added** (presets pass): an archive written here lists a preset after any of the same archive it is laid over (`parents_first`), since the reference's import passes over a child met before its parent (PresetBundle.cpp l.1384–1393): a person's preset standing alone and one laid over it now import there whatever their names. **How the round trip was checked** (the reference's window was not opened; its "Import Configs" has no command line): (1) the archives' layout against `ExportConfigsDialog` (CreatePresetsDialog.cpp l.3813–4264): entry names and order, `bundle_structure.json`'s keys and values (`offline_<name>_<time>`, empty `version`), the printer written whole without the print host's keys, process and filament files as on the disk, in tests; (2) the reference's import rules (`import_json_presets` l.1325–1433: version, kind's id, `inherits` known or met before) run over an archive written here, in a test; (3) the four archives this app wrote (`Process presets.zip`, `Filament presets.zip`, a `.orca_printer`, a `.orca_filament`) opened and every entry unpacked with the reference's own zip library (`deps_src/miniz`, built on its own into a small reader with `MZ_ZIP_FLAG_CASE_SENSITIVE | MZ_ZIP_FLAG_IGNORE_PATH`, as `import_presets` opens them): all read, every CRC good; (4) the other way, archives laid out as the C++ writes them imported here (tests); (5) a preset's file is byte for byte what `Preset::save` writes (sixteenth pass), and the C++ build lists presets this app saved (`--list-presets`, below). **Not checked**: the reference actually importing a file from here, end to end (only through its window); a bundle the C++ application wrote on a real data folder (there is none in its `resources` or `tests`; the owner's data folder is not read) |
| Cloud sync of user presets (`sync_info`, `setting_id`), favourites, the Filament and Process managers | `PresetBundle::load_user_presets(config, my_presets)`, PresetManagerDialog.cpp | **not to be built** (the owner's decision of 2026-11-13: they belong to Snapmaker's own Orca variant): cloud sync. The Filament and Process managers and favourites are built (section 8) |

How it was checked against the C++: the C++ build of the pinned commit
(`EdgeSlicer --datadir <a copy of this app's data folder> --list-presets`)
lists the process, filament and printer preset this app saved, each with
its `inherits` and the printers it goes with; sliced by it
(`--printer-preset "Snapmaker U1 (0.4 nozzle)" --process-preset "Strong walls"
--filament-presets "My PLA"`) its G-code has `print_settings_id = Strong
walls`, `filament_settings_id = "My PLA"`, `wall_loops = 3`,
`sparse_infill_density = 25%` and `nozzle_temperature = 212`, the values the
app saved. This app slicing the same model with those presets writes G-code
identical, but for the names, to the same model sliced with the system
presets and the same three values set by hand. The other way, the tests read
files laid out as `Preset::save` and `save_info` write them.

#### Errors found in the C++ (user presets)

| Where | What is wrong | What a person sees |
| --- | --- | --- |
| Tab.cpp l.10072 | `_L_PLURAL("The following presets inherit this preset.", "The following preset inherits this preset.", count)`: the singular and plural are the wrong way round | With one preset inheriting, "The following presets inherit this preset."; with several, "The following preset inherits this preset." Here the count picks the sentence that fits |
| Tab.cpp l.10124 | "Are you sure to %1% the selected preset?" is filled with `_L("Delete")`, a capitalised button word | "Are you sure you want to Delete the selected preset?" (kept here: the message id is the reference's and its catalogs translate it so) |
| Preset.cpp l.937 | `is_compatible_with_parent_printer` looks one step up ("FIXME only check the parent now") | A printer preset made from another of one's own is offered no process or filament made for the system printer. Here the chain is followed |
| Preset.cpp l.1763–1764 | A user preset whose `version` does not read is passed over with nothing said | The preset is gone from the lists. Here it is read |
| Preset.cpp l.746, Tab.cpp `save_preset` | A new preset's `.info` is written with `updated_time = 0`, put right at the next start | Nothing at once; the time is the next start's, not the save's. Here the save's |
| Snapmaker_Orca.cpp l.787 with l.3299 | `--printer-preset` with a printer preset of one's own writes it flattened with `"inherits": ""`, so the printer's system name is lost and every process is "not compatible" | The CLI refuses to slice ("process not compatible with printer", exit 239) with any process and a user printer |
| CreatePresetsDialog.cpp l.371 (`get_filament_name`) | `substr(0, index_at - 1)` drops the character before the "@" | "PLA@U1" is exported as "PL" (the bundle's name and the `.orca_filament` file's) |
| CreatePresetsDialog.cpp l.3966–3969, l.4082–4085 | After `initial_zip_archive`, a `continue` leaves the writer open | A broken, unfinished archive on the disk, with "Export successful" said |
| CreatePresetsDialog.cpp l.4089 with l.4562 | A filament made from a preset whose name has no "@" gets no vendor and is left out of the `.orca_filament`; the "vendor" folder is the first word after "@" | A bundle that may hold only `bundle_structure.json`, said to be exported |
| CreatePresetsDialog.cpp l.3686, l.3704 | The question calls a zip a "folder"; `find(".zip")` searches the whole path | A wrong word; a folder named with ".zip" in it puts the time stamp in the wrong place |
| PresetBundle.cpp l.1382–1392 | A preset whose parent comes later in the same archive is skipped ("can not find inherit preset") | A lower count of imported presets, nothing said of which |
| PresetBundle.cpp l.1344 | An imported file whose version does not read is skipped | As above |
| CreatePresetsDialog.cpp l.2924–2933, l.2953–2961, l.2980–2988, l.3001–3009 | "Create filament presets failed. As follows: … Do you want to rewrite it?" (and the process one) is shown with `wxOK` alone; the code then rewrites only on `wxID_YES`, which an OK box never answers. Read from the code | A printer made where a filament or process of the same made name is there already stops with a question that has no answer; nothing is made |
| CreatePresetsDialog.cpp l.2890, l.2903 | The check that a filament or process for the printer is there already looks for `alias + " @ " + printer` (filament) and `alias + " @" + printer` (process), where `clone_presets_for_printer` names them "<prefix> @<printer>" (no space after "@") and the prefix is not the alias for a preset of one's own. Read from the code | Making a printer again over itself (Yes to overwrite) with no filament ticked says "You need to select at least one filament preset." though the printer's filaments are there |
| CreatePresetsDialog.cpp l.3305 | `else if(m_create_type.create_nozzle)` tests a non-empty `wxString`, always true | Nothing seen: the branch before it covers the other case |
| CreatePresetsDialog.cpp l.333–353 (`get_exist_vendor_choices`) | A clash of vendors, not of model names: the person's own printers that stand alone are gathered as a vendor of their own (`get_custom_vendor_models`) and stored as `vendors[users_models.name]`, whose name is "Custom", the key of the profiles' own "Custom" vendor (resources/profiles/Custom.json), which the whole entry replaces. Read from the code; confirmed on the C++ side, fix PR aceRage/EdgeSlicer#1028 | Once one printer of one's own stands alone, Create Printer's "Custom" lists only those: the profiles' Generic Klipper, Marlin, RRF, Repetier and ToolChanger printers can no longer be a template. Here (setup pass 3, as the fix does) one's own models are added to that vendor, a model of a name it has gaining only the nozzles it lacks, and a nozzle the profiles have is made from their printer (`add_custom_models`, test `the_profiles_custom_printers_stay_templates_beside_ones_own`); before, a same-named model was listed twice and one's own printer was taken first |
| resources/web/guide/22/22.js l.449 with l.433, l.459 (`ChooseDefaultFilament`) | The name up to the "@" of a filament's presets (`GetFilamentShortname` of the whole list) is looked for among the models' `default_materials`, which list full preset names ("Generic PLA @U1 0.4 nozzle"). Measured with the page's own `GetFilamentShortname` on the U1's data (node, `~/Dev/EdgeSlicerRS-baselines/work/setup/js/measure22.js`): compared `["Generic PLA"]`, never found | On a first run with a U1 or an A1 mini nothing is ticked; "Do you want to use default filament ?" "yes" ticks nothing either. Fixed since aceRage/EdgeSlicer#953 (the row's whole names compared) |
| Tab.cpp l.10043–10049 with l.9136–9155, l.9348–9370; Preset.cpp l.970, l.3345–3366 | Deleting a printer of one's own that stands alone counts, and then deletes, every filament and process preset `is_compatible && !is_default`. `is_compatible_with_printer` (Preset.cpp l.970) is true for a preset that names no printer and has no condition, and for any whose condition the printer meets: the vendor's generic presets, and the person's own made "for every printer", are counted and deleted with it. `PresetCollection::delete_preset` skips `remove_files` for a system preset but still erases it from the collection; a user preset's files are removed. Also l.9152 marks a process preset's sync info through `filaments`, the wrong collection. Read from the code, not run (it needs the reference's window) | The question gives a count that includes the vendor's generic presets; they are gone from the lists until the next start; the person's presets made for every printer are deleted from the disk. Fix for a C++ PR: count and delete only `preset.is_user()` presets whose `compatible_printers` name this printer and no other; take the process presets' sync info through `prints` |

### Filament Selection and the Filament manager

Read from `resources/web/guide/22/22.js` and `index.html`, WebGuideDialog.cpp
(`LoadProfileFamily` l.1520–1610, `SaveProfile` l.703–715, `apply_config`
l.899–957, `apply_enabled_filaments` l.959), Preset.cpp
`set_visible_from_appconfig` l.1060 and `load_external_preset` l.2789–2850,
PresetComboBoxes.cpp l.1600 and l.1751–1757, GUI_App.cpp `run_wizard`
l.9598, PresetManagerDialog.cpp and libslic3r/PresetManagerModel.cpp
(`collect_preset_manager_items` l.287, `filament_section_with` l.494). The
session's calls are `filament_selection`, `filament_selection_save`,
`filament_manager` and `filament_enable` (`src/api/setup.rs`); the page's
are in `ui/setup.js`.

| C++ | Where | Here |
| --- | --- | --- |
| The guide's "Back" on the filament page (its text.js `t8`, "Zurück" in German) | 22/index.html | **added**: "Back" in English; elsewhere the catalogs' "Return" ("Zurück"), the catalogs' "Back" being a model's back side ("Rückseite") |
| "Filament Selection" (the guide's last page): every filament preset of the vendors' `filament_list` that is cut (`compatible_printers`) for a printer ticked on the printer page, one box for each vendor (`filament_vendor`), type (`filament_type`) and name up to the "@"; a filament made for no printer is left out ("Orca: hide"); Generic first | `LoadProfileFamily` l.1520–1610, 22.js `SortUI` | **added**: the same boxes (`filament_selection`), from the printers ticked on the page before (Printer Selection's ticks, which are not saved until "Finish") and every nozzle of each |
| Lines to tick by: "Printer" (each model ticked; hidden with one), "Filament type" (PLA, ABS, PET, TPU, PC first) and "Vendor" (Generic first), each with "all"; a filament is shown when its type and vendor are ticked and it is cut for a printer ticked; "All" / "Clear all" tick every filament | 22.js `SortFilament`, `SelectAllFilament` | **added**. **differs**: the count of filaments ticked and shown, this app's own |
| What is enabled comes ticked; with none, the models' usual filaments (`default_materials`) are ticked | 22.js `ChooseDefaultFilament` l.420–466 | **added**. **differs**: a filament counts as usual when one of its presets, or its name up to the "@", is listed; the reference compares the row's whole preset names since aceRage/EdgeSlicer#953, so the name up to the "@" is this app's alone (before that fix the reference compared only the name up to the "@" with the full names listed, and ticked nothing for a model that lists full names: the U1, the A1 mini; errors, below) |
| "Finish" with nothing ticked: "error", "At least one filament must be selected.", "Do you want to use default filament ?" with "yes" (ticks the usual ones) and "no" | 22.js `FinishGuide`, `ShowNotice`, index.html | **added**, over the page, as there |
| "Finish" keeps every preset of each filament ticked, shown or not, as the `filaments` section, which then lists the presets shown | `ResponseFilamentResult`, `SaveProfile` l.703 | **added**, with the printers in one call (`printers_save` with `filaments`), so a project put on a new printer takes a filament ticked |
| A filament list shows the vendors' presets enabled, the person's always; a preset a project names that is not enabled is made visible for the run as the project is loaded | Preset.cpp l.1072–1085, l.2794, PresetComboBoxes.cpp l.1600 | **added** (`offered`, `shown_filaments`): a vendor's filament is offered while enabled or while an open project is on it; the deleted-preset fallback (`next_after`) passes over one not shown. **differs**: shown while a project is open on it rather than for the rest of the run |
| "Finish" moves the active filament onto an enabled one when it is not enabled | `apply_enabled_filaments` l.972–988 | **differs**: projects stay on their filaments, which stay listed while they are on them (above); a choice is not changed behind the person's back |
| "@System" filaments swapped for a vendor's own of the same name | `apply_config` l.910–949 | **added**: the shared library's filaments (OrcaFilamentLibrary) are offered to a printer whose vendor has none for it (226 of the 1048 printer presets: the Generic Klipper Printer, BIQU, Anycubic Predator…), and to any other once ticked, but not where the vendor has a preset of the same name (Preset.cpp l.970, l.4676); a project going from one to the other takes the one of the same name |
| A printer added for which no filament is enabled gets its model's usual ones (`default_materials`), and a filament enabled for one printer is enabled for a printer added later | PresetBundle.cpp `load_installed_filaments` | **added** (`enable_filaments`): with each change to the printers added or the filaments ticked, and when a project is put on a printer that would have none. **differs**: where the model names none that go with the nozzle, the one its preset names is enabled, else every one made for it; the reference leaves the printer without |
| The page lists filaments for a printer whose vendor has none for it | 22.js l.93 hides them ("Orca: hide"), so the page is empty there and "Finish" cannot be reached with that printer alone | **differs**: the shared library's are listed |
| "Add/Remove filaments" at the foot of each filament list (with the edit mark) opens the Filament manager, not the guide; picked, the list stays on its filament | PresetComboBoxes.cpp l.1756, GUI_App.cpp `run_wizard` l.9598 | **added** |
| The Filament manager ("Filament manager"): a table of every filament preset, a row for each vendor's filament by vendor and name up to the "@" (all its printers' presets), then one for each of the person's; "Enabled", "Favourite", "Name", "Vendor", "Type", "Source", "Printers", "Nozzle °C", "Bed °C", "Modified", "Actions"; a search; "Close"; "Changes are saved at once." | PresetManagerDialog.cpp, PresetManagerModel.cpp, preset_manager.js | **added** (`filament_manager`): "Enabled", "Name", "Vendor", "Type", "Printers" (the printers added it is cut for), "Source", the search, "Close" and the note. **added** (manager pass and setup pass 3): "Favourite", the temperatures, "Modified", the column filters and sorting, rename and delete from the table, "Edit printers…" (the rows below) |
| Favourites: a star on each row ("Add to favourites" / "Remove from favourites"), every row of the same key following; a filament's key is a vendor's preset's alias (its name up to the "@"), one of the person's its full name; kept at once as `favorite_filaments` in the config's `app` section, the keys joined as `escape_strings_cstyle` joins them; a rename carries the star, a delete takes it away; the filament lists start with "Favorite filaments" (the favourites among those offered, by name), each row with its star ("Add "%s" to favorite filaments" / "Remove "%s" from favorite filaments") | FavoriteFilamentsUI.cpp, FavoriteFilaments.hpp `key_for`, FavoritePresets.hpp `config_key`, PresetComboBoxes.cpp `append_favorite_group` l.364, `enable_favorites` l.311, PresetManagerDialog.cpp l.488, l.601, preset_manager.js `COL_STAR` | **added** (manager pass: `favorite_toggle`, `favorites`; `favorite_filaments` in `presets`; `app.favorite_filaments` in `settings.json`), checked in a test across a restart. **added** (remaining-setup pass): a star clicked in an open list sets the stars at once and regroups the list when it closes (`m_regroup_on_close`); "Add "%s" to favorite filaments" / "Remove …" at the end of a filament row's menu (`append_toggle_item`); once a run, a favourite a vendor renamed away (`renamed_from`) moves to the new name, one still in use or unknown staying (`fav_migrate_once`, `migrate`; the rule checked in a test; the pinned profiles have no such rename of a name no longer used) |
| The columns in their order: "Enabled", "Favourite", "Vendor", "Name", "Type", "Source", "Printers" ("Any printer" when it fits every printer added, "{first} +{n}" for several), "Nozzle °C" (`nozzle_temperature`, "Range {lo}–{hi} °C" from `nozzle_temperature_range_low` / `_high` in its tooltip), "Bed °C" ("Bed temperature for the current plate type": the plate's `*_plate_temp` by `get_bed_temp_key`, `hot_plate_temp` for a project on none), "Modified" (a preset of one's own: its file's time, the system's date and time; a vendor's: "—", "Vendor bundle {v}"); whole degrees, "—" when not known; a vendor's row its first member's values (members in order of name); the rows by maker and name, then the person's by name; a vendor's row by its bundle and alias | preset_manager.js `cols` l.193–210, `fmtTemp`, `fmtDate`, `printerText`; PresetManagerModel.cpp `collect_preset_manager_items` l.287–380, `build_preset_manager_model` l.175–286; PresetManagerDialog.cpp `build_model` l.127; PrintConfig.hpp `get_bed_temp_key` l.1012 | **added** (manager pass; `filament_manager` answers `nozzle_t`, `nozzle_lo`, `nozzle_hi`, `bed_t`, `mtime`, `version`, `all`), checked in a test. **added** (setup pass 3): the column widths dragged and kept, "Actions"' edit button, "Edit printers…" (the rows below) |
| Sorting: a click on a column's title sorts by it, up ("▲"), down ("▼"), then back to the order given ("Click to sort"); unknown values last either way; equals by name, then as given; not kept between openings (only dragged column widths are, in the page's localStorage). Filters: a funnel on "Enabled", "Favourite", "Vendor", "Type", "Source", "Printers" (the values to show, "Select all" / "Select none", "Find…" on the long lists; a row stays while one of its values is shown), "Name" ("Contains…", every word), "Nozzle °C" and "Bed °C" ("At least" / "At most", "Rows without this value are hidden while a limit is set."); the toolbar's "Printer" list ("All printers", one printer, "{n} printers"; the project's printer first, "(current)"); a chip for each filter with "Remove this filter", "Clear search and filters"; with the search "Search name, vendor, type or printer" (every word in the name, vendor, type, printers or members); "{n} filaments · {on} enabled" or "{shown} of {n} shown · {on} enabled"; "No filament matches the search and filters." | data_table.js `passes`, `compare`, `cycleSort`, `buildSelect`, `renderChips`; preset_manager.js `cols`, `selects`, `tx` | **added** (manager pass): the session filters and sorts (`filament_manager` with `search`, `sort`, `filters`; it answers `view` and each list filter's `values`), checked in a test for each filter alone, the sorts both ways and a filter with the search. **differs**: texts compare as `Intl.Collator`\'s numeric, case-blind order does near enough (digits by value, case not counting) |
| Rename from the table: a double-click or F2 on one's own row ("System presets cannot be renamed" for a vendor's); the field holds the part before " @", the printer part after it in grey; "Only this printer" when the filament has variants for several printers (else its whole family, the person's presets of its `filament_id` and that part, is renamed, "Renames all {n} printer variants of this filament"); checked as it is typed by the save dialog's rules, "The printer part of the name (after " @") is kept; type the name without "@".", every name of the family checked; Enter renames, Escape lets go; "Renamed"; the slots, the remembered presets and the star follow | preset_manager.js `startEdit`, `editorNode`, `commitEdit`; PresetManagerDialog.cpp `check_name` l.425, `rename` l.440; PresetManagerModel.cpp `plan_preset_rename` l.443 | **added** (manager pass: `filament_manager_check_name`, `filament_manager_rename`; the rename of a list's cog menu underneath), checked in a test. **added** (remaining-setup pass): the field renames on losing the focus too, Tab renames and goes on to the next row's name; a preset with something set over it in an open project is not renamed: ""%s" has unsaved changes. Save or discard them in its settings first, then rename it." ("Rename preset"), "Save or discard the unsaved changes first." (the cog menu's rename keeps what is set over it, as before) |
| Delete from the table: the row's delete button ("Delete {name}") or Delete; "System presets cannot be deleted"; one others are laid over: "Presets inherited by other presets cannot be deleted!" with them ("Delete Preset"); else "Delete the preset "%s"?" with "Used by:" and "They switch to the next visible filament preset.", and for one that stands alone the note "If the preset corresponds to a filament currently in use on your printer, …" (Yes / No); its slots go to the next, its star goes | preset_manager.js `requestDelete`; PresetManagerDialog.cpp `delete_row` l.502 | **added** (manager pass: `filament_manager_delete`; the cog menu's delete underneath), checked in a test. **added** (setup pass 3): several rows selected with Ctrl / Shift+click and "Delete selected" (`delete_rows`, the rows below). **not yet**: "The filament shown in the filament settings" in "Used by:" (there is one settings page per slot here) |
| "Enabled" applies at once: every preset of the row enabled or taken out; a row of one's own ("User presets are always shown") and a row in use being unticked ("In use in this project") cannot change | `apply_enabled`, `filament_section_with` | **added** (`filament_enable`), the sidebar's lists following at once. **differs**: without a `filaments` section the reference starts from an empty one, so unticking does nothing and ticking one row leaves only it shown; here the section starts from every filament of the vendors added, as the table shows them all ticked |
| The Enabled column's header box (every row shown, ticked or not; partly ticked shows so) and "All" / "Clear all" ("All / Clear all: every row" or "… the {shown} shown", "Applies to the {shown} filaments shown by the search and filters ({on} of them enabled); locked rows are skipped"); the ticks sent in one batch 250 ms after the last, and when the dialog closes | data_table.js `headerCheck`, `setShown`, `renderCounts`; preset_manager.js `onTicks`, `flush` | **added** (remaining-setup pass): `filament_enable` takes the batch |
| The row's edit button ("Edit {name}", one's own): that preset's settings, the manager closing (`OpenPresetEditor`: the filament settings tab selects it) | preset_manager.js `COL_ACTIONS`; PresetManagerDialog.cpp `open_editor` l.748; GUI_App.cpp l.9575 | **added**: filament 1 goes onto it (what is set over the preset it leaves asked about first, as a list's pick asks) and its pages open; the manager stays closed, the settings being in the sidebar (the reference reopens it only when its settings are a window of their own) |
| "Edit printers…" ("Edit the printers of this filament", "Select one of your own filaments first"): "Edit Filament": "Basic Information" ("Vendor", "Type", "Serial"), "Filament presets under this filament" by printer, each with "Edit Preset" and "Delete Preset" ("Are you sure to delete the selected preset?", with the note for one that stands alone; "Presets inherited by other presets cannot be deleted"), "+ Add Preset" ("Add Preset": "Add preset for new printer", "Printer", "Copy preset from filament"; a copy for that printer named "<filament> @<printer>"; "Some existing presets have failed to be created, …"; "The filament choice not find filament preset, please reselect it"), the note "Note: If the only preset under this filament is deleted, …", "Delete" ("All the filament presets belong to this filament would be deleted. …", "Delete filament") and "OK" | CreatePresetsDialog.cpp `EditFilamentPresetDialog` l.4567–4990, `CreatePresetForPrinterDialog` l.4990–5160, `PresetTree` l.5162 | **added** (`filament_family`, `filament_family_choices`, `filament_family_add`, `filament_family_delete`), checked in a test. **differs**: the "[Delete Required]" link of a preset standing alone with a `base_id` (a cloud matter) is not shown |
| Ctrl / Cmd+click selects one's own rows (the first also takes the row clicked before it), Shift+click those shown from the one clicked last, a plain click clears; "Delete selected ({n})" ("Delete the selected presets (Delete key)", "Ctrl+click or Shift+click your own presets to select them"): one question, "Delete %d preset?" / "Delete these %d presets?", the first ten and "and %d more", what uses them, "Skipped: other presets inherit these:"; children before parents | data_table.js `multiSelect`; preset_manager.js `deleteSelected`; PresetManagerDialog.cpp `delete_rows` l.612 | **added** (`filament_manager_delete` with `keys`), checked in a test |
| The focused row's keys: Space (Enabled), F or * (star), F2 (Return on macOS) renames, Delete (Backspace, Cmd+Backspace on macOS) deletes the selection or the row, the arrows, Home, End, Page Up and Page Down move; Escape: a filter, the selection, then the dialog | preset_manager.js `onRowKey`, `escape` | **added** |
| Column widths: a column's right edge dragged ("Drag to resize the column; double-click to reset all widths"), the next column giving the room; kept between runs | data_table.js `startResize`, `saveWidths` (`storageKey` in the page's localStorage) | **added**. **differs**: kept by the session in `settings.json` (`layout.columns.filament_manager`, `layout_set` with `columns`), as this app keeps the sidebar's width, so the window and a browser find them alike |
| The Process manager ("Manage process presets", the cog beside the process list): the same table as the Filament manager with its own columns (Enabled, Favourite, Name, Printer, Nozzle, Layer height, Quality / parent, Source, Modified, Actions), filters by printer, nozzle, quality and source, a range on layer height; enabling a system process preset writes `hidden_process_presets`; stars kept in `favorite_process_presets` and shown as "Favorite process presets" at the head of the process list; rename and delete as in the Filament manager; the row's edit button puts the process on the plate | preset_manager.js, data_table.js, PresetManagerDialog.cpp, PresetManagerModel.cpp, FavoriteFilamentsUI.cpp l.189–190, ParamsPanel.cpp l.243 | **added** (setup pass 3; `filament_manager_*` with `kind: "process"`, `process_enable`, `ui/setup.js`): one table code for both, as the reference's `data_table.js` is. **differs**: no "Create" or "Edit printers…" for processes, as in the reference; the quality of a person's preset is its parent's name or "Detached" |
| "Create new" in the Filament manager opens "Create Filament" | PresetManagerDialog.cpp `create_filament` | see "Create Filament" below |

### Creating and deleting printers, creating filaments

Read from CreatePresetsDialog.cpp (`CreatePrinterPresetDialog`,
`CreateFilamentPresetDialog`, `CreatePresetSuccessfulDialog`), Preset.cpp
(`clone_presets`, `clone_presets_for_printer`, `clone_presets_for_filament`,
`save_current_preset`, `Preset::save`) and Tab.cpp (`delete_preset`). The
session's side is `src/api/setup/create.rs` and `preset_delete` in
`src/api/presets.rs`; the page's is `ui/setup.js`.

| C++ | Where | Here |
| --- | --- | --- |
| "Create printer" at the foot of the printer list opens "Create Printer/Nozzle" | PresetComboBoxes.cpp l.1761, l.1195, Plater.cpp `create_printer_preset` l.4117 | **added** (setup pass, `ui/setup.js`): the entry, with its mark; picked, the list stays on its printer |
| First page: "Create Type" ("Create Printer" / "Create Nozzle for Existing Printer"); "Printer": "Select Vendor" and "Select Model" from the dialog's own lists (`printer_vendors`, `printer_model_map`), or with "Can't find my printer model" "Input Custom Vendor" and "Input Custom Model"; for a nozzle, "Select Printer" among the person's printers that stand alone; "Nozzle Diameter" (0.4 first, then 0.15 to 1.2 "mm"); "Bed Shape" "Rectangle"; "Printable Space" X and Y, "Origin" X and Y, "Max Print Height" (digits only, 200, 200, 0, 0, 200 to start); "Hot Bed STL" and "Hot Bed SVG" with "Load..." and the file's name or "Empty"; "OK" / "Cancel" | CreatePresetsDialog.cpp l.1869–2245, `set_current_visible_printer` l.3122 | **added** (`create_printer_choices`; the lists in `src/api/setup/lists.rs`, made from the pinned source) |
| "OK" checks, in this order: "You have not selected the vendor and model or entered the custom vendor and model.", "There may be escape characters in the custom printer vendor or model. Please delete and re-enter." (`\n \t \r \v @ ;` taken out), "All inputs in the custom printer vendor or model are spaces. Please re-enter.", "Please check bed printable shape and origin input." (a size of 0, an origin not inside the bed); for a nozzle "You have not yet selected the printer to replace the nozzle, please choose." | `validate_input_valid` l.3339, `check_printable_area` l.3316 | **added** (`create_printer_check`), each in the reference's "Info" box |
| The bed's files: "Invalid file format." (an STL; a PNG or SVG), "The file exceeds %d MB, please import again." (3 MB), "Exception in obtaining file size, please import again."; the path of the file picked is kept in `bed_custom_model` / `bed_custom_texture` | `load_model_stl` l.2276, `load_texture` l.2247, Utils/FileHelp.hpp l.5, `save_printable_area_config` l.3298 | **added** (`create_printer_bed_file`; the window's dialog has the reference's titles and filters). **differs** (the task's choice): the file is copied into this app's data folder (`bed_files/<printer> bed.stl`, `… texture.svg`) and that copy's path is kept, so the printer does not lose its bed when the file picked is moved |
| Second page ("Import Preset"): "Printer Preset" ("Create Based on Current Printer" over "Select Vendor": every vendor of the profiles with models; "Select Model": "<model> @ <nozzle> nozzle", the nearest to the nozzle chosen first); "Presets": "Create from Template" (the reference's `profiles_template/Template`) or "Create Based on Current Printer" (the presets that go with the printer chosen, the person's too); "Filament Preset Template" and "Process Preset Template", each preset a box (unticked), "Select All", "Deselect All"; "Return", "Create", "Cancel" | l.2633–2800, `data_init` l.3072, `printer_preset_sort_with_nozzle_diameter` l.3139, `update_presets_list` l.3209, `load_system_and_user_presets_with_curr_model` l.2307 | **added** (`create_printer_models`, `create_printer_presets`): a template is named by its file's `name` ("Generic PLA template"), as the reference names a vendor's preset. **added** (remaining-setup pass): the person's printers that stand alone are models of "Custom" (`get_custom_vendor_models`), each `printer_model` with its `printer_variant`s, picked as the template printer (`find_custom_preset_by_model_and_variant`), beside the profiles' own "Custom" printers. **differs**: vendors are in order of name; the reference's own "Custom" printers vanish once the person has one (errors, below) |
| "Create" checks: "You have not yet chosen which printer preset to create based on. …", "You have entered an illegal input in the printable area section on the first page. …" (back to the first page), "The custom printer or model is not entered, please enter it.", the name taken ("The printer preset you created already has a preset with the same name. Do you want to overwrite it? …", Yes / Cancel), "You need to select at least one filament preset.", "You need to select at least one process preset.", the presets' names taken ("Create filament presets failed. As follows:\n" … "\nDo you want to rewrite it?", the same for process), "The nozzle diameter was not found, please reselect.", "The printer preset was not found, please reselect.", "Preset path was not found, please reselect vendor." | `create_page2_dialog_buttons` l.2792–3045 | **added** (`create_printer`, asking with `created: false`, `step`, `ask`; `rewrite`, `rewrite_presets` answer). **differs**: the reference asks "… Do you want to rewrite it?" in a box with OK alone and then rewrites only on Yes, so it never rewrites (errors, below); here Yes rewrites and Cancel stops. The check of a filament or process "already there" looks for the names made (" @<printer>"); the reference looks for " @ <printer>", which no preset it makes is named (errors) |
| What it writes (`clone_presets_for_printer`, `clone_presets`, `Preset::save`, `save_current_preset` with `detach`): each filament and process preset chosen as a preset that stands alone (`base/`, `inherits` ""), named "<its name up to " @", "/" made "-"> @<printer>", `compatible_printers` [the printer], its whole settings, its source's `version`; a filament with a `filament_id` (`get_filament_id`: the id of a filament of that name, else "P" and the first seven of the name's MD5); the processes made from templates set for the nozzle (`generate_process_presets_data`: layer heights half the nozzle, line widths the nozzle, walls ≥ 2, top ≥ 5, bottom ≥ 3 layers scaled from 0.4, in `float`); then the printer: the template printer's whole settings with `printable_area` (the bed less its origin), `printable_height`, `bed_custom_model`, `bed_custom_texture` (for a nozzle, the existing printer's four), `printer_model` "<vendor> <model>" (for a nozzle, the existing printer's), `printer_variant` and `nozzle_diameter` the nozzle, named "<vendor> <model> <nozzle> nozzle" (for a nozzle, "<printer_model> <nozzle> nozzle"); the printer is then selected | l.2895–3040, Preset.cpp l.2984–3100, l.3136–3283 | **added**. **How it was checked against the writer**: a test (`a_printer_is_created_from_a_template_written_as_the_reference_writes_and_sliced`) reads the three files back and compares them key by key: the header (`name`, `from` "User", `inherits` "", `is_custom_defined` "0", `version` written as the reference writes one, "1.7.0.2" for the templates), the ids, every value set above, and every key against the reference's own lists for the kind, read from the pinned source (`s_Preset_print_options`, `s_Preset_filament_options`, `s_Preset_printer_options` with the machine limits and `m_extruder_option_keys`, and the ids PresetBundle.cpp adds): nothing is written the reference would not write. **differs**: the reference writes every option of the kind, those its template sets and the rest at their defaults; here the template's own (87 of a printer's, 49 of a filament's, 106 of a process's) and not the others (98, 105, 350), which both apps fill with the same defaults when they read a preset that stands alone (Preset.cpp l.1822 lays it over the default preset). The `.info` is written with `sync_info = create` and the time of the save, where the reference copies the source's (empty) and 0. `get_filament_id` here looks among the person's and the vendors of the printers added, in order of name; the reference among every vendor's. Not checked: the reference's window reading these files (it needs its window); its `--list-presets` was not run on them |
| After: "Printer Created Successfully", "Printer Created", "Please go to printer settings to edit your presets", "Printer Setting" (opens the printer's settings) / "Cancel" | `CreatePresetSuccessfulDialog` l.3440, Plater.cpp l.4117–4131 | **added** |
| A printer that stands alone in the lists | PresetComboBoxes.cpp | **added**: under "User presets" by its name, with its own model and nozzle; its vendor (for the lists) is that of the printer it was made from, kept in `settings.json` with what was last used with it; it is offered the person's presets made for it, and a project put on it takes the first of them where it has no other |
| "Create Filament" (`CreateFilamentPresetDialog`), from "Create new" in the Filament manager ("Create a new filament preset") | PresetManagerDialog.cpp `create_filament`, preset_manager.js `pm_create` | **added** (setup pass, `ui/setup.js`) |
| "Basic Information": "Vendor" ("Select Vendor": the dialog's own list, Snapmaker first, the rest in natural order; or "Can't find vendor I want" and "Input Custom Vendor", 50 at most), "Type" ("Select Type": the types of every filament preset with an id, natural order), "Serial" (50 at most, "e.g. Basic, Matte, Silk, Marble") | CreatePresetsDialog.cpp l.742–918, `get_all_filament_presets` l.1472 | **added** (`create_filament_choices`; `FILAMENT_VENDORS` in `src/api/setup/lists.rs`). **differs**: the types are those of the vendors of the printers added and the person's, not of every vendor's |
| "Add Filament Preset under this filament", "Filament Preset": "Create Based on Current Filament" (a filament that stands alone, by its name up to " @", "_1" after a name met twice, Snapmaker's first; "Select Filament Preset"; then a box for each printer its presets are for, "We could create the filament presets for your following printer:") or "Copy Current Filament Preset " (a table: "Printer" without its nozzle, "Nozzle", "Filament Preset" of the type for that printer or "No compatible preset", "Remove", "+ Add row"; the first row on the printer and filament in use; "We would rename the presets as "Vendor Type Serial @printer you selected". …") | l.919–1060, l.1229–1300, l.1319–1767 | **added** (`create_filament_presets`): the same lists and table, from the printers shown and the filaments shown with a `filament_id` (the person's always) |
| "Create" checks, in its order: "Vendor is not selected, please reselect vendor.", "Custom vendor is not input, please input custom vendor.", ""Bambu" or "Generic" cannot be used as a Vendor for custom filaments.", "Filament type is not selected, please reselect type.", "Filament serial is not entered, please enter serial.", "There may be escape characters in the vendor or serial input of filament. …", "All inputs in the custom vendor or serial are spaces. …", "The vendor cannot be a number. Please re-enter.", "You have not selected a printer or preset yet. Please select at least one."; then "The Filament name %s you created already exists.\n… Do you want to continue?" (Yes / No) | `create_dialog_buttons` l.1060–1228 | **added** (`create_filament`; `continue_name` answers the question) |
| What it writes (`clone_presets_for_filament`): for each printer and preset chosen, the preset standing alone, named "<vendor> <type> <serial> @<printer>" ("PLA-AERO" written "PLA Aero"), its `filament_vendor`, `compatible_printers` and `filament_type` set, every one with the one `filament_id` of `get_filament_id` (of a filament of that name already, else "P" and the first seven of the name's MD5); "Some existing presets have failed to be created, as follows:\n … \nDo you want to rewrite it?" for a name taken; then "Filament Created Successfully", "Filament Created", "Please go to filament setting to edit your presets if you need. …" | l.1145–1227, Preset.cpp l.3101–3121 | **added**, checked in a test: the file read back key by key (header, the four set, the name and its id, every key one the reference writes for a filament), its id the MD5 rule's, and offered on the printer afterwards. **added** (remaining-setup pass): asked for each name taken in turn, Yes writing over it, No leaving it and making the others (`rewrite`, `skip`). **differs**: the reference adds the time of day to the MD5 where another filament has the id, a count here (repeatable); the person's user presets are always shown so no "Sync user presets" (there is no cloud) |
| Deleting a user printer preset (the delete button of the printer's settings, "Delete this preset"): never a system or default one; "Are you sure to delete the selected preset?"; "%d Filament Preset and %d Process Preset is attached to this printer. Those presets would be deleted if the printer is deleted."; "Presets inherited by other presets cannot be deleted!"; then the next preset by name is selected and the project goes to it | `Tab::delete_preset` Tab.cpp l.10030–10159, l.8978, l.9136–9155, l.9348–9370 | **added** (sixteenth pass, `preset_delete`): refused for a system preset and for one others inherit; "Are you sure to %1% the selected preset?" with "Used by:"; the projects on it go to the system printer it was made from. **added** (setup pass): a printer of one's own that stands alone (made by "Create Printer/Nozzle") asks "%d Filament Preset and %d Process Preset is attached to this printer. …" alone, as the reference does (`confirm_delete_third_party_printer` skips the usual question), and goes with them; the projects on it go to the printer a project with none is given. **differs**: what is "attached" is the person's filament and process presets whose `compatible_printers` name this printer and no other (what "Create Printer/Nozzle" and "Create Filament" make for it); the reference counts and deletes every preset compatible with it, the vendor's and the person's made for every printer included (errors, below). A preset attached that another of the person's is laid over refuses the delete with the reference's message, rather than leaving that one without its parent. Before this pass a project on a deleted printer of one's own stayed on it (its system printer was looked for after it was gone); it now goes to it |


## 9. Prepare: the 3D scene

Read from `GLCanvas3D.cpp/.hpp`, `Camera.cpp/.hpp`, `3DBed.cpp`, `2DBed.cpp`,
`PartPlate.cpp/.hpp`, `3DScene.cpp`, `Selection.cpp`, `KBShortcutsDialog.cpp`,
`MainFrame.cpp` (the View menu), `Preferences.cpp`, `libslic3r/Color.hpp` and
the shaders under `resources/shaders/140`. (`CameraPopup.cpp` is the printer's
live camera, not this one. There is no `CoordAxes.cpp` in this fork: the axes
are `Bed3D::Axes`.)

The scene is drawn on WebGL2 by the page's own code, `ui/gl/` (no library):
`math.js`, `camera.js`, `shaders.js`, `renderer.js`, `scene.js`, `stage.js`,
`controls.js`. Where the browser has no WebGL2 the stage says so and keeps
the view from above it had before ("The bed" in section 2). Colours are the
reference's own numbers; each is named in `scene.js` with where it is from.

### The camera

| C++ | Where | Here |
| --- | --- | --- |
| Looks at a target from a distance (1000 mm to start with); the zoom is pixels to a millimetre at the target, in perspective as in orthographic view: the perspective frustum is sized from the zoom, not from an angle | `Camera::apply_projection` l.246, `DefaultDistance` | **added** (`camera.js` `matrices`) |
| Near and far planes hug the scene: 10 mm of margin, at least 50 mm apart, the near plane no closer than 100 mm (the eye is moved back) | `calc_tight_frustrum_zs_around` l.474 | **added** |
| Zoom kept between a fifth of what fits the scene and 250 | `set_zoom` l.101, Camera.hpp l.168 | **added** |
| A step of zoom is a tenth: `zoom / (1 - step * 0.1)`, at most four steps at once | Camera.hpp l.86 `update_zoom` | **added** |
| "Use Perspective View" / "Use Orthogonal View" (`use_perspective_camera`, on), "Auto Perspective" ("Automatically switch between orthographic and perspective when changing from top/bottom/side views.", off) | MainFrame.cpp l.3779–3878, `Camera::auto_type` l.66 | **added**: the three, in the stage's "View" menu, kept by the page |
| Views: "iso" (from the front right, 45° up), "top" (up is +Y), "bottom" (up is -Y), "front", "rear", "left", "right" (up is +Z), "topfront" and "plate" (from the front, 45° up) | `Camera::select_view` l.112, `set_default_orientation` l.750 | **added** |
| The window starts at "topfront" with the bed in sight | MainFrame.cpp l.1391 | **added**: when a project is first shown, and when its bed is another size |
| Orbit keeps +Z up and stops straight above and straight below (zenit -90° to 90°) | `rotate_on_sphere_with_target` l.394 | **added** |
| "Use free camera" (a trackball), a 3Dconnexion mouse | `rotate_local_around_target` l.452, `Mouse3DController` | **not yet**: no preferences dialog; no device support in a page |
| Fit: a box fills the view with a margin of 1.25 (objects, a plate) or 2 (the bed) | `calc_zoom_to_bounding_box_factor` l.515, GLCanvas3D.cpp l.1780 | **added** |
| One camera for Prepare and Preview; going from one to the other keeps the view | Plater.cpp l.18251 | **added**: one camera for each project, shared by its two tabs. Before: a view from above for each tab |

### The mouse

| C++ | Where | Here |
| --- | --- | --- |
| Left button dragged: "Rotate View", 0.8° a pixel, about the middle of what is selected, else of the objects on the plate shown, else of the plate; with Ctrl or Cmd about the point of the bed in the middle of the view | `on_mouse` l.6642–6716, `TRACKBALLSIZE` | **added**. A drag that starts on an object moves the object, as in the C++ (section 13) |
| Right or middle button dragged: "Pan View" | l.6718–6747 | **added**. **differs**: what is under the pointer on the plane through the target stays under it. The C++ measures the move on the near plane, so in perspective the scene lags the pointer (listed with the errors found) |
| Mouse wheel: "Zoom View"; "Zoom to mouse position" (off), "Reverse mouse zoom" (off) | `on_mouse_wheel` l.6007 | **added**, both in the "View" menu, and (twentieth pass) both Preferences' settings, kept with them (section 18): off unless set, as the reference |
| "Orbit speed multiplier", "Swap pan and rotate mouse buttons", "Camera style": "Touchpad" (Alt to turn, Shift to move) | Preferences.cpp l.1998–2029 | **not yet**: no preferences |
| Pinch to zoom, two fingers to move and to turn | l.6136–6169 | **added**: the pinch (a browser sends it as a wheel). **not yet**: the other two |
| A click on an object selects it; Ctrl adds it to the selection or takes it away; a click on nothing lets go of everything (not with Shift held); a right click selects | l.6423–6551, l.6749–6858 | **added** |
| A click on a plate selects the plate and lets go of the objects | Plater.cpp l.30481 | **added** |
| Alt: "Select a part"; Shift: "Select objects by rectangle"; a double click opens the object's settings; the right button's menus | l.6423–6551, l.6871 | **added**: Alt with a click selects the part under the pointer, Alt with Shift adds it to the parts of that copy selected or takes it away, and Alt with a drag moves the part within its object (section 13, "Parts"); the right button's menu on an object, on the parts selected and on a plate. Shift with a drag draws the rectangle: what is seen in it is selected, with Ctrl or Cmd beside what was (`Scene.pickWithin`); not while a tool that has Shift itself is open. **differs**: Shift with a click adds to what is selected, as Ctrl does. **not yet**: object settings |
| Dragging an object moves it on the bed | l.6553–6608 | **added** (section 13) |
| Hovering changes no colour (the hover colours are commented out) | 3DScene.cpp l.362 | the same |
| With a painting tool open, the buttons paint on the object (the left, the right, Shift with the left to erase), Ctrl with a button turns or moves the view, off the object the buttons turn and move the view; no object is dragged; the wheel with Ctrl sizes the brush, with Alt moves the section view | `GLGizmoPainterBase::on_mouse`, `gizmo_event` | **added** (section 13, "The painting tools") |
| What is under the pointer is found by casting a ray at the meshes | `_picking_pass` l.9819, `SceneRaycaster` | **differs**: the one pixel under the pointer is drawn with every object and plate in a colour of its own, and read back (`renderer.js` `pick`) |

### Keys

| C++ | Here |
| --- | --- |
| Ctrl+0 "Camera view - Default" (the plate view with the bed in sight), Ctrl+1 "Top", Ctrl+2 "Bottom", Ctrl+3 "Front", Ctrl+4 "Behind", Ctrl+5 "Left side", Ctrl+6 "Right side", Ctrl+7 the plate from the front and above | **added** (and Cmd with them; a browser keeps Cmd+digit for its own tabs), and as "Default View", "Top", "Bottom", "Front", "Rear", "Left", "Right" in the "View" menu |
| Z "Fit in all view": the plate view, with what is selected in sight, else the bed | **added** ("Fit part" [Z] before, in the view from above) |
| I "Zoom in", O "Zoom out" | **added** |
| Esc "Deselect all" | **added** |
| Ctrl+A "Select all objects" | **added**: those on the plate shown |
| Ctrl+E "Show Labels" | **added**: the names of the objects on the plate shown |
| Tab "Switch between Prepare/Preview" | **had** |
| Arrows, PgUp / PgDn, Del, Ctrl+C / V / X / Z / Y / D / K, 1–9, A, Q, the gizmo keys, "?" | **added**: the arrows, Del, Ctrl+C / V / Z / Y / K, A, and M, R, S, F, C of the gizmo keys (section 13); PgUp / PgDn (turning what is selected by 45°), 1–9, Q; Ctrl+X and Ctrl+D by the "Edit" menu |

### The bed

| C++ | Where | Here |
| --- | --- | --- |
| The vendor's model of the bed (an STL named by `bed_model` in the printer model's own file, beside the vendor's presets), its middle at the middle of the printable area, 0.45 mm under the ground, lit, in (0.3255, 0.337, 0.337), dark (0.255, 0.255, 0.283) | `Bed3D::render_model` l.650, `update_model_offset` l.615, `libslic3r/Preset.cpp` l.5017 | **added**: `scene` names it, `bed_model` gives the mesh |
| Without a model: the bed's shape, flat, a shade darker (×0.8), 0.04 mm under the ground | `render_default` l.709 | **added** |
| The vendor's picture of the bed (`bed_texture`, an SVG or a PNG) over the plate shown, at most 2048 pixels a side | `PartPlate::render_logo` l.738 | **added**: `bed_texture` gives the file as it is; the browser draws it |
| For a Bambu printer: the bed type's own pictures and the calibration lines | l.800–850 | **not yet** |
| A custom model or picture set in the printer's settings (`bed_custom_model`, `bed_custom_texture`) | Plater.cpp l.29302–29322, 3DBed.cpp `set_shape` l.282 | **added** (setup pass): the printer's own model and picture come before the vendor's (`bed_files` in `src/api/scene.rs`; `scene` names them, `bed_model` and `bed_texture` hand them over); a file not there, or not an STL / PNG / SVG, is passed over. They are set by "Create Printer/Nozzle" (section 8); the printer's pages do not set them yet |
| Axes from the origin: X (255, 60, 91), Y (100, 200, 24), Z (47, 136, 233), a tenth of the build volume's greatest side long, unlit | `Bed3D::Axes::render` l.208 | **added** |
| From under the bed nothing of it is drawn but the grid, in (0.8, 0.8, 0.8, 0.4) | `render_internal` l.375, `render_grid` | **added** |

### Plates

| C++ | Where | Here |
| --- | --- | --- |
| The plates stand in a grid ⌈√n⌉ wide, a fifth of a bed apart, rows towards -Y | `compute_colum_count`, `compute_shape_position` l.3910, `LOGICAL_PART_PLATE_GAP` | **added**: `scene` gives each plate's origin for the bed of the printer chosen (`edge_engine::plate_position`); an object goes with its plate when the printer is another |
| Every plate that is not the one shown is filled (0.82, dark (0.384, 0.384, 0.412)); the one shown is the bed itself | `render_background` l.656 | **added** |
| A grid from the plate's origin: every 10 mm (20, 50 or 100 on a bed 600, 1200 or 6000 mm across), every fifth line bold, and the bed's outline; (0.89), dark (0.431, 0.431, 0.463); the plate shown (0.5294, 0.5451, 0.5333), dark (0.298, 0.298, 0.3333) | `calc_gridlines` l.476, `render_grid` l.995, 2DBed.cpp l.27 | **added**; the bold lines are two pixels wide, drawn as quads (WebGL has no wide lines) |
| The plate's number, "01" to "36", at its bottom right, and its name ("Untitled" without one) at its top left, in (242, 117, 78) | `calc_vertex_for_number` l.545, `generate_plate_name_texture` l.2264 | **added** |
| Icons beside each plate: "Remove current plate (if not last one)", "Auto orient objects on current plate", "Arrange objects on current plate", "Lock current plate", "Customize current plate", "Move plate to the front", "Print history", "Edit current plate name" | `render_icons` l.1154 | **added** (tenth pass): a column of the page's own tools at the far right corner of the plate shown, with these tooltips ("Unlock current plate" on a locked one; a dot of the accent on "Customize current plate" when the plate sets anything, as the reference draws its changed icon). **differs**: beside the plate shown only, not every plate; HTML over the scene, placed as the scene is drawn and hidden while the corner is out of sight. "Auto orient objects on current plate" since the auto orient pass; "Print history" since the print history pass, green and with the reference's longer tooltip once the plate was sent to a printer. Drawn with the scene, so a tool's panel lies over them where the window is narrow |
| Height limits for printing by object, the areas a printer keeps clear, the stripes of a two-nozzle bed | l.858, l.968, `calc_height_limit` | **added**: the areas kept clear (`bed_exclude_area`, the preset's or as typed over it) in cream on the plate shown and grey on the others, and the strips one nozzle alone reaches, shaded and hatched with "Left nozzle only area" and "Right nozzle only area" along them (`edge_engine::bed_marks`; the names, a picture there, in English). With the plate shown printed by object, posts and rails round it at the height of the rods and of the lid, also for a plate whose prime tower has "No sparse layers"; while a copy is moved, turned or sized, the outline each copy on the plate needs to itself, and a sheet across those that stand too tall, at the height they may have (`clearances`, `ui/clearances.js`, `edge_engine::Clearances`). Which are too tall is said by the rule the plate is sliced by; the reference goes by the order of the object list there, which is not the one it prints in. A round bed has four posts, not one at each of its corners. A raft and a copy's own prime tower count in it, which the reference leaves to its check before slicing, and with "No sparse layers" the outlines of the copies, the rings round the prime tower and the height limits are shown alike (`update_compacted_wipe_tower_clearance`): the slice's own rule gives them all (`Model::room`, `Model::clearances`; a test slices seventy plates and holds what is refused to what was shown). With nothing dragged, what the plate would be refused for stays marked, the copies too close filled, as after the reference's `validate`, and its words stand over the stage |

### Objects

| C++ | Where | Here |
| --- | --- | --- |
| An object is shaded triangle by triangle (each face its own normal) by two lights fixed to the camera: ambient 0.3, top light 0.48, front light 0.18, a little gloss | `resources/shaders/140/gouraud.vs`, `gouraud.fs` | **added** (`shaders.js` `mesh`) |
| Its colour is its filament's (`filament_colour`); black is lifted to (0.2, 0.2, 0.2) so that it can be shaded | `update_colors_by_extruder` l.1442, `adjust_color_for_rendering` l.143 | **added**. A filament the project has no colour for takes one of the C++ object colours in turn (`GLVolume::MODEL_COLOR`) |
| Colours painted on an object show on it | `GLVolume::simple_render` l.570 | **added**: `scene_mesh` gives the triangles as the paint cuts them, each with its filament |
| Negative parts (0.3, 0.3, 0.3, 0.4), modifiers (1, 1, 0, 0.6), support blockers (1, 0.3, 0.3, 0.4) and enforcers (0.3, 0.3, 1, 0.4), seen through | 3DScene.cpp l.217–220 | **added** |
| A copy that is not to be printed: (0, 0, 0, 0.5) | `UNPRINTABLE_COLOR` | **added** |
| What reaches out of the plate's print volume is a third darker | gouraud.fs l.199, 3DScene.cpp `check_outside_state` | **added** for a bed's box and for a round bed, also while a part is moved. Only a copy partly over an edge or too high is shaded, not one wholly beside its plate, nor a modifier; while a copy is dragged the session says which it is (`clearances`, its `stands`), by the rule it is held to once let go (`Model::stands_at`), and the words of section 13's row on the plate's edge come and go with it, where the reference's wait for the drop. A model with no project round it is judged too, which the slice alone did. A plate with something over a round bed's edge, or over a cut corner, is held back as one over the edge of the box is (`Model::over_the_curve`); the reference leaves out what stands wholly beside a round bed but inside the box round it, and slices the rest. **not yet**: the darker shade beyond a cut corner (nor in the reference), a round bed in the small pictures of the plates, and arranging inside one (Arrange.cpp `call_with_bed`): it fills the box round the bed |
| The background turns (0.753, 0.192, 0.039) while an object is off its plate | GLCanvas3D.cpp l.10727 | **not yet** |
| What is selected: an outline and a faint grey over it, and the corners of its box (a fifth of each edge, white); "glow" (the default) or "thin" (`selection_highlight_style`) | GLCanvas3D.cpp l.2060–2740, `resources/shaders/140/selection_composite.fs`, Selection.cpp l.2779 | **added**: the "thin" style and the corners. **not yet**: the glow, and the lighter colours of a painted object that is selected |
| A mirrored copy is drawn inside out | 3DScene.cpp `is_left_handed` | **added** |
| "Show Labels" (Ctrl+E): each object's name over it, a thicker border when selected | GLCanvas3D.cpp l.1120 | **added**, as the page's own text. **differs**: placed by the object's top as it is seen. The C++ placed a label without dividing by depth, so it drifted (listed with the errors found); it divides since aceRage/EdgeSlicer#954. **not yet**: "Sequence#" |
| "Show 3D Navigator": a cube that turns with the camera, "Front", "Back", "Top", "Bottom", "Left", "Right"; a click on a face goes to that view | `_render_3d_navigator` l.8189 (ImGuizmo) | **added**: a cube of the page's own with the six faces. **not yet**: its edges and corners, the axes' letters |
| A round "Fit in all view" button beside it | l.8300 | **added** |
| "View options": "X-Ray", "Realistic View", "Center of Mass"; wireframe; ambient occlusion and FXAA; shadows | l.8300–8445 | **added** (section 3; "X-Ray" in section 17), but for the wireframe and FXAA, **not yet** |
| Contours where an object sinks under the bed: a white band of 0.5 mm on the bed round what is printed of it, drawn over everything while it is dragged | 3DScene.cpp `SinkingContours` l.156 | **added** (`scene.js` `drawSunk`), worked out in the page as the object goes down. **differs**: round each part's own triangles, so parts of one mesh that run into each other show their lines inside too |

## 10. Preview: the 3D view

Read from `GCodeViewer.cpp/.hpp`, `LibVGCode/LibVGCodeWrapper.cpp`,
`libvgcode/` (all of it), `GUI_Preview.cpp`, `IMSlider.cpp`,
`libslic3r/GCode/GCodeProcessor.cpp` and the preview parts of
`GLCanvas3D.cpp`. Drawn by `ui/gl/toolpath.js` with the `segments` and
`options` shaders of `shaders.js`.

### Where the moves come from

| C++ | Where | Here |
| --- | --- | --- |
| The preview is the G-code read back: the processor turns the file just written into moves, each with what it is, its feature, width, height, speed, fan, temperature, filament and layer | `GCodeProcessor::process_G1` l.2900–3300, `Preview::load_print_as_fff` | **added**: `edge_engine::read_toolpath` reads the same comments (`;TYPE:`, `;WIDTH:`, `;HEIGHT:`, `;LAYER_CHANGE`, `;Z:`, `;WIPE_START`, `;WIPE_END`) and tells moves apart the same way. Before: the sliced lines of one layer, with nothing between them |
| A print that could not be written has no preview | — | **differs**: its sliced lines are shown all the same (`toolpath` says `source: "lines"`), without moves, marks, speeds or order; the reason there is no G-code is under "About this print" |
| A layer is the moves from its first line to the next layer's first line | `libvgcode/src/Layers.cpp` | **added** |
| A seam is where an outer wall's loop ends within 0.25 mm of where it began | GCodeProcessor.cpp l.3256 | **added**. Like the C++, a loop that starts as an overhang wall gets none |
| Arcs (G2, G3) | `process_G2_G3` | **added**: cut into half-millimetre moves. The engine writes none; a printer's start G-code may |
| Times, real speeds, acceleration and jerk of each move; pressure advance | the time estimator | **added**: `edge_time::estimate_speeds` tells how fast each planned move starts, gets and ends (Klipper's own planner for a Klipper printer), `edge_engine::pace` puts that to the moves read back, with the jerk (with a junction deviation what that comes to) and the pressure advance in force (`M900`, `M572`, `SET_PRESSURE_ADVANCE`), and adds the times up by feature and by kind; a wait counts with the move after it. The slice itself plans as before: only the preview asks |

### How a line is drawn

| C++ | Where | Here |
| --- | --- | --- |
| Each move is a box with a rhombus for a cross-section, as wide and as high as the line laid; only the half facing the viewer is built (8 vertices, 8 triangles), one instance a move | `libvgcode/src/SegmentTemplate.cpp`, `Shaders.hpp` | **added**, the shader ported |
| A line's middle is half its height under the nozzle | ViewerImpl.cpp l.1253 | **added** |
| Each end has a tip: pointed where the path ends, turned to fill the outside of a bend where it goes on | Shaders.hpp `POINTY_CAPS` | **added**: the turn at each move is worked out by the engine and sent with it |
| Lit vertex by vertex: ambient 0.2, emission 0.15, top light 0.48, front light 0.12, gloss 0.15 | Shaders.hpp l.15–26 | **added**. The C++ has other numbers for OpenGL ES (ShadersES.hpp); the desktop ones are used |
| Moves kept in textures and looked up by number; a move's colour worked out on the processor and uploaded again when the view changes | ViewerImpl.cpp l.1246–1576 | **differs**: one buffer of 32 bytes a move, bound twice a move apart; the shader works the colour out, so changing the view, the range or what is shown uploads nothing |
| Travels and wipes are thin boxes, 0.1 mm | `DEFAULT_TRAVELS_RADIUS_MM`, `DEFAULT_WIPES_RADIUS_MM` | **added** |
| Marks (retractions, seams, tool changes) are two cones base to base, the line's width and height times 1.5 (0.75 on a Mac) | `OptionTemplate.cpp`, Shaders.hpp l.480 | **added**, the factor by platform as the C++ has it |
| Looking down, the last moves are drawn first | ViewerImpl.cpp l.2398 `reverse_order` | **not yet**: a saving, not a look |

### View types and colours

| C++ | Where | Here |
| --- | --- | --- |
| "Line Type": each feature its colour (inner wall (255, 230, 77), outer wall (255, 125, 56) and so on) | ViewerImpl.cpp l.302 `DEFAULT_EXTRUSION_ROLES_COLORS` | **had** in 2D; **added** in 3D, with "Custom" (94, 209, 148) for the lines of the printer's own start G-code |
| "Filament": each filament its colour | `ColorPrint` | **had** in 2D; **added** in 3D. A travel is its filament's colour, as in the C++ |
| "Layer Height", "Line Width": over the eleven range colours, least (11, 44, 122) to most (148, 38, 22), mixed between two and cut to whole numbers | `include/ColorRange.hpp`, `ColorRange::get_color_at` | **had** in 2D; **added** in 3D, the mixing ported |
| "Speed" ("Speed (mm/s)"), "Flow" ("Volumetric flow rate (mm³/s)"), "Fan Speed" ("Fan speed (%)"), "Temperature" ("Temperature (℃)") | GCodeViewer.cpp l.4362 | **added**, for a print read back from its G-code. Flow is the speed times what a line of that width and height takes |
| A range runs over the lines whose feature is shown (not the printer's own lines for height and width), values rounded to two digits; hiding a feature narrows it | `update_color_ranges` l.2261, `round_to_bin` | **added**, worked out by the page from the moves it holds |
| A range's legend: eleven values, greatest first (one or two when there are no more), to 2 decimals (0 for speed, fan and temperature) | `append_range` l.3948, `ColorRange::get_values` | **added**. Before: six values |
| "Acceleration" ("Acceleration (mm/s²)"): the acceleration set when the move is made, of travel, of retractions or of all else, held to the printer's most for such moves; not what the axes make of it. Travel and wipes take the range's colours too | l.1315, l.4564, GCodeProcessor.cpp l.5979 `store_move_vertex`, ViewerImpl.cpp l.1985 | **added** (`edge_time::accelerations`; `toolpath`'s `pace`). Where the printer's firmware is not known there is none of these three views |
| "Layer Time", "Layer Time (log)": the colour of the time each layer takes, without the start G-code; the second in even steps of the logarithm. Under the legend "Spread:", "Within 2 s of median:", "Layers counted:" | l.1321, l.4063 `append_layer_time_spread`, Layers.cpp `get_layer_print_time`, ColorRange.cpp | **added**: the time planned as the print's total is ("Total time:"), so on a Klipper printer as Klipper plans it, where the reference's own estimate is shorter. **differs**: a layer that takes no time is left out of the logarithm's range (the reference takes the logarithm of nothing and paints everything one colour). **not yet**: the figures of "Consistent layer time" |
| "Actual Speed", "Jerk", "Actual Flow", "Pressure Advance" | l.1280 | **added**. **better**: the C++ cuts a move in up to three where it speeds up and slows down and blends the colours between; here the move stays one and each point of it has the colour of its own speed. How the moves are made is asked for when one of these views is first shown (16 bytes a move); until it has come the lines have the colours of their types |
| Travel (56, 72, 155), wipe (255, 255, 0), retraction (205, 34, 214), unretraction (73, 173, 207), seam (230, 230, 230), tool change (193, 190, 99) | ViewerImpl.cpp l.329 `DEFAULT_OPTIONS_COLORS` | **added** |
| Lower layers greyed or dimmed ("Dim lower layers in the G-code preview") | `set_layer_colors` l.1609 | **added** (off until asked for): the layers a thumb has been moved to keep their colours, the others are as bright as "Dimmed layer brightness" says; with both thumbs at the ends nothing is dark. In the C++ the option does nothing: it hangs on a mode (`seq_top_layer_only`) nothing there turns on. **not built**: the greying of that mode |

### The legend

| C++ | Where | Here |
| --- | --- | --- |
| "Line Type" rows for the features in the print, in the order of their numbers; a click hides or shows | l.4312 | **had**; now from the moves, so "Custom" and "Overhang wall" are there when the print has them |
| Rows "Travel", "Wipe", "Retract", "Unretract", "Seams", "Filament changes" for what the print has, each to show or hide; only seams shown to start with | `append_option_item` l.4497, `libvgcode/src/Settings.hpp` | **added**, under "Options" in the Line Type and Filament views; "Travel" alone in the Speed view, as in the C++. What is shown is kept with the project (`view.shown`) |
| "Time", "%", "Usage" for each row | l.4578 | **added** in "Line Type": time and its share of the whole, metres and grams of a feature (in and oz with imperial units), the way of travels and wipes, the filament drawn back and given back, and how many there are; the time columns only where the firmware is known |
| "Supported overhangs" (235, 41, 41), "Unsupported overhangs" (255, 217, 0), under the features of "Line Type", with a tooltip each: what of each layer hangs over, held up by supports or by nothing, tinted just over its lines; the layer the upper thumb is on at 60 and 70 %, those shown under it at 22 %. In no other view, off until turned on, and remembered (`preview_show_supported_overhangs`, `preview_show_unsupported_overhangs`) | l.4802, l.3196 `load_support_overhang_overlay`, l.3274 `render_support_overhang_overlay`, SupportOverhangHighlight.cpp | **added** (`toolpath_overhangs`, asked for when first shown; `Overhangs` in `toolpath.js`), remembered by the page. **better**: object by object an area lies on its own copy's layer, where the C++ takes any layer of the same height. Without WebGL2 there are no such rows |
| The "Filament" view lists each filament's use; it has no eyes | l.4741 | **differs**: each filament can be hidden or shown (**had**) |

### The sliders and what they show

| C++ | Where | Here |
| --- | --- | --- |
| The layers slider: upright at the right, two thumbs that bound the layers shown, so the layers below the upper thumb stay in sight; each thumb's layer number over its height beside it | IMSlider.cpp l.890–1230, `get_label` l.1756 | **added** (`controls.js` `LayerSlider`). Before: one thumb, one layer |
| A click takes up the nearer thumb; Up / Down move the one taken up (the upper to start with), five with Shift or Ctrl; the wheel over the slider likewise | GLCanvas3D.cpp l.5865, IMSlider.cpp l.1636 | **added** |
| "On/Off one layer mode of the vertical slider" [L], and its button | GUI_Preview.cpp l.538, IMSlider.cpp l.1286 | **added**. Leaving it shows every layer up to the thumb; the C++ goes back to the whole print |
| "Jump to Layer" [Shift+G] | `render_add_menu` l.1512 | **had**; moves the thumb taken up |
| The moves slider: along the bottom, how far through the layers shown the print has got; Left / Right step it (five with Shift or Ctrl), Home / End go to its ends; moving a layer thumb puts it back at the end | `update_moves_slider` l.2331, GLCanvas3D.cpp l.5865 | **added** (`MoveSlider`), one thumb, counted in moves. **not yet**: its lower thumb; one stop for each line of G-code (the C++ merges an arc's moves) |
| At the ends, Left / Right go on into the next layer | GLCanvas3D.cpp l.6167 | **added**: Right at the last move shown goes on with the first of the layer above; Left at the first one, with one layer shown, goes to the end of the layer below. **better**: with several layers shown the C++ jumps back to the first move of them all on Right, and takes a layer off the top on Left |
| The nozzle while the print is stopped part of the way: the printer's own hotend model, else an arrow, white and half seen through, its tip half a millimetre over the move | GCodeViewer.cpp l.298–341 | **added**: the arrow. **not yet**: a vendor's hotend model |
| The position window: "X", "Y", "Z" in the axes' colours, "Speed: " and what the view shows ("Height: ", "Width: ", "Flow: ", "Fan: ", "Temperature: ", "Tool: "); unfolded, a table of everything about the move | l.393–791 | **added**: the two lines. **not yet**: the table |
| The objects under the print, seen through (0.2), in their filaments' colours | `load_shells` l.2752, `render_shells` l.3269 | **added**. Until a plate is sliced they are all that is shown of it |
| Only the plate shown is drawn, where it stands among the others; the axes move to it | GLCanvas3D.cpp l.3854, 3DBed.cpp `set_axes_mode` | **added**. **differs**: the camera goes with the plate, so going to another plate in Preview shows it where the last one was |
| The G-code window [C]; ticks on the layers slider (pause, custom G-code, template, filament change) | l.877, IMSlider.cpp l.1512 | **added** (section 3) |
| "Compare slices (A/B)" | IMSlider.cpp l.1368 | **added** (section 3) |

## 11. How meshes and moves reach the page

They are too large for JSON. `Session::call_bytes` answers four calls in
bytes, little-endian, in layouts written out byte for byte in
`src/api/scene.rs`; the window carries them as a raw Tauri response
(`call_bytes` in `main.rs`) and `--serve` under `/bytes/<name>`.

- **An object's mesh is sent once**, in the object's own coordinates
  (`scene_mesh`: vertices, triangles by index, a mark for each triangle when
  they differ). Its copies are sixteen numbers each in `scene`. A mesh is
  kept by the page under the project's `key` and the mesh's own number
  (`objects[].mesh`), which stays the same whatever is done to the object's
  copies, so a printer change, a plate change, coming back to a project, or
  an edit that moves, clones or takes away copies sends no mesh again. An
  object given another filament has another mesh, its colours being part of
  it; a clone has its original's. The page gives each
  triangle its own three vertices with the face's normal (16 bytes a vertex)
  and hands them to the graphics card object by object, the plate shown first,
  drawing as each arrives.
- **Moves are sent a stretch at a time** (`toolpath_moves`, at most 262144
  moves, 8 MB), 32 bytes a move, and go to the graphics card as they are: the
  page reads none of them number by number. `toolpath.run` says which slice
  they are of. The moves of the last three plates looked at stay on the card.
- **The G-code window holds no file.** Each move's line of the G-code is
  read with the moves, once a slice (`Toolpath::lines`), and the session
  keeps where each line of the file ends; the page asks for the moves'
  lines once a print, a stretch at a time (`toolpath_lines`, 4 bytes a
  move: 0.7 MB for the 180 473 moves of `mcbrim_test.3mf`'s plate 1, in
  about 50 ms), and only when the window is on. The text comes as JSON in
  blocks of 256 lines (`gcode_lines`, about 20 ms each through `--serve`
  with a debug build) as they come into sight: two blocks at most on
  their way at once, so a slider dragged fast asks only for what is then
  in sight, the next block asked for while it is quiet, the last 48
  blocks kept. The window's rows are made once and filled again; drawing
  the window with the scene, for a move anywhere on that plate, took
  1.3 ms (median of 300, 4.9 ms at most) in the app's browser pane.
- **Nothing is rebuilt to change what is seen**: the layers shown and the
  moves slider are a range of moves; the view type, the colour range and what
  is hidden are numbers given to the shader.
- **Paint is the session's.** While a painting tool is open the session
  holds a selector for each printed part (`edge_mesh::selector`, the
  reference's `TriangleSelector`) and a tree of boxes round its triangles
  (`edge_mesh::raycast`). The page sends the lines of sight under the
  pointer (`paint_event`, a pixel apart along a drag) and gets back, in
  bytes, the painted pieces of the blocks of 1024 triangles whose paint
  changed, which replace what it drew for those blocks; the object's own
  triangles come once (`paint_mesh`). The alternative was the selector in
  the page: the same port in JavaScript, a second tree of boxes built in
  the page from the mesh it already has, and the codes sent to the
  session to be saved. It was not taken, by what was measured: the work
  per event is small enough that the round trip is the cost, and the
  codes stay where they are saved. See the table below.
- **Not built**: coarser meshes for far-away objects. The largest project
  tried (1.36 million triangles) draws in about a millisecond.

Measured on the Mac mini (Apple M5 Pro, the app's browser pane, WebGL2 on
Metal through ANGLE, a 1062 × 860 stage, 60 Hz), through `--serve`, debug
build of the app with the engine optimised:

| | 20 mm cube (STL) | `3DBenchy.3mf` | `mcbrim_test.3mf`, three plates |
| --- | --- | --- | --- |
| Triangles, objects | 12, 1 | 225 154, 1 | 1 360 736, 16 |
| `scene` (JSON) | 0.5 kB | 0.5 kB | 6.2 kB |
| Meshes sent | 264 B | 4.06 MB | 46.3 MB |
| First object on screen after the project is shown | 6 ms | 0.2 s | 0.1 s (0.6 s the first time, the file being read) |
| All objects on screen | 7 ms | 0.2 s | 0.6 s (1.0 s the first time) |
| Meshes sent on coming back to the project | none | none | none |
| Moves of the plate sliced | 7 928 | 131 686 | 210 106 (plate 1) |
| Moves sent | 0.25 MB | 4.21 MB | 6.72 MB |
| On screen after `toolpath` is asked for | 10 ms | 0.09 s | 0.02–0.18 s |
| Frame while turning, Prepare / Preview | 16.7 ms (the screen's own) | 16.7 ms | 16.7 ms; drawn 16 times a frame, 19.8 ms / 16.7 ms: about 1.2 ms a draw in Prepare, under 1 ms in Preview |

Painting the figurine (`jolteon_cmp.3mf`: one object of five parts,
1 411 438 triangles; the largest part 696 152), the same machine. In the
engine, release build (`EDGE_PAINT_BENCH=… cargo test --release -p
edge-engine --test paint -- --ignored`), on the largest part: its
neighbours and normals 30 ms, its tree of boxes 96 ms, a selector 5 ms;
a line of sight 1 µs (400 cast); a dragged stroke's step (a capsule
between two hits) 0.15 ms on average and 1.0 ms at most with a 1 mm
brush, 0.66 ms and 1.8 ms with a 5 mm one; writing the part's codes
0.7 ms; a smart fill 6 ms and putting it on 1.2 ms. Through the page
(`--serve`, the app's own crate in a debug build, the engine optimised):

| | Figurine |
| --- | --- |
| Opening "Color Painting" (`paint_open`: five selectors and trees) | 0.60 s |
| The object's own triangles (`paint_mesh`) | 67.7 MB, 0.95 s; the tool is open 2.1 s after the key |
| A step of a stroke, three lines of sight (`paint_event` `paint`): in the session / round trip | 5–6 ms / 6–8 ms (20 steps); 6 to 10 blocks of 1024 triangles sent again |
| The button let go (`commit`: the codes written into the model, a step of the history, the scene answered) | 0.16 s, after the stroke |

A step takes less than a frame of the screen, so a stroke follows the
pointer; pointer moves that come while one is on its way go together in the
next (a line of sight a pixel apart from where the last ended).

## 12. The process pages: the options, and what the engine does with them

### Where the pages come from

`tools/make_settings_pages.py` reads three things and runs nothing (the
process's pages here; the filament's and the printer's in section 14):

- `TabPrint::build` (Tab.cpp l.3441–4032) for the pages, the groups and the
  lines in order: `add_options_page`, `new_optgroup`,
  `append_single_option_line("key")`, an `Option` shaped before it is
  appended (`is_code`, `multiline`, `full_width`, `height`), and a `Line` of
  several options with its own label and tooltip. Commented-out lines are not
  read. A group that holds only a widget of the C++'s own (the support sets)
  has no options and is left out.
- `PrintConfigDef` (PrintConfig.cpp) for each option: `label`, `full_label`,
  `tooltip`, `sidetext`, `min`, `max`, `max_literal`, `mode` (simple unless
  set), `enum_values` and `enum_labels` (pushed, inserted at the head, or
  copied from another option), `gui_type` (a list that takes a typed value),
  `ratio_over`, `multiline`, `readonly`.
- `crates/edge-config/src/reference_defaults.txt` for the defaults, which is
  the reference's own account of them.

`--check` fails when the file is not what the source gives. The session
includes the file (`src/api/settings.rs`), hands it to the page
(`process_pages`) and checks values against it (`process_set`), so the page
and the session cannot disagree about a limit or a list.

| Page | Groups | Options | Simple | Advanced | Developer |
| --- | --- | --- | --- | --- | --- |
| Quality | Layer height, Line width, Seam, Precision, Ironing, Z contouring, Wall generator, Walls and surfaces, Bridging, Overhangs | 104 | 6 | 97 | 1 |
| Strength | Walls, Top/bottom shells, Hollowing, Infill, Advanced | 73 | 17 | 56 | 0 |
| Speed | Initial layer speed, Other layers speed, Overhang speed, Layer time control, Travel speed, Acceleration, Junction Deviation, Jerk(XY), Advanced | 64 | 0 | 64 | 0 |
| Support | Support, Raft, Support filament, Support ironing, Over-support surfaces, Advanced, Tree supports, Side stabilizers | 78 | 11 | 67 | 0 |
| Multimaterial | Prime tower, Filament for Features, Ooze prevention, Flush options, Advanced, Color Mixing (Experimental) | 63 | 6 | 54 | 3 |
| Others | Skirt, Brim, Special mode, Fuzzy Skin, G-code output, Change extrusion role G-code, Post-processing Scripts, Notes | 51 | 14 | 36 | 1 |

What is set on these pages is the project's own over its preset; since
the sixteenth pass it is also what the reference calls the "dirty" preset:
"* " before the preset in its list, listed by "Transfer or discard
changes" when another preset is picked, and written into a preset of one's
own by "Save current Process" (section 2, "Sidebar: Process"; section 8,
"User presets"). The values a preset of one's own shows are its own laid
over the system preset it is made from.

### What the engine does with an option

The page keeps no list of followed settings. `edge_engine::followed` answers
for the settings as they stand: it slices a 12 mm block with exactly what a
model would be sliced with (the presets, what is set over them, a project's
own settings under both), writes its G-code, and says

- which settings were asked for by name on the way (`edge_config::Reads`,
  which `Settings` notes into; going through all of them, as the settings
  block at the end of a G-code file does, asks for none);
- the notes the stages gave (`Sliced::gaps`: the same sentences "About this
  print" shows);
- why the slice stopped, if it did.

An option is then one of three things, shown beside its label:

| The engine's answer | Shown as |
| --- | --- |
| Read, no note about it | nothing: it is followed |
| A note that starts with its name | a dot; the tooltip starts "Followed with a note:" and gives the engine's sentence |
| Not read | a ring, and the label a shade quieter; the tooltip says the engine does not read it with the settings as they are, so changing it changes nothing in the print |

What the engine answers for the Snapmaker U1's "0.20mm Standard" process as
it is (the 12 mm block, one filament), page by page. "Unread and in sight"
are the options a ring is drawn beside: unread, and neither hidden nor
greyed out by the rules. "Unread either way" are those still unread with
supports, a raft, ironing, fuzzy skin, a brim, a prime tower, a scarf seam,
Arachne walls, gyroid fill and the rest of the switches turned on: the ones
no stage reads at all.

| Page | Options | Read | Read, with a note | Unread | Unread and in sight | Unread either way |
| --- | --- | --- | --- | --- | --- | --- |
| Quality | 104 | 84 | 0 | 20 | 1 | 6 |
| Strength | 73 | 33 | 0 | 40 | 13 | 37 |
| Speed | 64 | 33 | 0 | 31 | 10 | 31 |
| Support | 78 | 25 | 0 | 53 | 2 | 43 |
| Multimaterial | 63 | 21 | 0 | 42 | 18 | 42 |
| Others | 51 | 28 | 1 (`exclude_object`) | 22 | 13 | 22 |
| All | 433 | 224 | 1 | 208 | 57 | 181 |

Since the paint depth pass the Multimaterial page's paint depth options
(`paint_depth_mode`, `paint_depth_walls`, `paint_depth_mm`,
`paint_infill_override`, `paint_depth_solid_interfaces`,
`mmu_segmented_region_interlocking_depth`) are read whether or not
anything is painted, and `interface_shells` is read and followed; the
counts above are from before it. `interlocking_beam` is read only on a
painted plate (it turns the notch off) and keeps its ring: beams are not
made. `paint_infill_override` off with a bounded depth has a note: sparse
infill there is printed in the painted filament. The rules showing each
paint depth option only for its mode are the reference's
(ConfigManipulation.cpp l.1400–1421, `rules.rs`).

Turned on, one more is read with a note: `draft_shield`. `print_sequence` (read since the tenth pass) is followed
at "by object" since the by-object pass, the plate's own ("Customize current
plate") over the project's: each copy is printed whole in turn, in the order
the head's clearances allow, and a plate whose copies stand too close for
the head, too close to an excluded area or too tall where they come fails
to slice with the reference's words, naming the copy ("MC Arms is too close
to others, and collisions may be caused."), and what helps ("Print By Object:
We suggest using auto-arrange…"), shown as any slice error is. `zaa_enabled` turned on is followed, and its
`zaa_speed_scaling` then has a note while layers are slowed to cool.

Nothing is said of an option the reference's rules have greyed out: it is
off, whoever reads it. Some settings are read only when another turns them on
(the Arachne widths with `wall_generator` at `arachne`, the support patterns
with supports on); those are hidden or greyed by the rules while they are
off, and the answer is asked again after every change.

The same is said with the print. A real slice notes what it reads too
(`prepare_noted`), and "About this print" lists, after the engine's notes,
each setting set by hand that nothing read: "not read by the engine; it
changes nothing in this print".

### Spiral vase

`spiral_mode` is followed (the engine's `spiral.rs` and edge-gcode's
`spiral_vase.rs`, a port of SpiralVase.cpp), and the note that it was not
is gone; `spiral_mode_smooth`, `spiral_mode_max_xy_smoothing`,
`spiral_starting_flow_ratio` and `spiral_finishing_flow_ratio` are read
with it on, and shown only then (the rules, as before).

| C++ | Where | Here |
| --- | --- | --- |
| Ticking "Spiral vase" where wall loops is not 1, top shell layers not 0, sparse infill density not 0, support or forced support layers on, "Detect thin wall" or "Reverse on even" on, side stabilizers on, the wall direction not Auto or the timelapse not Traditional: a warning, "Spiral mode only works when wall loops is 1, support is disabled, top shell layers is 0, sparse infill density is 0 and timelapse type is traditional." "Side stabilizers and support fins must be off too." (" But machines with I3 structure will not generate timelapse videos." on an I3 printer) and "Change these settings automatically?\nYes - Change these settings and enable spiral mode automatically\nNo  - Give up using spiral mode this time", Yes and No | ConfigManipulation.cpp `update_print_fff_config` l.461, `show_spiral_mode_settings_dialog` l.1519 | **added** (`needs.rs`): asked whenever an edit leaves vase mode on with settings that do not suit it, not at the tick alone. Yes sets the box and wall loops 1, top shell layers 0, sparse infill density 0 %, support off, forced support layers 0, "Detect thin wall" and "Reverse on even" off, stabilizers, support fins, fin walls, brim fins and fine detail off, wall direction Auto, timelapse Traditional (each where the process pages have it); No leaves the box clear. Not asked where the settings already suit. Test: `ticking_spiral_vase_asks_first_and_yes_or_no_does_what_the_reference_does`; seen in the browser pane |
| The same question from "Customize current plate" (always, as a confirmation) and from an object's settings (an OK only) | PartPlate.cpp `set_spiral_vase_mode` l.334, l.5132 | **added** for an object's settings: an OK, and the object's settings are changed. **added** for the plate (`plate_vase.rs`; `plate_vase_asks`, `plate_settings` with `vase`): asked when an object on it needs a change, Yes sets that on the objects, No leaves the plate's setting as it was; an object brought onto such a plate later is told of and set, a new one is set. **differs**: the fin walls and brim fins go off too, and an object that is a vase already is not told of again |
| Preview of a vase: every layer above the bottom one ramp, no travel between layers; the layers slider steps a layer at a time by the `;LAYER_CHANGE` tags (the reference detects layers by tag in vase mode, GCodeProcessor.cpp l.991) | GCodeViewer, libvgcode `spiral_vase_mode` | **had**: the preview reads layers by their tags already (`toolpath.rs`); a star vase of 151 layers seen to step 1…151 with one path a layer. **not yet**: libvgcode's vase-only drawing of the lowest layer shown (`kept_vertex`) |

### On an object, a part, a height range

What an item may set is the reference's per-item tabs' (Tab.cpp
`TabPrintObject`, `TabPrintPart`, `TabPrintLayer`):
`Preset::print_options()` met with `PrintObjectConfig` and
`PrintRegionConfig` for an object, with `PrintRegionConfig` and
`part_support_keys()` for a part or a modifier, with `layer_height` and
`PrintRegionConfig` for a height range; of those, what the process pages
show. `tools/make_settings_pages.py` reads the lists from PrintConfig.hpp
(the two `PRINT_CONFIG_CLASS_DEFINE`s), Preset.cpp
(`s_Preset_print_options`) and PrintConfig.cpp (`part_support_keys`), and
the "Frequent" page from `TabPrintModel::build`, into
`settings_pages.json` (`process.items`):

| Item | Options | Among them |
| --- | --- | --- |
| Object | 333 | every option of a region and the object's own: layer height, line widths, seam, supports, brim, raft, the walls, shells, infill, speeds |
| Part, modifier | 187 | a region's (walls, shells, infill, speeds…) and 13 of the 17 part support keys on the pages; no layer height, no supports on or off |
| Height range | 175 | a region's and `layer_height` |

A negative part, a support blocker or enforcer and a Precise Seam part have
none (GUI_ObjectList.cpp `add_settings_item`). Simple and advanced are the
global pages' mode.

What the engine does with an item's option is said by one function of the
session, `items::item_followed` (`src/api/settings/items.rs`), from the
engine's own answer (`edge_engine::settable`, `edge_engine::unfollowed_note`,
`crates/edge-engine/src/regions.rs`): where the engine notes the option
set on that kind of item as not followed, its note, in the words "About
this print" gives after a slice ("layer_height: set on an object, not
followed there; the plate's value is used"), as the ring of section 12;
where it follows it there, nothing (followed); else a ring with "not read
by the engine set on" that kind. The engine's answer, by family (docs/COMPARING.md,
"Regions"):

| Options | Object | Part, modifier | Height range |
| --- | --- | --- | --- |
| walls, shells, solid and sparse infill, their patterns, speeds, accelerations, flows, line widths, fuzzy skin, ironing | followed | followed | followed |
| `layer_height` (and `precise_z_height` on an object) | followed: the object is cut at its own heights (`edge_engine` `layering`) | not offered | followed: the range's layers at its height |
| brim type, width, gap | followed | not offered | not offered |
| supports on or off and their options, `seam_position`, elephant foot, XY compensation, closing radius, `interface_shells`, bridges over sparse fill | followed, as far as the engine does them on the plate | the dense layers' number, spacing, loop and filament followed; the other part support keys: a ring | not offered |
| wall, outer wall, sparse and solid infill filaments | followed | followed | followed |
| holes to polyholes, `make_overhang_printable`, Z contouring, scarf seams, seam gap, wipes, wall direction, small area flow | followed | followed | followed |

### "Flow Compensation Model"

"Set…" beside the option opens its editor (CurveEditorDialog.cpp,
SmallAreaInfillFlowCompensationModel.cpp; here `flow-curves.js` and the
call `flow_curve`), offered on an object's, a part's and a height range's
pages too.

| C++ | Here |
| --- | --- |
| The curve on a graph, its points dragged, and in a table; a point stays between its neighbours, the first at 0 mm, the last at the whole share | **added** |
| "Add point" (half way to the next, or in the nearest gap with room), "Remove point", "Reset to defaults", "Reset View"; at most 50 points | **added** |
| What is wrong, with its row; "OK" is off meanwhile; no points: "The model is empty. No flow compensation will be applied." | **added**. The engine takes an empty model for none, as the reference does |
| "Import CSV", "Export CSV" (commas, semicolons, decimal commas, the pairs of a preset, a header) | **added**, in the window's dialogs; a browser asks for the path |
| "Paste" | **differs**: no button; what is pasted with its line breaks (Ctrl+V) takes the place of the points |
| Wheel, Ctrl + wheel | **added**: along the lengths, and zooming there. **not yet**: moving and zooming the factors, the middle button, "Touchpad", "Show range" with its bounds typed, "Show table", the box "Graph controls" |

### Calibration prints

The Calibration menu's tests (Plater.cpp `calib_pa` and the rest,
calib.cpp, GCode.cpp `process_layer`). The engine makes each
(`edge_engine::calib`): the model the reference loads from its
`resources/calib` (found beside the profiles, `<profiles>/../calib`),
stood in the middle of the bed, cut as the reference cuts it
(`cut_horizontal`), the settings it sets over the process, the first
filament and the printer presets, and on the object; and what the slice
writes at each layer (`edge_gcode::calib`, written after the layer change
G-code and the fan marker, before the second layer's things, as
`process_layer` writes it). The session (`src/api/calib.rs`, the call
`calibrate`) makes it a project and sets what the test sets over the
presets as if set by hand on the pages (`over`, `filament_over`,
`printer_over`), so the pages show them changed; the test's own values go
to each slice of that project (`Overrides::calibration`).

| What | The reference | Here |
| --- | --- | --- |
| The project | `new_project(false, false, name)`: the shown project replaced, after "Save changes?" and "Some presets are modified." (keep / discard) | **differs**: a new project in the strip beside the shown one, which stays open (the shown one taken when it is new and untouched, as "New Project" does; "the strip is full" asked as "New Project" asks). It starts from the shown project's presets and what was set over them, as the reference's "Keep". Nothing is asked |
| Its name | "Pressure Advance Test", "Nozzle temperature test", "Flowrate Test - Pass1" and the rest (not translated) | the same, the strip's name |
| Its model | `add_model`, one step to undo ("Import Object") | the same: undo takes the model away, what was set over the presets stays (as the reference's preset changes stay) |
| The test's values | on the print, in memory; let go by `load_files` (any model added) | on the project, in memory; let go when a model is added ("Import"); not saved, as the reference does not save them: a project saved and opened again slices without them |
| A setting the test puts on the object that this engine does not follow on an object | on the object | **differs**: on the process instead, which prints the same because the test's project holds only the test's objects and the setting is the same on each of them. A setting that differed from object to object and were not followed would be an error, never moved (none does: the flow rate tiles' `print_flow_ratio` is followed) |

Pressure advance (`calib_pa`, `_calib_pa_tower`), the "PA Tower" method:
`tower_with_seam.stl`, cut at `ceil((end - start) / step) + 1` mm; over
the process `overhang_reverse` 0, `max_volumetric_extrusion_rate_slope`
0, `wipe_inward` 0; over the first filament `slow_down_layer_time` 1;
over the printer `resonance_avoidance` 0; on the object
`alternate_extra_wall` 0, `outer_wall_speed` and `inner_wall_speed` at
the test's speed (`find_optimal_PA_speed`: the outer wall speed, at least
100 mm/s, held to the filament's maximum volumetric speed for a line of the
process's width, 0 being 1.125 × the nozzle, and layer height; rounded
down), `wall_loops` 2, `top_shell_layers` 0, `bottom_shell_layers` 0,
`sparse_infill_density` 0%, `brim_type` brim_ears, `brim_object_gap` 0,
`brim_width` 6, `seam_position` back, `seam_slope_type` none; and
`brim_ears_max_angle` 135, which goes over the process (as above).
`brim_ears_max_angle` is then said after the slice among the settings the
engine does not read (its ear brim takes no angle). At each layer the pressure advance of its band
(`calib_stepped_layer_value`: `lround(|end - start| / step) + 1` bands
spread over the layers, layers 0 and 1 at the start), in the firmware's
words (`GCodeWriter::set_pressure_advance`: Bambu Lab `M900 K… L1000 M10`,
Klipper `SET_PRESSURE_ADVANCE ADVANCE=…`, RepRapFirmware `M572 D0 S…`,
Repetier `M233 X… Y…`, else `M900 K…`; four significant digits). A
Snapmaker U1 is treated as any Klipper printer, as the reference treats it:
its PA test sends `SET_PRESSURE_ADVANCE` at every layer whatever the
filament's `enable_pressure_advance` (off in the U1's filament profiles),
which overrides the U1's own flow calibration for the test. The dialog:
"Extruder type" ("DDE", "Bowden"), "Method" ("PA Tower", "PA Line",
"PA Pattern"), "Settings" ("Start PA: ", "End PA: ", "PA step: ", "Print
numbers", "Accelerations: ", "Speeds: " with their tooltips), the
reference's defaults for each extruder type and method (`reset_params`),
its check ("Please input valid values: …", and Orca #11493's "Acceleration
values must be greater than speed values. …"), the two guides' links (the
window opens them; a browser shows the address).

"PA Line" and "PA Pattern" draw their own moves with the part of the
reference's G-code writer they use, ported (`edge_gcode` `calib_draw.rs`:
`travel_to_xy`, `travel_to_z`, `extrude_to_xy`, `set_speed`, `retract`,
`unretract`, `reset_e`, `set_print_acceleration`, `set_jerk_xy`; calib.cpp
`move_to`, `draw_line`, `draw_box` with its 45° fill, `draw_digit`,
`draw_number`). Their numbers are written as the rest of the file is (X, Y,
Z to the thousandth, E to five places, F whole; relative extrusion, the
only kind this engine writes), the reference's formatter trimming zeros.

- "PA Line" (`CalibPressureAdvanceLine`): `pressure_advance_test.stl`
  stands for the test and is sliced, but its layers are not printed: after
  the start G-code the outer wall's acceleration and jerk (when set) and
  the lines are drawn in their place (GCode.cpp `_do_export`), the
  spaghetti detector not opened. The lines: an anchor at PA 0, then
  `ceil((end - start) / step) + 1` lines 3.5 mm apart (at most
  `(bed depth - 10) / 3.5`), each 20 mm slow, 40 mm fast (less on a bed
  under 120 mm), 20 mm slow, at its own PA, the first with the right
  anchor at PA 0; 1.5 nozzles wide (1.05 above 0.51 mm), the first layer's
  height; fast `find_optimal_PA_speed` for that line, slow a tenth (at
  least 10 mm/s, five under fast at most); with "Print numbers" the box
  beside them and every other line's PA on the second layer.
  `first_layer_print_min` / `_max` / `_size` are the bed's box less 25 mm,
  its X held to the test's extent (Orca #14440's `print_extents`).
- "PA Pattern" (`_calib_pa_pattern`, `CalibPressureAdvancePattern`): over
  the presets `filament_retract_when_changing_layer` 0, `filament_wipe` 0,
  `wipe` 0, `retract_when_changing_layer` 0, `outer_wall_acceleration`
  (the outer wall's, else the inner wall's, else the default; the greatest
  asked for), `print_sequence` by layer, the jerks (when `default_jerk` is
  set and the printer has no junction deviation) or
  `default_junction_deviation` 0, `initial_layer_speed` 30, `line_width`
  1.125 and `initial_layer_line_width` 1.4 nozzles, `skirt_loops` 0,
  `wall_loops` 3, `brim_type` no_brim, `outer_wall_speed` (the test's
  speed with one asked for; `find_optimal_PA_speed` with none). Then one 5
  mm "handle" cube, as tall as the four layers, for each speed and
  acceleration, named `pa_pattern_<speed>_<acceleration>` and carrying its
  own speed and acceleration where several were asked for, each where the
  reference's arrangement of the patterns (each pattern's size and 4 mm)
  puts it, by this app's port of that arranger. The reference's
  notifications are said in the status line ("INFO:" "No accelerations
  provided for calibration. Use default acceleration value " / "No speeds
  provided for calibration. Use default optimal speed " and the value).
  Each slice draws every handle's pattern round it where it now stands,
  with its own speed and acceleration, as the G-code of the first four
  layers in place of the plate's custom G-code (Plater.cpp
  `_calib_pa_pattern_gen_gcode`, run before each slice; its filament
  counted). **Ahead of the pin**: from OrcaSlicer `dfb93e0332` (#14473),
  the extrusion reset before the last `set_pressure_advance`; with relative
  extrusion it writes nothing.
  Seen in the browser (calibration pass 3): "PA Pattern" with speeds 100,
  150 and accelerations 3000, 6000 makes one plate, "Plate 1", holding the
  four handles `pa_pattern_100_3000` … `pa_pattern_150_6000`; no empty
  second plate is left.

Temperature (`calib_temp`): `temperature_tower.stl` (10 mm blocks, 350
°C at the foot, 5 °C less each block up), cut above the block of the end
temperature (`lround((350 - end) / 5 + 1)` blocks, EPSILON over their top,
the part below kept) and below the block of the start (`lround((350 -
start) / 5)` blocks, EPSILON over, the part above kept, which stands on the
bed); the project "Nozzle temperature test"; over the first filament
`nozzle_temperature` and `nozzle_temperature_initial_layer` the start; over
the printer `resonance_avoidance` 0; on the object `brim_type` outer_only,
`brim_width` 5, `brim_object_gap` 0, `alternate_extra_wall` 0,
`seam_slope_type` none, `overhang_reverse` 0.
At every layer `M104 S<start - 5 × floor(top / 10.001)> ; set nozzle
temperature` (RepRapFirmware `G10`, Mach3 and Machinekit `P`; the tool
named as the second layer's temperature names it). As in the reference, a
layer is given the temperature of the block its top is in: with a first
layer of 0.25 mm the tower's layers end 0.05 mm above each block, and the
layer that crosses a block's top, and the tower's last, print 5 °C cooler
than the block they mostly lie in. The dialog: "Filament type" ("PLA",
"ABS/ASA", "PETG", "PCTG", "TPU", "PA-CF", "PET-CF", "Custom", each with
the reference's start and end), "Start temp: ", "End temp: ", "Temp
step: " (5, off), °C after each, the check on leaving a field ("Supported
range: 170℃ - 350℃", untranslated as in the reference, the value brought
in and rounded down to 5), the check on OK ("Please input valid values:
…"), "Wiki Guide: Temperature Calibration".

Flow rate (`calib_flowrate`, `adjust_settings_for_flowrate_calib`; no
dialog, each menu item makes its test at once): "Pass 1"
(`flowrate-test-pass1.3mf`, nine tiles `flowrate_m20` … `flowrate_20`),
"Pass 2" (`flowrate-test-pass2.3mf`, `flowrate_0` … `flowrate_m9`), "YOLO
(Recommended)" (`Orca-LinearFlow.3mf`, eleven tiles 0.01 of flow ratio
apart) and "YOLO (perfectionist version)" (`Orca-LinearFlow_fine.3mf`,
sixteen tiles 0.005 apart); the projects "Flowrate Test - Pass1", "Flowrate
Test - Pass2", "Orca YOLO Flow Calibration" and "Orca YOLO Flow Calibration -
Perfectionist version". The file's tiles, each an object of its own, where
the file places them, the group in the middle of the bed (`load_files`,
`center_instances_around_point`), then sized about the group's middle:
ten layers high (`(first layer + 9 × layer) / 2` of the 2 mm tile, the
layer half a nozzle, the first layer at least that) and, for a nozzle over
0.72 mm, `nozzle / 0.6` across too; each stood on the bed. On every tile
its own `print_flow_ratio` (the name after `flowrate_`, `m` a minus, read
as a float: `1 + modifier / 100` for the passes, `(filament flow ratio +
modifier) / filament flow ratio` for YOLO) and the same `wall_loops` 1,
`only_one_wall_top` 1, `thick_internal_bridges` 0, `sparse_infill_density`
35%, `min_width_top_surface` 100%, `bottom_shell_layers` 2,
`top_shell_layers` 5, the shell thicknesses 0, `detect_thin_wall` 1,
`filter_out_gap_fill` 0, `sparse_infill_pattern` rectilinear,
`top_surface_line_width` and `internal_solid_infill_line_width` 1.2
nozzles (in single precision, as the reference sets them: 0.48000002 for a
0.4 nozzle), `top_surface_pattern` archimedeanchords,
`top_solid_infill_flow_ratio` 1, `infill_direction` 45,
`solid_infill_direction` 135, `align_infill_direction_to_model` 1,
`ironing_type` no ironing, `internal_solid_infill_speed` and
`top_surface_speed` held to what the filament's maximum volumetric speed
allows a 1.2-nozzle line half a nozzle high at the greatest flow a tile
prints (rounded down), `gap_fill_target` nowhere and
`calib_flowrate_topinfill_special_order` 1. Of those, `undertop_surface_pattern`
default, `center_of_surface_pattern` each_surface, `separated_infills` 0
and `top_surface_fill_order` default are not
followed set on an object here, are the same on every tile, and go over
the process (as above). Over the process too, as in the reference,
`max_volumetric_extrusion_rate_slope` 0, `layer_height` half a nozzle,
`alternate_extra_wall` 0, `initial_layer_print_height`,
`reduce_crossing_wall` 1, `spiral_mode` 0; over the printer
`resonance_avoidance` 0. Nothing is kept on the print for the slice: it is
an ordinary one. The tiles' tops are laid with Archimedean chords
(FillPlanePath.cpp, built for this: the spiral about the middle of each
top's own bounds, a quarter turn on from `solid_infill_direction`, the
same on every layer), in the calibration's order (`calib_flowrate_topinfill_special_order`:
the chords first, then the longest piece, the spiral in the middle, from
the inside out, nothing turned round or reordered after). **differs**: the
reference orders the chords with `chain_polylines` (a greedy chain
improved by exchanging pairs); here each next chord is the one with an end
nearest the last one's end, which changes only the travel between them.
**not followed**: with `print_sequence` "by object" the reference arranges
the tiles apart for the extruder's clearance; this engine prints every
object together, layer by layer (the slice says so), and leaves them as
the file places them. The filament's flow ratio and maximum volumetric
speed are the first filament's first (Standard) value, as the earlier
tests read them; the reference reads the column of the flow type the plate
slices with (`calib_filament_flow_values`), which differs only for a High
Flow filament on a printer that has them.

Retraction test (`calib_retraction`, the dialog `Retraction_Test_Dlg`):
"Retraction test" with "Settings" ("Start retraction length: " 0, "End
retraction length: " 2, "Step: " 0.1, mm after each), "Wiki Guide:
Retraction Calibration", and its check ("Please input valid values:
start > 0 …": start under 0, a step not over 0, or an end under start +
step). The project "Retraction test": `retraction_tower.stl`, cut at
`1.4 + (end - start) / step` mm; a layer height the nozzle can print (0.05
to a 0.1 nozzle, 0.1 to 0.2, else 0.2; Orca #11835) on the object and as
the first layer's over the process, the printer's first
`max_layer_height` raised to it where under it; over the process
`wipe_inward` 0; over the printer `resonance_avoidance` 0 and
`use_firmware_retraction` 0; on the object `wall_loops` 2,
`top_shell_layers` 0, `bottom_shell_layers` 3, `sparse_infill_density` 0%,
`alternate_extra_wall` 0, `wall_sequence` inner wall/outer wall,
`overhang_reverse` 0 and `seam_position` aligned. **Ahead of the pin**: OrcaSlicer `5302f703c0` (#15543),
`seam_slope_type` none, so that a scarf seam does not hide the retraction. At every layer, after the fan marker, `;
Calib_Retraction_tower: Z_HEIGHT: <top>, length:<length>` (`%g`), and from
then on every retraction, its wipe's share and the move up or down at a
layer change, is that length: `start + floor(max(0, top - 0.4)) × step`
(GCode.cpp `process_layer`). The retraction at the layer change itself is
made before the new length is set, as there. The layer's top is the sum
of its layers' heights as the reference adds them (the height in single
precision): the seventh layer's top, a little over 1.4, already gives one
step. Checked by the engine's test on a U1 (Klipper) and a Creality Ender-3
V3 SE (Marlin): every layer's line, and each retraction's length read back
from the push that follows it (a wipe splits the pull), 57 layers for 0 to
1 mm by 0.1; and by the session's (the check, the settings shown changed,
107 layers for the dialog's defaults, the last line `Z_HEIGHT: 21.4,
length:2.1`, undo). The dialog was seen in the browser at 1280 dark,
English (the pane drew it at 800 wide) and at 900 light, German, with its
check. Not picked up, waiting for the pin bump (upstream's
`calib_retraction` since): the project named "Retraction", the model as
`retraction_tower.drc`, `enable_wrapping_detection`,
`retract_after_outer_wall` and `precise_z_height` off, every extruder's
`max_layer_height` raised, and the cut EPSILON lower.

Max flowrate (`calib_max_vol_speed`, the dialog
`MaxVolumetricSpeed_Test_Dlg`): "Max volumetric speed test" with
"Settings" ("Layer height: " in mm, 0.8 nozzle at first and read with a
comma too; "Start volumetric speed: " 5, "End volumetric speed: " 20,
"Step: " 0.5, mm³/s after each), under them what the printer reaches at
that layer height as the fields are typed ("At %1% mm layers this printer
reaches about %2% mm³/s.", and "The test stops there." or "Choose a lower
start."; call `max_flow_plan`), what to print and what to look for, "Wiki
Guide: Volumetric Speed Calibration", and "Already printed?" with "Save
result…". Its checks: "Please input valid values: start > 0 …" (start not
over 0, step not over 0, or end under start + step), "The layer height must
be between %1% and %2% mm." (the printer's least, 0.8 nozzle), and a start
the printer does not reach. The project
"Max volumetric speed test": the reference's `SpeedTestStructure.step`,
kept as a mesh since before this engine read STEP files, as the pin's own
STEP reader makes it a mesh: tessellated once by the pin's command line
(`--export-stl`, linear deflection 0.003 mm and angle 0.5, the GUI's
defaults) and kept in the engine (`crates/edge-engine/calib/
SpeedTestStructure.stl`, 70036 triangles); narrowed in X to the bed's
width less 10 mm when wider. What the test is, is worked out in one place
(`calib/max_flow.rs`, MaxFlowTest.cpp `plan_max_flow_test`): the wall is
1.75 nozzles wide; the printer reaches the slowest of its axes' top speed,
the speed half of the wall's straight is printed at with the outer wall's
acceleration, and what the extruder's motor feeds; the model is cut at
`(end - start + 1) / step` mm or where that flow is reached. Over
the process `timelapse_type` traditional, `spiral_mode` on,
`spiral_starting_flow_ratio` 1, `max_volumetric_extrusion_rate_slope` 0;
over the first filament `filament_max_volumetric_speed` at least 200 (Orca
#13658: never lowered), `slow_down_layer_time` 0, and its max print speed
and its flow by layer height left out where it has them; over the printer
`resonance_avoidance` 0 and
the first extruder's `max_layer_height` raised to the test's layer where
under it (a list of the extruders' values is shown as each extruder's
own, `key#extruder`, where it changed); on the object
`enable_overhang_speed` and `enable_height_slowdown` 0, `wall_loops` 1,
`alternate_extra_wall` 0,
`top_shell_layers` and `bottom_shell_layers` 0, `sparse_infill_density`
0%, `overhang_reverse` 0, `outer_wall_line_width` 1.75 nozzles,
`layer_height` the dialog's, `brim_type` outer_and_inner, `brim_width` 5,
`brim_object_gap` 0. At every layer the outer wall's speed is
`round(start' + z × step')` mm/s, z the layer's top and the dialog's
values divided by the line's mm³ per mm times the filament's flow ratio
(GCode.cpp `process_layer`, `m_calib_config` laid over every region's
settings in `_extrude`); no line is written for it, the moves' F carries
it. The vase is laid as vase mode lays any (`spiral_vase.rs`): the speed
set at the layer change, before the spiral's ramp. Checked by the
engine's tests: the plan and the result against the figures of the
reference's own (test_max_flow_test.cpp), and as its
test_max_flow_test_gcode.cpp from 4 to 60 mm³/s in steps of 2 at 0.08, 0.2
and 0.32 mm layers with every limit of the filament set, on a U1, an X1C,
a Centauri Carbon and an H2D: the first wall speed of every layer is the
one planned. Its projects of 4 to 60 mm³/s at 0.08 and 0.2 mm on a U1, an
X1C and a Centauri Carbon, saved here and sliced by the pin's command line
as plain vases (which does not know the test, so the speed is not in it):
the same layers, and the same filament on every one of them.

"Save max flowrate result" (MaxFlowResultDialog.cpp; `max-flow.js`,
`src/api/max_flow.rs`), from "Save result…" and from "From a test…" at a
filament's "Max flow by layer height": the tests made (the newest 20, in
`max_flow_tests.json` of the data folder: the layer height, when, the
filament; call `max_flow_tests`), the filament it goes to, "Height where
the wall starts to fail" or "The wall is good up to the top", "Safety
margin" 10 %, and what that comes to as it is typed ("Fails at %1%, saves
%2%%3%", "Good up to at least …", whether the printer or the test's end was
the limit; `max_flow_result`). "Save" (`max_flow_save`) puts the row into
`filament_adaptive_flow_table` at the test's flow, turns
`filament_adaptive_volumetric_speed` on, and with the tick "Also raise (or
lower) Max volumetric speed to this" sets that too; a row already there is
asked about. A vendor's filament is not written: a preset of the person's
is made, "X Max Flow @printer" offered, and takes its place in the project.
Another preset can be put back with "Undo" (`max_flow_undo`). What a
project has set over the filament and not saved stays, with the row in it.
**Differs**: a calibration's own project stays the test it was. The C++ puts
the row into the test's filament as well, so that slicing the test again
prints no faster than the result just saved. Checked by the session's tests and by
eye at 1280, dark and light: a test at 0.08 and at 0.2 mm, the result into
a new preset, the second row and the raised limit, Undo, and the flow
table's button.

"Save flow rate result" and "Save pressure advance result"
(CalibrationWizardSavePage.cpp, CalibrationWizard.cpp `save_preset`;
`calib-result.js`, `src/api/max_flow/calibrated.rs`), from "Save result…" of
the Flow rate menu and of "PA Calibration": the test, the filament it goes
to, the flow ratio the test was printed with (the project's), the block
with the smoothest top surface (-20 to 20 for Pass 1, -9 to 0 for Pass 2,
the tiles' own steps for the YOLO tests), and the flow ratio that makes
(ratio x (100 + block) / 100; for YOLO ratio + block; call `calibrated`); or
the pressure advance itself, 0 to 1. "Save" (`calibrated_save`) writes
`filament_flow_ratio`, or `pressure_advance` and its switch. As above, a
vendor's filament gets a preset of the person's over it, "X Flow Rate
Calibrated" offered, which the project goes on with, so that Pass 2 starts
from Pass 1's result; "Undo" puts another one back.
**Differs**: the C++ has these pages in its wizard for Bambu Lab printers
alone, without the YOLO tests, and writes a pressure advance to the printer
only (here at the slot's "PA Profile"); a preset with values for two nozzle
flows has the one printed at changed, where the C++'s one value takes the
place of both.
**Not here**: the wizard's own prints and the results an X1 measures itself.

VFA (`calib_VFA`, the dialog `VFA_Test_Dlg`): "VFA test" with "Settings"
("Start speed: " 40, "End speed: " 200, "Step: " 10, mm/s after each;
"Auto-scale for nozzle" and "Auto-adjust to max volumetric speed", ticked,
with their tooltips), "Wiki Guide: VFA", and its check ("Please input valid
values: start > 10 …"). Then, as `on_start`: when the end speed is over
what the filament's maximum volumetric speed lets the outer wall (its
width, else the line width, else the nozzle) print at the tower's layer
height (half the nozzle when sized, else the process's), with both ticks
the layer height is lowered to the largest of the printer's processes'
layer heights that reaches it, within the machine's limits ("The end speed
(%.0f mm/s) exceeds …The layer height has been reduced to %.2f mm …"), or,
when none does, to the smallest with the end speed lowered to the limit
there, a whole number of steps ("Even at the smallest layer height … Continue?",
Yes / No), or, with no process layer height, asked ("… Continue anyway?");
with a tick off it is asked ("Enable "Auto-adjust" …" / "Enable
"Auto-scale for nozzle" and "Auto-adjust" …"); No keeps the dialog open
(calib.cpp `calib_vfa_plan`, `calib_vfa_speed_limit`, ported and checked
by the session's test). **differs**: the candidates are the printer's
system processes; the reference also takes the person's own compatible
processes. The project "VFA test": `vfa/VFA.stl` cut at
`5 × ((end - start) / step + 1)` mm less EPSILON, then sized to the nozzle
(`nozzle / 0.4` across, each 5 mm block 25 layers of the test's layer
height) when ticked; over the process `enable_overhang_speed` 0,
`timelapse_type` traditional, `wall_loops` 1, `alternate_extra_wall` 0,
`top_shell_layers` 0, `bottom_shell_layers` 1, `sparse_infill_density` 0%,
`overhang_reverse` 0, `detect_thin_wall` 0, `spiral_mode` on, and when
sized `initial_layer_print_height` the layer height; over the first
filament `slow_down_layer_time` 0; over the printer `resonance_avoidance`
0; on the object `layer_height` (when sized), `brim_type` outer_only,
`brim_width` 3, `brim_object_gap` 0. `bottom_shell_thickness` 0 beside
the one bottom layer, as the reference since EdgeSlicer `5c07d87e33` (a
vase's bottom follows that option). At every layer the outer wall's speed is the
stepped value (`calib_stepped_layer_value`: `lround((end - start) / step)
+ 1` bands over the layers, layers 0 and 1 at the start, single
precision), `std::round`ed, laid over every region's settings as Max
flowrate's is. Checked by the engine's test on a U1 and a Creality Ender-3
V3 SE: 425 layers, the last laid again flat after itself (vase mode), every
layer's wall at its band's speed where the filament melts it, never over
it, the 17 bands each seen, band 1 from layer 25. The project saved and
sliced by the pin as a plain vase (`edge-parity`): 426 layer changes in
both at the same heights (the vase's last layer twice in both), extruded
path 246.88 m in both, outer wall 241.75 m in both, wall length per layer
within 0.00% on average; gap fill 0.07 m here and 0.05 m there and
retractions 118 here and 86 there, all on the first, solid layer: most
of them an error of the reference at the old pin, fixed since
aceRage/EdgeSlicer#968: its monotonic bottom joined line to line round
the hole's edge however far that was (`link_max_length` worked out while
the spacing was still zero), where this engine joins no further than
three spacings, as the reference now does, so here the lines ended apart
and more slivers were left for gap fill; with the
joins unlimited here as there (tried, not kept) it is 91 against 86 and
travel 0.93 against 0.92 m. That
comparison found a difference in the walls of every print with no sparse
fill, a vase's always: the reference does not look for gaps inside the
innermost wall when `sparse_infill_density` is 0 (PerimeterGenerator.cpp,
the loop's last run), where this engine did, so a vase's narrow fins took
gap fill and its layers were no single loop to spiral; now as the
reference (`edge-perimeter`, `gaps_inside`). Not picked up, waiting for
the pin bump (upstream's `calib_VFA` since): the model as `vfa.drc`,
`enable_wrapping_detection` and `precise_z_height` off.

Input shaping (`calib_input_shaping_freq`, `calib_input_shaping_damp`;
the dialogs `Input_Shaping_Freq_Test_Dlg`, `Input_Shaping_Damp_Test_Dlg`):
"Input shaping Frequency test" and "Input shaping Damp test", each with
"Test model" ("Ringing Tower", "Fast Tower"), "Input shaper type" (the
types the printer's firmware is offered, `input_shaper_types_for_flavor`
less "Disable": Klipper "Default", "ZV", "MZV", "ZVD", "EI", "2HUMP_EI",
"3HUMP_EI"; RepRapFirmware "Default", "MZV", "ZVD", "ZVDD", "ZVDDD",
"EI2", "EI3", "DAA"; Marlin 2 "ZV"; else "Default"; the first picked) and
the firmware's note (untranslated, as there), "Frequency settings":
the frequency test's "X Start / End: " and "Y Start / End: " (15, 110 Hz)
and "Damp: " (0.150) with "Recommended: Set Damp to 0. …"; the damping
test's "Frequency X / Y: " (30, 30 Hz) and "Damp Start / End: " (0.000,
0.400) with "Note: Use previously calculated frequencies."; for
RepRapFirmware one frequency (range) for both axes ("Frequency (Start /
End): ", "Frequency: ", with the tooltips "RepRap firmware uses the same
frequency …"); "Wiki Guide: Input Shaping Calibration"; and the checks
("Please input valid values: (0 < FreqStart < FreqEnd < 500)", "Please input
a valid damping factor (0 < Damping/zeta factor <= 1)"; "Please input valid
values: (0 < Freq < 500)", "Please input a valid damping factor (0 <=
DampingStart < DampingEnd <= 1)"). The projects "Input shaping Frequency
test" and "Input shaping Damping test": `ringing_tower.stl` or
`fast_tower_test.stl`; for Marlin 2 with junction deviation
`machine_max_junction_deviation` at least 0.25 and `default_junction_deviation`
0, else `machine_max_jerk_x` and `_y` at least 5 (Klipper) or 10 and
`default_jerk` 0; over the printer `resonance_avoidance` 0 and
`input_shaping_emit` 0; over the first filament `slow_down_layer_time`,
`slow_down_min_speed` 0 and `slow_down_for_layer_cooling` off, and, when
its pressure advance is off (every U1 filament), `enable_pressure_advance`
on, `pressure_advance` 0 and `adaptive_pressure_advance` off (Orca
#11178); over the process `enable_overhang_speed` 0, `accel_to_decel_enable`
on at 100%, `timelapse_type` traditional, `wall_loops` 1, `top_shell_layers`
0, `bottom_shell_layers` 1, `sparse_infill_density` 0%, `detect_thin_wall`
0, `spiral_mode` on, `spiral_mode_smooth` off, `bottom_surface_pattern`
rectilinear, `outer_wall_speed` the slower of X's and Y's top speed and
`default_acceleration` and `outer_wall_acceleration` the printing
acceleration (`calib_machine_motion_limits`, 200 mm/s and 20000 mm/s²
where unset); on the object `brim_type` outer_only, `brim_width` 3,
`brim_object_gap` 0. `bottom_shell_thickness` 0 as well, as the
reference since EdgeSlicer `5c07d87e33`. At every layer, after the fan marker
(GCode.cpp `process_layer`; GCodeWriter.cpp `set_input_shaping`): the
frequency test's second layer the type and damping on both axes, every
other the frequency of both axes (or of each, when their ranges differ),
spread from the start on the third layer to the end on the last
(`interpolate_value_across_layers` without a step, single precision); the
damping test's second layer the type and each axis's frequency, every
other the damping spread so. In each firmware's words: Klipper
`SET_INPUT_SHAPER SHAPER_TYPE=… SHAPER_FREQ_X=…`/`DAMPING_RATIO_X=…` (both
axes for A), RepRapFirmware `M593 P"…" F… S…` (no type for Default and
DAA), Marlin 2 `M593 [X|Y] F… D…`; the frequency to two places, the
damping to three, each only when over 0; "; Override input shaping" with
`gcode_comments`. Marlin before 2 (every Bambu Lab printer) is refused
("Input shaping is not supported by Marlin < 2.1.2. …"), and any other
firmware ("Input shaping is only supported by Klipper, RepRapFirmware and
Marlin 2"), as the reference's writer refuses them. In vase mode the line
comes after the move up to the layer below's height that the spiral
starts from and before its ramp, as there, and the last layer's flat copy
carries it again. Checked by the engine's tests on a U1 (Klipper), a
Creality Ender-3 V3 SE (Marlin 2) and the U1 told it is RepRapFirmware
(no shipped RepRapFirmware printer has filaments of its own here):
every layer's lines against the formulas, the second layer's in each
firmware's form, the frequency 15 Hz on the first three layers, 62.5 at the
middle of 103 and 110 at the top; and a Bambu Lab X1 Carbon refused. And
by the session's (the checks, the printer's types, the settings shown
changed, slice, undo). The projects saved and sliced by the pin as plain
vases (`edge-parity`): the ringing tower 301 layers in both, extruded path
165.73 m and outer wall 159.50 m in both, wall length per layer within
0.00%; the fast tower 301 layers in both, 53.88 m there and 53.85 here,
the last layer's flat copy 17.4% shorter here (the one layer that
differs). Not picked up, waiting for the pin bump (upstream's since): the models
as `.drc`, `precise_z_height` off.

Cornering (`Calib_Cornering`, the dialog `Cornering_Test_Dlg`): "Cornering
test" with "Test model" ("Ringing Tower", "Fast Tower", "SCV-V2"),
"Cornering settings" ("Start: ", "End: "; on Marlin 2 with a junction
deviation 0.000 to 0.250 mm, else jerk 1.000 to 15.000 mm/s), the note
("Note: Lower values = sharper corners but slower speeds." and for Marlin 2
"Marlin 2 Junction Deviation detected: …" / "Marlin 2 Classic Jerk
detected: …", for RepRapFirmware "RepRap detected: Jerk in mm/s. …"),
"Wiki Guide: Cornering Calibration"; its check ("Please input valid values:
(0 <= Cornering <= %s)", 1.000 for junction deviation, else 100.000) and
past 0.3 (junction deviation) or 20 its warning ("NOTE: High values may
cause Layer shift (>%s)"), said, then made. The project "Cornering test":
the model picked; for junction deviation `machine_max_junction_deviation`
the end and `default_junction_deviation` 0, else `machine_max_jerk_x` and
`_y` the end and `default_jerk` 0; over the printer `resonance_avoidance`
0 and, but on Klipper (EdgeSlicer: `SET_INPUT_SHAPER` stays in force on
the printer), `input_shaping_emit` on with `input_shaping_type` Disable;
over the first filament `slow_down_layer_time`, `slow_down_min_speed` 0,
`slow_down_for_layer_cooling` off, `filament_max_volumetric_speed` at least
200 and pressure advance on at 0 where off; over the process as the input
shaping tests but the speed and acceleration (`calib_machine_motion_limits`
with 200 mm/s and 2000 mm/s² where unset) and no `accel_to_decel`; on
the object the brim. `bottom_shell_thickness` 0 as well, as the
reference since EdgeSlicer `5c07d87e33`. At every layer (GCode.cpp `process_layer`):
Marlin 2 with a junction deviation `M205 J` to three places, held to the
machine's (`set_junction_deviation`), else the jerk
(`set_jerk_xy`): Klipper `SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=`,
Repetier `M207 X`, else `M205 X… Y…`, `%g`, held to the machine's x and y
jerk as the writer keeps them (`std::lrint`, whole numbers), with a Bambu
Lab printer's `Z… E…` (two digits) beside it, and only when it changes
(`m_last_jerk`); the value spread from start on the third layer to end on
the last. The input shaper turned off is told before the print, as
`input_shaping_emit` asks of any print now (GCode.cpp
`print_machine_envelope`, `write_input_shaping`, built for this): Marlin
2 `M593 F0.00 D0.000`, RepRapFirmware `M593 F0.00 S0.000`, Klipper
`SET_INPUT_SHAPER …`, each axis's frequency, damping and type as set (one
line for RepRapFirmware and for Disable), never for Marlin before 2 or a
Bambu Lab printer; with `emit_machine_limits_to_gcode` off only Klipper is
told it, as there. Checked by the engine's test on a U1 (Klipper), a
Creality Ender-3 V3 SE (Marlin 2, jerk; and with a junction deviation of
0.08 set, `M205 J`) and a Bambu Lab X1 Carbon (`M205 X… Y… Z3 E2.5`), 500
layers each, every layer's line against the formula and `M593 F0.00
D0.000` before the print on the Ender; by hand, 1 to 15 over 100 layers is
1 + 14/97 on the fourth, a jerk of 12.6 held to a machine's 12 writes
`M205 X12 Y12`, a deviation of 0.3 held to 0.25 `M205 J0.250`; and by the
session's (the check, the settings shown changed, slice, undo). The
project (SCV-V2 on a U1) saved and sliced by the pin as a plain vase
(`edge-parity`): 501 layers in both, extruded path 205.93 m there and
205.92 here, outer wall 196.31 and 196.30 m, wall length per layer within
0.00%; the first layer's bottom was laid with 121 retractions here and 63
there, its gap fill ordered apart from its lines; with the gap lines
chained among the bottom's own, as there, it is 52 against 63 (the whole
print 53 against 64, travel 0.65 against 0.66 m). Not picked up, waiting for the pin bump: Orca
#13253's maximum of 0.3 (from 1.0) and warning from 0.25 (from 0.3) for
junction deviation, the models as `.drc`, `precise_z_height` off, and
input shaping turned off on Klipper too.

Stringing (temp × retraction) (`Calib_Temp_Retract_Grid`, the dialog
`TempRetract_Calibration_Dlg`, EdgeSlicer's own): "Stringing (temp ×
retraction)" with "Settings" ("Start temp: ", "End temp: ", "Temp step: "
in ℃, "Band height: ", "Retraction min: ", "Retraction max: ",
"Retraction step: " in mm, the ticks "Raised labels", "Wait for
temperature at each band (M109)", "Disable z-hop for this test", "Fillet
tower base", each with its tooltip, and "Fillet radius: " with its own,
off with the fillet), the line under them that says what is wrong or
"%d columns × %d bands of %.0f mm  (max %d columns on this bed)",
redone as a field is left or a tick changed (`update_summary`), the
red note when the filament's range holds one band, and the note "Single
toolhead. …". Its values on opening come from the first filament
(`stringing_grid_default_params`: bands from the filament's temperature
up and down by 5 within its range and 150 to 350, at most ten; 230 to 205
when the values make no sense), 8 mm bands, retraction 0.2 to 1.6 by 0.2,
the fillet on at 3 mm, labels off, M109 on. Its checks
(`stringing_grid_params_valid`), in the reference's words, as the line
under the fields and again when the test is made. The project "Stringing
temp × retraction": a column `SG_col_NN` per retraction 12 mm apart (a
10 × 30 × 1 mm plate with two 4 mm pillars 20 mm apart, in bands with a
0.4 mm notch at each band's top, a concave fillet under each pillar, the
retraction raised on the plate with labels on), with labels a tower
`SG_label` before them with each band's temperature on its face, the
whole in the middle of the bed; over the process `print_sequence` by
layer, `enable_prime_tower`, `wipe_inward`, `raft_layers`,
`enable_support` and `reduce_crossing_wall` off,
`initial_layer_print_height` 0.2; over the printer
`use_firmware_retraction` off, `max_layer_height` raised to 0.2, and with
the tick `z_hop` 0 (and the first filament's `filament_z_hop` 0); on each
object the first filament, two walls, three bottom layers, no top, no
fill, layers of 0.2, aligned seam, inner walls first (those not followed
on an object here, the same on every object, over the process). In the
G-code (GCode.cpp): the first layer keeps the first layer's
temperature; from the second, at each change of band (by the layer's
middle, the base's 1 mm in band 0) `; Calib_TempRetract: band=… temp=…`
and `M109`/`M104` as the flavour writes it (`set_temperature`: `G10` and
`M116` on RepRapFirmware, nothing to wait on MakerWare and Sailfish), the
filament's own second-layer temperature not written; before each copy
`; Calib_TempRetract: col=… retract=…` and that length for its
retractions (and wipes) on, the filament's own again for the label tower
(`col=none`) and at the end (`restore retract=`). The grid is printed copy
by copy with labels off too, as the reference prints every plate. Checked
by the engine's test on a U1 (Klipper) and an Ender-3 V3 SE (Marlin 2,
labelled), 245 layers each, every layer's band line and temperature, every
copy's line and every retraction within its column's length; and by the
session's (the defaults, the line under the fields, a refusal, the
settings shown changed, the objects, slice, undo). The dialog was driven in
the browser (800 wide, light): opened from the Calibration menu's code path
on a U1 with Generic ASA (280 to 240, nine bands), the line said the
fillet's and the range's errors and the columns and bands, the radius
went off with its tick, and OK made the project, eight columns on the bed.
The projects saved and sliced by the pin as plain prints (`edge-parity`;
its command line cannot make the test): on the U1 245 layers in both,
filament 3730.9 mm there and 3731.1 here, extruded path 120.27 and 120.28
m, 3993 retractions in both, time 41m 51s there and 41m 33s here as the
reference plans; on the Ender with labels 245 layers, 4130.2 and 4129.8
mm, 4341 and 4344 retractions, travel 148.3 and 89.8 m and time 1h 52m
and 1h 41m, of which the plain print here not going copy by copy with
labels off is most (with `exclude_object` on: 125.0 m and 1h 45m); what
is left is the order of a column's two pillars (the reference takes the
back one first in every column, here the nearer) and where the aligned
seam stands on them.

Ironing flow (`Calib_Ironing_Flow`, the dialog `IroningFlow_Test_Dlg`;
Plater.cpp `calib_ironing_flow`, calib.cpp `ironing_flow_calib_mesh`,
Fill.cpp `extrusion_entities_append_calib_ironing_paths`): "Ironing flow
test" with "Settings" ("Minimum ironing flow: " 0 %, "Maximum ironing
flow: " 70 %, "Length: " 140 mm) and its note ("The front band irons from
the minimum flow on the left …"); its checks on OK, in the reference's
words: "Please input valid values:\n0 <= minimum < maximum <= 100\nlength
>= 10 mm", "Marks every 20% would be less than 10 mm apart: use a length
of at least %1% mm." (half the range, rounded up), "A band %1% mm long
makes a test %2% mm long, which does not fit on the bed. Use at most %3%
mm." (the bed's width less 10, and less 20) and "The two-band ironing flow
test does not fit on the bed in Y. …" (the reference's own sum of the
test's depth against the bed's depth less 10). These are newer than the
pin's catalog, so English in every language (`wording.txt`, `[newer]`).
The project "Ironing flow test": one object of that name, the mesh
`ironing_flow_calib_mesh` makes for the values, the printer's first nozzle
and the process's first layer, centred on the bed: a plate on the first
layer and six of 0.12 mm, the ruler and the text two layers more, the two
15 mm bands 4 mm apart one layer more; the ruler's marks every 1, 2, 5, 10
or 20 % (the first at least 10 mm apart), nozzle wide (at least 0.5 mm),
each with its flow ("35%", to two places, its zeros left off) reading down
the plate, but where it would meet the least or most, which stand under
the side strips; a line, and the name strip. Over the process
`ironing_type` topmost, `ironing_pattern` rectilinear, `ironing_angle_fixed`
on and `ironing_angle` 90 (lines along Y, so the flow changes line by
line); on the object `layer_height` 0.12. The text is cut from the
reference's own font (`resources/fonts/HarmonyOS_Sans_SC_Bold.ttf`, read
where the profiles are, as the calibration models are; not copied here)
by `edge-text`: the outlines flattened as the pin's stb_truetype flattens
them (checked point for point on 18 glyphs against the pin's own
stb_truetype), laid by advance widths without kerning, united, grown and
shrunk by a font unit and healed as Emboss.cpp does, and raised into
prisms (`polygons2model`; caps cut by ear cutting where the reference uses
a Delaunay triangulation: the same solid). A character the font lacks is
taken from the reference's fallback symbol font
(`NotoSansSymbols2-Subset.ttf`) when it is a symbol, else left out without
a word and taking no room, as in the reference. The name strip reads
"Ironing flow calibration test" until a slice; each slice names the test
after its filament's preset, up to its "@" (`update_ironing_flow_names`),
the mesh set in the project, as the reference sets the volume's mesh (no
step to undo), the test staying where it stands. The slice: the topmost
layer's two bands ironed by the ramp, each line laid left to right and
the lines from the left, cut into pieces at most 0.5 mm long in X, each
at the flow of its middle's X: from the least flow 5 mm inside the
object's left to the most 5 mm inside its right, the band behind the
other way; the flow a percent of a line of the object's layer height
spread over the ironing spacing by the nozzle (`iron_ramped`). A piece of
0 % moves without E (GCodeWriter.cpp `extrude_to_xy`, now the writer's
for any move that feeds nothing). **differs**: the reference shows the
placeholder again whenever the model is updated and the named mesh is no
longer the one for the values (a filament changed); here the name is set
only at the slice. A font that cannot be read is an error here; the
reference logs it and makes the test without its text. Checked by the
engine's test on a U1 (Klipper) and an Ender-3 V3 SE (Marlin): the
checks, the labels, the settings, the name set at the slice and the test
left in place, ten layers, and every ironing line longer than 5 mm on
both bands feeding its ramp's flow (0 to 70 %, within 0.1%); and by the
session's (the checks in the reference's words, the settings shown
changed, the mesh renamed by the slice, undo). The projects saved after a
slice and sliced by the pin as plain prints (`edge-parity`; its command
line cannot make the test, so its ironing is at the process's flow): on
the U1 10 layers in both, filament 3980.5 mm there and 3975.7 here,
extruded path 214.93 and 214.68 m, ironing 29.08 m in both and every one
of the 1992 ironing lines at the same place, time 38m 36s there and 39m
21s here as the reference plans; what differs is the first layer of the
text, the plate's top round it (top surface 2.6% shorter here, gap fill
46 and 77 mm, inner walls 1.3% shorter), with more travel and
retractions (497 and 412); on the Ender 10 layers, filament 3712.2 and
3711.8 mm, every feature within 0.0%, the 2990 ironing lines at the same
places, time 1h 13m 27s and 1h 13m 11s.
The dialog was driven in the browser (800 wide, dark, English) on a U1
with Generic ASA: its fields and note, a length of 300 mm refused in the
reference's words ("A band 300 mm long makes a test 310 mm long, … Use at
most 250 mm."), and 140 mm making the project "Ironing flow test", the
test in the middle of the plate. Not seen: the text close up, the slice in
the page (the session's test slices it), light mode, another language.

The dialogs of Max flowrate, VFA, the two input shaping tests and
Cornering were seen in the browser at 1280 dark, English (the pane drew
them at 800 wide), and at 900 light, German, opened from the menu, which
shows the four on and Stringing and Ironing flow off; VFA's check said its
lowered layer height for the U1's PLA (12 mm³/s: 0.12 mm) and made the
project. (Ironing flow was not built then; it is now, below.)

Checked: the engine's test slices "Pass 1" on a U1 and reads back that
each tile's top surface feeds its own flow (+10%, -20%, +5% against
`flowrate_0`, the median per mm within 0.2%), ten layers, and no note of
anything not followed; the session's test makes all four (their names,
the settings shown changed, the tile counts 9, 10, 11 and 16), slices
"Pass 1", saves it and undoes it. The project saved was then sliced by the
reference (`edge-parity`, the pin's build): the same 10 layers, the top
surface 18.24 m in both, every feature's length within 0.6% (sparse
infill), speeds, widths and flows the same; the spiral in the middle of a
tile 669.04 mm there and 669.08 here, from the same middle point; travel
+10% here (the order objects are visited in, which is not this test's).

Checked by the engine's tests (`crates/edge-engine/tests/calib.rs`: the
G-code of a U1 and of a Marlin printer read back, the value at each layer
against the reference's formula worked by hand) and the session's
(`src/api/calib.rs`). The reference's command line cannot make these
prints (it has no calibration options), so no file of its is compared.

The two lists of what may be set where, the pages' (the reference's tabs,
`settings_pages.json`) and the engine's (`PrintObjectConfig` and
`PrintRegionConfig`), agree but in two ways. `fuzzy_skin_skip_overhangs`
(object, part, range) and `independent_support_layer_height` (object) are
in the engine's and not the pages': they are not in
`Preset::print_options()`, so the reference's tabs do not offer them,
while its slicer reads them from a file that sets them; the pages follow
the reference's tabs and offer neither. The 13 part support keys of
`part_support_keys()` on the pages (`support_interface_top_layers` and the
rest; EdgeSlicer's support groups) are object-level in the engine's list:
the reference's tab offers them on a part, so the pages do, and the engine
notes them set there as not followed, which is what it does.

## 13. Prepare as an editor

Read from `GLCanvas3D.cpp` (`_init_main_toolbar`, `on_mouse`, `do_move`,
`do_rotate`, `do_scale`), `Gizmos/GLGizmoMove.cpp`, `GLGizmoRotate.cpp`,
`GLGizmoScale.cpp`, `Gizmos/GizmoObjectManipulation.cpp`,
`GUI_ObjectList.cpp`, `ObjectDataViewModel.cpp`, `GUI_Factories.cpp`,
`PartPlate.cpp`, `Plater.cpp`, `Selection.cpp`, `Utils/UndoRedo.cpp`,
`libslic3r/Arrange.cpp` and `Jobs/ArrangeJob.cpp`.

Before this pass Prepare showed a file; the engine sliced the file as it was
saved. Now each open project holds a model that can be changed, and a slice
is of that model.

### The model, in the engine and in the session

| C++ | Where | Here |
| --- | --- | --- |
| A project is a `Model` of `ModelObject`s, each with `ModelInstance`s that carry a transform, and a `PartPlateList` that says which instance is on which plate | `libslic3r/Model.hpp`, `PartPlate.cpp` | **added**: `edge_engine::Model` (`crates/edge-engine/src/model.rs`): plates, objects, each object's copies. It knows nothing of a window. `Model::open` reads a file, `Model::place` gives what `prepare` takes |
| An instance is kept in the canvas's coordinates; when the plates are laid out anew (another bed, a plate more or fewer) every instance is moved with its plate | `PartPlateList::update_all_plates_pos_and_size`, `PartPlate::set_pos_and_size` | **differs**: a copy is kept in its own plate's coordinates and belongs to a plate or to none, so nothing has to be moved when the plates are laid out anew. The scene's coordinates (the first plate at 0, 0, the others in the reference's grid for the printer's bed) are worked out when the scene is asked for, and an edit is given in them |
| — | — | **added**: an untouched model slices to the bytes its file does. `Model::place` and `Opened::place` share one path (`load::placed`), each plate keeping the origin the file measures it from; checked to the bit for every plate of `mcbrim_test.3mf`, for `twopart_groups.3mf` and for a bare STL (`tests/model.rs`), and the G-code the app exports for an unedited project is the CLI's byte for byte |
| A bare model (an STL) is put in the middle of the bed when it is added | `Plater::load_files`, the arranger | **added**: a bare model is shown and sliced in the middle of the bed, as before, and its first edit gives it that place for good (`Model::settle`, `Loaded::placed`), with a plate to stand on. A file without plates gets its one plate the same way |
| An instance that has moved stays on its plate while its box reaches over any of the plate; else it goes to the first plate it reaches over; else it is on none | `PartPlateList::notify_instance_update` l.5026, `PartPlate::intersect_instance` l.2557 | **added** (`Model::set_transforms`). **differs**: by the box round its printed material on the ground; the reference takes the box of its convex hull, height included |
| What is on no plate is not sliced | `PartPlate::obj_to_instance_set`, the "unprintable plate" | **added**: it is in no plate's list (`plates[].objects`), counts for no plate's filaments, and the list has it under "Outside" |
| An instance over the edge of its plate stops the plate from being sliced: "An object is laid over the boundary of plate or exceeds the height limit. Please solve the problem by moving it totally on or off the plate, and confirming that the height is within the build volume." | `Plater::validate_current_plate` l.30333, GLCanvas3D.cpp l.4920 | **added**: the same words over the stage while the plate shown has such an object (`placings[].over`), and from `slice`, which refuses the plate. What reaches out of the plate is drawn darker (**had**). An object higher than `printable_height` counts alike |
| An object wholly off its plate is left out, and the plate prints without it; of a project opened, each object goes to the plate it stands on, whatever the file lists | `ModelInstance::calc_print_volume_state` Model.cpp l.4599, `PartPlateList::reload_all_objects` PartPlate.cpp l.5555 | **added**: one listed on another plate than it stands on goes to that one at opening (`Model::join_plates`). One that stands on none (or not on the bed of the printer chosen since) is under "Outside", its plate slices without it, and a note over the stage and among the print's notes names it ("Off the plate, so left out of the print: …"), which the reference does not say; the first edit takes it off the plate (`Model::take_off_strays`) |
| With "No sparse layers" (`wipe_tower_no_sparse_layers`), a plate where the toolhead, down on the lower tower, would meet an object stops the plate from being sliced: "The relative position of the model and the prime tower does not meet the requirements of the \"No sparse layers\" feature. Please adjust their relative positions, lower the model height, or turn off \"No sparse layers\"." | Print.cpp `compacted_wipe_tower_clearance_valid` l.2083, `validate_compacted_wipe_tower_clearance` l.2151 | **added**: `slice` refuses the plate with the same words (the engine's two checks, before and after the tower is planned); the setting is followed, no longer a note. The rings round the tower, the outlines of the objects and the height limit plane are drawn on the plate, while something is dragged and where an object is in the way, and the words come over the stage as advice: the tower's size is an estimate there, so that "Slice" stays on. **not yet**: the tower itself in Prepare, and dragging it |
| What the plate would be refused for by where its objects stand, before it is sliced: too close or too tall printed by object ("%1% is too close to others, and collisions may be caused.", "%1% is too tall, and collisions will be caused."), on an area the printer keeps clear ("%1% is too close to exclusion area, there may be collisions when printing.", Copy and Mirror mode's halves among them); layer by layer an object in another's outline (" is too close to others, there may be collisions when printing.") | Print.cpp `Print::validate`, `sequential_print_clearance_valid`, `layered_print_cleareance_valid`, Plater.cpp `update_background_process` | **added**: over the stage at rest and while an object is dragged (`held`, `clearances`), and "Slice" off for the plate; the last one is a warning only, as there. Not said: "Model too close to bed boundary. Disable spiral lifting or keep at least 3.5mm gap to avoid collision.", which comes there whatever the lift and though such a lift is made a plain one near the edge, here as there. **not yet**: the prime tower on such an area or too close to an object, and what one nozzle of two does not reach, which the slice says |
| What was moved, turned or sized is stood on the bed again: an instance that stood on the bed stands on it after a turn or a new size; one left in the air after a move is brought down; one that was sunk stays sunk | `GLCanvas3D::do_move` l.7029, `do_rotate` l.7153, `do_scale` l.7296 | **added** (`Model::stand_in_scene`) |
| Moved down, an object is sunk into the bed and stays there, 0.05 mm of it over the bed at the least; moved up over the bed it comes down to it again, unless "Auto-Drop" is off. What is under the bed is not printed. The same for a part moved down in its object | AutoDrop.cpp `auto_drop_shift`, Selection.cpp `ensure_not_below_bed` l.3369 | **added** (`crates/edge-engine/src/sunk.rs`): a `transform` that only moves a copy is a move, any other a turn or a new size, by the rule above. **differs**: the object's other copies stay at their height, where the reference moves them with it (`synchronize_unselected_instances`), as with Rotate and Scale here |
| A sunk object on its plate: arranging moves it in X and Y alone, by the outline of all of it; "Lay on face" and "Auto orient" put it on the bed, and one with "Auto-Drop" off as well; for being over the plate's edge only what is over the bed counts | `get_arrange_polygon` Model.cpp l.4527; `do_rotate` l.7501 ("Gizmo-Place on Face"), OrientJob.cpp l.237; PartPlate.cpp `check_outside` l.2630 | **added** |
| A project's objects as they are opened: one that hangs over the bed or lies wholly under it is stood on it, a sunk one stays sunk, one of several parts is only lifted out from under the bed, and one with "Auto-Drop" off (`auto_drop="0"`, kept when saved) stays where it is; every object of any other file, and what is added to a plate, is stood on the bed | `ModelObject::ensure_on_bed` (Model.cpp l.2205), Plater.cpp l.16642, bbs_3mf.cpp l.2703 | **added** (`Model::open_in_window`, `open_to_add`). "Auto-Drop" is turned on and off in an object's menu ("Measure and Assemble") |
| An object is made of volumes (`ModelVolume`): model parts, negative volumes, modifiers, support blockers and enforcers (and Precise Seam's), each with its own mesh, its transformation within the object, name, config (`extruder` among it) and paint; every instance of the object has them alike | `libslic3r/Model.hpp` | **added**: each part of a `Shape` has a number that stays its own (`Shape::part_ids`), and the model edits parts (`Model::set_part_filament`, `rename_part`, `remove_parts`, `set_part_transforms`, `mirror_parts`, `split_part`, `set_part_kind`, `add_part`, `add_generic`, `add_from`). The 3MF reader now gives a part's own filament (`Part::own_filament`), the settings its metadata carries (`Part::settings`, kept and not read by a slice) and the object's own filament (`Object::filament`). A part moved within its object is sliced where it then is, in its filament; an untouched project slices as before, byte for byte |
| A change to what is on a plate lets go of that plate's slice and no other | `PartPlate::update_slice_result_valid_state` | **added**: each plate has a `PlateStamp` (what its slice depends on: the shapes on it, where each stands, whether it is printed, the plate's place and first-layer order); an edit lets go of the slices whose stamp changed and calls a running slice off. A name is not in it: renaming keeps a slice. **differs**: taking a plate away numbers the later ones anew, and their slices go, the plate's number being in what is sliced (the prime tower's place) |

### `scene_edit`

One call makes every edit: `scene_edit { project?, op, … }`. It answers
`{ project, scene, done, made, note }`, so the page shows what came of it
without asking again. What cannot be done is an error and changes nothing.
The names in the last column are the reference's own for the step in its
undo history.

| `op` | Takes | Does | Step |
| --- | --- | --- | --- |
| `transform` | `copies: [{ id, matrix }]` (sixteen numbers, column by column, in the scene's coordinates), `name?` | stands each copy where its matrix puts it, then settles its plate and stands it on the bed | `name`: "Move Object" (a drag), "Gizmo-Move", "Gizmo-Rotate", "Gizmo-Scale", "Set Position", "Set Orientation", "Set Scale", "Tool Move" (the arrow keys) |
| `delete` | `copies: [id]` | takes copies away; an object whose last copy goes, goes | "Delete selected" |
| `rename` | `object`, `name` | | "Rename Object" |
| `printable` | `copies: [id]`, `value` | | "Set Printable" / "Set Unprintable" |
| `reorder` | `object`, `to`; `part?` | the object to the place of object `to`, which is on the same plate; with `part`, that part to the place of the object's part `to`, of the same type | "Object order changed" |
| `set_apart` | `copies: [id]`, of one object with several | they become an object of their own, where they stand; all of them named, each after the first its own | "Instances to Separated Objects" |
| `auto_drop` | `objects: [id]`, `value` | "Auto-Drop" of the objects; turned on, what hangs over the bed is stood on it | "Turn Auto-Drop on" / "Turn Auto-Drop off" |
| `drop` | `copies: [id]`, `parts?: [id]` (of the one copy named), `shift?` | "Drop": the copies, or the parts within their object, move along Z together until the lowest point of them touches the bed, also with "Auto-Drop" off; `shift` for the list's mark | "Move Object" / "Shift objects to bed" |
| `assemble` | `copies: [id]` | the objects of the copies made one, "Assembly", each part where it stood; an object of a cut is refused | "Assemble" |
| `auto_fit` | `copies: [id]` | "Auto-Fit Assembly": of the first copy named of each object, the largest stays and each other is put to it by what goes together best (a rim or shaft by its radius, a ball, a face by its size), then they are assembled; one with nothing that fits is left alone; `made` is the copy, `note` says how many. No step when nothing fitted. An object of a cut is refused | "Auto-Fit Assembly" |
| `filament` | `object`, `filament` (from 1) | every printed part of the object takes it, as the reference clears the parts' own choice; what is painted on it stays | "Change Filament" |
| `add` | `path` or `brought` (the number of files read by `bring_begin`), `plate?` | adds the files' objects to the plate (the one shown), a project file's with their settings or without (`bring_begin`) | "Import Object" / "Import Objects" |
| `convert_units` | `objects: [id]`, `parts?: [id]` (of the one object named), `unit`: "inches" or "meters", `back` | the objects or parts as many times larger, or smaller with `back` | "Convert from imperial units", "Revert conversion from meters", … |
| `reload` | `all: true`, or `objects: [id]`, or `object`, `parts: [id]`; `found?: [{ from, to? }]` (the files picked for the ones not found: `from` as `reload_files` told it, no `to` to leave it) | the parts read from their files again; `notice` for what could not be read or kept | "Reload from disk", "Reload all" |
| `replace` | `object`, `part`, `path`, `step?` | the file's one part in this one's place | "Replace with STL" |
| `filaments` | `objects: [id]`, `filament` (0: the default) | the filament of the objects' printed parts; a modifier keeps its own | "Change Filaments" |
| `clone` | `copies: [id]`, `plate?`, `count?` (1), `arrange?` | `count` new objects for each, alike in shape, name, turn and size, at the nearest free place; with `arrange`, their plate laid out anew | "Clone" |
| `paste` | `plate?`, or `copy` for parts | what `clip_copy` took last, from whichever project: objects at the free place nearest where they stood, when the plate has the number of theirs, else nearest the middle, at the height they had; parts into the object of `copy`, where they are in the object they are of, when that is the same or one alike turned and sized alike, else together beside it. Filaments the project has not become filament 1, which `note` says. `made` is the new copies, `parts` the new parts | "Paste From Clipboard" |
| `fill_bed` | `copy`, `values` (as the call `fill_bed` answers them) | the copy's plate (for one on none, the plate shown) filled with copies, each an object of its own; `note` where there is room for none, and no step | "Arrange" |
| `add_plate` | — | a plate after the last, which is then the one shown | "add partplate" |
| `delete_plate` | `plate?` | takes a plate away, not the last one | "delete partplate" |
| `arrange` | `plate?`, or `all: true`, or `copies: [id]` | arranges one plate (the one shown when none is named), every plate, or the copies named around what else stands on their plates, with the options beside the Arrange button and the project's settings (see "Arrange" below); `note` says what fitted no plate ("Arranging is done but there are unpacked items. Reduce spacing and try again.") and what has no size ("Object %s has zero size and can't be arranged.") | "Arrange" |
| `orient` | `plate`, or `copies: [id]` (none: nothing selected) | "Auto orient" (section 13, "Auto orient"): the copies on the plate, or every copy of the objects of the copies named, or with none named every copy not on a locked plate, each turned the way up the reference's orienter finds best and stood on the bed. Refused, nothing changed: "This plate is locked.\nCannot auto-orient on this plate.", "All the selected objects are on a locked plate.\nCannot auto-orient these objects." Nothing turned is no step (`done` null) | "Orient" |
| `mirror` | `copies`, `axis` (`x`, `y`, `z`) | mirrors the copies along that axis of the scene, about the middle of the box round them, and stands them on the bed; the mirror is kept in each copy's transform | "Mirror Object" |
| `split_objects` | `object`, `keep_heights?` | "Split to objects": an object for each piece of the object's one mesh, or for each of its printed parts; each has a copy wherever the object had one, on the same plates, standing where its piece stood (brought down to the bed when it was in the air, unless `keep_heights`; `split_asks` says whether to ask); `made` is the new copies. `note` says when modifiers or negative parts were left out. Refused, nothing changed: "The selected object couldn't be split." | "Split to Objects" |
| `split_parts` | `object` | "Split to parts": the object's one part becomes a part for each piece of its mesh. Refused: "The target object contains only one part and can not be split." | "Split to parts" |
| `lay_on_face` | `copy`, `normal` (three numbers, a face's from `scene_faces`) | turns the copy so that face points straight down, about the middle of its box, and stands it on the bed | "Gizmo-Place on Face" |
| `part_filament` | `object`, `parts: [id]`, `filament` (from 1; 0 or null: "default", the object's) | a part's or a modifier's own filament | "Change Filament" |
| `part_rename` | `object`, `part`, `name` | | "Rename Part" |
| `part_delete` | `object`, `parts: [id]` | takes parts out; refused for the last printed part: "Deleting the last solid part is not allowed." When one part is left, its own filament becomes the object's | "Delete part" |
| `part_separate` | `object`, `parts: [id]` | an object made of the parts, where they stood, beside every copy | "Assemble Separately" |
| `part_merge` | `object`, `parts: [id]` | "Merge into Single Part": the parts, two or more of one type, made one part, "Merged Parts", where they stood, their paint kept, with the last one's filament and settings, before the others of its type; `part` in the answer is its number. Refused for an object of a cut | "Merge" |
| `apply_transform` | `copies`, or `object` and `parts: [id]`; `rotation`, `scale`, `position` (parts alone), each a tick | "Apply Transform...": what is ticked of how the copies are turned and sized, or the parts in their object, put into the mesh, so that it starts again from no turn and 100 %; nothing moves. The first copy named of each object gives what; the others stay as they are seen. A mirror stays. A text, a drawing, a connector and a part with a texture are left as they are, moved with their object. `note` and no step when there was nothing. Refused for an object of a cut | "Apply rotation and scale", "Apply rotation", "Apply scale", "Apply position", "Apply transform" |
| `override_paint` | `object`, `parts: [id]`, `value` | "Override paint" of modifiers: inside them their filament takes the place of what is painted; off, the setting is taken away | "Override paint on" / "Override paint off" |
| `part_transform` | `object`, `parts: [{ id, matrix }]` (each part's own coordinates to the object's), `name?` | sets where parts stand within their object, in every copy of it, then stands each copy on the bed again | as `transform` |
| `part_mirror` | `copy`, `parts: [id]`, `axis` | mirrors parts along an axis of the scene, as they stand in that copy, about the middle of the box round them | "Mirror Object" |
| `part_split` | `object`, `part` | "Split" of a part: a part for each piece of its mesh, in its place, each given the filament it printed in as its own. Refused: "The target object contains only one part and can not be split." | "Split to parts" |
| `part_type` | `object`, `parts: [id]`, `kind` (`part`, `negative`, `modifier`, `support_blocker`, `support_enforcer`, `precise_seam`), `seam?` (`precise_seam_center`, `_left`, `_right`, `_enforced`, `_blocked`, `_neutral`) | "Change type"; refused for the last printed part: "The type of the last solid object part is not to be changed." | "Change part type" |
| `part_add` | `object`, `kind`, `seam?` as above, and `path` (a file, "Load...") or `shape` (`Cube`, `Cylinder`, `Sphere`, `Cone`, `Disc`, `Torus`) with `size?` (mm, as `primitive` lists them; its own without), `copy?` | adds a part; `part` in the answer is its number | "Load Part" / "Load Modifier", "Add primitive" |
| `brim_ears` | `copy`, `ears`: [[x, y, radius], …] in the scene, `name` (the step: "Add brim ear", "Delete brim ear", "Change brim ear radius", "Move brim ear") | puts these ears on the copy's object in place of those it has; one put twice counts once | as `name` |
| `brim_ears_auto` | `copy`, `max_angle`, `detection`, `radius` | adds an ear at each corner of the first layer sharp enough; an error when there is none | "Auto generate brim ear" |
| `primitive_add` | `shape`, `size?`, `plate?` (the one shown without) | adds the shape as an object named after it, at the free place nearest the plate's middle | "Add Primitive" |
| `plate_rename` | `plate?`, `name` (empty: none; at most 250 characters) | names a plate; the same name again is no step (`done` null) | "Rename Plate" |
| `plate_lock` | `plate?`, `value` | locks or unlocks a plate | "lock partplate" |
| `plate_settings` | `plate?` and, each null or left out for the project's, `bed_type` (one the printer takes), `print_sequence` (`by layer`, `by object`), `spiral_mode` (true, false), `first_layer_sequence` (filament numbers, each once), `other_layers_sequence` (`[{ begin, end (null: "End"), order }]`, layers from 2) | what the plate sets for itself ("Customize current plate"); refused, nothing changed, with "Please input layer value (>= 2)." and the like | "Plate Settings" (the reference takes no snapshot before aceRage/EdgeSlicer#978) |
| `plate_front` | `plate?` | "Move plate to the front": the plate is plate 1 and the one shown, the others one back each | "move plate to the front" |
| `plate_duplicate` | `plate?` | "Duplicate Current Plate": a plate after the last with a new object for each object with copies on the plate, each copy where it stood on its plate; the new plate is shown; `made` is its copies | "Duplicate Current Plate" (the reference takes no snapshot before aceRage/EdgeSlicer#978) |
| `cut` | `copy`, `plane` (as `cut_section` takes it; the normal points into the upper part), `keep_upper`, `keep_lower`, `place_on_cut_upper`, `place_on_cut_lower`, `flip_upper`, `flip_lower`, `to_parts`, `thickness` (0 to 20 mm), `thickness_from` (`centred`, `above`, `below`), `sides` (a piece given to the other side), `groove` (a dovetail, with its `init`), `editable` ("Keep cut editable", on unless false), `amend` ("Edit cut": one step with putting the cut back), each left out as the tool starts | the copy's object cut by the plane (section 13, "Cut"); `made` is the copies of what it made; `note` says how many of the cut's outlines could not be closed on an open mesh. Refused, nothing changed: "Select at least one object to keep after cutting.", "Cut plane is placed out of object" (Cut to parts with nothing on either side), a plane that is not one | "Cut by Plane" |
| `cut_forget` | `object` | "Invalidate cut info": every piece of its cut an object like any other, their connectors parts like any other | "Invalidate cut info" |
| `cut_edit` | `copy` | the halves of the cut that made the copy's object put back as the object was (section 13, "Cut"); `made` is its copy, `recipe` the cut as `cut_recipe` answers it with `missing` (fewer halves left than the cut made). Refused, nothing changed, for an object whose cut was not kept editable or cannot be made here | "Edit cut" |
| `item_set` | `object`, `part?` or `range?`, `key`, `value` (null: given back to what is over it); `flow` and `nozzle` as `item_settings`: which value of a list is set, the others kept; `every`: all of them, and a value equal to the one over it is taken away, as the table does | an object's, a part's or a height range's own setting (Tab.cpp `TabPrintModel::on_value_change`): checked as the global pages check it, kept in the shape the value over it has (a list for each nozzle flow stays one), written as the reference serializes it. Refused, nothing changed: a key that kind of item may not set (`layer_height` on a part: "layer_height cannot be set on a part"), a value the option does not take, a negative part, a support blocker or enforcer or a Precise Seam part. The same value again is no step | "Change Option `key`" |
| `item_reset` | `object`, `part?` or `range?` | takes away every setting of the item's own that its pages offer (`reset_model_config`; the list's mark) | "Reset Options" |
| `range_add` | `object`, `range?` | without `range`, "Height range Modifier" on an object without ranges: 0 to 2 mm, the object's layer height (else the project's) and filament 0 (`get_default_layer_config`); one with ranges is left as it is, but for one whose ranges are all a "Color Pattern..."'s: 2 mm on the last. With `range`, "Add height range" after that range (`add_layer_range_after_current`): after the last, 2 mm on its top; into a range starting at its top, that range split as the reference splits it; into a gap of a layer or more, the gap. Refused where there is no room ("There is no room for another height range after this one.", the reference doing nothing without a word) | "Add layers"; "Add height range" (the reference's snapshot is unnamed) |
| `range_set` | `object`, `range`, `min_z?`, `max_z?` | a range's heights (`edit_layer_range`): a bottom at or over the top takes the top half a millimetre over it, as GUI_ObjectLayers.cpp does; a top at or under the bottom, a range over another's heights, a height that is not a number or is under the bed are refused | "Edit height range" (the reference's is unnamed) |
| `range_delete` | `object`, `range` | | "Remove height range" |
| `range_filament` | `object`, `range`, `filament` | the filament a range prints in, 0 for "default", the object's (`update_filament_in_config`) | "Change Filament" |
| `pattern_set` | `object`, `input` (as `color_pattern`), `pattern?`, `objects?` | a color pattern on the object, or its pattern `pattern` made again, and a new one on each of `objects` by its own height and layers; every height range the bands lie over goes. An object no band fits in is left out and named in `note` | "Color Pattern" |
| `pattern_remove`, `pattern_detach`, `pattern_reset` | `object`, `pattern` | the pattern's menu. The reset puts back the bands changed by hand alone, or makes the whole again where the layer height or the filaments are others | "Remove Color Pattern", "Detach Color Pattern", "Reset Color Pattern bands" or "Reset Color Pattern" |
| `support_group_set` | `object`, `parts: [id]`, `to` (`none`, `new`, `group`, `set`), `name` for the last two | puts parts and modifiers in a support group with its settings, or out of theirs | "Support group assigned", "Support group cleared" |
| `support_group_rename`, `support_group_delete`, `support_group_reapply` | `object`, `group`; `name` | the buttons of "Support groups" | "Support group renamed", "Support group deleted", "Support set re-applied" |
| `support_group_apply` | `name` of a support set | its values for every group of that name, in every object ("Apply to Groups") | "Support set applied to groups" |
| `profile_reset`, `profile_adaptive`, `profile_smooth`, `profile_strokes` | `object`; `quality` (0 to 1); `radius` (1 to 10), `keep_min`; `strokes: [{ z, action (increase, decrease, reduce, smooth) }]`, `band_width?`, `strength?` | "Variable layer height": the object's profile taken away, made adaptive, smoothed, or changed by a drag over the bar (GLCanvas3D.cpp `LayersEditing`); nothing to reset is no step | "Variable layer height - Reset", "- Adaptive", "- Smooth all", "- Manual edit" |

`arrange` leaves a locked plate as it is when every plate is arranged, and
refuses one alone: "This plate is locked.\nCannot auto-arrange on this
plate." Arranging every plate leaves alone too a plate whose own print
sequence is not the project's, as the reference does (ArrangeJob.cpp
`prepare_all`).

### Undo and redo

| C++ | Where | Here |
| --- | --- | --- |
| A snapshot of the model, the plates and the selection is taken before each change, named for the change; Ctrl+Z and Ctrl+Y (Cmd+Shift+Z on a Mac) and the arrows in the title bar go back and forth, each with the list of steps under it | `Plater::take_snapshot`, `Plater::undo` / `redo`, `Utils/UndoRedo.cpp` | **added**: `undo` and `redo`, for each project its own history (`src/api/edit.rs`). A step is the model before the change; a model is cheap to keep because the meshes are shared. Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z, and two buttons whose tooltip names the step ("Undo [Ctrl+Z]", then the step). **differs**: the buttons are in Prepare's toolbar, there being no title bar. **not yet**: the list of steps to jump several at once |
| The history is kept while it fits in a tenth of the machine's memory, at most 1 GB | UndoRedo.cpp `StackImpl` l.551 | **differs**: the last 200 steps |
| A new change forgets what was undone | `Stack::take_snapshot` | **added** |
| Selecting is a step too ("Selection-Add Object") | Selection.cpp | **differs**: only edits are steps; what is selected stays selected while it is still there |
| The settings are not in the history: a preset or a setting changed is not undone by Ctrl+Z | `Plater::priv::take_snapshot` (the model, the plates, the gizmos; the presets are not serialized) | the same: the history holds the model only. A process setting set by hand, a preset or a bed type is neither a step nor taken back by one, and an edit does not touch it (tested). An object's, a part's and a height range's own settings are the model's, and each change of them is a step, as the reference snapshots them ("Change Option %s", "Reset Options", "Add layers", "Remove height range") |
| The filament list is not in the history either: adding, removing, deleting, merging, a colour and "Apply All" take no snapshot, while what a deletion renumbers in the model is in the model the history holds | Plater.cpp `on_filaments_change`, `on_filaments_delete`, `Sidebar::delete_filament`, `on_filament_color_changed` | **differs**: each is one step ("Add one filament", "Remove last filament", "Delete this filament", "Merge with", "Change Filament Color", "Apply All"), the model and the filaments' presets and what is set over them taken back together, and the filament changes at layers with them. Undoing a deletion in the reference gives the objects their old numbers against the shorter list, which is what keeping them apart comes to. Picking one row's preset stays as before, no step, as in the reference |
| Undoing back to the state that was saved leaves the project unmodified | `Plater::is_project_dirty` | **added**: the project is unsaved while its model is not the one it was opened with |

### Selection

| C++ | Where | Here |
| --- | --- | --- |
| A click selects an instance; Ctrl adds or takes away; a click on nothing or Esc lets go; Ctrl+A selects all | GLCanvas3D.cpp l.6423–6551 | **had** (section 9); now by the copies' `id`, so what is selected survives every edit that leaves it there. Shift adds as Ctrl does |
| Del or Backspace deletes what is selected | `Plater::remove_selected` l.25120, GUI_ObjectList.cpp l.4586, GLCanvas3D.cpp l.5741 | **added**; on macOS, whose Edit menu has no such entry, by the 3D view, after the tools with a use of their own for the key |
| The list and the canvas show one selection | `ObjectList::update_selections`, `update_selections_on_canvas` | **added**, both ways, parts as well as objects |
| Selection modes: instances or volumes, one at a time; Alt picks the volume mode for a click (`set_volume_selection_mode(evt.AltDown() ? Volume : Instance)`), Alt+Shift adds a volume of the same instance or takes it away | GLCanvas3D.cpp l.6444–6510, `Selection::add_volumes` | **added**: Alt with a click selects the part under the pointer (picked by drawing that copy's parts each in a colour of its own), Alt+Shift adds or takes away a part of the same copy, a click without Alt selects the object again. The part is marked as the object is, its outline and the corners of its box. Parts are of one object; while they are selected, nothing else is |
| The right button: the menus of an object, of several, of a part, of several parts, of a plate and of the empty bed | `GUI_Factories.cpp` `create_extra_object_menu`, `create_bbl_part_menu`, `multi_selection_menu`, `create_plate_menu` | **added**, grouped otherwise than there, whose menus run to some forty rows with several twice. One order for all: what only this one has ("Edit SVG", "Edit cut..."); the thing as a whole ("Rename", "Clone", "Fill bed with copies", "Assemble", for several objects "Auto-Fit Assembly"; "Change type", "Separate", for several parts "Assemble Separately" and "Merge into Single Part"); how it prints ("Change Filament", a modifier's "Override paint", "Print settings" with the process, the table, ranges, support groups, colour and flush options, "Printable"); where it stands and its shape ("Position" with "Center" and "Drop", "Mirror", "Split", "Shape" with "Repair/Remesh" and, for an object of a cut, "Invalidate cut info", and "Apply Transform...", "Add"); "Visibility" and "File"; "Delete" (Del) alone. "Set as an individual object" ("Set as individual objects" with every copy selected) is for copies of an object that has more than one, as a project file can bring them. The empty bed's ends with "Show Labels". What can never apply is not shown; what is off says why |
| Ctrl+C / Ctrl+V copy and paste objects; Ctrl+K "Clone" asks how many | `Plater::copy_selection_to_clipboard` l.29941, `paste_from_clipboard`, `clone_selection` l.29965 | **added**: Ctrl+C keeps what is selected as it is then, objects or parts of one; Ctrl+X takes it away besides; Ctrl+V puts the objects on the plate shown, or the parts into the object selected. **differs**: the clipboard is the session's, one for all its open projects, so that objects and parts go from one to another (in the reference each project's view has its own); several copies of one object are pasted beside each other, not all in one place; parts pasted into an object that is turned or sized stand beside it, not off by its turn |
| A clone or a paste is put on a free place found by the arranger | `Plater::find_new_position` l.16128, `Selection::paste_objects_from_clipboard` l.3384 | **differs**: the free place nearest what it was made of, by the boxes round the copies, 6 mm apart; beside the plates when the plate has no room |

### The object list

In the sidebar, under "Objects" (`ui/objects.js`). In the C++ the list is
what the Process section shows when its switch is on "Objects"; here it has a
section of its own, always shown, and its selection is what the Process
section's "Objects" shows the settings of. It stands before the Process
section, where the C++ shows it too (at the head of Process).

| C++ | Where | Here |
| --- | --- | --- |
| A tree: each plate ("Plate 1", with its name), under it the objects on it, under an object its parts, its instances when it has several, its layer ranges; what is on no plate under "Outside" | `ObjectDataViewModel.cpp` l.523, l.563 | **added**: plates, objects, instances ("Instance 1"), "Outside"; an object of several parts lists each part under it, before its instances: the mark of its kind, its name, what it is in the tooltip ("Part", "Negative Part", "Modifier", "Support Blocker", "Support Enforcer", "Precise Seam"; a part that is not printed is quiet and slanted) and, for a part or a modifier, its filament. A file without plates lists its objects alone. **not yet**: layer ranges |
| A part's row: a click selects the volume; Ctrl and Shift add parts of the same object; mixing kinds is refused with "Selection conflicts" ("If the first selected item is an object, the second should also be an object.", "If the first selected item is a part, the second should be a part in the same object.") | `ObjectList::selection_changed`, `check_last_selection` l.5619, `fix_multiselection_conflicts` | **added**: the same rules and words, said in the status line; nothing changes. A part is selected as it stands in the first copy the row is under |
| A part's "Fila.": "default" and each filament (`BitmapChoiceRenderer`); "default" follows the object's filament; a part without its own shows the object's number; the object's own choice clears its parts' (`set_extruder`) | GUI_ObjectList.cpp l.777–810, l.1205–1226, ExtraRenderers.cpp l.320 | **added**: a list on a part's and a modifier's row, "default" first; closed, it shows the number the part then prints in. The object's list still sets every part, as before |
| Renaming a part: a double click on its name, or F2 ("Rename Part") | `ObjectList::rename_item`, `update_name_in_model` l.1250 | **added**, as an object's name |
| Columns "Name", printable (a mark to click), visibility, "Fila." (a list of the project's filaments, each with its colour), the marks for support paint, colour paint, sinking, settings | GUI_ObjectList.cpp l.445–510 | **added**: "Name", printable, "Fila."; the mark of the sinking column after the name (`heightMark`): "Auto-Drop" off, which a click turns on, else sunk, which a click brings up to the bed. An object whose parts print in several filaments shows "…" until one is chosen for all of it. What "Visibility" has as a ghost or hidden is marked by its word ("What an object's menu also has", below). **not yet**: the marks for support and colour paint |
| A click selects; Ctrl and Shift select several | `ObjectList::selection_changed` | **added** |
| What is selected is said on the stage: "Object name" or "Part name", "Size", "Volume", "Triangles"; of several their number | Plater.cpp `show_object_info` | **added**: one quiet line at the foot of the stage, in inches with "Units" Imperial. The size and volume are of what is printed of an object, no modifier with them |
| Where the keys go when the list is drawn anew (a name taken, a filament chosen) | the list keeps them | **differs**: to the plate, so that Tab changes to the preview at once; a person who walks the list by the keyboard stays on the control they were on |
| A double click on the name, or F2, renames in place; an empty name leaves the name as it was; `<>:/\|?*"` are not allowed | `ObjectList::rename_item` l.6307, `update_name_in_model` l.1233 | **added**: Enter takes the name, Escape or an empty name leaves it. **not yet**: the characters that are not allowed (nothing is written under an object's name yet) |
| The plate's row: a click shows the plate; its menu | `ObjectList::OnContextMenu`, `create_plate_menu` | **added**: a click shows the plate; the right button opens the plate's menu: "Add", then its objects ("Select All" to "Delete All"), then the plate ("Edit Plate Name" to "Print history"), then "Delete Plate"; a cross at the row is "Remove current plate (if not last one)" |
| Dragging a row: an object to the place of another on its plate, a part to that of another of its object and type | `ObjectList::OnBeginDrag`, `can_drop` l.1968, `OnDrop` l.2069 | **added**; Alt+Up and Alt+Down do the same. Objects printed one after another go by the list then, and of parts of one kind that overlap the later one counts. The reference has no dragging onto another plate or into another object (`can_drop` refuses both) |
| An item's settings: the reference's settings rows under an item are gone (`NEW_OBJECT_SETTING`, GUI_ObjectSettings.hpp l.9); an item with settings of its own has an icon in the editing column ("Click the icon to reset all settings of the object"), a click on which takes them all away without asking ("Reset Options") | GUI_ObjectList.cpp `add_settings_item` l.4180, l.699, l.1582; ObjectDataViewModel.cpp l.219 | **added** (eighteenth pass): the mark after the name of an object, a part or a range with settings of its own that its pages offer, the same tooltip, a click taking them away (one step). A range's layer height, which every range carries, does not count |
| Copying an item's settings (Ctrl+C / Ctrl+V on a settings row, `copy_settings_to_clipboard`) | GUI_ObjectList.cpp l.1379–1418 | not built, as in the reference: the rows they need are no longer made, so nothing reaches it (listed with the errors found) |
| "Layers" under an object, and a row for each height range: "Range 0.00-2.00 (mm)"; a click on "Layers" shows the ranges' heights, on a range its settings; a range's "Fila." | ObjectDataViewModel.cpp l.133, l.161; GUI_ObjectList.cpp `add_layer_root_item`, `add_layer_item` | **added**: "Layers" after the parts, each range under it a step in; a click selects the object in the scene and the row in the list. A range's "Fila." has "default" (the object's) and each filament (`range_filament`), and its layers print in it. **not yet**: the range drawn on the object in the scene, the right button's menu on a range (the reference has none) |

### Move, Rotate, Scale

The handles are drawn in the 3D scene by the page (`ui/scene-edit.js`), in
the axes' own colours; a handle under the pointer is lit. While a drag
lasts only what is seen changes; letting go makes one `scene_edit`.

| C++ | Where | Here |
| --- | --- | --- |
| "Move" [M]: arrows along X, Y and Z from the middle of what is selected; a drag moves along the arrow; Shift moves in steps of 1 mm | `GLGizmoMove3D::on_render`, `calc_projection` l.319, GLGizmoMove.hpp `m_snap_step` | **added**: the three arrows, the step with Shift. Down the Z one an object is sunk into the bed; lifted, it comes back to it when it is let go, unless "Auto-Drop" is off |
| "Drop" and "Auto-Drop" under the Move panel's fields, the switch for whole objects alone; "Drop" in the menus; the note on the Z field while "Auto-Drop" is on, in words of our own, as the reference's says a typed height is not kept, which one under 0 is; an arrow under each foot of the box round what is selected while it is off | GizmoObjectManipulation.cpp l.970, l.1225–1250, GUI_Factories.cpp l.3390, Selection.cpp l.2946 | **added** |
| Dragging the object itself moves it across the bed, wherever a tool is open or not; across to another plate, it is that plate's | GLCanvas3D.cpp l.6553–6608, `do_move(L("Move Object"))` l.6763 | **added**: across the plane at the height of the middle of what is held |
| The arrows move what is selected 10 mm; with Shift 1 mm | KBShortcutsDialog.cpp, GLCanvas3D.cpp l.5669 (`do_move(L("Tool Move"))`) | **added**. Presses that come faster than the session answers are added up, so none is lost |
| "Rotate" [R]: a ring for each axis round the selection, the radius the bounding sphere's and 5 mm; a drag turns about the axis; with the pointer between a third and two thirds of the radius the turn goes by eighths, from the ring to a tenth beyond it by 5° | `GLGizmoRotate::on_dragging` l.102, l.211–217 | **added**, with those regions. One object turns about its own middle, several about the middle of them all. **not yet**: the scale of ticks drawn round the ring, the readout beside the pointer (the fields show the angle as it goes) |
| "Scale" [S]: grips at the foot of the box, two for X and two for Y, one above for Z, and four at the corners for all three at once; the size goes with how far the pointer is drawn out from the middle; Shift goes by 5%; Ctrl keeps the far side where it is ("Single sided scaling") | `GLGizmoScale3D::update_grabbers_data` l.220, `calc_ratio`, `do_scale_along_axis` l.414 | **added**: the grips along the object's own axes and at its corners, the steps with Shift; several objects have the corners only and grow about their middle; with Ctrl (Cmd too) the far side, for a corner the far corner, stays and a corner leaves the height as it is. **differs**: several objects keep their proportions with Ctrl, as without it |
| Esc closes the tool before it lets go of what is selected; the tool's key again closes it | `GLGizmosManager::on_key` | **added** |
| With parts selected (the volume mode) the gizmos move, turn and size the parts within their object; `do_move` / `do_rotate` / `do_scale` set each volume's transformation and bring a flying instance down | GLCanvas3D.cpp `do_move` l.7029–7110, `do_rotate` l.7205 | **added**: Move (with an arrow along Z for a part: up or down within its object), Rotate and Scale act on the parts selected, and so does dragging with Alt; letting go makes one `part_transform`. While a drag lasts only the parts move on screen, in every copy of the object. "Lay on face" stays the object's (off while parts are selected), and so does which plate a copy is on |

### The number fields

A panel under the toolbar while a tool is open, titled "Object Operations"
as the reference's is. **Differs**: this and every other tool's panel
stands at the stage's right, where the reference draws it in the middle,
over the plate; it is moved by its header, and the view goes aside where
the object would be under it and comes back when the panel closes, unless
it was moved since (`ui/panels.js`). "Perform cut" stays in sight at the
foot of its panel however low the window is.

| C++ | Where | Here |
| --- | --- | --- |
| Move: a list "World" / "Object" ("Coordinate system used for transform actions."), X, Y, Z in the axes' colours, "Position" in mm | `do_render_move_window` l.795 | **added**. **differs**: in the world's coordinates X and Y are the middle of the box round what is selected, where the reference gives the instance's own origin (a model read here is not moved to stand about its origin), and Z the middle of that box too, or its lowest point with "Bottom-referenced Z position"; in the object's coordinates a number typed is how far to go along the object's own axis |
| Move: "Align" and "Distribute" along each axis, to the plate, to the object, or to what is selected, with the "Anchor" ("Selection" or one of them, which stays) and the "Origin" of each axis | GLGizmoAlignment.cpp, AlignMath.hpp, GizmoObjectManipulation.cpp l.1123 | **added**, for copies and for the parts of one. Aligned to the plate they keep their places to one another; an object left in the air has its "Auto-Drop" turned off, and that is said. **differs**: parts are spread by equal steps between their middles as objects are, where the reference's sum for parts takes the outer sides |
| Move: "Hide other plates while moving", also in Preferences | l.1254, PlateFocusHide.hpp | **added**, shown where there is more than one plate: the plate worked on and those something selected stands on are drawn, the others with their objects and prime towers are not, and cannot be clicked |
| Move: "Snap face to surface": a face of the one object or part selected picked by a click, then dragged onto another object, flush with the surface under the pointer; "Target surface" ("Pick", "Clear"), Alt lets go of it for a while; the wheel spins by "Coarse", with Shift by "Fine"; "+", "-", "Always use Fine", "Clear Face"; Escape ends the picking | GLGizmoMove.cpp l.437-1330 | **added** (`snap.js`, `surface_under.rs`): the step "Snap to surface"; an object left over the bed has its "Auto-Drop" turned off, which is said. **differs**: a press takes hold only where the selection itself is seen, not through what stands before it; what is a ghost, hidden or on a plate not shown is no surface |
| Rotate: "World", X, Y, Z, "Relative" in degrees with "Reset current rotation to the value when open the rotation tool.", "Absolute" with "Reset current rotation to real zeros." | `do_render_rotate_window` l.1506 | **added**: both rows and both resets; "Absolute" for one object. The angles are the reference's (about X, then Y, then Z) |
| Scale: "World" / "Object", "Scale" in percent with its reset, "Size" in mm, "uniform scale" | `do_render_scale_input_window` l.1721 | **added**. An object that is turned is sized as a whole in the world's coordinates, as in the C++ |
| Inches for millimetres ("in") | `m_imperial_units` | **not yet**: no preferences |
| What is typed is a step of its own: "Set Position", "Set Orientation", "Set Scale" | `change_position_value` l.286 and on | **added** |
| The panel's title: "Object Operations" for an instance, "Volume Operations" for one part, "Group Operations" for several; a volume's scale and turn are its own, within its object | `GizmoObjectManipulation::update_settings_value` l.87–160 | **added**: the three titles; for a part "Scale" and "Absolute" are the part's own, "Size" as it is printed, and its "Position" Z can be typed. The list of coordinates is "World" / "Object", as the C++'s ("Part" is commented out there) |

### Split to objects, Split to parts

Read from `GLCanvas3D.cpp` (`_init_main_toolbar` l.9376), `GUI_Factories.cpp`
(the "Split" sub-menu l.2404), `Plater.cpp` (`split_object` l.16161,
`split_volume`, `can_split` l.20456), `GUI_ObjectList.cpp` (`split` l.2933,
`is_splittable` l.3488, `get_volume_by_item` l.3467), `libslic3r/Model.cpp`
(`ModelObject::split` l.2419, `ModelVolume::split` l.3186),
`libslic3r/TriangleMesh.cpp` (`TriangleMesh::split`) and
`libslic3r/MeshSplitImpl.hpp`. The engine has the pieces of a mesh
(`edge_mesh::split`) and the edits (`Model::split_to_objects`,
`Model::split_to_parts`).

| C++ | Where | Here |
| --- | --- | --- |
| The main toolbar's "Split to objects" and "Split to parts", after "Arrange" | `_init_main_toolbar` l.9376–9395 | **added**, with the same tooltips, after "Arrange" |
| The object's menu: "Split" ("Split the selected object"), a sub-menu of "To objects" ("Split the selected object into multiple objects"), "To parts" ("Split the selected object into multiple parts"), "By painted colour"; before "Mirror" | `GUI_Factories.cpp` l.2404–2418 | **added**: "Split" with "To objects", "To parts" and "By painted colour", the same words. **differs**: "By painted colour" opens a small dialog here ("Split by painted colour", with a "Depth": left empty, as deep as the process lets paint go) and makes each painted colour of the object a part in its filament at once; the C++ opens "Paint Split", a tool that takes one painted patch after another in several ways (GLGizmoPaintSplit.cpp). **not yet**: that tool |
| On for one object selected (one row of the list): "Split to objects" when the object has more than one part (of any kind), or its one part's mesh is of several pieces; "Split to parts" when it has one part and that is of several pieces | `can_split`, `ObjectList::is_splittable` | **added**, the same rules (`split` in `scene`), the selection being copies of one object. The answer for a mesh is worked out once and kept with its shape, as the C++ caches `m_is_splittable` |
| The pieces of a mesh: triangles joined across shared edges run the other way round (`create_face_neighbors_index`: an edge pairs with the first later triangle that runs it back and has it free); the pieces in the order of their first triangle, each walked from it as the reference walks it; a piece enclosing a negative volume turned the right way out | `MeshSplitImpl.hpp` `its_split`, `TriangleMesh::split` | **added** (`edge_mesh::split`), the same rule and order. the pairs worked out in one pass in order, as the C++ does since aceRage/EdgeSlicer#965 (before it, on several threads at once: see "Errors found in the C++") |
| Split to objects: an object of one part becomes an object for each piece of three triangles or more, named after the object with `_1`, `_2`…; an object of several parts an object for each printed part, named after the part, with its colour paint; modifiers and negative parts are dropped. Each new object takes every instance of the old one; the old one is removed; they are added at once, "kept where they stand", and dropped onto the bed (`ensure_on_bed`, "auto_drop_on_import" being on unless turned off); the new objects are selected; "The selected object couldn't be split." when one object would come of it | `ModelObject::split`, `split_object`, `load_model_objects` l.15569 | **added**, in that order in the list where the old object was, each copy on the plate its old copy was on. **differs**: a whole part keeps its seam paint as well as its colour paint, the geometry being the same (the C++ copies the colour only); dropping the modifiers says "All non-solid parts (modifiers) were deleted", the notice the C++ has commented out, rather than nothing |
| Split to parts: the part becomes a part for each piece, named after it with `_1`, `_2`…, in its filament, with the paint of its own triangles (PaintTransfer.cpp `SplitPainter`); a piece whose convex hull is flat is dropped; "The target object contains only one part and can not be split." | `ObjectList::split`, `ModelVolume::split` | **added**; the object stays where it is. **differs**: what was sprayed with the Airbrush goes with the piece it is on, field and colour, as for "To objects"; the reference drops the colour and leaves the field where the piece is not |
| The object's menu: "Bake stabilizers..." and "Bake fins...", each with a window of its own: placement, tines, brim ears, the gaps, what to know | `GUI_Factories.cpp` l.2502–2513, `FinBakeDialog.cpp`, `StabilizerBakeDialog.cpp`, `Jobs/FinBakeJob.cpp`, `Jobs/StabilizerBakeJob.cpp` | **added**, the same choices and words (`bake.js`, `bake.rs`). **differs**: the plate need not be sliced first, for the object is sliced for it; so the window has no picture from above and no counts, which are said when it is done |
| One snapshot: "Split to Objects", "Split to parts"; the slices of the plates the object is on let go | `split_object`, `ObjectList::split` | **added** |
| A piece that stood in the air is asked about first: "Disable Auto-Drop to preserve Z positioning?" Yes, and each piece stays at its height | `split_object`, AutoDrop.cpp `split_needs_auto_drop_question` | **added** (`split_asks`; `split_objects` with `keep_heights`) |
| The object list shows the parts after "Split to parts" | `ObjectList::split` | **added**: the parts under the object, read only (see "The object list") |

### Mirror

Read from `GUI_Factories.cpp` (`append_menu_items_mirror` l.2028),
`Plater.cpp` (`mirror` l.16123, `can_mirror` l.20500), `GLCanvas3D.cpp`
(`mirror_selection` l.4375, `do_mirror` l.7414) and `Selection.cpp`
(`mirror` l.1797, `scale_and_translate` l.1715).

| C++ | Where | Here |
| --- | --- | --- |
| The object's menu: "Mirror" ("Mirror object"), a sub-menu of "Along X axis", "Along Y axis", "Along Z axis" ("Mirror along the X axis" and the rest), after "Split" and before "Delete"; on while what is selected is of one instance (`can_mirror`: `is_from_single_instance`, and no cut object) | `GUI_Factories.cpp` l.2028, l.2421 | **added**, the same words and tooltips, before "Delete"; off unless one copy is selected. The page's menus take a sub-menu now (`showMenu` in `app.js`): it opens beside its entry by the pointer, a click or Right, and closes with Left or Escape. There is no toolbar button for it, as there is none in the C++ |
| A mirror is a scale of -1 along the axis, in the world's coordinates, about the middle of what is selected, kept in the instance's transform (a "mirror" of its `Transformation`); the mesh is not changed. `do_mirror("Mirror Object")` takes one snapshot and stands each instance on the bed again, one that was sunk staying sunk | `Selection::mirror`, `do_mirror` | **added** (`scene_edit` `mirror`, `Model::mirror`): the mirror is the copy's transform, the mesh is the file's, one undo step, stood on the bed as a turn is |
| Slicing a mirrored instance: the mesh is transformed and, the transform being left-handed, its triangles are turned round (`TriangleMesh::transform` with `is_left_handed`), so it is still a solid | `libslic3r/TriangleMesh.cpp` | **had**: `Mesh::append` reverses the winding under a mirroring transform; painted triangles are turned the same way (`Project::painted`). Tested: an L mirrored along X slices, layer by layer, to the mirror image of its walls, each wall still anticlockwise, its first layer where it was; along Z it is upside down and stands on the bed |
| The number fields of a mirrored object: its scale is positive, its mirror apart | `Geometry::Transformation` | **added**: the fields take a mirrored object as mirrored along its own X and then turned, so its scale reads 100% and its angles are those of the turn |
| The other instances of the object are mirrored too | `synchronize_unselected_instances` | **differs**: only the copy selected, as Rotate and Scale here |

### Lay on face

Read from `Gizmos/GLGizmoFlatten.cpp`, `libslic3r/LayOnFace.cpp`,
`Selection.cpp` (`flattening_rotate`) and `GLCanvas3D.cpp` (`do_rotate`).
The engine has the convex hull of a mesh (`edge_mesh::hull`, an
incremental hull of its own where the reference has qhull) and the faces
and the turn (`edge_engine::lay_on_face`); the page draws and picks the
faces (`ui/scene-edit.js`).

| C++ | Where | Here |
| --- | --- | --- |
| "Lay on face" [F] in the gizmos' column, on for one whole instance (`is_selection_supported`) | `GLGizmosManager.cpp` l.227, `GLGizmoFlatten.cpp` l.166 | **added**: the tool in Prepare's toolbar beside Scale, "Lay on face [F]", off unless one copy is selected; F and its button open and close it, Esc closes it |
| The faces: the convex hull of the object's model parts, its triangles grouped by normal (to a thousandth) across shared edges, each group's outline taken round in the plane; dropped: a single triangle with a side under the least side, an outline under the least area or with an inner angle under 1°. The gizmo's limits go by the printed size: every face of 5 mm² or more, else the 12 largest down to max(0.01 mm², 1e-4 × diagonal²), the least side min(1 mm, 5% of the diagonal) | `LayOnFace.cpp` `hull_planes` l.18, `LayOnFaceFilter::for_gizmo` l.167 | **added** (`scene_faces`), the same grouping and limits at the copy's size and turn. The hull is cached with the object's shape (an affine map keeps a hull a hull) |
| Each face drawn over the object, a tenth of the way in towards its middle, its corners rounded (ten passes), lifted min(0.1 mm, 1% of the diagonal), in front of the object and hiding one another; the one under the pointer lighter (`FLATTEN_COLOR`, `FLATTEN_HOVER_COLOR`) | `update_planes` l.477, `on_render` l.327 | **added**: the same outline from the engine, the same colours |
| A click on a face turns the object so the face points down, then `do_rotate("Gizmo-Place on Face")` stands it on the bed: one undo step | `on_mouse` l.90, `lay_on` l.107 | **added**, as the button goes down, as in the C++. **differs**: the turn is about the middle of the copy's box; the reference's is about the instance's origin, which it keeps in the middle of the object's geometry, where a model read here may have its origin anywhere |
| The panel: "Convex hull" / "Face under cursor", "Click a highlighted face to lay the object on it.", "Hold Alt to pick any face under the pointer." | `on_render_input_window` l.386 | **added**, with every hint. "Face under cursor" (`scene_face_at`, `crates/edge-engine/src/face_under.rs`, `ui/face-under.js`): the flat face within 0.5° of the triangle pointed at, drawn over the object, in the warning colour where the object would rest on other points of it; remembered; held with Alt; on by itself where the hull has no face |
| The other instances of the object take the same turn | `Selection::synchronize_unselected_instances` | **differs**: as with Rotate here, only the copy selected turns |

### Cut

Read from `Gizmos/GLGizmoCut.cpp/.hpp` (the fork's: 11 734 lines, with its
curved and drawn surfaces, flexi joints, push-fit pins, TAC joints and
re-editable cuts), `GLGizmosManager.cpp`, `KBShortcutsDialog.cpp`,
`libslic3r/CutUtils.cpp/.hpp` (`Cut::perform_with_plane`,
`process_solid_part_cut`, `process_modifier_cut`, `post_process`,
`reset_instance_transformation`, `finalize`), `libslic3r/Model.cpp`
(`clone_for_cut`, `assign_copy`, `invalidate_cut`),
`libslic3r/TriangleMeshSlicer.cpp` (`cut_mesh`, `triangulate_slice`),
`libslic3r/CurvedCut.cpp` (`curved_cut_thickness_faces`),
`libslic3r/CutRecipe.hpp` (`cut_plane_center_allowed`),
`Plater.cpp` (`apply_cut_object_to_model`) and `Format/bbs_3mf.cpp`
(`cut_information.xml`, `cut_recipe.xml`). The mesh's side is
`edge_mesh::cut` (and `edge_mesh::earcut` for the caps), the model's
`Model::cut` and `Model::cut_section` (`crates/edge-engine/src/cut.rs`),
the session's `scene_edit` `cut` and `cut_section`, the page's
`ui/cut.js`.

The modes the fork offers: "Planar" (a plane; its surface "Flat", or
"Curved", a height field over the plane bent by control points, or
"Draw", a ruled strip along a line drawn on the model), and "Dovetail"
(a tongue and groove along the plane, "Tongue and groove" in PrusaSlicer:
"Depth", "Width", "Flap Angle", "Groove Angle", "Count", "Gap"). Built:
"Planar" with the flat, the curved and the drawn surface, "Pick face", a part
given to the other side, "Dovetail", "Keep cut editable" with "Edit
cut..." and "Copy cut to...", and the connectors "Plug", "Dowel",
"Snap", "Pin", "Flexi" and "TAC Joint", all but "Flexi" on a curved or
drawn surface too (below).

| C++ | Where | Here |
| --- | --- | --- |
| "Cut" [C] in the gizmos' column, for one whole instance (`on_is_activable`: `is_single_full_instance`); C again or Esc closes it | `GLGizmosManager.cpp` l.228, `GLGizmoCut.cpp` l.6291, `on_init` (`m_shortcut_key`) | **added**: "Cut [C]" in Prepare's toolbar after "Lay on face", off unless one copy is selected; C and its button open and close it, Esc closes it. Another copy selected while it is open moves it to that copy; parts selected close it |
| The mesh cut: each model part cut in the instance's frame (`instance_matrix * volume_matrix`), the upper and lower meshes with their caps (`cut_mesh`, `triangulate_slice`) | `CutUtils.cpp` l.529 `process_volume_cut`, `TriangleMeshSlicer.cpp` l.2450 | **differs**, on purpose: `edge_mesh::cut` builds the halves so that they are always closed (the reference finds a cap's corners by nearness and adds a vertex where it finds none, which leaves open edges: see "Errors found in the C++"). A corner within 1e-4 mm of the plane is on it; a crossed edge is cut once for both its triangles; corners of the cut nearer than 1e-4 mm are one (the reference's own duplicate rule); the cap is laid only over the edges the cut opened, followed round as loops (where loops touch, the one turning furthest left), holes put in the smallest outline round them, and triangulated by ears (after Mapbox's earcut) using every corner of the loops and no other, no ear taken that does not turn. A mesh open where it is cut keeps its opening, and the session says so ("The object is open where it was cut: %d of the cut's outlines could not be closed.") |
| "Cut position" ("Z:", the plane's middle's height), "Reset cutting plane" (↺, off at the start); "Build Volume" (the object's size in the plane's axes) | `render_cut_plane_input_window` l.8935, `render_move_center_input` l.876, `render_build_size` l.8302 | **added**, each a step of the tool's own ("Move cut plane", "Reset cutting plane"). The plane's middle goes where the reference lets it: while the object reaches past it by more than half a millimetre either way, or nearer the object's middle (`set_center_pos`, `cut_plane_center_allowed`) |
| The plane: a square 1.5 times the object's bounding sphere's radius a side (half), (0.9, 0.9, 0.9, 0.5), pink (1, 0.8, 0.8, 0.5) when the cut cannot be made; drawn twice with a thickness; the object cyan above it and magenta under it (the canvas's colour clip plane); the section's outline over it | `render_cut_plane` l.1284, `init_picking_models` l.6665, `apply_color_clip_plane_colors`, `render_clipper_cut` | **added**: the same colours (the scene's, not the page's accent); the section is the session's (`cut_section`), asked for as the plane moves, one call at a time. Only the printed parts take the two tints; modifiers and the other helpers are drawn as they are |
| The grip: a yellow stalk half the radius out along the normal, a ball (yellow under the pointer, else grey) 32 px across at 0.35, a quarter larger while dragged; two red cones (about the plane's x) and two green (about its y) | `render_cut_plane_grabbers` l.5700 | **added**, the same sizes and colours, over the object (the depth cleared for them) |
| Dragging the ball, or the plane, moves the plane along its normal, by whole millimetres with Shift; a cone turns it about the plane's own x or y, by eighths of a turn between a third and two thirds of the grip's reach and by 5° about the reach itself; "X: 30.0°" while turning; the heights of the two parts on the ball's tooltip ("12.50 mm (Object A)"; "Part A" with Cut to parts) | `dragging_grabber_move` l.6351, `dragging_grabber_rotation` l.6389, `get_tooltip` l.288 | **added**. The tooltip is the stage's own (`title`) |
| A click on the plane flips it ("Click to flip the cut plane\nDrag to move the cut plane"); "Flip cut plane" | `on_mouse` l.330, `flip_cut_plane` l.8415 | **added**: half a turn about the plane's own x, the plane's tooltip in those words. The fork's "Flip cut plane" button is commented out (`render_flip_plane_button`), so it is not shown either |
| Shift with a drag: "Draw cut line"; the plane laid through the line and the line of sight, its middle the object's brought onto it ("Cut by line") | `process_cut_line` l.11349, `m_shortcuts_cut` | **added**. **differs**: a line under 3 pixels is ignored (the reference measures 3 units at the near plane) |
| Up / Down: the plane 1 mm along its normal ("Move cut plane") | `GLGizmosManager.cpp` l.1121 `shift_cut` | **added** |
| "Mirror cut" X / Y / Z ("Mirror the whole cut - plane, surface and connectors - about the object's centre on the world X axis"), the side that was upper staying upper | `render_mirror_buttons` l.8648, `mirror_cut` l.8604 | **added**, a step of the tool's own |
| "Thickness" (0 to 20 mm, "Width of the band of material the cut removes, …"), "Remove from" "Centred" / "Above" / "Below", and its note; started at 0 each time the tool opens | `render_cut_thickness_input` l.5646, `on_set_state` | **added**: the engine cuts each half at its own face (`CutOptions::faces`) |
| "Reset cut" ("Reset cutting plane and remove connectors") | l.9006 | **added**: the plane (there are no connectors) |
| "After cut": "Upper part" / "Lower part" each with its colour, "Keep", "Place on cut", "Flip" (the last two exclusive, off without "Keep"); "Cut to parts" (keeps both, as they stood); kept from one cut to the next | l.9066–9124 | **added** |
| "Perform cut": off while nothing is kept; the warnings "Warning: Select at least one object to keep after cutting.", "Warning: Cut plane is placed out of object" | `can_perform_cut` l.9805, `render_input_window_warning_lines` l.9269 | **added**, the same words; a plane past the object warns and still cuts, as in the reference |
| The plane's moves are snapshots of the gizmo ("Move cut plane", "Rotate cut plane", "Flip cut plane", "Cut by line", "Mirror cut on X" …) in the project's undo history | `Plater::TakeSnapshot` with `SnapshotType::GizmoAction` | **differs**: they are the tool's own while it is open: Ctrl+Z (and the Edit menu's Undo) takes back the plane's last move, then, with none left, the project's last step. They go when the tool closes, the project's history holding the model only (above, "Undo and redo") |
| "Cut by Plane": one snapshot; the tool closes first; the object is replaced by what is made, which is selected; the project is modified; the plates' slices go | `perform_cut` l.10751, `Plater::apply_cut_object_to_model` l.25405 | **added** (`scene_edit` `cut`). **differs**: the objects made stand where the object stood in the list (the reference adds them at the end), as "Split to objects" here does |
| What each part becomes: a model part is cut, each piece keeping its name (with `_A` / `_B` for Cut to parts), filament and settings; a negative part, modifier, support blocker or enforcer goes whole, its place put into its own transform, to each side its box reaches (all of them to the one object with Cut to parts), and is left out of a side whose printed material its box does not meet | `process_solid_part_cut` l.841, `add_cut_volume` l.496, `process_modifier_cut` l.818, `delete_extra_modifiers` | **added**. **differs**: a side with no printed part makes no object (see "Errors found in the C++") |
| The copies: the cut copy's turn and size go into the halves' meshes, which stand where it stood; "Place on cut" turns a part to lie on its cut face, "Flip" upside down; every copy is then put on the bed | `reset_instance_transformation` l.868, `post_process` l.987, `load_model_objects` | **added**. **differs**: the other copies of the object keep their own turn and size relative to the cut one; the reference gives them their own turn about z on top of the cut copy's turn, which is in the meshes (see "Errors found in the C++"). The turn is about the middle of the part's box, the reference's about the instance's origin |
| The halves' own settings, height ranges, variable layer heights and brim ears are the object's (`clone_for_cut` copies them, at the object's old heights) | `Model.cpp` l.2293, l.1399–1402 | **added**, as the reference: kept as they were, at the object's heights (listed with the errors: on a part that was lifted or turned they no longer fit) |
| Paint: the fork carries every kind over the cut (`KeepPaint`, "painting survives a cut, always": `save_paintings`, `restore_painting` by where the faces are) | `Cut::finalize` l.1034 | **added** (`repainted.rs`): a triangle that is whole on a side keeps its codes as they were; a piece of a painted triangle is given what was painted at each place of it; the cap is unpainted, as the reference leaves a cut face. A copy that was mirrored carries its pieces' paint the same way, its whole triangles too. What was sprayed with the Airbrush goes on as the field it is (`airbrush_carry_field`), turned and scaled as the half was, and is baked again there, so both halves can be sprayed on; what other tools painted over it stays. **differs**: each half has the field of the part it was cut from; the reference gives it the first whose box it meets |
| Deleting a piece of a cut with connectors, or a part of one: asked first, as the piece no longer fits the others; what stays is then no piece of that cut (`invalidate_cut_info_for_object`), and undo brings both back | Plater.cpp 17391, GUI_ObjectList.cpp 3018 | **added** (`Model::remove`, `cut_of` in the scene). Not asked where no other piece is left |
| The cut information: a plain cut's halves are not cut objects (`InvalidateCutInfo` while the object has no cut id): no `cut_information.xml` entry; a cut with connectors or a dovetail, both parts kept, gives its results one cut id (`check_sum` 2 and one for each dowel, the connectors counted); with "Keep cut editable" (on unless turned off) a `cut_recipe.xml` with the uncut mesh | `perform_cut` l.10902, `update_object_cut_id` l.10006 | **added** (`ObjectKept::cut_id`, `PartKept::connector`), written as the reference writes it (section 15); "Edit cut..." takes a cut's dowels with its halves, as the reference takes every object of the cut id |
| "Mode": "Planar", "Dovetail" | `render_cut_mode_combo` l.718 | **added**, as two joined buttons (STYLE.md: a choice of one of two), kept from one cut to the next |
| "Dovetail": the groove drawn over the plane (`its_make_groove_plane`), "Groove" with "Depth" and "Width" each with its tolerance, "Flap Angle" (30°–120°), "Groove Angle" (0°–15°), "Multiple" with "Count" (1–20), "Gap" (off with one) and the "Spacing" they come to, each with its reset; its grabbers: a move across the plane (x), along it when the groove is angled (y), a turn about the normal; the upper part's tongue cyan and the lower part's groove magenta; "Perform cut" off with "Warning: Cut plane with groove is invalid" while a side of a dovetail misses the object (`has_valid_groove`) | `render_cut_plane_input_window` l.8935, `update_plane_model`, `has_valid_groove`, CutUtils.cpp `perform_with_groove` l.2218–2427 | **added**. The cut is the reference's own run of plane cuts (the slab either side of the plane, each dovetail's sides and flaps, the tolerances), each piece closed, the pieces of a side one part, the objects `_A` and `_B`; no mesh boolean is needed. Checked: closed halves adding up to the block less the tolerance's gap, the slice at the groove showing a gap of the tolerance, the C++ slicer reading both halves as manifold with those volumes. **differs**: the depth it starts at goes by the object's size; the reference's goes by its grabbers' size, which is fixed on the screen, so it changes with the zoom (section 17). What is painted and sprayed is carried over by where the pieces' surfaces are |
| "Surface": "Flat", "Curved" (and "Draw", below); "Show halves": "Upper" / "Lower": "Visible", "Ghost", "Hidden" with its note | `render_curved_surface_inputs` l.2891, `render_side_visibility_inputs` l.2851, `curved_cut_side_alpha` | **added** (`curved.js`): the surface as two joined buttons; each half drawn whole, a quarter there, or not at all (the mesh shader's alpha a side, as gouraud.fs), the cut unchanged |
| "Curved": a grid of control points over the plane fitted to the part's section (a point every 10 mm, at least five a side, half sizes 15% or 5 mm past the part), blended by Catmull-Rom (straight with two a side), level past its edges; "Control points" (one count with "Square", or across and down) and the grid sampled again; a handle dragged along the plane's normal, its neighbours following within "Bend radius" (1.5 times the spacing to start), less the further they are with "Falloff"; the right button on a handle snaps it onto the part along the normal, with Shift its neighbours too; "Smooth" (one pass, half way to the neighbours' mean), "Reset surface", the notes and tooltips, "Cut face updating…", "The surface does not cross the part on the upper side; …" | `render_curved_surface_inputs`, `curved_on_mouse` l.2729, `curved_snap_apply`, CurvedCut.cpp (`CurvedCutSheet`, `curved_cut_fit_projection_extent`, `curved_cut_default_grid`, `curved_cut_snap_distance`, `falloff_weight`) | **added**: the sheet's sums in the page and in `edge_engine::curved`; a drag, a snap, Smooth, Reset and the grid each a step of the tool's own undo; the plane's moves refit the sheet, a bent one keeping its shape over the new extent, resampled from the sheet as the person last set it, as the reference does (`publish_reference`), so fit after fit does not drift. **not yet**: the sheet's "Bend radius" circle and the snap's marker in the scene |
| The cut by a curved surface: the closed solid under the surface (a slab reaching past the part every way, sampled 128 a side), the lower half the part's intersection with it and the upper the part less it; with a thickness, a slab at each face; a half the boolean gives nothing for recovered as the part less the other; a side the surface leaves empty not refused but said ("Cut: the surface does not cross the part on %1%, so that half is empty."); a bent sheet wins over pieces given to sides; while the surface is bent the halves are worked out and shown in place of the part | CurvedCut.cpp `curved_cut_lower_slab` l.636, `cut_with_solid` l.746, `curved_cut_split` l.859, GLGizmoCut.cpp `perform_cut` l.10912 | **added** (`curved::lower_slab`, `curved::cut_with_solid`, `Model::cut` with `CutOptions::sheet`, `cut_preview`, `cut_preview_mesh`, `cut_snap`): the booleans are `edge_mesh::boolean`'s, the part prepared once a copy and kept between previews, the preview asked for last stopping the one before (`Cancel`); a boolean that refuses leaves the object as it was with "The cut could not be made." and why. Checked: each half closed, the halves' volumes adding up to the part (to 1e-2 mm³), with a thickness short of it by the band, an empty side made and said; sliced; the recipe (kind 1 and its `<sheet>`) read back here and by the C++ slicer (`--info` manifold, `--export-3mf` writing the sheet back), and "Edit cut..." takes it. A boolean can leave corners a fraction of a micron apart, which single precision folds to a triangle of no area once the half is placed on the bed: corners within 1e-4 mm are made one (`edge_mesh::tidy::weld_close`), the triangles that lose a corner taken out, the half kept only if it stays closed; the test checks the halves as placed. What is painted and sprayed is carried over by where the halves' surfaces are |
| "Draw": the cut by a line drawn on the model (DrawCut.cpp): an open line a ruled strip along it, its ends carried "Extension" past it, leaning by "Angle" (and the skirt's own "Extension angle"), swept along the surface's normal, the line of sight or an axis ("Direction"), "Depth" in and across to a flat core; a closed loop a band, a skirt and that core, taking out the piece it goes round; the line resampled every millimetre, smoothed and put back onto the model; an open line's extension stopped short of the rest of the part; "Draw a longer line on the model.", "The line crosses itself.", "The line leaves the model.", "The line does not make a usable cut surface.", "The stroke does not separate the part."; the cut the part less the swept solid and the part with it; a part the line leaves whole going whole to its side; in the recipe (kind 2, its `draw_*` and `<stroke>`) | DrawCut.cpp (`DrawCutStroke::finish`, `DrawCutChain`, `draw_cut_build_cutter`, `draw_cut_split` l.3290, `draw_cut_empty_sides` l.3163), CutRecipe.hpp (`recipe_stroke_to_chain`, `migrate_draw_v2`), GLGizmoCut.cpp `refresh_draw_stroke` l.3329, `reproject_draw_stroke_on_mesh` l.3454, `compute_draw_extension_clearance` l.3206, l.5556 | **added** (`edge_engine::drawn`, `Model::cut` with `CutOptions::drawn`): what the tool works out before a cut (`draw_cut_line`: finished, put back onto the model, the angle dropped for a loop with no consistent outside, the clamp) is done again by the engine from the recipe, so a cut made again is the one the tool showed; the halves by `edge_mesh::boolean`, welded as the curved cut's; a boolean that refuses leaves the object as it was. Checked: a line across a block 3 mm off its middle makes closed halves of 12 and 18 parts in 30, sliced; a line ending 4 mm short of a second block has its end's extension clamped to 4.9 mm and its cutter kept out of that block; the recipe read back here and by the C++ slicer (`--info` both halves manifold, 10 800 and 7 200 mm³; `--export-3mf` writing the stroke's 41 points and `draw_through_all` back). **differs**: the core plate is triangulated by the engine's own ears over `edge_clip::union`, where the reference uses its own; the clamp stops at a face the ray goes into, not at the first face met, and a part the line leaves whole is found by the cutter's own corners as well (both in "Errors found in the C++"); the loop's closing radius goes by the box of the parts in the plane's frame, the reference's by the gizmo's box |
| "Draw" in the tool: a press on the model starts the line, or carries it on from one of its marked ends ("That stroke did not start at either end of the line, so it was not added. …", "The line is already closed. …"); the stroke drawn as the pointer moves, a pixel at a time (at most 256 a move), its short skims onto another face taken out; letting go near the other end closes the loop (the end lit green beforehand); "Close loop" (the ends joined across the surface as it is seen, "The two ends cannot be joined across the surface from this view. …"), "Cut along the line", "Clear line"; "Edit points": a handle dragged along the surface, taken away by the right button, added by Shift with a click on a span; Esc out of editing or clearing the line, Ctrl+Z / Ctrl+Y a stroke at a time; the panel's notes (how to go on, "Closed loop: …" / "Open line: …", the empty side, the folds, the clipped extension, the loop with no consistent outside); the plane and its grips hidden, the line, its ends and the surface drawn; "Perform cut" off while the line cannot cut or leaves a side empty; "Through all" hidden and off (`DrawThroughAllHidden`); "Mirror cut" turning the line over; "Edit cut..." on a drawn cut opening the tool with its line | `render_draw_surface_inputs` l.5199, `draw_on_mouse` l.4371, `draw_interpolate_to` l.3288, `close_draw_chain_on_surface` l.3662, `commit_draw_points` l.3530, `render_draw_stroke` l.4833, `render_draw_chain_endpoints` l.4938, `can_perform_cut` l.9839, CutRecipe.cpp `cut_recipe_mirrored` | **added** (`drawn.js`, `cut_draw`, `cut_draw_hits`): the session finds where the pointer meets the model (the copy's parts in the plane's frame, kept while the copy and the plane stay as they are) and keeps the sums; the page keeps the chain and its undo; while the line can cut, its halves are worked out by the booleans as a bent sheet's are and shown in place of the part. Checked in the page: a stroke across a block used open and cut, a loop of four strokes closing on the last (a plug at Angle 60), a stroke away from the ends refused, undo and redo, a point dragged and one taken away, "Close loop" across an open line (the line then crossing itself, said), "Edit cut..." bringing a drawn cut back with its line, "Mirror cut" on Y. **differs**: an edit of the points keeps an open line open (the reference closes it, see "Errors found in the C++"); the halves are the booleans' rather than the reference's colour field over the part (`update_draw_field_texture`). **not yet**: the outline of the drawn surface's section while connectors are placed (`render_draw_section`): the lower half's cut face is shown |
| "Add connectors" / "Edit connectors" (off unless both parts are kept as objects of their own): the cut face shown with what is over the plane hidden; a click on the face adds a connector, a click chooses one (Shift adds to the choice, Alt takes off it), a drag moves it, the right button takes it off, Ctrl+A chooses all, Delete takes the chosen off; "Type" ("Plug", "Dowel", "Snap"), "Style" ("Prism", "Frustum", a plug's only), "Shape" ("Triangle", "Square", "Hexagon", "Circle", not a snap's), "Depth" and "Size" each with its tolerance, "Rotation", a snap's "Bulge" and "Space"; each change to the chosen ones and the next; "Remove connectors", "Confirm connectors", "Cancel" (takes them all off); "Warning: Invalid connectors detected" with what is out of the cut contour, out of the object, overlapped, and "Perform cut" off meanwhile; with connectors "Keep" is forced on, "Cut to parts" and "Pick face" off, "Reset cut" takes them off; the cut: a plug or a snap a part of the lower object with its hole (the snap's a round one) a negative part of the upper, wider and deeper by the tolerances and through the face by 0.05 mm, a dowel an object of its own ("name-Dowel-Connector-n") with a hole each side; a cut's thickness added to each; the results one cut in `cut_information.xml` (its id, `check_sum`, the connectors by part) and in the recipe | `render_connectors_input_window` l.7147, `add_connector` l.11413, `gizmo_event` l.11540, `check_and_update_connectors_state` l.9617, `apply_connectors_in_model` l.9898, `apply_cut_connectors` l.11692, `get_connector_mesh`, CutUtils.cpp `process_connector_cut` l.711, `apply_tolerance` l.451, TriangleMesh.cpp `its_make_cylinder`, `its_make_frustum`, `its_make_frustum_dowel`, `its_make_snap` | **added** ("Plug", "Dowel", "Snap"; `connectors.js`, `edge_mesh::connector`, `Model::cut` with `CutOptions::connectors`): the same shapes (each closed and wound outward, checked), placings, holes and tolerances, the same colours. Checked: sliced, a plug's hole is wider than the plug by the radius tolerance (0.2 mm) and deeper by the height tolerance; the C++ slicer reads the file as its own (its `--info` manifold, `--export-3mf` writing the same cut information and recipe back), and "Edit cut..." puts the connectors back. **differs**: a connector's mesh is not centred on its box across the plane (the reference's `add_volume` puts a triangle's middle a quarter of its radius off where it is drawn), and the outline checked against the cut contour is turned as it is drawn (section 17). The fields are number fields with a reset each; the reference has sliders and resets the snap's two only. A dowel's frustum (two cones) is cut when a file asks for it, but, as in the reference, the panel makes a dowel a prism. **not yet**: a box drawn to choose connectors (Shift or Alt with a drag); the hovered connector's colour, which the pane does not show for want of hover events (the code has it) |
| "Pin" (the fork's push-fit pin): "Preset" ("S", "M", "L", "Auto": the largest the section takes, "No preset fits this cut; S is used. Check the fit."; "Custom" once a field is changed), "Diameter", "Same length both sides" with "Length" or "Upper length" / "Lower length", "Same clearance both sides" with "Clearance" or "Upper clearance" / "Lower clearance", "Groove for the lip", "Lip" with "Lip height", "Lip width", "Lip position", "Cutout" ("None", "Flat", "Slot", "Flat + slot") with "Flat depth", "Flats on both sides", "Slot width", "Slot length", "Print" ("Auto (lying when it can)", "Upright") and how it will print, "Advanced" with "End chamfer", "Mouth chamfer", "Depth clearance", "Pointed hole end", "Rotation", a drawing of the pin, why it cannot be made and what may go wrong, each field with its tooltip; the cut: the pin an object of its own in its print pose, in a row past the object ("name-Pin-n"), a hole in each half from its face (a mouth flare, a groove for the lip, room at the bottom, a cone or a flat end), a cut's thickness added; "%1% pin(s) added beside the object (print lying flat)." and the rest; a pin that cannot be made refused | `render_pushfit_inputs` l.7905, `render_pushfit_profile_inset` l.7824, PushFit.cpp (`pushfit_pin_mesh`, `pushfit_hole_profile`, `pushfit_auto_size`, `pushfit_validate`, `pushfit_warnings`), CutUtils.cpp `process_pushfit_cut` l.569, `add_separate_parts` l.945 | **added** (`edge_engine::pushfit`, `cut_pin`): the same shapes, presets, checks and placing; the flats cut off by planes (the reference's fallback when its boolean fails), the slit by `edge_mesh::boolean` (a pin is made without it only if the boolean fails, and the note says so). Every pin, flat and slit of each preset and each hole tested closed; sliced, the upper half's hole is the pin's radius and its clearance. The pin's shape is written on its parts in `cut_information.xml` (`processed`, `pushfit_*`) and in the recipe; the C++ slicer reads the file as its own and writes it back, and "Edit cut..." puts the pin back. The checks and warnings are the reference's own sentences, which it does not translate either. The holes are drawn round a pin while it is placed, faint (`render_pushfit_hole_envelopes`) |
| Connectors on a curved or drawn surface: each stands on the surface along its own normal, its turn measured from the plane's x laid on the surface; a click or a drag lands on the cut face through the part, a miss on nothing; "%1$d connector stands where the cut surface is not flat enough under it (more than %1% mm off flat across the connector). …" (0.5 mm over its footprint) and a point outside the part stop the cut, "%1% connector(s) stand more than %2%° off the cut direction; …" (60°) and "%1% connector(s) are not clear of the cut surface's edge; …" (drawn) do not; "Add connectors" off until the drawn line cuts; the surface locked while there are any; the cut: the whole of a dowel and of a TAC Joint's socket taken from each half, a pin's holes with a mouth as deep as the surface strays | GLGizmoCut.cpp `unproject_on_curved_sheet` l.2275, `connector_rotation_m` l.2208, `is_outside_of_cut_contour` l.9509, `render_input_window_warning` l.9395, l.5636, `update_draw_connector_warnings` l.4202, CutUtils.cpp `CutSurfaceProbe`, `prepare_non_planar_connectors` l.1835, `process_pushfit_cut` l.689 | **added** (`edge_engine::standing`, `Model::cut_standing`, `cut_place`, `connectors.js`): the session finds the point and the frame, the page draws the connector there. Every connector is looked at before anything is cut; one that cannot stand leaves the object as it was, in the C++'s words. The project keeps the points and frames the C++ keeps. **differs**: a plug's and a snap's foot and hole go as deep below their own plane as the surface strays (the C++ leaves that out, and a skin of the upper half over the hole); a connector on the flat foot of a closed line's plug stands along the foot's normal (the C++ gives it the band's and refuses it); "Flexi" is refused, its gap being flat (the C++ cuts flat by the plane there while the joint sits on the surface); the connectors are drawn on the surface, not on the plane under it; the surface's handles and the line are locked with the panel. |
| "Flexi" (the fork's print-in-place joint): "Joint" ("Double ring", "Ball & socket", "Chain link", "Hinge", "Thread", "Bayonet"), "Auto size from the cut cross-section", each kind's own fields ("Outer radius" or "Ball radius", "Ring width", "Ring height", "Opening angle"; "Link length", "Link width", "Wire thickness", "Stem depth", "Loop tilt"; "Knuckles", "Pin diameter", "Barrel diameter", "Hinge length", "Auto edge placement", "Edge offset", "Fold side: the upper half carries the pin"; "Major diameter", "Pitch", "Starts", "Turns", "Lead-in turns", "Left-hand thread", "Lugs", "Lug height", "Lug thickness", "Lug width", "Lock angle", "Entry depth", "Detent", "Turn the other way to lock", "Lid side: the upper half screws on"), "Rotation", "Clearance" (held to the nozzle's floor), "Gap", "Tilt allowance", "Hub radius", their tooltips, why it cannot be made, the hinge's and the twist lock's axis warnings, the slice's gap closing radius warning, how it prints; "Cut to parts" shown on and fixed; the cut: the halves a gap apart (a thickness added to it), the joint's bodies joined to each and its reliefs taken out, one object of two parts `_A` and `_B` | `render_flexi_joint_inputs` l.7466, `sync_flexi_params` l.7375, `flexi_hinge_auto_edge_offset` l.7342, FlexiJoint.cpp, CutUtils.cpp `perform_with_flexi_joints` l.1298 | **added** (`edge_engine::flexi`, `cut_flexi`, `joints.js`): the same six shapes, each body and relief closed; the booleans `edge_mesh::boolean`'s. Checked: each kind cut through a 40 × 40 × 80 block at its auto size, both parts closed, their volumes the block less the gap and at most what the reliefs take, the two parts not meeting anywhere (their intersection empty), saved and sliced; the C++ slicer reads them as its own (`--info` manifold, `--export-3mf` writing the joint's `flexi_*` back); "Edit cut..." brings it back. **differs**: a boolean that fails refuses the cut and leaves the object as it was, where the reference falls back to two plain halves and only logs it; a second Flexi joint, or any other connector with one, is refused, where the reference makes the first joint and drops the rest without a word ("Only one Flexi joint can be made in a cut, with no other connectors."); a joint's outline and box are checked by its footprint, as the reference does for the outline; a thread's lead-in fades about its root (see "Errors found in the C++"). Paint is not carried over a Flexi cut |
| "TAC Joint" (the fork's reference-mesh connector, version 1): "Placement" ("On build plate", "Attached to A", "Attached to B"), "Size (%)", "Connector: … mm", "Side clearance", "End clearance", "Cut offset", "Insertion A: … mm; B: … mm", "Rotation" (to 360°), "Reset TAC Joint", the checks in the reference's words ("TAC Joint cutter intersects the connector profile. …", "TAC Joint needs positive engagement in both retained parts. …", …), the notes; its socket drawn round it in blue while placed; "Mirror cut" off with it ("Mirroring is unavailable with TAC Joint. Use connector rotation instead."); refused with a Flexi joint ("TAC Joint cannot be combined with a Flexi joint in the same cut.") and with pieces given to sides; the cut: the connector its own object laid down beside the part ("name-Pin-n"), or a part of the half it is attached to, and a socket in each other half from its face | `render_tac_joint_inputs` l.8125, `sync_tac_joint_params` l.8092, TacJoint.cpp, TacJointData.inc, CutUtils.cpp `process_tac_joint_cut` l.630, `validate_tac_attachment` l.1467 | **added** (`edge_engine::tac`, `cut_tac`, `joints.js`): the reference's two meshes (`tac_data.rs`, written out from TacJointData.inc), its fit check (every corner of the connector inside the grown socket and off its surface, no edge of either crossing the other) and its engagement check. Checked: both meshes closed, 11 mm long; the default fits and no clearance does not; each socket closed and from its face; laid down on the bed, 11 mm across it; attached to A, a part of the upper half with a socket in the lower alone; saved and read back with its settings; the C++ slicer reads it (`--info` manifold, the connector 128.85 mm³) and writes the `tac_joint_*` attributes back. **differs**: each socket is the socket cut at its half's face by the engine's own plane cut, where the reference intersects it with a box by its mesh boolean because its plane cut "can triangulate the reference profile's cap with overlapping triangles", a workaround for its own cut; a TAC Joint printed on its own is not counted in the pins' note, as the reference counts only push-fit pins |
| "Pick face" ("Click a model face to set the cut plane flush with it; use Cut position to offset"), "Click a face of the model." while armed | `apply_picked_facet` l.8375, l.9022–9029 | **added** (`cut_pick`, the session's ray tree): the face under the pointer lit, a click lays the plane on it, its middle where the click was; refused where the plane would miss the object |
| A part given to the other side by the right button ("Right-click a part to assign it to the other side") | `process_contours`, `PartSelection`, `perform_by_contour` | **added** (`cut_parts`, `cut_parts_mesh`): the pieces worked out as the plane is placed, each drawn in its side's colour, a right click on one moving it to the other side; the cut then makes one part of each side's pieces, the objects `_A` and `_B`; "Cut to parts" off meanwhile; refused when every piece is on one side |
| "Keep cut editable" (on unless turned off, with its tooltip): the halves carry how they were cut and the object as it was, written as `Metadata/cut_recipe.xml` and `Metadata/cut_recipe/<sha256>.bin` | `build_recipe_from_gizmo` l.10089, `object_part_mesh`, bbs_3mf.cpp `_add_cut_recipe_file_to_archive` | **added** (`edge-3mf` `recipe`): the reference's schema (version 8) and blob ("ESCUTMSH", f32 corners, u32 triangles), the blob named by its SHA-256 and written once for both halves; a recipe read is written back as it was. The uncut mesh is kept in the halves' coordinates (the copy's turn and size in it), so `instance_linear` is written as the identity; one the reference wrote is turned by its `instance_linear` when read. Checked: the C++ slicer reads ours and writes it back with the same hash, and its file reads back here with "Edit cut..." working |
| "Edit cut..." ("Edit the cut that produced this object") in the object's menu: the halves taken out, the uncut object put in their place, the tool opened as the cut was made ("Editing an existing cut. Perform cut replaces both halves.", "One half of this cut is missing …"); Cancel puts the halves back; one snapshot for the whole | GUI_ObjectList.cpp `edit_cut` l.3583, GLGizmoCut.cpp `begin_reedit`, `cancel_reedit`, `render_reedit_notice` | **added** (`scene_edit` `cut_edit`, `cut` with `amend`): one undo step, "Edit cut", for putting back and cutting again; closing the tool without cutting takes that step back. What is painted and sprayed on the halves goes back on the uncut object where their surfaces are its own (CutUtils.cpp `carry_cut_painting_to_uncut`); when none of it is, "Edit cut: the painting on the cut parts could not be matched to the uncut part, so it was dropped. Cancel keeps the painted parts." **differs**: the halves are those carrying the same cut on the copy's plate, where the reference goes by the cut id, which a plain cut takes away, so it put back the chosen half alone and said the other was missing (section 17). The uncut object takes the halves' helpers (each once) and settings; the reference's has its mesh alone.  its plugs, dowels and snaps come back as they were placed |
| "Copy cut to..." ("Set this cut up on an object, ready to cut it the same way"): every object, "1. name (parts)", " (this object)" on the one selected; the tool opened on it with the cut set up in its own place | GUI_Factories.cpp `append_menu_item_copy_cut` l.2194, `cut_target_label`, `copy_cut_to` l.3755 | **added** (`cut_recipe` with `onto`), the same labels and tooltips |

How it was checked:

- `crates/edge-mesh/tests/cut.rs`: cubes across, through corners, edges
  and faces, missed; cylinders at heights and slants; a tube (a hole in
  each cap); two shells and two touching along an edge; a hollow box; a
  thickness; an open box and an open sheet; 72 planes through a fine
  cylinder and 200 at random through a sphere plus one through each ring
  of its corners. Each half closed and wound alike (every edge run once
  each way), no triangle of no area, the volumes adding up to the whole.
- `crates/edge-engine/tests/cut.rs`: a block cut (volumes, bounds, both
  on the bed, on its plate), keeping one side and laying it on a slanted
  cut (the cap flat on the bed, its area the section's), Flip, Cut to
  parts (`block_A`, `block_B`, the object's height), the helpers' sides,
  settings and height ranges, paint, a turned copy, a thickness, and the
  reference's 3DBenchy (`resources/handy_models/3DBenchy.3mf`) at seven
  planes, through its cabin and at slants: closed, volumes to 1e-6 of
  the whole, no triangle of no area made (the Benchy has 11 of its own,
  which the halves share). Its halves, the upper stood on the bed, slice
  (`edge_slice::slice`) to the whole's outlines on each side of cuts at
  9, 25 and 33.6 mm: as many outlines, areas within 1e-5, no open chain.
- The C++ slicer has no cut on its command line (`Snapmaker_Orca.cpp`
  l.4990: "Cut operation is not supported yet"), and its tests of the cut
  are of the fork's curved cuts and joints, not of numbers for a plane.
  So what this cut makes was given to it instead: the Benchy cut at 30 mm
  in the page and saved; its `--info` reads two objects, each
  "manifold = yes", one part, 38 470 and 188 760 facets, 2 112.66 and
  13 437.80 mm³ (the whole: 15 550.38; the sum 15 550.46, the difference
  its float sums); `--export-3mf` writes them back as two objects of the
  same facets, which this reader reads; `edge-parity` on the saved file:
  150 of 150 layers at the same heights, the walls within 0.03 % a
  layer. The cube cut at 7.5 mm: 20 facets each, 5 000 and 3 000 mm³,
  manifold. Cut to parts (a slant through the Benchy): one object, its
  two parts, manifold, 15 550.35 mm³, back through `--export-3mf` as one
  object of two parts.
- The session (`src/api/edit/tests.rs`): `cut_section` on the Benchy and
  on a bare STL (measured where it is shown), the refusal, "Cut by
  Plane" as one step that undoes and redoes, both parts on the bed,
  saved and read back by another session to the same triangles, Cut to
  parts, and the halves sliced.
- In the page (`--serve`, 1280 × 820 and 900 × 560, dark and light,
  English and German): C opened it on a 20 mm cube; the ball dragged by
  the pointer (10 → 13.75 mm); a cone dragged (the plane turned 40°, the
  section and the tints following); a click on the plane flipped it;
  "Cut position" typed (6.5, then 7.5); "Mirror cut" Y; Ctrl+Z took back
  a plane move; "Reset cutting plane"; "Place on cut" ticked; "Perform
  cut": two objects, both selected, the project unsaved, "Cut by Plane"
  to undo; Ctrl+Z and Ctrl+Shift+Z; A arranged them; "Slice plate"
  sliced both; saved. The Benchy cut through its cabin at 30 mm with
  "Flip" (an 18 mm upper part upside down beside a 30 mm hull after A),
  Up twice (24 → 26 mm), a thickness of 2 mm with "Remove from", Cut to
  parts (`3DBenchy_A`, `3DBenchy_B` under the object in the list). The
  line drawn with Shift was made through the page's own handlers
  (`grab`, `drag`, `drop` with Shift), the pane's drag not carrying the
  key; so was selecting the copy before C on a server started anew, and
  the camera's turn for the pictures.

### "Split to fit the printer..." (split-to-fit.js, src/api/split_to_fit.rs)

The object selected cut into parts that each fit the printer, by a grid of
planes, with dowels or pins, labels, and each part laid out. The plan is
`crates/edge-split`, the cuts and the plates `edge_engine`'s
`split_to_fit.rs`.

| C++ | Where in the C++ | Here |
| --- | --- | --- |
| "Split to fit the printer..." in the object menu; "Split to Fit" in the gizmos' column; "Split to fit..." in the Cut panel; for one whole copy, of an object that has one | `GUI_Factories.cpp` l.2498, `GLGizmoCut.cpp` l.9245, `GLGizmoSplitToFit.cpp` `on_is_activable` | **added**: all three, the same words |
| "Printer area": "Printer volume", "Side margin", "Top margin", "Keep to the area both nozzles reach" (where the bed has such strips), "Usable" | `on_render_input_window` | **added** |
| "Cut grid": "Cut along" X, Y, Z with the parts on each; "Layout" ("Even parts", "Full size first" with "Smallest part"); "Adjust planes automatically", "Up to" | the same | **added** |
| "Plane positions": each plane's place, "(yours)", "(moved n mm)", "Put planes back" | the same | **added**. **differs**: measured from the model's own side, not from the bed's corner |
| "Dowels": type, shape, sizes, how many, margins, "Fit tolerance", "Smaller on small faces"; a click on a dowel takes it away, one on a cut face adds one; "Undo dowel edits" | the same, `click_site` | **added** |
| "Labels and small pieces": style, height, depth; "Discard pieces smaller than" | the same | **added** |
| "After splitting": "Lay parts on a cut face", "Loose parts on their own plates" | the same | **added** |
| The parts and warnings under "Output Log", a click on a warning marks and shows the place; the parts, dowels and plates in a line | the same, `show_warning` | **added**. **differs**: that line stays in sight at the panel's foot; a click on a part shows it too |
| The planes, dowels, labels, boxes round what does not fit and round loose pieces, drawn over the object; a plane dragged by its handle, by 0.1 mm, by 1 mm with Shift, with the lengths either side | `rebuild_preview`, `on_dragging` | **added**. **differs**: what each plane cuts is outlined on it |
| The plan made off the window's thread, a later one calling off the one before | `start_plan` | **added** |
| "Apply": the question where parts do not fit; one step, "Split to Fit"; how far it is, and "Cancel"; what was made is said and laid out, the dowels (and the loose parts, when asked) on plates of their own | `apply`, `SplitToFitJob.cpp` | **added**. **differs**: the panel stays with the progress until it is done; the parts take the object's place in the list; what no plate has room for waits beside the plates, not ten metres off |
| Kept from one run to the next: the printer area, the layout and the dowels | `save_settings` | **added** (`split_to_fit` in the app's settings) |

### Mesh Boolean

Read from `Gizmos/GLGizmoMeshBoolean.cpp/.hpp`, `GLGizmosManager.cpp`
(`init`, `handle_shortcut`, `gizmo_event`, `on_mouse_wheel`, `load`,
`save`, `get_clipping_plane`), `GLGizmosCommon.cpp` (`InstancesHider`,
`ObjectClipper`), `GLCanvas3D.cpp` (`toggle_model_objects_visibility`),
`KBShortcutsDialog.cpp` ("Gizmo mesh boolean"), `libslic3r/MeshBoolean.cpp`
(`mfd::make_boolean`, `union_all`, `mcut::make_boolean`, `do_boolean`,
`make_boolean_chain`), `libslic3r/CSGMesh/` (`model_to_csgmesh`,
`check_csgmesh_booleans`, `perform_csgmesh_booleans(_mcut)`),
`libslic3r/Model.cpp` (`replace_volume_with_object_mesh`,
`delete_volume`, `ModelObject::make_boolean`), `GUI_ObjectList.cpp`
(`boolean`, `can_mesh_boolean`, `del_subobject_from_object`),
`GUI_Factories.cpp` (`append_menu_item_merge_parts_to_single_part`),
`Plater.cpp` (`combine_mesh_fff`, `export_stl`) and
`tests/libslic3r/test_meshboolean.cpp`; with
aceRage/EdgeSlicer#1005 (an empty result, the refused part's name, hollow
parts on export) and #1023 ("Delete input" reset). The
mesh's side is `edge_mesh::boolean`; the model's `Model::mesh_boolean` and
`Model::mesh_boolean_object` (`crates/edge-engine/src/mesh_boolean.rs`);
the session's `scene_edit` ops `mesh_boolean` and `mesh_boolean_object`
(`src/api/edit.rs`); the page's `ui/boolean.js`.

What the reference has, and where it stands here:

| C++ | Where | Here |
| --- | --- | --- |
| The tool on the toolbar after "Cut", key B; for one whole instance of an object of more than one volume, of any kind | `on_init`, `on_is_activable` l.119 | **added**. Before: for an object of two printed parts |
| "Union", "Difference", "Intersection" side by side, "Union" each time it opens | l.301–311, `on_set_state` | **added** (joined buttons) |
| "Part 1" / "Part 2", for a difference "Subtract from" / "Subtract with"; each with "Select" ("1 selected" once picked), pressed while a click fills it, the part's name and ✕ to let it go; "Pick from list" with the object's volumes | l.314–370, `part_picker` l.276 | **added**. "Pick from list" is the C++'s word newer than its catalog (`wording.txt`) |
| A click on a volume of the object picks it, whatever its kind (the `is_model_part` test commented out): the first click the first part, then the second; the volume nearest the eye; a part picked for one slot is let go from the other; Ctrl lets the view turn; a click takes nothing else | `gizmo_event` l.28, `on_mouse` l.87, `set_src_volume` | **added**: every volume drawn with its pick colour under the pointer, what a section cuts away left out (below). Before: printed parts only |
| The first part's box drawn white, the second's teal (0, 150, 136) | `on_render` l.124 | **added**, the selection's corner box in those colours; each slot's caption marked in its colour |
| The active instance shown alone, every other copy and object hidden, the instance in its own colours (`InstancesHider`: `toggle_model_objects_visibility(false)`, then the active instance's volumes alone, `force_native_color`); what sinks under the bed is not drawn | GLGizmosCommon.cpp l.135, GLCanvas3D.cpp l.3185 | **added** (`scene.isolated`). The painting tools, which ask for the same hider, now hide every other object too (they hid the object's other copies only). **not yet**: the bed's plane cutting what sinks under it (the scene draws a sunk part whole, as everywhere else) |
| The object clipper (`ObjectClipper`): the tool asks for it and casts its pick ray with its plane, and the canvas cuts what it draws by it (`get_clipping_plane`); but the tool has no slider, key or wheel of its own (`on_mouse_wheel` sends the wheel to the painting tools and Brim Ears only; no `render_cut`, so no cap). The clipper is shared: opened straight from a painting tool, the tool keeps the section it set ("Section view") until it closes | `on_get_requirements` l.182, `CommonGizmosDataPool::update` | **added** as that: the painting tool's section goes on to the Mesh Boolean tool opened from it (`painter.section()`), the copy drawn cut and a click going through what is cut away; nothing in the tool moves it. **differs**: Cut, which also asks for the clipper, does not hand its plane on (its `clip` is its own here) |
| "Delete input", one for the difference and one for the intersection; the union always deletes the second part | l.398–416 | **added** |
| "Delete input" starts unticked each time the tool opens and when it closes (since aceRage/EdgeSlicer#1023) | `on_set_state` l.161 | **added** |
| The button named for the operation, on with both parts picked: both meshes in the object's coordinates by their own matrices (a mirrored one turned round), the boolean (Manifold, mcut when Manifold refuses), the result in the first part's place (`replace_volume_with_object_mesh`): its mesh about the middle of its box, its matrix the move back there, named "<name> - union" ("difference", "intersection"), the first part's kind, filament (`material_id`) and settings (`config`), painted from both parts (`paint_boolean_result`: the skin of one in another filament painted in that, the wall a part taken away leaves plain); the second part deleted as above; "Mesh Boolean"; the result selected | `run_boolean` l.376, `generate_new_volume` l.447 | **added** (`Model::mesh_boolean`). What was sprayed on the first part is its field on the result too. **differs**: the colour painted under and beside the spray stays, and the second part's spray stays as paint; the reference drops both. The result is of the first part's kind: a modifier united with a part is a modifier the size of both, a part less a negative part a part with its hole, a support blocker less a part a smaller blocker. The result selected is a part, so the tool closes, as there. Checked: two 20 mm cubes 10 mm apart, each operation, the tool kept and deleted; a mirrored and half-height part both ways round; a negative part, a modifier, a support blocker and enforcer each way round (`any_kind_of_volume_is_taken_and_the_result_is_the_first_ones_kind`); closed, wound outward, volumes against the boxes'; one undo back and one redo; saved, read back alike and sliced alike; the C++ slicer's `--info` reads every saved result as `manifold = yes` with the printed parts' volumes (12 000, 4 000, 4 000; 9 999.999, 6 000, 2 000; 8 000 for a modifier and a blocker made beside the kept part; 11 680 for "Mesh boolean" on an object; 7 680 for the parts made in the page) |
| Deleting the second part goes through the object list's delete: the last solid part is not deleted ("Deleting the last solid part is not allowed.", an error box), and the boolean stands | `generate_new_volume` l.480, `del_subobject_from_object` l.2871 | **added**: the part stays, the boolean is made, and the reference's words are said. **differs**: one undo step; the reference takes a second, "Delete part", when it deletes the second part, so its first undo brings the second part back over the result and a second takes the boolean back |
| "Unable to perform boolean operation on selected parts" when it cannot be done | `warning_text` l.17 | **added**, as the error the page says; a part that does not bound a volume is named after it in the reference's export's words ("Reason: part "%1%" does not bound a volume."); the model is left as it was |
| An empty result (parts that do not meet, intersected; a part the other covers, taken away): "The boolean operation leaves nothing of the selected parts: they do not overlap, or the tool covers the whole part" (since aceRage/EdgeSlicer#1005) | `run_boolean`, `make_boolean_with_fallback` | **added**; nothing changes, the picks stay |
| The tool's own state in the undo history: the open gizmo, the operation, which slot a click fills, the ticks and the two parts (by place in the list) are saved with each snapshot and loaded with it, so undoing "Mesh Boolean" opens the tool again with both parts picked, and a step taken with no tool open closes it | `on_save` l.442, `on_load` l.434, GLGizmosManager.hpp `save`, `load` | **added** (`tool_state` with `scene_edit`, `undo`, `redo`; `Step::tool` in `src/api/edit.rs`): the page gives the tool's state with the edit and with each undo and redo, the session keeps it on each side of the step and answers it, and the page opens the tool as it was (`boolean.js` `restore`) or closes it. Checked in a test through `Session::call` and in the page. **differs**: only this tool's state goes into the history; another tool open (a painting tool, Cut) is neither kept nor closed by an undo of a step it did not make |
| The object menu: "Mesh boolean" ("Mesh boolean operations including union and subtraction"), for an object of more than one volume or of one volume of several pieces: its printed parts united and its negative parts taken away in their order (`combine_mesh_fff`: `model_to_csgmesh` with positive and negative parts, CGAL's check of each, mcut), the result the object's one part; its modifiers, blockers and enforcers go; what is painted on the parts goes on to it; one step, "boolean". When the boolean cannot be done: "Unable to perform boolean operation on model meshes. Only positive parts will be kept. You may fix the meshes and try again." with the part refused and why ("Reason: part "%1%" is empty.", "… does not bound a volume.", "… has self intersection."), and the printed parts kept, put together without one | GUI_Factories.cpp l.2006, l.2395 (`create_extra_object_menu`), GUI_ObjectList.cpp `boolean` l.3384, `can_mesh_boolean` l.3929, Plater.cpp `combine_mesh_fff` l.25865 | **added** (`Model::mesh_boolean_object`, `mesh_boolean_object`), the same words; checked with a hole and a modifier (11 680 mm³ from 12 000 less a 4 × 4 × 20 hole, the modifier gone, the copy where it stood), with an open negative part (the printed parts kept, "Open" named as not bounding a volume), with a hollow part and a bar through it. **differs**: the object keeps its place in the list, its copies and what its file held of it (its height ranges too), the result made once in its own coordinates; the reference makes a new object at the end of the list from every copy's mesh put together in the project's coordinates, with one copy, and deletes the old one (its export helper called with every instance, `combine_mesh_fff(mo, -1)`, not what merging an object's parts is for). The part menu shown (`create_bbl_part_menu`) has no "Mesh boolean"; the one that had (`create_part_menu`) is not built |
| Booleans across objects (`ModelObject::make_boolean`, mcut on two objects) | Model.cpp l.1488 | not offered by the reference: nothing calls it, so nothing here either. The gizmo is for one object's volumes; no batch or chain of more than two parts is offered in its panel or a menu (the fork's `union_all` and `make_boolean_chain` serve the Cut tool's connectors and the remesher, not the user) |
| Export with booleans: "Export all objects as one STL…" / "as STLs" cut each object's negative parts out (`mesh_to_export_fff_no_boolean`: `model_to_csgmesh` with splits, a shell wound inward taken away as a void (the fix #1005), CGAL), else "Unable to perform boolean operation on model meshes. Only positive parts will be exported." | Plater.cpp `export_stl` l.25936 | **added** before this pass (`edge-engine::export`, section 2 "Files"); checked now on a hollow part with a negative bar through it, as the fix's test has it: 20³ − 10³ − 4 × 4 × 10 = 6 840 mm³ (`a_hollow_part_with_a_negative_part_is_cut`) |
| The fallback when Manifold refuses an operand (`mfd::make_boolean` false: not a valid manifold; then `mcut::make_boolean`, which cuts surfaces and does not ask for closed ones) | MeshBoolean.cpp l.1068, l.987 | **added** inside `edge_mesh::boolean` for what the fallback gets right without guessing: a triangle written twice the same way is kept once, and a T-junction (a corner of one triangle on its neighbour's edge, on the line or a rounding off it) is split, so the mesh closes (`mend`); a body inside another body of the same mesh is made one with it (the union of its shells) before the boolean, where it would otherwise leave the inner shell as a wall in the result. Checked on bodies welded where they touch along an edge, at a corner and over a face, a shell inside a shell, a hollow part, two T-junctions and a repeated facet (`awkward_inputs`). **differs**: a mesh with a hole is still refused ("does not bound a volume"), where mcut would cut it and give back whatever its sealing makes of the hole |

**Seen** in the page (`--serve`), 1280 dark English and 900 light
German, pictures in `~/Dev/EdgeSlicerRS-shots/boolean/` (01–06 the first
pass; 10–17 this one): an STL of three boxes split to parts, the second a
modifier and the third a negative part, and a second object; the tool
open on the first with the second object hidden; the modifier and the
part picked by clicks in the scene, the union made: a modifier "three.stl_2
- union", the part kept and "Deleting the last solid part is not
allowed." said; undo opened the tool again with both picks, redo closed
it; a section set in "Support Painting" kept when the tool opened from
it, the copy drawn cut; the object menu's "Mesh boolean" leaving one part
with the hole; in German, "Differenz" of the part less the negative part
with "Eingabe löschen" ticked. The pane's clicks were the scene's own;
the setup (opening the files, the kinds, switching the language and the
tools, the menu opened at a point) was done through the page's own calls.

### Simplify

Read from `Gizmos/GLGizmoSimplify.cpp/.hpp`, `GUI_Factories.cpp`
(`append_menu_item_simplify`), `GUI_ObjectList.cpp` (`simplify`),
`Plater.cpp` (`can_simplify`, `clear_before_change_mesh`, the load's
`add_simplify_suggestion_notification`), `libslic3r/QuadricEdgeCollapse.cpp`,
`MutablePriorityQueue.hpp` and `tests/libslic3r/test_indexed_triangle_set.cpp`.
The mesh's side is `edge_mesh::simplify`; the model's `Model::set_part_mesh`
(`crates/edge-engine/src/mesh_ops.rs`); the session's `mesh_simplify`,
`mesh_progress`, `mesh_cancel`, `mesh_result` (bytes) and `mesh_apply`
(`src/api/mesh.rs`); the page's `ui/meshtools.js`.

| C++ | Where | Here |
| --- | --- | --- |
| The quadric edge collapse: each triangle's cheapest edge in a cache-friendly heap of 32-wide miniheaps, the new corner where the summed quadric is least, an edge refused on a border, where it would put a corner twice in a triangle, lay two triangles back to back, or turn one round or into a needle (then the triangle's next edge); stopped at the triangles wanted or at the first error reaching the maximum | `its_quadric_edge_collapse`, `MutableSkipHeapPriorityQueue` | **added**, to the bit: the same mesh and settings give the reference's triangles, corners and order (checked against its own code at the pinned commit built with the reference's flags, `-O3` and clang's default fused multiply-add: frog legs at 5 %, 0.1, 0.001 and 1, the trouble case, 3DBenchy at 50 %, Medium, Extra low and 2 000 triangles, the Stanford Bunny, a 3.6M-triangle Benchy; the reference's own tests ported). **differs**: the runs of triangles round a corner are moved to the end of their array when they outgrow it, where the reference shifts every later run along; the result is the same, and a 3.6M-triangle mesh halves in 5.8 s where the reference's code takes 195 s |
| "Simplify Model" in the object menu and the part menu, off while the tool is open | `append_menu_item_simplify`, `can_simplify` | **added** |
| The tool is not on the toolbar (`on_is_selectable` false); it works on one part: an object of one part selected whole is that part; otherwise "Simplification is currently only allowed when a single part is selected" | `get_model_volume`, `on_render_input_window` | **added**, the words said as an error |
| "Mesh name:" (cut to 30 characters with "..."), "Triangles:", the radio buttons "Detail level" (a slider of five: "Extra high", "High", "Medium", "Low", "Extra low": errors 0.001, 0.01, 0.1, 0.5, 1) and "Decimate ratio" (a slider and a number, 0 to 100 %, a ratio under 0 taken as 0.01; "%d triangles"); with "Detail level" the ratio and count shown are the preview's | `on_render_input_window`, `fix_count_by_ratio` | **added** (the count worked out in single precision as the reference does) |
| The preview: worked out on a worker thread whenever a setting changes (the one under way called off), with a progress bar and its percent; drawn in place of the part in its colour, "Show wireframe" drawing its edges in white over it | `process`, `on_render` | **added**: `mesh_simplify` holds on until done while the page asks `mesh_progress`; a later one stops the one before ("stopped"); `mesh_result` gives the mesh to draw |
| "Apply" (off while it works: "Can't apply when processing preview."), "Cancel" ("Operation already cancelling. Please wait a few seconds."); Apply puts the result in the part as one step, "Simplify <part's name>", lays what is painted and sprayed on the part on its new surface (`RepairPaint::restore`), stands the object on the bed | `apply_simplify` | **added** (`mesh_apply`; refused when the project changed after the preview was made) |
| An object of one part with 1 000 000 triangles or more, when loaded: "Processing model '%1%' with more than 1M triangles could be slow. It is highly recommended to simplify the model." with "Simplify model", which selects it and opens the tool | `add_simplify_suggestion_notification` | **added**, a note over the stage for each such object the first time the project shows it |

**Differs, on purpose:** "Detail level" starts at "Medium" and simplifies
with Medium's error. The reference's slider starts at "Medium" (`static int
reduction = 2`, GLGizmoSimplify.cpp l.280) while its first preview uses
Extra low's error (`Configuration::max_error = 1.`, GLGizmoSimplify.hpp
l.62), so what it shows on opening is not what the slider says (the same on
the fork's main).

### Emboss (the Text tool)

The pinned build shows `GLGizmoEmboss` on its toolbar ("Emboss" [T],
`GLGizmosManager.cpp::init`, icon `toolbar_text.svg`); the older
`GLGizmoText.cpp` is commented out of the build (`src/slic3r/CMakeLists.txt`
l.260), so this ports Emboss. Read from `Gizmos/GLGizmoEmboss.cpp/.hpp`,
`Jobs/EmbossJob.cpp`, `libslic3r/Emboss.cpp/.hpp`, `TextConfiguration.hpp`,
`EmbossShape.hpp`, `SurfaceDrag.cpp` (`calc_distance`, `calc_angle`,
`face_selected_volume_to_camera`, `get_volume_transformation`),
`Utils/WxFontUtils.cpp`, `Utils/RaycastManager.cpp`, `GUI_Factories.cpp`
(`append_menu_item_add_text`, `append_menu_item_edit_text`) and
`Format/bbs_3mf.cpp` (`TextConfigurationSerialization`, `to_xml(EmbossShape)`,
`read_emboss_shape`, `create_fix`). The solid and its place are the engine's
(`crates/edge-engine/src/emboss.rs`, `crates/edge-text`); the description in
a project `crates/edge-3mf/src/text.rs`; the fonts and calls the session's
(`src/api/emboss.rs`: `text_fonts`, `text_font_preview`, `text_part`,
`text_edit`); the page's `ui/text.js`.

| C++ | Where | Here |
| --- | --- | --- |
| T or the toolbar: with a text part selected, the tool opens on it; with an object selected, a text is added where the line of sight through the middle of the object's outline on the screen meets it (or below the object, square to it, when it meets nothing) and the tool opens on it; with nothing selected, an object of a text is made on the plate | `on_shortcut_key`, `create_volume`, `start_create_volume_without_position`, `find_closest`, `start_create_object_job` | **added** (the middle of the object's box as the view shows it, for the outline's middle) |
| "Add part" / "Add negative part" / "Add modifier" ▸ "Text" in the object menu, at the point the menu was opened; "Edit text" in the part menu of a text part | `append_menu_item_add_text`, `append_menu_item_edit_text` | **added** |
| A new text: "Embossed text", style "NORMAL" (wx's normal font: Helvetica on macOS, its point size 13 taken as the height in mm), 1 mm deep; its Z along the face's normal, its up the world's Z laid on the face, or the world's Y on a face looking up or down more than 0.9; the style's rotation after | `init_create`, `create_default_styles`, `create_transformation_onto_surface`, `suggest_up`, `apply_transformation` | **added**; Windows' and Linux's wx sizes (9 and 10) written but not measured |
| The solid: the letters laid out (advance widths, no kerning, new lines, a tab four spaces, alignment), each grown 50 shape units, united, shrunk back, healed; raised `depth` along Z, a part from 0.015 mm under its face, a negative part or modifier from 0.015 mm above it inwards; named after the text, new lines as spaces | `create_shape`, `union_with_delta`, `try_create_mesh`, `polygons2model`, `ProjectZ`, `text_volume_name` | **added**. **differs**: the caps are cut by ear cutting, the reference's by a constrained Delaunay triangulation: the same solid, other triangles |
| The text box, with "Embossed text cannot contain only white spaces." | `draw_text_input` | **added**; the box shows plain text, not the font (the reference draws it in the font with ImGui) |
| "Font": the installed fonts by name, each drawn in itself, with a filter; italic and bold ("Set italic"/"Unset italic", "Set bold"/"Unset bold": the family's italic or bold face, else a skew of 0.2 or a boldness of 20) | `draw_font_list`, `draw_font_preview`, `draw_italic_button`, `draw_bold_button` | **added**, and a list of the family's faces beside it (wx picks a face by weight and slant; here they are named). The count of fonts that could not be read is said under the list |
| "Height" (0.1 to 1000 mm), "Depth" (0.01 to 10 000 mm) | `draw_height`, `draw_depth`, `limits` | **added** |
| "Advanced": "Use surface", "Per glyph", "Alignment" (left, center, right; top, middle, bottom), "Char gap" and "Line gap" (points, half the ascent each way; "Line gap" only for several lines), "Boldness", "Skew ratio", "From surface" (twice the depth each way; not for an object of one text, nor with "Use surface"), "Rotation" (clockwise, ±180°), "Keep up", "Set text to face camera" | `draw_advanced` | **added**; "Use surface" and "Per glyph" below |
| "Per glyph": each line of the text laid along the outline the object's other printed parts have a third of the line's height over its base line, every letter as far along it as it is wide and square to it (looking 5 mm either way); with "Use surface" each letter cut from the surface where it stands. Not for an object's only printed part unless it is on already. While the tool is open the outlines are drawn | TextLines.cpp, `create_mesh_per_glyph`, `cut_per_glyph_surface`, `sample_slice`, `calculate_angles`, `can_use_per_glyph` | **added**, the outlines as lines, not tubes. **differs**, each an error there: letters left of the middle with a space among them (the reference takes a count for a place and moves the line); a part thinner than 5 mm each way (its letters face along the text; here off the part); a line where nothing is met anywhere (its letters on one heap; here the line stays flat); "From surface" (moves the letters there until the next edit drops it; here it stays) |
| "Use surface": the text cut from the surface of the object's other printed parts it is projected onto along its own Z, a part from 0.015 mm under that surface to the depth over it, a negative part or modifier from 0.015 mm over it to the depth under it; where the projection meets several layers of surface, the one nearest the text's plane, and a layer further back only where it fills what the nearer leave open; "There is no valid surface for text projection." when it meets none (the part kept as it was). The checkbox is off for an object's only printed part unless it is on already; turned on, the text's origin is moved onto the surface first (along its Z either way, else to the nearest point), and "From surface" is let go of and off. Made again on every change the panel makes (the text, the font and its options, the height and depth, the operation, "Rotation", "Set text to face camera"), as `UpdateSurfaceVolumeJob` is; a text added with the style's "Use surface" is cut from the surface it lands on, flat where it lands on none; an object of one text is never cut | `draw_advanced` (`can_use_surface`), EmbossJob.cpp `start_update_volume`, `create_volume_sources`, `cut_surface`, `cut_surface_to_its`, `create_emboss_projection`, `CreateVolumesJob::process`, `start_create_object_job`; SurfaceDrag.cpp `calc_surface_offset`; CutSurface.cpp `cut_surface`, `cut2model` | **added** (`edge_engine::emboss::emboss_on_surface`, `Model::text_surface`, `Model::text_surface_offset`; the session keeps the surface between changes). **differs**: the cut is made by one boolean of the model with the text's prism through `edge_mesh::boolean` rather than CGAL's corefinement, and the layers are ranked per patch by their distance from the text's plane rather than chosen point by point along the outline (`choose_best_distance`): the same where layers do not touch; a corner where two patches touch at a point only is made a corner of each, where `cut2model` shares one between four walls; a part whose mesh does not bound a volume is left out of the surface, where CGAL cuts open surfaces too |
| "Curve": "Curve text"; "Define by" "Angle" (the widest line's span, 0 to 359°) or "Radius" (0.1 to 10 000 mm), the other figure said under it, and what held the arc back ("Text is too long for this radius ...", "The text is too tall for a tighter curve ..."); "Side" "Arch" / "Smile"; "Letters" "Bent" / "Rigid". Ticked over a round face or, with "Use surface", a round object, it starts along that edge, else at 120° | `draw_curve`, `detect_face_circle`, EmbossBend.cpp | **added**. **differs**: the radius is typed, not slid; the arc is made when the slider is let go, not while it is dragged |
| Curved text with "Use surface": "Projection" "Per letter" (every letter set on the surface along the arc and cut along the surface's own normal, also past the edge seen from the text; the arc's middle reached by walking on the surface, the angle or the radius kept there; "On the surface: radius ..., span ...", "The surface has no arc of that size ...") or "Parallel" (the flat arc projected along the text's Z). "Per glyph" without the surface is not combined with a curve | EmbossBendSurface.cpp, `cut_curved_glyph_surface` | **added** |
| The arc drawn while the tool is open: the circle and its middle, in the text's plane, projected on the object, or as the letters were set out on it | `render_bend_overlay` | **added** |
| "Centre arc on object": the text moved so that its arc's middle is that of the round face under it, or of the object | `center_arc_on_object` | **added** |
| "Collection": which font of a file that holds several (a `.ttc`, as most of macOS's are) the text is drawn with, by its number, the first unless one is picked | `draw_advanced` (`collection_number`), Emboss.cpp `font_index`, bbs_3mf.cpp `COLLECTION_NUMBER_ATTR` | **added**: each font by its number and its name. **differs**: the reference finds the file by the font chosen and then draws with its first font whatever face that was ("Helvetica Bold" is drawn as Helvetica until the number is picked by hand); here the face chosen is the one drawn, and its number is written with it, so that the reference draws it too. A text read is drawn with the font its number says, the first without one, as it was made |
| Mirroring a text: about its own middle, along its own X or Y | `GLGizmoEmboss::do_mirror`, which nothing calls; the part menu mirrors the solid as it stands | **added**: "Mirror" in the panel, with the SVG tool's two buttons and words; a text with "Use surface" is cut again. The part menu's "Mirror" as there |
| "Operation": "Join", "Cut" (context "EmbossOperation"), "Modifier"; not for the object's last printed part ("You can't change a type of the last solid part of the object.") | `draw_model_type` | **added** |
| Every change remakes the part in the session (jobs; "Emboss attribute change"), the add is "Add Emboss text Volume" / "Add Emboss text object" | `process`, `UpdateJob`, `create_volume` | **added**: the changes made while the tool stays open on one text are one step of the history; the reference takes one for each change |
| A font a project names that is not installed: "Can't load exactly same font ...", only the font can be chosen, then "Apply" | `create_notification_not_valid_font`, `m_is_unknown_font` | **added** |
| "Insert...": "Shapes" (the 25 of `resources/shapes/inline`, by category), "Symbols" (122 characters in eight groups, drawn by the bundled symbol font where the text's font lacks them, which the tip says) and "My SVGs" ("From SVG file...", the SVGs of the project's texts and those chosen since the start). Put where the caret is, in place of what is selected; Shift keeps the list open. At most 200 in a text and 32 different ones. An SVG becomes one solid outline as high as a capital. In the text's box they show as they are | EmbossInsert.cpp | **added**. **differs**: why a file is not taken is said in the list, not in a message box |
| Shapes among the letters: their height against a capital, on the base line or in the middle, with their own room at the sides; bold and slanted as the letters are, laid out, bent, set "Per glyph" and cut from a surface with them. The part's name has them as "[star]". A character no shape stands for shows nothing, and the panel says how many do | InlineShapes.cpp `place_inline_shape`, `load_inline_svg`, `text_volume_name`; `GlyphSourcesState` | **added**; that some are missing is this app's own note |
| What a project says of a text part: `slic3rpe:shape` (scale, unhealed, depth, use surface, the bend, the fix transform, an SVG's paths) and `slic3rpe:text` (the text, its table of shapes, whose SVGs travel as `3D/inline_<hash>.svg`, one for each content, style name, font descriptor and its type, char gap, line gap, line height, boldness, skew, per glyph, alignment, collection, family, face name, style, weight); the fix is the move to the middle of the mesh's box, which the reference reads back after it centres the mesh | `TextConfigurationSerialization`, `to_xml(EmbossShape)`, `read_emboss_shape`, `read_old`, `create_fix` | **added** (section 15): read, written as the reference writes it (its escapes, numbers to seventeen significant digits, its stream's `max_digits10`), written back as read while the text is unchanged; the text's frame is the part's matrix times the fix's undoing, as `update_volume` makes it |

**Fonts.** The system's, from the platform's standard folders only
(macOS: `/System/Library/Fonts` with `Supplemental`, `/Library/Fonts`,
`~/Library/Fonts`; Windows: `%WINDIR%\Fonts`, `%LOCALAPPDATA%\Microsoft\Windows\Fonts`;
Linux: `/usr/share/fonts`, `/usr/local/share/fonts`, `~/.local/share/fonts`,
`~/.fonts`; only macOS's checked). A font file is untrusted: only its table
directory and five small tables are read to list it, a file over 64 MB is
not read, a font that does not hold together is left out and counted.
TrueType and CFF outlines, single fonts and collections; left out: CFF2
(variable OpenType outlines, which `ttf-parser` reads only with a feature
this build does not take), bitmap and colour fonts, and families whose name
starts with a dot (macOS's hidden faces, which its own list leaves out).
On macOS this finds 775 faces in 370 files; SF India's CFF2 faces, Apple
Color Emoji (over 64 MB) and one bitmap font are left out. The bundled ones:
only those with a licence beside them in the reference's `resources/fonts`,
NanumGothic (`OFL.txt`) and the symbol fallback
(`OFL-NotoSansSymbols2.txt`), read from there and not copied here; the
reference offers NanumGothic and HarmonyOS Sans SC only on Linux and
Windows (`Label::initSysFont`), and HarmonyOS Sans SC and Noto Sans KR have
no licence file in the pin, so they are not offered. The page is given
families, faces and drawn samples, never a file's place. A project's font
is written on macOS as the reference writes it (`wxFontDescriptor_MacOsX`,
wx's version 2 descriptor of the PostScript name and size, and the face
name, style and weight as wx names them), else, and for a bundled font, as
the file's name only (`file_name`); it is found again by that PostScript
name, then by the face name with its weight and slant, then by the file's
name.

**How it was checked.** Tests: the solid against its shape (closed, its
volume the shape's area times the depth, its extent off the face), the
style's options (a char gap of 100 units widens two letters by 100/1000 em,
two lines are a line height apart), the placement (a wall's text upright
and reading left to right, a top face's with the world's Y up, the turn
read back), "From surface" and "Set text to face camera", a text added,
made again as one step, saved and read back (the frame read back is the
frame saved, the description written back unchanged when unchanged, the
slice the same), and a text the reference centred made again in its frame.
In the reference: a project saved here with a text on the 3DBenchy hull
(`work/text/benchy_neg.3mf`, a negative text "Edge", Helvetica 7 mm, 1 mm
deep) loaded and sliced by the pinned build's command line, 240 layers as
here, and written back by it (`--export-3mf`) with its `slic3rpe:shape` and
`slic3rpe:text` as they were (the reference reads it as a text part) and
the part's component moved to the middle of its centred mesh, as the fix
says. Filament: the reference 3778.02 mm, here 3767.35; the same text as a
printed part, 3788.99 and 3778.00: the text adds 10.97 mm there and 10.65
here; the 0.3 % left is this engine's own on the 3DBenchy. Not checked: the
reference's GUI opening such a project's text in its Emboss tool (its window
is not opened here); the reference reads its own `wxFontDescriptor_MacOsX`
through wx, which was read from wx's source (`wxNativeFontInfo::FromString`,
version 2), not run. In the browser pane: the panel, the font list drawn in
each font, a text added on the 3DBenchy's hull from the object menu, made
again as it was edited, saved and restored as editable, made negative and
sliced; a negative text on the OrcaCube's top face sliced and seen engraved
in Preview (`~/Dev/EdgeSlicerRS-shots/text/`).

**"Use surface", how it was checked.** Tests
(`crates/edge-engine/tests/emboss_surface.rs`): on a flat face the solid
is the flat text's outline, 0.015 mm deeper as the reference makes it; on
a cylinder and a sphere every corner within the depth of the surface and
the volume the shape's area times the thickness to a tenth; across the
edge between two faces of a block both faces carry it, moved off each by
the depth along the text's Z; a negative part and a modifier inwards, and
sliced; two plates one behind the other (the one behind not used where
the front one covers it, used past its ends); turning it on moves the
text onto the face; saved, read back with `use_surface`, made again the
same and sliced the same; and the reference's own checks of its cut
(`test_emboss_bend.cpp` `check_on_surface` on its sphere, lying cylinder
and cylinder cap): one piece a letter, every corner of the cut on the
target to 1e-3 mm, its area seen along Z the shape's to 2e-3, closed. In
the session: turned on and off, a keystroke reusing the surface kept, the
only printed part not cut. In the reference: projects saved here with a
use-surface text on the 3DBenchy's hull ("Edge", a part and a negative
part) and on a cylinder loaded and sliced by the pinned build's command
line, which keeps the stored mesh: the same layers, filament within 0.1 %
(the hull text as a part 3788.7 mm there, 3793.3 here), and written back
by `--export-3mf` with `use_surface="1"`. Not compared: the reference's
own cut, which only its GUI makes (its window is not opened here). How
long: on the 3DBenchy (225 154 triangles) the surface takes 150 to
200 ms once for a frame; each keystroke after that 25 to 95 ms, or 150
to 250 ms when the text grows past the box the model was cut down to
(release build). In the browser pane: a text on a cylinder made flat,
then "Use surface" (wrapped round it, its ends left off where the face
turns away), "Rotation" and "Cut" with it on
(`~/Dev/EdgeSlicerRS-shots/text-surface/`).

**Errors found in the C++** (by reading the pin; not run, no fix PR
opened from here): `Model.cpp` l.3193, `ModelVolume::split` resets a
text's `text_configuration` but not its `emboss_shape`, so each piece of a
split text reads as an SVG part (`is_svg()`, Model.hpp l.1164: a shape and
no text) though it has no SVG; here a piece keeps neither, nor does one of a
split SVG drawing.
`GLGizmoEmboss.cpp` l.1237, `create_default_styles` falls back to
`resources/fonts/NotoSans-Regular.ttf` when no installed font loads, a file
the pin does not carry; here, with no font at all the tool says so. Not an
error but worth knowing: "Boldness" is shown in "points" and stored as a
value the reference divides by the size before growing the outline in font
units (`apply_font_prop`), which `TextConfiguration.hpp` calls mm; it is
taken as the reference takes it.

**Not yet**: the style list (saving, renaming, other styles, kept in the
app's settings), dragging the text over the surface and the 3D move and
rotate handles, the QR code / barcode part.

### SVG

Read from `Gizmos/GLGizmoSVG.cpp`, `Jobs/EmbossJob.cpp`, `SurfaceDrag.cpp`,
`libslic3r/NSVGUtils.cpp`, `Emboss.cpp`, `EmbossShape.hpp`, the pin's
`nanosvg.h`, `Format/bbs_3mf.cpp` and `GUI_Factories.cpp`
(`append_menu_item_add_svg`, `append_menu_item_edit_svg`). The file is read
by `crates/edge-svg`, the part made by `crates/edge-engine/src/emboss_svg.rs`
with the Text tool's solids, places and "Use surface"; the description in a
project `crates/edge-3mf/src/svg.rs`; the session's calls `src/api/svg.rs`
(`svg_part`, `svg_edit`, `svg_save_as`, `svg_paths`, `svg_split`,
`svg_shape`); the page's `ui/svg.js` and, for what is asked before a
drawing is made, `ui/svg-made.js`. "SVG (Split)" and "Shape..." are read
from `libslic3r/SvgSplit.cpp`, `libslic3r/SimpleShape.cpp`,
`GUI/SvgSplitDialog.cpp` and `GUI/SimpleShapeDialog.cpp`.

| C++ | Where | Here |
| --- | --- | --- |
| No button on the toolbar; "Add part" / "Add negative part" / "Add modifier" ▸ "SVG" in the object menu, at the point the menu was opened; "Add Primitive" ▸ "SVG" on the plate; "Edit SVG" in the menu of a part made of a drawing | `on_init`, `append_menu_item_add_svg`, `append_menu_item_edit_svg` | **added**; "Edit SVG" also in the menu of an object of one drawing |
| File > Import of a .svg, and a .svg dropped on the view: on the object under the pointer, else an object of its own | newer than the pin: Plater.cpp `import_svg_files`, `emboss_svg` | **added**: import makes an object of its own; a file dropped goes on the object under the pointer or where the pointer is on the bed. **not yet**: dropping other kinds of file |
| "Import SVG", "How should "%1%" be imported?": "SVG" or "SVG (Split)" | SvgSplitDialog.cpp | **added**, for File > Import, a dropped file and "Add Part" ▸ "Load..."; each choice is a button with what it does under its name |
| "SVG (Split)" beside "SVG" in "Add Part" and "Add Primitive": one part for each fill and stroke, less what is painted over it, named after the file and its place in it, all of one group and as deep as each other | SvgSplit.cpp `split_svg_by_shapes`, GLGizmoSVG.cpp, EmbossJob.cpp | **added**, one step of the history; the parts are put on a surface together and keep the picture |
| "Filaments of SVG colours": each colour with its parts and area, the filament nearest it, red where none is near; "Add filaments for unmatched colours" | SvgSplitDialog.cpp, `svg_split_colors` | **added**, with one filament per colour in a list. The new filaments are the project's own "Add filament" with the colour, a step each |
| "Shape..." in "Add Part", "Add Negative Part", "Add Modifier" and "Add Primitive": "Circle", "Square", "Triangle", "Pentagon", "Hexagon", "Octagon", "Star" and "Ring", with "Width", "Depth", "Points", "Inner size", "Corner radius", "Filament", "Project onto surface" and a picture; "Edit shape..." in the panel of one | SimpleShape.cpp, SimpleShapeDialog.cpp | **added**, and the sizes used last are offered again. **differs**: an object of the shape alone is renamed with it when it is made another one |
| A new drawing: 10 mm deep, "Use surface" on when it is put on a surface; its size the file's (a unit is 1/96 inch unless the file says more); its up as a text's | `create_volume`, `get_file_name`, `init_da` | **added** |
| Fills by the drawing's own rule (`nonzero`, `evenodd`), strokes with their width, joins, ends, mitre limit and dashes; shapes grown 50 units, united, shrunk back, healed | NSVGUtils.cpp `create_shape_with_ids`, `union_with_delta` | **added**. **differs**: see below |
| What is not made as it is drawn: opacity, colour gradients, open filled paths, invisible shapes, strokes too thin, outlines that could not be healed | `create_shape_warnings` | **added**, said at the top of the panel, all of them in its tooltip |
| The file: "Reload SVG file from disk.", "Change to another .svg file", "Forget the file path", "Bake", "Save as '.svg' file"; its name, its path in the tooltip, a picture of the drawing | `draw_filename`, `draw_preview` | **added**, one menu for all five. The picture is the outline that is made, not the file drawn |
| "Depth", "Size" with the proportion locked or not and "Reset scale", "Use surface", "From surface" (twice the depth each way), "Rotation", "Mirror vertically" / "Mirror horizontally", "Face the camera", "Operation" | `draw_depth`, `draw_size`, `draw_use_surface`, `draw_distance`, `draw_rotation`, `draw_mirroring`, `draw_face_the_camera`, `draw_model_type` | **added**, each change a step of the history. Sizes and turns are those in the scene, whatever the object and the part are scaled by or mirrored |
| `<slic3rpe:shape filepath= filepath3mf= …>` and the drawing itself as `3D/<name>.svg` | `to_xml(EmbossShape)`, `_add_svg_files` | **added**, read and written. **differs**: parts of one drawing share its entry, and two drawings of one name get names of their own (`mark.svg`, `mark_2.svg`), where the reference writes one name several times into the package |
| "Private protection" before a project is saved that would hold a drawing's path for the first time | Plater.cpp | **added**. **differs**: "No" leaves out the path only; there every drawing of the project stops being editable |

**A drawing is untrusted.** At most 8 MiB, 20 000 shapes, 50 000 paths,
250 000 points and 2 000 000 points once its curves are flat; more is
refused in words. Nothing in it is run or fetched: scripts, style sheets,
`<image>`, `<use>`, entities and links are passed over.

**Differs from the reference on purpose** (its reader's slips, not taken
over): `preserveAspectRatio` is kept to when a drawing's size does not match
its view box, where the reference stretches it; a comment ends at `-->`, not
at its first `>`; shapes in `clipPath`, `mask`, `pattern`, `symbol` and
`marker` are not drawn; the mitre limit limits; a dash pattern too fine is
refused where it runs on without end there; the pieces of a drawing that is
split are plain meshes, where there each still counts as the whole drawing.

Of a drawing taken apart: all 148 colour names, `rgb()` with spaces or
percentages and `rgba()` are read, where the reference's reader knows ten
names and makes the others one grey, so that they share a filament; and on
an object of which the drawing meets nothing the parts go below it by the
size of the whole drawing, not of the first part, so that none reaches in.

**How it was checked.** Tests: `crates/edge-svg/tests/svg.rs` (sizes, units,
fills, strokes, dashes, transforms, broken files and the limits) and
`split.rs` (the areas of the parts and shapes against sums by hand),
`crates/edge-engine/tests/emboss_svg.rs` (the solid's volume and extent;
added, saved, read back, saved again, the slice the same; on a mirrored,
turned and unevenly scaled object), `src/api/svg/tests.rs`. In the
reference: a cylinder with a drawing cut into its top, one as a modifier
with the second filament and one standing out of its wall, all with "Use
surface", beside an object of one drawing, saved from the page and sliced by
the pinned build's command line: 150 layers in both, 8538.0 mm of filament
there and 8529.5 here, walls and top and bottom surfaces the same to 0.05 %;
its `--export-3mf` writes the four descriptions back as they were, and the
page opens that file and edits them. Not checked: the reference's window on
such a project. In the page, by `--serve`: a file dropped on an object and
on the bed, File > Import, each control of the panel, the file's menu, undo
and redo, the question at saving, and files that are broken, too large, too
complex, or hold a script and a link.

**Not yet**: QR codes and barcodes, dragging the drawing over the surface and the
3D handles, style sheets and `<use>` in a file, a .svg on the command line.

### Measure and Assemble

Read from `Gizmos/GLGizmoMeasure.cpp`, `Gizmos/GLGizmoAssembly.cpp`,
`libslic3r/Measure.cpp`, `GUI/UltraFitGeometry.hpp`, `libslic3r/AutoDrop.cpp`
and `GUI_ObjectList.cpp` (`merge`). What a mesh's features are and how one part
comes to another is `crates/edge-measure`; the model's side is
`crates/edge-engine/src/measure.rs` and `assembled.rs`; the calls are
`measure_pick`, `measure` and `measure_edit` (`src/api/measure.rs`), and the
edits `assemble` and `auto_drop`; the page is `ui/measure.js`.

A pick is kept as a point on a triangle of a part and its feature is found
again after each change, so it stays on its part through a move, a turn, a
scaling, an undo or a redo, and is let go of when the part goes.

| Reference | Source | Here |
|---|---|---|
| Picking a corner, an edge, a circle or a plane under the pointer; Shift for a point of it; the middle of a circle or a polygon | `on_mouse`, `Measuring::get_feature` | **added**. A drag turns the view. The tools are over the plate and by [U] and [Y]. On a part scaled unevenly a circle is an ellipse: its sides are edges and it is no circle |
| "Selection 1" and "Selection 2" with "Diameter" and "Length", "Reset"; the first clicked again gives its place to the second | `show_selection_ui` | **added** |
| "Angle", "Perpendicular distance" / "Distance", "Direct distance", "Distance XYZ", each copied to the clipboard | `show_distance_xyz_ui`, `get_measurement` | **added**. **differs**: the direct distance of two edges is that of the two segments, a circle is measured from its middle, to a face as to the face's plane, and an undo is named by the button ("Center coincidence"), not by the reference's inner name ("RotateThenMoveInMeasure") |
| "Edit to scale", "Scale all" | `render_dimensioning` | **added**, in the panel, for an edge's length, a circle's diameter and a distance within one copy: that copy is scaled about the middle of its foot |
| "Assemble": the four modes, "Center coincidence", "Parallel", "Flip by Face 2", "Coincide points", X, Y and Z | `GLGizmoAssembly.cpp`, `set_to_*` | **added**. A part of the same object is moved within it, another object whole. X, Y and Z are also between the middles of circles, and Z can be set between two objects |
| "Auto-fit" | `ultra_fit_for_print_and_merge`, `roll_by_containment`, `roll_by_collision` | **added**: face to face, then turned to where the outlines fit and the bodies meet least; straight sides are laid exactly along one another. **not yet**: two hemispheres put middle to middle by the spheres fitted to them |
| "Adjust part 2 (live)": "Rotate (Part)", "Offset", "Parallel distance", "Orbit" | `ultra_adjust_*` | **added**; a drag is one step of the history |
| "Merge parts"; "Assemble" in the menu of several objects | `ultra_merge_parts`, `ObjectList::merge` | **added** |
| "Auto-Drop" in an object's menu; off for an object an assembly leaves over the bed | `turn_off_auto_drop_after_lift`, `Selection::set_auto_drop` | **added**. An object read with it off keeps its height when it is moved here. **differs**: the tool turns it off by itself and says so; there is no "Auto-Drop for …" box in the panel |
| The curved patch's angle and spread as settings, "Exact highlight", the explosion ratio, the assembly view | the same | **not yet**: a patch is taken at the reference's own defaults |

Tried in the page: every row above, but not the middle of a polygon. On
500,000 triangles the first look takes a third of a second, each later one
2 to 4 ms and "Auto-fit" 70 ms.

### Texture displacement

Read from `Gizmos/GLGizmoTextureDisplacement.cpp`,
`Jobs/TextureDisplacementBakeJob.cpp`, `libslic3r/TextureDisplacement.cpp`
and `libslic3r/TextureBake/`. The relief is baked into the mesh: slicing reads
nothing of the layers. The bake is `crates/edge-texture`; the model's side is
`crates/edge-engine/src/textured.rs`, the project's
`crates/edge-3mf/src/texture.rs`; the calls are `texture_state`,
`texture_edit`, `texture_bake` and, in bytes, `texture_image`
(`src/api/texture.rs`), with `paint_open`'s kind `texture` (`slot`, `part`);
the page is `ui/texture.js`, its brush `ui/paint.js`.

| Reference | Source | Here |
|---|---|---|
| The layers of a part, up to eight, each with its own paint: "Add layer", "Move up", "Move down", "Remove this layer", "not painted" | `render_layer_card`, `add_texture_layer` | **added**. One part of the object at a time, chosen by name; a stroke on another part is not taken. Each change is one step of the history, by the reference's names |
| "Built-in" textures and one's own | `render_texture_grid` | **added**: the textures beside the profiles (`textures/displacement`), and any image the page can show, stored with the project. **differs**: there is no personal texture folder ("My textures"), and the path of an image is not kept in the project |
| "Depth", "Tile size", "Rotation", "Midlevel", "Smoothing", "Invert", "Tile" with "Repeat" and "Mirrored repeat"; "Blend" | the same | **added** |
| "Mapping": "Triplanar (blended)", "Cylindrical", "Spherical" | `TextureProjectionMethod` | **added**. **not yet**: "Model UV" (the models are read without texture coordinates of their own). A layer of a C++ project that has it is kept as it is and named as one that cannot be baked here |
| "Mapping": "Unwrap (LSCM)" with the "UV Editor": "Unwrap", "Seam angle", "Connect islands"; islands moved, turned (R, the right button), sized (S) and snapped, vertices and edges dragged; "Mark seams", "Path", "Clear seams", "Average scale", "Cut", "Join", "Unjoin", "Clear UV edits"; over "Height map", "Checker" or "Distortion" | UVEditorCanvas.cpp, `run_uv_command`, TextureDisplacement.cpp `segment_into_charts`, `unwrap_patch`, MeshBoolean.cpp `parameterize_lscm` | **added** (`edge_texture::unwrap`, `edge_engine::textured::unwrapped`, `src/api/texture/unwrap.rs`, `ui/unwrap.js`). It is kept in the project as the reference keeps it, with a word for what it was made for. **differs**: the editor is a pane over the 3D view, not a window beside it, and the texture is seen on the model as the islands lie while it is open; islands made for other paint or other seams are not put on the pieces there are now, by number: they are laid out anew, and a bake says so; a layout follows a part that is turned or scaled evenly; "Cut" keeps the cuts there are, and parts along edges beside the middle; curved pieces are laid the same way round as flat ones, so they join the net |
| "From view": "Capture current view", "Project only on visible", "Projection frame" with "Opacity", "Apply projection frame", "Clear" | `capture_view_projection`, `select_visible_faces`, `apply_projection_frame`, TextureProjectorFrame.cpp | **added** (`paint_event`'s `look`, `src/api/paint/look.rs`; what is seen is `edge_mesh::selector::seen`; the frame is `ui/projector.js`). It is kept in the project as the reference keeps it. **differs**: the image comes from where it was looked from on a turned or scaled part too; the paint ends at the frame's border, where the reference takes whole triangles by their middles; another part of the object hides what is behind it; a view taken anew takes a frame's place; the frame stands over the 3D view, not in a window of its own, and the model is turned and painted through it |
| Painting: circle, sphere, triangle, connected area; the right button and Shift erase; "Select whole model", "Erase whole model" | `on_render_input_window` | **added** |
| "Resolution", "Auto" and "Budget"; "Bake" with its progress and "Stop"; the warning when the budget kept less than it takes | `recommend_v2_resolution`, `run_texture_bake` | **added**. **differs**: the painted surface is cut across each triangle's longest edge, on a mesh whose corners are shared, so that nothing comes apart and no slivers are to be collapsed ("Regularize"); the warning only comes when detail was lost. Supports, seams, fuzzy skin and colours painted on the part stay on it, on the relief too. The foot stays flat. The bake goes on when the tool closes, as there, and the project may be worked on meanwhile; a part whose own mesh, layers or paint are others by the time it is done is left alone, and said so (the reference puts the relief of the old ones in their place). One mesh operation at a time: another tool's calls the bake off, which is said too |
| A text or an SVG drawing baked | `detach_mesh_recipes_after_texture_displacement` | **added**: it is a plain mesh from then on, which the panel says before |
| "Adjust placement", "Adjust image", "Edge fade", the previews ("Normal", "Fast", "Checker", "Distortion", "Wireframe") | the same | **not yet**: what is painted is shown as paint, the relief once it is baked |
| "Colors" and "Mix filaments"; the "Pro" mode: "Remesh", "Subdivide", "Smooth result", the classic pipeline, "Align mesh to texture edges" | the same | **not yet** |

### Edit

Read from `Gizmos/GLGizmoEdit.cpp` and `libslic3r/MeshEdit.cpp`. The geometry
is `crates/edge-edit`, the model's side `crates/edge-engine/src/edited.rs`, the
calls `shape_look`, `shape_push` and `shape_bevel` (`src/api/shaping.rs`), the
page `ui/shaping.js`. A pick is the anchor of "Measure", so it stays on its
face through a push, a move and an undo.

| Reference | Source | Here |
|---|---|---|
| "Select": "Face", "Curved face", "Edge chain", with "Face tolerance", "Curvature per step", "Total curvature" and "Edge angle"; what is under the pointer lights up, a click takes it; Esc lets go of it, then closes | `render`, `update_hover`, `on_edit_char` | **added**. **differs**: the tool works on the printed part under the pointer, with nothing to be selected first; angles and areas are those of the part as it stands in the scene, also when it is scaled unevenly. **not yet**: negative parts and modifiers |
| "Push / pull": the arrow, "Distance", "Snap", "Step", "Apply", "Clear selection"; the part may run through itself after | `begin_drag`, `apply_push`, `translate_region` | **added**; what is painted stays, as there. **differs**: what was sprayed moves with the face, where the reference leaves its field behind and the next bake loses it (a sculpted surface's too); a typed distance is taken as typed, "Snap" is for the arrow; while it is dragged the face alone is shown where it would go, and the part is changed as it is let go of; a face pushed out at the far side, which would turn the part inside out, is refused |
| "Bevel": "Width", "Segments", "Profile" with "Chamfer" and "Round", "Apply bevel"; the width clamped to what fits | `apply_bevel`, `bevel_edges` | **added**. **differs**: inside corners are filled where the reference refuses them; one width along the whole chain, limited by the flat faces beside it and not by the triangles; what is painted is laid out on the new triangles, where the reference takes it off; "Round" starts with 8 segments and not with 1, which is a chamfer. **not yet**: the live preview; edges of one part whose corners are cut together (three edges of a cube are cut one after another); a chain over a curved surface, which the reference rounds from a distance field (OpenVDB), is refused when it has no room |
| "Round all edges...", "Exact fillet / chamfer (CAD)..." | `render_input_window` | **not yet**: they need OpenVDB and OpenCASCADE |
| A text or an SVG drawing edited | `commit_to_volume` | it is a plain part from then on, as its words or its drawing no longer make that shape; undone, it is a text again |
| "Undo", "Redo" of the tool's own | `do_undo` | the app's own history: each push and each bevel is one step ("Edit", "Bevel edges") |

### Sculpt

Read from `Gizmos/GLGizmoSculpt.cpp` and `libslic3r/MeshSculpt.cpp`. The
geometry is `crates/edge-sculpt`, the model's side
`crates/edge-engine/src/sculpted.rs`, the calls `sculpt_...`
(`src/api/sculpting.rs`), the page `ui/sculpting.js`. The page sends the lines
of sight under the pointer and is sent the triangles that changed, which it
puts over those of a copy of the object's mesh; letting go of the button makes
the stroke one step, "Sculpt".

| Reference | Source | Here |
|---|---|---|
| "Brush": "Grab", "Inflate", "Deflate", "Smooth", "Flatten", "Crease", "Pinch", "Nudge", "Snake Hook", "Clay Strips", "Mask"; the keys 1 to 9, 0 and - | `Brush`, `on_sculpt_char` | **added**, in a list. **differs**: "Grab" holds the corners it took and moves them by the strength's share of the way; there the brush goes the whole way, so that under 100 % the surface slips off it. **not yet**: the brushes' icons |
| "Brush size" (0.4 to 20 mm), "Strength", "Smooth falloff", "Preserve volume (Taubin)", "Clay height", "Mask strength"; Ctrl with the wheel; F and Shift+F, then the mouse, a click or Enter to keep it, Esc to cancel | `on_render_input_window`, `begin_adjust` | **added**. **differs**: the brush is round in the scene, also on a part scaled unevenly, where the reference's is stretched with it |
| Ctrl turns a brush about, Shift too; Ctrl with a brush that has no opposite is the view's; beside the object the view turns; Esc takes the stroke back | `gizmo_event`, `on_mouse` | **added** |
| The part that is selected | `on_is_activable`, `selected_volume` | **added**. **differs**: a press takes the printed part under the pointer, whichever is selected. **not yet**: negative parts and modifiers |
| "Protect bed contact", "Protect sharp edges" with "Edge angle", the mask with "Clear mask" | `refresh_masks`, MeshSculpt.cpp | **added**; what is held is tinted. **differs**: the side on the bed is the one that is there as the part stands, where the reference takes the lowest side in the part's own frame, so that a turned part has the wrong one; the mask is kept through undo and redo as long as the triangles are the same |
| "%1% triangles", whether the mesh is fine enough for the brush, "Subdivide to %1% triangles" up to 2,000,000 | `do_subdivide` | **added**, one step ("Subdivide for sculpting"); what is painted is carried over exactly |
| Painted supports, seams, colours and fuzzy skin stay | `end_stroke` | **added** |
| A text or an SVG drawing sculpted | `end_stroke` | a plain part from then on, as with "Edit"; undone, it is a text again |
| "Quad remesh..." | `on_render_input_window` | **not yet**: it needs QuadriFlow |

**Seen** in the page (`--serve`): every brush on a block of 49,152 triangles,
turned about with Ctrl and with Shift; the triangles shown after each stroke
those of the model's own mesh (to a millionth of a millimetre); the mask, the
bed and the sharp edges held; the keys, the wheel, F and Shift+F, Esc within a
stroke and a cancelled pointer; undo and redo; a part turned, mirrored, scaled
unevenly and painted; two copies of one object, two objects of one mesh, two
parts of one object, a text, a second plate; a part of 502,600 triangles (a stroke of
twenty steps in 0.25 s, 0.5 s to put it into the model). **Not tried**: the app's own window, a pen, other languages.

### Repair/Remesh, and the object list's mesh warning

Read from `GUI_Factories.cpp` (`append_menu_item_fix_through_netfabb`),
`GUI_ObjectList.cpp` (`repair_by_remesh`, `volume_bed_direction`,
`get_mesh_errors_info`, `fix_through_netfabb`), `RemeshDialog.cpp`,
`libslic3r/MeshRemesh.cpp/.hpp`, `MeshRepair.hpp`, `MeshRepairStub.cpp`,
`OpenVDBUtils.cpp` (`remesh_by_voxels`, `mesh_to_grid`, `grid_to_mesh`),
`QuadRemesh.hpp`, `TriangleMesh.cpp` (`fill_initial_stats`,
`trianglemesh_repair_on_import`), `Model.cpp` (`get_object_stl_stats`) and
`Format/bbs_3mf.cpp` (`mesh_stat`). The mesh's side is `edge_mesh::remesh`;
the model's `Model::set_part_meshes`, `printed_meshes`, `part_bed_direction`
and `Shape::part_errors` (`mesh_ops.rs`); the session's `mesh_repair_info`
and `mesh_repair`; the page's `ui/meshtools.js`.

What the reference repairs with. On every platform, "Repair/Remesh"
rebuilds the parts from their signed distance field (OpenVDB), with the
options of "Repair by remeshing" (MeshRemesh.cpp); "Round all edges..."
(the same field, opened and closed) and "Quad remesh..." (QuadriFlow) stand
beside it when the build has those libraries, which the pinned macOS build
has. "Fix model" (Windows 10's repair service) is on Windows only and is
not offered elsewhere. `MeshRepairStub.cpp` is only what a build without
OpenVDB links, and it hides the entries it cannot do. So "Repair" here is
"Repair/Remesh", and "Remesh" is that same rebuild: the reference has no
remesh of its own besides it but the quad one.

| C++ | Where | Here |
| --- | --- | --- |
| "Repair/Remesh" ("Rebuild the selected parts as watertight meshes (detail below ~0.1mm may be lost)") in the object menu and the part menu, before "Simplify Model"; for the object's printed parts, those of several objects or the parts selected, one step | `append_menu_item_fix_through_netfabb`, `repair_by_remesh` | **added** |
| "Repair by remeshing": "Voxel size:" (the part's own: its box's diagonal over 300, 0.05 to 0.3 mm; shown to three figures), "Keep the bottom flat:", "Bottom slab height:" (2.5 voxels), "Preserve sharp edges:", "Feature angle:" (45°), each with its tooltip; "Triangles: %llu -> about %llu" (two triangles a voxel of surface, to two figures); "Painted supports, seams and colours are cleared by a remesh."; "Remesh", "Cancel"; the choices kept for next time; the clamps 0.02–5 mm, 0–50 mm, 5–175° | RemeshDialog.cpp | **added**, a dialog of the page, the choices kept in the page's own store. **differs**: a voxel size left at the part's own is each part's own and is not kept. The reference means the same (`repair_by_remesh` compares the field with the part's size) but shows the size to three figures and reads that back, so the comparison does not hold (0.0924 is not 0.092376) and the rounded size is kept and offered for every part after (GUI_ObjectList.cpp l.6494, RemeshDialog.cpp l.24) |
| Each part rebuilt in its own frame, the bed's way found through the first instance (`volume_bed_direction`); the base kept flat by cutting a slab off, remeshing the rest and joining the slab back by a union, the whole part remeshed with the reason when there is no flat base; the corners within a voxel of a sharp edge (or of an open one) pulled onto it | `remesh_with_options`, `remesh_keep_flat_bottom`, `snap_to_sharp_edges` | **added**, as the reference has it (`edge_mesh::remesh`); the sharp edges taken in the order of their corners where the reference takes its hash map's |
| The field and its surface: OpenVDB's `meshToVolume` on each shell of volume (a band of three voxels), `csgUnion`, `levelSetRebuild`, `volumeToMesh` at no adaptivity, its quads cut in two, turned outward | OpenVDBUtils.cpp `remesh_by_voxels`, `mesh_to_grid`, `grid_to_mesh` | **differs**: done here without OpenVDB (`edge_mesh::remesh::voxel_remesh`): the same band and steps, inside told by a vote of rays along the three axes, a point per crossed cell (one per patch of it) and a quad per crossed edge, walked so it is closed. The result is of the same kind, not the same triangles. Where every shell is of no volume the reference falls back on the whole mesh without its voxel scale (OpenVDBUtils.cpp l.88), an obvious slip; here at the size asked |
| One step "Repair by remeshing"; what is painted and sprayed on a repaired part laid on its new surface (RepairPaint.cpp `restore`: no farther than 2 % of its size or three voxels, facing the same way), the other parts' as it was; then "Repaired %1% part(s) by remeshing." or "Repaired %1% part(s), %2% failed.", " Triangles: %1% -> %2%.", " %1% part(s) had no flat bottom to protect." | `repair_by_remesh` | **added**, and "Custom supports and color painting were removed before repairing." said only when a paint has no surface left (`mesh_repair`, its progress from `mesh_progress` said in the status line); the reference shows a busy cursor while it works |
| The object list's warning icon on an object or a part whose mesh has open edges or repaired errors; its tooltip "%1$d error repaired" / "%1$d errors repaired", "Remaining errors:", then "%1$d non-manifold edge" / "%1$d non-manifold edges"; an object's figures summed over its parts | `get_mesh_errors_info`, `get_object_stl_stats`, `fill_initial_stats` | **added**: the open edges counted as `its_num_open_edges` counts them, the repaired errors read from (and written back to) the part's `mesh_stat`. The reference's "Click the icon to repair model object" is Windows only, and not here |
| What a mesh gets when it is read: an STL goes through admesh's repair (`trianglemesh_repair_on_import`: faces matched exactly and then nearby, unconnected faces taken out, normals turned to agree, the volume made positive); its counts are not kept (`from_stl`'s copy of them is `#if 0`), so an STL shows no repaired errors, only its open edges | TriangleMesh.cpp | **added** (`edge_mesh::seams`, `orient`). **differs**: near is a 2000th of the part's size, at most 0.05 mm, not the mesh's shortest edge (a finely meshed ring with every corner off by up to 0.005 mm prints with 23 % too much there, and right here); a face that still shares a corner stays; the fewer faces of a shell are turned |
| "Round all edges...", "Quad remesh..." | GUI_Factories.cpp l.1203, l.1217 | **not yet**: the first is an OpenVDB filter (the field opened and closed), the second QuadriFlow, a library of its own (a field-aligned quad remesher with a min-cost flow); neither is built here |
| "Fix model" (Windows 10's repair service, and the warning icon's click) | `fix_through_netfabb` | Windows only in the reference; not here |

**Seen** in the page (`--serve`): a sphere STL with three triangles taken
out shows the warning ("Remaining errors:", "5 non-manifold edges");
"Repair/Remesh" opens the dialog with 0.0924 mm and "Triangles: 2205 ->
about 190000"; at 0.3 mm it gives "Repaired 1 part(s) by remeshing.
Triangles: 2205 -> 26732. 1 part(s) had no flat bottom to protect.", the
warning gone, one undo step "Repair by remeshing", and the plate slices.

### The main toolbar

Over the stage, in the middle (`.toolbar`, STYLE.md). A tool that cannot be
used now is off, not hidden.

| C++ | Where | Here |
| --- | --- | --- |
| "Add" [Ctrl+I]: a file dialog; the file's geometry joins the project | `_init_main_toolbar` l.9312, `Plater::add_file` l.24872 | **added**: an STL or a 3MF, into an empty project as much as into one with objects; what is added is selected. Each object keeps its turn and size and is stood on the bed at the free place nearest the middle of the plate shown |
| "Add plate" | l.9321, `PartPlateList::create_plate` l.4378 | **added**: at most 36 (PartPlate.hpp `MAX_PLATE_COUNT`); the new plate is the one shown, every plate is brought into sight (`zoom_to_plate`), and what stood beside the plates where it comes to stand is on it |
| Removing a plate: its objects are not deleted, they are left beside the plates that remain; the last plate stays | `PartPlateList::delete_plate` l.4531, `compute_origin_for_unprintable` l.3900 | **added**, the same place beside the plates. Which plate is shown afterwards is the reference's rule |
| "Arrange all objects" [A], "Arrange objects on selected plates" [Shift+A], with a popup of options ("Spacing", "Auto rotate for arrangement", "Allow multiple materials on same plate", "Avoid extrusion calibration region", "Align to Y axis") | l.9352, `_render_arrange_menu` l.8057, `ArrangeJob.cpp` | **added**, the reference's arranger (below). A click on the tool opens the options under the toolbar, as the reference's toggled item does (`#arrange-panel`, pressed while open, Escape closes it): "Spacing", a slider 0 to 100 with its number (0.05 a step, never under 0), "0 means auto spacing.", "Auto rotate for arrangement", "Allow multiple materials on same plate", "Avoid extrusion calibration region" (only for a Bambu Lab printer that scans its first layer), "Avoid nozzle reach zones" (only for a printer with strips of the bed one nozzle alone reaches: the H2D, H2C and X2D, the Sovol M1D; what every nozzle reaches is the bed then, for "Fill bed with copies" too), "Align to Y axis" (off and greyed while turning is on), then "Arrange" (every plate) and "Reset". Kept at once in the app's settings under the reference's keys of its `arrange` section (`min_object_distance_fff` / `_fff_seq_print`, `enable_rotation_fff` / `_fff_seq_print` by the project's print sequence, `allow_multi_materials_on_same_plate`, `avoid_extrusion_cali_region`, `avoid_nozzle_reach_zones`); "Align to Y axis" is not kept and follows the printer (an i3's: on), as Plater.cpp sets it; "Reset" takes the kept ones away. A arranges every plate; Shift+A the plate shown, as the reference does. **differs**: Shift+A with objects selected arranges those around what else stands on their plates, which stays where it is (the reference's `prepare_selected`, which no key or menu of its reaches) |
| "Split to objects", "Split to parts" | l.9376–9395 | **added** (below) |
| "Auto orient all/selected objects" [Q], "Auto orient all objects on current plate" [Shift+Q] | l.9330 | **added** ("Auto orient" below) |
| "Variable layer height", "Assembly View" | l.9331–9400 | **added**: "Variable layer height" (see "Variable layer height" in section 13). **not yet**: the assembly view |

### Variable layer height

| C++ | Where | Here |
| --- | --- | --- |
| The toolbar item "Variable layer height", toggled; enabled with one object selected that stands above the bed (`Plater::priv::layers_height_allowed`) | GLCanvas3D.cpp l.9398, Plater.cpp l.20759 | **added** (`ui/vlh.js`, the button after "Split to parts"): enabled with one object selected and no parts; pressed while open; closed when the selection no longer allows it |
| The bar beside the object: each layer coloured by its thickness (`generate_layer_height_texture`'s eight colours, green thin to red thick, about the object's layer height), the profile drawn over it about the layer height, the band a stroke reaches round the pointer | GLCanvas3D.cpp `LayersEditing::render_*`, Slicing.cpp l.876 | **added**: a bar 70 px wide (`THICKNESS_BAR_WIDTH`) at the stage's right edge, the layers and colours the reference's, the profile and the layer height drawn over it, the band of the edit area. **differs**: drawn in the page's own canvas; not shown on the object itself (the reference also paints the object with the same colours) |
| Left button: "Add detail" (thinner), right: "Remove detail" (thicker), Shift+left: "Reset to base", Shift+right: "Smoothing"; the mouse wheel: "Increase/decrease edit area" (1.5 to 10 mm, 2 at first), 0.005 mm a stroke, a stroke every tick while held | GLCanvas3D.cpp l.12840, l.5972, GLCanvas3D.hpp l.276; Slicing.cpp `adjust_layer_height_profile` | **added**, the profile changed by the reference's `adjust_layer_height_profile` ported (`edge_slice::layering`), one step a drag ("Variable layer height - Manual edit"). **differs**: the drag is sent when the button is let go, where the reference changes the profile at every tick |
| The panel: "Adaptive" with "Quality / Speed" (0 to 1, 0.5 at first), "Smooth" with "Radius" (1 to 10, 5) and "Keep min", the captions of the mouse, "Reset" | GLCanvas3D.cpp l.640–730; Slicing.cpp `layer_height_profile_adaptive`, `smooth_height_profile`; SlicingAdaptive.cpp | **added**, each one step named as the reference's snapshots ("Variable layer height - Adaptive", "- Smooth all", "- Reset"); the adaptive profile from the slopes of the object's faces and the smoothing ported. The reference's tooltip of "Quality / Speed" is commented out in its source, and none is shown |
| The profile kept with the object and saved in the project (`Metadata/layer_heights_profile.txt`) | bbs_3mf.cpp | **added**: saved and read back as the reference writes it (`%f` each number); a project saved here opens in the reference with its profile and the other way round (edge-parity: the same layers) |
| The object sliced at its profile; its layers in Preview at their own heights | PrintObject.cpp, GCode.cpp `collect_layers_to_print` | **added** (engine): each object at its own layers, the layers of objects of different heights laid together by their tops, the layer slider stepping by them |

### Auto orient

Read from `libslic3r/Orient.cpp` and `.hpp`, `Jobs/OrientJob.cpp`,
`Plater.cpp` (`orient`, `optimize_rotation`, the `EVT_GLCANVAS_ORIENT*` and
`EVT_GLTOOLBAR_ORIENT` handlers, `select_plate_by_hover_id`),
`GLCanvas3D.cpp` (`_init_main_toolbar`, the Q key, `OrientSettings`,
`_render_orient_menu`), `GUI_Factories.cpp` (`create_plate_menu`,
`create_sla_object_menu`), `PartPlate.cpp` (`render_icons`),
`KBShortcutsDialog.cpp` and `Preferences.cpp`. The engine's side is
`crates/edge-engine/src/orient.rs` (the orienter) and `orient_job.rs`
(what is oriented, and the turn put back); the page's is `orient` in
`ui/scene-edit.js` and the plate's tool and menu entry in `ui/plates.js`.

| C++ | Where | Here |
| --- | --- | --- |
| The orienter: directions tried (the mesh as it stands, the 10 and the 14 normals of most area of the mesh and of its convex hull, 18 fixed ones, repeats taken out), each measured (area on the bed, the hull's area on the bed, overhanging area past the support threshold angle, nearly flat faces) and weighed by `OrientParamsArea` (the application) or `OrientParams` (the command line); the least cost wins, the mesh as it stands among equals; the turn from Eigen's `setFromTwoVectors` | Orient.cpp `AutoOrienter` | **added**, step for step: every cost is the reference's to the bit but the hull's area on the bed (this engine's hull, not qhull's, triangulates flat faces otherwise). **differs**: among directions of equal area or equal cost the first found is taken, where the reference's pick is its hash map's order (docs/COMPARING.md, "Auto orient") |
| The mesh measured: the object's model parts, every instance of it merged (`ModelObject::mesh`) | `get_orient_mesh` | **differs**: each copy by its own parts as it stands; the reference measures an object of several instances as the pile of all of them |
| Q and the toolbar's "Auto orient all/selected objects": the objects selected (a part selected counts for its object), all their instances, those on locked plates left out; with nothing selected (or only on locked plates…) everything not on a locked plate; everything selected on a locked plate: "All the selected objects are on a locked plate.\nCannot auto-orient these objects." | `prepare_selected`, `prepare_selection` | **added**, the same. The toolbar's tooltip is the reference's two lines ("…[Q]", "Auto orient all objects on current plate [Shift+Q]"); the tool is off while nothing is in the project or an edit is under way (`can_arrange`) |
| Shift+Q, the plate's icon "Auto orient objects on current plate", its menu's "Auto Rotate" ("auto rotate current plate"): the plate; refused on a locked plate: "This plate is locked.\nCannot auto-orient on this plate."; nothing on an empty one | `prepare_partplate`, `select_plate_by_hover_id` | **added**. **differs**: the copies on the plate; the reference takes an object as on the plate by its last instance alone, orients every instance of it wherever it is, and with no object so taken orients the whole project (OrientJob.cpp l.130, l.73: "Errors found in the C++") |
| A turned instance: `rotate(R)` on its rotation, its offset kept, then `ensure_on_bed`; nothing else moves, nothing is arranged after; `update` settles the plates | `finalize`, `get_orient_mesh` setter | **added**: turned, stood on the bed (out of the air or up from under it), on the plate it then reaches over. **differs**: turned about the middle of its box, as "Lay on face" turns here; the reference turns about the instance's origin |
| One undo step, "Orient" (the object menu's SLA entry "Optimize Rotation") | `Plater::orient` | **added**: "Orient". **differs**: a turn that changes nothing is no step; the reference takes its snapshot before it knows |
| Run as a job: "Orienting...", "Orienting" and the object's name as it goes, cancelled from the progress bar ("Orienting canceled."); the other tools off meanwhile | `OrientJob::process`, `Plater::orient` (`is_idle`) | **differs**: one call, the page busy and saying "Orienting..." meanwhile; it takes 18 ms for Benchy (56 ms on one thread), copies in parallel, so there is nothing to cancel |
| "Optimize support interface area" (`min_area`) and the rest of `OrientSettings`, behind a menu the toolbar no longer opens ("do not show orient menu") | `_render_orient_menu` | not shown: the reference's window cannot reach it either; `min_area` is on, as it always is there |
| The object menu: "Auto orientation" ("Auto orient the object to improve print quality.") | `create_sla_object_menu` | not shown: the SLA object menu only; the FFF object menu has no orient entry |
| Preferences: an "auto orient on import" setting | Preferences.cpp | none in the reference (no orient option in its dialog or `AppConfig`) |
| Keys listed in "Keyboard Shortcuts": "Q" and Shift+"Q" with the reference's words | KBShortcutsDialog.cpp l.226 | **added** (marked as working) |

Checked in the served page (`--serve`, 1280 × 820, dark, English) on a
30 × 20 × 10 box tilted 27° and 41°, on the U1: the tool's two-line
tooltip, Q laid the box flat on the bed ("Orient" to undo), the plate
row's menu with "Auto Rotate", the plate locked and Shift+Q refused with
"This plate is locked.\nCannot auto-orient on this plate.", two undos back
to the tilted box. In German the page loaded with the tooltip "Alle/
ausgewählte Objekte automatische Ausrichtung [Q]" and "[Umschalt+Q]"; the
light German pass at 900 × 560 could not be driven or pictured (the
browser pane was hidden and the page does not run while it is).
Screenshots in `~/Dev/EdgeSlicerRS-shots/orient/`. Session tests:
`src/api/edit/tests.rs` (two); engine: `crates/edge-engine/tests/orient.rs`
(seven) and `src/orient/tests.rs` (nine).


### Arrange

The reference arranges with libnest2d (`deps_src/libnest2d`) driven by
`libslic3r/Arrange.cpp` and `Jobs/ArrangeJob.cpp`; this is ported in
`crates/edge-arrange` (no UI) and `crates/edge-engine/src/arrange.rs`
(`Model::arrange_with`), with the no-fit polygons in `edge-clip`
(`nfp_convex`, `minkowski_sum_convex`, `inner_fit_rectangle`).

| C++ | Where | Here |
| --- | --- | --- |
| Each object is the convex hull of its model parts on the ground; with the spacing at 0 ("auto") it keeps 1 mm round it, 6 mm with normal supports, 24 mm (half each with tree supports anywhere) with tree supports, supports counting only where an overhang or paint would make them; a spacing given is halved onto each; never more than the bed allows | ModelArrange.cpp `get_instance_arrange_poly`, `instance_may_get_support`, Arrange.cpp `update_selected_items_inflation` | **added** (`edge_arrange::outline`, `may_get_support`, `support_allowance`) |
| The bed shrunk 1 mm (5 printing by object) and by the skirt's distance and loops; by object, grown back by half the clearance and every object kept the extruder's clearance radius apart (a nozzle's width for objects under the nozzle's height); the objects ordered and checked against the rod and lid heights | `update_arrange_params`, `seq_print_min_obj_distance`, `objfunc` l.612 | **added**, compared with the C++ on 8 parts of rising height: the same two plates, every part within 0.00 mm of the C++'s |
| Items taken largest first (priority, hotter bed, first filament, area; by object shorter first); each tried on every bed open, the best score taken, a bed opened when none takes it; an item no empty bed takes put on none; a large one tried again against the bed's excluded areas alone | libnest2d `firstfit.hpp`, `selection_boilerplate.hpp` | **added**. Items alike in all of these keep the order they were given in, as the C++ does since aceRage/EdgeSlicer#1000 (`std::stable_sort`). **differs**: a bed is opened at most once more for an item an empty bed did not take; the C++ could open beds without end, and since aceRage/EdgeSlicer#999 stops once `MAX_NUM_PLATES` beds are open (see the errors below) |
| The first item to the bed's corner; each next where the no-fit polygons of what is on the bed (and the bed's own inner fit) leave room, searched from every corner of the free region along its outline with NLopt's subplex, scored by `objfunc` (distance to the pile's middle and the bed's corner, the pack's density, lining up with a like neighbour, like heights near each other, filament changes few, materials not mixed when not allowed); with fixed items, scored from the bed's middle or the prime tower's (`fixed_overfit`); the four turns 0, 45, 90, 135° tried when turning is on, after the turn of the smallest box (rotating calipers) | `nfpplacer.hpp` `_trypack`, Arrange.cpp `objfunc`, `fill_config`, `rotcalipers.hpp` | **added**: the optimiser is NLopt 2.x's `sbplx`/`nldrmd` on one variable ported step for step (`edge_arrange::minimize`), the searches from the corners run side by side and the first best taken, so any thread count gives the same answer |
| The pile put in the middle of the bed (or at `best_object_pos`), moved clear of fixed items to the nearest place they leave | `finalAlign` | **added**: the box lined up is that of what was placed, and only that moves, as the C++ does since aceRage/EdgeSlicer#1000 (see the errors below). The C++ also keeps the pile where it was packed when centring it would put an item on a fixed one (`shiftOverlapsFixed`, at the pin), which is not here |
| Every plate: all but the locked plates and those printed in their own sequence pooled; a prime tower's ground on each bed where the print will have one; the bed's excluded areas; plates added for what does not fit; the empty plates at the end taken away; the objects listed in the order placed | `prepare_all`, `prepare_wipe_tower`, `finalize`, `rebuild_plates_after_arrangement` | **added**. **differs**: the prime tower's ground is estimated from its width, the prime volume, the filaments, the layer height and the brim, for a box or rib wall (WipeTowerEstimate.cpp's Type 2 case), where the C++ takes the tower drawn in its scene or its own fuller estimate. A locked plate left empty is kept, as the C++ does since aceRage/EdgeSlicer#999 |
| One plate: what is on it, every other plate left as it is; refused on a locked plate | `prepare_partplate` | **added**: what the plate cannot hold goes on plates added after the last, one for each bed, as the C++ does since aceRage/EdgeSlicer#999 (see the errors below) |
| Not arranged: what is set not to print, what has no size, what is taller than the printer | `m_unprintable`, `check_unprintable` | **differs**: left where it stands; the C++ moves it past the last bed |
| What no bed holds: past the last plate | `postprocess_arrange_polygon` | **added**, beside the plates, one after another, and said |

Compared with the C++ on fixtures (its `--arrange 1 --export-3mf`, the
scripts in the PR): cubes of one size, cubes of several sizes, long, round
and L-shaped parts of distinct sizes, 30 parts for a plate of 25, and
parts of rising height printed by object come out the same to the
hundredth of a millimetre, on the same plates. Where parts are alike in
area (the C++'s order among them is unstable) or with turning on (boxes of
alike area on an outline grown a nanometre differently by Clipper 6 and
Clipper2 tip the tie), the order or the turns differ and the piles with
them; the plates, the pile's box, the gaps (never under the spacing) and
nothing off the bed agree. 50 parts arrange in about 50 ms.

In the served page (`--serve`, 800 × 600, dark and light), with
`mcbrim_test.3mf` on the U1's presets: the Arrange tool opened its
options; "Arrange" laid every plate's 16 objects on plate 1 and took
plates 2 and 3 away, Undo brought the three plates back; plate 2 locked
from its tile's menu and A pressed: plate 2's four left where they stood,
the other twelve on plate 1, plate 3 taken away; an object moved onto
another and Shift+A with it selected put it back in the free place, the
others unmoved; "Spacing" 60 typed and "Arrange": plates 3, 4 and 5 added,
the locked plate left as it was, the 60 kept in the app's settings under
`min_object_distance_fff`; "Reset" gave 0 back.

### What an object's menu also has

| C++ | Source | Here |
| --- | --- | --- |
| "Export as one STL...", "Export as STLs..." (several objects), "Export part as STL..." | GUI_Factories.cpp l.1301, 1360; Plater.cpp `export_stl`, `export_stl_part` | **added**: `export_stl` and `export_stls` with `copies`, and `part` for one part. The file holds the copies selected where they stand. **Differs**: the first object of a project names its file as the others do (there `obj_idx > 0`), and a lone copy is written where it stands too (there it is moved by the object's `origin_translation`). "Export as STLs" writes one file for each object, its copies selected in it. "Export as STEP..." stands beside them (section 2, "Files"). The DRC form is **not yet**: the format is not written |
| "Scale to build volume" and its window: "Scale mode" ("Uniform", "Non-uniform"), "Gap from bed edges", "Gap below maximum height", "Centre on the bed"; its three warnings; what was asked last is kept | l.1475, ScaleToVolumeDialog.cpp, ScaleToVolume.hpp, Selection.cpp `scale_to_fit_print_volume` | **added** (`scale_to_volume`, the window's call and the edit; `edge_engine` `fit_volume.rs`). **Differs**: it fits to the bed of the plate the copies stand on; only what is printed counts, not a modifier that reaches out; on a round bed the height is the whole selection's (there that of its tallest part). Off for a bed that is neither a box nor round, and for a cut object, as there |
| "Visibility": "Normal", "Ghost", "Hidden", "Show all objects", for objects and parts | l.1630, GLCanvas3D.cpp `apply_object_view_modes` | **added**: a part's own before its object's; a click goes through a ghost and what is hidden; it still slices and prints. Kept while the project is open, not saved, not in the history, as there. In the object list a word stands on the row of what is not seen as ever ("Ghost", "Hidden"), and a click on it goes on to the next of the three; the C++ has an icon on every row |
| "Save to Custom Models..."; "Add Custom Models" in the plate's and the empty bed's menu: the folder's models, a sub-menu for each folder in it, "No custom models yet", "More models are in the folder", "Save selected object to Custom Models...", "Open Custom Models folder" | CustomModelsMenu.cpp, libslic3r CustomModels.cpp | **added** (`custom_models`, `custom_model_save`; `custom-models.js`): the folder `custom_models` in the app's data, read again each time the menu opens; 400 models and four levels of folders at most, names in order of their numbers, two alike told apart by their ending. An object is saved as a project file with its parts, own settings and paint, one copy of it and none of the project's settings, and is added with all of that. A name that is there is asked about first |
| "Flush Options": "Flush into objects' infill", "Flush into this object", "Flush into objects' support" | l.1500 | **added** for one object, ticked by what holds for it, off where its settings page has them off |

### Parts

Read from `GUI_ObjectList.cpp` (`load_subobject`, `load_modifier`,
`load_generic_subobject`, `create_mesh`, `del_subobject_from_object`,
`change_part_type`, `set_volume_type`, `split`, `set_extruder`),
`GUI_Factories.cpp` (`create_bbl_part_menu`, the part menu the list
shows; `part_menu`; `append_menu_items_add_volume`;
`append_menu_item_change_filament`), `ExtraRenderers.cpp`
(`BitmapChoiceRenderer`), `GLCanvas3D.cpp` (`on_mouse`, `do_move`),
`Selection.cpp` (`center`, `drop`, `mirror`) and
`Gizmos/GizmoObjectManipulation.cpp`.

| C++ | Where | Here |
| --- | --- | --- |
| The part menu: "Delete", "Edit text", "Repair", "Simplify", "Center", "Drop", "Mirror", "Hide"/"Show", "Separate", "Split" ("To objects", "To parts", "By painted colour"), "Edit in Parameter Table", "Change type", "Reload from disk", "Replace with STL", "Edit in Blender", "Edit in FreeCAD", "Fillet / chamfer", "Export as one STL", then "Change Filament", "Override paint", the support groups, "Precise Seam Type" | GUI_Factories.cpp l.2539–2585, l.2998 | **added**: "Delete", "Center", "Drop" (both "Move Object" steps), "Mirror" ▸ "Along X axis"…, "Split" ▸ "To parts" and "By painted colour" ("To objects", never on for a part, is left out) ("Split to objects, Split to parts", above), "Change type", "Change Filament" ("Default" and each filament by its preset's name; "Set Filament for selected items" for several; only with more than one filament, for parts and modifiers), "Repair/Remesh" (section 13, "Repair/Remesh"), "Simplify Model" (the reference's words for "Simplify"; section 13, "Simplify"), "Edit text" for a text part (section 13, "Emboss (the Text tool)"), "Edit SVG" for a drawing (section 13, "SVG"). **differs**: "Change type" is a sub-menu of the six kinds, where the C++ asks in a dialog ("Choose part type", "Type:"); "Split" is on whenever "To parts" can be done (see "Errors found in the C++"). "Edit in Parameter Table" opens the table of section 2 at the part. "Support group": section 2. "Precise Seam Type" for such parts, the types they are of marked. "Override paint", a tick, for modifiers alone and with more than one filament; off until each names a filament. "Merge into Single Part" for several parts of one type of an object that was not cut. **differs**: the C++ puts the merged part in a new object at the end of the list and drops its brim ears; here the object stays in its place, ears and all, and the row is off for parts of several types, where the C++ does nothing when it is chosen. "Change type" of several parts changes each; one refused changes none. "Separate" / "Assemble Separately", "Reload from disk", "Replace with STL": section 2, the rows after "Convert from inches". "Visibility" and "Export part as STL": "What an object's menu also has", above. **not yet**: the rest (the ways to other programs). "Rename" is not in the C++'s shown part menu either; a double click or F2 renames |
| "Height range Modifier" (no tooltip) after them, and "Edit Process Settings" after "Printable" | GUI_Factories.cpp l.967, l.3262 | **added** (eighteenth pass): "Height range Modifier" gives an object without ranges one from 0 to 2 mm, selects "Layers" and turns the Process section to "Objects"; "Edit Process Settings" turns it to "Objects" for what is selected. "Edit in Parameter Table" opens the table of section 2 at the object |
| "Color Pattern..." after "Height range Modifier" ("Color bands of the object by height: start, band height, gap, repeat and a filament sequence") | GUI_Factories.cpp l.1018; HeightPatternDialog.cpp; GUI_ObjectHeightPattern.cpp; libslic3r/HeightColourPattern.cpp, HeightPatternInput.cpp | **added** (`color-pattern.js`, `settings/color_pattern.rs`, `edge_engine::expand_pattern`): for the objects selected, a window beside the scene with every field of the C++'s dialog, in millimetres or layers; the bands drawn over the object as it is filled in, a strip and a list of their heights, the filament changes and the flushed grams, what they lie over ("Replace and apply"), "All objects on this plate"; what was typed last is offered again. The pattern is a row under its object with what is wrong with it ("modified", "filament 4 missing", "layer height changed"); selected, its bands are drawn; double click or its menu: "Edit...", "Reset edited bands", "Detach (keep the ranges as plain height ranges)", "Remove". A project opened whose patterns no longer fit it says so and offers to reset them. A range still as its pattern made it is not under "Layers" |
| "Auto-Fit Assembly" ("Auto-assemble the selected objects: the largest stays fixed as the target, the rest mate into it by best-fit faces/holes, then merge into one multi-part object") | Plater.cpp `ultra_auto_assemble` | **added** (`edge-measure/src/auto_fit.rs`, `edge-engine/src/auto_fitted.rs`): faces grown over gentle curves, rims, a shaft or a ball as a whole, scored as there. **differs**: of pairs that go together equally well the one that brings the parts nearest, so that a peg goes into its hole (there the first the mesh has); a place is used once, where there two parts can end up in each other; a shaft is not turned over for nothing; an object with nothing that fits stays an object of its own (there it is called skipped and merged in where it stood); one step to undo, not two |
| "Apply Transform...": the window with "Rotation", "Scale" (both on) and "Position" ("Make the current rotation, scale or position the new baseline, without moving anything") | ApplyTransformDialog.cpp; Plater.cpp `apply_transformation`; Model.cpp `apply_instance_transformation`, `apply_volume_transformation` | **added** (`laying-out.js`, `edge-engine/src/applied.rs`), under "Shape" for objects, one or several, and parts. **differs**: "Position" is shown for parts alone, not off for an object; off with the reason for an object of a cut and for parts that are all texts or drawings |
| "Clone" [Ctrl+K]: the window with "Number of copies" (1 to 1000), "Auto arrange plate after cloning" and "Fill" | CloneDialog.cpp; Plater.cpp `clone_selection` | **added** (`laying-out.js`, `scene_edit` `clone`): one step for all of them; arranged, the plate they are cloned on is laid out anew, else each goes to the nearest free place. On a locked plate they are cloned and the page says it was not arranged. **differs**: no progress bar, 300 copies take a tenth of a second |
| "Fill bed with copies" ("Fill the remaining area of bed with copies of the selected object") | GUI_Factories.cpp l.1188; FillBedDialog.cpp; Jobs/FillBedJob.cpp; libslic3r/FillBedPack.cpp | **added** (`laying-out.js`, `edit/fill_bed.rs`, `Model::fill_bed`, `edge_arrange::fill_grid`): every field of the C++'s window, kept under its keys; "Compact" by the arranger, "Grid" by the box round one, a grid too where more than 150 would be packed; the count, exact for a grid, and what raises the gap. Off for a cut's object and one with copies that do not print, as in the C++. **differs**: a grid keeps the object's own turn (the C++ turns every copy straight), only the plate's own copies are laid out anew (the C++ takes the object's copies from the other plates), and a brim is not said to widen the gap. "Avoid nozzle reach zones" is Arrange's, and followed here |
| "Add part", "Add negative part", "Add modifier", "Add support blocker", "Add support enforcer", "Add precise seam" in the object's menu, each "Load..." and the generic shapes "Cube", "Cylinder", "Sphere", "Cone", "Disc", "Torus", text, SVG… | GUI_Factories.cpp l.426, l.659, l.922 | **added**: the first five, each with "Load..." (an STL's or a 3MF's printed geometry, as it stands in its file, named after it: "Load Part" / "Load Modifier") and the six shapes, "Cube" to "Torus" (sized by a tenth of the bed's greater side, square to the bed, beside the right front corner of the object's box at its foot: "Add primitive", named "Generic-Cube" and so on), and "Text", "SVG" and "Shape..." for a part, a negative part and a modifier, "SVG (Split)" for a part (section 13, "Emboss (the Text tool)" and "SVG"). The part made is selected. "Add precise seam" has the six types ("Seam Center" to "Seam Neutral"), each with "Load..." and the shapes, in the C++'s colours (`Model::set_seam_type`). **not yet**: "Color Pattern..." for a part and the rest |
| The dimensions of a shape asked for before it is added: its name as the title, "X", "Y", "Z" / "Diameter", "Height" / "Inner diameter", "Tube diameter" in mm, "Uniform scale" (with more than one), "Save these settings as default", "Don't show again"; "Show options when adding a primitive" in Preferences | PrimitiveSizeDialog.cpp; GUI_ObjectList.cpp l.2507–2602; Preferences.cpp l.2946 | **added** (`primitive`, `primitive_keep`; shapes.js): the sizes kept are among the app's preferences, one line a shape. The shapes are made round as finely as there (0.002 mm, 16 to 720 sides), all sides alike |
| A new model part takes the object's `extruder` as its own; any other kind none | GUI_ObjectList.cpp l.2416–2421, l.2529–2534 | **added** |
| Deleting a part: not the last solid one ("Deleting the last solid part is not allowed."); when one volume is left, its config goes to the object | l.2856–2913 | **added**, the filament going to the object; a part's other settings stay with the part (the model keeps no settings of an object's) |
| Changing a part's type: the last solid part keeps its type ("The type of the last solid object part is not to be changed."); the volumes are sorted by type after | `change_part_type` l.5819, `set_volume_type` l.5930 | **added**. **differs**: a part keeps its place in the list; the reference sorts the volumes by type |
| "Split" of a part: a part for each piece, named with `_1`, `_2`…, each given the original's filament (`extruder_id`) | `ModelVolume::split` Model.cpp l.3186 | **added**, the pieces in the part's place, keeping its transform (see the error at l.3014 below) |
| Modifiers carry settings for the region inside them; support blockers and enforcers say where supports go | `PrintObject`, `SupportMaterial` | **added** (the engine's regions, `crates/edge-engine/src/regions.rs`, aceRage/EdgeSlicerRS#79): a modifier's settings are laid over what of its object's parts lies inside it, a blocker takes supports out, an enforcer adds them; what is not followed is said in a note. A modifier's settings are set on its pages ("Objects", a part or modifier selected) since the eighteenth pass, and they are kept through every edit, listed and drawn see-through in their colours |

### Plates

Read from `PartPlate.cpp` (`render_icons`, `set_bed_type`, `set_print_seq`,
`set_spiral_vase_mode`, `set_first_layer_print_sequence`,
`set_other_layers_print_sequence`, `PartPlateList::move_plate_to_index`,
`duplicate_plate`, `lock_plate`, `preprocess_arrange_polygon`),
`PlateSettingsDialog.cpp`, `Plater.cpp` (`select_plate_by_hover_id`,
`open_platesettings_dialog`, `rename_plate`, `duplicate_plate`,
`normalize_bed_types`), `GUI_Factories.cpp` (`create_plate_menu`,
`plate_menu`, `append_menu_item_locked`, `append_menu_item_plate_name`),
`MainFrame.cpp` (the Edit menu), `Jobs/ArrangeJob.cpp`,
`libslic3r/PlateBedTypes.cpp` and `libslic3r/Format/bbs_3mf.cpp`. The
engine's side is `crates/edge-engine/src/plates.rs`; the page's
`ui/plates.js`.

| C++ | Where | Here |
| --- | --- | --- |
| Icons down the right of every plate, each acting on its plate after showing it | `render_icons` l.1154, `select_plate_by_hover_id` l.30481 | **added** for the plate shown (see section 9, "Plates"): remove, orient, arrange, lock, customize, name, to the front, "Print history" |
| The plate's menu (the object list's plate row; the right button on a plate): "Select All", "Delete All", "Arrange", "Reload All", "Auto Rotate", "Delete Plate", "Add Primitive", "Add Handy models", "Add Custom Models", "Add Models", then "Lock" / "Unlock", "Edit Plate Name" | `create_plate_menu` l.2831, `plate_menu` l.3149 | **added**, with their help text as tooltips, on the plate's tile (top left of the stage), its row in the object list and the plate in the scene, by the right button or Shift+F10 / the menu key; after them "Customize current plate", "Move plate to the front" (off for plate 1) and "Duplicate Current Plate" ("Duplicate the current plate"), which are the icons' and the Edit menu's in the reference. "Auto Rotate" ("auto rotate current plate") since the auto orient pass. "Add Primitive" lists the six shapes, each an object of its own on that plate. "Reload All" ("reload all from disk") is every plate's, as there. "Add Handy models" (`append_submenu_add_handy_model`: the ten models shipped, several files of one arranged) and "Add Models". The same three (`create_default_menu`) open beside the plates and on the bed of a project that has nothing yet, which says nothing over its bed, as there. "Image to object..." is in both menus (its own row below). "Add Custom Models": section 13, "What an object's menu also has". **not yet**: "Orca String Hell" does not suggest a "One wall threshold" of 0 |
| "Image to object...": a cookie cutter, a box with a lid or a clicker from the outline of a PNG or JPEG; "Edit image object..." of one it made; a picture dropped on the plates | `ImageToObjectDialog`, `append_menu_item_image_to_object`, `ask_image_drop_action` | **added** (`image-object.js`, `src/api/image_objects.rs`): every setting with its limits, the picture, the object from above and in 3D (turned with the slider or by dragging), the sizes and what does not fit, the colours to filaments, "Add fit test piece", another picture for an object made before; adding and changing are each one step of the history, and the last settings are kept. The three ways to "Match filaments" are buttons, not a menu. A dropped picture is asked about ("Image dropped"): traced, made an object or filled in ("Colour fill (Image Fill)", on the object under the pointer or the one selected); "Relief (coming soon)", which the C++ shows but cannot do, is left out |
| "Image..." beside "SVG": a PNG or JPEG traced into its colours, each a part (or a cut or a modifier) raised as a drawing; "Edit trace..." in the panel of one, "Edit image trace..." in its menus; "Export DXF..."; "Export outline as DXF..." of a text or a drawing | `ImageTraceDialog`, GLGizmoSVG.cpp `create_image`, `edit_image_trace`, `sync_image_trace_group`, `append_menu_item_export_dxf` | **added** (`image-trace.js`, `src/api/image_trace.rs`): every setting with its limits, the picture and its shapes in the filaments' or its own colours, the size, colours, outlines and points, "Match filaments" as three buttons. Adding and changing are one step of the history each. A colour moved, turned, sized or put on the surface in the panel takes the others along; depth, filament and kind are its own. Not as the reference: a colour's filament is found by the colour, not by its number in the coarser preview; a mirrored part's outline is exported mirrored |
| "Edit Plate Name": "Plate name", at most 250 characters, OK / Cancel; Enter is OK; an empty name is none | `PlateNameEditDialog` PlateSettingsDialog.cpp l.679 | **added**. The name stands at the plate's top left in the scene ("Untitled" without one, **had**), in its tile's tooltip and at its row ("Plate 2 (name)") |
| Lock: a locked plate's copies are left where they are by "Arrange all", which arranges the rest; arranging a locked plate alone is refused: "This plate is locked.\nCannot auto-arrange on this plate." | `preprocess_arrange_polygon` PartPlate.cpp l.5407, ArrangeJob.cpp l.198, l.407 | **added**. A lock is drawn on the plate's tile and at its row; the lock tool is pressed while it is locked |
| "Plate Settings": "Plate name"; "Bed type" ("Same as Global Plate Type" and the printer's plates; off for a printer without a choice); "Print sequence" ("Same as Global Print Sequence", "By Layer", "By Object"); "Spiral vase" ("Same as Global", "Enable", "Disable"); "First layer filament sequence" ("Auto" / "Customize" with the filaments to drag into order); "Other layer filament sequence" ("Auto" / "Customize": ranges "Layer" [from] "to" [to or "End"], each with its order, added and taken off by + and −); "Please input layer value (>= 2)." | PlateSettingsDialog.cpp l.371–520, `open_platesettings_dialog` Plater.cpp l.30400 | **added**, the same rows and words, the orders as chips of the filaments' colours dragged into place or moved with Left and Right. The ranges are put in order of their first layer, as the reference sorts them. "Enable" asks first and sets what a vase needs of the objects (section "Spiral vase"). **differs**: a range's end before its start is refused, where the reference moves the end |
| What each setting does when sliced | BackgroundSlicingProcess.cpp `apply` (`new_config.apply(*plate->config())`) | the plate's own settings are laid over everything else for its slice, a plate read from a file's as much as one set here (`Loaded::plate_settings`). **Bed type**: followed: the plate's bed temperatures and `curr_bed_type`. **Print sequence**: read, but "by object" is not followed: the print says "print_sequence "by object": printing object by object is not followed; every object is printed together, layer by layer" (the same as for the project's own). **Spiral vase**: as the project's own: noted as not followed ("vase mode is not followed…") and turning off what it turns off (arc fitting, scarf seams). **First layer filament sequence**: followed (**had** for a file's). **Other layer filament sequence**: noted as not followed ("other_layers_print_sequence: above the first layer tools are taken in the order that wastes least") |
| "Move plate to the front": the plate becomes the first with what stands on it, the others one back; it is then the one shown | `move_plate_to_index` l.4879 | **added**. Every plate's slice from the first to the one moved is let go, a plate's number being in what is sliced |
| "Duplicate Current Plate": a new plate after the last with a copy of each object on the plate, where it stood | `PartPlateList::duplicate_plate` l.4461 | **added**, the plate shown afterwards. an object with copies on other plates is copied with its copies on this plate only, and one undo step, as the C++ does since aceRage/EdgeSlicer#978 (see "Errors found in the C++") |
| Another printer that does not take a plate's bed type: it is taken away, "Plate bed types reset" | `normalize_bed_types` l.21433 | **added** (section 2) |
| Keys for plates | KBShortcutsDialog.cpp | Shift+A "Arrange objects on selected plates" (**had**); the reference has no other key for a plate. A plate is selected by a click on it, its tile or its row (**had**) |

### The painting tools

Read from `Gizmos/GLGizmoPainterBase.cpp/.hpp`, `GLGizmoFdmSupports.cpp`,
`GLGizmoSeam.cpp`, `GLGizmoFuzzySkin.cpp`, `GLGizmoMmuSegmentation.cpp`,
`GLGizmosManager.cpp` and `libslic3r/TriangleSelector.cpp/.hpp`. The page's
side is `ui/paint.js` (and `paint.css`), the session's `src/api/paint.rs`,
the selector `crates/edge-mesh/src/selector/` and the model's paint
`Model::set_paint` (section 13 above, and section 15).

| C++ | Where | Here |
| --- | --- | --- |
| The selector: each triangle of a part split as finely as the stroke needs (sides longer than the edge limit halved, the limit a fifth of the brush's radius and at most 0.05 mm, 0.1 mm for a height range), a state for each piece, pieces put back whole where all of a triangle's are alike, the free ones collected when half the list is free | `TriangleSelector::select_patch`, `split_triangle`, `remove_useless_children`, `garbage_collect` | **added**: `edge_mesh::selector::Selector`, the same tree, corners shared with the neighbours across a split side, the same limits. Codes the C++ wrote read back the same (174 386 in the reference's projects, `edge-3mf/tests/paint_codes.rs`), and codes written here are written back the same by the C++ |
| The cursors: "Circle" (what is under a disc as the camera sees it, only faces turned to the camera), "Sphere" (a ball), a drag a capsule of either between two points, "Height range" (a band of the world's heights), what the section view cuts away left out; a mesh scaled unevenly tested in the world | `Cursor`, `Circle`, `Sphere`, `Capsule2D`, `Capsule3D`, `HeightRange` | **added** (`selector::Cursor`) |
| Smart fill: from the triangle under the pointer across edges where the faces turn by no more than "Smart fill angle"; on hover the faces it would take are marked lighter, the press paints them | `seed_fill_select_triangles`, `seed_fill_apply_on_triangles`, `get_seed_fill_color` | **added** |
| Bucket fill (the colour tool's "Fill", with "Edge detection" its angle, else any angle), "Triangle" (the piece under the pointer) | `bucket_fill_select_triangles` | **added**. **differs**: a "Triangle" dragged paints the triangle it is let go on; the reference leaves it marked (listed below) |
| "Gap fill": groups of pieces of one state smaller than "Gap area" shown in the least state round them; "Perform" paints them so | `TriangleSelectorPatch::update_triangles_per_patch`, `update_selector_triangles` | **added** (`Selector::gaps`, `fill_gaps`) |
| A stroke: the pointer's way since the last event sampled a pixel apart, the hits cut into runs on one part, a run on one triangle reduced to its ends, a longer one simplified to a tenth of the brush's radius, capsules between the points kept | `get_projected_mouse_positions` | **added**. **differs**: the points kept are the hits; the reference moves them onto a plane through three of them and looks for the nearest triangle again |
| What the pointer is on: a ray cast at each printed part, the nearest hit not cut away by the section view | `update_raycast_cache`, `MeshRaycaster` | **added**: in the session, a tree of boxes for each part (`edge_mesh::raycast`) |
| The buttons: left paints the tool's state, right its other one ("Block …"; the colour tool has none and the right button moves the view; fuzzy skin's right erases), Shift with the left erases; Ctrl with a button is the view's; a press off the object is the view's | `gizmo_event`, `on_mouse`, `get_left_button_state_type`, `get_right_button_state_type` | **added** |
| One step of the history when the button is let go, named as each tool names it ("Enforce supports", "Block supports", "Unselect all"; "Enforce seam", "Block seam", "Remove selection"; "Add fuzzy skin", "Remove fuzzy skin"; "Painted using: Filament %1%", "Remove painted color"); "Erase all painting" and "Perform" one step each ("Reset selection"; the colour tool's "Perform" "Gap fill") | `gizmo_event` (`LeftUp`), `handle_snapshot_action_name`, the panels | **added**. **differs**: a stroke that changed nothing is no step (the reference takes one each time) |
| Undo and redo while a tool is open: the tool reads the paint back from the model | `on_load`, `update_from_model_object` | **added** |
| The ring of the brush round the pointer ("Circle"), a ball at the point under the pointer ("Sphere", blue with the left button, red with the right), the band's outlines on the object ("Height range") | `render_cursor_circle`, `render_cursor_sphere`, `render_cursor_height_range` | **added** |
| The object while painting: its own triangles in the neutral grey (supports, seam, fuzzy skin) or each part in its filament's colour (colours), the paint over them: enforcers green {0.5, 1, 0.5}, blockers red {1, 0.5, 0.5}, stabilizer points purple, filaments in their colours; what a fill marks 1.25 times lighter. Every other copy and object hidden | `TriangleSelectorGUI::enforcers_color`, `blockers_color`, `TriangleSelectorPatch`, `InstancesHider` | **added**, drawn with the page's own shading; other objects hidden too since the Mesh Boolean pass (they were drawn). The reference's enforcers are green in this fork (its ball cursor is blue), and so they are here |
| "Section view": a plane square to the line of sight cutting the object from the camera's side, its place from 0 to 1 across the copy's bounding sphere, kept square to where the camera looked when it began; "Reset direction"; Alt with the wheel by 0.01 | `ObjectClipper::set_position_by_ratio`, `get_clipping_plane_in_volume_coordinates` | **added**: the scene's shader cuts the object at the plane (one dot product a pixel), and painting and the pointer's hits leave what it cuts away. **differs**: the sphere's middle is the copy's box's, not the instance's origin (an object read here may have its origin anywhere). The section goes on to the Mesh Boolean tool opened from the painting tool (the shared `ObjectClipper`, section 13, "Mesh Boolean"). **not yet**: the cut face drawn over the cut (`render_cut`); the section going on from one painting tool to another (each keeps its own) |
| **"Support Painting" [L]**: "Tool type" "Circle", "Sphere", "Fill", "Gap Fill" (keys C, S, F, G); "Pen size" (0.4 to 8 mm, Ctrl with the wheel by 0.2); "Smart fill angle"; "Gap area" and "Perform"; "On overhangs only" (paints only what faces down more steeply than the threshold); "Threshold Angle", whose overhangs are shaded red, what touches the bed light blue; "Vertical" / "Horizontal" (a drag held to the line it began on); "Section view"; "Erase all painting"; what the buttons do | `GLGizmoFdmSupports::on_render_input_window` | **added**. "Threshold Overlap" and "Simulate Auto Supports" (`paint/overhang_rule.rs`): both thresholds start at the settings in force for the object, its own first; the red is what automatic supports would hold up by them, worked out as the generators do (the angle a degree more; an angle of 0 the overlap for normal supports, 30° for trees; nothing narrower than a fifth of the outer wall for normal ones), and "On overhangs only" paints just that. With "Simulate Auto Supports" they follow the settings and cannot be set. Where they are from stands under them, what the rule does in their tips. "Paint stabilizer points", "Paint fin spots" and "Paint anchor points": the brushes paint those in place of supports, one kind at a time, and the right button erases. "By layer (before slicing)" (`paint/overhang_layers.rs`, `edge_engine::Sliced::overhang_faces`; SupportOverhangHighlight.cpp `support_overhang_preview_exact`): the copy is sliced by itself with automatic supports on, whatever its settings say of them, a quarter of a second after the last change; red on its faces is what they hold up (of trees, what the placed tree reaches), yellow what they leave. "Layer" cuts the object at a layer's top and shows that layer's areas on the cut; "Enforce highlighted" and "Block highlighted" paint every face half of which is coloured, as one step. Whether it is on is kept (`support_paint_highlight_by_layer`). **differs**: the whole object is sliced, not its layers and supports alone, and what a tree finds is not shown while the tree is placed: both colours come at once; what fails is said in the panel (there in the log alone) |
| **"Seam painting" [P]**: "Brush shape" "Circle", "Sphere" (C, S); "Brush size"; "Vertical"; "Section view"; "Erase all painting" | `GLGizmoSeam::on_render_input_window` | **added**. "Auto-paint seam" (`paint/auto_seam.rs`): "Mode" (the five aligned positions), "Prefer part joints", "Automatic strip width" or "Strip width" (0.2 to 5 mm), "Replace existing paint" or "Add to existing", "Auto-paint"; it starts at the object's own settings and is one step of the history. **changed**: a plate not sliced as it stands is sliced whole for it, the object with what touches it, not its walls alone, which takes longer; "Auto-paint" reads "Cancel" meanwhile; where no seam is found the paint there was stays; a seam in the middle of a large upright triangle is painted too (the reference misses it) |
| **"Paint-on fuzzy skin" [H]**: "Circle", "Sphere", "Triangle", "Fill" (smart fill); "Brush size"; "Smart fill angle"; "Section view"; "Erase all painting"; "Warning: Fuzzy skin is disabled, painted fuzzy skin will not take effect!" with "Enable painted fuzzy skin for this object" | `GLGizmoFuzzySkin::on_render_input_window` | **added**: the tools; and (eighteenth pass) the warning, shown while the object's own `fuzzy_skin`, else the project's, is "Disabled", and its link, which sets the object's own to "None (allow paint)" as the reference does. **differs**: the link is a step of the history ("Change Option fuzzy_skin"); the reference sets the object's config without a snapshot. |
| **"Color Painting" [N]**: "Filaments" (a button of each filament's colour with its number, "Shortcut Key 1"…; keys 1 to 9, and 1 then 0 to 6 for 10 to 16), "Selected filament n / count"; "Circle", "Sphere", "Triangle", "Height Range", "Fill", "Spread", "Airbrush", "Gap Fill" (C, S, T, H, F, none, none, G); "Pen size", "Height range" (0.1 to 8 mm), "Edge detection" with "Smart fill angle", "Gap area" with "Perform"; "Vertical" / "Horizontal"; "Section view"; "Erase all painting" | `GLGizmoMmuSegmentation::on_render_input_window`, `on_number_key_down` | **added**. "Spread" (`edge_mesh::selector::spread`, SpreadPaint.cpp): held, the paint grows over the surface from where it was pressed until it is let go, at "Spread speed" (30 to 480 pixels a second at the zoom of the press), as far as "Max radius" (a sphere shows it), over edges up to the "Smart fill angle" (each against the one before, or "Relative to seed"), round other paint with "Keep existing paint"; how far it is stands beside the pointer; Shift erases, Esc brings the paint back; one step of the history; the four settings are kept as the reference keeps them. "Airbrush" (`edge_mesh::airbrush`, `api/paint/spray.rs`; GLGizmoMmuSegmentationAirbrush.cpp, libslic3r/Airbrush), its "Spray": held or dragged, the selected filament builds up on a field of the part's own, drawn over the object; let go, it is baked into specks of the grain and, with "Mix steps on walls", into the project's mixed filaments of 25, 50 and 75 % on walls, as one step, "Airbrush". Radius (Ctrl+wheel), hardness, flow; grain, the nozzle it is for, mix steps and seed ("Reroll"), a change of which bakes the object again; Shift erases, Esc drops what is not baked; other tools' paint on it is kept until "Reset to spray"; what the paint costs in changes, purge and time. The field goes with its part through the history and the project file (`Metadata/airbrush/field_N.bin`), and on to what is made of the part by a cut, a boolean, Simplify, Repair, Edit, Sculpt or a split (`airbrush::carry`, AirbrushBake.cpp `airbrush_carry_field`); printed at another size it is baked again, the grain being a length as printed (`airbrush_rebake_after_scale`). **differs**: a wall behind the sprayed one, facing the same way, gets no specks; the reference's grain has no depth, and gives it some. **differs**: the bake is made when the button is let go and what is sprayed meanwhile waits; a filament whose colour is all gone from a part frees its place among the eight; a gradient mixed filament is not taken for a mix step; a filament deleted renumbers the field with the paint. Its "Gradient" and "Pattern" (`airbrush/fill.rs`, `api/paint/spray/fill.rs`, `ui/airfill.js`; AirbrushProcedural.cpp): "Linear", "Radial" (over the surface, not through the air) and "Along Z" dragged from where the first colour is to where the last is, "Noise", "Speckle", "Camo" and "Marble" with scale, contrast, detail or amount and a seed of their own; up to six colours with their places or "Part colour", on the "Brush area" or the "Whole part", "Strength", "Re-apply last" with the settings it was made with, and why nothing was laid. What letting go would lay is shown on the way, with the line of the drag; Esc drops it. The last one of each part goes in its field as the reference writes it. **differs**: a pattern under the brush keeps each spot's strongest share of one stroke, where the reference lays stamp over stamp until a soft rim is full; a filament deleted or a part moved in its own coordinates takes the last one's colours and places along. **not yet**: a field carried over a cut, a simplify or a boolean (the paint is, or is let go, as other paint) or baked again after a scale, the slicer's warning of a grain finer than the nozzle prints. "Remap filaments": the filaments the object is painted with and prints in, each to be given another, all of them at once, so two can change places ("Remap", one step, "Remap filament assignments"; `Model::remap_filaments`); what is sprayed goes with them, and a modifier keeps its own. **not yet**: "Color Pattern...", "Toggle Wireframe" |
| The panel's list of what the buttons and keys do | `show_tooltip_information` | **added**, under the fields, in the reference's words |
| The keys: L, P, H, N open and close the tools; while one is open, its own (C, S, F, T, H, G, the colour tool's 1–9), Ctrl and Alt with the wheel; Esc closes it | `GLGizmosManager::handle_shortcut`, `on_key`, KBShortcutsDialog.cpp | **added**. L, P, H, N are bound with the other gizmos' letters in `scene-edit.js` (`TOOLS`; none of the menu bar's, section 17) and listed, built, in "Keyboard Shortcuts" (its rows "Gizmo FDM paint-on fuzzy skin", "Gizmo SLA support points" for L, "Gizmo FDM paint-on seam", and the Gizmo list's two wheel rows); a tool's own keys mean something only while it is open, so they stay in its handler (`paint.js` `key`, asked first by `scene-edit.js` `key`), as the reference's gizmo takes them before the manager; the wheel in the stage's (`stage.js`). Esc is the menu's "Deselect all", which closes a tool first. Undo and Redo, by their keys or the Edit menu, take back a stroke whole, the tool open. A key typed in a field reaches the field |

What the engine does with paint made here, checked against the C++ slicer
(`edge-parity` on the file saved from the page, the reference's build of the
pinned commit):

- **Seams**: a strip painted down `cylinder` (`tools/make_fixture.py`)
  with "Seam painting": the C++ re-exports the file with the same 19 codes,
  and both slicers put every layer's seam in the strip, 229.6° to 231.5°
  round the post, the same on every layer (unpainted, both put it at 346°).
- **Colours**: a cube in filament 1 of a seven-filament project
  (`cube` with `mcbrim_test.3mf`'s settings), its top filled with filament 4
  and a stroke of filament 3 over it: both slicers make 13 tool changes; on
  the top millimetre the C++ lays 116 / 116 / 343 mm of filament 1 / 3 / 4,
  this engine 116 / 112 / 336 (what remains is the engine's own sharing out
  of colours, `edge-paint`, not the paint).
- **Supports**: followed (the engine's regions read the triangles' kept
  `paint_supports`, which `Model::set_paint` writes; `Part::support_paint`
  now reads them as every kind is read, only of the mesh the part has). On
  `mushroom` (`tools/make_fixture.py`, `enable_support=1`) the underside of
  the cap filled with a blocker in the page ("Fill", the right button's
  state; two triangles, `paint_supports="8"`): unpainted the C++ lays
  3189 mm of support on 49 layers and this engine 3433 mm on 49; with the
  blocker both lay none, and the walls are the same to 0.00 %. The same
  cap filled with an enforcer with supports switched off: neither slicer
  lays any (an enforcer does not turn supports on).
- **Fuzzy skin**: kept and saved (the C++ reads it back), and followed by
  a slice: the outer walls along it are roughened.

What an edit does to paint (Model.cpp, followed): a mirror, a scale, a
turn, a move and "Lay on face" keep it (only the transformation changes:
`ModelVolume::mirror`, `scale`); "Split to parts" and "Split" of a part
start every piece unpainted (`ModelVolume::split` resets the facets of the
first and makes the others without them); "Split to objects" of an object
of several parts keeps each part's (`ModelObject::split` assigns them); a
part deleted takes its paint with it; a filament deleted renumbers the
colours painted after it and leaves those of the one deleted unpainted
(as before). "Convert from inches" and its fellows (`convert_units`)
keep it.

### Brim Ears

Read from `GLGizmoBrimEars.cpp`. The engine keeps the ears with the object
(`crates/edge-engine/src/brim_ears.rs`; `Metadata/brim_ear_points.txt` in
the file) and already made the brim of them; the tool is `ears.js`, its
calls `brim_ears` and the edits of that name.

| Reference | Source | Here |
|---|---|---|
| A click on the object puts an ear on the bed under the point clicked, shown there as the pointer moves; a click with ears selected lets go of them; a drag moves one; the right button takes one away | `gizmo_event`, `on_dragging` | **added**. A drag follows the pointer on the bed, where the reference's ear stays while the pointer is off the object |
| Shift+click and a box with Shift add to those selected, with Alt take off; Ctrl+A, Delete | the same | **added**; the box takes every ear in it, hidden ones too |
| "Brim ear radius" 0.1 to 100 mm, Ctrl+wheel by 0.1; those selected follow | `update_cache_radius` | **added**: a new ear starts at eight first layer lines |
| "Max angle", "Detection radius", "Auto-generate points"; "Remove selected points", "Remove all" | `auto_generate`, `generate_points`, `get_detection_radius_max` | **added**: the corners of the first layer and of its holes, by what finds those of `brim_ears` |
| "Warning: The brim type is not set to "painted"…" with the link that sets it on the object | `on_render_input_window` | **added**, by the object's own setting first |
| "Warning: n invalid brim ears", drawn red: neither on the object nor on an ear that is | `find_single` | **added** |
| "Section view", Alt+wheel; what is said of brim fins | the same | **not yet**: no section here, and the engine makes no brim fins |

### Left for later

| C++ | Waits for |
| --- | --- |
| "Lay on face": laying one part of an object on a face | the faces of one part (`scene_faces` for a part) and a turn of the part within its object |
| "Paint Split", the tool behind "Split" > "By painted colour": patches taken one by one, by a depth, a plane or through the part, with pins and gaps between | the colours are split all at once, to one depth (`split_by_colour`) |
| The other instances of an object taking a mirror or a turn of the object too | instances kept alike, which no tool here does yet (a part's edits are every instance's, as in the C++) |
| "Center" for an object | nothing; not built in this pass |
| Saving the project with its edits | **added**: section 15 |
| The glow round what is selected, the red background while something is over the edge, the ticks of the rotate ring | nothing; they are looks, left for a pass on the stage's own drawing |
| Rectangle selection (Shift with a drag), dragging rows of the list | nothing; not built in this pass |
| The plate's tools beside every plate, not only the one shown | nothing; the page shows the plate shown's, where the keys and the pointer are |
| A printer with another bed moving every object to keep its place | deciding the rule: here a copy keeps its place on its own plate, and what was on no plate stays where it stood beside the first |

### How it was checked

In the engine: `crates/edge-engine/tests/model.rs` (an untouched model is its
file to the bit; each edit, plate membership, standing on the bed, adding,
cloning, arranging). In the session: `src/api/edit/tests.rs` (a moved object
is sliced where it stands and the toolpaths' box moves with it; undo gives
the bytes it sliced to before; only the plates an edit touches lose their
slice; plates added and removed; geometry added to an empty project, cloned,
arranged and sliced; a process setting is left alone by undo).

In the served page (`--serve`, the app's browser pane, 1280 × 800, dark and
light, and 700 and 1920 wide), with `mcbrim_test.3mf`, a bare STL and an
empty project, by the mouse and the keys: selecting in the scene and in the
list; dragging a Move arrow (a step of "Gizmo-Move", the X field going from
87.28 to 127.14); Ctrl+Z and the Redo button; dragging the Z ring (two
objects turned by 30° in the 5° region); typing a relative rotation of 25°
about X (the object stood on the bed again) and resetting it; dragging a
corner grip (142.84%) and typing a size of 20 mm; dragging an object from
plate 1 onto plate 2 (the list and `plates[].objects` followed), slicing
plate 2 and looking at Preview, where its toolpaths are among the plate's
others; deleting three objects picked with Shift in the list; renaming by a
double click; printable off (the object goes dark); another filament from
the list's own list; "Add" into an empty project, Ctrl+K, Ctrl+C and Ctrl+V,
"Add plate", an object typed half over the edge of plate 2 (the warning, and
"Slice plate" refused in the same words), "A", the object's menu, removing
plate 2 at its row (its object then under "Outside"); a bare STL dragged
(it gets a plate), moved by the arrow keys, sliced: the toolpaths' box
(190.44 to 247.96 by 79.81 to 93.79) is the object's (190.23 to 248.17 by
79.60 to 94.00) less half a line. The screenshots are under
`target/ui-shots/edit/`.

The seventh pass ("Lay on face", "Mirror", "Split"): in the engine,
`crates/edge-mesh/src/hull.rs` (the hull of a cube, of points inside and on
its faces, an octahedron, a tetrahedron, 200 points on a sphere, a cloud of
2000 points checked face by face and twice for the same answer, flat and
straight sets refused), `split.rs` (one piece, two that touch at a corner,
one inside out, edges wound alike), `crates/edge-engine/src/lay_on_face.rs`
(a box's six faces in order of area, the printed size, the filter past the
twelve largest, the turn down, the drawn outline) and
`crates/edge-engine/tests/tools.rs` (a box laid on a side and on its top, a
wedge on its slanted face; mirrored along each axis the copy is mirrored and
what is sliced stays a solid of the same volume, where it stood; two shells
to parts and to objects, named and placed as the reference names and places
them; a piece in the air brought down). In the session
(`src/api/edit/tests.rs`): a box laid on its side slices 30 mm tall where it
stands, one undo step; an L mirrored along X slices, layer by layer, to the
mirror image of its outer walls, each still anticlockwise, the first layer
where it was, and along Z upside down on the bed; two shells split to parts
and to objects slice to the same box of toolpaths as the one object did, two
undo steps.

In the served page (the app's browser pane, 1280 × 800, dark and light), by
the mouse and the keys: a Benchy selected, F, the 52 faces of its hull drawn
over it, the one under the pointer lit, a click on its roof's face laid it
on it ("Gizmo-Place on Face" to undo), sliced: 173 layers, 34.65 mm, on the
roof, and Cmd+Z put it back; an L selected in the list, the object's menu,
"Mirror" > "Along X axis" (the sub-menu by the pointer, the tooltips the
C++ help text), the tower at the other end, sliced and looked at in
Preview; two shells in one STL: "Split to parts" from the toolbar (the list
then shows "twoshell.stl_1" and "twoshell.stl_2" under the object, "Split to
parts" off), the menu's "Split" > "To objects" ("To parts" off), two objects
selected, sliced, both printed where they stood; one of them laid on its
side in light. The browser pane's right click did not open the page's menus,
on the stage or in the list (it does not seem to send the page a second
button), so the object's menu was opened by a `contextmenu` event on the
list's row, or by `GL.edit.menu`, and then gone through with the mouse. The screenshots are under `target/ui-shots/tools/`.

The eighth pass (parts): in the engine, `crates/edge-3mf/src/tests.rs`
(an object's and a part's own filament and a part's settings read) and
`crates/edge-engine/tests/parts.rs` (a part's own filament printed and given
back to "default"; a part moved, lifted, both lifted and brought down; the
last solid part kept; a part made a modifier and a negative part; a part of
two pieces split in its place; a part mirrored about its middle, still a
solid; a part renamed and a cube added beside the object). In the session
(`src/api/edit/tests.rs`): `twopart_groups.3mf`'s second part in filament 2
slices with both filaments and undo gives the bytes back; its third part
moved 15 mm slices elsewhere and undo gives the bytes back; a cube modifier,
a part from a file, renamed, split, retyped, deleted (the last solid part
refused both ways), mirrored, and the seven steps taken back by name. The
CLI's G-code is the starting commit's byte for byte for the three plates of
`mcbrim_test.3mf`, `twopart_groups.3mf`, the `halves` and `inset`
fixtures and eight more projects (`twotone` fails alike in both: its
settings name one filament).

In the served page (the app's browser pane, 1280 × 820, dark and light),
with `mcbrim_test.3mf` and the `twotone` fixture on the U1's presets: a part
of `mcbrim_test.3mf` selected in the list (its outline and box in the
scene), its filament list ("default", 1 to 7) and another filament picked;
`twotone`'s first part selected by Alt and a click in the scene, given
filament 2 from the part menu ("Change Filament"), the scene's colour
changed, sliced: Preview's "Filament" view showed one filament; undone with
the toolbar, sliced again: two filaments and a prime tower. The part moved
76 mm by the Move arrow ("Volume Operations"), lifted 5 mm by typing Z,
sliced (55 layers, to 11.05 mm); deleted with Del (the object then in
filament 2), undone with Ctrl+Z; a two-shell STL added by "Add part" ▸
"Load...", split with the toolbar's "Split to parts", one piece made a
modifier ("Change type", see-through, the print's note under "About this
print"); "Add modifier" ▸ "Cube"; a part renamed by a double click; turned
by 45° typed into "Relative"; mirrored from its menu, sliced; each step
undone back to an unmodified project. Two parts selected with Cmd in the
list ("Group Operations"); an object then Cmd-clicked gave "Selection
conflicts". The browser pane's own clicks with Cmd and with Alt and a drag
did not always reach the page, so Alt with a drag was run through the
editor's own `grab`, `drag` and `drop` (the part moved 48.74 mm, "Move
Object"). The screenshots are under the session's scratch folder,
`ui_parts/shots/`.

The tenth pass (plates): in the engine, `crates/edge-engine/tests/plates.rs`
(above, and: a locked plate left alone by arranging every plate and refused
alone, the others arranged; a plate left alone by `arrange_leaving`; a
plate's own settings in its slice's settings and its stamp, a name and a
lock not; bed types another printer does not take taken away; what cannot
be set refused, nothing changed). In the session
(`src/api/edit/tests.rs`): `mcbrim_test.3mf` with plates 1 and 2 sliced:
renamed (both slices kept; the same name again no step), locked (kept),
arranged alone (refused in the reference's words) and all (the locked
plate's copies where they were), customized (plate 1's slice let go, plate
2's kept; a range from layer 1 refused), plate 3 to the front, duplicated,
and the seven steps taken back by name to an unmodified project; on the
U1's presets a plate's "Engineering Plate" refused, "Cool Plate" kept by
another U1 nozzle and taken away by an Elegoo Neptune 4 with the notice,
one undo step. The CLI's G-code is the starting commit's byte for byte for
the three plates of `mcbrim_test.3mf`, `twopart_groups.3mf` and the
`cube`, `tower`, `bridge`, `halves`, `mushroom` fixtures (`twotone` fails
alike in both).

In the served page (`--serve`, the app's browser pane, 1280 × 820 dark and
900 × 560 light), with a copy of `mcbrim_test.3mf`: plate 1 renamed "Arms
front" from its tool beside it (the name on the plate, at its row, the
unsaved dot); locked from its tool (the lock on its tile and row, the tool
pressed); "Arrange all objects" from the toolbar (plate 1 where it was,
plate 2 laid out); its arrange tool (the status line: "This plate is
locked. Cannot auto-arrange on this plate."); the tile's menu by the right
button; "Customize current plate" from it: "Smooth Cool Plate", "By Layer",
the first layer's order with filament 7 dragged and moved by Left to the
front, the other layers customized, a second range left empty and OK
refused with "Please input layer value (>= 2).", the range taken off with −
and OK; sliced: 45 °C bed, `curr_bed_type = Cool Plate`, the
other-layers note under "About this print"; plate 3 moved to the front
from its tile's menu, plate 2 duplicated (plate 4, eight copies); the six
steps undone by name to an unmodified project and redone; saved as, closed
and opened again: the four plates as left (the C++ slicer re-exporting
that file shows them the same); switched to an Elegoo Neptune 4: the
"Plate bed types reset" box, undone. The browser pane's right button does
not reach the page, so the tile's menu was opened by a `contextmenu` event
and then gone through with the mouse. The screenshots are under the
session's scratch folder, `ui_plates/shots/`.

### Errors found in the C++
- Gizmos/GLGizmoSimplify.hpp l.62 and .cpp l.280: the configuration's
  `max_error` starts at 1 (Extra low's) while the "Detail level" slider
  starts at `reduction = 2` (Medium, 0.1); the first preview after opening
  is Extra low's under a slider that says Medium, until the slider is
  moved. Read, not run (the gizmo is the window's); the same on the fork's
  main.
- GUI_ObjectList.cpp l.6494 with RemeshDialog.cpp l.24: "an untouched
  voxel field means auto" compares the dialog's value with the part's own
  size to 1e-9, but the field shows and reads back `%.3g`, so the two
  never match unless the size is 0.05 or 0.3 exactly; every part of a
  multi-part repair takes the first part's size, and the rounded size is
  saved and offered for every later part. Read, not run; the same on the
  fork's main (l.6508).
- OpenVDBUtils.cpp l.88–92 (`mesh_to_grid`): when every shell is dropped
  for having no volume, the fallback builds the grid from the whole mesh
  with `TriangleMeshDataAdapter{mesh}`, whose voxel scale defaults to 1,
  so the field is one voxel a millimetre whatever size was asked, and the
  grid's `voxel_scale` metadata (set after) then divides the result's
  coordinates by the scale asked. Read, not run; the same on the fork's
  main (l.91).
- Jobs/OrientJob.cpp l.126–132 (`prepare_partplate`): `obj_sel[oidx] =
  plate->contain_instance(oidx, inst_idx)` is set for each instance in
  turn, so an object counts as on the plate by its last instance only;
  with it, `prepare_selection` (l.70–74, nothing selected and nothing
  locked) then orients every object of the project. "Auto orient objects
  on current plate" on a plate holding the first instance of an object
  whose second is on another plate orients the whole project; on the
  plate of its last instance it turns the first too. Read, not run: the
  window is not opened here, and the command line does not reach it.
- Jobs/OrientJob.cpp l.231 (`get_orient_mesh`): each instance is measured
  by `obj->mesh()`, every instance of the object placed and merged, and
  the up direction then applied to each instance's own turn; with two
  instances standing apart (or turned differently) the bottom, overhang
  and hull are those of the pile. Read, not run, as above.
- Orient.cpp l.162 (`process`): the check that keeps a mesh as it stands
  when that ties with the best stops one short of the end
  (`i < results_vector.size()-1`), so it is missed when the tie is the
  last result. Read; here every result is looked at.
- TriangleMeshSlicer.cpp l.2398–2406 (`triangulate_slice`): each corner
  of a cap triangle is looked for among the cut's vertices by nearness
  (`is_equal`), and where none is found a new vertex is added. A corner
  added so, or matched to the wrong one of two near vertices, leaves the
  cap not sharing its edges with the side: the half has open edges. The
  person sees nothing on a Mac or Linux; on Windows only, a box asks
  "non-manifold edges be caused by cut tool, do you want to fix it now?"
  (GLGizmoCut.cpp l.10966) and sends the part to Windows' repair. The
  cut here shares every cap corner with the side by construction
  (`edge_mesh::cut`).
- CutUtils.cpp l.2050–2052 (`perform_with_plane`; the same at l.1736,
  l.1924): `post_process` adds a side to the result when it has any
  volume, before `delete_extra_modifiers` takes away the modifiers that
  meet none of its printed material. A plane within half a millimetre
  above the object's printed parts (which `cut_plane_center_allowed`
  lets it be) with a modifier reaching above it makes an upper "half" of
  that modifier alone, which is then deleted: an object with no volume
  reaches the model and the object list. Here a side with no printed
  part makes no object.
- CutUtils.cpp l.868–906 (`reset_instance_transformation`): the cut
  instance's turn and size are put into the halves' meshes, and every
  other instance is given only its own turn about z (its size dropped,
  `get_matrix_no_scaling_factor`). Another copy of an object whose cut
  copy was turned about z comes out turned by both, and one sized
  otherwise comes out the cut copy's size: the copies of the halves no
  longer stand as their object's did. Here each keeps its turn and size
  relative to the cut copy.
- Model.cpp l.1399–1402 (`assign_copy`, by `clone_for_cut` l.2293): the
  halves take the object's height ranges, variable layer heights and
  brim ears at the object's heights. The upper half, stood on the bed,
  or a half laid on its cut or flipped, has them where the object had
  them, not where its material now is: a range's settings land on
  another part of it. Kept the same here, there being no one right way
  to move them for a tilted cut; listed.
- GLGizmoCut.cpp l.6635 with l.975–983 (`update_bb`,
  `get_grabber_mean_size`): the dovetail's depth (and with it its width,
  four times the depth) starts at half the grabbers' mean size, which
  with `ENABLE_FIXED_GRABBER` is `32 * INV_ZOOM`, a size on the screen.
  The groove a person is first offered depends on how far the camera is
  zoomed when the tool opens, not on the object: zoomed in on a large
  part it is a sliver, zoomed out on a small one it is wider than the
  part. Here it goes by the object's size, as the size-based branch of
  the same function does.
- GUI_ObjectList.cpp l.3621 (`edit_cut`) with GLGizmoCut.cpp l.10902
  (`InvalidateCutInfo`) and l.10518: "Edit cut..." finds the halves of
  a cut by their cut id, but a cut without connectors or a dovetail (the
  common one) takes the halves' cut id away, so only the half chosen is
  taken out. The other stays on the bed, the panel says "One half of
  this cut is missing from the project", and "Perform cut" makes both
  halves again: the person ends up with three pieces, one of them twice.
  Here the halves are those carrying the same recipe on that plate.
- GLGizmoCut.cpp l.10069–10081 (`object_part_mesh`) with l.10575–10580
  (`begin_reedit`): the uncut mesh is kept in the object's coordinates
  (the volumes' matrices only), and the plane in the instance's turned
  and sized ones less its move; the stand-in is put back with a half's
  instance, which after a cut has no turn or size (they went into the
  halves' meshes, `reset_instance_transformation`). For an object that
  was turned or sized when it was cut, "Edit cut..." shows it unturned
  and unsized under a plane still in the turned frame: the cut made
  again is not where the first was. (`instance_linear` is kept, but used
  only to carry the painting.) Here the uncut mesh is kept in the
  halves' coordinates.
- GLGizmoCut.cpp l.11692–11712 (`apply_cut_connectors`): a connector's
  mesh is added with `add_volume`, which centres it on its box, while the
  tool draws it uncentred at the point placed. A triangle's box is not
  centred on its middle, so a triangular plug and its hole come out a
  quarter of the radius away from where they were drawn and placed. Here
  only the height is centred.
- GLGizmoCut.cpp l.9515–9530 (`is_outside_of_cut_contour`): the outline
  checked against the cut contour leaves the connector's "Rotation" out,
  so a turned triangle or square is passed or refused as if unturned: one
  that pokes out of the part once turned is cut through the outside of
  it. Here the outline is checked as drawn.
- DrawCut.cpp l.3163–3181 (`draw_cut_empty_sides`): which side a drawn
  cut leaves empty is asked of the mesh's own corners alone. A loop drawn
  on a face of a coarse mesh (a box's top) holds none of them, so the
  panel says "The stroke does not separate the part" and "Perform cut"
  is off for a plug that does separate it. Here a side still empty is
  also asked of the cutter's own corners that lie well inside the part.
- DrawCut.cpp l.2083–2109 (`draw_cut_core_face`): the core's face is
  worked out without the mesh, while the cutter (`draw_cut_build_cutter`)
  turns a loop's core normal by the mesh where the samples' normals
  cancel (a loop over a strongly curved patch). There the face the panel
  measures and draws can be the other way round from the one cut. Here
  both are given the mesh.
- GLGizmoCut.cpp l.3235–3240 (`compute_draw_extension_clearance`,
  `clearance_along`): an open line's extension stops at the first face
  its ray meets. A line drawn on a flat face lies in that face's plane,
  so the ray off its end runs along the face and meets the face's own
  edge: the end's extension is clamped to that edge and never reaches
  past the silhouette, which is what it is there for, and the strip's
  end then lies on the part's side face. Here only a face the ray goes
  into (the rest of the part, met from outside) stops it.
- FlexiJoint.cpp l.1117–1120 (`ball_profile`): the ball's arc starts at
  the point the neck already ended on, so the revolved ball carries a band
  of 240 triangles of no area. Here the arc starts one step on.
- TriangleMesh.cpp l.1247 (`its_make_helical_sweep`, used by FlexiJoint.cpp
  `thread_strands` l.556–597): a thread's lead-in fades only the profile's
  radial offsets, keeping its height, so the faded root corners stand
  outside the full profile's flanks (up to 0.72 mm at a 2.49 mm depth)
  and through the groove's clearance into the other half, and the faded
  root floats off the core. Here the profile shrinks about the middle of
  its root edge, which keeps it inside the full one and inside the
  groove.
- CutUtils.cpp l.1422–1423 (`perform_with_flexi_joints`): a boolean that
  fails is logged and the cut made as two plain halves, which the person
  is not told. Here the cut is refused.
- GLGizmoCut.cpp l.3559 (`commit_draw_points`): an edit of the line's
  points makes the chain closed whatever it was ("Editing is only
  reachable on a VALID stroke, which means a CLOSED chain"), but a line
  used open with "Cut along the line" is valid too: moving one of its
  points turns it into a loop. Here an open line stays open.
- WipeTowerDialog.cpp l.783–800 (`read_matrix_values`): OK reads every
  box back and divides it by the multiplier, though each box holds the
  volume times the multiplier cut to a whole number, so a dialog opened
  and closed with OK changes every volume (418 at 0.3 is shown 125 and
  saved 416.67). A person sees the purge creep down each time. Fixed since
  aceRage/EdgeSlicer#998.
- WipeTowerDialog.cpp l.791–794 and l.448: with the multiplier at 0 OK
  saves a matrix of zeros, and a box typed in stores its value over 0
  (infinity). Raising the multiplier again does not bring the volumes back.
  Fixed since aceRage/EdgeSlicer#998.
- WipeTowerDialog.cpp l.688 (`update_warning_texts`): a box from filament
  j to filament i is measured against filament i's least flush
  (`m_min_flush_volume[i]`, the one flushed in), where "Re-calculate"
  (l.753) and the least's own meaning (Plater.cpp `get_min_flush_volumes`:
  what stays in the nozzle of the filament flushed out) take filament j's.
  With filaments whose least differs a box is marked wrong or right wrongly.
  Fixed since aceRage/EdgeSlicer#998.

Arranging (each left out of the port; none worked around):

- `libslic3r/Arrange.cpp` l.1013 (`_arrange`): with "Auto rotate for
  arrangement" the turn of the smallest box is measured on the outline as
  the object is already turned and then set as the item's whole turn,
  applied to the outline not turned: an object that was turned on the bed
  is laid at a turn that does not give it its smallest box. Fixed since
  aceRage/EdgeSlicer#1000.
- `Arrange.cpp` l.835 and l.849 (`AutoArranger::operator()`, `preload`):
  the count of items to place takes in the fixed items twice (the prime
  towers of all 36 beds, the excluded areas), so the share left to place,
  which weighs the pile's density, is far too small whenever a print has
  a prime tower: piles are laid out less tightly than the objective means.
  Fixed since aceRage/EdgeSlicer#1000.
- `Arrange.cpp` l.1079 and l.1154 (`process_arrangeable`, `arrange`): an
  outline of fewer than three corners is dropped from the list, and the
  results are then written back by position, so every object after it
  gets the next one's place and plate. Fixed since aceRage/EdgeSlicer#999.
- `Arrange.cpp` l.816 (`sortfunc`) with `std::sort`: two items with
  different filament lists starting with the same filament are neither
  before nor after each other whatever their areas, which is no strict
  order; items alike in everything land in an order the library chooses,
  differently on each system. Fixed since aceRage/EdgeSlicer#1000 (by the
  first filament, `std::stable_sort`).
- libnest2d `placers/nfpplacer.hpp` l.178 and l.222 (`EdgeCache`): a free
  region's outline is walked from its first corner to its last and not
  back, and its last corner is no starting point, so the places along one
  side of every free region are never tried: an object can miss the gap it
  would fit.
- `nfpplacer.hpp` l.1077 and l.1172 (`finalAlign`): fixed objects (not
  virtual ones) are counted in the box of the pile that is lined up and
  are moved with it, though their moves are thrown away: with objects
  that stay (placing loose objects from the hub) the arranged ones are
  lined up as if those moved too, off the middle. Fixed since
  aceRage/EdgeSlicer#1000.
- libnest2d `selections/firstfit.hpp` l.120: the item itself is searched
  on each bed, and each search leaves it at the turn it found best, which
  the next bed's search starts from: with turning on, the turns tried on a
  later plate depend on the plate before. Fixed since aceRage/EdgeSlicer#1000.
- `firstfit.hpp` l.169–192: an item that fits an empty bed but not beside
  the prime tower every new bed carries (the check for what fits no bed,
  `remove_unpackable_items`, leaves the tower out) opens a new bed, fails,
  and opens another without end (`best_bed_id == MAX_NUM_PLATES` l.139 is
  never true): arranging such a print never finishes. Fixed since
  aceRage/EdgeSlicer#999 (it stops once `MAX_NUM_PLATES` beds are open).
- libnest2d `utils/rotcalipers.hpp` l.319 (`fitIntoBoxRotation`): the
  previous box is never moved along as the calipers turn, so the turn is
  always bisected from no turn at all; an object too long for the bed is
  not turned to fit when the turn it needs is not between 0 and the first
  box narrower than the bed.
- `slic3r/GUI/PartPlate.cpp` l.5647 (`postprocess_bed_index_for_current_plate`):
  arranging one plate, every bed beyond the first is given the one place
  after the last plate, so what two or more beds' worth did not fit is put
  there piled on itself. Fixed since aceRage/EdgeSlicer#999 (a plate for
  each bed).
- `PartPlate.cpp` l.6180 (`rebuild_plates_after_arrangement`): an empty
  plate at the end is taken away even when it is locked. Fixed since
  aceRage/EdgeSlicer#999.

- `KBShortcutsDialog.cpp` l.260–262: the list of shortcuts names L "Gizmo
  SLA support points", the key that opens "Support Painting" in an FFF
  printer's window, and leaves out N, which opens "Color Painting" (its
  `m_shortcut_key` is `WXK_CONTROL_N`). The window tells the person of a
  gizmo there is not and not of one there is. Here the rows are the
  reference's (L under its name) and N is in the tool's tooltip.

- `Gizmos/GLGizmoPainterBase.cpp` l.1080–1095 (`gizmo_event`, `LeftUp`): the
  colour tool's "Triangle" (and any pointer tool) paints at each position
  what was marked at the one before, and the release takes its snapshot
  without painting what is marked last. Drag "Triangle" across a model and
  the triangle the button is let go on stays marked, lighter, and is not
  painted. Here it is painted with the step.
- `Gizmos/GLGizmoPainterBase.cpp` l.1088–1091: a snapshot is taken on every
  release, whether or not the stroke changed anything, so painting over
  paint already there, or a click that paints nothing new, leaves a step in
  the undo history that undoes nothing. Here no step is made.
- `Gizmos/GLGizmoFdmSupports.cpp` l.1326–1341: the support tool's step names
  ("Enforce supports", "Block supports", "Unselect all") are written without
  `_L` ("BBS remove _L()"), so the undo history shows them in English in
  every language; "Unselect all" is not in the catalog at all. Here they are
  passed through the catalog like the other tools'.
- `libslic3r/MeshSplitImpl.hpp` l.238–268 (`create_face_neighbors_index`),
  which the selector's neighbours come from: run on several threads, with
  BBS's check of whether the other triangle's side is taken, so on a mesh
  with sides shared by more than two triangles which pairs are made depends
  on the threads' timing, and paint can spread (or a split side be shared)
  differently from one opening of a tool to the next. Here the pairs are
  made in one pass, in order (as `edge_mesh::split` already did). Fixed
  since aceRage/EdgeSlicer#965.

- `PartPlate.cpp` l.4461–4487 (`PartPlateList::duplicate_plate`): the
  objects to copy come from `get_objects_on_this_plate` (l.2423), which
  pushes the object once for each of its instances on the plate, and each
  is copied whole (`m_model->add_object(*object)`), every instance with it,
  and every instance registered on the new plate and moved by the plates'
  offset. An object with two copies on the plate comes out as two objects
  of two copies each, two on top of the other two; an object with a copy
  on another plate too has that copy moved by the offset, off any plate.
  Here a new object is made for each object, with its copies on the plate
  only. Fixed since aceRage/EdgeSlicer#978.
- `Plater.cpp` l.30697 (`duplicate_plate`) and l.30428–30476 (the "Plate
  Settings" handler) take no snapshot, so neither can be undone, where
  renaming, locking and moving a plate can. Fixed since
  aceRage/EdgeSlicer#978.
- `GUI_Factories.cpp` l.3409–3412 (`append_menu_item_locked`): the menu's
  "Lock" / "Unlock" calls `plate->lock` directly: no snapshot and the
  project is not marked modified, where the icon's lock takes "lock
  partplate" (Plater.cpp l.30617). Fixed since aceRage/EdgeSlicer#978.
- `3DScene.cpp` l.351: `#ifdef ENABBLE_OUTSIDE_COLOR` (misspelt) opens a
  block whose `else {` is closed under `#ifdef ENABLE_OUTSIDE_COLOR` at
  l.360. Neither name is defined anywhere, so the colour for what is outside
  the plate is dead code today; defining the second, which is what a reader
  would do to turn it on, leaves the braces unbalanced. The spelling is
  fixed since aceRage/EdgeSlicer#966.
- `PartPlate.cpp` l.2514: `PartPlate::check_outside` works out the
  instance's convex hull (`Polygon hull = instance->convex_hull_2d();`) on
  every call and never uses it; the one that is used is worked out again at
  l.2535. It runs for every instance each time anything moves.
- `GizmoObjectManipulation.cpp` l.1010: the tooltip reads "Holded down Ctrl
  key continuously and click by left mouse button…" (wording only).
  Reworded since aceRage/EdgeSlicer#966.
- `libslic3r/MeshSplitImpl.hpp` l.239–262: `create_face_neighbors_index`
  pairs triangles in `execution::for_each` on several threads, and each
  iteration writes the entry of the *other* triangle
  (`neighbors[other_face][vertex_index] = face_idx`) while another thread
  may be reading or writing that same entry for its own triangle: a data
  race. On a closed, manifold mesh every edge has one partner, so the
  answer comes out the same; where three or more triangles share an edge,
  which of them are paired (and so how "Split to objects" and "Split to
  parts" divide the mesh) can change from one run to the next. Here the
  pairs are worked out in one pass, in order. Fixed since
  aceRage/EdgeSlicer#965 (each triangle writes only its own entries, the
  shared edges paired after in one pass).
- `GUI_Factories.cpp` l.2576–2577 (`create_bbl_part_menu`, the part menu
  the object list shows): the "Split" sub-menu is enabled by
  `can_split(true) || can_split_by_color()`, but for a part
  `ObjectList::is_splittable(true)` is always false (GUI_ObjectList.cpp
  l.3496, `type == itVolume`), so unless the part is painted the whole
  sub-menu is off and its "To parts", enabled by `can_split(false)`, can
  never be reached from a part's menu. Here "Split" is on when "To parts"
  can be done. Fixed since aceRage/EdgeSlicer#976.
- `GUI_ObjectList.cpp` l.2892–2903 (`del_subobject_from_object`): after the
  last volume's config is applied to the object it is reset, and only then
  is `last_volume->config.has("extruder")` asked, which is always false; the
  block is dead (the extruder already went over with `apply`).
- `Model.cpp` l.3253–3262 (`ModelVolume::split`): the loop that drops
  volumes whose convex hull is degenerate runs over all of the object's
  volumes, not only the new pieces, so splitting one part can delete another,
  unrelated flat part of the same object. Here only the pieces are checked,
  as in the reference since aceRage/EdgeSlicer#976.
- `libslic3r/Model.cpp` l.3014: `ModelVolume::center_geometry_after_creation`
  moves the part by the shift of its mesh as it is (`translate(shift)`),
  not by that shift turned and sized by the part's own transform. Called
  by `ModelVolume::split` (l.3186) after it sets the offset to zero and
  before it adds the old offset back, it puts each piece of a part that
  has a turn or a size of its own in the wrong place; a part as loaded
  (no turn of its own) is not affected. Here a part's pieces keep the
  part's transform and their own coordinates, so they stay where they were.
  Fixed since aceRage/EdgeSlicer#975 (`ModelVolume::split` moves each
  piece by the shift as the part's transform turns and sizes it).
- `MainFrame.cpp` l.1407–1409: going to another project calls
  `reset_model_config()` on the object, part and range tabs to let go of
  the last project's selection, but that function (Tab.cpp l.5171) erases
  every option of the tab's keys from the configs it holds, which are the
  previous project's items: whatever object, part or range was selected
  there loses all its settings of its own, with a "Reset Options" step
  taken on the wrong project. The comment says only the pointers were
  meant to go.
- `GUI_ObjectList.cpp` l.7455–7461 (macOS, `OnEditingStarted`): a click on
  the editing column's icon always resets `get_model_tab(vol_idx >= 0)`,
  without the plate and range cases the other platforms have (l.1588–1593):
  on a range's row it takes away all the settings of the object the range
  is of, and leaves the range's.
- `GUI_ObjectList.cpp` l.5030–5073 (`edit_layer_range`) and
  GUI_ObjectLayers.cpp l.129: heights typed are taken with no check
  against the other ranges (`ranges[new_range] = config`): a range typed
  onto another's heights replaces it, ranges may overlap (the slicer trims
  them without a word), and a top equal to the bottom is taken (only a
  top under the bottom is refused), a range of no height. Here they are
  refused with the reason.
- `GUI_ObjectLayers.cpp` l.460–466 (`LayerRangeEditor::get_value`): a
  negative height says "Invalid numeric." and is then returned and applied
  all the same: a range starting under the bed. Here it is refused.
- `libslic3r/Slicing.cpp` l.259 (`layer_height_profile_from_ranges`):
  `option("layer_height")->getFloat()` with no check, and the 3MF reader
  (bbs_3mf.cpp l.3864–3920) gives a range only what its file says: a
  range written without a layer height (by another program, or by hand)
  is a null pointer when sliced. Here every range is made with one, as the
  reference makes them (`get_default_layer_config`).
- `GUI_ObjectList.cpp` l.3459–3461 (`get_default_layer_config`): the
  object's `extruder`, else the print preset's `opt_float("extruder")`
  (a process preset has none: a null pointer), is worked out and never
  used, the range being given 0.
- `ParamsPanel.cpp` l.713–736 (`notify_object_config_changed`): only
  objects and parts are looked at, so a project whose only settings of
  their own are a height range's does not mark "Objects", and is not
  turned to "Objects" when opened. Here a range counts.
- `GUI_ObjectList.cpp` l.1379–1418 and l.1735–1765: copying and pasting an
  item's settings works on settings rows (`itSettings`), which are no
  longer made (`NEW_OBJECT_SETTING`): the code cannot be reached. Pasting
  height ranges (l.1349–1371) takes no snapshot, and `emplace` leaves a
  range already at those heights as it was.
- `Tab.cpp` l.5552–5579 (`TabPrintLayer::notify_changed`,
  `update_custom_dirty`): showing a range's pages writes the object's
  layer height into a range without one, a change to the model with no
  step of the history and no unsaved mark.

## 14. The filament's and the printer's pages

Read from `TabFilament::build` and `add_filament_overrides_page`
(Tab.cpp l.5668–6358), `TabFilament::toggle_options` and
`update_filament_overrides_page` (l.6756, l.5820), `TabPrinter::build_fff`,
`build_kinematics_page` and `build_unregular_pages` (l.7028–8003),
`TabPrinter::toggle_options` (l.8382), and `PrintConfigDef`.

Every option the three `toggle` functions name has its rule here
(`filament_rules.rs`, `printer_rules.rs`), which a test reads from the C++.
**not yet**: the heads "Auxiliary part cooling fan (left)" and "(right)" of a
printer with two such fans (the H3C), which keep their plain name.

### Where the pages come from

`tools/make_settings_pages.py` (it was `make_process_pages.py`) writes all
three kinds into `src/api/settings_pages.json`; the process's part is what
it was, byte for byte. Beside what section 12 says it reads, it follows an
`Option` or a `Line` of any name, the label an option is given on its line
("Target", "Minimal"), a line whose tooltip is an option's, a line with a
widget of the reference's own in an option's place (`create_line_with_widget`),
the `for` over a list of keys the overrides page hands its helpers to, the
printer's `append_option_line` in its loops over the axes, the extruder
count the tab defines for itself, the field heights a function names, and,
in `PrintConfigDef`, the machine limits made in a loop over the axes and the
filament's retraction overrides made from the printer's. The printer's pages
are put in the order `build_unregular_pages` leaves them in for a Marlin,
Klipper, RepRapFirmware or Repetier printer, the flavors its
`is_marlin_flavor` names.

| Kind | Page | Groups | Options | Simple | Advanced | Developer |
| --- | --- | --- | --- | --- | --- | --- |
| Filament | Filament | Basic information, Flow ratio and Pressure Advance, Print chamber temperature, Print temperature, Bed temperature, Volumetric speed limitation | 47 | 27 | 17 | 3 |
| | Cooling | Cooling for specific layer, Part cooling fan, Auxiliary part cooling fan, Exhaust fan | 23 | 15 | 8 | 0 |
| | Setting Overrides | Retraction, Ironing | 23 | 4 | 19 | 0 |
| | Advanced | Filament start G-code, Change extrusion role G-code, Filament end G-code | 3 | 0 | 3 | 0 |
| | Multimaterial | Wipe tower parameters, Tool change parameters with single extruder MM printers, Tool change parameters with multi extruder MM printers | 23 | 0 | 23 | 0 |
| | Dependencies | Compatible printers, Compatible process profiles | 4 | 0 | 4 | 0 |
| | Notes | Notes | 1 | 0 | 1 | 0 |
| | All | | 124 | 46 | 75 | 3 |
| Printer | Basic information | Printable space, Advanced, Cooling Fan, Extruder Clearance, Adaptive bed mesh, Accessory, End of print | 36 | 4 | 28 | 4 |
| | Machine G-code | File header, Machine start, Machine end, Printing by object, Before layer change, Layer change, Timelapse, Change filament, Change extrusion role, Pause, Template Custom G-code | 11 | 0 | 11 | 0 |
| | Multimaterial | Single extruder multi-material setup, Wipe tower, Per-nozzle settings (experimental), Single extruder multi-material parameters, Advanced | 23 | 0 | 23 | 0 |
| | Extruder n (one for each) | Size, Layer height limits, Position, Retraction, Z-Hop, Retraction when switching material | 25 | 2 | 21 | 2 |
| | Motion ability | Advanced, Resonance Compensation, Speed limitation, Acceleration limitation, Jerk limitation | 26 | 14 | 12 | 0 |
| | Notes | Notes | 1 | 0 | 1 | 0 |
| | All | | 122 | 20 | 96 | 6 |

Groups that hold only a widget of the reference's own have no options and
are left out: "Nozzle rack (experimental)" on an extruder's, and the
"Nozzles in this project" line ("Extruder settings…") of an extruder's
"Size"; so are the price, machine-rate and makeup notes. "Values per nozzle
(experimental)" on the filament's first page says what is set for which
nozzles and what of it is not used (Tab.cpp `update_nozzle_values_note`), and
"Values per nozzle table…" opens the reference's table of them
(FilamentNozzleValuesDialog.cpp; `nozzle-table.js`,
`settings/nozzle_table.rs`): a line for each value with its tool, nozzle size
and flow, checked as it is typed, OK off while a line has something wrong.
**differs**: a setting that is a choice or a switch is picked from a list, and
those with one text for every nozzle (G-code, notes, curves) are not offered.
Over the pages stand two
switches, the flow ("Both", "Standard flow", "High flow"; where the preset or
the text has values by flow) and "Nozzle size" ("All", 0.2, 0.4, 0.6, 0.8, the
printer's and those of the text): with one picked the pages show what such a
nozzle prints with, what is typed is written to that text for it alone, what
is one for all nozzles is greyed, and a dot marks a choice with values of its
own (`settings/for_nozzles.rs`); a value for one tool is set in the table.

### Where they are in the page

| C++ | Where | Here |
| --- | --- | --- |
| The filament's and the printer's settings are tabs of their own beside the process's (`ParamsPanel`, or the parameters dialog), opened from a filament row's edit icon or "Edit" in its menu, and the printer row's edit icon ("Click to edit preset") | Plater.cpp l.4167, l.2659, GUI_Factories.cpp l.2606 | **differs**: a panel that takes the sidebar's place, with "Back to the sidebar" (and Escape), opened by the edit icon of a filament's row or of the printer card. The sidebar is wider while it is open (`clamp(340px, 30vw, 520px)`: 340 px at 900, 520 at 1920), the plate staying in sight to be sliced and looked at; under 761 px it is the one column the sidebar is. Chosen over a dialog: a dialog would cover the plate the change is for, and the process's pages already live in the sidebar, so the three kinds are one renderer in one column |
| A filament's tab shows the one filament preset being edited, picked in its own list | `Tab::create_preset_tab` | **differs**: the project's filament n, shown over its preset; the filaments' numbered swatches at the panel's head go from one's pages to another's |
| The pages' tree with the changed ones marked; "Advance"; search | Tab.cpp | **added**, as for the process (section 2): tabs with a count (wrapping onto rows), groups that fold, search ("Search for setting" in English, as the process's: section 2) over the kind's options (an extruder's under each "Extruder n"), the one "Advance" switch for all pages, as the reference has one mode |

### What is set, and how it reaches the slice

| C++ | Here |
| --- | --- |
| Editing changes the edited preset, saved or discarded ("Unsaved Changes") | **differs**: as for the process, a change is the project's own over the preset (`Choices::filament_over`, one map for each filament; `Choices::printer_over`), kept with the project, through a change of preset and of printer (the status line says "Kept n filament n settings from …"), reset per option or all of a kind (and filament) at once. It drops the slices and marks the project changed |
| A filament preset holds one filament's values | **added**: a filament's value is that filament's alone: the engine's `Overrides::filaments[n]` sets entry n of a list with a value for each filament, every other entry as it was (`crates/edge-engine/src/job.rs` `set_entry`) |
| An extruder's page shows that extruder's entry of the printer's lists (`append_single_option_line(key, "", extruder_idx)`), or its variant slot on a per-variant printer (`extruder_field_index`) | **added**: options named `key#n`; `Overrides::extruders[n]` sets entry n. **differs**: no variant slots; entry n is extruder n, which is how the engine reads the lists (`PrintSettings::for_filament`). A printer preset with per-variant lists (`printer_extruder_variant`) is not read so by the engine either |
| A value for each nozzle flow (Standard, High Flow), picked by the variant switch over the pages (`register_flow_variant_view`) | **differs**, as on the process pages: with "Both" picked the field shows the preset's value for the flow of the nozzle the filament prints from ("High flow" stands before the preset's name then), and what is set there holds whichever flow the filament prints with. Where the slice shares the filaments out over nozzles of both flows, Standard's is shown. With a flow picked over the pages a value is set for that flow alone (**added**): kept in the project's "Values per nozzle", and in an own preset saved in its lists for the two flows, as the reference writes them |
| "Nozzles in this project" under "Size" on an extruder's page, with "Extruder settings…": the size and type of every extruder's nozzle, for this project (Tab.cpp l.8835, ExtruderSettingsDialog.cpp) | **added** (`extruderSettings` in printers.js, `nozzle_set` with `nozzles`): the line also says what this extruder has here, in the accent colour where it is not the preset's. All are set at once, kept with the project and for the printer model, and the preset stays, unless all are alike and the model has a preset for that size, which is then picked, as from the tiles. A rack has a row for each of its slots there, as in the reference, and "Sync from printer" is beside the note at the top where the printer can be read. **differs**: an extruder without a rack is one row, its name before its size and type, where the reference has a title over a row "Nozzle" |
| A new "Nozzle diameter" for one extruder of several: "This printer's extruders can carry nozzles of different diameters, so this change applies to Extruder %d only. Apply %s mm to every extruder instead?"; on a printer whose filaments share one nozzle all are set, or none (Tab.cpp l.8880–8965) | **added** (`own_needs.rs` `other_diameters`). **differs**: no third button "Cancel": the arrow beside the size takes it back; Escape is "Only Extruder %d" |
| The machine limits: a column for the normal mode and, with `silent_mode`, one for the silent (`append_option_line`) | **differs**: the normal mode's alone (entry 0), the silent's kept; the row is named in full ("Maximum speed X"). **not built**: the silent column, which the reference never shows either: `silent_mode` is dropped from every preset and project it reads (PrintConfig.cpp `handle_legacy`) and no page offers it |
| "Excluded bed area" that crosses itself or takes no ground (Field.cpp l.781; Plater.cpp l.16072, l.16918) | **added**: refused as it is typed, the old one kept; one a project comes with is removed as it is opened, and said |
| The overrides page: each option's tick box; off, the field shows the printer's value (the process's for ironing) and the option is "nil" | **added**: the tick box before the label, the field greyed with the value in force while off ("Off: the printer's value for this filament's extruder is used."); on, it starts from that value. The rules for which can be ticked are the reference's |
| G-code boxes; "Edit Custom G-code (%1%)" (EditGCodeDialog.cpp; GCodeTemplateLint.cpp for the check; Tab.cpp `edit_custom_gcode`, `validate_custom_gcode`) | **added**: a box of text in the fixed-width face, shown unescaped and held escaped, as profiles hold G-code; its pencil opens the window (`gcode-box.js`, `src/api/settings/gcode_box.rs`): the placeholders in the reference's groups, read from its source (`tools/make_placeholders.py`), with a search and what each one is; the text numbered, coloured and checked 0.3 s after the last key, the first problem under it and a click away. The check stops nothing. Comments only the slicer may write are told of once a G-code is set ("Reserved keywords found"). **differs**: a placeholder is put in with its braces unless the caret is in an expression (the C++ writes the bare name, which is plain text to it); a list's settings of one extruder stand under their page, not loose under "Printer settings"; a print host's user, password and key are not offered. A G-code the engine would stop at is kept, with the reason at the head of the page, and one may be emptied over the preset's |
| "Max flow by layer height" (`filament_adaptive_flow_table`): rows of a layer height, a flow and the speed that flow is for the outer wall's line and the filament's flow ratio; either is typed, the other follows; "Add row", "Remove this row", "From a test…" ("Save max flowrate result" for this filament); without rows the filament's fit, or its one limit, is shown (FlowTableField.cpp; Tab.cpp `update_adaptive_flow_table`) | **added** (`flow-curves.js`, call `flow_table`). **added** beyond the C++: a table in a wrong format is said above the rows to be unread and unused; the C++ drops it without a word |
| Set in a dialog of its own: "Printable area" (Bed Shape), the ramming ("Set…", RammingDialog), "Compatible printers" / "Compatible process profiles" (a checklist) | **differs**: shown, greyed, with the reason in the tooltip; not offered |
| "Extruders" (`extruders_count`, 1 to 64), which adds or removes extruder pages; shown and locked while "Single Extruder Multi Material" is on, which sets it to 1 (Tab.cpp l.8467, l.8644, l.9890) | **added** (`settings/extruder_count.rs`): over any printer preset, saved with a preset of one's own as the lists themselves, every list of the extruders as long as their number, those of a printer with a value for each nozzle's flow by extruder (`set_num_extruders`). A project of fewer filaments gets one for each new nozzle, never fewer; the nozzles, the pages and the marks follow at once, and all of it is one step of "Undo". In "Unsaved Changes" and "Compare presets" it is "Extruders count" under "Capabilities", handed over before the extruders' own settings. **differs**: an extruder of the preset's own that is put back has the preset's values, not the first extruder's; a filament put on a nozzle that is gone is put on one by itself |
| A filament's "Compatible printers condition", "Compatible process profiles condition" | **differs**: shown, not offered: they decide which presets are offered with which, which matters to a saved preset only |
| What a value may be (Field.cpp) | **added**, as for the process: refused in the page and by the session, with the reason; a point is "XxY" |
| What the engine would stop at | **added**: refused with the engine's reason, asked with the block printed in the filament being set; a G-code is kept all the same |
| A setting set by hand that nothing read | **added**: with the print's notes, named with whose it is: `fan_max_speed (filament 1) "60": not read by the engine; it changes nothing in this print`; left out where the engine's own note on the setting says it already (`z_offset "0.2": not followed; the print is made as if it were "0"`, from the engine's table of settings it does not follow, `edge-engine/src/unfollowed.rs`, given whenever one is set to a value that changes the reference's print, by hand or by a preset; English in every language, as the engine's other notes are) |

Since the sixteenth pass a filament's or the printer's preset may be one
of the person's (section 8, "User presets"): the head of the panel carries
the cog of section 2 ("Save current Filament", "Save current Machine",
"Rename preset", "Delete this preset", "Compare presets"), what is set here
is the "dirty" preset those save, and the lists show "* " while anything is
set.

### The rules

`src/api/settings/filament_rules.rs` ports `TabFilament::toggle_options`
and `update_filament_overrides_page`; `printer_rules.rs` ports
`TabPrinter::toggle_options`, each extruder's rules once for each extruder,
and the "Wipe tower" group's own rule ("Enable pressure change when
wiping"). The U1's plates are named its way ("Cool Steel Plate", "Smooth
PEI Plate") and only its plates are shown, as the rules have it.
`src/api/settings/own_needs.rs` ports what a value brings with it as it
is typed (`ConfigManipulation`'s checks, `Tab::on_value_change`): a nozzle
temperature outside the filament's own range, such a range itself, a
chamber too warm for the filament or its least above its target (put down
to it), a volumetric speed under 0.5 (put up to it) and a pressure advance
model that cannot be read are told; "No cooling for the first" takes the
first layer's fan speed back, a pellet flow and a diameter follow each
other, a printer of several nozzles loses "Manual Filament Change" and
"Purge in prime tower", a flavor without the input shaper chosen takes its
first, and a Type 1 tower without `flush_length` in the printer's G-code is
told. A tool to level the bed with, where the printer's own start G-code
does not use it, offers the vendors' leveling blocks or their whole start
G-code (`bed_leveling.rs`). The input shaper's list holds the types of the
printer's flavor. A value is changed with an edit alone: the reference also does so
when a page is only shown.
**not yet**: "Motion ability" for
another flavor than those named is hidden, and the pages keep their order.

### What the engine does with them

As in section 12, from the engine's own answer (`edge_engine::followed_in`,
the block printed in the filament asked about). For `mcbrim_test.3mf` on
the Snapmaker U1 (0.4 nozzle) with "Panchroma PLA Matte @U1", filament 1
and extruder 1:

| Kind | Page | Options | Read | Read, with a note | Not read | Not read and in sight | Not set here |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Filament | Filament | 47 | 43 | 0 | 4 | 4 | 0 |
| | Cooling | 23 | 21 | 0 | 2 | 0 | 0 |
| | Setting Overrides | 23 | 22 | 0 | 1 | 1 | 0 |
| | Advanced | 3 | 2 | 0 | 1 | 1 | 0 |
| | Multimaterial | 23 | 14 | 0 | 8 | 7 | 1 |
| | Dependencies | 4 | 0 | 0 | 0 | 0 | 4 |
| | Notes | 1 | 1 | 0 | 0 | 0 | 0 |
| | All | 124 | 103 | 0 | 16 | 13 | 5 |
| Printer | Basic information | 36 | 3 | 0 | 32 | 30 | 1 |
| | Machine G-code | 11 | 5 | 0 | 6 | 6 | 0 |
| | Multimaterial | 23 | 7 | 0 | 16 | 14 | 0 |
| | Extruder 1 | 25 | 17 | 0 | 8 | 6 | 0 |
| | Motion ability | 26 | 16 | 0 | 10 | 4 | 0 |
| | Notes | 1 | 0 | 0 | 1 | 1 | 0 |
| | All (one extruder) | 122 | 48 | 0 | 73 | 62 | 1 |

### How it was checked

In the engine: `job.rs` (filament 2's and extruder 1's own entries, a list
made long enough). In the session: `src/api/settings/preset_tests.rs` (the
pages as the reference has them; filament 2's temperature in the G-code's
moves and filament 1's untouched; extruder 2's retraction, a start G-code
and a Z speed limit in the G-code; refusals; an override on and off; the
rules and the engine's answer) and the rules' own tests.

In the served page (1280, 900, 700 and 1920 wide, dark and light), with
`mcbrim_test.3mf` (seven filaments, the model in filaments 2 to 7) on the
U1: filament 2's "Other layers" typed to 245 (marked, counted, its reset
arrow); then, by the calls the page makes, filament 1's flow ratio 0.9 and
fan 70, filament 3's retraction override 2.2, the printer's start G-code
with a marker line, extruder 1's retraction 1.9 and the Z speed limit 14.
Sliced and exported: `M104 T1 S245` / `M109 T1 S245`, eleven
`G1 E-2.20000` retractions (none before), every Z move at `F840` (14 mm/s;
`F1200` before), the marker line, and in the settings' list
`nozzle_temperature = 220,245,220,…`, `filament_flow_ratio = 0.9,0.98,…`,
`fan_max_speed = 70,100,…`, `retraction_length = 1.9,1.5,1.5,1.5`,
`machine_max_speed_z = 14,12`. Reset, sliced again: every one of them back
to the preset's (`nozzle_temperature = 220,220,…`, no `S245`). The
screenshots are under `target/ui-shots/presets/`.

"Support groups": `support_groups/tests.rs` (the keys against the
reference's own list, each edit, undo, a set edited and applied). One
project saved here on the U1, normal supports, one of two wings in a group
of a set (3 layers above, concentric, 0.2 mm apart): 51.6 mm of support
interface in both slicers, 36.1 and 36.0 without the group; every other
kind of line within 1 mm. In the page, dark and light: the sub-menu, "New",
a name edited in its row, "Re-apply set", "Delete", "Select members",
"Groups" and "Apply to Groups". Not tried: a narrow window, several copies.

"Edit Custom G-code": the reference's own tests of the check, what they
expect unchanged, and every G-code of every shipped machine without an
error (`gcode_box/tests.rs`). One project saved here on the U1, with
placeholders in its start, layer change and extrusion role G-codes, gives
the same 200 lines from both slicers. In the page, dark and light: the
search, a double click, a missing brace, an unknown name, the click on the
status, "OK" with a reserved comment, and a G-code emptied. Not tried: a
Bambu Lab printer's list of reserved words in the page (it has a test), and
the window in another language.

### Not yet

| C++ | Waits for |
| --- | --- |
| Detaching from the system preset ("Detach from parent") | **added** (setup pass 4): in the save dialog with "Develop mode" on (section 8, "User Preset" / "Preset Inside Project" row). Saving, renaming, deleting, comparing, importing and exporting are built (sixteenth pass, section 8) |
| A Bambu Lab printer's own prime tower (WipeTower.cpp, Bambu Studio's); on a printer of one nozzle, ramming, cooling and loading on the tower (`enable_filament_ramming`), flushing into infill, objects or support; a tower moved where it fits once its flush makes it deeper | the rest of the one-nozzle tower port. Done on `feat/single-nozzle-purge`: the flush purged into the tower where `purge_in_prime_tower` asks, blocks planned from each change's volume, tools ordered by the flush, `M104` without a tool number and no wait, the Bambu reheat, `max_layer_z` at a change (docs/ENGINE.md, "Changing filament on one nozzle") |
| AMS sync | a printer connection (section 4) |
| The physical printer and print host dialog | a list of printers of this app's own (section 4) |
| The dialogs above (bed shape, ramming, compatible presets) | each its own piece of work |

### Errors found in the C++

- `Tab.cpp` l.6908: `toggle_line("chamber_temperatures", …)` names an option
  that does not exist (it is `chamber_temperature`), so the chamber's line
  is never hidden for a printer without chamber control (still so at the
  pin, l.7191); the same name at l.6144 never matched, so
  `check_chamber_temperature` never ran, fixed since aceRage/EdgeSlicer#970.
- `Tab.cpp` l.8471 and l.8493: `toggle_option("retract_length", …)` names an
  option that does not exist (`retraction_length`), so the length is never
  greyed under firmware retraction, which is what the comment above it says
  it is for. Fixed at the pin (`retraction_length`, l.8851).
- `Tab.cpp` l.8545: `toggle_line("retraction_distances_when_cut#0", …)` is
  extruder 1's line on every extruder's page. Fixed since
  aceRage/EdgeSlicer#970.
- `Tab.cpp` l.6860–6862: with several bed types, `cool_plate_temp` is shown
  twice and `supertack_plate_temp` not at all, so its half of the line keeps
  whatever the last printer left it as. Fixed since aceRage/EdgeSlicer#970.
- `TabPrinter::build_unregular_pages` (l.7663): "Multimaterial" goes in two
  from the end, which with "Motion ability" left out (a flavor not in
  `is_marlin_flavor`) puts it, and the extruder pages after it, before
  "Machine G-code".
- The engine, not the C++: `edge_engine::prepare` (`for_filaments`, job.rs)
  merges per filament only the lists a filament preset has one entry of; a
  preset with a value for each flow variant (two entries: most of the U1's,
  `nozzle_temperature ["220", "220"]`) keeps the first preset's list, so
  filament 2 reads filament 1's High Flow value and filament 3 on read
  filament 1's last, whatever their own presets say. Left as it is in this
  pass (it changes what an untouched project slices to); the pages show and
  set what the engine reads.

## 15. What a saved project holds

Read from `libslic3r/Format/bbs_3mf.cpp` (`_BBS_3MF_Exporter`, and
`_BBS_3MF_Importer` for what the reference reads back),
`libslic3r/PresetBundle.cpp` (`full_fff_config`, `full_config_secure`,
`load_config_file_config`), `libslic3r/Preset.cpp` (`load_external_preset`)
and `libslic3r/Config.cpp` (`save_to_json`). The writer is
`crates/edge-3mf/src/write.rs`, what is kept from a file
`crates/edge-3mf/src/kept.rs`, the model's side
`crates/edge-engine/src/save.rs`, the session's `src/api/save.rs`, the
page's `ui/save.js`; `edge save` on the command line writes the same file.

### The package

The reference's "Save Project" layout (`SplitModel | ShareMesh`), entry by
entry, in a fixed order:

| Entry | Here |
| --- | --- |
| `[Content_Types].xml`, `_rels/.rels` | written afresh, as the reference writes them; `_rels/.rels` names the cover (`Auxiliaries/.thumbnails/…` when the file had one, else the first plate's picture while that is written) |
| `3D/3dmodel.model`: the header, an object of components for each object, the build (each copy: transform, printable) | written afresh. The header keeps every `<metadata>` the file had (title, designer, licence, description…), with `Application` "EdgeSlicer-2.4.9.0" (the pinned reference's version, `edge_3mf::REFERENCE_VERSION`, checked against the submodule by a test), `BambuStudio:3mfVersion` 1, the dates and the designer's id empty as the reference writes them. The reference reads a file as a whole project (plates, settings, presets) only when its `Application` names EdgeSlicer, Snapmaker Orca or Bambu Studio, so the reference's own name is the one written. Transforms are written as the shortest text that reads back to the same number (the reference writes 9 digits) |
| `3D/Objects/<name>_<n>.model`, `3D/_rels/3dmodel.model.rels` | written afresh: a file for each object, each mesh of it that no earlier part has (the same mesh painted alike is written once and named from every part that has it, as `ShareMesh` does); vertices as the shortest text that reads back to the same `f32`; each triangle with every attribute it carried as the file had it (`paint_color`, `paint_seam`, `paint_supports`, `paint_fuzzy_skin`, texture layers, `face_property`). A `/` or another character a path cannot hold in an object's name is written `_` in the file's name (the reference writes the name as it is) |
| `Metadata/model_settings.config` | written afresh from the model: each object's name and filament (`extruder`), each part's name, `subtype`, own filament (`extruder`, none for "default") and, once it has moved, `matrix` (see "Parts" below). Kept as the file had them, where the part is still what it was read as: every other metadata and setting of each object and part (per-object and per-part settings, modifiers' settings, `matrix`, `source_*`, Precise Seam's type, embossed text and SVG descriptions, `mesh_stat`; a text made or made again here is described afresh, `slic3rpe:shape` then `slic3rpe:text` after its metadata, as `TextConfigurationSerialization::to_xml` writes them: section 13, "Emboss (the Text tool)"), each plate's own (`locked`, `bed_type`, `print_sequence`, `first_layer_print_sequence`, `spiral_mode`, `filament_map_mode`, `filament_maps` with one entry for each filament, `print_history`…), a setting changed here (the lock, "Plate Settings") set in place or added where the reference writes it and one given back to the project taken out (`PlateKept::with`), a plate added here written as the reference writes a new one until something is set on it (`PlateKept::fresh`), each copy's place in the assembly view while its object has all its copies, and each copy's `identify_id` (the number the reference labels it with in G-code) while it has. Plates are numbered as they stand, each with its name and its copies |
| `Metadata/project_settings.config` | the settings, below |
| `Metadata/slice_info.config` | written afresh: the header alone, as the reference writes a project saved unsliced |
| `Metadata/layer_config_ranges.xml` (height ranges and their settings) | an object's ranges kept as the file has them until they are edited here; then written as the reference writes them (`_add_layer_config_ranges_file_to_archive`: Boost's XML with each tag on a line, a range's `min_z` and `max_z`, an `<option opt_key>` for each of its settings in order of key), under the object's place as it stands (eighteenth pass). **differs**: the file ends with a new line, which the reference's does not have, as before this pass (the writer's own, for kept ranges too) |
| `Metadata/layer_heights_profile.txt` (variable layer height), `brim_ear_points.txt`, `cut_information.xml` (cut connectors) | kept, each object's line or block written under its place in the list as it stands, so they follow an object when one before it is deleted; a clone carries its original's, as the reference's clone does. A cut connector names its part by the part's place among the object's parts, which is written as it now stands (a part before it deleted, one added after it); once the connector's part itself is deleted or split, the object's cut information is not written, and that is asked about first |
| `Metadata/custom_gcode_per_layer.xml` (pauses, custom G-code, templates, filament changes at layers) | read (`edge_3mf::CustomGcode`, by plate, plate 1's for a file without plates as the reference reads it) and written afresh in the reference's layout: Boost's XML with a new line between tags, `top_z` to 17 digits, values escaped as Boost escapes them (new lines kept), a plate with no items still written when it has an entry, an undefined mode written `MultiExtruder`; the pressure advance pattern's file is written back to the byte. Each plate's go with it (deleting a plate before it renumbers them with it). Edited from the slider (section 3). A file laid out otherwise (PrusaSlicer's `custom_gcodes_per_print_z`), which the reference does not read, is kept as it was while nothing is set here |
| `Metadata/plate_<n>.png`, `_small`, `plate_no_light_<n>`, `top_<n>`, `pick_<n>` | kept for each plate while it is as it was read (`PlateStamp`: what is on it and where, its filaments and first-layer order), under its number now; a plate that has changed is saved without pictures, which would show it as it was. **not yet**: drawing new ones |
| `Metadata/process_settings_<n>.config`, `filament_settings_<n>.config`, `machine_settings_<n>.config` (presets the file carries) | kept while the project is saved with its file's own settings; with presets chosen here they are not, and that is asked about first |
| An object cut here ("Cut", section 13) | each part a new object (or a part of the one, with Cut to parts) with its own mesh, written as any part made here; no `cut_information.xml` entry, what the reference writes for its own cut without connectors; a cut with connectors or a dovetail an entry for each object it made, `<cut_id id check_sum connectors_cnt>` and each connector's part (`volume_id`, `type`, `r_tolerance`, `h_tolerance`), as `_add_cut_information_file_to_archive` writes them; a file's connector parts are read as such; with "Keep cut editable" (the default) the recipe and the uncut mesh, as the reference writes them (next row). The objects made carry the object's settings, height ranges, layer heights and brim ears (`ObjectKept::cut_half`), not its place in the file, its cut information, its copies' assembly view or labels. Checked: the C++ slicer's `--info` and `--export-3mf` read the parts back whole and manifold (section 13, "Cut") |
| `Metadata/cut_recipe.xml` and its meshes `Metadata/cut_recipe/<sha256>.bin` | read with each object (a mesh whose name is not its SHA-256, or a recipe of no known kind, left out as the reference leaves it); written afresh under each object's place now, a recipe read written back as it was (its own element, the half's own matrices with it), the meshes once each (section 13, "Cut") |
| `Metadata/edgeslicer_height_patterns.json` ("Color Pattern...") | read with each object (a record that describes no pattern left out, an older one's band count and one gap taken over as the C++ does) and written under the object's place as it stands, in the C++'s layout; not in the Bambu form, whose ranges stay |
| `Metadata/showcase/` | not read here and kept by each object's place in the list: kept as they were while every object of the file is at its place; once one is deleted they are not kept, and that is asked about first |
| `Metadata/airbrush/field_N.bin` (`airbrush_field_file` of a part) | read with its part and written again as the part's field stands; not in the Bambu form |
| `Metadata/texture_displacement/<id>.json` and its images | written afresh from each part's layers (`edge_3mf::Textures`), what is not known in them kept |
| `Metadata/image_fill/<sha256>.png` and `manifest.json` (ImageFill.cpp, bbs_3mf.cpp) | read as they are; written anew when "Apply image fill..." is used, with the pictures a part or a mixed filament still names |
| Every other entry (`Auxiliaries/`, CAD bodies…) | kept byte for byte |
| `Metadata/plate_<n>.gcode` and `.md5`, `plate_<n>.json`, `filament_sequence.json`, `_rels/model_settings.config.rels` | not written: a slice saved with the project. A saved project is unsliced, as the reference's "Save Project" writes it |
| An entry whose name reaches outside the package (`../`, a drive, a leading `/`) | not written, and said before saving |

The same project gives the same bytes: the order is fixed and every entry
carries one time, `SOURCE_DATE_EPOCH` when it is set, else 1980-01-01. A
file is written to `<path>.tmp` and moved into place once whole, so what was
at `path` is left as it was when writing fails.

### Parts

A part keeps what its file held of it in one place, `edge_3mf::PartKept`
(its `<part>` entries in order, its `subtype` as written, what its mesh's
triangles carry, and what it was read as); `Part::settings()` lists its own
settings from there. What a part was read as (its name, kind, own
filament, place in its object, mesh, place among the parts) tells the
writer what has been edited since: an entry the edit did not touch is
written as the file had it, so an unedited project is written as before.

| Edit | What the saved project holds | Read back by the reference as |
| --- | --- | --- |
| A part given a filament of its own; put back to "Default" | its `extruder`, set in place or added after its metadata; for "Default" none (`ModelVolume::extruder_id` then takes the object's) | the part's volume in that filament; "Default" prints in the object's |
| An object given a filament | the object's `extruder`; its parts' own taken away, as the C++ clears them | every part in the object's filament |
| A part renamed | its `name`, in its place among the entries | the volume's name |
| A part deleted | its `<part>`, mesh and entries gone with it; the others' places close up (they are written in order). The last part of an object left alone gives its own settings to the object, and its filament, as the C++ applies the last volume's config to the object (GUI_ObjectList.cpp `del_subobject_from_object`) | the object without it |
| A part moved, turned, scaled, mirrored | its component's `transform` (what places it) and its `matrix` (the C++ reads it only for "Reload from disk", `source.transform`) | the volume where it stands, mirrored where it is |
| A part split | each piece a part of the part's kind with its settings and its filament as its own, named `_1`, `_2`…, without its `source_*`, embossed text, `matrix` or `mesh_stat` of the whole, with the paint of its own triangles, as Model.cpp `ModelVolume::split` makes each piece a copy of the part with the source reset | the pieces, each with the part's settings |
| A part's kind changed | its `subtype`; made a Precise Seam part, `modifier_part` with `precise_seam_type` "precise_seam_center" (the type the C++ gives one) and its settings kept under `precise_seam_config:`; made something else, those undone | the volume of that kind |
| A part added (a file's, or a cube) | a `<part>` with its name, kind, `matrix`, filament when it has its own, and `mesh_stat` | the added volume |

What each triangle carries (paint) is written only with the mesh it was
read with, or painted on (`PartKept::painted_on`): a split part's pieces are
new meshes and carry none, as in the C++.

| Paint made here | What the saved project holds | Read back by the reference as |
| --- | --- | --- |
| A part painted with a tool (section 13, "The painting tools") | each triangle's code for that kind (`paint_supports`, `paint_seam`, `paint_color`, `paint_fuzzy_skin`), in the reference's order on the triangle, what else it carries as it was; a triangle with nothing left carries nothing; the older `paint_fuzzy` is written as `paint_fuzzy_skin` once fuzzy skin is painted again | the same paint: re-exported with `--export-3mf`, the C++ writes the same codes back (19 seam codes of a strip painted on `cylinder`, 3 colour codes of a cube, byte for byte), and slices with them (section 13) |
| A part painted on that had no file (an STL's) | a `PartKept` made for it, with the codes and the mesh they are of | as above |
| Paint given back as it was read | the file's bytes: every painted project of the reference's written with its parts repainted from their own codes is the file written without (`edge-3mf/tests/paint_codes.rs`) | |

### The settings

| Project | Written |
| --- | --- |
| On its file's own settings, nothing set over them | the file's `project_settings.config` as it was, and the presets it carries |
| On its file's own settings, with process, filament or printer settings or the bed type set here | the file's own, each setting set here taking the value the engine settles it to (`edge_engine::own_settings`), everything else as the file has it; what was set is added to the file's `different_settings_to_system`; the file's presets go with it |
| On presets chosen here | what a slice reads (`edge_engine::settled`: the presets with everything they inherit, the file's own settings under them, what was set over them, the reference's defaults for the rest), only the reference's own options, among them those its G-code lists only where they say something (a filament's own retraction and Z hop, its values per nozzle; a printer's address and keys and what is for a plugin stay out), and the names (`printer_settings_id`, `print_settings_id`, `filament_settings_id`), a value from the defaults' table in the text a project holds (its escapes taken out); `different_settings_to_system` lists, for the process, each filament and the printer, the settings set here (`edge_engine::project_settings`) |
| No printer chosen (an STL, an empty project) | none: the reference opens it on the presets it is on |
| Its filaments changed here (added, taken away, merged, recoloured) | on its own settings, the file's own laid out for the list (`edge_config::filaments::reslot`: every filament's list one entry for each, the added one the last one's, a deleted one's gone, `different_settings_to_system` and `inherits_group` with them, the process's feature filaments renumbered), `filament_colour`, `flush_volumes_matrix` and `flush_volumes_vector` the size of the list; on presets, the same three in the settings saved. Each plate's `filament_maps` one entry for each filament, a deleted filament's taken out. What the model renumbers (parts, objects, paint, height ranges, plates' orders, filament changes at layers) is written as it stands |

A slice's G-code lists the same `different_settings_to_system` as the
project saved (`different_settings`, `src/api/save.rs`).
`different_settings_to_system` is written truthfully, as the reference
reads it (Preset.cpp `load_external_preset`): when it opens the file it
takes every setting of a preset that is not listed from the preset the file
names, so a setting listed is one set here and a value the engine settled
otherwise for an unlisted one is the preset's again. Written as JSON with
keys in order and four spaces to a level (`save_to_json`), with `name`
"project_settings", `from` "project", `version`. `print_host`,
`print_host_webui`, `printhost_apikey`, `printhost_cafile`,
`printhost_user`, `printhost_password` and `printhost_port` are never
written (`full_config_secure`), whichever way the settings come (tested).

### Asked before saving

What the file held that a save would not keep is listed, and nothing is
written until the person says to: the presets it carries when presets are
chosen here; what goes by objects' places (above) once an object of the
file is deleted; the assembly view of an object some of whose copies were
deleted; the cut information of an object whose connector part was deleted
or split; an entry whose name reaches outside the file. A part's own edits
lose nothing else: what a deleted part held goes with it, and a split
part's settings go with each piece. The reference never
asks this, keeping everything it reads; the words are this app's. `edge
save` lists the same and writes only with `--accept-losses`.

### How it was checked

- `crates/edge-3mf/tests/round_trip.rs`: every 3MF the reference ships or
  tests with (36), read, written and read again, is the same project:
  objects, names, parts, kinds, filaments, meshes to the bit, colour and
  seam paint, what every triangle carries, copies, plates, settings (but
  what reaches a printer); written again from what was read back, the same
  bytes. A plain file's layout, the paint kept on its triangle, a plate's
  own settings, the assembly view, a slice and a name reaching outside
  left out; a printer's address left out; the version claimed is the
  pinned reference's.
- `crates/edge-engine/tests/save.rs`: every reference project saved and
  opened again places to the bit on every plate; `mcbrim_test.3mf` and
  `twopart_groups.3mf` slice to the same bytes; `mcbrim_test.3mf` with a
  copy moved, one deleted, an object given filament 5 and renamed slices
  from the saved file as it did in memory, plate by plate, keeps the
  pictures of no plate it changed and all of those it did not; cut
  information follows its objects when the first is deleted; a variable
  layer height is kept; settings settled here name what was set by hand;
  a bare STL is saved standing in the middle of the bed.
- `src/api/save/tests.rs`: saving over the file opened, the unsaved mark
  cleared and back with undo; an STL asked where, saved as a 3MF with the
  presets and a process setting; the losses asked about first; an empty
  project saved.
- Both slicers on every reference project and five fixtures
  (`tools/make_fixture.py`: cube, enforced, blocked, halves, twotone),
  each plate of the original and of the file `edge save` wrote
  (`SOURCE_DATE_EPOCH=1`): this engine's G-code is the same to the byte for
  every one (those it refuses, it refuses alike); the C++ slicer's is the
  same to the byte for `mcbrim_test.3mf` (three plates), `pa_pattern`,
  `auto_pa_line_dual`, `auto_pa_line_single`, `cylinder_drawcut`,
  `stabilizer_v1`, `onepart_group` and the four `twopart_groups*`. For the
  five fixtures, which are not the reference's own projects (no
  `Application`), every move is the same and only the settings listed in
  the G-code's comments differ: the reference reads a project of its own
  through its presets, which lays a U1's lists out per nozzle
  (`accel_to_decel_enable = 1,1`). The rest it slices in neither form
  headless (no printer in the file, or files it refuses).
- In the served page (1280 × 820, dark and light), `mcbrim_test.3mf`
  (a copy) with a copy moved, one deleted, an object given filament 5 and
  `wall_loops` set to 5: saved by the tile's "Save" and by Cmd+S, the dot
  gone and the path said; "Save as..." with the page's dialog to a path
  typed without `.3mf`, the tile renamed; closing it unsaved asked "Save
  them before closing it?" with Yes / No / Cancel. The C++ slicer, given
  the saved file, prints the moved copy where it was moved (its first
  layer's lines there, none left where it stood), plate 2 without the
  deleted copy (its filament 6 no longer used), plate 3's object in
  filament 5 (4.71 g where it was 2.26 g), and `wall_loops = 5`. A move
  that put the copy into its neighbour was refused by the C++ slicer for
  conflicting paths, as it should be; this engine does not check that.
- Not checked: the window's own close question (the window was not
  opened in this pass; the page's side and the session's are as above).
- Parts (ninth pass). `crates/edge-engine/tests/save.rs`: on
  `twopart_groups.3mf` (a part with settings of its own), a two-part
  project built in the test (a painted part of two pieces with settings,
  a part with a filament of its own) and `mcbrim_test.3mf` (painted
  parts): a part's own filament and "Default", an object's filament, a
  rename, deleting one part and all but one, moving, turning, scaling and
  mirroring, splitting, each kind and Precise Seam and back, a cube and a
  file added; each saved, opened again, is the edited model (names, kinds,
  filaments, transforms to the bit, meshes, paint, settings), slices to the
  same G-code, and saves twice to the same bytes, with nothing asked.
  `crates/edge-3mf/tests/round_trip.rs`: a cut connector follows its part
  and one deleted is asked about. `src/api/save/tests.rs`: parts edited
  through `scene_edit`, saved as, are as left when the file is opened in
  another session; undo after the save marks the project unsaved. The
  same edits on the fixtures `twotone`, `halves`, `inset` and on
  `mcbrim_test.3mf`, through the engine (17 edits each, every one the same
  model and the same G-code after saving), and the CLI's G-code of the
  lettered plates, `twopart_groups`, the fixtures and a Benchy byte for
  byte what main's binary writes.
- The C++ slicer (headless, `edge-parity`) on each saved file, with a
  project of seven filaments: a part given filament 2 is printed in it
  (twotone, a twopart part: filament 2 used for that part's volume), put
  back to "Default" and an object's filament print in the object's; a
  part moved, turned or scaled has its toolpaths where it now is (5 mm
  further in X for a move); a part deleted is gone (its filament no
  longer used); a negative part, a modifier, a blocker and an enforcer
  are not printed; a Precise Seam part is read as one and, made a part
  again, printed as before; a split part's pieces print in its filament
  with its settings (the same material as before the split); a cube
  modifier adds nothing printed and a part added from a file is printed;
  on `mcbrim_test.3mf` plate 1 a part deleted, moved or made negative
  changes the filament used as it does here. A file added at a place
  partly off the bed is refused by both slicers alike.

- Plates (tenth pass). `crates/edge-engine/tests/plates.rs`: on
  `mcbrim_test.3mf` a plate renamed (with `&` and `<` in the name),
  locked, given its own bed type, print sequence, vase mode, first and
  later layers' order; a plate added and then set; a plate moved to the
  front; a plate duplicated: each saved, opened again, is as it was left
  (names, locks, settings, what stands on each plate to a ten-thousandth
  of a millimetre), saved twice to the same bytes, its metadata in the
  reference's keys and order; every setting given back to the project
  saves to the bytes of the unedited project. `src/api/save/tests.rs`: the
  same through `scene_edit`, saved as and opened in another session. The
  C++ slicer (headless) on each saved file: re-exported with
  `--export-3mf`, its `model_settings.config` has the plates as left
  (names, `locked`, `bed_type`, `print_sequence`,
  `first_layer_print_sequence`, `other_layers_print_sequence` and its
  count, `spiral_mode`, each plate's copies); `edge-parity` on the plate
  moved to the front prints what the original's third plate prints, the
  first layer's toolpaths over the same box (7.97 to 185.36 by 55.19 to
  268.23), and on the duplicated plate what the original plate prints;
  on a plate given "Cool Plate" it heats the bed to 45 °C with
  `curr_bed_type = Cool Plate`, as this engine does; on a plate given "By
  Object" it reads the plate's own ("plate print by object, set from plate
  self") and refuses the plate for objects too close for it, which this
  engine prints layer by layer with its note.

- Settings of an object, a part and a height range (eighteenth pass).
  `crates/edge-3mf/src/own.rs`: ranges written as the reference lays them
  out and read back, a setting set in place, added after the metadata and
  taken away. `crates/edge-engine/tests/item_settings.rs`: on
  `twopart_groups.3mf` an object's `wall_loops`, a part's
  `sparse_infill_density` and two ranges (given out of order) saved and
  opened again as set, `layer_config_ranges.xml` to the byte, saved twice
  the same bytes, and all of it given back saves to the bytes of the
  untouched file; a bare STL's object given a setting keeps its name;
  overlapping ranges, a range ending where it starts, under the bed or not
  a number, and settings on a helper part refused. `src/api/settings/items/tests.rs`:
  the options each kind offers; an object, a part and a range each given
  their own through `scene_edit` (the global value untouched, the rules on
  the item's settings, out-of-range and wrong-kind refusals), saved as and
  opened in another session as left, the ten steps undone by name;
  `mcbrim_test.3mf` with plates 1 and 2 sliced, an object of plate 2 given
  5 walls: plate 1 keeps its slice. In the served page (1280 × 820 and
  900 × 560 dark, 1280 × 820 light) on the `halves` fixture: "Objects",
  the object selected, wall loops typed to 5 (marked, "Frequent 1" and
  "Strength 1" on the tabs, the list's mark, the dot on "Objects", the
  unsaved dot), "Global" showing 2 unmarked; the arrow (back to 2, "Change
  Option wall_loops" to undo) and the toolbar's undo (5 again); Part 1
  selected, its pages without layer height or supports, its infill typed
  to 60%; "Height range Modifier" from the object's menu (0 to 2 mm,
  "Layers" selected), its top typed to 3, "Add height range" (3 to 5),
  the first range selected, its layer height typed to 0.1; saved as,
  closed, opened again: the marks, the ranges and each value as left.
  The C++ slicer, re-exporting that file headless (`--export-3mf`), writes
  `layer_config_ranges.xml` as this app wrote it (but the last new line)
  and the object's `wall_loops` 5 and the part's `sparse_infill_density`
  60% in `model_settings.config`; slicing it (`--slice 1`), its project
  header still says `wall_loops = 2`, `sparse_infill_density = 15%`, but
  it prints the first 3 mm in 0.1 mm layers (64 layers, 50 before),
  3.7 times the inner wall (7.35 mm of filament a layer, 1.98 before: four
  inner walls) and more sparse infill (9.57 mm a layer, 5.37 before) where
  the 60% part is. The CLI's G-code and `edge save` are the starting
  commit's byte for byte for the three plates of `mcbrim_test.3mf`,
  `twopart_groups.3mf` and the `cube`, `tower`, `bridge`, `inset`,
  `halves` fixtures (`twotone` refused alike). With the engine's regions
  (merged since): `edge-parity` on that file, this engine and the C++
  slicer print the same inner walls above the range (7.315 mm of filament
  a layer each, at 4.45, 6.45 and 8.45 mm; 1.96 for the file without the
  object's 5 walls) and nearly the same sparse infill (9.563 here, 9.581
  there; 5.37 without the part's 60%); the C++ prints 64 layers, the first
  3 mm at the range's 0.1 mm, and this engine 50, noting "layer_height: set
  on height range 0-3 mm of \"Object_1\", not followed there; the plate's
  value is used". `src/api/settings/items/tests.rs` slices
  `twopart_groups.3mf` through `scene_edit` with the three set and finds
  more inner wall, more sparse infill and that note. In the served page:
  an object's wall loops 5 (no ring: followed), its layer height and
  supports with the engine's note; Part 1's infill 60%; "Add Modifier" ›
  "Cube", moved over Part 2, given 1 wall on its own pages; "Height Range
  Modifier", the range's layer height 0.1 with its note; sliced from the
  button: 50 layers, the inner walls a layer 4.28 mm (the modifier's one
  wall over half the object), "About this print" listing the range's
  layer height as not followed.

- What is set at layers (eleventh pass). `crates/edge-3mf`: the pressure
  advance pattern's file written back to the byte, and a pause added to
  another plate written in the reference's layout and read back.
  `crates/edge-engine/tests/save.rs`: a pause and a custom line set on
  `twopart_groups.3mf` are written at their layers, saved, opened again
  and sliced to the same G-code, and stay with their plate when one
  before it is deleted. `src/api/ticks/tests.rs`: each edit through the
  calls, the project unsaved and the plate's slice let go, the G-code
  exported with them, the menu's refusals, undo and redo leaving them,
  saved and opened in another session. In the served page on a 20 mm cube
  (U1, two filaments, the plate in filament 1): "Add Pause" at layer 10,
  "Add Custom G-code" at layer 20 (typed in the dialog, then "Edit Custom
  G-code"), "Change Filament" › "Filament 2" at layer 30, each sliced
  again at once; `;PAUSE_PRINT` and `M600` seen in the G-code window at
  layer 10 and in the exported file; "Delete Pause" from the tick's
  button; saved, closed, opened again with the custom line and the
  filament change. The C++ slicer given the saved file writes the pause,
  the custom lines and the change to filament 2 at the same layers as
  this engine.

- The filament list (thirteenth pass). `crates/edge-engine/tests/filaments.rs`:
  on `mcbrim_test.3mf` filament 3 deleted (every part, object and painted
  triangle renumbered as the reference's remap does, the lists and the
  colours without it, the flushing volumes 6 × 6), saved and opened again
  the same model and the same G-code on its three plates; filament 2
  merged into 6; a filament added, saved, opened again with eight; a bare
  STL given the lists of its filaments without settings of its own.
  `src/api/filaments/tests.rs`: each edit through the session, each a
  step taken back and made again, the G-code of a one-filament model the
  same bytes after adding a filament and taking it back; deleting and
  removing on a copy of `mcbrim_test.3mf`, saved, opened in another
  session, plate 1 sliced to the same G-code there; colours and "Apply
  All" saved and read back. The C++ slicer, headless, re-exporting each
  file saved in the page (`--export-3mf`): `filament_settings_id`,
  `filament_colour`, `flush_volumes_matrix`, `flush_volumes_vector` and
  the per-filament lists as left (two filaments on the U1 and on the
  Centauri Carbon; six after deleting filament 3 of the lettered project),
  and this engine slices the C++'s re-export of the deleted project to the
  same bytes as the file saved here, paint included.
  In the served page (1280 × 820 dark, 900 × 700 light): a two-part cube
  on the U1 given a second filament with "Add one filament" (teal, the
  palette's first), part 2 given filament 2 in the object list, its colour
  picked black in the picker and its preset "Generic PETG @U1 0.4
  nozzle"; sliced, Preview showed the prime tower and 50 filament
  changes; saved as, and the same on the Centauri Carbon; on the lettered
  project the row menu of filament 3, "Merge with" listing the six others,
  "Delete" taking it (six rows, plates' filaments renumbered), saved,
  undone from the toolbar (seven again, "Delete this filament" to redo);
  "Apply All" with PETG and undone. Screenshots in the pass's scratch
  folder.

### The sliced file

"Export plate sliced file..." and "Export all plate sliced file..."
(twentieth pass): the reference's `export_3mf` with
`SplitModel | WithGcode | SkipModel`, laid out by `edge_3mf::write_sliced`
from what `edge_engine::sliced_file` reads off the slice and its G-code.

| C++ | Where | Here |
| --- | --- | --- |
| The entries, in order: `[Content_Types].xml`; each plate's `plate_N.png` and `plate_N_small.png`, then each one's `plate_no_light_N.png`, then each one's `top_N.png` and `pick_N.png`; `plate_N.json`; `3D/3dmodel.model` (no objects, `<build/>`); the files that go by an object's place (layer heights, ranges, brim ears, cut information) and custom G-code; `project_settings.config` and the embedded presets; each `plate_N.gcode.md5`, each `plate_N.gcode`; `Metadata/_rels/model_settings.config.rels`; `model_settings.config` (the plates only, each with `gcode_file`, its pictures and `pattern_bbox_file`); `slice_info.config`; `filament_sequence.json`; `_rels/.rels` (the plate exported's picture, or plate 1's) | bbs_3mf.cpp `_save_model_to_file` l.7344 | **added**, the same names in the same order. Checked against the reference's own export of the same plates (the command line's `--slice N --min-save --export-3mf`, which is the GUI's strategy): `mcbrim_test.3mf` plate 2 and all plates, `twopart_groups.3mf`. Every entry name matches; the reference reads our file back (`--info --debug 5`) logging the same files, plates and pictures as for its own, and ends as for its own ("The supplied file couldn't be read because it's empty": `--info` takes no model-less file) |
| The pictures: 512 × 512, nothing behind the objects; lit from the default view, unlit, from above, and from above with each copy in the colour of its `identify_id` (red the low byte); the small one a quarter | Plater.cpp `export_3mf`, `generate_thumbnail` | **added**: drawn by the page's 3D view (`stage.platePictures`), each plate's printable copies, the printed parts only; the camera is the reference's (the plate's bed fitted, orthographic): the pick picture of `mcbrim_test.3mf` plate 2 has the same colours on the same number of pixels as the reference's (3,057, 3,055, 3,041, 3,036 and the background's 249,955). **differs**: the small picture is the large one scaled by the browser, not the reference's box average |
| `plate_N.json`: each object's first-layer box (its brim's when it has one) and area, the tower's box, the filaments used, the first filament, bed type, first layer time | Plater.cpp `generate_first_layer_bbox` l.20052 | **added**: each printable copy cut through the middle of the first layer (`Sliced::first_layer_objects`), boxed by its brim loops to their outer edge; `mcbrim_test` plate 2's boxes within 0.03 mm of the reference's, areas within 0.02 mm². **differs**: an object is given by its copy's `identify_id` (the reference names its runtime object id, which matches nothing else in the file); the tower's area is 0 (the reference copies the last object's, below) |
| `slice_info.config`: per plate the extruder kinds, nozzle sizes, time, weight, first layer time, support, the filament map, each printable copy (`identify_id`, name), each filament used (tray id, type, colour, metres, grams, nozzle, used for objects / supports), the nozzles | bbs_3mf.cpp `_add_slice_info_config_file_to_archive` l.10141, PartPlate.cpp `store_to_3mf_structure` | **added**: from the settings, the G-code's notes (filament used, first layer time, support on the tower) and its moves (what each filament laid). On a printer of several toolheads alike (U1) each filament from toolhead i, round again (`identity_filament_map`). On a printer whose filaments are grouped onto nozzles (H2C, H3C, P3C, H2D, H2D Pro, X2D, P2S, H2S) each filament's `group_id`, size and kind are those of the nozzle it is grouped onto (`Sliced::printed_nozzles`), `<nozzle>` lists those printed from, `filament_maps` has the extruders the slice settled on, and `filament_sequence.json` has the nozzles' numbers; on any other the kind is the one set for its extruder. Compared with the reference's own files of 69 plates of nine printers (one to four filaments, Standard and High Flow, racks of two sizes and kinds, by layer and by object). **differs**: `optimal_assignment` is left empty; on a printer of one extruder the reference writes the first filament twice in the order, here once; an H2D, H2D Pro or H2C plate printed by object has its real extruders in `filament_maps`, where the reference has 1 for all against its own `group_id`; on toolheads alike with nozzles of different kinds each filament has its own toolhead's kind, the reference the first's. `printer_model_id` the printer model's `model_id` from its vendor's files, found by the preset's `printer_model` in any vendor as `Preset::get_printer_type` does ("N1" for the A1 mini, "SM_U1" for the U1; device pass: it was empty); `weight` the G-code's total, else (a Bambu printer's G-code writes none) the filaments' grams added up, as `PrintStatistics::total_weight` is (device pass: it was empty for a Bambu printer); each filament's `tray_info_idx` from `filament_ids`, which presets chosen here now fill from each filament preset's `filament_id` as `full_fff_config` does ("GFA00" for Bambu PLA Basic; device pass: it was empty). **differs**: `label_object_enabled` false: objects are not labelled in the G-code (the reference writes `M624`/`M625` around each object on a Bambu printer, which lets the printer skip one); compared with the reference's own sliced file of an H2C (`tests/h2c_mixedslice.gcode.3mf`) and its G-code of an A1 mini project; the reference's CLI `--export-3mf` ended in a crash on this Mac (its build is a21acf2e87, not the pinned 156e9591fe), so no A1 mini sliced file of the reference's was compared whole |
| `filament_sequence.json`: every plate, the filaments in the order taken up, the nozzle of each (0 where none are grouped) | `_add_filament_sequence_file_to_archive` | **added**: `mcbrim_test` plate 2's 51 filaments, in the reference's order |
| The settings: `full_config_secure` with `print_compatible_printers` filled | Plater.cpp `export_3mf` | **differs**: the settings "Save Project" writes (section "The settings"), which the reference reads back the same |

### The Bambu form

"Export Bambu 3MF" (Plater.cpp `export_bambu_3mf`, bbs_3mf.cpp `bambu_compat`): the project written as
"Save Project" writes it (`edge_3mf::write_bambu`, `Model::save_bambu`), these changed:

| C++ | Where | Here |
| --- | --- | --- |
| `Application` "BambuStudio-02.08.00.00" (the Bambu Studio line the table was made from, patch 0), the same version in `project_settings.config`, the presets inside and `slice_info.config`'s `X-BBL-Client-Version` | `export_version`, `application_tag` | **added**, from the table's version |
| Keys Bambu Studio does not keep left out: the generated table of 605 keys (type, nullable, variant class, enum values), the keys Bambu's own `handle_legacy` drops not listed | BambuKnownKeys.cpp | **added**: the table as data (`crates/edge-config/src/bambu/known.rs`, written by `tools/make_bambu_keys.py`, `--check` in the pin-bump rule); a twopart_groups U1 project loses 193 keys |
| The 21 renamed keys and their value conversions (`only_one_wall_top` → `top_one_wall_type` "all top"/"not apply", `reduce_infill_retraction` → "Enabled"/"Disabled", `wipe_tower_wall_type` → `prime_tower_rib_wall`, a negative `ironing_angle` left out, `filament_colour_mode` 0/1 swapped, `filament_multi_colors` "\|" → " ", …); both spellings there: Bambu's name wins | BambuKeyAliases.cpp `make_aliases`, BambuExport.cpp l.650 | **added**, names from the generator, conversions ported by the reference's function names |
| Enum values: the 86 generated rows and the 15 spellings (`rectilinear` → `zig-zag`, `lateral-lattice` → `2dlattice`, `organic` → `tree_organic`, `ensure_*` → `disabled/partial/enabled`, `left/right/aligned_front` → `aligned`); a value Bambu has not leaves the key out | `translate_enum` | **added** |
| Types: a list to its first entry (said when they differed), a value to a list, rounding to whole numbers, "mm or %" resolved against `ratio_over` (37 options, + `seam_gap` of the nozzle), mm to Bambu's "%" (`seam_gap`, `wipe_speed`), "true"/"false" to 1/0, "nil" only where Bambu takes it | `fit_type` | **added**; numbers as `%.10g` |
| The per-extruder-variant layout: printer variants from `extruder_type` + `nozzle_volume_type` when ours does not cover every extruder ("Hybrid" as "Standard"), print layout, one filament slot per (filament, distinct variant) with `filament_self_index` the filament, (normal, silent) pairs, per extruder, the packed flow-variant filament options, `process_flow_support` onto "High Flow" variants | `convert_project`, `fit_layout`, `source_slot` | **added** |
| Paint penetration 0 written as the shell's depth (an object with its own shells gets its own); `enable_tower_interface_features` from the three tower interface options; `ooze_prevention` left out with a prime tower; `flush_volumes_matrix` repeated per extruder; `extruder_type`, `nozzle_volume_type`, `flush_multiplier` one per extruder; `extruder_nozzle_stats` left out when empty; `different_settings_to_system` in Bambu's names; `print_compatible_printers` present (empty list) | BambuExport.cpp | **added**. **not ported**: the folding of nozzle volume types newer than "TPU High Flow" for the legacy `extruder_nozzle_stats` (this app never fills it), the multi-diameter keys (`multi_nozzle_diameter_mode`, `filament_diameter_map`: no multi-diameter printing here) |
| The presets inside the project converted (process as Print, filament as one filament, printer as Printer) | bbs_3mf.cpp l.9288 | **added**. **differs**: a preset here holds what differs from its parent (as the reference writes a project's own presets), the reference converts the preset's whole config; a preset that could not be read is left out |
| Objects', parts' (a Precise Seam part's under its prefix) and height ranges' own settings converted; a plate's bed type Bambu has not left out | bbs_3mf.cpp l.9019, 9416, 9524, 9590 | **added** |
| Left out: height patterns, showcase, CAD bodies, airbrush fields, texture displacement, Layerling design, pricing, a plate's print history and dual-nozzle confirmation | bbs_3mf.cpp `!m_bambu_compat` | **added** (by entry and key; the texture layers' paint goes with them) |
| The report: dropped, renamed, converted, notes; "Exported for Bambu Studio: N ..." | `Report`, Plater.cpp l.25721 | **added** |

Checked: unit tests key by key (edge-config `bambu::tests`, 15), the writer's form (edge-3mf
`bambu::tests`, 3: tag, version, settings, object/part/range/plate, presets, own entries left out, the
own form unchanged), the session (desktop `export::bambu_tests`, 2; `export::connect_tests`, 4;
`outside::tests`, 10). In the browser (`--serve`, 1280 × 820, dark): "Export Bambu 3MF" on
twopart_groups.3mf (U1, own settings) said "Exported for Bambu Studio: 193 settings not supported by
Bambu Studio were left out."; on the A1 mini's presets, sliced, "Send plate to Bambu Connect" shown and
on, and its box gave the file and the URL. Not checked: Bambu Studio opening the file (no Bambu Studio is
run from here), Bambu Connect taking the URL, the window's `hand_off` (not clicked).

### Not yet

- The project's own cover picture when it is saved (pictures are drawn
  for the sliced file only).

### Errors found in the C++

- PartPlate.cpp l.6297–6302: a sliced plate's filaments are given their
  toolhead by `identity_filament_map(config, slice_filaments_info.size())`,
  a map as long as the number of filaments *used*, indexed by the
  filament's number. On a U1 printing filaments 2 to 7 of 7, filament 7
  (index 6, past the six-long map) is reported on toolhead 0
  (`group_id="0"`) while `filament_maps` and the G-code put it on
  toolhead 3; measured on `mcbrim_test.3mf` plate 2. The map should be
  as long as all the filaments. Here it is (`group_id="2"`), as in the
  reference since aceRage/EdgeSlicer#1015 (`identity_filament_group`).
- Plater.cpp l.20101–20112: the wipe tower's entry in `plate_N.json`
  reuses the last object's `BBoxData`, so it carries that object's area
  (827.02 mm² on `mcbrim_test` plate 2) and layer height. Here its area is 0,
  as in the reference since aceRage/EdgeSlicer#1015
  (`wipe_tower_first_layer_bbox_data`).
- `bbs_3mf.cpp` l.8035: for a whole-project export the small cover's
  relationship is written without the line's leading space (cosmetic;
  written with it here, and there since aceRage/EdgeSlicer#975).
- `bbs_3mf.cpp` l.7954: the small thumbnail is checked with
  `if (png_data != nullptr)`, the large one's pointer (freed at l.7912),
  where `small_png_data` is meant; a small picture that failed to encode is
  then written from a null pointer. Fixed since aceRage/EdgeSlicer#975.
- `bbs_3mf.cpp` l.7945: the small thumbnail's pixel index is
  `i / sw * W + j / sh` with `i` stepping by `sh` and `j` by `sw`: rows and
  columns swapped. Harmless while the picture is square (512 to 128), wrong
  for any other. Fixed since aceRage/EdgeSlicer#975.
- `bbs_3mf.cpp` l.8302: an object's file is named `3D/Objects/<name>_<id>.model`
  from its name as it is, so a `/` in a name makes a folder of it (and `..`
  climbs one). Fixed since aceRage/EdgeSlicer#975 (`object_file_name`).
- `bbs_3mf.cpp` l.9463 with l.6048–6052 and l.6151–6152: a part's
  `matrix` is written as `volume->get_matrix() * source.transform`, and
  read back into `source.transform` while the component's transform
  places the volume; so every save and open multiplies the part's
  placement into its `matrix` once more (a part at Z 11 is written at 22
  the next time). Only "Reload from disk" reads it (here it does not:
  `reloaded.rs`). Found by reading; here
  a moved part's `matrix` is where it stands, as in the reference since
  aceRage/EdgeSlicer#976.
- `bbs_3mf.cpp` l.9274–9276: `_add_project_embedded_presets_to_archive`
  builds a header line into `out` that is never used. Taken out since
  aceRage/EdgeSlicer#975.
- `bbs_3mf.cpp` l.8039: the cover's `rel-5` line is written without the
  space the others have (wording only). Fixed since aceRage/EdgeSlicer#975.
- `Model::plates_custom_gcodes` is keyed by a plate's index and nothing
  renumbers it when a plate is deleted (`PartPlateList::delete_plate`;
  the only writers are Plater.cpp l.13536, l.22649 and the importer):
  deleting plate 1 leaves plate 2's pauses keyed to index 1, so they are
  now plate 1's no longer and land on the plate that took index 1 next.
  Here they go with their plate.
- ToolOrdering.cpp l.2294–2297 (`assign_custom_gcodes`): every
  `ToolChange` item is passed over by the loop that finds a layer's item,
  so `tool_changes_as_color_changes` (l.2285, used l.2319) is never acted on: a
  filament change on a printer of one filament does nothing, and says
  nothing. Here the same is done and said in a note.
- GCode.cpp l.6900–6928: what a colour change (`M600`, `color_change_gcode`)
  writes is behind `#if 0`, so a colour change read from a project is
  written as an empty `;CUSTOM_GCODE` block. Here nothing is written, with
  a note; the empty block is not copied (aceRage/EdgeSlicer#979).
- PresetBundle.cpp l.6364–6388 (`update_multi_material_filament_presets`):
  when a filament is deleted the flushing matrix keeps its first n − 1
  rows and columns and the vector drops its last pair, whichever filament
  went, so deleting filament 2 of 3 leaves filament 3 with filament 2's
  volumes (to it and from it). A person sees the wrong numbers in
  "Flushing volumes" and, on a printer that purges, the wrong purge.
  Fixed since aceRage/EdgeSlicer#983.
- Plater.cpp l.28187–28198 (`on_filaments_delete`, "update customize
  gcode"): merging a filament, only the first filament change to it (the
  element `std::remove_if` leaves at its new end) is given the target, the
  others stay in the unspecified tail it leaves, and the loop after numbers
  that first one down once more (the target's number is already the one
  after the deletion), so a "Change Filament" at a layer to a merged
  filament goes to the filament after the one meant, and others may be
  lost or doubled. Fixed since aceRage/EdgeSlicer#983.
- Plater.cpp l.13876 (`get_next_color_for_filament`): the colour counter is
  a function `static`, so the colour a new filament gets depends on how
  many were added before in the whole run, in any project (followed here,
  as it is harmless).
- PartPlate.cpp l.3771–3779: `need_update_data` is set for every plate
  that has later layers' orders, whether or not one names the filament
  deleted, so each is written back (harmless).
- GCode.cpp l.2689–2697: the custom G-code set at layers is not checked
  for reserved tags (`validate_custom_gcode`), though the reference's
  G-code viewer and estimator read its own tags back from the file.

## 16. Wording and languages

The C++ application never shows a string as its source writes it: every
`_L("…")` and `L("…")` (and the labels, tooltips, units and list labels of
`PrintConfig.cpp`, the pages and groups of `Tab.cpp`) is a message id that
gettext looks up in the catalog of the language chosen, English included.
The `en` catalog words 520 of its 4,466 strings otherwise than the source
("Advance" reads "Advanced", "Lay on face" "Lay on Face", "Top Solid
Layers" "Top solid layers"). This app copied the message ids and showed
them raw, so its English was wrong in those places and no other language
was offered. Now it shows them as the C++ does.

### Where the words come from

| C++ | Where | Here |
| --- | --- | --- |
| The catalogs: `localization/i18n/<language>/Snapmaker_Orca_<language>.po`, made into `resources/i18n/<language>/EdgeSlicer.mo` by `msgfmt --check-format` at build time; 20 languages (ca cs de en es fr hu it ja ko lt nl pl pt_BR ru sv tr uk zh_CN zh_TW), about 4,500 to 5,100 entries each | CMakeLists.txt `gettext_po_to_mo` | **added**: `tools/make_translations.py` reads every `.po` (multi-line strings, escapes, `msgctxt`, plurals with the header's `Plural-Forms`; fuzzy and obsolete entries left out, as gettext leaves them) and writes `src/api/i18n/<language>.json`: JSON, an entry to a line, of the entries gettext would use and that say something other than their message id; the plural rule worked out once for n = 0 to 199 (a digit each, `100 + n % 100` past that, which the tool checks holds for every rule here), so neither side evaluates C. 20 tables, 8.0 MiB in all: `en` 77 KiB (522 entries), the others 219 KiB (ja, 2,536) to 667 KiB (ru, 4,222). Built into the binary like the settings pages; one language is read (`serde_json`, a few milliseconds) the first time it is asked for. Run the tool again at a pin bump; `--check` fails when a table is not what the catalogs give, `--report` lists what was left out as broken |
| `wxTranslations` with the catalog of the language; the message id when the catalog has none; English loads `en` (wxWidgets takes the message ids to be US English, and English here is `en_GB`) | GUI_App.cpp `load_language` l.8279–8492 | **added**: `src/api/i18n.rs` (`tr`, `trc` with a context, `trn` with a plural, `fill` for the placeholders `%1%`, `%1$d`, `%s`, `%d`, `%.2f`) and `ui/i18n.js` (`t`, `tc`, `tn`, `fmt`), the same behaviour on both sides |
| The language of what the application composes: gettext's, one for the process | | **added**: the session's. `Session::call` runs each call in it, so an error or a notice a call composes is in the page's language; a slice's thread and an upload take the language of the call that started them; anything else (a test, the CLI, the engine) is English as the C++ shows it, the `en` catalog over the message ids. The engine crates have no translations: their notes and errors are in English, as they were |
| Right-to-left languages are refused ("…which is not supported") | GUI_App.cpp l.8389 | none of the 20 is one; nothing to do |
| Slovak is given the Czech catalog | GUI_App.cpp l.8407 | **not yet**: no Slovak system language is matched to Czech |

### Choosing the language, and keeping it

| C++ | Where | Here |
| --- | --- | --- |
| At the first run (no `language` in `app_config`): the system's language (`wxLocale::GetSystemLanguage`, on Windows the user's locale), kept at once as `language`; a language with no catalog shows the bare message ids | GUI_App.cpp l.8285–8340 | **added**: the page sends the system's preferred languages (`navigator.languages`, which the window's web view takes from the system; the session falls back on `LC_ALL`, `LC_MESSAGES`, `LANG`), and the first of them is taken where the reference has a catalog for it (`de-AT` finds German, `zh-Hant`, `zh-TW`, `zh-HK` Traditional Chinese, `pt-BR` Portuguese; `pt-PT` none, as in the reference), and kept. **differs**: a system language with no catalog is English, and nothing is kept, so a catalog that comes later is found; the reference keeps `fi_FI` and shows message ids, not even the English catalog's words |
| Preferences > General > "Language": English and the languages with a catalog, sorted by their English names, shown by the names Preferences gives them ("Deutsch", "Français", "日本語", "中文(简体)", "中文(繁体)", "Português (Brasil)", "Czech", "Turkish", "Ukrainian", "Catalan" …) | Preferences.cpp l.164–242, l.1925–1966 | **added**: Preferences (the menu bar's, section 17: the application menu on a Mac [Cmd+,], File on Windows and Linux [Ctrl+P]), "General", "Language": a list of the same 20 names in the same order, the one in force chosen; OK keeps another. Until the fifteenth pass it was at the end of the project strip's menu, the app having no Preferences then |
| A change asks about an unsaved project, then "Switching the language requires application restart.\n\nDo you want to continue?" ("Language selection"), keeps the language and rebuilds the whole window | Preferences.cpp l.274–310 | **differs**: the language is kept (`language_set`) and the page loads itself again in it at once; the projects stay open in the session as they are, so nothing is asked and nothing is lost |
| `language` kept in `app_config` (`EdgeSlicer.conf`) | Preferences.cpp l.304 | **added**: `app.language` in `settings.json` (section 8), the same canonical name ("de_DE"); found again at the next start |

### What goes through the catalogs

- **The settings pages**: `settings_pages.json` keeps the message ids (one
  file for every language); the page puts an option's label, full label,
  tooltip and list labels, a group's title and a line's label and tooltip
  in the language as it loads the pages, and a page's title, an
  extruder's "Extruder %d" and a unit when it shows them. Of the pages'
  1,607 distinct texts, 1,082 are message ids of the catalog; the rest are
  numbers, material names and options newer than the catalog, shown as
  they are. The search searches the words as shown.
- **The page**: every string of `ui/*.js` that is the C++'s goes through
  `t()` as its message id (255 distinct literals; 222 message ids of
  `Snapmaker_Orca.pot`, 33 of the C++'s newer words); what the session
  hands over that the C++ names (the line types, view types, undo steps,
  bed types, host types, the upload queue's states, the option rules'
  line labels) is put through `t()` where it is shown. A tooltip with its
  keys ("Undo [Ctrl+Z]") is the message id and the keys, as the C++ builds
  it; a menu entry with its keys ("Delete  Del") likewise.
- **The static page** (`index.html`): `i18n.js` puts every text, title,
  label and placeholder that is a message id in the language before
  anything else of the page runs (128 distinct; 72 message ids, 20 newer
  words, 36 the app's own).
- **The session** (`src/`): what a call composes in the C++'s words goes
  through `tr()` (23 distinct literals: 12 message ids, 11 newer words):
  the bed types notice, "An object is laid over the boundary of plate…",
  "Enter Custom G-code used on current layer:", "Please input layer value
  (>= 2).", the settings' "Value %s is out of range. The valid range is
  from %d to %d.", "Value is out of range.", "Invalid numeric.", "%s can't
  be a percentage" (each after the option's label, in the language), and
  the printers' connections' messages (PrintHost.cpp, OctoPrint.cpp,
  MoonRaker.cpp, ElegooLink.cpp: "Connection timed out…", "Could not
  connect to OctoPrint", "Error uploading to print host", "Error code:
  %d"…), composed as the C++ composes them ("%s: %s\n\n%s").

The search fields of the settings pages are the one place where English
and the other languages are worded apart, by the owner's choice: English
reads this app's own "Search for setting", every other language the
catalog's words for the reference's "Search in preset" (or "Search for
setting" where its catalog has none). The session picks them
(`i18n::search_words`, through `tr()`) and hands them to the page with the
language (`search`), and `i18n.js` puts them on every field marked
`data-search-words`.

`src/api/i18n/wording.txt` lists what is shown and is not a message id:

- **newer** (62): the C++'s own `_L` words that are newer than its
  catalog (the project strip, the printer's storage page, the filament
  list's head, the object manipulation panel, the connection messages):
  they go through the layer like any message id, and read in English in
  every language until a pin bump brings catalogs that have them.
- **own** (139): this app's own words, with no counterpart in the C++ (41
  on the static page, 98 in the scripts): the browser's path prompts,
  "About this print", the notes on what the engine follows, the printer's
  page in Device, Printer Selection's column tips, the connection notes.
  They are shown in English in every language.

The session's own sentences (the errors of a call given what it should
not be, "there is no project 3", the notes of a slice, the connection
notes "The printer asks for a login…") are English too and are not
listed one by one. Words the C++ shows without translating them
("ElegooLink not detected", "Could not parse server response", "Instance
%d", a `_devL` string) are left as they are.

The eighteenth pass's words (settings of an object, a part and a height
range): the switch's "Global" / "Objects", "Frequent" (a page title, put
in the language as the others are), "Layers", "Range", "mm", "Height
range Modifier", "Edit Process Settings", "Add height range", "Remove
height range", "Invalid numeric.", "Object", "Part", "Modifier", "Click
to reset current value and attach to the global value." and "Click the
icon to reset all settings of the object" go through `t()` as message
ids, and the height's "Invalid numeric." through `tr()`; an item's pages
are the global pages' data, already in the language. A range's row is
built of pieces as the reference builds it (ObjectDataViewModel.cpp
l.161: `_(L("Range")) + " %.2f-%.2f " + "(" + _("mm") + ")"`), so it
reads as the C++'s does in every language (German: "Reichweite
0.00-3.00 (mm)", the catalog's word). The undo steps' names are message
ids put in the language where the page shows them; "Change Option %s"
stays English, as the C++ composes it with `boost::format`. This pass's
own words (the hints, the "not read by the engine set on" of an option the engine gives no note of, the session's refusals
of heights and keys) are listed under `[own]`. The engine's refusals in
`edge-engine` (`item_settings.rs`) are English, as the engine's are, and
the session checks first in its own listed words.

`every_word_shown_is_a_message_id_or_listed` (`src/api/i18n/tests.rs`)
reads every `t()`, `tc()`, `tn()` of the scripts, every `tr()` of the
session and every word of the static page, and fails on one that is
neither a message id of the template nor listed; and on a listed entry
that is a message id now, or shown nowhere any more. A form typed as the
English reads (the `en` catalog's "Layer height (mm)" for "Layer Height
(mm)") fails it, since other languages would not find it: the audit put
back four ("Layer Height (mm)", "Line Width (mm)" in the 2D and 3D
legends, "Fan Speed (%)", "Total Estimation") and the search's placeholder
("Search in preset").

### English, as the C++ shows it

With the `en` catalog, 168 strings this app shows read otherwise than
they did, as the C++ reads them; among the labels and menus: "Advance" →
"Advanced", "Lay on face" → "Lay on Face", "Add part" → "Add Part", "Add
negative part" → "Add Negative Part", "Add modifier" → "Add Modifier",
"Add support blocker" / "enforcer" → "Add Support Blocker" / "Enforcer",
"Along X axis" → "Along X Axis" (and Y, Z), "Change type" → "Change Type",
"To objects" / "To parts" → "To Objects" / "To Parts", "Object
Operations" → "Object operations" (and Volume, Group), "Jump to Layer" →
"Jump to layer", "Slice ok." → "Slice complete", "Select all" → "Select
All", "arrange current plate" → "Arrange current plate", "Initial layer
height" → "First layer height" (and the other "Initial layer" options),
"Support filament" → "Filament for Supports", "Detect thin wall" →
"Detect thin walls",
"De-retraction Speed" → "Deretraction speed", "Bed exclude area" →
"Excluded bed area", "%s can't be a percentage" → "%s can’t be a
percentage"; the rest are the options' tooltips and labels of the
settings pages.

The settings' messages also changed in English on their own account:
"Invalid numeric. It is a whole number." is "Invalid numeric." as
Field.cpp has it; a value out of a one-sided range reads "Value is out of
range. (≥ 0)" where it read "Value -1 is out of range. It cannot be less
than 0." (the C++'s words, the limit after them); "Could not connect to
Moonraker: …" is followed by the reference's note "Note: Moonraker version
at least 1.1.0 is required.".

### Fonts and layout

The page uses the system's fonts (`--font-ui`: `system-ui`,
`-apple-system`, "Segoe UI"), and sets `lang` on the page to the language
chosen, so that the system picks the right CJK face: on a Mac PingFang SC
or TC for Chinese and Hiragino Sans for Japanese; on Windows "Segoe UI"
should fall back on Microsoft YaHei, JhengHei and Yu Gothic (not seen).
Chinese and Japanese were checked to render in Chromium (`--serve`) on
the Mac; the window (WebKit) was not looked at in them.
German, French, Japanese and Simplified Chinese were checked at 1280 × 820
and 900 × 560, dark and light, in the sidebar, every process page, the
filament's and the printer's pages, the object menu, the strip's menu,
"Plate Settings", "Physical Printer" and "Send G-code to printer host":
nothing runs out of its box or past the window. Two things were cut
badly and are fixed: a list's closed face in an option row (now up to 58 %
of the row, 210 px, the label wrapping beside it: "Obere und untere
Oberflächen", "Surfaces supérieure et inférieure"), and "Plate
Settings"' lists ("Identique à la séquence d'impression globale"; the
dialog 640 px, its controls 310 px). What is still cut with an ellipsis
is so by design and whole in its tooltip (a preset's name, a long list
value in the narrowest sidebar). A tab row that does not fit scrolls, as
it did.

### Not yet

- The reference's web pages (Printer Selection, the guide) translate
  themselves from `resources/web/data/text.js`, tables of their own for
  13 languages, not the catalogs. Printer Selection here is in English in
  every language but for its buttons; "At least one printer must be
  selected." is that table's `t37`.
- `tc()` (a message id with a context) is not called yet: no string the
  page shows has a context in the C++; it is there and tested.
- The native file dialogs' titles and filters (`main.rs` `pick`: "Save
  file as:", "3MF files") are in English: `pick` is Tauri's command, not
  the session's, and is not given the language yet. They are message
  ids and can follow.
- The developer's own diagnostics (the page's console, WebGL errors) and
  the session's own sentences stay English.
- Slovak to Czech (above).

### Errors found in the catalogs

- `nl/Snapmaker_Orca_nl.po` l.2121, 2127, 2136, 2311, 2320, 5763, 5773,
  8345 and `sv/Snapmaker_Orca_sv.po` l.2091, 2097, 2106, 2278, 2285, 5704,
  5710, 8206: plural entries whose forms are the singular and the plural
  run together with "@" between them ("%1$d fouten hersteld@%1$d fouten
  hersteld"), so each form holds the placeholder twice or ends in "@";
  the C++ would show "@" in the message, or format it with one value for
  two placeholders. Left out here (the message id is shown).
- `de/Snapmaker_Orca_de.po` l.2449: "Plate" is translated "Aktuelle Platte
  drucken" ("Print current plate"), the translation of another string;
  every "Plate 2" of the German C++ reads "Aktuelle Platte drucken 2".
  Left out here (`WRONG` in the tool). Its "Print" is "aktuelle Platte
  drucken" too, which reads oddly on a menu entry but is not plainly
  another string's; kept.
- `de/Snapmaker_Orca_de.po` l.4815 and the entry for "Export plate sliced
  file": "Exportiere alle Platten als STL Dateien" and "Exportiere aktuelle
  Platte als STL Datei", files of STL where the sliced file is a 3MF of
  G-code. Left out here (`WRONG` in the tool), so German reads the message
  ids (twentieth pass).
- `de/Snapmaker_Orca_de.po` l.1705: "Language" is "Spache" (for
  "Sprache"), so the German C++ titles its Preferences' list so, and so
  does the strip's menu here. A misspelling, not another string's
  translation: kept, for the catalog to be mended where it is.
- `Snapmaker_Orca.pot` l.16281: the `msgstr` of "EdgeSlicer integrates
  some features from the 3D printing open-source community…" is a string
  that is never closed (`msgstr "`), which gettext's own tools refuse.
  Only the template; the catalogs do not have the entry.
- No entry of any catalog has placeholders that differ from its message
  id's but for the plurals above (`--report`).


## 17. The menu bar

Read from `MainFrame.cpp` (`init_menubar_as_editor` l.3385–4345,
`generate_help_menu` l.3104, `add_common_view_menu_items` l.3233, the
`can_*` rules l.2142–2355, `open_recent_project` l.5169),
`KBShortcutsDialog.cpp` and `GUI_Factories.cpp`. `init_menubar_as_gcodeviewer`
(the G-code viewer's own menus) is not this app's.

### How it is made

The menus are described once, in the session (`src/api/menu.rs`): each
entry's id, its message id as the C++ source writes it (with its `&`
marks; shown without them, "&&" as "&", as wxWidgets shows them, with
"..." where the reference adds `dots`), its key, when it can be used (the
reference's `can_*`, from the session's state and the page's), whether it
is ticked, its help text (the tooltip), and for an entry that is not built
what it waits for. `menu` answers it in the session's language. In the
app's window `main.rs` makes the system's menu bar of that answer
(`src/menubar.rs`, Tauri's menu API: at the top of the screen on macOS, in
the window elsewhere), made again when its make-up changes (another
language, the recent or the open projects) and otherwise only set where an
entry changed; an entry chosen sends its id to the page (the event
`menu`). In a browser (`--serve`) the page draws the same answer as a bar
of its own (`ui/menu.js`, `ui/menu.css`). Either way the page does what
the id stands for (`Menu.run`). The page asks for the menu again whenever
what decides it may have changed, at most every half second.

The keys: section 6. Cut, Copy and Paste in the window's Edit menu are the
system's own entries, so a text field keeps them (the page reads the
clipboard's events they send for objects); on macOS the application
menu's Services, Hide, Hide Others and Show All, and Minimize and Zoom,
are the system's too.

The menus follow the reference's per system: macOS has the application
menu (About, Preferences [Cmd+,], Themes, Costs, Quit) and the Window
menu; Windows and Linux have Preferences [Ctrl+P], Themes and Costs (the
reference's title-bar menu, beside File) in File before Quit [Ctrl+Q], and
"About" in Help. "Delete selected" [Del] is Windows' and Linux's only, as
in the reference (`#if 0` on macOS).

### Every entry

"wired" is an entry that does what the reference's does, with what the
app had; "built" is one built in this pass; "off" is shown, never usable,
its tooltip "not yet: …" saying what it waits for.

| Menu | Entry (message id) | Key | Here |
| --- | --- | --- | --- |
| EdgeSlicerRS (macOS) | "&About %s" | | built: "About EdgeSlicerRS", a box with the app's name, what it follows and its licence |
| | "Preferences" | Cmd+, | built: "Preferences", its General and Extras pages as far as they mean something here (section 18) |
| | "Themes..." | | off: the app follows the system's dark or light |
| | "Costs..." | | "Costs" (CostsDialog.cpp; `ui/costs-window.js`, `src/api/costs/`): "Filaments", "Machines" and "Project". Your price of a filament whatever printer its presets are for, or of one preset; your rate of a printer model, of one preset, or for every printer without one; fees and a markup, your usual ones and the project's own. Kept in `cost/filament_overrides.json` of this app's data folder, in the reference's format; the project's own are in its file (`edgeslicer_pricing`) and in no sliced file or Bambu 3MF. **differs**: an amount is typed in its row, where the reference has "Set price..." and "Clear" under the table; "Set my price..." and "Set my rate..." under a preset's own have both scopes at once; entries of an unknown scope are kept |
| | "Quit" | Cmd+Q | wired: asks about unsaved projects as closing the window does (section 5), then closes it; off in a browser |
| File | "New Window" (macOS) | | off: the app has one window |
| | "New Project" | Ctrl+N | wired (`project_new`); off while the project slices |
| | "Open Project..." | Ctrl+O | wired (`project_open`); off while slicing |
| | "Recent projects" ▸ | | built (section 2, "Files"); off with none, or while slicing |
| | "Start page" | | **differs**: goes to the Home tab (the C++ shows Snapmaker's own page, from the network) |
| | "Save Project" | Ctrl+S | wired (`project_save`); on when the project has unsaved changes and does not slice (`can_save`) |
| | "Save Project as..." | Ctrl+Shift+S | wired |
| | Import ▸ "Import 3MF/STL/STEP/SVG/OBJ/AMF/GLB..." | Ctrl+I | wired to "Add" (section 13), Prepare, not while slicing; reads 3MF, STL, OBJ, STEP, GLB/glTF, AMF and SVG |
| | Import ▸ "Import Zip Archive..." | | **added**: a list of what the archive holds, its files ticked there, and those opened as dropped files are, here and for a ZIP dropped on the window. What was taken out is kept 30 days in the app's folder, or as Preferences has it, so a project out of an archive is saved elsewhere. **differs**: an OBJ brings the materials and pictures in its folder and below, where the reference reads which it names; one file alone is ticked, not opened unasked |
| | Import ▸ "Import Configs..." | | wired (sixteenth pass): the page's `presetImport()` picks a file (`.json`, `.zip`, `.orca_printer`, `.orca_filament`, the reference's filter and "Select profile to load:"), calls `preset_import`, asks the reference's questions it answers with ("Untrusted settings in file": "Remove (recommended)" / "Keep"; "Overwrite config": "Yes to All" / "No to All") and shows "Import result" (section 8, "User presets"). **differs**: no "Yes" / "No" for each preset, the session asking once for all |
| | Import ▸ "Import Config from G-code..." | | **added**: the settings a file was sliced with become the project's own, its objects stay where they stand, and what a file from elsewhere may not set is left out, which is said. **differs**: it is a step that can be taken back, and scripts are never kept, where the reference asks |
| | Export ▸ "Export all objects as one STL..." | | built (section 2, "Files"); on with objects |
| | Export ▸ "Export all objects as STLs..." | | built; on with objects |
| | Export ▸ "Export as STEP..." | | **added** (section 2, "Files"); on with objects; the objects selected in Prepare, else the plate shown |
| | Export ▸ "Export Generic 3MF..." | | built (twentieth pass, section 2, "Files"); on with objects |
| | Export ▸ "Export Bambu 3MF..." | | built: the project in the form Bambu Studio reads as its own (section 15, "The Bambu form"); on with objects (`can_export_model`); the save dialog as "Save Project as..."; then the reference's notification in the status line: "Exported for Bambu Studio." or "Exported for Bambu Studio: %d settings not supported by Bambu Studio were left out." (N = distinct keys left out, project, presets and objects together). **differs**: the reference's log lines (one per scope, one per rename or conversion) are in the call's answer (`notes`), not in a log; the side-stabilizer warning is not given (there are no side stabilizers here) |
| | Export ▸ "Export && Open in Bambu Studio..." | | built: the same export, then Bambu Studio is started with the file, by the window alone (main.rs `hand_off`, outside.rs `perform`): macOS `open -a BambuStudio <file>`, then `open -b com.bambulab.bambu-studio <file>`; Linux `bambu-studio <file>` when on PATH, else `flatpak run com.bambulab.BambuStudio <file>`; Windows App Paths `bambu-studio.exe` (HKLM/HKCU, both views), then `C:\Program Files\Bambu Studio\bambu-studio.exe`. Not found: "Bambu Studio not found" / "Bambu Studio was not found. The file was exported to %s."; failed: "Could not launch Bambu Studio" / "Failed to launch Bambu Studio (found at %s). The file was exported to %s.". In a browser (`--serve`) nothing is started: the commands are shown. **differs**: (1) on macOS `open`'s answer is waited for, so the bundle-id fallback is reached when the name is not registered (the reference counts `open` itself starting as Bambu Studio started, BambuStudioLauncher.cpp l.375-389, and never reaches it); (2) the boxes have "OK" alone: the reference's "Show in Folder" waits for folders to be shown in the system's file manager (off elsewhere too); (3) Windows: the Uninstall keys and the `.3mf` association (AssocQueryString) are ported as logic and tested but not read from the registry (**not yet**); (4) Preferences' "Bambu Studio path" (`bambu_studio_path`) is not offered (**not yet**) |
| | Export ▸ "Export plate sliced file..." | Ctrl+G | built (twentieth pass, section 15, "The sliced file"); on when the plate shown is sliced and its G-code written (`can_export_gcode`) |
| | Export ▸ "Export all plate sliced file..." | | built; on when every plate that holds something is sliced (`can_export_all_gcode`) |
| | Export ▸ "Send plate to Bambu Connect", "Send all plates to Bambu Connect" | | built: shown for a Bambu Lab printer alone (vendor "BBL", or a project's own settings naming a "Bambu Lab" model), as `show_bambu_connect_menu_items`; on when the plate (all plates) is sliced (`can_send_to_bambu_connect`). Writes exactly what "Export plate sliced file" writes (Application `BambuStudio-2.4.9.0` as for every sliced file) with `print_compatible_printers` filled (`fill_print_compatible_printers_for_export`: the printer's system preset where the list is empty), into `<system temp>/EdgeSlicerRS/bambu-connect/<name>.gcode.3mf` (files older than three days cleared), then the URL `bambu-connect://import-file?path=<encodeURIComponent(path)>&name=<encodeURIComponent(name)>&version=1.0.0`, opened by the window alone (`hand_off`). The reference's checks and words: "Slice the plate first, then send it to Bambu Connect." / "Slice all plates first, then send them to Bambu Connect.", Bambu Connect installed first ("Bambu Connect is not installed. ..." with "Open Bambu Connect page" / "Close"), "Bambu Connect could not be opened. ...", "Sent \"%1%\" to Bambu Connect. Choose the printer and start the print there.". **differs**: macOS detection reads `/Applications/Bambu Connect.app` and `~/Applications/Bambu Connect.app` `Info.plist` for the scheme rather than asking NSWorkspace (no AppKit here; found the installed one on this Mac); the folder is `EdgeSlicerRS/` not `EdgeSlicer/`; in a browser the URL and the file are shown, nothing is opened |
| | Export ▸ "Export G-code..." | | wired: the print button's "Export G-code file" (section 2); on when the plate shown is sliced and its G-code written, and for a G-code file opened |
| | Export ▸ "Export Preset Bundle..." | | wired (sixteenth pass): "Export Preset Bundle", the reference's five kinds ("Printer config bundle(.orca_printer)" and its note, "Filament bundle(.orca_filament)", "Printer presets(.zip)", "Filament presets(.zip)", "Process presets(.zip)"), the presets of the kind each ticked, "Export", then a folder; a zip already there is asked about in the reference's words; "Export successful" with the files written (`presetExport()`, `preset_export`) |
| | "Preferences", "Themes...", "Costs..." (Windows, Linux) | Ctrl+P | as in the application menu |
| | "Quit" (Windows, Linux) | Ctrl+Q | as above |
| Edit | "Undo", "Redo" | Ctrl+Z, Ctrl+Y | wired (section 13), with the step's name: "Undo: Delete", "Redo: Import Object" (the step's message id, through the layer); Prepare. Cmd+Shift+Z makes again as well (`scene-edit.js`) |
| | "Cut", "Copy", "Paste" | Ctrl+X, C, V | wired: objects, or the parts selected, kept by the session as they were (`clip_copy`, `paste`), so that they can be pasted once they are gone and in another project that is open; the objects on the plate shown, parts into the one object selected |
| | "Delete selected" (Windows, Linux) | Del | wired |
| | "Delete all" | Ctrl+D | built: every object of the project, one step to undo, as the reference's `delete_all_objects_from_model` |
| | "Clone selected" | Ctrl+K | wired. **differs**: the key is shown on every system; the reference shows it on macOS only (the binding is everywhere) |
| | "Duplicate Current Plate" | | wired (section 13, "Plates") |
| | "Select all" | Ctrl+A | wired: the objects on the plate shown |
| | "Deselect all" | Esc | wired: a tool that is open is closed first, as Esc did |
| View | "Default View", "Top", "Bottom", "Front", "Rear", "Left", "Right" | Ctrl+0..6 | wired (section 9); Prepare and Preview. Ctrl+7 (the plate from above) stays the scene's own, being in no menu |
| | "Fit in all view" | Z | wired |
| | "Use Perspective View", "Use Orthogonal View" | | wired: the scene's camera (it was in the scene's View menu, where it stays) |
| | "Auto Perspective" | | wired |
| | "Show &G-code Window" | C | wired; Preview |
| | "Show 3D Navigator" | | wired |
| | "Reset Window Layout" | | off: the sidebar's layout is not reset |
| | "Show 3Dconnexion Settings" | | off: 3D mice are not read |
| | "Show &Labels" | Ctrl+E | wired |
| | "Show &Overhang" | | built; Prepare: what faces down enough for automatic supports turns half red on every object, by the object's own support type, threshold, layer height and outer wall (`overhang_angles`, the rule of "Support Painting"), and what lies on the bed light blue. In the scene's View menu too |
| | "X-Ray" | | built; Prepare: every object seen through, a surface denser the more edge-on it is seen. In the scene's View menu too. Set aside while painting, cutting, Mesh Boolean, Simplify or the layer heights draw the object their own way |
| | "Show Center of Mass" | | built (`gl/masses.js`, section 3, "Center of Mass") |
| | "Show Surface Collision" | | built; Prepare (`gl/touching.js`, section 3, "Surface Collision") |
| | "Realistic View" | | built (section 3, "Realistic View") |
| | "Compare Slices...", "Compare with Previous Slice" | | built (`compare.js`, section 3, "Compare Slices") |
| | "Mobile Hub..." (macOS) | | off: there is no Mobile Hub |
| Calibration | "Temperature" | | built (calibration pass, section 12, "Calibration prints"): on in Prepare; the dialog "Temperature calibration" |
| | "Pressure advance" | | built: on in Prepare; the dialog "PA Calibration" with its three methods, "PA Tower", "PA Line" and "PA Pattern" |
| | "Tutorial" | | built: the reference's guide page (`https://github.com/SoftFever/OrcaSlicer/wiki/Calibration`), opened by the window; a browser shows the address. **differs**: no mirror for a person in China (the reference picks it by the country it keeps; this app keeps none) |
| | "Flow rate" ▸ "Pass 1", "Pass 2", "YOLO (Recommended)", "YOLO (perfectionist version)" | | built: on in Prepare; each makes its test at once, as the reference does (no dialog) |
| | "Retraction test" | | built: on in Prepare; the dialog "Retraction test" |
| | "Max flowrate" | | built: on in Prepare; the dialog "Max volumetric speed test" |
| | "VFA" | | built: on in Prepare; the dialog "VFA test" |
| | "Input Shaping" ▸ "Input Shaping Frequency", "Input Shaping Damping/zeta factor" | | built: on in Prepare; the dialogs "Input shaping Frequency test" and "Input shaping Damp test" |
| | "Cornering" | | built: on in Prepare; the dialog "Cornering test" |
| | "Stringing (temp × retraction)" | | built: on in Prepare; the dialog "Stringing (temp × retraction)" |
| | "Ironing flow" | | built: on in Prepare; the dialog "Ironing flow test" |
| Account (macOS) | sign-in for Snapmaker, Bambu Lab, Flashforge | | not shown: the cloud is not this task |
| Window (macOS) | "Minimize" [Cmd+M], "Zoom" | | the system's own, in the window; off in a browser |
| | "Next Project", "Previous Project" | Cmd+Shift+] / [ | wired (`project_cycle`); on with two projects |
| | the open projects, the one shown ticked | | built: choosing one shows it |
| Help | "Keyboard Shortcuts" | ? | built (its "Gizmo cut" [C] row built in the nineteenth pass): the reference's lists (KBShortcutsDialog.cpp: "Global shortcuts", "Plater", "Gizmo", "Sculpt Gizmo", "Objects List", "Preview"), each key as this system shows it, the menu bar's keys taken from its table; what this app does not do is dimmed |
| | "Setup Wizard" | | wired: Printer Selection (section 8; the app's guide is that page alone) |
| | "Show Configuration Folder" | | built: the app's data folder in the system's file manager; in a browser its path is said |
| | "Migrate Filament Presets", "Import Profile" | | off: "Migrate Filament Presets" brings back system filament presets a profile update took away, and "Import Profile" imports a vendor's system profile (`PresetUpdater::import_system_profile`); neither is about a person's presets, which are built (sixteenth pass) |
| | "Export Logs" | | off: the app keeps no logs |
| | "Show Tip of the Day", "Check for Update", "Open Network Test", "Check Windows Firewall..." (Windows), "Bambu Lab Printer Help..." | | off, each with its reason |
| | "&About %s" (Windows, Linux) | | built, as above |
| Publish ("3D Models") | | | not shown: commented out in the reference |

### The user presets' calls

The user presets are built (sixteenth pass, section 8). "Import Configs..." and
"Export Preset Bundle..." are on only when the session has one of these
calls, looked up by name when the menu is first asked for (each is sent
`{ "probe": true }`, and one the session does not have answers "there is
no call named …"; a call that is there should answer a probe without
acting): for import `preset_import`, `presets_import`, `import_presets`;
for export `preset_export`, `presets_export`, `export_presets`,
`preset_bundle_export`. The entry then calls the page's own `presetImport()`
/ `presetExport()` where that branch defines one, else the call with
`{ path }` (a configs file picked) or `{ dir }` (a folder picked). The
session has `preset_import` and `preset_export`, each of which answers a
probe with `{ "probe": true }` and does nothing; the page defines
`presetImport()` and `presetExport()`. "Import Profile" (Help) stays off:
in the reference it imports a vendor's system profile
(`PresetUpdater::import_system_profile`), not a person's presets.
"Compare presets" has no menu entry in the reference (ParamsPanel's
button only); here it is in the preset lists' cog (section 2).

### How it was checked

In a browser (`--serve`, dark and light, 1280 × 820 and 900 × 560, English
and German): every menu opened by the pointer and the keys; File's New,
Open, Save as, the next and previous project; a project opened from
"Recent projects" after the server was started again; a recent file that
was gone said so and was taken off; an OBJ imported (96 triangles, 24 × 24
× 20 mm, as the C++ reads it); the objects exported as one STL (written,
asked about when there, a missing folder said) and as STLs; G-code
exported from File > Export after a slice; Edit's Copy, then Paste by
Cmd+V, Undo by Cmd+Z, the entries reading "Undo: Paste From Clipboard",
"Redo: Import Object"; the views by Cmd+1 and Cmd+3; "Keyboard
Shortcuts" by "?"; Preferences to Deutsch and back; a tooltip of an entry
that is off; letters, "?", Delete and Escape typed in a text field reached
it and nothing else. The window: built (`tools/make_app.sh`), the menu's
description and the window bar's make-up unit-tested; the system's bar
itself was not clicked through.

The twentieth pass (File > Export and the entry points beside it) went
through the browser (`--serve`, 1280 × 820 dark English, 900 × 560 light
German): a recent project opened after the server was started again;
"Export plate sliced file" by Ctrl+G (Cmd+G) on plate 2 of
`mcbrim_test.3mf`, into a folder that was not there (the error said) and
then one that was; "Export all sliced file" from the print button after
"Slice all", off until all three plates were sliced; "Export Generic
3MF"; "Save Project as..." (".3mf" put on the name, the strip and
"Recent projects" taking the new file); "Import 3MF/STL/..." by Ctrl+I
adding an STL to the project, after which "Export all" was off again
(plate 2 no longer sliced). Screenshots in `~/Dev/EdgeSlicerRS-shots/export/`.

### Errors found in the C++

- BambuStudioLauncher.cpp l.375–389 (macOS): `open -a BambuStudio` is
  counted as Bambu Studio started as soon as `open` itself starts; `open`
  ends with 1 when no application of that name is registered, which is
  never waited for, so the bundle-id fallback (`open -b
  com.bambulab.bambu-studio`) is never tried and "Bambu Studio not found"
  never said on macOS. Here `open`'s end is waited for.
- Config.cpp l.95–101 `escape_strings_cstyle`: an item holding ";" is not
  quoted, and `unescape_strings_cstyle` reads it back as two items (a
  filament named "PLA;matte" in a part's settings). Here it is quoted.
- MainFrame.cpp l.5187–5188, `open_recent_project`: the box for a recent
  project that is gone has one button (`wxOK | wxYES_DEFAULT`) but the
  entry is removed only when it answers `wxID_YES`, which it never does.
  The person is told "The project is no longer available." each time they
  choose it, and it stays in the list for good.
- AppConfig.cpp l.1642–1655 and l.1628: the recent projects are kept
  under "01", "02", … in a `std::map` of strings and read back in that
  map's order, so with `max_recent_count` over 99 (it takes up to 10000,
  MainFrame.cpp l.4349) entry "100" is read between "10" and "11": after a
  restart the list is out of order.
- Plater.cpp l.26100–26105 and l.26150 ("Export all objects as STLs"):
  the file is named by the object's name as it is, though the same file
  sanitises it for "Export part as STL" (l.26160); an object named
  "bracket / v2" (or with ":" on Windows) is written nowhere, and
  `store_stl` (Format/STL.cpp l.42–50, "FIXME returning false even if
  write failed") returns true whatever happened, so nothing is said: the
  person finds files missing. `stl_write_binary` (admesh stl_io.cpp l.130)
  also writes in place, so a failed write leaves a part of a file.
- objparser.cpp l.238–241: a face naming vertex 0 (OBJ counts from 1)
  becomes index -1, which OBJ.cpp l.78 and l.121 take as the end of a
  face; such a file is read with its faces cut in the wrong places rather
  than refused as "The file contains invalid vertex index.".
- Snapmaker_Orca.cpp l.8236 (the command line's `--export-stl` /
  `--export-stls`): `find_last_of(".stl")` looks for any one of the
  characters '.', 's', 't', 'l', not for the extension, so an object whose
  name ends in s, t or l ("MC Arms") is written as `obj_1_MC Arms` with no
  extension, which the reference's own `--info` then refuses ("Unknown
  file format").
- MainFrame.cpp l.3708–3713 (macOS): "Clone selected" shows Ctrl+K but
  hands the 3D view the key M; on Windows and Linux (l.3612) the entry
  shows no key, while the shortcuts window lists Ctrl+K for it.


## 18. Preferences

Read from `Preferences.cpp` (`create_page_general` l.2510 to
`create_page_advanced` l.3183) and the defaults of `AppConfig.cpp`
(`set_defaults`).

### How it is made

The dialog is described by the session (`src/api/prefs.rs`, `preferences`):
its six pages ("General", "3D View", "Projects & Files", "Slicing &
Presets", "Printers & Network", "Apps & Advanced"), their sections, and
each setting's key, label and tooltip (message ids, put in the language by
the page), kind (on/off, a list, a number with its range and unit, words, a
folder) and value. `ui/prefs.js` draws it: a tab for each page, a card for
each section, which folds and stays so (`preferences_sections`), a search
through all of them, the page's own lists. It keeps what OK changes through
`preference_set`, which checks a value and puts a number within its range as
the reference's fields do. Every value is kept in `settings.json`'s `app`
section, under the reference's own key, beside the language (section 8);
a setting not set reads its reference default. A setting under another
("every") is off while that one is. Cancel keeps nothing.

### Every setting

"built" does what the reference's does; "not shown" is a setting of a
feature this app does not have (it is not drawn as a switch that does
nothing).

| Page / section | Setting (key) | Here |
| --- | --- | --- |
| General / Language and region | "Language" (`language`) | built (section 16) |
| | "Login Region" | not shown: there is no cloud account |
| | "Units" (`use_inches`): "Metric (mm, g)", "Imperial (in, oz)" | built: the Move and Scale tools' Position and Size in inches (typed in inches, kept in mm: `GizmoObjectManipulation` `in_to_mm` 25.4), Preview's "Total Filament" and the slice's statistics in in and oz (`GCodeViewer.cpp`, 28.34952 g to the ounce) |
| General / Startup | "Default Page" (Home, Prepare) | **added**, in "Startup" (`default_page`) |
| | "Allow only one EdgeSlicer instance" | not shown: one window; on a Mac the system keeps one instance |
| | "Show splash screen", "Show Tip of the day…", "Check for new versions…", "Update channel", "Sign in to my Snapmaker account…" | not shown: no splash, no tips, no network calls at the start; a sign-in to the Snapmaker account is kept until it is signed out (section "Device") |
| | "Reopen the open projects at the next start" (`project_strip_restore_session`, off) | built (section 5): `session_keep` as the window closes (how many were `kept`, and the names of those that `failed`, with why), `session_reopen` at the start (the strip, the ids `reopened`, and of each that `failed` its name, the error and where its copy is) |
| | "Use 12-hour time format" (`use_12h_time_format`, off) | built: every clock time of the page goes through `Prefs.clock`. **differs**: it is written as the language shown writes it ("9:05 PM", "午後9:05"), where the reference has AM and PM in every one. Off, which it is until it is set, is 24-hour in every language, as there |
| General / Updates and presets | "Auto sync user presets…", "Update built-in Presets automatically." | not shown: no cloud, no profile updates |
| General / Appearance | "Enable Dark mode" (`dark_color_mode`) | built on every system. **differs**: until it is set the page follows the system (the reference on Windows starts light, elsewhere follows the system); set, it is dark or light whatever the system |
| | "Text size" (`text_size`, 80, 90, 95, 100, 110 or 120 %) | built, at once where the reference needs a restart: `--text` in `style.css`, which every size of text, and what holds it, is made of. Icons, drawings and the 3D view keep theirs, no text goes under 9 px, and the sidebar, the legend and this dialog get wider with a larger text (`TextSize.hpp`) |
| | "Color set", "Settings pages" | built |
| 3D View / Camera and mouse | "Camera style" (`camera_navigation_style`): Default, Touchpad | built: Touchpad turns the view with Alt and moves it with Shift as the pointer moves, no button held (`is_camera_rotate`, `is_camera_pan`) |
| | "Zoom to mouse position" (`zoom_to_mouse`) | built; also View > the 3D view's menu, which sets the same setting. **differs** from before: off unless set, the reference's default (the page had it on) |
| | "Use free camera" (`use_free_camera`) | built: the view turns about the camera's own axes, not kept upright (`rotate_local_around_target`) |
| | "Swap pan and rotate mouse buttons" (`swap_mouse_buttons`) | built: the right button turns the view, the left (away from an object) moves it |
| | "Reverse mouse zoom" (`reverse_mouse_wheel_zoom`) | built; also in the 3D view's menu |
| | "Orbit speed multiplier" (`camera_orbit_mult`, 0.05 to 2) | built |
| 3D View / Selection and tool panels | "Gizmo panel opacity" (`gizmo_panel_opacity`, 30 to 100 %) | **added**: the background of the tools' panels; under 100 % what is behind them is not blurred. **differs**: a number, without the slider, and set with OK as the rest of the window is |
| | Selection highlight | not yet: the selection is drawn one way |
| | "Hide other plates while moving" | built |
| | "Bottom-referenced Z position" (`bottom_referenced_z`, off) | **added**: the Move panel's Z is the lowest point with it, else the middle of the box round what is selected |
| | "Move arrows follow the view" | not yet |
| 3D View / G-code preview | "Default preview view type" (`preview_default_view_type`): Automatic, Last used, a view type | built: a project's Preview opens in it (Automatic: Filament for a print in several filaments, Line Type otherwise; Last used: the one last picked, kept as `preview_last_view_type`); one picked by hand stays with the project. Only the view types Preview has are offered |
| | "Dim lower layers…", "Dimmed layer brightness" | **added** |
| 3D View / Rendering quality | "FPS cap" (`opengl_fps_cap`, 0 to 240), "Show FPS overlay" (`opengl_show_fps_overlay`) | **added**: the cap holds for every picture that is drawn because something changed or moves. **differs**: the overlay counts over a second of movement and keeps the last number while the view is still, as nothing is drawn then |
| | "MSAA Multiplier", "FXAA post-processing", "Smooth normals", "Environment map" | not yet: the edges are smoothed by the page's own canvas, always |
| 3D View / Realistic view | "Realistic view", "Phong shading", "SSAO ambient occlusion", "Shadows" | **added**, under their own heading in General (section 3, "Realistic View") |
| Projects & Files / Opening projects | "Multi-device Management…", "Show the step mesh parameter setting dialog." | the second built (section 3, "Import"); the first not shown: no multi-device |
| | "Auto-Drop imported models" (`auto_drop_on_import`, on) | built: off, what is imported keeps its height |
| | "Keep my printer when opening project files" (`keep_printer_on_open`, on) | built (Plater.cpp l.16302; section 2) |
| | "Load Behaviour" | **added**: what a project file dropped, or imported, is taken for |
| | "Open project files from Explorer / Finder in" | not yet: files from Finder are not opened |
| Projects & Files / Warnings when loading | "Clear my choice on the unsaved projects." | not shown: no such choice here |
| | "No warnings when loading 3MF with modified G-code" (`no_warn_when_modified_gcodes`, off) | built: whether a project's own G-code is told of (section 5) |
| | "Skip Settings Mapping Warnings" | not shown: there is no such notice here |
| Projects & Files / Project strip and recent files | "Maximum open projects" (`project_strip_max_open`, 8, 2 to 16) | built: at the limit nothing more opens until one is closed; those open stay when it is lowered, and all that were open come back at the next start |
| | "Maximum recent files" (`max_recent_count`, 0 to 10000) | built: the recent list holds at most this many, cut at once when it is lowered (`set_max_recent_count`) |
| | "Add model files (stl/step) to recent file list." (`recent_models`) | built: an STL, OBJ or STEP opened as a project goes in the list too |
| Projects & Files / Saving and backup | "Auto-Backup" (`backup_switch`, on), "every" (`backup_interval`, 10 s) | built: each open project with unsaved changes is written, every interval, to `backup/` beside the settings (`backup_write`); saving it or ending the window cleanly takes its backup away. At the next start backups a run left are offered back, "Previous unsaved project detected, do you want to restore it?" ("Restore"): Yes opens each as a project of its own, named as it was, unsaved, saved to the project file it came from; No lets them go. A run never offers its own backups back to itself |
| | "Auto-Save project" (`autosave_switch`, off), "every" (`autosave_interval`, 300 s) | built: every interval each project already saved once to a project file, with unsaved changes and not slicing, is saved to it as "Save Project" saves it (`autosave_due`); one whose save would ask first is left |
| Projects & Files / Folders and file types | ".3mf", ".stl", ".step/.stp"; OrcaSlicer, PrusaSlicer, Bambu Studio, Cura links | not shown: they register the app with the system, which this app does not change |
| | "Delete extracted ZIP files automatically" (`zip_work_cleanup`, on), "Delete after" (`zip_work_cleanup_days`, 30) | **added**: at the start and after a ZIP is opened; a folder an open project came from, or read a part from, stays |
| | "Downloads, Bambu Studio, Blender, FreeCAD" | not shown: none of these is used |
| Slicing & Presets / Slicing | "Allow high/low temperature filament mixing" | **added**: asked about when it is turned on, as there ("High and Low Temperature Material Mixing Risk"); what is held back and what is said follow at once (section 2) |
| | "Auto arrange plate after cloning" (`auto_arrange`, on) | built, under "Extras" > "Slicing": what the window "Clone" opens with |
| | "Auto slice after changes" (`auto_slice_after_change`, off), "Delay" | built (`ui/auto-slice.js`) |
| | "Warn when memory is low during slicing" (`warn_low_memory_slicing`, on) | **added**, under "Slicing": with less than 512 MB left twice in a row while slicing, "Memory Usage Warning" asks whether to go on (PrintBase.hpp `check_memory_guard`, Plater.cpp `reslice`), "No, Stop" first; off, or after "Don't ask again", a notice. **differs**: asked once for all the plates of one press of "Slice", and the slice waits, or stops, between its stages, so that a stage under way is finished first. **not yet**: on Windows, where the memory left cannot be read without `unsafe`; the summary shown in place of a Preview that would not fit |
| | "Warn when infill can make the printer vibrate" (`warn_infill_vibration`, on) | built: said among a sliced plate's warnings, off at once when it is turned off |
| | "Show options when adding a primitive" | built |
| | "Show print-by-object caution notices" | not shown: neither notice is here yet |
| Slicing & Presets / Flushing volumes | "Flushing volumes: Auto-calculate every time when the filament is changed." (`auto_calculate_when_filament_change`, on) | built, under "Presets" with the next (section 2, "Flushing volumes") |
| | "Flushing volumes: Auto-calculate every time the color changed." (`auto_calculate`, on) | built, as above |
| Slicing & Presets / Presets | "Remember printer configuration" (`remember_printer_config`, on) | built: a printer chosen goes back to the process last used with it only while on (Tab.cpp l.9235); its filaments stay the project's, as the fork keeps them |
| | "Remember last print action" (`remember_print_action`, off) | built: the print button's action picked is kept for the next run (`print_action_last`) only while on; in a run it is kept either way |
| | "Clear my choice on the unsaved presets." | not shown: no choice about unsaved presets is remembered |
| | "Hide generic filaments when the printer has its own" (`hide_generic_filament_dupes`, on) | built: in the filament lists of the sidebar and in "Apply All", a library filament that goes with any printer is left out where the printer has its own of it (PresetBundle.cpp `generic_filament_matches`), the one a slot is on staying. One of the very same name was never listed here beside the printer's own |
| | "Prefer Last Used Print Profile" (`prefer_last_print_profile`, on) | built: the process last picked or sliced with at each layer height is kept (`last_print_profiles`), and a project that goes to a printer its process does not fit, nor one of the same name, is put on it (`printers/last_process.rs`) |
| | "Apply clean G-code updates…", "Import Bambu Studio user presets", "Sync now", "Re-pull all" | not shown |
| Slicing & Presets / Cost | "Include costs in exported G-code" (`gcode_include_filament_prices`, off) | built: off, the G-code has no `; filament cost` and `; total filament cost` lines and its settings no `filament_cost` and `time_cost`, nor have the settings of a sliced 3MF. On, your own prices are in the G-code, and changing one asks for a new slice. **differs**: a plate already sliced keeps the file it has until it is sliced again (the reference writes every plate's again) |
| | "Currency symbol" (`cost_currency_symbol`) | built: before every cost in Preview and in "Statistics of All Plates"; empty for plain numbers. **differs**: until one is set it is "$", not the system's own |
| | "Your own costs" | built: opens "Costs" |
| Printers & Network | "Enable Spoolman integration" (`spoolman_enabled`, off), "Server URL" (`spoolman_url`), "Deduct filament usage when sending a print" (`spoolman_deduct`, on) | built (section 2, "Spool Manager"). **differs**: the two others are off while the integration is; a user and password typed in the address are kept with the other secrets and shown as `•••`, which typed again keeps them |
| | "Store G-Code Files" (`ultra_gcode_archive`, off), "Storage folder" (`ultra_gcode_archive_dir`, `gcode_archive` in the data folder), "Maximum Retention" (`ultra_gcode_archive_max`, 100, 1 to 10000) | built (section 2, "Print History"). **differs**: in Extras, as there is no Devices page; "Maximum Retention" deletes copies only, and its tooltip says so |
| | "Bambu Network, Phone access" | not shown: no network plug-in; the hub has its own window |
| | "Prints to keep" | this app's own |
| Apps & Advanced | "Layerling, Model browser" | not shown |
| | "Send crash reports", "Develop mode", "Skip AMS blacklist check" | "Develop mode" **added** (setup pass 4, `developer_mode`, off to start with): the developer options and the save dialog's "Detach from parent". The others not shown: nothing is sent; no AMS |
| | "Log level" | not shown: the app keeps no logs |

The task named "auto-orient on import": the reference's Preferences have
no such setting (Orca's `auto_orient` is not in this dialog), so there is
nothing to build for it.

### How it was checked

`src/api/prefs/tests.rs`: the description and the reference
defaults, and that every label and tooltip is a message id or listed;
a value checked, put within range, kept in `settings.json` and read back
by the next session; the recent list with "Add model files…" and a
lower "Maximum recent files"; a backup written, found by the next run,
restored named and unsaved, and this run's own not offered back; only a
project saved once is due to be auto-saved.

In a browser (`--serve`, 1280 × 820 dark English, 900 × 560 light German):
the dialog's pages; "Enable Dark mode" off turned the page light while
the system was dark, and kept it at the next load; Units Imperial showed a
copy's X as 5.33 in, 5 typed moved it to 127 mm, and Preview's total read
"23.88 in 0.06 oz" for 606.5 mm and 1.81 g; "Swap…" made a left drag move
the view (target changed, rotation not); "Use free camera" let the view
tilt out of upright, turning the same way as the constrained one; a
change left unsaved was backed up within ten seconds, the server stopped
and started again, the page asked "Previously unsaved items have been
detected…" (the English catalog's words) and Yes brought the project back
with its bed type, unsaved. Screenshots in `~/Dev/EdgeSlicerRS-shots/export/`.
"Text size" at 80 and 120 % in 1280 × 800: every tab, each dialog of the
static page as it is before it is filled, the filament window and this one were gone through by a script for words cut
by what they stand in, against 100 %.
Not checked in the window (WebKit), nor Touchpad style with a real pad.

## 19. Image Fill

Read from `ImageFillDialog.cpp`, `Plater.cpp` (`apply_image_fill`),
`GUI_Factories.cpp` l.2514, l.2625, l.3364 (the menus) and
`libslic3r/ImageFill.cpp`. The engine's half is
`crates/edge-engine/src/image_fill.rs` (`Model::image_fill`,
`image_fill_preview`, `set_image_fill`) and `picture/`; the session's calls
are in `src/api/image_fill.rs`; the page's `ui/image-fill.js`. The reference
has no other way to make a mixed filament with a picture: its mixed filament
dialog does not change one, and nor does ours.

| C++ | Where | Here |
| --- | --- | --- |
| "Apply image fill..." in the object's and the part's menus; an object's goes to its first printed part | GUI_Factories.cpp | **added** |
| "Source": "Image file", "Gradient, two colours", "Gradient, three colours"; "Choose image..." takes PNG, JPEG and BMP | l.83–92, l.359 | **added**: whatever picture the page can show, read there and kept as a PNG of at most 4096 pixels a side. The engine takes a PNG of 8 bits, RGB or RGBA, of bounded size, and says what is wrong with any other |
| "Projection" (flat, wrapped, on all six sides), "Axis", "Faces", "From the negative side of the axis", "Mirror so it reads from outside (box)", "Mirror horizontally" and "vertically", "Offset", "Scale", "Rotation", "Keep proportions", "Repeat", with the reference's limits; each on only where it does something | l.99–240 | **added**. **not yet**: "The model's own texture coordinates" (not offered) |
| "Filaments the image may use", "Apply to" ("The whole part" or only where a filament is painted), "Detail (mm)" (starts at `image_fill_detail`) | l.167–201 | **added** |
| "Nozzle-resolution colour": "Top surfaces", "Side walls", "Side wall method", "Stripe width swing (%)" | l.248–287 | **added** |
| The preview, with the filaments in use, the most facets and the level | l.301, l.600–639 | **added** |
| "Apply": the part painted in the nearest filaments, its triangles cut as deep as the detail asks; with a surface ticked a mixed filament with the picture, named by the part's walls and solid infill; one step of the history, "Apply image fill" | `apply_image_fill` | **added**. **differs**: with one filament ticked no mixed filament is made (the reference makes one of the filament and itself), and pictures nothing names any more leave the project |
| Opened again on the part, the window has what was applied | l.61 | **added** |
| An image dropped on an object | Plater.cpp l.13104 | **not yet** |

Checked: `src/api/image_fill/tests.rs` and the engine's `tests/pictures.rs`
and `picture/`. In a browser (`--serve`, 1024 × 768 dark, 900 × 560 light): a
picture on all six sides with and without "reads from outside", one flat on
the top turned, scaled and with its proportions, and a gradient up the sides,
each saved. The C++ slicer opens the files and slices them with the same
filament changes (166, 166, 2; 43 and 44 for the gradient, whose top it lays
in the layer's turn), and a file it wrote again has the same picture, part and
mixed filament, and is sliced alike here.
