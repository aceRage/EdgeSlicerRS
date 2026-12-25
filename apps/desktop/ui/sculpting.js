'use strict';

// "Sculpt" (Gizmos/GLGizmoSculpt.cpp): a part is shaped by drawing over it
// with a brush.
//
// The stroke is the session's (src/api/sculpting.rs): the page sends the
// lines of sight under the pointer and is sent the triangles that changed,
// which it puts over those of a copy of the object's mesh. Letting go of
// the button makes the stroke one step of the history.
//
// The part that is sculpted is the one under the pointer as the button goes
// down; until then it is the one that is selected.
(function (GL) {
  const M = GL.math;

  // GLGizmoSculpt.hpp `Brush`, in its order, which the keys 1 to 9, 0 and -
  // pick them in. `drags`: does something only as it is drawn along;
  // `turns`: Ctrl makes the opposite of it.
  const BRUSHES = {
    grab: { name: () => t('Grab'), drags: true },
    inflate: { name: () => t('Inflate'), turns: true },
    deflate: { name: () => t('Deflate'), turns: true },
    smooth: { name: () => t('Smooth') },
    flatten: { name: () => t('Flatten'), turns: true },
    crease: { name: () => t('Crease'), turns: true },
    pinch: { name: () => t('Pinch'), turns: true },
    nudge: { name: () => t('Nudge'), drags: true },
    snakehook: { name: () => t('Snake Hook'), drags: true },
    claystrips: { name: () => t('Clay Strips'), turns: true },
    mask: { name: () => t('Mask'), turns: true },
  };
  const KEYS = '1234567890-';
  // `CursorRadiusMin`, `CursorRadiusMax`, `CursorRadiusStep`, `StrengthMin`;
  // how far the mouse goes for twice the size, or for all of the strength,
  // in pixels (MeshSculpt.hpp `AdjustFullScalePx`).
  const SIZE = { from: 0.4, to: 20, step: 0.05, places: 2 };
  const NOTCH = 0.2;
  const PERCENT = { from: 5, to: 100, step: 1, places: 0 };
  const CLAY = { from: 1, to: 50, step: 1, places: 0 };
  const ANGLE = { from: 10, to: 170, step: 1, places: 0 };
  const FULL = 240;
  // An edge longer than this much of the brush is too long for it
  // (`m_subdivide_ratio`).
  const COARSE = 0.25;
  // The ball round the pointer, and the same with the brush turned about.
  const BALL = [0.25, 0.75, 0.75, 0.22];
  const TURNED = [1, 0.55, 0.2, 0.25];

  const clamp = (value, { from, to }) => Math.max(from, Math.min(to, value));

  const sculptor = {
    open: null,
    // Kept from one opening to the next; as the reference starts.
    how: { tool: 'grab', radius: 2, strength: 0.5, soft: true, keep: false, clay: 0.12, mask: 0.5, bed: true, sharp: false, angle: 60 },

    init(host, edit) {
      this.host = host;
      this.edit = edit;
      this.stage = host.stage;
      this.waiting = [];
      const { el } = host;
      this.node = el('div', { className: 'edit-panel overlay paint-panel', id: 'sculpt-panel', hidden: true });
      this.node.setAttribute('role', 'group');
      this.node.setAttribute('aria-label', t('Sculpt'));
      host.stageNode.append(this.node);
    },

    active() { return Boolean(this.open); },

    start() {
      const which = this.selected();
      this.open = { which, is: null, selected: JSON.stringify(which) };
      this.hit = null;
      this.panel();
      this.refresh();
    },

    close() {
      this.open = null;
      this.stroke = null;
      this.adjust = null;
      this.pointer = null;
      this.hit = null;
      this.waiting.length = 0;
      this.node.hidden = true;
      this.unshade();
      if (this.ball) this.stage.renderer.drop(this.ball);
      this.ball = null;
      this.host.call('sculpt_close', {}).catch(() => {});
      this.stage.frame();
    },

    // The one printed part that is selected, if it is one.
    selected() {
      const data = this.edit.data();
      if (this.edit.partMode()) {
        const items = this.edit.partItems();
        return items.length === 1 && items[0].part.kind === 'part' ? { copy: items[0].copy.id, part: items[0].id } : null;
      }
      const chosen = this.edit.chosen();
      if (!data || !chosen || chosen.copies.length !== 1) return null;
      const [copy] = chosen.copies;
      const parts = (data.objects[copy.object].part_list || []).filter((part) => part.kind === 'part');
      return parts.length === 1 ? { copy: copy.id, part: parts[0].id } : null;
    },

    // Another part is selected, in the list say: it is the one now.
    chosen() {
      const which = this.selected();
      const key = JSON.stringify(which);
      const { open } = this;
      if (key === open.selected) return;
      open.selected = key;
      if (!which || this.stroke || (open.which && open.which.copy === which.copy && open.which.part === which.part)) return;
      this.queue(async () => {
        if (this.open !== open) return;
        open.which = which;
        await this.look(this.pointer);
        await this.shade();
      });
    },

    // ---- one thing after another ----

    // What comes while something is on its way waits its turn. One that is
    // `passing` (a hover, a stretch of a stroke) stands for the one before
    // it that waits as well.
    async queue(job, passing = null) {
      const { waiting } = this;
      const last = waiting[waiting.length - 1];
      if (passing && last && last.passing === passing) last.job = job;
      else waiting.push({ job, passing });
      if (this.busy) return;
      this.busy = true;
      try {
        while (waiting.length) {
          try {
            await waiting.shift().job();
          } catch (error) {
            this.host.say(error.message, true);
          }
        }
      } finally {
        this.busy = false;
      }
    },

    project() { return this.host.project().id; },

    guard() {
      const { bed, sharp, angle } = this.how;
      return { bed, sharp: sharp ? angle : null };
    },

    sight(x, y) {
      const { origin, direction } = this.stage.camera.ray(x, y);
      return { origin, direction };
    },

    ray(x, y) {
      const { origin, direction } = this.sight(x, y);
      return [...origin, ...direction];
    },

    // What there is under the pointer, and what the panel says of the part.
    async look(at = null) {
      const { open } = this;
      if (!open) return null;
      const answer = await this.host.call('sculpt_look', {
        project: this.project(), ...open.which, radius: this.how.radius, ...this.guard(), ...(at ? this.sight(...at) : {}),
      });
      if (this.open !== open) return null;
      if (at) this.hit = answer.hit;
      const was = open.said;
      open.is = answer.is;
      open.said = JSON.stringify([answer.is && { ...answer.is, edges: this.coarse() }]);
      if (open.said !== was) this.panel();
      this.stage.frame();
      return answer;
    },

    // Whether the brush is too small for the triangles there.
    coarse() {
      const is = this.open && this.open.is;
      return Boolean(is) && is.edges > COARSE * this.how.radius;
    },

    // Asks anew, and shows what is held.
    refresh() {
      this.queue(async () => {
        await this.look(this.pointer);
        await this.shade();
      }, 'refresh');
    },

    // The scene is another one: after a stroke of ours the mesh shown is
    // the one it has, after anything else it is made anew.
    follow() {
      const { open } = this;
      if (!open) return;
      const data = this.edit.data();
      const { which } = open;
      const copy = which && data && data.placings.find((placing) => placing.id === which.copy);
      const there = copy && (data.objects[copy.object].part_list || []).some((part) => part.id === which.part);
      if (which && !there) open.which = null;
      if (this.kept && this.shown && there && this.shown.object === copy.object) {
        this.shown.key = this.stage.scene.meshKey(copy.object);
        this.queue(() => this.look(this.pointer), 'look');
        return;
      }
      this.unshade();
      this.refresh();
    },

    // ---- the mesh that is shown ----

    // A copy of the object's mesh to put changes over: others of the same
    // shape are drawn with the one there is.
    canvas() {
      const { open, shown } = this;
      const { scene, renderer } = this.stage;
      const data = this.edit.data();
      const copy = open && open.which && data && data.placings.find((placing) => placing.id === open.which.copy);
      if (!copy) return null;
      const key = scene.meshKey(copy.object);
      if (shown && shown.object === copy.object && shown.key === key) return shown.mesh;
      this.unshade();
      const own = scene.meshOf(copy.object);
      if (!own) return null;
      this.shown = { object: copy.object, key, mesh: renderer.copyOf(own) };
      scene.shaped = this.shown;
      return this.shown.mesh;
    },

    unshade() {
      if (!this.shown) return;
      this.stage.scene.shaped = null;
      this.stage.renderer.drop(this.shown.mesh);
      this.shown = null;
      this.stage.frame();
    },

    // What no brush moves is shown as such.
    async shade() {
      const { open } = this;
      if (!open || !open.which || !open.is) return;
      const bytes = await this.stage.bytes('sculpt_held', { project: this.project(), ...open.which, ...this.guard() });
      if (this.open !== open) return;
      this.unshade();
      open.late = null;
      const { runs } = parsed(bytes);
      if (!runs.length) return;
      // Its mesh may still be on its way.
      if (!this.canvas()) open.late = bytes;
      else this.put(bytes);
    },

    // Puts the triangles of an answer over those shown.
    put(bytes) {
      const { is, runs } = parsed(bytes);
      const mesh = runs.length ? this.canvas() : null;
      if (mesh) for (const { first, data } of runs) this.stage.renderer.overwrite(mesh, first * 48, data);
      this.stage.frame();
      return is;
    },

    // ---- the pointer ----

    // What Ctrl does to the brush, and Shift: each turns it about.
    turned(event) {
      const command = event.ctrlKey || event.metaKey;
      return Boolean(event.shiftKey) !== Boolean(command && BRUSHES[this.how.tool].turns);
    },

    hover(x, y, event = {}) {
      this.pointer = [x, y];
      if (this.adjust) { this.adjusted(x); return; }
      const about = Boolean((event.ctrlKey || event.metaKey) && BRUSHES[this.how.tool].turns);
      if (about !== Boolean(this.about)) { this.about = about; this.panel(); }
      if (this.stroke) return;
      this.queue(() => (this.pointer && !this.stroke ? this.look(this.pointer) : null), 'look');
    },

    leave() {
      if (this.stroke) return;
      this.pointer = null;
      this.hit = null;
      this.stage.frame();
    },

    // The button goes down. True when it is the tool's: over a part, with
    // the left button. Beside it the view turns.
    press(x, y, event) {
      if (this.adjust) {
        this.adjustEnd(event.button === 0);
        return true;
      }
      if (event.button !== 0 || this.working) return false;
      // Where Ctrl has no opposite it is the view's.
      if ((event.ctrlKey || event.metaKey) && !BRUSHES[this.how.tool].turns) return false;
      const { scene, camera } = this.stage;
      const under = scene.pick(camera, this.stage.matrices(), x, y, { plates: false });
      if (!under || under.placing === undefined) return false;
      const stroke = { rays: [], turned: this.turned(event), begun: false };
      this.stroke = stroke;
      this.pointer = [x, y];
      const [at, forward] = [[x, y], camera.ray(...camera.viewport.map((size) => size / 2)).direction];
      const { tool, radius, soft, keep, clay, mask, strength } = this.how;
      this.queue(async () => {
        const seen = await this.host.call('sculpt_look', { project: this.project(), ...this.sight(...at) });
        const { open } = this;
        if (!open || !seen.hit) return;
        const { copy, part } = seen.hit;
        const { which } = open;
        const other = !which || which.copy !== copy || which.part !== part;
        if (other) {
          open.which = { copy, part };
          await this.look();
          await this.shade();
          if (this.open !== open || !open.which) return;
        }
        const bytes = await this.stage.bytes('sculpt_press', {
          project: this.project(), ...open.which, ...this.guard(), rays: [this.ray(...at)], forward,
          tool, radius, strength: tool === 'mask' ? mask : strength, soft, keep, clay, turned: stroke.turned,
        });
        if (this.open !== open) return;
        const is = this.put(bytes);
        stroke.begun = is.pressed;
        if (is.at) this.hit = { ...seen.hit, at: is.at };
      });
      return true;
    },

    drag(x, y, event) {
      const { stroke } = this;
      if (!stroke) return;
      this.pointer = [x, y];
      stroke.rays.push(this.ray(x, y));
      stroke.turned = this.turned(event);
      this.queue(() => this.drawOn(stroke), 'stroke');
    },

    // All of the way that has not been sent.
    async drawOn(stroke) {
      const rays = stroke.rays.splice(0);
      if (!stroke.begun || !rays.length || !this.open) return;
      const is = this.put(await this.stage.bytes('sculpt_draw', { rays, turned: stroke.turned }));
      if (is.at && this.hit) this.hit = { ...this.hit, at: is.at };
    },

    // The button is let go: the stroke goes into the model.
    release(done = true) {
      const { stroke } = this;
      if (!stroke) return;
      this.stroke = null;
      this.queue(async () => {
        if (!stroke.begun || !this.open) return;
        if (!done || stroke.cancelled) { this.put(await this.stage.bytes('sculpt_back', {})); return; }
        await this.drawOn(stroke);
        const answer = await this.host.call('sculpt_keep', { project: this.project() });
        if (answer) this.take(answer, true);
        else await this.look(this.pointer);
      });
    },

    // An edit's answer; `kept` when what it made is shown already.
    take(answer, kept = false) {
      this.kept = kept;
      try {
        GL.editor.take(answer);
      } finally {
        this.kept = false;
      }
    },

    // Esc: the size as it was, or the stroke taken back. True when there
    // was something.
    back() {
      if (this.adjust) { this.adjustEnd(false); return true; }
      if (!this.stroke) return false;
      this.stroke.cancelled = true;
      this.release(false);
      return true;
    },

    // ---- size and strength ----

    wheel(event) {
      if (!event.ctrlKey && !event.metaKey) return false;
      const { how } = this;
      how.radius = Math.round(clamp(how.radius + (event.deltaY < 0 ? NOTCH : -NOTCH), SIZE) * 100) / 100;
      this.sized();
      return true;
    },

    sized() {
      this.panel();
      this.stage.frame();
      if (!this.stroke) this.queue(() => this.look(this.pointer), 'look');
    },

    // "F, then move the mouse": right for more, left for less.
    adjustStart(what) {
      if (this.stroke || !this.pointer) return;
      this.adjust = { what, from: this.how[what], x: this.pointer[0] };
      this.panel();
    },

    adjusted(x) {
      const { what, from, x: start } = this.adjust;
      const by = (x - start) / FULL;
      this.how[what] = what === 'radius'
        ? clamp(from * 2 ** by, SIZE)
        : clamp(from + by * (1 - PERCENT.from / 100), { from: PERCENT.from / 100, to: 1 });
      this.panel();
      this.stage.frame();
    },

    adjustEnd(keep) {
      const { what, from } = this.adjust;
      this.adjust = null;
      if (!keep) this.how[what] = from;
      this.sized();
    },

    // A key while the tool is open. True when taken.
    key(event) {
      const command = event.ctrlKey || event.metaKey;
      if (this.adjust && !command) {
        if (event.key === 'Enter') this.adjustEnd(true);
        // Escape goes its own way (`back`); the rest is nobody's.
        return event.key !== 'Escape';
      }
      if (command) return false;
      if (event.key === 'f' || event.key === 'F') {
        this.adjustStart(event.shiftKey ? 'strength' : 'radius');
        return true;
      }
      const at = event.shiftKey ? -1 : KEYS.indexOf(event.key);
      if (at < 0 || event.key.length !== 1) return false;
      this.pick(Object.keys(BRUSHES)[at]);
      return true;
    },

    pick(tool) {
      this.how.tool = tool;
      this.about = false;
      this.panel();
    },

    // ---- what the panel's buttons do ----

    subdivide() {
      const { open } = this;
      if (!open || !open.which || this.working) return;
      this.working = true;
      this.panel();
      this.queue(async () => {
        try {
          this.take(await this.host.call('sculpt_subdivide', { project: this.project(), ...open.which }));
        } finally {
          this.working = false;
          this.panel();
        }
      });
    },

    clear() {
      const { open } = this;
      if (!open || !open.which) return;
      this.queue(async () => {
        await this.host.call('sculpt_clear', { project: this.project(), ...open.which, ...this.guard() });
        this.refresh();
      });
    },

    // ---- the panel ----

    panel() {
      const { open, how } = this;
      if (!open) return;
      const { el } = this.host;
      const { button, tip, choice, slider, check } = GL.rowsOf(this.host);
      const { is } = open;
      const brush = BRUSHES[how.tool];
      const percent = (label, limits, key) => slider(label, limits, how[key] * 100, '%', (value) => { how[key] = value / 100; });
      const names = Object.entries(BRUSHES).map(([key, one]) => [key, one.name()]);
      const list = choice(t('Brush'), names, how.tool, (value) => this.pick(value));
      list.title = t('Keys 1-9, 0 and - pick a brush while this gizmo is open.');
      const size = slider(t('Brush size'), SIZE, how.radius, t('mm'), (value) => { how.radius = value; this.stage.frame(); if (!this.stroke) this.queue(() => this.look(this.pointer), 'look'); });
      size.title = t('F, then move the mouse: brush size');
      const strength = percent(t('Strength'), PERCENT, 'strength');
      strength.title = `Shift+${t('F, then move the mouse: strength')}`;
      const rows = [
        el('h3', { textContent: t('Sculpt') }),
        list,
        size,
        strength,
        check(t('Smooth falloff'), how.soft, (on) => { how.soft = on; }),
      ];
      if (how.tool === 'smooth') rows.push(check(t('Preserve volume (Taubin)'), how.keep, (on) => { how.keep = on; }));
      if (how.tool === 'claystrips') rows.push(percent(t('Clay height'), CLAY, 'clay'));
      if (how.tool === 'mask') {
        rows.push(percent(t('Mask strength'), PERCENT, 'mask'));
        rows.push(tip(t('Paint over the part to protect it from every brush. Ctrl paints the protection off again. The mask lasts for this gizmo session only.')));
      }
      const guarded = () => { this.panel(); this.refresh(); };
      const bare = Boolean(is) && !is.on_bed;
      const bed = check(t('Protect bed contact'), how.bed, (on) => { how.bed = on; guarded(); }, bare);
      bed.title = bare
        ? t('This part has no flat area resting on the bed, so there is nothing to protect.')
        : t('Protects the flat area touching the bed: those vertices never move, and Subdivide keeps them at the same height. A filleted or rounded bottom edge is not flat, so it is not protected.');
      rows.push(bed, check(t('Protect sharp edges'), how.sharp, (on) => { how.sharp = on; guarded(); }));
      if (how.sharp) rows.push(slider(t('Edge angle'), ANGLE, how.angle, '°', (value, done) => { how.angle = value; if (done) guarded(); }));
      if (is && is.masked) rows.push(el('div', { className: 'paint-foot' }, button(t('Clear mask'), () => this.clear())));

      // What there is to say, in the reference's words.
      const said = el('p', { className: 'measure-tip', textContent: this.said(brush) });
      said.setAttribute('role', 'status');
      rows.push(said);
      if (is) {
        const after = 4 * is.triangles;
        const many = after > is.most;
        rows.push(el('p', { className: 'shape-info', textContent: t('%1% triangles').replace('%1%', String(is.triangles)) }));
        rows.push(tip(!this.coarse()
          ? t('Mesh is fine enough for this brush.')
          : many ? t('Subdividing would exceed %1% triangles.').replace('%1%', String(is.most)) : t('The mesh here is too coarse for this brush size.')));
        const cut = button(t('Subdivide to %1% triangles').replace('%1%', String(after)), () => this.subdivide());
        cut.disabled = many || Boolean(this.working);
        if (many) cut.title = t('Subdividing would exceed %1% triangles.').replace('%1%', String(is.most));
        rows.push(el('div', { className: 'paint-foot' }, cut));
      }

      // What has the keyboard keeps it, and what is being slid is left be.
      const active = this.node.contains(document.activeElement) ? document.activeElement : null;
      const [label, type] = active ? [active.getAttribute('aria-label') || active.textContent, active.type] : [];
      this.node.replaceChildren(...rows);
      this.node.hidden = false;
      const again = active && [...this.node.querySelectorAll('input, select, button')].find((one) => (one.getAttribute('aria-label') || one.textContent) === label && one.type === type);
      if (again) again.focus();
    },

    said() {
      if (this.adjust) return this.adjust.what === 'radius' ? t('Brush size: move the mouse, click to keep it, Esc to cancel') : t('Strength: move the mouse, click to keep it, Esc to cancel');
      if (this.about) return t('Ctrl held: the brush is inverted');
      if (!this.open.which) return t('Select a single part to sculpt it.');
      return t('Sculpting keeps painted supports, seams, colours and fuzzy skin.');
    },

    // ---- drawing ----

    draw(frame) {
      const { open } = this;
      // The held triangles, now that their mesh is here.
      if (open.late && this.canvas()) {
        const { late } = open;
        open.late = null;
        this.put(late);
      }
      if (!this.hit) return;
      const r = this.stage.renderer;
      if (!this.ball) this.ball = ball(r);
      const { radius } = this.how;
      const about = this.stroke ? this.stroke.turned : this.about;
      r.blend(true);
      r.drawMesh(this.ball, frame, M.chain(M.translation(...this.hit.at), M.scaling(radius, radius, radius)), { tint: about ? TURNED : BALL });
      r.blend(false);
    },
  };

  // An answer in bytes: its JSON, and the stretches of triangles.
  const parsed = (bytes) => {
    const view = new DataView(bytes);
    const length = view.getUint32(0, true);
    const is = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, length)));
    const runs = [];
    let at = Math.ceil((4 + length) / 4) * 4;
    while (at + 8 <= bytes.byteLength) {
      const [first, count] = [view.getUint32(at, true), view.getUint32(at + 4, true)];
      runs.push({ first, data: new Uint8Array(bytes, at + 8, count * 48) });
      at += 8 + count * 48;
    }
    return { is, runs };
  };

  // A ball of 1 mm, 16 by 32.
  const ball = (renderer) => {
    const points = [];
    const at = (i, j) => {
      const [theta, phi] = [(Math.PI * i) / 16, (2 * Math.PI * j) / 32];
      const p = [Math.sin(theta) * Math.cos(phi), Math.sin(theta) * Math.sin(phi), Math.cos(theta)];
      return [p, p];
    };
    for (let i = 0; i < 16; i += 1) {
      for (let j = 0; j < 32; j += 1) points.push(at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1));
    }
    return renderer.meshFromPoints(points);
  };

  GL.sculptor = sculptor;
})(window.EdgeGL);
