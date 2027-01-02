'use strict';

// A Bambu Lab printer on the local network, through the UltraNet bridge
// (src/api/bambu_lan.rs, ULTRANET_BRIDGE.md): Device's panel for it
// (StatusPanel.cpp: "Printing Progress", the temperatures, the AMS,
// "Pause" / "Resume" / "Stop"), "Connect the printer using IP and access
// code" (ReleaseNote.cpp `InputIpAddressDialog`) and "Send print job to"
// (SelectMachine.cpp). Everything goes through `call`; the page never
// holds an access code after it was typed: the session keeps it, and
// says only whether there is one.

const bambuState = {
  printers: null,
  timer: null,
  // The send dialog: its last answer, the trays picked by hand (null:
  // the reference's own offer), its refresh, the send under way.
  dialog: null,
  picked: null,
  sendTimer: null,
  asked: 0,             // its last question; answers of those before are late
  task: null,
  // Device was looked at once with this printer: it was connected then.
  dialled: new Set(),
  linking: false,       // the session is being made
  live: false,          // it is there: its first report follows
  retrying: false,      // the printer did not answer: dialled again and again
  looks: 0,             // Device's looks at it, every third at the lists too
  // The account: its list refreshed once this run by itself, the wait for
  // the sign-in window, the account's printer the add dialog is for.
  accountRefreshed: false,
  accountTimer: null,
  addingAccount: null,
};

// A printer as the lists name it: its name and model.
const bambuPrinterLabel = (p) => (p.model_name ? `${p.name} (${p.model_name.replace('Bambu Lab ', '')})` : p.name);

// The printer's colour "RRGGBBAA" as CSS.
const trayColour = (colour) => (colour && colour.length >= 6 ? `#${colour.slice(0, 6)}` : '');

// The printer list of "Send print job to": the printers added,
// then the account's not added yet under "Bambu Lab", by name, as the
// reference's one machine list (`SelectMachinePopup`, Device's and the send
// dialog's alike) lists "My Device" (`update_user_devices`). The cloud
// gives no address: an account's printer is a choice `@<serial>` that asks
// for it first (`pickBambuAccountPrinter`), after which it is a printer
// added like any other (ULTRANET_BRIDGE.md section 16.5). Last "Other
// Device": those on the local network (`update_other_devices`), a choice
// `@<serial>` too, whose access code alone is asked for.
function drawBambuPrinterChoices(select, printers, accountPrinters, selected, nearby = []) {
  const added = (printers || []).map((p) => new Option(bambuPrinterLabel(p), p.dev_id));
  if (!added.length) added.push(new Option(t('No available printers'), ''));
  const mine = (accountPrinters || []).filter((p) => !p.added)
    .sort((a, b) => (a.name || '').localeCompare(b.name || ''))
    .map((p) => new Option(p.ip ? bambuPrinterLabel(p) : `${bambuPrinterLabel(p)}: ${t('Connect the printer using IP and access code')}`, `@${p.dev_id}`));
  const others = nearby.map((p) => new Option(bambuPrinterLabel(p), `@${p.dev_id}`));
  select.replaceChildren(...added, ...(mine.length ? [el('optgroup', { label: t('Bambu Lab') }, ...mine)] : []),
    ...(others.length ? [el('optgroup', { label: t('Other Device') }, ...others)] : []));
  select.disabled = !(printers || []).length && !mine.length && !others.length;
  // A selection no longer there (the printer removed): the first added, as
  // a list without a selection shows it.
  select.value = (printers || []).some((p) => p.dev_id === selected) ? selected : added[0].value;
  return mine.length + others.length;
}

// One of the account's chosen in such a list: the choice put back to
// `selected`, and "Connect the printer using IP and access code" opened with
// its serial, name and model filled in, the code left to the account's; one
// of the local network's with its address as well. The account's that was
// heard of there needs nothing more and is added at once.
// Nothing is sent to it. null where the choice is not one of the account's;
// otherwise the serial if it was added, or ''.
async function pickBambuAccountPrinter(select, accountPrinters, selected, nearby = []) {
  const value = select.value;
  if (!value.startsWith('@')) return null;
  const account = [...(accountPrinters || []), ...nearby].find((p) => `@${p.dev_id}` === value);
  select.value = selected || '';
  if (!account) return '';
  await addBambuPrinter(account);
  return (await bambuPrinters()).printers.some((p) => p.dev_id === account.dev_id) ? account.dev_id : '';
}

