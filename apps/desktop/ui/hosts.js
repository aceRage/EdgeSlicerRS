'use strict';

// Sending a sliced plate to a printer, and the printer's own page in
// Device: "Devices" (the printers of a model), "Send G-code to printer
// host", "Print host upload queue", and Device's "Printer page" and
// "Storage". Everything goes through `call`; the requests to the printer
// are made by the session (src/hosts), never by this page. The page is
// told whether a key is set, never the key.

const hostsState = {
  // `print_host` for the project shown.
  info: null,
  // The queue as last asked for, and the jobs this page sent and has not
  // yet seen end (to say how each ended once).
  queue: { jobs: [], busy: false },
  watching: new Set(),
  selected: null,
  queueTimer: null,
  // Device: which part is shown, and what the frame was last pointed at.
  deviceTab: 'status',
  frameUrl: '',
  // A U1's toolheads as last read for the send dialog, the mapping shown;
  // whether Device shows the native page.
  toolheads: null,
  mapping: [],
  native: false,
  // The printer the send dialog is for: its `print_host`.
  send: null,
};

// The project and the printer of its model that Device shows: what every
// call about that printer is made with, so that it goes to the one looked at
// whatever is picked elsewhere meanwhile.
// One of the Snapmaker account's printers where one is picked (snapmaker.js).
const accountPrinter = () => (typeof snapmakerPicked === 'function' ? snapmakerPicked() : null);
const accountDevices = () => (typeof snapmakerDevices === 'function' ? snapmakerDevices() : []);
const onDevice = () => ({ project: activeId(), device: (accountPrinter() || {}).device || (!isBambu() && hostsState.info && hostsState.info.device) || undefined });
const deviceLabel = (device) => (device.name && device.name !== device.print_host ? `${device.name}  ${device.print_host}` : device.print_host);

// The printer's address may be framed in this document: the served page
// lists the origins its policy allows (serve.rs), the window allows any
// http or https frame (tauri.conf.json).
function framable(url) {
  const meta = document.querySelector('meta[name="edge-frames"]');
  if (!meta || meta.content === '__EDGE_FRAMES__') return true;
  try {
    const wanted = new URL(url).origin;
    return meta.content.split(' ').filter(Boolean).some((allowed) => new URL(allowed).origin === wanted);
  } catch {
    return false;
  }
}

async function refreshPrintHost() {
  const project = state.project;
  if (!project) {
    hostsState.info = null;
  } else {
    try {
      const info = await call('print_host', { project: project.id });
      if (!state.project || state.project.id !== project.id) return;
      hostsState.info = info;
      // "Print" offers the Snapmaker account's U1s too.
      if (typeof readSnapmakerPrinters === 'function') await readSnapmakerPrinters(project.id).catch(() => {});
    } catch {
      hostsState.info = null;
    }
  }
  $('printer-connect').disabled = !(hostsState.info && hostsState.info.printer);
  showButtons();
  if (state.tab === 'device') showPrinterPage();
}

// Whether "Print" can send the plate shown: a connection this app can
// send to. Why not, when it cannot.
function canSend() {
  const info = hostsState.info;
  if (!info || !info.printer) return [false, 'No printer is chosen for the project.'];
  if (!info.can_send && !accountDevices().length) return [false, info.why_not || 'Please set up your printer connection to view the device.'];
  return [true, ''];
}

// ---- "Devices" ----

// The rows' states as last asked, by the device's id; the row selected.
const devicesState = { status: new Map(), selected: null, turn: 0 };

const deviceSelected = () => ((hostsState.info && hostsState.info.devices) || []).find((device) => device.id === devicesState.selected);

function renderDevices() {
  const info = hostsState.info;
  const devices = info.devices || [];
  if (!deviceSelected()) devicesState.selected = devices.length ? (info.device || devices[0].id) : null;
  $('devices-model').textContent = info.model
    ? fmt(t('The printers of %1%, by address. One plate can go to any of them.'), info.model)
    : t('The printers of this model, by address.');
  $('devices-table').hidden = !devices.length;
  $('devices-none').hidden = devices.length > 0;
  $('devices-none').textContent = info.connection.print_host
    ? `No printer has been added. The preset's own address is used: ${info.connection.print_host}`
    : 'No printer has been added.';
  $('devices-body').replaceChildren(...devices.map((device) => {
    const said = devicesState.status.get(device.id) || { text: t('unknown'), title: '' };
    const name = device.last_used ? `${device.shown} ${t('(last used)')}` : device.shown;
    const row = el('tr', { className: device.id === devicesState.selected ? 'on' : '' },
      el('td', { className: 'cut', textContent: name, title: name }),
      el('td', { className: 'cut', textContent: device.print_host, title: device.print_host }),
      el('td', { className: 'cut', textContent: t(device.host_label) }),
      el('td', { className: `cut${said.offline ? ' error' : ''}`, textContent: said.text, title: said.title }));
    row.tabIndex = 0;
    row.dataset.id = device.id;
    row.setAttribute('aria-selected', String(device.id === devicesState.selected));
    row.addEventListener('click', () => selectDevice(device.id));
    row.addEventListener('dblclick', () => attempt(() => openConnection(device.id)));
    return row;
  }));
  for (const id of ['devices-edit', 'devices-remove', 'devices-test']) $(id).disabled = !deviceSelected();
}

// The row picked, without drawing the rows anew: the second click of a
// double one has to find the row the first one hit.
function selectDevice(id) {
  if (devicesState.selected !== id) devicesResult(null);
  devicesState.selected = id;
  for (const row of $('devices-body').children) {
    const on = row.dataset.id === id;
    row.classList.toggle('on', on);
    row.setAttribute('aria-selected', String(on));
  }
}

// "Status": each printer asked on its own while the list is open, so that
// one that does not answer holds up only its own row.
function askDevices() {
  const turn = ++devicesState.turn;
  const project = activeId();
  for (const device of hostsState.info.devices || []) {
    devicesState.status.set(device.id, { text: '…', title: '' });
    call('device_read', { project, device: device.id }).then((answer) => {
      if (answer.reading) return { text: answer.reading.said, title: answer.reading.file || '' };
      if (answer.native === false) return { text: t('unknown'), title: '' };
      return { text: answer.said, title: answer.error || '', offline: true };
    }, (error) => ({ text: t('unknown'), title: error.message })).then((said) => {
      if (turn !== devicesState.turn || !$('devices-dialog').open) return;
      devicesState.status.set(device.id, said);
      const cell = $('devices-body').querySelector(`tr[data-id="${CSS.escape(device.id)}"] td:last-child`);
      if (!cell) return;
      cell.textContent = said.text;
      cell.title = said.title;
      cell.classList.toggle('error', Boolean(said.offline));
    });
  }
}

function devicesResult(ok, text = '') {
  const result = $('devices-result');
  result.hidden = ok === null;
  result.className = ok ? 'ok' : 'error';
  result.textContent = ok ? `${t('Success!')}\n${text}` : text;
}

async function openDevices() {
  await refreshPrintHost();
  if (!hostsState.info || !hostsState.info.printer) return;
  devicesState.selected = hostsState.info.device;
  devicesResult(null);
  askDevices();
  renderDevices();
  $('devices-dialog').showModal();
  // A model without a printer: the one thing to do here.
  if (!hostsState.info.devices.length) $('devices-add').focus();
}

for (const id of ['printer-connect', 'device-connect', 'device-setup']) $(id).addEventListener('click', () => attempt(openDevices));
$('devices-close').addEventListener('click', () => $('devices-dialog').close());
$('devices-dialog').addEventListener('close', () => { devicesState.turn += 1; });
$('devices-body').addEventListener('keydown', (event) => {
  const devices = (hostsState.info && hostsState.info.devices) || [];
  const at = devices.findIndex((device) => device.id === devicesState.selected);
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    const next = devices[Math.max(0, Math.min(devices.length - 1, at + (event.key === 'ArrowDown' ? 1 : -1)))];
    selectDevice(next.id);
    $('devices-body').querySelector('tr.on').focus();
  } else if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault();
    const row = event.target.closest('tr');
    if (row.dataset.id !== devicesState.selected) selectDevice(row.dataset.id);
    else if (event.key === 'Enter') attempt(() => openConnection(row.dataset.id));
  } else if (event.key === 'Delete') {
    event.preventDefault();
    attempt(removeDevice);
  }
});
$('devices-add').addEventListener('click', () => attempt(() => openConnection(null)));
$('devices-edit').addEventListener('click', () => attempt(() => openConnection(devicesState.selected)));
$('devices-remove').addEventListener('click', () => attempt(removeDevice));
$('devices-test').addEventListener('click', () => attempt(async () => {
  const device = deviceSelected();
  if (!device) return;
  const button = $('devices-test');
  button.disabled = true;
  const result = $('devices-result');
  result.hidden = false;
  result.className = 'quiet';
  result.textContent = 'Testing…';
  try {
    const tested = await call('print_host_test', { project: activeId(), device: device.id });
    if (devicesState.selected === device.id) devicesResult(tested.ok, tested.message);
  } finally {
    button.disabled = !deviceSelected();
  }
}));

