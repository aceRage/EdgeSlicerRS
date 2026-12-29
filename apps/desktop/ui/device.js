'use strict';

// The Device page of every printer family (src/device, src/api/device.rs),
// on the Bambu monitor's layout (StatusPanel.cpp): "Printing Progress" with
// Pause / Resume / Stop, the camera where the family's API gives a
// stream, a page or frames, the temperatures, fans, speed and lamp, the axes and the
// extruder, the AMS or the toolheads; and Bambu's "HMS" and "Update".
// Everything is drawn from what the session says the printer has; a
// control it has not got is not drawn. Every command is asked first: the
// session answers the question, the page shows it, and sends the command
// again confirmed. Nothing here talks to a printer; `call` does, through
// the session.

const deviceState = {
  // The last answer of `device_read`: what the printer has and shows.
  caps: null,
  reading: null,
  timer: null,
  // Which project's printer (`onDevice`), and whether its caps were asked
  // afresh.
  project: null,
  device: undefined,
  fresh: false,
  busy: false,
  // The AMS slot picked (`slotKey`).
  slot: null,
};

// The camera while Status is looked at: whose it is (`onDevice`, null while
// none is shown), a word for the start or check it is at, so that an answer
// to one given up is not taken for this one's, the last frame, and what
// went wrong (kept until "Try again" or Device is opened again).
const liveCamera = { on: null, kind: null, turn: 0, timer: null, seq: null, failed: '' };

const heaterText = (h) => (h ? `${Math.round(h.now)} / ${Math.round(h.target)} °C` : t('N/A'));

// The printer's state, every few seconds while one of its native tabs is
// looked at. `refresh` asks what the printer has again (Device opened).
function watchDevice(refresh = false) {
  clearTimeout(deviceState.timer);
  const { project, device } = onDevice();
  if (deviceState.project !== project || deviceState.device !== device) {
    deviceState.project = project;
    deviceState.device = device;
    deviceState.caps = null;
    deviceState.reading = null;
    refresh = true;
    stopCamera();
    cameraNote('');
    // Nothing of the printer before is left standing under this one's name
    // while it is asked (one that is off takes seconds to say so).
    drawDevice({ said: '…', error: '' });
  }
  const looking = () => state.tab === 'device' && hostsState.native && activeId() === project && onDevice().device === device;
  if (!looking()) {
    stopCamera();
    return;
  }
  // Opened again: the camera is tried again too.
  if (refresh) {
    liveCamera.failed = '';
    newestFiles.of = null;
  }
  if (hostsState.deviceTab !== 'status') stopCamera();
  deviceState.timer = setTimeout(async () => {
    let answer;
    try {
      answer = await call('device_read', { project, device, refresh });
    } catch (error) {
      answer = { online: false, said: t('Offline'), error: error.message };
    }
    if (!looking()) {
      stopCamera();
      return;
    }
    drawDevice(answer);
    watchDevice(false);
  }, refresh ? 0 : 2500);
}

function stopDevice() {
  clearTimeout(deviceState.timer);
  stopCamera();
}

// The camera is let go as soon as Status is not looked at: the frame is
// pointed at nothing, and a printer that was told to start is told to stop.
function stopCamera() {
  clearTimeout(liveCamera.timer);
  const { on, kind } = liveCamera;
  if (!on) return;
  liveCamera.turn += 1;
  Object.assign(liveCamera, { on: null, kind: null, seq: null });
  $('dv-camera').removeAttribute('src');
  $('dv-camera').hidden = true;
  $('dv-camera-img').removeAttribute('src');
  $('dv-camera-img').hidden = true;
  if (kind === 'frames') call('device_camera', { ...on, action: 'stop' }).catch(() => {});
}

function cameraNote(text, again = false) {
  $('dv-camera-note').hidden = !text;
  $('dv-camera-said').textContent = text;
  $('dv-camera-again').hidden = !again;
}

// The camera could not be had: said in its place, and nothing asked again
// until the person wants it.
function cameraFailed(why) {
  stopCamera();
  liveCamera.failed = why || t('N/A');
  cameraNote(liveCamera.failed, true);
}

// The camera shown is `kind` of the printer looked at: "frames", or the
// address of a stream or page. Asks for itself alone; the readings go on.
function showCamera(kind, page) {
  const on = onDevice();
  if (liveCamera.on && liveCamera.kind === kind && JSON.stringify(liveCamera.on) === JSON.stringify(on)) return;
  stopCamera();
  liveCamera.turn += 1;
  const { turn } = liveCamera;
  Object.assign(liveCamera, { on, kind });
  cameraNote(t('Loading...'));
  const mine = () => liveCamera.turn === turn;
  if (kind === 'frames') {
    // Started by the session (a Bambu Lab printer's by the bridge); the
    // latest frame is asked for again and again and shown as data.
    call('device_camera', { ...on, action: 'start' }).then((started) => {
      if (mine()) nextFrame(turn, started.pace || 500);
    }, (error) => { if (mine()) cameraFailed(error.message); });
    return;
  }
  const show = () => {
    const frame = $('dv-camera');
    // No scripts but for a page that plays the camera with them, which is
    // the printer's own and stays in its origin.
    frame.setAttribute('sandbox', page ? 'allow-scripts allow-same-origin' : 'allow-same-origin');
    frame.src = kind;
    frame.hidden = false;
    cameraNote('');
  };
  if (!page) show();
  else call('device_camera', { ...on, action: 'check' }).then(() => { if (mine()) show(); }, (error) => { if (mine()) cameraFailed(error.message); });
}

function nextFrame(turn, pace) {
  liveCamera.timer = setTimeout(async () => {
    if (state.tab !== 'device') {
      stopCamera();
      return;
    }
    try {
      const frame = await call('device_camera', { ...liveCamera.on, action: 'frame' });
      if (liveCamera.turn !== turn) return;
      if (frame.picture && frame.seq !== liveCamera.seq) {
        liveCamera.seq = frame.seq;
        $('dv-camera-img').src = frame.picture;
        $('dv-camera-img').hidden = false;
        cameraNote('');
      }
    } catch (error) {
      if (liveCamera.turn === turn) cameraFailed(error.message);
      return;
    }
    nextFrame(turn, pace);
  }, pace);
}

