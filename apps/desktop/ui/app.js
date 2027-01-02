'use strict';

// The page talks to the engine through `call`. In the app that is Tauri's
// own channel; served to a browser (`edge-desktop --serve`) it is a POST
// to the same machine, carrying the token this page was served with.
const tauri = window.__TAURI__;
const token = document.querySelector('meta[name="edge-token"]').content;
const $ = (id) => document.getElementById(id);

// Counts the calls that change which projects are open or which is shown,
// as they start and as they end: a listing asked for before one of them
// and answered after is out of date.
let changes = 0;
const changing = /^project_(new|open|select|cycle|close|move)$/;

async function call(name, args = {}) {
  if (!changing.test(name)) return send(name, args);
  changes += 1;
  try {
    return await send(name, args);
  } finally {
    changes += 1;
  }
}

async function send(name, args) {
  const answer = await sendRaw(name, args);
  // Something the session settled by itself that the person is told of,
  // as the reference tells it in a box of its own ("Plate bed types
  // reset", Plater.cpp `normalize_bed_types`).
  if (answer && answer.notice) inform(answer.notice.title, answer.notice.text);
  return answer;
}

// Tauri gives a refusal as its bare words; the page reads `message` of it,
// as of the errors a browser's answers become below.
function refused(error) {
  throw error instanceof Error ? error : new Error(String(error));
}

async function sendRaw(name, args) {
  if (tauri) return tauri.core.invoke('call', { name, args }).catch(refused);
  const response = await fetch(`/api/${name}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Edge-Token': token },
    body: JSON.stringify(args),
  });
  if (!response.ok) throw new Error(await response.text());
  const answer = await response.json();
  if ('error' in answer) throw new Error(answer.error);
  return answer.ok;
}

// What is answered in bytes (a mesh, a stretch of a print's moves) comes
// as an ArrayBuffer, by the same two ways.
async function sendBytes(name, args = {}) {
  if (tauri) return tauri.core.invoke('call_bytes', { name, args }).catch(refused);
  const response = await fetch(`/bytes/${name}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Edge-Token': token },
    body: JSON.stringify(args),
  });
  if (!response.ok) throw new Error(await response.text());
  return response.arrayBuffer();
}

function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

// What was last chosen, kept for next time where the browser allows it.
const remembered = {
  get(key) {
    try { return localStorage.getItem(`edge.${key}`); } catch { return null; }
  },
  set(key, value) {
    try { localStorage.setItem(`edge.${key}`, value); } catch { /* not kept */ }
  },
};

// Words held to two lines, with "More" after them where there are more
// lines, and a cross (NotificationManager.cpp `render_text`,
// `render_close_button`): `box` holds `words`, `close` puts them away.
// What it gives folds them again, for other words.
function foldable(box, words, close) {
  words.classList.add('fold-words');
  const more = el('button', { type: 'button', className: 'link', hidden: true });
  const shut = el('button', { type: 'button', className: 'icon tool', textContent: '✕', title: t('Close') });
  shut.setAttribute('aria-label', t('Close'));
  const fit = () => {
    const open = words.classList.contains('open');
    more.hidden = !open && words.scrollHeight <= words.clientHeight + 1;
    more.textContent = open ? t('Less') : t('More');
    more.setAttribute('aria-expanded', String(open));
  };
  more.addEventListener('click', () => { words.classList.toggle('open'); fit(); });
  shut.addEventListener('click', close);
  new ResizeObserver(fit).observe(words);
  box.append(more, shut);
  return () => { words.classList.remove('open'); fit(); };
}

let foldStatus = null;

function say(text, isError = false) {
  const status = $('status');
  foldStatus = foldStatus || foldable($('status-line'), status, () => say(''));
  status.textContent = text;
  status.classList.toggle('error', isError);
  status.classList.toggle('quiet', !isError);
  foldStatus();
}

// What a change of printer or preset carried over or put another in place
// of, said on the stage of the project it is of until it is closed or holds
// no more (Tab.cpp `show_carry_notification`, which lets it fade instead).
const carried = {
  said: new Map(),
  node: null,
  words: null,
  fold: null,
  // `text` as it holds now; put up only by the change itself (`anew`).
  hold(project, text, anew) {
    if (anew && text) this.said.set(project, text);
    else if (!text) this.said.delete(project);
    else if (this.said.has(project)) this.said.set(project, text);
    this.show(state.listing);
  },
  show(listing) {
    for (const id of [...this.said.keys()]) if (!listing.projects.some((project) => project.id === id)) this.said.delete(id);
    const text = this.said.get(listing.active) || '';
    if (!this.node) {
      if (!text) return;
      this.words = el('div');
      this.words.setAttribute('role', 'status');
      this.node = el('div', { className: 'simplify-notice carried-notice overlay' }, this.words);
      $('stage-notices').append(this.node);
      this.fold = foldable(this.node, this.words, () => { this.said.delete(state.listing.active); this.show(state.listing); });
    }
    this.node.hidden = !text;
    if (this.words.textContent === text) return;
    this.words.textContent = text;
    this.fold();
  },
};

// Runs something the person asked for; what goes wrong is said.
async function attempt(work) {
  try {
    return await work();
  } catch (error) {
    say(error.message, true);
    return undefined;
  }
}

// ---- dialogs and menus ----

// A file or folder from the person: the system's own dialog in the app,
// a typed path in a browser, which may not see the disk for itself.
const asking = {
  model: 'Path of an STL, OBJ, STEP, glTF, AMF or 3MF file on this machine',
  import: 'Path of an STL, OBJ, STEP, glTF, AMF, 3MF or SVG file on this machine',
  svg: t('Choose SVG file for emboss:'),
  svg_save: t('Save SVG file'),
  dxf_save: t('Export DXF file:'),
  image: t('Choose an image'),
  folder: 'Path of the folder of vendor profiles',
  gcode: 'Save the G-code as (a full path)',
  gcode3mf: 'Save the sliced file as (a full path)',
  compare: t('Select a G-code or 3MF file'),
  zip: 'Path of the ZIP archive to import models from',
  gcode_config: t('Select a sliced G-code file to import settings from:'),
  project: 'Save the project as (a full path)',
  csv_open: 'Path of the CSV file of points',
  csv_save: 'Export the points as (a full path)',
  cafile: 'Path of the CA certificate file (crt or pem)',
  stl: 'Export the STL as (a full path)',
  step: t('Export STEP file:'),
  obj: 'Export the OBJ as (a full path)',
  stl_folder: 'Path of the folder to export the STL files to',
  presets: 'Path of the configs to import',
  preset_folder: 'Path of the folder to export the presets to',
  bed_model: t('Choose an STL file to import bed model from:'),
  bed_texture: t('Choose a file to import bed texture from (PNG/SVG):'),
};

function modal(dialog) {
  return new Promise((resolve) => {
    dialog.returnValue = 'cancel';
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), { once: true });
    dialog.showModal();
  });
}

async function askText(label, suggested = '') {
  $('ask-label').textContent = label;
  $('ask-text').value = suggested;
  $('ask-text').type = 'text';
  const promise = modal($('ask'));
  $('ask-text').select();
  return (await promise) ? $('ask-text').value.trim() || null : null;
}

function pick(what, suggested = '', title = '') {
  // A test copy that an agent drives has no picker of the system's.
  if (window.EdgeAgent) return window.EdgeAgent.pick(what, title || asking[what]);
  if (tauri) return tauri.core.invoke('pick', { what, suggested: suggested || null, title: title || null });
  return askText(title || asking[what], suggested);
}

// Models to add: several at once in the window, one in a browser.
async function pickModels(suggested = '') {
  if (window.EdgeAgent) return (await window.EdgeAgent.pick('models', asking.import, true)) || [];
  if (tauri) return tauri.core.invoke('pick_models');
  const path = await pick('import', suggested);
  return path ? [path] : [];
}

// Files that are being brought in: what the session has to ask about them
// first (bringing.rs), one question after another. Their number to go on
// with, or null when there is nothing left of them.
async function bringing(at) {
  let now = at;
  while (now.ask) {
    const { title, text, yes, no, options, first } = now.ask;
    if (options) {
      const picked = await confirmBox(title, text, yes, no, options, first);
      if (picked === null) {
        await call('bring_drop', { id: now.id });
        return null;
      }
      remembered.set('project-action', picked === 1 ? 'settings' : 'geometry');
      now = await call('bring_answer', { id: now.id, yes: picked === 1 });
      continue;
    }
    if (!no) await inform(title, text, yes);
    now = await call('bring_answer', { id: now.id, yes: no ? await confirmBox(title, text, yes, no) : true });
  }
  if (!now.nothing) return now.id;
  await call('bring_drop', { id: now.id });
  return null;
}

// Something to know, with one answer.
async function inform(title, text, ok = t('OK')) {
  $('confirm-cancel').hidden = true;
  try {
    await confirmBox(title, text, ok, '');
  } finally {
    $('confirm-cancel').hidden = false;
  }
}

// A question with two answers; with `options`, one of them is picked too
// (its index comes back, or null), the one numbered `first` to begin with;
// each is its words or `{ name, tip }`.
async function confirmBox(title, text, ok, cancel, options = null, first = 0) {
  $('confirm-title').textContent = title;
  $('confirm-text').textContent = text;
  $('confirm-ok').textContent = ok;
  $('confirm-cancel').textContent = cancel;
  $('confirm-list').replaceChildren(...(options || []).map((option, index) => el('li', {},
    el('label', { title: option.tip || '' }, el('input', { type: 'radio', name: 'confirm-pick', value: index, checked: index === first }), option.name || option))));
  const yes = await modal($('confirm'));
  if (!options) return yes;
  const picked = $('confirm-list').querySelector('input:checked');
  return yes && picked ? Number(picked.value) : null;
}

// A slice that ran the computer out of memory waits for an answer, or goes
// on and says so (memory.rs); each slice once, whichever project it is of.
let memorySaid = '';
async function memoryLow(projects) {
  const one = projects.find((project) => project.memory);
  const box = $('memory');
  if (!one) {
    // It ended or was called off while the question stood.
    if (box.open) box.close('gone');
    return;
  }
  const slice = `${one.id}:${one.run}`;
  if (memorySaid === slice) return;
  memorySaid = slice;
  const said = one.memory;
  if (said.notice) { say(said.notice, true); return; }
  $('memory-title').textContent = said.title;
  $('memory-text').textContent = said.text;
  $('memory-again').textContent = said.again;
  $('memory-ok').textContent = said.ok;
  $('memory-cancel').textContent = said.cancel;
  $('memory-quiet').checked = false;
  const goesOn = await modal(box);
  if (box.returnValue === 'gone') return;
  const of = { project: one.id };
  if (goesOn) await call('memory_continue', { ...of, run: one.run, quiet: $('memory-quiet').checked });
  else await call('cancel', of);
}

// Asked before a plate whose paths cross is printed or written to a file:
// the session says which objects, where, and the words (crossing.rs).
function crossingBox(crossing) {
  $('crossing-title').textContent = crossing.title;
  const several = crossing.plates.length > 1;
  $('crossing-plates').replaceChildren(...crossing.plates.flatMap((one) => {
    const names = el('ul', {}, ...one.between.map((name) => el('li', { textContent: name, title: name })));
    const at = several ? `${t('Plate')} ${one.plate}: ${one.at}` : one.at;
    return [el('dt', { textContent: at }), el('dd', {}, names)];
  }));
  $('crossing-text').textContent = crossing.text;
  $('crossing-ok').textContent = crossing.ok;
  $('crossing-cancel').textContent = crossing.cancel;
  return modal($('crossing'));
}

// Asks it when a print or an export is pressed, before anything else is:
// the slice's number to give the call that follows ('' where no paths
// cross), or null to stop.
async function crossingAsked(args) {
  const crossing = await call('crossing', args);
  if (!crossing) return '';
  return (await crossingBox(crossing)) ? crossing.slice : null;
}

// A call a slice leaves the app by. The session asks too, where the slice
// is no longer the one the person was asked about: null when stopped then.
// What was answered stays in `args`, for a call that follows this one.
async function callOut(name, args) {
  let answer = await call(name, args);
  while (answer && answer.crossing) {
    if (!await crossingBox(answer.crossing)) return null;
    args.crossing = answer.crossing.slice;
    answer = await call(name, args);
  }
  return answer;
}

// A menu at a point. An item is [label, action, more], null for a line, or a
// string: the heading of the rows under it, up to the next line or heading.
// `more` may have `disabled`, `why` (what an entry that is off waits for, its
// tooltip then), `checked` (a mark that it is on), `title` (its tooltip),
// `key` (its shortcut, at the right) and
// `items`: a menu of its own that opens beside it (a sub-menu, as the
// reference's "Mirror" and "Split" are), by the pointer, a click or Right,
// and closes with Left or Escape; its items may have menus of their own.
// `depth` is 0 for the menu at the point, 1 for one beside it, and so on.
// An entry that is off is aria-disabled, not disabled: the pointer still
// reaches it, for its tooltip.
const MENU_ROWS = 'button:not([aria-disabled="true"])';
function menuButtons(items, depth) {
  const nodes = [];
  let into = null;
  for (const item of items) {
    if (!item) {
      into = null;
      nodes.push(el('hr'));
    } else if (typeof item === 'string') {
      const head = el('div', { className: 'menu-head', textContent: item });
      head.setAttribute('aria-hidden', 'true');
      into = el('div', { className: 'menu-group' }, head);
      into.setAttribute('role', 'group');
      into.setAttribute('aria-label', item);
      nodes.push(into);
    } else if (into) {
      into.append(menuButton(item, depth));
    } else {
      nodes.push(menuButton(item, depth));
    }
  }
  return nodes;
}
function menuButton([label, action, more = {}], depth) {
  const off = Boolean(more.disabled);
  const button = el('button', { type: 'button', textContent: label });
  if (off) button.setAttribute('aria-disabled', 'true');
  // A colour that means something (a filament's), before the words.
  if (more.swatch) button.prepend(el('span', { className: 'swatch', style: `background:${more.swatch}` }));
  const title = (off && more.why) || more.title;
  if (title) button.title = title;
  if (more.key) {
    const key = el('span', { className: 'menu-key', textContent: more.key });
    key.setAttribute('aria-hidden', 'true');
    button.append(key);
  }
  button.setAttribute('role', 'checked' in more ? 'menuitemradio' : 'menuitem');
  if ('checked' in more) button.setAttribute('aria-checked', String(more.checked));
  if (more.items) {
    button.classList.add('has-sub');
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    const mark = el('span', { className: 'sub-mark' });
    mark.setAttribute('aria-hidden', 'true');
    button.append(mark);
    const open = (focus) => { if (off) hideSubmenus(depth); else showSubmenu(button, more.items, focus, depth); };
    button.addEventListener('click', () => open(true));
    button.addEventListener('pointerenter', () => open(false));
    button.addEventListener('keydown', (event) => { if (event.key === 'ArrowRight') { event.preventDefault(); open(true); } });
    return button;
  }
  button.addEventListener('pointerenter', () => hideSubmenus(depth));
  if (!off) button.addEventListener('click', () => { hideMenu(); action(); });
  return button;
}
// A menu's items from groups of rows, a line between two of them. What is
// not there (null, false) is left out, and a group with nothing in it. A
// group may begin with its heading, which stands in place of the line.
function menuGroups(...groups) {
  const items = [];
  for (const group of groups) {
    const rows = group.filter(Boolean);
    const headed = typeof rows[0] === 'string';
    if (rows.length === (headed ? 1 : 0)) continue;
    if (items.length && !headed) items.push(null);
    items.push(...rows);
  }
  return items;
}
// A sub-menu of such groups: nothing where they are empty, and a row on its
// own where there is one only. Off while every row in it is.
function menuSub(label, groups, more = {}) {
  const items = menuGroups(...groups);
  const rows = items.filter((item) => item && typeof item !== 'string');
  if (rows.length < 2) return rows[0] || null;
  const [, , first = {}] = rows[0];
  return [label, null, { disabled: rows.every(([, , own = {}]) => own.disabled), why: first.why, ...more, items }];
}
// Up, Down, Home and End go through a menu's entries.
function walkMenu(event) {
  const rows = [...event.currentTarget.querySelectorAll(MENU_ROWS)];
  const at = rows.indexOf(document.activeElement);
  const to = {
    ArrowDown: (at + 1) % rows.length,
    ArrowUp: (Math.max(at, 0) + rows.length - 1) % rows.length,
    Home: 0,
    End: rows.length - 1,
  }[event.key];
  if (to === undefined || !rows.length) return;
  event.preventDefault();
  rows[to].focus();
}
function showMenu(x, y, items) {
  const menu = $('menu');
  // As they were given, for an agent's test copy (src/mcp/agent_widgets.js).
  menu.items = items;
  hideSubmenus();
  menu.replaceChildren(...menuButtons(items, 0));
  menu.hidden = false;
  const box = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - box.width - 4))}px`;
  menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - box.height - 4))}px`;
  const first = menu.querySelector(MENU_ROWS);
  if (first) first.focus();
}
// The menus beside the one at the point, each beside the one before it.
const submenus = [];
function submenu(depth) {
  let node = submenus[depth];
  if (!node) {
    node = el('div', { className: 'menu', hidden: true });
    submenus[depth] = node;
    node.setAttribute('role', 'menu');
    node.addEventListener('keydown', walkMenu);
    node.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowLeft' || event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        const from = node.from;
        hideSubmenus(depth);
        if (from) from.focus();
      }
    });
    document.body.append(node);
  }
  return node;
}
function showSubmenu(button, items, focus, depth) {
  const node = submenu(depth);
  if (node.from === button && !node.hidden) {
    if (focus) { const first = node.querySelector(MENU_ROWS); if (first) first.focus(); }
    return;
  }
  hideSubmenus(depth);
  node.from = button;
  node.replaceChildren(...menuButtons(items, depth + 1));
  node.hidden = false;
  button.setAttribute('aria-expanded', 'true');
  const at = button.getBoundingClientRect();
  const box = node.getBoundingClientRect();
  const right = at.right + box.width + 4 <= window.innerWidth;
  node.style.left = `${right ? at.right + 2 : Math.max(4, at.left - box.width - 2)}px`;
  node.style.top = `${Math.max(4, Math.min(at.top - 4, window.innerHeight - box.height - 4))}px`;
  if (focus) { const first = node.querySelector(MENU_ROWS); if (first) first.focus(); }
}
// Closes those beside the menu of a depth.
function hideSubmenus(depth = 0) {
  for (const node of submenus.slice(depth)) {
    node.hidden = true;
    if (node.from) node.from.setAttribute('aria-expanded', 'false');
    node.from = null;
  }
}
function hideMenu() { hideSubmenus(); $('menu').hidden = true; }
$('menu').addEventListener('keydown', walkMenu);
document.addEventListener('pointerdown', (event) => {
  const inside = [$('menu'), ...submenus].some((menu) => menu.contains(event.target));
  if (!$('menu').hidden && !inside) hideMenu();
});