async function removeDevice() {
  const device = deviceSelected();
  if (!device) return;
  if (!await confirmBox(t('Devices'), fmt(t('Remove "%1%" from this printer\'s devices?'), device.shown), t('Yes'), t('No'))) return;
  hostsState.info = await call('print_host_set', { project: activeId(), device: device.id, forget: true });
  devicesState.selected = null;
  devicesResult(null);
  renderDevices();
  await refreshPrintHost();
}

// ---- a device's connection ----

let hostKeyCleared = false;
// The device the dialog is about; null: a new one. And how it is now.
let hostDevice = null;
let hostNow = null;
// The page's own list for the host type.
listbox($('host-type'), { bare: true });

function hostTypes(info, current) {
  const select = $('host-type');
  // The types this app can send to, and the one in force if it is not
  // one of them (said under the fields).
  const offered = info.host_types.filter((type) => type.built || type.value === current);
  fill(select, offered.map((type) => type.value), current, offered.map((type) => type.built ? t(type.label) : `${t(type.label)} (not yet)`));
  select.dataset.value = current;
}

function hostNote() {
  const info = hostsState.info;
  const type = $('host-type').value;
  const known = info.host_types.find((entry) => entry.value === type);
  const notes = [];
  if (known && !known.built) notes.push(`This app cannot send to a ${known.label} host yet.`);
  if (type === 'octoprint' && info.route === 'snapmaker') {
    notes.push('A Snapmaker U1 is sent to over its Moonraker on the local network, as the reference sends to one there; it asks for no key.');
  }
  if (type === 'flashforge') notes.push('On the printer\'s screen, turn on LAN-only mode: the check code is shown there, and the serial number in the settings. Older Flashforge printers without a check code cannot be sent to from here.');
  if (type === 'crealityprint') notes.push('For the K1, K2 and K3 series. The file goes to the printer\'s own web address; it is started, and its CFS is read, on port 9999 of the same address. No key is needed.');
  if (type === 'elegoolink') notes.push('The Centauri Carbon is started over its websocket, on port 3030 of the same address.');
  notes.push('Kept for this printer model in this app\'s data folder, never in a project.');
  $('host-note').textContent = notes.join(' ');
}

// A Flashforge printer has a serial number and a check code, and no page or
// certificate of its own; its code is seen while it is typed, as a Bambu Lab
// printer's access code is.
function hostFields() {
  const flashforge = $('host-type').value === 'flashforge';
  const creality = $('host-type').value === 'crealityprint';
  $('host-serial-row').hidden = !flashforge;
  $('host-search').hidden = !flashforge && !creality;
  $('host-search').title = creality ? t('Ask the local network once which Creality printers are on it') : t('Ask the local network once which Flashforge printers are on it');
  $('host-key-row').hidden = creality;
  for (const id of ['host-webui-row', 'host-cafile-row', 'host-cafile-hint']) $(id).hidden = flashforge;
  $('host-found').hidden = true;
  $('host-key').type = flashforge ? 'text' : 'password';
  $('host-key-label').textContent = flashforge ? t('Check Code') : t('API Key / Password');
  hostNote();
}

// "Search": the network is asked once, and a printer that answered fills
// the fields in (PhysicalPrinterDialog.cpp, "Browse ...").
let hostSearch = 0;
async function searchHosts() {
  const turn = ++hostSearch;
  const type = $('host-type').value;
  const box = $('host-found');
  const button = $('host-search');
  const show = (...lines) => { box.hidden = false; box.replaceChildren(...lines); };
  button.disabled = true;
  show(el('span', { className: 'quiet', textContent: t('Searching…') }));
  let answer;
  let problem = '';
  try {
    answer = await call('print_host_search', { host_type: type });
  } catch (error) {
    problem = error.message;
  }
  button.disabled = false;
  if (turn !== hostSearch || !$('host-dialog').open || $('host-type').value !== type) return;
  if (problem || !answer.printers.length) {
    show(el('span', { className: problem ? 'error' : 'quiet', textContent: problem || answer.nobody }));
    return;
  }
  show(...answer.printers.map((printer) => {
    const row = el('button', { type: 'button' }, el('strong', { textContent: printer.name || printer.model }), ` ${[printer.address, printer.serial || printer.cfs].filter(Boolean).join(' · ')}`);
    row.addEventListener('click', () => {
      $('host-address').value = printer.address;
      $('host-serial').value = printer.serial || '';
      if (!$('host-name').value.trim()) $('host-name').value = printer.name;
      const { model } = hostsState.info;
      if (printer.model && model && printer.model !== model) {
        show(el('span', { className: 'warn', textContent: fmt(t('This printer reports itself as a %1%, but the printer preset is for a %2%. Select a %1% printer preset before sending to it.'), printer.model, model) }));
      } else {
        box.hidden = true;
      }
      $(type === 'flashforge' ? 'host-key' : 'host-address').focus();
    });
    return row;
  }));
}
$('host-search').addEventListener('click', () => attempt(searchHosts));

function typedConnection() {
  const typed = {
    ...(hostDevice ? { device: hostDevice } : { add: true }),
    name: $('host-name').value.trim(),
    host_type: $('host-type').value,
    print_host: $('host-address').value.trim(),
    print_host_webui: $('host-webui').value.trim(),
    printhost_cafile: $('host-cafile').value.trim(),
    serial: $('host-serial').value.trim(),
  };
  const key = $('host-key').value;
  if (key) typed.apikey = key;
  else if (hostKeyCleared) typed.apikey = null;
  return typed;
}

function showKeyField() {
  const set = hostNow.has_api_key && !hostKeyCleared;
  $('host-key').placeholder = set ? 'Set (type to change it)' : '';
  $('host-key-clear').hidden = !set;
}

async function openConnection(id) {
  const info = hostsState.info;
  if (!info || !info.printer) return;
  const device = id ? info.devices.find((one) => one.id === id) : null;
  hostDevice = device ? device.id : null;
  // A new one starts from the kind in force (`on_add`).
  hostNow = device || { name: '', host_type: info.connection.host_type, print_host: '', print_host_webui: '', printhost_cafile: '', serial: '', has_api_key: false, has_login: false };
  hostKeyCleared = false;
  $('host-title').textContent = device ? t('Edit the device') : t('Add a device');
  $('host-printer').textContent = info.model || info.printer;
  hostTypes(info, hostNow.host_type);
  $('host-name').value = hostNow.name;
  $('host-address').value = hostNow.print_host;
  $('host-address').placeholder = hostNow.has_login ? 'Its user and password are kept' : '';
  $('host-webui').value = hostNow.print_host_webui;
  $('host-serial').value = hostNow.serial;
  $('host-key').value = '';
  $('host-cafile').value = hostNow.printhost_cafile;
  $('host-result').hidden = true;
  showKeyField();
  hostFields();
  const dialog = $('host-dialog');
  dialog.returnValue = 'cancel';
  dialog.showModal();
  $(device ? 'host-address' : 'host-name').focus();
}

function hostResult(ok, text) {
  const result = $('host-result');
  result.hidden = false;
  result.className = ok ? 'ok' : 'error';
  result.textContent = ok ? `${t('Success!')}\n${text}` : text;
}

$('host-type').addEventListener('change', hostFields);
// A code typed is not left in a closed dialog.
$('host-dialog').addEventListener('close', () => { $('host-key').value = ''; });
$('host-key').addEventListener('input', () => { if ($('host-key').value) hostKeyCleared = false; });
$('host-key-clear').addEventListener('click', () => {
  hostKeyCleared = true;
  $('host-key').value = '';
  showKeyField();
});
$('host-cafile-browse').addEventListener('click', () => attempt(async () => {
  const path = await pick('cafile', $('host-cafile').value);
  if (path) $('host-cafile').value = path;
}));
// "Test": what is typed, before it is kept, as the reference tests the
// preset being edited.
$('host-test').addEventListener('click', () => attempt(async () => {
  const button = $('host-test');
  button.disabled = true;
  const result = $('host-result');
  result.hidden = false;
  result.className = 'quiet';
  result.textContent = 'Testing…';
  try {
    const tested = await call('print_host_test', { project: activeId(), ...typedConnection() });
    hostResult(tested.ok, tested.message);
  } catch (error) {
    hostResult(false, error.message);
  } finally {
    button.disabled = false;
  }
}));
// OK keeps what is typed; a mistake keeps the dialog open with it said.
$('host-form').addEventListener('submit', (event) => {
  if (event.submitter && event.submitter.value !== 'ok') return;
  event.preventDefault();
  attempt(async () => {
    const before = new Set((hostsState.info.devices || []).map((device) => device.id));
    try {
      hostsState.info = await call('print_host_set', { project: activeId(), ...typedConnection() });
    } catch (error) {
      hostResult(false, error.message);
      return;
    }
    $('host-dialog').close('ok');
    const added = hostsState.info.devices.find((device) => !before.has(device.id));
    if (!$('devices-dialog').open) {
      // From the list at Device's left: one added there is shown.
      if (added) await pickHost(added.id);
      else await refreshPrintHost();
      return;
    }
    if (added) devicesState.selected = added.id;
    devicesResult(null);
    askDevices();
    renderDevices();
    await refreshPrintHost();
  });
});

