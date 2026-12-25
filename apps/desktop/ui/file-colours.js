'use strict';

// "Obj file Import color" (ObjColorDialog.cpp): a model's file came with
// colours of its own; alike ones are put together, and each group is printed
// in a filament the project has or in a new one of that colour. The groups
// are the session's (src/api/file_colours.rs).

/* global t, fmt, el, call, attempt, state, brightness, Filaments */

window.FileColours = (() => {
  // The most filaments, with the new ones (`g_max_color`).
  const MOST = 16;
  // The longest side of a picture that is looked at: a triangle has the
  // colours of sixteen places on it.
  const LONGEST = 2048;
  const parts = {};
  let which = null;     // { project, object }
  let told = null;      // the session's answer for the count shown
  let given = [];       // for each group: a filament's number, a new one's colour, or 0
  let fresh = [];       // the colours of the filaments to add
  let asked = 0;
  let settle = null;

  const total = () => told.filaments.length + fresh.length;
  const numberOf = (one) => (typeof one === 'number' ? one : told.filaments.length + 1 + fresh.indexOf(one));
  const same = (a, b) => a.slice(0, 7).toUpperCase() === b.slice(0, 7).toUpperCase();

  // The filament that is just this colour, or 0.
  function having(colour) {
    const at = told.filaments.findIndex((held) => same(held, colour));
    if (at >= 0) return at + 1;
    return fresh.includes(colour) ? colour : 0;
  }

  function swatch(colour, text = '') {
    const shown = el('span', { className: 'swatch', textContent: text });
    if (colour) {
      shown.style.background = colour;
      shown.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
    }
    return shown;
  }

  function note(text) {
    parts.note.textContent = text ? t(text) : '';
    parts.note.className = text === TOO_MANY ? 'match-note' : 'hint';
  }
  const CHOSEN = 'Note: The color has been selected, you can choose OK \nto continue or manually adjust it.';
  const TOO_MANY = 'Warning: The count of newly added and \ncurrent extruders exceeds 16.';

  // "Color match": the filament that looks most like each.
  function match() {
    fresh = [];
    given = told.colours.map((group) => group.filament);
    note(CHOSEN);
    draw();
  }

  // "Append": a new filament for each.
  function append() {
    if (told.filaments.length + told.colours.length > MOST) {
      match();
      note(TOO_MANY);
      return;
    }
    fresh = [...new Set(told.colours.map((group) => group.colour))];
    given = told.colours.map((group) => group.colour);
    note(CHOSEN);
    draw();
  }

  function reset() {
    fresh = [];
    given = told.colours.map(() => 0);
    note('');
    draw();
  }

  // "Keep color": a new filament for this one.
  function keep(at) {
    const { colour } = told.colours[at];
    if (total() >= MOST) return void note(TOO_MANY);
    fresh.push(colour);
    given[at] = colour;
    note(CHOSEN);
    draw();
  }

  function row(group, at) {
    const name = `${t('Cluster colors')} ${at + 1}`;
    const select = el('select', { ariaLabel: `${t('Map Filament')}: ${group.colour}` },
      el('option', { value: '', textContent: '–', selected: given[at] === 0 }),
      ...told.filaments.map((colour, index) => el('option', {
        value: String(index + 1), selected: given[at] === index + 1,
        textContent: `${index + 1} ${Filaments.presetName(state.project, index) || ''}`.trim(),
      })),
      ...fresh.map((colour) => el('option', { value: colour, selected: given[at] === colour, textContent: `${numberOf(colour)} ${colour}` })));
    select.addEventListener('change', () => {
      const { value } = select;
      given[at] = value.startsWith('#') ? value : Number(value);
      draw();
    });
    const colour = typeof given[at] === 'string' ? given[at] : told.filaments[given[at] - 1];
    const keeps = having(group.colour) === 0
      ? el('button', { type: 'button', textContent: t('Keep color'), title: t('Add this cluster color as a new filament.') }) : null;
    keeps?.addEventListener('click', () => keep(at));
    return el('li', { ariaLabel: name },
      swatch(group.colour, ''),
      el('span', { className: 'colour-of' }, el('span', { textContent: group.colour }), el('span', { className: 'hint', textContent: `${(group.share * 100).toFixed(group.share < 0.1 ? 1 : 0)} %` })),
      keeps || el('span'),
      swatch(colour, colour ? String(numberOf(given[at])) : ''),
      select);
  }

  function draw() {
    parts.held.replaceChildren(...told.filaments.map((colour, at) => swatch(colour, String(at + 1))),
      ...fresh.map((colour) => swatch(colour, String(numberOf(colour)))));
    parts.rows.replaceChildren(...told.colours.map(row));
    parts.ok.disabled = given.includes(0);
  }

  // The groups anew, `count` of them, each with the filament nearest to it.
  async function group(count) {
    asked += 1;
    const mine = asked;
    parts.dialog.setAttribute('aria-busy', 'true');
    try {
      const answer = await call('file_colours', { ...which, count });
      if (mine !== asked || !answer) return;
      told = answer;
      match();
    } finally {
      if (mine === asked) parts.dialog.removeAttribute('aria-busy');
    }
  }

  // A picture of any kind the browser reads, as a PNG of its pixels; none
  // when it cannot.
  async function png(data) {
    let picture;
    try {
      picture = await createImageBitmap(new Blob([Uint8Array.from(atob(data), (byte) => byte.charCodeAt(0))]));
    } catch {
      return null;
    }
    const share = Math.min(1, LONGEST / Math.max(picture.width, picture.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(picture.width * share));
    canvas.height = Math.max(1, Math.round(picture.height * share));
    canvas.getContext('2d').drawImage(picture, 0, 0, canvas.width, canvas.height);
    picture.close();
    return canvas.toDataURL('image/png');
  }

  // Reads the pictures the file covers the object with, for the session.
  async function look() {
    for (let at = 0; ; at += 1) {
      const picture = await call('file_picture', { ...which, at });
      if (!picture) return;
      const data = picture.data && await png(picture.data);
      if (data) await call('file_picture_seen', { ...which, at, data });
    }
  }

  // What an object's file looked like, asked about; done or called off when
  // it comes back. Nothing for one whose file had no colours.
  async function ask(project, object) {
    which = { project, object };
    await look();
    const answer = await call('file_colours', which);
    if (!answer) return;
    told = answer;
    parts.count.max = String(told.most);
    parts.count.value = String(told.colours.length);
    parts.recommended.textContent = `(${told.most} ${t('Recommended ').trim()})`;
    parts.pictures.hidden = !told.pictures.length;
    parts.pictures.textContent = fmt(t('A picture on this model could not be read. What it covers keeps its material\'s colour: %1%'), told.pictures.join(', '));
    match();
    parts.dialog.showModal();
    await new Promise((done) => { settle = done; });
  }

  // Asks about each object that came with colours, but for those that were
  // there before (`had`, their numbers): they were asked about.
  async function check(had = []) {
    const project = state.project;
    for (const object of window.EdgeGL.editor.data()?.objects || []) {
      if (object.coloured && !had.includes(object.id)) await ask(project.id, object.id);
    }
  }

  async function take() {
    const used = fresh.filter((colour) => given.includes(colour));
    const filaments = given.map((one) => (typeof one === 'string' && !used.includes(one) ? 0 : one));
    const answer = await call('filament_edit', { ...which, op: 'file_colours', count: told.colours.length, filaments });
    if (answer.done !== null) window.EdgeGL.editor.take(answer);
    parts.dialog.close();
  }

  function init() {
    parts.count = el('input', { type: 'number', min: '1', step: '1', id: 'file-colours-count' });
    parts.recommended = el('span', { className: 'hint' });
    parts.held = el('div', { className: 'colour-held' });
    parts.rows = el('ul', { className: 'colour-rows' });
    parts.note = el('p', { className: 'hint', role: 'status' });
    parts.pictures = el('p', { className: 'match-note', hidden: true });
    parts.ok = el('button', { type: 'submit', className: 'primary', textContent: t('OK') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    const quick = (text, title, act) => {
      const button = el('button', { type: 'button', textContent: t(text), title: t(title) });
      button.addEventListener('click', act);
      return button;
    };
    const form = el('form', { method: 'dialog' },
      el('h2', { id: 'file-colours-title', textContent: t('Obj file Import color') }),
      el('div', { className: 'colour-count' }, el('label', { htmlFor: 'file-colours-count', textContent: t('Specify number of colors:') }), parts.count, parts.recommended),
      el('h3', { textContent: t('Current filament colors:') }), parts.held,
      el('div', { className: 'colour-head' }, el('h3', { textContent: t('Cluster colors') }), el('h3', { textContent: t('Map Filament') })),
      parts.rows,
      el('div', { className: 'colour-quick' }, el('span', { textContent: t('Quick set:') }),
        quick('Append', 'Add consumable extruder after existing extruders.', append),
        quick('Color match', 'Approximate color matching.', match),
        quick('Reset', 'Reset mapped extruders.', reset)),
      parts.note, parts.pictures,
      el('div', { className: 'dialog-foot' }, el('div', { className: 'grow' }), parts.ok, cancel));
    parts.dialog = el('dialog', { className: 'match-dialog colour-dialog' }, form);
    parts.dialog.setAttribute('aria-labelledby', 'file-colours-title');
    cancel.addEventListener('click', () => parts.dialog.close());
    parts.dialog.addEventListener('close', () => settle?.());
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      if (!parts.ok.disabled) attempt(take);
    });
    // Out of range it is put into it, as there.
    parts.count.addEventListener('change', () => {
      const count = Math.min(told.most, Math.max(1, Math.round(Number(parts.count.value)) || 1));
      parts.count.value = String(count);
      if (count !== told.colours.length) attempt(() => group(count));
    });
    document.body.append(parts.dialog);
  }

  return { init, check };
})();