// ---- controls ----

// The page's own list in place of a <select>'s system popup. The <select>
// stays in the page, out of sight, and stays what the page fills, reads
// and listens to: the list shows its options as they are (groups, lines,
// what is off or hidden), and picking one sets its value and sends its
// 'change', as picking in the system's popup does. `trigger` is an
// element of the page's to be the closed face (it holds a `.lb-value`
// for the name of what is selected); without one the list makes its own
// and comes back wrapped with it, to stand where the <select> stood.
// `decorate(row, option)` may add to a row of the open list.
//
// The keys are those of a list that is only picked from (ARIA's
// select-only combobox): closed, Down, Up, Enter, Space, Home and End
// open it; open, the arrows, Home, End, Page Up and Page Down move,
// Enter and Space pick, Escape and Tab close it and leave things as
// they were; a letter typed goes to the next row that starts with what
// was typed. The keys never leave the closed face, so there is nothing
// to give them back to.
let listboxes = 0;
function listbox(select, { trigger = null, decorate = null, bare = false, onClose = null } = {}) {
  const id = `lb${++listboxes}`;
  const face = trigger || el('div', { className: `lb-trigger${bare ? ' bare' : ''}` });
  let shown = face.querySelector('.lb-value');
  if (!shown) {
    shown = el('span', { className: 'lb-value' });
    face.append(shown);
  }
  let wrap = null;
  if (trigger) {
    select.classList.add('lb-native');
  } else {
    wrap = el('span', { className: 'lb' });
    if (select.parentNode) select.replaceWith(wrap);
    wrap.append(select, face);
  }
  // Each knows the other, for what reads the page (src/mcp).
  face.listOf = select;
  select.face = face;
  face.setAttribute('role', 'combobox');
  face.setAttribute('aria-haspopup', 'listbox');
  face.setAttribute('aria-expanded', 'false');
  // Named as the <select> is: by its own label, else by the <label> it is in or that points at it.
  const labels = [...(select.labels || [])];
  const named = select.getAttribute('aria-label')
    || labels.map((label) => [...label.childNodes].filter((node) => node.nodeType === 3).map((node) => node.textContent).join(' ').trim()).join(' ');
  if (named) face.setAttribute('aria-label', named);
  for (const label of labels) {
    label.addEventListener('click', (event) => {
      if (face.contains(event.target)) return;
      event.preventDefault();
      face.focus();
    });
  }

  let pop = null;
  let rows = [];
  let active = -1;
  let typed = '';
  let typedAt = 0;

  const sync = () => {
    const option = select.selectedOptions[0] || null;
    shown.textContent = option ? option.label : '';
    face.classList.toggle('placeholder', !option || option.disabled);
    face.setAttribute('aria-disabled', String(select.disabled));
    face.tabIndex = select.disabled ? -1 : 0;
    if (select.title) {
      face.title = select.title;
    } else {
      face.removeAttribute('title');
      delete face.dataset.tip;
    }
  };

  const setActive = (index) => {
    if (active >= 0 && rows[active]) rows[active].node.classList.remove('active');
    active = index;
    if (index < 0 || !rows[index]) {
      face.removeAttribute('aria-activedescendant');
      return;
    }
    rows[index].node.classList.add('active');
    rows[index].node.scrollIntoView({ block: 'nearest' });
    face.setAttribute('aria-activedescendant', rows[index].node.id);
  };

  // The next row from `from` going `by` that can be picked; `from` itself when there is none.
  const step = (from, by) => {
    for (let at = from + by; at >= 0 && at < rows.length; at += by) {
      if (!rows[at].option.disabled) return at;
    }
    return from;
  };
  const edge = (last) => (last ? step(rows.length, -1) : step(-1, 1));

  const outside = (event) => {
    if (!pop || pop.contains(event.target) || face.contains(event.target)) return;
    hide();
  };
  const moved = (event) => { if (pop && !pop.contains(event.target)) hide(); };

  function hide() {
    if (!pop) return;
    pop.remove();
    pop = null;
    if (onClose) setTimeout(onClose, 0);
    rows = [];
    active = -1;
    face.setAttribute('aria-expanded', 'false');
    face.removeAttribute('aria-controls');
    face.removeAttribute('aria-activedescendant');
    document.removeEventListener('pointerdown', outside, true);
    document.removeEventListener('scroll', moved, true);
    window.removeEventListener('resize', hide);
  }

  function show() {
    if (pop || select.disabled) return;
    pop = el('div', { className: 'lb-pop', id: `${id}-list` });
    pop.setAttribute('role', 'listbox');
    if (named) pop.setAttribute('aria-label', named);
    rows = [];
    const row = (option, into) => {
      if (option.hidden) return;
      const node = el('div', { className: 'lb-option', id: `${id}-${rows.length}` }, el('span', { className: 'lb-text', textContent: option.label }));
      node.setAttribute('role', 'option');
      node.setAttribute('aria-selected', String(option.selected));
      if (option.disabled) node.setAttribute('aria-disabled', 'true');
      if (option.title) node.title = option.title;
      if (decorate) decorate(node, option);
      const index = rows.length;
      node.addEventListener('pointermove', () => { if (active !== index && !option.disabled) setActive(index); });
      node.addEventListener('click', () => choose(index));
      rows.push({ node, option });
      into.append(node);
    };
    for (const child of select.children) {
      if (child.tagName === 'OPTGROUP') {
        const title = el('div', { className: 'lb-group-label', id: `${id}-g${pop.children.length}`, textContent: child.label });
        const group = el('div', { className: 'lb-group' }, title);
        group.setAttribute('role', 'group');
        group.setAttribute('aria-labelledby', title.id);
        for (const option of child.children) row(option, group);
        pop.append(group);
      } else if (child.tagName === 'HR') {
        const line = el('div', { className: 'lb-sep' });
        line.setAttribute('role', 'separator');
        pop.append(line);
      } else {
        row(child, pop);
      }
    }
    // A press in the list does not take the keys from the closed face.
    pop.addEventListener('pointerdown', (event) => event.preventDefault());
    // Inside the dialog it was opened from, where there is one: the rest of the page is out of reach while a dialog is up.
    (face.closest('dialog') || document.body).append(pop);
    // Under the closed face, or over it where there is more room; never wider or taller than the window.
    const box = face.getBoundingClientRect();
    const below = window.innerHeight - box.bottom - 12;
    const above = box.top - 12;
    const over = below < 200 && above > below;
    pop.style.minWidth = `${Math.min(box.width, window.innerWidth - 16)}px`;
    pop.style.maxHeight = `${Math.max(96, Math.min(440, over ? above : below))}px`;
    pop.style.left = `${Math.max(8, Math.min(box.left, window.innerWidth - pop.offsetWidth - 8))}px`;
    if (over) pop.style.bottom = `${window.innerHeight - box.top + 4}px`;
    else pop.style.top = `${box.bottom + 4}px`;
    face.setAttribute('aria-expanded', 'true');
    face.setAttribute('aria-controls', pop.id);
    const on = rows.findIndex((known) => known.option.selected && !known.option.disabled);
    setActive(on >= 0 ? on : edge(false));
    // What is selected, in the middle of a list that scrolls.
    if (on >= 0) rows[on].node.scrollIntoView({ block: 'center' });
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('scroll', moved, true);
    window.addEventListener('resize', hide);
  }

  function choose(index) {
    const picked = rows[index];
    if (!picked || picked.option.disabled) return;
    const value = picked.option.value;
    hide();
    if (select.value !== value) {
      select.value = value;
      select.dispatchEvent(new Event('change', { bubbles: true }));
    }
    sync();
  }

  face.addEventListener('click', () => { if (pop) hide(); else show(); });
  face.addEventListener('focusout', hide);
  // A name cut short is given whole under the pointer, unless the <select> has a tooltip of its own.
  face.addEventListener('pointerover', () => {
    if (select.title || pop || face.dataset.tip !== undefined) return;
    if (shown.scrollWidth > shown.clientWidth) face.title = shown.textContent;
    else face.removeAttribute('title');
  });
  face.addEventListener('keydown', (event) => {
    if (select.disabled || event.ctrlKey || event.metaKey) return;
    const key = event.key;
    const letter = key.length === 1 && (key !== ' ' || (typed && Date.now() - typedAt < 700));
    if (letter) {
      // What was typed in the last moment, to the next row that starts with it; one letter again goes on to the next.
      event.preventDefault();
      typed = Date.now() - typedAt < 700 ? typed + key.toLowerCase() : key.toLowerCase();
      typedAt = Date.now();
      show();
      const same = [...typed].every((char) => char === typed[0]);
      const wanted = same ? typed[0] : typed;
      const from = same ? active + 1 : Math.max(active, 0);
      for (let n = 0; n < rows.length; n += 1) {
        const at = (from + n) % rows.length;
        if (!rows[at].option.disabled && rows[at].option.label.toLowerCase().startsWith(wanted)) { setActive(at); break; }
      }
      return;
    }
    if (!pop) {
      if (!['ArrowDown', 'ArrowUp', 'Enter', ' ', 'Home', 'End'].includes(key)) return;
      event.preventDefault();
      show();
      if (key === 'Home') setActive(edge(false));
      if (key === 'End') setActive(edge(true));
      return;
    }
    if (key === 'Escape') {
      // The list closes; what it stands in (a dialog, the page) does not hear of it.
      event.preventDefault();
      event.stopPropagation();
      hide();
    } else if (key === 'Tab') {
      hide();
    } else if (key === 'Enter' || key === ' ' || (key === 'ArrowUp' && event.altKey)) {
      event.preventDefault();
      choose(active);
    } else if (key === 'ArrowDown' || key === 'ArrowUp') {
      event.preventDefault();
      setActive(step(active, key === 'ArrowDown' ? 1 : -1));
    } else if (key === 'Home' || key === 'End') {
      event.preventDefault();
      setActive(edge(key === 'End'));
    } else if (key === 'PageDown' || key === 'PageUp') {
      event.preventDefault();
      let at = active;
      for (let n = 0; n < 10; n += 1) at = step(at, key === 'PageDown' ? 1 : -1);
      setActive(at);
    }
  });

  // Whatever the page does to the <select> shows in the closed face; an open list is closed, its rows being of what was.
  new MutationObserver(() => { hide(); sync(); }).observe(select, { childList: true, subtree: true, attributes: true });
  sync();
  return wrap || face;
}

// Tooltips of the page's own: what an element's `title` says is shown
// in the page's look, under the pointer after a moment and beside what
// the keys are on. The title is put aside while it is shown, so the
// system's tooltip does not come up beside it, and given back after.
// Where the browser cannot lay a thing over an open dialog (no popover),
// titles are left to the system.
const tips = { node: null, from: null, timer: null, watch: null };

function hideTip() {
  clearTimeout(tips.timer);
  if (tips.watch) tips.watch.disconnect();
  if (tips.from && tips.from.dataset.tip !== undefined) {
    if (!tips.from.hasAttribute('title')) tips.from.setAttribute('title', tips.from.dataset.tip);
    delete tips.from.dataset.tip;
  }
  if (tips.node) tips.node.remove();
  Object.assign(tips, { node: null, from: null, timer: null, watch: null });
}

function showTip(from, wait) {
  if (tips.from === from) return;
  hideTip();
  if (!from.title) return;
  tips.from = from;
  const put = () => {
    if (from.hasAttribute('title')) {
      from.dataset.tip = from.title;
      from.removeAttribute('title');
    }
  };
  put();
  // A title set again while it is shown is put aside too, and shown.
  tips.watch = new MutationObserver(() => {
    if (!from.title) return;
    put();
    if (tips.node) tips.node.textContent = from.dataset.tip;
  });
  tips.watch.observe(from, { attributes: true, attributeFilter: ['title'] });
  tips.timer = setTimeout(() => {
    if (!from.isConnected || !from.dataset.tip) { hideTip(); return; }
    const node = el('div', { className: 'tip', textContent: from.dataset.tip });
    node.setAttribute('role', 'tooltip');
    node.popover = 'manual';
    document.body.append(node);
    node.showPopover();
    tips.node = node;
    // Under what it is about, in the middle; over it where there is no room under; inside the window.
    const box = from.getBoundingClientRect();
    const own = node.getBoundingClientRect();
    const left = Math.max(6, Math.min(box.left + box.width / 2 - own.width / 2, window.innerWidth - own.width - 6));
    const under = box.bottom + 6 + own.height <= window.innerHeight - 6;
    node.style.left = `${left}px`;
    node.style.top = `${under ? box.bottom + 6 : Math.max(6, box.top - own.height - 6)}px`;
  }, wait);
}

if ('popover' in HTMLElement.prototype) {
  const titled = (target) => (target instanceof Element ? target.closest('[title]:not([title=""]), [data-tip]') : null);
  document.addEventListener('pointerover', (event) => {
    const from = titled(event.target);
    if (from) showTip(from, 450);
    else if (tips.from && !tips.from.contains(event.target)) hideTip();
  });
  document.addEventListener('pointerout', (event) => {
    if (tips.from && !(event.relatedTarget instanceof Node && tips.from.contains(event.relatedTarget))) hideTip();
  });
  document.addEventListener('focusin', (event) => {
    const from = titled(event.target);
    if (from && event.target.matches(':focus-visible')) showTip(from, 450);
  });
  document.addEventListener('focusout', hideTip);
  document.addEventListener('pointerdown', hideTip, true);
  document.addEventListener('keydown', hideTip, true);
  document.addEventListener('scroll', hideTip, true);
}

// The pages' tabs (`.tabs.pages`: the process's, a filament's, the
// printer's, an item's) are laid out by `layPageTabs` (settings.js) each
// time they are drawn, and again whenever their row's width changes (the
// sidebar dragged, the window, the panel opened).
// Only a change of width lays them out again: the rows they take change the height.
for (const row of document.querySelectorAll('.tabs.pages')) {
  let width = -1;
  new ResizeObserver(() => {
    if (row.clientWidth === width) return;
    width = row.clientWidth;
    layPageTabs(row);
  }).observe(row);
}

// A section's head that stays in sight while its body scrolls under it
// (`.fold-pin`): the Process section's head in the sidebar's scroll, and
// the panel's (a filament's or the printer's pages, settings.js) in the
// panel's. Its height is kept as --pinned on what holds it, so that what
// is gone to in the body is not left under it (style.css), and a page
// opened from its tabs starts under it rather than where the last one was
// scrolled to. What is searched for is listed under it: the head is
// brought to the top of the scroll to stand over the list, which is given
// the room to let it (--room, the scroll's height).
for (const pin of document.querySelectorAll('.fold-pin')) {
  const holder = pin.parentElement;
  // The Process section's is the sidebar's or a column's (side-columns.js).
  const scrolls = '#side-scroll, .side-column > .sections, #preset-scroll';
  const around = () => pin.closest(scrolls);
  new ResizeObserver(() => holder.style.setProperty('--pinned', `${pin.offsetHeight}px`)).observe(pin);
  if (!around()) continue;
  const rooms = new ResizeObserver(() => holder.style.setProperty('--room', `${around().clientHeight}px`));
  for (const scroller of document.querySelectorAll(scrolls)) rooms.observe(scroller);
  SideColumns.onChange(() => holder.style.setProperty('--room', `${around().clientHeight}px`));
  const search = pin.querySelector('input[type="search"]');
  if (search) {
    search.addEventListener('input', () => requestAnimationFrame(() => {
      // The head is lower by the tabs the list hides: the room under it is
      // taken now, not when the resize is next seen.
      holder.style.setProperty('--pinned', `${pin.offsetHeight}px`);
      const scroller = around();
      const below = pin.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      if (search.value.trim() && below > 1) scroller.scrollTop += below;
    }));
  }
  const tabs = pin.querySelector('[role="tablist"]');
  if (!tabs) continue;
  const toPageTop = () => requestAnimationFrame(() => {
    const body = pin.nextElementSibling;
    const scroller = around();
    if (!body || scroller.scrollHeight <= scroller.clientHeight) return;
    const stuck = pin.getBoundingClientRect().top <= scroller.getBoundingClientRect().top + 1;
    if (!stuck) return;
    const under = body.getBoundingClientRect().top - pin.getBoundingClientRect().bottom;
    if (under < 0) scroller.scrollTop += under;
  });
  tabs.addEventListener('click', (event) => { if (event.target.closest('[role="tab"]')) toPageTop(); });
  tabs.addEventListener('keydown', (event) => { if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) toPageTop(); });
}