async function addBambuPrinter(printer) {
  if (!printer.ip || !printer.has_access_code) {
    await openBambuAdd(printer);
    return;
  }
  const known = (await bambuPrinters()).models.some((m) => m.id === printer.model);
  await call('bambu_printer_add', { ip: printer.ip, access_code: '', serial: printer.dev_id, model: known ? printer.model : '', name: printer.name || printer.dev_id });
  bambuState.dialled.add(printer.dev_id);
  await call('bambu_connect', { dev_id: printer.dev_id });
}

// A printer's row at the left: whether it is heard of (null: not known), its name and model;
// `pick` when it is pressed, and `more` beside it.
function bambuRow(printer, { online, selected = false, title = '', pick, more = [] }) {
  const button = el('button', { type: 'button', className: 'bambu-row', title: [printer.name, printer.ip, title].filter(Boolean).join('\n') },
    el('span', { className: `bambu-dot${online ? ' online' : ''}`, role: 'img' }),
    el('span', { className: 'bambu-row-name', textContent: printer.name || printer.dev_id }),
    el('span', { className: 'bambu-row-model', textContent: [(printer.model_name || '').replace('Bambu Lab ', ''), printer.ip].filter(Boolean).join(' · ') }));
  button.firstChild.setAttribute('aria-label', online === null ? t('unknown') : t(online ? 'Online' : 'Offline'));
  if (selected) button.setAttribute('aria-current', 'true');
  button.addEventListener('click', () => attempt(pick));
  return el('li', {}, button, ...more);
}

async function showBambuPage() {
  await showBambuDevice();
  if (typeof watchDevice === 'function') watchDevice(true);
}

// "My Device" (`update_user_devices`): the printers added and the
// account's, by name; one of the account's not added yet is added when it
// is picked. "Other Device" (`update_other_devices`): those heard of on
// the local network, whose access code is asked for.
function drawBambuLists(printers) {
  const { printers: added = [], account_printers: account = [], nearby = [] } = printers || {};
  const drawn = JSON.stringify([added, account, nearby]);
  const box = $('device-bambu');
  if (box.dataset.of === drawn) return;
  box.dataset.of = drawn;
  // Drawn again, the keys stay on the row they were on.
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.printer : null;
  const row = (printer, options) => {
    const item = bambuRow(printer, options);
    item.firstChild.dataset.printer = printer.dev_id;
    return item;
  };
  const cloud = new Map(account.map((p) => [p.dev_id, p]));
  const mine = [...added.map((p) => ({ ...p, kept: true })), ...account.filter((p) => !p.added)]
    .sort((a, b) => (a.name || '').localeCompare(b.name || ''));
  $('bambu-mine').replaceChildren(...mine.map((p) => {
    if (!p.kept) {
      return row(p, { online: p.online || Boolean(p.ip), title: p.ip ? '' : t('Connect the printer using IP and access code'), pick: async () => {
        await addBambuPrinter(p);
        await showBambuPage();
      } });
    }
    const remove = el('button', { type: 'button', className: 'icon bambu-remove', title: t('Remove') }, el('span', { textContent: '×', ariaHidden: 'true' }));
    remove.setAttribute('aria-label', `${t('Remove')} ${p.name}`);
    remove.addEventListener('click', () => attempt(() => removeBambuPrinter(p)));
    return row(p, { online: p.heard || Boolean(cloud.get(p.dev_id)?.online), selected: p.selected, more: [remove], pick: async () => {
      if (!p.selected && typeof forgetDevice === 'function') forgetDevice();
      await call('bambu_select', { dev_id: p.dev_id });
      bambuState.dialled.delete(p.dev_id);
      await showBambuPage();
    } });
  }));
  $('bambu-none').hidden = mine.length > 0;
  $('bambu-nearby').hidden = !nearby.length;
  $('bambu-nearby-list').replaceChildren(...nearby.map((p) => row(p, { online: true, title: t('Input access code'), pick: async () => {
    await addBambuPrinter(p);
    await showBambuPage();
  } })));
  if (focused) box.querySelector(`[data-printer="${CSS.escape(focused)}"]`)?.focus();
}

