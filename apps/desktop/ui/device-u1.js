'use strict';

// A Snapmaker U1's "Status" (device.js draws the other families'), with the
// panels of the reference's bundled page (resources/web/flutter_web) in
// their places: "Camera" and "Control" over "Printing Task" and "Filament".
// The page's icons, controls, names and steps, in this app's own look; the
// icons are drawn for it. Every command goes through `deviceCommand`: asked
// first, sent once confirmed ("Edit Filament" is its own question).

const u1Page = { tool: 0, step: 10, camera: 'live', setting: null };

const u1Svg = (box, drawing, className = '') => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', box);
  svg.setAttribute('aria-hidden', 'true');
  if (className) svg.setAttribute('class', className);
  svg.innerHTML = drawing;
  return svg;
};
const u1Icons = {
  // A toolhead's number in a nozzle.
  nozzle: (number) => `<path d="M4,2.5h12v9.2L11.6,16v1.8H8.4V16L4,11.7z"/><text x="10" y="11.2">${Number(number)}</text>`,
  bed: () => '<path d="M2.5,13.5h15v3h-15zM6,10.8c-1.6-1.8,1.6-3.4,0-5.6M10,10.8c-1.6-1.8,1.6-3.4,0-5.6M14,10.8c-1.6-1.8,1.6-3.4,0-5.6"/>',
  lamp: () => '<path d="M7.6,13.6c0-1.9-2.3-2.7-2.3-5.6a4.7,4.7,0,0,1,9.4,0c0,2.9-2.3,3.7-2.3,5.6zM7.8,15.6h4.4M8.6,17.5h2.8"/>',
  fan: () => '<circle cx="10" cy="10" r="1.6"/><path d="M10,8.4C7.4,6.6,8,2.7,10.8,2.7c2.6,0,2.6,3.4.6,5.9M11.4,10.8c2.9-1.3,6,1.2,4.6,3.6-1.3,2.3-4.2.6-5.4-2.4M8.6,10.8c-.3,3.2-4,4.6-5.4,2.2C1.9,10.8,4.8,9.1,8.4,9.6"/>',
  dial: () => '<circle cx="10" cy="10" r="7"/><path d="M10,10l3.2-3.2M5.8,12.5a4.9,4.9,0,0,1,6.3-6.9"/><circle cx="10" cy="10" r="0.8"/>',
  edit: () => '<path d="M4,16l.8-3.4L13.2,4.2l2.6,2.6L7.4,15.2zM11.6,5.8l2.6,2.6"/>',
  more: () => '<path d="M8,5.5l4.5,4.5L8,14.5"/>',
  head: () => '<path class="cable" d="M24,1h12v13H24z"/><rect class="body" x="4" y="13" width="52" height="86" rx="7"/><path class="edge" d="M4,86h52"/><path class="tip" d="M23,99h14v5l-4.5,5h-5l-4.5-5z"/>',
};

// ---- the four panels ----

// The places of a printer that has not answered yet: each reading says so.
const u1Places = () => ({
  heaters: [
    ...['', '1', '2', '3'].map((n, index) => ({ id: `extruder${n}`, label: `T${index + 1}` })),
    { id: 'heater_bed', label: t('Bed') },
  ],
  fans: [{ id: 'fan', label: t('Fan') }],
  light: true,
  speed: {},
});

function drawU1(known, r, answer) {
  // Another printer: nothing of the one before is left standing.
  const on = JSON.stringify(onDevice());
  if (u1Page.on !== on) {
    Object.assign(u1Page, { on, tool: 0 });
    closeU1Setting();
    closeU1Film();
    if (u1Page.camera === 'lapse') readU1Films();
  }
  const caps = known || u1Places();
  drawU1Task(known, r, answer);
  drawU1Readings(caps, r);
  drawU1Setting(caps, r);
  drawU1Moves(caps, r);
  drawU1Heads(caps, r);
  // The films are played from the printer's own address.
  if (known || accountPrinter()) {
    const films = Boolean(known && known.timelapse);
    if (!films && !$('u1-lapse').hidden) $('u1-tab-live').click();
    $('u1-tab-lapse').hidden = !films;
  }
  drawU1Files(r);
  if (!known) for (const control of $('u1').querySelectorAll('.dv-control')) control.disabled = true;
}