$('dv-camera-again').addEventListener('click', () => {
  liveCamera.failed = '';
  if (deviceState.caps) drawCamera(deviceState.caps, deviceState.reading);
});

// The window hidden is Device not looked at.
document.addEventListener('visibilitychange', () => {
  if (document.hidden) stopCamera();
  else if (deviceState.caps && state.tab === 'device' && hostsState.native) drawCamera(deviceState.caps, deviceState.reading);
});

// ---- drawing ----

function drawDevice(answer) {
  if (answer.native === false) return;
  if (answer.caps) deviceState.caps = answer.caps;
  const caps = deviceState.caps;
  const online = Boolean(answer.reading);
  const r = online ? answer.reading : null;
  deviceState.reading = r;
  // The state over the tabs, as the reference's printer header says it.
  const line = $('device-status');
  line.hidden = false;
  line.className = online ? `state-${r.state}` : (answer.error ? 'error' : 'quiet');
  line.textContent = online ? [r.said, r.file].filter(Boolean).join(' · ') : answer.said;
  line.title = online ? (r.message || '') : (answer.error || '');
  $('device-native').classList.toggle('offline', !online);
  $('device-native').classList.toggle('u1', isU1(caps));
  drawProgress(caps, r, answer);
  $('device-native').classList.toggle('waiting', !caps);
  if (!caps) {
    // Where the camera of a U1 will be, so that nothing moves when it answers.
    $('dv-camera-card').hidden = !isU1(caps);
    $('device-native').classList.remove('no-camera');
    if (isU1(caps)) cameraNote(answer.said);
    $('dv-heads').hidden = true;
    return;
  }
  drawHeaters(caps, r);
  drawHeads(caps, r);
  drawRack(r);
  drawFans(caps, r);
  drawSpeed(caps, r);
  $('dv-light-row').hidden = !caps.light;
  if (caps.light && document.activeElement !== $('dv-light')) $('dv-light').checked = Boolean(r && r.light);
  drawAxes(caps, r);
  drawSlots(caps, r);
  drawFiles(caps, r);
  drawCamera(caps, r);
  drawHms(r);
  drawVersions(r);
  drawUpdate(caps, r);
  for (const control of $('device-native').querySelectorAll('.dv-control')) control.disabled = !online || deviceState.busy;
}

function drawProgress(caps, r, answer) {
  $('dv-file').textContent = (r && r.file) || t('N/A');
  $('dv-file').title = (r && r.file) || '';
  const percent = r && r.percent !== null && r.percent !== undefined ? r.percent : null;
  $('dv-bar').style.width = `${percent ?? 0}%`;
  $('dv-percent').textContent = percent === null ? t('N/A') : `${percent}%`;
  $('dv-said').textContent = r ? r.said : answer.said;
  // A printer that says nothing of layers has no layer line.
  $('dv-layer').textContent = r && r.total_layers
    ? t('Layer: %d/%d').replace('%d', r.layer ?? 0).replace('%d', r.total_layers)
    : '';
  $('dv-left').textContent = r && r.left_text ? `-${r.left_text}` : '';
  const message = r ? (r.message === r.said ? '' : r.message) : answer.error;
  $('dv-message').hidden = !message;
  $('dv-message').textContent = message || '';
  $('dv-message').className = r ? 'quiet' : 'error';
  const state = r ? r.state : 'offline';
  const pause = $('dv-pause');
  pause.hidden = !(caps && (caps.pause || caps.resume));
  pause.textContent = state === 'paused' ? t('Resume') : t('Pause');
  pause.disabled = deviceState.busy || !(state === 'paused' ? caps && caps.resume : caps && caps.pause && state === 'printing');
  $('dv-stop').hidden = !(caps && caps.stop);
  $('dv-stop').disabled = deviceState.busy || !['printing', 'paused', 'preparing'].includes(state);
}

// A heater's reading, and where its target can be set the field for it.
function heaterControls(heater) {
  const now = el('span', { className: 'num dv-now' });
  now.dataset.heater = heater.id;
  if (!heater.settable) return [now];
  const input = el('input', { type: 'number', min: 0, max: heater.max, step: 1, className: 'dv-control dv-target', title: `0 - ${heater.max} °C` });
  input.dataset.heater = heater.id;
  input.setAttribute('aria-label', heater.label);
  input.addEventListener('change', () => attempt(async () => {
    const target = Number(input.value);
    input.blur();
    await deviceCommand({ action: 'temperature', heater: heater.id, target });
  }));
  return [now, input, el('span', { className: 'quiet', textContent: '°C' })];
}

function drawHeater(box, heater, r) {
  const reading = r ? r.heaters.find((h) => h.id === heater.id) : null;
  const now = box.querySelector(`.dv-now[data-heater="${heater.id}"]`);
  // A heater that is only read shows its target beside it.
  if (now) now.textContent = reading ? (heater.settable || !reading.target ? `${Math.round(reading.now)} °C` : heaterText(reading)) : t('N/A');
  const input = box.querySelector(`input[data-heater="${heater.id}"]`);
  // As TempInput: the target is not written over while it is typed in.
  if (input && document.activeElement !== input) input.value = reading ? Math.round(reading.target) : '';
}

// A Snapmaker U1's page has a layout of its own (device.css `.u1`), known
// from the connection before the printer has answered.
const isU1 = (caps) => (caps ? caps.family === 'u1' : !isBambu() && hostsState.info?.route === 'snapmaker');
const isToolhead = (caps, heater) => isU1(caps) && heater.id !== 'heater_bed';