async function removeBambuPrinter(printer) {
  if (!await confirmBox(t('Remove'), `${printer.name} (${printer.dev_id})`, t('Remove'), t('Cancel'))) return;
  await call('bambu_printer_remove', { dev_id: printer.dev_id });
  await showBambuPage();
}

async function bambuPrinters() {
  bambuState.printers = await call('bambu_printers', {});
  return bambuState.printers;
}

// ---- The Bambu Lab account (MainFrame.cpp's Account menu, WebUserLoginDialog.cpp) ----

// One button: "Bambu Lab: <name>" with the account's menu, or "Log in to
// Bambu Account...", and what the session says. Its printers are in "My
// Device".
function drawBambuAccount(printers) {
  const account = printers && printers.account;
  const box = $('bambu-account');
  box.hidden = !account || (!account.offered && !account.signed_in);
  if (box.hidden) return;
  const busy = account.phase !== 'idle';
  const who = $('bambu-account-who');
  who.hidden = !account.signed_in;
  const name = [t('Bambu Lab'), account.name].filter(Boolean).join(': ');
  who.replaceChildren(el('span', { textContent: name }));
  who.title = name;
  who.disabled = busy;
  $('bambu-sign-in').hidden = account.signed_in;
  // While its window is open: brought forward.
  $('bambu-sign-in').disabled = account.phase === 'working' || !account.can_sign_in || !account.offered;
  const said = account.said || (account.phase === 'working' ? t('connecting...') : '');
  $('bambu-account-said').hidden = !said;
  $('bambu-account-said').textContent = said;
  $('bambu-account-said').className = account.said ? 'error' : 'quiet';
  // While the sign-in window is open, the system's browser is to bring one
  // back or the bridge is asked: looked at again.
  clearTimeout(bambuState.accountTimer);
  if (busy || account.browser) {
    bambuState.accountTimer = setTimeout(() => attempt(async () => {
      const next = await bambuPrinters();
      drawBambuAccount(next);
      const now = next.account;
      if (now && now.phase === 'idle' && (now.signed_in || !now.browser)) await showBambuDevice();
    }), 1000);
  }
}

$('bambu-sign-in').addEventListener('click', () => attempt(async () => {
  await call('bambu_account_sign_in', {});
  drawBambuAccount(await bambuPrinters());
}));
$('bambu-account-who').addEventListener('click', () => {
  const who = $('bambu-account-who');
  const box = who.getBoundingClientRect();
  const ask = (name) => attempt(async () => {
    who.disabled = true;
    try {
      await call(name, {});
    } finally {
      who.disabled = false;
    }
    await showBambuDevice();
  });
  showMenu(box.left, box.bottom + 4, [
    [t('Refresh'), () => ask('bambu_account_refresh')],
    [t('Log out of Bambu Account'), () => ask('bambu_account_sign_out'), { title: t('Sign out of your Bambu Lab account') }],
  ]);
});

// What the bridge's state says, when it says anything; and "Retry" where
// it gave up or was refused.
function bambuBridgeNote(bridge) {
  const shown = Boolean(bridge && bridge.said);
  $('bambu-bridge').hidden = !shown;
  if (!shown) return;
  $('bambu-bridge-text').textContent = bridge.said;
  $('bambu-retry').hidden = !['failed', 'gave_up', 'refused'].includes(bridge.state);
}

// Where the access codes are kept, when it is not the system's store as
// it should be (the store refused, or the codes could not be moved).
function bambuSecretsNote(printers) {
  const notice = printers && printers.secrets && printers.secrets.notice;
  $('bambu-secrets').hidden = !notice;
  $('bambu-secrets-text').textContent = notice || '';
}

// ---- Device ----

