'use strict';

// The sidebar's printer list and "Select/Remove printers", as the
// reference has them (PresetComboBoxes.cpp `PlaterPresetComboBox::update`,
// Plater.cpp `update_nozzle_settings`, resources/web/guide/24 with
// js/printer_table.js and js/data_table.js). Loaded before app.js, whose
// `call`, `$`, `el`, `state` and the rest are used once the page runs.

// ---- pictures ----

// A printer model's picture, asked for once.
const covers = new Map();
function coverOf(vendor, model) {
  const key = `${vendor}\n${model}`;
  if (!covers.has(key)) {
    covers.set(key, call('printer_cover', { vendor, model }).then((answer) => answer.data, () => null));
  }
  return covers.get(key);
}

// Puts a model's picture in `box`, or leaves the grey stand-in.
async function showCover(box, vendor, model) {
  const key = `${vendor}\n${model}`;
  if (box.dataset.cover === key) return;
  box.dataset.cover = key;
  box.replaceChildren();
  const data = vendor && model ? await coverOf(vendor, model) : null;
  if (box.dataset.cover !== key || !data) return;
  const image = el('img', { alt: '', draggable: false, decoding: 'async' });
  image.addEventListener('error', () => image.remove());
  image.src = data;
  box.replaceChildren(image);
}

// ---- the sidebar's printer list ----

// The list: the project's own printer when it carries one
// ("Project-inside presets"), one row for each printer model added
// ("System presets"), and the entry that opens the printer selection;
// the person's own printer presets between ("User presets"), each by its
// name, "* " before the one in force with something set over it.
function showPrinterBlock() {
  const project = state.project;
  const listing = state.printers;
  const selected = listing.selected;
  const select = $('printer');
  const group = (label, options) => {
    const node = el('optgroup', { label });
    node.append(...options);
    return node;
  };
  const groups = [];
  let value = '';
  // What a row's picture is of, for the list (listbox) to show.
  const pictured = (option, model) => {
    if (model && model.vendor && model.model) Object.assign(option.dataset, { vendor: model.vendor, model: model.model });
    return option;
  };
  const onPreset = selected && selected.source === 'preset';
  const modified = Presets.on('printer')?.modified ?? false;
  // The project's own settings as a whole, and its printer presets kept
  // inside it, each by its name.
  const insideRows = [];
  if (project.has_settings) {
    const own = selected && selected.source === 'project';
    insideRows.push(pictured(new Option(listing.project_printer || 'The project names no printer', 'project'), own ? selected : null));
    if (own) value = 'project';
  }
  (listing.inside || []).forEach((preset, index) => {
    const on = onPreset && selected.machine === preset.name;
    const option = pictured(new Option(Presets.label(preset.name, on && modified), `i${index}`), preset);
    option.title = preset.name;
    if (on) value = option.value;
    insideRows.push(option);
  });
  if (insideRows.length) groups.push(group(t('Project-inside presets'), insideRows));
  const rows = listing.installed.map((model, index) => {
    const option = pictured(new Option(model.model, `m${index}`), model);
    if (model.brand !== model.vendor || !model.model.startsWith(model.brand)) option.title = model.brand;
    if (onPreset && !selected.inside && selected.vendor === model.vendor && selected.model === model.model) value = option.value;
    return option;
  });
  // A printer the project is on that is not among those added is still
  // the one in force: it is listed while it is.
  if (onPreset && !selected.added && !selected.user && !selected.inside) {
    rows.push(pictured(new Option(selected.model || selected.machine, 'current'), selected));
    value = 'current';
  }
  // A project on its own settings has no printer preset in force.
  const mine = (listing.user || []).map((preset, index) => {
    const option = pictured(new Option(Presets.label(preset.name, onPreset && selected.machine === preset.name && modified), `u${index}`), preset);
    option.title = preset.name;
    if (onPreset && selected.machine === preset.name) value = option.value;
    return option;
  });
  if (mine.length) groups.push(group(t('User presets'), mine));
  // A system printer in force with something set over it has the mark too.
  if (modified && onPreset && !selected.user && !selected.inside) {
    const row = rows.find((option) => option.value === value);
    if (row) row.text = Presets.label(row.text, true);
  }
  if (rows.length) groups.push(group(t('System presets'), rows));
  const none = new Option(listing.installed.length ? 'No printer selected' : 'No printer added', '');
  none.disabled = true;
  none.hidden = true;
  select.replaceChildren(none, ...groups, el('hr'), new Option(t('Select/Remove printers (system presets)'), 'wizard'),
    new Option(t('Create printer'), 'create'));
  select.value = value;
  select.dataset.shown = value;
  // The reference's tooltip: the preset's own name.
  select.title = (selected && selected.machine) || '';

  // The picture of the model the project is on, where it is known.
  const onModel = selected && selected.vendor && selected.model ? selected : null;
  for (const id of ['printer-cover', 'printer-folded-cover']) showCover($(id), onModel ? onModel.vendor : '', onModel ? onModel.model : '');
  // The printers that say what they hold: a U1's toolheads, a Bambu Lab
  // printer's AMS (Plater.cpp `update_filament_sync_button`).
  const ams = Boolean(onModel && onModel.vendor === 'BBL');
  // A U1 with multiACE: the spools loaded on that.
  const sync = $('filament-sync');
  const heads = Boolean(onModel && onModel.model === 'Snapmaker U1');
  const multiace = Boolean(onModel && state.settled.printer && state.settled.printer.virtual_tools);
  // A Creality K series with a connection to one: its CFS.
  const cfs = Boolean(onModel && onModel.vendor === 'Creality' && /^Creality (K[123]|SPARKX)/.test(onModel.model));
  sync.hidden = !(ams || heads || multiace || cfs);
  sync.dataset.from = ams ? 'ams' : (multiace ? 'multiace' : 'heads');
  if (ams) sync.title = t('Synchronize filament list from AMS');
  else if (cfs) sync.title = t('Sync filaments from CFS');
  else sync.title = multiace ? t('Read from multiACE') : t('Sync Filament Information');
  sync.setAttribute('aria-label', sync.title);
  // "Synchronize nozzle information": the same printers' (Plater.cpp
  // `m_printerinfo_syncbtn`).
  const nozzleSync = $('nozzle-sync');
  nozzleSync.hidden = !(ams || heads);
  nozzleSync.dataset.from = ams ? 'ams' : 'heads';
  nozzleSync.title = t('Synchronize nozzle information');
  nozzleSync.setAttribute('aria-label', nozzleSync.title);

  // Nozzles: the sizes the model has presets for, which pick among them;
  // on a printer with several nozzles, each of them as the preset has it.
  const printer = state.settled.printer;
  const entry = onPreset ? listing.installed.find((model) => model.vendor === selected.vendor && model.model === selected.model) : null;
  let variants = entry ? entry.variants.map((variant) => variant.variant) : [];
  if (selected && selected.variant && !variants.includes(selected.variant)) variants = [selected.variant, ...variants];
  const diameter = $('nozzle-diameter');
  fill(diameter, variants, selected ? selected.variant : null, variants.map((variant) => `${variant}mm`));
  diameter.disabled = !onPreset || variants.length < 2;
  const fitted = state.settled.nozzles;
  // A tile for each nozzle, one of a rack for each of its places; a printer
  // with one nozzle has its "Flow" instead.
  $('nozzle-title').textContent = fitted ? t('Nozzles') : t('Nozzle');
  $('nozzle-tiles').hidden = !fitted;
  $('nozzle-tiles').replaceChildren(...(fitted ? fitted.tiles : []).flatMap((tile, index) => (tile.rack
    ? Array.from({ length: Math.max(tile.rack.holds, tile.rack.sizes.length) }, (_, slot) => placeTile(fitted, tile, index, slot))
    : [nozzleTile(fitted, tile, index)])));
  // The size they all have stands on the nozzles' line where there are
  // tiles, beside the flow where there is one nozzle.
  const size = $('nozzle-diameter-row');
  size.title = fitted ? t('Diameter') : '';
  if (fitted) $('nozzle-settings').before(size); else $('nozzle-flow-row').before(size);
  const settings = $('nozzle-settings');
  settings.hidden = !fitted;
  settings.textContent = `${t('Settings')} ›`;
  settings.title = t('Extruder settings: the nozzle size and type of every extruder and rack slot in this project.');
  $('nozzles').hidden = !(printer && (variants.length || fitted));
  // One nozzle's flow; off where the printer takes no High Flow nozzle.
  const flow = printer && !fitted && state.settled.nozzle_flow;
  $('nozzle-flow-row').hidden = !flow;
  if (flow) {
    fill($('nozzle-flow'), flow.flows, flow.flow, flow.flows.map(flowName));
    $('nozzle-flow').disabled = flow.flows.length < 2;
  }
  nozzlesInShort = (fitted || flow || {}).summary || (selected && selected.variant) || '';
  showPrinterFolds();
}