function drawHeaters(caps, r) {
  const box = $('dv-heaters');
  const heaters = caps.heaters.filter((heater) => !isToolhead(caps, heater));
  if (box.dataset.for !== JSON.stringify(heaters)) {
    box.dataset.for = JSON.stringify(heaters);
    box.replaceChildren(...heaters.map((heater) => el('div', { className: 'dv-row' },
      el('span', { className: 'dv-label', textContent: heater.label }), ...heaterControls(heater))));
  }
  for (const heater of heaters) drawHeater(box, heater, r);
}

// A U1's toolheads: the cards stand as soon as the printer is known, and
// only what is in them changes.
function drawHeads(caps, r) {
  const box = $('dv-heads');
  const heads = caps.heaters.filter((heater) => isToolhead(caps, heater));
  box.hidden = !heads.length;
  box.setAttribute('aria-label', t('Toolheads'));
  if (box.dataset.for !== JSON.stringify(heads)) {
    box.dataset.for = JSON.stringify(heads);
    box.replaceChildren(...heads.map((heater) => {
      const card = el('section', { className: 'card dv-head' },
        el('div', { className: 'dv-head-holds' },
          el('span', { className: 'swatch' }),
          el('h3', { className: 'caps', textContent: heater.label }),
          el('span', { className: 'dv-head-type' })),
        el('p', { className: 'quiet dv-head-detail' }),
        el('div', { className: 'dv-head-temp' }, ...heaterControls(heater)));
      card.dataset.head = heater.label;
      return card;
    }));
  }
  const slots = r ? r.slots.flatMap((group) => group.slots) : [];
  for (const heater of heads) {
    const card = box.querySelector(`[data-head="${heater.label}"]`);
    const slot = slots.find((held) => held.name === heater.label);
    const type = slot ? (slot.loaded ? slot.type || '?' : t('Empty')) : t('N/A');
    const detail = slot && slot.loaded ? slot.detail : '';
    card.classList.toggle('active', Boolean(slot && slot.active));
    card.classList.toggle('empty', !(slot && slot.loaded));
    card.title = [heater.label, type, detail].filter(Boolean).join(' ');
    card.querySelector('.swatch').style.background = slot && slot.loaded ? slot.color : '';
    card.querySelector('.dv-head-type').textContent = type;
    card.querySelector('.dv-head-detail').textContent = detail;
    drawHeater(box, heater, r);
  }
}

// A U1's newest files, listed when Status is opened and when a print begins
// or ends; the rest of the page does not wait for them.
const newestFiles = { of: null, files: [], note: '' };

function drawFiles(caps, r) {
  const shown = isU1(caps) && !accountPrinter() && Boolean(hostsState.info && hostsState.info.storage);
  $('dv-files-card').hidden = !shown;
  if (!shown) return;
  const on = onDevice();
  const of = JSON.stringify([on.project, on.device, Boolean(r && ['printing', 'paused'].includes(r.state))]);
  if (r && newestFiles.of !== of && hostsState.deviceTab === 'status') {
    const other = !newestFiles.of || JSON.stringify(JSON.parse(newestFiles.of).slice(0, 2)) !== JSON.stringify(JSON.parse(of).slice(0, 2));
    newestFiles.of = of;
    if (other) Object.assign(newestFiles, { files: [], note: t('Loading...') });
    readFiles(on, of);
  }
  renderNewest();
}

async function readFiles(on, of) {
  let read;
  try {
    const { files } = await call('printer_files', on);
    files.sort((a, b) => (b.modified || 0) - (a.modified || 0));
    read = { files: files.slice(0, 4), note: files.length ? '' : t('There are no G-code files on the printer.') };
  } catch (error) {
    read = { files: [], note: `${t('The printer\'s files could not be listed.')}\n${error.message}` };
  }
  if (newestFiles.of !== of) return;
  Object.assign(newestFiles, read);
  renderNewest();
}

function renderNewest() {
  const box = $('dv-files');
  $('dv-files-note').textContent = newestFiles.note;
  $('dv-files-note').hidden = !newestFiles.note;
  const drawn = JSON.stringify(newestFiles.files);
  if (box.dataset.for === drawn) return;
  box.dataset.for = drawn;
  box.replaceChildren(...newestFiles.files.map((file) => {
    const button = el('button', { type: 'button', className: 'dv-file', title: file.name },
      el('span', { className: 'dv-file-name', textContent: file.name }),
      el('span', { className: 'quiet dv-file-more', textContent: [storageDuration(file.print_time), storageModified(file.modified)].filter(Boolean).join(' · ') }));
    button.addEventListener('click', () => openStorage(file.name));
    return button;
  }));
}

// "Storage", with the file picked: printing and deleting it are there.
function openStorage(name) {
  if (name) storageSelected = name;
  hostsState.deviceTab = 'storage';
  showPrinterPage();
}

$('dv-files-all').addEventListener('click', () => openStorage(''));

// A rack's nozzles (H3C, P3C, H2C): each with how warm it is, or what it is
// where the printer tells no temperature, looked at only.
function drawRack(r) {
  const rack = r ? r.rack : [];
  $('dv-rack').hidden = !rack.length;
  $('dv-rack').replaceChildren(el('span', { className: 'dv-label', textContent: t('Nozzle rack') }), el('div', { className: 'dv-rack' }, ...rack.map((n) => {
    const warm = n.now === null ? '' : `${Math.round(n.now)}${n.target ? ` / ${Math.round(n.target)}` : ''} °C`;
    const said = n.mounted ? t('In the extruder') : (n.present ? warm || n.size || t('N/A') : t('Empty'));
    return el('div', { className: `dv-nozzle${n.mounted ? ' active' : ''}${n.present ? '' : ' empty'}${n.state === 'heating' ? ' heating' : ''}`, title: [n.name, n.size, said === n.size ? '' : said].filter(Boolean).join(' ') },
      el('span', { className: 'num', textContent: n.name }), el('span', { textContent: said }));
  })));
}