// Called by `showPrinterPage` (hosts.js) for a Bambu Lab printer's
// project: which printer, its session and the bridge, over its Device
// page (device.js).
async function showBambuDevice() {
  $('device-bambu').hidden = false;
  let printers;
  try {
    printers = await bambuPrinters();
  } catch (error) {
    say(error.message, true);
    return;
  }
  drawBambuLists(printers);
  const none = !printers.printers.length;
  $('bambu-connect').disabled = none;
  $('bambu-connect').hidden = none;
  $('bambu-session').textContent = '';
  bambuBridgeNote(printers.bridge);
  bambuSecretsNote(printers);
  drawBambuAccount(printers);
  if (state.tab !== 'device') return;
  if (none) {
    refreshBambuAccount(printers, printers.secrets.at_hand);
    watchBambu();
    return;
  }
  // Looked at: the printer is dialled, once, as the reference dials the
  // printer it selects; `bambu_state` dials one again that did not answer
  // or was lost. A bridge that is absent is not started. The first time in
  // a run this reads the code from the system's store, which may make the
  // system ask the person once ("Always Allow" is kept).
  const selected = printers.printers.find((p) => p.selected);
  let atHand = printers.secrets.at_hand;
  if (selected && selected.has_access_code && printers.bridge.state !== 'absent' && !bambuState.dialled.has(selected.dev_id)) {
    bambuState.dialled.add(selected.dev_id);
    atHand = await dialBambu(selected.dev_id) || atHand;
  }
  refreshBambuAccount(printers, atHand);
  watchBambu();
}

// Connects to a printer added (the one selected without `devId`): said to
// be connecting meanwhile, here and on its page. Whether the session could
// be asked.
async function dialBambu(devId) {
  bambuState.linking = true;
  bambuState.retrying = false;
  $('bambu-session').className = 'quiet';
  $('bambu-session').textContent = t('connecting...');
  $('bambu-connect').hidden = true;
  if (typeof drawConnecting === 'function' && !deviceState.reading) drawConnecting();
  try {
    drawBambu(await call('bambu_connect', devId ? { dev_id: devId } : {}));
    return true;
  } catch (error) {
    bambuState.linking = false;
    $('bambu-session').textContent = '';
    $('bambu-connect').hidden = false;
    say(error.message, true);
    return false;
  } finally {
    if (typeof watchDevice === 'function') watchDevice();
  }
}

// The account's list refreshed once a run, by itself only where the store
// was read already (reading it may make the system ask the person).
function refreshBambuAccount(printers, atHand) {
  if (!printers.account || !printers.account.signed_in || !atHand || printers.bridge.state === 'absent'
      || bambuState.accountRefreshed || state.tab !== 'device') return;
  bambuState.accountRefreshed = true;
  // Shown again as a whole: the printer list names the account's as well.
  attempt(async () => {
    await call('bambu_account_refresh', {});
    await showBambuDevice();
  });
}

function hideBambuDevice() {
  $('device-bambu').hidden = true;
  clearTimeout(bambuState.timer);
}

function watchBambu() {
  clearTimeout(bambuState.timer);
  if (state.tab !== 'device' || $('device-bambu').hidden) return;
  bambuState.timer = setTimeout(async () => {
    try {
      if ((bambuState.printers.printers || []).length) drawBambu(await call('bambu_state', { redial: true }));
    } catch (error) {
      $('bambu-session').textContent = error.message;
    }
    // The printers on the network come and go.
    bambuState.looks = (bambuState.looks + 1) % 3;
    if (!bambuState.looks) await listBambuAgain();
    watchBambu();
  }, 2000);
}

// The lists drawn again where a printer was found or lost.
async function listBambuAgain() {
  let printers;
  try {
    printers = await bambuPrinters();
  } catch (error) {
    return;
  }
  if ($('device-bambu').hidden) return;
  drawBambuLists(printers);
  drawBambuAccount(printers);
}

const SESSION_WORDS = { idle: '', connecting: 'connecting...', connected: '', lost: 'Offline' };

// The header's part of the printer's state: its session (the rest is the
// Device page's, device.js).
function drawBambu(s) {
  if (!s || !s.machine) {
    bambuState.linking = false;
    if (s && s.error) $('bambu-session').textContent = s.error;
    $('bambu-connect').hidden = false;
    if (s && s.bridge) bambuBridgeNote(s.bridge);
    return;
  }
  bambuBridgeNote(s.bridge);
  bambuState.linking = s.session === 'connecting';
  bambuState.live = s.session === 'connected';
  // One that does not answer is off, most often: why is in the title.
  bambuState.retrying = s.session === 'lost' || (s.session === 'failed' && !s.refused);
  $('bambu-session').textContent = bambuState.retrying ? t('Offline, trying again...') : s.said || (SESSION_WORDS[s.session] ? t(SESSION_WORDS[s.session]) : '');
  $('bambu-session').title = bambuState.retrying ? s.said || '' : '';
  $('bambu-session').className = s.session === 'failed' && s.refused ? 'error' : 'quiet';
  $('bambu-connect').hidden = s.session === 'connected' || s.session === 'connecting';
  // Connected is online, heard of or not (another network, a VPN).
  const dot = document.querySelector('#bambu-mine [aria-current] .bambu-dot');
  if (dot && s.session === 'connected') {
    dot.classList.add('online');
    dot.setAttribute('aria-label', t('Online'));
  }
}