const u1Heads = (caps) => caps.heaters.filter((heater) => heater.id !== 'heater_bed' && heater.id.startsWith('extruder'));
const u1Slot = (r, label) => (r ? r.slots.flatMap((group) => group.slots).find((slot) => slot.name === label) : null) || null;

// "Control", left: an icon and what it reads; one that is set opens its
// setting beside it.
function drawU1Readings(caps, r) {
  const box = $('u1-readings');
  const of = JSON.stringify([caps.heaters, caps.fans, caps.light, caps.speed]);
  if (box.dataset.for !== of) {
    box.dataset.for = of;
    closeU1Setting();
    const row = (key, icon, label, more) => {
      const button = el('button', { type: 'button', className: 'u1-reading dv-control', title: label }, u1Svg('0 0 20 20', icon), el('span', { className: 'num' }));
      if (more) button.append(u1Svg('0 0 20 20', u1Icons.more(), 'more'));
      button.dataset.key = key;
      button.dataset.label = label;
      button.setAttribute('aria-expanded', 'false');
      button.setAttribute('aria-controls', 'u1-setting');
      button.addEventListener('click', () => openU1Setting(key));
      return button;
    };
    let lamp = [];
    if (caps.light) {
      const tick = el('input', { type: 'checkbox', className: 'dv-control', id: 'u1-light' });
      tick.setAttribute('role', 'switch');
      tick.setAttribute('aria-label', t('Lamp'));
      tick.addEventListener('change', () => attempt(async () => {
        const on = tick.checked;
        // Shown as it is until the printer says otherwise.
        tick.checked = !on;
        await deviceCommand({ action: 'light', on });
      }));
      lamp = [el('label', { className: 'switch u1-reading', title: t('Lamp') }, u1Svg('0 0 20 20', u1Icons.lamp()), tick)];
    }
    const heads = u1Heads(caps);
    box.replaceChildren(
      ...caps.heaters.map((heater) => row(heater.id, heads.includes(heater) ? u1Icons.nozzle(heads.indexOf(heater) + 1) : u1Icons.bed(), heater.label, false)),
      ...lamp,
      ...(caps.fans.length ? [row('fans', u1Icons.fan(), t('Fan'), true)] : []),
      ...(caps.speed ? [row('speed', u1Icons.dial(), t('Speed'), true)] : []));
  }
  for (const button of box.querySelectorAll('button')) {
    const { key, label } = button.dataset;
    const heater = r ? r.heaters.find((one) => one.id === key) : null;
    let said = heater ? `${Math.round(heater.now)} / ${Math.round(heater.target)} °C` : t('N/A');
    if (key === 'fans') said = '';
    if (key === 'speed') said = r && r.speed !== null ? `${r.speed}%` : t('N/A');
    button.querySelector('span').textContent = said;
    button.classList.toggle('on', Boolean(heater && heater.target > 0) || (key === 'fans' && Boolean(r) && r.fans.some((fan) => fan.percent > 0)));
    const fans = key === 'fans' && r ? r.fans.map((fan) => `${caps.fans.find((one) => one.id === fan.id)?.label} ${fan.percent} %`).join(', ') : '';
    button.title = [label, fans || said].join(': ');
    button.setAttribute('aria-label', button.title);
  }
  if (caps.light && document.activeElement !== $('u1-light')) $('u1-light').checked = Boolean(r && r.light);
}

