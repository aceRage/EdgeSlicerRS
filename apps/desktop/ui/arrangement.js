'use strict';

// "Filament arrangement..." of a printer with a left and a right nozzle
// (DualNozzleSliceDialog.cpp): a column for each nozzle, the filaments of
// the plate in them to drag across, and the AMS slot each prints from. The
// session works all of it out (api/arrangement.rs); the window holds the
// answer it is on, and hands it back with what was done to it.
const Arrangement = (() => {
  let dialog = null;
  let now = null;       // the session's last answer
  let args = null;      // { project, plate }
  let asked = 0;        // the last question; answers of those before are late
  let held = null;      // the filament being dragged
  let timer = null;

  const button = (textContent, onclick, more = {}) => {
    const node = el('button', { type: 'button', textContent, ...more });
    node.addEventListener('click', onclick);
    return node;
  };

  async function ask(act) {
    const number = ++asked;
    const answer = await call('arrangement', { ...args, map: now.map, trays: now.trays, none: now.none, act });
    if (number !== asked || !dialog.open) return;
    if (!answer) { dialog.close('cancel'); return; }
    if (JSON.stringify(answer) === JSON.stringify(now)) return;
    now = answer;
    draw();
  }
  const act = (what) => attempt(() => ask(what));

  // The printer may report another spool while the window is open.
  function look() {
    if (held !== null || dialog.querySelector('[aria-expanded="true"]')) return;
    ask().catch(() => {});
  }

  function chip(own) {
    const side = now.sides[own.side - 1];
    const name = `${t('Filament')} ${own.filament}`;
    const swatch = el('span', { className: 'swatch', textContent: own.filament });
    swatch.style.background = own.colour;
    swatch.style.color = brightness(own.colour) > 0.55 ? '#1c2026' : '#ffffff';
    const slots = el('select');
    slots.setAttribute('aria-label', `${name}: ${t('Slot')}`);
    slots.append(new Option(now.synced ? t('No AMS slot') : t('Printer not synced'), ''));
    // One of the other side, taken over from an older arrangement, as well.
    const chosen = own.slot && own.slot.join();
    const offered = side.trays.slice();
    if (chosen && !offered.some((tray) => tray.at.join() === chosen)) {
      offered.push(now.sides[2 - own.side].trays.find((tray) => tray.at.join() === chosen) || { at: own.slot, name: `${own.slot[0]}-${own.slot[1] + 1}`, type: '' });
    }
    for (const tray of offered) slots.append(new Option(`${tray.name} ${tray.type}`.trim(), tray.at.join()));
    slots.value = chosen || '';
    slots.disabled = !now.synced;
    slots.addEventListener('change', () => act({ slot: own.filament, at: slots.value ? slots.value.split(',').map(Number) : null }));
    const list = listbox(slots, {
      decorate: (row, option) => {
        const tray = offered.find((one) => one.at.join() === option.value);
        if (tray && tray.colour) row.prepend(el('span', { className: 'swatch', style: `background:${tray.colour}` }));
      },
    });
    const other = 3 - own.side;
    const across = button(own.side === 1 ? '→' : '←', () => act({ move: own.filament, side: other }), { className: 'icon tool', title: own.side === 1 ? t('Move to the right extruder') : t('Move to the left extruder') });
    across.setAttribute('aria-label', `${name}: ${across.title}`);
    const node = el('div', { className: `arrange-chip${own.off[own.side - 1] ? ' wrong' : ''}`, draggable: true, title: t('Drag to the other extruder') },
      swatch, el('div', {}, el('div', { textContent: own.type }), list), across);
    node.dataset.filament = own.filament;
    node.addEventListener('dragstart', (event) => {
      held = own.filament;
      event.dataTransfer.setData('text/plain', String(own.filament));
      event.dataTransfer.effectAllowed = 'move';
      node.classList.add('held');
    });
    node.addEventListener('dragend', () => { held = null; node.classList.remove('held'); });
    return node;
  }

  function column(side, at) {
    const own = now.filaments.filter((one) => one.side === at + 1);
    const node = el('section', { className: 'arrange-side' },
      el('h3', {}, el('span', { textContent: side.title }), el('span', { textContent: side.nozzles || '' })),
      ...(own.length ? own.map(chip) : [el('p', { className: 'none', textContent: t('No filament - drop one here') })]));
    node.setAttribute('aria-label', side.title);
    const mine = () => held !== null && !own.some((one) => one.filament === held);
    node.addEventListener('dragover', (event) => {
      if (!mine()) return;
      event.preventDefault();
      node.classList.add('over');
    });
    node.addEventListener('dragleave', (event) => { if (!node.contains(event.relatedTarget)) node.classList.remove('over'); });
    node.addEventListener('drop', (event) => {
      if (!mine()) return;
      event.preventDefault();
      const filament = held;
      held = null;
      act({ move: filament, side: at + 1 });
    });
    return node;
  }

  function draw() {
    // Where the keys were, to be there again.
    const focus = document.activeElement && document.activeElement.closest('.arrange-chip');
    const line = (textContent, className) => el('p', { textContent, className });
    dialog.querySelector('h2').textContent = now.title;
    dialog.querySelector('.why').textContent = now.why;
    const status = dialog.querySelector('.status');
    status.textContent = now.status;
    status.className = `status quiet${now.synced ? ' synced' : ''}`;
    const swap = button('⇄', () => act('swap'), { className: 'icon tool arrange-swap', title: t('Swap the two extruders') });
    swap.setAttribute('aria-label', swap.title);
    dialog.querySelector('.arrange-sides').replaceChildren(column(now.sides[0], 0), swap, column(now.sides[1], 1));
    dialog.querySelector('.said').replaceChildren(
      ...now.wrong.map((text) => line(text, 'error')),
      ...(now.unknown ? [line(now.unknown, 'error')] : []),
      ...[now.hint, ...now.said].filter(Boolean).map((text) => line(text, 'warn')),
    );
    dialog.querySelector('.back').hidden = !now.arranged;
    dialog.querySelector('.primary').disabled = now.wrong.length > 0;
    if (focus) {
      const again = dialog.querySelector(`.arrange-chip[data-filament="${focus.dataset.filament}"] .tool`);
      if (again) again.focus();
    }
  }

  function build() {
    dialog = el('dialog', { id: 'arrange-dialog' });
    const title = el('h2', { id: 'arrange-title' });
    dialog.setAttribute('aria-labelledby', title.id);
    const form = el('form', { method: 'dialog' }, title,
      el('p', { className: 'why' }), el('p', { className: 'status quiet' }),
      el('div', { className: 'arrange-sides' }), el('div', { className: 'said' }),
      el('p', { className: 'quiet', textContent: t('Drag a filament to the other extruder, or use its arrow. Pick the AMS slot it prints from.') }),
      el('div', { className: 'row end' },
        button(t('Auto'), () => act('auto'), { title: t("Pre-fill from the printer's spools by colour and type (check the result)") }),
        button(t('Use automatic grouping'), () => dialog.close('free'), { className: 'back' }),
        el('span', { className: 'spring' }),
        button(t('Cancel'), () => dialog.close('cancel')),
        button(t('Confirm & Slice'), () => dialog.close('ok'), { className: 'primary' })));
    form.addEventListener('submit', (event) => event.preventDefault());
    dialog.append(form);
    document.body.append(dialog);
  }

  // Shows the window of a plate; whether it was confirmed, or given back to
  // the automatic grouping.
  async function open(project, plate) {
    const first = await call('arrangement', { project: project.id, plate });
    if (!first) {
      say(t('Nothing to slice.'), true);
      return false;
    }
    if (!dialog) build();
    args = { project: project.id, plate: first.plate };
    now = first;
    asked += 1;
    held = null;
    draw();
    timer = setInterval(look, 2000);
    try {
      await modal(dialog);
    } finally {
      clearInterval(timer);
    }
    const free = dialog.returnValue === 'free';
    if (!free && dialog.returnValue !== 'ok') return false;
    if (!state.project || state.project.id !== project.id) return false;
    return Boolean(await window.EdgeGL.editor.commit({ op: 'plate_arrange', plate: first.plate, ...(free ? { map: null } : { map: now.map, trays: now.trays }) }));
  }

  // The window of the plate shown, then its slice.
  async function again() {
    const project = state.project;
    if (!await open(project, project.plate ?? undefined)) return;
    await refreshProject();
    if (!state.project.sliced && !slicingNow()) await slice(false);
  }

  return {
    again,

    // Before a slice the person asked for: every plate of it that was
    // arranged and is not as it was confirmed any more is shown. Whether to
    // go on.
    async settled(project, all) {
      const which = all ? { all: true } : { plate: project.plate ?? undefined };
      for (;;) {
        const due = await call('arrangement_due', { project: project.id, ...which });
        if (!due) return true;
        if (!await open(project, due.plate)) return false;
      }
    },

    // Its entry in the menu of "Slice plate".
    entry() {
      const project = state.project;
      if (!project || project.empty || project.preview_only || !((state.settled || {}).nozzles || {}).sides) return [];
      return [[t('Filament arrangement...'), () => attempt(again)]];
    },
  };
})();