function drawFans(caps, r) {
  const box = $('dv-fans');
  if (box.dataset.for !== JSON.stringify(caps.fans)) {
    box.dataset.for = JSON.stringify(caps.fans);
    box.replaceChildren(...caps.fans.map((fan) => {
      const now = el('span', { className: 'num dv-now' });
      now.dataset.fan = fan.id;
      // The reference's fan popup: off to full in tens.
      const select = el('select', { className: 'dv-control', title: fan.label });
      select.dataset.fan = fan.id;
      fill(select, ['', ...Array.from({ length: 11 }, (_, i) => String(i * 10))], '', ['…', ...Array.from({ length: 11 }, (_, i) => `${i * 10} %`)]);
      select.addEventListener('change', () => attempt(async () => {
        if (select.value === '') return;
        const percent = Number(select.value);
        select.value = '';
        await deviceCommand({ action: 'fan', fan: fan.id, percent });
      }));
      return el('div', { className: 'dv-row' }, el('span', { className: 'dv-label', textContent: fan.label }), now, ...(fan.settable ? [select] : []));
    }));
  }
  for (const fan of caps.fans) {
    const reading = r ? r.fans.find((f) => f.id === fan.id) : null;
    const now = box.querySelector(`.dv-now[data-fan="${fan.id}"]`);
    if (now) now.textContent = reading ? `${reading.percent} %` : t('N/A');
  }
}

function drawSpeed(caps, r) {
  const speed = caps.speed;
  $('dv-speed-row').hidden = !speed;
  if (!speed) return;
  const box = $('dv-speed-box');
  if (box.dataset.for !== JSON.stringify(speed)) {
    box.dataset.for = JSON.stringify(speed);
    let control;
    if (speed.kind === 'levels') {
      control = el('select', { id: 'dv-speed', className: 'dv-control', title: t('This only takes effect during printing') });
      fill(control, ['', ...speed.levels.map((l) => String(l.value))], '', ['…', ...speed.levels.map((l) => l.label)]);
    } else {
      control = el('input', { id: 'dv-speed', type: 'number', min: speed.min, max: speed.max, step: 10, className: 'dv-control', title: `${speed.min} - ${speed.max} %` });
    }
    control.addEventListener('change', () => attempt(async () => {
      if (control.value === '') return;
      const value = Number(control.value);
      control.value = '';
      control.blur();
      await deviceCommand({ action: 'speed', value });
    }));
    box.replaceChildren(control);
  }
  const now = r ? r.speed : null;
  const level = speed.kind === 'levels' && now !== null ? speed.levels.find((l) => l.value === now) : null;
  $('dv-speed-now').textContent = now === null || now === undefined ? t('N/A') : (level ? level.label : `${now} %`);
}

// StatusPanel's ring: Y up, X left and right, Y down, 10 mm out, 1 mm in,
// home in the middle; the bed or Z beside it; the extruder.
function drawAxes(caps, r) {
  const jog = caps.jog;
  $('dv-axes').hidden = !jog;
  if (!jog) return;
  if (!$('dv-ring').childElementCount) {
    const move = (axis, mm, text) => {
      const button = el('button', { type: 'button', className: 'dv-control dv-step', textContent: text, title: `${axis.toUpperCase()} ${mm > 0 ? '+' : ''}${mm} mm` });
      button.addEventListener('click', () => attempt(() => deviceCommand({ action: 'jog', axis, mm })));
      return button;
    };
    const home = el('button', { type: 'button', className: 'dv-control dv-home', textContent: '⌂', title: t('Go Home') });
    home.addEventListener('click', () => attempt(() => deviceCommand({ action: 'home' })));
    const blank = () => el('span');
    $('dv-ring').replaceChildren(
      blank(), blank(), move('y', 10, 'Y +10'), blank(), blank(),
      blank(), blank(), move('y', 1, '+1'), blank(), blank(),
      move('x', -10, '-X 10'), move('x', -1, '-1'), home, move('x', 1, '+1'), move('x', 10, 'X +10'),
      blank(), blank(), move('y', -1, '-1'), blank(), blank(),
      blank(), blank(), move('y', -10, '-Y 10'), blank(), blank());
    $('dv-z').replaceChildren(move('z', -10, '↑ 10'), move('z', -1, '↑ 1'), move('z', 1, '↓ 1'), move('z', 10, '↓ 10'));
    const extrude = (mm, text) => {
      const button = el('button', { type: 'button', className: 'dv-control dv-step', textContent: text, title: `E ${mm > 0 ? '+' : ''}${mm} mm` });
      button.addEventListener('click', () => attempt(() => deviceCommand({ action: 'extrude', mm })));
      return button;
    };
    $('dv-e').replaceChildren(extrude(-10, '↑'), extrude(10, '↓'));
  }
  $('dv-z-label').textContent = jog.z_label;
  $('dv-e-box').hidden = !jog.extrude;
  // As the reference, the axes are off while a print runs.
  const running = r && ['printing', 'preparing'].includes(r.state);
  $('dv-axes').classList.toggle('dv-off', Boolean(running));
}

function drawSlots(caps, r) {
  // A U1's toolheads have cards of their own.
  const shown = caps.slots && !isU1(caps);
  $('dv-slots-card').hidden = !shown;
  drawWithdraw(r);
  drawPanels(r);
  if (!shown) return;
  $('dv-slots-title').textContent = caps.slots === 'ams' ? t('AMS') : t('Toolheads');
  const groups = r ? r.slots : [];
  const box = $('dv-slots');
  const drawn = JSON.stringify([groups, deviceState.slot, r && r.panels ? r.panels.drying : null]);
  if (box.dataset.for !== drawn) {
    // Drawn again only when something changed: the keys stay where they are.
    const focused = document.activeElement && box.contains(document.activeElement) ? document.activeElement.dataset.slot : null;
    box.dataset.for = drawn;
    const units = groups.map((group) => el('div', { className: 'dv-unit' },
      el('span', { className: 'quiet dv-unit-name', textContent: group.name === $('dv-slots-title').textContent ? '' : group.name }),
      ...airOf(r, group),
      el('div', { className: 'bambu-unit' }, ...group.slots.map(slotTile))));
    box.replaceChildren(...(units.length ? units : [el('p', { className: 'quiet', textContent: t('N/A') })]));
    if (focused) box.querySelector(`[data-slot="${focused}"]`)?.focus();
  }
  drawSlot(r);
}