function openU1Setting(key) {
  const again = u1Page.setting === key;
  closeU1Setting();
  if (again || !deviceState.caps) return;
  u1Page.setting = key;
  const button = $('u1-readings').querySelector(`[data-key="${key}"]`);
  button.setAttribute('aria-expanded', 'true');
  const box = $('u1-setting');
  const { caps, reading } = deviceState;
  const heater = caps.heaters.find((one) => one.id === key);
  box.dataset.for = '';
  box.setAttribute('aria-label', button.dataset.label);
  if (heater) {
    box.replaceChildren(el('div', { className: 'dv-row' }, el('span', { className: 'dv-label', textContent: heater.label }), ...heaterControls(heater)));
  } else if (key === 'speed') {
    const { min, max } = caps.speed;
    const input = el('input', { type: 'number', min, max, step: 10, className: 'dv-control', title: `${min} - ${max} %`, value: reading && reading.speed !== null ? reading.speed : '' });
    input.setAttribute('aria-label', t('Speed'));
    input.addEventListener('change', () => attempt(async () => {
      if (input.value === '') return;
      input.blur();
      await deviceCommand({ action: 'speed', value: Number(input.value) });
    }));
    box.replaceChildren(el('div', { className: 'dv-row' }, el('span', { className: 'dv-label', textContent: t('Speed') }), el('span', { className: 'num dv-now' }), input, el('span', { className: 'quiet', textContent: '%' })));
  }
  box.hidden = false;
  drawU1Setting(caps, reading);
  // Beside its reading, and never past the panel's foot.
  const room = box.parentElement.clientHeight - box.offsetHeight;
  box.style.top = `${Math.max(0, Math.min(button.offsetTop, room))}px`;
  box.querySelector('input, select')?.focus();
}

function drawU1Setting(caps, r) {
  const key = u1Page.setting;
  if (!key) return;
  const box = $('u1-setting');
  const heater = caps.heaters.find((one) => one.id === key);
  if (heater) drawHeater(box, heater, r);
  else if (key === 'fans') drawFans(caps, r, box);
  else box.querySelector('.dv-now').textContent = r && r.speed !== null ? `${r.speed} %` : t('N/A');
}

function closeU1Setting(back = false) {
  const key = u1Page.setting;
  if (!key) return;
  u1Page.setting = null;
  $('u1-setting').hidden = true;
  $('u1-setting').replaceChildren();
  const button = $('u1-readings').querySelector(`[data-key="${key}"]`);
  button?.setAttribute('aria-expanded', 'false');
  if (back) button?.focus();
}

document.addEventListener('pointerdown', (event) => {
  if (u1Page.setting && !event.target.closest('#u1-setting, #u1-readings, dialog')) closeU1Setting();
});
window.addEventListener('resize', () => closeU1Setting());
$('u1-control').addEventListener('keydown', (event) => {
  if (event.key !== 'Escape' || !u1Page.setting) return;
  event.stopPropagation();
  closeU1Setting(true);
});

// "Control", right: the toolhead picked, the step, home, and the moves.
function drawU1Moves(caps, r) {
  const heads = u1Heads(caps);
  if (u1Page.tool >= heads.length) u1Page.tool = 0;
  const tools = $('u1-tools');
  if (tools.dataset.for !== String(heads.length)) {
    tools.dataset.for = String(heads.length);
    tools.replaceChildren(...heads.map((head, index) => u1Choice(`${t('Tool')}${index + 1}`, head.label, () => { u1Page.tool = index; })));
  }
  const steps = $('u1-steps');
  if (!steps.childElementCount) {
    steps.replaceChildren(...[10, 1, 0.1].map((mm) => u1Choice(`${mm}mm`, `${mm} mm`, () => { u1Page.step = mm; })));
  }
  [...tools.children].forEach((button, index) => {
    button.setAttribute('aria-pressed', String(index === u1Page.tool));
    button.classList.toggle('set', Boolean(u1Slot(r, heads[index].label)?.held));
  });
  [...steps.children].forEach((button, index) => button.setAttribute('aria-pressed', String([10, 1, 0.1][index] === u1Page.step)));
  for (const [id, axis, way] of u1Jogs) {
    const button = $(id);
    button.title = `${axis === 'z' ? t('Heated Bed') : axis.toUpperCase()} ${way * u1Page.step > 0 ? '+' : ''}${way * u1Page.step} mm`;
    button.setAttribute('aria-label', button.title);
  }
  const held = Boolean(u1Slot(r, heads[u1Page.tool]?.label)?.held);
  $('u1-pick').textContent = held ? t('Park Extruder') : t('Pick Extruder');
  $('u1-pick').title = heads.length ? `${$('u1-pick').textContent}: ${heads[u1Page.tool].label}` : '';
  // As the reference, off while a print runs: pressed, they say why.
  $('u1-moves').classList.toggle('off', Boolean(r && ['printing', 'preparing'].includes(r.state)));
}

