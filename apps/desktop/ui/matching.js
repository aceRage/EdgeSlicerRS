'use strict';

// "Color Mixing Match" (MixedFilamentBatchDialog.cpp): every colour of the
// project printed by the filaments chosen here, alone or mixed. The session
// finds the mixes (`src/api/matching.rs`) as soon as the choice changes, so
// there is no "Start Matching" to press; "Confirm" makes them, one step of the
// history.
//
// Loaded before app.js, whose helpers it uses when it runs, as mixed.js.
const Matching = (() => {
  const ARROW = 'M3,8h9M9,4.5l3.5,3.5l-3.5,3.5';
  let asked = 0;             // the last match asked for
  let mode = 'auto';
  let palette = [];          // the official filaments' colours, for "Auto"
  let slots = [];            // which of them each of the four is
  let loaded = new Set();    // the project's filaments chosen for "Manual"
  let good = false;          // whether what is shown can be taken over

  const parts = {};

  // What the session is asked with.
  const choice = () => (mode === 'auto'
    ? { mode, colours: slots.map((at) => palette[at].colour) }
    : { mode, filaments: [...loaded].sort((a, b) => a - b) });

  function swatch(colour, text = '') {
    const node = el('span', { className: 'swatch', textContent: text });
    node.style.background = colour;
    node.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
    return node;
  }

  // The rows of "Color Mapping": the project's colour, and what prints it.
  function show(answer) {
    parts.rows.replaceChildren(...answer.rows.map((row) => {
      const grade = row.distance < 4 ? t('Good') : row.distance < 8 ? t('Fair') : t('Poor');
      const made = row.parts.map(([filament]) => filament).join(' + ');
      const shares = row.parts.length > 1 ? row.parts.map(([, share]) => share).join(' : ') : '';
      return el('li', {
        className: 'match-row',
        title: fmt(t('Color Difference: %s (ΔE=%.1f)').replace('%.1f', '%s'), grade, row.distance.toFixed(1)),
      },
      swatch(row.colour), svg(ARROW), swatch(row.looks),
      el('span', { className: 'match-made', textContent: made }),
      el('span', { className: 'mix-how', textContent: shares }),
      el('span', { className: `match-grade${row.distance < 4 ? '' : ' far'}`, textContent: grade }));
    }));
    const bare = mode === 'auto' && slots.some((at) => !palette[at].preset);
    const uneven = answer.rows.filter((row) => row.uneven).map((row) => row.from.join(', '));
    parts.said.textContent = answer.left ? t('Color mapping list limit reached (max 64 colors). Excess colors will be removed.')
      : answer.over ? t('Filament color limit reached (64 colors). Colors over the limit have been removed.')
        : uneven.length ? fmt(t('The mix ratios for %s in the Color Mapping list are outside the recommended ranges. Adjust the mix ratios manually for better results.'), uneven.join(', '))
          : bare ? t('Official Full Spectrum filaments are not configured. Configured filaments will be used instead. Once the official filaments are added, the previously selected filaments can be replaced in the filament list without affecting the color mixing match result.') : '';
    parts.said.hidden = !parts.said.textContent;
  }

  async function match() {
    asked += 1;
    const mine = asked;
    parts.ok.disabled = true;
    parts.dialog.setAttribute('aria-busy', 'true');
    try {
      const answer = await call('filament_match', { project: state.project.id, ...choice() });
      if (mine !== asked) return;
      good = !answer.error;
      parts.error.textContent = answer.error || '';
      parts.error.hidden = good;
      if (good) show(answer);
      else parts.rows.replaceChildren();
      parts.ok.disabled = !good;
    } finally {
      if (mine === asked) parts.dialog.removeAttribute('aria-busy');
    }
  }

  // "Filament Setup": four of the official colours, or which of the loaded.
  function setup() {
    for (const button of parts.modes.children) button.setAttribute('aria-pressed', String(button.dataset.mode === mode));
    const project = state.project;
    if (mode === 'auto') {
      parts.setup.replaceChildren(...slots.map((held, slot) => {
        const select = el('select', { ariaLabel: fmt(t('Filament %d'), slot + 1) },
          ...palette.map((entry, at) => el('option', { value: String(at), textContent: entry.name, selected: at === held })));
        const shown = swatch(palette[held].colour, String(slot + 1));
        select.addEventListener('change', () => {
          slots[slot] = Number(select.value);
          setup();
          attempt(match);
        });
        return el('label', { className: 'match-slot', title: palette[held].family }, shown, select);
      }));
      return;
    }
    parts.setup.replaceChildren(...Array.from({ length: project.filament_count }, (_, at) => {
      const number = at + 1;
      const box = el('input', { type: 'checkbox', checked: loaded.has(number) });
      box.addEventListener('change', () => {
        if (box.checked) loaded.add(number); else loaded.delete(number);
        attempt(match);
      });
      const name = Filaments.presetName(project, at) || fmt(t('Filament %d'), number);
      return el('label', { className: 'match-slot' }, box, swatch(project.colours[at] || '#808080', String(number)), el('span', { textContent: name }));
    }));
  }

  function tell(text) {
    parts.tell.querySelector('p').textContent = text;
    parts.tell.showModal();
  }

  async function open() {
    const project = state.project;
    if (!project) return;
    if (!window.EdgeGL.editor.data()?.objects.length) return void tell(t('No model detected. Import a multi-color model to continue.'));
    if (project.filament_count < 2) return void tell(t('Color Mixing Match is unavailable when only one filament is added to Filament Management.'));
    const answer = await call('filament_match', { project: project.id, mode: 'palette' });
    palette = answer.palette;
    slots = answer.slots;
    loaded = new Set(Array.from({ length: project.filament_count }, (_, at) => at + 1));
    const auto = palette.length >= 4;
    mode = auto ? 'auto' : 'manual';
    const [first] = parts.modes.children;
    first.disabled = !auto;
    first.title = auto ? t('Automatically select an official filament set for color mixing match. Two-color ratios: 15%–85%; three-color ratios: 15%–70%.')
      : t('Automatic color mixing matching is not supported for the current nozzle diameter. Please use manual matching or replace with a smaller-size nozzle.');
    parts.rows.replaceChildren();
    parts.said.hidden = true;
    setup();
    parts.dialog.showModal();
    await match();
  }

  async function take() {
    const answer = await call('filament_edit', { project: state.project.id, op: 'match', ...choice() });
    parts.dialog.close();
    if (answer.done !== null) window.EdgeGL.editor.take(answer);
  }

  function init() {
    const way = (name, text, title) => {
      const button = el('button', { type: 'button', textContent: t(text), title: t(title) });
      button.dataset.mode = name;
      button.addEventListener('click', () => {
        mode = name;
        setup();
        attempt(match);
      });
      return button;
    };
    parts.modes = el('div', { className: 'segmented', role: 'group', ariaLabel: t('Match Mode') },
      way('auto', 'Auto', 'Auto'), way('manual', 'Manual', 'Manually select filaments from the current list for color mixing.'));
    parts.setup = el('div', { className: 'match-setup' });
    parts.rows = el('ul', { className: 'match-rows' });
    parts.said = el('p', { className: 'match-note', role: 'status', hidden: true });
    parts.error = el('p', { className: 'error', role: 'alert', hidden: true });
    parts.ok = el('button', { type: 'submit', className: 'primary', textContent: t('Confirm') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    const form = el('form', { method: 'dialog' },
      el('h2', { id: 'match-title', textContent: t('Color Mixing Match') }),
      parts.modes,
      el('h3', { textContent: t('Filament Setup') }), parts.setup,
      el('h3', { textContent: t('Color Mapping') }), parts.rows,
      parts.said,
      el('div', { className: 'dialog-foot' }, el('div', { className: 'grow' }, parts.error), parts.ok, cancel));
    parts.dialog = el('dialog', { className: 'match-dialog' }, form);
    parts.dialog.setAttribute('aria-labelledby', 'match-title');
    cancel.addEventListener('click', () => parts.dialog.close());
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      if (good && !parts.ok.disabled) attempt(take);
    });
    const got = el('button', { type: 'submit', className: 'primary', textContent: t('Got it') });
    parts.tell = el('dialog', { className: 'match-dialog' }, el('form', { method: 'dialog' }, el('h2', { textContent: t('Color Mixing Match') }), el('p'), el('div', { className: 'dialog-foot' }, el('div', { className: 'grow' }), got)));
    document.body.append(parts.dialog, parts.tell);
    // Two colours that run into one.
    $('match-open').append(svg('M6,8m-4.2,0a4.2,4.2 0 1,0 8.4,0a4.2,4.2 0 1,0 -8.4,0M10,8m-4.2,0a4.2,4.2 0 1,0 8.4,0a4.2,4.2 0 1,0 -8.4,0'));
    $('match-open').title = `${t('Color Mixing Match')}\n${t('Automatically calculate the color mixing scheme that best matches the original model colors and complete color mapping.\nNote:\n1. Color mixing match is based on the official recommended filaments. The matched colors may differ from the original model.\n2. The order of the Color Mapping list may differ from that of the Color Mixing list.')}`;
    $('match-open').addEventListener('click', () => attempt(open));
  }

  return { init };
})();
