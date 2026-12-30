'use strict';

// What is asked before the SVG tool (svg.js) makes something: whether a
// drawing comes in as one part or as one for each of its shapes, which
// filament each of its colours has then (SvgSplitDialog.cpp), and what a
// simple shape is made of (SimpleShapeDialog.cpp). The sizes a shape is
// given are kept for the next one, as there. The drawings are taken apart
// and the shapes drawn by the session (src/api/svg/add.rs).

/* global t, fmt, el, listbox, remembered */

(() => {
  // `SimpleShapeType`, in its order, with the names the reference shows.
  const KINDS = [
    ['circle', t('Circle')], ['square', t('Square')], ['triangle', t('Triangle')], ['pentagon', t('Pentagon')],
    ['hexagon', t('Hexagon')], ['octagon', t('Octagon')], ['star', t('Star')], ['ring', t('Ring')],
  ];
  const ROUND = ['circle', 'ring'];
  const USUAL = { kind: 'circle', size: 10, depth: 1, points: 5, inner: 0.5, corner: 0 };

  // Opens a dialog made here and takes it off the page when it is closed;
  // answers what it returned, null for Escape and "Cancel".
  function shown(dialog, first = null) {
    document.body.append(dialog);
    return new Promise((resolve) => {
      dialog.returnValue = '';
      dialog.addEventListener('close', () => {
        dialog.remove();
        resolve(dialog.returnValue && dialog.returnValue !== 'cancel' ? dialog.returnValue : null);
      }, { once: true });
      dialog.showModal();
      if (first) first.focus();
    });
  }

  const cancel = (title = '') => el('button', { type: 'submit', value: 'cancel', formNoValidate: true, textContent: t('Cancel'), title });

  function swatch(colour) {
    const node = el('span', { className: 'swatch', ariaHidden: 'true' });
    if (colour) node.style.background = colour.slice(0, 7);
    return node;
  }

  // A list of the project's filaments with their colours, "Default" first.
  function filamentList(colours, chosen, label, title = '') {
    const select = el('select', { title });
    select.setAttribute('aria-label', label);
    select.append(new Option(t('Default'), '0'));
    colours.forEach((_, at) => select.append(new Option(fmt(t('Filament %d'), at + 1), String(at + 1))));
    select.value = String(Math.min(Math.max(chosen, 0), colours.length));
    // The one chosen shows its colour in the closed list as well.
    const face = swatch('');
    const follow = () => {
      const colour = colours[Number(select.value) - 1];
      face.style.background = colour ? colour.slice(0, 7) : '';
      face.classList.toggle('none', !colour);
    };
    follow();
    select.addEventListener('change', follow);
    const list = listbox(select, { decorate: (item, option) => {
      const mark = swatch(colours[Number(option.value) - 1]);
      mark.classList.toggle('none', option.value === '0');
      item.prepend(mark);
    } });
    list.title = title;
    return { select, node: el('span', { className: 'svg-filament' }, face, list) };
  }

  // ---- "Import SVG" (`ask_svg_drop_action`) ----

  // How a drawing comes in: { split, all }, or null when it is called off.
  // With `more`, whether the answer is for the others of this import too.
  async function askImport(name, more) {
    const all = el('input', { type: 'checkbox' });
    const choice = (value, label, text) => el('button', { type: 'submit', value, className: 'svg-choice' },
      el('strong', { textContent: label }), el('span', { textContent: text }));
    const answer = await shown(el('dialog', { className: 'svg-ask' }, el('form', { method: 'dialog' },
      el('h2', { textContent: t('Import SVG') }),
      el('p', { textContent: fmt(t('How should "%1%" be imported?'), name) }),
      choice('whole', t('SVG'), t('One part: all shapes of the SVG together, in one filament.')),
      choice('split', t('SVG (Split)'), t('One part per shape. Shapes painted later cut away what they cover, so the parts keep the picture; the colours of the SVG can get their own filaments.')),
      ...(more ? [el('label', { className: 'tick' }, all, el('span', { textContent: t('Use this answer for the other SVG files of this import') }))] : []),
      el('div', { className: 'row end' }, cancel()))));
    return answer && { split: answer === 'split', all: all.checked };
  }

  // ---- "Filaments of SVG colours" (`SvgSplitFilamentDialog`) ----

  // Which filament the parts of each colour are printed in: a number for
  // each, 0 for "Default" (all of them when it is called off, which is what
  // its button says). `look` describes the drawing and the filaments anew
  // (`svg_split`), `add` adds a filament of a colour to the project.
  async function askFilaments(look, add) {
    let info = await look();
    // What the person chose, by colour; the others have the nearest.
    const chosen = new Map();
    const rows = el('div', { className: 'svg-colours' });
    const adding = el('button', { type: 'button', textContent: t('Add filaments for unmatched colours'), title: t('Add a new filament of the colour for every colour without a close filament in the project.') });
    let lists = [];
    const unmatched = (at) => !info.colours[at].close && !chosen.has(at);
    const settle = () => { adding.disabled = !info.colours.some((_, at) => unmatched(at)); };
    const draw = () => {
      lists = [];
      rows.replaceChildren(...info.colours.flatMap((one, at) => {
        const area = `${one.area.toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} mm²`;
        const count = one.parts === 1 ? t('1 part') : fmt(t('%1% parts'), one.parts);
        const list = filamentList(info.filaments, chosen.has(at) ? chosen.get(at) : one.nearest, `${t('Filament')}: ${one.colour}`, t('Filament of the parts of this colour. By default the filament with the nearest colour.'));
        list.select.addEventListener('change', () => { chosen.set(at, Number(list.select.value)); settle(); });
        lists.push(list.select);
        return [
          swatch(one.colour),
          el('code', { textContent: one.colour }),
          el('span', { className: one.close ? 'quiet' : 'svg-far', textContent: `${count}, ${area}`, title: one.close ? '' : t('No filament of a close colour in the project') }),
          list.node,
        ];
      }));
      settle();
    };
    adding.addEventListener('click', async () => {
      adding.disabled = true;
      // One added may be close to the next colour too.
      for (let at = 0; at < info.colours.length; at += 1) {
        if (!unmatched(at)) continue;
        if (!await add(info.colours[at].colour)) break;
        info = await look();
      }
      draw();
    });
    draw();
    const answer = await shown(el('dialog', { className: 'svg-ask svg-split' }, el('form', { method: 'dialog' },
      el('h2', { textContent: t('Filaments of SVG colours') }),
      el('p', { textContent: fmt(t('"%1%" is split into %2% parts of %3% colours. Choose a filament for each colour.'), info.name || 'SVG', info.parts, info.colours.length) }),
      rows,
      el('div', { className: 'row' }, adding),
      el('div', { className: 'row end' },
        el('button', { type: 'submit', value: 'ok', className: 'primary', textContent: t('OK') }),
        cancel(t('Keep all parts on the default filament of the object'))))));
    return info.colours.map((_, at) => (answer ? Number(lists[at].value) : 0));
  }

  // ---- "Shape..." (`SimpleShapeDialog`) ----

  function kept() {
    try {
      return { ...USUAL, ...JSON.parse(remembered.get('simple-shape') || '{}') };
    } catch {
      return { ...USUAL };
    }
  }

  // What a shape is made of: { shape, filament, use_surface }, or null when
  // it is called off. `was` is the one that is changed; `colours` are the
  // project's filaments, none for a part that has no filament; `surface`
  // says whether there is one to follow; `draw` draws a shape
  // (`svg_shape`), `picture` makes a picture of it.
  async function askShape({ was = null, colours = null, filament = 0, surface = false, draw, picture }) {
    const start = was || kept();
    const field = (value, [min, max], step, title = '') => el('input', { type: 'number', min, max, step, value: Math.round(value * 1000) / 1000, required: true, title });
    const kind = el('select');
    kind.setAttribute('aria-label', t('Shape'));
    for (const [key, name] of KINDS) kind.append(new Option(name, key));
    kind.value = start.kind;
    const size = field(start.size, [0.5, 500], 'any', t('Width of the shape, the height follows its proportions. It can be changed later by the size in the SVG tool, also without keeping the ratio.'));
    const depth = field(start.depth, [0.05, 100], 'any', t('Height above the surface, or depth of the cut for negative volume.'));
    const points = field(start.points, [3, 24], 1);
    const inner = field(start.inner * 100, [5, 95], 1, t('Star: size of the inner corners, ring: size of the hole, relative to the outer size.'));
    const corner = field(start.corner, [0, 100], 'any');
    const row = (label, control, unit = '') => el('label', { className: 'svg-field', title: control.title || '' },
      el('span', { textContent: label }), el('span', control.type === 'number' ? { className: 'unit' } : {}, control, unit ? ` ${unit}` : ''));
    const ofStar = row(t('Points'), points);
    const ofInner = row(t('Inner size'), inner, '%');
    const ofCorner = row(t('Corner radius'), corner, 'mm');
    const own = colours && filamentList(colours, filament, t('Filament'));
    const follow = el('input', { type: 'checkbox', checked: true });
    const held = el('div', { className: 'svg-shape-picture' });
    const said = el('p', { className: 'quiet svg-shape-size' });
    const now = () => ({
      kind: kind.value,
      size: size.valueAsNumber,
      depth: depth.valueAsNumber,
      points: points.valueAsNumber,
      inner: inner.valueAsNumber / 100,
      corner: ROUND.includes(kind.value) ? 0 : corner.valueAsNumber,
    });
    // Only the last one asked for is shown.
    let asked = 0;
    const show = async () => {
      ofStar.hidden = kind.value !== 'star';
      ofInner.hidden = !['star', 'ring'].includes(kind.value);
      ofCorner.hidden = ROUND.includes(kind.value);
      // What is not shown does not hold "Add" back.
      points.disabled = ofStar.hidden;
      inner.disabled = ofInner.hidden;
      corner.disabled = ofCorner.hidden;
      asked += 1;
      const mine = asked;
      if ([size, depth, points, inner, corner].some((one) => !one.disabled && !one.checkValidity())) return;
      let made;
      try {
        made = await draw(now());
      } catch (error) {
        if (mine === asked) said.textContent = error.message;
        return;
      }
      if (mine !== asked) return;
      const image = picture(made.picture);
      const colour = own && colours[Number(own.select.value) - 1];
      if (image && colour) image.style.fill = colour.slice(0, 7);
      held.replaceChildren(...(image ? [image] : []));
      const mm = (value) => `${value.toLocaleString(undefined, { minimumFractionDigits: 3, maximumFractionDigits: 3 })}mm`;
      said.textContent = fmt(t('Size: %s x %s'), mm(made.size[0]), mm(made.size[1]));
    };
    for (const one of [size, depth, points, inner, corner]) one.addEventListener('input', show);
    kind.addEventListener('change', show);
    if (own) own.select.addEventListener('change', show);
    const form = el('form', { method: 'dialog' },
      el('h2', { textContent: was ? t('Edit shape') : t('Add shape') }),
      el('div', { className: 'svg-shape' },
        el('div', { className: 'svg-fields' },
          row(t('Shape'), listbox(kind)),
          row(t('Width'), size, 'mm'),
          row(t('Depth'), depth, 'mm'),
          ofStar, ofInner, ofCorner,
          ...(own ? [row(t('Filament'), own.node)] : []),
          ...(surface && !was ? [el('label', { className: 'tick', title: t('Wrap the shape onto the curved surface of the object instead of a flat plate.') }, follow, el('span', { textContent: t('Project onto surface') }))] : [])),
        el('div', { className: 'svg-shown' }, held, said)),
      el('div', { className: 'row end' },
        el('button', { type: 'submit', value: 'ok', className: 'primary', textContent: was ? t('Apply') : t('Add') }),
        cancel()));
    show();
    if (!await shown(el('dialog', { className: 'svg-ask svg-shape-dialog' }, form), size)) return null;
    const shape = now();
    // What its kind does not use stays as it was for the next one.
    if (Number.isNaN(shape.points)) shape.points = start.points;
    if (Number.isNaN(shape.inner)) shape.inner = start.inner;
    if (Number.isNaN(shape.corner)) shape.corner = start.corner;
    remembered.set('simple-shape', JSON.stringify({ ...shape, corner: ROUND.includes(shape.kind) ? start.corner : shape.corner }));
    return { shape, filament: own ? Number(own.select.value) : 0, use_surface: surface && follow.checked };
  }

  window.SvgAsk = { askImport, askFilaments, askShape, filamentList };
})();