function u1Choice(text, title, chosen) {
  const button = el('button', { type: 'button', textContent: text, title });
  button.addEventListener('click', () => {
    chosen();
    if (deviceState.caps) drawU1Moves(deviceState.caps, deviceState.reading);
  });
  return button;
}

// The page's directions: the bed's up is Z-, the bed coming to the nozzle.
const u1Jogs = [['u1-x-left', 'x', -1], ['u1-x-right', 'x', 1], ['u1-y-up', 'y', 1], ['u1-y-down', 'y', -1], ['u1-z-up', 'z', -1], ['u1-z-down', 'z', 1]];
for (const [id, axis, way] of u1Jogs) {
  $(id).addEventListener('click', () => attempt(() => deviceCommand({ action: 'jog', axis, mm: way * u1Page.step })));
}
for (const [id, mm] of [['u1-e-up', -10], ['u1-e-down', 10]]) {
  $(id).title = `${t('Extruder')} ${mm > 0 ? '+' : ''}${mm} mm`;
  $(id).setAttribute('aria-label', $(id).title);
  $(id).addEventListener('click', () => attempt(() => deviceCommand({ action: 'extrude', mm })));
}
$('u1-xy').title = `${t('Go Home')}: X, Y`;
$('u1-xy').setAttribute('aria-label', $('u1-xy').title);
$('u1-xy').addEventListener('click', () => attempt(() => deviceCommand({ action: 'home', axes: 'xy' })));
$('u1-home').addEventListener('click', () => attempt(() => deviceCommand({ action: 'home' })));
$('u1-pick').addEventListener('click', () => attempt(() => {
  const head = u1Heads(deviceState.caps)[u1Page.tool];
  return deviceCommand({ action: 'tool', index: u1Page.tool, park: Boolean(u1Slot(deviceState.reading, head.label)?.held) });
}));
for (const id of ['u1-refresh-control', 'u1-refresh-filament']) $(id).addEventListener('click', () => watchDevice(true));

// "Printing Task": the job, or the printer's files.
function drawU1Task(caps, r, answer) {
  const state = r ? r.state : 'offline';
  const job = Boolean(r && r.file);
  $('u1-state').textContent = r ? r.said : answer.said;
  $('u1-state').className = `u1-state ${state}`;
  const info = hostsState.info || {};
  const device = (info.devices || []).find((one) => one.id === info.device);
  $('u1-name').textContent = (accountPrinter() || {}).name || (device && (device.name || device.print_host)) || info.printer || '';
  const message = r ? (r.message === r.said ? '' : r.message) : answer.error;
  $('u1-message').hidden = !message;
  $('u1-message').textContent = message || '';
  $('u1-message').className = r ? 'quiet' : 'error';
  $('u1-info').classList.toggle('none', !job);
  $('u1-file').textContent = job ? r.file : t('N/A');
  $('u1-file').title = job ? r.file : '';
  const percent = (r && r.percent) || 0;
  $('u1-percent').textContent = `${percent}%`;
  $('u1-bar').style.width = `${percent}%`;
  $('u1-layer').textContent = `${(r && r.layer) || 0}/${(r && r.total_layers) || 0}`;
  $('u1-left').textContent = r && r.left_text ? `-${r.left_text}` : '0h0m';
  const pause = $('u1-pause');
  const paused = state === 'paused';
  pause.classList.toggle('paused', state !== 'printing');
  pause.title = paused ? t('Resume') : t('Pause');
  pause.setAttribute('aria-label', pause.title);
  pause.disabled = deviceState.busy || !caps || !(paused ? caps.resume : caps.pause && state === 'printing');
  $('u1-stop').disabled = deviceState.busy || !caps || !caps.stop || !['printing', 'paused', 'preparing'].includes(state);
  drawU1Plate(r);
}

