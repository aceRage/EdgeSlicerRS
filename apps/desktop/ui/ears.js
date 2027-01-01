'use strict';

// "Brim Ears" (GLGizmoBrimEars.cpp): round pads put on the first layer by
// hand, for one whole copy. A click on the object puts one under the point
// clicked, a drag moves one, the right button takes one away; Shift+click
// adds to those selected and a drag with Shift selects by a box; Ctrl with
// the wheel sets the radius, of those selected too. "Auto-generate points"
// finds the corners. Every change is one step of the history (`brim_ears`,
// `brim_ears_auto`); which ears touch nothing the session says.
(function (GL) {
  const M = GL.math;
  const LIMITS = { min: 0.1, max: 100, step: 0.1 };
  const SIDES = 48;
  // GLGizmoBrimEars.cpp: DEF_COLOR, SELECTED_COLOR, ERR_COLOR, HOVER_COLOR,
  // and the one under the pointer.
  const PLAIN = [0.7, 0.7, 0.7, 1];
  const CHOSEN = [0, 0.5, 0.5, 1];
  const APART = [1, 0.3, 0.3, 0.7];
  const GHOST = [0.7, 0.7, 0.7, 0.5];
  const HOT = [0, 1, 1, 1];

  const ears = {
    host: null,
    edit: null,
    open: null,
    // Kept while the app runs, as the reference's gizmo keeps them.
    radius: null,
    angle: 125,
    detection: 1,
    hot: -1,
    ghost: null,
    asked: 0,

    init(host, edit) {
      this.host = host;
      this.edit = edit;
      this.stage = host.stage;
      const { el } = host;
      this.node = el('div', { className: 'edit-panel overlay paint-panel', id: 'ears-panel', hidden: true });
      this.node.setAttribute('role', 'group');
      this.node.setAttribute('aria-label', t('Brim Ears'));
      this.box = el('div', { className: 'ears-box overlay', hidden: true });
      host.stageNode.append(this.node, this.box);
    },

    active() { return Boolean(this.open); },

    start(copy) {
      this.open = { copy, object: null, list: [], apart: new Set(), chosen: new Set(), longest: 100, painted: true };
      this.follow();
    },

    close() {
      this.open = null;
      this.hot = -1;
      this.ghost = null;
      this.node.hidden = true;
      this.box.hidden = true;
      this.stage.frame();
    },

    // As the scene and what is selected now are: another copy starts the
    // tool on that one; an edit, an undo or a redo reads the ears again.
    async follow() {
      const open = this.open;
      if (!open) return;
      const chosen = this.edit.chosen();
      if (!chosen || chosen.copies.length !== 1) return;
      const copy = chosen.copies[0].id;
      if (copy !== open.copy) { open.copy = copy; open.chosen.clear(); }
      const asked = ++this.asked;
      try {
        const answer = await this.host.call('brim_ears', { project: this.host.project().id, copy });
        if (asked !== this.asked || this.open !== open) return;
        // What is selected stays so while the list is as long.
        if (answer.ears.length !== open.list.length) open.chosen.clear();
        open.object = answer.object;
        open.list = answer.ears;
        open.apart = new Set(answer.apart);
        open.longest = answer.longest;
        open.painted = answer.painted;
        if (this.radius === null) this.radius = answer.radius;
        this.detection = Math.min(this.detection, open.longest);
        this.hot = -1;
        this.panel();
        this.stage.frame();
      } catch (error) {
        this.host.say(error.message, true);
      }
    },

    // Puts `list` in place of the ears there are, as the step `name`.
    async put(list, name) {
      const open = this.open;
      if (!open) return;
      const before = open.list;
      open.list = list;
      this.ghost = null;
      const made = await this.edit.commit({ op: 'brim_ears', copy: open.copy, ears: list, name });
      if (!made && this.open === open) { open.list = before; this.panel(); }
      this.stage.frame();
    },

    remove(gone) {
      const open = this.open;
      if (!gone.size) return;
      const list = open.list.filter((ear, at) => !gone.has(at));
      open.chosen.clear();
      this.put(list, 'Delete brim ear');
    },

    choose(at, on = true) {
      const open = this.open;
      if (on) { open.chosen.add(at); this.radius = open.list[at][2]; } else open.chosen.delete(at);
    },

    // The radius of a new ear and of those selected; the edit is made when
    // the wheel or the slider has rested.
    size(value, now = false) {
      const open = this.open;
      if (!open || !Number.isFinite(value)) return;
      this.radius = Math.round(Math.min(LIMITS.max, Math.max(LIMITS.min, value)) * 100) / 100;
      if (this.ghost) this.ghost[2] = this.radius;
      open.list = open.list.map((ear, at) => (open.chosen.has(at) ? [ear[0], ear[1], this.radius] : ear));
      clearTimeout(this.resting);
      if (open.chosen.size) {
        const send = () => { if (this.open === open) this.put(open.list, 'Change brim ear radius'); };
        if (now) send(); else this.resting = setTimeout(send, 400);
      }
      this.stage.frame();
    },

    // ---- the pointer ----

    // The copy the tool is on under a pixel, nothing nearer.
    overCopy(x, y) {
      const hit = this.stage.scene.pick(this.stage.camera, this.stage.matrices(), x, y, { plates: false });
      const placing = hit && hit.placing !== undefined ? this.stage.scene.data.placings[hit.placing] : null;
      return { any: Boolean(placing), mine: Boolean(placing) && placing.id === this.open.copy };
    },

    // The ear under a pixel that nothing stands before, or -1.
    at(x, y) {
      const ground = this.stage.camera.onGround(x, y);
      if (!ground) return -1;
      let best = -1;
      let near = Infinity;
      this.open.list.forEach((ear, at) => {
        const far = Math.hypot(ear[0] - ground[0], ear[1] - ground[1]) / ear[2];
        if (far <= 1 && far < near) { near = far; best = at; }
      });
      return best >= 0 && !this.overCopy(x, y).any ? best : -1;
    },

    // Where the line of sight through a pixel meets the object.
    async meet(x, y) {
      const { origin, direction } = this.stage.camera.ray(x, y);
      const answer = await this.host.call('cut_pick', { project: this.host.project().id, copy: this.open.copy, origin, direction });
      return answer.hit ? answer.hit.point : null;
    },

    // An ear shown where a click would put it. One question at a time; the
    // last place is asked for when the answer comes.
    async hover(x, y) {
      const open = this.open;
      this.pointer = [x, y];
      if (this.asking) return;
      const hot = this.at(x, y);
      const over = hot < 0 && this.overCopy(x, y).mine;
      if (hot !== this.hot) { this.hot = hot; this.stage.frame(); }
      this.stage.canvas.classList.toggle('on-handle', hot >= 0);
      if (!over) {
        if (this.ghost) { this.ghost = null; this.stage.frame(); }
        return;
      }
      this.asking = true;
      try {
        const point = await this.meet(x, y);
        if (this.open === open && this.pointer) this.ghost = point && [point[0], point[1], this.radius];
      } catch (error) {
        this.ghost = null;
      } finally {
        this.asking = false;
      }
      if (this.open !== open) return;
      this.stage.frame();
      if (this.pointer && (this.pointer[0] !== x || this.pointer[1] !== y)) this.hover(...this.pointer);
    },

    leave() {
      this.pointer = null;
      this.hot = -1;
      this.ghost = null;
      this.stage.frame();
    },

    // What the left button takes hold of: an ear, the object to put one
    // on, or with Shift or Alt a box to select by. Null turns the view.
    grab(x, y, event) {
      const open = this.open;
      if (event.ctrlKey || event.metaKey) return null;
      const at = this.at(x, y);
      if (event.shiftKey || event.altKey) {
        const on = !event.altKey;
        return { kind: 'ears', box: [x, y], on, tap: () => { if (at >= 0) this.choose(at, on && !open.chosen.has(at)); this.panel(); } };
      }
      if (at >= 0) {
        return { kind: 'ears', move: at, from: open.list, tap: () => { open.chosen.clear(); this.choose(at); this.panel(); } };
      }
      if (!this.overCopy(x, y).mine) return null;
      return {
        kind: 'ears',
        tap: async () => {
          // With ears selected a click lets go of them and adds none.
          if (open.chosen.size) { open.chosen.clear(); this.panel(); this.stage.frame(); return; }
          try {
            const point = await this.meet(x, y);
            if (point && this.open === open) this.put([...open.list, [point[0], point[1], this.radius]], 'Add brim ear');
          } catch (error) {
            this.host.say(error.message, true);
          }
        },
      };
    },

    drag(grab, x, y) {
      const open = this.open;
      if (!open) return;
      if (grab.box) {
        const [left, top] = [Math.min(x, grab.box[0]), Math.min(y, grab.box[1])];
        const [width, height] = [Math.abs(x - grab.box[0]), Math.abs(y - grab.box[1])];
        Object.assign(this.box.style, { left: `${this.stage.canvas.offsetLeft + left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
        this.box.hidden = false;
        grab.area = [left, top, left + width, top + height];
      } else if (grab.move !== undefined) {
        // Over the bed the ear follows the pointer there.
        const ground = this.stage.camera.onGround(x, y);
        if (!ground) return;
        open.list = grab.from.map((ear, at) => (at === grab.move ? [ground[0], ground[1], ear[2]] : ear));
        grab.moved = true;
      }
    },

    drop(grab, done) {
      const open = this.open;
      this.box.hidden = true;
      if (!open) return;
      if (grab.area && done) {
        const { projection, view } = this.stage.matrices();
        const matrix = M.multiply(projection, view);
        const [width, height] = this.stage.renderer.css;
        const [left, top, right, bottom] = grab.area;
        open.list.forEach((ear, at) => {
          const seen = M.point(matrix, [ear[0], ear[1], 0]);
          const [x, y] = [(seen[0] * 0.5 + 0.5) * width, (0.5 - seen[1] * 0.5) * height];
          if (x >= left && x <= right && y >= top && y <= bottom) this.choose(at, grab.on);
        });
        this.panel();
      } else if (grab.moved) {
        const moved = open.list;
        open.list = grab.from;
        if (done) this.put(moved, 'Move brim ear');
      }
    },

    // A click the grab did not take. True when it is the tool's.
    click(press) {
      const open = this.open;
      if (press.button === 2) {
        const at = this.at(press.x, press.y);
        if (at >= 0) this.remove(new Set([at]));
        return true;
      }
      if (open.chosen.size) { open.chosen.clear(); this.panel(); this.stage.frame(); }
      return true;
    },

    wheel(event) {
      if (!(event.ctrlKey || event.metaKey)) return false;
      this.size(this.radius + (event.deltaY < 0 ? 0.1 : -0.1));
      this.panel();
      return true;
    },

    // Delete and Ctrl+A are the ears' while the tool is open (menu.js).
    removeChosen() { this.remove(new Set(this.open.chosen)); },

    chooseAll() {
      this.open.list.forEach((ear, at) => this.choose(at));
      this.panel();
      this.stage.frame();
    },

    // ---- the panel ----

    panel() {
      const open = this.open;
      if (!open) return;
      const { el } = this.host;
      const row = (label, limits, value, unit, set) => {
        const range = el('input', { type: 'range', min: String(limits.min), max: String(limits.max), step: String(limits.step), value: String(value) });
        const number = el('input', { type: 'number', min: String(limits.min), max: String(limits.max), step: String(limits.step), value: String(Math.round(value * 100) / 100) });
        for (const node of [range, number]) node.setAttribute('aria-label', label);
        const take = (from, done) => {
          const typed = Number(from.value);
          if (from.value === '' || !Number.isFinite(typed)) return;
          const kept = Math.min(limits.max, Math.max(limits.min, typed));
          range.value = String(kept);
          number.value = String(kept);
          set(kept, done);
        };
        range.addEventListener('input', () => take(range, false));
        range.addEventListener('change', () => take(range, true));
        number.addEventListener('change', () => take(number, true));
        return el('div', { className: 'paint-row' }, el('span', { className: 'edit-label', textContent: label }), el('span', { className: 'paint-slide' }, range, el('span', { className: 'unit' }, number, ` ${unit}`)));
      };
      const button = (label, act, disabled = false) => {
        const node = el('button', { type: 'button', textContent: label, disabled });
        node.addEventListener('click', act);
        return node;
      };
      const rows = [
        GL.panels.head(t('Brim Ears')),
        row(t('Brim ear radius'), LIMITS, this.radius === null ? LIMITS.min : this.radius, 'mm', (value, done) => this.size(value, done)),
        row(t('Max angle'), { min: 0, max: 180, step: 1 }, this.angle, '°', (value) => { this.angle = value; }),
        row(t('Detection radius'), { min: 0, max: open.longest, step: 0.1 }, this.detection, 'mm', (value) => { this.detection = value; }),
      ];
      const help = el('div', { className: 'paint-help' });
      for (const [keys, what] of [
        [t('Left click'), t('Add a brim ear')],
        [t('Right click'), t('Delete a brim ear')],
        [`${t('Ctrl+')}${t('Mouse wheel')}`, t('Adjust brim ear radius')],
      ]) help.append(el('span', { className: 'paint-key', textContent: keys }), el('span', { textContent: what }));
      rows.push(help, el('div', { className: 'paint-foot' },
        button(t('Auto-generate points'), () => this.edit.commit({ op: 'brim_ears_auto', copy: open.copy, max_angle: this.angle, detection: this.detection, radius: this.radius })),
        button(t('Remove selected points'), () => this.removeChosen(), !open.chosen.size),
        button(t('Remove all'), () => this.remove(new Set(open.list.keys())), !open.list.length)));
      if (!open.painted) {
        const link = button(t('Set the brim type of this object to "painted"'), () => this.edit.commit({ op: 'item_set', object: open.object, key: 'brim_type', value: 'painted' }));
        link.className = 'link';
        rows.push(el('p', { className: 'warn', textContent: t('Warning: The brim type is not set to "painted", the brim ears will not take effect!') }), link);
      }
      if (open.apart.size) rows.push(el('p', { className: 'warn', textContent: `${t('Warning')}: ${open.apart.size}${t(' invalid brim ears')}` }));
      // A field typed in keeps the keyboard.
      const label = this.node.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') : null;
      const type = label && document.activeElement.type;
      this.node.replaceChildren(...rows);
      this.node.hidden = false;
      const again = label && [...this.node.querySelectorAll('[aria-label]')].find((one) => one.getAttribute('aria-label') === label && one.type === type);
      if (again) again.focus();
    },

    // ---- drawing ----

    disc: null,

    draw(frame) {
      const open = this.open;
      const r = this.stage.renderer;
      const gl = r.gl;
      if (!this.disc) {
        const points = [];
        for (let side = 0; side < SIDES; side += 1) {
          const [a, b] = [side, side + 1].map((at) => (2 * Math.PI * at) / SIDES);
          points.push(0, 0, 0, Math.cos(a), Math.sin(a), 0, Math.cos(b), Math.sin(b), 0);
        }
        this.disc = r.triangles(points);
      }
      const matrix = M.multiply(frame.projection, frame.view);
      const one = ([x, y, radius], colour, up) => r.drawFlat(this.disc, M.chain(matrix, M.translation(x, y, up), M.scaling(radius, radius, 1)), colour);
      gl.enable(gl.DEPTH_TEST);
      r.blend(true);
      open.list.forEach((ear, at) => {
        const colour = at === this.hot ? HOT : open.chosen.has(at) ? CHOSEN : open.apart.has(at) ? APART : PLAIN;
        // As thick as a first layer, each a hair over the one before.
        one(ear, colour, 0.2 + at * 1e-4);
      });
      if (this.ghost) one(this.ghost, GHOST, 0.2 + open.list.length * 1e-4);
      r.blend(false);
    },
  };

  GL.ears = ears;
})(window.EdgeGL);
