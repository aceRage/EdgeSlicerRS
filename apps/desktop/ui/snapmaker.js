'use strict';

// The Snapmaker account in Device, for a project on a U1 (MainFrame.cpp's
// Account menu): who is signed in, signing in and out, and the account's
// U1s with whether each is online; one pressed is the one Status is on,
// asked through the account. The sign-in page is a window of its own
// and the token stays with the session (src/api/snapmaker_account.rs): this
// page is only told whose account it is.

const snapmakerState = {
  timer: null,
  turn: 0,
  // The list asked for once a run by itself, where the token can be read
  // without the system asking the person.
  refreshed: false,
  // The account's printers as last told, and which of them each project's
  // Status is on (its id): none, and it is on the printer added by hand.
  printers: [],
  on: new Map(),
};

// What hosts.js asks: the printer picked for this project, named as the
// session takes it.
function snapmakerPicked() {
  const printer = snapmakerState.printers.find((one) => one.id === snapmakerState.on.get(activeId()));
  return printer ? { device: `snapmaker:${printer.id}`, name: printer.name || printer.sn } : null;
}

const snapmakerParts = (() => {
  const button = (id, text, title = '') => el('button', { type: 'button', id, textContent: t(text), title: title && t(title) });
  const parts = {
    who: el('span', { id: 'snapmaker-who' }),
    region: el('select', { id: 'snapmaker-region' }, new Option(t('Global'), 'global'), new Option(t('China'), 'china')),
    signIn: button('snapmaker-sign-in', 'Log in to Snapmaker Account...', 'Sign in to your Snapmaker account'),
    refresh: button('snapmaker-refresh', 'Refresh'),
    signOut: button('snapmaker-sign-out', 'Log out of Snapmaker Account', 'Sign out of your Snapmaker account'),
    said: el('p', { id: 'snapmaker-said' }),
    list: el('ul', { id: 'snapmaker-printers', className: 'bambu-account-list' }),
  };
  parts.region.setAttribute('aria-label', t('Region'));
  parts.said.setAttribute('role', 'status');
  $('snapmaker-account').replaceChildren(
    el('div', { className: 'bambu-account-head' }, parts.who, parts.region, parts.signIn, parts.refresh, parts.signOut),
    parts.said,
    parts.list,
  );
  listbox(parts.region, { bare: true });
  return parts;
})();

// A U1 of the account: its name and serial, which tell two apart, whether
// it is online, and the device added by hand that is at its address.
// For "Print": the account's printers, named as the session takes them.
const snapmakerDevices = () => snapmakerState.printers.map((printer) => ({
  device: `snapmaker:${printer.id}`, name: printer.name || printer.sn, online: Boolean(printer.online),
}));

// The printers as the session has them, without Device being looked at.
// Nothing outside the app is asked.
async function readSnapmakerPrinters(project) {
  const account = await call('snapmaker_account', { project });
  if (activeId() === project) snapmakerState.printers = account.for_u1 ? account.printers : [];
}

// A plate went to `device`: Status is on that printer.
function snapmakerSentTo(device) {
  const printer = snapmakerDevices().find((one) => one.device === device);
  if (printer) snapmakerState.on.set(activeId(), device.slice('snapmaker:'.length));
  else snapmakerState.on.delete(activeId());
}

function snapmakerPrinter(printer) {
  const picked = snapmakerState.on.get(activeId()) === printer.id;
  const name = el('button', { type: 'button', className: 'name', textContent: printer.name || printer.sn, title: t(picked ? 'Back to the printer added by its address' : 'Show and control this printer through the Snapmaker account') });
  name.setAttribute('aria-pressed', String(picked));
  name.addEventListener('click', () => {
    if (picked) snapmakerState.on.delete(activeId());
    else snapmakerState.on.set(activeId(), printer.id);
    showPrinterPage();
  });
  return el('li', {},
    name,
    el('span', { className: 'quiet num', textContent: printer.sn }),
    printer.by_address ? el('span', { className: 'quiet', textContent: fmt(t('Also added by its address: %1%'), printer.by_address) }) : '',
    el('span', { className: `quiet${printer.online ? ' online' : ''}`, textContent: t(printer.online ? 'Online' : 'Offline') }),
    el('span', { className: 'tag', textContent: t('Snapmaker account') }));
}

function drawSnapmakerAccount(account) {
  const parts = snapmakerParts;
  $('snapmaker-account').hidden = !account || !account.for_u1;
  const before = snapmakerPicked();
  snapmakerState.printers = $('snapmaker-account').hidden ? [] : account.printers;
  // "Print" can send where the account has a printer.
  showButtons();
  // Signed out, or not bound any more: back to the printer added by hand.
  if (before && !snapmakerPicked()) showPrinterPage();
  if ($('snapmaker-account').hidden) return;
  const busy = account.phase !== 'idle';
  parts.who.textContent = `${t('Snapmaker')}: ${account.signed_in ? account.name || '' : t('signed out')}`;
  parts.region.value = account.region;
  parts.region.disabled = busy;
  parts.region.closest('.lb').hidden = account.signed_in;
  parts.signIn.hidden = account.signed_in;
  parts.signIn.disabled = account.phase === 'working' || !account.can_sign_in;
  parts.signIn.title = account.can_sign_in ? t('Sign in to your Snapmaker account') : t("Signing in needs the app's own window.");
  parts.refresh.hidden = !account.signed_in;
  parts.refresh.disabled = busy;
  parts.signOut.hidden = !account.signed_in;
  const none = account.signed_in && !busy && !account.printers.length;
  const said = account.said || (account.phase === 'working' ? t('connecting...') : none ? t('No printer is bound to this account.') : '');
  parts.said.hidden = !said;
  parts.said.textContent = said;
  parts.said.className = account.said ? 'error' : 'quiet';
  parts.list.hidden = !account.printers.length;
  parts.list.replaceChildren(...account.printers.map(snapmakerPrinter));
}

// Asked of the session while Device is looked at; again every second while
// the sign-in window is open or the service is asked.
async function showSnapmakerAccount(name = 'snapmaker_account', args = {}) {
  clearTimeout(snapmakerState.timer);
  const turn = ++snapmakerState.turn;
  if (state.tab !== 'device' || !state.project) {
    if (!state.project) drawSnapmakerAccount(null);
    return;
  }
  const project = activeId();
  let account;
  try {
    account = await call(name, { project, ...args });
  } catch (error) {
    if (name !== 'snapmaker_account') throw error;
    account = null;
  }
  if (turn !== snapmakerState.turn) {
    // Read again meanwhile, perhaps from before this was done.
    if (name !== 'snapmaker_account') await showSnapmakerAccount();
    return;
  }
  drawSnapmakerAccount(account);
  if (!account || !account.for_u1) return;
  if (account.phase !== 'idle') {
    snapmakerState.timer = setTimeout(() => attempt(() => showSnapmakerAccount()), 1000);
  } else if (account.signed_in && account.at_hand && !snapmakerState.refreshed) {
    snapmakerState.refreshed = true;
    await showSnapmakerAccount('snapmaker_account_refresh');
  }
}

snapmakerParts.signIn.addEventListener('click', () => attempt(() => showSnapmakerAccount('snapmaker_account_sign_in', { region: snapmakerParts.region.value })));
snapmakerParts.refresh.addEventListener('click', () => attempt(async () => {
  snapmakerParts.refresh.disabled = true;
  await showSnapmakerAccount('snapmaker_account_refresh');
}));
snapmakerParts.signOut.addEventListener('click', () => attempt(() => showSnapmakerAccount('snapmaker_account_sign_out')));
