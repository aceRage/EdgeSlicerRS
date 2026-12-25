// Support sets: support settings kept by name (settings/support_sets.rs).
// The "Support set" row at the head of the process's Support page (Tab.cpp
// `support_set_create_widget`) and the window a set is edited in
// (SupportSetEditDialog.cpp). The session keeps the files and says what is
// done; the row shows it under the list.
(function () {
  const ICONS = {
    edit: 'M10.6,2.4l3,3l-8.1,8.1H2.5v-3ZM9,4l3,3',
    save: 'M2.5,2.5h8.5l2.5,2.5v8.5h-11ZM5,2.5v3.5h5v-3.5M4.5,13.5v-4.5h7v4.5',
    remove: 'M3,4.5h10M6.5,4.5v-2h3v2M4.5,4.5l0.5,9h6l0.5,-9',
  };
  const NONE = '';
  let parts = null;
  let asked = 0;

  const project = () => ({ project: activeId() });
  const chosen = () => (parts && parts.select.value) || NONE;

  function note(text, warns = false) {
    parts.note.textContent = text || '';
    parts.note.hidden = !text;
    parts.note.classList.toggle('warns', warns);
  }

  function take(answer, select = NONE) {
    const values = [NONE, ...answer.sets];
    fill(parts.select, values, values.includes(select) ? select : NONE, [t('- none -'), ...answer.sets]);
    parts.select.value = values.includes(select) ? select : NONE;
    parts.save.disabled = !answer.kept;
    buttons();
    if (answer.note) note(answer.note);
  }

  function buttons() {
    for (const each of [parts.apply, parts.edit, parts.remove]) each.disabled = chosen() === NONE;
  }

  async function apply() {
    const name = chosen();
    const book = processPages;
    const order = ++book.asked;
    const answer = await answered((answers) => call('support_set_apply', { ...project(), name, ...flowArgs(book), answers }));
    if (!answer) return;
    note(answer.note, answer.warns);
    await settingsPut(book, answer.settings, order);
  }

  async function save() {
    const name = await askText(t('Name for this support set:'), chosen());
    if (!name) return;
    const answer = await answered((answers) => {
      // A No to "Replace it?" leaves the set as it is.
      if (answers.includes('no')) return null;
      return call('support_set_save', { ...project(), name, answers });
    });
    if (answer) take(answer, name);
  }

  async function remove() {
    const name = chosen();
    const answer = await answered((answers) => {
      if (answers.includes('no')) return null;
      return call('support_set_delete', { name, answers });
    });
    if (answer) take(answer);
  }

  // ---- the window ----

  // The window's fields for a set; its values once "Save" is pressed, null
  // when it is called off.
  async function edited(set) {
    const values = { ...set.values };
    let filament = set.filament;
    const dialog = el('dialog', { className: 'set-dialog' });
    dialog.setAttribute('aria-labelledby', 'set-title');
    const body = el('div', { className: 'process-page' });
    const error = el('p', { className: 'error', hidden: true });
    const rows = new Map();
    const selects = [];
    const row = (label, tip, id, field) => el('div', { className: 'opt' },
      el('span', { className: 'opt-head' }, el('label', { className: 'opt-label', htmlFor: id, textContent: label, title: tip })), field);

    // What one setting makes of the others.
    const settle = () => {
      const style = rows.get('support_style');
      const fits = set.styles[values.support_type.startsWith('tree') ? 'tree' : 'normal'];
      style.option = { ...style.all, values: fits, labels: fits.map((value) => style.all.labels[style.all.values.indexOf(value)]) };
      if (!fits.includes(values.support_style)) values.support_style = 'default';
      fill(style.control.input, fits, values.support_style, style.option.labels);
      style.control.input.dataset.shown = values.support_style;
      for (const key of ['support_ironing_pattern', 'support_ironing_flow', 'support_ironing_spacing']) {
        const off = values.support_ironing !== '1';
        rows.get(key).control.input.disabled = off;
        rows.get(key).node.classList.toggle('off', off);
      }
    };

    for (const group of set.groups) {
      const box = el('div', { className: 'opt-group' });
      for (const key of group.keys) {
        const option = processPages.data.options[key] || set.options[key];
        const id = `set-${key}`;
        const control = settingsControl({ kind: 'set', prefix: 'set' }, option, id, (value, refused) => {
          error.hidden = !refused;
          error.textContent = refused || '';
          if (!refused && value !== null) values[key] = value;
          control.show(values[key], '');
          settle();
        });
        control.show(values[key], '');
        if (control.input.tagName === 'SELECT') selects.push(control.input);
        const node = row(option.label, option.tooltip || '', id, control.field);
        rows.set(key, { control, node, all: option });
        box.append(node);
      }
      body.append(el('h3', { textContent: t(group.title) }), box);
      if (group.title !== 'Support') continue;
      // The interface's filament, by its type.
      const select = el('select', { id: 'set-filament' });
      select.setAttribute('aria-label', t('Support/raft interface'));
      fill(select, set.filaments.map((each) => each.value), filament, set.filaments.map((each) => each.label));
      selects.push(select);
      const slot = el('p', { className: 'set-note' });
      const say = () => {
        const found = set.filaments.find((each) => each.value === filament);
        slot.textContent = found.note;
        slot.classList.toggle('warns', found.warns);
      };
      select.addEventListener('change', () => { filament = select.value; say(); });
      say();
      body.append(el('h3', { textContent: t('Filament') }), el('div', { className: 'opt-group' },
        row(t('Support/raft interface'), t('A set travels between printers, so it stores the interface filament as a TYPE rather than a slot number. The slot is worked out when the set is applied, on whatever printer that happens to be.'), 'set-filament', el('span', { className: 'opt-field' }, select)), slot));
    }

    const ok = el('button', { type: 'button', className: 'primary', textContent: t('Save'), title: t('Write these values back to this support set') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    // Ticked each time the window opens.
    const groups = el('input', { type: 'checkbox', checked: true });
    dialog.append(el('h2', { id: 'set-title', textContent: set.title }), body,
      el('label', { className: 'edit-check', title: t('On Save, also update every support group that uses this set') }, groups, t('Apply to Groups')),
      el('div', { className: 'dialog-foot' }, el('div', { className: 'grow' }, error), ok, cancel));
    document.body.append(dialog);
    for (const select of selects) listbox(select);
    settle();
    const said = await new Promise((resolve) => {
      // A field still being typed in is taken first; one it refused keeps
      // the window open.
      ok.addEventListener('click', () => { if (error.hidden) dialog.close('ok'); });
      cancel.addEventListener('click', () => dialog.close('cancel'));
      dialog.returnValue = 'cancel';
      dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), { once: true });
      dialog.showModal();
    });
    dialog.remove();
    return said ? { values, filament, apply: groups.checked } : null;
  }

  async function edit() {
    const name = chosen();
    const set = await call('support_set', { ...project(), name });
    const change = await edited(set);
    if (!change) return;
    const answer = await call('support_set_change', { ...project(), name, ...change });
    take(answer, name);
    // "Apply to Groups": one step of the history.
    if (answer.applied) {
      const made = await window.EdgeGL.edit.commit({ op: 'support_group_apply', name });
      if (made) note(made.note || answer.applied, Boolean(made.note));
    }
    window.SupportGroups.reread();
  }

  window.SupportSets = {
    // The row, made with the page.
    row() {
      const tool = (icon, title, act) => {
        const node = el('button', { type: 'button', className: 'icon tool', title, ariaLabel: title }, svg(icon));
        node.addEventListener('click', () => attempt(act));
        return node;
      };
      const select = el('select', { id: 'support-set' });
      select.setAttribute('aria-label', t('Support set'));
      const apply_ = el('button', { type: 'button', textContent: t('Apply'), title: t('Copy this set\'s values into the current process settings') });
      apply_.addEventListener('click', () => attempt(apply));
      parts = {
        select,
        apply: apply_,
        edit: tool(ICONS.edit, t('Edit the selected support set. The current project is not changed.'), edit),
        save: tool(ICONS.save, t('Save the current support settings as a support set'), save),
        remove: tool(ICONS.remove, t('Delete the selected support set'), remove),
        groups: el('button', { type: 'button', textContent: t('Groups'), title: t('Open the Support groups window for the selected object') }),
        note: el('p', { className: 'set-note', hidden: true }),
      };
      parts.note.setAttribute('role', 'status');
      select.addEventListener('change', () => { note(''); buttons(); });
      parts.groups.addEventListener('click', () => {
        const object = window.SupportGroups.likely();
        note(object === null ? t('Load an object first: support groups are made from an object\'s parts.') : '', true);
        if (object !== null) window.SupportGroups.show(object);
      });
      const row = el('div', { className: 'set-row' }, select, parts.apply, parts.edit, parts.save, parts.remove, parts.groups);
      parts.box = el('div', { className: 'support-set process-page' }, el('h3', { textContent: t('Support set'), title: t('A saved set of support settings. Applying one copies its values into the current process settings, which then show as modified.') }), row, parts.note);
      listbox(select);
      parts.asked = false;
      buttons();
      return parts.box;
    },

    // With the page: the list, asked once, and not for one nozzle's own
    // process (`tool`), which a set is not applied to.
    show(tool) {
      parts.box.hidden = tool;
      if (parts.asked) return;
      parts.asked = true;
      const order = ++asked;
      attempt(async () => {
        const answer = await call('support_sets');
        if (order === asked) take(answer, chosen());
      });
    },
  };
})();