// The nozzles in one line, as the session sums them up.
let nozzlesInShort = '';

// What the Printer section's two folds leave in sight: folded, its title
// is the printer's picture and name, with the rest in the tooltip, and the
// nozzles' line sums them up (Plater.cpp `update_printer_section_title`,
// `set_nozzle_section_collapsed`).
function showPrinterFolds() {
  const select = $('printer');
  const nozzles = $('nozzles').classList.contains('folded');
  $('nozzle-summary').hidden = !nozzles;
  $('nozzle-summary').textContent = nozzles ? nozzlesInShort : '';
  // A long one is cut short: whole in the tooltip.
  const line = $('nozzle-fold');
  line.title = [...(nozzles ? [nozzlesInShort] : []), t('Click to collapse / expand')].join('\n');
  if (nozzles) line.setAttribute('aria-label', `${$('nozzle-title').textContent}: ${nozzlesInShort}`); else line.removeAttribute('aria-label');
  const folded = $('s-printer').classList.contains('folded');
  const name = select.selectedOptions.length ? select.selectedOptions[0].text : '';
  const shown = folded && Boolean(name);
  const title = $('s-printer').querySelector('.fold-title');
  title.querySelector('.fold-word').hidden = shown;
  $('printer-folded').hidden = !shown;
  $('printer-folded-name').textContent = shown ? name : '';
  const about = [];
  if (shown) {
    about.push(select.title || name);
    const bed = $('bed').selectedOptions[0];
    if (bed) about.push(`${t('Bed type')}: ${bed.text}`);
    if (!$('nozzles').hidden) about.push(`${$('nozzle-title').textContent}: ${nozzlesInShort}`);
  }
  if (shown) title.setAttribute('aria-label', `${t('Printer')}: ${about.join(', ')}`);
  else title.removeAttribute('aria-label');
  title.title = [...about, t('Click to collapse / expand')].join('\n');
}

// The flow a place of a rack has where it names none (ToolSlots.cpp
// `extruder_rack_nozzles`).
const usualFlow = (tile) => (tile.flow === 'Hybrid' ? 'Standard' : tile.flow);

// A rack's places, "0.4", one of another flow than its extruder's
// "0.4:High Flow", one for 2.85 mm filament "0.4:TPU285".
const placesOf = (tile) => tile.rack.sizes.map((size, at) => (tile.rack.kinds[at] === usualFlow(tile) ? size : `${size}:${tile.rack.kinds[at]}`));

// The filaments set to a place of a rack that `filled` has not got.
function letGo(fitted, index, filled) {
  return fitted.pins.map((pin, at) => at + 1).filter((filament) => {
    const pin = fitted.pins[filament - 1];
    return (fitted.alone || fitted.by_hand[filament - 1] === index + 1)
      && ((pin.slot && pin.slot > filled.length) || ((pin.size || pin.kind)
        && !filled.some((place) => (!pin.size || place.size === pin.size) && (!pin.kind || place.kind === pin.kind))));
  });
}
const agreed = async (fitted, gone) => !gone.length || confirmBox(t('Extruder settings'),
  fitted.alone
    ? `Filament ${gone.join(', ')} is pinned to a rack nozzle size or slot that is no longer there. It will be put on a nozzle automatically instead.`
    : fmt(t("Filament %s is pinned to a rack nozzle size or slot that is no longer there. It will print on its side's own nozzle instead."), gone.join(', ')),
  t('Apply'), t('Keep editing'));
const rackArgs = (tile, filled) => filled.map(({ size, kind }) => (kind === usualFlow(tile) ? size : `${size}:${kind}`));

// Puts the nozzles `filled` in a rack, once it is agreed that the filaments
// set to one that goes are let go (ExtruderSettingsDialog.cpp
// `apply_nozzle_strip_edit`). Answers whether it was. `slot` had the focus.
async function putRack(fitted, tile, index, filled, slot = 0) {
  const gone = letGo(fitted, index, filled);
  if (!(await agreed(fitted, gone))) return false;
  await setNozzle({ nozzle: index + 1, rack: rackArgs(tile, filled) });
  // Last, as the sidebar is drawn again after each without a wait.
  for (const filament of gone) await Filaments.edit({ op: 'nozzle', filament, nozzle: index + 1 });
  focusTile(index, slot);
  return true;
}