// ---- state ----

const state = {
  // Whether the page has put up what it starts with.
  started: false,
  // The window's tab: prepare, preview or device. Device is the window's
  // own; the other two are remembered by each project.
  tab: 'prepare',
  // The strip: { active, max_open, projects }.
  listing: { active: 0, max_open: 8, projects: [] },
  // The project shown, in full, and what it would be sliced with.
  project: null,
  settled: null,
  // The printers added and the one the project shown is on.
  printers: null,
  vendors: [],
  sliceAll: false,
  // What the page keeps for each open project, by id.
  kept: new Map(),
};

// A project's own corner of the page: what was fetched for it and where
// its views were left.
function kept(id) {
  if (!state.kept.has(id)) {
    state.kept.set(id, {
      plateViews: new Map(),   // "plate|printer" -> what stands on the plate
      summaries: new Map(),    // plate -> { run, summary }
      layers: new Map(),       // "run:plate:index" -> the layer's lines
      layerAt: {},             // plate -> the layer its Preview is on
      codes: null,             // what is set at the shown plate's layers (`layer_codes`)
      // None until Preview opens: then Preferences' "Default preview view
      // type" picks it (prefs.js).
      viewType: null,
      viewPicked: null,
      hidden: new Set(),
      camera: { prepare: null, preview: null },
      restored: false,
      thumb: null,
      thumbKey: '',
      wasSlicing: false,
      shown: null,
      wanted: 0,
    });
  }
  return state.kept.get(id);
}

const activeId = () => state.listing.active;
const here = () => kept(activeId());
const plateKey = (project = state.project) => (project && project.plate !== null ? project.plate : 0);

// ---- presets ----

const presetsByMachine = new Map();

async function presetsOf(vendor, machine, nozzle = null) {
  // Each project's lists hold its own presets kept inside it; the processes are for `nozzle` where the
  // project's nozzles are not the printer preset's.
  const project = activeId();
  const key = `${project}|${vendor}|${machine}|${nozzle || ''}`;
  if (!presetsByMachine.has(key)) presetsByMachine.set(key, await call('presets', { project, vendor, machine, ...(nozzle ? { nozzle } : {}) }));
  return presetsByMachine.get(key);
}

// A project that has no printer yet is given one: the one last selected,
// else the first of those added, with what was last used with it. It is
// what the project starts with, not a change to it.
async function withPresets(project) {
  if (project.choices.source !== 'presets' || project.choices.machine || !state.vendors.length) return project;
  return call('printer_select', { project: project.id, initial: true });
}

function fill(select, names, value, labels = null) {
  select.replaceChildren(...names.map((name, index) => new Option(labels ? labels[index] : name, name)));
  select.disabled = names.length === 0;
  if (value !== null && value !== undefined && names.includes(value)) select.value = value;
}

// ---- the project shown ----

let showing = 0;

// Fetches the project shown and puts all of it on the page.
async function showProject() {
  const turn = ++showing;
  let project = await call('project');
  project = await withPresets(project);
  if (turn !== showing) return;
  state.project = project;
  const mine = kept(project.id);
  if (!mine.restored) {
    // Where its Preview was left, as the session kept it.
    const view = project.view || {};
    if (typeof view.type === 'string') mine.viewPicked = mine.viewType = view.type;
    if (view.layers && typeof view.layers === 'object') mine.layerAt = { ...view.layers };
    if (Array.isArray(view.hidden)) mine.hidden = new Set(view.hidden);
    if (Array.isArray(view.shown)) mine.options = new Set(view.shown);
    mine.restored = true;
  }
  // On Prepare or Preview: the tab the project was on. On Device: stay.
  if (onPlater()) state.tab = project.tab;
  await showSidebar();
  if (turn !== showing) return;
  showTabs();
  await showStage();
}

// Sets something for the project shown and shows what came of it.
async function setProject(args, { stage = true } = {}) {
  const project = await call('project_set', { project: activeId(), ...args });
  if (project.id !== activeId()) return;
  state.project = project;
  if (stage) {
    await showSidebar();
    await showStage();
  }
  await refreshStrip();
}

let noteTimer = null;
function noteView() {
  // Where Preview is: kept with the project in the session, a moment
  // after the last change.
  clearTimeout(noteTimer);
  const id = activeId();
  const mine = kept(id);
  noteTimer = setTimeout(() => {
    const view = { type: mine.viewPicked ?? mine.viewType, layers: mine.layerAt, hidden: [...mine.hidden] };
    if (mine.options) view.shown = [...mine.options];
    call('project_set', { project: id, view }).catch(() => {});
  }, 400);
}

// ---- sidebar ----

// A plate's label is the reference's message id ("Smooth High Temp Plate"), shown in the language.
const plateLabels = (types) => [types.choices.map((choice) => choice.value), types.choices.map((choice) => t(choice.label))];

async function showSidebar() {
  let project = state.project;
  const [settled, printers] = await Promise.all([
    call('settled', { project: project.id }),
    call('printers', { project: project.id }),
  ]);
  if (project.id !== activeId()) return;
  // Its process may just have been changed for one made for its nozzles.
  if (project.choices.source === 'presets' && settled.process && settled.process.name !== project.choices.process) {
    project = await call('project', { project: project.id });
    if (project.id !== activeId()) return;
    state.project = project;
  }
  const choices = project.choices;
  const fromPresets = choices.source === 'presets';
  state.settled = settled;
  state.printers = printers;
  // Where the printer is, for the print button and Device (hosts.js).
  if (typeof refreshPrintHost === 'function') refreshPrintHost();
  refreshHeld();
  const { printer } = state.settled;

  // Printer: the list, the picture and the nozzles (printers.js).
  showPrinterBlock();
  const bed = $('bed');
  if (printer) {
    const types = printer.bed_types;
    let [values, labels] = plateLabels(types);
    // A plate in force that is not among those offered is shown as it is named.
    if (!values.includes(types.in_force)) {
      values = [types.in_force, ...values];
      labels = [types.in_force, ...labels];
    }
    fill(bed, values, types.in_force, labels);
    bed.disabled = !types.enabled;
  } else {
    fill(bed, [], null);
  }
  const facts = [];
  if (printer) {
    if (printer.bed) {
      const size = [printer.bed[2] - printer.bed[0], printer.bed[3] - printer.bed[1]];
      if (printer.height) size.push(printer.height);
      // Thin spaces: all of it fits the narrow sidebar.
      facts.push(`${size.map((side) => Math.round(side)).join('\u200a×\u200a')} mm`);
    }
  }
  $('printer-info').textContent = facts.join(' · ');
  showPrinterFolds();

  // Filaments: one for each the project has (filaments.js).
  if (!favourites.loaded) await loadFavourites();
  const count = project.filament_count;
  const lists = fromPresets && choices.machine ? await presetsOf(choices.vendor, choices.machine, settled.nozzles && settled.nozzles.plate) : null;
  const offered = lists ? lists.filaments : [];
  const shadowed = lists ? lists.shadowed_filaments || [] : [];
  Filaments.closePicker();
  Filaments.head(project);
  Mixes.show(project);
  $('filaments').replaceChildren(...Array.from({ length: count }, (_, index) => {
    let name;
    if (fromPresets) {
      const list = el('select', { ariaLabel: fmt(t('Filament %d'), index + 1) });
      list.dataset.filament = index + 1;
      // A filament past the last chosen prints with the last, as the engine has it;
      // the person's own presets first, "* " before one with something set over it.
      // the library's own left out where the printer has its own of it, but for the one it is on.
      const on = choices.filaments[Math.min(index, choices.filaments.length - 1)];
      Presets.fillList(list, {
        inside: lists ? lists.inside_filaments || [] : [],
        user: lists ? lists.user_filaments : [],
        system: offered.filter((one) => one === on || !shadowed.includes(one)),
        value: on,
        modified: Presets.on('filament', index + 1).modified,
        favorites: lists ? lists.favorite_filaments || [] : [],
      });
      // At the list's foot, "Add/Remove filaments" opens the Filament manager (PresetComboBoxes.cpp l.1756,
      // GUI_App.cpp `run_wizard` l.9598).
      list.append(el('hr'), new Option(t('Add/Remove filaments'), MANAGE_FILAMENTS));
      // With no filament to show the list shows none, not the entry.
      if (list.value === MANAGE_FILAMENTS) list.selectedIndex = -1;
      list.addEventListener('change', filamentChanged);
      name = listbox(list, { bare: true, decorate: decorateAction, onClose: regroupFavourites });
    } else {
      // Cut short where it does not fit, and whole in its tooltip.
      const saved = (project.saved.filaments || [])[index] || 'not named';
      name = el('span', { className: 'value', textContent: saved, title: saved });
    }
    return Filaments.row(project, index, name);
  }));
  Filaments.applyAll(project, lists);
  Filaments.showFolded();

  // Process.
  $('process-row').hidden = !fromPresets;
  $('saved-process').hidden = fromPresets;
  $('saved-process').textContent = project.saved.process || 'The project names no process.';
  $('process-cog').hidden = !fromPresets;
  $('process-save').hidden = !fromPresets;
  Presets.refreshSave();
  $('process-manage').hidden = !fromPresets;
  if (fromPresets) {
    Presets.fillList($('process'), {
      inside: lists ? lists.inside_processes || [] : [],
      user: lists ? lists.user_processes : [],
      system: lists ? lists.processes : [],
      value: choices.process,
      modified: Presets.on('process').modified,
      favorites: lists ? lists.favorite_processes || [] : [],
      favoritesTitle: t('Favorite process presets'),
      favKind: 'process',
    });
  }
  showNozzleProcesses();
  // The pages of process settings, and what is set over the preset; a
  // filament's or the printer's when they are open (settings.js).
  $('printer-edit').disabled = !printer;
  await showProcess();
  showDevice();
}

function brightness(colour) {
  const parts = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
  return (0.299 * parts[0] + 0.587 * parts[1] + 0.114 * parts[2]) / 255;
}

// What is chosen for a printer (filaments, process, bed type) is kept
// with that printer by the session, for the next time it is selected.
// The entry at the foot of each filament list; not a filament.
const MANAGE_FILAMENTS = '\u0000manage';

// The favourite filaments' keys and the favourite processes' (`process`), as the session keeps them;
// `regroup` once a star changed in an open list.
const favourites = { keys: new Set(), process: new Set(), loaded: false, regroup: false };
const favouriteKeys = (kind) => (kind === 'process' ? favourites.process : favourites.keys);
const favouriteTitle = (kind, on) => (kind === 'process'
  ? (on ? t('Remove "%s" from favorite process presets') : t('Add "%s" to favorite process presets'))
  : (on ? t('Remove "%s" from favorite filaments') : t('Add "%s" to favorite filaments')));
function regroupFavourites() {
  if (!favourites.regroup) return;
  favourites.regroup = false;
  presetsByMachine.clear();
  attempt(showSidebar);
}
// "Add "%s" to favorite filaments" / "Remove "%s" from favorite filaments" at the end of a menu, for
// the preset a filament slot is on (FavoriteFilamentsUI.cpp `append_toggle_item`).
function favouriteMenuItem(slot) {
  const list = $('filaments').querySelector(`select[data-filament="${slot}"]`);
  const option = list && list.selectedOptions[0];
  const key = option && option.dataset.fav;
  if (!key) return [];
  const on = favourites.keys.has(key);
  return [null, [fmt(on ? t('Remove "%s" from favorite filaments') : t('Add "%s" to favorite filaments'), key), () => attempt(async () => {
    favourites.keys = new Set((await call('favorite_toggle', { key })).favs);
    presetsByMachine.clear();
    await showSidebar();
  })]];
}
async function loadFavourites() {
  favourites.keys = new Set((await call('favorites', {})).favs);
  favourites.process = new Set((await call('favorites', { kind: 'process' })).favs);
  favourites.loaded = true;
}

// An entry at a list's foot that opens something, with the reference's edit mark; a filament's row has
// the star that makes it a favourite or no longer one (PresetComboBoxes.cpp `enable_favorites`).
function decorateAction(row, option) {
  if (option.dataset.fav) {
    const kind = option.dataset.favKind || 'filament';
    const on = favouriteKeys(kind).has(option.dataset.fav);
    const star = el('button', { type: 'button', className: `lb-star${on ? ' on' : ''}`, tabIndex: -1 });
    // TRN %s is a filament name (FavoriteFilamentsUI.cpp `append_toggle_item`).
    star.title = fmt(favouriteTitle(kind, on), option.dataset.fav);
    star.dataset.favKind = kind;
    star.innerHTML = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.4l1.95 4.1 4.45.55-3.27 3.08.84 4.42L8 11.4l-3.97 2.15.84-4.42L1.6 6.05l4.45-.55z"/></svg>';
    star.addEventListener('pointerdown', (event) => { event.preventDefault(); event.stopPropagation(); });
    star.addEventListener('click', (event) => {
      event.preventDefault();
      event.stopPropagation();
      attempt(async () => {
        const answer = await call('favorite_toggle', { kind, key: option.dataset.fav });
        if (kind === 'process') favourites.process = new Set(answer.favs); else favourites.keys = new Set(answer.favs);
        // The stars of the open list follow; the list regroups when it closes, so no row moves under
        // the pointer (FavoriteFilamentsUI.cpp `m_regroup_on_close`).
        for (const other of document.querySelectorAll('.lb-pop .lb-star')) {
          const on = favouriteKeys(other.dataset.favKind).has(other.dataset.fav);
          other.classList.toggle('on', on);
          other.title = fmt(favouriteTitle(other.dataset.favKind, on), other.dataset.fav);
        }
        favourites.regroup = true;
      });
    });
    star.dataset.fav = option.dataset.fav;
    row.append(star);
    return;
  }
  if (option.value !== MANAGE_FILAMENTS) return;
  row.classList.add('lb-action');
  row.insertAdjacentHTML('afterbegin', '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3,12.5h10M4.5,10.5l6.8-6.8l1.5,1.5l-6.8,6.8H4.5Z"/></svg>');
}

async function filamentChanged(event) {
  const select = event && event.target;
  if (select && select.value === MANAGE_FILAMENTS) {
    // The list stays on the filament it was on.
    const choices = state.project.choices;
    const slot = Number(select.dataset.filament);
    select.value = choices.filaments[Math.min(slot - 1, choices.filaments.length - 1)];
    await Setup.openFilamentManager();
    return;
  }
  if (select && select.dataset.filament) {
    // What is set over the preset it leaves is asked about first.
    const slot = Number(select.dataset.filament);
    const choices = state.project.choices;
    const was = choices.filaments[Math.min(slot - 1, choices.filaments.length - 1)];
    const to = select.value;
    const answer = await Presets.beforeLeaving('filament', slot, to);
    if (answer === null) {
      select.value = was;
      return;
    }
    if (answer === 'saved' || answer === 'discard') state.project = await call('project', { project: activeId() });
    // Saving drew the lists anew, on the preset saved: the one picked is
    // still the one to go to (Tab.cpp `may_discard_current_dirty_preset`).
    const now = $('filaments').querySelector(`select[data-filament="${slot}"]`);
    if (now) now.value = to;
  }
  const filaments = [...$('filaments').querySelectorAll('select')].map((select) => select.value);
  await setProject({ filaments });
}

// The sidebar's lists are the page's own (listbox); the printer's is set up with its card, in printers.js.
listbox($('process'), { decorate: decorateAction, onClose: regroupFavourites });
listbox($('bed'), { bare: true });
Filaments.init();
Mixes.init();
ImageFills.init();
Matching.init();
Spools.init();
FileColours.init();
Setup.init();
$('process').addEventListener('change', () => attempt(async () => {
  const to = $('process').value;
  // What is set over the preset it leaves is asked about first
  // ("Transfer or discard changes").
  const answer = await Presets.beforeLeaving('process', 1, to);
  if (answer === null) {
    $('process').value = state.project.choices.process;
    return;
  }
  await setProject({ process: to });
}));
{
  // The process list's save button, "Save current %s", and its cog: "Rename", "Delete this preset", "Compare presets".
  const label = $('process-row');
  const row = el('div', { className: 'preset-row' });
  label.replaceWith(row);
  const cog = Presets.cogButton('process');
  cog.id = 'process-cog';
  // The process row's "manage the list" gear (ParamsPanel.cpp l.240): the Process manager.
  const manage = el('button', { type: 'button', className: 'icon tool', id: 'process-manage', title: t('Manage process presets') });
  manage.setAttribute('aria-label', manage.title);
  manage.innerHTML = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2,4h12M2,8h12M2,12h8"/></svg>';
  manage.addEventListener('click', () => attempt(() => Setup.openProcessManager()));
  const save = Presets.saveButton('process');
  save.id = 'process-save';
  // "Process per nozzle", there for a printer with several (settings.js `showTools`).
  const each = el('button', { type: 'button', className: 'icon tool', id: 'process-per-nozzle', hidden: true });
  each.innerHTML = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2,2.5h4.5v3L5,8H3.5L2,5.5zM9.5,2.5H14v3L12.5,8H11L9.5,5.5zM2,11h4.5M2,13.5h3M9.5,11H14M9.5,13.5h3"/></svg>';
  each.addEventListener('click', () => attempt(perNozzle));
  row.append(label, save, manage, cog, each);
}
$('bed').addEventListener('change', () => attempt(() => setProject({ bed_type: $('bed').value })));
// The sidebar's sections, and the nozzles within the Printer section, fold
// from their titles; which are folded is kept for every project (`layout`,
// put on the page by i18n.js before it is first shown).
function foldSection(name, folded) {
  I18n.foldSection(name, folded);
  showPrinterFolds();
  Filaments.showFolded();
  attempt(() => call('layout_set', { folded: { [name]: folded } }));
}
// Opens a section something in it is gone to.
function openSection(name) {
  if (I18n.sectionFolded(name)) foldSection(name, false);
}
for (const name of I18n.SECTIONS) {
  I18n.sectionTitle(name).addEventListener('click', () => foldSection(name, !I18n.sectionFolded(name)));
}
$('profiles').addEventListener('click', () => attempt(async () => {
  const dir = await pick('folder', $('profiles-dir').textContent);
  if (!dir) return;
  await loadLibrary(await call('set_profiles', { dir }));
  await showProject();
  await firstRun();
}));

