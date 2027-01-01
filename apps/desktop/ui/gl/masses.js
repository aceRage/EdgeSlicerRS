'use strict';

// "Show Center of Mass" (GLCanvas3D.cpp `CenterOfMass`): a marker where the
// centre of mass of each plate, object, piece and support is, in Prepare of
// the model and in Preview of the print; pressed, it says what it weighs.
// The session works them out (src/api/masses.rs). The markers are laid over
// the scene as its labels are, so they are seen through what they lie in.
(function (GL) {
  const M = GL.math;

  const titles = () => ({
    plate: t('Plate center of mass'), piece: t('Part center of mass'),
    support: t('Support center of mass'), assembly: t('Assembly center of mass'),
    object: t('Object center of mass'),
  });
  // Each smaller than the one before, so that markers at one place still show.
  const ORDER = ['plate', 'object', 'support', 'piece'];
  // The sign for it: a ball in quarters.
  const BALL = '<svg viewBox="-10 -10 20 20" aria-hidden="true"><circle r="9"/><path d="M0 0V-9A9 9 0 0 1 9 0ZM0 0V9A9 9 0 0 1-9 0Z"/><circle class="ring" r="9"/></svg>';

  class Masses {
    constructor(stage, parent) {
      this.stage = stage;
      this.layerOf = el('div', { className: 'gl-masses', hidden: true });
      this.card = el('div', { className: 'gl-mass-card', hidden: true });
      this.card.setAttribute('role', 'dialog');
      parent.append(this.layerOf, this.card);
      this.drop();
    }

    // Nothing to show until asked again.
    drop() {
      this.markers = [];
      this.asked = null;
      this.picked = null;
      this.turn = (this.turn || 0) + 1;
    }

    // What the markers would be of: the project as it stands, or the layers
    // of a print shown.
    wanted() {
      const { stage } = this;
      const { model, scene } = stage;
      if (!stage.prefs.masses || !model || !model.project) return null;
      if (model.tab === 'prepare') {
        // The other tools work on the surface the markers would cover.
        return !scene.data || !stage.surfaceFree() ? null : { name: 'model_masses', args: { project: model.project.id }, of: model.project.id, key: 'model' };
      }
      const range = model.tab === 'preview' ? stage.range() : null;
      if (!range) return null;
      const layer = range.high;
      const plate = stage.plateId();
      return { name: 'print_masses', args: { project: model.project.id, plate, layer }, layer, of: stage.print, key: `p${layer}` };
    }

    // The model has changed: worked out again when next shown.
    changed() {
      if (this.asked === 'model') this.asked = null;
    }

    async ask(wanted) {
      this.asked = wanted.key;
      const turn = ++this.turn;
      try {
        const answer = await this.stage.call(wanted.name, wanted.args);
        if (turn !== this.turn) return;
        // The same one stays picked while there are as many.
        const same = this.markers.length === answer.markers.length;
        if (!same) this.picked = null;
        this.markers = answer.markers;
        this.layer = wanted.layer ?? null;
        this.stage.frame();
      } catch (error) {
        if (turn === this.turn) this.stage.host.say(error.message, true);
      }
    }

    // Puts the markers where the scene drawn has them.
    show(frame) {
      const wanted = this.wanted();
      this.layerOf.hidden = !wanted;
      if (!wanted) { this.card.hidden = true; return; }
      // The markers are of another print or project: not these.
      if (wanted.of !== this.of) this.drop();
      this.of = wanted.of;
      if (wanted.key !== this.asked) this.ask(wanted);
      const origin = wanted.layer === undefined ? [0, 0] : this.stage.plateOrigin() || [0, 0];
      const matrix = M.multiply(frame.projection, frame.view);
      const [width, height] = this.stage.renderer.css;
      const spots = [];
      this.markers.forEach((marker, index) => {
        for (const part of wanted.layer === undefined ? ['whole'] : ['whole', 'so_far']) {
          const sum = marker[part];
          if (!sum) continue;
          const at = M.point(matrix, [sum.centre[0] + origin[0], sum.centre[1] + origin[1], sum.centre[2]]);
          spots.push({ marker, index, part, sum, x: (at[0] * 0.5 + 0.5) * width, y: (1 - (at[1] * 0.5 + 0.5)) * height });
        }
      });
      // What is printed so far over the finished print, small over large.
      spots.sort((a, b) => (a.part === b.part ? ORDER.indexOf(a.marker.kind) - ORDER.indexOf(b.marker.kind) : a.part === 'whole' ? -1 : 1));
      const nodes = this.layerOf.children;
      while (nodes.length > spots.length) this.layerOf.lastChild.remove();
      while (nodes.length < spots.length) {
        const node = el('button', { type: 'button', innerHTML: BALL });
        node.addEventListener('click', () => {
          const { index, part } = node.spot;
          const again = this.picked && this.picked.index === index && this.picked.part === part;
          this.picked = again ? null : { index, part };
          this.stage.frame();
        });
        this.layerOf.append(node);
      }
      const names = titles();
      let chosen = null;
      spots.forEach((spot, at) => {
        const node = nodes[at];
        node.spot = spot;
        const { kind, assembly } = spot.marker;
        node.className = `${kind}${wanted.layer !== undefined && spot.part === 'whole' ? ' finished' : ''}`;
        const title = names[kind === 'object' && assembly ? 'assembly' : kind];
        if (node.title !== title) { node.title = title; node.setAttribute('aria-label', title); }
        node.style.left = `${spot.x}px`;
        node.style.top = `${spot.y}px`;
        const own = this.picked && this.picked.index === spot.index && this.picked.part === spot.part;
        node.setAttribute('aria-expanded', String(Boolean(own)));
        if (own) chosen = { spot, title };
      });
      this.details(chosen, wanted);
    }

    // What the marker chosen stands for, beside it on the stage: the canvas
    // runs on under what stands at the sides, the card does not.
    details(chosen, wanted) {
      this.card.hidden = !chosen;
      if (!chosen) return;
      const { marker, part, sum, y } = chosen.spot;
      const x = this.stage.canvas.offsetLeft + chosen.spot.x;
      const { clientWidth: width, clientHeight: height } = this.card.parentNode;
      const digits = (value, count) => value.toFixed(count);
      const xyz = (values, count, unit) => `X: ${digits(values[0], count)}, Y: ${digits(values[1], count)}, Z: ${digits(values[2], count)} ${unit}`;
      const row = (name, value) => [el('dt', { textContent: name }), el('dd', { textContent: value })];
      const origin = marker.low;
      const close = el('button', { type: 'button', className: 'icon', textContent: '✕', title: t('Close') });
      close.setAttribute('aria-label', t('Close'));
      close.addEventListener('click', () => { this.picked = null; this.stage.frame(); });
      const printed = wanted.layer === undefined ? [] : [el('p', { className: 'quiet', textContent: part === 'whole' ? t('Finished print') : fmt(t('Printed up to layer %1%'), wanted.layer + 1) })];
      this.card.setAttribute('aria-label', chosen.title);
      this.card.replaceChildren(
        el('header', {}, el('b', { textContent: chosen.title }), close), ...printed,
        el('dl', {},
          ...row(t('Weight'), `${digits(sum.grams, 2)} g`),
          ...row(t('Volume'), `${digits(sum.volume / 1000, 2)} cm³`),
          ...row(t('Center in bounding box'), xyz(sum.centre.map((at, axis) => at - origin[axis]), 2, t('mm'))),
          ...row(t('Bounding box size'), xyz(marker.high.map((at, axis) => at - marker.low[axis]), 2, t('mm'))),
          ...row(t('Moment of inertia'), xyz(sum.inertia, 0, 'g·mm²')),
        ),
      );
      const box = this.card.getBoundingClientRect();
      this.card.style.left = `${Math.max(4, x + 18 + box.width > width ? x - 18 - box.width : x + 18)}px`;
      this.card.style.top = `${Math.max(4, Math.min(height - box.height - 4, y - box.height / 2))}px`;
    }
  }

  GL.Masses = Masses;
})(window.EdgeGL);