$('bambu-connect').addEventListener('click', () => attempt(async () => {
  await dialBambu();
  bambuSecretsNote(await bambuPrinters());
}));
$('bambu-retry').addEventListener('click', () => attempt(async () => {
  bambuBridgeNote((await call('bambu_bridge', { retry: true })));
  drawBambu(await call('bambu_connect', {}));
}));
$('bambu-add').addEventListener('click', () => attempt(openBambuAdd));

// ---- "Connect the printer using IP and access code" ----

// `on_text`: an IP, eight letters or digits, fifteen characters of serial
// (eighteen of an A2L's), a name. What is wrong is said, so that "Connect"
// is never off without a reason; the reference only greys it.
function bambuAddReady() {
  const [ip, code, serial, name] = ['bambu-ip', 'bambu-code', 'bambu-sn', 'bambu-name'].map((id) => $(id).value.trim());
  // A printer of the account may be added with its address alone: the
  // session has the code the account gave.
  const account = bambuState.addingAccount;
  const its = Boolean(account) && serial.toUpperCase() === account.dev_id.toUpperCase();
  const codeOk = /^[A-Za-z0-9]{8}$/.test(code) || (code === '' && its && account.has_access_code);
  const wrong = [
    [ip, /^\d{1,3}(\.\d{1,3}){3}$/.test(ip) && ip.split('.').every((n) => Number(n) <= 255), 'The IP address is not valid.'],
    [code.length >= 8 || /[^A-Za-z0-9]/.test(code), codeOk, 'The access code is eight letters or digits.'],
    // A serial the printer or the account gave is taken as it is.
    [serial, its || [15, 18].includes(serial.length), 'The serial number is 15 or 18 characters.'],
    [name, name !== '', 'The name is not allowed to be empty.'],
  ].filter(([, ok]) => !ok);
  $('bambu-add-ok').disabled = wrong.length > 0;
  // While it is being filled in, only what is wrong; once the code is
  // there, also what is missing.
  const said = wrong.find(([typed]) => typed || codeOk);
  $('bambu-add-why').hidden = !said;
  $('bambu-add-why').textContent = said ? t(said[2]) : '';
}
for (const id of ['bambu-ip', 'bambu-code', 'bambu-sn', 'bambu-name']) $(id).addEventListener('input', bambuAddReady);

// `account`: a printer of the account or of the local network, whose
// serial, name and model are filled in, and its address if it was heard of
// (the cloud gives none, DeviceManager.cpp l.8695).
async function openBambuAdd(account) {
  const printers = await bambuPrinters();
  bambuState.addingAccount = account && account.dev_id ? account : null;
  const known = bambuState.addingAccount && printers.models.some((m) => m.id === account.model) ? account.model : null;
  fill($('bambu-model'), printers.models.map((m) => m.id), known || (printers.models.find((m) => m.id === 'C12') || printers.models[0] || {}).id || '', printers.models.map((m) => m.name));
  for (const id of ['bambu-ip', 'bambu-code', 'bambu-sn', 'bambu-name']) $(id).value = '';
  if (bambuState.addingAccount) {
    $('bambu-sn').value = account.dev_id;
    $('bambu-name').value = account.name || '';
    $('bambu-ip').value = account.ip || '';
  }
  // Left empty, the code is the one the account gave (`bambuAddReady`).
  $('bambu-code').placeholder = bambuState.addingAccount && account.has_access_code ? t('From your Bambu Lab account') : '';
  $('bambu-add-result').hidden = true;
  bambuAddReady();
  const dialog = $('bambu-add-dialog');
  const done = new Promise((resolve) => dialog.addEventListener('close', resolve, { once: true }));
  dialog.showModal();
  $(bambuState.addingAccount && account.ip ? 'bambu-code' : 'bambu-ip').focus();
  await done;
  // The code is taken out of the page as soon as the dialog closes.
  $('bambu-code').value = '';
  bambuState.addingAccount = null;
}

