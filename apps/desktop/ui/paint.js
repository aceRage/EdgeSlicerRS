'use strict';

// The painting tools of Prepare: "Support Painting" [L], "Seam painting"
// [P], "Paint-on fuzzy skin" [H] and "Color Painting" [N], and the paint of
// "Texture displacement", whose layers and bake are texture.js's
// (Gizmos/GLGizmoPainterBase.cpp, GLGizmoFdmSupports.cpp, GLGizmoSeam.cpp,
// GLGizmoFuzzySkin.cpp, GLGizmoMmuSegmentation.cpp).
//
// The paint is the session's (api/paint.rs): the page sends the lines of
// sight under the pointer (`paint_event`) and draws what comes back, the
// painted pieces of the object's triangles a block at a time, over the
// object's own triangles (`paint_mesh`). Letting go of the button makes
// the stroke one step of the undo history, as the reference takes its
// snapshot on the button's release.
(function (GL) {
  const M = GL.math;

  // GLGizmoPainterBase.hpp: the brush's size and the smart fill's angle,
  // their limits and their steps on the wheel; the height range's.
  const RADIUS = { min: 0.4, max: 8, step: 0.2, start: 1 };
  const HEIGHT = { min: 0.1, max: 8, step: 0.2, start: 0.2 };
  const ANGLE = { min: 0, max: 90, step: 1, start: 30 };
  // TriangleSelectorPatch::GapAreaMin, GapAreaMax, GapAreaStep.
  const GAP = { min: 0, max: 5, step: 0.2, start: 0 };
  // "Auto-paint seam": the strip's width, and where the seam goes
  // (GLGizmoSeam.cpp `auto_paint_modes`).
  const STRIP = { min: 0.2, max: 5, step: 0.05 };
  const SEAM_MODES = [['aligned', t('Aligned')], ['aligned_back', t('Aligned back')], ['aligned_front', t('Aligned front')], ['left', t('Aligned left')], ['right', t('Aligned right')]];
  // "Spread": how fast each stop grows, in pixels a second, the ring where
  // it starts, in pixels, and how long it takes to come up to speed
  // (GLGizmoPainterBase.cpp `spread_speed_px_per_s`, SpreadSeedRingPx,
  // SpreadEaseIn).
  const SPREAD = { speeds: [30, 60, 120, 240, 480], ring: 6, ease: 0.15, farthest: 1000 };
  const SPREAD_STOPS = [t('Slowest'), t('Slower'), t('Normal'), t('Faster'), t('Fastest')];
  // "Airbrush" (AirbrushSession.hpp BrushSettings): what each setting starts
  // at and its limits; the flow in percent, as the panel shows it.
  const AIR = {
    radius: { min: 0.5, max: 25, step: 0.5, start: 4 },
    hardness: { min: 0, max: 1, step: 0.05, start: 0.3 },
    flow: { min: 1, max: 100, step: 1, start: 20 },
    grain: { min: 0.1, max: 3, step: 0.05, start: 1 },
    seed: { min: 0, max: 999999 },
    nozzle: { min: 0.1, max: 2 },
  };
  const NOZZLES = [0.2, 0.25, 0.4, 0.6, 0.8];
  // The mark on the part of a block of what is being sprayed (spray.rs
  // OVERLAY), and how opaque it is drawn (`airbrush_render_overlay`).
  const OVERLAY = 0x80000000;
  const OVER = { covered: 0.85, bare: 0.75 };
  const THRESHOLD_ANGLE = { min: 0, max: 90, step: 1 };
  const THRESHOLD_OVERLAP = { min: 0, max: 100, step: 1 };
  // GLVolume::NEUTRAL_COLOR; what is enforced and blocked is the colour set's;
  // the stabilizer points', the fin spots' and the anchor points'
  // (GLGizmoFdmSupports.cpp STABILIZER_POINT_COLOR and the two after it).
  const STABILIZER = [0.62, 0.36, 0.9, 1];
  const FIN = [0.1, 0.7, 0.66, 1];
  const ANCHOR = [0.95, 0.55, 0.1, 1];
  const NEUTRAL = [0.8, 0.8, 0.8, 1];
  // "By layer": what supports hold up and what they leave
  // (LAYER_PREVIEW_SUPPORTED_COLOR, LAYER_PREVIEW_UNSUPPORTED_COLOR), by
  // the marks they come with (overhang_layers.rs).
  const LAYERED = { 1: [0.92, 0.1, 0.1, 0.6], 2: [1, 0.85, 0, 0.7] };
  // GLGizmoPainterBase.hpp: the sphere cursor, held with the left button,
  // the right, or not held.
  const CURSOR = { left: [0, 0, 1, 0.25], right: [1, 0, 0, 0.25], hover: [0, 0, 0, 0.25] };
  // The mark the session gives a piece a fill has marked (paint.rs MARKED).
  const MARKED = 128;

  // What the support tool's brushes paint in place of supports, by the
  // state it is kept as: the right button erases then
  // (GLGizmoFdmSupports.hpp `get_left_button_state_type` and what follows).
  const SPOTS = {
    3: {
      name: t('Paint stabilizer points'), colour: STABILIZER,
      title: t("Paint spots where a side stabilizer must touch the part. Left mouse button paints, right mouse button erases. Used when the object's side stabilizers are Auto (on top of the rings) or Manual (only these)."),
    },
    4: {
      name: t('Paint fin spots'), colour: FIN,
      title: t("Paint spots on a side of the part where a support fin must stand. Left mouse button paints, right mouse button erases. Used when the object's support fins are Auto (on top of the automatic ones) or Painted (only these)."),
    },
    5: {
      name: t('Paint anchor points'), colour: ANCHOR,
      title: t("Paint points on the underside of the part where a support anchor (a small tine of support interface material) must hold it. Left mouse button paints, right mouse button erases. Used when the object's Support anchors are Auto (on top of the automatic ones) or Painted (only these). The painted points also enforce support under them, exactly like enforcer paint, so they need no enforcer paint."),
    },
  };

  const ICON = {
    circle: 'M8,1.5a6.5,6.5,0,1,0,0.01,0Z',
    sphere: 'M8,1.5a6.5,6.5,0,1,0,0.01,0ZM1.5,8c0,1.8,2.9,3,6.5,3s6.5-1.2,6.5-3',
    triangle: 'M8,2L14.5,13.5H1.5Z',
    height: 'M1.5,5.5h13M1.5,10.5h13M8,1.5v4M8,10.5v4M6,3.5l2-2l2,2M6,12.5l2,2l2-2',
    fill: 'M3,7.5l5-5l5,5l-5,5ZM13.5,10.5c0,1.5-1,2.5-1,2.5s-1-1-1-2.5l1-1.5Z',
    gap: 'M1.5,1.5h13v13h-13ZM6,6h4v4h-4Z',
    airbrush: 'M2.2,13.8l1-3l6.3-6.3l2,2l-6.3,6.3ZM10.6,3.4l1.2-1.2l2,2l-1.2,1.2M2.5,2.5h0.01M5.5,2h0.01M3.8,4.6h0.01M2,6.2h0.01M6.4,4.2h0.01',
    spread: 'M8,6.5a1.5,1.5,0,1,0,0.01,0ZM8,3.6a4.4,4.4,0,1,0,0.01,0M8,1a7,7,0,1,0,0.01,0',
  };

  // What each tool offers (each gizmo's `on_render_input_window`), its
  // left and right buttons' states (`get_left_button_state_type`,
  // `get_right_button_state_type`; null: the right button is not the
  // tool's), its keys for the tools (`on_key_down_select_tool_type`), the
  // name of the size, and the undo step of a stroke
  // (`handle_snapshot_action_name`).
  const KINDS = {
    supports: {
      name: t('Support Painting'), size: t('Pen size'), shape: t('Tool type'),
      tools: ['circle', 'sphere', 'fill', 'gap'],
      keys: { c: 'circle', s: 'sphere', f: 'fill', g: 'gap' },
      left: 1, right: 2,
      // GLGizmoFdmSupports.cpp writes these without `_L`.
      step: (erase, right, _, spots) => (erase ? 'Unselect all' : spots ? (right ? t('Erase painting') : SPOTS[spots].name) : right ? 'Block supports' : 'Enforce supports'),
      rows: [[t('Left mouse button'), t('Enforce supports')], [t('Right mouse button'), t('Block supports')], [t('Shift+') + t('Left mouse button'), t('Erase')], [t('Ctrl+') + t('Mouse wheel'), t('Pen size')], [t('Alt+') + t('Mouse wheel'), t('Section view')]],
    },
    seam: {
      name: t('Seam painting'), size: t('Brush size'), shape: t('Brush shape'),
      tools: ['circle', 'sphere'],
      keys: { c: 'circle', s: 'sphere' },
      left: 1, right: 2,
      step: (erase, right) => (erase ? 'Remove selection' : right ? 'Block seam' : 'Enforce seam'),
      rows: [[t('Left mouse button'), t('Enforce seam')], [t('Right mouse button'), t('Block seam')], [t('Shift+') + t('Left mouse button'), t('Erase')], [t('Ctrl+') + t('Mouse wheel'), t('Brush size')], [t('Alt+') + t('Mouse wheel'), t('Section view')]],
    },
    fuzzy_skin: {
      name: t('Paint-on fuzzy skin'), size: t('Brush size'), shape: t('Tool type'),
      tools: ['circle', 'sphere', 'triangle', 'fill'],
      keys: {},
      left: 1, right: 0,
      step: (erase) => (erase ? 'Remove fuzzy skin' : 'Add fuzzy skin'),
      rows: [[t('Left mouse button'), t('Add fuzzy skin')], [t('Shift+') + t('Left mouse button'), t('Remove fuzzy skin')], [t('Ctrl+') + t('Mouse wheel'), t('Brush size')], [t('Alt+') + t('Mouse wheel'), t('Section view')]],
    },
    color: {
      name: t('Color Painting'), size: t('Pen size'), shape: t('Tool type'),
      tools: ['circle', 'sphere', 'triangle', 'height', 'fill', 'spread', 'airbrush', 'gap'],
      keys: { c: 'circle', s: 'sphere', t: 'triangle', h: 'height', f: 'fill', g: 'gap' },
      left: null, right: null,
      // The filament's number in the step's name: the reference formats
      // it into the message (`handle_snapshot_action_name`).
      step: (erase, right, filament) => (erase ? 'Remove painted color' : fmt('Painted using: Filament %1%', filament)),
      rows: [[t('Left mouse button'), t('Paint')], [t('Shift+') + t('Left mouse button'), t('Erase')], [t('Key 1~9'), t('Choose filament')], [t('Ctrl+') + t('Mouse wheel'), t('Pen size')], [t('Alt+') + t('Mouse wheel'), t('Section view')]],
    },
  };
  // "Texture displacement" (GLGizmoTextureDisplacement.cpp): the paint of one
  // layer of one part.
  KINDS.texture = {
    name: t('Texture displacement'), size: t('Brush size'), shape: t('Tool type'),
    tools: ['circle', 'sphere', 'triangle', 'fill'],
    keys: {},
    left: 1, right: 0,
    step: (erase, right) => (erase || right ? 'Erase texture displacement paint' : 'Paint texture displacement'),
    rows: [[t('Left mouse button'), t('Paint')], [t('Right mouse button'), t('Erase')], [t('Shift+') + t('Left mouse button'), t('Erase')], [t('Ctrl+') + t('Mouse wheel'), t('Brush size')], [t('Alt+') + t('Mouse wheel'), t('Section view')]],
  };
  // The tools' own names (their tooltips in the reference).
  const TOOL_NAMES = { circle: t('Circle'), sphere: t('Sphere'), triangle: t('Triangle'), height: t('Height Range'), fill: t('Fill'), spread: t('Spread'), airbrush: t('Airbrush'), gap: t('Gap Fill') };
  const TOOL_TIPS = { spread: t('Spread: press and hold on the model. The colour grows over the surface from that point until you let go, and stops at edges sharper than the angle limit. Shift erases; Esc while holding cancels.'), airbrush: t('Airbrush: hold or drag on the model to spray the selected filament. Holding still builds up colour. When you let go, the spray turns into printable specks and steps. Shift erases.') };
  // What the buttons do while "Spread" is chosen.
  const SPREAD_ROWS = [[t('Hold left mouse button'), t('Spread')], [t('Shift+') + t('Left mouse button'), t('Erase')], [t('Esc'), t('Cancel the spread')], [t('Ctrl+') + t('Mouse wheel'), t('Smart fill angle')], [t('Alt+') + t('Mouse wheel'), t('Section view')]];

  const AIR_ROWS = [[t('Hold or drag left mouse button'), t('Spray')], [t('Shift+') + t('Left mouse button'), t('Erase spray')], [t('Ctrl+') + t('Mouse wheel'), t('Radius')], [t('Esc'), t('Cancel what has not been baked yet')], [t('Alt+') + t('Mouse wheel'), t('Section view')]];

  const paint = {
    host: null,
    stage: null,
    // The tool open: { kind, project, copy, object (its index in the
    // scene), parts, base, blocks, … }, or null.
    open: null,
    // What each kind's panel was left at, for next time.
    kept: {},
    // A call on its way, and the next pointer event waiting for it.
    busy: false,
    // The stroke going on: its state, its name, where the pointer last was.
    stroke: null,
    // Where the pointer is, and what it is over.
    pointer: null,
    hit: null,
    band: null,

    init(host) {
      this.host = host;
      this.stage = host.stage;
      GL.paint = this;
      GL.texturer.init(host, this);
      GL.unwrapper.init(host, this);
    },

    icon(path) { return svg(path); },

    kinds() { return KINDS; },

    active() { return Boolean(this.open); },

    settings(kind) {
      if (!this.kept[kind]) {
        this.kept[kind] = {
          tool: KINDS[kind].tools[0], radius: RADIUS.start, height: HEIGHT.start, angle: ANGLE.start, gap: GAP.start,
          edge: true, overhangs: false, spots: 0, threshold: 30, overlap: 50, highlight: true, layer: 0, vertical: false, horizontal: false, filament: 1, clip: 0, clipNormal: null,
        };
      }
      return this.kept[kind];
    },

    // ---- opening and closing ----

    // Opens the tool `kind` on a copy of an object.
    async start(kind, copy) {
      // The UV Editor stays over another layer, and what a bake makes.
      const { unwrapper } = GL;
      const beside = kind === 'texture' && Boolean(this.open) && this.open.kind === kind && (unwrapper.shown || unwrapper.wanted);
      await this.finish();
      unwrapper.wanted = beside;
      const project = this.host.project();
      const data = this.host.data();
      if (!project || !data) return false;
      const placing = data.placings.find((one) => one.id === copy);
      if (!placing) return false;
      const filaments = this.host.filamentCount();
      const open = { kind, project: project.id, copy, object: placing.object, objectId: data.objects[placing.object].id, parts: [], base: null, blocks: new Map(), sprays: new Map(), palettes: new Map(), palette: null, ready: false, states: [] };
      this.open = open;
      this.hit = null;
      this.band = null;
      this.panel();
      try {
        let of = {};
        if (kind === 'texture') {
          await GL.texturer.load(open);
          if (this.open !== open) return false;
          open.revision = project.edit ? project.edit.revision : null;
          // No layer yet: the panel alone.
          if (open.slot === null) { this.panel(); return true; }
          of = { part: open.part, slot: open.slot };
        }
        const opened = await this.host.call('paint_open', { project: project.id, copy, kind, filaments, ...of });
        if (this.open !== open) return false;
        open.parts = opened.parts;
        if (kind === 'seam') this.autoStart(open, opened.auto);
        if (kind === 'color') {
          open.printer = opened.airbrush.printer;
          this.takeAir(open, opened.airbrush.state);
        }
        if (kind === 'supports') await this.thresholds(open, true);
        open.max = opened.max_state;
        // Opened anew after a bake, which has said what it made.
        this.host.say('', false);
        if (!await this.body(open)) return false;
        open.palette = this.stage.renderer.palette(1);
        this.colours();
        open.ready = true;
        open.revision = project.edit ? project.edit.revision : null;
        this.stage.scene.painting = { object: placing.object, copy };
        if (kind === 'supports') {
          this.settings(kind).layer = 0;
          this.wantLayers(0);
        }
        await this.send({ op: 'refresh' });
      } catch (error) {
        this.host.say(error.message, true);
        if (this.open === open) this.close();
        return false;
      }
      if (kind === 'fuzzy_skin') await this.fuzzyState(open);
      this.panel();
      this.stage.frame();
      return true;
    },

    // Reads the object as it is unpainted, each part in what it prints in.
    // False when another tool was opened meanwhile.
    async body(open) {
      const bytes = await this.host.bytes('paint_mesh', { project: open.project });
      if (this.open !== open) return false;
      this.stage.renderer.drop(open.base);
      open.base = this.stage.renderer.mesh(bytes.slice(8), new DataView(bytes).getUint32(0, true) * 3);
      this.stage.frame();
      return true;
    },

    // Whether fuzzy skin is off for the object as its settings stand (its
    // own `fuzzy_skin`, else the project's: GLGizmoFuzzySkin.cpp
    // `on_render_input_window`), for the panel's warning.
    async fuzzyState(open) {
      try {
        const answer = await this.host.call('item_settings', { project: open.project, object: open.objectId });
        const value = (answer.set && answer.set.fuzzy_skin) || (answer.values && answer.values.fuzzy_skin);
        open.fuzzyOff = value === 'disabled_fuzzy';
      } catch (error) {
        open.fuzzyOff = false;
      }
    },

    // "Enable painted fuzzy skin for this object": the object's own
    // `fuzzy_skin` set to "None (allow paint)", as the reference sets it;
    // here one step of the history (the reference takes none).
    async enableFuzzy() {
      const open = this.open;
      if (!open) return;
      try {
        const answer = await this.host.call('scene_edit', { project: open.project, op: 'item_set', object: open.objectId, key: 'fuzzy_skin', value: 'none' });
        GL.editor.take(answer);
      } catch (error) {
        this.host.say(error.message, true);
      }
      if (this.open === open) {
        await this.fuzzyState(open);
        this.panel();
      }
    },

    // What automatic supports would hold up of the object: by its settings
    // when the tool opens and with "Simulate Auto Supports", else by the two
    // thresholds as they are set here (GLGizmoFdmSupports.cpp
    // `update_highlight_angle_from_rule`).
    async thresholds(open, reset = false) {
      const s = this.settings('supports');
      const settled = reset || this.simulates();
      const asked = settled ? {} : { angle: s.threshold, overlap: s.overlap };
      open.asked = (open.asked || 0) + 1;
      const mine = open.asked;
      const ask = (values) => this.host.call('overhang_rule', { project: open.project, object: open.objectId, ...values });
      try {
        let rule = await ask(asked);
        if (settled) {
          s.threshold = Math.round(rule.angle);
          s.overlap = Math.round(rule.overlap);
          if (!this.simulates()) rule = await ask({ angle: s.threshold, overlap: s.overlap });
        }
        // Another was asked for meanwhile: that one's answer counts.
        if (this.open !== open || open.asked !== mine) return;
        open.rule = rule;
        this.wantLayers();
      } catch (error) {
        if (this.open === open) this.host.say(error.message, true);
        return;
      }
      if (open.ready) this.panel();
      this.stage.frame();
    },

    // The settings the thresholds' rule goes by may be others now.
    settingsChanged() {
      const { open } = this;
      if (open && open.ready && open.kind === 'supports') this.thresholds(open);
    },

    // "Simulate Auto Supports", kept as the reference keeps it.
    simulates() { return Prefs.get('support_paint_highlight_mode') === 'auto'; },

    // "By layer (before slicing)", kept as the reference keeps it.
    byLayer() { return Prefs.get('support_paint_highlight_by_layer') === 'true'; },

    // Asks for what the object's supports would hold up, after a pause in
    // which something else may change; the session answers at once where
    // nothing did (`update_layer_preview`).
    wantLayers(wait = 250) {
      const { open } = this;
      if (!open || !open.ready || open.kind !== 'supports' || !this.byLayer()) return;
      clearTimeout(open.layersLater);
      open.layersLater = setTimeout(() => this.loadLayers(open), wait);
    },

    async loadLayers(open) {
      if (this.open !== open || !this.byLayer()) return;
      const s = this.settings('supports');
      open.layersAsked = (open.layersAsked || 0) + 1;
      const mine = open.layersAsked;
      const still = () => this.open === open && open.layersAsked === mine && this.byLayer();
      clearTimeout(open.layersSlow);
      open.layersSlow = setTimeout(() => { if (still()) { open.layersBusy = true; this.panel(); } }, 300);
      let failed = '';
      try {
        const bytes = await this.host.bytes('overhang_layers', {
          project: open.project, copy: open.copy, have: open.layers ? open.layers.number : null,
          ...(this.simulates() ? {} : { angle: s.threshold, overlap: s.overlap }),
        });
        if (!still()) return;
        const length = new DataView(bytes).getUint32(0, true);
        const answer = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, length)));
        // Called off for another that is on its way.
        if (answer.cancelled) return;
        open.layersMany = answer.too_many || 0;
        if (!answer.same) {
          this.dropLayers(open);
          if (!open.layersMany) {
            const r = this.stage.renderer;
            const from = 4 + length + ((4 - (length % 4)) % 4);
            open.layers = { ...answer, mesh: answer.count ? r.mesh(bytes.slice(from), answer.count * 3) : null, cut: null, palette: r.palette(1) };
            const colours = new Uint8Array(256 * 4);
            for (const [mark, colour] of Object.entries(LAYERED)) colours.set(colour.map((part) => Math.round(part * 255)), mark * 4);
            r.setPalette(open.layers.palette, colours);
          }
          this.setLayer(open.layers && s.layer <= open.layers.tops.length ? s.layer : 0);
        }
      } catch (error) {
        failed = error.message;
        if (still()) this.dropLayers(open);
      }
      if (!still()) return;
      clearTimeout(open.layersSlow);
      open.layersBusy = false;
      open.layersFailed = failed;
      this.panel();
      this.stage.frame();
    },

    dropLayers(open) {
      const { layers } = open;
      if (!layers) return;
      for (const thing of [layers.mesh, layers.cut, layers.palette]) this.stage.renderer.drop(thing);
      open.layers = null;
    },

    // Shows one layer, from 1: the object cut at its top with what hangs over
    // on it (`set_layer_preview_layer`); 0 the whole object.
    async setLayer(layer) {
      const { open } = this;
      const s = this.settings('supports');
      s.layer = layer;
      const layers = open && open.layers;
      if (!layers) return;
      if (layer) { s.clip = 0; s.clipNormal = null; }
      let cut = null;
      try {
        const bytes = layer ? await this.host.bytes('overhang_layer_cut', { number: layers.number, layer }) : null;
        // Another was asked for meanwhile.
        if (this.open !== open || open.layers !== layers || s.layer !== layer) return;
        const count = bytes ? new DataView(bytes).getUint32(0, true) : 0;
        if (count) cut = this.stage.renderer.mesh(bytes.slice(4), count * 3);
      } catch (error) {
        this.host.say(error.message, true);
      }
      this.stage.renderer.drop(layers.cut);
      layers.cut = cut;
      this.stage.frame();
    },

    // "By layer (before slicing)" and what stands under it while it is on.
    layerRows(field) {
      const { open } = this;
      const { el } = this.host;
      const s = this.settings('supports');
      const on = this.byLayer();
      const box = el('input', { type: 'checkbox', checked: on });
      box.setAttribute('aria-label', t('By layer (before slicing)'));
      box.addEventListener('change', async () => {
        try {
          await Prefs.set('support_paint_highlight_by_layer', String(box.checked));
        } catch (error) {
          this.host.say(error.message, true);
        }
        if (this.open !== open) return;
        if (this.byLayer()) {
          this.wantLayers(0);
        } else {
          open.layersBusy = false;
          s.layer = 0;
          this.dropLayers(open);
          this.host.call('overhang_layers_cancel', {}).catch(() => {});
        }
        this.panel();
        this.stage.frame();
      });
      const rows = [el('label', { className: 'edit-check', title: t('Run the support generator\'s own overhang detection on this object in the background, with the support type and settings in effect for it (its overrides, bridges, small overhang removal, build plate only, painted enforcers and blockers), and mark the result on the faces: red is held up by the support, yellow is an overhang the generator leaves (a bridge, a small overhang, above the object with "On build plate only"). Tree and organic supports are then placed as well, and red becomes only what their branches and tips reach. Supports switched off or manual are simulated as automatic.') }, box, ` ${t('By layer (before slicing)')}`)];
      if (!on) return rows;
      const swatch = (mark, name) => {
        const patch = el('span', { className: 'paint-patch' });
        patch.style.setProperty('--swatch', `rgb(${LAYERED[mark].slice(0, 3).map((part) => Math.round(part * 255)).join(' ')})`);
        return el('span', {}, patch, name);
      };
      const section = el('div', { className: 'paint-layers', role: 'group' },
        el('div', { className: 'paint-key-row' }, swatch(1, t('Supported')), swatch(2, t('Unsupported'))));
      section.setAttribute('aria-label', t('By layer (before slicing)'));
      const hint = (text) => el('p', { className: 'edit-hint', role: 'status', textContent: text });
      const { layers } = open;
      if (open.layersMany) {
        section.append(hint(fmt(t('Too many faces for the layer preview (%1%); the angle highlight is shown.'), open.layersMany)));
      } else if (!layers) {
        section.append(hint(open.layersFailed || t('Computing the layers...')));
      } else if (!layers.tops.length) {
        section.append(hint(t('No layers to show.')));
      } else {
        section.append(hint(open.layersFailed || (open.layersBusy ? t('Updating...') : layers.said)));
        const told = (layer) => (layer ? `${layer} (${layers.tops[layer - 1].toFixed(2)} ${t('mm')})` : t('All'));
        const which = el('output', { className: 'edit-hint', textContent: told(s.layer) });
        section.append(
          field(t('Layer'), { min: 0, max: layers.tops.length, step: 1 }, 'layer', '', () => {
            this.setLayer(Math.round(s.layer));
            which.textContent = told(s.layer);
          }, { title: t("0 shows the whole object. A layer cuts the object there and draws that layer's overhang areas on the cut.") }),
          which);
        const paint = (state, label, title, name) => {
          const button = el('button', { type: 'button', textContent: label, title, disabled: Boolean(open.layersBusy) || !layers.count });
          button.addEventListener('click', () => this.queue(() => this.send({ op: 'highlighted', state, name })));
          return button;
        };
        section.append(el('div', { className: 'paint-foot' },
          paint(1, t('Enforce highlighted'), t('Paint every highlighted face as a support enforcer (one undo step).'), 'Enforce highlighted supports'),
          paint(2, t('Block highlighted'), t('Paint every highlighted face as a support blocker (one undo step).'), 'Block highlighted supports')));
      }
      rows.push(section);
      return rows;
    },

    // The angle a face must be flatter than to be held up; 0 for none.
    heldUnder() {
      const { rule } = this.open;
      return rule ? rule.effective : 0;
    },

    // "Auto-paint seam" starts at the object's own settings, and stays as it
    // was left while the same object is painted (`m_autopaint_defaults_of`).
    autoStart(open, auto) {
      const s = this.settings('seam');
      if (s.autoOf === `${open.project}:${open.objectId}`) return;
      Object.assign(s, {
        autoOf: `${open.project}:${open.objectId}`, mode: auto.mode, joints: auto.part_joints, line: auto.line_width,
        strip: Math.min(STRIP.max, Math.max(STRIP.min, 2 * auto.line_width)),
        autoStrip: s.autoStrip === undefined ? true : s.autoStrip, replace: s.replace === undefined ? true : s.replace,
      });
    },

    // Paints the seams where the slicer would put them; the button then
    // calls it off.
    async autoPaint() {
      const open = this.open;
      if (!open || !open.ready) return;
      if (open.auto) { this.host.call('seam_auto_cancel', {}).catch(() => {}); return; }
      const s = this.settings('seam');
      open.auto = true;
      this.panel();
      this.host.say(`${t('Auto-paint seam')}…`, false);
      try {
        const answer = await this.host.call('seam_auto', { project: open.project, copy: open.copy, mode: s.mode, part_joints: s.joints, width: s.autoStrip ? null : s.strip, replace: s.replace });
        if (answer.project) GL.editor.take(answer);
        this.host.say(answer.said || '', answer.seams === 0);
      } catch (error) {
        this.host.say(error.message, true);
      }
      open.auto = false;
      if (this.open === open) this.panel();
    },

    // Closes the tool open, if any.
    async finish() {
      if (!this.open) return;
      this.close();
    },

    close() {
      const open = this.open;
      if (!open) return;
      this.open = null;
      this.stroke = null;
      this.waiting = [];
      if (open.kind === 'texture') GL.texturer.closed();
      clearTimeout(open.layersLater);
      clearTimeout(open.layersSlow);
      this.dropLayers(open);
      const r = this.stage.renderer;
      r.drop(open.base);
      for (const block of open.blocks.values()) r.drop(block);
      this.dropSprays(open);
      if (open.palette) r.drop(open.palette);
      this.dropShapes();
      this.stage.scene.painting = null;
      this.cursorNode().hidden = true;
      if (this.panelNode) this.panelNode.hidden = true;
      this.host.call('paint_close', {}).catch(() => {});
      // The object's mesh as it is now painted, which was not asked for while
      // the tool was open.
      this.stage.wantMissing();
      this.stage.frame();
    },

    // The tool goes when what it is on goes or is no longer what is
    // selected alone.
    keep() {
      const open = this.open;
      if (!open) return;
      const project = this.host.project();
      const data = this.host.data();
      const placing = data && data.placings.find((one) => one.id === open.copy);
      if (!project || project.id !== open.project || !placing || this.host.tab() !== 'prepare') {
        this.host.toolClosed();
        this.close();
        return;
      }
      open.object = placing.object;
      this.settingsChanged();
      if (this.stage.scene.painting) this.stage.scene.painting.object = placing.object;
      // The model changed otherwise (an undo, a redo): the paint is read
      // from it again (GLGizmoPainterBase.cpp `on_load`).
      // The project as the stage now has it (an edit's answer reaches the
      // stage before the rest of the page).
      const shown = (this.stage.model && this.stage.model.project) || project;
      const revision = shown.edit ? shown.edit.revision : null;
      if (open.kind === 'texture') {
        if (open.texture && revision !== open.revision) {
          open.revision = revision;
          GL.texturer.follow(open);
        }
        return;
      }
      if (open.ready && revision !== open.revision) {
        open.revision = revision;
        this.queue(() => this.send({ op: 'refresh' }).then(async () => {
          // An object's own fuzzy skin may have been set or taken back.
          if (open.kind === 'fuzzy_skin') await this.fuzzyState(open);
          // What the parts print in may be another.
          if (open.kind === 'color' && !await this.body(open)) return;
          this.panel();
        }));
      }
    },

    // The colours of the states, as the reference draws them, and of the
    // object's own triangles.
    colours() {
      const open = this.open;
      if (!open || !open.palette) return;
      const project = this.host.project();
      const colours = new Uint8Array(256 * 4);
      const set = GL.colours();
      open.set = set;
      const filament = (n) => [...GL.Scene.filamentColour(project.colours, Math.max(n, 1)), 1];
      const of = (state) => {
        if (open.kind === 'color') return filament(state);
        return [NEUTRAL, set.enforcer, set.blocker, STABILIZER, FIN, ANCHOR][state] || NEUTRAL;
      };
      // TriangleSelectorGUI::get_seed_fill_color: 1.25 times as light.
      const lighter = (colour) => [...colour.slice(0, 3).map((c) => Math.min(c * 1.25, 1)), 1];
      for (let mark = 0; mark < 256; mark += 1) {
        const colour = mark < MARKED ? of(mark) : lighter(of(mark - MARKED));
        colours.set(colour.map((part) => Math.round(part * 255)), mark * 4);
      }
      this.stage.renderer.setPalette(open.palette, colours);
    },

    // ---- the session ----

    // The copy's matrix, the camera's place, and the section view, which
    // every event carries.
    view() {
      const open = this.open;
      const data = this.host.data();
      const placing = data.placings.find((one) => one.id === open.copy);
      return { project: open.project, matrix: placing.matrix, eye: this.stage.camera.position, clip: this.clipPlane() };
    },

    rayAt(x, y) {
      const ray = this.stage.camera.ray(x, y);
      return [...ray.origin, ...ray.direction];
    },

    // Sends an event; the answer's blocks replace the page's.
    async send(args) {
      const open = this.open;
      if (!open) return null;
      const s = this.settings(open.kind);
      const tool = this.toolOf();
      const bytes = await this.host.bytes('paint_event', {
        ...this.view(), tool, radius: s.radius, height: s.height,
        angle: open.kind === 'color' && ['bucket', 'spread'].includes(tool) && !s.edge ? -1 : s.angle,
        highlight: open.kind === 'supports' && s.overhangs ? this.heldUnder() : 0,
        ...args,
      });
      if (this.open !== open) return null;
      return this.take(bytes);
    },

    // The tool as the session names it: the colour gizmo's "Fill" is the
    // bucket fill, with "Edge detection" its angle (GLGizmoMmuSegmentation.cpp
    // BUCKET_FILL); the others' "Fill" is the smart fill.
    toolOf() {
      const open = this.open;
      const tool = this.settings(open.kind).tool;
      if (tool === 'fill') return open.kind === 'color' ? 'bucket' : 'fill';
      if (tool === 'gap') return 'gap';
      return tool;
    },

    take(bytes) {
      const open = this.open;
      const view = new DataView(bytes);
      const length = view.getUint32(0, true);
      const answer = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, length)));
      this.takeFill(open, answer);
      let at = 4 + length;
      while (at % 4) at += 1;
      const r = this.stage.renderer;
      if (answer.all) {
        for (const block of open.blocks.values()) r.drop(block);
        open.blocks.clear();
      }
      while (at + 12 <= bytes.byteLength) {
        const [part, chunk, count] = [view.getUint32(at, true), view.getUint32(at + 4, true), view.getUint32(at + 8, true)];
        at += 12;
        const over = part >= OVERLAY;
        const blocks = over ? open.sprays : open.blocks;
        const key = `${over ? part - OVERLAY : part}:${chunk}`;
        r.drop(blocks.get(key));
        blocks.delete(key);
        if (count) blocks.set(key, r.mesh(bytes.slice(at, at + count * 48), count * 3));
        at += count * 48;
      }
      if (answer.spray) this.sprayColours(open, answer.spray);
      if (answer.sprays === false) this.dropSprays(open);
      if (answer.airbrush) {
        this.takeAir(open, answer.airbrush);
        // The paint is another: so is what it costs.
        if (this.settings(open.kind).tool === 'airbrush') this.cost(open);
        else open.cost = null;
      }
      this.hit = answer.hit;
      if (answer.band !== undefined) this.setBand(answer.band);
      open.states = answer.states || [];
      open.filaments = answer.filaments || [];
      if (answer.edited) {
        // The stroke is a step of the history: the project and its scene
        // as they now are, as any edit answers. The paint here is what the
        // model now holds.
        open.revision = answer.edited.project.edit ? answer.edited.project.edit.revision : null;
        if (open.kind === 'texture') GL.unwrapper.painted();
        GL.editor.take(answer.edited);
      }
      this.stage.frame();
      return answer;
    },

    // One event at a time: what comes while one is on its way waits its
    // turn, in order. A hover or a drag is `passing`: one waiting is
    // replaced by the next (a drag reaches back to where the last one
    // ended), never one that is not (a press, a commit, a tool changed).
    async queue(job, passing = false) {
      const waiting = this.waiting || (this.waiting = []);
      const last = waiting[waiting.length - 1];
      if (passing && last && last.passing) waiting[waiting.length - 1] = { job, passing };
      else waiting.push({ job, passing });
      if (this.busy) return;
      this.busy = true;
      try {
        while (waiting.length) {
          const next = waiting.shift();
          try {
            await next.job();
          } catch (error) {
            this.host.say(error.message, true);
          }
        }
      } finally {
        this.busy = false;
      }
    },

    // ---- the pointer ----

    hover(x, y) {
      if (!this.open || !this.open.ready) return false;
      this.pointer = [x, y];
      this.placeCursor();
      if (this.stroke) return true;
      if (this.open.kind === 'texture' && GL.unwrapper.marking) { GL.unwrapper.hover(x, y); return true; }
      const tool = this.toolOf();
      this.queue(() => this.send({ op: 'hover', ray: this.rayAt(x, y) }).then(() => this.placeCursor()), true);
      if (tool === 'gap') return true;
      return true;
    },

    // The button goes down on the stage. True when the tool takes it: over
    // the object, with a button the tool paints with, Ctrl not held
    // (`GLGizmoPainterBase::on_mouse`).
    press(x, y, event) {
      const open = this.open;
      if (!open || !open.ready || event.ctrlKey || event.metaKey) return false;
      // "Wait for the bake to finish."
      if (open.kind === 'texture' && GL.texturer.baking) return false;
      // "Painting is paused while this is on."
      if (open.kind === 'texture' && GL.unwrapper.marking) return event.button === 0 && GL.unwrapper.pressed(x, y);
      const kind = KINDS[open.kind];
      const right = event.button === 2;
      if (event.button !== 0 && !right) return false;
      const s = this.settings(open.kind);
      if (s.tool === 'gap') return false;
      // The right button with Shift is the right button
      // (`gizmo_event(RightDown, …, false, …)`).
      const erase = event.shiftKey && !right;
      let state;
      if (erase) state = 0;
      else if (open.kind === 'color') {
        if (right) return false;
        state = s.filament;
      } else {
        state = s.spots ? (right ? 0 : s.spots) : right ? kind.right : kind.left;
      }
      if (state === null) return false;
      // Over the object: its triangles drawn alone for the pixel under the
      // pointer, the section view's cut taken away.
      if (!this.over(x, y)) return false;
      this.stroke = { state, right, name: kind.step(erase, right, s.filament, s.spots), from: [x, y], first: [x, y], painted: false };
      this.placeCursor();
      if (s.tool === 'spread') { this.spread(this.stroke, x, y); return true; }
      if (s.tool === 'airbrush') { if (this.filling()) this.pressFill(this.stroke, x, y); else this.spray(this.stroke, x, y); return true; }
      this.queue(() => this.send({ op: 'paint', rays: [this.rayAt(x, y)], state }).then((answer) => {
        if (this.stroke && answer && answer.hit) this.stroke.painted = true;
      }));
      return true;
    },

    // How many millimetres a pixel is where a point of the world is seen
    // (`world_mm_per_pixel`).
    pixelAt(point, x, y) {
      const [a, b] = [this.stage.camera.ray(x, y), this.stage.camera.ray(x + 1, y)];
      const at = ({ origin, direction }) => {
        const far = M.dot(M.sub(point, origin), direction) / M.dot(direction, direction);
        return origin.map((value, axis) => value + far * direction[axis]);
      };
      return M.length(M.sub(at(a), at(b)));
    },

    // "Spread" pressed at (x, y): the paint grows from there for as long as
    // the button is held (`spread_press`, `spread_tick`). How fast, and how
    // finely it is cut, is settled by the zoom at the press; how far, by the
    // clock, so that a slow answer makes a longer step and not a slower
    // spread.
    spread(stroke, x, y) {
      const kept = this.spreadSettings();
      const held = { radius: 0, done: false, seed: null, farthest: kept.farthest };
      stroke.spread = held;
      const alive = () => this.stroke === stroke && !held.done;
      const reach = () => {
        const since = (performance.now() - held.started) / 1000;
        const grown = since < SPREAD.ease ? 0.5 * since * since / SPREAD.ease : since - 0.5 * SPREAD.ease;
        const radius = held.ring + held.speed * grown;
        return held.farthest > 0 ? Math.min(radius, held.farthest) : radius;
      };
      const take = (answer, radius) => {
        const spread = answer && answer.spread;
        if (!spread) { held.done = true; return; }
        stroke.painted = true;
        held.radius = spread.radius;
        held.done = spread.done || (held.farthest > 0 && radius >= held.farthest);
        this.placeCursor();
      };
      const tick = () => {
        if (!alive()) return;
        this.queue(async () => {
          if (!alive()) return;
          const radius = reach();
          const from = performance.now();
          take(await this.send({ op: 'spread_grow', radius }), radius);
          if (alive()) setTimeout(tick, Math.min(100, Math.max(16, 1.5 * (performance.now() - from))));
        });
      };
      this.queue(async () => {
        const ray = this.rayAt(x, y);
        const found = await this.send({ op: 'hover', ray });
        if (!found || !found.hit || stroke.cancelled) return;
        held.seed = found.hit.point;
        const pixel = this.pixelAt(held.seed, x, y);
        held.ring = SPREAD.ring * pixel;
        held.speed = SPREAD.speeds[kept.speed] * pixel;
        held.started = performance.now();
        const radius = reach();
        take(await this.send({ op: 'spread', ray, state: stroke.state, radius, edge: pixel, from_seed: this.settings('color').edge && kept.fromSeed, keep: kept.keep }), radius);
        tick();
      });
    },

    // ---- "Airbrush" (GLGizmoMmuSegmentationAirbrush.cpp) ----

    // What it is set to, kept from one start of the app to the next as the
    // reference keeps it (`BrushSettings::from_string`).
    air() {
      if (this.airKept) return this.airKept;
      const read = Object.fromEntries((Prefs.get('airbrush_brush') || '').split(';').map((item) => item.split('=')).filter((pair) => pair.length === 2 && Number.isFinite(parseFloat(pair[1]))));
      const number = (key, value) => (read[key] === undefined ? value : parseFloat(read[key]));
      const within = (key, value) => Math.min(AIR[key].max, Math.max(AIR[key].min, value));
      const nozzle = number('nozzle', 0);
      this.airKept = {
        radius: within('radius', number('radius', AIR.radius.start)), hardness: within('hardness', number('hardness', AIR.hardness.start)),
        flow: within('flow', 100 * number('flow', AIR.flow.start / 100)), grain: within('grain', number('grain', AIR.grain.start)),
        mix: number('mix', 1) !== 0, seed: Math.round(within('seed', number('seed', 0))), nozzle: nozzle > 0 ? within('nozzle', nozzle) : 0,
      };
      return this.airKept;
    },

    keepAir() {
      const air = this.air();
      const six = (value) => String(Number(value.toPrecision(6)));
      const text = `radius=${six(air.radius)};hardness=${six(air.hardness)};flow=${six(air.flow / 100)};grain=${six(air.grain)};mix=${air.mix ? 1 : 0};seed=${air.seed}${air.nozzle > 0 ? `;nozzle=${six(air.nozzle)}` : ''}`;
      if (Prefs.get('airbrush_brush') !== text) Prefs.set('airbrush_brush', text).catch((error) => this.host.say(error.message, true));
    },

    brush() {
      const air = this.air();
      return { ...air, flow: air.flow / 100 };
    },

    // The object's own grain, mix, seed and nozzle are the panel's
    // (`airbrush_sync_from_model`).
    takeAir(open, state) {
      open.air = state;
      if (state.settings) Object.assign(this.air(), state.settings);
    },

    // Pressed at (x, y): it sprays for as long as the button is held, along
    // the way the pointer goes and, held still, by the clock.
    spray(stroke, x, y) {
      const open = this.open;
      stroke.air = true;
      const clock = () => performance.now() / 1000;
      const alive = () => this.stroke === stroke && this.open === open;
      const tick = () => {
        if (!alive()) return;
        this.queue(async () => {
          if (!alive()) return;
          const from = performance.now();
          await this.send({ op: 'spray_hold', t: clock() });
          setTimeout(tick, Math.min(100, Math.max(16, 1.5 * (performance.now() - from))));
        });
      };
      const brush = this.brush();
      this.queue(async () => {
        const answer = await this.send({ op: 'spray', ray: this.rayAt(x, y), state: stroke.state, t: clock(), brush });
        stroke.painted = Boolean(answer && answer.spray);
        if (stroke.painted) tick();
      });
    },

    // Let go, or its settings changed: baked by the session, then what the
    // paint costs.
    async bake(op, args = {}) {
      const open = this.open;
      if (!open) return;
      open.baking = true;
      this.airStatus();
      try {
        const answer = await this.send({ op, ...args });
        if (answer && answer.done) open.baked = answer.baked;
      } finally {
        open.baking = false;
      }
      if (this.open === open) this.panel();
    },

    // Every sprayed part again with the settings as they are now
    // (`airbrush_apply_params_to_object`).
    rebake() {
      this.keepAir();
      if (this.open && this.open.air && this.open.air.settings) this.queue(() => this.bake('spray_settings', { brush: this.brush() }));
    },

    // The cost meter: asked for after each bake, and other change of the
    // paint.
    async cost(open) {
      const data = this.host.data();
      const placing = data && data.placings.find((one) => one.id === open.copy);
      if (!placing) return;
      open.costing = (open.costing || 0) + 1;
      const mine = open.costing;
      this.airStatus();
      try {
        const cost = await this.host.call('spray_cost', { project: open.project, copy: open.copy, matrix: placing.matrix });
        if (this.open !== open || open.costing !== mine) return;
        open.cost = cost;
      } catch (error) {
        if (this.open === open) this.host.say(error.message, true);
      }
      if (open.costing === mine) open.costing = 0;
      this.airStatus();
    },

    // The lines under the settings that change while it works: the bake, and
    // what the paint costs.
    airStatus() {
      const open = this.open;
      const node = this.panelNode && this.panelNode.querySelector('.paint-status');
      if (!open || !node) return;
      const { el } = this.host;
      const lines = [];
      if (open.baking) lines.push(el('p', { className: 'edit-hint', textContent: t('Baking...') }));
      if (open.cost) {
        const { cost } = open;
        const minutes = Math.round(cost.seconds / 60);
        const long = minutes < 60 ? fmt(t('%ld min'), minutes) : fmt(t('%ld h %02ld min'), Math.floor(minutes / 60), String(minutes % 60).padStart(2, '0'));
        const tips = [t("Filament changes, purge and swap time this object's paint adds, estimated after each bake.")];
        if (open.baked && open.baked.tone !== null) tips.push(fmt(t('%1%%% of the sprayed area is above %2%%% coverage, where specks merge into a tone.'), open.baked.tone, open.baked.above));
        if (cost.assumed) tips.push(t('The printer profile has no load/unload time; 60 s per change is assumed.'));
        lines.push(el('p', { className: 'paint-cost', title: tips.join('\n'), textContent: fmt(t('%1% changes, ~%2% g purge, ~%3% swapping'), cost.changes, Math.round(cost.grams), long) }));
      } else if (open.costing) lines.push(el('p', { className: 'edit-hint', textContent: t('Estimating...') }));
      node.replaceChildren(...lines);
    },

    // The colours of what is being sprayed on a part: from the part's own to
    // each filament's by how much is covered.
    sprayColours(open, { part, filament, slots }) {
      const { renderer } = this.stage;
      const project = this.host.project();
      const own = GL.Scene.filamentColour(project.colours, Math.max(filament, 1));
      const colours = new Uint8Array(256 * 4);
      const put = (mark, colour, alpha) => colours.set([...colour, alpha].map((c) => Math.round(c * 255)), mark * 4);
      put(0, own, OVER.bare);
      slots.forEach((slot, at) => {
        const to = GL.Scene.filamentColour(project.colours, slot);
        for (let level = 1; level <= 4; level += 1) put(5 * at + level, own.map((c, axis) => c + ((to[axis] - c) * level) / 4), OVER.covered);
      });
      if (!open.palettes.has(part)) open.palettes.set(part, renderer.palette(1));
      renderer.setPalette(open.palettes.get(part), colours);
    },

    dropSprays(open) {
      const { renderer } = this.stage;
      for (const block of open.sprays.values()) renderer.drop(block);
      for (const palette of open.palettes.values()) renderer.drop(palette);
      open.sprays.clear();
      open.palettes.clear();
    },

    // Escape while "Airbrush" or "Spread" is held: the paint as it was
    // before the press, and no step of the history
    // (`airbrush_cancel_pending`, `on_spread_escape`). True when one was held.
    cancelHeld() {
      const { stroke } = this;
      if (!stroke || !stroke.air) return this.cancelSpread();
      this.stroke = null;
      this.queue(() => this.send({ op: 'spray_cancel' }).then(() => this.placeCursor()));
      return true;
    },

    cancelSpread() {
      const stroke = this.stroke;
      if (!stroke || !stroke.spread) return false;
      stroke.cancelled = true;
      this.stroke = null;
      this.queue(() => this.send({ op: 'spread_cancel' }).then(() => this.placeCursor()));
      return true;
    },

    // What "Spread" is set to, kept from one start of the app to the next
    // (`load_spread_settings`).
    spreadSettings() {
      const speed = parseInt(Prefs.get('spread_paint_speed'), 10);
      const farthest = parseFloat(Prefs.get('spread_paint_max_radius'));
      return {
        speed: Number.isFinite(speed) ? Math.min(SPREAD.speeds.length - 1, Math.max(0, speed)) : 2,
        farthest: Number.isFinite(farthest) ? Math.min(SPREAD.farthest, Math.max(0, farthest)) : 0,
        fromSeed: Prefs.get('spread_paint_relative_to_seed') === 'true',
        keep: Prefs.get('spread_paint_keep_existing') === 'true',
      };
    },

    // Whether the object painted is under a pixel of the view.
    over(x, y) {
      const open = this.open;
      const data = this.host.data();
      const placing = data && data.placings.find((one) => one.id === open.copy);
      if (!placing || !open.base) return false;
      const r = this.stage.renderer;
      const frame = this.stage.matrices();
      const plane = this.clipPlane();
      return r.pick(x, y, frame.projection, (projection) => {
        r.drawMesh(open.base, { view: frame.view, projection }, placing.matrix, { tint: GL.Renderer.pickColour(1), clip: plane ? [...plane.normal, plane.offset] : null, emission: 10 });
      }) !== 0;
    },

    // The pointer's way from where it last painted to (x, y), a pixel at a
    // time, the newest first (`get_projected_mouse_positions`), held to a
    // line across or down with "Horizontal" or "Vertical".
    drag(x, y) {
      const stroke = this.stroke;
      if (!stroke || !this.open) return;
      // A spread stays where it began.
      if (stroke.spread) { this.pointer = [x, y]; this.placeCursor(); return; }
      if (stroke.air) {
        this.pointer = [x, y];
        if (stroke.fill) { this.moveFill(stroke, x, y); return; }
        this.queue(() => this.send({ op: 'spray_move', ray: this.rayAt(x, y), t: performance.now() / 1000 }), true);
        return;
      }
      const s = this.settings(this.open.kind);
      if (['circle', 'sphere', 'triangle', 'height'].includes(s.tool)) {
        if (s.vertical) x = stroke.first[0];
        else if (s.horizontal) y = stroke.first[1];
      }
      this.pointer = [x, y];
      this.placeCursor();
      this.queue(() => {
        const [fx, fy] = stroke.from;
        const steps = Math.floor(Math.hypot(x - fx, y - fy));
        const rays = [this.rayAt(x, y)];
        for (let step = 1; step <= steps; step += 1) {
          const k = step / (steps + 1);
          rays.push(this.rayAt(x + (fx - x) * k, y + (fy - y) * k));
        }
        if (steps > 0) rays.push(this.rayAt(fx, fy));
        stroke.from = [x, y];
        return this.send({ op: 'paint', rays, state: stroke.state }).then((answer) => {
          if (answer && answer.hit) stroke.painted = true;
        });
      }, true);
    },

    // The button is let go: the stroke goes into the model as one step.
    release() {
      const stroke = this.stroke;
      if (!stroke) return;
      this.stroke = null;
      this.placeCursor();
      if (stroke.air) { this.queue(() => (stroke.painted ? this.bake(stroke.fill ? 'spray_fill_end' : 'spray_end') : null)); return; }
      this.queue(() => this.send({ op: 'commit', name: stroke.name, state: stroke.state }).then(() => this.panel()));
    },

    // Ctrl with the wheel sizes the brush (or the angle, the height, the
    // gap's area), Alt with the wheel moves the section view
    // (`GLGizmoPainterBase::gizmo_event`, `MouseWheelUp` / `Down`). True
    // when taken.
    wheel(event) {
      const open = this.open;
      if (!open || !open.ready) return false;
      const up = event.deltaY < 0;
      const s = this.settings(open.kind);
      // While a spread is held the wheel is the view's.
      if (this.stroke && this.stroke.spread) return false;
      if (event.ctrlKey || event.metaKey) {
        const step = (limits, key) => { s[key] = Math.round(Math.min(limits.max, Math.max(limits.min, s[key] + (up ? limits.step : -limits.step))) * 100) / 100; };
        if (s.tool === 'height') step(HEIGHT, 'height');
        else if (s.tool === 'circle' || s.tool === 'sphere') step(RADIUS, 'radius');
        else if (s.tool === 'airbrush') {
          if (this.stroke) return true;
          const air = this.air();
          air.radius = Math.min(AIR.radius.max, Math.max(AIR.radius.min, up ? air.radius * 1.1 : air.radius / 1.1));
          this.keepAir();
        }
        else if (s.tool === 'fill') {
          step(ANGLE, 'angle');
          if (this.pointer) this.queue(() => this.send({ op: 'hover', ray: this.rayAt(...this.pointer), force: true }));
        } else if (s.tool === 'spread') {
          if (s.edge) step(ANGLE, 'angle');
        } else if (s.tool === 'gap') {
          step(GAP, 'gap');
          this.gapChanged();
        } else return true;
        this.panel();
        this.placeCursor();
        this.stage.frame();
        return true;
      }
      if (event.altKey) {
        this.setClip(Math.min(1, Math.max(0, s.clip + (up ? 0.01 : -0.01))));
        return true;
      }
      return false;
    },

    // ---- keys ----

    // A key while the tool is open: the tool's own first
    // (`GLGizmosManager::on_key`). True when taken.
    key(event) {
      const open = this.open;
      if (!open || event.ctrlKey || event.metaKey || event.altKey) return false;
      const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
      const kind = KINDS[open.kind];
      if (kind.keys[key] && !event.shiftKey) { this.setTool(kind.keys[key]); return true; }
      // The colour gizmo's filaments by their numbers: 1 to 9, and 1 then 0
      // to 6 within half a second for 10 to 16.
      if (open.kind === 'color' && /^[0-9]$/.test(key)) {
        const digit = Number(key);
        const now = performance.now();
        let filament = digit;
        if (this.lastOne && now - this.lastOne < 500 && digit <= 6) filament = 10 + digit;
        this.lastOne = digit === 1 ? now : 0;
        if (filament >= 1 && filament <= this.host.filamentCount()) {
          this.settings('color').filament = filament;
          this.panel();
        }
        return true;
      }
      return false;
    },

    // ---- the panel ----

    setTool(tool) {
      const open = this.open;
      if (!open) return;
      const s = this.settings(open.kind);
      if (s.tool === tool) return;
      const wasGap = s.tool === 'gap';
      s.tool = tool;
      // The marks of a fill go with the tool (`seed_fill_unselect_all_triangles`).
      this.queue(() => this.send({ op: 'unmark' }));
      if (wasGap || tool === 'gap') this.gapChanged();
      this.setBand([]);
      this.panel();
      this.placeCursor();
    },

    gapChanged() {
      const open = this.open;
      if (!open) return;
      const s = this.settings(open.kind);
      this.queue(() => this.send({ op: 'gap', area: s.tool === 'gap' ? s.gap : null }));
    },

    panelNode: null,

    // The tool's panel, under the toolbar where the other tools' fields
    // are.
    panel() {
      const open = this.open;
      const { el } = this.host;
      if (!this.panelNode) {
        this.panelNode = el('div', { className: 'edit-panel overlay paint-panel', id: 'paint-panel', hidden: true });
        this.host.stageNode.append(this.panelNode);
      }
      const node = this.panelNode;
      if (!open) { node.hidden = true; return; }
      node.hidden = false;
      const kind = KINDS[open.kind];
      const s = this.settings(open.kind);
      const rows = [GL.panels.head(kind.name)];
      if (open.kind === 'texture') {
        rows.push(...GL.texturer.layers(open));
        if (!open.ready) { node.replaceChildren(...rows); return; }
        rows.push(el('hr', {}));
      }
      const field = (label, limits, key, unit, changed, { title = '', off = false, dim = false, of = s } = {}) => {
        const range = el('input', { type: 'range', min: String(limits.min), max: String(limits.max), step: String(limits.step / 4), value: String(of[key]) });
        range.setAttribute('aria-label', label);
        const number = el('input', { type: 'number', min: String(limits.min), max: String(limits.max), step: String(limits.step), value: String(Math.round(of[key] * 100) / 100) });
        number.setAttribute('aria-label', label);
        const set = (value) => {
          if (!Number.isFinite(value)) return;
          of[key] = Math.min(limits.max, Math.max(limits.min, value));
          range.value = String(of[key]);
          number.value = String(Math.round(of[key] * 100) / 100);
          this.placeCursor();
          if (changed) changed();
          this.stage.frame();
        };
        range.addEventListener('input', () => set(Number(range.value)));
        number.addEventListener('change', () => set(Number(number.value)));
        range.disabled = off;
        number.disabled = off;
        return el('div', { className: `paint-row${off || dim ? ' dim' : ''}`, title }, el('span', { className: 'edit-label', textContent: label }), el('span', { className: 'paint-slide' }, range, el('span', { className: 'unit' }, number, unit ? ` ${unit}` : '')));
      };
      const check = (label, key, changed, title = '') => {
        const box = el('input', { type: 'checkbox', checked: Boolean(s[key]) });
        box.addEventListener('change', () => { s[key] = box.checked; if (changed) changed(); this.stage.frame(); });
        const label_ = el('label', { className: 'edit-check', title }, box, ` ${label}`);
        return label_;
      };
      // The colour gizmo's filaments, by colour and number.
      if (open.kind === 'color') {
        const count = this.host.filamentCount();
        const swatches = el('div', { className: 'paint-filaments', role: 'radiogroup' });
        swatches.setAttribute('aria-label', t('Filaments'));
        for (let filament = 1; filament <= count; filament += 1) {
          const button = this.swatch(filament, String(filament));
          button.setAttribute('aria-pressed', String(s.filament === filament));
          button.title = filament <= 9 ? `${t('Shortcut Key ')}${filament}` : fmt(t('Filament %d'), filament);
          button.addEventListener('click', () => { s.filament = filament; this.panel(); });
          swatches.append(button);
        }
        rows.push(el('div', { className: 'paint-row' }, el('span', { className: 'edit-label', textContent: t('Filaments') }), swatches));
        rows.push(el('p', { className: 'edit-hint', textContent: `${t('Selected filament')} ${s.filament} ${fmt(t('/ %d'), count)}` }));
      }
      // The tools, as icon buttons.
      const tools = el('div', { className: 'paint-tools', role: 'radiogroup' });
      tools.setAttribute('aria-label', kind.shape);
      for (const tool of kind.tools) {
        const button = el('button', { type: 'button', className: 'icon tool', title: TOOL_TIPS[tool] || TOOL_NAMES[tool] });
        button.setAttribute('aria-label', TOOL_NAMES[tool]);
        button.setAttribute('aria-pressed', String(s.tool === tool));
        button.append(svg(ICON[tool === 'fill' ? 'fill' : tool]));
        button.addEventListener('click', () => this.setTool(tool));
        tools.append(button);
      }
      rows.push(el('div', { className: 'paint-row' }, el('span', { className: 'edit-label', textContent: kind.shape }), tools));
      if (open.kind === 'supports') {
        rows.push(check(t('On overhangs only'), 'overhangs', null, fmt(t('Allows painting only on facets selected by: "%1%"'), t('Threshold Angle'))));
        // One at a time.
        for (const [state, spots] of Object.entries(SPOTS)) {
          const box = el('input', { type: 'checkbox', checked: s.spots === Number(state) });
          box.setAttribute('aria-label', spots.name);
          box.addEventListener('change', () => { s.spots = box.checked ? Number(state) : 0; this.panel(); });
          rows.push(el('label', { className: 'edit-check', title: spots.title }, box, ` ${spots.name}`));
        }
      }
      if (s.tool === 'circle' || s.tool === 'sphere') {
        rows.push(field(kind.size, RADIUS, 'radius', 'mm'));
      } else if (s.tool === 'height') {
        rows.push(field(t('Height range'), HEIGHT, 'height', 'mm'));
      } else if (s.tool === 'fill') {
        if (open.kind === 'color') rows.push(check(t('Edge detection'), 'edge', () => this.panel()));
        if (open.kind !== 'color' || s.edge) rows.push(field(t('Smart fill angle'), ANGLE, 'angle', '°', () => this.queue(() => this.send({ op: 'unmark' }))));
      } else if (s.tool === 'spread') {
        rows.push(...this.spreadRows(field, check));
      } else if (s.tool === 'airbrush') {
        rows.push(...this.airRows(field));
      } else if (s.tool === 'gap') {
        rows.push(field(t('Gap area'), GAP, 'gap', 'mm²', () => this.gapChanged()));
      }
      if (open.kind === 'supports') {
        const rule = open.rule || { source: '', rule: '', by_overlap: false };
        const simulates = this.simulates();
        const tip = (text) => `${text}\n\n${rule.source}\n\n${rule.rule}`;
        const whole = (key) => () => { s[key] = Math.round(s[key]); this.thresholds(open); };
        rows.push(
          field(t('Threshold Angle'), THRESHOLD_ANGLE, 'threshold', '°', whole('threshold'), { off: simulates,
            title: tip(t("The support threshold angle (support_threshold_angle). 0 means: normal supports use the threshold overlap, tree supports 30°. Faces get the tint the automatic supports' layer rule gives this value.")) }),
          field(t('Threshold Overlap'), THRESHOLD_OVERLAP, 'overlap', '%', whole('overlap'), { off: simulates, dim: !rule.by_overlap,
            title: tip(t('The support threshold overlap (support_threshold_overlap), in percent of the outer wall width. Only used by normal supports when the threshold angle is 0.')) }));
        const box = el('input', { type: 'checkbox', checked: simulates });
        box.setAttribute('aria-label', t('Simulate Auto Supports'));
        box.addEventListener('change', async () => {
          try {
            await Prefs.set('support_paint_highlight_mode', box.checked ? 'auto' : 'angle');
          } catch (error) {
            this.host.say(error.message, true);
          }
          this.thresholds(open);
        });
        rows.push(
          el('label', { className: 'edit-check', title: tip(t('Use the support settings in effect for this object (its own override, else the process) and follow them when they change. Off, the threshold angle and overlap above are free preview values.')) }, box, ` ${t('Simulate Auto Supports')}`),
          el('p', { className: 'edit-hint', textContent: rule.source }),
          ...this.layerRows(field));
      }
      // "Vertical" and "Horizontal" hold a drag to a line: the colour
      // gizmo's for every tool, the support gizmo's for its brushes, the
      // seam gizmo's "Vertical" alone.
      if ((open.kind === 'color' && !['spread', 'airbrush'].includes(s.tool)) || (open.kind === 'supports' && ['circle', 'sphere'].includes(s.tool))) {
        rows.push(el('div', { className: 'paint-checks' },
          check(t('Vertical'), 'vertical', () => { if (s.vertical) s.horizontal = false; this.panel(); }),
          check(t('Horizontal'), 'horizontal', () => { if (s.horizontal) s.vertical = false; this.panel(); })));
      } else if (open.kind === 'seam') {
        rows.push(check(t('Vertical'), 'vertical'));
      }
      // "Section view", or "Reset direction" once it cuts.
      if (s.tool !== 'gap') {
        const clip = { min: 0, max: 1, step: 0.01 };
        const row = field(t('Section view'), clip, 'clip', '', () => this.setClip(s.clip));
        if (s.clip > 0) {
          const reset = el('button', { type: 'button', className: 'quiet', textContent: t('Reset direction') });
          reset.addEventListener('click', () => { s.clipNormal = null; this.setClip(s.clip); });
          row.firstChild.replaceWith(reset);
        }
        rows.push(row);
      }
      if (open.kind === 'seam') rows.push(this.autoSection(field, check));
      // What the buttons and keys do (`show_tooltip_information`).
      const help = el('div', { className: 'paint-help' });
      for (const [keys, what] of { spread: SPREAD_ROWS, airbrush: this.filling() ? AIR_ROWS.filter((row, at) => at > 1) : AIR_ROWS }[s.tool] || (s.spots ? [[t('Left mouse button'), SPOTS[s.spots].name], [t('Right mouse button'), t('Erase')], ...kind.rows.slice(2)] : kind.rows)) help.append(el('span', { className: 'paint-key', textContent: keys }), el('span', { textContent: what }));
      rows.push(help);
      const foot = el('div', { className: 'paint-foot' });
      if (s.tool === 'gap') {
        const perform = el('button', { type: 'button', textContent: t('Perform') });
        perform.addEventListener('click', () => this.queue(() => this.send({ op: 'gap_fill', area: s.gap, name: open.kind === 'color' ? 'Gap fill' : 'Reset selection' })));
        foot.append(perform);
      }
      if (open.kind === 'color') rows.push(...this.remapRows(open));
      const erase = el('button', { type: 'button', textContent: t('Erase all painting') });
      erase.disabled = !open.states.length;
      if (open.kind === 'texture') rows.push(...GL.texturer.foot(open));
      erase.addEventListener('click', () => this.queue(() => this.send({ op: 'erase_all', name: 'Reset selection' }).then(() => this.panel())));
      foot.append(erase);
      if (open.kind !== 'texture') rows.push(foot);
      // Fuzzy skin off for the object: what is painted will not take
      // effect, and the link turns it on for the object alone.
      if (open.kind === 'fuzzy_skin' && open.fuzzyOff) {
        const enable = el('button', { type: 'button', className: 'link', textContent: t('Enable painted fuzzy skin for this object') });
        enable.addEventListener('click', () => this.queue(() => this.enableFuzzy()));
        rows.push(el('p', { className: 'warn', textContent: t('Warning: Fuzzy skin is disabled, painted fuzzy skin will not take effect!') }), enable);
      }
      const focused = node.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') : null;
      node.replaceChildren(...rows);
      this.airStatus();
      if (focused) {
        const again = [...node.querySelectorAll('[aria-label]')].find((one) => one.getAttribute('aria-label') === focused);
        if (again) again.focus();
      }
    },

    // A filament's square, with a number on it.
    swatch(filament, text) {
      const { el } = this.host;
      const colour = GL.Scene.filamentColour(this.host.project().colours, filament).map((c) => Math.round(c * 255));
      const button = el('button', { type: 'button', className: 'paint-filament', textContent: text });
      button.style.setProperty('--swatch', `rgb(${colour.join(',')})`);
      // Black or white figures, whichever reads on the colour.
      button.classList.toggle('on-light', 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2] > 140);
      return button;
    },

    // "Remap filaments" (GLGizmoMmuSegmentation.cpp
    // `render_filament_remap_ui`): the filaments the object is painted with
    // and prints in, each a square of its colour with the number of the one
    // it is to become, whose colour is in its corner; pressed, the list of
    // the project's to choose from.
    remapRows(open) {
      const { el } = this.host;
      const toggle = el('button', { type: 'button', className: 'quiet', textContent: t('Remap filaments') });
      toggle.setAttribute('aria-expanded', String(Boolean(open.remap)));
      toggle.addEventListener('click', () => { open.remap = open.remap ? null : new Map(); this.panel(); });
      if (!open.remap) return [toggle];
      const count = this.host.filamentCount();
      const project = this.host.project();
      const names = this.host.filamentNames();
      const name = (filament) => `${filament}  ${names[filament - 1] || fmt(t('Filament %d'), filament)}`;
      const css = (filament) => `rgb(${GL.Scene.filamentColour(project.colours, filament).map((c) => Math.round(c * 255)).join(',')})`;
      const used = [...new Set([...open.filaments, ...open.states])].filter((filament) => filament > 0 && filament <= count).sort((a, b) => a - b);
      const squares = el('div', { className: 'paint-filaments' });
      for (const from of used) {
        const to = open.remap.get(from) || from;
        const button = this.swatch(from, String(to));
        button.title = to === from ? name(from) : `${name(from)} → ${name(to)}`;
        button.setAttribute('aria-label', button.title);
        button.setAttribute('aria-haspopup', 'menu');
        if (to !== from) {
          button.classList.add('to-other');
          button.style.setProperty('--other', css(to));
        }
        button.addEventListener('click', () => {
          const box = button.getBoundingClientRect();
          this.host.menu(box.left, box.bottom + 4, Array.from({ length: count }, (_, at) => [name(at + 1), () => {
            if (at + 1 === from) open.remap.delete(from);
            else open.remap.set(from, at + 1);
            this.panel();
          }, { checked: to === at + 1, swatch: css(at + 1) }]));
        });
        squares.append(button);
      }
      const go = el('button', { type: 'button', textContent: t('Remap'), disabled: !open.remap.size });
      go.addEventListener('click', () => this.queue(async () => {
        await this.send({ op: 'remap', map: [...open.remap] });
        await this.body(open);
        if (this.open !== open) return;
        open.remap = new Map();
        this.panel();
      }));
      const cancel = el('button', { type: 'button', className: 'quiet', textContent: t('Cancel'), disabled: !open.remap.size });
      cancel.addEventListener('click', () => { open.remap = new Map(); this.panel(); });
      return [toggle, el('div', { className: 'paint-remap' }, squares, el('div', { className: 'paint-foot' }, go, cancel))];
    },

    // "Spread"'s fields (GLGizmoMmuSegmentation.cpp, the SpreadPaintIcon
    // branch of `on_render_input_window`).
    spreadRows(field, check) {
      const { el } = this.host;
      const s = this.settings('color');
      const kept = this.spreadSettings();
      const set = (key, value) => { Prefs.set(key, String(value)).catch((error) => this.host.say(error.message, true)); };
      const row = (label, control, title = '') => el('div', { className: 'paint-row', title }, el('span', { className: 'edit-label', textContent: label }), control);
      const box = (label, on, key, title) => {
        const input = el('input', { type: 'checkbox', checked: on });
        input.addEventListener('change', () => set(key, input.checked));
        return el('label', { className: 'edit-check', title }, input, ` ${label}`);
      };
      const speed = el('input', { type: 'range', min: '0', max: String(SPREAD_STOPS.length - 1), step: '1', value: String(kept.speed) });
      speed.setAttribute('aria-label', t('Spread speed'));
      const stop = el('span', { className: 'paint-stop' });
      const say = () => {
        stop.textContent = SPREAD_STOPS[Number(speed.value)];
        speed.setAttribute('aria-valuetext', stop.textContent);
      };
      say();
      speed.addEventListener('input', say);
      speed.addEventListener('change', () => set('spread_paint_speed', speed.value));
      // Nothing in the field, or 0, is no limit.
      const farthest = el('input', { type: 'number', min: '0', max: String(SPREAD.farthest), step: '0.1', value: kept.farthest ? String(kept.farthest) : '', placeholder: t('Unlimited') });
      farthest.setAttribute('aria-label', t('Max radius'));
      farthest.addEventListener('change', () => {
        const value = Math.min(SPREAD.farthest, Math.max(0, Number(farthest.value) || 0));
        farthest.value = value ? String(value) : '';
        set('spread_paint_max_radius', value);
      });
      const rows = [
        row(t('Spread speed'), el('span', { className: 'paint-slide' }, speed, stop)),
        row(t('Max radius'), el('span', { className: 'unit paint-far' }, farthest, ` ${t('mm')}`), t('How far the colour can spread from where you pressed, measured over the surface. 0 means no limit.')),
        check(t('Edge detection'), 'edge', () => this.panel()),
      ];
      if (s.edge) {
        rows.push(field(t('Smart fill angle'), ANGLE, 'angle', '°'),
          box(t('Relative to seed'), kept.fromSeed, 'spread_paint_relative_to_seed', t('Measure the angle limit against the face you pressed on instead of against each neighbouring face, so the colour stays on surfaces that face about the same way.')));
      }
      rows.push(box(t('Keep existing paint'), kept.keep, 'spread_paint_keep_existing', t('Only paint unpainted areas and leave other colours as they are. Faces painted completely in another colour stop the spread; a painted line thinner than one mesh triangle does not.')));
      return rows;
    },

    // How wide the brush is and how soft its rim, for a spray and for a
    // gradient or a pattern under it.
    brushRows(field, soft = false) {
      const row = (label, key, unit, title) => {
        const node = field(label, AIR[key], key, unit, null, { title, of: this.air() });
        node.addEventListener('change', () => this.keepAir());
        return node;
      };
      const rows = [row(t('Hardness'), 'hardness', '', t('How sharp the edge of the spray is: 0 fades out from the centre, 1 is an even disc.'))];
      // A radial gradient is as wide as its drag.
      if (!soft) rows.unshift(row(t('Radius'), 'radius', 'mm', ''));
      return rows;
    },

    // "Airbrush"'s fields (`airbrush_render_panel`): how it sprays, then what
    // it is baked with, which bakes the object again once let go.
    airRows(field) {
      const { open } = this;
      const { el } = this.host;
      const air = this.air();
      const slide = (label, key, unit, title, bakes) => {
        const row = field(label, AIR[key], key, unit, null, { title, of: air });
        row.addEventListener('change', () => { if (bakes) { this.rebake(); this.panel(); } else this.keepAir(); });
        return row;
      };
      const short = (value) => String(Number(value.toPrecision(2)));
      const { printer } = open;
      const nozzle = air.nozzle > 0 ? air.nozzle : printer > 0 ? printer : 0.4;
      // What a nozzle prints cleanly on walls (`airbrush_floors_for_nozzle`).
      const clean = Math.max(0.1, 1.5 * nozzle);
      const tips = [fmt(t('Speck size, on every face. A %1% mm nozzle prints specks of about %2% mm or more cleanly; finer specks may merge or pit the surface.'), short(nozzle), clean.toFixed(2))];
      if (air.nozzle > 0 && printer > 0 && Math.abs(air.nozzle - printer) > 1e-3) tips.push(fmt(t('Painted for a %1% mm nozzle; the selected printer has %2% mm.'), short(air.nozzle), short(printer)));

      const choose = el('select', {});
      choose.setAttribute('aria-label', t('Printer Nozzle Diameter'));
      const known = NOZZLES.find((one) => Math.abs(one - air.nozzle) < 1e-4);
      const custom = air.nozzle > 0 && known === undefined;
      choose.append(el('option', { value: 'auto', textContent: printer > 0 ? fmt(t('Auto (%1% mm)'), short(printer)) : t('Auto'), selected: !(air.nozzle > 0) }));
      for (const one of NOZZLES) choose.append(el('option', { value: String(one), textContent: `${one} ${t('mm')}`, selected: one === known }));
      choose.append(el('option', { value: 'custom', textContent: t('Custom'), selected: custom || this.customNozzle }));
      choose.addEventListener('change', () => {
        this.customNozzle = choose.value === 'custom';
        air.nozzle = choose.value === 'auto' ? 0 : choose.value === 'custom' ? nozzle : Number(choose.value);
        this.rebake();
        this.panel();
      });
      const set = (key, value) => {
        if (!Number.isFinite(value)) return;
        air[key] = Math.min(AIR[key].max, Math.max(AIR[key].min, value));
        this.rebake();
        this.panel();
      };
      const picks = el('span', { className: 'paint-pick' }, choose);
      if (custom || (this.customNozzle && air.nozzle > 0)) {
        const own = el('input', { type: 'number', min: String(AIR.nozzle.min), max: String(AIR.nozzle.max), step: '0.05', value: String(air.nozzle) });
        own.setAttribute('aria-label', t('Custom'));
        own.addEventListener('change', () => set('nozzle', Number(own.value) || nozzle));
        picks.append(el('span', { className: 'unit' }, own, ` ${t('mm')}`));
      }
      const mix = el('input', { type: 'checkbox', checked: air.mix });
      mix.addEventListener('change', () => { air.mix = mix.checked; this.rebake(); });
      const seed = el('input', { type: 'number', min: String(AIR.seed.min), max: String(AIR.seed.max), step: '1', value: String(air.seed) });
      seed.setAttribute('aria-label', t('Seed'));
      seed.addEventListener('change', () => set('seed', Math.round(Number(seed.value))));
      const button = (label, title, go) => {
        const node = el('button', { type: 'button', textContent: label, title });
        node.addEventListener('click', go);
        return node;
      };
      const rows = [
        this.modeRow(),
        ...(this.filling() ? this.fillRows(field) : [...this.brushRows(field),
          slide(t('Flow'), 'flow', '%', t('How much colour one pass lays down. Holding still or going over an area again builds it up.'))]),
        el('hr', {}),
        slide(t('Grain'), 'grain', 'mm', tips.join('\n'), true),
      ];
      if (air.grain < clean - 1e-3) rows.push(el('p', { className: 'warn', textContent: fmt(t('Finer than a %1% mm nozzle prints cleanly'), short(nozzle)) }));
      rows.push(
        el('div', { className: 'paint-row', title: t('The nozzle the grain is chosen for. Auto uses the selected printer. Pick another diameter when you paint the model for a different printer; it is saved with the part. Slicing always uses the real nozzle and warns when the grain is finer than it prints.') },
          el('span', { className: 'edit-label', textContent: t('Printer Nozzle Diameter') }), picks),
        el('label', { className: 'edit-check', title: t('Smooth fades on walls and slopes print as layer-alternating mixed filaments (25/50/75%) when the project has matching ones. Tops and bottoms always get specks only.') }, mix, ` ${t('Mix steps on walls')}`),
        el('div', { className: 'paint-row' }, el('span', { className: 'edit-label', textContent: t('Seed') }),
          el('span', { className: 'paint-pick' }, el('span', { className: 'unit' }, seed), button(t('Reroll'), t('A new random pattern of specks for the same spray.'), () => set('seed', 1 + Math.floor(Math.random() * AIR.seed.max))))));
      const state = open.air || {};
      if (state.stuck) {
        rows.push(el('p', { className: 'warn', textContent: state.stuck === 'mesh' ? t("This part's mesh changed since its last airbrush bake.") : t("This part's paint was edited in an older version, so the bake cannot keep those edits.") }));
      }
      if (state.stuck || state.touched) {
        const foot = el('div', { className: 'paint-foot' }, button(t('Reset to spray'), state.stuck
          ? t('Bake the spray again. Edits made with other tools where the spray reaches are replaced; edits elsewhere stay.')
          : t('Edits made with other tools (fill, brush, eraser...) where the spray reaches are kept when the spray is baked; only new spray strokes go on top of them. This bakes the spray again and replaces those edits; edits elsewhere stay.'),
        () => this.queue(() => this.bake('spray_reset'))));
        if (state.stuck) foot.append(button(t('Discard spray'), t('Drop the spray that has not been baked yet and leave the paint as it is.'), () => this.queue(() => this.send({ op: 'spray_cancel' }).then(() => this.panel()))));
        rows.push(foot);
      }
      rows.push(el('div', { className: 'paint-status', role: 'status' }));
      if (!open.cost && !open.costing && open.ready) this.cost(open);
      return rows;
    },

    // "Auto-paint seam" (GLGizmoSeam.cpp `render_auto_paint_section`).
    autoSection(field, check) {
      const open = this.open;
      const { el } = this.host;
      const s = this.settings('seam');
      const mode = el('select', { title: t('Where the seam goes, as with the Aligned seam positions: Aligned hides it in the least visible place, the others prefer that side of the bed.') });
      mode.setAttribute('aria-label', t('Mode'));
      for (const [key, name] of SEAM_MODES) mode.append(el('option', { value: key, textContent: name, selected: key === s.mode }));
      mode.addEventListener('change', () => { s.mode = mode.value; });
      const choice = (replace, label, title) => {
        const radio = el('input', { type: 'radio', name: 'seam-auto-paint', checked: s.replace === replace });
        radio.setAttribute('aria-label', label);
        radio.addEventListener('change', () => { s.replace = replace; });
        return el('label', { className: 'edit-check', title }, radio, ` ${label}`);
      };
      const go = el('button', { type: 'button', textContent: open.auto ? t('Cancel') : t('Auto-paint'), disabled: !open.ready,
        title: t("Paint seam enforcers where the slicer would put the seam in this mode. The object's own seam settings are not changed. Uses the sliced plate when it is up to date, otherwise slices the object's walls in the background.") });
      go.addEventListener('click', () => this.autoPaint());
      const section = el('div', { className: 'paint-auto', role: 'group' },
        el('h4', { textContent: t('Auto-paint seam') }),
        el('div', { className: 'paint-row' }, el('span', { className: 'edit-label', textContent: t('Mode') }), mode),
        check(t('Prefer part joints'), 'joints', null, t('Put the seam on the line where two parts of the object, or two touching objects, meet.')),
        check(t('Automatic strip width'), 'autoStrip', () => this.panel(), fmt(t('Paint a strip twice as wide as the outer wall line (%1$.2f mm).'), 2 * (s.line || 0))));
      section.setAttribute('aria-label', t('Auto-paint seam'));
      if (s.autoStrip === false) section.append(field(t('Strip width'), STRIP, 'strip', 'mm'));
      section.append(
        el('div', { className: 'paint-checks', role: 'radiogroup' },
          choice(true, t('Replace existing paint'), t('Erase all seam painting of the object (enforcers and blockers) first.')),
          choice(false, t('Add to existing'), t('Keep the existing painting; the seams are placed as the slicer would place them with it.'))),
        el('div', { className: 'paint-foot' }, go));
      return section;
    },

    // ---- the section view ----

    // The plane that cuts the object at `ratio` of its depth seen from the
    // camera (ObjectClipper::set_position_by_ratio): its normal toward the
    // camera, kept while the ratio moves, from the far side of the copy's
    // bounding sphere (ratio 1) to its near side (ratio 0, nothing cut).
    setClip(ratio) {
      const open = this.open;
      if (!open) return;
      const s = this.settings(open.kind);
      s.clip = ratio;
      // One section at a time: a layer's goes.
      if (ratio > 0 && s.layer) this.setLayer(0);
      if (ratio > 0 && !s.clipNormal) s.clipNormal = M.scale(this.stage.camera.forward, -1);
      if (ratio === 0) s.clipNormal = null;
      this.panel();
      this.stage.frame();
    },

    // The section the tool cuts its copy by, for the Mesh Boolean tool
    // opened straight from this one (the two share the reference's
    // `ObjectClipper`): { copy, plane }, or null.
    section() {
      const plane = this.clipPlane();
      return plane ? { copy: this.open.copy, plane } : null;
    },

    clipPlane() {
      const open = this.open;
      if (!open) return null;
      const s = this.settings(open.kind);
      if (open.layers && s.layer) return { normal: [0, 0, 1], offset: open.layers.tops[s.layer - 1] };
      if (!(s.clip > 0) || !s.clipNormal) return null;
      const data = this.host.data();
      const placing = data.placings.find((one) => one.id === open.copy);
      if (!placing || !placing.box) return null;
      const centre = M.centre(placing.box);
      const radius = M.length(M.sub(placing.box[1], placing.box[0])) / 2;
      const offset = M.dot(s.clipNormal, centre) + radius - s.clip * 2 * radius;
      return { normal: s.clipNormal, offset };
    },

    // ---- drawing ----

    draw(frame) {
      const open = this.open;
      if (!open || !open.base) return;
      const data = this.host.data();
      const placing = data && data.placings.find((one) => one.id === open.copy);
      if (!placing) return;
      // Another colour set or theme was chosen.
      if (open.set && open.set !== GL.colours()) this.colours();
      const r = this.stage.renderer;
      const gl = r.gl;
      const s = this.settings(open.kind);
      const plane = this.clipPlane();
      const clip = plane ? [...plane.normal, plane.offset] : null;
      // TriangleSelectorPatch: the object's own triangles, grey but for the
      // colour gizmo, where each part is its filament's colour.
      const { layers } = open;
      const held = open.kind === 'supports' && !layers ? this.heldUnder() : 0;
      const slope = held > 0 ? -Math.cos((held * Math.PI) / 180) : null;
      r.drawMesh(open.base, frame, placing.matrix, { palette: open.palette, tint: open.kind === 'color' ? [0, 0, 0, -1] : NEUTRAL, clip, slope });
      // The paint over them, a hair in front.
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(-1, -2);
      for (const block of open.blocks.values()) r.drawMesh(block, frame, placing.matrix, { palette: open.palette, clip });
      // What is being sprayed, over the paint.
      if (open.sprays.size) {
        r.blend(true);
        for (const [key, block] of open.sprays) r.drawMesh(block, frame, placing.matrix, { palette: open.palettes.get(Number(key.split(':')[0])), clip });
        r.blend(false);
      }
      // What supports would hold up and what they leave, over all of it.
      if (layers && layers.mesh) {
        gl.polygonOffset(-2, -4);
        r.blend(true);
        r.drawMesh(layers.mesh, frame, placing.matrix, { palette: layers.palette, clip });
        r.blend(false);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);
      // One layer's, on the cut.
      if (layers && layers.cut && s.layer) {
        r.blend(true);
        r.drawMesh(layers.cut, frame, placing.matrix, { palette: layers.palette });
        r.blend(false);
      }
      if (open.kind === 'texture') GL.unwrapper.draw3d(frame, placing.matrix);
      if (open.kind === 'texture' && GL.unwrapper.marking) return;
      this.drawCursor(frame);
    },

    shapes: null,

    dropShapes() {
      if (!this.shapes) return;
      const r = this.stage.renderer;
      r.drop(this.shapes.sphere);
      if (this.shapes.band) r.drop(this.shapes.band);
      this.shapes = null;
    },

    sphere() {
      if (!this.shapes) this.shapes = { sphere: null, band: null };
      if (!this.shapes.sphere) {
        // A ball of 1 mm, 16 by 32.
        const points = [];
        const at = (i, j) => {
          const [theta, phi] = [(Math.PI * i) / 16, (2 * Math.PI * j) / 32];
          const p = [Math.sin(theta) * Math.cos(phi), Math.sin(theta) * Math.sin(phi), Math.cos(theta)];
          return [p, p];
        };
        for (let i = 0; i < 16; i += 1) {
          for (let j = 0; j < 32; j += 1) points.push(at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1));
        }
        this.shapes.sphere = this.stage.renderer.meshFromPoints(points);
      }
      return this.shapes.sphere;
    },

    setBand(segments) {
      if (!this.shapes) this.shapes = { sphere: null, band: null };
      if (this.shapes.band) this.stage.renderer.drop(this.shapes.band);
      this.shapes.band = segments && segments.length ? this.stage.renderer.lines(segments.flat(2)) : null;
    },

    // The cursor (`render_cursor`): a sphere at the point under the
    // pointer, the height range's band, or for the circle a ring round the
    // pointer (`cursorNode`).
    drawCursor(frame) {
      const open = this.open;
      const s = this.settings(open.kind);
      const r = this.stage.renderer;
      if (s.tool === 'sphere' && this.hit) {
        const colour = this.stroke ? (this.stroke.state === 0 ? CURSOR.hover : this.stroke.right ? CURSOR.right : s.spots ? [...SPOTS[s.spots].colour.slice(0, 3), 0.25] : CURSOR.left) : CURSOR.hover;
        r.blend(true);
        r.drawMesh(this.sphere(), frame, M.chain(M.translation(...this.hit.point), M.scaling(s.radius, s.radius, s.radius)), { tint: colour });
        r.blend(false);
      }
      // A faint ball of the spray's radius.
      if (s.tool === 'airbrush' && this.filling()) this.drawFill(frame);
      else if (s.tool === 'airbrush' && this.hit) {
        const { radius } = this.air();
        r.blend(true);
        r.drawMesh(this.sphere(), frame, M.chain(M.translation(...this.hit.point), M.scaling(radius, radius, radius)), { tint: [0, 0, 0, 0.18] });
        r.blend(false);
      }
      // How far a spread may go, from where it began.
      const held = this.stroke && this.stroke.spread;
      if (held && held.seed && held.farthest > 0) {
        r.blend(true);
        r.drawMesh(this.sphere(), frame, M.chain(M.translation(...held.seed), M.scaling(held.farthest, held.farthest, held.farthest)), { tint: [0, 0, 0, 0.12] });
        r.blend(false);
      }
      if (s.tool === 'height' && this.shapes && this.shapes.band) {
        r.drawLines(this.shapes.band, M.multiply(frame.projection, frame.view), [1, 1, 1, 1], 1.5);
      }
    },

    cursorNode() {
      if (!this.cursor) {
        this.cursor = this.host.el('div', { className: 'paint-cursor', hidden: true });
        this.host.stageNode.append(this.cursor);
      }
      return this.cursor;
    },

    // The circle cursor: a ring of the brush's size round the pointer
    // (`render_cursor_circle`: the radius times the zoom), shown while the
    // pointer is over the object.
    placeCursor() {
      const node = this.cursorNode();
      const open = this.open;
      const s = open ? this.settings(open.kind) : null;
      const held = this.stroke && this.stroke.spread;
      // Held, "Spread" says how far it is beside the pointer
      // (`render_spread_label`); before that a ring shows where it starts.
      node.classList.toggle('held', Boolean(held));
      node.textContent = held ? `${held.radius.toFixed(1)} ${t('mm')}` : '';
      if (!open || !this.pointer || !['circle', 'spread'].includes(s.tool) || (!this.hit && !this.stroke)) {
        node.hidden = true;
        return;
      }
      const radius = s.tool === 'spread' ? SPREAD.ring : s.radius * this.stage.camera.zoom;
      const box = this.stage.canvas.getBoundingClientRect();
      const stage = this.host.stageNode.getBoundingClientRect();
      node.hidden = false;
      node.style.width = `${2 * radius}px`;
      node.style.height = `${2 * radius}px`;
      node.style.left = `${box.left - stage.left + this.pointer[0] - radius}px`;
      node.style.top = `${box.top - stage.top + this.pointer[1] - radius}px`;
    },

    leave() {
      this.pointer = null;
      this.hit = null;
      this.placeCursor();
      this.stage.frame();
    },
  };

  function svg(path) {
    const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    node.setAttribute('viewBox', '0 0 16 16');
    node.setAttribute('aria-hidden', 'true');
    const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    line.setAttribute('d', path);
    node.append(line);
    return node;
  }

  GL.painter = paint;
})(window.EdgeGL);
