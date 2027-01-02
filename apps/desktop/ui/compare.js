'use strict';

// "Compare Slices" (SliceCompareFrame.cpp, CompareCanvas.cpp): two slices of
// this session, or G-code files, set against each other: what they come to,
// which settings and features are not the same, and layer by layer which
// lines. The session works all of it out (src/api/compare.rs); here it is
// shown.
//
// Loaded before app.js, whose helpers it uses when it runs, as costs.js.
const Compare = (() => {
  // What the pickers show, the newest first, and what is picked: ids.
  let kept = [];
  const picked = { a: null, b: null };
  let found = null;
  let row = -1;
  // The lines of the layer shown, and how they are looked at: pixels to a
  // millimetre, and where the bed's corner is.
  let lines = null;
  const view = { scale: 1, x: 0, y: 0, split: false, fitted: false };
  let asked = 0;
  let wired = false;

  const at = (id) => $(`compare-${id}`);
  const known = (id) => kept.some((one) => one.id === id);

  // ---- words and figures ----

  const time = (seconds) => {
    const whole = Math.round(Math.max(0, seconds));
    const [h, m, s] = [Math.floor(whole / 3600), Math.floor((whole % 3600) / 60), whole % 60];
    if (h) return `${h}h ${m}m`;
    return m ? `${m}m ${s}s` : `${s}s`;
  };
  const signedTime = (seconds) => {
    const whole = Math.round(seconds);
    return `${whole > 0 ? '+' : whole < 0 ? '-' : ''}${time(Math.abs(whole))}`;
  };
  // What rounds to nothing has no sign of its own.
  const more = (value, digits, unit = '') => {
    const shown = value.toFixed(digits);
    return `${value >= 0 || Number(shown) === 0 ? '+' : '-'}${shown.replace('-', '')}${unit}`;
  };

  // The reference's "P<plate> · <printer> · <time>", with the project where
  // slices of more than one are kept.
  function label(one) {
    if (one.file) return one.name || one.file;
    const projects = new Set(kept.filter((other) => !other.file).map((other) => other.project));
    return [`P${one.plate}`, projects.size > 1 ? one.name : null, one.printer, Prefs.clock(new Date(one.at), { seconds: true })]
      .filter(Boolean).join(' · ') || t('Untitled snapshot');
  }

  // ---- the pickers ----

  function fillPickers() {
    for (const side of ['a', 'b']) {
      const select = at(side);
      select.replaceChildren(
        el('option', { value: '', textContent: '', hidden: true }),
        ...kept.map((one) => el('option', { value: String(one.id), textContent: label(one), title: one.file || '' })),
        el('option', { value: 'browse', textContent: t('Browse...') }),
      );
      select.value = picked[side] === null ? '' : String(picked[side]);
    }
    at('hint').hidden = kept.filter((one) => !one.file).length >= 2;
  }

  async function pickSide(side) {
    const value = at(side).value;
    if (value !== 'browse') {
      picked[side] = Number(value);
      await recompute();
      return;
    }
    fillPickers();
    const path = await pick('compare');
    if (!path) return;
    try {
      const opened = await call('compare_open', { path });
      kept = opened.kept;
      picked[side] = opened.id;
    } catch (error) {
      await confirmBox(t('Slice Compare'), error.message || t('Failed to load the selected file.'), t('OK'), '');
      return;
    }
    // Another file may have gone to make room.
    for (const other of ['a', 'b']) if (!known(picked[other])) picked[other] = null;
    fillPickers();
    await recompute();
  }

  // The last two slices of the plate shown, else the last two of all: the
  // older as A.
  function lastTwo() {
    const slices = kept.filter((one) => !one.file);
    const project = state.project;
    const plate = Math.max(1, (project && project.plate) || 0);
    const here = slices.filter((one) => project && one.project === project.id && one.plate === plate);
    const [newer, older] = here.length >= 2 ? here : slices;
    if (older) { picked.a = older.id; picked.b = newer.id; }
  }

  // ---- what is found ----

  const pairRow = (name, [a, b], show, showMore) => el('tr', {},
    el('td', { textContent: name }), el('td', { className: 'num', textContent: show(a) }),
    el('td', { className: 'num', textContent: show(b) }), el('td', { className: 'num', textContent: showMore(b - a) }));

  function showStats() {
    if (!found) {
      at('stats').replaceChildren(el('tr', {}, el('td', { className: 'quiet', textContent: t('Select two snapshots to compare.') })));
      return;
    }
    const { seconds, grams, layers, fastest } = found.stats;
    const each = seconds.map((all, side) => (layers[side] ? all / layers[side] : 0));
    at('stats').replaceChildren(
      el('tr', {}, el('th', {}), el('th', { className: 'num', textContent: t('A') }), el('th', { className: 'num', textContent: t('B') }), el('th', { className: 'num', textContent: 'Δ' })),
      pairRow(t('Estimated Time'), seconds, time, signedTime),
      pairRow(t('Filament'), grams, (value) => `${value.toFixed(1)}g`, (value) => more(value, 1, 'g')),
      pairRow(t('Layers'), layers, String, (value) => more(value, 0)),
      pairRow(t('Max Speed'), fastest, (value) => `${value.toFixed(0)} mm/s`, (value) => more(value, 0, ' mm/s')),
      pairRow(t('Average Layer Time'), each, (value) => `${value.toFixed(1)}s`, (value) => more(value, 1, 's')),
    );
  }

  function showTables() {
    const value = (text) => {
      const long = text.length > 100;
      return el('td', { className: text ? 'value' : 'value na', textContent: text ? (long ? `${text.slice(0, 100)}…` : text) : t('(none)'), title: long ? text.slice(0, 2000) : '' });
    };
    at('settings').tBodies[0].replaceChildren(...(found ? found.settings : [])
      .map(([key, a, b]) => el('tr', {}, el('td', { className: 'value', textContent: key }), value(a), value(b))));
    at('features').tBodies[0].replaceChildren(...(found ? found.features : []).map((one) => el('tr', {},
      el('td', { textContent: one.feature }),
      el('td', { className: 'num', textContent: signedTime(one.seconds[1] - one.seconds[0]) }),
      el('td', { className: 'num', textContent: more(one.grams[1] - one.grams[0], 2, 'g') }),
      el('td', { className: 'num', textContent: time(one.seconds[1]) }))));
  }

  function showStatus() {
    const layer = found && found.layers[row];
    at('z').textContent = `${t('z=')}${layer ? layer.z.toFixed(2) : '--'}`;
    const strip = at('strip');
    strip.setAttribute('aria-valuemin', '1');
    strip.setAttribute('aria-valuemax', String(found ? found.layers.length : 1));
    strip.setAttribute('aria-valuenow', String(row + 1));
    strip.setAttribute('aria-valuetext', at('z').textContent);
    let said = '';
    if (layer) {
      if (found.layers.every((one) => one.keys.includes(null))) said = t('Layer heights differ — showing coincident layers only; see Settings/Feature tabs');
      else if (layer.keys[0] === null) said = t('Layer only in B');
      else if (layer.keys[1] === null) said = t('Layer only in A');
      else {
        said = `${t('Δt=')}${more(layer.seconds, 1, 's')}  ${t('Δe=')}${more(layer.grams, 2, 'g')}  ${t('overlap=')}${layer.overlap.toFixed(2)}`;
        if (layer.marks.length) said += `  [${layer.marks.join(', ')}]`;
      }
    }
    at('status').textContent = said;
  }

  async function recompute() {
    const turn = ++asked;
    found = null;
    lines = null;
    row = -1;
    if (picked.a !== null && picked.b !== null) {
      const answer = await call('compare', picked);
      if (turn !== asked) return;
      found = answer;
    }
    showStats();
    showTables();
    at('biggest').disabled = !found || found.biggest === null;
    if (found && found.layers.length) await showLayer(found.biggest ?? 0, true);
    else { showStatus(); drawStrip(); draw(); }
  }

  // The layer at `to` of all those compared, from the bed up; `fit` looks
  // at the whole of it.
  async function showLayer(to, fit = false) {
    if (!found) return;
    row = Math.max(0, Math.min(found.layers.length - 1, to));
    showStatus();
    drawStrip();
    if (fit) view.fitted = false;
    const turn = ++asked;
    const answer = await sendBytes('compare_lines', { ...picked, keys: found.layers[row].keys });
    // A slower answer for a layer left since is dropped.
    if (turn !== asked) return;
    const data = new DataView(answer);
    const counts = [4, 8, 12, 16].map((place) => data.getUint32(place, true));
    const floats = new Float32Array(answer.slice(20));
    lines = { reach: floats.subarray(0, 4), sets: [] };
    let from = 4;
    for (const count of counts) {
      lines.sets.push(floats.subarray(from, from + count * 4));
      from += count * 4;
    }
    draw();
  }

  // ---- what is drawn ----

  const token = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

  // A canvas made as fine as the screen; its size in the page's pixels.
  function ready(canvas) {
    const box = canvas.getBoundingClientRect();
    const fine = window.devicePixelRatio || 1;
    const [width, height] = [Math.max(1, Math.round(box.width * fine)), Math.max(1, Math.round(box.height * fine))];
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    const pen = canvas.getContext('2d');
    pen.setTransform(fine, 0, 0, fine, 0, 0);
    pen.clearRect(0, 0, box.width, box.height);
    return [pen, box.width, box.height];
  }

  function draw() {
    const [pen, width, height] = ready(at('canvas'));
    if (!lines) return;
    const pane = view.split ? width / 2 : width;
    if (!view.fitted) {
      const [x0, y0, x1, y1] = lines.reach;
      const room = 0.92;
      view.scale = Math.min(500, Math.max(0.01, Math.min((pane * room) / Math.max(1, x1 - x0), (height * room) / Math.max(1, y1 - y0))));
      view.x = pane / 2 - ((x0 + x1) / 2) * view.scale;
      view.y = height / 2 + ((y0 + y1) / 2) * view.scale;
      view.fitted = true;
    }
    const stroke = (set, colour, wide, shift) => {
      pen.beginPath();
      for (let i = 0; i < set.length; i += 4) {
        pen.moveTo(view.x + set[i] * view.scale + shift, view.y - set[i + 1] * view.scale);
        pen.lineTo(view.x + set[i + 2] * view.scale + shift, view.y - set[i + 3] * view.scale);
      }
      pen.strokeStyle = colour;
      pen.lineWidth = wide;
      pen.stroke();
    };
    const [both, moved, onlyA, onlyB] = lines.sets;
    const shared = (shift) => { stroke(both, token('--diff-both'), 1, shift); stroke(moved, token('--diff-moved'), 1, shift); };
    pen.lineCap = 'round';
    if (!view.split) {
      shared(0);
      stroke(onlyA, token('--diff-a'), 2, 0);
      stroke(onlyB, token('--diff-b'), 2, 0);
      return;
    }
    for (const [side, own] of [onlyA, onlyB].entries()) {
      pen.save();
      pen.beginPath();
      pen.rect(side * pane, 0, pane, height);
      pen.clip();
      shared(side * pane);
      stroke(own, token(side ? '--diff-b' : '--diff-a'), 2, side * pane);
      pen.restore();
      pen.fillStyle = token('--text-2');
      pen.font = `${Prefs.textPx('--size-label')}px ${token('--font-ui')}`;
      pen.fillText(t(side ? 'B' : 'A'), side * pane + 8, 18);
    }
    pen.fillStyle = token('--line-2');
    pen.fillRect(pane - 0.5, 0, 1, height);
  }

  // The strip beside the canvas: a mark for each layer that is not the
  // same, the bed at the bottom, and the layer shown.
  const heightOf = (index, count, height) => (count > 1 ? 1.5 + ((height - 3) * (count - 1 - index)) / (count - 1) : height / 2);

  function drawStrip() {
    const [pen, width, height] = ready(at('strip'));
    if (!found) return;
    const count = found.layers.length;
    const mark = (index, colour, thick, inset) => {
      pen.fillStyle = colour;
      pen.fillRect(inset, heightOf(index, count, height) - thick / 2, width - 2 * inset, thick);
    };
    const [changed, alone] = [token('--diff-b'), token('--diff-both')];
    for (const [index, layer] of found.layers.entries()) {
      if (layer.changed) mark(index, changed, 2, 4);
      else if (layer.keys.includes(null)) mark(index, alone, 2, 4);
    }
    if (row >= 0) mark(row, token('--accent'), 3, 0);
  }

  // ---- what is pressed ----

  function wire() {
    if (wired) return;
    wired = true;
    for (const side of ['a', 'b']) at(side).addEventListener('change', () => attempt(() => pickSide(side)));
    at('swap').addEventListener('click', () => attempt(async () => {
      [picked.a, picked.b] = [picked.b, picked.a];
      fillPickers();
      await recompute();
    }));
    const tabs = [...document.querySelectorAll('#compare [role="tab"]')];
    const show = (tab) => {
      for (const one of tabs) {
        const on = one === tab;
        one.setAttribute('aria-selected', String(on));
        one.tabIndex = on ? 0 : -1;
        $(one.getAttribute('aria-controls')).hidden = !on;
      }
    };
    for (const tab of tabs) {
      tab.addEventListener('click', () => show(tab));
      tab.addEventListener('keydown', (event) => {
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
        const other = tabs[1 - tabs.indexOf(tab)];
        show(other);
        other.focus();
      });
    }
    at('biggest').addEventListener('click', () => attempt(() => showLayer(found.biggest, true)));
    at('split').addEventListener('click', () => {
      view.split = !view.split;
      view.fitted = false;
      at('split').setAttribute('aria-pressed', String(view.split));
      draw();
    });

    const strip = at('strip');
    const step = (by) => { if (found) attempt(() => showLayer(row + by)); };
    const pickAt = (event) => {
      if (!found) return;
      const box = strip.getBoundingClientRect();
      const count = found.layers.length;
      const near = Math.round((count - 1) * (1 - (event.clientY - box.top - 1.5) / Math.max(1, box.height - 3)));
      const to = Math.max(0, Math.min(count - 1, near));
      if (to !== row) attempt(() => showLayer(to));
    };
    strip.addEventListener('pointerdown', (event) => { strip.setPointerCapture(event.pointerId); pickAt(event); });
    strip.addEventListener('pointermove', (event) => { if (strip.hasPointerCapture(event.pointerId)) pickAt(event); });
    strip.addEventListener('wheel', (event) => { event.preventDefault(); step(event.deltaY < 0 ? 1 : -1); }, { passive: false });
    strip.addEventListener('keydown', (event) => {
      const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1, PageUp: 10, PageDown: -10, Home: -Infinity, End: Infinity }[event.key];
      if (by === undefined || !found) return;
      event.preventDefault();
      step(by === Infinity ? found.layers.length : by === -Infinity ? -found.layers.length : by);
    });

    const canvas = at('canvas');
    const pane = () => (view.split ? canvas.clientWidth / 2 : canvas.clientWidth);
    canvas.addEventListener('wheel', (event) => {
      event.preventDefault();
      const [x, y] = [event.offsetX % pane(), event.offsetY];
      const [bedX, bedY] = [(x - view.x) / view.scale, (view.y - y) / view.scale];
      view.scale = Math.min(500, Math.max(0.01, view.scale * 1.0015 ** -event.deltaY));
      view.x = x - bedX * view.scale;
      view.y = y + bedY * view.scale;
      draw();
    }, { passive: false });
    canvas.addEventListener('pointerdown', (event) => canvas.setPointerCapture(event.pointerId));
    canvas.addEventListener('pointermove', (event) => {
      if (!canvas.hasPointerCapture(event.pointerId)) return;
      view.x += event.movementX;
      view.y += event.movementY;
      draw();
    });
    canvas.addEventListener('dblclick', () => { view.fitted = false; draw(); });
    new ResizeObserver(() => { if ($('compare').open) { draw(); drawStrip(); } }).observe(at('stage'));
    window.addEventListener('themechange', () => { if ($('compare').open) { draw(); drawStrip(); } });
  }

  // Opens the window; with `previous`, on the last two slices.
  async function open(previous = false) {
    wire();
    kept = (await call('compare_list')).kept;
    for (const side of ['a', 'b']) if (!known(picked[side])) picked[side] = null;
    if (previous) lastTwo();
    fillPickers();
    if (!$('compare').open) $('compare').showModal();
    await recompute();
  }

  return { open };
})();
