'use strict';

// The projection frame of "Texture displacement" (TextureProjectorFrame.cpp):
// the layer's image over the stage, moved by its head and sized by its
// sides, through which it is laid on the model. Its border is the image's
// edge. What is under it stays in reach: the model is turned, moved and
// painted through it. (The reference's is a window of its own, over which
// the pointer does nothing.)

window.EdgeGL = window.EdgeGL || {};

(function (GL) {
  // No side is shorter (`show_projector`), and no less of it than this
  // stays on the stage.
  const LEAST = 48;
  const HEAD = 26;
  // The sides and corners it is sized by: which of left, top, right and
  // bottom each moves.
  const GRIPS = { n: [0, 1, 0, 0], s: [0, 0, 0, 1], w: [1, 0, 0, 0], e: [0, 0, 1, 0], nw: [1, 1, 0, 0], ne: [0, 1, 1, 0], sw: [1, 0, 0, 1], se: [0, 0, 1, 1] };

  const projector = {
    node: null,
    // Left, top, width and height of the image on the stage; kept while
    // the app runs, for its place is what is laid on.
    place: null,
    // 20 to 255 (`set_opacity`).
    opacity: 140,
    closed: null,

    get shown() { return Boolean(this.node); },

    // Shows it over the stage; `picture(img)` fills it, `closed` is told
    // when it is closed by its own button.
    show(el, picture, closed) {
      this.closed = closed;
      if (this.node) { picture(this.image); return; }
      const stage = document.getElementById('stage');
      this.image = el('img', { alt: '', draggable: false });
      this.gate = el('div', { className: 'projector-gate' }, this.image);
      const shut = el('button', { type: 'button', className: 'icon tool', title: t('Close') });
      shut.setAttribute('aria-label', t('Close'));
      shut.append(GL.painter.icon('M3.5,3.5l9,9M12.5,3.5l-9,9'));
      shut.addEventListener('click', () => { this.hide(); if (this.closed) this.closed(); });
      const head = el('div', { className: 'projector-head', tabIndex: 0, title: t('Projection frame - drag over the model, then Apply') },
        el('span', { textContent: t('Projection frame - drag over the model, then Apply') }), shut);
      this.node = el('div', { className: 'projector', role: 'group' }, this.gate, head);
      this.node.setAttribute('aria-label', t('Projection frame'));
      this.drag(head, [1, 1, 1, 1], shut);
      for (const [side, moves] of Object.entries(GRIPS)) {
        const grip = el('i', { className: `projector-grip ${side}` });
        this.node.append(grip);
        this.drag(grip, moves);
      }
      // The arrows move it, with Shift they size it.
      head.addEventListener('keydown', (event) => {
        const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
        if (!by || event.target !== head) return;
        event.preventDefault();
        event.stopPropagation();
        const [x, y] = by.map((c) => c * (event.altKey ? 1 : 8));
        this.put(this.place, event.shiftKey ? [0, 0, 1, 1] : [1, 1, 1, 1], x, y);
      });
      // Under the panels, over the model.
      document.getElementById('plates').before(this.node);
      if (!this.place) {
        // Half of what the panels leave free, in the middle of it.
        const [left, top, right, bottom] = GL.panels.free();
        const [wide, high] = [right - left, bottom - top - HEAD].map((side) => Math.max(160, side / 2));
        this.place = [(left + right - wide) / 2, (top + HEAD + bottom - high) / 2, wide, high];
      }
      this.stay = new ResizeObserver(() => this.put(this.place, [0, 0, 0, 0], 0, 0));
      this.stay.observe(stage);
      this.put(this.place, [0, 0, 0, 0], 0, 0);
      this.fade(this.opacity);
      picture(this.image);
    },

    hide() {
      if (!this.node) return;
      this.stay.disconnect();
      this.node.remove();
      this.node = null;
    },

    fade(opacity) {
      this.opacity = opacity;
      if (this.image) this.image.style.opacity = String(opacity / 255);
    },

    // Its place with the sides that `moves` names moved by (x, y).
    put([left, top, wide, high], moves, x, y) {
      const stage = document.getElementById('stage');
      let [l, u, r, d] = [left + moves[0] * x, top + moves[1] * y, left + wide + moves[2] * x, top + high + moves[3] * y];
      if (r - l < LEAST) { if (moves[0]) l = r - LEAST; else r = l + LEAST; }
      if (d - u < LEAST) { if (moves[1]) u = d - LEAST; else d = u + LEAST; }
      // Its head stays in reach, whatever the stage is made to.
      const aside = Math.min(0, stage.clientWidth - LEAST - l) + Math.max(0, LEAST - r);
      const down = Math.max(0, HEAD - u) + Math.min(0, stage.clientHeight - LEAST - u);
      const whole = moves[0] === moves[2] && moves[1] === moves[3];
      if (whole) { l += aside; r += aside; u += down; d += down; } else { u = Math.max(u, HEAD); }
      this.place = [l, u, r - l, d - u];
      Object.assign(this.node.style, { left: `${l}px`, top: `${u}px`, width: `${r - l}px`, height: `${d - u}px` });
    },

    drag(node, moves, but) {
      node.addEventListener('pointerdown', (event) => {
        if (event.button !== 0 || (but && but.contains(event.target))) return;
        event.preventDefault();
        event.stopPropagation();
        node.focus({ preventScroll: true });
        node.setPointerCapture(event.pointerId);
        const from = this.place;
        const move = (now) => this.put(from, moves, now.clientX - event.clientX, now.clientY - event.clientY);
        const end = () => {
          node.removeEventListener('pointermove', move);
          node.removeEventListener('pointerup', end);
          node.removeEventListener('pointercancel', end);
        };
        node.addEventListener('pointermove', move);
        node.addEventListener('pointerup', end);
        node.addEventListener('pointercancel', end);
      });
    },

    // Left, top, width and height of the image in the 3D view's pixels.
    over(canvas) {
      const [gate, view] = [this.gate.getBoundingClientRect(), canvas.getBoundingClientRect()];
      return [gate.left - view.left, gate.top - view.top, gate.width, gate.height];
    },
  };

  GL.projector = projector;
})(window.EdgeGL);
