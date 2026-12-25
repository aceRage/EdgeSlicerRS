'use strict';

// "Save max flowrate result" (MaxFlowResultDialog.cpp): the height a
// printed wall starts to fail at, made the filament's flow for the layer
// height it was printed in. The session keeps the tests, reads what was
// measured and writes the preset (src/api/max_flow.rs). Opened from the
// start dialog ("Save result…") and from the filament's "Max flow by layer
// height" ("From a test…"), for whose filament it then is.

const MaxFlow = (() => {
  // A length or a share as typed, with a point or a comma; null for none.
  function typed(input) {
    const text = input.value.replace(/,/g, '.').trim();
    const number = text === '' ? NaN : Number(text);
    return Number.isFinite(number) ? number : null;
  }

  function row(label, control, unit = '') {
    const line = el('label', { className: 'calib-field' }, el('span', { textContent: label }), control);
    if (unit) line.append(el('span', { className: 'quiet', textContent: unit }));
    return line;
  }

  const number = (props = {}) => el('input', { type: 'text', inputMode: 'decimal', autocomplete: 'off', spellcheck: false, ...props });

  // The day and the minute a test was made.
  function when(seconds) {
    const form = { day: '2-digit', month: 'short', hour: '2-digit', minute: '2-digit', hour12: false };
    return new Intl.DateTimeFormat(document.documentElement.lang || undefined, form).format(new Date(seconds * 1000));
  }

  // `slot`: the filament, from 1, whose settings page asked.
  async function open({ slot = 0 } = {}) {
    const title = t('Save max flowrate result');
    const about = { project: activeId(), ...(slot ? { slot } : {}) };
    const given = await call('max_flow_tests', about);
    if (!given.tests.length) {
      await inform(title, given.none);
      return;
    }
    const names = [...given.filaments];

    const test = el('select', {}, ...given.tests.map((own, at) => el('option', {
      value: String(at),
      textContent: `${own.layer_height} mm, ${when(own.time)}${own.high_flow ? `, ${t('High flow')}` : ''}, ${own.filament}`,
    })));
    const filament = el('select', {}, ...names.map((name) => el('option', { value: name, textContent: name })));
    const height = number({ title: t('Measure from the bed to where the wall first turns rough, thin or gappy.') });
    const top = el('input', { type: 'checkbox', title: t('The very last line always thins out. That is how the wall ends, not a failure.') });
    const margin = number({ value: given.margin, title: t('Saved below the flow where the wall fails. The first bad spot is easy to miss, and spools, temperature and long prints vary.') });
    const result = el('p', { className: 'flow-result' });
    result.setAttribute('role', 'status');
    const note = el('p', { className: 'calib-note quiet' });
    const most = el('input', { type: 'checkbox' });
    const mostText = el('span');
    const mostRow = el('label', { className: 'calib-field calib-tick', hidden: true }, most, mostText);
    const name = el('input', { type: 'text', autocomplete: 'off', spellcheck: false });
    const nameRow = row(t('Stock preset, save as'), name);
    const undo = el('button', { type: 'button', textContent: t('Undo'), hidden: true });
    const save = el('button', { type: 'submit', value: 'save', className: 'primary', textContent: t('Save') });
    const close = el('button', { type: 'button', textContent: t('Close') });
    const heading = el('h2', { id: 'max-flow-title', textContent: title });
    const dialog = el('dialog', { className: 'calib-dialog flow-dialog' }, el('form', { method: 'dialog' },
      heading,
      el('div', { className: 'flow-measured' },
        row(t('Test'), test),
        row(t('Save to filament'), filament),
        row(t('Height where the wall starts to fail'), height, 'mm'),
        row(t('The wall is good up to the top'), top),
        row(t('Safety margin'), margin, '%')),
      result, note, mostRow, nameRow,
      el('div', { className: 'row end' }, undo, save, close)));
    dialog.setAttribute('aria-labelledby', heading.id);

    let saved = '';
    let canUndo = false;
    let answer = {};
    let asked = 0;

    const measured = () => ({
      project: activeId(),
      test: Number(test.value),
      ...(filament.selectedIndex < 0 ? {} : { filament: filament.value }),
      height: typed(height),
      top: top.checked,
      margin: typed(margin),
    });

    // `update`: everything under the fields follows them.
    async function update() {
      const turn = ++asked;
      height.disabled = top.checked;
      margin.disabled = top.checked;
      const next = await call('max_flow_result', measured());
      if (turn !== asked) return;
      answer = next;
      result.textContent = saved || answer.text;
      note.textContent = saved ? '' : answer.note || '';
      note.hidden = !note.textContent;
      const offered = !saved && Boolean(answer.most);
      if (!offered) most.checked = false;
      else mostText.textContent = answer.most;
      mostRow.hidden = !offered;
      const stock = answer.stock && !saved;
      if (!stock) name.value = '';
      else if (!name.value) name.value = answer.name;
      nameRow.hidden = !stock;
      save.disabled = !answer.ok || Boolean(saved);
      undo.hidden = !saved || !canUndo;
    }

    // Save waits for the answer to the last edit, so a press right after it
    // is not lost.
    let reading = Promise.resolve();
    const edited = () => { saved = ''; reading = attempt(update); };

    // The preset a first save made takes the other tests' results too.
    let made = '';
    const pick = () => {
      const at = names.indexOf(made || given.tests[Number(test.value)].goes_to);
      if (at >= 0) filament.selectedIndex = at;
    };

    // The page as the preset and the project now are.
    async function show(project) {
      if (project && project.id === activeId()) state.project = project;
      presetsByMachine.clear();
      await showSidebar();
      await refreshStrip();
    }

    async function keep() {
      await reading;
      if (save.disabled) return;
      const args = { ...measured(), most: most.checked, name: name.value };
      if (answer.replaces && !(await confirmBox(title, answer.replaces, t('Yes'), t('No')))) return;
      let done;
      try {
        done = await call('max_flow_save', args);
      } catch (error) {
        await inform(title, error.message);
        return;
      }
      saved = done.text;
      canUndo = done.undo;
      if (!names.includes(done.filament)) {
        names.push(done.filament);
        filament.append(el('option', { value: done.filament, textContent: done.filament }));
        filament.selectedIndex = names.length - 1;
        made = done.filament;
      }
      await update();
      await show(done.project);
      close.focus();
    }

    test.addEventListener('change', () => {
      pick();
      // What was measured on the other wall does not hold for this one.
      height.value = '';
      top.checked = false;
      edited();
    });
    filament.addEventListener('change', edited);
    for (const input of [height, margin]) input.addEventListener('input', edited);
    for (const box of [top, most]) box.addEventListener('change', edited);
    dialog.querySelector('form').addEventListener('submit', (event) => {
      event.preventDefault();
      attempt(keep);
    });
    undo.addEventListener('click', () => attempt(async () => {
      const done = await call('max_flow_undo', { project: activeId() });
      saved = '';
      canUndo = false;
      await update();
      await show(done.project);
    }));
    close.addEventListener('click', () => dialog.close());

    test.value = String(given.test);
    filament.selectedIndex = -1;
    pick();
    document.body.append(dialog);
    try {
      await update();
      const closed = new Promise((resolve) => { dialog.addEventListener('close', resolve, { once: true }); });
      dialog.showModal();
      height.focus();
      await closed;
    } finally {
      dialog.remove();
    }
  }

  return { open, typed };
})();