$('bambu-add-form').addEventListener('submit', async (event) => {
  if (event.submitter && event.submitter.value === 'cancel') return;
  event.preventDefault();
  const result = $('bambu-add-result');
  try {
    await call('bambu_printer_add', {
      ip: $('bambu-ip').value.trim(),
      access_code: $('bambu-code').value.trim(),
      serial: $('bambu-sn').value.trim(),
      model: $('bambu-model').value,
      name: $('bambu-name').value.trim(),
    });
  } catch (error) {
    result.hidden = false;
    result.className = 'error';
    result.textContent = error.message;
    return;
  }
  $('bambu-code').value = '';
  result.hidden = false;
  result.className = 'quiet';
  result.textContent = t('connecting...');
  const added = $('bambu-sn').value.trim().toUpperCase();
  bambuState.dialled.add(added);
  let answer = null;
  try {
    answer = await call('bambu_connect', { dev_id: added });
  } catch (error) {
    answer = { error: error.message };
  }
  $('bambu-add-dialog').close('ok');
  if (state.tab === 'device') await showBambuDevice();
  if (answer) drawBambu(answer);
});

// The access code asked again ("The printer refused the access code.
// Re-enter it"): shown as it is typed, as in the reference; kept by the
// session alone.
async function askBambuCode(devId) {
  $('ask-label').textContent = t('Input access code');
  $('ask-text').value = '';
  const promise = modal($('ask'));
  $('ask-text').focus();
  const ok = await promise;
  const code = $('ask-text').value.trim();
  $('ask-text').value = '';
  if (!ok || !code) return false;
  await call('bambu_printer_code', { dev_id: devId, access_code: code });
  bambuState.dialled.delete(devId);
  await call('bambu_connect', { dev_id: devId });
  return true;
}

// ---- "Send print job to" ----

async function openBambuSend() {
  const project = activeId();
  if (!project) return;
  const crossing = await crossingAsked({ project });
  if (crossing === null) return;
  bambuState.crossing = crossing;
  bambuState.dialog = null;
  bambuState.picked = null;
  bambuState.task = null;
  $('bambu-send-progress').hidden = true;
  $('bambu-send-status').textContent = t('Synchronizing device information');
  $('bambu-send-status').className = 'quiet';
  $('bambu-send-filaments').replaceChildren();
  for (const id of ['slots', 'note', 'arrange']) $(`bambu-send-${id}`).hidden = true;
  $('bambu-send-go').disabled = true;
  $('bambu-send-cancel').textContent = t('Cancel');
  $('bambu-send-dialog').showModal();
  await refreshBambuSend(true);
}

// The dialog asked again: as the reference's timer does while it is open.
// `devId`: the printer to show, where it is not the one chosen yet (an
// account's printer just added).
async function refreshBambuSend(connect = false, devId = null) {
  clearTimeout(bambuState.sendTimer);
  const dialog = $('bambu-send-dialog');
  if (!dialog.open || bambuState.task) return;
  const args = { project: activeId(), connect };
  const chosen = devId || $('bambu-send-printer').value;
  if (chosen && !chosen.startsWith('@')) args.dev_id = chosen;
  if (bambuState.dialog) {
    args.use_ams = $('bambu-opt-ams').checked;
    args.timelapse = $('bambu-opt-timelapse').checked;
    args.flow_cali = $('bambu-opt-flow').checked;
  }
  if (bambuState.picked) args.mapping = bambuState.picked;
  const number = ++bambuState.asked;
  let answer;
  try {
    answer = await call('bambu_send_prepare', args);
  } catch (error) {
    if (number !== bambuState.asked) return;
    $('bambu-send-status').textContent = error.message;
    $('bambu-send-status').className = 'error';
    return;
  }
  if (number !== bambuState.asked || !dialog.open || bambuState.task) return;
  const first = !bambuState.dialog;
  bambuState.dialog = answer;
  drawBambuPrinterChoices($('bambu-send-printer'), answer.printers, answer.account_printers, answer.printer, answer.nearby);
  $('bambu-send-bed').textContent = answer.bed ? `${t('Plate')}: ${t(answer.bed)}` : '';
  bambuCodeButton(answer.refused, false);
  if (answer.options) {
    const o = answer.options;
    if (first) {
      $('bambu-opt-bed').checked = o.bed_leveling.value;
      $('bambu-opt-flow').checked = o.flow_cali.value;
      $('bambu-opt-timelapse').checked = o.timelapse.value;
      $('bambu-opt-ams').checked = o.use_ams.value;
      $('bambu-opt-offset').checked = o.nozzle_offset_cali.value;
    }
    $('bambu-opt-offset-row').hidden = !o.nozzle_offset_cali.shown;
    $('bambu-opt-ams-row').hidden = !o.use_ams.shown;
  }
  drawBambuFilaments(answer);
  const status = answer.status;
  $('bambu-send-status').textContent = status.message;
  $('bambu-send-status').className = status.warning ? 'warn' : 'quiet';
  $('bambu-send-go').disabled = !status.can_send;
  // How the printer takes the plate's nozzles (H2C): told, never in the way.
  const note = answer.note;
  $('bambu-send-note').hidden = !note;
  $('bambu-send-note').textContent = note ? note.message : '';
  $('bambu-send-note').className = note && note.warning ? 'warn' : 'quiet';
  // The slots confirmed under "Filament arrangement..." that no longer fit.
  const unslotted = answer.unslotted || [];
  if ($('bambu-send-slots').textContent !== unslotted.join('\n')) $('bambu-send-slots').textContent = unslotted.join('\n');
  $('bambu-send-slots').hidden = !unslotted.length;
  $('bambu-send-arrange').hidden = !answer.arrange;
  bambuState.sendTimer = setTimeout(() => refreshBambuSend(false), 2000);
}