// The tiles are made anew by a change: the keys go on from where they were.
function focusTile(index, slot = 0) {
  const all = $('nozzle-tiles').querySelectorAll(`[data-nozzle="${index + 1}"]`);
  if (all.length) all[Math.min(slot, all.length - 1)].focus();
}

// What an extruder is called in the window of its nozzles.
function extruderName(fitted, index) {
  if (fitted.alone) return t('Extruder');
  if (fitted.sides) return index ? t('Right extruder') : t('Left extruder');
  return fmt(t('Toolhead T%d'), index + 1);
}

// A size and a flow side by side; `empty` for a place that may be so.
function nozzleRow(fitted, { id, word, name, size, flow, flows, empty }) {
  const sizes = fitted.sizes.map((each) => new Option(`${each} mm`, each));
  const list = el('select', { id: `${id}-size` }, ...(empty ? [new Option(t('Empty'), '')] : []), ...sizes);
  list.value = size || '';
  const kind = el('select', { id: `${id}-flow` }, ...flows.map((each) => new Option(flowName(each), each)));
  kind.value = flow;
  kind.setAttribute('aria-label', `${name}: ${t('Flow')}`);
  const off = () => { kind.disabled = flows.length < 2 || !list.value; };
  off();
  list.addEventListener('change', off);
  const label = el('label', { htmlFor: list.id, textContent: word });
  return { list, kind, row: el('div', { className: 'card-row' }, label, list, kind) };
}

// The nozzles of every extruder in this project, those of a rack by its
// slots, each a size and a flow, set at once (ExtruderSettingsDialog.cpp).
// A rack's slots are filled in order: one left empty closes up.
async function extruderSettings() {
  const fitted = state.settled.nozzles;
  if (!fitted) return;
  const heads = fitted.tiles.map((tile, index) => {
    const name = extruderName(fitted, index);
    if (!tile.rack) {
      const flows = [...new Set([...fitted.flows, tile.flow])];
      const own = nozzleRow(fitted, { id: `extruder-${index + 1}`, word: name, name, size: tile.size, flow: tile.flow, flows });
      return { rows: [own], nodes: [own.row] };
    }
    const { sizes, kinds, holds, takes } = tile.rack;
    const usual = usualFlow(tile);
    const flows = [...new Set([...(takes || []), ...kinds, usual, ...(fitted.thick ? ['TPU285'] : [])])];
    const rows = Array.from({ length: Math.max(holds, sizes.length) }, (_, slot) => {
      const word = fmt(t('Nozzle %d'), slot + 1);
      return nozzleRow(fitted, { id: `rack-${index + 1}-${slot + 1}`, word, name: `${name}, ${word}`, size: sizes[slot], flow: kinds[slot] || usual, flows, empty: true });
    });
    return { rows, nodes: [el('h3', { textContent: `${name} (${t('nozzle rack')})` }), ...rows.map(({ row }) => row)] };
  });
  let sync = false;
  const synced = el('button', { type: 'button', textContent: t('Sync from printer'), hidden: $('nozzle-sync').hidden,
    title: t("Read the nozzles from the connected printer (the Device page's state; nothing is sent).") });
  synced.addEventListener('click', () => { sync = true; dialog.close('cancel'); });
  const racks = fitted.tiles.some((tile) => tile.rack);
  const dialog = el('dialog', { id: 'extruder-dialog', className: 'rack-dialog' },
    el('form', { method: 'dialog' },
      el('h2', { textContent: t('Extruder settings') }),
      el('div', { className: 'rack-head' },
        el('p', { className: 'np-note', textContent: t('The nozzles in this project. The printer preset is not changed.') }), synced),
      el('div', { className: 'rack-rows' }, ...heads.flatMap(({ nodes }) => nodes)),
      ...(racks ? [el('p', { className: 'np-note', textContent: fitted.thick
        ? 'A TPU285 nozzle takes 2.85 mm filament only. A filament prints with the values of the flow of its nozzle.'
        : 'A filament prints with the values of the flow of its nozzle.' })] : []),
      el('div', { className: 'row end' },
        el('button', { type: 'submit', value: 'ok', className: 'primary', textContent: t('OK') }),
        el('button', { type: 'submit', value: 'cancel', textContent: t('Cancel') }))));
  document.body.append(dialog);
  for (const { rows } of heads) for (const { list, kind } of rows) { listbox(list); listbox(kind); }
  try {
    for (;;) {
      dialog.returnValue = 'cancel';
      const answered = new Promise((resolve) => { dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), { once: true }); });
      dialog.showModal();
      const taken = await answered;
      if (sync) { await syncNozzles(); return; }
      if (!taken) return;
      let bare = null;
      let changed = false;
      const gone = [];
      const nozzles = heads.map(({ rows }, index) => {
        const tile = fitted.tiles[index];
        const filled = rows.filter(({ list }) => list.value).map(({ list, kind }) => ({ size: list.value, kind: kind.value }));
        if (!tile.rack) {
          const [{ size, kind: flow }] = filled;
          changed ||= size !== tile.size || flow !== tile.flow;
          return { size, flow };
        }
        if (!filled.length) bare ||= tile;
        const next = rackArgs(tile, filled);
        if (next.join() === placesOf(tile).join()) return {};
        changed = true;
        gone.push(...letGo(fitted, index, filled).map((filament) => ({ filament, nozzle: index + 1 })));
        return { rack: next };
      });
      if (bare) {
        await confirmBox(t('Extruder settings'), `${bare.name}: an extruder needs a nozzle`, t('OK'), '');
        continue;
      }
      if (!changed) return;
      if (!(await agreed(fitted, gone.map(({ filament }) => filament)))) continue;
      const args = nozzles.length > 1 ? { nozzles } : { nozzle: 1, ...nozzles[0] };
      await nozzlesChanged(call('nozzle_set', { project: activeId(), ...args }));
      // Last, as the sidebar is drawn again after each without a wait.
      for (const { filament, nozzle } of gone) await Filaments.edit({ op: 'nozzle', filament, nozzle });
      return;
    }
  } finally {
    dialog.remove();
  }
}

