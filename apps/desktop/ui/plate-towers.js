'use strict';

// Each plate's own prime tower in Prepare (GLCanvas3D.cpp `reload_scene`,
// 3DScene.cpp `load_wipe_tower_preview`): where the session says the slice
// lays it (`plate_towers`), as large as it is reckoned to be and once the
// plate is sliced as large as it was laid. It is seen through and shown in
// the plate's filaments, front to back.
(function (GL) {
  const M = GL.math;
  // How much is seen through it, and how bright its top, its sides and its
  // brim are.
  const ALPHA = 0.66;
  const TOP = 1;
  const SIDE = 0.82;
  const BRIM = 0.5;
  const EDGE = [1, 1, 1, 0.55];
  const HELD = [1, 1, 1, 1];
  // Where it cannot stand, or may not be printed.
  const WRONG = [0.95, 0.3, 0.3];
  const BRIM_HIGH = 0.2;

  // What of a convex polygon lies where `side` is not negative; `side` runs
  // evenly across it.
  function half(polygon, side) {
    const kept = [];
    polygon.forEach((a, at) => {
      const b = polygon[(at + 1) % polygon.length];
      const [from, to] = [side(a), side(b)];
      if (from >= 0) kept.push(a);
      if ((from < 0) !== (to < 0)) {
        const part = from / (from - to);
        kept.push([a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]);
      }
    });
    return kept;
  }

  // An outline that runs counter-clockwise as triangles that do not lie on one
  // another, by cutting off a corner at a time; seen through, one that does
  // would show.
  function ears(outline) {
    const left = outline.slice();
    const triangles = [];
    const turn = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    while (left.length > 2) {
      const round = (at) => [left[(at + left.length - 1) % left.length], left[at], left[(at + 1) % left.length]];
      const at = left.findIndex((_, index) => {
        const [a, b, c] = round(index);
        const area = turn(a, b, c);
        return area === 0 || (area > 0 && !left.some((p) => turn(a, b, p) > 0 && turn(b, c, p) > 0 && turn(c, a, p) > 0));
      });
      if (at < 0) break;
      triangles.push(round(at));
      left.splice(at, 1);
    }
    return triangles;
  }

  const towers = {
    stage: null,
    key: '',
    turn: 0,
    // The plate whose tower is selected, and the one that is being.
    plate: null,
    choosing: null,
    // Which moved towers were spoken of.
    said: new Set(),
    list: [],

    // Asks for the towers when the project, an edit, its settings or which
    // plates are sliced are not those they were asked for.
    want(stage, key) {
      this.stage = stage;
      const { project, settled } = stage.model;
      const whole = `${key}:${(project.plates || []).map((plate) => (plate.sliced ? plate.id : '')).join()}:${project.sliced}`;
      if (whole === this.key && settled === this.settled) return;
      if (this.project !== project.id) { this.take([]); this.plate = null; }
      Object.assign(this, { key: whole, settled, project: project.id });
      const turn = ++this.turn;
      stage.call('plate_towers', { project: project.id }).then((answer) => {
        if (turn !== this.turn) return;
        this.take(answer.towers);
        if (this.plate !== null && GL.edit) GL.edit.refresh();
        answer.towers.filter((tower) => tower.moved).forEach((tower) => {
          const once = `${project.id}:${tower.moved}:${tower.corner}`;
          if (this.said.has(once)) return;
          this.said.add(once);
          stage.host.say(tower.moved);
        });
        stage.frame();
      }).catch((error) => { if (turn === this.turn) stage.host.say(error.message, true); });
    },

    take(list) {
      const r = this.stage.renderer;
      this.list.forEach((tower) => {
        if (!tower.meshes) return;
        tower.meshes.bands.forEach((band) => [band.top, band.side].forEach((mesh) => r.drop(mesh)));
        [tower.meshes.brim, tower.meshes.edges].forEach((mesh) => r.drop(mesh));
      });
      this.list = list;
    },

    // The tower that is selected. Nothing else is with it.
    picked() {
      return this.list.find((tower) => tower.plate === this.plate) || null;
    },

    choose(tower) {
      if (this.plate === tower.plate) return;
      this.choosing = tower.plate;
      this.stage.select([]);
    },

    // The selection has changed: a tower stays selected only if it is what
    // was selected.
    selectionChanged() {
      [this.plate, this.choosing] = [this.choosing, null];
    },

    // What "Rotate" turns: the tower selected, where it can be turned.
    toTurn() {
      const tower = this.picked();
      if (!tower || !tower.turns) return null;
      const middle = [...tower.middle, tower.height / 2];
      return { tower, copies: [], pivot: middle, centre: middle, radius: Math.hypot(tower.width, tower.depth, tower.height) / 2 };
    },

    // Every plate's turned with the one that is, by as much as it is being
    // turned; one setting has them all.
    spin(angle) {
      this.list.forEach((tower) => { tower.spin = angle; });
      this.stage.frame();
    },

    // It is drawn turned until the session has said where it stands.
    async rotate(tower, by, commit) {
      if (Math.abs(by) >= 0.005 && await commit({ op: 'plate_tower_turn', angle: tower.turned + by })) return;
      this.spin(0);
    },

    // Its brim, and of each filament its part of the top and the sides, as
    // triangles, once.
    shapes(tower) {
      if (tower.meshes) return tower.meshes;
      const [sin, cos] = [Math.sin(tower.turned * Math.PI / 180), Math.cos(tower.turned * Math.PI / 180)];
      const [x, y] = tower.corner;
      const onBed = (right, back) => [x + right * cos - back * sin, y + right * sin + back * cos];
      // How far back a point is from the tower's front.
      const back = (point) => (point[1] - y) * cos - (point[0] - x) * sin - tower.offset[1];
      const fan = (points, z) => points.slice(2).flatMap((point, at) => [...points[0], z, ...points[at + 1], z, ...point, z]);
      const round = (outline, each) => outline.flatMap((a, at) => each(a, outline[(at + 1) % outline.length]));
      const count = Math.max(tower.filaments.length, 1);
      const r = this.stage.renderer;
      const bands = tower.filaments.map((filament, at) => {
        // The first and the last take what stands out in front and behind.
        const [front, end] = [at ? tower.depth * at / count : -Infinity, at + 1 < count ? tower.depth * (at + 1) / count : Infinity];
        const inside = (polygon) => {
          const from = front === -Infinity ? polygon : half(polygon, (point) => back(point) - front);
          return end === Infinity ? from : half(from, (point) => end - back(point));
        };
        const top = tower.slabs.flatMap((slab) => ears(inside(slab.outline)).flatMap((three) => fan(three, slab.top)));
        const side = tower.slabs.flatMap((slab) => round(slab.outline, (a, b) => {
          const line = inside([a, b]);
          if (line.length < 2) return [];
          const [c, d] = line;
          return [...c, slab.bottom, ...d, slab.bottom, ...d, slab.top, ...c, slab.bottom, ...d, slab.top, ...c, slab.top];
        }));
        return { filament, top: r.triangles(top), side: r.triangles(side) };
      });
      const last = tower.slabs[tower.slabs.length - 1];
      // Up its sides, where they turn sharply.
      const corners = ({ outline, bottom, top }) => outline.flatMap((at, index) => {
        const [before, after] = [outline[(index + outline.length - 1) % outline.length], outline[(index + 1) % outline.length]];
        const turn = Math.atan2(after[1] - at[1], after[0] - at[0]) - Math.atan2(at[1] - before[1], at[0] - before[0]);
        return Math.cos(turn) < 0.8 ? [...at, bottom, ...at, top] : [];
      });
      tower.meshes = {
        bands,
        brim: r.triangles([
          ...ears(tower.ground).flatMap((three) => fan(three, BRIM_HIGH)),
          ...round(tower.ground, (a, b) => [...a, 0, ...b, 0, ...b, BRIM_HIGH, ...a, 0, ...b, BRIM_HIGH, ...a, BRIM_HIGH]),
        ]),
        edges: r.lines([...round(last.outline, (a, b) => [...a, last.top, ...b, last.top]), ...corners(last)]),
      };
      return tower.meshes;
    },

    draw(frame) {
      if (!this.list.length) return;
      const r = this.stage.renderer;
      const whole = M.multiply(frame.projection, frame.view);
      const colours = this.stage.scene.data ? this.stage.scene.data.colours : [];
      this.list.forEach((tower) => {
        if (this.stage.scene.away(tower.plate)) return;
        const shapes = this.shapes(tower);
        const matrix = this.shifted(whole, tower);
        const paint = (filament, bright) => [...(tower.wrong ? WRONG : GL.filamentColour(colours, filament)).map((part) => part * bright), ALPHA];
        const all = () => {
          r.drawFlat(shapes.brim, matrix, paint(tower.filaments[0], BRIM));
          shapes.bands.forEach((band) => {
            r.drawFlat(band.side, matrix, paint(band.filament, SIDE));
            r.drawFlat(band.top, matrix, paint(band.filament, TOP));
          });
        };
        // Its nearest surface alone is seen, not its far walls through it.
        r.blend(false);
        r.gl.colorMask(false, false, false, false);
        all();
        r.gl.colorMask(true, true, true, true);
        r.blend(true);
        all();
        r.drawLines(shapes.edges, matrix, tower.by || tower.plate === this.plate ? HELD : EDGE, tower.plate === this.plate ? 2 : 1.25);
        r.blend(false);
      });
    },

    // Moved and turned by as much as it is being.
    shifted(matrix, { by, spin, middle: [x, y] }) {
      const moved = by ? M.multiply(matrix, M.translation(by[0], by[1], 0)) : matrix;
      if (!spin) return moved;
      const [sin, cos] = [Math.sin(spin), Math.cos(spin)];
      const turned = [cos, sin, 0, 0, -sin, cos, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
      return M.chain(moved, M.translation(x, y, 0), turned, M.translation(-x, -y, 0));
    },

    // Every tower in the colour of its number, for what is under the pointer.
    drawPicked(matrix, first) {
      this.list.forEach((tower, index) => {
        if (this.stage.scene.away(tower.plate)) return;
        const { bands, brim } = this.shapes(tower);
        const at = this.shifted(matrix, tower);
        [brim, ...bands.flatMap((band) => [band.top, band.side])]
          .forEach((mesh) => this.stage.renderer.drawFlat(mesh, at, GL.Renderer.pickColour(first + index)));
      });
    },

    // Taken where the pointer meets it, so that it stays under the pointer:
    // how high the line of sight enters the box round it.
    grab(tower, x, y) {
      const ray = this.stage.camera.ray(x, y);
      const [low, high] = [Math.min, Math.max].map((most) => [0, 1].map((axis) => most(...tower.ground.map((at) => at[axis]))));
      const near = [[...low, 0], [...high, tower.height]].reduce((ends, end) => ends.map((times, axis) => [...times, (end[axis] - ray.origin[axis]) / ray.direction[axis]]), [[], [], []])
        .reduce((most, times) => (times.some(Number.isNaN) ? most : Math.max(most, Math.min(...times))), -Infinity);
      const height = Math.min(Math.max(ray.origin[2] + ray.direction[2] * near, 0), tower.height);
      // A click selects it.
      return { kind: 'plateTower', tower, height, x, y, tap: () => this.choose(tower) };
    },

    drag(grab, x, y) {
      const { camera } = this.stage;
      const { tower } = grab;
      this.choose(tower);
      if (!grab.from) grab.from = camera.onGround(grab.x, grab.y, grab.height);
      const at = camera.onGround(x, y, grab.height);
      if (!grab.from || !at || !tower.room) return;
      const [low, high] = tower.room;
      tower.by = tower.corner.map((from, axis) => Math.min(Math.max(from + at[axis] - grab.from[axis], low[axis]), high[axis]) - from);
      this.stage.frame();
    },

    async drop({ tower }, done, commit) {
      const { by } = tower;
      // It is drawn where it was dropped until the session has said where it
      // stands.
      const moved = done && by && Math.hypot(...by) > 0.01;
      if (moved && await commit({ op: 'plate_tower_move', plate: tower.plate, corner: tower.corner.map((from, axis) => from + by[axis]) })) return;
      tower.by = null;
      this.stage.frame();
    },
  };
  GL.plateTowers = towers;
})(window.EdgeGL);
