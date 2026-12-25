'use strict';

// "Gradient" and "Pattern" of "Color Painting"'s "Airbrush"
// (GLGizmoMmuSegmentationAirbrush.cpp `airbrush_render_fill_panel`,
// `airbrush_fill_press`, `render_airbrush_cursor`): a drag from where a
// gradient begins to where it ends, or a pattern under the brush or over
// the whole part. The session lays it on the part's field and bakes it
// (api/paint/spray/fill.rs). Added to `GL.painter` (paint.js).
(function (GL) {
  const M = GL.math;
  const { painter } = GL;

  // The kinds as `FillKind` writes them, and what the panel calls them.
  const GRADIENTS = [
    ['linear', t('Linear'), t('Drag across the part from where the first stop goes to where the last stop goes.')],
    ['radial', t('Radial'), t('Drag out from the centre: the first stop is at the centre, the last at the end of the drag, measured over the surface. Before the first stop and past the last one the colour is solid.')],
    ['z', t('Along Z'), t("Drag up or down the part to set the heights of the first and last stops. A click without a drag uses the part's whole height.")],
  ];
  const PATTERNS = [['noise', t('Noise')], ['speckle', t('Speckle')], ['camo', t('Camo')], ['marble', t('Marble')]];
  const MODES = [['spray', t('Spray')], ['gradient', t('Gradient')], ['pattern', t('Pattern')]];
  const AREAS = [
    ['brush', t('Brush area'), t('Only the brush radius around the cursor gets it, softened at the rim by Hardness, and only the side facing you. A radial gradient stays inside the circle of the drag.')],
    ['part', t('Whole part'), t('Covers the whole part, front and back.')],
  ];
  // Each setting's limits; the shares in percent, as the panel shows them.
  const LIMITS = {
    scale: { min: 1, max: 100, step: 0.5 },
    contrast: { min: 0, max: 4, step: 0.05 },
    octaves: { min: 1, max: 8, step: 1 },
    amount: { min: 0, max: 100, step: 1 },
    opacity: { min: 1, max: 100, step: 1 },
    seed: { min: 0, max: 999999 },
  };
  const MAX_STOPS = 6;
  // From this number on a block shows what letting go would lay (fill.rs
  // SHOWN).
  const SHOWN = 0x40000000;
  // The balls at a drag's ends, the one of the brush, and of a radial
  // gradient's reach.
  const BALLS = { end: [0, 0, 0, 0.7], over: [0, 0, 0, 0.5], brush: [0, 0, 0, 0.14], reach: [0, 0, 0, 0.1] };

  Object.assign(painter, {
    // What it is set to, kept from one start of the app to the next as the
    // reference keeps it (`AirbrushFillRecipe::from_string`).
    fill() {
      if (this.fillKept) return this.fillKept;
      const fill = { mode: 'spray', gradient: 'linear', pattern: 'noise', stops: [{ filament: 1, at: 0 }, { filament: 2, at: 1 }], scale: 8, contrast: 1, octaves: 4, amount: 30, seed: 1, opacity: 100, area: 'brush' };
      const read = Object.fromEntries((Prefs.get('airbrush_fill') || '').split(';').map((item) => item.split('=')).filter((pair) => pair.length === 2));
      const stops = (read.stops || '').split(',').map((stop) => stop.split('@').map(Number)).filter((stop) => stop.length === 2 && stop.every(Number.isFinite));
      const gradient = GRADIENTS.some(([kind]) => kind === read.kind);
      if (stops.length >= 2 && (gradient || PATTERNS.some(([kind]) => kind === read.kind))) {
        const number = (key, per = 1) => {
          const value = per * parseFloat(read[key]);
          if (Number.isFinite(value)) fill[key] = Math.min(LIMITS[key].max, Math.max(LIMITS[key].min, value));
        };
        fill[gradient ? 'gradient' : 'pattern'] = read.kind;
        fill.stops = stops.slice(0, MAX_STOPS).map(([filament, at]) => ({ filament: Math.max(0, Math.round(filament)), at: Math.min(1, Math.max(0, at)) }));
        for (const key of ['scale', 'contrast', 'octaves', 'seed']) number(key);
        number('amount', 100);
        number('opacity', 100);
        fill.area = read.area === 'brush' ? 'brush' : 'part';
      }
      this.fillKept = fill;
      return fill;
    },

    // As the reference writes it (`to_string`); where it is dragged is the
    // session's to say. A filament the project has no more is the first.
    recipe(kind) {
      const fill = this.fill();
      const six = (value) => String(Number(value.toPrecision(6)));
      const count = this.host.filamentCount();
      const stops = fill.stops.map(({ filament, at }) => `${filament > count ? 1 : filament}@${six(at)}`).join(',');
      return `kind=${kind};stops=${stops};start=0,0,0;end=0,0,0;up=0,0,1;scale=${six(fill.scale)};contrast=${six(fill.contrast)};octaves=${Math.round(fill.octaves)};amount=${six(fill.amount / 100)};seed=${Math.round(fill.seed)};opacity=${six(fill.opacity / 100)}${fill.area === 'brush' ? ';area=brush;radius=4;hardness=0.5;facing=0,0,0' : ''}`;
    },

    // The kind a press lays, null for a spray.
    filling() {
      const fill = this.fill();
      return fill.mode === 'spray' ? null : fill[fill.mode];
    },

    keepFill() {
      const kind = this.filling();
      const text = kind && this.recipe(kind);
      if (text && Prefs.get('airbrush_fill') !== text) Prefs.set('airbrush_fill', text).catch((error) => this.host.say(error.message, true));
    },

    // Pressed at (x, y): a gradient begins there, or a pattern is painted
    // on from there.
    pressFill(stroke, x, y) {
      stroke.air = true;
      stroke.fill = { start: null, end: null };
      if (this.open.unfilled) { this.open.unfilled = null; this.panel(); }
      const args = { recipe: this.recipe(this.filling()), brush: this.brush() };
      this.queue(async () => {
        const answer = await this.send({ op: 'spray_fill', ray: this.rayAt(x, y), ...args });
        stroke.painted = Boolean(answer && answer.fill);
        if (!stroke.painted) return;
        stroke.fill.start = answer.hit.point;
        this.fillMoved(stroke, answer);
      });
    },

    moveFill(stroke, x, y) {
      this.queue(async () => {
        if (!stroke.painted) return;
        const answer = await this.send({ op: 'spray_fill_move', ray: this.rayAt(x, y) });
        if (answer && answer.fill) this.fillMoved(stroke, answer);
      }, true);
    },

    fillMoved(stroke, { fill, hit }) {
      stroke.fill.end = hit.point;
      const open = this.open;
      if (open && fill.unfilled && open.unfilled !== fill.unfilled) { open.unfilled = fill.unfilled; this.panel(); }
    },

    // An answer to a gradient's or a pattern's event: what it showed before
    // goes, and its colours are these.
    takeFill(open, answer) {
      if (answer.fill === undefined && answer.unfilled === undefined) return;
      for (const [key, block] of open.sprays) {
        if (Number(key.split(':')[1]) < SHOWN) continue;
        this.stage.renderer.drop(block);
        open.sprays.delete(key);
      }
      if (answer.fill) this.sprayColours(open, answer.fill);
      if (answer.unfilled !== undefined) open.unfilled = answer.unfilled;
    },

    // The balls of `render_airbrush_cursor`, and the way of the drag drawn
    // through the object.
    drawFill(frame) {
      const { radius } = this.air();
      const r = this.stage.renderer;
      const brushed = this.fill().area === 'brush';
      const radial = this.filling() === 'radial';
      const end = Math.min(1.5, Math.max(0.4, 0.2 * radius));
      const ball = (at, size, tint) => r.drawMesh(this.sphere(), frame, M.chain(M.translation(...at), M.scaling(size, size, size)), { tint });
      const held = this.stroke && this.stroke.fill;
      const painted = brushed && this.fill().mode === 'pattern';
      if (held && held.start && !painted) {
        const far = M.length(M.sub(held.end, held.start));
        r.blend(true);
        ball(held.start, end, BALLS.end);
        if (far > 0) ball(held.end, end, BALLS.end);
        if (radial) {
          if (far > 0) ball(held.start, far, BALLS.reach);
        } else if (brushed) {
          ball(held.start, radius, BALLS.reach);
          if (far > 0) ball(held.end, radius, BALLS.reach);
        }
        r.blend(false);
        if (far > 0) {
          const { gl } = r;
          const line = r.lines([...held.start, ...held.end]);
          gl.disable(gl.DEPTH_TEST);
          r.drawLines(line, M.multiply(frame.projection, frame.view), [1, 1, 1, 1], 1.5);
          gl.enable(gl.DEPTH_TEST);
          r.drop(line);
        }
        return;
      }
      if (!this.hit) return;
      r.blend(true);
      if (brushed && !radial) ball(this.hit.point, radius, BALLS.brush);
      else ball(this.hit.point, end, BALLS.over);
      r.blend(false);
    },

    choices(list, chosen, label, choose) {
      const { el } = this.host;
      const node = el('div', { className: 'joined segmented paint-choices', role: 'group' });
      node.setAttribute('aria-label', label);
      for (const [key, name, title = ''] of list) {
        const button = el('button', { type: 'button', textContent: name, title });
        button.setAttribute('aria-pressed', String(key === chosen));
        button.addEventListener('click', () => { if (key !== chosen) choose(key); });
        node.append(button);
      }
      return node;
    },

    // What a press does.
    modeRow() {
      return this.choices(MODES, this.fill().mode, t('Airbrush'), (mode) => {
        this.fill().mode = mode;
        if (this.open) this.open.unfilled = null;
        this.panel();
        this.stage.frame();
      });
    },

    // The colours of the ramp as they come out, a camouflage's in bands.
    ramp() {
      const project = this.host.project();
      const open = this.open;
      const own = open.parts.length ? open.parts[0].filament : 1;
      const count = this.host.filamentCount();
      const fill = this.fill();
      const stops = [...fill.stops].sort((a, b) => a.at - b.at).map(({ filament, at }) => {
        const colour = GL.Scene.filamentColour(project.colours, filament > count ? 1 : filament || Math.max(1, own));
        return { colour: `rgb(${colour.slice(0, 3).map((c) => Math.round(c * 255)).join(',')})`, at };
      });
      const hard = this.filling() === 'camo';
      const parts = hard
        ? stops.map(({ colour }, at) => `${colour} ${(100 * at) / stops.length}% ${(100 * (at + 1)) / stops.length}%`)
        : stops.map(({ colour, at }) => `${colour} ${100 * at}%`);
      return `linear-gradient(to right, ${parts.join(', ')})`;
    },

    fillRows(field) {
      const { open } = this;
      const { el } = this.host;
      const fill = this.fill();
      const kind = this.filling();
      const slide = (label, key, unit, title = '') => {
        const row = field(label, LIMITS[key], key, unit, null, { title, of: fill });
        row.addEventListener('change', () => { if (key === 'octaves') fill.octaves = Math.round(fill.octaves); this.keepFill(); });
        return row;
      };
      const row = (label, control, title = '') => el('div', { className: 'paint-row', title }, el('span', { className: 'edit-label', textContent: label }), control);
      const button = (label, title, go) => {
        const node = el('button', { type: 'button', textContent: label, title });
        node.addEventListener('click', go);
        return node;
      };
      const changed = () => { this.keepFill(); this.panel(); this.stage.frame(); };
      const rows = [];
      if (fill.mode === 'gradient') {
        rows.push(this.choices(GRADIENTS, kind, t('Gradient'), (next) => { fill.gradient = next; changed(); }));
      } else {
        const choose = el('select', {});
        choose.setAttribute('aria-label', t('Pattern'));
        for (const [key, name] of PATTERNS) choose.append(el('option', { value: key, textContent: name, selected: key === kind }));
        choose.addEventListener('change', () => { fill.pattern = choose.value; changed(); });
        const seed = el('input', { type: 'number', min: String(LIMITS.seed.min), max: String(LIMITS.seed.max), step: '1', value: String(Math.round(fill.seed)) });
        seed.setAttribute('aria-label', t('Pattern seed'));
        const sow = (value) => {
          if (Number.isFinite(value)) fill.seed = Math.min(LIMITS.seed.max, Math.max(LIMITS.seed.min, Math.round(value)));
          changed();
        };
        seed.addEventListener('change', () => sow(Number(seed.value)));
        rows.push(
          row(t('Pattern'), choose, t('Brush area: paint the pattern where you drag, like the spray. Whole part: click to cover the part. Camo gives each colour one hard-edged band.')),
          slide(t('Scale'), 'scale', 'mm', t("The size of the pattern's features, in mm on the printed part.")),
          slide(t('Contrast'), 'contrast', ''));
        if (kind === 'noise' || kind === 'marble') rows.push(slide(t('Detail'), 'octaves', ''));
        if (kind === 'speckle') rows.push(slide(t('Amount'), 'amount', '%'));
        rows.push(row(t('Pattern seed'), el('span', { className: 'paint-pick' }, el('span', { className: 'unit' }, seed),
          button(t('New pattern'), '', () => sow(1 + Math.floor(Math.random() * LIMITS.seed.max))))));
      }
      rows.push(row(t('Apply to'), this.choices(AREAS, fill.area, t('Apply to'), (area) => { fill.area = area; changed(); })));
      if (fill.area === 'brush') rows.push(...this.brushRows(field, kind === 'radial'));
      rows.push(el('hr', {}), el('h4', { textContent: t('Colours') }), this.stopRows(changed));
      rows.push(slide(t('Strength'), 'opacity', '%', t('100% replaces what is sprayed on the part; less lays the gradient or pattern over it as a glaze.')));
      if (open.air && open.air.filled) {
        rows.push(el('div', { className: 'paint-foot' }, button(t('Re-apply last'), t("Applies each part's last gradient or pattern again, with the settings it was made with."),
          () => this.queue(() => this.bake('spray_fill_again')))));
      }
      if (open.unfilled) rows.push(el('p', { className: 'warn', role: 'status', textContent: fmt(t('Not applied: %1%'), open.unfilled) }));
      return rows;
    },

    // The stops of the ramp: a filament, or the part's own colour, at a
    // place along it.
    stopRows(changed) {
      const { el } = this.host;
      const fill = this.fill();
      const project = this.host.project();
      const count = this.host.filamentCount();
      const own = Math.max(1, this.open.parts.length ? this.open.parts[0].filament : 1);
      const ramp = el('div', { className: 'paint-ramp' });
      ramp.style.background = this.ramp();
      const list = el('div', { className: 'paint-stops' }, ramp);
      fill.stops.forEach((stop, at) => {
        const shown = stop.filament > count ? 1 : stop.filament;
        const swatch = el('span', { className: 'paint-stop-swatch' });
        swatch.style.setProperty('--swatch', `rgb(${GL.Scene.filamentColour(project.colours, shown || own).slice(0, 3).map((c) => Math.round(c * 255)).join(',')})`);
        const choose = el('select', {});
        const name = `${t('Colours')} ${at + 1}`;
        choose.setAttribute('aria-label', name);
        choose.append(el('option', { value: '0', textContent: t('Part colour'), selected: shown === 0 }));
        for (let filament = 1; filament <= count; filament += 1) choose.append(el('option', { value: String(filament), textContent: fmt(t('Filament %d'), filament), selected: filament === shown }));
        choose.addEventListener('change', () => { stop.filament = Number(choose.value); changed(); });
        const place = el('input', { type: 'number', min: '0', max: '100', step: '1', value: String(Math.round(100 * stop.at)) });
        place.setAttribute('aria-label', `${name} %`);
        place.addEventListener('change', () => {
          const value = Number(place.value);
          if (Number.isFinite(value)) stop.at = Math.min(1, Math.max(0, value / 100));
          changed();
        });
        const row = el('div', { className: 'paint-stop-row' }, swatch, choose, el('span', { className: 'unit' }, place, ' %'));
        if (fill.stops.length > 2) {
          const remove = el('button', { type: 'button', className: 'icon tool', title: t('Remove') });
          remove.setAttribute('aria-label', `${t('Remove')} ${at + 1}`);
          remove.append(this.icon('M4 4l8 8M12 4l-8 8'));
          remove.addEventListener('click', () => { fill.stops.splice(at, 1); changed(); });
          row.append(remove);
        }
        list.append(row);
      });
      if (fill.stops.length < MAX_STOPS) {
        const more = el('button', { type: 'button', textContent: t('Add colour') });
        more.addEventListener('click', () => {
          // Room at the end.
          const n = fill.stops.length;
          for (const stop of fill.stops) stop.at *= n / (n + 1);
          fill.stops.push({ filament: fill.stops[n - 1].filament, at: 1 });
          changed();
        });
        list.append(el('div', { className: 'paint-foot' }, more));
      }
      return list;
    },
  });
})(window.EdgeGL);