// What a nozzle's flow is called (ExtruderSettingsDialog.cpp
// `nozzle_type_name`) and, on its tile, in short (NozzleStripModel.cpp
// `nozzle_flow_short`).
const flowName = (flow) => (flow === 'High Flow' ? t('High Flow') : flow === 'Standard' ? t('Standard') : flow);
const FLOW_SHORT = { Standard: 'Std', 'High Flow': 'HF', 'TPU High Flow': 'TPU', 'E3D High Flow': 'E3D' };
const flowShort = (flow) => FLOW_SHORT[flow] || flow;

// One nozzle of several: its name, size and flow, a dot in the colour of
// each filament that prints from it, and a menu that sets it in this
// project (Plater.cpp `refresh_nozzle_strip`, `on_nozzle_tile_clicked`).
function nozzleTile(fitted, tile, index) {
  const set = (change) => () => attempt(() => setNozzle({ nozzle: index + 1, ...change }));
  return tileButton({
    index, label: tile.label, size: tile.size, flow: tile.flow, own: tile.own,
    about: `${tile.name}: ${tile.size} mm, ${flowName(tile.flow)}`, filaments: tile.filaments,
    menu: () => [
      ...fitted.sizes.map((size) => [`${size} mm`, set({ size }), { checked: size === tile.size }]),
      null,
      ...fitted.flows.map((flow) => [flowName(flow), set({ flow }), { checked: flow === tile.flow }]),
    ],
  });
}

// One place of a rack, "R3" (NozzleStripModel.cpp `nozzle_strip_tiles`): a
// nozzle of its own size and flow, or empty. The places are filled in
// order: one set past the last goes in the first that is empty, one
// emptied closes up (`nozzle_strip_edit_tile`). Filaments are shown on it
// where it is known before slicing that they print there; the reference
// shows those it will share out on the first place that fits.
function placeTile(fitted, tile, index, slot) {
  const { sizes, kinds, takes, filaments } = tile.rack;
  const usual = usualFlow(tile);
  const held = sizes.map((size, at) => ({ size, kind: kinds[at] }));
  const own = held[slot];
  const offered = [...new Set([...(takes || []), usual, ...(own ? [own.kind] : []), ...(fitted.thick ? ['TPU285'] : [])])];
  const put = (place) => () => attempt(() => {
    const next = held.slice();
    if (!place) next.splice(slot, 1);
    else if (own) next[slot] = place;
    else next.push(place);
    return putRack(fitted, tile, index, next, Math.min(slot, next.length - 1));
  });
  const name = fitted.alone ? t('Extruder') : tile.name;
  const where = `${name} ${fmt(t('slot %d'), slot + 1)}`;
  const label = fitted.alone ? String(slot + 1) : `${tile.label}${fitted.sides ? '' : '.'}${slot + 1}`;
  return tileButton({
    index, label, size: own ? own.size : '–', flow: own ? own.kind : '', empty: !own,
    about: own ? `${where}: ${own.size} mm, ${flowName(own.kind)}` : `${where}: ${t('empty')}`,
    filaments: (own && filaments[slot]) || [],
    menu: () => [
      ...fitted.sizes.map((size) => [`${size} mm`, put({ size, kind: own ? own.kind : usual }), { checked: Boolean(own) && size === own.size }]),
      ...(own && held.length > 1 ? [[t('Empty slot'), put(null)]] : []),
      ...(own && offered.length > 1 ? [null, ...offered.map((kind) => [flowName(kind), put({ size: own.size, kind }), { checked: kind === own.kind }])] : []),
    ],
  });
}

