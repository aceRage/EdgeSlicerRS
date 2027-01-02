'use strict';

// The Device page of every printer family (src/device, src/api/device.rs),
// on the Bambu monitor's layout (StatusPanel.cpp): "Printing Progress" with
// Pause / Resume / Stop, the camera where the family's API gives a
// stream, a page or frames, the temperatures, fans, speed and lamp, the axes and the
// extruder, the AMS or the toolheads; and Bambu's "HMS".
// **Differs**: the reference has "Update" beside it (UpgradePanel.cpp), the
// versions of the printer's parts and its firmware update: left out, these
// are done on the printer.
// A Snapmaker U1's is drawn by device-u1.js.
// Everything is drawn from what the session says the printer has; a
// control it has not got is not drawn. Every command is asked first: the
// session answers the question, the page shows it, and sends the command
// again confirmed. Nothing here talks to a printer; `call` does, through
// the session.

const deviceState = {
  // The last answer of `device_read`: what the printer has and shows.
  caps: null,
  reading: null,
  // `{ on, words, at }`: why the last command did nothing (`refusedHere`).
  refused: null,
  timer: null,
  // Which project's printer (`onDevice`), and whether its caps were asked
  // afresh.
  project: null,
  device: undefined,
  fresh: false,
  busy: false,
  // Since when the printer has not answered (null: it does), and which
  // question is the last one: an answer to one before it is not taken.
  silent: null,
  turn: 0,
  // The AMS slot picked (`slotKey`).
  slot: null,
};

// The camera while Status is looked at: whose it is (`onDevice`, null while
// none is shown), a word for the start or check it is at, so that an answer
// to one given up is not taken for this one's, the last frame, and what
// went wrong (kept until "Try again" or Device is opened again).
const liveCamera = { on: null, kind: null, turn: 0, timer: null, seq: null, failed: '', video: null };

const heaterText = (h) => (h ? `${Math.round(h.now)} / ${Math.round(h.target)} °C` : t('N/A'));

// A printer that does not answer is asked again and again. One of the
// account's is reached over Snapmaker's broker, which often takes more than
// one go: said to be connecting that long (ms), and not offline at once.
// Bambu Lab's are while their session is being made (bambu.js).
const CONNECTING = 20000;
function drawAnswer(answer) {
  if (answer.reading || answer.native === false) deviceState.silent = null;
  else {
    deviceState.silent ??= Date.now();
    const connecting = isBambu()
      ? bambuState.linking || (bambuState.live && Date.now() - deviceState.silent < CONNECTING)
      : accountPrinter() && Date.now() - deviceState.silent < CONNECTING;
    const said = answer.said === t('Offline') && (!isBambu() || bambuState.retrying) ? t('Offline, trying again...') : answer.said;
    answer = { ...answer, waiting: connecting, said: connecting ? t('Connecting...') : said, error: connecting ? '' : answer.error };
  }
  drawDevice(answer);
}

function drawConnecting() {
  deviceState.silent = Date.now();
  drawDevice({ said: t('Connecting...'), error: '', waiting: true });
}

// Another printer is picked: nothing of the one before is left standing
// under its name while it is asked (one that is off takes seconds to say
// so).
function forgetDevice() {
  deviceState.caps = null;
  deviceState.reading = null;
  stopCamera();
  cameraNote('');
  drawConnecting();
}

// "Try again": at once, whatever is still waited for.
$('device-again').addEventListener('click', () => {
  drawConnecting();
  watchDevice(true);
});

// The printer's state, every few seconds while one of its native tabs is
// looked at. `refresh` asks what the printer has again (Device opened).
function watchDevice(refresh = false) {
  clearTimeout(deviceState.timer);
  const { project, device } = onDevice();
  if (deviceState.project !== project || deviceState.device !== device) {
    deviceState.project = project;
    deviceState.device = device;
    refresh = true;
    forgetDevice();
  }
  const looking = () => state.tab === 'device' && hostsState.native && activeId() === project && onDevice().device === device;
  if (!looking()) {
    stopCamera();
    closeU1Film();
    return;
  }
  // Opened again: the camera is tried again too.
  if (refresh) {
    liveCamera.failed = '';
    u1Files.of = null;
  }
  if (hostsState.deviceTab !== 'status') {
    stopCamera();
    closeU1Film();
  }
  if (refresh) deviceState.turn += 1;
  const { turn } = deviceState;
  deviceState.timer = setTimeout(async () => {
    let answer;
    try {
      answer = await call('device_read', { project, device, refresh });
    } catch (error) {
      answer = { online: false, said: t('Offline'), error: error.message };
    }
    if (turn !== deviceState.turn) return;
    if (!looking()) {
      stopCamera();
      return;
    }
    drawAnswer(answer);
    watchDevice(false);
  }, refresh ? 0 : 2500);
}

