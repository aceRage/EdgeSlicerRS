'use strict';

// The menu bar (src/api/menu.rs describes it): what each of its entries
// does, its keys, and in a browser (`--serve`) the bar itself.
//
// The session answers `menu` with the menus as they stand, in the
// language: each entry's id, its words, its key as it is shown, the key
// to bind, whether it can be used, whether it is ticked, and its
// tooltip (what it waits for when it is not built). In the app's window
// the same answer is made the system's menu bar (src/menubar.rs), which
// sends the id chosen back here as the event `menu`; in a browser the
// page draws it at its top (`#menubar`). Either way `run(id)` does it.
//
// The keys are the description's, bound here once. In the window a key
// the system's menu holds (one with Ctrl or Cmd, but Cut, Copy and Paste)
// is left to it, and comes back as its id; every other key, and in a
// browser every key, is read here. A key typed into a text field is the
// field's: only New, Open, Save, Save as, Quit and the next and previous
// project are taken from one, as they always were. Cut, Copy and Paste
// are the field's, or the text's when text is selected; in the window
// their entries are the system's, whose clipboard events are read here.
//
// Uses app.js's `call`, `pick`, `attempt`, `say`, `inform`, `confirmBox`,
// `state`, `activeId`, `newProject`, `openProject`, `selectProject`,
// `cycleProject`, `fit`, `stage3d`, `showMenu`/`hideMenu`, save.js's
// `saveProject`, `saveBeforeQuitting`, printers.js's
// `openPrinterSelection`, and the 3D editor (`window.EdgeGL.edit`).

/* global Prefs, call, pick, attempt, say, inform, confirmBox, state, activeId, newProject, openProject,
   selectProject, cycleProject, fit, stage3d, saveProject, saveBeforeQuitting, openPrinterSelection,
   tauri, $, el, t, fmt, I18n, exportGcode, listbox, callOut, crossingAsked */