function tileButton({ index, label, size, flow, own = false, empty = false, about: first, filaments, menu }) {
  const colours = (state.project && state.project.colours) || [];
  const about = [first];
  if (filaments.length) about.push(fmt(t('Filaments on this nozzle: %s'), filaments.join(', ')));
  about.push(t('Click to change the nozzle.'));
  const node = el('button', { type: 'button', className: `nozzle-tile${own ? ' own' : ''}${empty ? ' empty' : ''}`, title: about.join('\n') },
    el('small', { textContent: label }),
    el('b', { textContent: size }),
    el('i', { textContent: flowShort(flow) }),
    el('span', { className: 'dots' }, ...filaments.map((filament) => el('span', { style: `background:${dotColour(colours[filament - 1])}` }))));
  node.dataset.nozzle = index + 1;
  node.setAttribute('aria-haspopup', 'menu');
  node.setAttribute('aria-label', about.slice(0, -1).join('. '));
  node.addEventListener('click', () => {
    const box = node.getBoundingClientRect();
    showMenu(box.left, box.bottom + 4, [
      ...menu(),
      null,
      [`${t('Extruder settings')}…`, () => attempt(extruderSettings)],
      ...($('nozzle-sync').hidden ? [] : [[t('Sync from printer'), () => attempt(syncNozzles)]]),
    ]);
  });
  return node;
}
const dotColour = (colour) => (/^#[0-9a-f]{6}/i.test(colour || '') ? colour.slice(0, 7) : 'var(--text-3)');

// Which process each nozzle prints with, under the plate's own (Tab.cpp
// `create_tool_selector`): the plate's, or the one picked for its size,
// until one is chosen from those made for the nozzle. On nozzles of one
// size it is there while "Process per nozzle…" is open, or one is chosen.
function showNozzleProcesses() {
  const box = $('nozzle-processes');
  const fitted = state.settled.nozzles;
  const tiles = fitted ? fitted.tiles : [];
  const shown = tiles.some((tile) => tile.process) && (fitted.mixed || toolsOpen());
  const dropped = fitted ? fitted.dropped : [];
  const replaced = fitted ? fitted.replaced : null;
  box.hidden = !shown && !dropped.length && !replaced;
  if (box.hidden) { box.replaceChildren(); return; }
  const parts = [];
  const head = el('div', { className: 'np-head' }, el('span', { id: 'nozzle-processes-title', textContent: t('Process per nozzle') }));
  parts.push(head);
  if (fitted.mixed && [...tiles, ...fitted.rack_sizes].some(ownTool)) {
    const reset = el('button', { type: 'button', className: 'quiet', textContent: TOOL_WORDS.reset });
    reset.addEventListener('click', () => attempt(resetTools));
    head.append(reset);
  }
  // A rack's other sizes each print with a process of their own.
  if (shown) {
    parts.push(...tiles.flatMap((tile, index) => [
      nozzleProcess(tile, String(index + 1), { nozzle: index + 1 }),
      ...fitted.rack_sizes.filter((place) => place.process && place.nozzle === index + 1)
        .map((place) => nozzleProcess(place, `${place.nozzle}:${place.size}`, { nozzle: place.nozzle, size: Number(place.size) })),
    ]));
  }
  if (shown && fitted.by_hand_only && fitted.mixed) {
    parts.push(el('p', { className: 'np-note warn', textContent: NOZZLE_WORDS.byHand }));
  }
  if (replaced) parts.push(el('p', { className: 'np-note', role: 'status', textContent: replaced }));
  for (const gone of dropped) {
    parts.push(el('p', { className: 'np-note', role: 'status', textContent: fmt(NOZZLE_WORDS.dropped, gone.nozzle, gone.process) }));
  }
  box.replaceChildren(...parts);
}
const NOZZLE_WORDS = {
  byHand: 'With nozzles of two sizes the plate can be sliced only once every filament is put on a nozzle: "Print on" in the menu of its row.',
  dropped: '%s: "%s" was taken off, as it is not made for this nozzle size.',
  lays: 'Layers of about %s mm beside a finer nozzle',
  plates: 'Prints the plate\'s layers, not its own of %s mm',
};

// The row of a nozzle, or of another size in its rack: `key` tells it from
// the others, `where` is what it is set by.
function nozzleProcess(tile, key, where) {
  const { process } = tile;
  const label = el('span', { className: 'np-nozzle' }, el('small', { textContent: tile.label }), el('b', { textContent: tile.size }));
  label.title = `${tile.name}: ${tile.size} mm`;
  const row = el('div', { className: 'np-row' }, label);
  row.dataset.nozzle = key;
  const offered = process.inside.length + process.user.length + process.choices.length;
  const automatic = process.plate || process.picked === null ? t("The plate's process") : process.picked;
  if (!process.name && !offered) {
    row.append(el('span', { className: 'np-plain error', textContent: t('No process fits this nozzle size') }));
    return row;
  }
  // What the slice takes when none is chosen comes first; the one picked
  // is listed again under its name, which lays its own layers.
  const list = el('select', { ariaLabel: `${t('Process per nozzle')}, ${tile.name}` });
  Presets.fillList(list, {
    inside: process.inside, user: process.user, system: process.choices,
    favorites: process.favorites, favoritesTitle: t('Favorite process presets'), favKind: 'process',
  });
  list.prepend(new Option(process.name ? automatic : t('No process fits this nozzle size'), ''));
  list.disabled = !offered;
  list.value = process.chosen ? process.name : '';
  list.title = process.name || '';
  list.addEventListener('change', () => attempt(async () => {
    try {
      await nozzlesChanged(call('nozzle_set', { project: activeId(), ...where, process: list.value }));
    } catch (error) {
      showNozzleProcesses();
      throw error;
    }
    const again = $('nozzle-processes').querySelector(`[data-nozzle="${key}"] [role="combobox"]`);
    if (again) again.focus();
  }));
  const field = el('span', { className: 'np-field' }, list);
  row.append(field);
  listbox(list);
  let note = '';
  if (!process.chosen && process.picked) note = t('Picked for its size');
  else if (process.layers) note = fmt(process.lays ? NOZZLE_WORDS.lays : NOZZLE_WORDS.plates, process.layers);
  if (note) field.append(el('small', { className: 'np-picked', textContent: note }));
  return row;
}

// Reads anew what the nozzles print with, after a setting that decides it
// (the layer height). A process that no longer fits is taken off by it. So
// after a change for one nozzle, which its chip marks.
async function refreshNozzleProcesses() {
  const fitted = state.settled && state.settled.nozzles;
  if (!fitted || !(shownTool() || fitted.mixed || fitted.tiles.some(ownTool))) return;
  const id = activeId();
  const settled = await call('settled', { project: id });
  if (id !== activeId()) return;
  state.settled = settled;
  showNozzleProcesses();
  if (!objectsMode.on) showTools(processPages);
}

async function nozzlesChanged(asked) {
  const project = await asked;
  if (project.id !== activeId()) return;
  state.project = project;
  await showSidebar();
  await showStage();
  await refreshStrip();
}

async function setNozzle(change) {
  const id = activeId();
  await nozzlesChanged(call('nozzle_set', { project: id, ...change }));
  if (id !== activeId()) return;
  focusTile(change.nozzle - 1);
}

// The nozzles of the Bambu Lab printer picked in Device or of the U1
// connected to, taken for the project's (Plater.cpp
// `sync_nozzle_sizes_from_bambu_printer`, `m_printerinfo_syncbtn`).
async function syncNozzles() {
  const project = activeId();
  const title = $('nozzle-sync').dataset.from === 'ams' ? t('Sync nozzle sizes') : t('Note');
  let answer = await call('nozzle_sync', { project });
  // Nozzles no preset has together: which size the preset is to be of.
  while (answer.pick) {
    const { sizes } = answer.pick;
    const picked = await confirmBox(answer.pick.title, answer.pick.text, t('OK'), t('Cancel'),
      sizes.map((size) => `${t('Nozzle')}: ${size}mm`));
    if (picked === null) return;
    answer = await call('nozzle_sync', { project, base: sizes[picked] });
  }
  if (answer.problem) {
    await inform(title, answer.problem);
    return;
  }
  if (answer.changed) await nozzlesChanged(answer.project);
  await inform(title, answer.said.join('\n'));
}

// Puts the project shown on a printer and shows what came of it: the
// process, the filaments, the bed type and the bed all follow.
async function selectPrinter(args) {
  const id = activeId();
  let project;
  try {
    project = await call('printer_select', { project: id, ...args });
  } catch (error) {
    // What cannot be selected is said, and the list goes back.
    showPrinterBlock();
    throw error;
  }
  if (project.id !== activeId()) return;
  state.project = project;
  say('');
  await showSidebar();
  await showStage();
  await refreshStrip();
}

async function printerPicked() {
  const select = $('printer');
  const value = select.value;
  if (value === 'wizard') {
    // Not a printer: the list stays on the one it was on.
    select.value = select.dataset.shown;
    await openPrinterSelection();
  } else if (value === 'create') {
    // "Create printer" opens "Create Printer/Nozzle" (Plater.cpp `create_printer_preset`).
    select.value = select.dataset.shown;
    await Setup.openCreatePrinter();
  } else if (value === 'project') {
    // Its own settings, the bed type among them.
    await setProject({ source: 'project', bed_type: null });
  } else if (value.startsWith('m') || value.startsWith('u') || value.startsWith('i')) {
    // What is set over the printer it leaves is asked about first.
    const answer = await Presets.beforeLeaving('printer', 1, select.selectedOptions[0] ? select.selectedOptions[0].label : '');
    if (answer === null) {
      select.value = select.dataset.shown;
      return;
    }
    if (value.startsWith('u') || value.startsWith('i')) {
      const preset = (value.startsWith('u') ? state.printers.user : state.printers.inside)[Number(value.slice(1))];
      await selectPrinter({ vendor: preset.vendor, machine: preset.name });
    } else {
      const model = state.printers.installed[Number(value.slice(1))];
      await selectPrinter({ vendor: model.vendor, model: model.model });
    }
  }
}

// ---- "Select/Remove printers" ----

const ptColumns = [
  { key: 'enabled', label: 'Enabled', filter: 'set', cls: 'check',
    text: (row) => (row.enabled ? 'Enabled' : 'Not enabled'), rank: (row) => (row.enabled ? 0 : 1) },
  { key: 'icon', label: '', cls: 'icon' },
  { key: 'brand', label: 'Brand', filter: 'set', find: true, text: (row) => row.brand },
  { key: 'name', label: 'Model', filter: 'text', text: (row) => row.name },
  { key: 'x', label: 'X mm', filter: 'range', cls: 'num', tip: 'Bed width, from the printer\'s default (0.4 mm nozzle) preset' },
  { key: 'y', label: 'Y mm', filter: 'range', cls: 'num', tip: 'Bed depth, from the printer\'s default (0.4 mm nozzle) preset' },
  { key: 'z', label: 'Z mm', filter: 'range', cls: 'num', tip: 'Printable height, from the printer\'s default (0.4 mm nozzle) preset' },
  { key: 'toolheads', label: 'Toolheads', filter: 'set', cls: 'num', tip: 'Number of extruders / toolheads',
    text: (row) => (row.toolheads === null ? '—' : String(row.toolheads)) },
];

const pt = {
  rows: [],
  view: [],
  search: '',
  // The column sorted by and which way: 1 up, -1 down, 0 the order given.
  sort: { key: null, way: 0 },
  // By column: a set of the values shown, a text, or { min, max }.
  filters: new Map(),
  pop: null,
  // The setup wizard (Help > "Setup Wizard", the first run): "Next" goes
  // on to "Filament Selection", which keeps both (setup.js).
  wizard: false,
};

const ptCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const ptSize = (value) => {
  if (value === null || value === undefined) return '—';
  const whole = Math.round(value);
  return Math.abs(value - whole) < 0.1 ? String(whole) : value.toFixed(1);
};
const ptText = (column, row) => (column.text ? column.text(row) : ptSize(row[column.key]));

function ptMatches(row) {
  const words = pt.search.toLowerCase().match(/\S+/g) || [];
  if (!words.every((word) => row.hay.includes(word))) return false;
  for (const [key, filter] of pt.filters) {
    const column = ptColumns.find((known) => known.key === key);
    if (column.filter === 'set') {
      // Whether a printer is enabled is filtered as it was when the
      // filter was set, so a row does not leave as it is ticked.
      const value = key === 'enabled' ? (row.wasEnabled ? 'Enabled' : 'Not enabled') : column.text(row);
      if (!filter.has(value)) return false;
    } else if (column.filter === 'text') {
      if (!row.name.toLowerCase().includes(filter.toLowerCase())) return false;
    } else {
      const value = row[key];
      if (value === null || value === undefined) return false;
      if (filter.min !== null && value < filter.min) return false;
      if (filter.max !== null && value > filter.max) return false;
    }
  }
  return true;
}

function ptSorted(rows) {
  const { key, way } = pt.sort;
  if (!key || !way) return rows;
  const column = ptColumns.find((known) => known.key === key);
  const sorted = [...rows];
  sorted.sort((a, b) => {
    let order;
    if (column.rank) order = column.rank(a) - column.rank(b);
    else if (column.filter === 'text' || key === 'brand') order = ptCollator.compare(column.text(a), column.text(b));
    else {
      // A printer without the value comes last either way.
      const [x, y] = [a[key], b[key]];
      if (x === null || y === null) return (x === null) - (y === null) || a.order - b.order;
      order = x - y;
    }
    return order * way || a.order - b.order;
  });
  return sorted;
}

// The pictures of the rows in sight, and no others.
let ptSeen = null;

function ptRender() {
  ptClosePop();
  const filtered = pt.search.trim() !== '' || pt.filters.size > 0;
  pt.view = ptSorted(pt.rows.filter(ptMatches));

  $('pt-head').replaceChildren(...ptColumns.map((column) => {
    const cell = el('th', { className: column.cls || '' });
    if (!column.label) return cell;
    const sorting = pt.sort.key === column.key ? pt.sort.way : 0;
    cell.setAttribute('aria-sort', sorting > 0 ? 'ascending' : sorting < 0 ? 'descending' : 'none');
    const title = el('button', { type: 'button', className: 'th-sort', title: column.tip ? `${column.tip}\nClick to sort` : 'Click to sort' },
      column.label, el('span', { className: 'th-way', textContent: sorting > 0 ? ' ▲' : sorting < 0 ? ' ▼' : '' }));
    title.addEventListener('click', () => {
      // Up, down, then back to the order given.
      const next = pt.sort.key !== column.key ? 1 : pt.sort.way === 1 ? -1 : pt.sort.way === -1 ? 0 : 1;
      pt.sort = { key: next ? column.key : null, way: next };
      ptRender();
    });
    const funnel = el('button', { type: 'button', className: `th-filter${pt.filters.has(column.key) ? ' on' : ''}`, title: `Filter ${column.label}` });
    funnel.setAttribute('aria-label', `Filter ${column.label}`);
    funnel.setAttribute('aria-haspopup', 'dialog');
    funnel.innerHTML = '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M1,1.5h10L7.2,6.2v4.3L4.8,9.3V6.2Z"/></svg>';
    funnel.addEventListener('click', (event) => { event.stopPropagation(); ptOpenPop(column, funnel); });
    cell.append(title, funnel);
    return cell;
  }));

  if (ptSeen) ptSeen.disconnect();
  ptSeen = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      ptSeen.unobserve(entry.target);
      showCover(entry.target, entry.target.dataset.vendor, entry.target.dataset.model);
    }
  }, { root: $('pt-scroll'), rootMargin: '200px' });

  $('pt-body').replaceChildren(...pt.view.map((row) => {
    const box = el('input', { type: 'checkbox', checked: row.enabled });
    box.setAttribute('aria-label', `Enable ${row.name}`);
    const picture = el('span', { className: 'cover' });
    if (row.cover) {
      picture.dataset.vendor = row.vendor;
      picture.dataset.model = row.model;
      ptSeen.observe(picture);
    }
    const line = el('tr', { className: row.enabled ? 'on' : '' },
      el('td', { className: 'check' }, box),
      el('td', { className: 'icon' }, picture),
      ...ptColumns.slice(2).map((column) => {
        const text = ptText(column, row);
        return el('td', { className: `${column.cls || ''}${text === '—' ? ' na' : ''}`, textContent: text, title: column.cls ? '' : text });
      }));
    // A click anywhere on the row ticks or unticks it.
    line.addEventListener('click', (event) => {
      if (event.target !== box) box.checked = !box.checked;
      row.enabled = box.checked;
      line.classList.toggle('on', row.enabled);
      $('pt-error').hidden = true;
      ptCount();
    });
    return line;
  }));
  $('pt-none').hidden = pt.view.length > 0;

  // The search and filters in force, each to take away.
  const chips = [...pt.filters].map(([key, filter]) => {
    const column = ptColumns.find((known) => known.key === key);
    let said;
    if (column.filter === 'set') said = [...filter].join(', ');
    else if (column.filter === 'text') said = `contains "${filter}"`;
    else said = [filter.min !== null ? `≥ ${filter.min}` : '', filter.max !== null ? `≤ ${filter.max}` : ''].filter(Boolean).join(', ');
    const remove = el('button', { type: 'button', className: 'icon', title: 'Remove this filter', textContent: '✕' });
    remove.setAttribute('aria-label', `Remove the filter on ${column.label}`);
    remove.addEventListener('click', () => { pt.filters.delete(key); ptRender(); });
    return el('span', { className: 'chip' }, el('span', { className: 'chip-key', textContent: `${column.label}:` }), ` ${said} `, remove);
  });
  if (filtered) {
    const clear = el('button', { type: 'button', className: 'link', textContent: 'Clear search and filters' });
    clear.addEventListener('click', () => { pt.search = ''; $('pt-search').value = ''; pt.filters.clear(); ptRender(); });
    chips.push(clear);
  }
  $('pt-chips').replaceChildren(...chips);
  $('pt-chips').hidden = chips.length === 0;
  ptCount();
}