async function loadLibrary(library) {
  $('profiles-dir').textContent = library.dir || 'none';
  $('profiles-dir').title = library.dir || '';
  state.vendors = library.vendors;
  presetsByMachine.clear();
}

// ---- tabs ----

// Prepare and Preview show the project's plate; Device and Printers do not.
const onPlater = () => state.tab === 'prepare' || state.tab === 'preview';

function showTabs() {
  for (const tab of document.querySelectorAll('#tabs [role="tab"]')) {
    const selected = tab.dataset.tab === state.tab;
    tab.setAttribute('aria-selected', String(selected));
    tab.tabIndex = selected ? 0 : -1;
  }
  $('home').hidden = state.tab !== 'home';
  $('side-tools').hidden = state.tab === 'home';
  $('plater').hidden = !onPlater();
  $('device').hidden = state.tab !== 'device';
  $('all-printers').hidden = state.tab !== 'printers';
  showButtons();
  // No project of the strip is the one on Home.
  renderStrip();
}

// Prepare and Preview are two views of the project's plate; Device is the
// window's. Going to Preview slices the plate when it is not sliced yet,
// as the reference does.
async function selectTab(tab) {
  if (tab === state.tab) return;
  if (tab === 'prepare' && state.project && state.project.preview_only) {
    await leavePreview(state.project);
    return;
  }
  // A tool works on the parts, so it ends with Prepare, as the reference
  // resets its gizmos.
  const { editor } = window.EdgeGL;
  if (editor.tool) editor.setTool(null);
  if (editor.arrangeOpen) editor.closeArrangeMenu();
  if (state.tab === 'home' && tab !== 'home') Home.leave();
  state.tab = tab;
  showTabs();
  if (tab === 'device') {
    showDevice();
    return;
  }
  stopDevice();
  if (tab === 'printers') {
    AllPrinters.show();
    return;
  }
  if (tab === 'home') return;
  const project = state.project;
  if (project && project.tab !== tab) {
    project.tab = tab;
    call('project_set', { project: project.id, tab }).then(refreshStrip, () => {});
  }
  await showStage({ entering: true });
}

// There is nothing to prepare in a G-code file: asked for all the same, the
// file is closed for a new project (MainFrame.cpp `preview_only_hint`).
async function leavePreview(project) {
  const text = `${project.file || project.name} ${t('will be closed before creating a new model. Do you want to continue?')}`;
  if (!(await confirmBox(t('Warning'), text, t('Yes'), t('No')))) return;
  if (!(await closeProject(project.id))) return;
  // The last one closed leaves an empty one in its place.
  if (state.project && !state.project.empty) await newProject();
  if (state.tab !== 'prepare') await selectTab('prepare');
}

for (const tab of document.querySelectorAll('#tabs [role="tab"]')) {
  tab.addEventListener('click', () => attempt(() => selectTab(tab.dataset.tab)));
}

// ---- slicing ----

const sliceable = (project) => {
  if (!project || project.empty || project.preview_only) return [];
  if (!project.plates.length) return [0];
  return project.plates.filter((plate) => plate.filaments.length).map((plate) => plate.id);
};
const isSliced = (project, plate) => (project.plates.length
  ? project.plates.some((listed) => listed.id === plate && listed.sliced)
  : project.sliced);
const slicingNow = () => Boolean(state.project && state.project.status.state === 'slicing');

// The plates that cannot be sliced as they are, and why, by number; asked
// for again after whatever may have changed that.
const heldBack = (plate) => {
  const held = state.held;
  return (held && held.project === activeId() && held.plates[plate]) || '';
};
// What is said of a plate that can be sliced all the same.
const warnedOf = (plate) => {
  const held = state.held;
  return (held && held.project === activeId() && held.warned[plate]) || '';
};
// Whether that goes by where the plate's objects stand.
const heldForPlace = (plate) => {
  const held = state.held;
  return Boolean(held && held.project === activeId() && held.standing.includes(plate));
};
async function refreshHeld() {
  const id = activeId();
  const held = await call('held', { project: id }).catch(() => null);
  if (id !== activeId()) return;
  state.held = held;
  window.EdgeGL.editor.live = null;
  showButtons();
  window.EdgeGL.editor.refresh();
}

function showButtons() {
  const project = state.project;
  AutoSlice.look(project);
  const plates = sliceable(project).filter((plate) => !heldBack(plate));
  const busy = slicingNow();
  let can = false;
  if (project && onPlater() && !busy) {
    can = state.sliceAll
      ? plates.some((plate) => !isSliced(project, plate))
      // The plate shown, unless it is sliced already or holds nothing.
      : plates.includes(plateKey()) && !project.sliced;
  }
  $('slice').textContent = state.sliceAll ? t('Slice all') : t('Slice plate');
  $('slice').disabled = !can;
  const summary = project && here().summaries.get(plateKey());
  const failed = summary && 'error' in summary.summary.gcode;
  // The print button: "Print" (send to the printer's host, hosts.js) or
  // "Export G-code file", whichever was picked from its menu.
  const action = shownAction();
  const sending = action === 'send';
  // "Export all sliced file": every plate that holds something sliced
  // (`can_export_all_gcode`).
  const allSliced = Boolean(project) && plates.length > 0 && plates.every((plate) => isSliced(project, plate));
  const ready = Boolean(project && onPlater() && !busy && (/all/.test(action) ? allSliced : project.sliced && !failed));
  $('export').textContent = t(PRINT_ACTIONS[action] || 'Export G-code file');
  $('export').disabled = !ready;
  $('export').title = sending && hostsState.info ? `Send the plate to ${hostsState.info.target || hostsState.info.printer}` : '';
  $('export-more').disabled = !project || project.preview_only;
}

// What the print button does: a G-code file opened is only written again.
function shownAction() {
  if (state.project && state.project.preview_only) return 'export';
  return typeof printAction === 'function' ? printAction() : 'export';
}

// Slices the plate shown, or every plate not sliced yet, and goes to
// Preview, where the reference's slice button always ends up. Curved tops
// on a print head no curved print has checked are asked about first, once;
// a slice nobody pressed the button for (`own`) leaves that for when it is.
async function slice(all = state.sliceAll, own = false) {
  const project = state.project;
  if (!project || project.empty) return;
  try {
    // A plate whose arrangement no longer fits is asked about first, too.
    if (!own && !await Arrangement.settled(project, all)) return;
    const risk = await call('curved_tops_risk', { project: project.id });
    if (risk) {
      if (own || !await confirmBox(risk.title, risk.text, risk.ok, risk.cancel)) return;
      await call('curved_tops_accept', { project: project.id, key: risk.key });
    }
    await call('slice', all ? { project: project.id, all: true } : { project: project.id, plate: project.plate ?? undefined });
  } catch (error) {
    say(error.message, true);
    return;
  }
  say('');
  $('exported').textContent = '';
  await refreshProject();
  if (state.tab !== 'preview') await selectTab('preview');
  else await showStage();
  schedule(0);
}

$('slice').addEventListener('click', () => attempt(() => slice()));
$('slice-more').addEventListener('click', (event) => {
  const box = event.currentTarget.getBoundingClientRect();
  const choose = (all) => () => { state.sliceAll = all; showButtons(); };
  showMenu(box.right - 180, box.bottom + 4, [
    [t('Slice all'), choose(true), { checked: state.sliceAll }],
    [t('Slice plate'), choose(false), { checked: !state.sliceAll }],
    ...Arrangement.entry(),
  ]);
});
$('cancel').addEventListener('click', () => call('cancel', { project: activeId() }).catch(() => {}));

$('export').addEventListener('click', () => attempt(async () => {
  const action = shownAction();
  if (action === 'send') {
    await openSend();
    return;
  }
  if (action === 'bambu_print') {
    await openBambuSend();
    return;
  }
  if (action === 'bambu_store' || action === 'bambu_store_all') {
    await BambuStore.open(action === 'bambu_store_all');
    return;
  }
  if (action === 'sliced' || action === 'all_sliced') {
    await Menu.exportSliced(action === 'all_sliced');
    return;
  }
  if (action === 'bambu_connect') {
    await window.sendToBambuConnect(false);
    return;
  }
  await exportGcode();
}));

// "Export G-code file" (the print button's) and File > Export > "Export
// G-code..." (menu.js): the plate shown's G-code, where the save dialog says.
async function exportGcode() {
  const project = state.project;
  if (!project || !project.sliced) return;
  const crossing = await crossingAsked({ project: project.id, plate: project.plate ?? undefined });
  if (crossing === null) return;
  const { name } = await call('print_send_name', { project: project.id, plate: project.plate ?? undefined, export: true });
  const path = await pick('gcode', name);
  if (!path) return;
  const exported = $('exported');
  try {
    const which = { project: project.id, plate: project.plate ?? undefined };
    const written = await callOut('export', { ...which, path, crossing, gcode_pictures: await window.gcodePictures(which) });
    if (!written) return;
    exported.textContent = [`Saved ${written.path} (${number(written.bytes / 1e6, 2)} MB).`, ...written.notes].join(' ');
    exported.className = 'quiet';
    await refreshSent();
  } catch (error) {
    exported.textContent = error.message;
    exported.className = 'error';
  }
  tidyNotes();
}

// The project shown, fetched again without touching the sidebar.
async function refreshProject() {
  const project = await call('project');
  if (project.id === activeId()) state.project = project;
  showButtons();
  showPlates();
}

// After a plate was sent or written to a file: its history is longer and
// the project has something to save.
async function refreshSent() {
  // What it takes off the spools is told when it is known.
  Spools.watch();
  await refreshStrip();
  await refreshProject();
  window.EdgeGL.plateTools.refresh();
}
window.refreshSent = refreshSent;

let settledNote = null;

function showProgress() {
  const project = state.project;
  const status = project ? project.status : null;
  const box = $('progress');
  // Another project's progress is not this one's news.
  if (project && box.dataset.project !== String(project.id)) {
    clearTimeout(settledNote);
    box.hidden = true;
    box.classList.remove('settled');
    box.dataset.project = String(project.id);
  }
  if (status && status.state === 'slicing') {
    clearTimeout(settledNote);
    const part = (status.at + status.step / status.steps) / Math.max(status.of, 1);
    $('bar').style.width = `${Math.round(100 * Math.min(part, 1))}%`;
    const plate = status.of > 1 ? `Plate ${status.plate} (${status.at + 1} of ${status.of}): ` : '';
    $('progress-label').textContent = `${plate}${status.label}…`;
    box.classList.remove('settled');
    box.hidden = false;
  } else if (!box.hidden && !box.classList.contains('settled')) {
    // What became of it, for a moment.
    const said = { done: t('Slice ok.'), cancelled: t('Slicing Canceled'), failed: 'Slicing failed.' }[status ? status.state : ''];
    if (!said) { box.hidden = true; return; }
    $('progress-label').textContent = said;
    box.classList.add('settled');
    settledNote = setTimeout(() => { box.hidden = true; box.classList.remove('settled'); }, 3000);
  }
}

// ---- the strip ----

const strip = {
  collapsed: remembered.get('strip.collapsed') === '1',
  text: remembered.get('strip.text') === '1',
  width: Math.max(88, Math.min(200, Number(remembered.get('strip.width')) || 88)),
};

// 88 to 200 as dragged; names alone need 120; folded, a 24 wide rail
// (ProjectSessions.hpp `StripLayout`).
function showStripShape() {
  const node = $('strip');
  node.classList.toggle('collapsed', strip.collapsed);
  node.classList.toggle('text', strip.text && !strip.collapsed);
  const width = strip.collapsed ? 24 : Math.max(strip.width, strip.text ? 120 : 88);
  node.style.setProperty('--strip-width', `${width}px`);
  const fold = $('strip-fold');
  fold.title = strip.collapsed ? t('Show the project strip') : t('Collapse the project strip');
  fold.setAttribute('aria-label', fold.title);
}

function setStrip(change) {
  Object.assign(strip, change);
  remembered.set('strip.collapsed', strip.collapsed ? '1' : '0');
  remembered.set('strip.text', strip.text ? '1' : '0');
  remembered.set('strip.width', String(strip.width));
  showStripShape();
  renderStrip();
}

function tooltipFor(tile) {
  const lines = [tile.name];
  if (tile.path) lines.push(tile.path);
  if (tile.dirty) lines.push(t('Unsaved changes'));
  if (tile.slicing) lines.push(t('Slicing'));
  return lines.join('\n');
}

// A tile's name on at most two lines of `width`: broken only after a
// space, _, - or ., never inside a word; what does not fit a line is cut
// short there with an ellipsis (ProjectSessions.hpp `wrap_name_two_lines`).
const measuring = document.createElement('canvas').getContext('2d');
function nameLines(name, width) {
  // In the tile's own face and size (style.css: --size-small, --font-ui).
  const style = getComputedStyle(document.documentElement);
  measuring.font = `${Prefs.textPx('--size-small')}px ${style.getPropertyValue('--font-ui').trim()}`;
  const fits = (text) => measuring.measureText(text).width <= width;
  if (fits(name)) return [name];
  const tokens = name.split(/(?<=[ _\-.])/);
  let first = '';
  let at = 0;
  while (at < tokens.length && fits(first + tokens[at])) first += tokens[at++];
  if (!first) return [name];
  const rest = tokens.slice(at).join('').trim();
  return rest ? [first.trimEnd(), rest] : [first.trimEnd()];
}

let stripSeen = '';

function renderStrip(force = false) {
  const listing = state.listing;
  const home = state.tab === 'home';
  const seen = JSON.stringify([home, listing, strip, [...state.kept].map(([id, mine]) => [id, mine.thumbKey])]);
  if (!force && seen === stripSeen) return;
  stripSeen = seen;
  // What is open, and what was opened or saved last, may have changed.
  if (home) attempt(Home.load);
  window.OlderProjects.show(listing);
  carried.show(listing);
  $('projects').replaceChildren(...listing.projects.map((tile) => {
    const active = tile.id === listing.active && !home;
    const sliced = tile.plates_with_objects > 0 && tile.plates_sliced >= tile.plates_with_objects;
    const item = el('li', { className: `tile${active ? ' active' : ''}${sliced ? ' is-sliced' : ''}`, title: tooltipFor(tile) });
    item.dataset.id = tile.id;
    item.setAttribute('aria-current', String(active));
    const thumb = el('canvas', { className: 'thumb', width: 192, height: 192 });
    drawThumb(thumb, tile);
    // The tile's margins and padding (style.css, ".tile") off the strip's width.
    const wide = Math.max(strip.width, strip.text ? 120 : 88) - 14;
    const name = el('span', { className: 'name' },
      ...(strip.text ? [tile.name] : nameLines(tile.name, wide)).map((line) => el('span', { textContent: line })));
    item.append(thumb, name);
    if (tile.dirty) item.append(el('span', { className: 'dot' }));
    // A spinner while it slices, a tick once every plate that holds
    // something is sliced.
    if (tile.slicing) item.append(el('span', { className: 'badge slicing' }));
    else if (sliced) item.append(el('span', { className: 'badge sliced', textContent: '✓' }));
    const close = el('button', { className: 'close', type: 'button', title: t('Close project'), textContent: '×' });
    close.setAttribute('aria-label', `${t('Close project')}: ${tile.name}`);
    item.append(close);
    return item;
  }));
  // The badge sits in the thumbnail's corner, whatever the strip's width.
  for (const badge of $('projects').querySelectorAll('.badge')) {
    const thumb = badge.parentElement.querySelector('.thumb');
    if (!strip.text && !strip.collapsed) badge.style.top = `${thumb.offsetTop + thumb.offsetHeight - 18}px`;
  }
}

