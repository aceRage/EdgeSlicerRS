'use strict';

// The objects' own prime towers on the plate in Prepare, printed object by
// object (`prime_tower_per_object`; GLCanvas3D.cpp `reload_scene`): each
// where the session says it will stand (`object_towers`), red where it was
// dragged to and has no room. It moves along with its copy. A drag keeps
// where it was dropped on the object (`tower_move`), as the reference does
// (`do_move`), and is a step of the history.
(function (GL) {
  const M = GL.math;
  const PLAIN = [0.62, 0.7, 0.78];
  const REFUSED = [0.95, 0.3, 0.3];
  // How bright its top, its sides and its brim are, and how much is seen
  // through them.
  const TOP = [1, 0.75];
  const SIDE = [0.72, 0.75];
  const BRIM = [0.85, 0.4];

  const towers = {
    stage: null,
    key: '',
    turn: 0,
    list: [],

    // Asks for the towers when the project, an edit or its settings are not
    // those they were planned for.
    want(stage, key) {
      this.stage = stage;
      const { project, settled } = stage.model;
      if (key === this.key && settled === this.settled) return;
      if (this.project !== project.id) this.take([]);
      Object.assign(this, { key, settled, project: project.id });
      const turn = ++this.turn;
      stage.call('object_towers', { project: project.id }).then((answer) => {
        if (turn !== this.turn) return;
        this.take(answer.towers);
        stage.frame();
      }).catch((error) => { if (turn === this.turn) stage.host.say(error.message, true); });
    },

    take(list) {
      const renderer = this.stage.renderer;
      this.list.forEach((tower) => Object.values(tower.meshes || {}).forEach((mesh) => renderer.drop(mesh)));
      this.list = list.map((tower) => ({ ...tower, from: this.standing(tower.copy), by: [0, 0] }));
    },

    placing(copy) {
      const data = this.stage.scene.data;
      return data ? data.placings.find((placing) => placing.id === copy) : null;
    },

    standing(copy) {
      const placing = this.placing(copy);
      return placing ? [placing.matrix[12], placing.matrix[13]] : null;
    },

    // How far it stands from where it was planned: as far as its copy was
    // moved since, and as far as it is dragged. Null once its copy is gone.
    shift(tower) {
      const at = this.standing(tower.copy);
      if (!at) return null;
      const from = tower.from || at;
      return [at[0] - from[0] + tower.by[0], at[1] - from[1] + tower.by[1]];
    },

    // Its top, its sides and its brim as triangles, once.
    shapes(tower) {
      if (tower.meshes) return tower.meshes;
      const fan = (points, z) => points.slice(2).flatMap((point, at) => [...points[0], z, ...points[at + 1], z, ...point, z]);
      const sides = tower.walls.flatMap((a, at) => {
        const b = tower.walls[(at + 1) % tower.walls.length];
        const h = tower.height;
        return [...a, 0, ...b, 0, ...b, h, ...a, 0, ...b, h, ...a, h];
      });
      const r = this.stage.renderer;
      tower.meshes = { top: r.triangles(fan(tower.walls, tower.height)), side: r.triangles(sides), brim: r.triangles(fan(tower.ground, 0.1)) };
      return tower.meshes;
    },

    draw(frame) {
      if (!this.list.length) return;
      const r = this.stage.renderer;
      const matrix = M.multiply(frame.projection, frame.view);
      r.blend(true);
      this.list.forEach((tower) => {
        const by = this.shift(tower);
        if (!by) return;
        const at = M.multiply(matrix, M.translation(by[0], by[1], 0));
        const shapes = this.shapes(tower);
        const colour = tower.rejected ? REFUSED : PLAIN;
        const paint = ([bright, alpha]) => [...colour.map((part) => part * bright), alpha];
        r.drawFlat(shapes.brim, at, paint(BRIM));
        r.drawFlat(shapes.side, at, paint(SIDE));
        r.drawFlat(shapes.top, at, paint(TOP));
      });
      r.blend(false);
    },

    // The nearest tower under a pixel and how high it was met: the line of
    // sight cut by the walls' planes, the bed's and the top's.
    at(x, y) {
      const ray = this.stage.camera.ray(x, y);
      let best = null;
      this.list.forEach((tower) => {
        const by = this.shift(tower);
        if (!by) return;
        let [near, far] = [-Infinity, Infinity];
        const cut = (normal, reach) => {
          const toward = M.dot(ray.direction, normal);
          const left = reach - M.dot(ray.origin, normal);
          if (Math.abs(toward) < 1e-9) { if (left < 0) far = -Infinity; return; }
          if (toward < 0) near = Math.max(near, left / toward);
          else far = Math.min(far, left / toward);
        };
        cut([0, 0, 1], tower.height);
        cut([0, 0, -1], 0);
        tower.walls.forEach((a, index) => {
          const b = tower.walls[(index + 1) % tower.walls.length];
          const out = [b[1] - a[1], a[0] - b[0], 0];
          cut(out, out[0] * (a[0] + by[0]) + out[1] * (a[1] + by[1]));
        });
        if (near > far || (best && best.near <= near)) return;
        best = { tower, near, height: ray.origin[2] + ray.direction[2] * near };
      });
      return best;
    },

    grab(x, y) {
      const hit = this.at(x, y);
      return hit ? { kind: 'tower', tower: hit.tower, height: hit.height, x, y } : null;
    },

    // The menu of the tower under a pixel; false when there is none. The
    // reference has no way back to where the slicer puts it but undo.
    menu(x, y, event) {
      const hit = this.at(x, y);
      if (!hit) return false;
      const back = () => GL.edit.commit({ op: 'tower_move', copy: hit.tower.copy, offset: null });
      this.stage.host.menu(event.clientX, event.clientY, [[t('Reset Position'), back, { disabled: !hit.tower.dragged }]]);
      return true;
    },

    drag(grab, x, y) {
      const { camera } = this.stage;
      if (!grab.from) grab.from = camera.onGround(grab.x, grab.y, grab.height);
      const at = camera.onGround(x, y, grab.height);
      if (!grab.from || !at) return;
      grab.tower.by = [at[0] - grab.from[0], at[1] - grab.from[1]];
      grab.tower.held = true;
      this.stage.frame();
    },

    async drop(grab, done, commit) {
      const { tower } = grab;
      const by = tower.by;
      if (done && tower.held && Math.hypot(...by) > 0.01) {
        const offset = [0, 1].map((axis) => tower.corner[axis] - tower.middle[axis] + by[axis]);
        // Drawn where it was dropped until it is planned again.
        const was = tower.rejected;
        tower.rejected = false;
        if (await commit({ op: 'tower_move', copy: tower.copy, offset })) return;
        tower.rejected = was;
      }
      tower.by = [0, 0];
      this.stage.frame();
    },
  };
  GL.towers = towers;
})(window.EdgeGL);