const slotKey = (slot) => (slot.can ? `${slot.can.unit}/${slot.can.slot}` : '');

// A slot; one of an AMS is picked with a click, for the buttons under it.
function slotTile(slot) {
  const key = slotKey(slot);
  const picked = Boolean(key) && key === deviceState.slot;
  const tile = el(key ? 'button' : 'div', {
    className: `bambu-tray${slot.active ? ' active' : ''}${slot.loaded ? '' : ' empty'}${picked ? ' picked' : ''}`,
    title: [slot.name, slot.loaded ? slot.type : t('Empty'), slot.detail, slot.remain >= 0 ? `${slot.remain}%` : ''].filter(Boolean).join(' '),
  },
  el('span', { className: 'swatch', style: slot.loaded && slot.color ? `background:${slot.color}` : '' }),
  el('span', { className: 'bambu-tray-name', textContent: slot.name }),
  el('span', { className: 'bambu-tray-type', textContent: slot.loaded ? (slot.type || '?') : t('Empty') }));
  if (!key) return tile;
  tile.type = 'button';
  tile.dataset.slot = key;
  tile.setAttribute('aria-pressed', String(picked));
  tile.addEventListener('click', () => {
    deviceState.slot = picked ? null : key;
    drawSlots(deviceState.caps, deviceState.reading);
  });
  return tile;
}

function pickedSlot(r) {
  return (r ? r.slots : []).flatMap((group) => group.slots).find((slot) => slot.can && slotKey(slot) === deviceState.slot) || null;
}

// The picked slot's "Load", "Unload" and "Edit", each off with why.
function drawSlot(r) {
  const slot = pickedSlot(r);
  $('dv-slot').hidden = !slot;
  if (!slot) return;
  $('dv-slot-name').textContent = [slot.name, slot.loaded ? slot.type : t('Empty')].filter(Boolean).join(' · ');
  for (const [id, why] of [['dv-load', slot.can.load], ['dv-unload', slot.can.unload], ['dv-edit', slot.can.edit]]) {
    $(id).disabled = deviceState.busy || Boolean(why);
    $(id).title = why || '';
  }
  $('dv-slot-why').textContent = [...new Set([slot.can.load, slot.can.unload, slot.can.edit].filter(Boolean))].join(' ');
}

function drawWithdraw(r) {
  const button = $('dv-withdraw');
  const withdraw = r ? r.withdraw : null;
  button.hidden = !withdraw;
  button.disabled = deviceState.busy || !withdraw || Boolean(withdraw.why);
  button.title = withdraw && withdraw.why ? withdraw.why : '';
}

// A unit's humidity, temperature and drying, and "Drying" of one with a
// heater, pressed also where it cannot start: the dialog says why.
function airOf(r, group) {
  const can = group.slots.length ? group.slots[0].can : null;
  const air = can && r.panels ? r.panels.drying.find((one) => one.unit === can.unit) : null;
  if (!air) return [];
  const humidity = air.percent !== null ? `${air.percent} %` : air.humidity !== null ? `${t('Humidity')} ${air.humidity}/5` : '';
  const line = el('span', { className: 'quiet dv-air', textContent: [
    humidity, air.temp !== null ? `${Math.round(air.temp)} °C` : '',
    air.drying ? [air.said, leftText(air.left)].filter(Boolean).join(' ') : '',
  ].filter(Boolean).join(' · ') });
  line.title = [t('Humidity'), t('Temperature')].join(', ');
  if (!air.heater) return line.textContent ? [line] : [];
  const button = el('button', { type: 'button', className: 'dv-dry', textContent: t('Drying'), title: air.name });
  button.dataset.slot = `dry/${air.unit}`;
  button.addEventListener('click', () => openDrying(air.unit));
  return [el('span', { className: 'dv-air-row' }, line, button)];
}

const leftText = (left) => (left ? `${String(Math.floor(left / 60)).padStart(2, '0')}:${String(left % 60).padStart(2, '0')}` : '');

// The dialogs of a Bambu Lab printer, drawn again with every report while
// they are open; closed when the printer is another or has them no more.
const panels = { open: null, unit: null, on: null };

function drawPanels(r) {
  const all = (r && r.panels) || {};
  $('dv-ams-settings').hidden = !all.ams;
  $('dv-print-options').hidden = !all.print;
  $('dv-calibration').hidden = !all.calibration;
  $('dv-parts').hidden = !all.parts;
  $('dv-calibration').textContent = all.calibration && all.calibration.running ? t('Calibrating') : t('Calibration');
  if (!panels.open) return;
  const same = JSON.stringify(onDevice()) === panels.on;
  if (panels.open === 'dry') {
    const air = same && (all.drying || []).find((one) => one.unit === panels.unit && one.heater);
    if (air) drawDrying(air);
    else $('dry-dialog').close();
  } else if (panels.open === 'calibration') {
    if (same && all.calibration) drawCalibration(all.calibration);
    else $('calibration-dialog').close();
  } else if (panels.open === 'parts') {
    if (same && all.parts) drawParts(all.parts);
    else $('parts-dialog').close();
  } else if (same && all[panels.open]) drawSwitches(all[panels.open]);
  else $('switches-dialog').close();
}

function openPanel(which, dialog, unit = null) {
  Object.assign(panels, { open: which, unit, on: JSON.stringify(onDevice()) });
  $(dialog).onclose = () => { panels.open = null; };
  $(dialog).showModal();
}

function openSwitches(which) {
  $('switches-list').dataset.for = '';
  drawSwitches(deviceState.reading.panels[which]);
  openPanel(which, 'switches-dialog');
}

