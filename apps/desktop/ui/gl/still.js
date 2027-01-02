'use strict';

// Preview while the view stands still. A line of a print is often two or
// three pixels wide, and each pixel then catches its light side or its dark
// one by chance, which shows as rings and blotches on a curved surface. So
// once nothing has changed for a moment the same picture is drawn several
// times more, each moved by a part of a pixel, and their average is shown:
// what three.js's SSAARenderPass and TAARenderPass do, written anew here.
// A few are drawn in each frame, no faster than the graphics card is done
// with them, and when they are all in nothing is drawn any more.
(function (GL) {
  const M = GL.math;
  // How long the view has to stand still first, and how long all the
  // pictures together may take: a print that is slow to draw gets fewer,
  // and none when there is no time for LEAST.
  const WAIT = 140;
  const ROOM = 700;
  const MOST = 32;
  const LEAST = 4;
  // The most drawn in one frame.
  const AT_ONCE = 4;

  // Where picture `at` is moved to, in pixels: spread evenly over one pixel
  // however many there are (the R2 sequence), the first not at all.
  function offset(at) {
    const part = (by) => ((0.5 + at * by) % 1) - 0.5;
    return [part(0.7548776662466927), part(0.5698402909980532)];
  }

  // How many pictures there is time for when one takes `cost` ms.
  function count(cost) {
    const many = Math.min(MOST, Math.floor(ROOM / Math.max(cost, 1)));
    return many < LEAST ? 0 : many;
  }

  class Still {
    // `paint(frame)` draws the view with the matrices it is given;
    // `wanted()` says whether it is still one to be drawn finely.
    constructor(renderer, paint, wanted) {
      this.renderer = renderer;
      this.paint = paint;
      this.wanted = wanted;
      this.held = null;
      this.timer = 0;
      this.pending = 0;
      // How many pictures what is on the screen is the average of.
      this.shown = 0;
    }

    // The view is drawn anew: what was gathered is of no use now.
    drop() {
      clearTimeout(this.timer);
      if (this.pending) cancelAnimationFrame(this.pending);
      [this.timer, this.pending, this.shown] = [0, 0, 0];
      this.release();
    }

    release() {
      const { held } = this;
      if (!held) return;
      const gl = this.renderer.gl;
      if (held.fence) gl.deleteSync(held.fence);
      held.textures.forEach((texture) => gl.deleteTexture(texture));
      gl.deleteFramebuffer(held.target);
      this.held = null;
    }

    // The view has been drawn with `frame`; unless it is again, it is
    // drawn finely in a moment.
    later(frame) {
      this.timer = setTimeout(() => {
        this.timer = 0;
        this.begin(frame);
      }, WAIT);
    }

    // The view as it was last drawn, once more: what the average takes the
    // place of little by little, and how long a picture takes.
    begin(frame) {
      if (!this.wanted() || !this.open(frame)) return;
      const { held } = this;
      this.paint(frame);
      this.copy(held.before);
      this.fence();
      this.next();
    }

    next() {
      this.pending = requestAnimationFrame(() => {
        this.pending = 0;
        this.step();
      });
    }

    fence() {
      const { gl } = this.renderer;
      this.held.fence = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
      gl.flush();
      this.held.since = performance.now();
      this.held.waited = 0;
    }

    step() {
      const { held } = this;
      const { gl } = this.renderer;
      if (!held) return;
      if (gl.isContextLost() || !this.wanted()) { this.release(); return; }
      if (held.fence) {
        held.waited += 1;
        if (gl.getSyncParameter(held.fence, gl.SYNC_STATUS) !== gl.SIGNALED) {
          // Nothing is waited for without end.
          if (performance.now() - held.since < 5000) this.next(); else this.release();
          return;
        }
        gl.deleteSync(held.fence);
        held.fence = null;
        if (!held.many) {
          held.many = count(performance.now() - held.since);
          if (!held.many) { this.release(); return; }
        } else if (held.waited > 1) held.batch = Math.max(1, held.batch >> 1);
        else held.batch = Math.min(AT_ONCE, held.batch * 2);
      }
      const until = Math.min(held.many, held.done + held.batch);
      while (held.done < until) this.add();
      this.show(held.done / held.many);
      if (held.done === held.many) { this.release(); return; }
      this.fence();
      this.next();
    }

    // All of it at once, for a picture of the page. Answers how many
    // pictures it is the average of, 0 for the view as it is while it moves.
    now(frame) {
      this.drop();
      if (!this.open(frame)) return 0;
      const { held, renderer: { gl } } = this;
      // Reading a pixel waits for all that has been drawn.
      const waited = () => gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
      waited();
      const since = performance.now();
      this.add();
      waited();
      held.many = count(performance.now() - since);
      if (held.many) {
        while (held.done < held.many) this.add();
        this.show(1);
      } else this.paint(frame);
      this.release();
      return this.shown;
    }

    // Somewhere to gather the pictures in. False when the card has none.
    open(frame) {
      const { gl, size: [width, height] } = this.renderer;
      if (gl.isContextLost()) return false;
      // Sixteen bits a colour; where they cannot be drawn into, ten, which
      // every WebGL2 has.
      const deep = gl.getExtension('EXT_color_buffer_float') || gl.getExtension('EXT_color_buffer_half_float');
      const target = gl.createFramebuffer();
      gl.bindFramebuffer(gl.FRAMEBUFFER, target);
      const sum = this.renderer.plainTexture(deep ? gl.RGBA16F : gl.RGB10_A2, gl.COLOR_ATTACHMENT0, width, height);
      const whole = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
      gl.clearColor(0, 0, 0, 0);
      if (whole) gl.clear(gl.COLOR_BUFFER_BIT);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      const [one, before] = [0, 1].map(() => this.renderer.pictureOf(width, height));
      this.held = { frame, width, height, target, sum, one, before, textures: [sum, one, before], fence: null, since: 0, waited: 0, many: 0, done: 0, batch: 1 };
      if (!whole) this.release();
      return whole;
    }

    // What is drawn on the view, into `texture`.
    copy(texture) {
      const { gl } = this.renderer;
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.copyTexSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 0, 0, this.held.width, this.held.height);
    }

    // One picture more.
    add() {
      const { held, renderer } = this;
      const { gl } = renderer;
      const [x, y] = offset(held.done);
      const moved = M.multiply(M.translation((2 * x) / held.width, (2 * y) / held.height, 0), held.frame.projection);
      this.paint({ ...held.frame, projection: moved, still: true });
      this.copy(held.one);
      gl.bindFramebuffer(gl.FRAMEBUFFER, held.target);
      // With ten bits, each counts for its part of the most there may be.
      renderer.overlay(held.one, null, 1 / MOST, 0, true);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      held.done += 1;
    }

    // The average so far on the view, `part` of it over what was there.
    show(part) {
      const { held, renderer } = this;
      renderer.overlay(held.sum, held.before, MOST / held.done, 1 - part, false);
      this.shown = part === 1 ? held.done : 0;
    }
  }

  Still.offset = offset;
  Still.count = count;
  GL.Still = Still;
})(window.EdgeGL);