$('u1-pause').addEventListener('click', () => attempt(() => deviceCommand({ action: deviceState.reading && deviceState.reading.state === 'paused' ? 'resume' : 'pause' })));
$('u1-stop').addEventListener('click', () => attempt(() => deviceCommand({ action: 'stop' })));

// The printer's files, listed when Status is opened and when a print begins
// or ends; the rest of the page does not wait for them. The picture is the
// one the printer keeps beside the file it prints.
const u1Files = { of: null, files: [], note: '', plate: null, picture: null };

function drawU1Files(r) {
  // Through the account the files are not listed; none of the printer looked
  // at before may stay.
  if (accountPrinter() || !(hostsState.info && hostsState.info.storage)) {
    if (!$('u1-files-pane').hidden) $('u1-tab-info').click();
    $('u1-tab-files').hidden = true;
    Object.assign(u1Files, { of: null, files: [], note: '', plate: null, picture: null });
    return;
  }
  $('u1-tab-files').hidden = false;
  const on = onDevice();
  const of = JSON.stringify([on.project, on.device, Boolean(r && ['printing', 'paused'].includes(r.state)), (r && r.file) || '']);
  if (r && u1Files.of !== of && hostsState.deviceTab === 'status') {
    const before = JSON.parse(u1Files.of || '[]');
    if (before[0] !== on.project || before[1] !== on.device) Object.assign(u1Files, { files: [], note: t('Loading...'), plate: null, picture: null });
    u1Files.of = of;
    readU1Files(on, of);
  }
  renderU1Files();
}

async function readU1Files(on, of) {
  let read;
  try {
    const { files } = await call('printer_files', on);
    files.sort((a, b) => (b.modified || 0) - (a.modified || 0));
    read = { files, note: files.length ? '' : t('There are no G-code files on the printer.') };
  } catch (error) {
    read = { files: [], note: `${t('The printer\'s files could not be listed.')}\n${error.message}` };
  }
  if (u1Files.of !== of) return;
  Object.assign(u1Files, read);
  renderU1Files();
  drawU1Plate(deviceState.reading);
}

function renderU1Files() {
  const box = $('u1-files');
  $('u1-files-note').textContent = u1Files.note;
  $('u1-files-note').hidden = !u1Files.note;
  const newest = u1Files.files.slice(0, 30);
  const drawn = JSON.stringify(newest);
  if (box.dataset.for === drawn) return;
  box.dataset.for = drawn;
  box.replaceChildren(...newest.map((file) => {
    const button = el('button', { type: 'button', className: 'u1-file', title: file.name },
      el('span', { className: 'u1-file-name', textContent: file.name }),
      el('span', { className: 'quiet u1-file-more', textContent: [storageDuration(file.print_time), storageModified(file.modified)].filter(Boolean).join(' · ') }));
    button.addEventListener('click', () => openU1Storage(file.name));
    return button;
  }));
}

function drawU1Plate(r) {
  const file = r && r.file ? u1Files.files.find((one) => one.name === r.file) : null;
  const plate = file && file.thumbnail ? file.thumbnail : null;
  if (plate !== u1Files.plate) {
    Object.assign(u1Files, { plate, picture: null });
    if (plate) {
      call('printer_file_thumbnail', { ...onDevice(), path: plate }).then(({ picture }) => {
        if (u1Files.plate !== plate) return;
        u1Files.picture = picture;
        drawU1Plate(deviceState.reading);
      }, () => { /* The plate's place stays empty. */ });
    }
  }
  const img = $('u1-plate');
  img.hidden = !u1Files.picture;
  $('u1-plate-none').toggleAttribute('hidden', Boolean(u1Files.picture));
  if (!u1Files.picture) img.removeAttribute('src');
  else if (img.src !== u1Files.picture) img.src = u1Files.picture;
}