// ---- the print button ----

const PRINT_ACTIONS = { bambu_print: 'Print plate', bambu_store: 'Send', bambu_store_all: 'Send all', send: 'Print', sliced: 'Export plate sliced file', all_sliced: 'Export all sliced file', export: 'Export G-code file', bambu_connect: 'Send to Bambu Connect' };

// A Bambu Lab printer's project (its sliced file goes to Bambu Connect).
const isBambu = () => Boolean(hostsState.info && hostsState.info.bambu);

// The action the button does: the one picked last, kept from one run to
// the next only with Preferences' "Remember last print action" (prefs.js);
// "Print" only where it can send, as the reference does not bring back a
// send it cannot do.
function printAction() {
  const picked = Prefs.printAction();
  const send = !isBambu() && canSend()[0];
  if (picked === 'send' && send) return 'send';
  if (picked === 'export' || picked === 'sliced' || picked === 'all_sliced') return picked;
  if (isBambu() && /^bambu_/.test(picked || '')) return picked;
  if (send) return 'send';
  // A Bambu Lab printer prints through the network plug-in ("Print plate").
  return isBambu() ? 'bambu_print' : 'export';
}

$('export-more').addEventListener('click', (event) => {
  const box = event.currentTarget.getBoundingClientRect();
  const action = printAction();
  const choose = (what) => () => { Prefs.choosePrintAction(what); showButtons(); };
  const [can, why] = canSend();
  showMenu(box.right - 220, box.bottom + 4, [
    // MainFrame.cpp `available_print_actions`: a Bambu Lab printer's "Print
    // plate" (through UltraNet, bambu.js), any other's "Print" to its host;
    // both sliced files for either.
    // The file alone put on its card, nothing started (bambu-store.js).
    ...(isBambu() ? [['bambu_print', t('Print plate')], ['bambu_store', t('Send')], ['bambu_store_all', t('Send all')]].map(([what, words]) => [words, choose(what), { checked: action === what }])
      : [[t('Print'), choose('send'), { checked: action === 'send', title: can ? 'Send the plate to the printer' : why }]]),
    [t('Export plate sliced file'), choose('sliced'), { checked: action === 'sliced' }],
    [t('Export all sliced file'), choose('all_sliced'), { checked: action === 'all_sliced' }],
    [t('Export G-code file'), choose('export'), { checked: action === 'export' }],
    // MainFrame.cpp l.2581: a Bambu Lab printer's sliced file to Bambu
    // Connect (menu.js `sendToBambuConnect`).
    ...(isBambu() ? [[t('Send to Bambu Connect'), choose('bambu_connect'), { checked: action === 'bambu_connect' }]] : []),
    // The uploads to a printer by its address, while one is going (the
    // window opens by itself when one is sent).
    ...(hostsState.queue.busy ? [null, [t('Print host upload queue'), () => attempt(openQueue)]] : []),
  ]);
});

// ---- "Send G-code to printer host" ----