function ptCount() {
  const filtered = pt.search.trim() !== '' || pt.filters.size > 0;
  const on = pt.rows.filter((row) => row.enabled).length;
  const [n, shown] = [pt.rows.length, pt.view.length];
  $('pt-count').textContent = filtered ? `${shown} of ${n} shown · ${on} enabled` : `${n} printers · ${on} enabled`;
  $('pt-scope').textContent = filtered ? `All / Clear all: the ${shown} shown` : 'All / Clear all: every printer';
  const shownOn = pt.view.filter((row) => row.enabled).length;
  const tip = `Applies to the ${shown} printers shown by the search and filters (${shownOn} of them enabled)`;
  $('pt-all').title = tip;
  $('pt-clear').title = tip;
}

// "All" and "Clear all" act on the rows shown.
function ptSetShown(on) {
  for (const row of pt.view) row.enabled = on;
  $('pt-error').hidden = true;
  const at = $('pt-scroll').scrollTop;
  ptRender();
  $('pt-scroll').scrollTop = at;
}

function ptClosePop() {
  $('pt-pop').hidden = true;
  $('pt-pop').replaceChildren();
  pt.pop = null;
}

// A column's filter: the values to show, a text the model contains, or
// the least and the most of a size.
function ptOpenPop(column, anchor) {
  if (pt.pop === column.key) { ptClosePop(); return; }
  const pop = $('pt-pop');
  const apply = (filter) => {
    if (filter === null) pt.filters.delete(column.key); else pt.filters.set(column.key, filter);
    if (column.key === 'enabled') for (const row of pt.rows) row.wasEnabled = row.enabled;
    ptRender();
  };
  const parts = [el('h3', { textContent: `Filter ${column.label}` })];
  if (column.filter === 'set') {
    const values = [...new Set(pt.rows.map((row) => column.text(row)))];
    if (column.key === 'enabled') values.sort((a, b) => (a === 'Enabled' ? -1 : 1) - (b === 'Enabled' ? -1 : 1));
    else values.sort(ptCollator.compare);
    const now = pt.filters.get(column.key);
    const boxes = values.map((value) => {
      const box = el('input', { type: 'checkbox', checked: !now || now.has(value) });
      box.dataset.value = value;
      return el('label', {}, box, value);
    });
    const list = el('div', { className: 'check-list' }, ...boxes);
    const take = () => {
      const ticked = [...list.querySelectorAll('input')].filter((box) => box.checked).map((box) => box.dataset.value);
      apply(ticked.length === values.length ? null : new Set(ticked));
    };
    const every = (on) => () => {
      // Those in sight, when the list is searched.
      for (const label of list.children) if (!label.hidden) label.querySelector('input').checked = on;
    };
    if (column.find) {
      const find = el('input', { type: 'search', placeholder: 'Find…' });
      find.setAttribute('aria-label', `Find a ${column.label.toLowerCase()}`);
      find.addEventListener('input', () => {
        const wanted = find.value.trim().toLowerCase();
        for (const label of list.children) label.hidden = !label.textContent.toLowerCase().includes(wanted);
      });
      parts.push(find);
    }
    const all = el('button', { type: 'button', className: 'link', textContent: 'Select all' });
    const no = el('button', { type: 'button', className: 'link', textContent: 'Select none' });
    all.addEventListener('click', every(true));
    no.addEventListener('click', every(false));
    const ok = el('button', { type: 'button', className: 'primary', textContent: t('OK') });
    ok.addEventListener('click', take);
    parts.push(el('div', { className: 'row' }, all, no), list, el('div', { className: 'row end' }, ok));
  } else if (column.filter === 'text') {
    const input = el('input', { type: 'text', placeholder: 'Contains…', value: pt.filters.get(column.key) || '' });
    input.setAttribute('aria-label', `${column.label} contains`);
    const take = () => apply(input.value.trim() === '' ? null : input.value.trim());
    input.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); take(); } });
    const ok = el('button', { type: 'button', className: 'primary', textContent: t('OK') });
    ok.addEventListener('click', take);
    parts.push(input, el('div', { className: 'row end' }, ok));
  } else {
    const now = pt.filters.get(column.key) || { min: null, max: null };
    const least = el('input', { type: 'number', min: 0, step: 'any', value: now.min === null ? '' : now.min });
    const most = el('input', { type: 'number', min: 0, step: 'any', value: now.max === null ? '' : now.max });
    const read = (input) => (input.value.trim() === '' || !Number.isFinite(Number(input.value)) ? null : Number(input.value));
    const take = () => {
      const [min, max] = [read(least), read(most)];
      apply(min === null && max === null ? null : { min, max });
    };
    for (const input of [least, most]) {
      input.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); take(); } });
    }
    const ok = el('button', { type: 'button', className: 'primary', textContent: t('OK') });
    ok.addEventListener('click', take);
    parts.push(el('label', {}, 'At least', least), el('label', {}, 'At most', most),
      el('p', { className: 'quiet', textContent: 'In mm. Printers without this value are hidden while a limit is set.' }),
      el('div', { className: 'row end' }, ok));
  }
  pop.replaceChildren(...parts);
  pop.hidden = false;
  pt.pop = column.key;
  // Under its funnel, inside the dialog.
  const frame = $('printers-dialog').getBoundingClientRect();
  const from = anchor.getBoundingClientRect();
  const box = pop.getBoundingClientRect();
  pop.style.left = `${Math.max(8, Math.min(from.left - frame.left, frame.width - box.width - 8))}px`;
  pop.style.top = `${from.bottom - frame.top + 4}px`;
  const first = pop.querySelector('input');
  if (first) first.focus();
}