// A tile's picture: the plate the project is on, seen from above. A
// project with no file shows an empty bed; one not looked at yet, a page.
function drawThumb(canvas, tile) {
  const context = canvas.getContext('2d');
  const side = canvas.width;
  const style = getComputedStyle(document.documentElement);
  // The bed in the hints' colour, what stands on it in the labels'; the
  // accent is the open tile's frame, not every picture's.
  const muted = style.getPropertyValue('--text-3').trim();
  const drawn = style.getPropertyValue('--text-2').trim();
  context.clearRect(0, 0, side, side);
  const view = kept(tile.id).thumb;
  if (!view && !tile.empty) {
    // No picture yet: a file with a folded corner.
    const [x, y, w, h, fold] = [side * 0.25, side * 0.16, side * 0.5, side * 0.68, side * 0.16];
    context.beginPath();
    context.moveTo(x, y); context.lineTo(x + w - fold, y); context.lineTo(x + w, y + fold);
    context.lineTo(x + w, y + h); context.lineTo(x, y + h); context.closePath();
    context.moveTo(x + w - fold, y); context.lineTo(x + w - fold, y + fold); context.lineTo(x + w, y + fold);
    context.strokeStyle = muted;
    context.lineWidth = 3;
    context.stroke();
    return;
  }
  const objects = view ? view.objects : [];
  let box = view && view.bed;
  if (!box) {
    box = objects.length
      ? objects.map((object) => object.box).reduce((a, b) => [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])])
      : [0, 0, 1, 1];
  }
  const scale = (side * 0.84) / Math.max(box[2] - box[0], box[3] - box[1], 1e-6);
  const at = (x, y) => [side / 2 + (x - (box[0] + box[2]) / 2) * scale, side / 2 - (y - (box[1] + box[3]) / 2) * scale];
  if ((view && view.bed) || !objects.length) {
    const [x0, y1] = at(box[0], box[1]);
    const [x1, y0] = at(box[2], box[3]);
    const edge = bedOutline(box, view && view.shape, at);
    context.fillStyle = 'rgba(128, 128, 128, 0.16)';
    context.strokeStyle = muted;
    context.lineWidth = 2;
    context.fill(edge);
    context.save();
    context.clip(edge);
    context.beginPath();
    for (const third of [1 / 3, 2 / 3]) {
      context.moveTo(x0 + (x1 - x0) * third, y0); context.lineTo(x0 + (x1 - x0) * third, y1);
      context.moveTo(x0, y0 + (y1 - y0) * third); context.lineTo(x1, y0 + (y1 - y0) * third);
    }
    context.globalAlpha = 0.4;
    context.stroke();
    context.restore();
    context.stroke(edge);
  }
  context.fillStyle = drawn;
  context.strokeStyle = drawn;
  context.lineWidth = 2;
  context.lineJoin = 'round';
  for (const { outline } of objects) {
    context.beginPath();
    for (let i = 0; i < outline.length; i += 2) {
      const [x, y] = at(outline[i], outline[i + 1]);
      if (i) context.lineTo(x, y); else context.moveTo(x, y);
    }
    context.closePath();
    context.globalAlpha = 0.55;
    context.fill();
    context.globalAlpha = 1;
    context.stroke();
  }
}

// The picture of a project's tile, fetched when its plate or printer changed.
async function refreshThumbs() {
  for (const tile of state.listing.projects) {
    const mine = kept(tile.id);
    const key = `${tile.plate}|${tile.empty}|${tile.revision}|${tile.id === activeId() && state.settled && state.settled.printer ? state.settled.printer.name : mine.thumbPrinter || ''}`;
    if (mine.thumbKey === key || mine.thumbBusy) continue;
    mine.thumbBusy = true;
    try {
      mine.thumb = await call('plate_view', { project: tile.id });
      mine.thumbKey = key;
      mine.thumbPrinter = key.split('|')[3];
    } catch {
      mine.thumbKey = key;
    }
    mine.thumbBusy = false;
  }
  renderStrip();
}

async function applyListing(listing) {
  const before = state.listing.active;
  state.listing = listing;
  // What was kept for a project that is closed goes with it.
  for (const id of [...state.kept.keys()]) {
    if (!listing.projects.some((project) => project.id === id)) state.kept.delete(id);
  }
  renderStrip();
  if (listing.active !== before || !state.project || state.project.id !== listing.active) await showProject();
  refreshThumbs();
}

async function refreshStrip() {
  await applyListing(await call('projects'));
}

// At the most projects a window keeps, another is opened only once one is
// closed: asks which. False when none was.
async function makeRoom(listing) {
  const names = listing.projects.map((project) => project.name + (project.dirty ? ' *' : ''));
  const picked = await confirmBox(
    t('Too many open projects'),
    `${listing.max_open} projects are open, the most this window keeps. Close one to open another:`,
    t('OK'), t('Cancel'), names,
  );
  if (picked === null) return false;
  return closeProject(listing.projects[picked].id);
}

async function newProject() {
  let listing = await call('project_new');
  if (listing.full) {
    if (!(await makeRoom(listing))) return;
    listing = await call('project_new');
    if (listing.full) return;
  }
  if (!onPlater()) state.tab = 'prepare';
  state.project = null;
  await applyListing(listing);
}

async function openProject(path = null) {
  const file = path || await pick('model', remembered.get('model') || '');
  if (!file) return;
  const how = await window.StepFiles.options(file);
  if (!how) return;
  const opening = { path: file, ...how, questions: true };
  let listing = await call('project_open', opening);
  if (listing.full) {
    if (!(await makeRoom(listing))) return;
    listing = await call('project_open', opening);
    if (listing.full) return;
  }
  if (listing.bring) {
    const brought = await bringing(listing.bring);
    if (brought === null) return;
    listing = await call('project_open', { path: file, brought });
    if (listing.full) return;
  }
  remembered.set('model', file);
  say('');
  if (!listing.already) state.kept.delete(listing.id);
  // "Keep my printer when opening project files".
  if (!listing.already && !listing.preview_only) listing = { ...listing, ...await call('kept_printer', { project: listing.id }) };
  // A file opened is looked at: on Device, the window goes to it.
  if (!onPlater()) state.tab = 'prepare';
  state.project = null;
  await applyListing(listing);
  if (listing.preview_only) {
    say(t('Preview only mode:\nThe loaded file contains G-code only, cannot enter the Prepare page.'));
    return;
  }
  if (!listing.already) {
    if (listing.said) say(listing.said);
    await window.ColorPattern.check();
    await FileColours.check();
  }
}

async function selectProject(id) {
  // From Home to the tab the project was in.
  if (state.tab === 'home') {
    if (id === activeId() && state.project) { await selectTab(state.project.tab); return; }
    state.tab = 'prepare';
  }
  if (id === activeId()) return;
  await applyListing(await call('project_select', { id }));
}

async function cycleProject(step) {
  if (state.listing.projects.length < 2) return;
  await applyListing(await call('project_cycle', { step }));
}

// Closes a project, asking first about what would be lost and about a
// slice that is running. False when it stays open.
async function closeProject(id) {
  const args = { id };
  for (;;) {
    const answer = await call('project_close', args);
    if (answer.closed) {
      if (id === activeId()) state.project = null;
      await applyListing(answer);
      return true;
    }
    if (answer.ask === 'unsaved') {
      // "Save them before closing it?" (save.js).
      if (!(await saveBeforeClosing(id, answer.name))) return false;
      args.discard = true;
    } else {
      const sure = await confirmBox(t('Close project'), fmt(t('"%s" is slicing. Stop slicing and close it?'), answer.name), t('Yes'), t('No'));
      if (!sure) return false;
      args.stop = true;
    }
  }
}

async function closeOthers(id) {
  await selectProject(id);
  for (const other of state.listing.projects.filter((project) => project.id !== id)) {
    if (!(await closeProject(other.id))) break;
  }
}

$('project-new').addEventListener('click', () => attempt(newProject));
$('project-open').addEventListener('click', () => attempt(() => openProject()));
$('strip-fold').addEventListener('click', () => setStrip({ collapsed: !strip.collapsed }));

// A press on a tile selects it on release; dragged up or down, it moves.
const press = { id: null, y: 0, moving: false, drop: -1 };

function dropIndexAt(y) {
  const tiles = [...$('projects').querySelectorAll('.tile')];
  let index = tiles.length;
  for (const [at, tile] of tiles.entries()) {
    const box = tile.getBoundingClientRect();
    if (y < box.top + box.height / 2) { index = at; break; }
  }
  return index;
}

function showDrop() {
  for (const line of $('projects').querySelectorAll('.drop')) line.remove();
  if (!press.moving || press.drop < 0) return;
  const tiles = $('projects').querySelectorAll('.tile');
  const line = el('li', { className: 'drop' });
  if (press.drop >= tiles.length) $('projects').append(line); else tiles[press.drop].before(line);
}

$('projects').addEventListener('pointerdown', (event) => {
  const tile = event.target.closest('.tile');
  if (!tile || event.button !== 0 || event.target.closest('.close')) return;
  Object.assign(press, { id: Number(tile.dataset.id), y: event.clientY, moving: false, drop: -1 });
  $('projects').setPointerCapture(event.pointerId);
});
$('projects').addEventListener('pointermove', (event) => {
  if (press.id === null) return;
  if (!press.moving && Math.abs(event.clientY - press.y) > 6 && state.listing.projects.length > 1) press.moving = true;
  if (!press.moving) return;
  const drop = dropIndexAt(event.clientY);
  if (drop !== press.drop) { press.drop = drop; showDrop(); }
});
$('projects').addEventListener('pointerup', (event) => {
  if (press.id === null) return;
  const { id, moving, drop } = press;
  press.id = null;
  press.moving = false;
  showDrop();
  if ($('projects').hasPointerCapture(event.pointerId)) $('projects').releasePointerCapture(event.pointerId);
  if (!moving) {
    attempt(() => selectProject(id));
    return;
  }
  // The gap it was dropped in, as a place among the others.
  const from = state.listing.projects.findIndex((project) => project.id === id);
  let to = drop;
  if (from < 0 || to < 0) return;
  if (to > from) to -= 1;
  to = Math.max(0, Math.min(state.listing.projects.length - 1, to));
  if (to !== from) attempt(async () => applyListing(await call('project_move', { id, index: to })));
});
$('projects').addEventListener('pointercancel', () => { press.id = null; press.moving = false; showDrop(); });
$('projects').addEventListener('click', (event) => {
  const close = event.target.closest('.close');
  if (close) attempt(() => closeProject(Number(close.closest('.tile').dataset.id)));
});
// The middle button closes.
$('projects').addEventListener('auxclick', (event) => {
  const tile = event.target.closest('.tile');
  if (tile && event.button === 1) {
    event.preventDefault();
    attempt(() => closeProject(Number(tile.dataset.id)));
  }
});
$('strip').addEventListener('contextmenu', (event) => {
  event.preventDefault();
  const tile = event.target.closest('.tile');
  if (tile) {
    const id = Number(tile.dataset.id);
    showMenu(event.clientX, event.clientY, [
      [t('Save'), () => attempt(() => saveProject(id))],
      [t('Save as...'), () => attempt(() => saveProject(id, true))],
      null,
      [t('Close'), () => attempt(() => closeProject(id))],
      [t('Close others'), () => attempt(() => closeOthers(id)), { disabled: state.listing.projects.length < 2 }],
    ]);
    return;
  }
  showMenu(event.clientX, event.clientY, [
    [t('Show thumbnails'), () => setStrip({ text: false }), { checked: !strip.text }],
    [t('Show names only'), () => setStrip({ text: true }), { checked: strip.text }],
    null,
    [t('Default width'), () => setStrip({ width: 88 }), { disabled: strip.collapsed || strip.width === 88 }],
    [strip.collapsed ? t('Show the project strip') : t('Collapse the project strip'), () => setStrip({ collapsed: !strip.collapsed })],
  ]);
});

// The right edge is dragged to widen the strip.
const grip = { from: null, width: 0 };
$('strip-grip').addEventListener('pointerdown', (event) => {
  grip.from = event.clientX;
  grip.width = Math.max(strip.width, strip.text ? 120 : 88);
  $('strip-grip').setPointerCapture(event.pointerId);
  $('strip').classList.add('dragging');
});
$('strip-grip').addEventListener('pointermove', (event) => {
  if (grip.from === null) return;
  strip.width = Math.max(88, Math.min(200, Math.round(grip.width + event.clientX - grip.from)));
  showStripShape();
});
for (const end of ['pointerup', 'pointercancel']) {
  $('strip-grip').addEventListener(end, () => {
    if (grip.from === null) return;
    grip.from = null;
    $('strip').classList.remove('dragging');
    setStrip({});
  });
}

// ---- the sidebar's width ----

// The sidebar's right edge (`#side-grip`) is dragged, or given the keys
// and stepped, to widen or narrow it; double-click or Enter gives it its
// usual width back (the style's, which follows the window). The width is
// kept by the session (`layout_set`) with the other settings, so the
// window and a browser find it alike; i18n.js put it on the page before
// it was first shown. The limits are the session's (src/api/layout.rs):
// never narrower than `sidebar_min`, never wider than `sidebar_max`, and
// never leaving the stage less than `stage_min`.
const sideWidth = { width: null, min: 300, max: 640, stage: 420 };
{
  const kept = I18n.layout;
  if (kept) {
    sideWidth.width = kept.sidebar_width;
    sideWidth.min = kept.sidebar_min;
    sideWidth.max = kept.sidebar_max;
    sideWidth.stage = kept.stage_min;
  }
}

// The sidebar put away and brought back: Shift+Tab, or the button that
// stands at the stage's edge while it is away. Kept while the app runs.
const SIDE_KEY = 'edge.side-off';
function showSide(on) {
  $('plater').classList.toggle('side-off', !on);
  $('side-back').hidden = on;
  try {
    if (on) sessionStorage.removeItem(SIDE_KEY); else sessionStorage.setItem(SIDE_KEY, '1');
  } catch { /* kept by the page alone */ }
}
$('side-back').addEventListener('click', () => showSide(true));
try { if (sessionStorage.getItem(SIDE_KEY)) showSide(false); } catch { /* shown */ }

// The least and the most the sidebar can be now, in this window.
function sideLimits() {
  const { left, right } = SideColumns.shown.widths;
  const room = $('plater').clientWidth - sideWidth.stage - left - right;
  return [sideWidth.min, Math.max(sideWidth.min, Math.min(sideWidth.max, room))];
}

// Puts a width on the page (null: the usual one).
function showSideWidth(width) {
  const plater = $('plater');
  plater.classList.toggle('side-sized', width !== null);
  if (width !== null) plater.style.setProperty('--side-width', `${width}px`);
  else plater.style.removeProperty('--side-width');
}

// A width to keep: within the limits as they are now, said to the session.
function keepSideWidth(width) {
  const [least, most] = sideLimits();
  const kept = width === null ? null : Math.round(Math.max(least, Math.min(most, width)));
  sideWidth.width = kept;
  showSideWidth(kept);
  return attempt(() => call('layout_set', { sidebar_width: kept }));
}

// An edge that is dragged, or stepped with the keys, to widen or narrow
// what it is the edge of: `at` its width now, `limits` the least and the
// most it can have, `show` to put a width on the page while it is dragged,
// `keep` to keep one (null: the usual one), `from` 1 where dragging to the
// right widens it and -1 where it narrows it.
function widthGrip(grip, { at, limits, show, keep, from }) {
  let drag = null;
  const within = (width) => {
    const [least, most] = limits();
    return Math.round(Math.max(least, Math.min(most, width)));
  };
  grip.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return;
    // Without this a drag that leaves the grip selects the page's text
    // (gl/controls.js has the same for the sliders).
    event.preventDefault();
    grip.setPointerCapture(event.pointerId);
    drag = { from: event.clientX, width: at(), to: null };
    document.body.classList.add('side-dragging');
  });
  grip.addEventListener('pointermove', (event) => {
    if (!drag) return;
    drag.to = within(drag.width + from * (event.clientX - drag.from));
    show(drag.to);
  });
  const end = () => {
    if (!drag) return;
    const { to } = drag;
    drag = null;
    document.body.classList.remove('side-dragging');
    // What was dragged to is what the page shows; that is what is kept.
    if (to !== null) keep(to);
  };
  for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) grip.addEventListener(name, end);
  grip.addEventListener('dblclick', () => keep(null));
  grip.addEventListener('keydown', (event) => {
    const [least, most] = limits();
    const step = from * (event.shiftKey ? 64 : 16);
    let to;
    if (event.key === 'ArrowLeft') to = at() - step;
    else if (event.key === 'ArrowRight') to = at() + step;
    else if (event.key === 'Home') to = least;
    else if (event.key === 'End') to = most;
    else if (event.key === 'Enter') to = null;
    else return;
    event.preventDefault();
    keep(to === null ? null : within(to));
  });
  // The limits move with the window; what the grip says follows.
  const say = () => {
    const [least, most] = limits();
    const now = Math.round(at());
    grip.setAttribute('aria-valuemin', String(least));
    grip.setAttribute('aria-valuemax', String(most));
    grip.setAttribute('aria-valuenow', String(Math.max(least, Math.min(most, now))));
    grip.setAttribute('aria-valuetext', `${now} px`);
  };
  const sizes = new ResizeObserver(say);
  sizes.observe($('plater'));
  sizes.observe(grip.parentElement);
  say();
}
widthGrip($('side-grip'), {
  at: () => Math.round($('side').getBoundingClientRect().width),
  limits: sideLimits,
  show: showSideWidth,
  keep: keepSideWidth,
  from: 1,
});

// ---- the stage: what Prepare and Preview show ----

const canvas = $('view');
const context = canvas.getContext('2d');