const SPECIAL = /[#*;\\/:"<>|]/;

async function openSend() {
  const project = state.project;
  if (!project) return;
  await refreshPrintHost();
  const [can, why] = canSend();
  if (!can) {
    say(why, true);
    return;
  }
  const crossing = await crossingAsked({ project: project.id, plate: project.plate ?? undefined });
  if (crossing === null) return;
  hostsState.crossing = crossing;
  const { name } = await call('print_send_name', { project: project.id, plate: project.plate ?? undefined });
  const field = $('send-name');
  field.value = name;
  $('send-device').checked = remembered.get('open_device_tab_post_upload') !== '0';
  for (const id of ['send-bed-level', 'send-flow', 'send-time-lapse']) $(id).checked = false;
  // The printer first (`build_device_ui`): the one last used is offered.
  // Then the Snapmaker account's; first the one Status is on.
  const { devices, device, can_send: byAddress, target } = hostsState.info;
  const far = accountDevices();
  const own = devices.length || !byAddress ? devices.map((one) => [one.id, deviceLabel(one)]) : [['', target]];
  const offered = [...own, ...far.map((one) => [one.device, one.label])];
  const first = accountPrinter() || (!byAddress && (far.find((one) => one.online) || far[0]));
  const chosen = first ? first.device : device || '';
  const shown = first ? await call('print_host', { project: project.id, device: chosen }) : hostsState.info;
  $('send-printer-row').hidden = offered.length < 2;
  fill($('send-printer'), offered.map(([id]) => id), chosen, offered.map(([, label]) => label));
  showSend(shown, project);

  const dialog = $('send-dialog');
  dialog.returnValue = 'cancel';
  const closed = new Promise((resolve) => dialog.addEventListener('close', resolve, { once: true }));
  dialog.showModal();
  // The name's stem selected, as the reference selects it.
  const dot = field.value.lastIndexOf('.');
  field.setSelectionRange(0, dot > 0 ? dot : field.value.length);
  field.focus();
  await closed;
}

// The options of a Flashforge send: each tick, the name it is kept under
// (as the reference's), and how it starts.
const FLASHFORGE_TICKS = [
  ['send-ff-leveling', 'flashforge_leveling_before_print', '1'],
  ['send-ff-timelapse', 'flashforge_timelapse_video', '0'],
  ['send-ff-flow', 'flashforge_flow_calibration', '0'],
  ['send-ff-inspect', 'flashforge_first_layer_inspection', '0'],
];

// The same of a Creality send (`rebuild_creality_options`).
const CREALITY_TICKS = [
  ['send-cr-cfs', 'creality_send_use_cfs', '1'],
  ['send-cr-calibrate', 'creality_send_calibrate', '0'],
];

// A Flashforge printer takes the sliced file, by its double ending.
const sendEnding = (info) => (info && info.offers.flashforge ? '.gcode.3mf' : '.gcode');

// The dialog for one printer: what it offers, and nothing kept from the
// one shown before it.
function showSend(info, project) {
  hostsState.send = info;
  // The unload box: Snapmaker's tool changers, ticked as the preset says.
  const unload = info.offers.unload;
  $('send-unload-row').hidden = !unload;
  $('send-unload').checked = Boolean(unload && unload.default);
  // The Centauri Carbon's options, as last chosen; the plate side as the
  // project's bed type says (the smooth side is the Cool Plate).
  const elegoo = info.offers.elegoo;
  $('send-elegoo').hidden = !elegoo;
  const bed = state.settled && state.settled.printer ? state.settled.printer.bed_types.in_force : '';
  const fileSide = bed === 'Cool Plate' ? 'b' : 'a';
  if (elegoo) {
    $('send-timelapse').checked = remembered.get('elegoolink_timelapse') === '1';
    $('send-leveling').checked = remembered.get('elegoolink_heated_bed_leveling') === '1';
    $(`send-plate-${fileSide}`).checked = true;
  }
  // A Flashforge printer's, as last chosen; the station is on where there
  // is one (`FlashforgePrintHostSendDialog::init`).
  const flashforge = Boolean(info.offers.flashforge);
  $('send-flashforge').hidden = !flashforge || !info.can_send;
  if (flashforge) {
    for (const [id, key, first] of FLASHFORGE_TICKS) $(id).checked = (remembered.get(key) ?? first) === '1';
    $('send-ff-station').checked = true;
    $('send-ff-station').disabled = true;
  }
  // A Creality printer's; "Use CFS" is shown once it says it has one.
  const creality = Boolean(info.offers.creality);
  $('send-creality').hidden = !creality || !info.can_start || !info.can_send;
  if (creality) {
    for (const [id, key, first] of CREALITY_TICKS) $(id).checked = (remembered.get(key) ?? first) === '1';
    $('send-cr-cfs-row').hidden = true;
  }
  const ending = sendEnding(info);
  const other = ending === '.gcode' ? '.gcode.3mf' : '.gcode';
  const name = $('send-name').value;
  if (name.endsWith(other) && !name.endsWith(ending)) $('send-name').value = name.slice(0, -other.length) + ending;
  else if (ending === '.gcode.3mf' && name.endsWith('.gcode')) $('send-name').value = `${name}.3mf`;
  const plateWarn = () => {
    const side = $('send-plate-b').checked ? 'b' : 'a';
    $('send-plate-warn').hidden = side === fileSide;
  };
  $('send-plate-a').onchange = plateWarn;
  $('send-plate-b').onchange = plateWarn;
  plateWarn();
  // A U1: the toolheads for "Upload and Print", read from the printer
  // while the dialog is open.
  const u1 = Boolean(info.toolheads && info.can_start);
  toolheadTurn += 1;
  hostsState.toolheads = null;
  hostsState.mapping = [];
  // With multiACE the plate goes to its inbox; the toolhead map is one
  // button away, for a plate on T0 to T3.
  const route = (ace) => {
    $('send-multiace').hidden = !ace;
    // Off too: Enter presses the form's first button that is not.
    $('send-ace').hidden = !ace;
    $('send-ace').disabled = !ace || !info.can_send;
    $('send-ace-print').hidden = !ace;
    $('send-ace-print').disabled = !ace || !info.can_send;
    $('send-snapmaker').hidden = !ace;
    $('send-upload').hidden = ace;
    $('send-upload').disabled = !info.can_send;
    $('send-print').hidden = ace || !info.can_start;
    $('send-print').disabled = !info.can_send;
    $('send-u1').hidden = ace || !u1;
    $('send-unload-row').hidden = ace || !unload;
    if (!ace && (u1 || (flashforge && info.can_send) || !$('send-creality').hidden)) loadToolheads(project.id, project.plate ?? undefined);
  };
  $('send-ace-address').title = t('The printer\'s IP address or host name, as in http://<printer>/multiace/. EdgeSlicer sends no password or key: multiACE\'s inbox is open on the local network.');
  $('send-ace-address').value = multiaceAddress(info);
  $('send-ace-addresses').replaceChildren(...info.multiace_addresses.map((address) => el('option', { value: address })));
  $('send-snapmaker').onclick = () => route(false);
  route(Boolean(info.multiace));
  $('send-to').className = info.can_send ? 'quiet' : 'error';
  if (!info.can_send) $('send-to').textContent = info.why_not;
  else if (info.account) $('send-to').textContent = `To ${info.target}, through the Snapmaker account: the file is sent to Snapmaker's service, and the printer fetches it there.`;
  else $('send-to').textContent = `To ${info.target}, at ${info.connection.print_host}.`;
}

// The inbox last typed for this printer, else its own address. The one
// remembered before there were several is a lone printer's.
function multiaceAddress(info) {
  const typed = info.device && remembered.get(`multiace_host:${info.device}`);
  return typed || (info.devices.length < 2 && remembered.get('multiace_host')) || info.connection.print_host.replace(/:7125\/?$/, '');
}

function rememberMultiace(info, address) {
  remembered.set(info.device ? `multiace_host:${info.device}` : 'multiace_host', address);
}

listbox($('send-printer'), { bare: true });
$('send-printer').addEventListener('change', () => attempt(async () => {
  const project = state.project;
  const device = $('send-printer').value;
  // Nothing is sent while the dialog still shows the printer before.
  hostsState.send = null;
  for (const id of ['send-ace', 'send-ace-print', 'send-upload', 'send-print']) $(id).disabled = true;
  const info = await call('print_host', { project: project.id, device: device || undefined });
  if ($('send-printer').value === device) showSend(info, project);
}));

// ---- a U1's toolheads ----

let toolheadTurn = 0;

const swatch = (color) => el('span', { className: 'swatch', style: color ? `background:${color}` : '' });

// Where the mapping is drawn: a U1's toolheads, or the slots of a
// Flashforge or a Creality.
const sendOffers = (kind) => Boolean(hostsState.send && hostsState.send.offers[kind]);
function mapParts() {
  if (sendOffers('flashforge')) return [$('send-ff-map'), $('send-ff-note')];
  if (sendOffers('creality')) return [$('send-cr-map'), $('send-cr-note')];
  return [$('send-map'), $('send-map-note')];
}

async function loadToolheads(project, plate, mapping) {
  const turn = ++toolheadTurn;
  const creality = sendOffers('creality');
  const slots = sendOffers('flashforge') || creality;
  let station;
  if (slots) station = $(creality ? 'send-cr-cfs' : 'send-ff-station').checked;
  const [map, note] = mapParts();
  const device = (hostsState.send && hostsState.send.device) || undefined;
  if (!mapping) {
    note.className = 'quiet';
    note.textContent = slots ? 'Reading what the slots hold…' : 'Reading what the toolheads hold…';
    map.replaceChildren();
  }
  let answer;
  try {
    answer = await call('printer_toolheads', { project, device, plate, mapping, station });
  } catch (error) {
    if (turn !== toolheadTurn) return;
    hostsState.toolheads = null;
    note.className = 'error';
    note.textContent = slots ? error.message : `What the toolheads hold could not be read: ${error.message}`;
    return;
  }
  if (turn !== toolheadTurn) return;
  hostsState.toolheads = answer;
  hostsState.mapping = answer.mapping;
  // A printer that cannot be told to unload is not asked to.
  if (!answer.unloads) {
    $('send-unload-row').hidden = true;
    $('send-unload').checked = false;
  }
  showToolheads();
}

function showToolheads() {
  const answer = hostsState.toolheads;
  if (!answer) return;
  const heads = answer.toolheads;
  const [map, note] = mapParts();
  const flashforge = answer.station !== undefined;
  if (flashforge) {
    $('send-ff-station').disabled = !answer.station;
    if (!answer.station) $('send-ff-station').checked = false;
  }
  const { creality } = answer;
  let mapped = !flashforge || $('send-ff-station').checked;
  if (creality) {
    // A K3 with a CFS always prints from it.
    $('send-cr-cfs-row').hidden = !creality.cfs || creality.k3;
    mapped = heads.length > 0 && (creality.k3 || $('send-cr-cfs').checked);
  }
  // The nozzles are named where they are not all alike.
  const nozzle = (head) => (head.nozzle ? ` · ${head.nozzle} mm${head.flow === 'high_flow' ? ` ${t('High Flow')}` : ''}` : '');
  const unlike = new Set(heads.map(nozzle)).size > 1;
  // A CFS gives the filament's whole name ("Hyper PLA") beside its maker.
  const holds = ({ vendor, type, sub_type: sub }) => {
    const parts = !creality || !sub ? [vendor, type, sub]
      : [sub.startsWith(vendor) ? '' : vendor, sub, sub.includes(type) ? '' : type];
    return parts.filter(Boolean).join(' ');
  };
  const label = (head) => `${head.name || head.index + 1}: ${head.loaded ? holds(head) || '?' : t('Empty')}${unlike ? nozzle(head) : ''}`;
  map.replaceChildren(...answer.filaments.filter((filament) => filament.used && mapped).map((filament) => {
    const select = el('select', { ariaLabel: `${flashforge || creality ? 'Slot' : 'Toolhead'} for filament ${filament.number}` });
    const offered = heads.map((head) => [String(head.index), label(head)]);
    // None that fits yet: said, not the first one shown as if it were chosen.
    if ((flashforge || creality) && !heads.some((head) => head.index === hostsState.mapping[filament.index])) offered.unshift(['-1', t('None')]);
    fill(select, offered.map(([value]) => value), String(hostsState.mapping[filament.index]), offered.map(([, words]) => words));
    select.disabled = Boolean(creality && creality.holders);
    select.addEventListener('change', () => {
      hostsState.mapping = hostsState.mapping.slice();
      hostsState.mapping[filament.index] = Number(select.value);
      const project = state.project;
      attempt(() => loadToolheads(project.id, project.plate ?? undefined, hostsState.mapping));
    });
    const head = heads.find((one) => one.index === hostsState.mapping[filament.index]);
    return el('tr', {},
      el('td', {}, swatch(filament.color), ` ${filament.number} ${filament.type}`),
      el('td', { textContent: '→' }),
      el('td', {}, head ? swatch(head.loaded ? head.color : '') : '', ' ', select));
  }));
  const lines = [...answer.warnings];
  if (!answer.unloads) lines.push('The filaments stay loaded after the print: this printer cannot be told through the account to unload them.');
  if (answer.question) lines.unshift(answer.question);
  if (answer.problem) lines.unshift(answer.problem);
  if (answer.state === 'printing' || answer.state === 'paused') lines.unshift(`${answer.printer} is ${answer.state === 'paused' ? 'paused mid-print' : 'printing'}.`);
  note.className = answer.problem || answer.question ? 'warn' : 'quiet';
  if (creality) {
    if (lines.length) note.className = 'warn';
    lines.push(creality.note);
    note.textContent = lines.join('\n');
    return;
  }
  if (flashforge) {
    if (!lines.length) lines.push(answer.station ? fmt(t('Detected %d IFS slots on printer.'), heads.length) : t('This printer does not report a material station.'));
    note.textContent = lines.join('\n');
    return;
  }
  note.textContent = lines.join('\n') || (answer.own_tools
    ? 'Each filament on the toolhead it was sliced for.'
    : 'Each filament on the toolhead nearest its colour; change any before "Upload and Print".');
}

$('send-ff-station').addEventListener('change', () => {
  const { project } = state;
  if (project) attempt(() => loadToolheads(project.id, project.plate ?? undefined, hostsState.mapping.length ? hostsState.mapping : undefined));
});

$('send-cr-cfs').addEventListener('change', () => {
  const { project } = state;
  if (project) attempt(() => loadToolheads(project.id, project.plate ?? undefined, hostsState.mapping.length ? hostsState.mapping : undefined));
});

// The reference's two questions about the name, asked before it is sent.
async function nameAccepted(name) {
  if (SPECIAL.test(name)) {
    const yes = await confirmBox('EdgeSlicerRS', fmt(t('The filename \'%s\' contains special characters (#, *, ;, \\, /, :, ", <, >, or |) which may cause issues.Do you wish to continue?'), name), t('Yes'), t('No'));
    if (!yes) return false;
  }
  const ending = sendEnding(hostsState.send);
  if (!name.toLowerCase().endsWith(ending)) {
    return confirmBox('EdgeSlicerRS', fmt(t('Upload filename doesn\'t end with "%s". Do you wish to continue?'), ending), t('Yes'), t('No'));
  }
  return true;
}

$('send-form').addEventListener('submit', (event) => {
  const how = event.submitter ? event.submitter.value : 'upload';
  if (how === 'cancel') return;
  event.preventDefault();
  attempt(async () => {
    const name = $('send-name').value.trim();
    const info = hostsState.send;
    if (!name || !info) return;
    if (!(await nameAccepted(name))) return;
    if (how === 'multiace-print') {
      const { project } = state;
      const which = { project: project.id, device: info.device || undefined, plate: project.plate ?? undefined };
      const address = $('send-ace-address').value.trim();
      if (address) rememberMultiace(info, address);
      await openAcePrint({ ...which, gcode_pictures: await window.gcodePictures(which), covers: await window.sentCovers(project.id), name, address, crossing: hostsState.crossing });
      return;
    }
    const start = how === 'print';
    const multiace = how === 'multiace' ? $('send-ace-address').value.trim() : undefined;
    const options = {
      unload_at_end: !$('send-unload-row').hidden && $('send-unload').checked,
      timelapse: !$('send-elegoo').hidden && $('send-timelapse').checked,
      leveling: !$('send-elegoo').hidden && $('send-leveling').checked,
      smooth_plate: !$('send-elegoo').hidden && $('send-plate-b').checked,
    };
    if (!$('send-elegoo').hidden) {
      remembered.set('elegoolink_timelapse', options.timelapse ? '1' : '0');
      remembered.set('elegoolink_heated_bed_leveling', options.leveling ? '1' : '0');
      // The plate side too, as the reference keeps its `bedType`: a start
      // from Storage uses the last send's choices.
      remembered.set('elegoolink_smooth_plate', options.smooth_plate ? '1' : '0');
    }
    if (start && !$('send-u1').hidden) {
      options.mapping = hostsState.mapping.length ? hostsState.mapping : undefined;
      options.bed_level = $('send-bed-level').checked;
      options.flow_calibrate = $('send-flow').checked;
      options.time_lapse = $('send-time-lapse').checked;
      // An empty toolhead: the reference refuses it unless told to go on.
      const problem = hostsState.toolheads && hostsState.toolheads.problem;
      if (problem && / is empty/.test(problem)) {
        if (!(await confirmBox(t('Upload and Print'), `${problem}\nSend it all the same?`, t('Upload and Print'), t('Cancel')))) return;
        options.force = true;
      }
    }
    const flashforge = Boolean(info.offers.flashforge);
    if (flashforge) {
      for (const [id, key] of FLASHFORGE_TICKS) remembered.set(key, $(id).checked ? '1' : '0');
      options.leveling = $('send-ff-leveling').checked;
      options.timelapse = $('send-ff-timelapse').checked;
      options.flow_calibrate = $('send-ff-flow').checked;
      options.first_layer_inspection = $('send-ff-inspect').checked;
      options.station = $('send-ff-station').checked;
      if (start) {
        if (hostsState.toolheads && hostsState.toolheads.problem) {
          say(hostsState.toolheads.problem, true);
          return;
        }
        options.mapping = hostsState.mapping.length ? hostsState.mapping : undefined;
      }
    }
    if (!$('send-creality').hidden) {
      const answer = hostsState.toolheads;
      for (const [id, key] of CREALITY_TICKS) if (!$(`${id}-row`).hidden) remembered.set(key, $(id).checked ? '1' : '0');
      options.station = $('send-cr-cfs').checked;
      options.self_test = $('send-cr-calibrate').checked;
      if (start) {
        // PrintHostDialogs.cpp `confirm_k3_start`.
        if (answer && answer.problem) {
          await inform(t('The print was not started:'), `${answer.problem}\n\n${t('Correct this and try again, or press Upload to send the file without starting it.')}`, t('OK'));
          return;
        }
        if (answer && answer.question) {
          if (!(await confirmBox(t('Upload and Print'), `${answer.question}\n\n${t('Start the print anyway?')}`, t('Print anyway'), t('Go back')))) return;
          options.force = true;
        }
        options.mapping = hostsState.mapping.length ? hostsState.mapping : undefined;
      }
    }
    const toDevice = $('send-device').checked;
    remembered.set('open_device_tab_post_upload', toDevice ? '1' : '0');
    const project = state.project;
    const which = { project: project.id, device: info.device || undefined, plate: project.plate ?? undefined };
    const sent = await callOut('print_send', {
      ...which,
      gcode_pictures: await window.gcodePictures(which),
      covers: await window.sentCovers(project.id),
      pictures: flashforge ? await window.slicedPictures(project.id, false).catch(() => ({})) : undefined,
      name,
      start,
      options,
      multiace,
      crossing: hostsState.crossing,
    });
    if (!sent) return;
    if (multiace) rememberMultiace(info, multiace);
    $('send-dialog').close('ok');
    hostsState.watching.add(sent.id);
    hostsState.queue = sent.queue;
    say([`${start ? 'Uploading and printing' : 'Uploading'} ${name}…`, ...sent.notes].join(' '));
    watchQueue();
    // Device goes to the printer it was sent to.
    if (typeof snapmakerOn === 'function') snapmakerOn(info.device);
    await refreshPrintHost();
    if (toDevice) await selectTab('device');
    else await openQueue();
  });
});

// ---- "Print host upload queue" ----

const sizeText = (bytes) => (bytes >= 1e6 ? `${number(bytes / 1e6, 2)} MB` : `${number(bytes / 1e3, 1)} kB`);

function renderQueue() {
  const jobs = hostsState.queue.jobs || [];
  $('queue-none').hidden = jobs.length > 0;
  $('queue-table').hidden = jobs.length === 0;
  $('queue-body').replaceChildren(...jobs.map((job) => {
    const bar = el('span', { className: 'queue-bar' }, el('span', { style: `width:${job.progress}%` }));
    const progress = el('td', {}, bar, el('span', { className: 'num', textContent: ` ${job.progress}%` }));
    const status = job.stage && job.state === 'uploading' && job.progress >= 99 ? job.stage : job.said;
    const row = el('tr', { className: `queue-${job.state}${hostsState.selected === job.id ? ' on' : ''}` },
      el('td', { className: 'num', textContent: String(job.id) }),
      progress,
      el('td', { textContent: status }),
      el('td', { className: 'cut', textContent: job.host, title: `${job.printer}\n${job.host}` }),
      el('td', { className: 'num', textContent: sizeText(job.size) }),
      el('td', { className: 'cut', textContent: job.name, title: job.name }),
      el('td', { className: 'cut', textContent: job.message.replace(/\n/g, ' '), title: job.message }));
    row.tabIndex = 0;
    row.addEventListener('click', () => { hostsState.selected = job.id; renderQueue(); });
    row.addEventListener('keydown', (event) => { if (event.key === 'Enter' || event.key === ' ') { hostsState.selected = job.id; renderQueue(); } });
    return row;
  }));
  const chosen = jobs.find((job) => job.id === hostsState.selected);
  $('queue-cancel').disabled = !chosen || !['queued', 'uploading'].includes(chosen.state);
  $('queue-error').disabled = !chosen || chosen.state !== 'error';
}

async function openQueue() {
  hostsState.queue = await call('print_queue');
  renderQueue();
  const dialog = $('queue-dialog');
  if (!dialog.open) dialog.showModal();
  watchQueue();
}

// Asks how the uploads go while any is going or the queue is open; says
// how each this page sent has ended, once.
function watchQueue() {
  clearTimeout(hostsState.queueTimer);
  hostsState.queueTimer = setTimeout(async () => {
    try {
      hostsState.queue = await call('print_queue');
    } catch {
      return;
    }
    let ended = false;
    for (const job of hostsState.queue.jobs) {
      if (!hostsState.watching.has(job.id) || !['completed', 'error', 'canceled'].includes(job.state)) continue;
      hostsState.watching.delete(job.id);
      ended = true;
      if (job.state === 'completed' && job.page) {
        say(job.message);
        openPreflight(job);
      } else if (job.state === 'completed') say(job.start ? `${job.name} was uploaded to ${job.host} and the print was started.` : `${job.name} was uploaded to ${job.host}.`);
      if (job.state === 'canceled') say(`The upload of ${job.name} was canceled.`);
      if (job.state === 'error') {
        say(job.message.replace(/\n/g, ' '), true);
        if (!$('queue-dialog').open) inform(t('Error'), job.message);
      }
      if (state.tab === 'device' && hostsState.deviceTab === 'storage') showStorage();
    }
    // What arrived is on its plate's history, also where its start failed.
    if (ended) await refreshSent().catch(() => {});
    if ($('queue-dialog').open) renderQueue();
    if (hostsState.queue.busy || $('queue-dialog').open || hostsState.watching.size) watchQueue();
  }, 400);
}

// multiACE has the plate: its preflight page, in Device's frame, when that is
// the printer of the project (Plater.cpp `open_multiace_preflight_in_app`);
// otherwise where to open it.
function openPreflight(job) {
  const url = hostsState.info && hostsState.info.device_url;
  if (!url || !framable(url) || new URL(url).origin !== new URL(job.page).origin) {
    inform(job.title || t('Send to multiACE'), `${job.message}\n${job.page}`);
    return;
  }
  hostsState.preflight = job.page;
  hostsState.frameUrl = '';
  hostsState.deviceTab = 'page';
  if (state.tab === 'device') showPrinterPage();
}

$('queue-close').addEventListener('click', () => $('queue-dialog').close());
$('queue-cancel').addEventListener('click', () => attempt(async () => {
  if (hostsState.selected === null) return;
  hostsState.queue = await call('print_cancel', { id: hostsState.selected });
  renderQueue();
}));
$('queue-error').addEventListener('click', () => {
  const job = hostsState.queue.jobs.find((entry) => entry.id === hostsState.selected);
  if (job) inform(t('Error'), job.message);
});

// ---- Device: the printer's page, and its files ----

// Called by `showDevice` (app.js): the printer's Device page. A family
// with a native page (Bambu through UltraNet, a U1, Klipper, OctoPrint:
// device.js) has "Status" first, Bambu "HMS" too; a print
// host keeps its own page ("Printer page") and its files ("Storage"). The
// frame is pointed at the printer only here, when Device is looked at.
const DEVICE_TABS = ['status', 'storage', 'hms', 'page'];

function showPrinterPage() {
  const info = hostsState.info;
  const bambu = isBambu() && typeof showBambuDevice === 'function';
  if (bambu) showBambuDevice();
  else if (typeof hideBambuDevice === 'function') hideBambuDevice();
  if (typeof showSnapmakerAccount === 'function') showSnapmakerAccount();
  const listed = typeof showHostList === 'function' && showHostList();
  const cloud = !bambu && accountPrinter();
  const url = !bambu && !cloud && info && info.printer ? info.device_url : null;
  const native = bambu || Boolean(cloud) || Boolean(url && info.native);
  const has = { status: native, storage: Boolean(url) || Boolean(cloud) || bambu, hms: bambu, page: Boolean(url) && info.page !== false };
  const shown = bambu || Boolean(cloud) || Boolean(url);
  hostsState.native = native;
  $('device-bar').hidden = !shown;
  $('device-view').hidden = !shown;
  $('device-page').hidden = shown;
  $('device-setup').hidden = !(info && info.printer) || shown;
  if (!shown) {
    hostsState.frameUrl = '';
    $('device-frame').removeAttribute('src');
    if (typeof stopDevice === 'function') stopDevice();
    return;
  }
  if (!has[hostsState.deviceTab]) hostsState.deviceTab = native ? 'status' : 'page';
  // The list at the left has them, their addresses and "Add".
  const several = drawDevicePick() || listed;
  $('device-address').textContent = several ? '' : cloud ? cloud.name : url || '';
  $('device-address').title = url ? (info.from === 'kept' ? info.target : 'As the printer preset gives it') : '';
  $('device-reload').hidden = !has.page;
  $('device-connect').hidden = !url || listed;
  $('device-status').hidden = !native;
  if (!native) $('device-again').hidden = true;
  for (const name of DEVICE_TABS) {
    const tab = $(`device-tab-${name}`);
    tab.hidden = !has[name];
    tab.setAttribute('aria-selected', String(hostsState.deviceTab === name));
  }
  const panes = { status: 'device-native', storage: 'device-storage', hms: 'device-hms', page: 'device-frame' };
  for (const [name, id] of Object.entries(panes)) $(id).hidden = hostsState.deviceTab !== name;
  // Nothing is asked of the printer until Device is looked at.
  if (state.tab !== 'device') return;
  const preflight = hostsState.preflight;
  const page = url && preflight && new URL(preflight).origin === new URL(url).origin ? preflight : url;
  if (hostsState.deviceTab === 'page' && hostsState.frameUrl !== page) {
    if (!framable(url)) {
      $('device-frame').removeAttribute('src');
      say('The printer\'s page is shown after the page is loaded again.', true);
      return;
    }
    hostsState.frameUrl = page;
    $('device-frame').src = page;
  }
  if (hostsState.deviceTab === 'storage') showStorage();
  if (native && typeof watchDevice === 'function') watchDevice(true);
}

// "Printer:" with several of the model: those added, each with its own
// address, and those of the Snapmaker account. Not beside the list of them
// (host-list.js).
function drawDevicePick() {
  const info = hostsState.info;
  const near = !isBambu() && info && info.device_url ? info.devices : [];
  const far = isBambu() ? [] : accountDevices();
  const several = $('device-hosts').hidden && near.length + far.length > 1;
  $('device-pick').hidden = !several;
  if (several) {
    fill(
      $('device-choice'),
      [...near.map((device) => device.id), ...far.map((device) => device.device)],
      (accountPrinter() || {}).device || info.device,
      [...near.map(deviceLabel), ...far.map((device) => device.label)],
    );
  }
  return several;
}

listbox($('device-choice'), { bare: true });
$('device-choice').addEventListener('change', () => attempt(async () => {
  const device = $('device-choice').value;
  const far = accountDevices().some((one) => one.device === device);
  if (typeof snapmakerOn === 'function') snapmakerOn(device);
  await pickHost(far ? null : device);
}));

// Another printer is shown: the model's `device`, or (null) the account's
// that was just picked.
async function pickHost(device) {
  if (device) hostsState.info = await call('print_host_pick', { project: activeId(), device });
  // Nothing of the printer before is left to act on.
  storageTurn += 1;
  storagePictureTurn += 1;
  storageFiles = [];
  storageSelected = '';
  storagePictures.clear();
  renderStorage();
  await refreshPrintHost();
}

for (const name of DEVICE_TABS) $(`device-tab-${name}`).addEventListener('click', () => { hostsState.deviceTab = name; showPrinterPage(); });
$('device-reload').addEventListener('click', () => {
  if (hostsState.deviceTab === 'storage') {
    showStorage();
    return;
  }
  const url = hostsState.frameUrl;
  if (!url) return;
  $('device-frame').src = 'about:blank';
  setTimeout(() => { $('device-frame').src = url; }, 50);
});
$('storage-refresh').addEventListener('click', () => showStorage());

let storageTurn = 0;
// The files as last listed, shown in the order "Sort by" says; the one
// selected (its name); whether an action is under way.
let storageFiles = [];
let storageSelected = '';
let storageBusy = false;
// The printer the files listed are on: what is done to one is done there.
let storageOn = {};
// The preview pictures, fetched by the session (the printer's key stays
// there) and handed over as data: by their path on the printer, `null`
// for one that could not be had. Pictures of files gone are dropped.
const storagePictures = new Map();
let storagePictureTurn = 0;

// PrinterStorage.cpp `format_duration`, `format_filament`.
function storageDuration(seconds) {
  if (!seconds || seconds <= 0) return '';
  if (seconds < 60) return '< 1m';
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days) return `${days}d ${hours}h`;
  if (hours) return `${hours}h ${minutes}m`;
  return `${minutes}m`;
}