function drawSwitches(panel) {
  const list = $('switches-list');
  const drawn = JSON.stringify([panel, deviceState.busy]);
  if (list.dataset.for === drawn) return;
  const focused = list.contains(document.activeElement) ? document.activeElement.id : null;
  list.dataset.for = drawn;
  $('switches-title').textContent = panel.title;
  list.replaceChildren(...panel.switches.map((one) => {
    const box = el('input', { type: 'checkbox', id: `switch-${one.key}`, checked: one.on === true, disabled: Boolean(one.why) || deviceState.busy });
    box.indeterminate = one.on === null;
    box.addEventListener('change', () => {
      const on = box.checked;
      // Shown as it is until the printer says otherwise.
      box.checked = !on;
      send(on, null);
    });
    const send = (on, level) => attempt(() => deviceCommand({ action: 'set', key: one.key, on, unit: amsShown(), level }));
    let levels = '';
    if (one.levels) {
      const select = el('select', { id: `switch-${one.key}-level`, disabled: box.disabled || !one.on });
      select.append(...one.levels.values.map(({ value, label }) => new Option(label, value)));
      if (!one.levels.values.some(({ value }) => value === one.level)) select.prepend(new Option('', ''));
      select.value = one.levels.values.some(({ value }) => value === one.level) ? one.level : '';
      select.addEventListener('change', () => {
        const level = select.value;
        select.value = one.levels.values.some(({ value }) => value === one.level) ? one.level : '';
        send(true, level);
      });
      levels = el('label', { className: 'dv-level' }, el('span', { className: 'quiet', textContent: one.levels.label }), select);
      // With none told, one can be picked before it is turned on.
      if (!one.on && !select.value && !box.disabled) {
        select.disabled = false;
      }
    }
    return el('div', { className: 'dv-switch' },
      el('label', { className: 'check' }, box, el('span', { textContent: one.label })),
      levels,
      one.note ? el('p', { className: 'quiet', textContent: one.note }) : '',
      one.why ? el('p', { className: 'quiet', textContent: one.why }) : '');
  }));
  if (focused) $(focused)?.focus();
}

// "Calibration": the steps stay as ticked while the reports come.
function drawCalibration(panel) {
  const list = $('calibration-steps');
  const keys = panel.steps.map((step) => step.key).join();
  if (list.dataset.for !== keys) {
    list.dataset.for = keys;
    list.replaceChildren(...panel.steps.map((step) => el('div', { className: 'dv-switch' },
      el('label', { className: 'check' }, el('input', { type: 'checkbox', value: step.key, checked: true, id: `step-${step.key}` }), el('span', { textContent: step.label })))));
  }
  for (const box of list.querySelectorAll('input')) box.disabled = Boolean(panel.why);
  $('calibration-flow').hidden = !panel.flow.length;
  $('calibration-flow').replaceChildren(...panel.flow.map((stage) => {
    const item = el('li', { textContent: stage.name });
    if (stage.now) item.setAttribute('aria-current', 'step');
    return item;
  }));
  const none = !list.querySelector('input:checked');
  $('calibration-go').textContent = panel.running ? t('Calibrating') : t('Start Calibration');
  $('calibration-go').disabled = Boolean(panel.why) || none || deviceState.busy;
  $('calibration-why').textContent = panel.why || (none ? t('No step selected') : '') || $('calibration-why').dataset.said || (panel.done ? t('Completed') : '');
}

$('calibration-steps').addEventListener('change', () => drawCalibration(deviceState.reading.panels.calibration));
$('dv-calibration').addEventListener('click', () => {
  $('calibration-steps').dataset.for = '';
  $('calibration-about').textContent = t('The calibration program detects the status of your device automatically to minimize deviation.\nIt keeps the device performing optimally.');
  $('calibration-why').dataset.said = '';
  drawCalibration(deviceState.reading.panels.calibration);
  openPanel('calibration', 'calibration-dialog');
});
// What a dialog's order was refused with stands in the dialog: the line of
// the page is behind it.
function order(line, args) {
  attempt(async () => {
    $(line).dataset.said = '';
    try {
      await deviceCommand(args);
    } catch (error) {
      $(line).dataset.said = error.message;
      $(line).textContent = error.message;
      throw error;
    }
  });
}
$('calibration-form').addEventListener('submit', (event) => {
  event.preventDefault();
  order('calibration-why', { action: 'calibrate', steps: [...$('calibration-steps').querySelectorAll('input:checked')].map((box) => box.value) });
});
$('calibration-close').addEventListener('click', () => $('calibration-dialog').close());

// "Printer Parts": what the printer has, until the person picks another.
function drawParts(panel) {
  const now = JSON.stringify([panel.steel, panel.size]);
  if ($('parts-dialog').dataset.for !== now) {
    $('parts-dialog').dataset.for = now;
    $('parts-steel').replaceChildren(...(panel.steel ? [] : [new Option('', '')]), ...panel.nozzles.map((one) => new Option(one.label, one.steel)));
    $('parts-steel').value = panel.steel || '';
    nozzleSizes(panel, panel.size);
  }
  for (const id of ['parts-steel', 'parts-size']) $(id).disabled = Boolean(panel.why);
  $('parts-go').disabled = Boolean(panel.why) || deviceState.busy || !$('parts-steel').value || !$('parts-size').value;
  $('parts-why').textContent = panel.why || $('parts-why').dataset.said || '';
}

function nozzleSizes(panel, size) {
  const one = panel.nozzles.find((nozzle) => nozzle.steel === $('parts-steel').value);
  const sizes = one ? one.sizes : [];
  const known = sizes.includes(size);
  $('parts-size').replaceChildren(...(known ? [] : [new Option('', '')]), ...sizes.map((value) => new Option(`${value.toFixed(1)} mm`, String(value))));
  $('parts-size').value = known ? String(size) : '';
}

