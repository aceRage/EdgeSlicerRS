'use strict';

// "Values per nozzle" of a filament (FilamentNozzleValuesDialog.cpp): what
// it takes on particular nozzles, said on its page, and a table to change
// it in. What a line is worth and the text the lines make are the
// session's to say (src/api/settings/nozzle_table.rs).

/* global t, el, svg, call, attempt, activeId, listbox, unitFor */

(() => {
  const CROSS = 'M4.5 4.5l7 7M11.5 4.5l-7 7';
  const picked = (value, label) => el('option', { value, textContent: label });
  const names = () => [t('Tool'), t('Nozzle size'), t('Flow type'), t('Setting'), t('Value')];

  // Asks for the lines until they are taken (their text) or left (null).
  async function edit(book, option, where) {
    const options = book.data.options;
    const first = await call('filament_nozzle_table', where);
    let rows = first.rows;
    let nodes = [];
    let now = first;
    let turn = 0;
    const dialog = el('dialog', { className: 'pernozzle-dialog' });
    dialog.setAttribute('aria-label', option.label);
    const ok = el('button', { type: 'submit', value: 'ok', className: 'primary', textContent: t('OK') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    const add = el('button', { type: 'button', textContent: t('Add row') });
    const none = el('p', { className: 'pernozzle-none', textContent: t('No values per nozzle yet. Add a row to set one.') });
    const heads = el('div', { className: 'pernozzle-row pernozzle-heads' }, ...names().map((name) => el('span', { textContent: name })));
    const list = el('div', { className: 'pernozzle-rows' });

    // Says what is wrong with each line as it stands.
    function put(answer) {
      now = answer;
      answer.rows.forEach((row, at) => {
        const { node, error } = nodes[at];
        error.textContent = row.error || '';
        error.hidden = !row.error;
        node.classList.toggle('wrong', Boolean(row.error));
      });
      ok.disabled = !answer.ok;
    }
    const check = () => attempt(async () => {
      const mine = ++turn;
      ok.disabled = true;
      const answer = await call('filament_nozzle_table', { ...where, rows });
      if (mine === turn) put(answer);
    });

    // The field of a line's value: a list where the setting is a choice.
    function valueField(row, at) {
      const about = options[row.key];
      const label = `${t('Value')} ${at + 1}`;
      const choices = about && (about.type === 'bool' ? [['1', t('On')], ['0', t('Off')]]
        : (about.type === 'enum' ? about.values.map((value, index) => [value, (about.labels && about.labels[index]) || value]) : null));
      if (!choices) {
        const input = el('input', { type: 'text', autocomplete: 'off', spellcheck: false, className: 'number', value: row.value });
        input.setAttribute('aria-label', label);
        input.addEventListener('input', () => { row.value = input.value; check(); });
        const unit = about ? unitFor(about, row.value) : '';
        return el('span', { className: 'unit' }, input, el('span', { className: 'opt-unit', textContent: unit }));
      }
      // A value that is none of them stays, with what is wrong with it.
      if (!choices.some(([value]) => value === row.value)) choices.unshift([row.value, row.value]);
      const select = el('select', {}, ...choices.map(([value, words]) => picked(value, words)));
      select.setAttribute('aria-label', label);
      select.value = row.value;
      select.addEventListener('change', () => { row.value = select.value; check(); });
      return listbox(select);
    }

    function pick(row, at, name, choices, value, change, title = '') {
      const select = el('select', { title }, ...choices.map((each) => picked(...each)));
      select.setAttribute('aria-label', `${name} ${at + 1}`);
      select.value = value;
      select.addEventListener('change', () => { change(select.value); check(); });
      return listbox(select);
    }

    function build(focus = null) {
      const [tool, size, flow, setting] = names();
      nodes = rows.map((row, at) => {
        const place = el('span', { className: 'pernozzle-value' }, valueField(row, at));
        const remove = el('button', { type: 'button', className: 'icon', title: t('Remove'), ariaLabel: `${t('Remove')} ${at + 1}` }, svg(CROSS));
        remove.addEventListener('click', () => {
          rows.splice(at, 1);
          build(Math.min(at, rows.length - 1));
          check();
        });
        const error = el('p', { className: 'pernozzle-error', hidden: true });
        error.setAttribute('role', 'status');
        const node = el('div', { className: 'pernozzle-row' },
          pick(row, at, tool, [['', t('Any tool')], ...first.tools.map((label, index) => [String(index + 1), label])], row.tool === null ? '' : String(row.tool),
            (value) => { row.tool = value === '' ? null : Number(value); }, t('The tool as the printer numbers it (T1 to Tn). The G-code counts from 0: T1 here is T0 in the G-code.')),
          pick(row, at, size, [['', t('Any size')], ...first.sizes.map((each) => [String(each.size), each.label])], row.size === null ? '' : String(row.size),
            (value) => { row.size = value === '' ? null : Number(value); }),
          pick(row, at, flow, [['', t('Any flow')], ['standard', t('Standard flow')], ['high_flow', t('High flow')]], row.flow || '',
            (value) => { row.flow = value || null; }),
          pick(row, at, setting, first.keys.map((each) => [each.key, each.label]), row.key, (value) => {
            row.key = value;
            const about = options[value];
            // What was picked from another setting's list is no value here.
            if (about && about.type === 'enum' && !about.values.includes(row.value)) [row.value] = about.values;
            if (about && about.type === 'bool' && !['0', '1'].includes(row.value)) row.value = '1';
            place.replaceChildren(valueField(row, at));
          }),
          place, remove, error);
        return { node, error, remove };
      });
      list.replaceChildren(...nodes.map((each) => each.node));
      none.hidden = rows.length > 0;
      heads.hidden = rows.length === 0;
      if (focus !== null) (nodes[focus] ? nodes[focus].remove : add).focus();
    }

    add.addEventListener('click', () => {
      // As the reference starts one: the first size and the first setting.
      rows.push({ tool: null, size: first.sizes[0].size, flow: null, key: first.keys[0].key, value: '' });
      build();
      check();
      nodes[nodes.length - 1].node.scrollIntoView({ block: 'nearest' });
      nodes[nodes.length - 1].node.querySelector('.lb-trigger').focus();
    });
    cancel.addEventListener('click', () => dialog.close('cancel'));
    const dropped = first.dropped.length === 0 ? [] : [el('p', { className: 'pernozzle-dropped set-note warns' },
      t('These parts of the stored values could not be read and will be dropped when you press OK:'),
      ...first.dropped.map((part) => el('span', { textContent: part })))];
    dialog.append(el('form', { method: 'dialog' },
      el('h2', { textContent: option.label }),
      el('p', { textContent: t('Values this filament takes on particular nozzles. A row applies when the filament prints on a nozzle that matches all of its choices; the more specific row wins (tool, then nozzle size, then flow type).') }),
      el('p', { textContent: t('Tools are numbered as on the printer, T1 to Tn. The G-code counts the same tools from 0, so T1 here is T0 in the G-code.') }),
      ...dropped,
      el('div', { className: 'pernozzle-scroll' }, heads, list, none),
      el('div', { className: 'row' }, add),
      el('div', { className: 'row end' }, ok, cancel)));
    document.body.append(dialog);
    build();
    put(first);
    const taken = await new Promise((resolve) => {
      dialog.returnValue = 'cancel';
      dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), { once: true });
      dialog.showModal();
      (rows.length ? cancel : add).focus();
    });
    dialog.remove();
    return taken && now.text !== first.was ? now.text : null;
  }

  // The control of a filament's `filament_nozzle_variants`: what is set for
  // which nozzles, and the button that opens the table.
  function control(book, option, id, commit) {
    const where = () => ({ project: activeId(), filament: book.filament });
    const said = el('div', { className: 'pernozzle-said' });
    const input = el('button', {
      type: 'button',
      id,
      textContent: `${t('Values per nozzle table')}…`,
      title: t('Every value this filament takes on particular nozzles, in one table. Values for one tool are set here: tools are numbered as on the printer, T1 to Tn (the G-code counts the same tools from 0, so T1 is T0 in the G-code).'),
    });
    input.addEventListener('click', () => attempt(async () => {
      const text = await edit(book, option, where());
      if (text !== null) await commit(text);
      if (input.isConnected) input.focus();
    }));
    let asked = 0;
    const show = () => attempt(async () => {
      const turn = ++asked;
      const answer = await call('filament_nozzle_table', where());
      if (turn !== asked) return;
      const lines = answer.said.map((each) => el('p', {}, el('strong', { textContent: each.nozzles }), ` ${each.values.join(', ')}`));
      if (!lines.length) lines.push(el('p', { textContent: t('None. Choose a nozzle size with the Nozzle size switch above the settings to give this filament its own values on that size.') }));
      for (const why of answer.unused) lines.push(el('p', { className: 'set-note warns', textContent: `${t('Not used')}: ${why}` }));
      said.replaceChildren(...lines);
    });
    return { field: el('span', { className: 'opt-field wide pernozzle-field' }, said, input), input, show };
  }

  window.NozzleTable = {
    control: (book, option, name, id, commit) => (book.kind === 'filament' && name === 'filament_nozzle_variants' ? control(book, option, id, commit) : null),
  };
})();