// "Re-enter" the access code: said refused only when it was (the access-code
// check's FTP 530, or the printer's own refusal); otherwise only offered.
function bambuCodeButton(refused, offered) {
  const button = $('bambu-send-code');
  button.hidden = !refused && !offered;
  button.textContent = refused ? t('The printer refused the access code. Re-enter it') : t('Input access code');
}

function drawBambuFilaments(answer) {
  const trays = answer.trays || [];
  // Where "Enable AMS" is not offered, the slots are chosen all the same (a
  // nozzle rack, two extruders).
  const useAms = !!(answer.options && answer.options.use_ams.value);
  $('bambu-send-filaments').replaceChildren(...(answer.filaments || []).map((filament, at) => {
    const select = el('select', { disabled: !useAms, title: t('Filament') });
    // Of two extruders, the slots that feed this filament's.
    const own = trays.filter((tray) => !filament.side || tray.side === filament.side);
    fill(select, ['-1', ...own.map((tray) => String(tray.tray))], String(filament.tray),
      ['-', ...own.map((tray) => `${tray.name} ${tray.exists ? tray.type : t('Empty')}`)]);
    select.addEventListener('change', () => {
      bambuState.picked = (answer.filaments || []).map((f) => f.tray);
      bambuState.picked[at] = Number(select.value);
      refreshBambuSend(false);
    });
    return el('div', { className: 'bambu-filament' },
      el('span', { className: 'swatch', style: `background:${filament.color.slice(0, 7)}` }),
      el('span', { className: 'bambu-type', textContent: filament.type }),
      ...(filament.side ? [el('span', { className: 'quiet', textContent: t(filament.side) })] : []),
      el('span', { className: 'quiet', textContent: '→' }),
      el('span', { className: 'swatch', style: filament.tray_color ? `background:${trayColour(filament.tray_color)}` : '' }),
      select);
  }));
}

$('bambu-send-printer').addEventListener('change', () => attempt(async () => {
  bambuState.picked = null;
  const dialog = bambuState.dialog || {};
  const picked = await pickBambuAccountPrinter($('bambu-send-printer'), dialog.account_printers, dialog.printer, dialog.nearby);
  if (picked !== null) {
    await refreshBambuSend(false, picked || null);
    return;
  }
  await call('bambu_select', { dev_id: $('bambu-send-printer').value });
  await refreshBambuSend(true);
}));
$('bambu-send-refresh').addEventListener('click', () => attempt(() => refreshBambuSend(true)));
for (const id of ['bambu-opt-ams', 'bambu-opt-timelapse']) $(id).addEventListener('change', () => { bambuState.picked = null; refreshBambuSend(false); });
$('bambu-send-code').addEventListener('click', () => attempt(async () => {
  if (await askBambuCode($('bambu-send-printer').value)) await refreshBambuSend(false);
}));

