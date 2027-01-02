'use strict';

// Prepare as an editor: the tools that change what stands on the plates.
// What the reference offers here is its main toolbar (GLCanvas3D.cpp
// `_init_main_toolbar`), its Move, Rotate and Scale gizmos
// (Gizmos/GLGizmoMove.cpp, GLGizmoRotate.cpp, GLGizmoScale.cpp) with their
// number fields (Gizmos/GizmoObjectManipulation.cpp), dragging an object
// across the bed (GLCanvas3D.cpp `on_mouse`), and undo and redo.
//
// Nothing is changed here but what is seen while a drag lasts. Every edit
// is one call, `scene_edit`, and the session answers with the project and
// its scene as they then are; `undo` and `redo` answer the same. The 3D
// stage (gl/stage.js) hands the pointer over (`grab`, `drag`, `drop`,
// `hover`) and draws the handles (`draw`); objects.js lists what there is.
(function (GL) {
  const M = GL.math;

  const PLAIN = [0.92, 0.92, 0.92, 1];
  // A handle taken up or under the pointer.
  const HOT = [1, 0.84, 0.3, 1];
  const UNIT = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
  // Takes +Z to each axis in turn, as gl/scene.js turns the bed's axes.
  const TURN = [
    [0, 0, -1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1],
    M.identity(),
  ];
  // In pixels: how long a move arrow is, how large a handle, and how near
  // the pointer takes one up.
  const [ARROW, TIP, KNOB, GRIP] = [84, 13, 9, 9];
  // GLGizmoRotate.cpp: Offset, the snap regions (a third and two thirds of
  // the radius: eighths of a turn; the radius to a tenth beyond: 5 degrees).
  const RING_OFFSET = 5;
  // GLGizmoMove.hpp, GLGizmoScale.cpp `m_snap_step`: with Shift held.
  const [MOVE_STEP, SCALE_STEP] = [1, 0.05];
  // How much of an object stays over the bed (`SINKING_MIN_Z_THRESHOLD`).
  const LEAST_OVER = 0.05;
  // GizmoObjectManipulation.cpp `do_render_move_window`.
  const DROP_WORDS = {
    drop: t('Move the selection along Z so that its lowest point touches the bed.'),
    auto: t('On: the object always rests on the bed. Off: it keeps the height you give it, for example to sit on top of another object.'),
    // The reference says here that a typed Z is not kept, which is not so
    // of one under 0.
    typed: 'Auto-Drop is on: an object raised off the bed goes back to it, and one below it is sunk into it. Turn Auto-Drop off (Move tool, or the right-click menu) to keep a height.',
  };
  // GLGizmoBase.cpp FLATTEN_COLOR, FLATTEN_HOVER_COLOR: the faces to lay
  // an object on, and the one under the pointer.
  const [FACE, FACE_HOT] = [[0.96, 0.93, 0.93, 0.5], [1, 1, 1, 0.75]];

  const TOOLS = {
    move: { name: t('Move'), key: 'm', icon: 'M8,1.5v13M1.5,8h13M8,1.5l-2,2M8,1.5l2,2M8,14.5l-2-2M8,14.5l2-2M1.5,8l2-2M1.5,8l2,2M14.5,8l-2-2M14.5,8l-2,2' },
    rotate: { name: t('Rotate'), key: 'r', icon: 'M13.5,8a5.5,5.5,0,1,1-1.6-3.9M13.5,1.5v3h-3' },
    scale: { name: t('Scale'), key: 's', icon: 'M1.5,14.5h6v-6h-6ZM9.5,6.5l5-5M14.5,1.5h-4M14.5,1.5v4' },
    // GLGizmoFlatten.cpp: for one object at a time (`is_selection_supported`).
    flatten: { name: t('Lay on face'), key: 'f', one: true, icon: 'M1.5,14.5h13M4.5,11.5l2-8l7,3l-3,5Z' },
    // GLGizmoCut.cpp: for one whole copy (`on_is_activable`:
    // `is_single_full_instance`); cut.js.
    cut: { name: t('Cut'), key: 'c', one: true, cut: true, icon: 'M3.5,2.5h9v11h-9ZM1,8h14M12.5,5.5l2.5,2.5l-2.5,2.5' },
    // GLGizmoSplitToFit.cpp: for one whole copy; no key, as there;
    // split-to-fit.js.
    fit: { name: t('Split to Fit'), one: true, fit: true, icon: 'M1.5,3.5h5v4h-5ZM9.5,3.5h5v4h-5ZM1.5,10.5h5v4h-5ZM9.5,10.5h5v4h-5ZM8,1v14.5M1,9h14' },
    // GLGizmoMeshBoolean.cpp: for one whole copy of an object of several
    // volumes of any kind (`on_is_activable`); boolean.js.
    boolean: { name: t('Mesh Boolean'), key: 'b', one: true, boolean: true, icon: 'M1.5,1.5h8v8h-8ZM6.5,6.5h8v8h-8Z' },
    // The painting tools (paint.js), each on one whole copy
    // (GLGizmoPainterBase.cpp `on_is_activable`: `is_single_full_instance`),
    // in the reference's order (GLGizmosManager.cpp `init`).
    supports: { name: t('Support Painting'), key: 'l', one: true, paint: 'supports', icon: 'M2.5,14.5h11M5,14.5v-5M11,14.5v-5M3.5,9.5h9M8,9.5v-4M5.5,5.5h5l-2.5-4Z' },
    seam: { name: t('Seam painting'), key: 'p', one: true, paint: 'seam', icon: 'M8,1.5a6.5,6.5,0,1,0,0.01,0ZM8,1.5v13' },
    fuzzy_skin: { name: t('Paint-on fuzzy skin'), key: 'h', one: true, paint: 'fuzzy_skin', icon: 'M2,13.5l1.5-2l1.5,1l1.5-2l1.5,1l1.5-2l1.5,1l1.5-2l1.5,1M3.5,8.5l7-7l3,3l-7,7' },
    color: { name: t('Color Painting'), key: 'n', one: true, paint: 'color', icon: 'M9.5,1.5l5,5l-7,7l-5-5ZM2.5,8.5l-1,6h6M6,5l5,5' },
    // GLGizmoTextureDisplacement.cpp: painted like these, a layer at a time;
    // no key, as there; texture.js.
    texture: { name: t('Texture displacement'), one: true, paint: 'texture', icon: 'M1.5,5l2-2.5l3,3l3-3l3,3l2-2.5M1.5,9l2-2.5l3,3l3-3l3,3l2-2.5M1.5,13.5h13' },
    // GLGizmoBrimEars.cpp: on one whole copy; ears.js.
    ears: { name: t('Brim Ears'), key: 'e', one: true, ears: true, icon: 'M4,4h8v8h-8ZM4,1.5a2.5,2.5,0,1,0,0.01,0M12,9.5a2.5,2.5,0,1,0,0.01,0' },
    // GLGizmoEmboss.cpp: on a text part, or adding one to the object
    // selected, or an object of a text with nothing selected; text.js.
    // The icon is the reference's T (toolbar_text.svg) drawn in lines.
    text: { name: t('Emboss'), key: 't', text: true, icon: 'M2,1.5h12v3h-4.5v10h-3v-10h-4.5Z' },
    // GLGizmoSVG.cpp: on a part made of a drawing, opened from its menu and
    // when one is added; no button, as there; svg.js.
    svg: { name: t('SVG'), svg: true },
    // GLGizmoEdit.cpp: on any part there is, the one that is pointed at; no
    // key, as there; shaping.js.
    shape: { name: t('Edit'), shape: true, icon: 'M1.5,6.5l6-2.5l6,2.5l-6,2.5ZM1.5,6.5v5l6,3l6-3v-5M7.5,9v5.5M7.5,6v-4.5M5.5,3l2-2l2,2' },
    // GLGizmoSculpt.cpp: the same; sculpting.js.
    sculpt: { name: t('Sculpt'), shape: true, icon: 'M1.5,13.5c1-5.5 3.5-8 6.5-8s5.5,2.5 6.5,8ZM8,5.5v-4M5.8,3.4l2.2-2.2l2.2,2.2' },
    // GLGizmoMeasure.cpp and GLGizmoAssembly.cpp: on anything there is, with
    // nothing selected too; measure.js.
    measure: { name: t('Measure'), key: 'u', measure: true, icon: 'M1.5,11l9.5-9.5l3.5,3.5l-9.5,9.5ZM4,8.5l1.5,1.5M6.5,6l2,2M9,3.5l1.5,1.5' },
    assemble: { name: t('Assemble'), key: 'y', measure: true, icon: 'M1.5,8.5h13v6h-13ZM4.5,1.5h7v4h-7ZM8,5.5v3M6.5,7l1.5,1.5l1.5-1.5' },
  };
  const ICONS = {
    add: 'M1.5,12.5v-9a1,1,0,0,1,1-1h3l1.5,2h6.5a1,1,0,0,1,1,1v7a1,1,0,0,1-1,1h-11A1,1,0,0,1,1.5,12.5ZM8,7v4M6,9h4',
    addPlate: 'M1.5,11.5l6.5,3l6.5-3l-6.5-3ZM8,1.5v5M5.5,4h5',
    arrange: 'M1.5,1.5h5v5h-5ZM9.5,1.5h5v5h-5ZM1.5,9.5h5v5h-5ZM9.5,9.5h5v5h-5Z',
    orient: 'M2,14.5h12M4.5,14.5v-5h7v5M2.5,7a5.5,5.5,0,0,1,10.5-3M13.5,1.5v3h-3',
    splitObjects: 'M1.5,4.5h5v8h-5ZM9.5,2.5h5v5h-5ZM9.5,10.5h5v3h-5ZM8,1v14',
    splitParts: 'M1.5,3.5h13v9h-13ZM6.5,3.5v9M10.5,3.5v9',
    // Layers closer together towards the top (vlh.js).
    layers: 'M2,13.5h12M2,10h12M2,7.5h12M2,5.5h12M2,4h12M2,2.8h12',
    undo: 'M5,3.5l-3,3l3,3M2,6.5h7.5a4,4,0,0,1,0,8h-3.5',
    redo: 'M11,3.5l3,3l-3,3M14,6.5h-7.5a4,4,0,0,0,0,8h3.5',
  };

  const col = (m, c) => [m[4 * c], m[4 * c + 1], m[4 * c + 2]];
  const copyBox = (box) => (box ? [box[0].slice(), box[1].slice()] : null);
  // A 3 by 3 given as rows, as a matrix of the scene's kind.
  const linear = (r) => [r[0][0], r[1][0], r[2][0], 0, r[0][1], r[1][1], r[2][1], 0, r[0][2], r[1][2], r[2][2], 0, 0, 0, 0, 1];
  // `inner` done about `centre` instead of about the origin.
  const about = (centre, inner) => M.chain(M.translation(...centre), inner, M.translation(-centre[0], -centre[1], -centre[2]));
  // The box round a box (in an object's own coordinates) where a matrix puts it.
  const boxUnder = (matrix, local) => {
    let box = null;
    for (const corner of M.corners(local)) {
      const at = M.point(matrix, corner);
      box = M.union(box, [at, at]);
    }
    return box;
  };
  const degrees = (radians) => (radians * 180) / Math.PI;
  const radians = (value) => (value * Math.PI) / 180;
  const round = (value, digits = 2) => {
    const power = 10 ** digits;
    const rounded = Math.round(value * power) / power;
    return Object.is(rounded, -0) ? 0 : rounded;
  };

  // The turn of a matrix without its sizes, as three rows, and the sizes:
  // how long each of the object's own axes has become.
  // A mirrored object (its matrix turns it inside out) is taken as
  // mirrored along its own X and then turned, as the reference splits an
  // instance's transform into turn, size and mirror (`flip`).
  function turnOf(matrix) {
    const sizes = [0, 1, 2].map((c) => M.length(col(matrix, c)) || 1);
    const flip = M.determinant3(matrix) < 0;
    const cols = [0, 1, 2].map((c) => M.scale(col(matrix, c), (c === 0 && flip ? -1 : 1) / sizes[c]));
    return { sizes, flip, rows: [0, 1, 2].map((r) => [cols[0][r], cols[1][r], cols[2][r]]) };
  }

  // The angles about X, Y and Z, in that order of turning, that make a
  // turn: the reference's own way of writing an orientation
  // (libslic3r/Geometry.cpp, R = Rz * Ry * Rx).
  function anglesOf(rows) {
    const sy = Math.max(-1, Math.min(1, -rows[2][0]));
    const y = Math.asin(sy);
    if (Math.abs(sy) > 0.999999) return [Math.atan2(-rows[1][2], rows[1][1]), y, 0];
    return [Math.atan2(rows[2][1], rows[2][2]), y, Math.atan2(rows[1][0], rows[0][0])];
  }

  function turnFrom([x, y, z]) {
    const R = M.rows;
    return R.multiply(R.about(UNIT[2], z), R.multiply(R.about(UNIT[1], y), R.about(UNIT[0], x)));
  }

  const svg = (path) => {
    const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    node.setAttribute('viewBox', '0 0 16 16');
    node.setAttribute('aria-hidden', 'true');
    const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    line.setAttribute('d', path);
    node.append(line);
    return node;
  };

  const edit = {
    host: null,
    stage: null,
    // The tool that is open: 'move', 'rotate', 'scale' or null.
    tool: null,
    // The handle under the pointer, by its id.
    hot: null,
    // A drag that is going on.
    held: null,
    // An edit that is on its way to the session.
    busy: false,
    // What the number fields keep between edits.
    fields: { uniform: true, frame: 'world', relative: [0, 0, 0], of: '' },
    shapes: null,

    init(host) {
      this.host = host;
      this.stage = host.stage;
      if (!this.stage.active) return;
      this.build();
      document.addEventListener('keydown', (event) => this.key(event));
      GL.edit = this;
      // The painting tools, with what they need of this.
      if (GL.cutter) GL.cutter.init(host, this);
      if (GL.mesher) GL.mesher.init(host, this);
      if (GL.texter) GL.texter.init(host, this);
      if (GL.svger) GL.svger.init(host, this);
      window.ImageObject.init(host, this);
      window.ImageTrace.init(host, this);
      if (GL.measurer) GL.measurer.init(host, this);
      if (GL.shaper) GL.shaper.init(host, this);
      if (GL.sculptor) GL.sculptor.init(host, this);
      if (GL.vlh) GL.vlh.init(host, this);
      if (GL.ears) GL.ears.init(host, this);
      if (GL.splitFit) GL.splitFit.init(host, this);
      GL.faceUnder.init(this);
      if (GL.painter) {
        GL.painter.init({
          ...host,
          data: () => this.data(),
          filamentCount: () => this.filamentCount(),
          filamentNames: () => this.filamentNames(),
          bytes: (name, args) => this.stage.bytes(name, args),
          toolClosed: () => { this.tool = null; this.refresh(); },
        });
      }
    },

    // ---- what is laid over the stage ----

    build() {
      const { el } = this.host;
      const button = (id, label, tip, path, act) => {
        const node = el('button', { type: 'button', className: 'icon tool', id: `edit-${id}`, title: tip });
        node.setAttribute('aria-label', label);
        node.append(svg(path));
        node.addEventListener('click', () => { node.blur(); act(); });
        return node;
      };
      const gap = () => el('span', { className: 'toolbar-gap' });
      this.buttons = {
        add: button('add', t('Add'), `${t('Add')} [Ctrl+I]`, ICONS.add, () => this.add()),
        addPlate: button('add-plate', t('Add plate'), t('Add plate'), ICONS.addPlate, async () => {
          if (await this.commit({ op: 'add_plate' })) this.stage.fit('plates');
        }),
        // A click opens the options beside it, as the reference's toolbar
        // item does (GLCanvas3D.cpp `_render_arrange_menu`); their
        // "Arrange" and the A key arrange.
        // "Auto orient" (GLCanvas3D.cpp `_init_main_toolbar`, the item
        // "orient"): a click orients what is selected, or everything.
        orient: button('orient', t('Auto orient all/selected objects'), `${t('Auto orient all/selected objects')} [Q]\n${t('Auto orient all objects on current plate')} [${t('Shift+')}Q]`, ICONS.orient, () => this.orient(false)),
        arrange: button('arrange', t('Arrange all objects'), `${t('Arrange all objects')} [A]\n${t('Arrange objects on selected plates')} [Shift+A]`, ICONS.arrange, () => this.toggleArrangeMenu()),
        splitObjects: button('split-objects', t('Split to objects'), t('Split to objects'), ICONS.splitObjects, () => this.split(true)),
        splitParts: button('split-parts', t('Split to parts'), t('Split to parts'), ICONS.splitParts, () => this.split(false)),
        layers: button('layers-editing', t('Variable layer height'), t('Variable layer height'), ICONS.layers, () => GL.vlh && GL.vlh.toggle()),
        undo: button('undo', t('Undo'), `${t('Undo')} [Ctrl+Z]`, ICONS.undo, () => this.step('undo')),
        redo: button('redo', t('Redo'), `${t('Redo')} [Ctrl+Y]`, ICONS.redo, () => this.step('redo')),
      };
      for (const [tool, { name, key, icon }] of Object.entries(TOOLS).filter(([, each]) => each.icon)) {
        this.buttons[tool] = button(tool, name, key ? `${name} [${key.toUpperCase()}]` : name, icon, () => this.setTool(this.tool === tool ? null : tool));
        this.buttons[tool].setAttribute('aria-pressed', 'false');
      }
      const b = this.buttons;
      this.bar = el('div', { className: 'toolbar', id: 'edit-bar' },
        b.add, b.addPlate, gap(), b.orient, b.arrange, gap(), b.splitObjects, b.splitParts, b.layers, gap(), b.move, b.rotate, b.scale, b.flatten, b.cut, b.fit, b.boolean, b.shape, b.sculpt, gap(),
        b.supports, b.seam, b.fuzzy_skin, b.color, b.texture, b.ears, b.text, gap(), b.measure, b.assemble, gap(), b.undo, b.redo);
      this.bar.setAttribute('role', 'toolbar');
      this.bar.setAttribute('aria-label', t('Prepare'));
      this.buttons.arrange.setAttribute('aria-pressed', 'false');
      this.panel = el('div', { className: 'edit-panel overlay', id: 'edit-panel', hidden: true });
      this.arrangeNode = el('div', { className: 'edit-panel overlay arrange-panel', id: 'arrange-panel', hidden: true });
      this.arrangeNode.setAttribute('role', 'group');
      this.arrangeNode.setAttribute('aria-label', t('Arrange options'));
      this.warning = el('p', { className: 'edit-warning overlay', id: 'edit-warning', hidden: true });
      this.warning.setAttribute('role', 'status');
      this.host.stageNode.append(this.bar, this.panel, this.arrangeNode, this.warning);
      Prefs.onChange(() => { if (this.tool === 'move') this.showFields(); });
      GL.panels.init(this.host);
    },

    // ---- what there is ----

    data() {
      const stage = this.stage;
      const project = this.host.project();
      return stage.scene.data && project && stage.scene.data.project === project.id ? stage.scene.data : null;
    },

    editing() {
      return this.host.tab() === 'prepare' && Boolean(this.host.project());
    },

    // Whether parts, not objects, are selected.
    partMode() {
      return this.stage.parts().size > 0;
    },

    // The parts selected, each as the tools take a copy: its `matrix` from
    // its own coordinates to the scene's (the copy's times the part's own,
    // `C` and `P`), its own box (`local`) and the box round it in the scene.
    partItems() {
      const data = this.data();
      const parts = this.stage.parts();
      if (!data || !parts.size) return [];
      const copy = data.placings.find((placing) => this.stage.selection().has(placing.id));
      if (!copy) return [];
      const object = data.objects[copy.object];
      const items = [];
      (object.part_list || []).forEach((part, at) => {
        if (!parts.has(part.id) || !part.box) return;
        const matrix = M.multiply(copy.matrix, part.matrix);
        items.push({
          id: part.id, part, at, copy, object: copy.object, objectId: object.id,
          C: copy.matrix, P: part.matrix, matrix, local: part.box, box: boxUnder(matrix, part.box), printable: copy.printable,
        });
      });
      return items;
    },

    // The box round the parts selected, for the scene to mark.
    partBox() {
      const chosen = this.partMode() ? this.chosen() : null;
      return chosen ? chosen.box : null;
    },

    // The copies selected, with the box round them; or the parts selected,
    // as copies of their own (`partItems`).
    chosen() {
      const data = this.data();
      if (!data) return null;
      const selection = this.stage.selection();
      if (this.partMode()) {
        const held = this.held && this.held.starts && this.held.starts[0] && this.held.starts[0].copy.at !== undefined ? this.held.starts.map((start) => start.copy) : null;
        return this.gather(held || this.partItems());
      }
      return this.gather(data.placings.filter((placing) => selection.has(placing.id)));
    },

    // What the tools need of some copies (or parts): the box round them,
    // its middle, what a turn goes about, how far out the handles are.
    gather(copies) {
      let box = null;
      for (const copy of copies) box = M.union(box, copy.box);
      if (!copies.length || !box) return null;
      const centre = M.centre(box);
      // What a turn goes about: the middle of the one object's own box,
      // which a turn leaves where it is, so that turning back comes back
      // (the reference turns a single instance about itself); for
      // several, the middle of the box round them all.
      const local = copies.length === 1 ? this.localBox(copies[0]) : null;
      const pivot = local ? M.point(copies[0].matrix, M.centre(local)) : centre;
      return { copies, box, centre, pivot, radius: M.length(M.sub(box[1], box[0])) / 2 };
    },

    // An object's own box, from its mesh; null until the mesh is here. A
    // part's own box, for a part.
    localBox(placing) {
      if (placing.local) return placing.local;
      const mesh = this.stage.scene.meshOf(placing.object);
      return mesh && mesh.box ? mesh.box : null;
    },

    // ---- the session ----

    // Shows what the session answered an edit with.
    take(answer, { select = false, part = false } = {}) {
      const project = answer.project;
      const copy = [...this.stage.selection()][0];
      this.stage.adopt(project, answer.scene);
      if (select && answer.made && answer.made.length) this.stage.select(answer.made);
      const parts = answer.part ? [answer.part] : answer.parts || [];
      if (part && parts.length && copy !== undefined) this.stage.selectParts(copy, parts);
      this.host.applied(project);
      this.host.say(answer.note || '', false);
      this.refresh();
    },

    // Makes one edit. False when it was refused, which is said.
    // Waits until the edit in hand is through, in the order asked: a key
    // or a click made meanwhile is not lost. False when another project
    // has come up in the meantime, whom the edit was not meant for.
    async free() {
      const project = this.host.project();
      if (!project) return false;
      const before = this.line;
      let through;
      this.line = new Promise((resolve) => { through = resolve; });
      await before;
      while (this.busy) await new Promise((resolve) => { window.setTimeout(resolve, 15); });
      // Whoever asked takes `busy` before the next one looks.
      window.setTimeout(through, 0);
      const now = this.host.project();
      return Boolean(now) && now.id === project.id;
    },

    async commit(args, more = {}) {
      if (!await this.free()) return false;
      const project = this.host.project();
      this.busy = true;
      try {
        const answer = await this.host.call('scene_edit', { project: project.id, ...args });
        this.take(answer, more);
        return answer || true;
      } catch (error) {
        this.host.say(error.message, true);
        return false;
      } finally {
        this.busy = false;
        this.refresh();
      }
    },

    async step(which) {
      // While "Cut" is open its plane's moves are taken back first.
      if (GL.cutter && GL.cutter.active() && this.editing() && GL.cutter.step(which)) return;
      if (!await this.free()) return;
      const project = this.host.project();
      if (!project.edit || !project.edit[which] || !this.editing()) return;
      this.busy = true;
      try {
        // Mesh Boolean's state goes into the history with the step, and
        // comes back with it (boolean.js `restore`).
        const kept = GL.mesher && GL.mesher.active() ? GL.mesher.state() : null;
        const answer = await this.host.call(which, { project: project.id, tool_state: kept });
        this.take(answer);
        if (GL.mesher && 'tool_state' in answer) GL.mesher.restore(answer.tool_state);
        if (GL.texter && GL.texter.active()) GL.texter.reread();
        if (GL.svger && GL.svger.active()) GL.svger.reread();
      } catch (error) {
        this.host.say(error.message, true);
      } finally {
        this.busy = false;
        this.refresh();
      }
    },

    // Sets where the copies selected stand: each by its matrix in the scene.
    // Parts are set within their object: the copy's matrix taken back off.
    place(name, copies) {
      if (copies.length && copies[0].local) {
        const back = M.invert(copies[0].C);
        return this.commit({ op: 'part_transform', object: copies[0].objectId, name, parts: copies.map((item) => ({ id: item.id, matrix: M.multiply(back, item.matrix) })) });
      }
      return this.commit({ op: 'transform', name, copies: copies.map((copy) => ({ id: copy.id, matrix: copy.matrix })) });
    },

    // While parts are dragged the scene draws them where they are taken.
    showMoving(items) {
      const scene = this.stage.scene;
      if (!items || !items.length || !items[0].local) { scene.moving = null; return; }
      const back = M.invert(items[0].C);
      scene.moving = { object: items[0].object, parts: new Map(items.map((item) => [item.at, M.chain(back, item.matrix, M.invert(item.P))])) };
    },

    // ---- the toolbar's own ----

    async add() {
      if (!this.editing()) return;
      const paths = await pickModels(this.host.remembered.get('model') || '');
      // A drawing is an object of its own that stays one (Plater.cpp
      // `import_svg_files`).
      const drawings = paths.filter((path) => /\.svg$/i.test(path));
      const how = GL.svger && GL.svger.asking(drawings.length);
      for (const path of drawings) await GL.svger.bring('part', null, null, { path }, how);
      const models = paths.filter((path) => !drawings.includes(path));
      // One project file is asked about as one dropped is, so that it can be
      // opened whole from here too. **Differs**: the reference's "Add"
      // offers its models only (`import_project_dialog`).
      if (models.length === 1 && /\.3mf$/i.test(models[0])) await attempt(() => this.takeProject(models[0], models[0].split(/[\\/]/).pop(), true));
      else await this.addFiles(models);
    },

    // Models' files put on the plate, in one step; a STEP file asks first
    // what it is cut by (step.js), then the session what else there is to
    // ask (app.js `bringing`). What of them cannot be read is said when the
    // others are in.
    // `shipped`: the app's own models, whose folder is not the one to open
    // next; `plate`: the plate they go on. Whether they were added.
    async addFiles(paths, settings = 'ask', { shipped = false, plate } = {}) {
      const project = this.host.project();
      const files = [];
      for (const path of paths) {
        const how = await window.StepFiles.options(path);
        if (how) files.push({ path, ...how });
      }
      if (!files.length || !project) return;
      const begun = await this.host.call('bring_begin', { project: project.id, files, settings, last: this.host.remembered.get('project-action') });
      const had = (this.data()?.objects || []).map((object) => object.id);
      const brought = await bringing(begun);
      const added = brought !== null && await this.commit({ op: 'add', brought, plate }, { select: true });
      if (added && !shipped) this.host.remembered.set('model', files[0].path);
      if (begun.failed.length) this.host.say(begun.failed.join('; '), true);
      if (added) await window.FileColours.check(had);
      return added;
    },

    // Files dropped on the window, by their paths (Plater.cpp
    // `load_files`): in the order of their names, the first project file
    // before all, then the other project files' models, then the rest
    // together. One that fails or is called off does not keep back the
    // others, and what went wrong is said when all are done: the status
    // holds one message, and the next file's would take its place.
    async takeFiles(paths) {
      const { say } = this.host;
      if (this.taking || document.querySelector('dialog[open]')) return;
      if (await this.takeGcode(paths)) return;
      if (!this.editing()) return;
      this.taking = true;
      try {
        const name = (path) => path.split(/[\\/]/).pop();
        const order = (a, b) => (name(a) < name(b) ? -1 : Number(name(a) > name(b)));
        const files = [...paths].sort(order);
        const is3mf = (path) => /\.3mf$/i.test(path);
        const [project, ...others] = files.filter(is3mf);
        const failed = [];
        const each = async (work) => {
          say('');
          await attempt(work);
          const status = $('status');
          if (status.classList.contains('error')) failed.push(status.textContent);
        };
        if (project) await each(() => this.takeProject(project, name(project)));
        for (const some of [others, files.filter((path) => !is3mf(path))]) if (some.length) await each(() => this.addFiles(some, 'leave'));
        if (failed.length) say(failed.join('; '), true);
      } finally {
        this.taking = false;
      }
    },

    // G-code dropped, on Preview too (Plater.cpp `load_files`): one file,
    // and nothing with it. Over a file only looked at, a project dropped is
    // opened as well, and models have nowhere to go. Whether that was all.
    async takeGcode(paths) {
      const gcode = paths.filter((path) => /\.gcode$/i.test(path));
      const looking = this.host.project()?.preview_only;
      const projects = looking ? paths.filter((path) => /\.3mf$/i.test(path)) : [];
      if (!gcode.length && !looking) return false;
      const tell = async (text) => { await confirmBox(t('G-code loading'), text, t('OK'), ''); return true; };
      if (gcode.length && gcode.length < paths.length) return tell(t('G-code files cannot be loaded with models together!'));
      if (gcode.length > 1) return tell(t('Only one G-code file can be opened at the same time.'));
      const [file] = [...gcode, ...projects];
      if (!file) return tell(t('Preview only mode:\nThe loaded file contains G-code only, cannot enter the Prepare page.'));
      this.taking = true;
      try { await attempt(() => openProject(file)); } finally { this.taking = false; }
      return true;
    },

    // A project file dropped (`open_3mf_file`, `determine_load_type`): what
    // is done with it goes by "Load Behaviour", which asks when there is
    // something in the project already as it comes ("Ask When Relevant").
    // What was chosen is offered first the next time
    // (`import_project_action`). Opened, it is a project of its own here and
    // does not take the place of the one shown.
    // `added`: picked with "Add", which asks unless only models are wanted.
    async takeProject(path, name, added = false) {
      const actions = ['open', 'geometry', 'settings'];
      const how = Prefs.get('project_load_behaviour');
      let action = { load_geometry_only: 1, load_geometry_with_settings: 2 }[how] || 0;
      if ((added && !action) || how === 'always_ask' || (how === 'ask_when_relevant' && this.data()?.objects.length)) {
        const { remembered } = this.host;
        action = await confirmBox(added ? t('Import project file') : t('Drop project file'), `${t('Please select an action')}: ${name}`, t('OK'), t('Cancel'), [
          { name: t('Open as project'), tip: t('Replaces the current project with this one. Its printer, filament and process settings and all its objects come in.') },
          { name: t('Import geometry only'), tip: t('Adds only the models to the current project. Settings set on an object or on one of its parts (and on modifiers) are not kept, so the models follow the current project\'s settings. The file\'s printer, filament and process settings are not imported.') },
          { name: t('Import with object settings'), tip: t('Adds the models to the current project and keeps the settings set on each object, each part and each modifier (including height-range settings). Scripts, host addresses and similar settings are removed, and filaments the current project does not have become filament 1. The file\'s printer, filament and process settings are not imported.') },
        ], Math.max(0, actions.indexOf(remembered.get('project-action'))));
        if (action === null) return;
        remembered.set('project-action', actions[action]);
      }
      if (action === 0 || !this.host.project()) await openProject(path);
      else await this.addFiles([path], action === 2 ? 'keep' : 'leave');
    },

    // The one object what is selected is of, or null (Plater.cpp
    // `get_selected_object_idx`: splitting is for one object). Null while
    // parts are selected: "Split to objects" is not for a part
    // (GUI_ObjectList.cpp `is_splittable`).
    splitTarget() {
      if (this.partMode()) return null;
      const chosen = this.chosen();
      const data = this.data();
      if (!chosen || !data) return null;
      const objects = new Set(chosen.copies.map((copy) => copy.object));
      return objects.size === 1 ? data.objects[[...objects][0]] : null;
    },

    // "Split to objects" or "Split to parts" (Plater.cpp `split_object`,
    // `split_volume`); what is split to objects is selected after.
    async split(toObjects) {
      const part = this.splitPart();
      if (!toObjects && part) { this.commit({ op: 'part_split', object: part.objectId, part: part.id }); return; }
      const target = this.splitTarget();
      if (!target || !(toObjects ? target.split.objects : target.split.parts)) return;
      if (!toObjects) { this.commit({ op: 'split_parts', object: target.id }); return; }
      const project = this.host.project();
      let keep = false;
      try {
        const asked = await this.host.call('split_asks', { project: project.id, object: target.id });
        keep = !!asked && await confirmBox(asked.title, asked.text, t('Yes'), t('No'));
      } catch (error) {
        this.host.say(error.message, true);
        return;
      }
      if (this.host.project()?.id !== project.id) return;
      this.commit({ op: 'split_objects', object: target.id, keep_heights: keep }, { select: true });
    },

    // The one part selected, when it can be split ("Split" of a part:
    // `ModelVolume::is_splittable`), else null.
    splitPart() {
      const items = this.partItems();
      return items.length === 1 && items[0].part.split ? items[0] : null;
    },

    // A arranges every plate. Shift+A arranges the plate shown, as the
    // reference does; with objects selected, those, around what else
    // stands on their plates (the reference's `prepare_selected`, which
    // its keys do not reach).
    arrange(all) {
      if (!this.editing() || !this.data() || !this.data().placings.length) return;
      if (all) { this.commit({ op: 'arrange', all: true }); return; }
      const chosen = this.partMode() ? [] : [...this.stage.selection()];
      this.commit(chosen.length ? { op: 'arrange', copies: chosen } : { op: 'arrange' });
    },

    // "Auto orient" (Plater.cpp `orient`, Jobs/OrientJob.cpp): Q and the
    // toolbar orient the objects selected (a part selected stands for its
    // object), or every object with none selected; Shift+Q the plate shown.
    // A locked plate is refused in the reference's words, from the session.
    async orient(plate) {
      const project = this.host.project();
      if (!this.editing() || !this.data() || !this.data().placings.length || this.busy) return;
      this.host.say(t('Orienting...'));
      const args = plate ? { op: 'orient', plate: project.plate } : { op: 'orient', copies: [...this.stage.selection()] };
      await this.commit(args);
    },

    // ---- the options beside the Arrange button ----

    toggleArrangeMenu() {
      if (this.arrangeOpen) { this.closeArrangeMenu(); return; }
      if (this.tool) this.setTool(null);
      this.arrangeOpen = true;
      this.buttons.arrange.setAttribute('aria-pressed', 'true');
      this.arrangeCall('arrange_options');
    },

    closeArrangeMenu() {
      this.arrangeOpen = false;
      this.buttons.arrange.setAttribute('aria-pressed', 'false');
      this.arrangeNode.hidden = true;
    },

    async arrangeCall(name, args = {}) {
      const project = this.host.project();
      if (!project) return;
      try {
        this.arrangeOptions = await this.host.call(name, { project: project.id, ...args });
        if (this.arrangeOpen) this.arrangeMenu();
      } catch (error) {
        this.host.say(error.message, true);
      }
    },

    // Drawn from what the session answers: "Spacing" with "0 means auto
    // spacing.", the four switches, then "Arrange" and "Reset".
    arrangeMenu() {
      const { el } = this.host;
      const o = this.arrangeOptions;
      const node = this.arrangeNode;
      if (!o || !this.arrangeOpen) { node.hidden = true; return; }
      node.replaceChildren(GL.panels.head(t('Arrange options')));
      node.hidden = false;
      const spacing = t('Spacing');
      const range = el('input', { type: 'range', min: '0', max: '100', step: '0.05', value: String(o.spacing) });
      range.setAttribute('aria-label', spacing);
      const number = el('input', { type: 'number', min: '0', step: '0.05', value: o.spacing.toFixed(2) });
      number.setAttribute('aria-label', spacing);
      const set = (value) => {
        if (!Number.isFinite(value)) return;
        this.arrangeCall('arrange_options_set', { spacing: Math.max(0, value) });
      };
      range.addEventListener('input', () => { number.value = Number(range.value).toFixed(2); });
      range.addEventListener('change', () => set(Number(range.value)));
      number.addEventListener('change', () => set(Number(number.value)));
      const row = el('div', { className: 'arrange-row' },
        el('span', { className: 'edit-label', textContent: spacing }),
        el('span', { className: 'arrange-slide' }, range, el('span', { className: 'unit' }, number, ' mm')));
      const check = (label, key, { disabled = false, title = '' } = {}) => {
        const box = el('input', { type: 'checkbox', checked: Boolean(o[key]), disabled });
        box.addEventListener('change', () => this.arrangeCall('arrange_options_set', { [key]: box.checked }));
        return el('label', { className: 'edit-check', title }, box, ` ${label}`);
      };
      const checks = [
        check(t('Auto rotate for arrangement'), 'rotate'),
        check(t('Allow multiple materials on same plate'), 'multi_materials'),
      ];
      // Only for a printer that scans its first layer.
      if (o.calibration) checks.push(check(t('Avoid extrusion calibration region'), 'avoid_calibration'));
      // Only for a printer with strips of the bed one nozzle alone reaches.
      if (o.reach_zones) {
        checks.push(check(t('Avoid nozzle reach zones'), 'avoid_reach', {
          title: t('Keep arranged objects out of the hatched strips that only one nozzle can reach, so every object can be printed with either nozzle.'),
        }));
      }
      // Not while turning is on.
      checks.push(check(t('Align to Y axis'), 'align_to_y', { disabled: o.rotate }));
      const arrange = el('button', { type: 'button', className: 'primary', textContent: t('Arrange') });
      arrange.disabled = this.busy || !this.data() || !this.data().placings.length;
      arrange.addEventListener('click', () => this.arrange(true));
      const reset = el('button', { type: 'button', textContent: t('Reset') });
      reset.addEventListener('click', () => this.arrangeCall('arrange_options_reset'));
      node.append(row, el('p', { className: 'edit-hint', textContent: t('0 means auto spacing.') }),
        el('hr', { className: 'arrange-rule' }), ...checks, el('hr', { className: 'arrange-rule' }),
        el('div', { className: 'arrange-foot' }, arrange, reset));
    },

    // `name` is the step's when it is not its own ("Cut").
    async remove(name) {
      const data = this.data();
      if (this.partMode()) {
        const items = this.partItems();
        // A part of a cut's piece (GUI_ObjectList.cpp `del_from_cut_object`,
        // which leaves the deleting to a second click).
        if (items.length && data.objects[items[0].copy.object].cut) {
          const text = t("This action will break a cut correspondence.\nAfter that model consistency can't be guaranteed.\n\nTo manipulate with solid parts or negative volumes you have to invalidate cut information first.");
          if (!await confirmBox(t('Delete solid part from object which is a part of cut'), text, t('Delete'), t('Cancel'))) return;
        }
        if (items.length) this.commit({ op: 'part_delete', object: items[0].objectId, parts: items.map((item) => item.id), name });
        return;
      }
      const ids = [...this.stage.selection()];
      // A piece of a cut going while another stays (Plater.cpp
      // `delete_object_from_model`; there also when all of them go).
      const pieces = (placings) => new Set(placings.map((placing) => data.objects[placing.object].cut_of).filter(Boolean));
      const stays = data ? data.placings.filter((placing) => !ids.includes(placing.id)) : [];
      const left = new Set(stays.map((placing) => placing.object));
      const goes = data ? data.placings.filter((placing) => ids.includes(placing.id) && !left.has(placing.object)) : [];
      const kept = pieces(stays);
      if ([...pieces(goes)].some((cut) => kept.has(cut))) {
        const text = t("You try to delete an object which is a part of a cut object.\nThis action will break a cut correspondence.\nAfter that model consistency can't be guaranteed.");
        if (!await confirmBox(t('Delete object which is a part of cut object'), text, t('Delete'), t('Cancel'))) return;
      }
      if (ids.length) this.commit({ op: 'delete', copies: ids, name });
    },

    // "Copy": the parts selected or else the copies, as `clip_copy` takes
    // them; null for none.
    copied() {
      const items = this.partMode() ? this.partItems() : [];
      if (items.length) return { copy: items[0].copy.id, parts: items.map((item) => item.id) };
      const copies = [...this.stage.selection()];
      return copies.length && !this.partMode() ? { copies } : null;
    },

    // "Paste" ("Clone" is laying-out.js): objects on the plate shown, parts
    // into the object of the one copy selected.
    paste(parts) {
      const project = this.host.project();
      if (!project) return false;
      if (!parts) return this.commit({ op: 'paste', plate: project.plate ?? undefined }, { select: true });
      const [copy, ...more] = this.stage.selection();
      if (copy === undefined || more.length) return false;
      return this.commit({ op: 'paste', copy }, { part: true });
    },

    // Whether a tool can be opened for what is selected. "Lay on face" is
    // for a whole object (GLGizmoFlatten.cpp `is_selection_supported`).
    usable(tool, chosen = this.chosen()) {
      if (tool === 'rotate' && !chosen && this.towerToTurn()) return true;
      // "Emboss" opens on a text part, on one object to add a text to, or
      // with nothing selected to make an object of a text.
      if (TOOLS[tool].text) {
        if (!chosen) return Boolean(this.host.project());
        if (this.partMode()) { const items = this.partItems(); return items.length === 1 && Boolean(items[0].part.text); }
        return chosen.copies.length === 1;
      }
      if (TOOLS[tool].svg) return Boolean(GL.svger && GL.svger.selected());
      if (TOOLS[tool].measure || TOOLS[tool].shape) return Boolean(this.data() && this.data().placings.length);
      const one = Boolean(chosen) && (!TOOLS[tool].one || (chosen.copies.length === 1 && !this.partMode()));
      if (!one || !TOOLS[tool].boolean) return one;
      const object = this.data().objects[chosen.copies[0].object];
      return (object.part_list || []).length > 1;
    },

    // "Hide other plates while moving", where there are others.
    focusRow() {
      const data = this.data();
      if (!data || data.plates.length < 2) return [];
      const key = 'hide_other_plates_on_move';
      const box = el('input', { type: 'checkbox', checked: Prefs.flag(key) });
      box.addEventListener('change', () => attempt(async () => { await Prefs.set(key, box.checked); this.stage.frame(); }));
      const title = t('Show only the plate you are working on while the Move tool is open. The other plates and their objects come back when the Move tool closes, and a plate you drag an object onto reappears as soon as you release it.');
      return [el('label', { className: 'edit-check', title }, box, ` ${t('Hide other plates while moving')}`)];
    },

    setTool(tool) {
      if (tool && !this.usable(tool)) return;
      if (tool && this.arrangeOpen) this.closeArrangeMenu();
      // A painting tool opens on the copy selected and closes with the
      // tool (paint.js).
      const painter = GL.painter;
      // Mesh Boolean opened straight from a painting tool keeps its section.
      const section = tool === 'boolean' && painter && painter.active() ? painter.section() : null;
      if (painter && painter.active() && (!tool || !TOOLS[tool].paint || tool !== this.tool)) painter.close();
      if (painter && tool && TOOLS[tool].paint && tool !== this.tool) {
        const chosen = this.chosen();
        if (chosen) painter.start(TOOLS[tool].paint, chosen.copies[0].id);
      }
      const cutter = GL.cutter;
      if (cutter && cutter.active() && tool !== 'cut') cutter.close();
      const mesher = GL.mesher;
      if (mesher && mesher.active() && tool !== 'boolean') mesher.close();
      if (mesher && tool === 'boolean' && tool !== this.tool) mesher.start(this.chosen().copies[0], section);
      if (cutter && tool === 'cut' && tool !== this.tool) {
        const chosen = this.chosen();
        if (chosen) cutter.start(chosen.copies[0]);
      }
      if (tool && GL.meshTools) GL.meshTools.close();
      const texter = GL.texter;
      if (texter && texter.active() && tool !== 'text') texter.close();
      if (GL.svger && GL.svger.active() && tool !== 'svg') GL.svger.close();
      const { measurer } = GL;
      if (measurer && measurer.active() && tool !== this.tool) measurer.close();
      if (GL.shaper && GL.shaper.active() && tool !== 'shape') GL.shaper.close();
      if (GL.sculptor && GL.sculptor.active() && tool !== 'sculpt') GL.sculptor.close();
      if (GL.ears && GL.ears.active() && tool !== 'ears') GL.ears.close();
      if (GL.ears && tool === 'ears' && tool !== this.tool) GL.ears.start(this.chosen().copies[0].id);
      if (GL.splitFit && GL.splitFit.active() && tool !== 'fit') GL.splitFit.close();
      if (GL.splitFit && tool === 'fit' && tool !== this.tool) GL.splitFit.start(this.chosen().copies[0].id);
      const opening = tool === 'text' && tool !== this.tool;
      this.tool = tool;
      GL.faceUnder.drop();
      GL.snap.stop();
      this.hot = null;
      this.fields.of = '';
      this.refresh();
      this.stage.frame();
      if (opening && texter) texter.start();
      if (tool === 'svg' && !GL.svger.active()) GL.svger.start();
      if (tool && TOOLS[tool].measure && !measurer.active()) measurer.start(tool);
      if (tool === 'shape' && !GL.shaper.active()) GL.shaper.start();
      if (tool === 'sculpt' && !GL.sculptor.active()) GL.sculptor.start();
    },

    // Escape closes the tool that is open before it lets go of what is
    // selected. True when it did something.
    escape() {
      if (GL.painter && GL.painter.cancelHeld()) return true;
      if (!this.held && GL.snap.escape()) return true;
      if (this.held) {
        this.revert(this.held);
        this.held.cancelled = true;
        this.stage.frame();
        return true;
      }
      // Esc lets go of the last pick first ("Cancel a feature until exit").
      if (GL.measurer && GL.measurer.active() && GL.measurer.back()) return true;
      if (GL.shaper && GL.shaper.active() && GL.shaper.back()) return true;
      if (GL.sculptor && GL.sculptor.active() && GL.sculptor.back()) return true;
      if (this.tool) {
        this.setTool(null);
        return true;
      }
      if (this.arrangeOpen) {
        this.closeArrangeMenu();
        return true;
      }
      return false;
    },

    // Whether "Auto-Drop" is on for the objects of all these copies
    // (Selection.cpp `get_auto_drop`).
    autoDrop({ copies }) {
      const data = this.data();
      return copies.every((copy) => data.objects[copy.object].auto_drop);
    },

    setAutoDrop({ copies }, value) {
      const data = this.data();
      return this.commit({ op: 'auto_drop', objects: [...new Set(copies.map((copy) => data.objects[copy.object].id))], value });
    },

    // Whether the lowest point of what is selected is off the bed
    // (Selection.cpp `can_drop`).
    canDrop({ box }) {
      return Boolean(box) && Math.abs(box[0][2]) > 0.001;
    },

    // "Drop": what is selected, copies or parts, moves along Z until its
    // lowest point touches the bed (Selection.cpp `drop`).
    dropDown({ copies }) {
      const ids = copies.map((copy) => copy.id);
      return this.commit(this.partMode() ? { op: 'drop', copies: [copies[0].copy.id], parts: ids } : { op: 'drop', copies: ids });
    },

    // The objects selected, not their parts: one copy of each, `{ id, name }`
    // (CustomModelsMenu.cpp `selected_sources`).
    wholeObjects() {
      const data = this.data();
      if (!data || this.partMode()) return [];
      const chosen = data.placings.filter((placing) => this.stage.selection().has(placing.id));
      return chosen.filter((copy, at) => chosen.findIndex((other) => other.object === copy.object) === at)
        .map((copy) => ({ id: copy.id, name: data.objects[copy.object].name }));
    },

    // "Visibility" (GUI_Factories.cpp `append_menu_items_visibility`), for
    // objects or parts by their keys (stage.js `setView`).
    visibility(keys) {
      const { views } = this.stage.mine();
      const all = (view) => keys.every((key) => (views.get(key) || 'normal') === view);
      const set = (view) => () => this.stage.setView(keys, view);
      return [t('Visibility'), null, {
        title: t('Per-object view mode in the Prepare view'),
        items: [
          [t('Normal'), set('normal'), { checked: all('normal'), title: t('Show this object normally') }],
          [t('Ghost'), set('ghost'), { checked: all('ghost'), title: t('Render this object see-through; clicks pass through to objects behind it') }],
          [t('Hidden'), set('hidden'), { checked: all('hidden'), title: t('Hide this object in the 3D view (it still slices and prints)') }],
          null,
          [t('Show all objects'), () => this.stage.showAll(), { disabled: !views.size, title: t('Reset every object back to normal visibility') }],
        ],
      }];
    },

    // "Flush Options" of one object (GUI_Factories.cpp
    // `append_menu_items_flush_options`): off with the prime tower off.
    async flushOptions(object) {
      const project = this.host.project().id;
      // `set`: the object's own; `values`: the project's.
      const { values, set, off } = await this.host.call('item_settings', { project, object: object.id });
      const item = (label, key) => {
        const on = (set[key] ?? values[key]) === '1';
        return [label, () => this.commit({ op: 'item_set', object: object.id, key, value: on ? '0' : '1' }), { checked: on, disabled: off.includes(key), why: t('Needs the prime tower') }];
      };
      return [
        t('Flush Options'),
        item(t("Flush into objects' infill"), 'flush_into_infill'),
        item(t('Flush into this object'), 'flush_into_objects'),
        item(t("Flush into objects' support"), 'flush_into_support'),
      ];
    },

    // "Mirror" of the object or part menus, which mirrors along an axis.
    mirrorMenu(mirror, more = {}) {
      return [t('Mirror'), null, {
        title: t('Mirror object'),
        ...more,
        items: [
          [t('Along X axis'), mirror('x'), { title: t('Mirror along the X axis') }],
          [t('Along Y axis'), mirror('y'), { title: t('Mirror along the Y axis') }],
          [t('Along Z axis'), mirror('z'), { title: t('Mirror along the Z axis') }],
        ],
      }];
    },

    // "Delete", the last row of a menu; its key is not the menu bar's on a Mac.
    deleteRow() {
      return [t('Delete'), () => this.remove(), { key: Menu.keyOf('edit.delete') || '⌫', title: t('Delete the selected object') }];
    },

    // "Add part", "Add negative part" and the rest (GUI_Factories.cpp
    // `append_menu_items_add_volume`), for one object: from a file
    // ("Load...") or a generic shape (shapes.js).
    addingTo(object, copy, x, y) {
      const adding = [[t('Add part'), 'part'], [t('Add negative part'), 'negative'], [t('Add modifier'), 'modifier'], [t('Add support blocker'), 'support_blocker'], [t('Add support enforcer'), 'support_enforcer'],
        ...GL.SEAMS.map(([label, seam]) => [label, 'precise_seam', { seam }])]
        .map(([label, kind, more = {}]) => [label, null, {
          items: menuGroups(
            [[t('Load...'), () => this.addPart(object, copy, kind, more)]],
            window.Shapes.items((shape, size) => this.commit({ op: 'part_add', object: object.id, copy: copy.id, kind, ...more, shape, size }, { part: true }), !this.hasPrinter()),
            // "Text" (`append_menu_item_add_text`), where the menu was
            // opened, for a part, a negative part and a modifier.
            // "SVG" (`append_menu_item_add_svg`) likewise.
            // "SVG (Split)" makes parts only.
            GL.texter && ['part', 'negative', 'modifier'].includes(kind) ? [[t('Text'), () => this.addText(kind, copy, x, y)], ...this.drawings(kind, copy, x, y)] : [],
          ),
        }]);
      adding.push([t('Add precise seam'), null, { items: adding.splice(5) }]);
      return adding;
    },

    // "Edit cut..." and "Copy cut to...", for an object a cut kept
    // editable made (GUI_Factories.cpp `append_menu_item_edit_cut`,
    // `append_menu_item_copy_cut`).
    cutRows(object, copy) {
      if (!object || !object.cut_recipe || !GL.cutter) return [];
      const data = this.data();
      const targets = data.objects.map((target, at) => {
        const placing = data.placings.find((held) => held.object === at);
        if (!placing) return null;
        // The object's name and, for one of several parts, theirs
        // (CutRecipe.cpp `cut_target_label`).
        const names = (target.part_list || []).filter((part) => part.kind === 'part').map((part) => part.name || 'part');
        let label = target.name || 'Object';
        if (names.length > 1) label += ` (${names.slice(0, 3).join(', ')}${names.length > 3 ? `, +${names.length - 3} more` : ''})`;
        if (target === object) label += t(' (this object)');
        return [`${at + 1}. ${label}`, () => GL.cutter.copyCut(copy.id, placing.id), { title: t("Open the Cut gizmo on this object with the selected object's cut - plane, surface and connectors - applied in this object's own model space") }];
      }).filter(Boolean);
      return [
        [t('Edit cut...'), () => GL.cutter.editCut(copy.id), { title: t('Edit the cut that produced this object') }],
        [t('Copy cut to...'), null, { title: t('Set this cut up on an object, ready to cut it the same way'), items: targets }],
      ];
    },

    // The menu of the objects selected (GUI_Factories.cpp
    // `create_extra_object_menu`, `object_menu`, `multi_selection_menu`),
    // in groups of our own: what only this object has; the object as a
    // whole; how it prints; where it stands and its shape; how it is shown
    // and its files; "Delete". What can never apply to what is selected is
    // left out; what could, but not now, is off and says why.
    async menu(x, y) {
      const data = this.data();
      const selection = this.stage.selection();
      if (!data || !selection.size) return;
      const copies = data.placings.filter((placing) => selection.has(placing.id));
      const objects = [...new Set(copies.map((copy) => data.objects[copy.object]))];
      // The object, where the copies are of one, and the copy, where it is one.
      const object = objects.length === 1 ? objects[0] : null;
      const one = copies.length === 1 ? copies[0] : null;
      const ids = copies.map((copy) => copy.id);
      const printable = copies.every((copy) => copy.printable);
      const drops = this.autoDrop({ copies });
      const box = copies.reduce((all, copy) => (copy.box ? M.union(all, copy.box) : all), null);
      const target = this.splitTarget();
      const painted = Boolean(target && target.part_list.some((part) => part.painted));
      const flushing = object && this.hasPrinter() ? await this.flushOptions(object).catch(() => []) : [];
      const parts = object ? object.part_list : [];
      const printed = parts.find((part) => part.kind === 'part');
      const traced = parts.find((part) => part.trace);
      const several = objects.length > 1;
      // The filaments they are set to, 0 for "default", none where an object's parts differ.
      const held = [...new Set(objects.map((each) => (each.filament === null ? undefined : each.own_filament || each.filament)))];
      const { ObjectSettings, LayingOut, ImageTrace } = window;
      this.host.menu(x, y, menuGroups(
        [
          // An object of one drawing is edited as a whole.
          one && GL.svger && GL.svger.selected() && [t('Edit SVG'), () => this.setTool('svg')],
          one && parts.length === 1 && parts[0].text && [t('Edit text'), () => this.editText(object.id, parts[0].id, one.id), { title: t('Ability to change text, font, size, ...') }],
          one && traced && [`${t('Edit image trace')}...`, () => ImageTrace.edit(object.id, traced.id, one), { title: t('Change the colours, threshold, smoothing or size of the traced image.') }],
          one && object.image_recipe && [`${t('Edit image object')}...`, () => window.ImageObject.edit(object.id), { title: t('Change the settings this object was made with from its image') }],
          ...(one ? this.cutRows(object, one) : []),
        ],
        [
          // `append_menu_item_merge_to_multipart_object`.
          copies.length > 1 && [t('Assemble'), () => this.commit({ op: 'assemble', copies: ids }, { select: true }), { title: t('Assemble the selected objects to an object with multiple parts') }],
          objects.length > 1 && [t('Auto-Fit Assembly'), () => this.commit({ op: 'auto_fit', copies: ids }, { select: true }), { title: t('Auto-assemble the selected objects: the largest stays fixed as the target, the rest mate into it by best-fit faces/holes, then merge into one multi-part object') }],
          object && GL.objects && [t('Rename'), () => GL.objects.rename(object.id)],
          [t('Clone'), () => LayingOut.clone([...selection]), { key: Menu.keyOf('edit.clone') }],
          // `append_menu_item_fill_bed`.
          object && [t('Fill bed with copies'), () => attempt(() => LayingOut.fill()), {
            disabled: LayingOut.fillable() === null,
            why: t('Needs a printer, and an object that was not cut and is printable in all its copies'),
            title: t('Fill the remaining area of bed with copies of the selected object'),
          }],
          // `append_menu_item_instance_to_object`, for copies of an object
          // that has more than one.
          ...this.apart(copies),
        ],
        [
          // `append_menu_item_change_filament`: every printed part follows.
          this.filamentMenu(!several, held.length === 1 ? held[0] : undefined, (filament) => this.commit({ op: 'filaments', objects: objects.map((each) => each.id), filament })),
          menuSub(t('Print settings'), [
            [
              // `append_menu_item_per_object_process`, `append_menu_item_per_object_settings`,
              // `append_menu_item_layers_editing`: objsettings.js.
              [ObjectSettings.WORDS.editProcess, () => ObjectSettings.editProcess()],
              object && [t('Edit in Parameter Table'), () => window.ObjectTable.show({ object: object.id }), { title: t('Edit print parameters for a single object') }],
              object && [ObjectSettings.WORDS.heightRange, () => ObjectSettings.heightRange(object.id, ids)],
              object && [t('Support groups...'), () => window.SupportGroups.show(object.id), { title: t('Name and edit this object\'s support groups') }],
            ],
            [
              printed && t('Color'),
              [t('Color Pattern...'), () => window.ColorPattern.show(objects.map((held) => held.id)), { title: t('Color bands of the object by height: start, band height, gap, repeat and a filament sequence') }],
              // An object of one part never shows the part menu, and one of
              // several has its first part filled from here
              // (`Plater::apply_image_fill`).
              printed && this.imageFill(object.id, printed.id),
            ],
            flushing,
          ]),
          [t('Printable'), () => this.commit({ op: 'printable', copies: ids, value: !printable }), { checked: printable }],
        ],
        [
          menuSub(t('Position'), [[
            this.centreRow(copies, box),
            // `append_menu_item_drop`.
            [t('Drop'), () => this.dropDown({ copies }), { disabled: !this.canDrop({ box }), why: t('It stands on the plate already') }],
            // `append_menu_item_auto_drop`: checked when it is on for all of
            // them; a click sets all to the other.
            [t('Auto-Drop'), () => this.setAutoDrop({ copies }, !drops), { checked: drops, title: t('Keep the object on the build plate: it drops back onto the plate after every move, rotation or scale. Turn it off to keep the object at its height.') }],
            // `append_menu_item_scale_selection_to_fit_print_volume`.
            [`${t('Scale to build volume')}...`, () => attempt(() => LayingOut.scaleToVolume(ids)), {
              disabled: !this.hasPrinter() || objects.some((held) => held.cut),
              why: t('Needs a printer, and objects that were not cut'),
              title: t('Scale an object to fit the build volume'),
            }],
          ]]),
          // Plater.cpp `can_mirror`: what is selected is of one instance.
          one && this.mirrorMenu((axis) => () => this.commit({ op: 'mirror', copies: [one.id], axis })),
          object && menuSub(t('Split'), [[
            [t('To objects'), () => this.split(true), { disabled: !target || !target.split.objects, why: t('It is in one piece'), title: t('Split the selected object into multiple objects') }],
            [t('To parts'), () => this.split(false), { disabled: !target || !target.split.parts, why: t('It is in one piece'), title: t('Split the selected object into multiple parts') }],
            [t('By painted colour'), () => LayingOut.splitByColour({ object: target.id }), { disabled: !painted, why: t('No colours are painted on it'), title: t('Split the painted colours off as separate parts') }],
            // `create_extra_object_menu`, after "Simplify Model".
            [t('Split to fit the printer...'), () => { if (this.tool !== 'fit') this.setTool('fit'); }, { disabled: !this.usable('fit'), why: t('Cuts one copy at a time'), title: t('Cut this object into parts that each fit the printer') }],
          ]], { title: t('Split the selected object') }),
          menuSub(t('Shape'), [
            [
              // `append_menu_item_merge_parts_to_single_part`.
              object && [t('Mesh boolean'), () => this.commit({ op: 'mesh_boolean_object', object: object.id }), { disabled: !object.split.objects, why: t('It is in one piece'), title: t('Mesh boolean operations including union and subtraction') }],
              ...(GL.meshTools && object ? GL.meshTools.objectItems(object.id) : []),
              GL.meshTools && several && GL.meshTools.repairItem(objects.map((each) => each.id), []),
              // `append_menu_item_invalidate_cut_info`.
              object && object.cut && [t('Invalidate cut info'), () => this.commit({ op: 'cut_forget', object: object.id }), { title: t('Its pieces become objects like any other: the cut can no longer be edited') }],
            ],
            [this.applyRow({ copies: ids }, objects.some((each) => each.cut) && t('Not for an object that was cut'))],
            // `create_extra_object_menu`: bake.js.
            object ? [
              [t('Bake stabilizers...'), () => attempt(() => window.Baking.show(object.id, 'stabilizers')), { title: t('Turn this object\'s side stabilizers into real geometry, as a separate object or a part, so they print in any slicer') }],
              [t('Bake fins...'), () => attempt(() => window.Baking.show(object.id, 'fins')), { title: t('Turn this object\'s support fins, fin walls and brim fins into real geometry, as a part of the object or a separate object, so they print in any slicer') }],
            ] : [],
            this.units(objects.map((held) => ({ id: held.id, parts: held.part_list }))),
          ]),
          object && [t('Add'), null, { items: this.addingTo(object, copies[0], x, y) }],
        ],
        [
          this.visibility(objects.map((held) => `object ${held.id}`)),
          this.fileMenu(objects, null, [
            [`${t('Export as one STL')}...`, () => attempt(() => Menu.exportStl({ copies: ids }))],
            copies.length > 1 && [`${t('Export as STLs')}...`, () => attempt(() => Menu.exportStls({ copies: ids }))],
            // `append_menu_item_export_step`.
            [`${t('Export as STEP')}...`, () => attempt(() => Menu.exportStep({ copies: ids })), { title: t('Export the selection as a STEP file of solids; parts imported from STEP keep their exact geometry') }],
            one && parts.length === 1 && (parts[0].svg || parts[0].text) && ImageTrace.outlineItem(object.id, parts[0].id, one.id),
            // `append_menu_item_save_custom_model`.
            [`${t('Save to Custom Models')}...`, () => attempt(() => window.CustomModels.save(this.wholeObjects())), window.CustomModels.saves(copies)],
          ]),
        ],
        [this.deleteRow()],
      ));
    },

    // A generic shape is sized by the printer's bed.
    hasPrinter() {
      const settled = this.host.settled();
      return Boolean(settled && settled.printer);
    },

    // "Text" under "Add part" and the rest: a text added where the menu
    // was opened, the tool then open on it.
    addText(kind, copy, x, y) {
      if (!GL.texter || this.busy) return;
      const rect = this.stage.canvas.getBoundingClientRect();
      if (GL.texter.active()) GL.texter.close();
      if (this.tool !== 'text') {
        this.setTool(null);
        this.tool = 'text';
        this.refresh();
      }
      GL.texter.add(kind, copy, [x - rect.left, y - rect.top]);
    },

    // "SVG", "SVG (Split)", "Image..." and "Shape..." there and in a plate's menu
    // (GUI_Factories.cpp `append_menu_item_add_svg` and its fellows): what
    // is asked for is added where the menu was opened.
    drawings(kind, copy, x = null, y = null) {
      const rect = this.stage.canvas.getBoundingClientRect();
      const at = x === null ? null : [x - rect.left, y - rect.top];
      return [
        [t('SVG'), () => GL.svger.add(kind, copy, at)],
        ...(kind === 'part' ? [[t('SVG (Split)'), () => GL.svger.split(copy, at), { title: t('Import an SVG as one part per shape. Shapes painted later cut away what they cover, so the parts keep the picture') }]] : []),
        [`${t('Image')}...`, () => window.ImageTrace.add(kind, copy, at), { title: t('Trace a PNG or JPG image into shapes, one part per colour, embossed like an SVG') }],
        [`${t('Shape')}...`, () => GL.svger.addShape(kind, copy, at), { title: t('Emboss a circle, square, star or other simple shape') }],
      ];
    },

    // "Load..." under "Add part" and the rest: a file's geometry as a part
    // of the object (GUI_ObjectList.cpp `load_subobject`).
    async addPart(object, copy, kind, more = {}) {
      // The SVG tool makes these three only.
      const drawn = ['part', 'negative', 'modifier'].includes(kind);
      const path = await this.host.pick(drawn ? 'import' : 'model', this.host.remembered.get('model') || '');
      if (path && drawn && /\.svg$/i.test(path)) { await GL.svger.bring(kind, copy, null, { path }); return; }
      const how = path && await window.StepFiles.options(path);
      if (!how) return;
      if (await this.commit({ op: 'part_add', object: object.id, copy: copy.id, kind, ...more, path, ...how }, { part: true })) this.host.remembered.set('model', path);
    },

    // "Apply image fill..." of a part (GUI_Factories.cpp
    // `append_menu_item_image_fill`; the window is image-fill.js).
    imageFill(object, part) {
      return [t('Apply image fill...'), () => attempt(() => ImageFills.open(this.host.project().id, object, part)), {
        disabled: !this.filamentCount(),
        title: t('Put an image or a gradient on this part, printed with the filaments you allow'),
      }];
    },

    // The Text tool on the text an object is of.
    editText(object, part, copy) {
      if (!GL.texter || this.busy) return;
      if (GL.texter.active()) GL.texter.close();
      if (this.tool !== 'text') {
        this.setTool(null);
        this.tool = 'text';
        this.refresh();
      }
      GL.texter.edit(object, part, copy);
    },

    // "Center" (`append_menu_item_center`): what is selected, as one, to the
    // middle of the plate shown (`PartPlate::get_center_origin`).
    centreRow(items, box) {
      const plate = this.stage.scene.plate(this.host.project().plate);
      const middle = plate && plate.box ? [(plate.box[0] + plate.box[2]) / 2, (plate.box[1] + plate.box[3]) / 2] : null;
      const centre = box ? M.centre(box) : null;
      const by = middle && centre ? [middle[0] - centre[0], middle[1] - centre[1], 0] : [0, 0, 0];
      return [t('Center'), () => this.place('Move Object', items.map((item) => ({ ...item, matrix: M.multiply(M.translation(...by), item.matrix) }))), {
        disabled: Math.hypot(...by) < 1e-6, why: t('It is in the middle of the plate already'),
      }];
    },

    // "Override paint" of modifiers alone, where there are filaments to
    // paint with (`append_menu_item_override_paint`). One whose filament
    // went back to "default" can still have it turned off.
    overridePaint(object, items) {
      if (this.filamentCount() < 2 || !items.every(({ part }) => part.kind === 'modifier')) return null;
      const on = items.every(({ part }) => part.override_paint);
      return [t('Override paint'), () => this.commit({ op: 'override_paint', object, parts: items.map((item) => item.id), value: !on }), {
        checked: on,
        disabled: !items.every(({ part }) => part.names_filament || part.override_paint),
        why: t('The modifier needs a filament of its own first'),
        title: t('Inside this modifier its filament replaces painted colour.'),
      }];
    },

    // The menu of the parts selected (GUI_Factories.cpp
    // `create_bbl_part_menu`, the one the object list shows, and
    // `part_menu`). What the model cannot do yet is left out (UI_PARITY.md,
    // section 13).
    async partMenu(x, y) {
      // Read from their folder each time, as the reference does.
      const sets = await window.SupportGroups.sets();
      const items = this.partItems();
      const data = this.data();
      if (!items.length || !data) return;
      const object = items[0].objectId;
      const ids = items.map((item) => item.id);
      const box = this.partBox();
      const kinds = new Set(items.map((item) => item.part.kind));
      const project = this.host.project();
      const part = this.splitPart();
      // "Change type": the reference asks in a dialog ("Choose part type");
      // here the same choices are a sub-menu.
      const types = [[t('Part'), 'part'], [t('Negative Part'), 'negative'], [t('Modifier'), 'modifier'], [t('Support Blocker'), 'support_blocker'], [t('Support Enforcer'), 'support_enforcer'], [t('Precise Seam'), 'precise_seam']];
      const own = items.length === 1 ? items[0].part.own : undefined;
      // What is of one part alone, and its rows.
      const [{ part: only, copy }] = items;
      const one = items.length === 1;
      const drawn = one && (only.svg || only.text);
      // The object menu's groups, in its order.
      this.host.menu(x, y, menuGroups(
        [
          // `append_menu_item_edit_text`, `append_menu_item_edit_svg`.
          one && only.text && [t('Edit text'), () => this.setTool('text')],
          one && only.svg && [t('Edit SVG'), () => this.setTool('svg')],
          // Of a traced picture, "Edit trace..." without its panel first.
          one && only.trace && [`${t('Edit image trace')}...`, () => window.ImageTrace.edit(object, ids[0], copy), { title: t('Change the colours, threshold, smoothing or size of the traced image.') }],
        ],
        [
          [t('Change type'), null, { items: types.map(([label, kind]) => [label, () => this.commit({ op: 'part_type', object, parts: ids, kind }), { checked: kinds.size === 1 && kinds.has(kind) }]) }],
          // `append_menu_item_precise_seam_type`, for such parts alone.
          kinds.size === 1 && kinds.has('precise_seam') && [t('Precise Seam Type'), null, {
            title: t('Choose precise seam subtype'),
            items: GL.SEAMS.map(([label, seam]) => [label, () => this.commit({ op: 'part_type', object, parts: ids, kind: 'precise_seam', seam }), { checked: items.some((item) => item.part.seam === seam) }]),
          }],
          // "Separate", and for several "Assemble Separately" (GUI_Factories.cpp
          // `append_menu_item_assemble_separately`): not all the printed ones.
          kinds.has('part') && [one ? t('Separate') : t('Assemble Separately'), () => this.commit({ op: 'part_separate', object, parts: ids }, { select: true }), {
            disabled: !this.separates(data.objects[items[0].object], ids),
            why: t('Takes some of the printed parts out of an object that was not cut, never all of them'),
            title: one ? t('Move this part into a new object, keeping its position in space') : t('Move the selected parts into a new assembly, keeping their position in space'),
          }],
          // `append_menu_item_merge_some_parts_to_single_part`.
          !one && [t('Merge into Single Part'), () => this.commit({ op: 'part_merge', object, parts: ids }, { part: true }), {
            disabled: kinds.size > 1 || data.objects[items[0].object].cut,
            why: t('Merges parts of one type, of an object that was not cut'),
            title: t('Merge the selected parts into one part'),
          }],
        ],
        [
          // "Change Filament", for parts and modifiers, when there is more
          // than one filament (`append_menu_item_change_filament`).
          [...kinds].every((kind) => kind === 'part' || kind === 'modifier') && this.filamentMenu(one, own === null ? 0 : own, (filament) => this.commit({ op: 'part_filament', object, parts: ids, filament })),
          this.overridePaint(object, items),
          menuSub(t('Print settings'), [[
            one && [t('Edit in Parameter Table'), () => window.ObjectTable.show({ object, part: ids[0] }), { title: t('Edit print parameters for a single object') }],
            ...window.SupportGroups.menuItem(object, items, sets),
            one && only.kind === 'part' && this.imageFill(object, ids[0]),
          ]]),
        ],
        [
          menuSub(t('Position'), [[
            this.centreRow(items, box),
            [t('Drop'), () => this.dropDown({ copies: items }), { disabled: !this.canDrop({ box }), why: t('It stands on the plate already') }],
          ]]),
          this.mirrorMenu((axis) => () => this.commit({ op: 'part_mirror', copy: copy.id, parts: ids, axis })),
          one && menuSub(t('Split'), [[
            [t('To parts'), () => this.split(false), { disabled: !part, why: t('It is in one piece'), title: t('Split the selected object into multiple parts') }],
            [t('By painted colour'), () => window.LayingOut.splitByColour({ object, part: ids[0] }), { disabled: !only.painted, why: t('No colours are painted on it'), title: t('Split the painted colours off as separate parts') }],
          ]], { title: t('Split the selected object') }),
          menuSub(t('Shape'), [
            GL.meshTools ? GL.meshTools.partItems(object, ids) : [],
            [this.applyRow({ object, parts: ids }, data.objects[items[0].object].cut ? t('Not for an object that was cut')
              : items.every((item) => item.part.text || item.part.svg) && t('A text or a drawing is made anew from what it is of'))],
            this.units([{ id: object, parts: items.map((item) => item.part) }], ids),
          ]),
        ],
        [
          this.visibility(ids.map((id) => `part ${id}`)),
          this.fileMenu([data.objects[items[0].object]], items.map((item) => item.part), [
            // `append_menu_item_export_stl_part`.
            one && [`${t('Export part as STL')}...`, () => attempt(() => Menu.exportStl({ copies: [copy.id], part: ids[0] })), { title: t('Export only the selected part as an STL file, positioned as it sits on the plate') }],
            one && [`${t('Export part as STEP')}...`, () => attempt(() => Menu.exportStep({ copies: [copy.id], part: ids[0] })), { title: t('Export only the selected part as a STEP file, positioned as it sits on the plate; one imported from STEP keeps its exact geometry') }],
            // `append_menu_item_export_dxf`.
            drawn && window.ImageTrace.outlineItem(object, ids[0], copy.id),
          ]),
        ],
        [this.deleteRow()],
      ));
    },

    // "Apply Transform..." (`append_menu_items_apply_transform`): off for
    // the reason given.
    applyRow(which, why) {
      return [`${t('Apply Transform')}...`, () => window.LayingOut.applyTransform(which), { disabled: Boolean(why), why: why || undefined, title: t('Make the current rotation, scale or position the new baseline, without moving anything') }];
    },

    // Copies of one object made an object of their own, or, all of them,
    // one each (GUI_ObjectList.cpp `split_instances`).
    apart(copies) {
      const [first] = copies;
      if (!first || copies.some((copy) => copy.object !== first.object)) return [];
      const all = this.data().placings.filter((copy) => copy.object === first.object).length;
      if (all < 2) return [];
      const label = copies.length === all ? t('Set as individual objects') : t('Set as an individual object');
      return [[label, () => this.commit({ op: 'set_apart', copies: copies.map((copy) => copy.id) })]];
    },

    // "Convert from inches" and its fellows (GUI_Factories.cpp
    // `append_menu_items_convert_unit`): from a unit while none of the parts
    // was, back to it while all of them were.
    units(objects, parts) {
      const all = objects.flatMap((object) => object.parts);
      const item = (label, unit, back) => (all.every((part) => (part.unit === unit) === back)
        ? [[label, () => this.commit({ op: 'convert_units', objects: objects.map((object) => object.id), parts, unit, back }), { title: label }]] : []);
      return [
        ...item(t('Convert from inches'), 'inches', false),
        ...item(t('Restore to inches'), 'inches', true),
        ...item(t('Convert from meters'), 'meters', false),
        ...item(t('Restore to meters'), 'meters', true),
      ];
    },

    // Whether parts can be made an object of their own: some of the printed
    // ones, and some left (reloaded.rs `separates`).
    separates(object, ids) {
      const printed = object.part_list.filter((part) => part.kind === 'part');
      const out = printed.filter((part) => ids.includes(part.id)).length;
      return !object.cut && out > 0 && out < printed.length;
    },

    // "File": "Reload from disk" and "Replace with STL" (GUI_Factories.cpp
    // `append_menu_item_reload_from_disk` and its fellow), for the objects,
    // or for `parts` of the one, then what writes files. A mesh is replaced
    // for one part at a time.
    fileMenu(objects, parts, writing) {
      const among = parts || objects.flatMap((object) => object.part_list);
      const which = parts ? { object: objects[0].id, parts: parts.map((part) => part.id) } : { objects: objects.map((object) => object.id) };
      return menuSub(t('File'), [
        [
          [t('Reload from disk'), () => attempt(() => this.reload(which)), { disabled: !among.some((part) => part.file), why: t('It did not come from a file'), title: t('Reload the selected parts from disk') }],
          among.length === 1 && [t('Replace with STL'), () => attempt(() => this.replace(objects[0].id, among[0])), { disabled: objects.some((object) => object.cut), why: t('Not for an object that was cut'), title: t('Replace the selected part with new STL') }],
        ],
        writing,
      ]);
    },

    // Reads parts from their files again (reloading.rs). Each file that is
    // not where it was is picked first, and what is beside it is found with
    // it; another file is asked about, and takes the part's place.
    async reload(which) {
      const project = this.host.project();
      if (!project || !this.editing()) return;
      const found = [];
      const name = (path) => path.split(/[\\/]/).pop();
      for (;;) {
        const { missing } = await this.host.call('reload_files', { project: project.id, ...which, found });
        if (!missing) break;
        const to = await pick('model', missing.from, `${t('Please select a file')} (${missing.name}):`);
        if (!to) return;
        const other = name(to).toLowerCase() !== missing.name.toLowerCase();
        const take = !other || await confirmBox(t('Message'), `${t('Do you want to replace it')} ?\n${missing.name} → ${name(to)}`, t('Yes'), t('No'));
        found.push({ from: missing.from, to: take ? to : null });
      }
      await this.commit({ op: 'reload', ...which, found });
    },

    // Another file's mesh in a part's place.
    async replace(object, part) {
      const path = await pick('model', '', `${t('Select a new file')}:`);
      const how = path && await window.StepFiles.options(path);
      if (how) await this.commit({ op: 'replace', object, part: part.id, path, ...how });
    },

    // How many filaments the project has to choose from.
    // The project's own filaments, as the sidebar lists them: the presets
    // chosen may be of more toolheads, and what is set to one of those falls
    // back to the first.
    filamentCount() {
      const project = this.host.project();
      return Math.max(project.filament_count || 1, (project.colours || []).length, 1);
    },

    // Their names: the presets chosen, or those a project on its own
    // settings was saved with.
    filamentNames() {
      const project = this.host.project();
      const choices = project.choices || {};
      return (choices.source === 'presets' ? choices.filaments : (project.saved || {}).filaments) || [];
    },

    // "Change Filament" of one thing or several (GUI_Factories.cpp
    // `append_menu_item_change_filament`): each by its number, colour and
    // name, the one of now (`own`; 0 the default) marked. Nothing to choose
    // from, nothing shown.
    filamentMenu(one, own, set) {
      const count = this.filamentCount();
      if (count < 2) return null;
      const names = this.filamentNames();
      const colours = this.host.project().colours || [];
      return [one ? t('Change Filament') : t('Set Filament for selected items'), null, {
        title: t('Change Filament'),
        items: [
          [t('Default'), () => set(0), { checked: own === 0 }],
          null,
          ...Array.from({ length: count }, (_, at) => [`${at + 1} ${names[at] || fmt(t('Filament %d'), at + 1)}`, () => set(at + 1), {
            checked: own === at + 1, ...(/^#[0-9a-f]{6}/i.test(colours[at] || '') ? { swatch: colours[at].slice(0, 7) } : {}),
          }]),
        ],
      }];
    },

    // The menu of a plate (GUI_Factories.cpp `create_plate_menu`): see
    // plates.js. `over`: opened on the 3D view, not on a list.
    plateMenu(x, y, plate, over = false) {
      if (!GL.plateTools) return;
      if (plate === null) GL.plateTools.defaultMenu(x, y, over);
      else GL.plateTools.menu(x, y, plate, over);
    },

    key(event) {
      if (!this.stage.active || !this.editing() || document.querySelector('dialog[open]')) return;
      if (event.target.matches('input, select, textarea') || event.altKey || forList(event)) return;
      const command = event.ctrlKey || event.metaKey;
      const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
      const take = (act) => { event.preventDefault(); act(); };
      // Undo, Redo, Import, Cut, Copy, Paste, Clone and Delete are the menu
      // bar's keys (menu.js). Shift with Ctrl+Z makes again too, as a Mac
      // has it.
      // A painting tool's own keys come first (GLGizmosManager.cpp `on_key`).
      if (GL.painter && GL.painter.active() && GL.painter.key(event)) { event.preventDefault(); return; }
      if (GL.sculptor && GL.sculptor.active() && GL.sculptor.key(event)) { event.preventDefault(); return; }
      if (GL.cutter && GL.cutter.active() && GL.cutter.key(event)) { event.preventDefault(); return; }
      // Delete is not in every system's menu bar (menu.rs).
      if (GL.ears && GL.ears.active() && !event.defaultPrevented && (key === 'Delete' || key === 'Backspace')) { take(() => GL.ears.removeChosen()); return; }
      if (GL.measurer && GL.measurer.active() && !event.defaultPrevented && (key === 'Delete' || key === 'Backspace')) { take(() => GL.measurer.reset()); return; }
      if (!command && !event.shiftKey && !event.defaultPrevented && (key === 'Delete' || key === 'Backspace')) {
        if (this.stage.selection().size) take(() => this.remove());
        return;
      }
      const arrows = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] };
      if (command) {
        if (key === 'z' && event.shiftKey) take(() => this.step('redo'));
        // "Movement in camera space": as far, the way the arrow points in
        // the view.
        else if (arrows[key] && this.chosen()) {
          const by = event.shiftKey ? 1 : 10;
          take(() => this.nudge(...this.inView(arrows[key]).map((step) => step * by)));
        }
        return;
      }
      // "Select the object/part and press space to change the name". On a
      // button or a link Space is theirs, but for the list's own names.
      if (key === ' ' && !event.shiftKey && !event.target.closest('button:not(.obj-name), a, summary, [role="button"]')) {
        if (this.renameChosen()) event.preventDefault();
        return;
      }
      // "keyboard 1-9: set filament for object/part".
      if (/^[0-9]$/.test(key) && this.stage.selection().size) { take(() => this.digit(Number(key))); return; }
      if (key === 'a') { take(() => this.arrange(!event.shiftKey)); return; }
      if (key === 'q') { take(() => this.orient(event.shiftKey)); return; }
      for (const [tool, { key: letter }] of Object.entries(TOOLS)) {
        if (key === letter && !event.shiftKey) { take(() => this.setTool(this.tool === tool ? null : tool)); return; }
      }
      // The arrows move what is selected: 10 mm, or 1 mm with Shift
      // (KBShortcutsDialog.cpp, "Move selection 10 mm in positive X direction").
      if (arrows[key] && this.chosen()) {
        const by = event.shiftKey ? 1 : 10;
        take(() => this.nudge(arrows[key][0] * by, arrows[key][1] * by));
        return;
      }
      // Page Up and Page Down turn it by 45 degrees (GLCanvas3D.cpp `on_key`).
      const turns = { PageUp: 45, PageDown: -45 };
      if (turns[key] && this.chosen()) take(() => this.turn(turns[key]));
      else if (turns[key] && this.towerToTurn()) take(() => GL.plateTowers.rotate(this.towerToTurn().tower, turns[key], (args) => this.commit(args)));
    },

    // The filament of what is selected by its number (GLCanvas3D.cpp
    // `on_char`): 2 to 9 at once; 1 waits half a second for a second digit,
    // 0 to 6 for 10 to 16. 0 alone is the default.
    digit(number) {
      const after = this.one;
      window.clearTimeout(after);
      this.one = 0;
      if (after) {
        this.setFilament(number <= 6 ? 10 + number : number);
      } else if (number === 1) {
        this.one = window.setTimeout(() => { this.one = 0; this.setFilament(1); }, 500);
      } else {
        this.setFilament(number);
      }
    },

    // For the objects selected, or for the parts and modifiers among the
    // parts selected; not for one that there is not.
    setFilament(filament) {
      const data = this.data();
      if (!data || !this.editing() || filament > this.filamentCount()) return;
      if (this.partMode()) {
        const items = this.partItems().filter((item) => ['part', 'modifier'].includes(item.part.kind));
        if (items.length) this.commit({ op: 'part_filament', object: items[0].objectId, parts: items.map((item) => item.id), filament });
        return;
      }
      const selection = this.stage.selection();
      const objects = [...new Set(data.placings.filter((placing) => selection.has(placing.id)).map((placing) => data.objects[placing.object].id))];
      if (objects.length) this.commit({ op: 'filaments', objects, filament });
    },

    // Turns what is selected about the upright through its middle.
    async turn(degrees) {
      if (!await this.free()) return;
      const chosen = this.chosen();
      if (!chosen) return;
      const middle = chosen.pivot;
      const [x, y, z] = M.rows.about([0, 0, 1], (degrees * Math.PI) / 180);
      const spun = [x[0], y[0], z[0], 0, x[1], y[1], z[1], 0, x[2], y[2], z[2], 0, 0, 0, 0, 1];
      const about = M.chain(M.translation(...middle), spun, M.translation(...middle.map((at) => -at)));
      this.place('Tool Rotate', chosen.copies.map((copy) => ({ ...copy, matrix: M.multiply(about, copy.matrix) })));
    },

    // A step of one across the bed, the way an arrow points in the view.
    // The reference drops the step's height and moves by what is left of
    // it (GLCanvas3D.cpp `on_key`), so the less the lower one looks, and
    // up and down not at all from the front; here it is always a whole
    // step, away from the viewer where the view's up is the bed's.
    inView([across, up]) {
      const { camera } = this.stage;
      const flat = (way, other) => {
        const [x, y] = Math.hypot(way[0], way[1]) > 0.05 ? way : other;
        const long = Math.hypot(x, y) || 1;
        return [x / long, y / long];
      };
      const [right, away] = [flat(camera.right, camera.up), flat(camera.up, camera.forward)];
      return [0, 1].map((axis) => across * right[axis] + up * away[axis]);
    },

    // The one object or part selected gets its name changed in the list.
    renameChosen() {
      const data = this.data();
      if (!data || !GL.objects) return false;
      if (!document.getElementById('s-objects').offsetParent) window.showSide(true);
      if (this.partMode()) {
        const items = this.partItems();
        if (items.length !== 1) return false;
        GL.objects.renamePart(items[0].objectId, items[0].id);
        return true;
      }
      const selection = this.stage.selection();
      const objects = new Set(data.placings.filter((placing) => selection.has(placing.id)).map((placing) => data.objects[placing.object].id));
      if (objects.size !== 1) return false;
      GL.objects.rename([...objects][0]);
      return true;
    },

    // Moves what is selected across the bed by this much. A key pressed
    // again while the last move is on its way to the session adds to the
    // next one, so none is lost.
    async nudge(x, y) {
      this.owed = [(this.owed ? this.owed[0] : 0) + x, (this.owed ? this.owed[1] : 0) + y];
      if (this.nudging) return;
      this.nudging = true;
      try {
        while (this.owed) {
          if (!await this.free()) { this.owed = null; return; }
          const chosen = this.chosen();
          const shift = M.translation(this.owed[0], this.owed[1], 0);
          this.owed = null;
          if (!chosen) return;
          await this.place('Tool Move', chosen.copies.map((copy) => ({ ...copy, matrix: M.multiply(shift, copy.matrix) })));
        }
      } finally {
        this.nudging = false;
      }
    },

    // ---- keeping the page in step ----

    // The stage shows a project, or the same one anew.
    shown() {
      this.refresh();
    },

    sceneChanged() {
      if (GL.texter && GL.texter.active()) GL.texter.follow();
      if (GL.svger && GL.svger.active()) GL.svger.follow();
      if (GL.measurer && GL.measurer.active()) GL.measurer.follow();
      if (GL.shaper && GL.shaper.active()) GL.shaper.follow();
      if (GL.sculptor && GL.sculptor.active()) GL.sculptor.follow();
      if (this.tool && !this.usable(this.tool)) this.setTool(null);
      this.followCut();
      if (GL.meshTools) GL.meshTools.follow();
      if (GL.painter) GL.painter.keep();
      if (GL.ears) GL.ears.follow();
      if (GL.splitFit) GL.splitFit.follow();
      this.refresh();
      if (GL.objects) GL.objects.render();
    },

    // "Cut" follows the copy selected: another one, or the same one
    // moved, starts the plane again round it.
    followCut() {
      const chosen = this.chosen();
      if (GL.mesher) GL.mesher.follow(chosen && chosen.copies.length === 1 ? chosen.copies[0] : null);
      if (!GL.cutter || !GL.cutter.active()) return;
      GL.cutter.follow(chosen && chosen.copies.length === 1 ? chosen.copies[0] : null);
    },

    selectionChanged() {
      if (GL.plateTowers) GL.plateTowers.selectionChanged();
      if (GL.sculptor && GL.sculptor.active()) GL.sculptor.chosen();
      if (GL.texter && GL.texter.active()) GL.texter.follow();
      if (GL.svger && GL.svger.active()) GL.svger.follow();
      if (this.tool && !this.usable(this.tool)) this.setTool(null);
      this.followCut();
      if (GL.ears) GL.ears.follow();
      if (GL.splitFit) GL.splitFit.follow();
      if (GL.meshTools) GL.meshTools.follow();
      this.fields.of = '';
      this.refresh();
      if (GL.objects) GL.objects.mark();
    },

    // The toolbar, the number fields and the warning, as things are now.
    refresh() {
      if (GL.plateTools) GL.plateTools.refresh();
      if (!this.bar) return;
      if (GL.facts) GL.facts.follow(this);
      const project = this.host.project();
      const on = this.editing();
      this.bar.hidden = !on;
      this.warning.hidden = true;
      if (!on) {
        this.panel.hidden = true;
        return;
      }
      const data = this.data();
      const chosen = this.chosen();
      const history = project.edit || {};
      const b = this.buttons;
      const printer = Boolean(this.host.settled() && this.host.settled().printer);
      b.add.disabled = this.busy;
      b.addPlate.disabled = this.busy || project.empty || !printer;
      b.arrange.disabled = this.busy || !data || !data.placings.length || !printer;
      b.orient.disabled = this.busy || !data || !data.placings.length;
      const target = this.splitTarget();
      b.splitObjects.disabled = this.busy || !target || !target.split.objects;
      b.splitParts.disabled = this.busy || !((target && target.split.parts) || this.splitPart());
      b.layers.disabled = this.busy || !(GL.vlh && GL.vlh.allowed());
      if (GL.vlh) GL.vlh.refresh();
      b.undo.disabled = this.busy || !history.undo;
      b.redo.disabled = this.busy || !history.redo;
      // What would be undone is named by the reference's message id.
      b.undo.title = `${t('Undo')} [Ctrl+Z]${history.undo ? `\n${t(history.undo)}` : ''}`;
      b.redo.title = `${t('Redo')} [Ctrl+Y]${history.redo ? `\n${t(history.redo)}` : ''}`;
      for (const tool of Object.keys(TOOLS)) {
        if (!b[tool]) continue;
        b[tool].disabled = !this.usable(tool, chosen);
        b[tool].setAttribute('aria-pressed', String(this.tool === tool));
      }
      const tower = GL.plateTowers && GL.plateTowers.picked();
      b.rotate.title = `${t('Rotate')} [R]${tower && !tower.turns ? `\n${t('The Bambu Lab prime tower cannot be rotated.')}` : ''}`;
      if (this.tool === 'flatten' && chosen && chosen.copies.length === 1) this.wantFaces(chosen.copies[0]);
      if (this.tool === 'cut' && GL.cutter) GL.cutter.panel();
      if (GL.mesher && GL.mesher.active()) GL.mesher.panel();
      if (GL.texter && GL.texter.active()) GL.texter.panel();
      if (GL.svger && GL.svger.active()) GL.svger.panel();
      this.warn();
      this.showFields();
    },

    // Where the session says the copies being dragged stand: said and shown
    // while they are, not only once they are let go; and what that makes of
    // the plate.
    stand(answer) {
      const data = this.data();
      if (!data || !this.held) return;
      const by = new Map(answer.stands.map((one) => [one.id, one]));
      this.live = answer;
      data.placings.forEach((placing) => { if (by.has(placing.id)) placing.stands = by.get(placing.id); });
      this.warn();
    },

    // What is wrong with the plate shown, over the stage.
    warn() {
      const project = this.host.project();
      const data = this.data();
      // A plate with an object over its edge cannot be printed
      // (Plater.cpp `validate_current_plate`).
      const on = this.stage.scene;
      const over = data && data.placings.some((placing) => {
        const stands = on.stands(placing);
        return stands.over && stands.plate === project.plate;
      });
      const beyond = t('An object is laid over the boundary of plate or exceeds the height limit.\nPlease solve the problem by moving it totally on or off the plate, and confirming that the height is within the build volume.');
      // Nor can one the session holds back for its filaments (held.rs);
      // of another it may have something to say.
      const plate = project.plates.length ? project.plate : 0;
      // While something is dragged, what was said of where it stood is out
      // of date.
      const placed = this.host.heldForPlace(plate);
      const live = this.live && (this.live.plate || 0) === plate && (placed || !this.host.held(plate)) ? this.live : null;
      const back = live ? live.refused : this.host.held(plate);
      const said = over ? beyond : back || (live && (placed || live.advice) ? live.advice : this.host.warned(plate));
      this.warning.classList.toggle('advice', !over && !back);
      // Read out (`role=status`) when it changes, not at every step.
      if (said && this.warning.textContent !== said) this.warning.textContent = said;
      this.warning.hidden = !said;
    },

    // ---- the handles ----

    scale() {
      // Millimetres to a pixel where the camera looks.
      return 1 / this.stage.camera.zoom;
    },

    // Where a point of the scene is in the view, in pixels.
    toView(frame, point) {
      const at = M.point(M.multiply(frame.projection, frame.view), point);
      const [width, height] = this.stage.renderer.css;
      return [(at[0] * 0.5 + 0.5) * width, (1 - (at[1] * 0.5 + 0.5)) * height];
    },

    // The prime tower that is selected, for "Rotate".
    towerToTurn: () => (GL.plateTowers ? GL.plateTowers.toTurn() : null),

    // What the tool that is open has its handles on.
    handled() {
      if (!this.tool) return null;
      return this.chosen() || (this.tool === 'rotate' ? this.towerToTurn() : null);
    },

    // The handles of the tool that is open, for what is selected: each
    // with what it is (`kind`), its id, and where it is.
    handles(chosen) {
      const mm = this.scale();
      if (this.tool === 'move') {
        // An arrow along each axis. Down the Z one an object is sunk into
        // the bed; up it, it comes back to the bed unless "Auto-Drop" is
        // off. A part moves up and down within its object.
        return [0, 1, 2].map((axis) => ({
          kind: 'move', id: `move-${axis}`, axis, from: chosen.centre, to: M.along(chosen.centre, UNIT[axis], ARROW * mm),
        }));
      }
      if (this.tool === 'rotate') {
        const held = this.held && ['rotate', 'towerTurn'].includes(this.held.kind) ? this.held : null;
        const centre = held ? held.centre : chosen.pivot;
        const radius = held ? held.radius : RING_OFFSET + chosen.radius;
        // A prime tower turns on the bed alone.
        return (chosen.tower ? [2] : [0, 1, 2]).map((axis) => ({ kind: 'rotate', id: `rotate-${axis}`, axis, centre, radius }));
      }
      if (this.tool === 'scale') {
        const one = chosen.copies.length === 1 ? chosen.copies[0] : null;
        const local = one ? this.localBox(one) : null;
        if (one && local) {
          // One object: along each of its own axes, from the middle of
          // its box, and at the foot of the box's four corners for all
          // three at once (GLGizmoScale.cpp `update_grabbers_data`).
          const m = one.matrix;
          const c = M.centre(local);
          const h = [0, 1, 2].map((axis) => (local[1][axis] - local[0][axis]) / 2);
          const at = (x, y, z) => M.point(m, [c[0] + x * h[0], c[1] + y * h[1], c[2] + z * h[2]]);
          const pivot = at(0, 0, 0);
          // What stays where it is with one side scaled: across from the
          // grip, in the object's own coordinates and in the scene.
          const far = (x, y, z) => ({ hold: [c[0] - x * h[0], c[1] - y * h[1], c[2] - z * h[2]], far: at(-x, -y, z === 0 ? -1 : -z) });
          return [
            ...[[0, -1, 0, 0], [0, 1, 0, 0], [1, 0, -1, 0], [1, 0, 1, 0]].map(([axis, x, y]) => ({ kind: 'scale', id: `scale-${axis}${x + y}`, axis, at: at(x, y, -1), pivot, ...far(x, y, 0) })),
            { kind: 'scale', id: 'scale-2', axis: 2, at: at(0, 0, 1), pivot, ...far(0, 0, 1) },
            ...[[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([x, y]) => ({ kind: 'scale', id: `scale-all${x}${y}`, axis: null, at: at(x, y, -1), pivot, ...far(x, y, 0) })),
          ];
        }
        // Several: all of them at once, about their middle.
        const [low, high] = chosen.box;
        return [[low[0], low[1]], [high[0], low[1]], [high[0], high[1]], [low[0], high[1]]].map(([x, y], at) => ({
          kind: 'scale', id: `scale-all${at}`, axis: null, at: [x, y, low[2]], pivot: chosen.centre, far: [low[0] + high[0] - x, low[1] + high[1] - y, low[2]],
        }));
      }
      return [];
    },

    // The handle at a pixel of the view, or null.
    handleAt(x, y, chosen) {
      if (this.tool === 'flatten') return GL.faceUnder.active() ? GL.faceUnder.at(x, y, chosen) : this.faceAt(x, y, chosen);
      if (this.tool === 'cut') return GL.cutter ? GL.cutter.hover(x, y) : null;
      if (this.tool === 'fit') return GL.splitFit.hover(x, y);
      const frame = this.stage.matrices();
      let [best, least] = [null, GRIP];
      const near = (a, b) => {
        const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        const length = dx * dx + dy * dy;
        const t = length ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / length)) : 0;
        return Math.hypot(x - a[0] - dx * t, y - a[1] - dy * t);
      };
      for (const handle of this.handles(chosen)) {
        let far = Infinity;
        if (handle.kind === 'move') {
          far = near(this.toView(frame, handle.from), this.toView(frame, handle.to));
        } else if (handle.kind === 'rotate') {
          const [u, w] = [UNIT[(handle.axis + 1) % 3], UNIT[(handle.axis + 2) % 3]];
          let before = null;
          for (let step = 0; step <= 72; step += 1) {
            const angle = (step * Math.PI) / 36;
            const point = this.toView(frame, M.along(M.along(handle.centre, u, Math.cos(angle) * handle.radius), w, Math.sin(angle) * handle.radius));
            if (before) far = Math.min(far, near(before, point));
            before = point;
          }
        } else {
          const point = this.toView(frame, handle.at);
          far = Math.hypot(x - point[0], y - point[1]) - KNOB / 2;
        }
        if (far < least) [best, least] = [handle, far];
      }
      return best;
    },

    hover(x, y) {
      if (GL.ears && GL.ears.active()) { GL.ears.hover(x, y); return false; }
      if (GL.measurer && GL.measurer.active()) { GL.measurer.hover(x, y); return false; }
      if (GL.shaper && GL.shaper.active()) { GL.shaper.hover(x, y); return false; }
      const chosen = this.busy ? null : this.handled();
      const handle = chosen ? this.handleAt(x, y, chosen) : null;
      if (this.tool === 'move' && GL.snap.active()) GL.snap.hover(x, y, this.busy || Boolean(handle));
      const hot = handle ? handle.id : null;
      if (hot === this.hot) return false;
      this.hot = hot;
      this.stage.canvas.classList.toggle('on-handle', Boolean(hot));
      return true;
    },

    // ---- dragging ----

    // What the left button takes hold of at a pixel: a handle of the tool
    // that is open, else the object there. Null where there is neither,
    // and the drag turns the view.
    grab(x, y, event) {
      if (this.busy || !this.data()) return null;
      // "Cut" takes its plane's handles, and with Shift a line to lay the
      // plane along; no object is dragged while it is open, as the
      // reference's gizmo lets none be (GLGizmoCut.cpp `on_mouse`).
      if (this.tool === 'cut') return GL.cutter ? GL.cutter.grab(x, y, event) : null;
      // "Mesh Boolean" takes the press to pick a part; with Ctrl the view
      // turns instead (GLGizmoMeshBoolean.cpp `on_mouse`).
      if (this.tool === 'boolean') return GL.mesher && !(event.ctrlKey || event.metaKey) ? GL.mesher.grab(x, y) : null;
      // "Brim Ears" takes the press to put an ear, or an ear itself.
      if (this.tool === 'ears') return GL.ears.grab(x, y, event);
      // "Split to Fit" takes its planes' handles.
      if (this.tool === 'fit') return GL.splitFit.grab(x, y);
      // "Measure" and "Assemble" take clicks; a drag turns the view.
      if (this.tool && TOOLS[this.tool].measure) return null;
      // So does "Edit", but for its arrow.
      if (this.tool === 'shape') return GL.shaper.grab(x, y);
      const chosen = this.handled();
      const handle = chosen ? this.handleAt(x, y, chosen) : null;
      if (handle && handle.kind === 'face') {
        // A face is laid on the bed as the button goes down, as the
        // reference does (GLGizmoFlatten.cpp `on_mouse`); nothing is dragged.
        if (handle.under) attempt(() => GL.faceUnder.lay(chosen.copies[0], x, y));
        else this.layOn(chosen.copies[0], handle.face);
        return { kind: 'face', cancelled: true, x, y };
      }
      if (handle && chosen.tower) {
        const turn = this.around(chosen.pivot, handle.axis, x, y);
        return turn && { kind: 'towerTurn', handle, tower: chosen.tower, centre: chosen.pivot, radius: handle.radius, from: turn.angle, x, y };
      }
      // With Ctrl a scale leaves the far side where it is ("Single sided
      // scaling").
      if (handle) return { kind: handle.kind, handle, x, y, side: event.ctrlKey || event.metaKey };
      if (this.tool === 'move' && GL.snap.active()) {
        const snap = GL.snap.grab(x, y, event, chosen);
        if (snap) return snap;
      }
      // With Ctrl or Shift a click adds to what is selected; it is no drag.
      if (event.ctrlKey || event.metaKey || event.shiftKey) return null;
      const frame = this.stage.matrices();
      const hit = this.stage.scene.pick(this.stage.camera, frame, x, y, { plates: false, towers: Boolean(GL.plateTowers) });
      if (hit && hit.tower) return GL.plateTowers.grab(hit.tower, x, y);
      if (!hit || hit.placing === undefined) return GL.towers ? GL.towers.grab(x, y) : null;
      const placing = this.data().placings[hit.placing];
      // With Alt the part under the pointer is taken, and moved within
      // its object (GLCanvas3D.cpp `on_mouse`, the volume mode).
      if (event.altKey && (this.data().objects[placing.object].part_list || []).length > 1) {
        const at = this.stage.scene.pickPart(frame, x, y, hit.placing);
        const part = at === null ? null : this.data().objects[placing.object].part_list[at];
        if (part) return { kind: 'object', id: placing.id, part: part.id, x, y };
      }
      return { kind: 'object', id: placing.id, x, y };
    },

    // Whether Shift and a drag select by a rectangle: not where a tool has
    // Shift itself (GizmoRectangleSelection.hpp).
    rectangles() {
      return this.editing() && !(this.tool && (['cut', 'fit', 'boolean', 'ears', 'shape'].includes(this.tool) || TOOLS[this.tool].measure));
    },

    // A drag begins: where everything selected stands is noted.
    begin(grab) {
      if (grab.kind === 'object' && grab.part !== undefined) {
        if (!this.stage.selection().has(grab.id) || !this.stage.parts().has(grab.part)) this.stage.selectParts(grab.id, [grab.part]);
      } else if (grab.kind === 'object' && (!this.stage.selection().has(grab.id) || this.partMode())) {
        this.stage.select([grab.id]);
      }
      const chosen = this.chosen();
      if (!chosen) return false;
      const camera = this.stage.camera;
      grab.starts = chosen.copies.map((copy) => ({ copy, matrix: copy.matrix.slice(), box: copyBox(copy.box), local: this.localBox(copy) }));
      grab.centre = chosen.pivot;
      grab.radius = RING_OFFSET + chosen.radius;
      if (grab.kind === 'object') {
        // Across the bed, at the height of the middle of what is held.
        const held = chosen.copies.find((copy) => copy.id === (grab.part !== undefined ? grab.part : grab.id)) || chosen.copies[0];
        grab.height = held.box ? (held.box[0][2] + held.box[1][2]) / 2 : 0;
        grab.from = camera.onGround(grab.x, grab.y, grab.height);
        if (!grab.from) return false;
      } else if (grab.kind === 'move') {
        grab.from = this.along(grab.handle.from, UNIT[grab.handle.axis], grab.x, grab.y);
      } else if (grab.kind === 'rotate') {
        const turn = this.around(grab.centre, grab.handle.axis, grab.x, grab.y);
        if (!turn) return false;
        grab.from = turn.angle;
      } else if (grab.kind === 'scale') {
        // One side goes twice as far as with both: measured from the other
        // (GLGizmoScale.cpp `calc_ratio`, `constraint_position`).
        grab.pivot = grab.side && grab.handle.axis !== null ? grab.handle.far : grab.handle.pivot;
        grab.at = grab.handle.at;
        grab.sizes = grab.starts.length === 1 ? turnOf(grab.starts[0].matrix).sizes : null;
      }
      grab.begun = true;
      this.held = grab;
      return true;
    },

    // How far along a line (from `origin`, along the unit `axis`) the
    // point nearest the line of sight through a pixel is.
    along(origin, axis, x, y) {
      const ray = this.stage.camera.ray(x, y);
      const w = M.sub(origin, ray.origin);
      const b = M.dot(axis, ray.direction);
      const under = 1 - b * b;
      if (under < 1e-6) return 0;
      return (b * M.dot(ray.direction, w) - M.dot(axis, w)) / under;
    },

    // Where the line of sight through a pixel meets the plane through
    // `centre` square to an axis: the angle about the axis and how far out.
    around(centre, axis, x, y) {
      const ray = this.stage.camera.ray(x, y);
      const normal = UNIT[axis];
      const toward = M.dot(ray.direction, normal);
      if (Math.abs(toward) < 1e-4) return null;
      const point = M.along(ray.origin, ray.direction, M.dot(M.sub(centre, ray.origin), normal) / toward);
      const out = M.sub(point, centre);
      const [u, w] = [UNIT[(axis + 1) % 3], UNIT[(axis + 2) % 3]];
      return { angle: Math.atan2(M.dot(out, w), M.dot(out, u)), far: M.length(out) };
    },

    // How far a ring held is turned with the pointer at a pixel.
    turnedBy(grab, x, y) {
      const turn = this.around(grab.centre, grab.handle.axis, x, y);
      if (!turn) return null;
      const angle = turn.angle - grab.from;
      // GLGizmoRotate.cpp `on_dragging`: near the middle the turn goes
      // by eighths, just outside the ring by 5 degrees.
      const [r, eighth, fine] = [grab.radius, Math.PI / 4, Math.PI / 36];
      let step = 0;
      if (turn.far >= r / 3 && turn.far <= (2 * r) / 3) step = eighth;
      else if (turn.far >= r && turn.far <= r * 1.1) step = fine;
      const stepped = step ? step * Math.round(angle / step) : angle;
      return Math.atan2(Math.sin(stepped), Math.cos(stepped));
    },

    drag(grab, x, y, event) {
      if (grab.cancelled) return;
      if (grab.kind === 'cut') { GL.cutter.drag(grab, x, y, event); return; }
      if (grab.kind === 'ears') { GL.ears.drag(grab, x, y); return; }
      if (grab.kind === 'fit') { GL.splitFit.drag(grab, x, y, event); return; }
      if (grab.kind === 'tower') { GL.towers.drag(grab, x, y); return; }
      if (grab.kind === 'plateTower') { GL.plateTowers.drag(grab, x, y); return; }
      if (grab.kind === 'towerTurn') {
        this.held = grab;
        const angle = this.turnedBy(grab, x, y);
        if (angle === null) return;
        grab.angle = angle;
        GL.plateTowers.spin(angle);
        this.showFields(true);
        return;
      }
      if (grab.kind === 'shape') { this.held = grab; GL.shaper.drag(grab, x, y); return; }
      if (!grab.begun && !this.begin(grab)) { grab.cancelled = true; return; }
      if (grab.kind === 'snap') { GL.snap.drag(grab, x, y, event); return; }
      const set = (matrixOf) => {
        for (const start of grab.starts) {
          start.copy.matrix = matrixOf(start);
          // The box round it while the drag lasts: right for a move, near
          // enough for a turn; the session gives the true one after.
          start.copy.box = start.local ? boxUnder(start.copy.matrix, start.local) : start.box;
        }
      };
      if (grab.kind === 'object' || grab.kind === 'move') {
        let by;
        if (grab.kind === 'object') {
          const at = this.stage.camera.onGround(x, y, grab.height);
          if (!at) return;
          by = [at[0] - grab.from[0], at[1] - grab.from[1], 0];
        } else {
          let far = this.along(grab.handle.from, UNIT[grab.handle.axis], x, y) - grab.from;
          if (event.shiftKey) far = MOVE_STEP * Math.round(far / MOVE_STEP);
          by = M.scale(UNIT[grab.handle.axis], far);
        }
        const parts = this.partMode();
        for (const start of grab.starts) {
          // Never wholly under the bed (Selection.cpp
          // `ensure_not_below_bed`); for parts the session sees to it.
          const least = start.box && !parts ? Math.min(0, LEAST_OVER - start.box[1][2]) : -Infinity;
          const own = by[2] < least ? [by[0], by[1], least] : by;
          start.copy.matrix = M.multiply(M.translation(...own), start.matrix);
          start.copy.box = start.box ? [M.add(start.box[0], own), M.add(start.box[1], own)] : null;
        }
        grab.said = grab.kind === 'move' && grab.handle.axis === 2 ? `Z ${round(by[2])} mm` : `${round(by[0])}, ${round(by[1])} mm`;
      } else if (grab.kind === 'rotate') {
        const angle = this.turnedBy(grab, x, y);
        if (angle === null) return;
        const spin = about(grab.centre, linear(M.rows.about(UNIT[grab.handle.axis], angle)));
        set((start) => M.multiply(spin, start.matrix));
        grab.angle = angle;
        grab.said = `${round(degrees(angle), 1)}°`;
      } else if (grab.kind === 'scale') {
        // GLGizmoScale.cpp `calc_ratio`: how far the pointer has gone from
        // the handle along the line from the middle through the handle.
        const ray = this.stage.camera.ray(x, y);
        const facing = this.stage.camera.forward;
        const toward = M.dot(ray.direction, facing);
        if (Math.abs(toward) < 1e-6) return;
        const point = M.along(ray.origin, ray.direction, M.dot(M.sub(grab.at, ray.origin), facing) / toward);
        const out = M.sub(grab.at, grab.pivot);
        const length = M.length(out);
        if (!length) return;
        let ratio = (length + M.dot(M.sub(point, grab.at), M.scale(out, 1 / length))) / length;
        if (event.shiftKey) ratio = SCALE_STEP * Math.round(ratio / SCALE_STEP);
        ratio = Math.max(ratio, 0.01);
        const axis = grab.handle.axis;
        if (grab.starts.length === 1 && grab.starts[0].local) {
          // A corner with Ctrl leaves the height as it is, too
          // (`do_scale_uniform`).
          const all = axis === null && grab.side ? [ratio, ratio, 1] : [ratio, ratio, ratio];
          const by = axis === null || this.fields.uniform ? all : UNIT[axis].map((on) => (on ? ratio : 1));
          set((start) => this.sized(start.matrix, start.local, by, grab.side ? grab.handle.hold : null));
        } else {
          const grow = about(grab.side ? grab.handle.far : grab.pivot, M.scaling(ratio, ratio, ratio));
          set((start) => M.multiply(grow, start.matrix));
        }
        grab.said = `${round(ratio * 100, 1)}%`;
      }
      this.showMoving(grab.starts.map((start) => start.copy));
      if (GL.clearances && !this.partMode()) GL.clearances.drag(grab.starts.map((start) => start.copy));
      this.showFields(true);
    },

    // What is held, moved whole by a matrix in the scene.
    moved(grab, by) {
      for (const start of grab.starts) {
        start.copy.matrix = M.multiply(by, start.matrix);
        start.copy.box = start.local ? boxUnder(start.copy.matrix, start.local) : start.box;
      }
      this.showMoving(grab.starts.map((start) => start.copy));
      if (GL.clearances && !this.partMode()) GL.clearances.drag(grab.starts.map((start) => start.copy));
      this.showFields(true);
      this.stage.frame();
    },

    // A matrix with each of the object's own axes `by` times as long, the
    // middle of the object's box staying where it is, or `hold`.
    sized(matrix, local, by, hold = null) {
      const out = matrix.slice();
      for (let c = 0; c < 3; c += 1) for (let r = 0; r < 3; r += 1) out[4 * c + r] *= by[c];
      const stays = hold || M.centre(local);
      const [was, now] = [M.point(matrix, stays), M.point(out, stays)];
      for (let r = 0; r < 3; r += 1) out[12 + r] += was[r] - now[r];
      return out;
    },

    revert(grab) {
      if (grab.kind === 'towerTurn') GL.plateTowers.spin(0);
      for (const start of grab.starts || []) {
        delete start.copy.stands;
        start.copy.matrix = start.matrix;
        start.copy.box = start.box;
      }
      this.stage.scene.moving = null;
      this.live = null;
    },

    // The button is let go: the edit is made, or with `done` false
    // everything goes back where it was.
    async drop(grab, done) {
      this.held = null;
      if (grab.kind === 'cut') { GL.cutter.drop(grab, done); this.stage.frame(); return; }
      if (grab.kind === 'ears') { GL.ears.drop(grab, done); this.stage.frame(); return; }
      if (grab.kind === 'fit') { GL.splitFit.drop(grab, done); this.stage.frame(); return; }
      if (grab.kind === 'tower') { await GL.towers.drop(grab, done, (args) => this.commit(args)); return; }
      if (grab.kind === 'plateTower') { await GL.plateTowers.drop(grab, done, (args) => this.commit(args)); return; }
      if (grab.kind === 'towerTurn') {
        await GL.plateTowers.rotate(grab.tower, done && !grab.cancelled ? degrees(grab.angle || 0) : 0, (args) => this.commit(args));
        this.refresh();
        return;
      }
      if (grab.kind === 'shape') { GL.shaper.drop(grab, done); this.stage.frame(); return; }
      if (GL.clearances) GL.clearances.still(done && grab.begun && !grab.cancelled);
      if (!grab.begun || grab.cancelled) { this.stage.frame(); return; }
      if (!done || (grab.kind === 'snap' && !grab.last)) {
        this.revert(grab);
        this.refresh();
        this.stage.frame();
        return;
      }
      const name = { object: 'Move Object', move: 'Gizmo-Move', rotate: 'Gizmo-Rotate', scale: 'Gizmo-Scale', snap: 'Snap to surface' }[grab.kind];
      if (grab.kind === 'rotate' && grab.angle) this.fields.relative[grab.handle.axis] += degrees(grab.angle);
      const kept = this.fields.of;
      const made = await this.place(name, grab.starts.map((start) => start.copy));
      this.stage.scene.moving = null;
      if (!made) this.revert(grab);
      else if (grab.kind === 'rotate') this.fields.of = kept;
      this.refresh();
      this.stage.frame();
    },

    // ---- drawing ----

    // What the handles are made of, once: a ring, a cone, a cube.
    parts() {
      if (this.shapes) return this.shapes;
      const r = this.stage.renderer;
      const ring = [];
      for (let step = 0; step < 72; step += 1) {
        const [a, b] = [(step * Math.PI) / 36, ((step + 1) * Math.PI) / 36];
        ring.push(Math.cos(a), Math.sin(a), 0, Math.cos(b), Math.sin(b), 0);
      }
      const cone = [];
      for (let side = 0; side < 16; side += 1) {
        const [a, b] = [(side * Math.PI) / 8, ((side + 1) * Math.PI) / 8];
        const [ax, ay, bx, by] = [Math.cos(a) * 0.32, Math.sin(a) * 0.32, Math.cos(b) * 0.32, Math.sin(b) * 0.32];
        cone.push(ax, ay, 0, bx, by, 0, 0, 0, 1, 0, 0, 0, bx, by, 0, ax, ay, 0);
      }
      const cube = [];
      for (let axis = 0; axis < 3; axis += 1) {
        for (const side of [-0.5, 0.5]) {
          const [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
          const corner = (a, b) => { const p = [0, 0, 0]; p[axis] = side; p[u] = a; p[v] = b; return p; };
          cube.push(...corner(-0.5, -0.5), ...corner(0.5, -0.5), ...corner(0.5, 0.5), ...corner(-0.5, -0.5), ...corner(0.5, 0.5), ...corner(-0.5, 0.5));
        }
      }
      this.shapes = { ring: r.lines(ring), cone: r.triangles(cone), cube: r.triangles(cube), line: r.lines([0, 0, 0, 0, 0, 1]) };
      return this.shapes;
    },

    // The handles of the tool that is open, over everything else.
    draw(frame) {
      // The plate's own tools stand beside the plate shown.
      if (GL.plateTools) GL.plateTools.place(frame);
      if (window.ColorPattern) window.ColorPattern.draw(frame);
      if (GL.painter && GL.painter.active()) { GL.painter.draw(frame); return; }
      if (GL.meshTools && GL.meshTools.active()) GL.meshTools.draw(frame);
      if (GL.measurer && GL.measurer.active()) { if (this.editing()) GL.measurer.draw(frame); return; }
      if (GL.shaper && GL.shaper.active()) { if (this.editing()) GL.shaper.draw(frame); return; }
      if (GL.sculptor && GL.sculptor.active()) { GL.sculptor.draw(frame); return; }
      const chosen = this.editing() ? this.handled() : null;
      if (!chosen) return;
      const r = this.stage.renderer;
      const gl = r.gl;
      if (this.tool === 'flatten') { this.drawFaces(frame, chosen); return; }
      if (this.tool === 'cut') { if (GL.cutter) GL.cutter.draw(frame); return; }
      if (this.tool === 'boolean') { if (GL.mesher) GL.mesher.draw(frame); return; }
      if (this.tool === 'ears') { if (GL.ears.active()) GL.ears.draw(frame); return; }
      if (this.tool === 'fit') { if (GL.splitFit.active()) GL.splitFit.draw(frame); return; }
      if (this.tool === 'move') GL.snap.draw(frame, chosen);
      const parts = this.parts();
      const matrix = M.multiply(frame.projection, frame.view);
      const mm = this.scale();
      const colour = (handle, plain) => (handle.id === this.hot || (this.held && this.held.handle === handle) || (this.held && this.held.handle && this.held.handle.id === handle.id) ? HOT : plain);
      gl.disable(gl.DEPTH_TEST);
      r.blend(true);
      for (const handle of this.handles(chosen)) {
        if (handle.kind === 'move') {
          const tint = colour(handle, GL.colours().axes[handle.axis]);
          const length = ARROW * mm;
          r.drawLines(parts.line, M.chain(matrix, M.translation(...handle.from), TURN[handle.axis], M.scaling(1, 1, length - TIP * mm)), tint, 3);
          r.drawFlat(parts.cone, M.chain(matrix, M.translation(...M.along(handle.from, UNIT[handle.axis], length - TIP * mm)), TURN[handle.axis], M.scaling(TIP * mm, TIP * mm, TIP * mm)), tint);
        } else if (handle.kind === 'rotate') {
          const hot = colour(handle, null);
          // The ring of another axis makes way while one is turned.
          if (this.held && this.held.kind === 'rotate' && !hot) continue;
          r.drawLines(parts.ring, M.chain(matrix, M.translation(...handle.centre), TURN[handle.axis], M.scaling(handle.radius, handle.radius, handle.radius)), hot || GL.colours().axes[handle.axis], hot ? 3 : 2);
        } else {
          const size = KNOB * mm;
          r.drawFlat(parts.cube, M.chain(matrix, M.translation(...handle.at), M.scaling(size, size, size)), colour(handle, handle.axis === null ? PLAIN : GL.colours().axes[handle.axis]));
        }
      }
      r.blend(false);
      gl.enable(gl.DEPTH_TEST);
    },

    // ---- Lay on face ----

    // The faces of the copy selected, asked for once for each place and
    // shape it has (`scene_faces`), and made ready to draw.
    async wantFaces(copy) {
      const data = this.data();
      if (!data) return;
      const key = `${data.project}|${copy.id}|${data.objects[copy.object].mesh}|${copy.matrix.join(',')}`;
      if (this.faces && this.faces.key === key) return;
      this.dropFaces();
      const held = { key, list: null, meshes: [] };
      this.faces = held;
      try {
        const answer = await this.host.call('scene_faces', { project: data.project, copy: copy.id });
        if (this.faces !== held) return;
        const r = this.stage.renderer;
        held.list = answer.faces;
        // Each outline is convex, so a fan of triangles fills it.
        held.meshes = answer.faces.map((face) => {
          const fan = [];
          for (let at = 1; at + 1 < face.drawn.length; at += 1) fan.push(...face.drawn[0], ...face.drawn[at], ...face.drawn[at + 1]);
          return r.triangles(fan);
        });
      } catch (error) {
        if (this.faces !== held) return;
        held.list = [];
        this.host.say(error.message, true);
      }
      this.showFields();
      this.stage.frame();
    },

    dropFaces() {
      if (this.faces) for (const mesh of this.faces.meshes) this.stage.renderer.drop(mesh);
      this.faces = null;
    },

    // The face under a pixel, as a handle; null where there is none.
    faceAt(x, y, chosen) {
      const faces = this.faces;
      if (!faces || !faces.meshes.length) return null;
      const r = this.stage.renderer;
      const frame = this.stage.matrices();
      const matrix = chosen.copies[0].matrix;
      // Drawn alone and over everything, as the reference's gizmo picks its
      // faces in front of the object (`set_raycaster_gizmos_on_top`).
      const hit = r.pick(x, y, frame.projection, (projection) => {
        const m = M.multiply(M.multiply(projection, frame.view), matrix);
        faces.meshes.forEach((mesh, at) => r.drawFlat(mesh, m, GL.Renderer.pickColour(at + 1)));
      });
      if (!hit || hit > faces.list.length) return null;
      return { kind: 'face', id: `face-${hit - 1}`, face: faces.list[hit - 1] };
    },

    drawFaces(frame, chosen) {
      if (GL.faceUnder.active()) { GL.faceUnder.draw(frame, chosen); return; }
      const faces = this.faces;
      if (!faces || !faces.meshes.length) return;
      const r = this.stage.renderer;
      const gl = r.gl;
      const m = M.multiply(M.multiply(frame.projection, frame.view), chosen.copies[0].matrix);
      // Over the object, each face hiding those behind it.
      gl.clear(gl.DEPTH_BUFFER_BIT);
      r.blend(true);
      faces.meshes.forEach((mesh, at) => r.drawFlat(mesh, m, this.hot === `face-${at}` ? FACE_HOT : FACE));
      r.blend(false);
    },

    layOn(copy, face) {
      this.hot = null;
      this.commit({ op: 'lay_on_face', copy: copy.id, normal: face.normal });
    },

    // ---- the number fields ----

    // What the fields say of what is selected.
    measured(chosen) {
      const one = chosen.copies.length === 1 ? chosen.copies[0] : null;
      const local = one ? this.localBox(one) : null;
      const world = [0, 1, 2].map((axis) => chosen.box[1][axis] - chosen.box[0][axis]);
      // "Bottom-referenced Z position": the lowest point; else the middle
      // (GizmoObjectManipulation.cpp `bottom_ref_z`).
      const low = chosen.box[0][2];
      const height = typeof Prefs !== 'undefined' && Prefs.flag('bottom_referenced_z') ? low : (low + chosen.box[1][2]) / 2;
      const out = { one, local, position: [chosen.centre[0], chosen.centre[1], height], world, scale: [100, 100, 100], size: world, angles: null, turned: false };
      if (one) {
        // A part's scale and turn are its own, within its object, as the
        // reference gives a volume's (GizmoObjectManipulation.cpp
        // `update_settings_value`); its size is as it is printed.
        const { sizes, rows } = turnOf(one.P || one.matrix);
        out.scale = sizes.map((size) => size * 100);
        out.angles = anglesOf(rows).map(degrees);
        out.turned = out.angles.some((angle) => Math.abs(angle) > 1e-4);
        const printed = turnOf(one.matrix).sizes;
        if (local && this.fields.frame === 'object') out.size = [0, 1, 2].map((axis) => (local[1][axis] - local[0][axis]) * printed[axis]);
      }
      return out;
    },

    // The number fields of the tool that is open
    // (GizmoObjectManipulation.cpp `do_render_move_window`,
    // `do_render_rotate_window`, `do_render_scale_input_window`). `live`:
    // only the numbers are set, for a drag that is going on.
    showFields(live = false) {
      // A painting tool has its own panel (paint.js), and so has "Cut"
      // (cut.js).
      const chosen = this.tool && !TOOLS[this.tool].paint && !TOOLS[this.tool].cut && !TOOLS[this.tool].fit && !TOOLS[this.tool].boolean && !TOOLS[this.tool].text && !TOOLS[this.tool].svg && !TOOLS[this.tool].measure && !TOOLS[this.tool].shape && !TOOLS[this.tool].ears && this.editing() ? this.chosen() : null;
      const turning = !chosen && this.tool === 'rotate' && this.editing() ? this.towerToTurn() : null;
      this.panel.hidden = !chosen && !turning;
      if (turning) { this.towerFields(turning.tower); return; }
      if (!chosen) return;
      const { el } = this.host;
      const of = `${this.tool}|${[...this.stage.selection()].join(',')}|${[...this.stage.parts()].join(',')}|${this.fields.frame}`;
      if (this.fields.of !== of) {
        this.fields.of = of;
        this.fields.relative = [0, 0, 0];
        live = false;
      }
      if (this.tool === 'flatten') {
        this.panel.replaceChildren(GL.panels.head(t('Lay on face')), ...GL.faceUnder.rows());
        return;
      }
      const m = this.measured(chosen);
      // Lengths in mm or, with Preferences' "Units" Imperial, in inches
      // (GizmoObjectManipulation.cpp `m_imperial_units`, `in_to_mm`).
      const length = (unit) => unit === 'mm' && typeof Prefs !== 'undefined';
      const row = (label, values, { unit, key, tips = [], digits = 2, min = null }) => {
        const inches = length(unit);
        const shownUnit = inches ? Prefs.lengthUnit() : unit;
        const cells = values.map((value, axis) => {
          const input = el('input', { type: 'number', step: 'any', value: String(round(inches ? Prefs.fromMm(value) : value, digits)), disabled: this.busy, title: tips[axis] || '' });
          input.dataset.field = `${key}-${axis}`;
          input.setAttribute('aria-label', `${label} ${'XYZ'[axis]}`);
          if (min !== null) input.min = String(min);
          input.addEventListener('change', () => this.typed(key, axis, inches ? Prefs.toMm(Number(input.value)) : Number(input.value)));
          return el('span', { className: 'unit' }, input, shownUnit ? ` ${shownUnit}` : '');
        });
        return [el('span', { className: 'edit-label', textContent: label }), ...cells];
      };
      if (live) {
        // Only the numbers, so that a field keeps the keys while it is typed in.
        const set = (key, values, digits = 2) => values.forEach((value, axis) => {
          const input = this.panel.querySelector(`[data-field="${key}-${axis}"]`);
          if (input && document.activeElement !== input) input.value = String(round(value, digits));
        });
        const shownLength = (values) => (length('mm') ? values.map(Prefs.fromMm) : values);
        set('position', shownLength(m.position));
        set('scale', m.scale);
        set('size', shownLength(m.size));
        if (m.angles) set('absolute', m.angles);
        if (this.held && this.held.kind === 'rotate') set('relative', this.fields.relative.map((value, axis) => value + (axis === this.held.handle.axis ? degrees(this.held.angle || 0) : 0)));
        return;
      }
      const head = [el('span'), ...['X', 'Y', 'Z'].map((axis) => el('b', { className: `gl-${axis.toLowerCase()}`, textContent: axis }))];
      const frame = () => {
        const pick = el('select', { title: t('Coordinate system used for transform actions.') });
        pick.setAttribute('aria-label', t('Coordinate system used for transform actions.'));
        pick.append(new Option(t('World'), 'world'), new Option(t('Object'), 'object'));
        pick.value = this.fields.frame;
        pick.disabled = !m.one;
        pick.addEventListener('change', () => { this.fields.frame = pick.value; this.fields.of = ''; this.showFields(); });
        return pick;
      };
      const reset = (tip, act, enabled) => {
        const node = el('button', { type: 'button', className: 'icon tool', title: tip, disabled: !enabled || this.busy, textContent: '↺' });
        node.setAttribute('aria-label', tip);
        node.addEventListener('click', act);
        return node;
      };
      const grid = el('div', { className: 'edit-grid' });
      let foot = [];
      if (this.tool === 'move') {
        const object = this.fields.frame === 'object' && m.one;
        // "Drop" and "Auto-Drop" (GizmoObjectManipulation.cpp
        // `do_render_move_window`), the switch for whole objects alone.
        const whole = !this.partMode();
        const drops = whole && this.autoDrop(chosen);
        const auto = el('input', { type: 'checkbox', checked: drops, disabled: this.busy });
        auto.addEventListener('change', () => this.setAutoDrop(chosen, auto.checked));
        grid.append(frame(), ...head.slice(1), el('span'),
          // In the object's own coordinates the fields are how far to go
          // along its own axes.
          ...row(t('Position'), object ? [0, 0, 0] : m.position, { unit: 'mm', key: object ? 'along' : 'position', tips: [null, null, drops ? DROP_WORDS.typed : null] }), el('span'));
        const drop = el('button', { type: 'button', className: 'small', textContent: t('Drop'), title: DROP_WORDS.drop, disabled: this.busy || !this.canDrop(chosen) });
        drop.addEventListener('click', () => this.dropDown(chosen));
        foot = [el('div', { className: 'edit-drop' }, drop, ...(whole ? [el('label', { className: 'edit-check', title: DROP_WORDS.auto }, auto, ` ${t('Auto-Drop')}`)] : [])), ...this.focusRow(), GL.align.rows(this, chosen), ...GL.snap.rows(chosen)];
      } else if (this.tool === 'rotate') {
        grid.append(el('span', { className: 'edit-label', textContent: t('World'), title: t('Coordinate system used for transform actions.') }), ...head.slice(1), el('span'),
          ...row(t('Relative'), this.fields.relative, { unit: '°', key: 'relative' }),
          reset(t('Reset current rotation to the value when open the rotation tool.'), () => this.typed('relative-reset'), this.fields.relative.some((angle) => Math.abs(angle) > 1e-9)));
        if (m.angles) {
          grid.append(...row(t('Absolute'), m.angles, { unit: '°', key: 'absolute' }),
            reset(t('Reset current rotation to real zeros.'), () => this.typed('absolute-reset'), m.turned));
        }
      } else {
        // In the world's coordinates an object that is turned is sized
        // as a whole, as the reference has it.
        const whole = !m.one || (this.fields.frame === 'world' && m.turned);
        const uniform = el('input', { type: 'checkbox', checked: this.fields.uniform || whole, disabled: whole });
        uniform.addEventListener('change', () => { this.fields.uniform = uniform.checked; });
        grid.append(frame(), ...head.slice(1), el('span'),
          ...row(t('Scale'), m.scale, { unit: '%', key: 'scale', min: 0.01 }),
          reset(t('Reset'), () => this.typed('scale-reset'), m.one && m.scale.some((value) => Math.abs(value - 100) > 1e-6)),
          ...row(t('Size'), m.size, { unit: 'mm', key: 'size', min: 0.001 }), el('span'));
        // The keys of a drag (`show_scale_tooltip_information`).
        const keys = [[t('Shift+'), t('Fixed step drag')], [t('Ctrl+'), t('Single sided scaling')]];
        foot = [el('label', { className: 'edit-check' }, uniform, ` ${t('uniform scale')}`),
          ...keys.map(([key, what]) => el('p', { className: 'edit-hint', textContent: `${key}${t('Left mouse button')}: ${what}` }))];
      }
      // GizmoObjectManipulation.cpp `update_settings_value`: one part is a
      // volume, several a group.
      const title = !this.partMode() ? t('Object Operations') : chosen.copies.length === 1 ? t('Volume Operations') : t('Group Operations');
      this.panel.replaceChildren(GL.panels.head(title), grid, ...foot);
    },

    // How far the prime towers are turned.
    towerFields(tower) {
      const { el } = this.host;
      const by = this.held && this.held.kind === 'towerTurn' ? degrees(this.held.angle || 0) : 0;
      const whole = (tower.turned + by) % 360;
      const angle = whole > 180 ? whole - 360 : whole <= -180 ? whole + 360 : whole;
      const input = el('input', { type: 'number', step: 'any', value: String(round(angle, 2)), disabled: this.busy });
      input.setAttribute('aria-label', t('Wipe tower rotation angle'));
      const turn = (to) => GL.plateTowers.rotate(tower, to - tower.turned, (args) => this.commit(args));
      input.addEventListener('change', () => { if (Number.isFinite(input.valueAsNumber)) turn(input.valueAsNumber); });
      const back = el('button', { type: 'button', textContent: t('Reset'), disabled: this.busy || !tower.turned });
      back.addEventListener('click', () => turn(0));
      this.fields.of = null;
      this.panel.replaceChildren(GL.panels.head(t('Prime Tower')),
        el('div', { className: 'arrange-row' }, el('span', { className: 'edit-label', textContent: t('Rotate') }),
          el('span', { className: 'unit' }, input, ' °'), back));
    },

    // A number typed into a field, or one of the reset buttons.
    typed(key, axis, value) {
      const chosen = this.chosen();
      if (!chosen || this.busy) return;
      const m = this.measured(chosen);
      const all = (matrixOf) => chosen.copies.map((copy) => ({ ...copy, matrix: matrixOf(copy) }));
      const spin = (rows) => about(chosen.pivot, linear(rows));
      const keep = () => { const of = this.fields.of; return () => { this.fields.of = of; this.showFields(); }; };
      if (key === 'position' || key === 'along') {
        if (!Number.isFinite(value)) { this.showFields(); return; }
        // Along the world's axis to where the number says, or that far
        // along the object's own.
        const by = key === 'position' ? M.scale(UNIT[axis], value - m.position[axis]) : M.scale(M.normalize(col(m.one.matrix, axis)), value);
        const shift = M.translation(...by);
        this.place('Set Position', all((copy) => M.multiply(shift, copy.matrix)));
      } else if (key === 'relative' || key === 'relative-reset') {
        const was = this.fields.relative.slice();
        const back = keep();
        let turn;
        if (key === 'relative') {
          if (!Number.isFinite(value)) { this.showFields(); return; }
          turn = spin(M.rows.about(UNIT[axis], radians(value - was[axis])));
          this.fields.relative[axis] = value;
        } else {
          // Back to how it was when the tool was opened: the turns taken
          // back, the last first.
          turn = spin([2, 1, 0].reduce((rows, a) => M.rows.multiply(rows, M.rows.about(UNIT[a], radians(-was[a]))), M.rows.identity()));
          this.fields.relative = [0, 0, 0];
        }
        const kept = this.fields.relative.slice();
        this.place('Set Orientation', all((copy) => M.multiply(turn, copy.matrix))).then((made) => {
          this.fields.relative = made ? kept : was;
          back();
        });
      } else if (key === 'absolute' || key === 'absolute-reset') {
        if (!m.one || (key === 'absolute' && !Number.isFinite(value))) { this.showFields(); return; }
        const angles = key === 'absolute' ? m.angles.map((angle, a) => radians(a === axis ? value : angle)) : [0, 0, 0];
        const rows = turnFrom(angles);
        // A part's own turn is set within its object.
        const own = m.one.P || m.one.matrix;
        const { sizes, flip } = turnOf(own);
        const next = own.slice();
        for (let c = 0; c < 3; c += 1) for (let r = 0; r < 3; r += 1) next[4 * c + r] = rows[r][c] * sizes[c] * (c === 0 && flip ? -1 : 1);
        // About the middle of what is selected, which stays where it is.
        const local = m.local || [[0, 0, 0], [0, 0, 0]];
        const [was, now] = [M.point(own, M.centre(local)), M.point(next, M.centre(local))];
        for (let r = 0; r < 3; r += 1) next[12 + r] += was[r] - now[r];
        const matrix = m.one.C ? M.multiply(m.one.C, next) : next;
        this.place('Set Orientation', [{ ...m.one, matrix }]);
      } else if (key === 'scale' || key === 'size' || key === 'scale-reset') {
        let by;
        if (key === 'scale-reset') {
          by = m.scale.map((scale) => 100 / scale);
        } else {
          if (!(value > 0)) { this.showFields(); return; }
          const ratio = value / (key === 'scale' ? m.scale[axis] : m.size[axis]);
          const whole = this.fields.uniform || !m.one || (this.fields.frame === 'world' && m.turned);
          by = whole ? [ratio, ratio, ratio] : UNIT[axis].map((on) => (on ? ratio : 1));
        }
        if (m.one && m.local) {
          this.place('Set Scale', [{ ...m.one, matrix: this.sized(m.one.matrix, m.local, by) }]);
        } else {
          const grow = about(chosen.centre, M.scaling(by[0], by[0], by[0]));
          this.place('Set Scale', all((copy) => M.multiply(grow, copy.matrix)));
        }
      }
    },
  };

  GL.editor = edit;
})(window.EdgeGL);