$('dv-parts').addEventListener('click', () => {
  $('parts-dialog').dataset.for = '';
  $('parts-why').dataset.said = '';
  drawParts(deviceState.reading.panels.parts);
  openPanel('parts', 'parts-dialog');
});
$('parts-steel').addEventListener('change', () => {
  // The size stays where the other material has it too.
  nozzleSizes(deviceState.reading.panels.parts, Number($('parts-size').value));
  drawParts(deviceState.reading.panels.parts);
});
$('parts-size').addEventListener('change', () => drawParts(deviceState.reading.panels.parts));
$('parts-form').addEventListener('submit', (event) => {
  event.preventDefault();
  order('parts-why', { action: 'nozzle', steel: $('parts-steel').value, size: Number($('parts-size').value) });
});
$('parts-close').addEventListener('click', () => $('parts-dialog').close());

// The AMS the picked slot is of, else the first (`GetCurentShowAms`).
function amsShown() {
  const units = deviceState.reading.panels.drying.map((one) => one.unit);
  const slot = pickedSlot(deviceState.reading);
  return slot && units.includes(slot.can.unit) ? slot.can.unit : units[0];
}

function openDrying(unit) {
  const air = deviceState.reading.panels.drying.find((one) => one.unit === unit);
  if (!air || !air.heater) return;
  const select = $('dry-filament');
  select.replaceChildren(...air.heater.filaments.map((one) => new Option(one.type, one.type)));
  select.value = air.heater.first;
  $('dry-rotate').checked = false;
  $('dry-dialog').dataset.idle = '';
  $('dry-why').dataset.said = '';
  dryValues(air);
  drawDrying(air);
  openPanel('dry', 'dry-dialog', unit);
}

function dryValues(air) {
  const one = air.heater.filaments.find((filament) => filament.type === $('dry-filament').value);
  if (!one) return;
  $('dry-degrees').value = one.degrees;
  $('dry-hours').value = one.hours;
}

function drawDrying(air) {
  const { heater } = air;
  const on = air.drying === true;
  $('dry-name').textContent = air.name;
  $('dry-now').replaceChildren(...[
    [t('Status'), air.said],
    [t('Humidity'), air.percent !== null ? `${air.percent} %` : air.humidity !== null ? `${air.humidity}/5` : t('N/A')],
    [t('Temperature'), air.temp !== null ? `${Math.round(air.temp)} °C` : t('N/A')],
    ...(on ? [[t('Remaining Time'), leftText(air.left) || t('N/A')]] : []),
  ].flatMap(([name, value]) => [el('dt', { textContent: name }), el('dd', { textContent: value })]));
  for (const id of ['dry-filament', 'dry-degrees', 'dry-hours', 'dry-rotate']) $(id).disabled = on;
  Object.assign($('dry-degrees'), { min: heater.min, max: heater.max });
  Object.assign($('dry-hours'), { min: heater.hours[0], max: heater.hours[1] });
  const was = $('dry-dialog').dataset.idle;
  if (on) {
    // What it dries with.
    if (heater.filaments.some((one) => one.type === heater.set.filament)) $('dry-filament').value = heater.set.filament;
    if (heater.set.degrees > 0) $('dry-degrees').value = heater.set.degrees;
    if (heater.set.hours > 0) $('dry-hours').value = heater.set.hours;
  } else if (was === 'no') {
    $('dry-filament').value = heater.first;
    dryValues(air);
  }
  if (was !== (on ? 'no' : 'yes')) $('dry-why').dataset.said = '';
  $('dry-dialog').dataset.idle = on ? 'no' : 'yes';
  const why = on ? heater.stop : heater.start;
  $('dry-go').textContent = on ? t('Stop') : t('Start');
  $('dry-go').disabled = Boolean(why) || deviceState.busy;
  $('dry-why').textContent = why || $('dry-why').dataset.said || (on ? '' : `${heater.min} - ${heater.bound ? Math.min(heater.max, heater.bound) : heater.max} °C, ${heater.hours[0]} - ${heater.hours[1]} h`);
}

$('dry-filament').addEventListener('change', () => {
  const air = deviceState.reading.panels.drying.find((one) => one.unit === panels.unit);
  if (air) dryValues(air);
});
$('dry-form').addEventListener('submit', (event) => {
  event.preventDefault();
  const at = { action: 'dry', unit: panels.unit };
  const args = $('dry-dialog').dataset.idle === 'no' ? { ...at, stop: true } : {
    ...at, filament: $('dry-filament').value, degrees: Math.round(Number($('dry-degrees').value)),
    hours: Math.round(Number($('dry-hours').value)), rotate: $('dry-rotate').checked,
  };
  order('dry-why', args);
});
$('dry-close').addEventListener('click', () => $('dry-dialog').close());
$('switches-close').addEventListener('click', () => $('switches-dialog').close());
$('dv-ams-settings').addEventListener('click', () => openSwitches('ams'));
$('dv-print-options').addEventListener('click', () => openSwitches('print'));

// "AMS Materials Setting": the filaments made for the printer, a colour;
// the nozzle temperatures are the preset's, shown as in the reference.
async function editSlot() {
  const slot = pickedSlot(deviceState.reading);
  if (!slot) return;
  const at = { unit: slot.can.unit, slot: slot.can.slot };
  const held = await call('device_slot', { ...onDevice(), ...at });
  const select = $('slot-filament');
  select.replaceChildren(new Option('', ''), ...held.filaments.map((one) => {
    const option = new Option(one.refused ? `${one.name} - ${one.refused}` : one.name, one.id);
    option.disabled = Boolean(one.refused);
    return option;
  }));
  select.value = held.filaments.some((one) => one.id === held.filament) ? held.filament : '';
  $('slot-name').textContent = [held.name, held.type].filter(Boolean).join(' · ');
  $('slot-color').value = held.color || '#ffffff';
  $('slot-colors').replaceChildren(...held.colors.map((color) => {
    const swatch = el('button', { type: 'button', className: 'swatch', style: `background:${color}`, title: color });
    swatch.addEventListener('click', () => { $('slot-color').value = color; });
    return swatch;
  }));
  const range = () => {
    const one = held.filaments.find((filament) => filament.id === select.value);
    $('slot-range').textContent = one ? `${t('Nozzle')}: ${one.low} - ${one.high} °C` : '';
    $('slot-ok').disabled = !one;
  };
  select.onchange = range;
  range();
  let reset = false;
  $('slot-reset').onclick = () => {
    reset = true;
    $('slot-dialog').close('ok');
  };
  if (!await modal($('slot-dialog'))) return;
  await deviceCommand(reset
    ? { action: 'holds', ...at }
    : { action: 'holds', ...at, filament: select.value, color: $('slot-color').value });
}