// "Storage", with the file picked: printing and deleting it are there.
function openU1Storage(name) {
  if (name) storageSelected = name;
  hostsState.deviceTab = 'storage';
  showPrinterPage();
}
$('u1-files-all').addEventListener('click', () => openU1Storage(''));

function u1Tabs(tabs, opened = () => {}) {
  for (const [id, pane] of tabs) {
    $(id).addEventListener('click', () => {
      for (const [other, shown] of tabs) {
        $(other).setAttribute('aria-selected', String(other === id));
        $(shown).hidden = shown !== pane;
      }
      opened(pane);
    });
  }
}
u1Tabs([['u1-tab-info', 'u1-info'], ['u1-tab-files', 'u1-files-pane']]);
u1Tabs([['u1-tab-live', 'u1-live'], ['u1-tab-lapse', 'u1-lapse']], (pane) => {
  u1Page.camera = pane === 'u1-live' ? 'live' : 'lapse';
  closeU1Film();
  if (deviceState.caps) drawCamera(deviceState.caps, deviceState.reading);
  if (pane === 'u1-lapse') readU1Films();
});

// "Camera", second tab: the time-lapses the printer keeps, asked for when
// the tab is opened; the one picked is played from the printer.
const u1Films = { turn: 0 };

async function readU1Films() {
  const turn = ++u1Films.turn;
  const said = (text) => {
    $('u1-films-note').textContent = text;
    $('u1-films-note').hidden = !text;
  };
  $('u1-films').replaceChildren();
  said(t('Loading file list...'));
  let files;
  try {
    ({ files } = await call('device_files', { ...onDevice(), kind: 'timelapse' }));
  } catch (error) {
    if (turn === u1Films.turn) said(error.message);
    return;
  }
  if (turn !== u1Films.turn) return;
  said(files.length ? '' : t('No files'));
  $('u1-films').replaceChildren(...files.map((film) => {
    const button = el('button', { type: 'button', className: 'u1-film', title: `${t('Play')}: ${film.name}` },
      el('span', { className: 'u1-film-picture' }, film.picture ? el('img', { src: film.picture, alt: '' }) : ''),
      el('span', { className: 'u1-file-name', textContent: film.name }),
      el('span', { className: 'quiet u1-file-more', textContent: [film.length, storageModified(film.time), film.size ? sizeText(film.size) : ''].filter(Boolean).join(' · ') }));
    button.disabled = !framable(film.url);
    button.addEventListener('click', () => {
      $('u1-film-name').textContent = film.name;
      $('u1-film-frame').src = film.url;
      $('u1-film').hidden = false;
      $('u1-film-back').focus();
    });
    return button;
  }));
}

function closeU1Film() {
  if ($('u1-film').hidden) return;
  $('u1-film').hidden = true;
  $('u1-film-frame').removeAttribute('src');
}
$('u1-film-back').addEventListener('click', () => {
  closeU1Film();
  $('u1-films').querySelector('button')?.focus();
});

