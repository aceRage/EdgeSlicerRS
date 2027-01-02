// What an agent's tools do with the views: the tab, the camera and the
// layers (`view_set`), the pointer and the keys in the 3D view (`canvas_*`),
// the settings pages, and a picture of the page as it stands.
(() => {
  /* global $, state, stage3d, selectTab, settingsMode, Prefs, objectsMode, here */
  'use strict';

  const agent = window.EdgeAgent;
  const { can, refuse, opened } = agent;
  const pause = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });

  // ---- what the page still waits for ----

  let waiting = 0;
  document.addEventListener('scripts-loaded', () => {
    for (const name of ['sendRaw', 'sendBytes']) {
      const own = window[name];
      window[name] = async (...args) => {
        waiting += 1;
        try { return await own(...args); } finally { waiting -= 1; }
      };
    }
    // The 3D view was given it before.
    if (stage3d.host) stage3d.host.bytes = window.sendBytes;
  });
  // Whether what was set off has ended: nothing asked of the session for a
  // moment.
  async function settled(within = 20000) {
    const until = performance.now() + within;
    let quiet = 0;
    while (quiet < 4) {
      if (performance.now() > until) return false;
      await pause(40);
      quiet = waiting ? 0 : quiet + 1;
    }
    return true;
  }
  const ownState = can.state;
  can.state = () => ({ ...ownState(), busy: waiting > 0, view: agent.loaded() && state.started ? viewNow() : null });
  can.settled = () => settled();
  // What a control set off has reached the session, or has asked something,
  // by the time the tool answers; what goes on for longer is not waited for.
  for (const name of ['click', 'set', 'key', 'answer', 'choose']) {
    const act = can[name];
    can[name] = async (args) => {
      const done = await act(args);
      const asked = can.dialogs().length;
      const until = performance.now() + 1500;
      let quiet = 0;
      while (quiet < 2 && performance.now() < until) {
        await pause(30);
        if (can.dialogs().length > asked) break;
        quiet = waiting ? 0 : quiet + 1;
      }
      return done;
    };
  }

  // ---- the view ----

  const GL = window.EdgeGL || (window.EdgeGL = {});
  const TYPES = {
    feature_type: 'Line Type', color_print: 'Filament', speed: 'Speed', actual_speed: 'Actual Speed', acceleration: 'Acceleration', jerk: 'Jerk', height: 'Layer Height', width: 'Line Width',
    volumetric_flow_rate: 'Flow', actual_volumetric_flow_rate: 'Actual Flow', layer_time_linear: 'Layer Time', layer_time_logarithmic: 'Layer Time (log)', fan_speed: 'Fan Speed', temperature: 'Temperature', pressure_advance: 'Pressure Advance',
  };
  const TOOLS = { lay_on_face: 'flatten', mesh_boolean: 'boolean', brim_ears: 'ears', assembly: 'assemble', edit: 'shape', split_to_fit: 'fit' };
  const round = (number, digits = 4) => (typeof number === 'number' ? Number(number.toFixed(digits)) : number);
  const drawn = () => stage3d.active && ['prepare', 'preview'].includes(state.tab);
  const mode = () => (settingsMode.develop ? 'develop' : settingsMode.advanced ? 'advanced' : 'simple');

  function viewNow() {
    const view = { tab: state.tab, user_mode: mode() };
    if (state.project && state.project.preview_only) view.gcode_viewer = true;
    if (!drawn()) return view;
    const { camera } = stage3d;
    view.camera = { type: camera.perspective ? 'perspective' : 'ortho', zoom: round(camera.zoom), forward: camera.forward.map((part) => round(part)) };
    if (state.tab === 'prepare') { view.gizmo = GL.edit && GL.edit.tool ? named(GL.edit.tool) : 'none'; return view; }
    const slider = stage3d.layerSlider;
    if (stage3d.path() && slider.count) {
      view.layers = [slider.low + 1, slider.high + 1, slider.count];
      view.z = [slider.low, slider.high].map((layer) => Number.parseFloat(slider.label(layer)[1]));
    }
    const type = here().viewType;
    view.view_type = (Object.entries(TYPES).find(([, name]) => name === type) || [type])[0];
    return view;
  }
  const named = (tool) => (Object.entries(TOOLS).find(([, own]) => own === tool) || [tool])[0];

  Object.assign(can, {
    async view(args) {
      const { camera } = stage3d;
      if (args.user_mode) {
        const box = $('process-advanced');
        const advanced = args.user_mode !== 'simple';
        if (box.checked !== advanced) { box.checked = advanced; box.dispatchEvent(new Event('change')); }
        const develop = args.user_mode === 'develop';
        if (Prefs.flag('developer_mode') !== develop) await Prefs.set('developer_mode', develop);
      }
      const layered = ['layer', 'layer_range', 'layer_z', 'layer_z_range', 'view_type'].some((key) => args[key] !== undefined);
      const tab = args.tab || (layered ? 'preview' : args.gizmo ? 'prepare' : null);
      if (tab && tab !== state.tab) await selectTab(tab);
      const looks = args.camera || args.fit || args.zoom !== undefined || args.gizmo;
      if (looks && !drawn()) throw refuse('not_shown', 'The 3D view is not on screen: pass tab');
      if (layered) {
        const until = performance.now() + 20000;
        while (!stage3d.path() || !stage3d.layerSlider.count) {
          if (performance.now() > until) throw refuse('not_shown', 'The Preview has not drawn the plate');
          await pause(40);
        }
        layers(args);
      }
      if (args.gizmo) {
        const tool = args.gizmo === 'none' ? null : TOOLS[args.gizmo] || args.gizmo;
        let usable = true;
        try { usable = !tool || GL.edit.usable(tool); } catch { throw refuse('unsupported', `${args.gizmo} is no tool of the 3D view here: object_menu lists what an object's menu has`); }
        if (!usable) throw refuse('not_offered', `${args.gizmo} does not open on what is selected: object_select first`);
        GL.edit.setTool(tool);
        if ((GL.edit.tool || null) !== tool) throw refuse('not_offered', `${args.gizmo} did not open`);
      }
      if (args.camera) stage3d.view(args.camera);
      if (args.zoom !== undefined && !args.camera && !args.fit && state.tab === 'prepare' && stage3d.selection().size) frame('selection');
      if (args.fit) frame(args.fit);
      if (args.zoom !== undefined) {
        stage3d.sized();
        const [wide, high] = camera.viewport;
        const before = camera.zoom;
        // A step of the wheel zooms by a tenth: the steps this factor takes.
        const [x, y] = args.zoom_at ? [args.zoom_at[0] * wide, args.zoom_at[1] * high] : [wide / 2, high / 2];
        const at = camera.atTarget(x, y);
        camera.zoom = before * args.zoom;
        if (args.zoom_at) camera.target = GL.math.add(camera.target, GL.math.sub(at, camera.atTarget(x, y)));
      }
      stage3d.draw();
      await settled();
      return viewNow();
    },
    canvas: ({ at }) => canvasNow(at),
    canvasClick: pointerClick,
    canvasDrag: pointerDrag,
    canvasKey: keyPress,
    pages,
    page: pickPage,
    picture,
  });

  function frame(what) {
    const { camera, scene } = stage3d;
    stage3d.sized();
    const chosen = stage3d.selection();
    let box = null;
    let margin = 1.25;
    if (what === 'selection') {
      if (state.tab !== 'prepare') throw refuse('not_shown', 'The selection is framed on Prepare only');
      box = scene.boxOf((placing) => chosen.has(placing.id));
      if (!box) throw refuse('no_selection', 'Nothing is selected: object_select first');
    } else if (what === 'objects') box = scene.boxOf(() => true);
    else { box = stage3d.plateBox(); if (what === 'bed') margin = 2; }
    if (!box) throw refuse('nothing_there', `There is nothing to frame: ${what}`);
    camera.zoomToBox(box, margin);
  }

  function layers(args) {
    const slider = stage3d.layerSlider;
    const { count } = slider;
    const inside = (layer) => {
      if (layer < 1 || layer > count) throw refuse('no_such_layer', `There is no layer ${layer}: the plate has ${count}`, { layers: count });
      return layer - 1;
    };
    const top = (layer) => Number.parseFloat(slider.label(layer)[1]);
    const reaching = (z) => {
      for (let layer = 0; layer < count; layer += 1) if (top(layer) >= z - 1e-4) return layer;
      throw refuse('no_such_layer', `The print ends at ${top(count - 1)} mm`, { layers: count, top: top(count - 1) });
    };
    const show = (low, high) => {
      if (low > high) throw refuse('invalid_argument', 'The first layer comes after the last');
      if (slider.one && low !== high) slider.setOne(false, false);
      slider.set(count, slider.one ? high : low, high, slider.label, slider.hint);
      slider.onChange(slider.low, slider.high, slider.selected);
    };
    if (args.view_type) {
      const select = $('view-type');
      const wanted = TYPES[args.view_type];
      if (![...select.options].some((option) => option.value === wanted)) {
        throw refuse('not_offered', `This plate has no ${args.view_type} to colour by`, { offered: [...select.options].map((option) => (Object.entries(TYPES).find(([, name]) => name === option.value) || [option.value])[0]) });
      }
      if (select.value !== wanted) { select.value = wanted; select.dispatchEvent(new Event('change', { bubbles: true })); }
    }
    if (args.layer !== undefined) { const high = inside(args.layer); show(Math.min(slider.low, high), high); }
    if (args.layer_range) show(inside(args.layer_range[0]), inside(args.layer_range[1]));
    if (args.layer_z !== undefined) { const high = reaching(args.layer_z); show(Math.min(slider.low, high), high); }
    if (args.layer_z_range) show(reaching(args.layer_z_range[0]), reaching(args.layer_z_range[1]));
  }

  // ---- places in the 3D view ----

  const DIRECTIONS = { top: [0, 0, 1], bottom: [0, 0, -1], front: [0, -1, 0], rear: [0, 1, 0], left: [-1, 0, 0], right: [1, 0, 0] };
  const solids = new Map();
  // An object's triangles on this side of the graphics card, to find a
  // point of its surface.
  async function solid(index) {
    const { data } = stage3d.scene;
    const key = `${data.key}:${data.objects[index].mesh}`;
    if (!solids.has(key)) {
      const bytes = await stage3d.bytes('scene_mesh', { project: data.project, mesh: data.objects[index].mesh });
      const view = new DataView(bytes);
      const [count, triangles] = [view.getUint32(8, true), view.getUint32(12, true)];
      if (solids.size > 20) solids.clear();
      solids.set(key, { points: new Float32Array(bytes, 24, count * 3), corners: new Uint32Array(bytes, 24 + count * 12, triangles * 3) });
    }
    return solids.get(key);
  }
  const corner = (mesh, matrix, at) => GL.math.point(matrix, [0, 1, 2].map((axis) => mesh.points[mesh.corners[at] * 3 + axis]));

  // The first (or, with `last`, the farthest) triangle a ray meets of one
  // placed copy: how far, and its outward normal.
  function cast(mesh, matrix, range, origin, direction, last = false) {
    const M = GL.math;
    // A mirrored copy's triangles run the other way round.
    const outward = Math.sign(M.determinant3(matrix)) || 1;
    let best = null;
    const [from, count] = range || [0, mesh.corners.length / 3];
    for (let t = from; t < from + count; t += 1) {
      const [a, b, c] = [0, 1, 2].map((at) => corner(mesh, matrix, t * 3 + at));
      const [ab, ac] = [M.sub(b, a), M.sub(c, a)];
      const p = M.cross(direction, ac);
      const det = M.dot(ab, p);
      if (Math.abs(det) < 1e-12) continue;
      const s = M.sub(origin, a);
      const u = M.dot(s, p) / det;
      if (u < -1e-9 || u > 1 + 1e-9) continue;
      const q = M.cross(s, ab);
      const v = M.dot(direction, q) / det;
      if (v < -1e-9 || u + v > 1 + 1e-9) continue;
      const far = M.dot(ac, q) / det;
      if (far < 1e-6 || (best && (last ? far <= best.far : far >= best.far))) continue;
      best = { far, normal: M.normalize(M.cross(ab, ac)).map((part) => part * outward), triangle: t };
    }
    return best;
  }

  function nearest(mesh, matrix, range, point) {
    const M = GL.math;
    // A mirrored copy's triangles run the other way round.
    const outward = Math.sign(M.determinant3(matrix)) || 1;
    let best = null;
    const [from, count] = range || [0, mesh.corners.length / 3];
    const onEdge = (a, b) => {
      const ab = M.sub(b, a);
      const along = Math.max(0, Math.min(1, M.dot(M.sub(point, a), ab) / (M.dot(ab, ab) || 1)));
      return M.along(a, ab, along);
    };
    for (let t = from; t < from + count; t += 1) {
      const [a, b, c] = [0, 1, 2].map((at) => corner(mesh, matrix, t * 3 + at));
      const normal = M.normalize(M.cross(M.sub(b, a), M.sub(c, a)));
      const flat = M.along(point, normal, -M.dot(M.sub(point, a), normal));
      const inside = [[a, b], [b, c], [c, a]].every(([p, q]) => M.dot(M.cross(M.sub(q, p), M.sub(flat, p)), normal) >= 0);
      for (const place of inside ? [flat] : [onEdge(a, b), onEdge(b, c), onEdge(c, a)]) {
        const far = M.length(M.sub(point, place));
        if (!best || far < best.far) best = { far, point: place, normal: normal.map((part) => part * outward) };
      }
    }
    return best;
  }

  // The first surface under a pixel, of every copy there is.
  async function under(x, y) {
    const { data } = stage3d.scene;
    if (!data) return null;
    stage3d.sized();
    const { origin, direction } = stage3d.camera.ray(x, y);
    let best = null;
    for (const placing of data.placings) {
      const hit = cast(await solid(placing.object), placing.matrix, null, origin, direction);
      if (!hit || (best && hit.far >= best.far)) continue;
      const parts = data.objects[placing.object].part_list || [];
      const part = parts.findIndex((one) => one.triangles && hit.triangle >= one.triangles[0] && hit.triangle < one.triangles[0] + one.triangles[1]);
      best = { ...hit, placing, part: Math.max(part, 0), point: GL.math.along(origin, direction, hit.far) };
    }
    return best;
  }
  const instanceOf = (placing) => stage3d.scene.data.placings.filter((one) => one.object === placing.object).indexOf(placing);
  const told = (hit) => ({ kind: 'object', object: hit.placing.object, part: hit.part, instance: instanceOf(hit.placing), position: hit.point.map((part) => round(part, 3)), normal: hit.normal.map((part) => round(part, 3)) });

  function handles() {
    const editor = GL.edit;
    const chosen = editor && editor.tool && editor.chosen ? editor.chosen() : null;
    if (!chosen) return [];
    const at = stage3d.matrices();
    const M = GL.math;
    return editor.handles(chosen).map((handle) => {
      const axis = ['x', 'y', 'z'][handle.axis];
      if (handle.kind === 'move') return { name: axis, place: handle.to, pixel: editor.toView(at, handle.to), handle };
      if (handle.kind === 'rotate') {
        // A point of the ring in the open, clear of the other rings.
        const ring = turned(handle, 40);
        return { name: axis, place: ring, pixel: editor.toView(at, ring), handle };
      }
      const around = (handle.at || [0, 0, 0]).map((part, side) => part - chosen.centre[side]);
      const sign = (side) => (around[side] < 0 ? `-${'xyz'[side]}` : `+${'xyz'[side]}`);
      return { name: handle.axis === null ? `${sign(0)}${sign(1)}` : handle.axis === 2 ? '+z' : sign(handle.axis), place: handle.at, pixel: editor.toView(at, handle.at), handle };
    }).map((one) => ({ ...one, offset: M.sub(one.place, chosen.centre) }));
  }
  function turned(handle, degrees, reach = 1) {
    const unit = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
    const [u, w] = [unit[(handle.axis + 1) % 3], unit[(handle.axis + 2) % 3]];
    const angle = (degrees * Math.PI) / 180;
    return GL.math.along(GL.math.along(handle.centre, u, Math.cos(angle) * handle.radius * reach), w, Math.sin(angle) * handle.radius * reach);
  }

  // The pixel of a place, and for a point of a surface whether it can be
  // seen there.
  async function pixelOf(at, index) {
    const where = index === undefined ? {} : { path_index: index };
    const M = GL.math;
    const view = (point) => {
      const depth = M.dot(M.sub(point, stage3d.camera.position), stage3d.camera.forward);
      if (stage3d.camera.perspective && depth <= 0) throw refuse('outside_view', 'That place is behind the camera', where);
      return GL.edit.toView(stage3d.matrices(), point);
    };
    const inside = (pixel) => {
      const [wide, high] = stage3d.renderer.css;
      if (pixel[0] < 0 || pixel[1] < 0 || pixel[0] >= wide || pixel[1] >= high) throw refuse('outside_view', `The place is outside the 3D view (${wide} x ${high})`, { ...where, pixel: pixel.map((part) => round(part, 1)) });
      return pixel;
    };
    if (at.x !== undefined && at.y !== undefined) return inside([at.x, at.y]);
    if (at.handle !== undefined) {
      const all = handles();
      const found = all.find((one) => one.name === at.handle);
      if (!found) throw refuse('no_such_handle', `The open tool has no handle ${at.handle}`, { ...where, handles: all.map((one) => one.name) });
      if (at.turn !== undefined || at.reach !== undefined) {
        if (found.handle.kind !== 'rotate') throw refuse('invalid_argument', 'turn is for a ring of the rotate tool', where);
        return inside(view(turned(found.handle, 40 + (at.turn || 0), at.reach ?? 1)));
      }
      return inside(view(M.add(found.place, at.offset || [0, 0, 0])));
    }
    if (at.object === undefined) {
      if (!at.position) throw refuse('invalid_argument', 'A place is {x, y}, {handle}, {object, position}, {object, direction} or {position}', where);
      return inside(view(at.position));
    }
    const { data } = stage3d.scene;
    const placing = data && data.placings.filter((one) => one.object === at.object)[at.instance || 0];
    if (!placing) throw refuse('no_such_object', `There is no object ${at.object} with that copy`, { ...where, objects: data ? data.objects.length : 0 });
    const part = at.part === undefined ? null : (data.objects[at.object].part_list || [])[at.part];
    if (at.part !== undefined && !part) throw refuse('no_such_part', `Object ${at.object} has no part ${at.part}`, where);
    const mesh = await solid(at.object);
    const range = part ? part.triangles : null;
    let found;
    if (at.position) {
      const wanted = at.space === 'object' ? M.point(placing.matrix, at.position) : at.position;
      found = nearest(mesh, placing.matrix, range, wanted);
      if (!found || found.far > 1) throw refuse('not_on_surface', 'The object has no surface within 1 mm of that point', { ...where, nearest: found && found.point.map((part) => round(part, 3)) });
    } else {
      const toward = Array.isArray(at.direction) ? M.normalize(at.direction) : DIRECTIONS[at.direction];
      if (!toward || !M.length(toward)) throw refuse('invalid_argument', 'direction is top, bottom, front, rear, left, right or [x, y, z]', where);
      const middle = M.centre(placing.box);
      const hit = cast(mesh, placing.matrix, range, middle, toward, true);
      if (!hit) throw refuse('not_on_surface', 'The object has no surface that way from its middle', where);
      found = { point: M.along(middle, toward, hit.far) };
    }
    const pixel = inside(view(found.point));
    const first = await under(...pixel);
    if (first && M.length(M.sub(first.point, found.point)) > 0.05 && M.dot(M.sub(found.point, first.point), stage3d.camera.forward) > 0.05) throw refuse('hidden', 'Something lies in front of that point from where the camera looks', { ...where, covered_by: told(first) });
    return pixel;
  }

  function shown() {
    if (!drawn()) throw refuse('not_shown', 'The 3D view is not on screen: view_set {"tab": "prepare"} first');
    const dialog = (can.dialogs(), opened.at(-1));
    if (dialog) throw refuse('dialog_open', 'A dialog is open: answer it first', { dialogs: can.dialogs() });
  }
  // What lies over the 3D view at a pixel: its panels are parts of the page.
  function over([x, y]) {
    const box = stage3d.canvas.getBoundingClientRect();
    const node = document.elementFromPoint(box.left + x, box.top + y);
    return node && node !== stage3d.canvas ? node : null;
  }
  async function met(pixel) {
    const panel = over(pixel);
    if (panel) return { kind: 'panel', ref: agent.refOf(panel), name: agent.nameOf(panel).slice(0, 80) || null };
    const editor = GL.edit;
    const chosen = state.tab === 'prepare' && editor && ['move', 'rotate', 'scale'].includes(editor.tool) ? editor.chosen() : null;
    const handle = chosen ? editor.handleAt(pixel[0], pixel[1], chosen) : null;
    if (handle) return { kind: 'handle', handle: (handles().find((one) => one.handle.id === handle.id) || {}).name || handle.id };
    const hit = state.tab === 'prepare' ? await under(...pixel) : null;
    if (hit) return told(hit);
    const plate = stage3d.scene.data ? stage3d.scene.pick(stage3d.camera, stage3d.matrices(), pixel[0], pixel[1], { plates: true }) : null;
    if (plate && plate.plate) return { kind: 'plate', plate: stage3d.scene.plates.indexOf(plate.plate) };
    return { kind: 'nothing' };
  }

  const held = { shift: false, ctrl: false, alt: false };
  async function canvasNow(at) {
    if (!drawn()) throw refuse('not_shown', 'The 3D view is not on screen: view_set {"tab": "prepare"} first');
    stage3d.draw();
    const [wide, high] = stage3d.renderer.css;
    const reply = {
      ...viewNow(),
      width: wide,
      height: high,
      handles: state.tab === 'prepare' ? handles().map((one) => ({ name: one.name, pixel: one.pixel.map((part) => round(part, 1)), reachable: one.pixel[0] >= 0 && one.pixel[1] >= 0 && one.pixel[0] < wide && one.pixel[1] < high && !over(one.pixel) })) : [],
      selection: selection(),
      held: Object.keys(held).filter((key) => held[key]),
    };
    if (at) {
      const pixel = await pixelOf(at);
      reply.at = { pixel: pixel.map((part) => round(part, 1)), ...(await met(pixel)) };
    }
    return reply;
  }
  const selection = () => {
    const { data } = stage3d.scene;
    const chosen = stage3d.selection();
    return data ? data.placings.filter((placing) => chosen.has(placing.id)).map((placing) => ({ object: placing.object, instance: instanceOf(placing) })) : [];
  };

  // ---- the pointer and the keys ----

  function stand() {
    const { data } = stage3d.scene;
    const { camera } = stage3d;
    return {
      placed: new Map(state.tab === 'prepare' && data ? data.placings.map((placing) => [placing.id, { object: placing.object, instance: instanceOf(placing), matrix: [...placing.matrix] }]) : []),
      selection: selection(),
      camera: { zoom: round(camera.zoom), forward: camera.forward.map((part) => round(part)), target: camera.target.map((part) => round(part, 3)) },
      tool: GL.edit && GL.edit.tool ? named(GL.edit.tool) : 'none',
      tab: state.tab,
      sliders: stage3d.path() ? { layers: [stage3d.layerSlider.low + 1, stage3d.layerSlider.high + 1] } : null,
      edit: state.project && state.project.edit ? { ...state.project.edit } : null,
    };
  }
  function changed(before, after) {
    const changes = {};
    const parts = (matrix) => {
      const column = (at) => [matrix[at * 4], matrix[at * 4 + 1], matrix[at * 4 + 2]];
      const scale = [0, 1, 2].map((at) => GL.math.length(column(at)));
      const r = (row, at) => matrix[at * 4 + row] / (scale[at] || 1);
      const degrees = (angle) => round((angle * 180) / Math.PI, 2);
      return {
        offset: [12, 13, 14].map((at) => round(matrix[at], 3)),
        rotation: [Math.atan2(r(2, 1), r(2, 2)), Math.asin(Math.max(-1, Math.min(1, -r(2, 0)))), Math.atan2(r(1, 0), r(0, 0))].map(degrees),
        scale: scale.map((part) => round(part)),
      };
    };
    const moved = [];
    for (const [id, one] of after.placed) {
      const was = before.placed.get(id);
      if (was && one.matrix.some((part, at) => Math.abs(part - was.matrix[at]) > 1e-6)) moved.push({ object: one.object, instance: one.instance, before: parts(was.matrix), after: parts(one.matrix) });
    }
    if (moved.length) changes.moved = moved;
    if (after.placed.size !== before.placed.size) changes.objects = { before: before.placed.size, after: after.placed.size };
    for (const what of ['selection', 'camera', 'tool', 'tab', 'sliders']) {
      if (JSON.stringify(before[what]) !== JSON.stringify(after[what])) changes[what] = { before: before[what], after: after[what] };
    }
    return changes;
  }

  const buttons = { left: 0, middle: 1, right: 2 };
  const downs = { left: 1, middle: 4, right: 2 };
  function pointer(node, name, [x, y], args, more = {}) {
    const box = stage3d.canvas.getBoundingClientRect();
    const init = {
      bubbles: true, cancelable: true, composed: true, view: window, pointerId: 1, pointerType: 'mouse', isPrimary: true, clientX: box.left + x, clientY: box.top + y,
      shiftKey: Boolean(args.shift) || held.shift, ctrlKey: Boolean(args.ctrl) || held.ctrl, altKey: Boolean(args.alt) || held.alt, ...more,
    };
    node.dispatchEvent(new (name === 'wheel' ? WheelEvent : PointerEvent)(name, init));
  }
  // A pointer that no hand holds cannot be captured: the view asks for that
  // on each press.
  async function pressed(work) {
    const { canvas } = stage3d;
    const own = Object.getOwnPropertyDescriptor(canvas, 'setPointerCapture');
    canvas.setPointerCapture = () => {};
    try { return await work(); } finally {
      if (own) Object.defineProperty(canvas, 'setPointerCapture', own); else delete canvas.setPointerCapture;
    }
  }
  async function acted(pixel, work) {
    const landed = pixel ? await met(pixel) : null;
    if (landed && landed.kind === 'panel') throw refuse('under_panel', 'A panel of the page lies over the 3D view there: widget_click clicks it', { covered_by: landed });
    const before = stand();
    await pressed(work);
    await pause(20);
    const done = await settled();
    stage3d.draw();
    const after = stand();
    const reply = { landed_on: landed, changes: changed(before, after), settled: done };
    const [was, now] = [before.edit, after.edit];
    reply.undo = was && now && now.revision !== was.revision && now.undo ? [now.undo] : [];
    const shownMenu = window.EdgeAgent.menuOpen();
    if (shownMenu) reply.menu = shownMenu;
    const dialogs = can.dialogs();
    if (dialogs.length) reply.dialogs = dialogs;
    return reply;
  }

  async function pointerClick(args) {
    shown();
    const { canvas } = stage3d;
    const button = args.button || 'left';
    if (!args.at) {
      if (button !== 'none') throw refuse('invalid_argument', 'at is needed');
      return acted(null, () => pointer(canvas, 'pointerleave', [-1, -1], args));
    }
    const pixel = await pixelOf(args.at);
    if (button === 'wheel' && !args.notches) throw refuse('invalid_argument', 'button wheel needs notches');
    return acted(pixel, async () => {
      pointer(canvas, 'pointermove', pixel, args, { button: -1, buttons: 0 });
      if (button === 'none') return;
      if (button === 'wheel') {
        for (let at = 0; at < Math.abs(args.notches); at += 1) pointer(canvas, 'wheel', pixel, args, { deltaY: args.notches > 0 ? -100 : 100, deltaMode: 0 });
        return;
      }
      pointer(canvas, 'pointerdown', pixel, args, { button: buttons[button], buttons: downs[button] });
      if (args.hold_ms) await pause(args.hold_ms);
      pointer(canvas, 'pointerup', pixel, args, { button: buttons[button], buttons: 0 });
    });
  }

  async function pointerDrag(args) {
    shown();
    const { canvas } = stage3d;
    if (args.path.length < 2) throw refuse('invalid_argument', 'path needs two places or more');
    const path = [];
    for (const [index, at] of args.path.entries()) path.push(await pixelOf(at, index));
    const button = args.button || 'left';
    return acted(path[0], async () => {
      pointer(canvas, 'pointermove', path[0], args, { button: -1, buttons: 0 });
      pointer(canvas, 'pointerdown', path[0], args, { button: buttons[button], buttons: downs[button] });
      for (let at = 1; at < path.length; at += 1) {
        const [from, to] = [path[at - 1], path[at]];
        const steps = Math.max(2, Math.min(40, Math.ceil(Math.hypot(to[0] - from[0], to[1] - from[1]) / 8)));
        for (let step = 1; step <= steps; step += 1) {
          pointer(canvas, 'pointermove', [0, 1].map((side) => from[side] + ((to[side] - from[side]) * step) / steps), args, { button: -1, buttons: downs[button] });
          await pause(4);
        }
      }
      if (args.hold_ms) await pause(args.hold_ms);
      pointer(canvas, 'pointerup', path.at(-1), args, { button: buttons[button], buttons: 0 });
    });
  }

  async function keyPress({ key, repeat = 1, shift = false, ctrl = false, alt = false, action = 'press' }) {
    shown();
    const name = key.toLowerCase();
    if (action !== 'press') {
      if (!(name in held)) throw refuse('invalid_argument', 'down and up are for shift, ctrl and alt');
      held[name] = action === 'down';
      return { held: Object.keys(held).filter((one) => held[one]) };
    }
    if (/^f[0-9]+$/.test(name) || (alt && /^[a-z]$/.test(name)) || (ctrl && ['s', 'r', 'g', 'n', 'o', 'p', 'q', 'w'].includes(name))) throw refuse('refused_shortcut', `${key} is a shortcut of the window, not of the 3D view`);
    return acted(null, async () => {
      const { canvas } = stage3d;
      canvas.focus({ preventScroll: true });
      const pressing = { key, shift: shift || held.shift, ctrl: ctrl || held.ctrl, alt: alt || held.alt };
      for (let at = 0; at < repeat; at += 1) agent.press(canvas, pressing);
      agent.press(canvas, pressing, 'keyup');
    });
  }

  // ---- the pages of the process settings ----

  const tabsOf = () => [...$('process-tabs').querySelectorAll('[role="tab"]')];
  function pages() {
    const objects = objectsMode.on;
    const tabs = tabsOf();
    const of = (tab) => (tab.dataset.page || '');
    const picked = tabs.find((tab) => tab.getAttribute('aria-selected') === 'true');
    const parts = stage3d.active && state.tab === 'prepare' ? stage3d.parts() : new Set();
    const range = GL.objects && GL.objects.range;
    const nothing = objects && !tabs.length;
    const kind = !objects ? 'process' : nothing ? null : range ? 'height_range' : parts.size ? 'part' : 'object';
    return {
      region: objects ? 'objects' : 'global',
      shown: kind,
      page: picked ? of(picked) : null,
      tabs: kind ? [{
        type: kind, shown: true, selected: picked ? of(picked) : null, ...(objects ? { has_target: true } : {}),
        pages: tabs.map((tab, index) => ({ index, title: of(tab), label: [...tab.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent).join('') })),
      }] : [],
    };
  }
  async function pickPage({ region, copy, part, range, page }) {
    if (!['prepare', 'preview'].includes(state.tab) || ((copy !== undefined) && state.tab !== 'prepare')) await selectTab('prepare');
    if (copy !== undefined) {
      GL.objects.range = null;
      if (part !== undefined && part !== null) stage3d.selectParts(copy, [part]); else stage3d.select([copy]);
      if (range) {
        const row = [...document.querySelectorAll('[data-range]')].find((one) => one.dataset.object === String(range.object) && one.dataset.range === String(range.number));
        if (!row) throw refuse('no_such_range', 'The object list has no such height range');
        const press = row.querySelector('button, .name') || row;
        press.click();
      }
    }
    const wanted = region || (copy !== undefined ? 'objects' : null);
    if (wanted && (wanted === 'objects') !== objectsMode.on) $(wanted === 'objects' ? 'process-objects' : 'process-global').click();
    await settled();
    if (page) {
      const all = pages();
      const list = all.tabs[0] ? all.tabs[0].pages : [];
      if (!list.length) throw refuse('not_shown', 'Objects has nothing selected, so there is no page to pick');
      const found = list.find((one) => [one.title, one.label].some((name) => name.toLowerCase() === page.toLowerCase()));
      if (!found) throw refuse('no_such_page', `There is no page ${page}`, { pages: list.map((one) => one.title) });
      tabsOf()[found.index].click();
      await settled();
    }
    return { requested: page ?? null, ...pages() };
  }

  // ---- pictures ----

  // The rules of the page's style sheets that hold now, as text: a picture
  // has no window of its own for a rule to ask about.
  function rulesNow() {
    const text = [];
    const of = (rules) => {
      for (const rule of rules) {
        if (rule instanceof CSSMediaRule) { if (matchMedia(rule.conditionText).matches) of(rule.cssRules); } else text.push(rule.cssText);
      }
    };
    for (const sheet of document.styleSheets) { try { of(sheet.cssRules); } catch { /* not the page's own */ } }
    return text.join('\n');
  }
  const imageOf = (address) => new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(refuse('no_picture', 'The page could not be drawn'));
    image.src = address;
  });

  // The page drawn again into a picture: its elements as they stand, with
  // what a copy of them would lose (what is typed, scrolled, drawn on a
  // canvas, or lies over the rest) put in.
  async function picture({ ref, dialog, max_dim: most = 1280 }) {
    await settled(5000);
    let subject = null;
    if (dialog) {
      can.dialogs();
      subject = opened.at(-1);
      if (!subject) throw refuse('no_dialog', 'No dialog is open');
    } else if (ref === 'canvas') {
      if (!drawn()) throw refuse('not_shown', 'The 3D view is not on screen');
      subject = stage3d.canvas;
    } else if (ref) subject = agent.nodeOf(ref);
    // A print as it looks when the view has stood still, not as it moves.
    const averaged = drawn() ? stage3d.drawFine() : null;

    const [wide, high] = [window.innerWidth, window.innerHeight];
    const root = document.documentElement;
    const layers = [];
    const copied = (node) => {
      if (node.nodeType === Node.TEXT_NODE) return document.createTextNode(node.data);
      if (node.nodeType !== Node.ELEMENT_NODE || ['SCRIPT', 'STYLE', 'LINK', 'TEMPLATE', 'IFRAME'].includes(node.tagName)) return null;
      const style = getComputedStyle(node);
      if (style.display === 'none') return null;
      let copy;
      if (node.tagName === 'CANVAS' || node.tagName === 'IMG') {
        copy = document.createElement('img');
        for (const { name, value } of node.attributes) if (!['src', 'width', 'height', 'srcset'].includes(name)) copy.setAttribute(name, value);
        const box = node.getBoundingClientRect();
        try {
          let source = node;
          if (node.tagName === 'IMG') {
            source = document.createElement('canvas');
            [source.width, source.height] = [node.naturalWidth || 1, node.naturalHeight || 1];
            source.getContext('2d').drawImage(node, 0, 0);
          }
          copy.setAttribute('src', source.toDataURL());
          // Else it is read some time after the page says that it is loaded.
          copy.setAttribute('decoding', 'sync');
        } catch { /* a picture that may not be read stays empty */ }
        Object.assign(copy.style, { width: `${node.offsetWidth || box.width}px`, height: `${node.offsetHeight || box.height}px` });
        return copy;
      }
      copy = node.cloneNode(false);
      // The 3D navigator's cube: a picture has no depth, so each of its faces
      // that looks this way is laid flat as it is seen.
      if (node.classList.contains('gl-cube')) {
        const turned = new DOMMatrix(style.transform);
        for (const face of node.children) {
          const flat = turned.multiply(new DOMMatrix(getComputedStyle(face).transform));
          if (flat.m33 <= 0) continue;
          const inner = copied(face);
          inner.style.transform = `matrix(${[flat.a, flat.b, flat.c, flat.d, flat.e, flat.f].join(',')})`;
          copy.append(inner);
        }
        copy.style.transform = 'none';
        return copy;
      }
      if (node.tagName === 'INPUT') {
        if (['checkbox', 'radio'].includes(node.type)) copy.toggleAttribute('checked', node.checked);
        else copy.setAttribute('value', node.type === 'password' ? '•'.repeat(node.value.length) : node.value);
      }
      if (node.tagName === 'TEXTAREA') { copy.textContent = node.value; return copy; }
      if (node.tagName === 'OPTION') copy.toggleAttribute('selected', node.selected);
      for (const child of node.childNodes) { const inner = copied(child); if (inner) copy.append(inner); }
      if (node.scrollTop || node.scrollLeft) {
        const first = copy.firstElementChild;
        if (first) { first.style.marginTop = `calc(${getComputedStyle(node.firstElementChild).marginTop} - ${node.scrollTop}px)`; first.style.marginLeft = `-${node.scrollLeft}px`; }
        copy.style.overflow = 'hidden';
      }
      // What lies over the page stands where it is, after everything else.
      if (style.position === 'fixed') {
        const box = node.getBoundingClientRect();
        Object.assign(copy.style, { position: 'absolute', left: `${box.left}px`, top: `${box.top}px`, right: 'auto', bottom: 'auto', width: `${box.width}px`, height: `${box.height}px`, maxWidth: 'none', maxHeight: 'none', margin: '0', transform: 'none', boxSizing: 'border-box' });
        layers.push({ copy, order: opened.indexOf(node) + 1, dialog: node.tagName === 'DIALOG' });
        return null;
      }
      return copy;
    };
    const body = copied(document.body);
    Object.assign(body.style, { width: `${wide}px`, height: `${high}px`, margin: '0', position: 'relative', overflow: 'hidden' });
    layers.sort((a, b) => a.order - b.order);
    for (const layer of layers) {
      if (layer.dialog) {
        const shade = document.createElement('div');
        Object.assign(shade.style, { position: 'absolute', inset: '0', background: 'rgb(0 0 0 / 45%)' });
        body.append(shade);
      }
      body.append(layer.copy);
    }
    const page = document.createElement('html');
    for (const { name, value } of root.attributes) page.setAttribute(name, value);
    const head = document.createElement('head');
    const sheet = document.createElement('style');
    sheet.textContent = `${rulesNow()}\n* { transition: none !important; animation: none !important; -webkit-backdrop-filter: none !important; backdrop-filter: none !important; caret-color: transparent !important; --shadow-float: none !important; }`;
    head.append(sheet);
    page.append(head, body);
    const space = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(space, 'svg');
    // `:root` is this element in the picture.
    for (const name of ['class', 'style', 'lang', 'data-theme']) if (root.hasAttribute(name)) svg.setAttribute(name, root.getAttribute(name));
    svg.setAttribute('width', wide);
    svg.setAttribute('height', high);
    const inside = document.createElementNS(space, 'foreignObject');
    inside.setAttribute('width', '100%');
    inside.setAttribute('height', '100%');
    inside.append(page);
    svg.append(inside);
    const address = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(svg))}`;
    let image = await imageOf(address);
    // The pictures inside it are read after it says that it is loaded.
    await pause(60);
    image = await imageOf(address);
    await pause(20);

    const box = subject ? subject.getBoundingClientRect() : { left: 0, top: 0, width: wide, height: high };
    const left = Math.max(0, box.left);
    const top = Math.max(0, box.top);
    const [width, height] = [Math.min(wide, box.left + box.width) - left, Math.min(high, box.top + box.height) - top];
    if (width < 1 || height < 1) throw refuse('not_shown', 'That is outside the window');
    const scale = Math.min(1, most / Math.max(width, height));
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [Math.round(width * scale), Math.round(height * scale)];
    const draw = canvas.getContext('2d');
    draw.fillStyle = getComputedStyle(document.body).backgroundColor;
    draw.fillRect(0, 0, canvas.width, canvas.height);
    draw.drawImage(image, left, top, width, height, 0, 0, canvas.width, canvas.height);
    let png;
    try { png = canvas.toDataURL('image/png'); } catch { throw refuse('no_picture', 'The web view does not hand out a picture of the page'); }
    return { width: Math.round(width), height: Math.round(height), image_width: canvas.width, image_height: canvas.height, source: 'page', ...(averaged === null || state.tab !== 'preview' ? {} : { view_averaged_of: averaged }), png: png.slice(png.indexOf(',') + 1) };
  }
})();
