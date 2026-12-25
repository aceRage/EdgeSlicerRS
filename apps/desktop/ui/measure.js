'use strict';

// "Measure" (Gizmos/GLGizmoMeasure.cpp) and "Assemble"
// (Gizmos/GLGizmoAssembly.cpp). A click takes the corner, edge, circle or
// face under the pointer, with Shift a point of it, and a click on a
// picked circle's or polygon's middle that middle; a second click takes the
// other thing. "Measure" then says the angle and the distances between the
// two, which can be copied, and scales the object until a length is what is
// asked for. "Assemble" moves what the second pick is on to the first: a
// part within its object, another object whole.
//
// What is under the pointer and what there is between two picks the session
// says (`measure_pick`, `measure`, src/api/measure.rs); the page keeps the
// picks as it was given them and asks again after every change of the
// scene, so they stay on their part. Dragging turns the view as ever.
(function (GL) {
  const M = GL.math;
  // GLGizmoMeasure.cpp: how near a corner or an edge counts as pointed at
  // and how near a middle does, in pixels.
  const NEAR = 8;
  const SIDES = 64;
  // The colours of the first and the second pick, of what is under the
  // pointer, and of the line between the two.
  const FIRST = [0.25, 0.75, 0.75];
  const SECOND = [0.75, 0.25, 0.75];
  const HOVER = [0.95, 0.75, 0.2];
  const LINE = [0.9, 0.9, 0.95];
  // GLGizmoMeasure.cpp, the panel's sliders.
  const TURN = [-180, 180, 1];
  const SLIDE = [-20, 20, 0.1];
  const APART = [-50, 50, 0.1];

  // GLGizmoAssembly.cpp `AssemblyMode`: what is picked, what may be, what
  // to say of another pick, and what each of the two is called.
  const MODES = {
    face: { name: () => t('Face and face assembly'), tip: () => t('Select 2 faces on objects and \n make objects assemble together.'), what: 'any', kinds: ['plane', 'circle'], wrong: () => t('Warning: please select a Plane or Circle feature.'), one: () => t('Face') },
    point: { name: () => t('Point and point assembly'), tip: () => t('Select 2 points or circles on objects and \n specify distance between them.'), what: 'any', kinds: ['point', 'circle'], wrong: () => t("Warning: please select Point's or Circle's feature."), one: () => t('Point') },
    triangle: { name: () => t('Triangle and triangle assembly'), tip: () => t('Select 1 mesh triangle on each object and \n make them assemble together.'), what: 'triangle', kinds: ['triangle'], wrong: () => t('Warning: please select a mesh triangle.'), one: () => t('Triangle') },
    curve: { name: () => t('Curve and curve assembly'), tip: () => t('Select 1 curved surface patch on each object and \n make them assemble together.'), what: 'curve', kinds: ['curve'], wrong: () => t('Warning: please select a curved surface patch.'), one: () => t('Curve') },
  };

  // `surface_feature_type_as_string`, `point_on_feature_type_as_string`,
  // `center_on_feature_type_as_string`.
  const NAMES = { point: () => t('Vertex'), edge: () => t('Edge'), circle: () => t('Circle'), plane: () => t('Plane'), triangle: () => t('Triangle'), curve: () => t('Curved patch') };
  const POINTS = { point: () => t('Vertex'), edge: () => t('Point on edge'), circle: () => t('Point on circle'), plane: () => t('Point on plane'), triangle: () => t('Point on triangle'), curve: () => t('Point on curved patch') };
  const CENTRES = { edge: () => t('Center of edge'), circle: () => t('Center of circle') };

  const measurer = {
    open: null,
    mode: 'face',

    init(host, edit) {
      this.host = host;
      this.edit = edit;
      this.stage = host.stage;
      this.shapes = {};
      const { el } = host;
      this.node = el('div', { className: 'edit-panel overlay paint-panel', id: 'measure-panel', hidden: true });
      this.node.setAttribute('role', 'group');
      this.label = el('div', { className: 'measure-label overlay', hidden: true });
      host.stageNode.append(this.node, this.label);
      // Shift takes a point of what is under the pointer.
      const shift = (event) => {
        if (!this.open || event.key !== 'Shift') return;
        this.point = event.type === 'keydown';
        if (this.pointer) this.hover(...this.pointer);
      };
      document.addEventListener('keydown', shift);
      document.addEventListener('keyup', shift);
      window.addEventListener('blur', () => { this.point = false; });
    },

    active() { return Boolean(this.open); },

    assembling() { return this.open.tool === 'assemble'; },

    start(tool) {
      this.open = { tool, first: null, second: null, between: null, warning: '', note: '' };
      this.adjust = { spin: 0, orbit: 0, along: 0 };
      this.hot = null;
      this.middle = null;
      this.node.setAttribute('aria-label', tool === 'measure' ? t('Measure') : t('Assemble'));
      this.panel();
      this.stage.frame();
    },

    close() {
      this.open = null;
      this.hot = null;
      this.middle = null;
      this.pointer = null;
      this.sliding = null;
      this.node.hidden = true;
      this.label.hidden = true;
      this.stage.canvas.classList.remove('on-handle');
      for (const key of Object.keys(this.shapes)) this.shape(key, null);
      this.stage.frame();
    },

    call(name, args) {
      return this.host.call(name, { project: this.host.project().id, ...args });
    },

    // ---- picking ----

    what() { return this.assembling() ? MODES[this.mode].what : 'any'; },

    // The feature at a pixel: `{ anchor, is }` or null. `take` is
    // "feature" or "point".
    async at(x, y, take) {
      const { camera } = this.stage;
      const { origin, direction } = camera.ray(x, y);
      const near = NEAR / camera.zoom;
      // In perspective a pixel is wider further away.
      const args = camera.perspective ? { snap: 0, grow: near / camera.distance } : { snap: near, grow: 0 };
      const answer = await this.call('measure_pick', { origin, direction, ...args, what: this.what(), take });
      return answer.hit;
    },

    // The middle of a picked circle or polygon, or of the last one the
    // pointer was over, that is at a pixel: the pick of it, or null.
    middleAt(x, y) {
      const { open } = this;
      if (this.assembling() && this.mode !== 'point') return null;
      const frame = this.stage.matrices();
      for (const pick of [open.first, open.second, this.middle]) {
        const centre = pick && this.centreOf(pick);
        if (!centre) continue;
        const [cx, cy] = this.edit.toView(frame, centre);
        // Drawn small, the thing itself is nearer than its middle from
        // half way out.
        const { is } = pick;
        const out = is.kind === 'circle' ? is.radius : M.length(M.sub(M.scale(M.add(...is.edge), 0.5), centre));
        if (Math.hypot(cx - x, cy - y) > Math.min(NEAR, out / this.pixel(centre) / 2)) continue;
        return { anchor: { ...pick.anchor, take: 'centre' }, is: { kind: 'point', at: centre, of: pick.is } };
      }
      return null;
    },

    centreOf(pick) {
      if (pick.anchor.take !== 'feature') return null;
      return (pick.is.kind === 'circle' || pick.is.kind === 'edge') ? pick.is.centre : null;
    },

    // What is under the pointer is shown. One question at a time; the last
    // place is asked for when the answer comes.
    async hover(x, y) {
      const { open } = this;
      this.pointer = [x, y];
      if (this.asking) return;
      this.asking = true;
      const point = Boolean(this.point);
      let hit = null;
      try {
        hit = this.middleAt(x, y) || await this.at(x, y, point ? 'point' : 'feature');
      } catch (error) {
        hit = null;
      } finally {
        this.asking = false;
      }
      if (!open || this.open !== open) return;
      if (!this.pointer) { this.leave(); return; }
      this.hot = hit;
      if (hit && this.centreOf(hit)) this.middle = hit;
      this.stage.canvas.classList.toggle('on-handle', Boolean(hit));
      this.stage.frame();
      if (this.pointer[0] !== x || this.pointer[1] !== y || point !== Boolean(this.point)) this.hover(...this.pointer);
    },

    leave() {
      this.pointer = null;
      this.hot = null;
      this.stage.canvas.classList.remove('on-handle');
      this.stage.frame();
    },

    // A click takes what is there. True when it is the tool's: with the
    // left button always, so that nothing is selected or let go of.
    click(press, event) {
      if (press.button !== 0) return false;
      this.take(press.x, press.y, event.shiftKey);
      return true;
    },

    async take(x, y, point) {
      const { open } = this;
      let hit = null;
      try {
        hit = this.middleAt(x, y) || await this.at(x, y, point ? 'point' : 'feature');
      } catch (error) {
        this.host.say(error.message, true);
      }
      if (!hit || this.open !== open) return;
      open.warning = '';
      open.note = '';
      const { first, second } = open;
      if (first && same(first, hit)) {
        // The first one again: the second takes its place.
        open.first = second;
        open.second = null;
        if (second) open.note = t('Feature 1 has been reset, \nfeature 2 has been feature 1');
      } else if (second && same(second, hit)) {
        open.second = null;
      } else if (this.assembling() && !MODES[this.mode].kinds.includes(hit.is.kind)) {
        open.warning = MODES[this.mode].wrong();
      } else if (first && this.assembling() && first.anchor.copy === hit.anchor.copy && first.anchor.part === hit.anchor.part) {
        open.warning = t('Warning: please select two different meshes.');
      } else if (first) {
        open.second = hit;
      } else {
        open.first = hit;
      }
      this.adjust = { spin: 0, orbit: 0, along: 0 };
      await this.follow();
    },

    // Lets go of the last pick; false with none (Esc then closes the tool).
    back() {
      const { open } = this;
      if (!open.first) return false;
      if (open.second) open.second = null; else open.first = null;
      open.warning = '';
      open.note = '';
      this.follow();
      return true;
    },

    // "Restart selection".
    reset() {
      Object.assign(this.open, { first: null, second: null, warning: '', note: '' });
      this.follow();
    },

    // As the scene is now: the picks and what is between them, asked for
    // again. One whose part is gone is let go of.
    async follow() {
      const { open } = this;
      if (!open) return;
      const asked = (this.followed || 0) + 1;
      this.followed = asked;
      this.hot = null;
      this.middle = null;
      let answer = null;
      if (open.first && this.host.project()) {
        try {
          answer = await this.call('measure', { first: open.first.anchor, second: open.second && open.second.anchor });
        } catch (error) {
          answer = null;
        }
        if (asked !== this.followed || this.open !== open) return;
      }
      const now = (pick, is) => (pick && is ? { anchor: pick.anchor, is } : null);
      open.first = answer && now(open.first, answer.first);
      open.second = answer && now(open.second, answer.second);
      open.between = answer && answer.between;
      if (!open.first) { open.first = open.second; open.second = null; open.between = null; }
      if (!this.sliding) this.panel();
      this.stage.frame();
    },

    // ---- changing ----

    // One edit; true when it was made.
    async send(op, more = {}) {
      const { open } = this;
      if (!open || !open.first || this.edit.busy) return false;
      this.edit.busy = true;
      try {
        const answer = await this.call('measure_edit', { op, first: open.first.anchor, second: open.second && open.second.anchor, ...more });
        this.edit.take(answer);
        return true;
      } catch (error) {
        this.host.say(error.message, true);
        return false;
      } finally {
        this.edit.busy = false;
        this.edit.refresh();
      }
    },

    async join(op, more) {
      this.adjust = { spin: 0, orbit: 0, along: 0 };
      await this.send(op, more);
    },

    // "Merge parts": the two objects made one of several parts
    // (`ultra_merge_parts`).
    async merge() {
      const { first, second } = this.open;
      await this.edit.commit({ op: 'assemble', copies: [first.anchor.copy, second.anchor.copy] }, { select: true });
    },

    // A slider's or its box's new value, for "spin" and "orbit" in
    // degrees and "along" and "apart" in mm. A drag is one step of the
    // history; the values passed on the way are left out where the session
    // is slower than the pointer.
    async slide(op, value, done) {
      const held = this.sliding && this.sliding.op === op ? this.sliding : { op, sent: op === 'apart' ? null : this.adjust[op], step: false };
      this.sliding = held;
      held.want = value;
      held.done = done;
      if (held.running) return;
      held.running = true;
      while (this.open && held.want !== held.sent) {
        const { want } = held;
        const args = op === 'apart' ? { mm: want } : op === 'along' ? { mm: want - held.sent } : { degrees: want - held.sent };
        if (!await this.send(op, { ...args, merge: held.step })) { held.done = true; break; }
        held.step = true;
        held.sent = want;
        if (op !== 'apart') this.adjust[op] = want;
      }
      held.running = false;
      if (held.done && this.sliding === held) {
        this.sliding = null;
        if (this.open) this.follow();
      }
    },

    // ---- the panel ----

    // A pick's name (`format` of the selections' table).
    named(pick) {
      if (!pick) return t('None');
      const { is } = pick;
      const of = is.of ? is.of.kind : is.kind;
      if (pick.anchor.take === 'centre') return (CENTRES[of] || POINTS.point)();
      if (pick.anchor.take === 'point') return POINTS[of]();
      const name = NAMES[is.kind]();
      if (is.kind === 'circle') return `${name} (${t('Diameter')}: ${length(is.radius * 2)})`;
      if (is.kind === 'edge') return `${name} (${t('Length')}: ${length(is.length)})`;
      return name;
    },

    // What can be made as long as asked: `[label, mm]`.
    scaled() {
      const { first, second, between } = this.open;
      if (between) {
        const span = between.direct || between.plain;
        return between.one_copy && span && span.length > 1e-6 ? [t('Distance'), span.length] : null;
      }
      if (!first || second) return null;
      if (first.is.kind === 'edge') return [t('Length'), first.is.length];
      if (first.is.kind === 'circle') return [t('Diameter'), first.is.radius * 2];
      return null;
    },

    async copy(label, value) {
      const words = `${label}: ${value}`;
      try {
        await navigator.clipboard.writeText(words);
      } catch (error) {
        // No clipboard for the page: as a selection is copied.
        const field = this.host.el('textarea', { value: words, className: 'measure-copied' });
        document.body.append(field);
        field.select();
        document.execCommand('copy');
        field.remove();
      }
    },

    panel() {
      const { open } = this;
      if (!open) return;
      const { el } = this.host;
      const button = (label, act, disabled = false) => {
        const node = el('button', { type: 'button', textContent: label, disabled });
        node.addEventListener('click', act);
        return node;
      };
      const small = (label, name, act) => {
        const node = el('button', { type: 'button', className: 'link', textContent: label });
        node.setAttribute('aria-label', name);
        node.addEventListener('click', act);
        return node;
      };
      const row = (label, ...what) => el('div', { className: 'measure-row' }, el('span', { className: 'edit-label', textContent: label }), ...what);
      const plain = (words) => words.replace(/\s*\n\s*/g, ' ');
      const rows = [el('h3', { textContent: this.assembling() ? t('Assemble') : t('Measure') })];
      const mode = MODES[this.mode];
      if (this.assembling()) {
        const select = el('select', {}, ...Object.entries(MODES).map(([key, each]) => el('option', { value: key, textContent: each.name(), selected: key === this.mode })));
        select.setAttribute('aria-label', t('Mode'));
        select.addEventListener('change', () => { this.mode = select.value; this.reset(); });
        rows.push(row(t('Mode'), select), el('p', { className: 'measure-tip', textContent: plain(mode.tip()) }));
      }

      const chosen = (pick, at) => {
        const label = this.assembling() ? `${mode.one()} ${at}${at === 1 ? t(' (Fixed)') : t(' (Moving)')}` : `${t('Selection')} ${at}`;
        const one = row(label, el('span', { className: `measure-pick measure-${at}`, textContent: this.named(pick) }));
        if (pick) {
          one.append(small(t('Reset'), `${t('Reset')}: ${label}`, () => {
            if (at === 1) open.first = open.second;
            open.second = null;
            open.note = '';
            this.follow();
          }));
        }
        return one;
      };
      rows.push(chosen(open.first, 1), chosen(open.second, 2));
      if (open.warning || open.note) {
        const said = el('p', { className: open.warning ? 'warn' : 'measure-tip', textContent: plain(open.warning || open.note) });
        said.setAttribute('role', 'status');
        rows.push(said);
      }
      if (open.between) rows.push(...(this.assembling() ? this.together(row, button) : this.values(row, small)));
      if (!this.assembling()) rows.push(...this.toScale(row, button));

      const help = el('div', { className: 'paint-help' });
      for (const [keys, what] of [
        [t('Left mouse button'), t('Select feature')],
        [`${t('Shift+')}${t('Left mouse button')}`, t('Select point')],
        [t('Delete'), t('Restart selection')],
        [t('Esc'), t('Cancel a feature until exit')],
      ]) help.append(el('span', { className: 'paint-key', textContent: keys }), el('span', { textContent: what }));
      rows.push(help);

      // What has the keyboard keeps it.
      const label = this.node.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') : null;
      const type = label && document.activeElement.type;
      this.node.replaceChildren(...rows);
      this.node.hidden = false;
      const again = label && [...this.node.querySelectorAll('[aria-label]')].find((one) => one.getAttribute('aria-label') === label && one.type === type);
      if (again) again.focus();
    },

    // "Measure": the angle and the distances (the measurements' table).
    values(row, small) {
      const { el } = this.host;
      const { angle, plain, direct, differ, axes } = this.open.between;
      const found = [];
      if (angle) found.push([t('Angle'), `${fixed(angle.angle)}°`]);
      // One of the two where they are the same (`both_differ`).
      if (plain && (differ || !direct)) found.push([direct ? t('Perpendicular distance') : t('Distance'), length(plain.length)]);
      if (direct) found.push([t('Direct distance'), length(direct.length)]);
      if (axes) found.push([t('Distance XYZ'), axes.map((value, at) => `${'XYZ'[at]}: ${fixed(Prefs.fromMm(value))}`).join(', ')]);
      return found.map(([label, value]) => {
        const copy = small(t('Copy'), `${t('Copy to clipboard')}: ${label}`, () => this.copy(label, value));
        copy.title = t('Copy to clipboard');
        return row(label, el('output', { className: 'measure-value', textContent: value }), copy);
      });
    },

    // "Edit to scale": the object made larger or smaller until what is
    // measured is as long as typed ("Scale all").
    toScale(row, button) {
      const { el } = this.host;
      const found = this.scaled();
      if (!found) return [];
      const [label, now] = found;
      const input = el('input', { type: 'number', min: '0', step: '0.1', value: fixed(Prefs.fromMm(now)) });
      input.setAttribute('aria-label', `${t('Edit to scale')}: ${label}`);
      const make = () => {
        const wanted = Prefs.toMm(Number(input.value));
        if (input.value === '' || !Number.isFinite(wanted) || wanted <= 0) { input.value = fixed(Prefs.fromMm(now)); return; }
        if (Math.abs(wanted / now - 1) > 1e-9) this.send('scale', { by: wanted / now });
      };
      input.addEventListener('keydown', (event) => { if (event.key === 'Enter') make(); });
      return [row(t('Edit to scale'), el('span', { className: 'unit' }, input, ` ${Prefs.lengthUnit()}`), button(t('Scale all'), make))];
    },

    // "Assemble": how the second is put to the first.
    together(row, button) {
      const { el } = this.host;
      const { between } = this.open;
      if (this.mode === 'point') {
        if (!between.points) return [];
        const fields = el('div', { className: 'measure-xyz' });
        // From the first to the second.
        between.points.forEach((value, axis) => {
          const input = el('input', { type: 'number', step: '0.1', value: fixed(Prefs.fromMm(value)) });
          input.setAttribute('aria-label', `${t('Distance')} ${'XYZ'[axis]}`);
          input.addEventListener('change', () => {
            const typed = Prefs.toMm(Number(input.value));
            if (input.value === '' || !Number.isFinite(typed)) { input.value = fixed(Prefs.fromMm(value)); return; }
            this.join('axes', { to: between.points.map((one, at) => (at === axis ? typed : one)) });
          });
          fields.append(el('b', { className: `gl-${'xyz'[axis]}`, textContent: 'XYZ'[axis] }), input);
        });
        return [
          el('div', { className: 'paint-foot' }, button(t('Coincide points'), () => this.join('points'))),
          row(t('Distance'), fields, el('span', { className: 'unit', textContent: Prefs.lengthUnit() })),
        ];
      }
      if (!between.faces) return [];
      const slider = (op, label, tip, limits, value, unit, disabled = false) => {
        const [lo, hi, step] = limits;
        const range = el('input', { type: 'range', min: lo, max: hi, step, value: String(value), disabled });
        const number = el('input', { type: 'number', step, value: fixed(value, 2), disabled });
        for (const node of [range, number]) node.setAttribute('aria-label', label);
        range.addEventListener('input', () => { number.value = fixed(Number(range.value), 2); this.slide(op, Number(range.value), false); });
        range.addEventListener('change', () => this.slide(op, Number(range.value), true));
        number.addEventListener('change', () => {
          const typed = Number(number.value);
          if (number.value === '' || !Number.isFinite(typed)) { number.value = fixed(value, 2); return; }
          range.value = String(typed);
          this.slide(op, typed, true);
        });
        return el('div', { className: `paint-row${disabled ? ' dim' : ''}`, title: tip }, el('span', { className: 'edit-label', textContent: label }), el('span', { className: 'paint-slide' }, range, el('span', { className: 'unit' }, number, ` ${unit}`)));
      };
      return [
        el('div', { className: 'paint-foot' },
          button(t('Auto-fit'), () => this.join('fit')),
          button(t('Center coincidence'), () => this.join('centres')),
          button(t('Parallel'), () => this.join('parallel'), between.parallel),
          button(t('Flip by Face 2'), () => this.join('flip')),
          button(t('Merge parts'), () => this.merge(), between.one_copy)),
        el('h4', { textContent: t('Adjust part 2 (live)') }),
        slider('spin', t('Rotate (Part)'), t('Rotate (Part): spins part 2 about the mating axis (the normal of the picked faces).'), TURN, this.adjust.spin, '°'),
        slider('along', t('Offset'), t('Offset: slides part 2 along the mating axis, relative to where it is now.'), SLIDE, this.adjust.along, t('mm')),
        slider('apart', t('Parallel distance'), t('Parallel distance: the exact gap between the two parallel faces. The box accepts any value.'), APART, between.parallel ? between.apart : 0, t('mm'), !between.parallel),
        slider('orbit', t('Orbit'), t('Orbit: moves part 2 in a circle around the other part (about its centre, along the mating axis).'), TURN, this.adjust.orbit, '°'),
      ];
    },

    // ---- drawing ----

    // The lines and the surface of a feature, made once for each answer.
    shape(key, is) {
      const r = this.stage.renderer;
      const held = this.shapes[key];
      if (held && held.of === is) return held;
      if (held) for (const thing of [held.fill, held.line]) if (thing) r.drop(thing);
      if (!is) { delete this.shapes[key]; return null; }
      const made = { of: is, fill: null, line: null };
      this.shapes[key] = made;
      if (is.triangles && is.triangles.length) made.fill = r.triangles(is.triangles.flat());
      const ends = [];
      for (const one of [is, is.of]) {
        if (!one) continue;
        if (one.kind === 'edge') ends.push(...one.edge[0], ...one.edge[1]);
        if (one.kind === 'circle') ends.push(...round(one.centre, one.normal, one.radius));
        if (one.edges) for (const [a, b] of one.edges) ends.push(...a, ...b);
      }
      if (ends.length) made.line = r.lines(ends);
      return made;
    },

    draw(frame) {
      const { open } = this;
      const r = this.stage.renderer;
      const { gl } = r;
      const matrix = M.multiply(frame.projection, frame.view);
      const held = [open.first, open.second].filter(Boolean);
      const hot = this.hot && !held.some((pick) => same(pick, this.hot)) ? this.hot : null;
      const shown = [['first', open.first, FIRST], ['second', open.second, SECOND], ['hot', hot, HOVER]];
      r.blend(true);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-2, -2);
      for (const [key, pick, colour] of shown) {
        const shape = this.shape(key, pick && pick.is);
        if (shape && shape.fill) r.drawFlat(shape.fill, matrix, [...colour, 0.55]);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);
      gl.disable(gl.DEPTH_TEST);
      for (const [key, pick, colour] of shown) {
        const shape = pick && this.shapes[key];
        if (shape && shape.line) r.drawLines(shape.line, matrix, [...colour, 1], pick.is.of ? 1.5 : 3);
        if (pick && pick.is.kind === 'point') this.dot(matrix, pick.is.at, colour, 5);
        const centre = pick && this.centreOf(pick);
        if (centre) this.dot(matrix, centre, colour, 4);
      }
      if (this.middle && !hot) this.dot(matrix, this.centreOf(this.middle), HOVER, 4);
      this.dimension(frame, matrix);
      r.blend(false);
      gl.enable(gl.DEPTH_TEST);
    },

    // A dot `size` pixels in radius that faces the view.
    dot(matrix, at, colour, size) {
      const r = this.stage.renderer;
      const { camera } = this.stage;
      if (!this.disc) {
        const points = [];
        for (let side = 0; side < 24; side += 1) {
          const [a, b] = [side, side + 1].map((one) => (2 * Math.PI * one) / 24);
          points.push(0, 0, 0, Math.cos(a), Math.sin(a), 0, Math.cos(b), Math.sin(b), 0);
        }
        this.disc = r.triangles(points);
      }
      const wide = size * this.pixel(at);
      const [u, v, w] = [camera.right, camera.up, camera.back].map((axis) => M.scale(axis, wide));
      r.drawFlat(this.disc, M.multiply(matrix, [...u, 0, ...v, 0, ...w, 0, ...at, 1]), [...colour, 1]);
    },

    // How many mm a pixel is at a point of the scene.
    pixel(at) {
      const { camera } = this.stage;
      if (!camera.perspective) return 1 / camera.zoom;
      const away = M.dot(M.sub(at, camera.position), camera.forward);
      return Math.max(away, 0) / (camera.distance * camera.zoom);
    },

    // The line between the two picks, or the arc of their angle, with what
    // it says beside it (`render_dimensioning`).
    dimension(frame, matrix) {
      const { between } = this.open;
      const r = this.stage.renderer;
      this.label.hidden = true;
      if (!between) { this.shape('between', null); return; }
      if (!this.shapes.between || this.shapes.between.of !== between) {
        this.shape('between', null);
        const ends = [];
        for (const span of [between.plain, between.direct]) if (span) ends.push(...span.from, ...span.to);
        if (between.angle) ends.push(...arc(between.angle));
        this.shapes.between = { of: between, fill: null, line: ends.length ? r.lines(ends) : null };
      }
      const { line } = this.shapes.between;
      if (line) r.drawLines(line, matrix, [...LINE, 1], 1.5);
      const span = between.direct || between.plain;
      if (span) {
        this.dot(matrix, span.from, LINE, 2.5);
        this.dot(matrix, span.to, LINE, 2.5);
      }
      const words = span ? length(span.length) : between.angle ? `${fixed(between.angle.angle)}°` : '';
      if (!words) return;
      const at = this.edit.toView(frame, span ? M.scale(M.add(span.from, span.to), 0.5) : onArc(between.angle, 0.5));
      const [width, height] = r.css;
      if (!at.every(Number.isFinite) || at[0] < 0 || at[1] < 0 || at[0] > width || at[1] > height) return;
      this.label.hidden = false;
      if (this.label.textContent !== words) this.label.textContent = words;
      Object.assign(this.label.style, { left: `${at[0]}px`, top: `${at[1]}px` });
    },
  };

  // ---- small things ----

  // Three places, as the reference's `format_double` has them, without a
  // "-0.000".
  const fixed = (value, places = 3) => {
    const words = Number(value).toFixed(places);
    return Number(words) === 0 ? (0).toFixed(places) : words;
  };
  const length = (mm) => `${fixed(Prefs.fromMm(mm))} ${Prefs.lengthUnit()}`;

  // Whether two picks are one thing, wherever on it each was pointed at.
  const same = (a, b) => {
    if (a.anchor.copy !== b.anchor.copy || a.anchor.part !== b.anchor.part || a.anchor.take !== b.anchor.take || a.is.kind !== b.is.kind) return false;
    const [p, q] = [a.is, b.is].map(marks);
    return p.length === q.length && p.every((value, at) => Math.abs(value - q[at]) < 1e-4);
  };
  const marks = (is) => [is.at, is.centre, is.normal, is.edge && is.edge.flat(), is.radius].flat().filter((value) => typeof value === 'number');

  // Two directions square to `normal` and to one another.
  const across = (normal) => {
    const least = [0, 1, 2].reduce((a, b) => (Math.abs(normal[b]) < Math.abs(normal[a]) ? b : a), 0);
    const u = M.normalize(M.cross(normal, [0, 1, 2].map((axis) => (axis === least ? 1 : 0))));
    return [u, M.cross(normal, u)];
  };

  const round = (centre, normal, radius) => {
    const [u, v] = across(normal);
    const on = (side) => {
      const angle = (2 * Math.PI * side) / SIDES;
      return M.along(M.along(centre, u, Math.cos(angle) * radius), v, Math.sin(angle) * radius);
    };
    return Array.from({ length: SIDES }, (_, side) => [...on(side), ...on(side + 1)]).flat();
  };

  // The point `part` of the way round an angle's arc.
  const onArc = ({ angle, centre, edges, radius }, part) => {
    const [a, b] = edges.map(([from, to]) => M.normalize(M.sub(to, from)));
    const turned = M.cross(a, b);
    const axis = M.length(turned) > 1e-9 ? M.normalize(turned) : across(a)[0];
    return M.along(centre, M.rows.apply(M.rows.about(axis, (angle * Math.PI * part) / 180), a), radius);
  };
  const arc = (angle) => {
    const steps = 24;
    const out = Array.from({ length: steps }, (_, at) => [...onArc(angle, at / steps), ...onArc(angle, (at + 1) / steps)]).flat();
    return [...out, ...angle.centre, ...onArc(angle, 0), ...angle.centre, ...onArc(angle, 1)];
  };

  GL.measurer = measurer;
})(window.EdgeGL);
