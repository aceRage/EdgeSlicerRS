'use strict';

// "Split to fit the printer..." (GLGizmoSplitToFit.cpp): the object
// selected cut into parts that each fit, with dowels between them. The
// session lays the cuts out (`split_fit_plan`) each time something here
// changes; the plan is drawn over the object: the planes with what they
// cut, the dowels, the labels, a box round each part that does not fit
// and round each loose piece. A plane is moved by its handle and stays
// where it is put; a click on a dowel takes it away, one on a cut face
// adds one. "Apply" makes the parts as they are shown, in one step
// (`split_fit_apply`), and lays them out on plates.
(function (GL) {
  const M = GL.math;

  // GLGizmoSplitToFit.cpp `rebuild_preview`: the planes (teal, as the
  // app's orange is what is chosen), the ones put by hand, what
  // does not fit, the dowels and those added by hand, the loose pieces.
  const PLANE = [0.1, 0.72, 0.75];
  const HELD = [1, 0.49, 0.22];
  const BAD = [1, 0.25, 0.25, 1];
  const CUT = [1, 1, 1, 0.85];
  const DOWEL = [0.98, 0.76, 0.12, 0.95];
  const ADDED = [0.3, 0.85, 0.35, 0.95];
  const LOOSE = [[0.16, 0.62, 0.95, 1], [0.85, 0.33, 0.85, 1], [0.2, 0.78, 0.35, 1], [0.95, 0.55, 0.1, 1], [0.55, 0.45, 0.95, 1], [0.1, 0.75, 0.75, 1]];
  const LEFT_OUT = [0.55, 0.55, 0.55, 1];
  // How near a handle a press takes it, and how large it is, in pixels.
  const GRIP_PX = 13;
  const KNOB_PX = 7;
  // A plane stays this far inside the model, in mm.
  const INSIDE = 0.1;
  const SAME = 1e-6;
  // How long a change rests before a plan of it is asked for.
  const REST_MS = 200;
  const POLL_MS = 150;
  const AXES = ['X', 'Y', 'Z'];

  const splitFit = {
    host: null,
    editor: null,
    open: null,
    // What the panel holds, kept while the app runs; the session keeps the
    // most of it for longer.
    options: null,
    defaults: null,
    folded: { printer: false, grid: false, planes: true, dowels: false, labels: true, after: true, log: true },
    held: null,

    init(host, editor) {
      this.host = host;
      this.editor = editor;
      this.stage = host.stage;
      const { el } = host;
      this.node = el('div', { className: 'edit-panel overlay cut-panel fit-panel', id: 'split-fit-panel', hidden: true });
      this.node.setAttribute('role', 'group');
      this.node.setAttribute('aria-label', t('Split to Fit'));
      this.tip = el('div', { className: 'fit-tip overlay', hidden: true });
      host.stageNode.append(this.node, this.tip);
    },

    active() { return Boolean(this.open); },

    async start(copy) {
      const open = { copy, scene: null, plan: null, asked: 0, busy: false, error: '', pinned: [], manual: [], note: '', lit: null, running: null };
      this.open = open;
      this.panel();
      try {
        const answer = await this.host.call('split_fit_options', {});
        this.defaults = answer.defaults;
        if (!this.options) this.options = answer.options;
      } catch (error) {
        this.host.say(error.message, true);
      }
      if (this.open === open) this.follow();
    },

    close() {
      if (!this.open) return;
      clearTimeout(this.resting);
      // A split under way goes on: it is the panel that closes.
      if (!this.open.running) this.host.call('split_fit_stop', {}).catch(() => {});
      this.open = null;
      this.held = null;
      this.node.hidden = true;
      this.tip.hidden = true;
      this.stage.canvas.title = '';
      this.dropShapes();
      this.stage.frame();
    },

    // As the scene and what is selected now are: another copy starts
    // again, the same one changed is planned again (`data_changed`).
    follow() {
      const open = this.open;
      if (!open || !this.options || open.running) return;
      const chosen = this.editor.chosen();
      if (!chosen || chosen.copies.length !== 1) return;
      const copy = chosen.copies[0].id;
      if (copy !== open.copy) Object.assign(open, { copy, pinned: [], manual: [], note: '' });
      const scene = `${this.stage.sceneKey}|${copy}`;
      if (scene === open.scene) return;
      open.scene = scene;
      this.ask(0);
    },

    // ---- the plan ----

    ask(rest = REST_MS) {
      const open = this.open;
      if (!open) return;
      open.asked += 1;
      open.busy = true;
      clearTimeout(this.resting);
      this.resting = setTimeout(() => this.plan(), rest);
      this.panel();
    },

    async plan() {
      const open = this.open;
      const project = this.host.project();
      if (!open || !project) return;
      const asked = open.asked;
      const manual = open.manual.slice();
      try {
        const plan = await this.host.call('split_fit_plan', { project: project.id, copy: open.copy, options: { ...this.options, pinned: open.pinned, manual } });
        if (this.open !== open || open.asked !== asked) return;
        open.plan = plan;
        open.error = '';
        open.lit = null;
        // One added by hand that found no place is said once and let go
        // of; so is one whose plane has moved.
        const refused = plan.warnings.filter((each) => each.refused);
        if (refused.length) open.note = refused[refused.length - 1].text;
        const stands = (edit) => plan.planes.some((plane) => plane.axis === edit.axis && plane.index === edit.index && Math.abs(plane.at - edit.plane_at) <= SAME);
        open.manual = manual.filter((edit, at) => !plan.refused.includes(at) && stands(edit));
        plan.warnings = plan.warnings.filter((each) => !each.refused);
        open.busy = false;
        this.build();
      } catch (error) {
        if (this.open !== open || open.asked !== asked) return;
        open.busy = false;
        open.plan = null;
        open.error = error.message;
        this.dropShapes();
      }
      this.panel();
      this.stage.frame();
    },

    set(change, plan = true) {
      this.options = { ...this.options, ...change };
      if (plan) this.ask(); else this.panel();
    },

    // Another layout lets the planes go back (`m_options.pinned.clear`).
    layOut(change) {
      this.open.pinned = [];
      this.set(change);
    },

    pin(plane, at) {
      const open = this.open;
      const [low, high] = [open.plan.bounds[0][plane.axis] + INSIDE, open.plan.bounds[1][plane.axis] - INSIDE];
      const others = open.pinned.filter((each) => each.axis !== plane.axis || each.index !== plane.index);
      open.pinned = [...others, { axis: plane.axis, index: plane.index, at: Math.min(high, Math.max(low, at)) }];
      this.ask(0);
    },

    // ---- the pointer ----

    pad() {
      const [low, high] = this.open.plan.bounds;
      return Math.max(5, 0.04 * Math.max(...M.sub(high, low)));
    },

    // Each plane's handle, at a corner of its own so that no two axes'
    // meet.
    grips() {
      const { plan } = this.open;
      if (!plan) return [];
      const pad = this.pad();
      const low = plan.bounds[0].map((x) => x - pad);
      const high = plan.bounds[1].map((x) => x + pad);
      const corners = [[0, low[1], high[2]], [high[0], 0, high[2]], [high[0], low[1], 0]];
      return plan.planes.map((plane, at) => {
        const place = corners[plane.axis].slice();
        place[plane.axis] = this.held && this.held.plane === at ? this.held.now : plane.at;
        return place;
      });
    },

    gripAt(x, y) {
      if (!this.open || !this.open.plan || this.open.running) return -1;
      const frame = this.stage.matrices();
      let best = -1;
      let near = GRIP_PX;
      this.grips().forEach((place, at) => {
        const [px, py] = this.editor.toView(frame, place);
        const far = Math.hypot(px - x, py - y);
        if (far < near) { near = far; best = at; }
      });
      return best;
    },

    hover(x, y) {
      const at = this.gripAt(x, y);
      this.stage.canvas.title = at < 0 ? '' : `${this.open.plan.planes[at].name}: ${t('Drag to move this plane (or drag its handle in the 3D view). A moved plane stays where you put it; a part that becomes too long turns red.')}`;
      return at < 0 ? null : { kind: 'fit', id: `fit-${at}` };
    },

    // Only a plane's handle is dragged; anything else turns the view.
    grab(x, y) {
      const at = this.gripAt(x, y);
      if (at < 0) return null;
      return { kind: 'fit', plane: at, x, y, tap: () => {} };
    },

    drag(grab, x, y, event) {
      const open = this.open;
      if (!open || !open.plan) { grab.cancelled = true; return; }
      const plane = open.plan.planes[grab.plane];
      const axis = [0, 0, 0];
      axis[plane.axis] = 1;
      if (!grab.begun) {
        grab.begun = true;
        grab.origin = this.grips()[grab.plane];
        grab.from = this.editor.along(grab.origin, axis, grab.x, grab.y);
        this.held = { plane: grab.plane, now: plane.at };
      }
      const step = event && event.shiftKey ? 1 : 0.1;
      const to = plane.at + this.editor.along(grab.origin, axis, x, y) - grab.from;
      const [low, high] = [open.plan.bounds[0][plane.axis] + INSIDE, open.plan.bounds[1][plane.axis] - INSIDE];
      this.held.now = Math.min(high, Math.max(low, Math.round(to / step) * step));
      this.lengths(x, y);
      this.stage.frame();
    },

    // How long the parts either side of the plane held become, red where
    // one no longer fits (`drag_lengths`).
    lengths(x, y) {
      const { plan } = this.open;
      const { plane, now } = this.held;
      const { axis } = plan.planes[plane];
      const others = [plan.bounds[0][axis], plan.bounds[1][axis], ...plan.planes.filter((each, at) => each.axis === axis && at !== plane).map((each) => each.at)];
      const below = now - Math.max(...others.filter((at) => at <= now));
      const above = Math.min(...others.filter((at) => at > now)) - now;
      this.tip.textContent = `${below.toFixed(1)} | ${above.toFixed(1)} ${t('mm')}`;
      this.tip.classList.toggle('bad', Math.max(below, above) > plan.usable.size[axis] + 1e-3);
      this.tip.style.left = `${this.stage.canvas.offsetLeft + x + 16}px`;
      this.tip.style.top = `${y + 16}px`;
      this.tip.hidden = false;
    },

    drop(grab, done) {
      const held = this.held;
      this.held = null;
      this.tip.hidden = true;
      if (!held || !done || !this.open || !this.open.plan) return;
      const plane = this.open.plan.planes[held.plane];
      if (Math.abs(held.now - plane.at) > SAME) this.pin(plane, held.now);
    },

    // A click the grab did not take: on a dowel, or on a cut face. The
    // selection is left as it is.
    click(press) {
      const open = this.open;
      if (press.button !== 0) return false;
      if (open.plan && !open.busy && !open.running && this.options.dowels.enabled) this.pick(press.x, press.y);
      return true;
    },

    async pick(x, y) {
      const open = this.open;
      const { plan } = open;
      const { origin, direction } = this.stage.camera.ray(x, y);
      let hit;
      try {
        hit = await this.host.call('split_fit_pick', { id: plan.id, origin, direction });
      } catch (error) { return; }
      if (!hit || this.open !== open || open.plan !== plan) return;
      open.note = '';
      if (hit.site === undefined) {
        open.manual = [...open.manual, { axis: hit.axis, index: hit.index, plane_at: hit.plane_at, at: hit.at, add: true }];
      } else {
        // `click_site`: one added by hand is taken off the list, one of
        // the plan's own is marked as taken away.
        const { axis, index, plane_at: planeAt, at } = plan.sites[hit.site];
        const same = (edit) => edit.add && edit.axis === axis && edit.index === index && Math.hypot(...M.sub(edit.at, at)) < 1e-3;
        const without = open.manual.filter((edit) => !same(edit));
        open.manual = plan.sites[hit.site].manual && without.length < open.manual.length ? without : [...open.manual, { axis, index, plane_at: planeAt, at, add: false }];
      }
      this.ask(0);
    },

    // ---- carrying it out ----

    ready() {
      const open = this.open;
      return Boolean(open && open.plan && open.plan.valid && open.plan.planes.length && !open.busy && !open.running && !this.editor.busy);
    },

    // The question about parts that will not fit (`apply`).
    async agreed() {
      const { plan } = this.open;
      if (!plan.misfits) return true;
      const { el } = this.host;
      const dialog = el('dialog', { className: 'remesh-dialog' });
      dialog.setAttribute('aria-label', t('Split to Fit'));
      const text = t('%1% of the %2% parts will not fit the printer. Split anyway? You can turn or cut those parts by hand afterwards.');
      dialog.append(el('form', { method: 'dialog' },
        el('h2', { textContent: t('Split to Fit') }),
        el('p', { textContent: text.replace('%1%', plan.misfits).replace('%2%', plan.parts) }),
        el('div', { className: 'row end' },
          el('button', { type: 'submit', value: 'ok', className: 'primary', textContent: t('Yes') }),
          el('button', { type: 'submit', value: 'cancel', textContent: t('No') }))));
      document.body.append(dialog);
      const yes = await modal(dialog);
      dialog.remove();
      return yes;
    },

    async apply() {
      const open = this.open;
      if (!this.ready() || !await this.agreed() || !this.ready() || this.open !== open) return;
      const running = { done: 0 };
      open.running = running;
      this.panel();
      const watch = async () => {
        while (open.running === running) {
          try {
            const answer = await this.host.call('mesh_progress', {});
            if (answer.running) running.done = answer.progress;
            if (running.bar) running.bar.value = running.done;
          } catch (error) { /* said when it ends */ }
          await new Promise((wait) => { setTimeout(wait, POLL_MS); });
        }
      };
      watch();
      try {
        const project = this.host.project();
        const answer = await this.host.call('split_fit_apply', { project: project.id, id: open.plan.id, lay_flat: this.options.lay_flat, loose_apart: this.options.loose_apart });
        open.running = null;
        if (this.open === open) this.editor.setTool(null);
        this.editor.take(answer, { select: true });
      } catch (error) {
        open.running = null;
        const stopped = error.message === 'stopped';
        this.host.say(stopped ? t('Split to Fit was canceled. The object is unchanged.') : error.message, !stopped);
        if (this.open === open) { open.scene = null; this.follow(); this.panel(); }
      } finally {
        this.editor.refresh();
      }
    },

    // ---- the panel ----

    section(id, title, rows) {
      const { el } = this.host;
      const node = el('details', { className: 'fit-section', open: !this.folded[id] }, el('summary', { textContent: title }));
      node.addEventListener('toggle', () => { this.folded[id] = !node.open; });
      node.append(...rows.filter(Boolean));
      return node;
    },

    row(label, title, ...cells) {
      const { el } = this.host;
      return el('div', { className: 'cut-row', title: title || '' }, el('span', { className: 'edit-label', textContent: label }), el('span', { className: 'cut-line' }, ...cells));
    },

    number(label, value, [min, max, step, digits], unit, set) {
      const { el } = this.host;
      const input = el('input', { type: 'number', min: String(min), max: String(max), step: String(step), value: String(Number(value.toFixed(digits))) });
      input.setAttribute('aria-label', label);
      input.addEventListener('change', () => {
        const typed = Number(input.value);
        if (input.value.trim() === '' || !Number.isFinite(typed)) { this.panel(); return; }
        set(Math.min(max, Math.max(min, digits ? typed : Math.round(typed))));
      });
      return el('span', { className: 'unit' }, input, unit ? ` ${unit}` : '');
    },

    tick(label, title, on, set) {
      const { el } = this.host;
      const input = el('input', { type: 'checkbox', checked: on });
      input.addEventListener('change', () => set(input.checked));
      return el('label', { className: 'edit-check', title }, input, ` ${label}`);
    },

    select(label, options, value, set) {
      const { el } = this.host;
      const node = el('select', {}, ...options.map(([id, words]) => el('option', { value: id, textContent: words })));
      node.value = value;
      node.setAttribute('aria-label', label);
      node.addEventListener('change', () => set(node.value));
      return node;
    },

    button(label, title, act, disabled = false, className = '') {
      const { el } = this.host;
      const node = el('button', { type: 'button', textContent: label, title, disabled, className });
      node.addEventListener('click', act);
      return node;
    },

    words(text, className = 'edit-hint') {
      return this.host.el('p', { className, textContent: text });
    },

    printerRows() {
      const o = this.options;
      const { plan } = this.open;
      const mm = t('mm');
      const size = (text) => this.host.el('span', { className: 'cut-size', textContent: text });
      const margin = (label, key, title) => this.row(label, title, this.number(label, o[key], [0, 100, 0.5, 1], mm, (value) => this.set({ [key]: value })));
      return [
        plan && this.row(t('Printer volume'), '', size(`${plan.usable.printer} (${t('current printer')})`)),
        margin(t('Side margin'), 'margin_xy', t('Kept free on every side of each part, in X and Y. It leaves room for a brim or skirt and for the arrangement\'s own spacing: 5 mm covers a 5 mm brim.')),
        margin(t('Top margin'), 'margin_z', t('Kept free above each part, below the printer\'s maximum height.')),
        plan && plan.usable.has_reach && this.tick(t('Keep to the area both nozzles reach'), t('Size the parts for the part of the bed every nozzle reaches, so a part can be printed with either nozzle. Most split parts use one filament and do not need this.'), o.reach, (reach) => this.set({ reach })),
        plan && this.row(t('Usable'), '', plan.usable.valid ? size(plan.usable.text) : this.words(t('none'), 'cut-warning')),
      ];
    },

    gridRows() {
      const o = this.options;
      const { plan } = this.open;
      const { el } = this.host;
      const mm = t('mm');
      const axes = AXES.map((name, axis) => {
        const box = this.tick(name, t('Cut along this axis where the model is longer than the usable size. Untick it to keep the model whole in this direction: parts that are too long turn red.'), o.axes[axis], (on) => this.layOut({ axes: o.axes.map((each, at) => (at === axis ? on : each)) }));
        if (plan) box.append(el('span', { className: 'quiet', textContent: ` ${t('(%1% parts)').replace('%1%', plan.counts[axis])}` }));
        return box;
      });
      const layout = el('span', { className: 'joined segmented' });
      layout.setAttribute('role', 'group');
      layout.setAttribute('aria-label', t('Layout'));
      for (const [value, label, title] of [
        ['even', t('Even parts'), t('Every part on an axis gets the same length.')],
        ['full', t('Full size first'), t('Parts as long as the printer allows, the remainder last.')],
      ]) {
        const node = this.button(label, title, () => { if (o.layout !== value) this.layOut({ layout: value }); });
        node.setAttribute('aria-pressed', String(o.layout === value));
        layout.append(node);
      }
      return [
        this.row(t('Cut along'), '', ...axes),
        this.row(t('Layout'), '', layout),
        o.layout === 'full' && this.row(t('Smallest part'), t('The last part on an axis is never thinner than this: the plane before it moves in.'), this.number(t('Smallest part'), o.least, [1, 100, 1, 1], mm, (least) => this.set({ least }))),
        this.tick(t('Adjust planes automatically'), t('Move each cut plane a little to a better place to cut: off thin necks and fine detail, clear of flat faces, and where dowels fit. A plane never moves so far that a part stops fitting the printer, and planes you moved yourself stay where you put them.'), o.adjust, (adjust) => this.set({ adjust })),
        o.adjust && this.row(t('Up to'), t('The furthest a plane may move from its even place.'), this.number(t('Up to'), o.adjust_limit, [1, 50, 1, 1], mm, (value) => this.set({ adjust_limit: value }))),
      ];
    },

    planeRows() {
      const open = this.open;
      const { plan } = open;
      const { el } = this.host;
      const title = t('Drag to move this plane (or drag its handle in the 3D view). A moved plane stays where you put it; a part that becomes too long turns red.');
      // Measured from the model's own side, as the parts' lengths are.
      const rows = plan.planes.map((plane) => {
        const from = plan.bounds[0][plane.axis];
        const long = plan.bounds[1][plane.axis] - from;
        const cell = this.number(plane.name, plane.at - from, [INSIDE, Number((long - INSIDE).toFixed(1)), 0.5, 1], t('mm'), (value) => this.pin(plane, from + value));
        const moved = plane.at - plane.nominal;
        const said = plane.pinned ? t('(yours)') : Math.abs(moved) >= 0.05 ? t('(moved %1% mm)').replace('%1%', `${moved > 0 ? '+' : ''}${moved.toFixed(1)}`) : '';
        return this.row(plane.name, title, cell, el('span', { className: 'quiet', textContent: said }));
      });
      if (open.pinned.length) rows.push(el('div', { className: 'cut-foot cut-start' }, this.button(t('Put planes back'), '', () => { open.pinned = []; this.ask(0); })));
      return rows;
    },

    dowelRows() {
      const open = this.open;
      const d = this.options.dowels;
      const mm = t('mm');
      const { el } = this.host;
      const set = (change) => this.set({ dowels: { ...this.options.dowels, ...change } });
      const field = (label, key, limits, title, unit = mm, after = '') => this.row(label, title, this.number(`${t('Dowels')}: ${label}`, d[key], limits, unit, (value) => set({ [key]: value })), after);
      const rows = [this.tick(t('Add dowels'), t('Put loose dowels across every cut face, with a hole for each in both parts, so the parts line up when you glue them. The dowels are added as objects to print.'), d.enabled, (enabled) => set({ enabled }))];
      if (!d.enabled) return rows;
      rows.push(
        this.row(t('Type'), t('Dowel: a plain peg, the Cut tool\'s Dowel. Pin: the Cut tool\'s push-fit pin, with a slit and a lip so it holds without glue.'), this.select(t('Type'), [['dowel', t('Dowel')], ['pin', t('Pin')]], d.type, (type) => set({ type }))),
        d.type === 'dowel' && this.row(t('Shape'), t('A square, hexagon or triangle dowel cannot turn in its hole, so one is enough to hold a face.'), this.select(t('Shape'), [['round', t('Round')], ['square', t('Square')], ['hexagon', t('Hexagon')], ['triangle', t('Triangle')]], d.shape, (shape) => set({ shape }))),
        field(t('Diameter'), 'diameter', [2, 30, 0.5, 1], t('The dowel\'s diameter. Faces with no room for it get smaller dowels if "Smaller on small faces" is ticked.')),
        field(t('Length'), 'length', [4, 100, 1, 1], t('The dowel\'s whole length; half of it goes into each part. It is shortened where a part is too thin.')),
        field(t('Up to'), 'most', [1, 20, 1, 0], t('The most dowels on one cut face. Two or more stop the parts turning.'), '', el('span', { className: 'quiet', textContent: t('per cut face') })),
        field(t('Wall margin'), 'wall', [0.5, 30, 0.5, 1], t('Solid material kept between a hole and the outside of the part.')),
        field(t('Spacing'), 'spacing', [2, 200, 1, 1], t('The smallest distance between two dowels on one face, centre to centre.')),
        field(t('Fit tolerance'), 'tolerance', [0, 1, 0.05, 2], t('Extra room round the dowel in each hole, per side. 0.1 mm suits most printers; print one small joint first to check the fit on yours.')),
        this.tick(t('Smaller on small faces'), t('A face with no room for the full size gets 3/4 or half size dowels (never under 2 mm).'), d.scale_down, (on) => set({ scale_down: on })),
        this.words(t('Click a dowel in the view to remove it, or a cut face to add one.')));
      if (open.manual.length) {
        const added = open.manual.filter((edit) => edit.add).length;
        rows.push(el('div', { className: 'cut-foot cut-start' },
          el('span', { textContent: t('By hand: %1% added, %2% removed').replace('%1%', added).replace('%2%', open.manual.length - added) }),
          this.button(t('Undo dowel edits'), t('Back to the automatic dowels. Edits are also dropped when the planes move.'), () => { open.manual = []; open.note = ''; this.ask(0); })));
      }
      if (open.note) rows.push(this.words(open.note, 'edit-hint cut-note'));
      return rows;
    },

    labelRows() {
      const o = this.options;
      const l = o.labels;
      const mm = t('mm');
      const set = (change) => this.set({ labels: { ...this.options.labels, ...change } });
      const rows = [this.tick(t('Label the cut faces'), t('Recess the same code into both faces of every pair of parts that fit together, so you can tell which part goes where. The codes are shown on the planes and listed in the Output Log.'), l.enabled, (enabled) => set({ enabled }))];
      if (l.enabled) {
        rows.push(
          this.row(t('Style'), t('Code: the plane and face, like X1.2. Number: a running number for each pair. Dots: a small pattern of dots for the pair\'s number (the top-left dot is always there). Faces too small for text get the dots.'), this.select(t('Style'), [['code', t('Code')], ['number', t('Number')], ['dots', t('Dots')]], l.style, (style) => set({ style }))),
          this.row(t('Text height'), t('The tallest the text gets. Smaller faces get smaller text, never under 4 mm; below that the dots.'), this.number(t('Text height'), l.height, [4, 30, 0.5, 1], mm, (height) => set({ height }))),
          this.row(t('Depth'), t('How deep the label is recessed into each face. 0.6 mm is three 0.2 mm layers.'), this.number(t('Depth'), l.depth, [0.2, 3, 0.1, 1], mm, (depth) => set({ depth }))));
      }
      const discard = this.tick(t('Discard pieces smaller than'), t('Leave out crumbs smaller than this that the cuts break off. Off: they are kept as parts of their own, with "_tiny" at the end of their names so you can find and delete them by hand.'), o.discard, (on) => this.set({ discard: on }));
      const small = this.number(t('Discard pieces smaller than'), o.small, [0.01, 1000, 0.1, 2], t('cm3'), (value) => this.set({ small: value }));
      small.title = t('Pieces below this volume are marked "_tiny" and warned about, and left out when the box is ticked.');
      rows.push(this.host.el('div', { className: 'cut-line' }, discard, small));
      return rows;
    },

    afterRows() {
      const o = this.options;
      return [
        this.tick(t('Lay parts on a cut face'), t('Turn each part to stand on the cut face that leaves the least overhang (45 degrees), if it still fits the printer that way. A part already standing on a flat base keeps it unless a cut face is better. A label on that face prints as a dent in the bottom.'), o.lay_flat, (on) => this.set({ lay_flat: on }, false)),
        this.tick(t('Loose parts on their own plates'), t('Arrange the pieces that broke off a section (the parts ending in _b, _c, ...) on plates of their own instead of in the gaps between the main parts. Dowels always get plates of their own.'), o.loose_apart, (on) => this.set({ loose_apart: on }, false)),
      ];
    },

    // What the plan comes to, in a line or two.
    resultRows() {
      const open = this.open;
      const { plan } = open;
      const { el } = this.host;
      if (open.error) return [this.words(open.error, 'edit-hint cut-warning')];
      if (!plan) return [this.words(t('Updating...'), 'edit-hint')];
      const fit = (text, ...values) => values.reduce((words, value, at) => words.replace(`%${at + 1}%`, value), text);
      const rows = [];
      if (plan.planes.length) {
        const pins = this.options.dowels.type === 'pin';
        const text = this.options.dowels.enabled
          ? fit(pins ? t('%1% parts, %2% pins, about %3% plates') : t('%1% parts, %2% dowels, about %3% plates'), plan.parts, plan.sites.length, plan.plates)
          : fit(t('%1% parts, about %2% plates'), plan.parts, plan.plates);
        rows.push(el('p', { className: 'fit-result', textContent: text }));
        if (plan.loose) rows.push(this.words(fit(tn('(%1% loose piece is a part of its own)', '(%1% loose pieces are parts of their own)', plan.loose), plan.loose)));
        if (plan.left_out) rows.push(this.words(fit(tn('%1% small piece left out (%2% cm3)', '%1% small pieces left out (%2% cm3)', plan.left_out), plan.left_out, plan.left_volume), 'edit-hint cut-note'));
      } else if (plan.usable.valid && !plan.warnings.some((each) => each.level === 'error')) {
        rows.push(this.words(t('The model already fits the printer: there is nothing to split.')));
      }
      for (const each of plan.warnings.filter((warning) => warning.level === 'error').slice(0, 3)) rows.push(this.words(each.text, 'edit-hint cut-warning'));
      return rows;
    },

    // "Output Log": every part, and every warning; a click on one shows
    // where it is (`show_warning`).
    logRows() {
      const open = this.open;
      const { plan } = open;
      const { el } = this.host;
      const show = (box) => { open.lit = box; if (box) this.look(box); this.stage.frame(); };
      const table = el('table', { className: 'fit-parts' }, el('tbody', {}, ...plan.pieces.map((piece) => {
        const holes = this.options.dowels.enabled && piece.holes ? t('%1% holes').replace('%1%', piece.holes) : '';
        const state = piece.discarded ? el('td', { className: 'quiet', textContent: t('left out') }) : piece.fits ? el('td', { textContent: t('fits') }) : el('td', { className: 'bad', textContent: t('does not fit') });
        const row = el('tr', { tabIndex: 0 }, el('th', { textContent: piece.name || '1', scope: 'row' }), el('td', { textContent: piece.size }), state, el('td', { textContent: holes }), el('td', { textContent: piece.codes.join(', ') }));
        row.addEventListener('click', () => show(piece.box));
        row.addEventListener('keydown', (event) => { if (event.key === 'Enter') show(piece.box); });
        return row;
      })));
      const rows = [el('div', { className: 'fit-list' }, table)];
      if (plan.warnings.length) {
        rows.push(el('span', { className: 'edit-label', textContent: t('Warnings (%1%)').replace('%1%', plan.warnings.length) }));
        rows.push(el('div', { className: 'fit-list' }, ...plan.warnings.map((each) => {
          const node = el('button', { type: 'button', className: `link fit-warning ${each.level}`, textContent: each.text, disabled: !each.box });
          node.addEventListener('click', () => show(each.box));
          return node;
        })));
      }
      return rows;
    },

    logTitle() {
      const { plan } = this.open;
      const notes = plan.warnings.filter((each) => each.level === 'note').length;
      const problems = plan.warnings.length - notes;
      const said = [];
      if (problems) said.push(tn('%1% warning', '%1% warnings', problems).replace('%1%', problems));
      if (notes) said.push(tn('%1% note', '%1% notes', notes).replace('%1%', notes));
      return said.length ? `${t('Output Log')} · ${said.join(', ')}` : t('Output Log');
    },

    panel() {
      const open = this.open;
      if (!open) return;
      const { el } = this.host;
      const rows = [GL.panels.head(t('Split to Fit'))];
      const foot = el('div', { className: 'cut-foot cut-do' });
      if (open.running) {
        const bar = el('progress', { max: 100, value: open.running.done });
        bar.setAttribute('aria-label', t('Splitting the object to fit the printer'));
        open.running.bar = bar;
        rows.push(this.words(t('Splitting the object to fit the printer')), bar);
        foot.append(this.button(t('Cancel'), '', () => this.host.call('mesh_cancel', {}).catch(() => {})));
      } else if (this.options) {
        rows.push(
          this.section('printer', t('Printer area'), this.printerRows()),
          this.section('grid', t('Cut grid'), this.gridRows()));
        if (open.plan && open.plan.planes.length) rows.push(this.section('planes', t('Plane positions'), this.planeRows()));
        rows.push(
          this.section('dowels', t('Dowels'), this.dowelRows()),
          this.section('labels', t('Labels and small pieces'), this.labelRows()),
          this.section('after', t('After splitting'), this.afterRows()));
        if (open.plan && open.plan.pieces.length) rows.push(this.section('log', this.logTitle(), this.logRows()));
        const result = el('div', { className: 'fit-results' }, ...this.resultRows());
        result.setAttribute('role', 'status');
        result.classList.toggle('stale', open.busy);
        foot.append(result,
          this.button(t('Reset'), t('Back to the default margins, axes, layout and dowels'), () => {
            this.options = structuredClone(this.defaults);
            Object.assign(open, { pinned: [], manual: [], note: '' });
            this.ask(0);
          }),
          this.button(t('Apply'), t('Cut the object into these parts and arrange them over the plates'), () => this.apply(), !this.ready(), 'primary'));
      }
      rows.push(foot);
      // The panel stays where it was scrolled, a field typed in keeps the
      // keyboard.
      const scroll = this.node.scrollTop;
      const at = [...this.node.querySelectorAll('input, select, button, summary')].indexOf(document.activeElement);
      const label = at >= 0 && document.activeElement.getAttribute('aria-label');
      this.node.replaceChildren(...rows);
      this.node.hidden = false;
      this.node.scrollTop = scroll;
      const again = label && [...this.node.querySelectorAll('[aria-label]')].find((one) => one.getAttribute('aria-label') === label);
      if (again) again.focus({ preventScroll: true });
    },

    // ---- drawing ----

    look(box) {
      const room = 0.25 * Math.max(20, ...M.sub(box[1], box[0]));
      this.stage.camera.zoomToBox([box[0].map((x) => x - room), box[1].map((x) => x + room)], 1.5);
    },

    // What is drawn of the plan, made once for each.
    build() {
      this.dropShapes();
      const { plan } = this.open;
      const r = this.stage.renderer;
      const edges = (box) => {
        const at = (k) => [box[k & 1][0], box[(k >> 1) & 1][1], box[(k >> 2) & 1][2]];
        return [[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]].flatMap(([a, b]) => [...at(a), ...at(b)]);
      };
      this.shapes = {
        cuts: plan.planes.map((plane) => (plane.cut.length ? r.lines(plane.cut) : null)),
        labels: plan.labels.length ? r.lines(plan.labels) : null,
        bad: plan.pieces.filter((piece) => !piece.fits && !piece.discarded).map((piece) => r.lines(edges(piece.box))),
        loose: plan.pieces.filter((piece) => piece.loose || piece.discarded).map((piece, at) => ({ lines: r.lines(edges(piece.box)), colour: piece.discarded ? LEFT_OUT : LOOSE[at % LOOSE.length] })),
      };
    },

    dropShapes() {
      const r = this.stage.renderer;
      if (this.shapes) {
        const { cuts, labels, bad, loose } = this.shapes;
        for (const each of [...cuts, labels, ...bad, ...loose.map((one) => one.lines)]) if (each) r.drop(each);
      }
      this.shapes = null;
    },

    // A square and a disc about the origin, each across every axis, and a
    // line along it.
    common() {
      if (this.kept) return this.kept;
      const r = this.stage.renderer;
      const turned = (axis, points) => points.flatMap(([u, v, n]) => {
        const p = [0, 0, 0];
        p[axis] = n; p[(axis + 1) % 3] = u; p[(axis + 2) % 3] = v;
        return p;
      });
      const square = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 0, 0], [1, 1, 0], [0, 1, 0]];
      const disc = [];
      for (let side = 0; side < 32; side += 1) {
        const [a, b] = [side, side + 1].map((at) => (2 * Math.PI * at) / 32);
        disc.push([0, 0, 0], [Math.cos(a), Math.sin(a), 0], [Math.cos(b), Math.sin(b), 0]);
      }
      const round = [[0, 0, 0], [1, 0, 0], [1, 0, 0], [1, 1, 0], [1, 1, 0], [0, 1, 0], [0, 1, 0], [0, 0, 0]];
      const box = [0, 1, 2, 3, 4, 5, 6, 7].map((k) => [k & 1, (k >> 1) & 1, (k >> 2) & 1]);
      this.kept = {
        square: [0, 1, 2].map((axis) => r.triangles(turned(axis, square))),
        rim: [0, 1, 2].map((axis) => r.lines(turned(axis, round))),
        disc: [0, 1, 2].map((axis) => r.triangles(turned(axis, disc))),
        axis: [0, 1, 2].map((axis) => r.lines(turned(axis, [[0, 0, -1], [0, 0, 1]]))),
        box: r.lines([[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]].flatMap(([a, b]) => [...box[a], ...box[b]])),
      };
      return this.kept;
    },

    draw(frame) {
      const open = this.open;
      if (!open || !open.plan || !this.shapes) return;
      const { plan } = open;
      const r = this.stage.renderer;
      const gl = r.gl;
      const view = M.multiply(frame.projection, frame.view);
      const common = this.common();
      const pad = this.pad();
      const low = plan.bounds[0].map((x) => x - pad);
      const long = M.sub(plan.bounds[1].map((x) => x + pad), low);
      const faint = open.busy ? 0.5 : 1;
      const placed = (plane, at) => {
        const [from, size] = [low.slice(), long.slice()];
        from[plane.axis] = at; size[plane.axis] = 1;
        return M.chain(view, M.translation(...from), M.scaling(...size));
      };
      gl.enable(gl.DEPTH_TEST);
      r.blend(true);
      plan.planes.forEach((plane, at) => {
        const held = this.held && this.held.plane === at;
        const colour = held || plane.pinned ? HELD : PLANE;
        const matrix = placed(plane, held ? this.held.now : plane.at);
        r.drawFlat(common.square[plane.axis], matrix, [...colour, 0.22 * faint]);
        r.drawLines(common.rim[plane.axis], matrix, [...colour, 0.9 * faint], 1.5);
      });
      // What is inside the object is drawn over it.
      gl.disable(gl.DEPTH_TEST);
      plan.planes.forEach((plane, at) => {
        const lines = this.shapes.cuts[at];
        const held = this.held && this.held.plane === at;
        if (lines && !held) r.drawLines(lines, view, [...CUT.slice(0, 3), CUT[3] * faint], 1.5);
      });
      const shown = (site) => !(this.held && plan.planes[this.held.plane].axis === site.axis && plan.planes[this.held.plane].index === site.index);
      for (const site of plan.sites.filter(shown)) {
        const colour = site.manual ? ADDED : DOWEL;
        const matrix = M.chain(view, M.translation(...site.at), M.scaling(site.radius, site.radius, site.radius));
        r.drawFlat(common.disc[site.axis], matrix, [...colour.slice(0, 3), 0.75 * faint]);
        r.drawLines(common.axis[site.axis], M.chain(view, M.translation(...site.at), M.scaling(site.half, site.half, site.half)), [...colour.slice(0, 3), 0.9 * faint], 2);
      }
      if (this.shapes.labels && !this.held) r.drawLines(this.shapes.labels, view, [...DOWEL.slice(0, 3), 0.95 * faint], 1.5);
      for (const each of this.shapes.loose) r.drawLines(each.lines, view, each.colour, 1.5);
      for (const each of this.shapes.bad) r.drawLines(each, view, BAD, 2.5);
      if (open.lit) {
        const size = M.sub(open.lit[1], open.lit[0]).map((x) => Math.max(x, 0.01));
        r.drawLines(common.box, M.chain(view, M.translation(...open.lit[0]), M.scaling(...size)), [...HELD, 1], 3);
      }
      const grip = KNOB_PX * this.editor.scale();
      const hot = this.editor.hot;
      this.grips().forEach((place, at) => {
        const plane = plan.planes[at];
        const lit = (this.held && this.held.plane === at) || hot === `fit-${at}`;
        const size = lit ? grip * 1.25 : grip;
        r.drawFlat(this.editor.parts().cube, M.chain(view, M.translation(...place), M.scaling(size, size, size)), [...(lit || plane.pinned ? HELD : PLANE), 1]);
      });
      gl.enable(gl.DEPTH_TEST);
      r.blend(false);
    },
  };

  GL.splitFit = splitFit;
})(window.EdgeGL);
