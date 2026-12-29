'use strict';

// The Snapmaker account in Device, for a project on a U1 (MainFrame.cpp's
// Account menu): who is signed in, signing in and out. The account's U1s
// stand in "Printer:" beside those added by their address (hosts.js); one
// picked there is asked through the account. The sign-in page is a window of its own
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
  const { printers, on } = snapmakerState;
  let printer = printers.find((one) => one.id === on.get(activeId()));
  // None added by its address: there is no other to show.
  if (!printer && !(hostsState.info && hostsState.info.device_url)) printer = printers.find((one) => one.online) || printers[0];
  return printer ? { device: `snapmaker:${printer.id}`, name: printer.name || printer.sn } : null;
}

const snapmakerParts = (() => {
  const button = (id, text, title = '') => el('button', { type: 'button', id, textContent: t(text), title: title && t(title) });
  const parts = {
    // Signed in, the name is the button, with the account's menu.
    who: el('button', { type: 'button', id: 'snapmaker-who', className: 'account-who' }),
    region: el('select', { id: 'snapmaker-region' }, new Option(t('Global'), 'global'), new Option(t('China'), 'china')),
    signIn: button('snapmaker-sign-in', 'Log in to Snapmaker Account...', 'Sign in to your Snapmaker account'),
    said: el('p', { id: 'snapmaker-said' }),
    // Where the browser does not come back.
    here: button('snapmaker-here', "Use the app's window"),
  };
  parts.who.setAttribute('aria-haspopup', 'menu');
  parts.region.setAttribute('aria-label', t('Region'));
  parts.said.setAttribute('role', 'status');
  $('snapmaker-account').replaceChildren(
    el('div', { className: 'bambu-account-head' }, parts.who, parts.signIn, parts.here, parts.region),
    parts.said,
  );
  listbox(parts.region, { bare: true });
  return parts;
})();

// For "Printer:" and "Print": the account's printers, named as the session
// takes them. The serial is said where two have the same name.
const snapmakerDevices = () => snapmakerState.printers.map((printer) => {
  const twice = snapmakerState.printers.filter((other) => other.name === printer.name).length > 1;
  const name = printer.name || printer.sn;
  return {
    device: `snapmaker:${printer.id}`,
    name,
    online: Boolean(printer.online),
    label: [name, twice && printer.name ? printer.sn : '', t('Snapmaker account'), printer.online ? '' : t('Offline')].filter(Boolean).join(' · '),
  };
});

// The printers as the session has them, without Device being looked at.
// Nothing outside the app is asked.
async function readSnapmakerPrinters(project) {
  const account = await call('snapmaker_account', { project });
  if (activeId() === project) snapmakerState.printers = account.for_u1 ? account.printers : [];
}

// Status is on `device`: picked, or a plate went there.
function snapmakerOn(device) {
  const printer = snapmakerDevices().find((one) => one.device === device);
  if (printer) snapmakerState.on.set(activeId(), device.slice('snapmaker:'.length));
  else snapmakerState.on.delete(activeId());
}

function drawSnapmakerAccount(account) {
  const parts = snapmakerParts;
  $('snapmaker-account').hidden = !account || !account.for_u1;
  const before = snapmakerPicked();
  snapmakerState.printers = $('snapmaker-account').hidden ? [] : account.printers;
  // "Print" can send where the account has a printer.
  showButtons();
  // Signed out, or not bound any more: back to the printer added by hand.
  const now = snapmakerPicked();
  if ((before && before.device) !== (now && now.device)) showPrinterPage();
  else drawDevicePick();
  if ($('snapmaker-account').hidden) return;
  const busy = account.phase !== 'idle';
  parts.who.hidden = !account.signed_in;
  parts.who.textContent = `${t('Snapmaker')}: ${account.name || ''}`;
  parts.who.disabled = busy;
  parts.region.value = account.region;
  parts.region.disabled = busy;
  parts.region.closest('.lb').hidden = account.signed_in;
  parts.signIn.hidden = account.signed_in;
  parts.signIn.disabled = account.phase === 'working' || !account.can_sign_in;
  parts.signIn.title = account.can_sign_in ? t('Sign in to your Snapmaker account') : t("Signing in needs the app's own window.");
  const none = account.signed_in && !busy && !account.printers.length;
  parts.here.hidden = !account.browser;
  const said = account.said || (account.browser ? t('Finish signing in in your browser.') : account.phase === 'working' ? t('connecting...') : none ? t('No printer is bound to this account.') : '');
  parts.said.hidden = !said;
  parts.said.textContent = said;
  parts.said.className = account.said ? 'error' : 'quiet';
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
snapmakerParts.here.addEventListener('click', () => attempt(() => showSnapmakerAccount('snapmaker_account_sign_in', { window: true })));
snapmakerParts.who.addEventListener('click', () => {
  const box = snapmakerParts.who.getBoundingClientRect();
  showMenu(box.left, box.bottom + 4, [
    [t('Refresh'), () => attempt(() => showSnapmakerAccount('snapmaker_account_refresh'))],
    [t('Log out of Snapmaker Account'), () => attempt(() => showSnapmakerAccount('snapmaker_account_sign_out')), { title: t('Sign out of your Snapmaker account') }],
  ]);
});