function stopDevice() {
  clearTimeout(deviceState.timer);
  if (typeof hostList !== 'undefined') clearTimeout(hostList.timer);
  stopCamera();
  closeU1Film();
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
  $('dv-camera-video').hidden = true;
  if (liveCamera.video) liveCamera.video.close();
  liveCamera.video = null;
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
    // latest frame, or the H.264 since the last, is asked for again and
    // again and shown.
    canPlayH264().then((h264) => (mine() ? call('device_camera', { ...on, action: 'start', h264 }) : null)).then((started) => {
      if (!mine()) return;
      if (started.kind === 'h264') {
        liveCamera.video = new CameraVideo($('dv-camera-video'), () => {
          if (!mine()) return;
          $('dv-camera-video').hidden = false;
          cameraNote('');
        });
      }
      nextFrame(turn, started.pace || 500);
    }).catch((error) => { if (mine()) cameraFailed(error.message); });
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
      const frame = await call('device_camera', { ...liveCamera.on, action: 'frame', after: liveCamera.video ? liveCamera.video.seq : liveCamera.seq });
      if (liveCamera.turn !== turn) return;
      // Cut, and being connected again: said over the last picture.
      if (frame.waiting) cameraNote(frame.waiting);
      if (liveCamera.video) liveCamera.video.feed(frame.units || []);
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
  $('device-again').hidden = online || isBambu();
  line.className = online ? `state-${r.state}` : (answer.waiting ? 'waiting' : answer.error ? 'error' : 'quiet');
  line.textContent = online ? [r.said, r.file].filter(Boolean).join(' · ') : answer.said;
  line.title = online ? (r.message || '') : (answer.error || '');
  $('device-native').classList.toggle('offline', !online);
  $('device-connect').classList.toggle('online', online);
  if (!answer.waiting && typeof hostHeard === 'function') hostHeard(online);
  // A Snapmaker U1's page has a layout of its own (device-u1.js).
  const u1 = isU1(caps);
  $('device-native').classList.toggle('u1', u1);
  $('dv-grid').hidden = u1;
  $('u1').hidden = !u1;
  placeCamera(u1 ? $('u1-live') : $('dv-camera-card'));
  if (u1) drawU1(caps, r, answer);
  else drawProgress(caps, r, answer);
  $('device-native').classList.toggle('waiting', !caps);
  if (!caps) {
    $('dv-camera-card').hidden = true;
    if (u1) cameraNote(answer.said);
    return;
  }
  if (!u1) {
    drawHeaters(caps, r);
    drawRack(r);
    drawFanTiles(caps, r);
    drawSpeed(caps, r);
    drawLamp(caps, r);
    drawStorage(r);
    drawAxes(caps, r);
    drawSlots(caps, r);
  }
  drawCamera(caps, r);
  drawHms(r);
  for (const control of $('device-native').querySelectorAll('.dv-control')) control.disabled = !online || deviceState.busy;
}

// The picture of the plate being printed, where the session has one
// (`reading.picture`, its number): fetched when the number changes, and
// not with every reading.
const platePicture = { of: null };
async function drawPlate(r) {
  const on = onDevice();
  const number = (r && r.picture) ?? null;
  const of = number === null ? null : JSON.stringify([on, number]);
  if (platePicture.of === of) return;
  platePicture.of = of;
  const img = $('dv-plate-img');
  img.hidden = true;
  img.removeAttribute('src');
  if (!of) return;
  try {
    const { picture } = await call('device_picture', { ...on, number });
    if (platePicture.of !== of || !picture) return;
    img.src = picture;
    img.hidden = false;
  } catch {
    // The placeholder stays; the next reading asks again.
    if (platePicture.of === of) platePicture.of = null;
  }
}

// Why the last command did nothing, on the page of the printer it was for:
// the status line is Prepare's, and is not seen from here. It goes with the
// next command, or by itself.
const REFUSED_MS = 20000;
const refusedHere = () => {
  const one = deviceState.refused;
  return one && Date.now() - one.at < REFUSED_MS && one.on === JSON.stringify(onDevice()) ? one.words : '';
};