function storageFilament(file) {
  const parts = [];
  if (file.filament_mm) parts.push(`${(file.filament_mm / 1000).toFixed(2)} m`);
  if (file.filament_g) parts.push(file.filament_g < 10 ? `${file.filament_g.toFixed(1)} g` : `${file.filament_g.toFixed(0)} g`);
  return parts.join(', ');
}

// "PLA;PLA;PETG" -> "PLA, PETG" (`storage_types_text`).
function storageTypes(types) {
  const seen = [];
  for (const one of (types || '').split(';')) {
    const type = one.replace(/^[ "]+|[ "]+$/g, '');
    if (type && !seen.includes(type)) seen.push(type);
  }
  return seen.join(', ');
}

// `storage_modified_text`: "%Y-%m-%d %H:%M".
function storageModified(seconds) {
  if (!seconds || seconds <= 0) return '';
  const d = new Date(seconds * 1000);
  const two = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${Prefs.clock(d)}`;
}

function storageNote(text, kind = 'quiet') {
  const note = $('storage-note');
  note.className = kind;
  note.textContent = text;
}

async function showStorage() {
  if (storageBusy) return;
  const turn = ++storageTurn;
  const info = hostsState.info;
  const cloud = !isBambu() && accountPrinter();
  const target = cloud ? cloud.name : info ? info.target || info.printer : '';
  $('storage-title').textContent = target ? fmt(t('Files on %s'), target) : t('Files on the printer');
  $('storage-kind').hidden = !isBambu();
  if (isBambu()) {
    showBambuStorage(turn);
    return;
  }
  if (!cloud && info && !info.storage) {
    storageFiles = [];
    renderStorage();
    storageNote(`${t('Storage is not available for this printer.')}\n${info.storage_reason || ''}`.trim());
    return;
  }
  storageNote(t('Reading the printer\'s files...'));
  const before = storageOn;
  storageOn = { ...onDevice(), target };
  // Another printer's files are not left to act on while its are read.
  if (storageFiles.length && (before.project !== storageOn.project || before.device !== storageOn.device)) {
    const selected = storageSelected;
    storageFiles = [];
    storagePictures.clear();
    renderStorage();
    storageSelected = selected;
  }
  const on = { project: storageOn.project, device: storageOn.device };
  let files;
  try {
    ({ files } = await call('printer_files', on));
  } catch (error) {
    if (turn !== storageTurn) return;
    storageFiles = [];
    renderStorage();
    storageNote(`${t('The printer\'s files could not be listed.')}\n${error.message}`, 'error');
    return;
  }
  if (turn !== storageTurn) return;
  storageFiles = files;
  const listed = new Set(files.map((file) => file.thumbnail).filter(Boolean));
  for (const path of [...storagePictures.keys()]) if (!listed.has(path)) storagePictures.delete(path);
  storageNote(files.length ? '' : t('There are no G-code files on the printer.'));
  renderStorage();
  loadStoragePictures();
}

// A Bambu Lab printer's card (MediaFilePanel.cpp), through the bridge's
// proposed `files_list` (ULTRANET_BRIDGE.md section 15): its timelapses,
// videos or models, listed and deleted; a bridge of protocol 1.0 says
// why it cannot.
async function showBambuStorage(turn) {
  $('storage-title').textContent = t('Storage');
  storageNote(t('Loading file list...'));
  let files;
  try {
    ({ files } = await call('device_files', { project: activeId(), kind: $('storage-kind').value }));
  } catch (error) {
    if (turn !== storageTurn) return;
    storageFiles = [];
    renderStorage();
    storageNote(error.message, 'error');
    return;
  }
  if (turn !== storageTurn) return;
  storageFiles = files.map((file) => ({
    name: file.name, path: file.path, size: file.size, modified: file.time, printable: false, bambu: true,
  }));
  storageNote(files.length ? '' : t('No files'));
  renderStorage();
}

$('storage-kind').addEventListener('change', () => showStorage());

function storageSorted() {
  const order = $('storage-sort').value;
  return storageFiles.slice().sort((a, b) => {
    if (order === 'oldest') return (a.modified || 0) - (b.modified || 0);
    if (order === 'name') return a.name.localeCompare(b.name);
    if (order === 'size') return (b.size || 0) - (a.size || 0);
    return (b.modified || 0) - (a.modified || 0);
  });
}

function storagePicture(file, className) {
  const data = file.thumbnail ? storagePictures.get(file.thumbnail) : null;
  const img = el('img', { alt: '', className });
  if (data) img.src = data;
  else img.hidden = true;
  return img;
}

function renderStorage() {
  const files = storageSorted();
  // The selection stays on the same file; with none, the first one, so
  // its details and Print / Delete are there without a click.
  if (!files.some((file) => file.name === storageSelected)) storageSelected = files.length ? files[0].name : '';
  $('storage-table').hidden = !files.length;
  $('storage-body').replaceChildren(...files.map((file) => {
    const row = el('tr', { className: file.name === storageSelected ? 'on' : '' },
      el('td', { className: 'storage-pic' }, storagePicture(file)),
      el('td', { className: 'cut', textContent: file.name, title: file.name }),
      el('td', { className: 'num', textContent: storageDuration(file.print_time) }),
      el('td', { className: 'cut', textContent: storageFilament(file), title: storageTypes(file.filament_type) }),
      el('td', { className: 'num', textContent: file.size === null ? '' : sizeText(file.size) }),
      el('td', { textContent: storageModified(file.modified) }));
    row.dataset.name = file.name;
    row.setAttribute('aria-selected', String(file.name === storageSelected));
    row.addEventListener('click', () => storageSelect(file.name));
    row.addEventListener('dblclick', () => attempt(() => storagePrint()));
    return row;
  }));
  renderStorageDetails();
}

function storageSelect(name) {
  storageSelected = name;
  for (const row of $('storage-body').children) {
    const on = row.dataset.name === name;
    row.classList.toggle('on', on);
    row.setAttribute('aria-selected', String(on));
    if (on) row.scrollIntoView({ block: 'nearest' });
  }
  renderStorageDetails();
}

// `update_details`: the picture, the name, what the slicer wrote into it.
function renderStorageDetails() {
  const file = storageFiles.find((one) => one.name === storageSelected);
  $('storage-details').hidden = !storageFiles.length;
  if (!file) {
    $('storage-detail-name').textContent = storageFiles.length ? t('Select a file to see its details.') : '';
    $('storage-detail-text').textContent = '';
    $('storage-preview').hidden = true;
    $('storage-print').disabled = true;
    $('storage-delete').disabled = true;
    return;
  }
  const slash = file.name.lastIndexOf('/');
  $('storage-detail-name').textContent = file.name.slice(slash + 1);
  const lines = [];
  const line = (label, value) => { if (value) lines.push(`${label}: ${value}`); };
  if (slash >= 0) line(t('Folder'), file.name.slice(0, slash));
  line(t('Print time'), storageDuration(file.print_time));
  line(t('Filament'), storageFilament(file));
  line(t('Filament type'), storageTypes(file.filament_type));
  if (file.layer_count) line(t('Layers'), String(file.layer_count));
  if (file.layer_height) line(t('Layer height'), `${file.layer_height.toFixed(2)} mm`);
  if (file.object_height) line(t('Height'), `${file.object_height.toFixed(1)} mm`);
  if (file.nozzle_diameter) line(t('Nozzle'), `${file.nozzle_diameter.toFixed(2)} mm`);
  line(t('Size'), file.size === null ? '' : sizeText(file.size));
  line(t('Modified'), storageModified(file.modified));
  line(t('Sliced with'), file.slicer);
  if (!file.printable) lines.push(t('This file type cannot be started from here.'));
  $('storage-print').hidden = Boolean(file.bambu);
  $('storage-delete').hidden = !file.bambu && !storageDeletes();
  $('storage-detail-text').textContent = lines.join('\n');
  const picture = file.thumbnail ? storagePictures.get(file.thumbnail) : null;
  // No picture to come (a printer whose list has none): no empty square.
  $('storage-preview').parentElement.hidden = !file.thumbnail;
  $('storage-preview').hidden = !picture;
  if (picture) $('storage-preview').src = picture;
  else $('storage-preview').removeAttribute('src');
  $('storage-print').disabled = storageBusy || !file.printable;
  $('storage-delete').disabled = storageBusy;
}

// A Flashforge printer has no command that deletes a file, and a Creality's
// is not known.
const storageDeletes = () => !(hostsState.info && hostsState.info.storage_delete === false);

const storageCall = () => ({ project: storageOn.project, device: storageOn.device });

// The pictures, one at a time: the selected file's first, then the rows in
// the order shown (the reference fetches the visible rows and a margin).
async function loadStoragePictures() {
  const on = storageCall();
  const turn = ++storagePictureTurn;
  const files = storageSorted();
  const selected = files.find((file) => file.name === storageSelected);
  const order = selected ? [selected, ...files.filter((file) => file !== selected)] : files;
  for (const file of order.slice(0, 60)) {
    if (!file.thumbnail || storagePictures.has(file.thumbnail)) continue;
    let picture = null;
    try {
      ({ picture } = await call('printer_file_thumbnail', { ...on, path: file.thumbnail }));
    } catch {
      picture = null;
    }
    if (turn !== storagePictureTurn) return;
    storagePictures.set(file.thumbnail, picture);
    for (const row of $('storage-body').children) {
      if (row.dataset.name === file.name && picture) {
        const img = row.querySelector('.storage-pic img');
        img.src = picture;
        img.hidden = false;
      }
    }
    if (file.name === storageSelected) renderStorageDetails();
  }
}

function storageSetBusy(busy) {
  storageBusy = busy;
  $('storage-refresh').disabled = busy;
  renderStorageDetails();
}

$('storage-print').addEventListener('click', () => attempt(() => storagePrint()));
$('storage-delete').addEventListener('click', () => attempt(() => storageDelete()));
// Enter prints, Delete deletes, the arrows move the selection, while the
// list has the focus; F5 lists again anywhere in the tab.
$('storage-table').addEventListener('keydown', (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  const files = storageSorted();
  const at = files.findIndex((file) => file.name === storageSelected);
  if (event.key === 'Enter') {
    event.preventDefault();
    attempt(() => storagePrint());
  } else if (event.key === 'Delete') {
    event.preventDefault();
    attempt(() => storageDelete());
  } else if ((event.key === 'ArrowDown' || event.key === 'ArrowUp') && files.length) {
    event.preventDefault();
    const next = Math.max(0, Math.min(files.length - 1, at + (event.key === 'ArrowDown' ? 1 : -1)));
    storageSelect(files[next].name);
  }
});
$('device-storage').addEventListener('keydown', (event) => {
  if (event.key !== 'F5') return;
  event.preventDefault();
  if (!storageBusy) showStorage();
});
document.addEventListener('keydown', (event) => {
  if (event.key !== 'F5' || $('device-storage').hidden || state.tab !== 'device') return;
  if ($('device-storage').contains(document.activeElement)) return;
  // A dialog open over the tab keeps the key.
  if (document.querySelector('dialog[open]')) return;
  event.preventDefault();
  if (!storageBusy) showStorage();
});

// PrinterStoragePanel.cpp `on_delete`: the selected file.
async function storageDelete() {
  const file = storageFiles.find((one) => one.name === storageSelected);
  if (storageBusy || !file || (!file.bambu && !storageDeletes())) return;
  if (file.bambu) {
    await bambuStorageDelete(file);
    return;
  }
  const printer = storageOn.target;
  const on = storageCall();
  const yes = await confirmBox(t('Delete file'), fmt(t('Delete "%s" from %s?\nThis cannot be undone.'), file.name, printer), t('Delete'), t('Cancel'));
  if (!yes) return;
  storageSetBusy(true);
  storageNote(fmt(t('Deleting %s...'), file.name));
  let answer;
  try {
    answer = await call('printer_file_delete', { ...on, name: file.name });
  } catch (error) {
    storageSetBusy(false);
    storageNote('');
    await inform(t('Delete file'), `${fmt(t('Could not delete "%s".'), file.name)}\n\n${error.message}`);
    return;
  }
  storageSetBusy(false);
  storageFiles = storageFiles.filter((one) => one.name !== file.name);
  renderStorage();
  storageNote(fmt(answer.gone ? t('%s was already gone from the printer.') : t('Deleted %s.'), file.name));
}

// MediaFilePanel.cpp l.580: the session asks, the file is deleted only
// once confirmed.
async function bambuStorageDelete(file) {
  const asked = await call('device_file_delete', { project: activeId(), path: file.path });
  if (!asked.confirm) return;
  if (!await confirmBox(asked.confirm.title, asked.confirm.lines.join('\n\n'), asked.confirm.ok, t('Cancel'))) return;
  storageSetBusy(true);
  storageNote(fmt(t('Deleting %s...'), file.name));
  try {
    await call('device_file_delete', { project: activeId(), path: file.path, confirmed: true });
  } catch (error) {
    storageSetBusy(false);
    storageNote('');
    await inform(t('Delete file'), `${fmt(t('Could not delete "%s".'), file.name)}\n\n${error.message}`);
    return;
  }
  storageSetBusy(false);
  storageFiles = storageFiles.filter((one) => one !== file);
  renderStorage();
  storageNote(fmt(t('Deleted %s.'), file.name));
}

// PrinterStoragePanel.cpp `on_print`: what the printer is doing first, a
// print never over a running or paused job; then the question with what
// the file holds; the printer is asked again just before it starts.
// The Centauri Carbon's choices of the last send, for a start from Storage
// (the reference's `start_options`); other printers ignore them.
function storageStartOptions() {
  if (hostsState.info && hostsState.info.offers.flashforge) {
    const [leveling, timelapse, flow, inspect] = FLASHFORGE_TICKS.map(([, key, first]) => (remembered.get(key) ?? first) === '1');
    return { leveling, timelapse, flow_calibrate: flow, first_layer_inspection: inspect };
  }
  return {
    timelapse: remembered.get('elegoolink_timelapse') === '1',
    leveling: remembered.get('elegoolink_heated_bed_leveling') === '1',
    smooth_plate: remembered.get('elegoolink_smooth_plate') === '1',
  };
}

async function storagePrint() {
  const file = storageFiles.find((one) => one.name === storageSelected);
  if (storageBusy || !file || !file.printable) return;
  const printer = storageOn.target;
  const on = storageCall();
  storageSetBusy(true);
  storageNote(t('Asking the printer whether it is free...'));
  const options = storageStartOptions();
  let check;
  try {
    check = await call('printer_file_check', { ...on, name: file.name, options });
  } catch (error) {
    storageSetBusy(false);
    storageNote('');
    await inform(t('Print'), `${t('The printer could not be asked whether it is free.')}\n\n${error.message}`);
    return;
  }
  storageSetBusy(false);
  storageNote('');
  if (check.busy) {
    const what = check.state === 'paused' ? t('The printer has a paused print.')
      : check.state === 'printing' ? t('The printer is printing.') : t('The printer is busy.');
    await inform(t('Print'), `${what}${check.current ? ` (${check.current})` : ''}\n${t('Finish or cancel that job before starting another one.')}`);
    return;
  }
  let details = '';
  if (file.print_time) details += `${t('Print time')}: ${storageDuration(file.print_time)}\n`;
  if (storageFilament(file)) details += `${t('Filament')}: ${storageFilament(file)}${file.filament_type ? ` (${storageTypes(file.filament_type)})` : ''}\n`;
  // What this printer adds before a start (English, as the reference's
  // printer messages on this tab): a Centauri Carbon's choices and CANVAS.
  if (check.advice) details += `${details ? '\n' : ''}${check.advice}\n\n`;
  const question = `${fmt(t('Start printing "%s" on %s?'), file.name, printer)}\n\n${details}${t('The file prints exactly as it was sliced. Make sure the build plate is clear and the filament the file was sliced for is loaded.')}`;
  if (!(await confirmBox(t('Print'), question, t('Print'), t('Cancel')))) return;
  storageSetBusy(true);
  storageNote(fmt(t('Starting %s...'), file.name));
  try {
    await call('printer_file_print', { ...on, name: file.name, options });
  } catch (error) {
    storageSetBusy(false);
    storageNote('');
    await inform(t('Print'), `${fmt(t('The print of "%s" did not start.'), file.name)}\n\n${error.message}`);
    return;
  }
  storageSetBusy(false);
  storageNote(fmt(t('Print started: %s. Follow it on the printer page.'), file.name));
}

$('storage-sort').addEventListener('change', renderStorage);

// What was sent before the page was loaded again is still in the queue.
call('print_queue').then((queue) => {
  hostsState.queue = queue;
  if (queue.busy) watchQueue();
}, () => {});
