// "Color Pattern...": bands of an object by height (HeightPatternDialog.cpp,
// GUI_ObjectHeightPattern.cpp; settings/color_pattern.rs). The window stays
// beside the scene, which shows the bands over the object while it is open;
// the session works them out as it is filled in. Each change of the project
// is one `scene_edit`, so one step of the undo history.
(function () {
  const GL = window.EdgeGL;
  const TITLE = t('Color Pattern');
  const FIRST = {
    layers: false, start: 2, band: 10, gap: 10, gap_uses: 0, gap_filament: 0, sequence_gap: 10, sequence_gap_uses: 0, sequence_gap_filament: 0,
    repeat: 3, to_top: false, snap: true, sequence: [1, 2],
  };
  // The window: its objects, the pattern it changes (none for a new one),
  // what is typed and what the session made of it.
  let open = null;
  // What the session last said of the project's patterns, and of which scene.
  let known = { scene: null, objects: new Map() };
  let cube = null;

  const data = () => GL.edit && GL.edit.data();
  const commit = (args) => GL.edit.commit(args);
  const css = ([r, g, b]) => `rgb(${Math.round(r * 255)}, ${Math.round(g * 255)}, ${Math.round(b * 255)})`;
  const tone = (filament) => GL.Scene.filamentColour(data().colours, filament);
  const ask = (args) => call('color_pattern', { project: activeId(), ...args });

  // ---- the window ----

  // The other objects on the plate shown, for "All objects on this plate".
  function neighbours() {
    const scene = data();
    const at = open.objects.map((id) => scene.objects.findIndex((object) => object.id === id));
    const plates = new Set(scene.placings.filter((placing) => placing.object === at[0]).map((placing) => placing.plate));
    const beside = scene.placings.filter((placing) => plates.has(placing.plate) && !at.includes(placing.object));
    return [...new Set(beside.map((placing) => scene.objects[placing.object].id))];
  }

  const targets = () => [...open.objects.slice(1), ...(open.all.checked ? neighbours() : [])];
  const typed = () => ({ object: open.objects[0], pattern: open.pattern, input: open.input, objects: targets() });

  function chip(filament, title, act) {
    const node = el('button', { type: 'button', className: 'band-chip', textContent: String(filament), title, ariaLabel: title });
    const colour = tone(filament);
    node.style.background = css(colour);
    node.style.color = 0.299 * colour[0] + 0.587 * colour[1] + 0.114 * colour[2] > 0.55 ? '#1c2026' : '#ffffff';
    node.addEventListener('click', act);
    return node;
  }

  function sequence() {
    const { input, nodes } = open;
    nodes.sequence.replaceChildren(...input.sequence.map((filament, at) => chip(filament, `${t('Click to remove filament')} ${filament}`, () => {
      input.sequence.splice(at, 1);
      changed();
      const next = nodes.sequence.children[Math.min(at, input.sequence.length - 1)];
      (next || nodes.palette.firstChild).focus();
    })));
    if (!input.sequence.length) nodes.sequence.append(el('span', { className: 'set-note', textContent: t('Click a filament below to add it') }));
  }

  // The object from the bed up, each band in its filament's colour, and
  // the bands' heights beside it, the topmost first.
  function strip(answer) {
    const { strip: node, bands } = open.nodes;
    node.replaceChildren(...answer.made.map((band) => {
      const piece = el('i', { className: band.gap ? 'gap' : '', title: `${band.low.toFixed(2)} - ${band.high.toFixed(2)} ${t('mm')}` });
      piece.style.background = css(tone(band.filament));
      piece.style.bottom = `${(100 * band.low) / answer.top}%`;
      piece.style.height = `${(100 * (band.high - band.low)) / answer.top}%`;
      return piece;
    }));
    const only = answer.made.filter((band) => !band.gap);
    bands.replaceChildren(...only.map((band, at) => {
      const swatch = el('span', { className: 'swatch' });
      swatch.style.background = css(tone(band.filament));
      const cut = answer.clipped && at === only.length - 1;
      return el('li', {}, swatch, el('span', { textContent: String(band.filament) }),
        el('span', { className: 'heights', textContent: `${band.low.toFixed(2)} - ${band.high.toFixed(2)} ${t('mm')}` }),
        cut ? el('span', { className: 'set-note', textContent: t('cut short by the top') }) : '');
    }).reverse());
  }

  function shown() {
    const { input, nodes, answer } = open;
    for (const unit of nodes.units) unit.textContent = input.layers ? t('layers') : t('mm');
    nodes.repeat.disabled = input.to_top;
    nodes.gapFilament.hidden = input.gap_uses !== 2;
    nodes.sequenceGapFilament.hidden = input.sequence_gap_uses !== 2;
    if (!answer) return;
    strip(answer);
    nodes.top.textContent = `${answer.top.toFixed(2)} ${t('mm')}`;
    nodes.summary.textContent = answer.summary || '';
    nodes.changes.textContent = answer.changes || '';
    nodes.notes.textContent = [...answer.notes, answer.edits].filter(Boolean).join(' ');
    nodes.wrong.textContent = answer.problem || answer.clash || '';
    nodes.apply.textContent = answer.clash ? t('Replace and apply') : t('Apply');
    nodes.apply.disabled = Boolean(answer.problem);
    GL.edit.stage.frame();
  }

  async function changed() {
    sequence();
    shown();
    const held = open;
    const order = ++held.asked;
    const answer = await ask(typed());
    if (open !== held || order !== held.asked) return;
    held.answer = answer;
    shown();
  }

  function hide() {
    if (!open) return;
    open.node.remove();
    open = null;
    GL.edit.stage.frame();
  }

  async function apply() {
    const args = typed();
    // What was typed last is what is asked of.
    const answer = await ask(args);
    if (!open || answer.problem) return;
    if (answer.ask && !(await confirmBox(TITLE, answer.ask, t('Yes'), t('No')))) return;
    if (!(await commit({ op: 'pattern_set', ...args }))) return;
    remembered.set('color-pattern', JSON.stringify(args.input));
    hide();
  }

  function make(objects, pattern, input, answer) {
    const nodes = { units: [] };
    const change = (act) => () => { act(); attempt(changed); };
    const number = (key, label, title, whole = false) => {
      const field = el('input', { type: 'number', min: whole ? '1' : '0', step: whole ? '1' : 'any', value: String(input[key]), title });
      field.addEventListener('input', change(() => { input[key] = field.value.trim() === '' ? null : Number(field.value); }));
      const unit = el('span', {});
      if (whole) unit.textContent = t('x sequence'); else nodes.units.push(unit);
      return [el('label', { title }, el('span', { textContent: label }), el('span', { className: 'unit' }, field, unit)), field];
    };
    const tick = (label, title, on, act) => {
      const box = el('input', { type: 'checkbox', checked: on });
      box.addEventListener('change', change(() => act(box.checked)));
      return [el('label', { className: 'tick', title }, box, el('span', { textContent: label })), box];
    };
    const choice = (label, title, options, value, act) => {
      const select = el('select', { title });
      select.setAttribute('aria-label', label);
      select.append(...options.map(([key, text]) => new Option(text, String(key))));
      select.value = String(value);
      select.addEventListener('change', change(() => act(Number(select.value))));
      return [listbox(select), select];
    };
    const filaments = Array.from({ length: answer.filaments }, (_, at) => at + 1);
    // What a gap prints with, and the filament where it is a fixed one.
    const uses = (key, label) => {
      const title = t('What this kind of gap prints with. The object\'s own filament writes nothing for the gaps, so it adds the fewest filament changes. "Cycle through the sequence" steps through the sequence one entry per gap (separately from the bands) and avoids the filament of the band below and above the gap when it can; with only 1-2 filaments a match cannot be avoided.');
      const [which, picked] = choice(`${label}: ${t('Filament')}`, title, filaments.map((filament) => [filament, String(filament)]), input[`${key}_filament`] || 1, (value) => { input[`${key}_filament`] = value; });
      const [mode] = choice(label, title, [[0, t('Object\'s own filament')], [1, t('Cycle through the sequence')], [2, t('A fixed filament')]], input[`${key}_uses`], (value) => {
        input[`${key}_uses`] = value;
        if (value === 2) input[`${key}_filament`] = Number(picked.value) || 1;
      });
      return [el('div', { className: 'pattern-row', title }, el('span', { textContent: label }), mode, which), which];
    };
    const button = (label, act, more = {}) => {
      const node = el('button', { type: 'button', textContent: label, ...more });
      node.addEventListener('click', act);
      return node;
    };

    const [units] = choice(t('Units'), t('Enter the start, band height and gap in millimetres or in layers of this object.'), [[0, t('Millimetres')], [1, t('Layers')]], input.layers ? 1 : 0, (value) => { input.layers = value === 1; });
    const [snap] = tick(t('Snap to layers'), t('Move every band edge to the nearest layer boundary, so a band starts and ends on a whole layer. The snapped values are what is stored; the live result below shows them.'), input.snap, (on) => { input.snap = on; });
    const [start] = number('start', t('Start at'), t('Height of the bottom of the first band, measured from the bottom of the object.'));
    const [band] = number('band', t('Band height'), t('How tall each coloured band is.'));
    const [gap] = number('gap', t('Filament gap'), t('The distance between the top of one band and the bottom of the next one inside one pass over the filament sequence (F1 | gap | F2 | gap | F3). 0 = no filament gap.'));
    const [sequenceGap] = number('sequence_gap', t('Sequence gap'), t('The distance between the last band of one repetition of the sequence and the first band of the next (... F3 | sequence gap | F1 ...). Used instead of the filament gap at that boundary. 0 = no sequence gap.'));
    const [repeat, repeatField] = number('repeat', t('Repeat sequence'), t('How many times the whole filament sequence is repeated. Every repetition uses every filament in the sequence, in order, so 5 filaments repeated 3 times make 15 bands. Only the top of the object can cut the last repetition short.'), true);
    const [toTop] = tick(t('Repeat to the top'), '', input.to_top, (on) => { input.to_top = on; });
    const [gapRow, gapFilament] = uses('gap', t('Filament gap uses'));
    const [sequenceGapRow, sequenceGapFilament] = uses('sequence_gap', t('Sequence gap uses'));
    const [all, allBox] = tick('', t('Put the same pattern on every object on this plate. Each object gets its own copy, worked out against its own height and layers.'), false, () => {});
    Object.assign(nodes, {
      repeat: repeatField, gapFilament, sequenceGapFilament,
      sequence: el('div', { className: 'band-chips' }),
      palette: el('div', { className: 'band-chips' }, ...filaments.map((filament) => chip(filament, `${t('Add filament')} ${filament}`, change(() => { input.sequence.push(filament); })))),
      strip: el('div', { className: 'pattern-strip' }), bands: el('ol', { className: 'pattern-bands' }), top: el('span', { className: 'set-note' }),
      summary: el('p', { className: 'pattern-summary' }), changes: el('p', {}), notes: el('p', { className: 'set-note' }), wrong: el('p', { className: 'pattern-wrong' }),
      apply: el('button', { type: 'submit', className: 'primary', textContent: t('Apply') }),
    });
    nodes.wrong.setAttribute('role', 'status');
    nodes.strip.setAttribute('aria-hidden', 'true');
    const node = el('form', { className: 'overlay pattern-panel', id: 'color-pattern', noValidate: true },
      el('header', {}, el('h3', { id: 'pattern-title', textContent: pattern ? t('Edit Color Pattern') : TITLE }), el('span', { className: 'set-note', textContent: answer.name, title: answer.name })),
      el('div', { className: 'pattern-body' },
        el('div', { className: 'pattern-fields' },
          el('div', { className: 'pattern-row' }, el('span', { textContent: t('Units') }), units, snap),
          el('div', { className: 'pattern-grid' }, start, band, gap, sequenceGap, repeat, toTop),
          gapRow, sequenceGapRow,
          el('div', { className: 'pattern-row' }, el('span', { textContent: t('Sequence'), title: t('(used in this order; the whole sequence is repeated)') }), nodes.sequence,
            el('span', { className: 'pattern-order' }, button(t('Reverse'), change(() => input.sequence.reverse())), button(t('Clear'), change(() => { input.sequence.length = 0; })))),
          el('div', { className: 'pattern-row' }, el('span', { textContent: t('Add filament') }), nodes.palette),
          all),
        el('div', { className: 'pattern-side' }, nodes.top, el('div', {}, nodes.strip, nodes.bands))),
      el('div', { className: 'pattern-said' }, nodes.summary, nodes.changes, nodes.notes, nodes.wrong,
        el('p', { className: 'set-note', textContent: t('A band prints with its filament for every part of the object inside it, replacing the part\'s own filament. Painted faces keep their paint.') })),
      el('footer', {}, el('span', { className: 'grow' }), button(t('Cancel'), hide), nodes.apply));
    node.setAttribute('role', 'dialog');
    node.setAttribute('aria-labelledby', 'pattern-title');
    node.addEventListener('keydown', (event) => {
      // Its keys are not the scene's.
      event.stopPropagation();
      if (event.key === 'Escape') { event.preventDefault(); hide(); }
    });
    node.addEventListener('submit', (event) => { event.preventDefault(); if (!nodes.apply.disabled) attempt(apply); });
    $('stage').append(node);
    open = { objects, pattern, input, answer, nodes, node, all: allBox, asked: 0, scene: data() };
    const beside = pattern ? 0 : neighbours().length;
    all.hidden = !beside;
    all.lastChild.textContent = fmt(t('All objects on this plate (%d more)'), beside);
  }

  // What was typed last, where it still fits the project.
  function last(filaments) {
    let kept = null;
    try { kept = JSON.parse(remembered.get('color-pattern')); } catch { /* none */ }
    const input = { ...FIRST, ...(kept || {}) };
    input.sequence = (Array.isArray(input.sequence) ? input.sequence : []).filter((filament) => filament >= 1 && filament <= filaments);
    if (!input.sequence.length) input.sequence = filaments > 1 ? [1, 2] : [1];
    for (const key of ['gap', 'sequence_gap']) if (input[`${key}_filament`] > filaments) Object.assign(input, { [`${key}_filament`]: 0, [`${key}_uses`]: 0 });
    return input;
  }

  // Opens the window for these objects, the first of them the one shown, or
  // for a pattern the one object has.
  async function show(objects, pattern = null) {
    hide();
    const answer = await ask(pattern ? { object: objects[0], pattern } : { object: objects[0], input: FIRST });
    const input = pattern ? answer.input : last(answer.filaments);
    make([...objects], pattern, input, answer);
    await changed();
    open.node.querySelector('.unit input').select();
  }

  // ---- the object list ----

  async function reset(object, pattern) {
    const answer = await ask({ object, pattern, reset: true });
    if (answer.problem) { await inform(TITLE, answer.problem); return; }
    if (answer.ask && !(await confirmBox(TITLE, answer.ask, t('Yes'), t('No')))) return;
    await commit({ op: 'pattern_reset', object, pattern });
  }

  function menu(x, y, object, pattern) {
    showMenu(x, y, [
      [t('Edit...'), () => attempt(() => show([object], pattern.id))],
      [t('Reset edited bands'), () => attempt(() => reset(object, pattern.id)), { disabled: pattern.well }],
      [t('Detach (keep the ranges as plain height ranges)'), () => commit({ op: 'pattern_detach', object, pattern: pattern.id })],
      null,
      [t('Remove'), () => commit({ op: 'pattern_remove', object, pattern: pattern.id })],
    ]);
  }

  // Asks how the patterns of the scene shown stand; the list is drawn again
  // where that is news.
  async function reread() {
    const scene = data();
    if (known.scene === scene) return;
    known = { scene, objects: new Map() };
    if (!scene || !scene.objects.some((object) => object.patterns)) return;
    const answer = await call('color_patterns', { project: activeId() });
    if (known.scene !== scene) return;
    known.objects = new Map(answer.objects.map((object) => [object.id, object.patterns]));
    GL.objects.render();
  }

  // The bands drawn over an object: the window's, else those of the pattern
  // selected in the list (`show_height_pattern_overlay`).
  function bandsShown() {
    if (open) return { object: open.objects[0], made: (open.answer && open.answer.made) || [] };
    const row = GL.objects && GL.objects.range;
    const pattern = row && row.pattern && (known.objects.get(row.object) || []).find((held) => held.id === row.pattern);
    return pattern ? { object: row.object, made: pattern.made } : null;
  }

  // Seen through, as the C++'s (`hpo_slabs`).
  function draw(frame) {
    const shown = data() && bandsShown();
    if (!shown || !shown.made.length) return;
    const r = GL.edit.stage.renderer;
    if (!cube) {
      const points = [];
      for (let axis = 0; axis < 3; axis += 1) {
        for (const side of [0, 1]) {
          const normal = [0, 0, 0];
          normal[axis] = side ? 1 : -1;
          const corner = (u, v) => { const at = [0, 0, 0]; at[axis] = side; at[(axis + 1) % 3] = u; at[(axis + 2) % 3] = v; return at; };
          const ring = side ? [[0, 0], [1, 0], [1, 1], [0, 0], [1, 1], [0, 1]] : [[0, 0], [1, 1], [1, 0], [0, 0], [0, 1], [1, 1]];
          for (const [u, v] of ring) points.push([corner(u, v), normal]);
        }
      }
      cube = r.meshFromPoints(points);
    }
    const scene = data();
    const at = scene.objects.findIndex((object) => object.id === shown.object);
    r.blend(true);
    for (const placing of scene.placings) {
      if (placing.object !== at || !placing.box) continue;
      const [low, high] = placing.box;
      const wide = 1;
      for (const band of shown.made) {
        const matrix = [high[0] - low[0] + 2 * wide, 0, 0, 0, 0, high[1] - low[1] + 2 * wide, 0, 0, 0, 0, band.high - band.low, 0, low[0] - wide, low[1] - wide, low[2] + band.low, 1];
        r.drawMesh(cube, frame, matrix, { tint: [...tone(band.filament), 0.4] });
      }
    }
    r.blend(false);
  }

  window.ColorPattern = {
    show: (objects) => attempt(() => show(objects)),
    menu,
    draw,
    patterns: (object) => known.objects.get(object) || [],
    edit: (object, pattern) => attempt(() => show([object], pattern)),
    // Whatever changed what is selected or the scene.
    refresh() {
      const scene = data();
      if (open && open.scene !== scene) {
        open.scene = scene;
        const there = scene && open.objects.every((id) => scene.objects.some((object) => object.id === id));
        const still = there && (!open.pattern || (scene.objects.find((object) => object.id === open.objects[0]).patterns));
        if (still) attempt(changed); else hide();
      }
      attempt(reread);
    },
    // A project was opened: what of its patterns no longer fits it
    // (`check_height_patterns_after_load`).
    async check() {
      const scene = await call('color_patterns', { project: activeId() }).catch(() => null);
      if (!scene || !scene.unfit) return;
      if (!scene.stale.length) { await inform(TITLE, scene.unfit); return; }
      if (!(await confirmBox(TITLE, scene.unfit, t('Yes'), t('No')))) return;
      for (const { object, pattern } of scene.stale) await reset(object, pattern);
    },
  };
})();