// By feature, the reference's own colours (libvgcode `DEFAULT_EXTRUSION_ROLES_COLORS`).
const featureColours = {
  'Inner wall': '#ffe64d',
  'Outer wall': '#ff7d38',
  'Overhang wall': '#1f1fff',
  'Sparse infill': '#b03029',
  'Internal solid infill': '#9654cc',
  'Top surface': '#f04040',
  'Ironing': '#ff8c69',
  'Bridge': '#4d80ba',
  'Gap infill': '#ffffff',
  'Skirt': '#00876e',
  'Support': '#00ff00',
  'Support interface': '#008000',
  'Prime tower': '#b3e3ab',
  'Bottom surface': '#665cc7',
  'Internal Bridge': '#4d80ba',
  'Brim': '#003b6e',
  'Wall over support': '#7de6db',
  'Bottom surface over support': '#29c2b8',
};
const spareColours = ['#ff7d38', '#4da3ff', '#3ddc5a', '#ffe64d', '#e06fd0', '#8fc4e8', '#f04a4a', '#b9e3a8'];

// The views the engine has what it takes to colour, by the reference's names.
const viewTypes = {
  'Line Type': { title: 'Line Type' },
  'Filament': { title: 'Filament' },
  'Layer Height': { title: 'Layer height (mm)', range: (summary) => summary.heights },
  'Line Width': { title: 'Line width (mm)', range: (summary) => summary.widths },
};

function rangeColour(value, range) {
  // From least to most, of the colour set.
  const rangeColours = window.EdgeGL.colours().ranges;
  if (!range || range[1] - range[0] < 1e-9) return `rgb(${rangeColours[0].join(',')})`;
  const t = Math.max(0, Math.min(1, (value - range[0]) / (range[1] - range[0]))) * (rangeColours.length - 1);
  const low = Math.min(Math.floor(t), rangeColours.length - 2);
  const mix = rangeColours[low].map((part, at) => Math.round(part + (rangeColours[low + 1][at] - part) * (t - low)));
  return `rgb(${mix.join(',')})`;
}

// A colour as drawn on the dark stage: one too dark to see there is
// lifted towards grey, enough to show and still read as dark.
function onDark(colour) {
  if (brightness(colour) >= 0.3) return colour;
  const parts = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
  const lifted = parts.map((part) => Math.round(part + (150 - part) * 0.6));
  return `#${lifted.map((part) => part.toString(16).padStart(2, '0')).join('')}`;
}

// The colour each filament is set to, where the filaments in use are
// set to colours that can be told apart; else one from a fixed list.
function filamentColour(summary, filament) {
  const given = (number) => {
    const colour = (summary.colours || [])[number - 1] || '';
    return /^#[0-9a-f]{6}/i.test(colour) ? colour.slice(0, 7).toLowerCase() : null;
  };
  const used = summary.filaments.map(given);
  const distinct = used.every(Boolean) && new Set(used).size === used.length;
  return distinct ? given(filament) : spareColours[(filament - 1) % spareColours.length];
}

const number = (value, digits = 1) => value.toLocaleString(undefined, { maximumFractionDigits: digits, minimumFractionDigits: digits });

function duration(minutes) {
  const whole = Math.round(minutes);
  return whole >= 60 ? `${Math.floor(whole / 60)}h ${whole % 60}m` : `${whole}m`;
}

let staging = 0;

// Shows the plate of the project in the tab it is on. `entering` Preview,
// a plate that is not sliced is sliced.
async function showStage({ entering = false } = {}) {
  const turn = ++staging;
  const project = state.project;
  if (!project || !onPlater()) return;
  const mine = here();
  const preview = state.tab === 'preview';
  showPlates();
  showButtons();
  showProgress();
  canvas.setAttribute('aria-label', preview ? 'Layer preview' : 'The plate');

  // Prepare: the bed and what stands on it. Preview shows it too until
  // there are layers to show.
  const view = await plateView();
  if (turn !== staging) return;
  mine.plate = view;

  let summary = null;
  if (preview && project.sliced) {
    summary = await summaryOf(plateKey());
    if (turn !== staging) return;
  }
  mine.summary = summary;
  for (const id of ['legend', 'vslider']) $(id).hidden = !summary;
  if (!summary) $('notes').hidden = true;
  if (summary) {
    showLegend();
    showNotes(summary);
    attempt(loadCodes);
    showButtons();
    const last = summary.layers - 1;
    // In 3D every layer is shown, up to the one the slider is on.
    if (!stage3d.active) await showLayer(Math.min(mine.layerAt[plateKey()] ?? 0, last), turn);
  } else {
    mine.shown = null;
  }
  if (turn !== staging) return;
  $('empty').textContent = emptyText(project, preview);
  // Another printer's bed is another size: Prepare is fitted to it anew.
  const bed = JSON.stringify(view.bed);
  if (mine.fittedBed !== bed) {
    mine.fittedBed = bed;
    mine.camera.prepare = null;
  }
  // Preview is fitted to the part once there are layers of it to show.
  if (preview) {
    const layers = summary ? String(plateKey()) : null;
    if (layers !== mine.fittedLayers) mine.camera.preview = null;
    mine.fittedLayers = layers;
  }
  if (!stage3d.active && !mine.camera[state.tab]) fit(preview && summary ? 'part' : 'bed');
  draw();

  if (preview && entering && !project.sliced && !slicingNow() && !project.failed
      && sliceable(project).includes(plateKey()) && !heldBack(plateKey())) {
    await slice(false);
  }
}

function emptyText(project, preview) {
  if (!preview) return '';
  if (project.sliced || slicingNow()) return '';
  if (project.failed) return project.failed;
  if (!sliceable(project).includes(plateKey())) return 'There is nothing to print on this plate.';
  return '';
}

async function plateView() {
  const project = state.project;
  const mine = here();
  const printer = state.settled && state.settled.printer ? state.settled.printer.name : '';
  const key = `${plateKey()}|${project.empty}|${project.edit.revision}|${printer}`;
  if (!mine.plateViews.has(key)) {
    try {
      mine.plateViews.set(key, await call('plate_view', { project: project.id }));
    } catch (error) {
      say(error.message, true);
      return { bed: null, objects: [] };
    }
  }
  return mine.plateViews.get(key);
}

// What a plate's slice came to, fetched once for each slice.
async function summaryOf(plate) {
  const id = activeId();
  const mine = kept(id);
  const run = state.project.status.run;
  const known = mine.summaries.get(plate);
  if (known && known.run === run) return known.summary;
  try {
    const summary = await call('summary', { project: id, plate: plate || undefined });
    mine.summaries.set(plate, { run, summary });
    return summary;
  } catch (error) {
    say(error.message, true);
    return null;
  }
}

function showNotes(summary) {
  const gcode = summary.gcode;
  const failed = 'error' in gcode;
  $('gcode-error').hidden = !failed;
  $('gcode-error').textContent = failed ? gcode.error : '';
  const items = (texts) => texts.map((text) => el('li', { textContent: text }));
  // What is wrong with this print, what was settled for the person, and
  // what the profile asks for that the engine does not do yet: three
  // different things, kept apart.
  $('problems').replaceChildren(...items(summary.problems));
  $('remarks').replaceChildren(...items(summary.remarks));
  const gaps = summary.gaps.length;
  $('gaps').hidden = gaps === 0;
  $('gaps').querySelector('summary').textContent = `${gaps} setting${gaps === 1 ? '' : 's'} this engine does not follow yet`;
  $('gaps').querySelector('ul').replaceChildren(...items(summary.gaps));
  tidyNotes();
}

// The notes are there while there is one to read, until they are closed:
// closed, they stay away until the next slice or export has something to
// say. What weighs most is the line shown, its first sentence.
function tidyNotes() {
  const mine = here();
  const texts = (id) => [...$(id).children].map((item) => item.textContent);
  const exported = $('exported');
  const all = [
    ...($('gcode-error').hidden ? [] : [$('gcode-error').textContent]),
    ...(exported.textContent ? [exported.textContent] : []),
    ...texts('problems'), ...texts('remarks'),
    ...($('gaps').hidden ? [] : [$('gaps').querySelector('summary').textContent]),
  ];
  const first = all[0] || '';
  $('notes-line').textContent = (first.match(/^.*?(?:[.!?](?=\s)|[。！？])/s) || [first])[0];
  $('notes-more').textContent = all.length > 1 ? `+${all.length - 1}` : '';
  const notes = $('notes');
  const failed = !$('gcode-error').hidden || (exported.textContent !== '' && exported.className === 'error');
  notes.classList.toggle('failed', failed);
  notes.classList.toggle('problem', !failed && $('problems').children.length > 0);
  const said = exported.textContent;
  const closed = mine.notesClosed && mine.notesClosed.summary === mine.summary && mine.notesClosed.said === said;
  notes.hidden = !(all.length && mine.summary && state.tab === 'preview') || Boolean(closed);
}
$('notes-close').addEventListener('click', () => {
  const mine = here();
  mine.notesClosed = { summary: mine.summary, said: $('exported').textContent };
  tidyNotes();
});
new ResizeObserver(() => {
  $('stage').style.setProperty('--notes-height', `${$('notes').offsetHeight}px`);
  if (stage3d.active) stage3d.syncControls();
}).observe($('notes'));
new ResizeObserver(() => {
  const height = $('stage-notices').offsetHeight;
  $('stage').style.setProperty('--notices-height', height ? `calc(${height}px + var(--space-2))` : '0px');
}).observe($('stage-notices'));

// The legend: what the colours stand for, each to show or hide, and what
// the print comes to.
function showLegend() {
  const mine = here();
  const summary = mine.summary;
  // In 3D the legend's rows are the 3D view's own (gl/stage.js).
  const own = stage3d.active ? stage3d.legend(mine, summary, filamentColour) : null;
  const types = own ? own.types : Object.keys(viewTypes);
  if (mine.viewType === null && summary) mine.viewPicked = mine.viewType = Prefs.defaultViewType((summary.filaments || []).length, summary.view);
  // What was picked outlives a slice (GCodeViewer.cpp
  // `apply_default_view_type`): while the new print is still being read
  // there may be no such view, so it is shown again once there is.
  if (types.includes(mine.viewPicked)) mine.viewType = mine.viewPicked;
  else if (!types.includes(mine.viewType)) mine.viewType = 'Line Type';
  fill($('view-type'), types, mine.viewType, types.map((type) => t(type)));
  const rows = $('legend-rows');
  const head = (...names) => el('tr', {}, ...names.map((name) => el('th', { textContent: name })));
  const toggle = (key, name, colour) => {
    const off = mine.hidden.has(key);
    const eye = el('button', { type: 'button', className: 'eye', textContent: off ? '○' : '●', title: off ? t('Show') : t('Hide') });
    eye.setAttribute('aria-label', `${off ? t('Show') : t('Hide')} ${name}`);
    eye.setAttribute('aria-pressed', String(!off));
    const swatch = el('span', { className: 'swatch' });
    swatch.style.background = colour;
    const row = el('tr', { className: `row${off ? ' off' : ''}` }, el('td', {}, swatch, name), el('td', {}, eye));
    row.addEventListener('click', () => {
      if (mine.hidden.has(key)) mine.hidden.delete(key); else mine.hidden.add(key);
      showLegend();
      draw();
      noteView();
    });
    return row;
  };
  const type = viewTypes[mine.viewType];
  if (own) {
    rows.replaceChildren(...own.rows(() => { showLegend(); draw(); noteView(); }));
  } else if (mine.viewType === 'Line Type') {
    rows.replaceChildren(head(t('Line Type'), t('Display')),
      ...summary.roles.map((role) => toggle(role, t(role), featureColours[role] || '#ffffff')));
  } else if (mine.viewType === 'Filament') {
    rows.replaceChildren(head(t('Filament'), t('Display')),
      ...summary.filaments.map((filament, at) => toggle(`f${filament}`, fmt(t('Filament %d'), summary.filament_numbers[at]), filamentColour(summary, filament))));
  } else {
    // From most to least, as the reference lists a range.
    const range = type.range(summary) || [0, 0];
    const steps = range[1] - range[0] < 1e-9 ? 1 : 6;
    rows.replaceChildren(head(t(type.title)), ...Array.from({ length: steps }, (_, index) => {
      const value = steps === 1 ? range[0] : range[1] - ((range[1] - range[0]) * index) / (steps - 1);
      const swatch = el('span', { className: 'swatch' });
      swatch.style.background = rangeColour(value, range);
      return el('tr', {}, el('td', {}, swatch, number(value, 2)));
    }));
  }

  const gcode = summary.gcode;
  const figures = [];
  if (!('error' in gcode)) {
    // In m and g, or with Preferences' "Units" Imperial in in and oz.
    figures.push([`${t('Total Filament')}:`, Prefs.filamentText(gcode.filament_m, gcode.grams, number)]);
    // What of that is not support, flushed or on the prime tower, where some is.
    const whole = (part) => gcode.costs.filaments.reduce((sum, one) => ({ m: sum.m + one[part].m, g: sum.g + one[part].g }), { m: 0, g: 0 });
    const [model, total] = [whole('model'), whole('total')];
    if (total.m - model.m > 1e-6) figures.push([`${t('Model Filament')}:`, Prefs.filamentText(model.m, gcode.grams === null ? null : model.g, number)]);
    if (gcode.tool_changes > 0) figures.push([`${t('Filament change times')}:`, String(gcode.tool_changes)]);
    figures.push([`${t('Total time')}:`, duration(gcode.minutes)]);
    const how = { klipper: 'Planned as Klipper plans it; heating is not counted.', acceleration: 'With acceleration; heating is not counted.' };
    $('timed').textContent = how[gcode.timed] || 'At the speeds set, before acceleration.';
  } else {
    $('timed').textContent = '';
  }
  // The cost, with the two views the reference has it in.
  const costs = !('error' in gcode) && ['Line Type', 'Filament'].includes(mine.viewType) ? Costs.section(gcode.costs, t('Cost'), 'plate', showLegend) : [];
  $('figures').replaceChildren(...figures.flatMap(([name, value]) => [el('dt', { textContent: name }), el('dd', { textContent: value })]), ...costs);
}

$('view-type').addEventListener('change', () => {
  const mine = here();
  mine.viewPicked = mine.viewType = $('view-type').value;
  Prefs.viewTypePicked(mine.viewType);
  showLegend();
  draw();
  noteView();
});
$('legend-fold').addEventListener('click', () => {
  const folded = $('legend').classList.toggle('folded');
  $('legend-fold').setAttribute('aria-expanded', String(!folded));
});

async function showLayer(index, turn = staging) {
  const mine = here();
  const summary = mine.summary;
  if (!summary) return;
  if (stage3d.active) { stage3d.setLayer(index); return; }
  const project = state.project;
  const plate = plateKey();
  index = Math.max(0, Math.min(summary.layers - 1, Math.round(index)));
  mine.layerAt[plate] = index;
  placeThumb(index, summary);
  const wanted = ++mine.wanted;
  const key = `${project.status.run}:${plate}:${index}`;
  let layer = mine.layers.get(key);
  if (!layer) {
    try {
      layer = await call('layer', { project: project.id, plate: plate || undefined, index });
    } catch (error) {
      say(error.message, true);
      return;
    }
    // Lines of one feature, width and filament are stroked together.
    const groups = new Map();
    let [minX, minY, maxX, maxY] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const stroke of layer.strokes) {
      const group = `${stroke.r}|${stroke.w}|${stroke.f}`;
      if (!groups.has(group)) groups.set(group, { role: stroke.r, width: stroke.w, filament: stroke.f, strokes: [] });
      groups.get(group).strokes.push(stroke);
      for (let i = 0; i < stroke.p.length; i += 2) {
        minX = Math.min(minX, stroke.p[i]); maxX = Math.max(maxX, stroke.p[i]);
        minY = Math.min(minY, stroke.p[i + 1]); maxY = Math.max(maxY, stroke.p[i + 1]);
      }
    }
    layer.groups = [...groups.values()];
    layer.box = layer.strokes.length ? [minX, minY, maxX, maxY] : null;
    if (mine.layers.size > 80) mine.layers.delete(mine.layers.keys().next().value);
    mine.layers.set(key, layer);
  }
  // A slower answer for a layer, or a project, since left is dropped.
  if (wanted !== mine.wanted || turn !== staging || project.id !== activeId()) return;
  mine.shown = layer;
  placeThumb(index, summary, layer);
  draw();
}

// The slider's thumb and the label beside it: the layer's number over its
// height, as the reference labels its own.
function placeThumb(index, summary, layer = null) {
  const part = summary.layers > 1 ? index / (summary.layers - 1) : 0;
  $('vthumb').style.bottom = `${100 * part}%`;
  $('vfill').style.height = `${100 * part}%`;
  const label = $('layer-label');
  label.style.bottom = `${100 * part}%`;
  label.textContent = `${index + 1}\n${layer ? layer.z.toFixed(2) : ''}`;
  const track = $('vtrack');
  track.setAttribute('aria-valuemin', '1');
  track.setAttribute('aria-valuemax', String(summary.layers));
  track.setAttribute('aria-valuenow', String(index + 1));
  if (layer) track.setAttribute('aria-valuetext', `Layer ${index + 1} of ${summary.layers}, top at ${layer.z} mm`);
}

function stepLayer(by) {
  const mine = here();
  if (!mine.summary) return;
  if (stage3d.active) { stage3d.stepLayer(by); return; }
  showLayer((mine.layerAt[plateKey()] ?? 0) + by);
  noteView();
}

