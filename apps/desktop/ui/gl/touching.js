'use strict';

// "Show Surface Collision" (GUI/SurfaceCollisionView.cpp): in Prepare,
// where the surfaces of any two parts touch, in blue, and where they cross,
// in red; faces lying on one another are filled. The session finds them
// (src/api/touching.rs); the lines are as wide on the screen however near
// they are looked at.
(function (GL) {
  const M = GL.math;
  const TOUCH = [0, 0.75, 1, 1];
  const CROSS = [1, 0.2, 0.1, 1];
  const FILL = [0, 0.75, 1, 0.45];
  const WIDTH = 2.5;

  GL.Touching = class {
    constructor(stage) {
      this.stage = stage;
      this.asked = false;
      this.turn = 0;
      this.found = null;
    }

    drop() {
      const { renderer } = this.stage;
      for (const thing of Object.values(this.found || {})) renderer.drop(thing);
      this.found = null;
    }

    // The model has changed: nothing is drawn where a part was until it is
    // worked out again.
    changed() {
      this.asked = false;
      this.turn += 1;
      this.drop();
    }

    async ask() {
      this.asked = true;
      const turn = ++this.turn;
      const { stage } = this;
      try {
        const answer = await stage.bytes('surface_collisions', { project: stage.model.project.id });
        if (turn !== this.turn) return;
        this.drop();
        const counts = new Uint32Array(answer, 4, 3);
        const at = [16];
        for (const count of counts) at.push(at[at.length - 1] + count * 4);
        const [touch, cross, fill] = [0, 1, 2].map((kind) => new Float32Array(answer, at[kind], counts[kind]));
        this.found = { touch: stage.renderer.lines(touch), cross: stage.renderer.lines(cross), fill: stage.renderer.triangles(fill) };
        stage.frame();
      } catch (error) {
        if (turn === this.turn) stage.host.say(error.message, true);
      }
    }

    draw(frame) {
      const { stage } = this;
      if (!stage.prefs.touching) {
        if (this.asked) this.changed();
        return;
      }
      if (!this.asked) { this.ask(); return; }
      // While something is moved the lines are where it was.
      if (!this.found || (GL.edit && GL.edit.held)) return;
      const r = stage.renderer;
      const matrix = M.multiply(frame.projection, frame.view);
      const gl = r.gl;
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-2, -4);
      r.drawLines(this.found.touch, matrix, TOUCH, WIDTH);
      r.drawLines(this.found.cross, matrix, CROSS, WIDTH);
      if (this.found.fill.count) {
        r.blend(true);
        r.drawFlat(this.found.fill, matrix, FILL);
        r.blend(false);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);
    }
  };
})(window.EdgeGL);
