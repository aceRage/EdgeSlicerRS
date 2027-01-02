'use strict';

// The printers of the project's model at Device's left, as a Bambu Lab
// printer's page has them (bambu.js, "My Device"): each one's name, address
// and whether it answers; a click shows it, "Add" and the pencil open the
// same dialog as "Devices" does (hosts.js), and "×" asks and removes it.
// The reference has no such list for these families: its Device tab shows
// one printer, and "Devices" the others (PhysicalPrinterDialog.cpp).
//
// The printer shown is told apart by its own page. Any other is asked one
// small thing, whether its address answers, and no more often than the
// reference checks in with a printer nobody looks at
// (ElegooSdcpMonitor.cpp `g_checkin_ms`, five minutes).

const hostList = {
  // The families shown with it, by `print_host`'s route.
  routes: ['elegoolink', 'flashforge', 'crealityprint'],
  every: 300000,
  // Whether each answered, by its id and address: { at, online }.
  heard: new Map(),
  timer: null,
};

const hostKeyOf = (device) => `${device.id} ${device.print_host}`;

// The rows: those kept, or the preset's own address where there are none.
function hostPrinters() {
  const { info } = hostsState;
  if (info.devices.length || !info.device_url) return info.devices;
  return [{ id: null, shown: info.target, print_host: info.connection.print_host }];
}

// Called whenever Device is drawn; whether the list stands there.
function showHostList() {
  const { info } = hostsState;
  const shown = Boolean(info && info.printer && !isBambu() && hostList.routes.includes(info.route));
  $('device-hosts').hidden = !shown;
  clearTimeout(hostList.timer);
  if (!shown) return false;
  drawHostList();
  if (state.tab === 'device') {
    if (!document.hidden) askHostList();
    hostList.timer = setTimeout(() => { if (state.tab === 'device') showHostList(); }, 60000);
  }
  return true;
}

function askHostList() {
  const { info } = hostsState;
  const project = activeId();
  for (const device of hostPrinters()) {
    const key = hostKeyOf(device);
    const before = hostList.heard.get(key);
    // The page of the one shown says it.
    if ((info.native && device.id === info.device) || (before && Date.now() - before.at < hostList.every)) continue;
    hostList.heard.set(key, { at: Date.now(), online: before ? before.online : null });
    call('device_online', { project, device: device.id || undefined }).then(({ online }) => {
      hostList.heard.set(key, { at: Date.now(), online });
      if (!$('device-hosts').hidden) drawHostList();
    }, () => {});
  }
}

// What the page of the printer shown has just heard (device.js).
function hostHeard(online) {
  if ($('device-hosts').hidden) return;
  const device = hostPrinters().find((one) => one.id === hostsState.info.device);
  if (!device) return;
  hostList.heard.set(hostKeyOf(device), { at: Date.now(), online });
  drawHostList();
}

function drawHostList() {
  const { info } = hostsState;
  const devices = hostPrinters();
  const rows = devices.map((device) => ({ device, online: (hostList.heard.get(hostKeyOf(device)) || {}).online ?? null, selected: device.id === info.device }));
  const box = $('device-hosts-list');
  const drawn = JSON.stringify(rows);
  if (box.dataset.of === drawn) return;
  box.dataset.of = drawn;
  // Drawn again, the keys stay on the row they were on.
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.printer : null;
  box.replaceChildren(...rows.map(({ device, online, selected }) => {
    const row = bambuRow(
      { name: device.shown, ip: device.print_host === device.shown ? '' : device.print_host },
      { online, selected, title: device.id ? '' : 'As the printer preset gives it', more: device.id ? hostRowButtons(device) : [], pick: () => (selected ? null : pickHost(device.id)) },
    );
    row.firstChild.dataset.printer = device.id || '';
    return row;
  }));
  $('device-hosts-none').hidden = rows.length > 0;
  if (focused !== null) box.querySelector(`[data-printer="${CSS.escape(focused)}"]`)?.focus();
}

function hostRowButtons(device) {
  const button = (name, className, sign, run) => {
    const node = el('button', { type: 'button', className: `icon ${className}`, title: t(name) }, sign);
    node.setAttribute('aria-label', `${t(name)} ${device.shown}`);
    node.addEventListener('click', () => attempt(run));
    return node;
  };
  return [
    button('Edit', 'bambu-remove bambu-edit', monitorIcon('edit'), () => openConnection(device.id)),
    button('Remove', 'bambu-remove', el('span', { textContent: '×', ariaHidden: 'true' }), () => {
      devicesState.selected = device.id;
      return removeDevice();
    }),
  ];
}

$('device-hosts-add').addEventListener('click', () => attempt(() => openConnection(null)));
