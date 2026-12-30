'use strict';

// "Face under cursor" of "Lay on face" (GLGizmoFlatten.cpp, `Mode::Face`):
// any flat face of the copy selected that the pointer is over, one inside a
// pocket too. Chosen in the tool's panel and remembered, held for a moment
// with Alt, and on by itself where the convex hull has no face to rest on.
// Which face it is the session says (`scene_face_at`); one question is out
// at a time, and the last place pointed at is asked for after it.
(function (GL) {
  const M = GL.math;
  const KEY = 'lay_on_face_mode';
  const FACE = [1, 1, 1, 0.75];
  // The reference's warning colour: laid on it, the object rests on other
  // points.
  const RECESSED = [0.93, 0.62, 0.13, 0.8];

  GL.faceUnder = {
    edit: null,
    alt: false,
    found: null,
    asking: false,
    next: null,

    init(edit) {
      this.edit = edit;
      const held = (event) => this.hold(event.altKey);
      window.addEventListener('keydown', held);
      window.addEventListener('keyup', held);
      window.addEventListener('blur', () => this.hold(false));
    },

    // Whether the convex hull has been asked for and has nothing.
    bare() {
      const faces = this.edit.faces && this.edit.faces.list;
      return Boolean(faces) && !faces.length;
    },

    chosen() { return Prefs.get(KEY) === 'face'; },

    active() { return this.edit.tool === 'flatten' && (this.chosen() || this.alt || this.bare()); },

    hold(alt) {
      if (this.alt === alt) return;
      this.alt = alt;
      if (this.edit.tool === 'flatten') this.changed();
    },

    changed() {
      this.drop();
      this.edit.hot = null;
      this.edit.showFields();
      this.edit.stage.frame();
    },

    drop() {
      if (this.found) this.edit.stage.renderer.drop(this.found.mesh);
      this.found = null;
      this.next = null;
    },

    question(copy, x, y) {
      const { origin, direction } = this.edit.stage.camera.ray(x, y);
      return { project: this.edit.data().project, copy: copy.id, origin, direction };
    },

    // The face at a pixel, as the last answer has it; it is asked for anew.
    at(x, y, chosen) {
      this.next = { copy: chosen.copies[0], x, y };
      this.ask();
      return this.found && this.found.copy === chosen.copies[0].id ? { kind: 'face', id: `under-${this.found.key}`, under: true } : null;
    },

    async ask() {
      if (this.asking || !this.next) return;
      const { copy, x, y } = this.next;
      this.next = null;
      this.asking = true;
      const { edit } = this;
      try {
        const known = this.found && this.found.copy === copy.id ? this.found.key : null;
        const { face } = await edit.host.call('scene_face_at', { ...this.question(copy, x, y), known });
        if (!this.active()) this.drop();
        else if (!face || face.key !== known) {
          const before = this.found;
          this.found = face && { key: face.key, copy: copy.id, recessed: face.recessed, mesh: edit.stage.renderer.triangles(face.corners.flat()) };
          if (before) edit.stage.renderer.drop(before.mesh);
          edit.hot = this.found ? `under-${this.found.key}` : null;
          edit.stage.canvas.classList.toggle('on-handle', Boolean(this.found));
          if (Boolean(before && before.recessed) !== Boolean(face && face.recessed)) edit.showFields();
          edit.stage.frame();
        }
      } catch (error) {
        this.drop();
        edit.host.say(error.message, true);
      } finally {
        this.asking = false;
      }
      this.ask();
    },

    // The one clicked is asked for once more, for the pointer may have been
    // quicker than the answers.
    async lay(copy, x, y) {
      const { edit } = this;
      const { face } = await edit.host.call('scene_face_at', this.question(copy, x, y));
      this.drop();
      if (face) edit.layOn(copy, face);
    },

    draw(frame, chosen) {
      if (!this.found || this.found.copy !== chosen.copies[0].id) return;
      const r = this.edit.stage.renderer;
      const { gl } = r;
      const m = M.multiply(M.multiply(frame.projection, frame.view), chosen.copies[0].matrix);
      // Pulled forward a little; what stands in front of it hides it.
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-1, -1);
      r.blend(true);
      r.drawFlat(this.found.mesh, m, this.found.recessed ? RECESSED : FACE);
      r.blend(false);
      gl.disable(gl.POLYGON_OFFSET_FILL);
    },

    // The panel's rows (`on_render_input_window`).
    rows() {
      const { el, say } = this.edit.host;
      const tip = t('Convex hull: the faces the object can rest on.\nFace under cursor: any flat face under the pointer, recessed ones too.\nHold Alt to use Face under cursor for a moment.');
      const choice = (value, words) => {
        const box = el('input', { type: 'radio', name: 'lay-on-face-mode', checked: this.chosen() === (value === 'face') });
        box.addEventListener('change', () => { Prefs.set(KEY, value).then(() => this.changed(), (error) => say(error.message, true)); });
        return el('label', { className: 'edit-check', title: tip }, box, ` ${words}`);
      };
      const hint = (words, warns) => el('p', { className: warns ? 'edit-hint warns' : 'edit-hint', textContent: words });
      const lines = [];
      if (!this.active()) {
        lines.push(hint(this.edit.faces && this.edit.faces.list ? t('Click a highlighted face to lay the object on it.') : '…'), hint(t('Hold Alt to pick any face under the pointer.')));
      } else {
        if (!this.chosen() && this.bare()) lines.push(hint(t('No resting faces found on the convex hull, so Face under cursor is on.'), true));
        else if (!this.chosen()) lines.push(hint(t('Alt held: Face under cursor. Release Alt to go back.')));
        lines.push(this.found && this.found.recessed
          ? hint(t('Recessed face: it will face the bed, and the object rests on its outer points.'), true)
          : hint(t('Click a face to lay the object on it.')));
      }
      return [el('div', { className: 'edit-drop' }, choice('hull', t('Convex hull')), choice('face', t('Face under cursor'))), ...lines];
    },
  };
}(window.EdgeGL));