const Menu = (() => {
  // The last answer of `menu`, and what it was asked with.
  let tree = null;
  let asked = '';
  let askedAt = 0;
  // What was copied last (Edit > Copy, Ctrl+C): `{ parts }`, whether it is
  // parts, or null. The session has it, and pastes it into any project that
  // is open; `copying` is done when it has.
  let clip = null;
  let copying = Promise.resolve(false);

  const editor = () => (window.EdgeGL && window.EdgeGL.edit) || null;
  const stage = () => (typeof stage3d !== 'undefined' && stage3d.active ? stage3d : null);

  // What the session cannot know: the page's own state.
  function pageState() {
    const scene = stage();
    const prefs = scene ? scene.prefs : {};
    const selection = scene ? scene.selection() : new Set();
    return {
      tab: state.tab,
      selected: selection.size > 0,
      // Parts go into the one object selected (Plater.cpp
      // `can_paste_from_clipboard`).
      pasteable: Boolean(clip) && (!clip.parts || selection.size === 1),
      window: Boolean(tauri),
      perspective: prefs.perspective !== false,
      auto_perspective: Boolean(prefs.autoPerspective),
      gcode_window: Boolean(prefs.gcodeWindow),
      navigator: Boolean(prefs.navigator),
      labels: Boolean(prefs.labels),
      overhang: Boolean(scene && scene.overhang),
      xray: Boolean(scene && scene.xray),
      center_of_mass: Boolean(prefs.masses),
      surface_collision: Boolean(prefs.touching),
      realistic: Prefs.flag('opengl_realistic_mode'),
    };
  }

  // Asks for the menu again when what decides it may have changed: the
  // page's state, the project's edits, its slice; at least every few
  // seconds for what the page does not see change (a recent file gone).
  async function refresh(force = false) {
    const page = pageState();
    const project = state.project;
    const tile = (state.listing.projects || []).find((one) => one.id === activeId());
    const key = JSON.stringify([page, activeId(), state.listing.projects.map((one) => [one.id, one.name]),
      tile && [tile.dirty, tile.revision, tile.slicing], project && [project.sliced, project.edit, project.plate, project.empty]]);
    if (!force && key === asked && Date.now() - askedAt < 5000) return tree;
    asked = key;
    askedAt = Date.now();
    tree = await call('menu', page);
    if (!tauri) draw();
    return tree;
  }

  function find(id, items = tree ? tree.menus : []) {
    for (const item of items) {
      if (item.id === id) return item;
      if (item.items) {
        const found = find(id, item.items);
        if (found) return found;
      }
    }
    return null;
  }

  // ---- what each entry does ----

  const typingIn = (node) => node instanceof Element && (node.matches('input, textarea, select') || node.isContentEditable);

  // In a text field, Undo, Redo and Select all are the field's: the
  // window's menu holds their keys, so they come back here and are given
  // to the field.
  function inField(id) {
    const field = document.activeElement;
    if (!typingIn(field) || field.tagName === 'SELECT') return false;
    const command = { 'edit.undo': 'undo', 'edit.redo': 'redo', 'edit.select_all': 'selectAll' }[id];
    if (!command) return false;
    document.execCommand(command);
    return true;
  }

  async function openRecent(entry) {
    if (entry.missing) {
      // The reference says so and, the box answered, lets the entry go
      // (MainFrame.cpp `open_recent_project`; see UI_PARITY.md: its own
      // box never lets it go).
      await inform(t('Error'), t('The project is no longer available.'));
      await call('recent_remove', { path: entry.path });
      await refresh(true);
      return;
    }
    await openProject(entry.path);
  }

  // "Export all objects as one STL...": where, through the save dialog
  // (in a browser a typed path, asked about before a file is replaced).
  // `which`: the copies selected, or one part of one (the menus of what is
  // selected); without it all objects.
  async function exportStl(which = {}) {
    const { suggested } = await call('export_stl', { project: activeId(), ...which, suggest: true });
    const path = await pick('stl', suggested);
    if (!path) return;
    let answer = await call('export_stl', { project: activeId(), ...which, path, replace: Boolean(tauri) });
    if (answer.exists) {
      const sure = await confirmBox(t('Confirm Save As'), fmt(t('The file %s already exists\nDo you want to replace it?'), answer.path), t('Yes'), t('No'));
      if (!sure) return;
      answer = await call('export_stl', { project: activeId(), ...which, path, replace: true });
    }
    say(`Saved ${answer.path} (${answer.triangles} triangles).`);
    uncut(answer.uncut);
  }

  // "Export as STEP...": `which` as for an STL; without it, from the menu
  // bar, the objects selected, or what is on the plate shown (Plater.cpp
  // `export_step`). One at a time: a large mesh takes a while.
  let writingStep = false;
  async function exportStep(which = null) {
    const edit = editor();
    const scene = stage();
    const chosen = edit && scene && state.tab === 'prepare' && edit.wholeObjects().length ? { copies: [...scene.selection()] } : {};
    const all = { project: activeId(), ...(which || chosen) };
    if (writingStep) return;
    const { suggested } = await call('export_step', { ...all, suggest: true });
    const path = await pick('step', suggested);
    if (!path) return;
    writingStep = true;
    say(t('Exporting STEP...'));
    try {
      const answer = await written('export_step', { ...all, path });
      say('');
      if (!answer) return;
      const done = `${fmt(t('Exported %1% part(s) to STEP: %2% with their exact CAD geometry, %3% converted from the mesh.'), answer.parts, answer.exact, answer.parts - answer.exact)} ${answer.path}`;
      const notes = [
        answer.open && fmt(t('%1% part(s) have holes in their mesh and were written as surfaces, not solids.'), answer.open),
        ...answer.warnings,
      ].filter(Boolean);
      if (notes.length) await inform(t('Export'), [done, '', ...notes].join('\n'));
      else say(done);
    } catch (error) {
      say('');
      throw error;
    } finally {
      writingStep = false;
    }
  }

  // "Export Toolpaths as OBJ...": the lines Preview shows, in the colours
  // it shows them in (src/api/scene/obj.rs). Not while they are on their
  // way, which the view says.
  function exportToolpaths() {
    const scene = stage();
    const lines = scene && state.tab === 'preview' ? scene.linesShown() : null;
    if (!lines) return false;
    attempt(async () => {
      const project = state.project;
      const which = { project: project.id, plate: project.plate ?? undefined };
      const { name } = await call('print_send_name', { ...which, export: true });
      const path = await pick('obj', `${name.replace(/\.gcode$/i, '')}.obj`);
      if (!path) return;
      const answer = await written('export_toolpaths', { ...which, ...lines, path });
      if (answer) say(`Saved ${answer.path} (${answer.triangles} triangles).`);
    });
    return true;
  }

  // What a G-code file was sliced with, for the project shown
  // (src/api/gcode_file.rs `config_from_gcode`).
  async function configFromGcode() {
    const path = await pick('gcode_config');
    if (!path) return;
    const listing = await call('config_from_gcode', { project: activeId(), path });
    state.project = null;
    await applyListing(listing);
    say([listing.said, listing.removed].filter(Boolean).join('\n'));
  }

  // One of the app's own folders in the system's file manager; in a browser
  // its path is said.
  async function showFolder(name) {
    if (tauri) await tauri.core.invoke('show_folder', { name });
    else say((await call('folder', { name })).path);
  }

  async function exportStls(which = {}) {
    const dir = await pick('stl_folder');
    if (!dir) return;
    const answer = await call('export_stls', { project: activeId(), ...which, dir });
    say(`Saved ${answer.files.length} STL ${answer.files.length === 1 ? 'file' : 'files'} in ${dir}.`);
    uncut(answer.uncut);
  }

  // A file that is there is asked about first, in the reference's words,
  // unless the window's save dialog asked already.
  async function written(call_, args) {
    const all = { ...args, replace: Boolean(tauri) };
    let answer = await callOut(call_, all);
    if (answer && answer.exists) {
      const sure = await confirmBox(t('Confirm Save As'), fmt(t('The file %s already exists\nDo you want to replace it?'), answer.path), t('Yes'), t('No'));
      if (!sure) return null;
      all.replace = true;
      answer = await callOut(call_, all);
    }
    return answer;
  }

  // "Export plate sliced file..." [Ctrl+G] and "Export all plate sliced
  // file..." (Plater.cpp `export_gcode_3mf`): the sliced file, with the
  // pictures of every plate drawn by the 3D view, as the reference draws
  // them for it.
  async function exportSliced(all) {
    const project = activeId();
    const { suggested } = await call('export_sliced', { project, all, suggest: true });
    const crossing = await crossingAsked({ project, all });
    if (crossing === null) return;
    const path = await pick('gcode3mf', suggested);
    if (!path) return;
    const pictures = await slicedPictures(project, all);
    const answer = await written('export_sliced', { project, all, path, pictures, gcode_pictures: await gcodePictures({ project, all }), crossing });
    if (!answer) return;
    say([`Saved ${answer.path} (${(answer.bytes / 1e6).toFixed(2)} MB).`, ...answer.notes].join(' '));
    await window.refreshSent();
  }

  // The pictures of the plates a sliced file holds, drawn by the 3D view
  // as the reference draws them for it.
  async function slicedPictures(project, all) {
    const plates = await call('export_sliced_plates', { project, all });
    const scene = stage();
    const numbers = {};
    for (const one of plates.copies) numbers[one.copy] = one.number;
    const drawn = plates.all_plates.length ? plates.all_plates : [1];
    return scene && scene.platePictures ? scene.platePictures(drawn, numbers) : {};
  }

  // The small cover a plate that is sent has among the prints (sent.rs):
  // of the plate shown, or with `all` of the first that goes. One that
  // can't be drawn is no reason not to send.
  async function sentCovers(project, all = false) {
    try {
      const { plates } = await call('export_sliced_plates', { project, all });
      const scene = stage();
      return scene && scene.platePictures ? scene.platePictures(plates.slice(0, 1), {}, scene.scene, 192) : {};
    } catch (error) {
      console.warn('no cover', error);
      return {};
    }
  }

  // The preview pictures a printer's screen shows, for the G-code of the
  // plate `which` names (or, with `all`, of each): drawn by the 3D view in
  // the sizes the printer asks for. What could not be drawn is said by the
  // call the G-code goes out by.
  async function gcodePictures(which) {
    const out = {};
    const scene = stage();
    try {
      const { plates } = await call('gcode_pictures', which);
      for (const { plate, sizes } of plates) {
        out[plate] = scene && scene.gcodePictures ? scene.gcodePictures(plate, sizes) : {};
      }
    } catch (error) {
      console.warn('no preview pictures', error);
    }
    return out;
  }

  // Bambu Connect's own page, in the system's browser, from the window
  // alone; in a browser its address is said.
  async function connectPage(url) {
    if (tauri) await tauri.core.invoke('hand_off', { page: url });
    else say(url);
  }

  // "Send plate to Bambu Connect" (`all` false), "Send all plates to
  // Bambu Connect" (`all` true) and the print button's "Send to Bambu
  // Connect" (Plater.cpp `send_to_bambu_connect`): the sliced file
  // written, then handed to the person's own Bambu Connect by its URL.
  // Only the window opens it (`hand_off`); in a browser the URL is shown.
  async function sendToBambuConnect(all) {
    const title = t('Send to Bambu Connect');
    const project = activeId();
    const crossing = await crossingAsked({ project, all });
    if (crossing === null) return;
    let answer;
    try {
      const pictures = await slicedPictures(project, all).catch(() => ({}));
      answer = await callOut('bambu_connect_send', { project, all, pictures, covers: await sentCovers(project, all), crossing });
      if (!answer) return;
    } catch (error) {
      await inform(title, error.message);
      return;
    }
    if (answer.not_installed) {
      const text = t('Bambu Connect is not installed. Bambu Connect is Bambu Lab\'s free app that sends sliced files to Bambu printers with your Bambu account or over LAN. Install it from Bambu Lab, then send again.');
      if (await confirmBox(title, text, t('Open Bambu Connect page'), t('Close'))) await connectPage(answer.info_url);
      return;
    }
    if (!tauri) {
      await inform(title, `${fmt(t('In a browser no other application is opened. The file was written to %1%; in the app\'s window Bambu Connect is opened with:'), answer.path)}\n\n${answer.url}`);
      return;
    }
    const outcome = await tauri.core.invoke('hand_off', { connect: answer.url });
    if (outcome !== 'launched') {
      const text = t('Bambu Connect could not be opened. Check that Bambu Connect is installed and up to date, then try again.');
      if (await confirmBox(title, text, t('Open Bambu Connect page'), t('Close'))) await connectPage('https://wiki.bambulab.com/en/software/bambu-connect');
      return;
    }
    await window.refreshSent();
    say(fmt(t('Sent "%1%" to Bambu Connect. Choose the printer and start the print there.'), answer.name));
  }
  window.sendToBambuConnect = sendToBambuConnect;
  window.slicedPictures = slicedPictures;
  window.sentCovers = sentCovers;
  window.gcodePictures = gcodePictures;

  // "Export Bambu 3MF..." (`open` false) and "Export && Open in Bambu
  // Studio..." (`open` true) (Plater.cpp `export_bambu_3mf`,
  // `export_and_open_in_bambu_studio`): the project in the form Bambu
  // Studio reads as its own, and the reference's one line on what was left
  // out. Only the window starts Bambu Studio (`hand_off`); in a browser
  // how it would be started is shown.
  async function exportBambu(open) {
    const project = activeId();
    const { suggested } = await call('export_bambu', { project, suggest: true });
    const path = await pick('project', suggested);
    if (!path) return;
    let answer;
    try {
      answer = await written('export_bambu', { project, path, open });
    } catch (error) {
      await inform(t('Error'), error.message);
      return;
    }
    if (!answer) return;
    say(answer.said);
    if (!open) return;
    if (!tauri) {
      const ways = (answer.open || []).map((argv) => argv.join(' ')).join('\n');
      await inform(t('Export && Open in Bambu Studio').replace('&&', '&'), `${t('In a browser no other application is started. In the app\'s window Bambu Studio is started with:')}\n\n${ways}`);
      return;
    }
    // The export stands whatever happens next (the reference never makes a
    // failed start an export failure).
    const outcome = await tauri.core.invoke('hand_off', { studio: answer.path });
    if (outcome === 'not_found') {
      await inform(t('Bambu Studio not found'), fmt(t('Bambu Studio was not found. The file was exported to %s.'), answer.path));
    } else if (outcome.startsWith('failed:')) {
      await inform(t('Could not launch Bambu Studio'), fmt(t('Failed to launch Bambu Studio (found at %s). The file was exported to %s.'), outcome.slice(7), answer.path));
    }
  }

  // "Export Generic 3MF..." (Plater.cpp `export_core_3mf`).
  async function exportGeneric() {
    const project = activeId();
    const { suggested } = await call('export_generic', { project, suggest: true });
    const path = await pick('project', suggested);
    if (!path) return;
    const answer = await written('export_generic', { project, path });
    if (answer) say(`Saved ${answer.path} (${(answer.bytes / 1e6).toFixed(2)} MB).`);
  }

  // Objects whose negative parts were not cut out: as the reference says
  // when it cannot cut them.
  function uncut(names) {
    if (names && names.length) inform(t('Export'), `${t('Unable to perform boolean operation on model meshes. Only positive parts will be exported.')}\n\n${names.join('\n')}`);
  }

  // The user presets' import and export (another branch): a function of
  // the page's that does it, when there is one; else the session's call,
  // given a file or a folder.
  async function presets(which) {
    const names = (tree && tree.preset_calls) || [];
    const own = which === 'import' ? window.presetImport : window.presetExport;
    if (typeof own === 'function') { await own(); return; }
    const name = names.find((one) => (which === 'import' ? /import/ : /export/).test(one));
    if (!name) return;
    const path = await pick(which === 'import' ? 'presets' : 'folder');
    if (!path) return;
    await call(name, which === 'import' ? { path } : { dir: path });
  }

  function copySelection() {
    const edit = editor();
    const what = stage() && edit && state.tab === 'prepare' ? edit.copied() : null;
    if (!what) return false;
    const now = { parts: Boolean(what.parts) };
    clip = now;
    copying = call('clip_copy', { project: activeId(), ...what }).then(() => true, (error) => {
      if (clip === now) clip = null;
      edit.host.say(error.message, true);
      return false;
    }).finally(refresh);
    return true;
  }

  function paste() {
    const edit = editor();
    if (!edit || state.tab !== 'prepare' || !clip) return false;
    copying.then(() => { if (clip) edit.paste(clip.parts); });
    return true;
  }

  // "Brim Ears" while it is open: Delete and "Select all" are its ears'.
  const ears = () => {
    const tool = window.EdgeGL && window.EdgeGL.ears;
    return tool && tool.active() && state.tab === 'prepare' ? tool : null;
  };

  function selectAll() {
    const scene = stage();
    if (!scene || state.tab !== 'prepare' || !scene.scene.data) return false;
    // The objects on the plate shown.
    const id = scene.plateId();
    scene.select(scene.scene.data.placings.filter((placing) => placing.plate === id || scene.scene.plates.length === 1).map((placing) => placing.id));
    return true;
  }

  function deleteAll() {
    const scene = stage();
    const edit = editor();
    if (!scene || !edit || state.tab !== 'prepare' || !scene.scene.data) return false;
    const copies = scene.scene.data.placings.map((placing) => placing.id);
    if (!copies.length) return false;
    edit.commit({ op: 'delete', copies });
    return true;
  }

  function onPlater() { return state.tab === 'prepare' || state.tab === 'preview'; }

  const VIEWS = {
    'view.default': 'default', 'view.top': 'top', 'view.bottom': 'bottom', 'view.front': 'front',
    'view.rear': 'rear', 'view.left': 'left', 'view.right': 'right',
  };

  // Does what `id` stands for. False when there was nothing to do (a key
  // is then left to whatever else reads it).
  function run(id) {
    if (inField(id)) return true;
    // A dialog of the page's is open: the menu waits for it.
    if (document.querySelector('dialog[open]')) return false;
    const scene = stage();
    const edit = editor();
    const go = (work) => { attempt(work); return true; };
    if (id.startsWith('recent:')) {
      const entry = tree && tree.recent[Number(id.slice(7))];
      return entry ? go(() => openRecent(entry)) : false;
    }
    if (id.startsWith('view.section.')) {
      const [section, to] = id.slice('view.section.'.length).split('.');
      return go(() => SideColumns.move(section, to));
    }
    if (id.startsWith('project:')) return go(() => selectProject(Number(id.slice(8))));
    if (VIEWS[id]) {
      if (!scene || !onPlater()) return false;
      scene.view(VIEWS[id]);
      if (id === 'view.default') fit('bed');
      return true;
    }
    switch (id) {
      case 'file.new': return go(newProject);
      case 'file.open': return go(() => openProject());
      case 'file.start_page': return go(() => selectTab('home'));
      case 'file.save': return go(() => saveProject(activeId()));
      case 'file.save_as': return go(() => saveProject(activeId(), true));
      case 'file.quit':
        if (!tauri) return false;
        // A clean end: the backups go (the reference removes its own on
        // closing).
        return go(async () => { if (await saveBeforeQuitting()) { await call('backup_clear').catch(() => {}); await tauri.core.invoke('close_window'); } });
      case 'import.model':
        if (!edit || state.tab !== 'prepare') return false;
        return go(() => edit.add());
      case 'import.zip': return go(() => window.ZipImport.open());
      case 'import.gcode_config': return go(configFromGcode);
      case 'import.configs': return go(() => presets('import'));
      case 'export.preset_bundle': return go(() => presets('export'));
      case 'export.stl': return go(() => exportStl());
      case 'export.stls': return go(() => exportStls());
      case 'export.step': return go(() => exportStep());
      case 'export.gcode': return go(exportGcode);
      case 'export.toolpaths': return exportToolpaths();
      case 'export.plate_sliced': return go(() => exportSliced(false));
      case 'export.all_sliced': return go(() => exportSliced(true));
      case 'export.generic_3mf': return go(exportGeneric);
      case 'export.bambu_3mf': return go(() => exportBambu(false));
      case 'export.bambu_open': return go(() => exportBambu(true));
      case 'export.bambu_connect': return go(() => sendToBambuConnect(false));
      case 'export.bambu_connect_all': return go(() => sendToBambuConnect(true));
      case 'edit.undo': case 'edit.redo':
        if (!edit || state.tab !== 'prepare') return false;
        return go(() => edit.step(id === 'edit.undo' ? 'undo' : 'redo'));
      case 'edit.cut':
        if (!copySelection()) return false;
        return go(async () => { if (await copying) edit.remove('Cut Selected Objects'); });
      case 'edit.copy': return copySelection();
      case 'edit.paste': return paste();
      case 'edit.delete':
        if (ears()) { ears().removeChosen(); return true; }
        if (!edit || !scene || state.tab !== 'prepare' || !scene.selection().size) return false;
        return go(() => edit.remove());
      case 'edit.delete_all': return deleteAll();
      case 'edit.clone':
        if (!edit || !scene || state.tab !== 'prepare' || !scene.selection().size || edit.partMode()) return false;
        return go(() => window.LayingOut.clone([...scene.selection()]));
      case 'edit.duplicate_plate': {
        const project = state.project;
        if (!edit || !project || state.tab !== 'prepare') return false;
        return go(() => edit.commit({ op: 'plate_duplicate', plate: project.plate ?? 1 }, { select: true }));
      }
      case 'edit.select_all':
        if (ears()) { ears().chooseAll(); return true; }
        return selectAll();
      case 'edit.deselect_all':
        if (!scene || state.tab !== 'prepare') return false;
        // A tool that is open is closed first (Escape, as the reference).
        if (edit && edit.escape()) return true;
        if (!scene.selection().size) return false;
        scene.select([]);
        return true;
      case 'view.fit':
        if (!onPlater()) return false;
        fit('part');
        return true;
      case 'view.perspective': case 'view.orthogonal':
        if (!scene) return false;
        scene.setPref('perspective', 'perspective', id === 'view.perspective');
        refresh(true);
        return true;
      case 'view.auto_perspective':
        if (!scene) return false;
        scene.setPref('autoPerspective', 'auto_perspective', !scene.prefs.autoPerspective);
        refresh(true);
        return true;
      case 'view.gcode_window':
        if (!scene || state.tab !== 'preview') return false;
        scene.toggleGcode();
        refresh(true);
        return true;
      case 'view.navigator':
        if (!scene) return false;
        scene.setPref('navigator', 'navigator', !scene.prefs.navigator);
        refresh(true);
        return true;
      case 'view.labels':
        if (!scene || !onPlater()) return false;
        scene.setPref('labels', 'labels', !scene.prefs.labels);
        refresh(true);
        return true;
      case 'view.center_of_mass':
        if (!scene || !onPlater()) return false;
        scene.setPref('masses', 'masses', !scene.prefs.masses);
        refresh(true);
        return true;
      case 'view.realistic':
        if (!scene || !onPlater()) return false;
        scene.setPref('realistic', 'realistic', !Prefs.flag('opengl_realistic_mode'));
        return true;
      case 'view.surface_collision':
        if (!scene || state.tab !== 'prepare') return false;
        scene.setPref('touching', 'touching', !scene.prefs.touching);
        refresh(true);
        return true;
      case 'view.overhang':
      case 'view.xray':
        if (!scene || state.tab !== 'prepare') return false;
        if (id === 'view.xray') scene.toggleXray();
        else scene.toggleOverhang();
        refresh(true);
        return true;
      case 'view.reset_layout': return go(SideColumns.reset);
      case 'view.compare': case 'view.compare_previous':
        return go(() => Compare.open(id === 'view.compare_previous'));
      case 'window.next': case 'window.previous':
        return go(() => cycleProject(id === 'window.next' ? 1 : -1));
      case 'calibration.pressure_advance': return go(Calib.pressureAdvance);
      case 'calibration.temperature': return go(Calib.temperature);
      case 'calibration.retraction': return go(Calib.retraction);
      case 'calibration.max_flowrate': return go(Calib.maxFlowrate);
      case 'calibration.vfa': return go(Calib.vfa);
      case 'calibration.stringing': return go(Calib.stringing);
      case 'calibration.ironing': return go(Calib.ironingFlow);
      case 'calibration.cornering': return go(Calib.cornering);
      case 'calibration.shaping_frequency': return go(() => Calib.inputShaping(false));
      case 'calibration.shaping_damping': return go(() => Calib.inputShaping(true));
      case 'calibration.pass1': return go(() => Calib.flowRate('flow_pass1'));
      case 'calibration.pass2': return go(() => Calib.flowRate('flow_pass2'));
      case 'calibration.yolo': return go(() => Calib.flowRate('flow_yolo'));
      case 'calibration.yolo_perfectionist': return go(() => Calib.flowRate('flow_yolo_perfectionist'));
      case 'calibration.flow_result': return go(() => CalibResult.open());
      case 'calibration.tutorial': return go(Calib.tutorial);
      case 'help.shortcuts': return go(showShortcuts);
      case 'help.config_folder': return go(() => showFolder('data'));
      case 'help.wizard': return go(() => openPrinterSelection({ wizard: true }));
      case 'app.about': case 'help.about': return go(showAbout);
      case 'app.preferences': return go(showPreferences);
      case 'app.costs': return go(CostsWindow.show);
      case 'view.mobile_hub': return go(MobileHub.show);
      default: return false;
    }
  }

  // ---- the keys ----

  const CLIPBOARD = ['edit.cut', 'edit.copy', 'edit.paste'];
  let keyedClip = null;
  const textChosen = () => !document.getSelection().isCollapsed;

  // Keys taken from a text field too: none of them is the field's.
  const ANYWHERE = new Set(['file.new', 'file.open', 'file.save', 'file.save_as', 'file.quit', 'window.next', 'window.previous']);

  function matches(bind, event) {
    if (Boolean(event.ctrlKey || event.metaKey) !== bind.command || event.altKey) return false;
    const key = bind.key;
    if (key === '?') return event.key === '?' || (event.shiftKey && event.code === 'Slash');
    if (event.shiftKey !== bind.shift) return false;
    if (/^[0-9]$/.test(key)) return event.code === `Digit${key}` || event.code === `Numpad${key}`;
    if (key === 'Delete') return event.key === 'Delete' || event.key === 'Backspace';
    if (key === ']') return event.key === ']' || event.key === '}';
    if (key === '[') return event.key === '[' || event.key === '{';
    if (key.length === 1) return event.key.toLowerCase() === key.toLowerCase();
    return event.key === key;
  }

  function keyed(event) {
    if (!tree) return null;
    const all = [];
    const walk = (items) => { for (const item of items) { if (item.bind) all.push(item); if (item.items) walk(item.items); } };
    walk(tree.menus);
    return all.find((item) => matches(item.bind, event)) || null;
  }

  document.addEventListener('keydown', (event) => {
    if (document.querySelector('dialog[open]')) return;
    // A menu that is open takes Escape first.
    if (event.key === 'Escape' && (!$('menu').hidden || openMenu)) return;
    if (forList(event)) return;
    const item = keyed(event);
    if (!item) return;
    // In the window the system's menu holds this key, and sends its id.
    if (tauri && item.accelerator) return;
    if (typingIn(event.target) && !ANYWHERE.has(item.id)) return;
    // Text selected: the clipboard's keys are the text's.
    if (CLIPBOARD.includes(item.id) && textChosen()) return;
    // Not built: its key does nothing, and nothing else has it. Whether
    // any other entry can be used is asked of the page as the key comes
    // (`run`), the menu's answer being a moment old.
    if (item.waits) {
      if (item.bind.command) event.preventDefault();
      return;
    }
    if (run(item.id)) {
      event.preventDefault();
      if (CLIPBOARD.includes(item.id)) keyedClip = { id: item.id, at: Date.now() };
    }
  }, true);

  // The menu's ids from the window's menu bar.
  if (tauri) tauri.event.listen('menu', (event) => run(String(event.payload)));

  // Cut, Copy and Paste of objects: their keys are read above where no
  // field has them and no text is selected; the window's Edit menu has
  // the system's own entries, which send the clipboard's events, read
  // here (once: not again for a key just read above).
  for (const kind of ['copy', 'cut', 'paste']) {
    document.addEventListener(kind, (event) => {
      if (typingIn(event.target) || (kind !== 'paste' && textChosen()) || document.querySelector('dialog[open]')) return;
      if (keyedClip && keyedClip.id === `edit.${kind}` && Date.now() - keyedClip.at < 500) { event.preventDefault(); return; }
      if (run(`edit.${kind}`)) event.preventDefault();
    });
  }

  // ---- the bar in a browser ----

  let openMenu = null;

  // While a menu is open it is left as it is, and drawn anew once it is
  // closed: what is under the pointer does not move.
  let stale = false;
  function draw() {
    const bar = $('menubar');
    if (!bar || !tree) return;
    if (openMenu) { stale = true; return; }
    stale = false;
    document.body.classList.add('has-menubar');
    bar.hidden = false;
    bar.replaceChildren(...tree.menus.map((menu) => {
      const button = el('button', { type: 'button', className: 'menubar-top', textContent: menu.label });
      button.dataset.id = menu.id;
      button.setAttribute('aria-haspopup', 'menu');
      button.setAttribute('aria-expanded', 'false');
      button.addEventListener('click', () => (openMenu === button ? closeMenus() : openTop(button, false)));
      button.addEventListener('pointerenter', () => { if (openMenu && openMenu !== button) openTop(button, false); });
      button.addEventListener('keydown', (event) => {
        if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') { event.preventDefault(); openTop(button, true); }
        if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') { event.preventDefault(); neighbour(button, event.key === 'ArrowRight' ? 1 : -1, false); }
      });
      return button;
    }));
  }

  function neighbour(button, step, focusInside) {
    const tops = [...$('menubar').querySelectorAll('.menubar-top')];
    const next = tops[(tops.indexOf(button) + step + tops.length) % tops.length];
    if (openMenu) openTop(next, focusInside); else next.focus();
  }

  function panels() { return [...document.querySelectorAll('.menubar-panel')]; }

  function closeMenus() {
    for (const panel of panels()) panel.remove();
    if (openMenu) openMenu.setAttribute('aria-expanded', 'false');
    openMenu = null;
    if (stale) draw();
  }

  // A menu's entries, in a panel under (or beside) what opened it.
  function panelOf(items, depth) {
    const panel = el('div', { className: 'menu menubar-panel' });
    panel.setAttribute('role', 'menu');
    panel.dataset.depth = depth;
    for (const item of items) {
      if (item.line) { panel.append(el('hr')); continue; }
      const off = item.enabled === false;
      const row = el('button', { type: 'button', className: 'menubar-item' });
      row.dataset.id = item.id;
      // A recent project's path is cut at its start, so its file name
      // stays in sight; it is whole in its tooltip.
      let label = item.label;
      if (item.path && label.length > 72) label = `${label.split(' ', 1)[0]} …${item.path.slice(-64)}`;
      row.append(el('span', { className: 'menubar-label', textContent: label }));
      if (item.key) row.append(el('span', { className: 'menubar-key', textContent: item.key }));
      if (item.items) {
        row.classList.add('has-sub');
        row.setAttribute('aria-haspopup', 'menu');
        row.append(el('span', { className: 'sub-mark' }));
      }
      if (item.checked !== null && item.checked !== undefined) {
        row.setAttribute('role', item.radio ? 'menuitemradio' : 'menuitemcheckbox');
        row.setAttribute('aria-checked', String(item.checked));
      } else {
        row.setAttribute('role', 'menuitem');
      }
      // Off, but its tooltip still comes up: what it waits for.
      if (off) row.setAttribute('aria-disabled', 'true');
      if (item.waits) row.classList.add('waits');
      if (item.tip) row.title = item.tip;
      if (item.path) row.title = item.missing ? `${item.path}\n${t('File is missing')}` : item.path;
      if (item.missing) row.classList.add('missing');
      const openSub = (focus) => {
        if (off) return;
        for (const deeper of panels().filter((one) => Number(one.dataset.depth) > depth)) deeper.remove();
        const sub = panelOf(item.items, depth + 1);
        document.body.append(sub);
        const at = row.getBoundingClientRect();
        const box = sub.getBoundingClientRect();
        const right = at.right + box.width + 4 <= window.innerWidth;
        sub.style.left = `${right ? at.right + 2 : Math.max(4, at.left - box.width - 2)}px`;
        sub.style.top = `${Math.max(4, Math.min(at.top - 4, window.innerHeight - box.height - 4))}px`;
        sub.from = row;
        if (focus) focusFirst(sub);
      };
      row.addEventListener('pointerenter', () => {
        for (const deeper of panels().filter((one) => Number(one.dataset.depth) > depth)) {
          if (deeper.from !== row) deeper.remove();
        }
        if (item.items && !panels().some((one) => one.from === row)) openSub(false);
      });
      row.addEventListener('click', () => {
        if (off) return;
        if (item.items) { openSub(true); return; }
        closeMenus();
        run(item.id);
      });
      row.addEventListener('keydown', (event) => {
        const rows = [...panel.querySelectorAll('.menubar-item')];
        const at = rows.indexOf(row);
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
          event.preventDefault();
          rows[(at + (event.key === 'ArrowDown' ? 1 : rows.length - 1)) % rows.length].focus();
        } else if (event.key === 'ArrowRight') {
          event.preventDefault();
          if (item.items) openSub(true); else neighbour(openMenu, 1, true);
        } else if (event.key === 'ArrowLeft') {
          event.preventDefault();
          if (depth > 0) { panel.remove(); if (panel.from) panel.from.focus(); } else neighbour(openMenu, -1, true);
        } else if (event.key === 'Escape') {
          event.preventDefault();
          event.stopPropagation();
          if (depth > 0) { panel.remove(); if (panel.from) panel.from.focus(); } else { const top = openMenu; closeMenus(); top.focus(); }
        } else if (event.key === 'Home' || event.key === 'End') {
          event.preventDefault();
          rows[event.key === 'Home' ? 0 : rows.length - 1].focus();
        }
      });
      panel.append(row);
    }
    return panel;
  }

  function focusFirst(panel) {
    const first = panel.querySelector('.menubar-item:not([aria-disabled="true"])') || panel.querySelector('.menubar-item');
    if (first) first.focus();
  }

  function openTop(button, focusInside) {
    const id = button.dataset.id;
    closeMenus();
    // The bar may have been drawn anew as the last menu closed.
    button = $('menubar').querySelector(`[data-id="${CSS.escape(id)}"]`) || button;
    const menu = tree && tree.menus.find((one) => one.id === id);
    if (!menu) return;
    openMenu = button;
    button.setAttribute('aria-expanded', 'true');
    const panel = panelOf(menu.items, 0);
    document.body.append(panel);
    const at = button.getBoundingClientRect();
    const box = panel.getBoundingClientRect();
    panel.style.left = `${Math.max(4, Math.min(at.left, window.innerWidth - box.width - 4))}px`;
    panel.style.top = `${at.bottom + 2}px`;
    panel.style.maxHeight = `${window.innerHeight - at.bottom - 8}px`;
    if (focusInside) focusFirst(panel); else button.focus();
  }

  document.addEventListener('pointerdown', (event) => {
    if (!openMenu) return;
    if (event.target.closest('.menubar-panel, #menubar')) return;
    closeMenus();
  });
  window.addEventListener('blur', () => closeMenus());
  window.addEventListener('resize', () => closeMenus());

  // ---- the windows the menu opens ----

  // "Keyboard Shortcuts" (KBShortcutsDialog.cpp): the reference's lists,
  // the keys as this system shows them; what is not built here is dimmed.
  async function showShortcuts() {
    const lists = await call('shortcuts');
    const dialog = $('shortcuts');
    $('shortcuts-title').textContent = lists.title;
    $('shortcuts-body').replaceChildren(...lists.sections.map((section) => el('section', {},
      el('h3', { className: 'caps', textContent: section.title }),
      el('dl', {}, ...section.rows.flatMap((row) => {
        const key = el('dt', { textContent: row.key });
        const does = el('dd', { textContent: row.does });
        if (!row.built) {
          key.className = 'off';
          does.className = 'off';
          does.title = 'not yet';
        }
        return [key, does];
      })))));
    dialog.showModal();
  }

  // "About EdgeSlicerRS".
  async function showAbout() {
    const item = find('app.about') || find('help.about');
    $('about-title').textContent = item ? item.label : 'EdgeSlicerRS';
    const { build } = await call('startup');
    $('about-build').hidden = !build;
    $('about-build').textContent = build ? `Build: ${build}` : '';
    $('about').showModal();
  }

  // "Preferences": of the reference's, what this app has (Preferences.cpp,
  // General: "Language"). Another language reloads the page in it.
  // Preferences: prefs.js draws the dialog from the session's description.
  function showPreferences() {
    return Prefs.show();
  }

  // How an entry's key is shown ("⌘K"), for the menus at a point; nothing where it has none.
  function keyOf(id) {
    const item = find(id);
    return (item && item.key) || '';
  }

  return { refresh, run, keyOf, pageState, exportSliced, exportStl, exportStls, exportStep, showFolder, get tree() { return tree; } };
})();

// The first menu, and again as the session changes (app.js `tick` calls
// `Menu.refresh` with each listing).
attempt(() => Menu.refresh(true));
MobileHub.watch();