async function openPrinterSelection(options = {}) {
  const dialog = $('printers-dialog');
  if (dialog.open) return;
  // Each time at its own size, as the reference makes the dialog anew; a drag lasts while it is open.
  dialog.style.width = '';
  dialog.style.height = '';
  pt.wizard = Boolean(options.wizard);
  // The guide's printer page has "Next" (page 21); alone it has "Confirm" (page 24).
  $('pt-confirm').textContent = pt.wizard ? t('Next') : t('Confirm');
  const catalogue = await call('printer_catalogue');
  pt.rows = catalogue.models.map((model, order) => ({
    ...model,
    order,
    wasEnabled: model.enabled,
    hay: `${model.brand}\u0000${model.vendor}\u0000${model.name}`.toLowerCase(),
  }));
  pt.search = '';
  pt.sort = { key: null, way: 0 };
  pt.filters.clear();
  $('pt-search').value = '';
  $('pt-error').hidden = true;
  $('pt-unread').hidden = catalogue.unread.length === 0;
  $('pt-unread').textContent = catalogue.unread.length
    ? `Not listed, because their profiles could not be read: ${catalogue.unread.join('; ')}`
    : '';
  ptRender();
  dialog.showModal();
  $('pt-scroll').scrollTop = 0;
  $('pt-search').focus();
}