function drawProgress(caps, r, answer) {
  drawPlate(r);
  $('dv-file').textContent = (r && r.file) || t('N/A');
  $('dv-file').title = (r && r.file) || '';
  const percent = r && r.percent !== null && r.percent !== undefined ? r.percent : null;
  $('dv-bar').style.width = `${percent ?? 0}%`;
  $('dv-percent').textContent = percent === null ? t('N/A') : `${percent}%`;
  $('dv-task').classList.toggle('none', percent === null);
  $('dv-said').textContent = r ? r.said : answer.said;
  // A printer that says nothing of layers has no layer line.
  $('dv-layer').textContent = r && r.total_layers
    ? t('Layer: %d/%d').replace('%d', r.layer ?? 0).replace('%d', r.total_layers)
    : '';
  $('dv-left').textContent = r && r.left_text ? `-${r.left_text}` : '';
  // `update_left_time`: when it will be done, by this computer's clock.
  const running = r && ['printing', 'preparing', 'paused'].includes(r.state) && r.left;
  $('dv-end').textContent = running
    ? t('Estimated finish time: ') + Prefs.clock(new Date(Date.now() + r.left * 1000)) : '';
  const refused = refusedHere();
  const message = refused || (r ? (r.message === r.said ? '' : r.message) : (answer.error === answer.said ? '' : answer.error));
  $('dv-message').hidden = !message;
  $('dv-message').textContent = message || '';
  $('dv-message').className = r && !refused ? 'quiet' : 'error';
  const state = r ? r.state : 'offline';
  const pause = $('dv-pause');
  pause.hidden = !(caps && (caps.pause || caps.resume));
  pause.classList.toggle('paused', state === 'paused');
  pause.title = state === 'paused' ? t('Resume') : t('Pause');
  pause.setAttribute('aria-label', pause.title);
  pause.disabled = deviceState.busy || !(state === 'paused' ? caps && caps.resume : caps && caps.pause && state === 'printing');
  $('dv-stop').hidden = !(caps && caps.stop);
  $('dv-stop').disabled = deviceState.busy || !['printing', 'paused', 'preparing'].includes(state);
  $('dv-clear').hidden = !(caps && caps.clear && ['finished', 'cancelled'].includes(state));
  $('dv-clear').disabled = deviceState.busy;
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

// A Snapmaker U1, known from the connection before the printer has answered.
const isU1 = (caps) => (caps ? caps.family === 'u1' : !isBambu() && hostsState.info?.route === 'snapmaker');

// The camera's frame stands in the page that is shown.
function placeCamera(home) {
  const picture = $('dv-picture');
  if (picture.parentElement !== home) home.append(picture);
}

// The icons of this page, drawn for it.
const monitorIcons = {
  nozzle: '<path d="M4.5,2.5h11v7.7L11.6,14v2.2l-1.6,1.6-1.6-1.6V14L4.5,10.2zM4.5,6h11"/>',
  chamber: '<path d="M3.5,3h13v14h-13zM3.5,6.4h13M6.4,14.5v-3.2l3.6-2.4 3.6,2.4v3.2z"/>',
  up: '<path d="M10,15.5v-11M5.5,9L10,4.5 14.5,9"/>',
  down: '<path d="M10,4.5v11M5.5,11l4.5,4.5 4.5-4.5"/>',
  home: '<path d="M3.5,9.8L10,4l6.5,5.8M5.5,8.4v7.6h9V8.4"/>',
};
const monitorIcon = (name) => u1Svg('0 0 20 20', monitorIcons[name] || u1Icons[name]());

// TempInput: an icon, its name, now and what it is set to.
function drawHeaters(caps, r) {
  const box = $('dv-heaters');
  const { heaters } = caps;
  if (box.dataset.for !== JSON.stringify(heaters)) {
    box.dataset.for = JSON.stringify(heaters);
    const icon = (id) => (/bed/.test(id) ? 'bed' : /chamber/.test(id) ? 'chamber' : 'nozzle');
    box.replaceChildren(...heaters.map((heater) => {
      const [now, input, unit] = heaterControls(heater);
      const row = el('div', { className: 'dv-temp', title: heater.label }, monitorIcon(icon(heater.id)),
        el('span', { className: 'dv-label', textContent: heater.label }), now);
      row.dataset.of = heater.id;
      if (input) row.append(el('span', { className: 'quiet', textContent: '/' }), input, unit);
      return row;
    }));
  }
  for (const heater of heaters) {
    drawHeater(box, heater, r);
    const reading = r ? r.heaters.find((h) => h.id === heater.id) : null;
    box.querySelector(`[data-of="${heater.id}"]`).classList.toggle('on', Boolean(reading && reading.target > 0));
    // The unit stands behind the target.
    const now = box.querySelector(`.dv-now[data-heater="${heater.id}"]`);
    if (heater.settable && reading) now.textContent = String(Math.round(reading.now));
  }
}

// A button with an icon, its name and what it is at.
function monitorTile(button, icon, label, said, on) {
  if (!button.childElementCount) button.append(monitorIcon(icon), el('span', { className: 'dv-label' }), el('span', { className: 'num' }));
  button.querySelector('.dv-label').textContent = label;
  button.querySelector('.num').textContent = said;
  button.classList.toggle('on', on);
  button.title = [label, said].filter(Boolean).join(': ');
}

function menuUnder(button, items) {
  const box = button.getBoundingClientRect();
  showMenu(box.left, box.bottom + 4, items);
}

// A rack's nozzles (H3C, P3C, H2C) as the reference's strip (ToolTempList):
// one cell for each place in a row of up to nine, over the slots that feed
// them, two rows for more. In it the place's number, how warm its nozzle
// is and its size, or the size and its kind where the printer tells no
// temperature. Looked at only.
function drawRack(r) {
  const rack = r ? r.rack : [];
  const box = $('dv-rack');
  box.hidden = !rack.length;
  // Drawn again only where it changed: a title being read stays.
  const drawn = JSON.stringify(rack);
  if (box.dataset.of === drawn) return;
  box.dataset.of = drawn;
  const cells = el('div', { className: 'dv-rack' }, ...rack.map((n) => {
    const [, size = '', kind = ''] = /^(\S+ mm)\s*(.*)$/.exec(n.size || '') || [];
    const warm = n.now !== null;
    const now = warm ? `${Math.round(n.now)}°` : '';
    const target = n.target ? `/ ${Math.round(n.target)}°` : '';
    let shown = [now || size || t('N/A'), target || (warm ? size : kind)];
    if (n.mounted) shown = [t('On tool'), size];
    if (!n.present && !n.mounted) shown = [t('Empty'), ''];
    const temperature = warm ? `${Math.round(n.now)}${n.target ? ` / ${Math.round(n.target)}` : ''} °C` : '';
    const state = n.mounted ? t('In the extruder') : (n.present ? temperature : t('Empty'));
    return el('div', { className: `dv-nozzle${n.mounted ? ' active' : ''}${n.present || n.mounted ? '' : ' empty'}${n.state === 'heating' ? ' heating' : ''}`, title: [n.name, n.size, state].filter(Boolean).join(' · ') },
      el('span', { className: 'dv-place', textContent: n.name }),
      el('b', { className: warm && !n.mounted ? 'num' : 'word', textContent: shown[0] }),
      el('small', { textContent: shown[1] }));
  }));
  cells.style.setProperty('--places', rack.length > 9 ? Math.ceil(rack.length / 2) : rack.length);
  box.replaceChildren(el('span', { className: 'dv-label', textContent: t('Nozzle rack') }), cells);
}

// The reference's three switches ("Part", "Aux", "Cham"), each with its
// popup: off to full in tens.
function drawFanTiles(caps, r) {
  const box = $('dv-fans');
  if (box.dataset.for !== JSON.stringify(caps.fans)) {
    box.dataset.for = JSON.stringify(caps.fans);
    box.replaceChildren(...caps.fans.map((fan) => {
      const button = el('button', { type: 'button', className: fan.settable ? 'dv-tile dv-control' : 'dv-tile' });
      button.dataset.fan = fan.id;
      if (fan.settable) button.setAttribute('aria-haspopup', 'menu');
      else button.disabled = true;
      button.addEventListener('click', () => {
        const at = deviceState.reading?.fans.find((f) => f.id === fan.id)?.percent;
        menuUnder(button, Array.from({ length: 11 }, (_, i) => i * 10).map((percent) => [`${percent} %`,
          () => attempt(() => deviceCommand({ action: 'fan', fan: fan.id, percent })), { checked: at === percent }]));
      });
      return button;
    }));
  }
  for (const fan of caps.fans) {
    const reading = r ? r.fans.find((f) => f.id === fan.id) : null;
    monitorTile(box.querySelector(`[data-fan="${fan.id}"]`), 'fan', fan.label, reading ? `${reading.percent} %` : t('N/A'), Boolean(reading && reading.percent));
  }
}

function drawFans(caps, r, box) {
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
  const { speed } = caps;
  $('dv-speed').hidden = !speed;
  if (!speed) return;
  const now = r ? r.speed : null;
  const none = now === null || now === undefined;
  const level = speed.kind === 'levels' && !none ? speed.levels.find((l) => l.value === now) : null;
  monitorTile($('dv-speed'), 'dial', t('Speed'), none ? t('N/A') : (level ? level.label : `${now} %`), false);
}

// The printer's levels, or in tens the percentages it takes.
$('dv-speed').addEventListener('click', () => {
  const { speed } = deviceState.caps;
  const now = deviceState.reading ? deviceState.reading.speed : null;
  const percents = [];
  if (speed.kind !== 'levels') for (let value = Math.ceil(speed.min / 10) * 10; value <= speed.max; value += value < 200 ? 10 : 50) percents.push({ value, label: `${value} %` });
  const levels = speed.kind === 'levels' ? speed.levels : percents;
  menuUnder($('dv-speed'), levels.map(({ value, label }) => [label, () => attempt(() => deviceCommand({ action: 'speed', value })),
    { checked: value === now, title: speed.kind === 'levels' ? t('This only takes effect during printing') : '' }]));
});

function drawLamp(caps, r) {
  const button = $('dv-light');
  button.hidden = !caps.light;
  $('dv-speed-lamp').hidden = !caps.light && !caps.speed;
  const on = Boolean(r && r.light);
  monitorTile(button, 'lamp', t('Lamp'), '', on);
  button.setAttribute('aria-pressed', String(on));
}

// The card in the printer (`m_bitmap_sdcard_img`), where it says so.
function drawStorage(r) {
  const known = r && typeof r.storage === 'boolean';
  $('dv-storage').hidden = !known;
  if (!known) return;
  $('dv-storage').title = t(r.storage ? 'Storage' : 'No Storage');
  $('dv-storage').setAttribute('aria-label', $('dv-storage').title);
  $('dv-storage').classList.toggle('none', !r.storage);
}

// StatusPanel's ring (AxisCtrlButton.cpp): ten millimetres outside, one
// inside, home in the middle; the bed or Z beside it; the extruder.
const RING = { size: 208, home: 30, mid: 66, out: 104 };
function ringPart(from, to, turn) {
  const c = RING.size / 2;
  const at = (radius, angle) => `${(c + radius * Math.sin(angle)).toFixed(1)} ${(c - radius * Math.cos(angle)).toFixed(1)}`;
  // A line's breadth is left free between two parts.
  const [a, b] = [-1, 1].map((side) => (radius) => turn + side * (Math.PI / 4 - 1.5 / radius));
  return `path("M${at(to, a(to))}A${to} ${to} 0 0 1 ${at(to, b(to))}L${at(from, b(from))}A${from} ${from} 0 0 0 ${at(from, a(from))}Z")`;
}

function drawAxes(caps, r) {
  const { jog } = caps;
  $('dv-axes').hidden = !jog;
  if (!jog) return;
  if (!$('dv-ring').childElementCount) {
    const order = (args, name, title, ...inside) => {
      const button = el('button', { type: 'button', className: `dv-control ${name}`, title }, ...inside);
      button.setAttribute('aria-label', title);
      button.addEventListener('click', () => attempt(() => deviceCommand(args)));
      return button;
    };
    const parts = [];
    for (const [axis, sign, name, turn] of [['y', 1, 'Y', 0], ['x', 1, 'X', 1], ['y', -1, '-Y', 2], ['x', -1, '-X', 3]]) {
      for (const [mm, from, to] of [[10, RING.mid + 1, RING.out], [1, RING.home + 3, RING.mid - 1]]) {
        const label = el('span', { textContent: mm === 10 ? name : '' }, el('small', { textContent: String(mm) }));
        const button = order({ action: 'jog', axis, mm: sign * mm }, 'dv-part', `${axis.toUpperCase()} ${sign > 0 ? '+' : '-'}${mm} mm`, label);
        button.style.clipPath = ringPart(from, to, turn * Math.PI / 2);
        const middle = (from + to) / 2;
        label.style.left = `${RING.size / 2 + middle * Math.sin(turn * Math.PI / 2)}px`;
        label.style.top = `${RING.size / 2 - middle * Math.cos(turn * Math.PI / 2)}px`;
        parts.push(button);
      }
    }
    $('dv-ring').replaceChildren(...parts, order({ action: 'home' }, 'dv-home', t('Go Home'), monitorIcon('home')));
    const z = (mm) => order({ action: 'jog', axis: 'z', mm }, 'dv-step', `Z ${mm > 0 ? '+' : ''}${mm} mm`, monitorIcon(mm < 0 ? 'up' : 'down'), el('span', { textContent: String(Math.abs(mm)) }));
    $('dv-z').replaceChildren(el('div', { className: 'dv-steps' }, z(-10), z(-1)), el('div', { className: 'dv-steps' }, z(1), z(10)));
    const e = (mm) => order({ action: 'extrude', mm }, 'u1-round', `E ${mm > 0 ? '+' : ''}${mm} mm`, monitorIcon(mm < 0 ? 'up' : 'down'));
    $('dv-e').replaceChildren(e(-10), u1Svg('0 0 60 92', '<path class="cable" d="M24,0h12v12H24z"/><rect class="body" x="6" y="12" width="48" height="56" rx="6"/><path class="edge" d="M6,54h48"/><circle class="hole" cx="30" cy="33" r="11"/><path class="tip" d="M22,68h16v7l-5.5,6v6h-5v-6L22,75z"/>', 'dv-extruder'), e(10));
  }
  const held = (r ? r.slots : []).flatMap((group) => group.slots).find((slot) => slot.active && slot.loaded);
  $('dv-e').querySelector('.hole').style.fill = held && held.color ? held.color : '';
  $('dv-z-label').textContent = jog.z_label;
  $('dv-e-box').hidden = !jog.extrude;
  // A Creality's axes are homed from here, not moved.
  $('dv-axes').classList.toggle('dv-home-only', Boolean(caps.home_only));
  // As the reference, the axes are off while a print runs.
  const running = r && ['printing', 'preparing', ...(caps.family === 'elegoo' || caps.home_only ? ['paused', 'busy'] : [])].includes(r.state);
  $('dv-axes').classList.toggle('dv-off', Boolean(running));
}

function drawSlots(caps, r) {
  // A CANVAS is there only while the printer says that one is attached.
  const shown = Boolean(caps.slots) && (caps.slots !== 'canvas' || Boolean(r && r.slots.length));
  $('dv-slots-card').hidden = !shown;
  drawWithdraw(r);
  drawPanels(r);
  if (!shown) return;
  $('dv-slots-title').textContent = { ams: t('AMS'), canvas: t('CANVAS'), ifs: t('IFS'), cfs: t('CFS'), holders: t('Spool holders'), toolheads: t('Toolheads') }[caps.slots];
  const groups = r ? r.slots : [];
  // The one spool of a Carbon 2 without a CANVAS (`elegoo_filament`).
  if (caps.slots === 'canvas' && groups[0].slots.some((slot) => slot.can && slot.can.unit < 0)) $('dv-slots-title').textContent = groups[0].name;
  const box = $('dv-slots');
  const drawn = JSON.stringify([caps.slots, groups, deviceState.slot, r && r.panels ? r.panels.drying : null]);
  if (box.dataset.for !== drawn) {
    // Drawn again only when something changed: the keys stay where they are.
    const focused = document.activeElement && box.contains(document.activeElement) ? document.activeElement.dataset.slot : null;
    box.dataset.for = drawn;
    const units = groups.map((group) => {
      // The slot that is printed from, its filament led out of the unit.
      const fed = group.slots.find((slot) => slot.active && slot.loaded);
      const unit = el('div', { className: `dv-unit${fed ? ' fed' : ''}${group.slots.length > 8 ? ' many' : ''}` },
        el('div', { className: 'dv-unit-head' },
          el('span', { className: 'dv-unit-name', textContent: group.name === $('dv-slots-title').textContent ? '' : group.name }), ...airOf(r, group)),
        el('div', { className: 'dv-cans' }, ...(group.slots.length ? group.slots.map(slotTile) : [el('p', { className: 'quiet', textContent: t('N/A') })])));
      if (fed && fed.color) unit.style.setProperty('--fed', fed.color);
      return unit;
    });
    box.replaceChildren(...(units.length ? units : [el('p', { className: 'quiet', textContent: t('N/A') })]));
    if (focused) box.querySelector(`[data-slot="${focused}"]`)?.focus();
  }
  drawSlot(r);
}

const slotKey = (slot) => (slot.can ? `${slot.can.unit}/${slot.can.slot}` : '');

// A slot as the reference's can: its number, the filament's colour as high
// as there is left of it, its type, and the pencil. One of an AMS is picked
// with a click, for the buttons under it.
function slotTile(slot) {
  const key = slotKey(slot);
  const picked = Boolean(key) && key === deviceState.slot;
  const colour = slot.loaded && /^#[0-9a-f]{6}/i.test(slot.color || '') ? slot.color.slice(0, 7) : '';
  const left = slot.loaded ? (slot.remain >= 0 ? Math.max(slot.remain, 6) : 100) : 0;
  const fill = el('span', { className: 'dv-can-fill', style: `height:${left}%;${colour ? `background:${colour}` : ''}` });
  // The type and the pencil are read against the colour, where it reaches.
  const ground = [colour && left >= 62 ? ' on-colour' : '', colour && left >= 28 ? ' low-colour' : '', colour && brightness(colour) > 0.55 ? ' light' : ''].join('');
  const can = el(key ? 'button' : 'div', {
    className: `dv-can${picked ? ' picked' : ''}${ground}`,
    title: [slot.name, slot.loaded ? slot.type : t('Empty'), slot.detail, slot.remain >= 0 ? `${slot.remain}%` : ''].filter(Boolean).join(' '),
  }, fill, el('span', { className: 'dv-can-type', textContent: slot.loaded ? (slot.type || '?') : t('Empty') }));
  const tile = el('div', { className: `dv-canister${slot.active ? ' active' : ''}${slot.loaded ? '' : ' empty'}` },
    el('span', { className: 'dv-can-name', textContent: slot.name }), can);
  if (!key) return tile;
  // A CANVAS's slots have nothing to pick one for but what they hold.
  const ams = deviceState.caps.slots === 'ams';
  const pick = (on) => {
    deviceState.slot = on ? key : null;
    drawSlots(deviceState.caps, deviceState.reading);
  };
  can.type = 'button';
  can.dataset.slot = key;
  if (ams) {
    can.setAttribute('aria-pressed', String(picked));
    can.addEventListener('click', () => pick(!picked));
  } else {
    can.disabled = Boolean(slot.can.edit);
    can.addEventListener('click', () => attempt(() => editSlot(slot)));
  }
  const edit = el('button', { type: 'button', className: 'icon dv-can-edit', title: slot.can.edit || t('Edit'), disabled: Boolean(slot.can.edit) }, monitorIcon('edit'));
  edit.dataset.slot = `edit/${key}`;
  edit.setAttribute('aria-label', `${t('Edit')} ${slot.name}`);
  edit.addEventListener('click', () => attempt(async () => {
    if (ams) pick(true);
    await editSlot(slot);
  }));
  tile.append(edit);
  return tile;
}

function pickedSlot(r) {
  return (r ? r.slots : []).flatMap((group) => group.slots).find((slot) => slot.can && slotKey(slot) === deviceState.slot) || null;
}

// The picked slot's "Load" and "Unload", each off with why.
function drawSlot(r) {
  const slot = pickedSlot(r);
  const cans = deviceState.caps.slots === 'ams' && (r ? r.slots : []).some((group) => group.slots.some((one) => one.can));
  $('dv-slot').hidden = !cans && $('dv-ams-settings').hidden;
  $('dv-slot-name').textContent = slot ? [slot.name, slot.loaded ? slot.type : t('Empty')].filter(Boolean).join(' · ') : '';
  for (const id of ['load', 'unload']) {
    const why = slot && slot.can[id];
    $(`dv-${id}`).hidden = !cans;
    $(`dv-${id}`).disabled = deviceState.busy || !slot || Boolean(why);
    $(`dv-${id}`).title = why || '';
  }
  $('dv-slot-why').textContent = slot ? [...new Set([slot.can.load, slot.can.unload].filter(Boolean))].join(' ') : '';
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

// The printer's flow dynamics results for a slot: asked for, then waited
// for while `wanted`, ten seconds at most.
async function slotProfiles(at, wanted) {
  let answer = await call('device_slot_profiles', at);
  for (let tries = 0; !answer.profiles && tries < 25; tries += 1) {
    await new Promise((resolve) => { setTimeout(resolve, 400); });
    if (!wanted()) return null;
    answer = await call('device_slot_profiles', { ...at, after: answer.after });
  }
  if (!answer.profiles) throw new Error(t('The printer did not list its profiles. The slot keeps the one it has.'));
  return answer;
}

// "New Flow Dynamic Calibration": a factor measured with a slot's filament,
// kept on the printer. Its name once it was sent, or null.
async function newProfile(at, on, filament) {
  // `get_default_name`: a generic filament's is to be the brand's.
  $('profile-name').value = filament.name.replace(/^Generic/, 'Brand').slice(0, 40);
  $('profile-for').textContent = filament.name;
  $('profile-k').value = '';
  if (!await modal($('profile-dialog'))) return null;
  const name = $('profile-name').value.trim();
  const sent = await deviceCommand({ action: 'keep_profile', ...at, filament: filament.id, name, k: MaxFlow.typed($('profile-k')) }, { on });
  return sent ? name : null;
}

// "AMS Materials Setting": the filaments made for the printer, a colour;
// the nozzle temperatures are the preset's, shown as in the reference.
async function editSlot(slot) {
  const at = { unit: slot.can.unit, slot: slot.can.slot };
  const on = onDevice();
  const held = await call('device_slot', { ...on, ...at });
  const select = $('slot-filament');
  select.replaceChildren(new Option('', ''), ...held.filaments.map((one) => {
    const option = new Option(one.refused ? `${one.name} - ${one.refused}` : one.name, one.id);
    option.disabled = Boolean(one.refused);
    return option;
  }));
  select.value = held.filaments.some((one) => one.id === held.filament) ? held.filament : '';
  // A CANVAS's (`elegoo_filament`): the printer's own list, and no "Reset".
  $('slot-title').textContent = held.canvas || held.own ? t('Edit Filament') : t('AMS Materials Setting');
  $('slot-reset').hidden = Boolean(held.canvas || held.own);
  $('slot-name').textContent = [held.name, held.type].filter(Boolean).join(' · ');
  $('slot-color').value = held.color || '#ffffff';
  // A Flashforge printer knows its own colours alone: one of those is picked,
  // by its name, and a slot of another colour starts at the nearest.
  const palette = held.palette || held.colors.map((color) => ({ name: color, color }));
  const named = (first) => {
    if (!held.palette) return;
    const one = held.palette.find((each) => each.color.toLowerCase() === $('slot-color').value);
    const words = one ? one.name : '';
    $('slot-color-name').textContent = first && !held.exact ? fmt(t('%s, the nearest of the printer\'s colors'), words) : words;
    for (const swatch of $('slot-colors').children) swatch.setAttribute('aria-pressed', String(swatch.title === words));
  };
  $('slot-colors').replaceChildren(...palette.map(({ name, color }) => {
    const swatch = el('button', { type: 'button', className: 'swatch', style: `background:${color}`, title: name });
    swatch.addEventListener('click', () => { $('slot-color').value = color; named(false); });
    return swatch;
  }));
  $('slot-color-name').textContent = '';
  named(true);
  // A Bambu spool with a tag: what it is stands, only its profile is chosen.
  if (held.tagged && !select.value) select.replaceChildren(new Option(held.type, held.filament));
  select.disabled = Boolean(held.tagged);
  $('slot-color').disabled = Boolean(held.tagged || held.palette);
  $('slot-colors').hidden = Boolean(held.tagged);
  if (held.tagged) $('slot-reset').hidden = true;
  // "PA Profile": the printer's own results for the filament chosen, once it
  // has listed them (AMSMaterialsSetting.cpp `on_select_filament`).
  const own = $('slot-profile');
  const note = $('slot-profile-note');
  let results = null;
  const factor = () => {
    const one = results && results.profiles.find((profile) => profile.index === Number(own.value));
    note.textContent = one ? `${t('Factor K')}: ${one.k.toFixed(3)}` : '';
    note.hidden = !one;
  };
  const profiles = () => {
    if (!results) return;
    const fitting = results.profiles.filter((one) => one.filament === select.value);
    own.replaceChildren(new Option(t('Default'), '-1'), ...fitting.map((one) => new Option(one.name, String(one.index))));
    own.value = fitting.some((one) => one.index === results.chosen) ? String(results.chosen) : '-1';
    own.disabled = false;
    $('slot-profile-new').disabled = !select.value;
    factor();
  };
  own.onchange = factor;
  $('slot-profile-row').hidden = !held.profiles;
  $('slot-profile-more').hidden = !held.profiles;
  note.hidden = !held.profiles;
  $('slot-profile-new').disabled = true;
  own.disabled = true;
  own.replaceChildren();
  note.textContent = t('Asking the printer for its profiles...');
  const range = () => {
    const one = held.filaments.find((filament) => filament.id === select.value);
    $('slot-range').textContent = one && one.high ? `${t('Nozzle')}: ${one.low} - ${one.high} °C` : '';
    $('slot-ok').disabled = held.tagged ? !results : !one;
    profiles();
  };
  select.onchange = range;
  range();
  let reset = false;
  $('slot-reset').onclick = () => {
    reset = true;
    $('slot-dialog').close('ok');
  };
  const shown = modal($('slot-dialog'));
  let open = true;
  shown.finally(() => { open = false; });
  $('slot-profile-new').onclick = () => attempt(async () => {
    const id = select.value;
    const name = await newProfile(at, on, held.filaments.find((one) => one.id === id) || { id, name: held.type });
    if (!name || !open) return;
    const found = await slotProfiles({ ...on, ...at }, () => open);
    if (!found) return;
    results = found;
    profiles();
    // Chosen for the slot, which "Confirm" then sends.
    const made = found.profiles.find((one) => one.filament === id && one.name === name);
    if (made && select.value === id) { own.value = String(made.index); factor(); }
  });
  if (held.profiles) {
    slotProfiles({ ...on, ...at }, () => open).then((found) => {
      if (!open) return;
      results = found;
      range();
    }, (error) => {
      if (open) note.textContent = error.message;
    });
  }
  if (!await shown) return;
  if (reset) await deviceCommand({ action: 'holds', ...at });
  else await deviceCommand({ action: 'holds', ...at, filament: select.value, color: $('slot-color').value, ...(results ? { profile: Number(own.value) } : {}) }, { confirmed: true, on });
}

for (const [id, action] of [['dv-load', 'load'], ['dv-unload', 'unload']]) {
  $(id).addEventListener('click', () => attempt(async () => {
    const slot = pickedSlot(deviceState.reading);
    if (slot) await deviceCommand({ action, unit: slot.can.unit, slot: slot.can.slot });
  }));
}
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
  $('dv-camera-card').classList.toggle('dv-noted', Boolean(unavailable));
  if (unavailable) {
    stopCamera();
    cameraNote(unavailable);
  } else if (isU1(caps) && u1Page.camera !== 'live') {
    stopCamera();
    cameraNote('');
  } else if (!kind || !r || document.hidden || hostsState.deviceTab !== 'status') {
    stopCamera();
    cameraNote(r ? (isU1(caps) && !kind ? t('N/A') : '') : t('Offline'));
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

// ---- commands ----

// Asked first, as the session words it; sent only once confirmed. The page
// is drawn again from the printer's answer right after. `confirmed`: a
// dialog of its own has just been answered (what a slot or toolhead holds),
// for the printer `on`; the session still refuses what cannot be done.
async function deviceCommand(args, { confirmed = false, on = onDevice() } = {}) {
  // The printer shown when the button was pressed, to the end.
  deviceState.refused = null;
  const refused = (error) => {
    deviceState.refused = { on: JSON.stringify(on), words: error.message, at: Date.now() };
    throw error;
  };
  if (!confirmed) {
    const asked = await call('device_command', { ...on, ...args }).catch((error) => {
      watchDevice(false);
      return refused(error);
    });
    if (!asked.confirm) return false;
    if (!await confirmBox(asked.confirm.title, asked.confirm.lines.join('\n\n'), asked.confirm.ok, t('Cancel'))) return false;
  }
  deviceState.busy = true;
  try {
    await call('device_command', { ...on, ...args, confirmed: true }).catch(refused);
    say(t('Sent to the printer.'));
  } finally {
    deviceState.busy = false;
    watchDevice(false);
  }
  return true;
}

$('dv-pause').addEventListener('click', () => attempt(() => deviceCommand({ action: deviceState.reading && deviceState.reading.state === 'paused' ? 'resume' : 'pause' })));
$('dv-clear').addEventListener('click', () => attempt(() => deviceCommand({ action: 'clear' })));
$('dv-stop').addEventListener('click', () => attempt(() => deviceCommand({ action: 'stop' })));
$('dv-light').addEventListener('click', () => attempt(() => deviceCommand({ action: 'light', on: !(deviceState.reading && deviceState.reading.light) }, { confirmed: true })));
