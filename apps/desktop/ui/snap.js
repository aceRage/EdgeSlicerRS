'use strict';

// "Snap face to surface" of the Move tool (Gizmos/GLGizmoMove.cpp): a face
// of what is selected is picked and dragged onto another object; it stays
// flush with the surface under the pointer, and the selection turns to
// follow it. With a target surface it slides along that one's plane. Which
// face is under the pointer the session says (`scene_surface_at`); one
// question is out at a time, and the last place pointed at is asked for
// after it.

/* global t, el, Prefs, attempt */

(function (GL) {
  const M = GL.math;
  // `FLATTEN_HOVER_COLOR`, the contact face, the target and one pointed at.
  const HOVER = [1, 1, 1, 0.75];
  const FACE = [0.92, 0.5, 0.26, 0.8];
  const TARGET = [0.75, 0.25, 0.75, 0.8];
  const TARGET_HOVER = [0.75, 0.25, 0.75, 0.4];
  // Degrees a notch of the wheel turns by, kept under the reference's keys.
  const [LEAST, MOST] = [0.1, 180];
  const STEPS = { fine: ['move_snap_spin_fine', 1], coarse: ['move_snap_spin_coarse', 5] };
  const ALWAYS = 'move_snap_spin_always_fine';

  const turn = (axis, angle) => {
    const r = M.rows.about(axis, angle);
    return [r[0][0], r[1][0], r[2][0], 0, r[0][1], r[1][1], r[2][1], 0, r[0][2], r[1][2], r[2][2], 0, 0, 0, 0, 1];
  };
  // The shortest turn from one direction to another.
  function between(from, to) {
    const axis = M.cross(from, to);
    const sine = M.length(axis);
    if (sine > 1e-9) return turn(M.scale(axis, 1 / sine), Math.atan2(sine, M.dot(from, to)));
    if (M.dot(from, to) > 0) return M.identity();
    const other = Math.abs(from[0]) < 0.9 ? [1, 0, 0] : [0, 1, 0];
    return turn(M.normalize(M.cross(from, other)), Math.PI);
  }
  // A direction square to a face, from a matrix's own coordinates to the
  // scene's (`transform_normal`) and back.
  const outward = (matrix, normal) => {
    const back = M.invert(matrix);
    return M.normalize([0, 1, 2].map((k) => back[4 * k] * normal[0] + back[4 * k + 1] * normal[1] + back[4 * k + 2] * normal[2]));
  };
  const inward = (matrix, normal) => M.normalize([0, 1, 2].map((k) => matrix[4 * k] * normal[0] + matrix[4 * k + 1] * normal[1] + matrix[4 * k + 2] * normal[2]));

  GL.snap = {
    on: false,
    picking: false,
    face: null,
    target: null,
    over: null,
    asking: false,
    next: null,

    // One copy, or one part.
    fits(chosen) { return Boolean(chosen) && !chosen.tower && chosen.copies.length === 1; },
    active() { const { edit } = GL; return this.on && edit.tool === 'move' && this.fits(edit.chosen()); },

    held(chosen) {
      const [item] = chosen.copies;
      return item.local ? { copy: item.copy.id, part: item.id } : { copy: item.id };
    },
    question(chosen, own, x, y) {
      const { edit } = GL;
      const { scene, camera } = edit.stage;
      const { objects, placings } = edit.data();
      const unseen = placings.filter((placing) => scene.away(placing.plate) || scene.viewOf(objects[placing.object]) !== 'normal').map((placing) => placing.id);
      const { origin, direction } = camera.ray(x, y);
      return { project: edit.data().project, ...this.held(chosen), own, unseen, origin, direction };
    },
    async ask(chosen, own, x, y, known) {
      const { surface } = await GL.edit.host.call('scene_surface_at', { ...this.question(chosen, own, x, y), known });
      return surface;
    },

    // A face kept in the coordinates of what it is on, so that it goes with
    // it; `mesh` is drawn there.
    keep(surface, matrix, id) {
      const back = M.invert(matrix);
      const corners = surface.corners.map((corner) => M.point(back, corner));
      return { id, key: surface.key, copy: surface.copy, name: surface.name, point: M.point(back, surface.point), normal: inward(matrix, surface.normal), mesh: GL.edit.stage.renderer.triangles(corners.flat()) };
    },
    let(which) {
      if (this[which]) GL.edit.stage.renderer.drop(this[which].mesh);
      this[which] = null;
    },

    // The contact face where it stands; none where another thing is
    // selected.
    contact(chosen) {
      if (!this.face || !this.fits(chosen) || chosen.copies[0].id !== this.face.id) return null;
      const { matrix } = chosen.copies[0];
      return { point: M.point(matrix, this.face.point), normal: outward(matrix, this.face.normal), matrix };
    },
    // Where the part stands whose face is the target; none once it is gone,
    // its mesh is another, or it is itself what is selected.
    aimed(chosen) {
      if (!this.target) return null;
      const { copy, part, faces } = this.target;
      const { objects, placings } = GL.edit.data();
      const placing = placings.find((one) => one.id === copy);
      const found = placing && objects[placing.object].part_list.find((one) => one.id === part);
      if (!found || found.faces !== faces) return null;
      if (this.fits(chosen)) {
        const held = this.held(chosen);
        if (held.copy === copy && (held.part === undefined || held.part === part)) return null;
      }
      return { matrix: M.multiply(placing.matrix, found.matrix) };
    },

    stop() {
      this.picking = false;
      this.next = null;
      for (const which of ['face', 'target', 'over']) this.let(which);
    },
    changed() {
      GL.edit.showFields();
      GL.edit.stage.frame();
    },
    escape() {
      if (!this.picking) return false;
      this.picking = false;
      this.let('over');
      this.changed();
      return true;
    },

    hover(x, y, elsewhere) {
      if (elsewhere) {
        this.next = null;
        if (this.over) { this.let('over'); GL.edit.stage.frame(); }
        return;
      }
      this.next = { x, y };
      this.look();
    },
    async look() {
      if (this.asking || !this.next) return;
      const { x, y } = this.next;
      this.next = null;
      this.asking = true;
      const { edit } = GL;
      try {
        const chosen = edit.chosen();
        const own = !this.picking;
        const surface = await this.ask(chosen, own, x, y, this.over && this.over.own === own ? this.over.key : null);
        if (!this.active() || edit.held || own === this.picking || !surface) this.let('over');
        else if (!this.over || this.over.key !== surface.key) {
          this.let('over');
          this.over = { ...this.keep(surface, M.identity(), null), own };
        }
        edit.stage.canvas.classList.toggle('on-handle', Boolean(this.over || edit.hot));
        edit.stage.frame();
      } catch (error) {
        this.let('over');
        edit.host.say(error.message, true);
      } finally {
        this.asking = false;
      }
      this.look();
    },

    // The left button goes down off the arrows. Null leaves it to the view
    // and the selection.
    grab(x, y, event, chosen) {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return null;
      const { edit } = GL;
      if (this.picking) {
        // A press on nothing lets go of nothing.
        attempt(() => this.aim(chosen, x, y));
        return { kind: 'face', cancelled: true, x, y };
      }
      const frame = edit.stage.matrices();
      const hit = edit.stage.scene.pick(edit.stage.camera, frame, x, y, { plates: false });
      if (!hit || hit.placing === undefined || edit.data().placings[hit.placing].id !== this.held(chosen).copy) return null;
      if (chosen.copies[0].local && edit.stage.scene.pickPart(frame, x, y, hit.placing) !== chosen.copies[0].at) return null;
      const { id, matrix } = chosen.copies[0];
      const pressed = this.ask(chosen, true, x, y).then((surface) => surface && this.keep(surface, matrix, id));
      const take = (face) => {
        this.let('face');
        this.face = face;
        this.let('over');
        this.changed();
      };
      const grab = { kind: 'snap', x, y, spin: 0, last: null };
      // A click picks a face; a drag moves by the one picked before, or by
      // the one pressed on where there is none.
      grab.tap = () => attempt(async () => { const face = await pressed; if (face) take(face); });
      grab.ready = async () => {
        const face = await pressed;
        if (this.contact(chosen)) { if (face) edit.stage.renderer.drop(face.mesh); } else if (face) take(face);
        return this.contact(chosen);
      };
      return grab;
    },

    async aim(chosen, x, y) {
      const { edit } = GL;
      const surface = await this.ask(chosen, false, x, y);
      if (!surface || !this.picking) return;
      const { objects, placings } = edit.data();
      const placing = placings.find((one) => one.id === surface.copy);
      const part = placing && objects[placing.object].part_list.find((one) => one.id === surface.part);
      if (!part) return;
      this.let('target');
      this.target = { ...this.keep(surface, M.multiply(placing.matrix, part.matrix), null), part: part.id, faces: part.faces };
      this.picking = false;
      this.let('over');
      this.changed();
    },

    // ---- the drag ----

    drag(grab, x, y, event) {
      const { edit } = GL;
      if (!grab.from) {
        if (grab.waits) return;
        grab.waits = true;
        this.next = null;
        this.let('over');
        attempt(async () => {
          const contact = await grab.ready();
          if (edit.held === grab && contact) grab.from = contact;
        });
        return;
      }
      const chosen = edit.chosen();
      const aimed = event.altKey ? null : this.aimed(chosen);
      if (aimed) {
        grab.next = null;
        const point = M.point(aimed.matrix, this.target.point);
        const normal = outward(aimed.matrix, this.target.normal);
        const ray = edit.stage.camera.ray(x, y);
        const toward = M.dot(ray.direction, normal);
        const far = M.dot(M.sub(point, ray.origin), normal) / toward;
        // Along the surface, or behind the viewer: it stays where it is.
        if (Math.abs(toward) < 1e-6 || far < 0) return;
        grab.last = { point: M.along(ray.origin, ray.direction, far), normal };
        this.put(grab);
        return;
      }
      grab.next = [x, y];
      this.follow(grab, chosen);
    },
    async follow(grab, chosen) {
      if (grab.asking || !grab.next) return;
      const [x, y] = grab.next;
      grab.next = null;
      grab.asking = true;
      try {
        const surface = await this.ask(chosen, false, x, y, 'point');
        // Off everything else it stays where the last surface put it.
        if (GL.edit.held === grab && surface) {
          grab.last = { point: surface.point, normal: surface.normal };
          this.put(grab);
        }
      } catch (error) {
        GL.edit.host.say(error.message, true);
      } finally {
        grab.asking = false;
      }
      if (GL.edit.held === grab) this.follow(grab, chosen);
    },
    // `snap_delta`: the face on the surface, looking into it.
    put(grab) {
      const { point, normal } = grab.last;
      const into = M.scale(normal, -1);
      const { from } = grab;
      GL.edit.moved(grab, M.chain(M.translation(...point), turn(into, grab.spin), between(from.normal, into), M.translation(...M.scale(from.point, -1))));
    },

    // The wheel turns what is dragged about the face.
    wheel(event) {
      const { held } = GL.edit;
      if (!held || held.kind !== 'snap') return false;
      const notch = event.deltaMode === 1 ? 3 : 100;
      // With Shift some systems send the wheel sideways.
      held.spin += ((-(event.deltaY || event.deltaX) / notch) * this.step(event.shiftKey) * Math.PI) / 180;
      if (held.last) this.put(held);
      return true;
    },

    degrees(which) {
      const [key, usual] = STEPS[which];
      const value = Number(Prefs.get(key));
      return value >= LEAST && value <= MOST ? value : usual;
    },
    step(fine) { return this.degrees(fine || Prefs.flag(ALWAYS) ? 'fine' : 'coarse'); },

    spinBy(sign) {
      const { edit } = GL;
      const chosen = edit.chosen();
      const contact = this.contact(chosen);
      if (!contact || edit.busy || edit.held) return;
      const spun = M.chain(M.translation(...contact.point), turn(contact.normal, (sign * this.step(false) * Math.PI) / 180), M.translation(...M.scale(contact.point, -1)));
      edit.place('Snap to surface', [{ ...chosen.copies[0], matrix: M.multiply(spun, chosen.copies[0].matrix) }]);
    },

    // ---- what is seen ----

    draw(frame, chosen) {
      if (!this.active()) return;
      const r = GL.edit.stage.renderer;
      const { gl } = r;
      const view = M.multiply(frame.projection, frame.view);
      const contact = this.contact(chosen);
      const aimed = this.aimed(chosen);
      const dragged = GL.edit.held && GL.edit.held.kind === 'snap' && GL.edit.held.last;
      // Pulled forward a little; what stands in front hides it.
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-2, -2);
      r.blend(true);
      if (this.over && !dragged) r.drawFlat(this.over.mesh, view, this.over.own ? HOVER : TARGET_HOVER);
      if (contact) r.drawFlat(this.face.mesh, M.multiply(view, contact.matrix), FACE);
      if (aimed) r.drawFlat(this.target.mesh, M.multiply(view, aimed.matrix), TARGET);
      r.blend(false);
      gl.disable(gl.POLYGON_OFFSET_FILL);
    },

    // The rows under the Move tool's others (`render_snap_to_surface_ui`).
    rows(chosen) {
      const { busy } = GL.edit;
      const box = el('input', { type: 'checkbox', checked: this.on });
      box.addEventListener('change', () => { this.stop(); this.on = box.checked; this.changed(); });
      const tip = t('Pick a face of the selected object or part, then drag it onto another object. The face stays flush with the surface under the cursor and the selection turns to follow it. An object snapped onto another one gets Auto-Drop turned off, so it stays there when moved later.');
      const lines = [el('label', { className: 'edit-check', title: tip }, box, ` ${t('Snap face to surface')}`)];
      if (!this.on) return lines;
      const hint = (words) => el('p', { className: 'edit-hint', textContent: words });
      if (!this.fits(chosen)) return [...lines, hint(t('Select a single object or part to snap it.'))];
      const button = (words, title, act, more = {}) => {
        const node = el('button', { type: 'button', className: 'small', textContent: words, title, ...more });
        node.addEventListener('click', act);
        return node;
      };
      const contact = this.contact(chosen);
      lines.push(hint(contact
        ? t("Drag onto another object's surface. With a target surface set, the contact face slides along the target's plane instead; hold Alt while dragging to release the target. Scroll while dragging to spin by the Coarse amount (hold Shift for the Fine amount). Click another face of the selection to change the contact face.")
        : t('Click a face of the selected object to use as the contact face.')));
      const aimed = this.aimed(chosen);
      lines.push(el('div', { className: 'edit-drop snap-target', title: t("Optional. Pick a face of another object or part and the contact face is projected onto that face's plane, sliding freely along it instead of following whatever is under the cursor. The highlighted face is only a guide. Hold Alt while dragging to release the target. Leave it empty to snap to any other object.") },
        el('span', { className: 'edit-label', textContent: t('Target surface') }),
        el('span', { className: `snap-name${aimed || this.picking ? '' : ' quiet'}`, textContent: this.picking ? t('Click a face...') : aimed ? this.target.name : t('None'), title: aimed ? this.target.name : '' }),
        button(this.picking ? t('Cancel') : t('Pick'), t('Then click a face of another object or part. Esc cancels.'), () => { this.picking = !this.picking; this.let('over'); this.changed(); }),
        button(t('Clear'), '', () => { this.picking = false; this.let('target'); this.let('over'); this.changed(); }, { disabled: !aimed && !this.picking })));
      if (!contact) return lines;
      const field = (which, words, title) => {
        const input = el('input', { type: 'number', step: 'any', min: String(LEAST), max: String(MOST), value: String(this.degrees(which)), title });
        input.setAttribute('aria-label', `${t('Spin')} ${words}`);
        input.addEventListener('change', () => attempt(async () => {
          const value = input.valueAsNumber;
          await Prefs.set(STEPS[which][0], String(Number.isFinite(value) ? Math.min(MOST, Math.max(LEAST, value)) : STEPS[which][1]));
          input.value = String(this.degrees(which));
        }));
        return el('label', { className: 'snap-step', title }, words, el('span', { className: 'unit' }, input, ' °'));
      };
      const always = el('input', { type: 'checkbox', checked: Prefs.flag(ALWAYS) });
      always.addEventListener('change', () => attempt(() => Prefs.set(ALWAYS, always.checked)));
      lines.push(el('div', { className: 'edit-drop snap-spin' },
        el('span', { className: 'edit-label', textContent: t('Spin') }),
        field('fine', t('Fine'), t('Fine spin step in degrees (0.1 to 180). Used by Shift+scroll, or by everything when "Always use Fine" is on.')),
        field('coarse', t('Coarse'), t('Coarse spin step in degrees (0.1 to 180). Used by scroll and by the + and - buttons.')),
        button('+', t('Spin the snapped selection in place by the Coarse amount (Fine when "Always use Fine" is on).'), () => this.spinBy(1), { disabled: busy }),
        button('-', t('Spin the snapped selection in place the other way by the Coarse amount (Fine when "Always use Fine" is on).'), () => this.spinBy(-1), { disabled: busy })),
      el('div', { className: 'edit-drop' },
        el('label', { className: 'edit-check', title: t('Make the + and - buttons and the scroll wheel all use the Fine amount. Without it, they use Coarse and Shift+scroll uses Fine.') }, always, ` ${t('Always use Fine')}`),
        button(t('Clear Face'), '', () => { this.let('face'); this.changed(); })));
      return lines;
    },
  };
}(window.EdgeGL));
