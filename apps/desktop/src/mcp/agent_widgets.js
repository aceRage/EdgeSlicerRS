// What an agent's tools do with the page as a person would: read it as
// text, click, set and press keys, answer dialogs and menus, turn the 3D
// view. Everything happens inside the page: events are handed to its own
// handlers, no pointer moves and no key of the system is pressed.
(() => {
  /* global $, state, stage3d, hideMenu, Menu */
  'use strict';

  const { can, refuse, words, seen, numberOf, titleOf, labelOf, buttonsOf, opened, loaded } = window.EdgeAgent;

  // ---- elements by their ref ----

  const known = new Map();
  function refOf(node) {
    const number = numberOf(node);
    if (!known.has(number)) known.set(number, new WeakRef(node));
    return `w${number}`;
  }
  function nodeOf(ref) {
    const held = /^[wp]([0-9]+)$/.exec(String(ref));
    const node = held && known.get(Number(held[1])) && known.get(Number(held[1])).deref();
    if (!node || !node.isConnected) throw refuse('stale_ref', `There is no element ${ref} any more: read the page again`);
    return node;
  }
  const innermost = () => { can.dialogs(); return opened.at(-1) || null; };
  // One that can be used now: shown, not off, and not behind a dialog.
  function usable(ref) {
    const node = nodeOf(ref);
    if (picker()) throw refuse('dialog_open', `The file picker "${picker().title}" is open: answer it first`, { dialogs: can.dialogs() });
    const dialog = innermost();
    if (dialog && !dialog.contains(node) && !inMenu(node)) throw refuse('dialog_open', `The dialog "${titleOf(dialog)}" is open: answer it first`, { dialogs: can.dialogs() });
    if (!seen(faceOf(node))) throw refuse('not_shown', `${ref} is not shown`);
    if (off(node)) throw refuse('disabled', `${ref} (${nameOf(node)}) is disabled`, { why: node.title || null });
    return node;
  }
  // The page puts a list of its own over a <select>, which stays out of sight.
  const faceOf = (node) => node.face || node;
  const off = (node) => Boolean(node.disabled || node.getAttribute('aria-disabled') === 'true' || node.closest('[inert]') || node.closest('fieldset:disabled'));
  const inMenu = (node) => Boolean(node.closest('.menu, [role="menu"]'));

  // ---- the page as text ----

  const SECRET = /pass(word|code)|token|api.?key|access.?code|host-key|secret|serial/i;
  const secret = (node) => node.type === 'password' || SECRET.test(`${node.id} ${node.name || ''} ${keyOf(node) || ''}`);
  const keyOf = (node) => { const row = node.closest('.opt[data-key]'); return row ? row.dataset.key : null; };
  const ROLES = {
    button: 'button', tab: 'tab', menuitem: 'menu_item', menuitemradio: 'menu_item', menuitemcheckbox: 'menu_item', checkbox: 'checkbox', switch: 'switch',
    radio: 'radio', option: 'row', treeitem: 'row', slider: 'slider', combobox: 'combo', link: 'link', separator: 'grip',
  };
  function kindOf(node) {
    const role = node.getAttribute('role');
    switch (node.tagName) {
      case 'BUTTON': return ROLES[role] || 'button';
      case 'A': return node.hasAttribute('href') ? 'link' : null;
      case 'SUMMARY': return 'button';
      case 'SELECT': return 'combo';
      case 'TEXTAREA': return 'text';
      case 'CANVAS': return 'canvas';
      case 'INPUT':
        if (node.type === 'hidden') return null;
        if (['checkbox', 'radio'].includes(node.type)) return role === 'switch' ? 'switch' : node.type;
        if (['button', 'submit', 'reset'].includes(node.type)) return 'button';
        return { range: 'slider', number: 'number', color: 'colour', file: 'file' }[node.type] || (role === 'combobox' ? 'search' : 'text');
      default:
        if (node.isContentEditable && node.getAttribute('contenteditable') !== null) return 'text';
        if (ROLES[role]) return ROLES[role];
        return node.hasAttribute('tabindex') && node.tabIndex >= 0 ? 'clickable' : null;
    }
  }
  function nameOf(node) {
    const by = node.getAttribute('aria-labelledby');
    const label = node.getAttribute('aria-label') || (by && words(document.getElementById(by.split(' ')[0])))
      || (node.labels && node.labels.length && words(node.labels[0]));
    if (label) return label;
    const own = ['BUTTON', 'A', 'SUMMARY'].includes(node.tagName) || node.getAttribute('role') ? words(node) : '';
    return own || node.placeholder || node.title || node.id || '';
  }
  function valueOf(node) {
    if (node.tagName === 'SELECT') return node.selectedOptions[0] ? words(node.selectedOptions[0]) || node.value : '';
    if (node.type === 'checkbox' || node.type === 'radio') return node.checked;
    if (['INPUT', 'TEXTAREA'].includes(node.tagName) && !['button', 'submit', 'reset'].includes(node.type)) return secret(node) ? null : node.value;
    if (node.isContentEditable) return node.textContent;
    for (const held of ['aria-checked', 'aria-pressed']) if (node.hasAttribute(held)) return node.getAttribute(held) === 'true';
    return node.getAttribute('aria-valuetext') ?? node.getAttribute('aria-valuenow') ?? undefined;
  }
  function described(node, kind) {
    const value = valueOf(node);
    const states = [];
    if (off(node)) states.push('disabled');
    if (secret(node) && value === null) states.push('secret');
    if (node.readOnly) states.push('read only');
    if (node.getAttribute('aria-selected') === 'true') states.push('selected');
    if (node.hasAttribute('aria-expanded')) states.push(node.getAttribute('aria-expanded') === 'true' ? 'open' : 'closed');
    if (node.tagName === 'SELECT') states.push(`selected=${node.selectedIndex} of ${node.options.length}`);
    const key = keyOf(node);
    const row = key && node.closest('.opt');
    const revert = node.classList.contains('opt-reset') || node.classList.contains('object-reset');
    if (revert && row && row.classList.contains('changed')) states.push('changed');
    return {
      ref: refOf(node),
      kind: revert ? 'revert' : kind,
      label: nameOf(node),
      value,
      name: node.id || null,
      option: key,
      states,
    };
  }
  const line = (one, depth) => `${'  '.repeat(depth)}[${one.ref || '-'}] ${one.kind} ${JSON.stringify(one.label.slice(0, 300))}${
    one.value === undefined || one.value === null ? '' : ` = ${typeof one.value === 'string' ? JSON.stringify(one.value.slice(0, 300)) : one.value}`}${
    one.name ? ` name=${one.name}` : ''}${one.option ? ` option=${one.option}` : ''}${one.states.length ? ` (${one.states.join(', ')})` : ''}`;

  const HOLDERS = { DIALOG: 'dialog', NAV: 'bar', FIELDSET: 'group' };
  const GROUPS = { tablist: 'tabs', tree: 'tree', listbox: 'list', group: 'group', menu: 'menu', toolbar: 'toolbar', region: 'group', tabpanel: 'panel', radiogroup: 'group' };
  // Every element shown below `root`, each `{ depth, ...described }`; text
  // that belongs to no control is one of kind `static`.
  function walk(root, out = [], depth = 0) {
    for (const node of root.children) {
      if (['SCRIPT', 'STYLE', 'TEMPLATE', 'svg', 'SVG', 'OPTION', 'OPTGROUP', 'HR'].includes(node.tagName)) continue;
      const shown = getComputedStyle(node).display === 'contents' || seen(node);
      if (!shown) continue;
      if (node.listOf) { out.push({ depth, node: node.listOf, ...described(node.listOf, 'combo') }); continue; }
      const kind = kindOf(node);
      if (kind) {
        out.push({ depth, node, ...described(node, kind) });
        // A row or a clickable box may hold controls of its own.
        if (!['BUTTON', 'A', 'SELECT', 'INPUT', 'TEXTAREA', 'CANVAS'].includes(node.tagName)) walk(node, out, depth + 1);
        continue;
      }
      const holder = HOLDERS[node.tagName] || GROUPS[node.getAttribute('role')];
      if (holder) {
        const label = node.tagName === 'DIALOG' ? titleOf(node) : node.getAttribute('aria-label') || '';
        out.push({ depth, node, ref: refOf(node), kind: holder, label, name: node.id || null, option: null, states: [] });
        walk(node, out, depth + 1);
        continue;
      }
      // The words a box holds itself, with what stands in them.
      const own = [...node.childNodes].some((child) => child.nodeType === Node.TEXT_NODE && child.textContent.trim());
      const inner = own && node.querySelector('button, a[href], input, select, textarea, [role], [tabindex]');
      if (own && !(node.tagName === 'LABEL' && node.control && !inner)) {
        const label = inner ? [...node.childNodes].filter((child) => child.nodeType === Node.TEXT_NODE).map((child) => child.textContent.trim()).filter(Boolean).join(' ') : words(node);
        const listens = typeof node.onclick === 'function';
        out.push({ depth, node, ref: listens ? refOf(node) : null, kind: listens ? 'clickable' : 'static', label, name: null, option: null, states: node.getAttribute('role') === 'alert' ? ['alert'] : [] });
        if (inner) walk(node, out, depth + 1);
        continue;
      }
      walk(node, out, depth);
    }
    return out;
  }

  const matches = (one, query) => {
    const wanted = query.toLowerCase();
    return one.kind === wanted || [one.label, one.value, one.name, one.option].some((text) => typeof text === 'string' && text.toLowerCase().includes(wanted));
  };

  function menuLines(tree, out, depth) {
    for (const item of tree || []) {
      if (!item || !item.label) continue;
      const states = [];
      if (item.enabled === false) states.push('disabled');
      if (item.checked) states.push('checked');
      out.push({ depth, node: null, ref: item.items ? null : `m:${item.id}`, kind: item.items ? 'menu' : 'menu_item', label: item.label, name: null, option: null, states });
      if (item.items) menuLines(item.items, out, depth + 1);
    }
  }

  Object.assign(can, {
    widgets({ target = 'all', query, max_nodes: most = 400, menus = true, under }) {
      let rows = [];
      const dialog = innermost();
      const popups = () => [...document.querySelectorAll('#menu, .menu, .lb-list, [role="listbox"]')].filter(seen);
      if (under) rows = walk(nodeOf(under));
      else if (target === 'dialog') {
        if (!dialog) throw refuse('no_dialog', 'No dialog is open');
        walk(dialog, rows, 1);
        rows.unshift({ depth: 0, ref: refOf(dialog), kind: 'dialog', label: titleOf(dialog), name: dialog.id || null, option: null, states: ['modal'] });
      } else if (target === 'popup') {
        for (const popup of popups()) walk({ children: [popup] }, rows);
      } else {
        rows.push({ depth: 0, ref: refOf(document.body), kind: 'window', label: document.title, name: 'main', option: null, states: [] });
        if (menus && Menu.tree) menuLines(Menu.tree.menus, rows, 1);
        walk(document.body, rows, 1);
      }
      if (query) rows = rows.filter((one) => matches(one, query));
      const given = rows.slice(0, most);
      const omitted = rows.length - given.length;
      const text = given.map((one) => line(one, query ? 0 : one.depth)).join('\n');
      return { tree: omitted ? `${text}\n... ${omitted} more nodes; narrow with target, query or a larger max_nodes` : text, nodes: given.length, omitted };
    },

    // What a control is, for what may not be set.
    about: ({ ref }) => {
      if (String(ref).startsWith('m:')) return { ref, kind: 'menu_item', option: null };
      const node = nodeOf(ref);
      return described(node, kindOf(node) || 'static');
    },

    click({ ref, button = 'left', notches = 0 }) {
      if (String(ref).startsWith('m:')) {
        if (innermost()) throw refuse('dialog_open', 'A dialog is open: answer it first', { dialogs: can.dialogs() });
        const id = ref.slice(2);
        const item = find(Menu.tree && Menu.tree.menus, id);
        if (!item) throw refuse('stale_ref', `There is no menu entry ${ref}`);
        if (item.enabled === false) throw refuse('disabled', `"${item.label}" is disabled`, { why: item.tip || null });
        later(() => Menu.run(id));
        return { clicked: item.label, queued: true };
      }
      const node = usable(ref);
      if (node.type === 'file') throw refuse('unsupported', 'A file field is not clicked');
      const face = faceOf(node);
      face.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      const box = face.getBoundingClientRect();
      const at = { bubbles: true, cancelable: true, composed: true, view: window, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2 };
      if (button === 'focus') { face.focus({ preventScroll: true }); return { focused: document.activeElement === node }; }
      if (button === 'wheel') {
        if (!notches) throw refuse('invalid_argument', 'button wheel needs notches');
        later(() => face.dispatchEvent(new WheelEvent('wheel', { ...at, deltaY: -100 * notches })));
        return { queued: true };
      }
      const which = button === 'right' ? 2 : 0;
      const over = document.elementFromPoint(at.clientX, at.clientY);
      if (over && !face.contains(over) && !over.contains(face) && !(face.labels && [...face.labels].some((label) => label.contains(over)))) {
        throw refuse('covered', `${ref} is covered by ${over.id || words(over).slice(0, 60) || over.tagName.toLowerCase()}`);
      }
      later(() => {
        const pointer = { ...at, button: which, pointerId: 1, pointerType: 'mouse', isPrimary: true, detail: 1 };
        face.dispatchEvent(new PointerEvent('pointerdown', { ...pointer, buttons: which ? 2 : 1 }));
        face.dispatchEvent(new MouseEvent('mousedown', { ...pointer, buttons: which ? 2 : 1 }));
        face.dispatchEvent(new PointerEvent('pointerup', pointer));
        face.dispatchEvent(new MouseEvent('mouseup', pointer));
        if (which) face.dispatchEvent(new MouseEvent('contextmenu', pointer));
        else if (face.isConnected) face.click();
      });
      return { clicked: nameOf(node), kind: kindOf(node), queued: true };
    },

    async set({ ref, value, commit = 'focus' }) {
      const node = usable(ref);
      const before = valueOf(node);
      const kind = kindOf(node);
      if (secret(node)) throw refuse('secret_field', 'A field that holds a secret is not set');
      if (node.readOnly) throw refuse('read_only', `${ref} is read only`);
      const wrong = (needs) => refuse('invalid_value', `${ref} (${nameOf(node)}) takes ${needs}`);
      const send = (name) => node.dispatchEvent(new Event(name, { bubbles: true }));
      if (['checkbox', 'switch', 'radio'].includes(kind) || typeof before === 'boolean') {
        if (typeof value !== 'boolean') throw wrong('true or false');
        if (kind === 'radio' && !value) throw wrong('true: another of its group is picked instead');
        if (before !== value) node.click();
      } else if (node.tagName === 'SELECT') {
        const rows = [...node.options];
        const label = (row) => words(row) || row.value;
        const same = rows.filter((row) => label(row).toLowerCase() === String(value).toLowerCase() || row.value === String(value));
        if (typeof value === 'string' && same.length > 1 && new Set(same.map((row) => row.index)).size > 1) throw refuse('ambiguous', `Several rows are called "${value}": give the index`, { rows: same.map((row) => row.index) });
        const row = typeof value === 'number' ? rows[value] : same[0];
        if (!row) throw refuse('no_such_row', `There is no row ${value}`, { rows: rows.slice(0, 100).map(label) });
        if (row.disabled || row.hidden) throw refuse('disabled', `The row "${label(row)}" cannot be picked`);
        if (node.selectedIndex !== row.index) { node.selectedIndex = row.index; send('input'); send('change'); }
      } else if (['INPUT', 'TEXTAREA'].includes(node.tagName) && !['button', 'file'].includes(kind)) {
        if (typeof value === 'boolean') throw wrong('a text or a number');
        const own = node.tagName === 'INPUT' ? HTMLInputElement : HTMLTextAreaElement;
        node.focus({ preventScroll: true });
        Object.getOwnPropertyDescriptor(own.prototype, 'value').set.call(node, String(value));
        if (kind === 'number' && node.value === '' && String(value) !== '') throw wrong('a number');
        send('input');
        if (commit === 'enter' || commit === 'enter_stay') {
          const key = new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true });
          const free = node.dispatchEvent(key);
          if (node.isConnected) send('change');
          if (free && commit === 'enter' && node.form && node.tagName === 'INPUT') node.form.requestSubmit();
        } else if (commit !== 'none') send('change');
        if (commit !== 'none' && commit !== 'enter_stay' && document.activeElement === node) node.blur();
      } else throw refuse('unsupported', `${ref} is a ${kind || 'text'}: it takes no value`);
      // What it set off has begun by now.
      await new Promise((resolve) => { setTimeout(resolve, 30); });
      const after = node.isConnected ? valueOf(node) : null;
      return { kind, before, after, changed: before !== after };
    },

    async key({ ref, key, repeat = 1, shift = false }) {
      const node = usable(ref);
      const kind = kindOf(node);
      if (['button', 'checkbox', 'switch'].includes(kind)) throw refuse('unsupported', 'widget_click clicks a button, a checkbox or a switch');
      const before = valueOf(node);
      let taken = false;
      for (let at = 0; at < repeat && node.isConnected; at += 1) taken = press(node, { key, shift }) || taken;
      await new Promise((resolve) => { setTimeout(resolve, 30); });
      return { taken, before, after: node.isConnected ? valueOf(node) : null };
    },

    answer({ button, dialog: id, path }) {
      const waiting = picker();
      if (path !== undefined || (waiting && !button)) {
        if (!waiting) throw refuse('no_picker', 'No file picker is open');
        waiting.done(path);
        return { answered: 'path', dialog: waiting.title };
      }
      if (waiting && ['cancel', 'close', 'no'].includes(String(button).toLowerCase())) { waiting.done(null); return { answered: 'cancel', dialog: waiting.title }; }
      const dialog = innermost();
      if (!dialog) throw refuse('no_dialog', 'No dialog is open');
      if (id !== undefined && id !== numberOf(dialog)) throw refuse('not_innermost', `Dialog ${id} is not the innermost one`, { dialogs: can.dialogs() });
      const all = buttonsOf(dialog);
      const wanted = String(button || '').toLowerCase().replace(/(\.\.\.|…)$/, '');
      const plain = (one) => labelOf(one).toLowerCase().replace(/(\.\.\.|…)$/, '');
      const by = (test) => all.find(test);
      const closes = ['cancel', 'close', 'no'].includes(wanted);
      const found = by((one) => one.id && one.id.toLowerCase() === wanted) || by((one) => plain(one) === wanted)
        || by((one) => (one.value || '').toLowerCase() === wanted)
        || (closes ? by((one) => one.value === 'cancel' || /cancel|close/i.test(one.id)) : null)
        || (['ok', 'yes', 'apply', 'save'].includes(wanted) ? by((one) => one.value === 'ok' || /-(ok|yes|apply|save)$/i.test(one.id)) : null);
      const title = titleOf(dialog);
      if (!found) {
        if (!['cancel', 'close'].includes(wanted)) throw refuse('no_such_button', `The dialog "${title}" has no button "${button}"`, { buttons: all.map(labelOf) });
        later(() => { if (dialog.dispatchEvent(new Event('cancel', { cancelable: true })) && dialog.open) dialog.close(); });
        return { answered: 'closed', dialog: title };
      }
      if (off(found)) throw refuse('disabled', `"${labelOf(found)}" is disabled`);
      later(() => found.click());
      return { answered: labelOf(found), dialog: title };
    },

    // ---- menus ----

    menu() {
      if (!popup()) throw refuse('no_menu', 'No popup menu is open', { dialogs: can.dialogs() });
      return { menu: numberOf(popup()), entries: entries(popup()) };
    },
    choose({ path, menu, dismiss }) {
      if (!popup() || (menu !== undefined && menu !== numberOf(popup()))) throw refuse('no_menu', 'That popup menu is not open', { dialogs: can.dialogs() });
      if (dismiss) { hideMenu(); return { dismissed: true }; }
      return pickIn(popup(), path, 'menu');
    },
    async objectMenu({ copy, parts, path }) {
      if (state.tab !== 'prepare') throw refuse('not_shown', 'The object list shows no context menu off the Prepare tab: view_set {"tab": "prepare"} first');
      if (innermost()) throw refuse('dialog_open', 'A dialog is open: answer it first', { dialogs: can.dialogs() });
      hideMenu();
      if (parts) stage3d.selectParts(copy, parts); else stage3d.select([copy]);
      await (parts ? window.EdgeGL.edit.partMenu(8, 8) : window.EdgeGL.edit.menu(8, 8));
      if (!popup()) throw refuse('no_menu', 'Nothing opens a menu there');
      const items = popup();
      hideMenu();
      return path === undefined ? { entries: entries(items) } : pickIn(items, path, 'menu');
    },
  });

  // The popup menu that is open, as app.js `showMenu` was given it.
  const popup = () => (loaded() && !$('menu').hidden && $('menu').items) || null;

  const later = (work) => { setTimeout(work, 0); };
  function find(tree, id) {
    for (const item of tree || []) {
      if (!item) continue;
      if (!item.items && item.id === id) return item;
      const inner = item.items && find(item.items, id);
      if (inner) return inner;
    }
    return null;
  }

  // A menu's items (app.js `showMenu`) as a list, each by the labels that
  // lead to it.
  function entries(items, before = '', depth = 0, on = true, out = []) {
    const met = new Map();
    let section = null;
    for (const item of items) {
      // A line, or the heading of the rows under it.
      if (!item || typeof item === 'string') { section = item || null; continue; }
      const [said, , more = {}] = item;
      const label = said.trim();
      const count = (met.get(label) || 0) + 1;
      met.set(label, count);
      const path = `${before}${label}${count > 1 ? ` #${count}` : ''}`;
      const enabled = on && !more.disabled;
      out.push({ path, label, kind: more.items ? 'menu' : 'item', enabled, depth, ...('checked' in more ? { checked: Boolean(more.checked) } : {}), ...(section ? { section } : {}), ...(more.key ? { key: more.key } : {}), help: (!enabled && more.why) || more.title || null });
      Object.defineProperty(out.at(-1), 'item', { value: item });
      if (more.items) entries(more.items, `${path}>`, depth + 1, enabled, out);
    }
    return out;
  }
  function pickIn(items, path, menu) {
    const plain = (text) => String(text).toLowerCase().split('>').map((part) => part.trim().replace(/(\.\.\.|…)$/, '')).join('>');
    const all = entries(items);
    // The end of a path does where one entry alone has it ("Mirror" may stand in a sub-menu).
    const ends = all.filter((one) => plain(one.path).endsWith(`>${plain(path)}`));
    const found = all.find((one) => plain(one.path) === plain(path)) || (ends.length === 1 ? ends[0] : null);
    if (!found) throw refuse('no_such_entry', `The menu has no entry "${path}"`, { [menu]: all.map((one) => one.path) });
    if (found.kind === 'menu') throw refuse('invalid_argument', `"${found.path}" is a submenu: pick one of its entries`, { [menu]: all.filter((one) => one.path.startsWith(`${found.path}>`)).map((one) => one.path) });
    if (!found.enabled) throw refuse('disabled', `"${found.path}" is disabled`, { why: found.help });
    later(() => { hideMenu(); found.item[1](); });
    return { chosen: found.path, queued: true };
  }

  // ---- keys ----

  const NAMED = {
    enter: 'Enter', escape: 'Escape', tab: 'Tab', space: ' ', backspace: 'Backspace', delete: 'Delete', left: 'ArrowLeft', right: 'ArrowRight', up: 'ArrowUp', down: 'ArrowDown',
    home: 'Home', end: 'End', pageup: 'PageUp', pagedown: 'PageDown', shift: 'Shift', ctrl: 'Control', alt: 'Alt',
  };
  function press(node, { key, shift = false, ctrl = false, alt = false }, name = 'keydown') {
    const real = NAMED[key.toLowerCase()] || key;
    if (real.length > 1 && !Object.values(NAMED).includes(real)) throw refuse('invalid_argument', `There is no key ${key}`);
    const code = /^[a-z]$/i.test(real) ? `Key${real.toUpperCase()}` : /^[0-9]$/.test(real) ? `Digit${real}` : real === ' ' ? 'Space' : real;
    const event = new KeyboardEvent(name, { key: shift && real.length === 1 ? real.toUpperCase() : real, code, shiftKey: shift, ctrlKey: ctrl, altKey: alt, bubbles: true, cancelable: true, composed: true });
    return !node.dispatchEvent(event);
  }

  // ---- file pickers ----

  // The system's own picker cannot be seen or answered: in a test copy the
  // question stands here (app.js `pick`) until dialog_answer gives a path.
  const pickers = [];
  const picker = () => pickers.at(-1) || null;
  const own = can.dialogs;
  can.dialogs = () => [...own(), ...pickers.map(({ id, title, what, multiple }) => ({
    id, name: 'picker', title, class: 'picker', native: true, shown: false, picker: { what, multiple }, buttons: [{ id: 'cancel', label: 'Cancel', enabled: true }],
  }))];
  window.EdgeAgent.pick = (what, title, multiple = false) => new Promise((resolve) => {
    const one = { id: numberOf({}), title, what, multiple };
    one.done = (path) => { pickers.splice(pickers.indexOf(one), 1); resolve(path); };
    pickers.push(one);
  });

  // ---- changes ----

  // How often the page changed since it was loaded, for web_wait.
  let changes = 0;
  const loadedAt = Date.now().toString(36);
  new MutationObserver(() => { changes += 1; }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
  can.revision = () => `${loadedAt}.${changes}`;
  can.scroll = ({ ref }) => {
    const node = faceOf(usable(ref));
    node.scrollIntoView({ block: 'center', inline: 'nearest' });
    const box = node.getBoundingClientRect();
    return { ref, x: Math.round(box.left), y: Math.round(box.top) };
  };

  window.EdgeAgent.press = press;
  window.EdgeAgent.nodeOf = nodeOf;
  window.EdgeAgent.refOf = refOf;
  window.EdgeAgent.nameOf = nameOf;
  window.EdgeAgent.menuOpen = () => { const items = popup(); return items ? numberOf(items) : null; };
})();
