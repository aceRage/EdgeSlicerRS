'use strict';

// Where the tools' panels stand over the 3D stage (every `.edit-panel`:
// the number fields, painting, Cut, Measure and the rest).
//
// At first they stand at the stage's right, under the toolbar's row, and
// if the object they are about is under them when one opens, the view is
// moved aside, no further than needed, so that it is not, and back when
// the last one closes. (The reference
// draws its gizmo windows under the toolbar, in the middle of the view.)
// A panel is moved by its header; from then on all of them stand there,
// until it is put back: one place, so a tool opened next is where the
// last one was left. It is kept while the app runs, as a distance from
// the nearer side, so it holds for panels of other widths and for a
// window made larger or smaller.

window.EdgeGL = window.EdgeGL || {};

(function (GL) {
  // The room left round a panel, the stage's own inset.
  const GAP = 12;
  // A panel is never pushed so low that less than this shows of it.
  const LEAST = 240;
  // Let go this near to where it stood at first, it is put back there.
  const SNAP = 24;
  const KEY = 'edge.tool-panels';

  // Of the row under the toolbar: `side` the panel is nearer to, how far
  // `along` from it, and its `top`.
  function kept() {
    try {
      const place = JSON.parse(sessionStorage.getItem(KEY));
      if (place && ['left', 'right'].includes(place.side) && Number.isFinite(place.along) && Number.isFinite(place.top)) return place;
    } catch { /* none, or not to be had */ }
    return null;
  }

  const panels = {
    host: null,
    place: null,
    // What was shown when last looked, to tell a panel that opens.
    shown: new WeakSet(),
    held: null,
    // Where the view looked before it was moved out of a panel's way, and
    // since.
    moved: null,

    init(host) {
      this.host = host;
      this.place = kept();
      const stage = host.stageNode;
      this.sizes = new ResizeObserver(() => this.settle());
      this.sizes.observe(stage);
      new MutationObserver(() => this.look()).observe(stage, { childList: true, subtree: true, attributes: true, attributeFilter: ['hidden'] });
      stage.addEventListener('pointerdown', (event) => this.take(event));
      stage.addEventListener('pointermove', (event) => this.move(event));
      for (const over of ['pointerup', 'pointercancel']) stage.addEventListener(over, (event) => this.drop(event));
      stage.addEventListener('dblclick', (event) => { if (this.headOf(event)) this.dock(); });
      this.look();
    },

    // A panel's header: its title, and the button that puts it back.
    head(title) {
      const { el } = this.host;
      const back = el('button', { type: 'button', className: 'icon tool panel-back', title: t('Put the panel back at the side') });
      back.setAttribute('aria-label', back.title);
      const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      svg.setAttribute('viewBox', '0 0 16 16');
      svg.setAttribute('aria-hidden', 'true');
      const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      line.setAttribute('d', 'M2.5,3h11v10h-11ZM10.5,3v10M4,8h4M6.4,6.2L8.2,8L6.4,9.8');
      svg.append(line);
      back.append(svg);
      back.addEventListener('click', () => this.dock());
      return el('h3', { className: 'panel-head' }, el('span', { textContent: title }), back);
    },

    nodes() {
      return [...this.host.stageNode.querySelectorAll(':scope > .edit-panel')];
    },

    // In a window of one column the panels stand at the stage's foot.
    fixed() {
      return window.matchMedia('(max-width: 760px)').matches;
    },

    look() {
      for (const node of this.nodes()) {
        const was = this.shown.has(node);
        if (node.hidden) {
          this.shown.delete(node);
          if (was) this.sizes.unobserve(node);
        } else if (!was) {
          this.shown.add(node);
          this.sizes.observe(node);
          this.stand(node);
          this.clear(node);
        }
      }
      if (this.moved && this.nodes().every((node) => node.hidden)) this.restore();
    },

    settle() {
      for (const node of this.nodes()) if (!node.hidden) this.stand(node);
    },

    // The least `top`: under the toolbar, which takes more rows on a
    // narrow stage.
    under() {
      const bar = document.getElementById('edit-bar');
      return bar && bar.offsetHeight ? bar.offsetTop + bar.offsetHeight + 8 : GAP;
    },

    // Puts one where they stand now, all of it on the stage.
    stand(node) {
      const { place } = this;
      const own = Boolean(place) && !this.fixed();
      node.classList.toggle('moved', own);
      // At its side it stands under the toolbar, however many rows that has.
      const style = own ? this.within(node, place) : { left: '', right: '', top: this.fixed() ? '' : `${this.under()}px`, maxHeight: '' };
      for (const [name, value] of Object.entries(style)) if (node.style[name] !== value) node.style[name] = value;
    },

    within(node, { side, along, top }) {
      const stage = this.host.stageNode;
      const [width, height] = [stage.clientWidth, stage.clientHeight];
      const whole = Math.min(node.scrollHeight + node.offsetHeight - node.clientHeight, LEAST);
      const y = Math.max(this.under(), Math.min(top, height - GAP - whole));
      const x = Math.max(GAP, Math.min(along, width - GAP - node.offsetWidth));
      return {
        left: side === 'left' ? `${x}px` : 'auto',
        right: side === 'right' ? `${x}px` : 'auto',
        top: `${y}px`,
        maxHeight: `${Math.max(height - GAP - y, whole)}px`,
      };
    },

    // ---- by its header ----

    headOf(event) {
      const head = event.target.closest && event.target.closest('.panel-head');
      return head && !event.target.closest('button') ? head : null;
    },

    take(event) {
      if (event.button !== 0 || this.held || this.fixed() || !this.headOf(event)) return;
      const node = event.target.closest('.edit-panel');
      event.preventDefault();
      this.held = { node, id: event.pointerId, from: [event.clientX, event.clientY], at: [node.offsetLeft, node.offsetTop], moving: false };
      // On the panel, not the header: a tool may draw its panel anew.
      node.setPointerCapture(event.pointerId);
    },

    move(event) {
      const { held } = this;
      if (!held || event.pointerId !== held.id) return;
      const by = [event.clientX - held.from[0], event.clientY - held.from[1]];
      if (!held.moving && Math.hypot(...by) < 4) return;
      held.moving = true;
      held.node.classList.add('held');
      const wide = this.host.stageNode.clientWidth;
      const left = Math.max(GAP, Math.min(held.at[0] + by[0], wide - GAP - held.node.offsetWidth));
      const right = wide - left - held.node.offsetWidth;
      this.place = { side: left < right ? 'left' : 'right', along: Math.round(Math.min(left, right)), top: Math.round(held.at[1] + by[1]) };
      this.settle();
    },

    drop(event) {
      const { held } = this;
      if (!held || event.pointerId !== held.id) return;
      this.held = null;
      held.node.classList.remove('held');
      if (!held.moving) return;
      const { side, along, top } = this.place;
      if (side === 'right' && along - GAP < SNAP && top - this.under() < SNAP) this.dock();
      else {
        // What is kept is where it came to stand.
        this.place = { side, along, top: held.node.offsetTop };
        this.keep();
      }
    },

    // Back at the side, where they stand at first.
    dock() {
      this.place = null;
      this.keep();
      this.settle();
      for (const node of this.nodes()) if (!node.hidden) this.clear(node);
    },

    keep() {
      try {
        if (this.place) sessionStorage.setItem(KEY, JSON.stringify(this.place)); else sessionStorage.removeItem(KEY);
      } catch { /* kept by the page alone */ }
    },

    // ---- the view beside it ----

    // How far the view goes sideways so that what spans `from` to `to` in
    // it is clear of a panel whose left edge is at `edge`, on a stage
    // whose free part begins at `start`: as little as will do, and to the
    // middle of what is free where it is too wide for that.
    aside(from, to, start, edge, both = false) {
      if (to <= edge && !(both && from < start)) return 0;
      if (to - from > edge - start) return (start + edge) / 2 - (from + to) / 2;
      return to > edge ? edge - to : start - from;
    },

    // Left, top, right and bottom of the larger part of the stage that no
    // panel stands on.
    free() {
      const stage = this.host.stageNode;
      const [width, height] = [stage.clientWidth, stage.clientHeight];
      const room = [GAP, this.under(), width - GAP, height - GAP];
      for (const node of this.nodes()) {
        if (node.hidden) continue;
        const [from, to] = [node.offsetLeft, node.offsetLeft + node.offsetWidth];
        if (this.fixed()) room[3] = Math.min(room[3], node.offsetTop - GAP);
        else if (from > width - to) room[2] = Math.min(room[2], from - GAP);
        else room[0] = Math.max(room[0], to + GAP);
      }
      const pane = this.pane();
      if (pane && pane < room[2] - LEAST) room[0] = Math.max(room[0], pane);
      return room;
    },

    // Where the stage is free of the UV Editor, when that stands at the
    // left; 0 when there is none, or it stands elsewhere.
    pane() {
      const node = document.getElementById('uv-pane');
      if (!node || node.offsetLeft > this.host.stageNode.clientWidth / 3) return 0;
      return node.offsetLeft + node.offsetWidth + GAP;
    },

    // It opened: what the tool is about goes between it and the panel.
    aroundPane() {
      for (const node of this.nodes()) if (!node.hidden) this.clear(node);
    },

    // Moves the view so that what the tool is about is not under it, until
    // the last panel closes.
    clear(node) {
      const { edit } = GL;
      if (this.place || this.fixed() || !edit || !edit.editing() || node.id === 'arrange-panel') return;
      const chosen = edit.chosen();
      if (!chosen) return;
      const { stage } = edit;
      const plates = document.getElementById('plates');
      const beside = plates && plates.offsetWidth ? plates.offsetLeft + plates.offsetWidth + GAP : GAP;
      const start = Math.max(beside, this.pane());
      const edge = node.offsetLeft - GAP;
      // The number fields are low; the other panels grow as their tools
      // are used, down to the stage's foot.
      const foot = node.id === 'edit-panel' ? node.offsetTop + node.offsetHeight + GAP : Infinity;
      const { camera } = stage;
      const from = this.moved && this.still() ? this.moved.from : camera.target.slice();
      // Twice: in perspective what is nearer moves further.
      for (let turn = 0; turn < 2; turn += 1) {
        const frame = stage.matrices();
        const corners = GL.math.corners(chosen.box).map((corner) => edit.toView(frame, corner));
        const [xs, ys] = [corners.map((at) => at[0] + stage.canvas.offsetLeft), corners.map((at) => at[1])];
        if (Math.min(...ys) > foot || Math.max(...ys) < node.offsetTop - GAP) return;
        const by = this.aside(Math.min(...xs), Math.max(...xs), start, edge, start > beside);
        if (Math.abs(by) < 1) return;
        camera.pan(by, 0);
        this.moved = { from, to: camera.target.slice() };
        stage.frame();
      }
    },

    // Whether the view still looks where it was moved to: not after it was
    // panned, zoomed or turned, or another project came up.
    still() {
      const { camera } = GL.edit.stage;
      return this.moved.to.every((at, axis) => at === camera.target[axis]);
    },

    // The last panel closed: the view goes back where it was, unless it
    // was moved by hand since.
    restore() {
      const { stage } = GL.edit;
      if (this.still()) {
        stage.camera.target = this.moved.from;
        stage.frame();
      }
      this.moved = null;
    },
  };

  GL.panels = panels;
})(window.EdgeGL);
