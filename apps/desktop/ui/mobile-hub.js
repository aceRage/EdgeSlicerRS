'use strict';

// "Mobile Hub" (RemoteHub.cpp): phones on the network reach this app's
// printers through it. The dialog turns it on and off, shows the code a
// phone scans, and who is paired. A phone that asks to be paired is
// answered here, wherever the app is just then. The hub itself is the
// session's (src/api/mobile_hub.rs).
const MobileHub = (() => {
  const dialog = $('hub-dialog');
  const parts = {
    on: $('hub-on'),
    said: $('hub-said'),
    pair: $('hub-pair'),
    code: $('hub-code'),
    link: $('hub-link'),
    lan: $('hub-lan'),
    known: $('hub-known'),
    push: $('hub-push'),
    pushSaid: $('hub-push-said'),
    phones: $('hub-phones'),
    remote: $('hub-remote'),
    remoteSaid: $('hub-remote-said'),
  };
  let timer = null;
  let shown = null;
  let asked = '';
  let looking = null;

  const act = (name, args = {}) => attempt(async () => draw(await call(name, args)));

  function draw(state) {
    shown = state;
    parts.on.checked = state.on;
    parts.said.textContent = !state.on
      ? t('Off: nothing can connect to this computer.')
      : state.open
        ? fmt(t('On: devices on your network can reach it at port %s. Only a phone with the link gets in.'), state.port)
        : fmt(t('It could not be opened: %s'), state.trouble);
    parts.said.className = state.on && !state.open ? 'error' : 'quiet';
    parts.pair.hidden = !state.link;
    // The code is drawn by the session, of its own link.
    parts.code.innerHTML = state.code || '';
    parts.link.value = state.link || '';
    parts.lan.checked = state.lan_pairing;
    parts.known.checked = state.reconnect_known;
    parts.known.disabled = !state.lan_pairing;
    drawRemote(state.open, state.remote);
    const push = state.push;
    parts.push.checked = push.on;
    parts.push.disabled = !push.available;
    parts.pushSaid.textContent = push.trouble
      ? fmt(t('Notifications do not get through: %s'), push.trouble)
      : push.other_hub ? t('Another hub on this computer notifies of some of these printers already.') : '';
    parts.pushSaid.hidden = !parts.pushSaid.textContent;
    // What is said of one phone: whether it registered, and how the last went.
    const told = (key) => {
      const phone = push.on && push.phones.find((one) => one.key === key);
      if (!phone) return '';
      return phone.error ? fmt(t('Last notification: %s'), phone.error) : t('Gets notifications');
    };
    parts.phones.replaceChildren(...(state.known.length ? state.known.map((phone) => {
      const forget = el('button', { type: 'button', textContent: t('Forget') });
      forget.addEventListener('click', () => act('hub_forget', { key: phone.key }));
      return el('li', {}, el('span', { textContent: phone.label || t('A phone') }), el('span', { className: 'quiet', textContent: told(phone.key) }), forget);
    }) : [el('li', { className: 'quiet', textContent: t('None yet.') })]));
  }

  // Tailscale takes a while over it, the first time half a minute.
  function drawRemote(open, remote) {
    clearTimeout(looking);
    const waits = remote.state === 'looking';
    parts.remote.checked = remote.on || (waits && parts.remote.checked);
    // Off may be said while it is still being turned on.
    parts.remote.disabled = waits ? !parts.remote.checked : !(open || remote.on);
    const said = waits
      ? t('Asking Tailscale...')
      : remote.message || t('Off: phones reach the hub on your network alone. Turned on, your phone needs Tailscale too, signed in to the same account. It is never open to the internet.');
    parts.remoteSaid.replaceChildren(said);
    parts.remoteSaid.className = waits || ['off', 'serving'].includes(remote.state) ? 'quiet' : 'error';
    if (remote.action) {
      const link = el('a', { href: remote.action.page, textContent: t(remote.action.words) });
      link.addEventListener('click', (event) => {
        event.preventDefault();
        if (tauri) attempt(() => tauri.core.invoke('hand_off', { page: link.href }));
      });
      parts.remoteSaid.append(' ', link);
    }
    if (remote.left && !waits) {
      parts.remoteSaid.append(' ', el('span', { className: 'error', textContent: remote.left }));
    }
    // What did not work is tried again by the hub itself.
    const tries = remote.left || (remote.on && !['off', 'serving'].includes(remote.state));
    if ((waits || tries) && dialog.open) {
      looking = setTimeout(() => act('hub_state'), waits ? 1000 : 5000);
    }
  }

  // A phone asks: the same six figures are on it and here.
  async function answer(asking) {
    if (!asking || asking.id === asked) return;
    asked = asking.id;
    const box = $('hub-asks');
    $('hub-asks-who').textContent = fmt(t('%s wants to connect to the Mobile Hub.'), asking.device || t('A phone'));
    $('hub-asks-from').textContent = fmt(t('It asks from the address %s.'), asking.ip);
    $('hub-asks-code').textContent = asking.code;
    const allow = await modal(box);
    await attempt(async () => {
      const state = await call('hub_decide', { id: asking.id, allow });
      if (dialog.open) draw(state);
    });
  }

  // While the hub is open a phone may ask at any time; a request waits two
  // minutes.
  async function watch() {
    clearTimeout(timer);
    let open = false;
    try {
      const now = await call('hub_asking');
      open = now.open;
      if (now.asking) await answer(now.asking);
    } catch (_) {
      open = false;
    }
    if (open) timer = setTimeout(watch, 3000);
  }

  parts.on.addEventListener('change', async () => {
    await act('hub_turn', { on: parts.on.checked });
    if (shown) parts.on.checked = shown.on;
    watch();
  });
  parts.remote.addEventListener('change', () => act('hub_remote', { on: parts.remote.checked }));
  parts.lan.addEventListener('change', () => act('hub_set', { lan_pairing: parts.lan.checked }));
  parts.known.addEventListener('change', () => act('hub_set', { reconnect_known: parts.known.checked }));
  parts.push.addEventListener('change', () => act('hub_notify', { on: parts.push.checked }));
  $('hub-copy').addEventListener('click', () => attempt(() => navigator.clipboard.writeText(parts.link.value)));
  $('hub-new-link').addEventListener('click', async () => {
    if (!(await modal($('hub-renew')))) return;
    act('hub_new_link', { forget: $('hub-renew-forget').checked });
  });

  async function show() {
    const state = await call('hub_state');
    const closed = modal(dialog);
    // Looked at again, and Tailscale asked, only where it is turned on.
    draw(state.remote.on || state.remote.left ? await call('hub_remote') : state);
    await closed;
  }

  return { show, watch };
})();