const track = $('vtrack');
let sliding = false;
function slideTo(event) {
  const mine = here();
  if (!mine.summary) return;
  const box = track.getBoundingClientRect();
  const part = 1 - Math.max(0, Math.min(1, (event.clientY - box.top) / box.height));
  showLayer(part * (mine.summary.layers - 1));
  noteView();
}
track.addEventListener('pointerdown', (event) => {
  if (event.button !== 0) return;
  sliding = true;
  track.setPointerCapture(event.pointerId);
  slideTo(event);
});
track.addEventListener('pointermove', (event) => { if (sliding) slideTo(event); });
for (const end of ['pointerup', 'pointercancel']) track.addEventListener(end, () => { sliding = false; });
// The wheel moves a layer at a time; five with Shift or Ctrl held.
$('vslider').addEventListener('wheel', (event) => {
  event.preventDefault();
  stepLayer((event.deltaY < 0 ? 1 : -1) * (event.shiftKey || event.ctrlKey || event.metaKey ? 5 : 1));
}, { passive: false });
$('vslider').addEventListener('contextmenu', (event) => {
  event.preventDefault();
  showMenu(event.clientX, event.clientY, [[t('Jump to Layer'), () => attempt(jumpToLayer)]]);
});

// ---- what is set at layers ----

// The items set at the plate's layers from the layers slider (pauses,
// custom G-code, the printer's template, filament changes) and what it
// offers, asked for each slice shown; the 3D view draws them on the slider.
async function loadCodes() {
  const project = state.project;
  if (!project || !stage3d.active || project.preview_only) return;
  const codes = await call('layer_codes', { project: project.id, plate: project.plate ?? undefined });
  here().codes = codes;
  stage3d.setCodes(codes);
}

// What an item is called on the slider, its tooltip, and the words of
// the entry that deletes it (IMSlider.cpp `draw_custom_label_block`,
// `show_tooltip`, `render_edit_menu`).
function describeCode(item, codes) {
  const colour = item.kind === 'filament' ? codes.colours[item.extruder - 1] || null : null;
  switch (item.kind) {
    case 'pause': return { kind: 'pause', label: t('Pause'), title: `${t('Pause:')} "${codes.pause}"`, remove: t('Delete Pause') };
    case 'template': return { kind: 'template', label: t('Template'), title: `${t('Custom Template:')} "${codes.template}"`, remove: t('Delete Custom Template') };
    case 'custom': return { kind: 'custom', label: t('Custom'), title: `${t('Custom G-code:')} "${item.extra}"`, remove: t('Delete Custom G-code') };
    case 'filament': return { kind: 'filament', label: t('Color'), title: `${t('Change Filament')}\n${fmt(t('Filament %d'), item.extruder)}`, remove: t('Delete Filament Change'), colour };
    default: return { kind: 'other', label: item.kind === 'color' ? t('Color') : '', title: item.extra ? `${t('Custom G-code:')} "${item.extra}"` : '', remove: t('Delete') };
  }
}

// An edit of the items: the project is then unsaved and the plate's
// slice let go; the plate is sliced again at once to show it.
async function editCode(name, args) {
  const project = state.project;
  const answer = await call(name, { project: project.id, plate: project.plate ?? undefined, ...args });
  here().codes = answer;
  stage3d.setCodes(answer);
  if (answer.detail) state.project = answer.detail;
  await refreshStrip();
  await slice(false);
}

// "Add Custom G-code" and "Edit Custom G-code": the text, in a box of
// text, OK only with something in it.
async function customGcode(z, text) {
  const box = $('custom-gcode-text');
  box.value = text;
  const ok = $('custom-gcode-ok');
  const check = () => { ok.disabled = !box.value.length; };
  box.oninput = check;
  check();
  const promise = modal($('custom-gcode'));
  box.focus();
  if (!(await promise) || !box.value.length) return;
  await editCode('layer_code_set', { print_z: z, kind: 'custom', extra: box.value });
}

// The layers slider's menu, for the layer of the thumb taken up: what can
// be added there, or what can be done to the item that is there
// (IMSlider.cpp `render_add_menu`, `render_edit_menu`).
function layerMenu(x, y) {
  const at = stage3d.selectedLayer();
  const codes = here().codes;
  const jump = [t('Jump to Layer'), () => attempt(jumpToLayer)];
  const compare = [t('Compare slices (A/B)'), () => attempt(() => Compare.open())];
  if (!at || !codes) { showMenu(x, y, [jump, compare]); return; }
  const z = at.z;
  const filaments = (current) => codes.colours.map((colour, index) => [fmt(t('Filament %d'), index + 1),
    () => attempt(() => editCode('layer_code_set', { print_z: z, kind: 'filament', extruder: index + 1 })),
    { swatch: colour, title: t('Change filament at the beginning of this layer.'), checked: current === index + 1 }]);
  const tick = at.tick;
  if (tick) {
    const item = tick.item;
    const remove = [tick.remove, () => attempt(() => editCode('layer_code_delete', { print_z: item.print_z }))];
    const entries = {
      pause: [remove],
      template: codes.template ? [remove] : [],
      custom: [[t('Edit Custom G-code'), () => attempt(() => customGcode(z, item.extra))], remove],
      filament: codes.colours.length > 1
        ? [[t('Change Filament'), null, { items: filaments(item.extruder), disabled: !codes.change_filament }], remove]
        : [],
    }[item.kind] || [];
    // An item the reference's menu offers nothing for still has "Jump to Layer".
    showMenu(x, y, entries.length ? entries : [jump, compare]);
    return;
  }
  const off = codes.sequential;
  const entries = [
    [t('Add Pause'), () => attempt(() => editCode('layer_code_set', { print_z: z, kind: 'pause' })), { disabled: off, title: t('Insert a pause command at the beginning of this layer.') }],
    [t('Add Custom G-code'), () => attempt(() => customGcode(z, '')), { disabled: off, title: t('Insert custom G-code at the beginning of this layer.') }],
  ];
  if (codes.template) {
    entries.push([t('Add Custom Template'), () => attempt(() => editCode('layer_code_set', { print_z: z, kind: 'template' })), { disabled: off, title: t('Insert template custom G-code at the beginning of this layer.') }]);
  }
  entries.push(jump, compare);
  if (codes.colours.length > 1) entries.push([t('Change Filament'), null, { items: filaments(0).map(([label, action, more]) => [label, action, { swatch: more.swatch, title: more.title }]), disabled: !codes.change_filament }]);
  showMenu(x, y, entries);
}

async function jumpToLayer() {
  const mine = here();
  if (state.tab !== 'preview' || !mine.summary) return;
  // IMSlider.cpp l.1430: the words, then the range.
  const typed = await askText(`${t('Please enter the layer number')} (1 - ${mine.summary.layers}):`, String((mine.layerAt[plateKey()] ?? 0) + 1));
  const layer = Number(typed);
  if (typed === null || !Number.isFinite(layer)) return;
  await showLayer(layer - 1);
  noteView();
}

// The plates of the project, to pick from, with how each stands: sliced,
// slicing or failed. Two or more plates only.
function showPlates() {
  const project = state.project;
  const bar = $('plates');
  if (!project || project.plates.length < 2) {
    bar.hidden = true;
    return;
  }
  const status = project.status;
  const buttons = project.plates.map((plate) => {
    const holds = plate.filaments.length > 0;
    const slicing = status.state === 'slicing' && status.plate === plate.id;
    const how = plate.sliced ? 'sliced' : plate.failed ? 'failed' : slicing ? 'slicing' : 'unsliced';
    const button = el('button', { type: 'button', className: `${how}${plate.id === project.plate ? ' current' : ''}` },
      el('span', { className: 'number', textContent: String(plate.id) }));
    const said = { sliced: 'sliced', failed: `slicing failed: ${plate.failed}`, slicing: 'slicing', unsliced: holds ? 'not sliced' : 'empty' }[how];
    button.title = `Plate ${plate.id}${plate.name ? ` (${plate.name})` : ''}: ${said}${plate.locked ? '\nLocked' : ''}`;
    button.setAttribute('aria-pressed', String(plate.id === project.plate));
    const mark = { sliced: '✓', failed: '!', slicing: '…' }[how];
    if (mark) button.append(el('span', { className: 'mark', textContent: mark }));
    if (!holds) button.append(el('small', { textContent: 'empty' }));
    if (plate.locked) button.append(lockMark());
    button.addEventListener('click', () => attempt(() => selectPlate(plate.id)));
    // The plate's menu (plates.js): the right button, or the menu key.
    const tools = window.EdgeGL.plateTools;
    button.addEventListener('contextmenu', (event) => { event.preventDefault(); tools.menu(event.clientX, event.clientY, plate.id); });
    button.addEventListener('keydown', (event) => tools.keyMenu(event, button, plate.id));
    return button;
  });
  // All of them at once: slice what is not sliced; once all are, the totals.
  const holding = sliceable(project);
  const done = holding.filter((plate) => isSliced(project, plate)).length;
  const all = el('button', { type: 'button', className: 'all', disabled: status.state === 'slicing' && done < holding.length },
    el('span', { textContent: done < holding.length ? t('Slice all') : t('All Plates') }),
    el('small', { textContent: done < holding.length ? `${done}/${holding.length}` : t('Stats') }));
  all.addEventListener('click', () => attempt(() => (done < holding.length ? slice(true) : showStats())));
  bar.replaceChildren(all, ...buttons);
  bar.hidden = false;
}

// A small lock drawn on a plate that is locked: a mark, not a control.
function lockMark() {
  const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  node.setAttribute('viewBox', '0 0 16 16');
  node.setAttribute('class', 'lock-mark');
  node.setAttribute('aria-hidden', 'true');
  const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  line.setAttribute('d', 'M3.5,7.5h9v7h-9ZM5.5,7.5v-2.5a2.5,2.5,0,0,1,5,0v2.5');
  node.append(line);
  return node;
}

async function selectPlate(id) {
  if (id === state.project.plate) return;
  // The plate left is not shown as the one gone to while that is fetched.
  const mine = here();
  Object.assign(mine, { summary: null, shown: null, plate: null });
  mine.camera.preview = null;
  draw();
  await setProject({ plate: id }, { stage: false });
  await showStage({ entering: true });
}

async function showStats() {
  const project = state.project;
  const rows = [];
  const costs = [];
  let [metres, grams, minutes, weighed] = [0, 0, 0, true];
  for (const plate of sliceable(project)) {
    const summary = await summaryOf(plate);
    if (!summary || 'error' in summary.gcode) continue;
    const gcode = summary.gcode;
    metres += gcode.filament_m;
    minutes += gcode.minutes;
    costs.push(gcode.costs);
    if (gcode.grams === null) weighed = false; else grams += gcode.grams;
    rows.push(el('tr', {}, el('td', { textContent: `${t('Plate')} ${plate}` }),
      el('td', { textContent: Prefs.filamentText(gcode.filament_m, null, number) }),
      el('td', { textContent: gcode.grams === null ? '' : Prefs.filamentText(0, gcode.grams, number).split('  ')[1] }),
      el('td', { textContent: duration(gcode.minutes) })));
  }
  const table = $('stats-table');
  table.replaceChildren(
    el('thead', {}, el('tr', {}, ...['', t('Filament'), '', t('Total time')].map((name) => el('th', { textContent: name })))),
    el('tbody', {}, ...rows),
    el('tfoot', {}, el('tr', {}, el('td', { textContent: t('Total') }),
      el('td', { textContent: Prefs.filamentText(metres, null, number) }),
      el('td', { textContent: weighed ? Prefs.filamentText(0, grams, number).split('  ')[1] : '' }),
      el('td', { textContent: duration(minutes) }))),
  );
  const total = Costs.sum(costs);
  const showCosts = () => {
    $('stats-costs').replaceChildren(
      // Each filament's use over the plates.
      ...total.filaments.flatMap((one) => [
        el('dt', { textContent: `${fmt(t('Filament %d'), one.filament)}:` }),
        el('dd', { textContent: Prefs.filamentText(one.total.m, weighed ? one.total.g : null, number) }),
      ]),
      ...Costs.section(total, t('Total cost'), 'all plates', showCosts),
    );
  };
  showCosts();
  await modal($('stats'));
}

// ---- drawing ----

// The stage in 3D (gl/): Prepare's scene and Preview's print. Where the
// browser has no WebGL2 it stays off, and the view from above below is
// what the stage shows.
const stage3d = window.EdgeGL.stage;
stage3d.init({
  canvas: $('view3d'),
  stage: $('stage'),
  note: $('gl-note'),
  call,
  bytes: sendBytes,
  menu: showMenu,
  say,
  remembered,
  open: () => state.listing.projects.map((project) => project.id),
  plate: (id) => attempt(() => selectPlate(id)),
  jump: () => attempt(jumpToLayer),
  layerMenu: (x, y) => layerMenu(x, y),
  describeCode: (item, codes) => describeCode(item, codes),
  deleteCode: (item) => attempt(() => editCode('layer_code_delete', { print_z: item.print_z })),
  legend: () => { if (state.tab === 'preview' && state.project && here().summary) showLegend(); },
  noted: () => noteView(),
  filamentColour: (summary, filament) => filamentColour(summary, filament),
});