// The printers added have changed: every project is shown on the
// printer it is on now, and a project that was moved is named.
async function printersChanged(answer) {
  for (const moved of answer.switched) {
    const mine = state.kept.get(moved.project);
    if (mine) mine.thumbKey = '';
  }
  await showProject();
  await refreshStrip();
  say(answer.switched.map((moved) =>
    `"${moved.name}" is now on ${moved.to}: ${moved.from} is no longer among the printers added.`).join(' '));
}

async function ptConfirm() {
  const models = pt.rows.filter((row) => row.enabled).map((row) => ({ vendor: row.vendor, model: row.model }));
  if (pt.wizard && models.length) {
    // Nothing is kept until "Finish" on the filament page.
    $('printers-dialog').close();
    await Setup.openFilamentSelection(models);
    return;
  }
  let answer;
  try {
    answer = await call('printers_save', { project: activeId(), models });
  } catch (error) {
    // "At least one printer must be selected.", or what went wrong.
    $('pt-error').textContent = error.message;
    $('pt-error').hidden = false;
    return;
  }
  $('printers-dialog').close();
  await printersChanged(answer);
}

// Closed without confirming. On a first run, with no printer added, the
// reference adds its usual one so there is a printer to slice for.
async function ptCancel() {
  $('printers-dialog').close();
  if (state.printers && state.printers.first_run) {
    await printersChanged(await call('printers_default', { project: activeId() }));
  }
}

// With no printer added, the selection opens by itself, as the
// reference's setup does on its first run.
async function firstRun() {
  if (state.printers && state.printers.first_run) await openPrinterSelection({ wizard: true });
}

function initPrinters() {
  // The printer's list: the whole head of its card opens it; each printer has its picture, and the entry
  // that opens the printer selection its gear.
  listbox($('printer'), {
    trigger: $('printer-row'),
    decorate(row, option) {
      if (option.value === 'wizard' || option.value === 'create') {
        row.classList.add('lb-action');
        row.insertAdjacentHTML('afterbegin', '<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="2.2"/><path d="M8,1.5v2M8,12.5v2M1.5,8h2M12.5,8h2M3.4,3.4l1.4,1.4M11.2,11.2l1.4,1.4M3.4,12.6l1.4-1.4M11.2,4.8l1.4-1.4"/></svg>');
        return;
      }
      const picture = el('span', { className: 'cover' });
      showCover(picture, option.dataset.vendor || '', option.dataset.model || '');
      row.prepend(picture);
    },
  });
  listbox($('nozzle-diameter'), { bare: true });
  $('printer').addEventListener('change', () => attempt(printerPicked));
  listbox($('nozzle-flow'), { bare: true });
  $('nozzle-settings').addEventListener('click', () => attempt(extruderSettings));
  $('nozzle-sync').addEventListener('click', () => attempt(syncNozzles));
  $('nozzle-flow').addEventListener('change', () => attempt(() => nozzlesChanged(call('nozzle_set', { project: activeId(), nozzle: 1, flow: $('nozzle-flow').value }))));
  $('nozzle-diameter').addEventListener('change', () => attempt(() => selectPrinter({ variant: $('nozzle-diameter').value })));
  $('printer-settings').addEventListener('click', () => attempt(openPrinterSelection));
  $('pt-search').addEventListener('input', () => { pt.search = $('pt-search').value; ptRender(); });
  $('pt-all').addEventListener('click', () => ptSetShown(true));
  $('pt-clear').addEventListener('click', () => ptSetShown(false));
  $('pt-confirm').addEventListener('click', () => attempt(ptConfirm));
  $('pt-cancel').addEventListener('click', () => attempt(ptCancel));
  const dialog = $('printers-dialog');
  // Escape closes what is open, innermost first: a filter, then the dialog.
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    if (pt.pop) ptClosePop(); else attempt(ptCancel);
  });
  dialog.addEventListener('pointerdown', (event) => {
    if (pt.pop && !$('pt-pop').contains(event.target) && !event.target.closest('.th-filter')) ptClosePop();
  });
}
