'use strict';

// "Import Zip Archive..." (FileArchiveDialog.cpp): what a ZIP archive holds,
// the files wanted of it ticked, and those opened as any others are
// (src/api/zipped.rs unpacks them).

/* global t, fmt, $, el, call, pick, onPlater, remembered, EdgeGL */

(function () {
  // `format_zip_size`.
  function size(bytes) {
    const units = ['B', 'KB', 'MB', 'GB'];
    let at = 0;
    let value = bytes;
    while (value >= 1024 && at < units.length - 1) { value /= 1024; at += 1; }
    return `${at ? value.toFixed(1) : value} ${units[at]}`;
  }

  const usable = (entry) => entry.kind === 'model' || entry.kind === 'gcode';

  // The files ticked, or null when the window was closed.
  function choose(held) {
    const why = { nested: t('nested archive'), encrypted: t('encrypted'), unsupported: t('unsupported') };
    const others = el('input', { type: 'checkbox' });
    const list = el('ul', { className: 'zip-list' });
    const total = el('p', { className: 'quiet', role: 'status' });
    const button = (text, props = {}) => el('button', { type: 'button', textContent: text, ...props });
    const open = button(t('Open'), { type: 'submit', value: 'ok', className: 'primary' });
    const rows = held.entries.map((entry) => {
      const box = el('input', { type: 'checkbox', disabled: !usable(entry) });
      const at = entry.name.lastIndexOf('/') + 1;
      const name = el('span', { title: entry.name }, el('span', { className: 'quiet', textContent: entry.name.slice(0, at) }), entry.name.slice(at));
      const note = why[entry.kind] ? ` (${why[entry.kind]})` : '';
      return { entry, box, line: el('li', {}, el('label', {}, box, name, el('span', { className: 'quiet', textContent: `${size(entry.size)}${note}` }))) };
    });
    const ticked = () => rows.filter((row) => row.box.checked).map((row) => row.entry);
    const shown = () => {
      for (const row of rows) row.line.hidden = !usable(row.entry) && !others.checked;
      const chosen = ticked();
      total.textContent = fmt(t('Selected: %s'), size(chosen.reduce((sum, entry) => sum + entry.size, 0)));
      const mixed = chosen.some((entry) => entry.kind === 'gcode') && chosen.length > 1;
      open.disabled = !chosen.length || mixed;
      open.title = mixed ? t(chosen.every((entry) => entry.kind === 'gcode') ? 'Only one G-code file can be opened at the same time.' : 'G-code files cannot be loaded with models together!') : '';
    };
    const tick = (on) => { for (const row of rows) if (usable(row.entry)) row.box.checked = on; shown(); };
    const all = button(t('All'));
    const none = button(t('None'));
    const cancel = button(t('Cancel'));
    all.addEventListener('click', () => tick(true));
    none.addEventListener('click', () => tick(false));
    list.append(...rows.map((row) => row.line));
    const dialog = el('dialog', { className: 'zip-dialog' }, el('form', { method: 'dialog' },
      el('h2', { textContent: held.name }), list,
      el('label', { className: 'zip-others' }, others, t('Show unsupported files')), total,
      el('div', { className: 'row end' }, all, none, cancel, open)));
    dialog.setAttribute('aria-label', held.name);
    dialog.addEventListener('change', shown);
    cancel.addEventListener('click', () => dialog.close('cancel'));
    // Only one file: it is most likely the one.
    if (rows.filter((row) => usable(row.entry)).length === 1) tick(true);
    shown();
    document.body.append(dialog);
    return new Promise((resolve) => {
      dialog.addEventListener('close', () => {
        dialog.remove();
        resolve(dialog.returnValue === 'ok' ? ticked().map((entry) => entry.index) : null);
      }, { once: true });
      dialog.showModal();
    });
  }

  window.ZipImport = {
    is: (path) => /\.zip$/i.test(path),

    // Without a path one is asked for.
    async open(path = null) {
      const file = path || await pick('zip');
      if (!file) return;
      const held = await call('zip_list', { path: file });
      const entries = await choose(held);
      if (!entries) return;
      const taken = await call('zip_take', { path: file, entries });
      if (!onPlater()) $('tab-prepare').click();
      const paths = taken.gcode ? [taken.gcode] : taken.models;
      const drawings = paths.filter((one) => /\.svg$/i.test(one));
      const { edit } = EdgeGL;
      const last = remembered.get('model');
      const how = EdgeGL.svger && EdgeGL.svger.asking(drawings.length);
      for (const one of drawings) await EdgeGL.svger.bring('part', null, null, { path: one }, how);
      const others = paths.filter((one) => !drawings.includes(one));
      // As files dropped: the project of them first, then the models.
      if (others.length) await edit.takeFiles(others);
      // The next file is looked for where the last was, not in here.
      remembered.set('model', last || '');
    },
  };
})();