// "Change filament arrangement..." (`on_change_arrangement`): this dialog
// gives way to the window, and the plate is sliced again by it.
$('bambu-send-arrange').addEventListener('click', () => attempt(async () => {
  $('bambu-send-dialog').close();
  await Arrangement.again();
}));
$('bambu-send-cancel').addEventListener('click', () => attempt(async () => {
  if (bambuState.task && !bambuState.task.done) {
    await call('bambu_task_cancel', { task: bambuState.task.id });
    return;
  }
  clearTimeout(bambuState.sendTimer);
  bambuState.dialog = null;
  $('bambu-send-dialog').close();
}));
$('bambu-send-dialog').addEventListener('close', () => {
  // Told late, the dialog may be open again: its refresh goes on.
  if ($('bambu-send-dialog').open) return;
  clearTimeout(bambuState.sendTimer);
  bambuState.dialog = null;
});

// "Send": the checks first (`on_ok_btn`), then the send and its progress.
$('bambu-send-go').addEventListener('click', () => attempt(async () => {
  const project = activeId();
  const args = {
    project,
    dev_id: $('bambu-send-printer').value,
    options: {
      bed_leveling: $('bambu-opt-bed').checked,
      flow_cali: $('bambu-opt-flow').checked,
      timelapse: $('bambu-opt-timelapse').checked,
      use_ams: $('bambu-opt-ams').checked,
      nozzle_offset_cali: $('bambu-opt-offset').checked,
    },
  };
  // The slots as the dialog shows them: from others nothing is sent.
  if (bambuState.picked) args.mapping = bambuState.picked;
  else args.shown = ((bambuState.dialog || {}).filaments || []).map((f) => f.tray);
  if (!args.dev_id || args.dev_id.startsWith('@')) return;
  args.pictures = await window.slicedPictures(project, false).catch(() => ({}));
  args.covers = await window.sentCovers(project);
  args.crossing = bambuState.crossing;
  // The session sends nothing without one question answered (`send_ask`):
  // the reference's warning when it has lines, otherwise "Print this plate
  // on <name> (<address>)?". Asked until the session starts the send; a
  // warning that appears after the plain question is asked as well.
  let answer = await callOut('bambu_send', args);
  while (answer && answer.confirm) {
    const text = answer.confirm.lines.join('\n');
    if (answer.confirm.blocking || !answer.confirm.answer) {
      refreshBambuSend(false);
      await inform(answer.confirm.title, text);
      return;
    }
    if (!await confirmBox(answer.confirm.title, text, answer.confirm.ok || t('Confirm'), t('Cancel'))) return;
    const asked = answer.confirm.answer;
    args.confirmed = asked;
    answer = await callOut('bambu_send', args);
    if (answer && answer.confirm && answer.confirm.answer === asked) return;
  }
  if (!answer || answer.task === undefined) return;
  clearTimeout(bambuState.sendTimer);
  bambuState.task = { id: answer.task, done: false };
  $('bambu-send-go').disabled = true;
  $('bambu-send-arrange').hidden = true;
  $('bambu-send-progress').hidden = false;
  $('bambu-send-detail').textContent = '';
  followBambuSend();
}));

async function followBambuSend() {
  const task = bambuState.task;
  if (!task) return;
  const p = await call('bambu_task', { task: task.id });
  $('bambu-send-bar').style.width = `${Math.max(0, p.percent)}%`;
  $('bambu-send-message').textContent = p.message;
  $('bambu-send-message').className = p.done && !p.ok ? 'error' : '';
  if (!p.done) {
    setTimeout(followBambuSend, 250);
    return;
  }
  task.done = true;
  $('bambu-send-cancel').textContent = t('Close');
  if (!p.ok) {
    $('bambu-send-detail').textContent = p.detail || '';
    bambuCodeButton(p.refused, p.ask_code);
    bambuState.task = null;
    $('bambu-send-go').disabled = false;
    return;
  }
  await refreshSent();
  // "Successfully sent. Will automatically jump to the device page in 3s".
  setTimeout(async () => {
    if ($('bambu-send-dialog').open) $('bambu-send-dialog').close();
    bambuState.task = null;
    await selectTab('device');
  }, 3000);
}