// What is set over the printer that its nozzles, or its bed as drawn, go by.
const printerOver = (choices) => Object.entries(choices.printer_over || {}).filter(([name]) => /^(extruders_count|single_extruder_multi_material|nozzle_diameter|bed_exclude_area)(#|$)/.test(name));
// What the sidebar lists of a project: it is shown anew when this changes.
const sidebarOf = (shown) => (shown ? JSON.stringify([shown.empty, shown.filament_count, shown.used, shown.colours, shown.placed, shown.choices.filaments, shown.choices.machine, shown.choices.nozzle_processes, shown.choices.nozzle_set, printerOver(shown.choices)]) : '');

// The tools that change what stands on the plates (scene-edit.js) and
// the object list (objects.js). An edit answers with the project as it
// then is, which `editApplied` puts on the rest of the page.
function editApplied(project) {
  if (project.id !== activeId()) {
    // A bake done after another project was gone to.
    const other = kept(project.id);
    other.plateViews.clear();
    Object.assign(other, { summary: null, shown: null });
    return;
  }
  const before = state.project;
  state.project = project;
  const mine = here();
  // What was fetched for the model as it was is of no use any more.
  mine.plateViews.clear();
  Object.assign(mine, { summary: null, shown: null });
  showPlates();
  showButtons();
  refreshHeld();
  $('empty').textContent = emptyText(project, state.tab === 'preview');
  // More or fewer filaments, or a project that is no longer empty: the
  // sidebar lists them.
  if (sidebarOf(before) !== sidebarOf(project)) {
    attempt(showSidebar);
    // The object list's lists of filaments, drawn before the project came.
    if (window.EdgeGL.objects) window.EdgeGL.objects.render();
  }
  // In Preview the plate is shown as it now is: not sliced.
  if (state.tab === 'preview') attempt(() => showStage());
  attempt(refreshStrip);
}
window.EdgeGL.editor.init({
  stage: stage3d,
  stageNode: $('stage'),
  call,
  say,
  pick,
  menu: showMenu,
  el,
  listbox,
  remembered,
  project: () => state.project,
  tab: () => state.tab,
  settled: () => state.settled,
  held: heldBack,
  warned: warnedOf,
  heldForPlace,
  applied: editApplied,
  plate: (id) => attempt(() => selectPlate(id)),
});
// A plate's menu, name, lock and own settings, and its tools beside it in
// the scene (plates.js).
window.EdgeGL.plateTools.init({
  stage: stage3d,
  stageNode: $('stage'),
  el,
  listbox,
  menu: showMenu,
  project: () => state.project,
  settled: () => state.settled,
  plate: (id) => attempt(() => selectPlate(id)),
  call,
  say,
});
window.EdgeGL.objectList.init({
  el,
  listbox,
  say,
  // What is selected is what "Objects" shows the settings of (objsettings.js).
  selected: () => window.ObjectSettings.selected(),
  project: () => state.project,
  plate: (id) => attempt(() => selectPlate(id)),
});

// Where the tab's view of the plate is; until it has been fitted, a
// stand-in that is not kept.
function camera() {
  return here().camera[state.tab] || { scale: 2, x: 40, y: 400 };
}

// The view to move: fitted first if it never was.
function ownCamera() {
  const mine = here();
  if (!mine.camera[state.tab]) fit('bed');
  if (!mine.camera[state.tab]) mine.camera[state.tab] = { scale: 2, x: 40, y: 400 };
  mine.camera[state.tab].fitted = null;
  return mine.camera[state.tab];
}

function fit(what) {
  if (stage3d.active) { stage3d.fit(what); return; }
  const mine = here();
  const preview = state.tab === 'preview';
  const bed = (mine.summary && preview && mine.summary.bed) || (mine.plate && mine.plate.bed);
  let part = null;
  if (preview && mine.shown && mine.shown.box) part = mine.shown.box;
  else if (mine.plate && mine.plate.objects.length) {
    part = mine.plate.objects.map((object) => object.box)
      .reduce((a, b) => [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]);
  }
  const box = what === 'bed' ? bed || part : part || bed;
  if (!box) return;
  const { width, height } = canvas.getBoundingClientRect();
  if (!width || !height) return;
  const margin = box === bed ? 1.1 : 1.5;
  const [w, h] = [Math.max(box[2] - box[0], 1) * margin, Math.max(box[3] - box[1], 1) * margin];
  // Room is left at the side of the layer slider for it, and for the
  // legend where the stage is wide enough to spare it.
  const slider = $('stage').dataset.slider;
  let aside = 0;
  if (preview && mine.summary) {
    const band = { under: 0, left: 130 }[slider] ?? 64;
    aside = band;
    const legend = $('legend').offsetWidth;
    if (what !== 'bed' && legend && width - legend > 520) aside = legend + band + 32;
  }
  const usable = Math.max(width - aside, 50);
  const scale = Math.min(usable / w, height / h);
  mine.camera[state.tab] = {
    scale,
    x: (slider === 'left' ? aside : 0) + usable / 2 - scale * (box[0] + box[2]) / 2,
    y: height / 2 + scale * (box[1] + box[3]) / 2,
    // Fitted, and not moved since: it is fitted again when the stage changes size.
    fitted: what,
  };
  draw();
}

// A bed's outline seen from above: its corners where it is no box, a round
// one among them.
function bedOutline([x0, y0, x1, y1], shape, at = (x, y) => [x, y]) {
  const outline = new Path2D();
  for (const [x, y] of shape || [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]) outline.lineTo(...at(x, y));
  outline.closePath();
  return outline;
}

function drawBed(bed, shape, hair, scale) {
  const edge = bedOutline(bed, shape);
  context.fillStyle = '#1b1f26';
  context.fill(edge);
  context.save();
  context.clip(edge);
  for (const [step, colour] of [[10, '#232831'], [50, '#2d333e']]) {
    if (step * scale < 6) continue;
    context.beginPath();
    for (let x = Math.ceil(bed[0] / step) * step; x <= bed[2]; x += step) { context.moveTo(x, bed[1]); context.lineTo(x, bed[3]); }
    for (let y = Math.ceil(bed[1] / step) * step; y <= bed[3]; y += step) { context.moveTo(bed[0], y); context.lineTo(bed[2], y); }
    context.strokeStyle = colour;
    context.lineWidth = hair;
    context.stroke();
  }
  context.restore();
  context.strokeStyle = '#4a5261';
  context.lineWidth = hair;
  context.stroke(edge);
}

function draw() {
  if (stage3d.active) {
    // The stage in 3D shows the same things from what it is told here.
    const project = state.project;
    stage3d.update({ project, settled: state.settled, tab: state.tab, kept: project ? here() : null, summary: project && state.tab === 'preview' ? here().summary : null });
    return;
  }
  const { width, height } = canvas.getBoundingClientRect();
  const ratio = window.devicePixelRatio || 1;
  if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
  }
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  context.clearRect(0, 0, width, height);
  if (!state.project || !onPlater()) return;
  const mine = here();
  const preview = state.tab === 'preview';
  const summary = preview ? mine.summary : null;
  const view = camera();
  // Millimetres, with +y up as on the bed.
  context.save();
  context.translate(view.x, view.y);
  context.scale(view.scale, -view.scale);
  const hair = 1 / view.scale;
  const bed = (summary && summary.bed) || (mine.plate && mine.plate.bed);
  // The plate's own shape, where the slice is of the same bed.
  const shape = mine.plate && String(mine.plate.bed) === String(bed) ? mine.plate.shape : null;
  if (bed) drawBed(bed, shape, hair, view.scale);

  const layer = summary ? mine.shown : null;
  if (layer) {
    context.lineCap = 'round';
    context.lineJoin = 'round';
    const type = mine.viewType;
    const range = viewTypes[type].range ? viewTypes[type].range(summary) : null;
    for (const group of layer.groups) {
      let colour;
      if (type === 'Filament') {
        if (mine.hidden.has(`f${group.filament}`)) continue;
        colour = onDark(filamentColour(summary, group.filament));
      } else if (type === 'Line Type') {
        if (mine.hidden.has(group.role)) continue;
        colour = onDark(featureColours[group.role] || '#ffffff');
      } else {
        colour = rangeColour(type === 'Line Width' ? group.width : layer.height, range);
      }
      context.beginPath();
      for (const { p, c } of group.strokes) {
        context.moveTo(p[0], p[1]);
        for (let i = 2; i < p.length; i += 2) context.lineTo(p[i], p[i + 1]);
        if (c) context.closePath();
      }
      context.strokeStyle = colour;
      // Never thinner than a pixel, so a zoomed-out bed still shows its part.
      context.lineWidth = Math.max(group.width * 0.92, hair);
      context.stroke();
    }
    context.restore();
    return;
  }

  // Not sliced, or Prepare: each object's outline from above.
  const objects = mine.plate ? mine.plate.objects : [];
  const accent = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim();
  context.lineJoin = 'round';
  for (const { outline } of objects) {
    context.beginPath();
    for (let i = 0; i < outline.length; i += 2) {
      if (i) context.lineTo(outline[i], outline[i + 1]); else context.moveTo(outline[i], outline[i + 1]);
    }
    context.closePath();
    context.globalAlpha = preview ? 0.12 : 0.3;
    context.fillStyle = accent;
    context.fill();
    context.globalAlpha = preview ? 0.5 : 1;
    context.strokeStyle = accent;
    context.lineWidth = 1.5 * hair;
    context.stroke();
    context.globalAlpha = 1;
  }
  context.restore();
  // Names, upright, where there is room for them.
  context.font = '12px system-ui, -apple-system, "Segoe UI", sans-serif';
  context.textAlign = 'center';
  context.textBaseline = 'middle';
  context.fillStyle = '#e6e8ec';
  for (const { name, box, height: tall } of objects) {
    const wide = (box[2] - box[0]) * view.scale;
    const label = name || '';
    const [x, y] = [view.x + view.scale * (box[0] + box[2]) / 2, view.y - view.scale * (box[1] + box[3]) / 2];
    if (label && context.measureText(label).width < wide - 8) context.fillText(label, x, y - 8);
    const size = `${number(box[2] - box[0])} × ${number(box[3] - box[1])} × ${number(tall)} mm`;
    if (!preview && context.measureText(size).width < wide - 8) {
      context.globalAlpha = 0.7;
      context.fillText(size, x, label ? y + 8 : y);
      context.globalAlpha = 1;
    }
  }
}

// Wheel zooms about the pointer; dragging moves the view.
canvas.addEventListener('wheel', (event) => {
  event.preventDefault();
  const rect = canvas.getBoundingClientRect();
  const [px, py] = [event.clientX - rect.left, event.clientY - rect.top];
  const view = ownCamera();
  const factor = Math.exp(-event.deltaY * 0.0015);
  const scale = Math.max(0.2, Math.min(400, view.scale * factor));
  view.x = px - (px - view.x) * (scale / view.scale);
  view.y = py - (py - view.y) * (scale / view.scale);
  view.scale = scale;
  draw();
}, { passive: false });

let drag = null;
canvas.addEventListener('pointerdown', (event) => {
  canvas.focus({ preventScroll: true });
  drag = { x: event.clientX, y: event.clientY };
  canvas.setPointerCapture(event.pointerId);
  canvas.classList.add('dragging');
});
canvas.addEventListener('pointermove', (event) => {
  if (!drag) return;
  const view = ownCamera();
  view.x += event.clientX - drag.x;
  view.y += event.clientY - drag.y;
  drag = { x: event.clientX, y: event.clientY };
  draw();
});
for (const end of ['pointerup', 'pointercancel']) {
  canvas.addEventListener(end, () => {
    drag = null;
    canvas.classList.remove('dragging');
  });
}
// The G-code window stands by the legend, the view from above leaves room
// for both.
SideColumns.onSlider(() => {
  if (stage3d.active) stage3d.syncControls();
  else if (state.project && state.tab === 'preview') draw();
});
new ResizeObserver(() => {
  if (stage3d.active) return;
  const view = state.project && onPlater() ? here().camera[state.tab] : undefined;
  if (view === null) fit(state.tab === 'preview' && here().summary ? 'part' : 'bed');
  else if (view && view.fitted) fit(view.fitted);
  else draw();
}).observe(canvas);
for (const button of document.querySelectorAll('[data-fit]')) {
  button.addEventListener('click', () => fit(button.dataset.fit));
}

// ---- Device ----

// The printer of the project shown, as its preset or the project
// describes it; with a connection, its own page instead (hosts.js
// `showPrinterPage`).
function showDevice() {
  const printer = state.settled ? state.settled.printer : null;
  const facts = [];
  if (!printer) {
    $('device-name').textContent = t('No printer');
    $('device-source').textContent = 'No printer is chosen for the project shown. Choose one in Prepare.';
    $('device-facts').replaceChildren();
    $('device-connection').textContent = 'Please set up your printer connection to view the device.';
    $('device-offline').textContent = '';
    if (typeof showPrinterPage === 'function') showPrinterPage();
    return;
  }
  $('device-name').textContent = printer.name || printer.model || t('Printer');
  $('device-source').textContent = printer.source === 'preset'
    ? `The printer preset chosen for "${state.project.name}".`
    : `The printer "${state.project.name}" was saved with.`;
  const add = (name, value) => { if (value !== null && value !== undefined && value !== '') facts.push([name, String(value)]); };
  add(t('Vendor'), printer.vendor);
  add(t('Model'), printer.model);
  const nozzles = printer.nozzle_diameter || [];
  if (nozzles.length) add(nozzles.length > 1 ? t('Nozzles') : t('Nozzle'), nozzles.map((size) => `${size} mm`).join(', '));
  if (printer.bed) add(t('Bed'), `${number(printer.bed[2] - printer.bed[0], 0)} × ${number(printer.bed[3] - printer.bed[1], 0)} mm`);
  if (printer.height) add(t('Height'), `${number(printer.height, 0)} mm`);
  add(t('G-code flavor'), printer.gcode_flavor);
  add(t('Bed type'), t((printer.bed_types.choices.find((choice) => choice.value === printer.bed_types.in_force) || {}).label || printer.bed_types.in_force));
  // The host type by the reference's label ("Octo/Klipper"), not its key.
  const hostType = typeof hostsState !== 'undefined' && hostsState.info
    ? (hostsState.info.host_types.find((type) => type.value === printer.host_type) || {}).label
    : null;
  add(t('Host Type'), hostType || printer.host_type);
  add(t('Hostname, IP or URL'), printer.print_host);
  add(t('Device UI'), printer.print_host_webui);
  if (printer.print_host || printer.print_host_webui) add(t('API Key / Password'), printer.has_api_key ? 'set in the preset' : 'none');
  $('device-facts').replaceChildren(...facts.flatMap(([name, value]) => [el('dt', { textContent: name }), el('dd', { textContent: value })]));
  const address = printer.print_host_webui || printer.print_host;
  $('device-connection').textContent = address
    ? `The preset gives this printer's address as ${address}.`
    : 'Please set up your printer connection to view the device.';
  $('device-offline').textContent = address
    ? ''
    : 'Neither the preset nor a connection kept for it gives the printer\'s address: set it with "Connect to printer".';
  if (typeof showPrinterPage === 'function') showPrinterPage();
}

// ---- keeping up with what the session is doing ----

let timer = null;
function schedule(after) {
  clearTimeout(timer);
  timer = setTimeout(tick, after);
}

// The strip's marks for every project, shown or not, twice a second; the
// shown project's progress more often while it slices.
async function tick() {
  let busy = false;
  try {
    const seen = changes;
    const listing = await call('projects');
    busy = listing.projects.some((project) => project.slicing);
    memoryLow(listing.projects).catch((error) => say(error.message, true));
    if (seen !== changes) {
      schedule(150);
      return;
    }
    const id = listing.active;
    const mine = kept(id);
    const tile = listing.projects.find((project) => project.id === id);
    const was = mine.wasSlicing;
    mine.wasSlicing = Boolean(tile && tile.slicing);
    if (listing.active === state.listing.active) {
      state.listing = listing;
      renderStrip();
      refreshThumbs();
      if (state.project && (tile.slicing || was || slicingNow())) {
        const before = state.project.status.state;
        await refreshProject();
        showProgress();
        // A slice that ended while it was looked at: what came of it.
        if (state.project.id === id && before === 'slicing' && state.project.status.state !== 'slicing') {
          if (state.project.status.state === 'failed') say(state.project.status.error, true);
          await showStage();
          await refreshStrip();
        }
      }
    } else {
      await applyListing(listing);
    }
  } catch (error) {
    say(error.message, true);
  }
  // The menu bar follows (menu.js).
  if (typeof Menu !== 'undefined') Menu.refresh().catch(() => {});
  schedule(busy ? 150 : 500);
}

// ---- keys ----

// Whether a key without Ctrl or Command is for the list or the menu that
// has the keys: one that is open takes them all, a closed one those that
// open it. Such a key does nothing to the models or the preview.
const LIST_KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'Enter', ' ']);
function forList(event) {
  if (event.ctrlKey || event.metaKey || !(event.target instanceof Element)) return false;
  if (event.target.closest('[role="listbox"], [role="menu"], [role="menubar"]')) return true;
  const face = event.target.closest('[role="combobox"]');
  // One just closed by the key itself has said so (`defaultPrevented`).
  return Boolean(face) && (face.getAttribute('aria-expanded') === 'true' || event.defaultPrevented || LIST_KEYS.has(event.key));
}

document.addEventListener('keydown', (event) => {
  if (document.querySelector('dialog[open]')) return;
  if (event.key === 'Escape' && !$('menu').hidden) { hideMenu(); return; }
  if (forList(event)) return;
  const command = event.ctrlKey || event.metaKey;
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  const typing = event.target.matches('input, select, textarea');
  // The menu bar's keys (New, Open, Save, the next project on a Mac,
  // "Fit in all view" and the rest) are its table's, in menu.js. Round
  // the open projects, as the reference binds it.
  if (event.ctrlKey && !event.altKey && (key === 'PageDown' || key === 'PageUp')) {
    event.preventDefault();
    attempt(() => cycleProject(key === 'PageDown' ? 1 : -1));
    return;
  }
  // "Switch table page": Ctrl+Tab goes round the tabs, with Shift the
  // other way (Tabbook.hpp `OnNavigationKey`); on a Mac too, whose
  // Cmd+Tab goes round the applications.
  if (event.ctrlKey && !event.altKey && key === 'Tab') {
    event.preventDefault();
    const pages = ['home', 'prepare', 'preview', 'device', 'printers'];
    attempt(() => selectTab(pages[(pages.indexOf(state.tab) + (event.shiftKey ? pages.length - 1 : 1)) % pages.length]));
    return;
  }
  // Slice plate.
  if (command && !event.shiftKey && !event.altKey && key === 'r') {
    event.preventDefault();
    if (!$('slice').disabled && state.tab !== 'home') attempt(() => slice(false));
    return;
  }
  if (typing || command || event.altKey || !onPlater()) return;
  // Tab goes between Prepare and Preview while the plate has the keys
  // (it was clicked), as in the reference; anywhere else it moves on.
  if (key === 'Tab' && !event.shiftKey && (event.target === canvas || event.target === $('view3d'))) {
    event.preventDefault();
    attempt(() => selectTab(state.tab === 'prepare' ? 'preview' : 'prepare'));
    return;
  }
  // "Collapse/Expand the sidebar", as Tab.
  if (key === 'Tab' && event.shiftKey && (event.target === canvas || event.target === $('view3d'))) {
    event.preventDefault();
    showSide($('plater').classList.contains('side-off'));
    return;
  }
  if (state.tab !== 'preview' || !here().summary) return;
  if (key === 'ArrowUp' || key === 'ArrowDown') {
    event.preventDefault();
    stepLayer((key === 'ArrowUp' ? 1 : -1) * (event.shiftKey ? 5 : 1));
  } else if (event.shiftKey && key === 'g') {
    event.preventDefault();
    attempt(jumpToLayer);
  }
});
// Ctrl with an arrow moves five layers, as Shift does.
document.addEventListener('keydown', (event) => {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || document.querySelector('dialog[open]')) return;
  if (event.target.matches('input, select, textarea') || state.tab !== 'preview' || !here().summary) return;
  if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
    event.preventDefault();
    stepLayer(event.key === 'ArrowUp' ? 5 : -5);
  }
});

// ---- start ----

// "Reopen the open projects at the next start": those of the run before.
async function reopenProjects() {
  const answer = await call('session_reopen');
  if (answer.reopened.length) {
    if (state.tab === 'home') state.tab = 'prepare';
    await applyListing(answer);
    await showProject();
  }
  if (answer.failed.length) {
    say(answer.failed.map(({ name, error, copy }) => fmt(t('"%s" could not be reopened: %s. Its copy is kept: %s'), name, error, copy)).join('\n'), true);
  }
}

(async () => {
  showStripShape();
  initPrinters();
  SideColumns.init();
  PageRail.init();
  Home.init();
  try {
    await loadLibrary(await call('library'));
    // Preferences (prefs.js): the theme, the camera, the timers; and a
    // backup a run that did not end as it should left behind.
    await Prefs.load();
    const { model } = await call('startup');
    // "Default Page": Home, but a file the app was opened with is looked at.
    state.tab = model || Prefs.get('default_page') === '1' ? 'prepare' : 'home';
    await applyListing(await call('projects'));
    if (model) await openProject(model);
    await reopenProjects();
    // What was taken out of ZIP files long ago, once it is known what is open.
    call('zip_clear').catch(() => {});
    // With no printer added yet, the printer selection opens by itself.
    await firstRun();
    await Prefs.offerBackups();
  } catch (error) {
    say(error.message, true);
  }
  state.started = true;
  schedule(500);
})();