// "Filament": the toolheads drawn as toolheads. They stand as soon as the
// printer is known, and only what is on them changes.
function drawU1Heads(caps, r) {
  const box = $('u1-heads');
  const heads = u1Heads(caps);
  if (box.dataset.for !== JSON.stringify(heads)) {
    box.dataset.for = JSON.stringify(heads);
    box.replaceChildren(...heads.map((heater, index) => {
      const edit = el('button', { type: 'button', className: 'icon tool u1-head-edit', hidden: true, title: `${t('Edit Filament')}: ${heater.label}` }, u1Svg('0 0 20 20', u1Icons.edit()));
      edit.setAttribute('aria-label', edit.title);
      edit.addEventListener('click', () => attempt(() => editU1Filament(index)));
      const head = el('figure', { className: 'u1-head' },
        el('div', { className: 'u1-head-drawn' }, u1Svg('0 0 60 110', u1Icons.head()),
          el('span', { className: 'u1-head-number', textContent: index + 1 }),
          el('span', { className: 'u1-head-type' }), edit),
        el('figcaption', { className: 'quiet' }));
      head.dataset.head = heater.label;
      return head;
    }));
  }
  for (const heater of heads) {
    const head = box.querySelector(`[data-head="${heater.label}"]`);
    const slot = u1Slot(r, heater.label);
    const loaded = Boolean(slot && slot.loaded);
    const type = slot ? (loaded ? slot.type || '?' : t('Empty')) : t('N/A');
    head.classList.toggle('active', Boolean(slot && slot.active));
    head.classList.toggle('empty', !loaded);
    head.title = [heater.label, type, loaded ? slot.detail : ''].filter(Boolean).join(' ');
    // Not on a spool the printer has read itself, nor on an empty toolhead,
    // nor while a print is on the printer: the session refuses those.
    head.querySelector('.u1-head-edit').hidden = !(loaded && slot.edit) || ['printing', 'paused', 'preparing'].includes(r.state);
    const number = head.querySelector('.u1-head-number');
    const color = loaded ? slot.color : '';
    number.style.background = color;
    number.classList.toggle('on-light', /^#[0-9a-f]{6}$/i.test(color) && brightness(color) > 0.55);
    head.querySelector('.u1-head-type').textContent = type;
    head.querySelector('figcaption').textContent = loaded ? slot.detail : '';
  }
}

// The page's "Edit Filament": its makers, types and kinds, and its colours.
const u1Colours = ['FFFFFF', 'E0E0E0', '8C9099', '000000', '6F4C2F', 'FEE5A5', 'F4C032', 'F8F81C', 'BEC9A5', '2D9E59', '39FF14', '1B5E20', '8BD5EE', '4DB6AC', '1E88E5', '003776', '6C5BB1', '8E24AA', 'D81B60', 'F55A7C', 'E72F1D', 'F3D6E5', 'F78E0E'];

async function editU1Filament(index) {
  const { caps, reading } = deviceState;
  const on = onDevice();
  const head = u1Heads(caps)[index];
  const slot = u1Slot(reading, head.label);
  if (!slot) return;
  const list = caps.filaments;
  const name = (one) => `${one.vendor} ${one.sub}`.trim();
  const now = list.find((one) => one.type === slot.type && name(one) === slot.detail) || list.find((one) => one.vendor === 'Generic' && one.type === slot.type) || list[0];
  const vendor = $('u1-filament-vendor');
  const type = $('u1-filament-type');
  vendor.replaceChildren(...[...new Set(list.map((one) => one.vendor))].map((one) => new Option(one, one)));
  vendor.value = now.vendor;
  const types = () => type.replaceChildren(...list.filter((one) => one.vendor === vendor.value).map((one) => new Option(one.name, list.indexOf(one))));
  types();
  type.value = list.indexOf(now);
  vendor.onchange = types;
  $('u1-filament-head').textContent = [head.label, slot.type, slot.detail].filter(Boolean).join(' ');
  $('u1-filament-color').value = slot.color || '#ffffff';
  $('u1-filament-colors').replaceChildren(...u1Colours.map((code) => {
    const swatch = el('button', { type: 'button', className: 'swatch', style: `background:#${code}`, title: `#${code}` });
    swatch.setAttribute('aria-label', swatch.title);
    swatch.addEventListener('click', () => { $('u1-filament-color').value = `#${code.toLowerCase()}`; });
    return swatch;
  }));
  if (!await modal($('u1-filament-dialog'))) return;
  const one = list[Number(type.value)];
  await deviceCommand({ action: 'filament', index, vendor: one.vendor, type: one.type, sub: one.sub, color: $('u1-filament-color').value }, { confirmed: true, on });
}
