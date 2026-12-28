'use strict';

// What the head needs clear on a plate printed object by object, in Prepare:
// round the plate how high its rods and its lid are (PartPlate.cpp
// `render_height_limit`), and while a copy is dragged the outline each copy
// needs to itself, with a sheet across the copies that stand too tall at
// the height they may have (GLCanvas3D.cpp `update_sequential_clearance`);
// the same round a prime tower that leaves out layers, with where the head
// goes round it (`update_compacted_wipe_tower_clearance`). At rest what the
// plate would be refused for stays marked, and the words over the stage say
// it (scene-edit.js, `warn`).
// The rule is the session's (`clearances`), the one the plate is sliced by.
(function (GL) {
  const M = GL.math;
  const ROD = [0.4, 0.4, 1, 1];
  const LID = [0.6, 0.6, 1, 1];
  const OUTLINE = [0.7, 0.7, 1, 1];
  const SHEET = [0.7, 0.7, 1, 0.5];
  // Round a copy in another's way, and over the ground they share.
  const WRONG = [1, 0.45, 0.4, 1];
  const FILL = [1, 0.45, 0.4, 0.3];
  // Round a prime tower the head goes back down to.
  const RING = [1, 0.76, 0.35, 1];
  const GROUND = 0.02;
  const WIDE = 3;
  // A bed with more corners than this is round: it has a post at each
  // quarter, not one at every corner.
  const CORNERS = 8;

  const clearances = {
    stage: null,
    key: '',
    turn: 0,
    round: 0,
    limits: null,
    drawn: [],

    // Asks for the limits when the project, an edit, its settings or the
    // plate shown are not those they were asked for.
    want(stage, key) {
      this.stage = stage;
      const { project, settled } = stage.model;
      const whole = `${key}:${stage.plateId()}`;
      if (whole === this.key && settled === this.settled) return;
      Object.assign(this, { key: whole, settled });
      if (this.limits && this.limits.project !== project.id) this.take(null);
      const turn = ++this.turn;
      stage.call('clearances', { project: project.id }).then((answer) => {
        if (turn !== this.turn) return;
        this.take(answer);
        if (!this.asking && !this.next) this.atRest();
        stage.frame();
      }).catch((error) => { if (turn === this.turn) stage.host.say(error.message, true); });
    },

    take(answer) {
      this.limits = answer && answer.rod !== null ? answer : null;
      const r = this.stage.renderer;
      if (this.frames) [this.frames.rod, this.frames.lid].forEach((lines) => r.drop(lines));
      this.frames = null;
    },

    // The copies are dragged to where their matrices say. The session is
    // asked for one place at a time, and next for the last one there was:
    // whether they stand partly over a plate's edge or too high, and on a
    // plate printed by object what room each needs.
    drag(copies) {
      if (!this.stage || !this.stage.model.project) return;
      this.next = copies.map((copy) => ({ id: copy.id, matrix: Array.from(copy.matrix) }));
      if (!this.asking) this.ask();
    },

    async ask() {
      this.asking = true;
      const { stage } = this;
      try {
        while (this.next) {
          const [moved, round] = [this.next, this.round];
          const [project, plate] = [stage.model.project.id, stage.plateId()];
          this.next = null;
          const answer = await stage.call('clearances', { project, plate, moved });
          if (round === this.round) {
            this.show(answer.copies, answer.rings);
            GL.editor.stand(answer);
            stage.frame();
          }
        }
      } catch (error) {
        stage.host.say(error.message, true);
      } finally {
        this.asking = false;
      }
    },

    // The drag is over; `moved` where something stands elsewhere now, of
    // which the session is asked again.
    still(moved) {
      if (!this.stage) return;
      this.next = null;
      this.round += 1;
      if (moved) this.show([], []);
      else this.atRest();
    },

    // With nothing dragged only what the plate is refused for is marked, and
    // filled (Plater.cpp `update_background_process`).
    atRest() {
      const { limits } = this;
      if (!limits || !this.plate()) { this.show([], []); return; }
      const wrong = limits.copies.filter((copy) => copy.too_tall || copy.meets);
      this.show(wrong, wrong.length ? limits.rings : [], true);
    },

    // The outlines of `copies` and the rings round a lower prime tower, those
    // in another's way in red.
    show(copies, rings, filled = false) {
      const r = this.stage.renderer;
      this.drawn.forEach((one) => { r.drop(one.line); r.drop(one.sheet); r.drop(one.fill); });
      const closed = (outline) => r.lines(outline.flatMap((a, at) => [...a, GROUND, ...outline[(at + 1) % outline.length], GROUND]));
      const fan = (outline, z) => r.triangles(outline.slice(2).flatMap((point, at) => [...outline[0], z, ...outline[at + 1], z, ...point, z]));
      this.drawn = copies.filter((copy) => copy.outline.length > 2).map(({ outline, too_tall: tall, allowed, meets }) => ({
        line: closed(outline),
        colour: tall || meets ? WRONG : OUTLINE,
        // How high it may stand; on the ground where that is nothing.
        sheet: tall ? fan(outline, Math.max(allowed, GROUND)) : null,
        fill: filled && meets ? fan(outline, GROUND) : null,
      }));
      this.drawn.push(...rings.filter((ring) => ring.length > 2).map((ring) => ({ line: closed(ring), colour: RING, sheet: null, fill: null })));
    },

    // The lines round the plate, once: posts up to the rods and on to the
    // lid, and the plate's outline at either height.
    rails(plate) {
      if (this.frames && this.frames.plate === plate) return this.frames;
      if (this.frames) [this.frames.rod, this.frames.lid].forEach((lines) => this.stage.renderer.drop(lines));
      const { rod, lid } = this.limits;
      const shape = plate.shape;
      const every = shape.length > CORNERS ? shape.length / 4 : 1;
      const posts = [];
      for (let at = 0; at < shape.length; at += every) posts.push(shape[Math.floor(at)]);
      const up = (from, to) => posts.flatMap((at) => [...at, from, ...at, to]);
      const round = (z) => shape.flatMap((a, at) => [...a, z, ...shape[(at + 1) % shape.length], z]);
      const r = this.stage.renderer;
      this.frames = { plate, rod: r.lines([...up(GROUND, rod), ...round(rod)]), lid: r.lines([...up(rod, lid), ...round(lid)]) };
      return this.frames;
    },

    // The plate the limits are for, while it is the one shown.
    plate() {
      const { stage, limits } = this;
      if (!limits || !stage.model.project || limits.project !== stage.model.project.id || limits.plate !== stage.plateId()) return null;
      return stage.scene.plates.find((held) => held.id === limits.plate) || null;
    },

    // What the lines take up, for the camera to see all of.
    box() {
      const plate = this.plate();
      return plate && plate.box ? [[plate.box[0], plate.box[1], 0], [plate.box[2], plate.box[3], this.limits.lid]] : null;
    },

    draw(frame) {
      const { stage } = this;
      const plate = this.plate();
      if (!plate) return;
      const r = stage.renderer;
      const matrix = M.multiply(frame.projection, frame.view);
      if (plate.shape) {
        const rails = this.rails(plate);
        r.drawLines(rails.rod, matrix, ROD, WIDE);
        r.drawLines(rails.lid, matrix, LID, WIDE);
      }
      this.drawn.forEach((one) => r.drawLines(one.line, matrix, one.colour, WIDE));
      r.blend(true);
      this.drawn.forEach((one) => {
        if (one.fill) r.drawFlat(one.fill, matrix, FILL);
        if (one.sheet) r.drawFlat(one.sheet, matrix, SHEET);
      });
      r.blend(false);
    },
  };

  GL.clearances = clearances;
})(window.EdgeGL);