for (const [id, action] of [['dv-load', 'load'], ['dv-unload', 'unload']]) {
  $(id).addEventListener('click', () => attempt(async () => {
    const slot = pickedSlot(deviceState.reading);
    if (slot) await deviceCommand({ action, unit: slot.can.unit, slot: slot.can.slot });
  }));
}
$('dv-edit').addEventListener('click', () => attempt(editSlot));
$('dv-withdraw').addEventListener('click', () => attempt(() => deviceCommand({ action: 'withdraw' })));
$('slot-ok').addEventListener('click', (event) => {
  event.preventDefault();
  $('slot-dialog').close('ok');
});
$('slot-cancel').addEventListener('click', () => $('slot-dialog').close('cancel'));

// The camera, where the printer has one this page can show: an address
// only where the page may frame it (`framable`); or why there is none.
function drawCamera(caps, r) {
  const unavailable = caps.unavailable && caps.unavailable.camera;
  const url = caps.camera && r && r.camera && framable(r.camera) ? r.camera : null;
  const kind = caps.camera_frames ? 'frames' : url;
  $('dv-camera-card').hidden = !(caps.camera_frames || unavailable || url);
  $('device-native').classList.toggle('no-camera', $('dv-camera-card').hidden);
  if (unavailable) {
    stopCamera();
    cameraNote(unavailable);
  } else if (!kind || !r || document.hidden || hostsState.deviceTab !== 'status') {
    stopCamera();
    cameraNote(r ? '' : t('Offline'));
  } else if (liveCamera.failed) cameraNote(liveCamera.failed, true);
  else showCamera(kind, caps.camera_page);
}

function drawHms(r) {
  const list = r ? r.hms : [];
  $('dv-hms').replaceChildren(...(list.length ? list.map((item) => el('div', { className: `dv-hms level-${item.level}` },
    el('span', { className: 'dv-hms-level', textContent: item.level }),
    el('span', { className: 'dv-hms-text', textContent: item.text }),
    el('span', { className: 'quiet num', textContent: `${item.module} ${item.code}` })))
    : [el('p', { className: 'quiet', textContent: t('N/A') })]));
}

function drawVersions(r) {
  const rows = [];
  for (const v of (r ? r.versions : [])) {
    rows.push(el('dt', { textContent: v.name }), el('dd', { className: 'num', textContent: `${t('Version:')} ${v.sw || t('N/A')}${v.sn ? `  ${t('Serial:')} ${v.sn}` : ''}` }));
  }
  $('dv-versions').replaceChildren(...(rows.length ? rows : [el('dt', { textContent: t('N/A') })]));
}

// "Update firmware" (UpgradePanel.cpp `show_status`): offered when the
// printer says it found a newer firmware, with the versions; the state of
// an update under way; or why it cannot be had from here.
function drawUpdate(caps, r) {
  const up = r ? r.update : null;
  const button = $('dv-update-btn');
  const unavailable = caps.unavailable && caps.unavailable.update;
  button.hidden = !caps.update;
  let line = '';
  if (unavailable) line = unavailable;
  else if (!caps.update) line = '';
  else if (!up || up.state === 0 || up.state === null) line = t('N/A');
  else if (up.state === 1) {
    line = up.versions.length
      ? up.versions.map((v) => `${v.module}: ${v.now} → ${v.new}`).join('\n')
      : `ota: → ${up.version}`;
  } else if (up.state === 2) line = `${t('Updating')} ${up.progress ? `${up.progress}%` : ''}`.trim();
  else if (up.state === 3) line = up.status === 'UPGRADE_FAIL' ? t('Update failed') : t('Update successful');
  $('dv-update-line').textContent = line;
  const running = r && ['printing', 'paused', 'preparing'].includes(r.state);
  button.dataset.version = up && up.state === 1 ? up.version : '';
  button.disabled = deviceState.busy || !r || running || !(up && up.state === 1 && up.version);
  button.title = running ? t('The printer is printing: its firmware cannot be updated now.') : '';
}

$('dv-update-btn').addEventListener('click', () => attempt(() => deviceCommand({ action: 'update', version: $('dv-update-btn').dataset.version })));

// ---- commands ----

// Asked first, as the session words it; sent only once confirmed. The page
// is drawn again from the printer's answer right after.
async function deviceCommand(args) {
  // The printer shown when the button was pressed, to the end.
  const on = onDevice();
  const asked = await call('device_command', { ...on, ...args });
  if (!asked.confirm) return;
  if (!await confirmBox(asked.confirm.title, asked.confirm.lines.join('\n\n'), asked.confirm.ok, t('Cancel'))) return;
  deviceState.busy = true;
  try {
    await call('device_command', { ...on, ...args, confirmed: true });
    say(t('Sent to the printer.'));
  } finally {
    deviceState.busy = false;
    watchDevice(false);
  }
}

$('dv-pause').addEventListener('click', () => attempt(() => deviceCommand({ action: deviceState.reading && deviceState.reading.state === 'paused' ? 'resume' : 'pause' })));
$('dv-stop').addEventListener('click', () => attempt(() => deviceCommand({ action: 'stop' })));
$('dv-light').addEventListener('change', () => attempt(async () => {
  const on = $('dv-light').checked;
  // Shown as it is until the printer says otherwise.
  $('dv-light').checked = !on;
  await deviceCommand({ action: 'light', on });
}));
