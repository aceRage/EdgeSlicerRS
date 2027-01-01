'use strict';

// "Edit" (Gizmos/GLGizmoEdit.cpp): a click takes the flat face, the gently
// curved face or the chain of edges under the pointer. A face is pushed or
// pulled by its arrow or by a typed distance, a chain is cut or rounded.
//
// What is under the pointer the session says (`shape_look`,
// src/api/shaping.rs); the page keeps the pick as it was given it and asks
// again after every change of the scene, so it stays on its face.
//
// While the arrow is dragged the face is shown where it would go, and the
// part is changed as it is let go of.
(function (GL) {
  const M = GL.math;
  const PICKED = [0.25, 0.75, 0.75];
  const HOVER = [0.95, 0.75, 0.2];
  // The arrow, and how near the pointer takes hold of it, in pixels.
  const ARROW = 70;
  const TIP = 16;
  const GRIP = 9;
  // GLGizmoEdit.hpp, GLGizmoEdit.cpp `slider_row`: what each row goes from
  // and to, its step and its places.
  const TURNS = {
    within: { name: () => t('Face tolerance'), from: 0.05, to: 20, step: 0.05, places: 2 },
    step: { name: () => t('Curvature per step'), from: 0.5, to: 45, step: 0.1, places: 1 },
    total: { name: () => t('Total curvature'), from: 1, to: 90, step: 1, places: 0 },
    bend: { name: () => t('Edge angle'), from: 1, to: 179, step: 1, places: 0 },
  };
  const WIDTH = { from: 0, to: 10, least: 0.01, most: 50, step: 0.1 };
  const SEGMENTS = [1, 32];
  const STEP = [0.01, 10];

  const TAKES = {
    face: { name: () => t('Face'), tip: () => t('Click a face: the whole flat face is selected.'), rows: ['within'] },
    curved: { name: () => t('Curved face'), tip: () => t('Click a face: a gently curved face is selected whole instead of one triangle at a time.'), rows: ['step', 'total'] },
    chain: { name: () => t('Edge chain'), tip: () => t('Hover an edge: the whole edge chain lights up. Select it to chamfer or bevel it.'), rows: ['bend'] },
  };

  const shaper = {
    open: null,
    // Kept from one opening to the next. The reference starts "Round" with
    // one segment, which is a chamfer.
    how: { take: 'face', within: 1, step: 8, total: 20, bend: 30, by: 0, snap: true, grid: 0.5, width: 1, round: false, segments: 8 },

    init(host, edit) {
      this.host = host;
      this.edit = edit;
      this.stage = host.stage;
      this.shapes = {};
      const { el } = host;
      this.node = el('div', { className: 'edit-panel overlay paint-panel', id: 'shape-panel', hidden: true });
      this.node.setAttribute('role', 'group');
      this.node.setAttribute('aria-label', t('Edit'));
      this.label = el('div', { className: 'measure-label overlay', hidden: true });
      host.stageNode.append(this.node, this.label);
    },

    active() { return Boolean(this.open); },

    start() {
      this.open = { anchor: null, is: null };
      this.hot = null;
      this.panel();
      this.stage.frame();
    },

    close() {
      this.open = null;
      this.hot = null;
      this.pointer = null;
      this.sliding = false;
      this.node.hidden = true;
      this.label.hidden = true;
      this.stage.canvas.classList.remove('on-handle');
      for (const key of Object.keys(this.shapes)) this.shape(key, null);
      this.stage.frame();
    },

    // ---- picking ----

    // What a pick, or a line of sight, stands for with the panel's angles.
    look(at) {
      const { take, within, step, total, bend } = this.how;
      // GLGizmoEdit.hpp `m_chain_continuation`.
      const grown = { face: { within }, curved: { step, total }, chain: { bend, on: 35 } }[take];
      return this.host.call('shape_look', { project: this.host.project().id, take, ...grown, ...at });
    },

    sight(x, y) {
      const { origin, direction } = this.stage.camera.ray(x, y);
      return { origin, direction };
    },

    async hover(x, y) {
      const { open } = this;
      this.pointer = [x, y];
      if (this.asking) return;
      const { how: { take } } = this;
      let hot = this.onArrow(x, y) ? 'arrow' : null;
      if (!hot) {
        this.asking = true;
        try {
          const answer = await this.look(this.sight(x, y));
          hot = answer.is ? answer : null;
        } catch (error) {
          hot = null;
        } finally {
          this.asking = false;
        }
        if (!open || this.open !== open) return;
        if (!this.pointer || take !== this.how.take) hot = null;
      }
      this.hot = hot;
      this.stage.canvas.classList.toggle('on-handle', Boolean(hot));
      this.stage.frame();
      if (this.pointer && (this.pointer[0] !== x || this.pointer[1] !== y)) this.hover(...this.pointer);
    },

    leave() {
      this.pointer = null;
      this.hot = null;
      this.stage.canvas.classList.remove('on-handle');
      this.stage.frame();
    },

    // A click takes what is there. True when it is the tool's: with the
    // left button always, so that nothing is selected or let go of.
    click(press) {
      if (press.button !== 0) return false;
      this.take(press.x, press.y);
      return true;
    },

    async take(x, y) {
      const { open } = this;
      let answer = null;
      try {
        answer = await this.look(this.sight(x, y));
      } catch (error) {
        this.host.say(error.message, true);
      }
      if (!answer || !answer.is || this.open !== open) return;
      Object.assign(open, { anchor: answer.anchor, is: answer.is });
      this.hot = null;
      this.panel();
      this.stage.frame();
    },

    // Lets go of the pick; false with none (Esc then closes the tool).
    back() {
      if (!this.open.is) return false;
      this.clear();
      return true;
    },

    // "Clear selection".
    clear() {
      Object.assign(this.open, { anchor: null, is: null });
      this.panel();
      this.stage.frame();
    },

    // As the scene is now, or as the panel's angles are. A pick whose mesh
    // is another one shows nothing, and is back when that is undone.
    async follow() {
      const { open } = this;
      if (!open) return;
      const asked = (this.followed || 0) + 1;
      this.followed = asked;
      this.hot = null;
      let is = null;
      if (open.anchor && this.host.project()) {
        try {
          ({ is } = await this.look({ anchor: open.anchor }));
        } catch (error) {
          is = null;
        }
        if (asked !== this.followed || this.open !== open) return;
      }
      open.is = is;
      if (this.sliding) this.info.textContent = this.said(); else this.panel();
      this.stage.frame();
    },

    // ---- changing ----

    async send(name, more) {
      const { open } = this;
      if (!open || !open.is || this.edit.busy) return false;
      this.edit.busy = true;
      try {
        const { take, within, step, total, bend } = this.how;
        const grown = take === 'chain' ? { bend, on: 35 } : { take, within, step, total };
        this.edit.take(await this.host.call(name, { project: this.host.project().id, anchor: open.anchor, ...grown, ...more }));
        return true;
      } catch (error) {
        this.host.say(error.message, true);
        return false;
      } finally {
        this.edit.busy = false;
        this.edit.refresh();
      }
    },

    async push(by) {
      if (!by || !await this.send('shape_push', { by })) return;
      this.how.by = 0;
      if (this.open) this.panel();
    },

    bevel() {
      const { width, round, segments } = this.how;
      this.send('shape_bevel', { width, segments: round ? segments : 1 });
    },

    // ---- the arrow ----

    // From where and to where it is drawn, for a face that is picked.
    arrow(moved = 0) {
      const is = this.open && this.open.is;
      if (!is || !is.normal) return null;
      const from = M.along(is.middle, is.normal, moved);
      const pixel = GL.measurer.pixel(from);
      return { from, to: M.along(from, is.normal, ARROW * pixel), pixel };
    },

    onArrow(x, y) {
      const arrow = this.arrow();
      if (!arrow) return false;
      const frame = this.stage.matrices();
      const [a, b] = [arrow.from, arrow.to].map((point) => this.edit.toView(frame, point));
      const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
      const long = dx * dx + dy * dy;
      const part = long ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / long)) : 0;
      return Math.hypot(x - a[0] - dx * part, y - a[1] - dy * part) <= GRIP;
    },

    grab(x, y) {
      if (!this.onArrow(x, y)) return null;
      const { middle, normal } = this.open.is;
      return { kind: 'shape', from: this.edit.along(middle, normal, x, y), by: 0 };
    },

    drag(grab, x, y) {
      const is = this.open && this.open.is;
      if (!is) return;
      const { snap, grid } = this.how;
      const by = this.edit.along(is.middle, is.normal, x, y) - grab.from;
      grab.by = snap ? grid * Math.round(by / grid) : by;
      this.how.by = grab.by;
      if (this.distance) this.distance.value = tidy(Prefs.fromMm(grab.by));
      this.stage.frame();
    },

    drop(grab, done) {
      if (done && !grab.cancelled && grab.by) this.push(grab.by);
    },

    // ---- the panel ----

    // What is picked, in the reference's words.
    said() {
      const { is } = this.open;
      if (!is) return this.how.take === 'chain' ? TAKES.chain.tip() : t('Click a face on the part to select it, then drag the arrow or type a distance.');
      if (is.edges) return t('Selected: %1% edges%2%').replace('%1%', String(is.edges)).replace('%2%', is.closed ? t(' (closed loop)') : '');
      return t('Selected: %1% triangles, %2% mm2').replace('%1%', String(is.triangles)).replace('%2%', is.area.toFixed(2));
    },

    panel() {
      const { open, how } = this;
      if (!open) return;
      const { el } = this.host;
      const { button, row, tip, choice, slider } = rowsOf(this.host);

      const take = TAKES[how.take];
      const rows = [
        GL.panels.head(t('Edit')),
        choice(t('Select'), Object.entries(TAKES).map(([key, each]) => [key, each.name()]), how.take, (value) => {
          how.take = value;
          this.clear();
        }),
        tip(take.tip()),
        ...take.rows.map((key) => slider(TURNS[key].name(), TURNS[key], how[key], '°', (value, done) => {
          how[key] = value;
          this.sliding = !done;
          this.follow();
        })),
      ];
      if (how.take === 'chain') rows.push(tip(t('An edge counts as an edge when the two faces meeting at it turn by more than this.')));
      this.info = el('p', { className: open.is ? 'shape-info' : 'measure-tip', textContent: this.said() });
      this.info.setAttribute('role', 'status');
      if (open.is || how.take !== 'chain') rows.push(this.info);
      if (open.is && open.is.normal) rows.push(...this.pushing(row, button, tip));
      if (open.is && open.is.edges) rows.push(...this.cutting(slider, choice, button, tip));

      // What has the keyboard keeps it.
      const label = this.node.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') : null;
      const type = label && document.activeElement.type;
      this.node.replaceChildren(...rows);
      this.node.hidden = false;
      const again = label && [...this.node.querySelectorAll('[aria-label]')].find((one) => one.getAttribute('aria-label') === label && one.type === type);
      if (again) again.focus();
    },

    // "Push / pull". A typed distance is taken as it is typed; "Snap" is
    // for the arrow. (The reference rounds what is typed too.)
    pushing(row, button, tip) {
      const { how } = this;
      const { el } = this.host;
      const length = (label, value, act) => {
        const node = el('input', { type: 'number', step: '0.1', value: tidy(Prefs.fromMm(value)) });
        node.setAttribute('aria-label', label);
        node.addEventListener('change', () => {
          const typed = Prefs.toMm(Number(node.value));
          if (node.value !== '' && Number.isFinite(typed)) act(typed);
        });
        return [node, row(label, el('span', { className: 'unit' }, node, ` ${Prefs.lengthUnit()}`))];
      };
      const [distance, far] = length(t('Distance'), how.by, (value) => { how.by = value; });
      this.distance = distance;
      distance.addEventListener('keydown', (event) => {
        if (event.key !== 'Enter') return;
        const typed = Prefs.toMm(Number(distance.value));
        if (distance.value === '' || !Number.isFinite(typed)) return;
        how.by = typed;
        this.push(typed);
      });
      const snap = el('input', { type: 'checkbox', checked: how.snap });
      snap.setAttribute('aria-label', t('Snap'));
      snap.addEventListener('change', () => { how.snap = snap.checked; this.panel(); });
      const [, grid] = length(t('Step'), how.grid, (value) => { how.grid = Math.max(STEP[0], Math.min(STEP[1], value)); this.panel(); });
      return [
        el('h4', { textContent: t('Push / pull') }),
        tip(t('Drag the arrow to push the face along its normal.')),
        far,
        el('label', { className: 'edit-check' }, snap, ` ${t('Snap')}`),
        ...(how.snap ? [grid] : []),
        el('div', { className: 'paint-foot' }, button(t('Apply'), () => this.push(how.by)), button(t('Clear selection'), () => this.clear())),
        tip(t('Pushing a face keeps painted supports, seams, colours and fuzzy skin: it moves points and adds no triangles.')),
      ];
    },

    // "Bevel".
    cutting(slider, choice, button, tip) {
      const { how } = this;
      const inches = Prefs.fromMm(1);
      const scaled = Object.fromEntries(Object.entries(WIDTH).map(([key, value]) => [key, value * inches]));
      const segments = { from: SEGMENTS[0], to: SEGMENTS[1], step: 1, places: 0 };
      return [
        heading(this.host, t('Bevel')),
        slider(t('Width'), { ...scaled, places: inches === 1 ? 2 : 3 }, how.width * inches, Prefs.lengthUnit(), (value) => { how.width = Prefs.toMm(value); }),
        choice(t('Profile'), [['chamfer', t('Chamfer')], ['round', t('Round')]], how.round ? 'round' : 'chamfer', (value) => { how.round = value === 'round'; this.panel(); }),
        ...(how.round
          ? [slider(t('Segments'), segments, how.segments, '', (value) => { how.segments = Math.round(value); })]
          : [tip(t('A chamfer is a single flat band, so the segment count does not apply to it.'))]),
        footing(this.host, button(t('Apply bevel'), () => this.bevel()), button(t('Clear selection'), () => this.clear())),
      ];
    },

    // ---- drawing ----

    // The lines and the surface of a pick, made once for each answer.
    shape(key, is) {
      const r = this.stage.renderer;
      const held = this.shapes[key];
      if (held && held.of === is) return held;
      if (held) for (const thing of [held.fill, held.line]) if (thing) r.drop(thing);
      if (!is) { delete this.shapes[key]; return null; }
      const made = { of: is, fill: null, line: null };
      this.shapes[key] = made;
      if (is.fill && is.fill.length) made.fill = r.triangles(is.fill.flat(2));
      if (is.lines.length) made.line = r.lines(is.lines.flat());
      return made;
    },

    draw(frame) {
      const { open } = this;
      const r = this.stage.renderer;
      const { gl } = r;
      const plain = M.multiply(frame.projection, frame.view);
      const { held } = this.edit;
      const by = held && held.kind === 'shape' && !held.cancelled ? held.by : 0;
      const moved = by && open.is ? M.multiply(plain, M.translation(...M.scale(open.is.normal, by))) : plain;
      const hot = this.hot && this.hot !== 'arrow' && !by ? this.hot.is : null;
      const shown = [['hot', hot, HOVER, plain], ['picked', open.is, PICKED, moved]];
      r.blend(true);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-2, -2);
      for (const [key, is, colour, matrix] of shown) {
        const shape = this.shape(key, is);
        if (shape && shape.fill) r.drawFlat(shape.fill, matrix, [...colour, 0.55]);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);
      gl.disable(gl.DEPTH_TEST);
      for (const [key, is, colour, matrix] of shown) {
        const shape = is && this.shapes[key];
        if (shape && shape.line) r.drawLines(shape.line, matrix, [...colour, 1], is.edges ? 4 : 2.5);
      }
      const arrow = this.arrow(by);
      if (arrow) {
        const { normal } = open.is;
        const parts = this.edit.parts();
        const tint = [...(by || this.hot === 'arrow' ? HOVER : PICKED), 1];
        const [u, v] = square(normal);
        const turn = [...u, 0, ...v, 0, ...normal, 0, 0, 0, 0, 1];
        const [stem, tip] = [(ARROW - TIP) * arrow.pixel, TIP * arrow.pixel];
        r.drawLines(parts.line, M.chain(plain, M.translation(...arrow.from), turn, M.scaling(1, 1, stem)), tint, 3);
        r.drawFlat(parts.cone, M.chain(plain, M.translation(...M.along(arrow.from, normal, stem)), turn, M.scaling(tip, tip, tip)), tint);
      }
      r.blend(false);
      gl.enable(gl.DEPTH_TEST);
      this.label.hidden = !by;
      if (!by) return;
      const words = `${tidy(Prefs.fromMm(by))} ${Prefs.lengthUnit()}`;
      if (this.label.textContent !== words) this.label.textContent = words;
      const at = this.edit.toView(frame, arrow.to);
      Object.assign(this.label.style, { left: `${this.stage.canvas.offsetLeft + at[0]}px`, top: `${at[1]}px` });
    },
  };

  // ---- small things ----

  // The rows of a tool's panel, for "Sculpt" too (sculpting.js).
  const rowsOf = ({ el }) => {
    const button = (label, act) => {
      const node = el('button', { type: 'button', textContent: label });
      node.addEventListener('click', act);
      return node;
    };
    const row = (label, ...what) => el('div', { className: 'measure-row' }, el('span', { className: 'edit-label', textContent: label }), ...what);
    const tip = (words) => el('p', { className: 'measure-tip', textContent: words });
    const choice = (label, all, now, act) => {
      const node = el('select', {}, ...all.map(([value, name]) => el('option', { value, textContent: name, selected: value === now })));
      node.setAttribute('aria-label', label);
      node.addEventListener('change', () => act(node.value));
      return row(label, node);
    };
    // A slider and its number; `act` is told each value and whether it
    // is the last.
    const slider = (label, limits, value, unit, act, dim = false) => {
      const { from, to, step, places, least = from, most = to } = limits;
      const range = el('input', { type: 'range', min: from, max: to, step, value: String(value), disabled: dim });
      const number = el('input', { type: 'number', min: least, max: most, step, value: value.toFixed(places), disabled: dim });
      for (const node of [range, number]) node.setAttribute('aria-label', label);
      const slid = (done) => {
        const now = Math.max(least, Number(range.value));
        number.value = now.toFixed(places);
        act(now, done);
      };
      range.addEventListener('input', () => slid(false));
      range.addEventListener('change', () => slid(true));
      number.addEventListener('change', () => {
        const typed = Number(number.value);
        const now = number.value === '' || !Number.isFinite(typed) ? value : Math.max(least, Math.min(most, typed));
        number.value = now.toFixed(places);
        range.value = String(now);
        act(now, true);
      });
      return el('div', { className: `paint-row${dim ? ' dim' : ''}` }, el('span', { className: 'edit-label', textContent: label }), el('span', { className: 'paint-slide' }, range, el('span', { className: 'unit' }, number, unit ? ` ${unit}` : '')));
    };
    // A box to tick.
    const check = (label, value, act, dim = false) => {
      const node = el('input', { type: 'checkbox', checked: value, disabled: dim });
      node.setAttribute('aria-label', label);
      node.addEventListener('change', () => act(node.checked));
      return el('label', { className: `edit-check${dim ? ' dim' : ''}` }, node, ` ${label}`);
    };
    return { button, row, tip, choice, slider, check };
  };
  GL.rowsOf = rowsOf;

  const heading = (host, words) => host.el('h4', { textContent: words });
  const footing = (host, ...buttons) => host.el('div', { className: 'paint-foot' }, ...buttons);

  // Three places at most.
  const tidy = (value) => String(Number(Number(value).toFixed(3)));

  // Two directions square to `normal` and to one another.
  const square = (normal) => {
    const least = [0, 1, 2].reduce((a, b) => (Math.abs(normal[b]) < Math.abs(normal[a]) ? b : a), 0);
    const u = M.normalize(M.cross(normal, [0, 1, 2].map((axis) => (axis === least ? 1 : 0))));
    return [u, M.cross(normal, u)];
  };

  GL.shaper = shaper;
})(window.EdgeGL);
