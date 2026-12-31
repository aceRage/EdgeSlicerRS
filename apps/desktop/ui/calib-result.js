'use strict';

// What a flow rate or a pressure advance test showed, saved into a filament
// preset (CalibrationWizardSavePage.cpp `CalibrationFlowCoarseSavePage`,
// `CalibrationFlowFineSavePage`): the block with the smoothest top surface
// or the best line's value. The session works out what is saved and writes
// the preset (src/api/max_flow/calibrated.rs). Opened from the Flow rate
// menu and from the pressure advance dialog ("Save result…").

/* global call, t, fmt, el, attempt, inform, activeId, state, showSidebar, refreshStrip, presetsByMachine, MaxFlow */

const CalibResult = (() => {
  // The Flow rate menu's tests, by its own names.
  const FLOW = [
    ['flow_pass1', 'Pass 1'], ['flow_pass2', 'Pass 2'],
    ['flow_yolo', 'YOLO (Recommended)'], ['flow_yolo_perfectionist', 'YOLO (perfectionist version)'],
  ];
  const FLOWS = { standard: 'Standard', high_flow: 'High flow' };

  function row(label, control) {
    return el('label', { className: 'calib-field' }, el('span', { textContent: label }), control);
  }
  const typing = () => el('input', { type: 'text', inputMode: 'decimal', autocomplete: 'off', spellcheck: false });

  // `advance`: a pressure advance's page, else a flow ratio's.
  async function open({ advance = false } = {}) {
    const title = advance ? t('Save pressure advance result') : t('Save flow rate result');
    const test = el('select', {}, ...FLOW.map(([id, name]) => el('option', { value: id, textContent: t(name) })));
    const filament = el('select');
    const flow = el('select');
    const flowRow = row(t('Nozzle flow'), flow);
    const from = typing();
    from.title = t("The filament's flow ratio when the test was printed.");
    const block = el('select');
    const value = typing();
    const now = el('p', { className: 'calib-note quiet' });
    const result = el('p', { className: 'flow-result' });
    result.setAttribute('role', 'status');
    const name = el('input', { type: 'text', autocomplete: 'off', spellcheck: false });
    const nameRow = row(t('Stock preset, save as'), name);
    const undo = el('button', { type: 'button', textContent: t('Undo'), hidden: true });
    const save = el('button', { type: 'submit', value: 'save', className: 'primary', textContent: t('Save') });
    const close = el('button', { type: 'button', textContent: t('Close') });
    const heading = el('h2', { id: 'calib-result-title', textContent: title });
    const dialog = el('dialog', { className: 'calib-dialog flow-dialog' }, el('form', { method: 'dialog' },
      heading,
      el('div', { className: 'flow-measured' },
        ...(advance ? [] : [row(t('Test'), test)]),
        row(t('Save to filament'), filament), flowRow,
        ...(advance ? [row(t('Pressure advance'), value)] : [
          row(t('Flow ratio of the test'), from),
          row(t('Fill in the value above the block with smoothest top surface'), block),
        ])),
      result, now, nameRow,
      el('div', { className: 'row end' }, undo, save, close)));
    dialog.setAttribute('aria-labelledby', heading.id);

    let page = {};
    let saved = '';
    let canUndo = false;
    let asked = 0;
    // What was typed or chosen, over what the preset gives.
    let own = {};
    let blocksOf = '';

    const args = () => ({
      project: activeId(),
      test: advance ? 'pressure_advance' : test.value,
      ...(filament.value ? { filament: filament.value } : {}),
      ...own,
    });
    const options = (list, chosen) => list.map((each) => el('option', { value: each, textContent: each, selected: each === chosen }));

    async function update() {
      const turn = ++asked;
      const next = await call('calibrated', args());
      if (turn !== asked) return;
      page = next;
      filament.replaceChildren(...options(page.filaments, page.filament));
      flow.replaceChildren(...page.flows.map((id) => el('option', { value: id, textContent: t(FLOWS[id] || id), selected: id === page.flow })));
      flowRow.hidden = page.flows.length < 2;
      if (!advance) {
        if (own.from === undefined && !saved) from.value = page.from ?? '';
        if (blocksOf !== test.value) {
          blocksOf = test.value;
          // As on the tiles: the YOLO tests' are steps of the ratio itself.
          block.replaceChildren(el('option', { value: '', textContent: '' }), ...page.blocks.map((each) => el('option', { value: String(each), textContent: String(each) })));
        }
      }
      if (saved) result.textContent = saved;
      else if (!page.ok) result.textContent = '';
      else result.textContent = advance ? `${t('Pressure advance')}: ${page.value}` : fmt(t('flow ratio : %s '), page.value);
      now.textContent = saved ? '' : [page.now && fmt(t('The preset has %1% now.'), page.now), page.note].filter(Boolean).join('\n');
      now.hidden = !now.textContent;
      const stock = page.stock && !saved;
      if (!stock) name.value = '';
      else if (!name.value) name.value = page.name;
      nameRow.hidden = !stock;
      save.disabled = !page.ok || Boolean(saved);
      undo.hidden = !saved || !canUndo;
    }

    // Save waits for the answer to the last edit.
    let reading = Promise.resolve();
    const edited = () => { saved = ''; reading = attempt(update); };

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
      let done;
      try {
        done = await call('calibrated_save', { ...args(), name: name.value });
      } catch (error) {
        await inform(title, error.message);
        return;
      }
      saved = done.text;
      canUndo = done.undo;
      // It stands on the preset it is in, and what was measured is done with:
      // the same block again would change the ratio a second time.
      filament.replaceChildren(...options([done.filament], done.filament));
      own = {};
      block.value = '';
      value.value = '';
      await update();
      if (!advance) from.value = page.from ?? '';
      await show(done.project);
      close.focus();
    }

    test.addEventListener('change', () => { delete own.block; edited(); });
    // Another preset, or the other flow, has a ratio of its own.
    filament.addEventListener('change', () => { delete own.from; delete own.flow; name.value = ''; edited(); });
    flow.addEventListener('change', () => { delete own.from; own.flow = flow.value; edited(); });
    block.addEventListener('change', () => {
      if (block.value === '') delete own.block; else own.block = Number(block.value);
      edited();
    });
    from.addEventListener('input', () => { own.from = MaxFlow.typed(from) ?? 0; edited(); });
    value.addEventListener('input', () => { own.value = MaxFlow.typed(value); edited(); });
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

    document.body.append(dialog);
    try {
      await update();
      const closed = new Promise((resolve) => { dialog.addEventListener('close', resolve, { once: true }); });
      dialog.showModal();
      (advance ? value : test).focus();
      await closed;
    } finally {
      dialog.remove();
    }
  }

  return { open };
})();
