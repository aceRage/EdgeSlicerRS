'use strict';

// "Unwrap (LSCM)" of "Texture displacement" and its pane, the UV Editor
// (UVEditorCanvas.cpp; GLGizmoTextureDisplacement.cpp `run_uv_command`,
// `on_mouse_seam`): where a layer is painted, laid flat over the image it
// takes its relief from. The pieces ("islands") are moved, turned and sized
// there by hand; seams to cut it by are marked on the model.
//
// The pieces are the session's (api/texture/unwrap.rs). It lays them flat
// when the pane first needs them and on "Unwrap", not while one paints.

window.EdgeGL = window.EdgeGL || {};

(function (GL) {
  const M = GL.math;
  const UNWRAPPED = 3;
  const GAP = 12;
  const LEAST = [330, 300];
  const TALL = 550;
  // How near the pointer has to be to a corner or an edge, and how near
  // two pieces stick together, in pixels.
  const REACH = 9;
  const STICK = 12;
  // Above so many triangles their edges are not drawn.
  const FINE = 20000;
  const ANGLES = { from: 5, to: 90 };
  // On the model: a seam, the edge a click would mark, a piece chosen.
  const SEAM = [0.92, 0.13, 0.13, 1];
  const HOT = [1, 0.9, 0.15, 1];
  const PICKED = [1, 0.49, 0.22, 0.45];

  const ICON = {
    height: 'M2.5,3h11v10h-11ZM2.5,11l3.5-4l2.5,2.5l2-2l3,3.5', checker: 'M2.5,2.5h11v11h-11ZM8,2.5v11M2.5,8h11M8,2.5h5.5v5.5h-5.5M2.5,8h5.5v5.5',
    distortion: 'M2.5,2.5h11v11h-11ZM6,2.5c2,4-2,7,0,11M10.5,2.5c-2,4,2,7,0,11', close: 'M3.5,3.5l9,9M12.5,3.5l-9,9',
    island: 'M4,2.5h8l1.5,5l-4,6h-6l-1-5Z', vertex: 'M3.5,12.5l4.5-9l4.5,9ZM6.5,3.5a1.5,1.5,0,1,0,3,0a1.5,1.5,0,1,0,-3,0', edge: 'M3,13l10-10M1.8,13a1.2,1.2,0,1,0,2.4,0a1.2,1.2,0,1,0,-2.4,0M11.8,3a1.2,1.2,0,1,0,2.4,0a1.2,1.2,0,1,0,-2.4,0',
    seams: 'M2.5,2.5h11v11h-11ZM8,1v2.4M8,5.2v2.2M8,9v2.2M8,12.8v2.2', path: 'M2,13a1.3,1.3,0,1,0,2.6,0a1.3,1.3,0,1,0,-2.6,0M4.2,12l3-4l3.4,1l1.6-4.6M11.4,3a1.3,1.3,0,1,0,2.6,0a1.3,1.3,0,1,0,-2.6,0', clear: 'M3.5,3.5l9,9M12.5,3.5l-9,9',
    average: 'M2.5,6h4v4h-4ZM9.5,6h4v4h-4ZM6.8,3.5h2.4M6.8,12.5h2.4', cut: 'M2.5,3h4v10h-4ZM9.5,3h4v10h-4ZM8,1.5v13', join: 'M2.5,4h5.5v8h-5.5ZM8,4h5.5v8h-5.5M5,8h6', unjoin: 'M1.5,4h5v8h-5ZM9.5,4h5v8h-5Z',
    undo: 'M5.5,3l-3,3l3,3M2.5,6h7a3.5,3.5,0,0,1,0,7h-4', snap: 'M4,2.5v5a4,4,0,0,0,8,0v-5h-2.6v5a1.4,1.4,0,0,1,-2.8,0v-5ZM4,5h2.6M9.4,5h2.6', frame: 'M2.5,6v-3.5h3.5M10,2.5h3.5v3.5M13.5,10v3.5h-3.5M6,13.5h-3.5v-3.5M6,6h4v4h-4Z',
  };

  // Where a corner lies once its piece is moved (`island_transform_matrix`).
  const laid = ([x, y], [cx, cy], [dx, dy, turn, size]) => {
    const [sin, cos] = [Math.sin((turn * Math.PI) / 180) * size, Math.cos((turn * Math.PI) / 180) * size];
    return [cx + dx + cos * (x - cx) - sin * (y - cy), cy + dy + sin * (x - cx) + cos * (y - cy)];
  };

  // From blue where a piece lies smaller than it is over green to red
  // where larger, a factor of four each way
  // (`compute_uv_editor_distortion_colors`).
  function heat(by) {
    const at = Math.min(1, Math.max(0, 0.5 + by / 4));
    const [blue, green, red] = [[0.15, 0.35, 1], [0.2, 0.9, 0.3], [1, 0.2, 0.15]];
    const [from, to, share] = at < 0.5 ? [blue, green, at * 2] : [green, red, at * 2 - 1];
    return from.map((c, k) => c + (to[k] - c) * share);
  }
  const css = (colour, alpha) => `rgba(${colour.map((c) => Math.round(c * 255)).join(',')},${alpha})`;

  // What `texture_unwrap` answers.
  function read(bytes) {
    const view = new DataView(bytes);
    const [corners, triangles, pieces, how, long] = [0, 1, 2, 3, 4].map((k) => view.getUint32(4 * k, true));
    let at = 20;
    const drawn = new TextDecoder().decode(new Uint8Array(bytes, at, long));
    at += Math.ceil(long / 4) * 4;
    const next = (Kind, many) => { at += 4 * many; return new Kind(bytes, at - 4 * many, many); };
    const data = {
      drawn, how, corners, pieces,
      places: next(Float32Array, 2 * corners), on: next(Float32Array, 3 * corners), centres: next(Float32Array, 2 * pieces),
      stretch: next(Float32Array, pieces), islands: next(Float32Array, 4 * pieces),
      piece: next(Uint32Array, corners), triangles: next(Uint32Array, 3 * triangles),
    };
    data.rims = rims(data);
    return data;
  }

  // Of each piece its outlines, as rings of corners: the edges of one
  // triangle only, one after the other.
  function rims(data) {
    const { triangles, corners } = data;
    const seen = new Map();
    for (let t = 0; t < triangles.length; t += 3) {
      for (let k = 0; k < 3; k += 1) {
        const [a, b] = [triangles[t + k], triangles[t + ((k + 1) % 3)]];
        const key = Math.min(a, b) * corners + Math.max(a, b);
        seen.set(key, seen.has(key) ? null : [a, b]);
      }
    }
    const next = new Map();
    for (const edge of seen.values()) {
      if (!edge) continue;
      if (!next.has(edge[0])) next.set(edge[0], []);
      next.get(edge[0]).push(edge[1]);
    }
    const out = Array.from({ length: data.pieces }, () => []);
    for (const [first, ways] of next) {
      while (ways.length) {
        const ring = [first];
        for (let on = ways.pop(); on !== undefined && on !== first;) {
          ring.push(on);
          const further = next.get(on);
          on = further && further.pop();
        }
        out[data.piece[first]].push(ring);
      }
    }
    return out;
  }

  const unwrapper = {
    host: null,
    painter: null,
    node: null,
    // The layer's pieces as the session gave them, and whose they are.
    data: null,
    of: null,
    // Where each piece lies now, [x, y, turn, size], and the corners moved
    // by a drag that is not let go yet.
    lie: [],
    // What the session said of the layers when the brush changed the
    // paint: until it says more, the pieces are of paint gone by.
    touched: null,
    // Left, top, width and height of the pane as it was put, kept while
    // the app runs, and as it stands.
    place: null,
    stands: null,
    mode: 'island',
    ground: 'height',
    snap: true,
    // Pieces, corners or edges chosen; the last chosen is the one that is
    // turned and sized.
    chosen: [],
    marking: false,
    along: false,
    from: null,
    hot: null,
    // The middle of the view in mm, and how many pixels a mm is.
    view: null,
    hold: null,
    pointer: null,
    shapes: {},

    init(host, painter) {
      this.host = host;
      this.painter = painter;
    },

    // To be shown as soon as the layer is one that is unwrapped.
    wanted: false,

    get shown() { return Boolean(this.node); },

    layer() {
      const { open } = this.painter;
      const layer = open && open.kind === 'texture' ? GL.texturer.layer(open) : null;
      return layer && layer.projection_method === UNWRAPPED ? layer : null;
    },

    key(open, layer) { return `${open.project}:${open.objectId}:${open.part}:${layer.slot}`; },

    // Whether the pieces shown are not those of the paint there is now.
    stale(layer) {
      const { unwrap } = layer;
      const { open } = this.painter;
      return unwrap.laid && (!unwrap.current || Boolean(this.touched && open && this.touched === open.texture) || Boolean(this.data && this.data.how !== 0));
    },

    // ---- in the tool's panel ----

    rows(open, layer, busy) {
      const { el } = this.host;
      const button = el('button', { type: 'button', textContent: t('Open UV editor'), disabled: busy || this.shown,
        title: t('Opens the UV editor, where you can see how the texture is laid out over the painted area, cut seams and move the pieces around.') });
      button.addEventListener('click', () => this.show());
      const many = layer.unwrap.islands.length || (this.of === this.key(open, layer) && this.data ? this.data.pieces : 0);
      const words = layer.painted && layer.unwrap.laid && many ? fmt(t('%1% islands'), many) : t('Not unwrapped yet');
      return [el('div', { className: 'paint-foot texture-view uv-open' }, button, el('span', { className: 'edit-hint', textContent: words }))];
    },

    // The panel was drawn anew: the layer may be another, or say something
    // else.
    follow(open, layer) {
      const unwrapped = layer && layer.projection_method === UNWRAPPED;
      if (this.wanted && unwrapped) {
        this.wanted = false;
        // Once the panel, which is being drawn, is there.
        if (!this.shown) setTimeout(() => { if (this.layer()) this.show(); });
      }
      if (!this.shown) return;
      // Away while the layer is another kind, and back with the next that
      // is unwrapped (`update_uv_editor`).
      if (!unwrapped) { this.hide(); this.wanted = true; return; }
      const key = this.key(open, layer);
      if (this.of !== key) this.take(null, key);
      this.seams(layer);
      // What was let go is the session's from here on.
      if (this.hold && this.hold.sent && this.hold.before !== open.texture) this.hold = null;
      const { unwrap } = layer;
      const { data } = this;
      const known = data && data.drawn === unwrap.drawn && !(data.how !== 0 && unwrap.current && !data.current);
      if (known) {
        if (!this.hold && unwrap.laid && unwrap.islands.length === this.data.pieces && this.data.how === 0) this.lie = unwrap.islands.map((own) => [...own]);
      } else if (unwrap.laid && (unwrap.current || !this.data)) this.load(open, layer);
      this.fresh();
    },

    // A stroke of the brush: what is laid flat is no longer what is
    // painted, until it is laid flat anew.
    painted() {
      const { open } = this.painter;
      this.touched = open && open.texture;
      if (this.shown) this.state();
    },

    async load(open, layer) {
      const key = this.key(open, layer);
      const wanted = layer.unwrap.drawn;
      if (this.asked === wanted) return;
      this.asked = wanted;
      try {
        const bytes = await this.host.bytes('texture_unwrap', { project: open.project, object: open.objectId, part: open.part, slot: layer.slot });
        if (!this.shown || this.of !== key || this.asked !== wanted) return;
        const many = this.data ? this.data.pieces : -1;
        const data = read(bytes);
        const view = many === -1 ? null : this.view;
        const chosen = many === data.pieces ? this.chosen : [];
        data.current = layer.unwrap.current;
        this.take(data, key);
        Object.assign(this, { view, chosen });
      } catch (error) {
        if (error.message !== 'stopped') this.host.say(error.message, true);
      } finally {
        if (this.asked === wanted) this.asked = null;
      }
      this.fresh();
    },

    take(data, key) {
      this.data = data;
      this.of = key;
      this.chosen = [];
      this.hold = null;
      this.hot = null;
      this.view = null;
      this.lie = [];
      if (data) for (let k = 0; k < data.pieces; k += 1) this.lie.push([...data.islands.subarray(4 * k, 4 * k + 4)]);
      this.fresh();
    },

    // What is drawn on the model and the pane is made anew.
    fresh() {
      this.dropShapes(['skin', 'picked']);
      this.state();
      this.painter.stage.frame();
    },

    edit(args) {
      const layer = this.layer();
      return layer ? GL.texturer.edit({ slot: layer.slot, ...args }) : Promise.resolve();
    },

    // ---- the pane ----

    show() {
      if (this.node) return;
      const { el } = this.host;
      const tool = (name, icon, title, act) => {
        const node = el('button', { type: 'button', className: 'icon tool', title });
        node.setAttribute('aria-label', title.split(' - ')[0]);
        node.append(GL.painter.icon(ICON[icon]));
        node.dataset.tip = title;
        node.addEventListener('click', () => { if (node.getAttribute('aria-disabled') !== 'true') act(); });
        this.tools[name] = node;
        return node;
      };
      this.tools = {};
      const change = t('Change texture - choose another one from the texture library');
      this.picture = el('img', { alt: '', draggable: false });
      this.nameNode = el('button', { type: 'button', className: 'uv-name', title: change });
      this.nameNode.dataset.tip = change;
      this.nameNode.addEventListener('click', () => { if (this.layer()) { GL.texturer.choosing = true; this.painter.panel(); } });
      this.tileNode = el('span', { className: 'uv-tile', title: t("The active layer's tile size: how much of the model one repeat of the texture covers. The canvas is measured in tiles, so one grid cell is one repeat. Change it with Tiling in the layer's settings.") });
      this.tools.unwrap = el('button', { type: 'button', className: 'uv-unwrap', textContent: t('Unwrap') });
      this.tools.unwrap.addEventListener('click', () => { if (this.tools.unwrap.getAttribute('aria-disabled') !== 'true') this.unwrap(); });
      const shut = el('button', { type: 'button', className: 'icon tool', title: t('Close') });
      shut.setAttribute('aria-label', t('Close'));
      shut.append(GL.painter.icon(ICON.close));
      shut.addEventListener('click', () => { this.hide(); this.painter.panel(); });
      const head = el('div', { className: 'uv-head', tabIndex: 0, title: t('UV Editor') }, el('span', { textContent: t('UV Editor') }), shut);

      const seamTip = t('Edges sharper than this are cut, and the pieces either side of them are flattened separately. Lower it to cut more: each piece then lies flat with less stretching, at the cost of the texture not running continuously across the cut. Takes effect at the next Unwrap.');
      this.angle = el('input', { type: 'number', min: ANGLES.from, max: ANGLES.to, step: 1 });
      this.angle.setAttribute('aria-label', t('Seam angle'));
      this.angle.addEventListener('change', () => {
        const wanted = Math.round(Number(this.angle.value));
        if (this.angle.value === '' || !Number.isFinite(wanted)) { this.state(); return; }
        this.edit({ op: 'set', says: { lscm_seam_angle_deg: Math.min(ANGLES.to, Math.max(ANGLES.from, wanted)) } });
      });
      this.connect = el('input', { type: 'checkbox' });
      this.connect.setAttribute('aria-label', t('Connect islands'));
      this.connect.addEventListener('change', () => this.edit({ op: 'connect', on: this.connect.checked }));

      const strip = el('div', { className: 'uv-strip', role: 'toolbar' },
        tool('island', 'island', t('Island - work on whole islands. Click one to select it, then drag to move it, right-drag to rotate it, or press R to rotate and S to scale with the mouse (click or Enter to confirm, Esc to cancel).'), () => this.setMode('island')),
        tool('vertex', 'vertex', t('Vertex - drag vertices to reshape an island by hand; Shift adds to the selection, Ctrl toggles one in or out of it.'), () => this.setMode('vertex')),
        tool('edge', 'edge', t('Edge - drag edges to reshape an island by hand; Shift adds to the selection, Ctrl toggles one in or out of it.'), () => this.setMode('edge')),
        el('hr', {}),
        tool('seams', 'seams', t('Mark seams - click edges on the model to cut the unwrap along them. The edge under the cursor is highlighted yellow; click to mark it red, click a red edge again to unmark it. Painting is paused while this is on.'), () => { this.mark(!this.marking); this.painter.panel(); }),
        tool('path', 'path', t('Path - instead of clicking every edge, click a start point and then an end point: the whole shortest path between them is seamed at once. Available while marking seams.'), () => { this.along = !this.along; this.from = null; this.hot = null; this.state(); this.painter.stage.frame(); }),
        tool('clear', 'clear', t('Clear seams - remove every seam marked on this layer'), () => this.edit({ op: 'clear_seams' })),
        el('hr', {}),
        tool('average', 'average', t('Average scale - give every island the same texel density'), () => this.edit({ op: 'average' })),
        tool('cut', 'cut', t('Cut - split the selected island across its long axis'), () => this.edit({ op: 'cut', island: this.first() })),
        tool('join', 'join', t('Join - unfold the selected island onto its nearest neighbour along their shared edge'), () => this.edit({ op: 'join', island: this.first() })),
        tool('unjoin', 'unjoin', t('Unjoin - send the selected island back to its own packed position'), () => this.edit({ op: 'unjoin', island: this.first() })),
        el('span', { className: 'uv-fill' }),
        tool('undo', 'undo', t('Clear UV edits - discard all manual vertex/edge moves and return the unwrap to its automatic shape'), () => this.edit({ op: 'clear_moves' })),
        tool('snap', 'snap', t('Snap - stick islands together when dragging one against another'), () => { this.snap = !this.snap; this.state(); }),
        tool('frame', 'frame', t('Frame all islands, fitting every one of them in view (Home or F).\nElsewhere on the canvas: scroll to zoom around the cursor, and middle-drag - or drag empty space - to pan.'), () => { this.view = null; this.draw(); }));
      strip.setAttribute('aria-label', t('UV Editor'));
      this.canvas = el('canvas', { tabIndex: 0 });
      this.canvas.setAttribute('aria-label', t('UV Editor'));
      this.words = el('span', { title: t('What is selected, and the exact figures of the move, rotation or scale while you drag one.') });
      this.count = el('span', { className: 'uv-count' });
      this.node = el('div', { className: 'uv-pane', id: 'uv-pane', role: 'group' }, head,
        el('div', { className: 'uv-row' }, this.picture, this.nameNode, this.tileNode,
          el('span', { className: 'uv-grounds' },
            tool('height', 'height', t("Height map - show the layer's texture under the islands"), () => this.setGround('height')),
            tool('checker', 'checker', t('Checker - a test grid; squares stay square where the unwrap does not stretch'), () => this.setGround('checker')),
            tool('distortion', 'distortion', t('Distortion - color each island by how much the unwrap stretches it'), () => this.setGround('distortion'))),
          this.tools.unwrap),
        el('div', { className: 'uv-row uv-settings' },
          el('label', { className: 'uv-angle', title: seamTip }, el('span', { textContent: t('Seam angle') }), el('span', { className: 'unit' }, this.angle, ' °')),
          el('label', { className: 'edit-check', title: t('Lay the unwrap out as a connected net: pieces that share an edge are unfolded next to each other (a cube becomes a joined net rather than six loose squares). They stay separate islands, so you can still move any of them by hand afterwards.') }, this.connect, ` ${t('Connect islands')}`)),
        el('div', { className: 'uv-body' }, strip, el('div', { className: 'uv-stage' }, this.canvas)),
        el('div', { className: 'uv-status' }, this.words, this.count));
      this.node.setAttribute('aria-label', t('UV Editor'));
      const size = el('i', { className: 'uv-grip' });
      this.node.append(size);
      this.drag(head, [1, 1, 0, 0], shut);
      this.drag(size, [0, 0, 1, 1]);
      head.addEventListener('keydown', (event) => {
        const by = { ArrowLeft: [-16, 0], ArrowRight: [16, 0], ArrowUp: [0, -16], ArrowDown: [0, 16] }[event.key];
        if (!by || event.target !== head) return;
        event.preventDefault();
        event.stopPropagation();
        this.put(this.stands.map((c, k) => c + (event.shiftKey ? [0, 0, ...by] : [...by, 0, 0])[k]));
      });
      this.listen();
      const plates = document.getElementById('plates');
      if (!this.place) {
        const [left, top, right, bottom] = GL.panels.free();
        const start = Math.max(left, plates.offsetWidth ? plates.offsetLeft + plates.offsetWidth + GAP : GAP);
        const wide = Math.max(LEAST[0], Math.min(460, (right - start) * 0.46));
        // High enough for all the tools.
        this.place = [start, top, wide, Math.min(bottom - top, Math.max(TALL, wide * 1.35))];
      }
      plates.before(this.node);
      this.stay = new ResizeObserver(() => { this.put(this.place); this.draw(); });
      this.stay.observe(document.getElementById('stage'));
      this.stay.observe(this.canvas);
      this.themed = () => this.draw();
      document.addEventListener('themechange', this.themed);
      this.put(this.place);
      GL.panels.aroundPane();
      this.painter.panel();
    },

    hide() {
      if (!this.node) return;
      this.stay.disconnect();
      document.removeEventListener('themechange', this.themed);
      this.node.remove();
      this.node = null;
      this.mark(false);
      this.data = null;
      this.of = null;
      this.asked = null;
      this.dropShapes(Object.keys(this.shapes));
      this.painter.stage.frame();
    },

    // All of it stays on the stage and below the toolbar; where it was put
    // is kept for when there is room again.
    put(place) {
      const stage = document.getElementById('stage');
      const least = [GAP, GL.panels.under()];
      const room = [stage.clientWidth - GAP, stage.clientHeight - GAP];
      const size = [0, 1].map((k) => Math.min(Math.max(LEAST[k], place[2 + k]), room[k] - least[k]));
      this.place = place;
      this.stands = [...[0, 1].map((k) => Math.max(least[k], Math.min(place[k], room[k] - size[k]))), ...size];
      const [x, y, w, h] = this.stands;
      Object.assign(this.node.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
    },

    drag(node, moves, but) {
      node.addEventListener('pointerdown', (event) => {
        if (event.button !== 0 || (but && but.contains(event.target))) return;
        event.preventDefault();
        event.stopPropagation();
        node.setPointerCapture(event.pointerId);
        const from = this.stands;
        const move = (now) => {
          const by = [now.clientX - event.clientX, now.clientY - event.clientY];
          this.put(from.map((c, k) => c + moves[k] * by[k % 2]));
        };
        const end = () => {
          this.place = this.stands;
          node.removeEventListener('pointermove', move);
          for (const over of ['pointerup', 'pointercancel']) node.removeEventListener(over, end);
        };
        node.addEventListener('pointermove', move);
        for (const over of ['pointerup', 'pointercancel']) node.addEventListener(over, end);
      });
    },

    async unwrap() {
      this.chosen = [];
      this.view = null;
      this.data = null;
      await this.edit({ op: 'unwrap' });
      // Nothing to lay flat: what was there stays.
      const [layer, { open }] = [this.layer(), this.painter];
      if (this.shown && layer && !this.data && layer.unwrap.laid) this.load(open, layer);
    },

    setMode(mode) {
      this.cancel();
      this.mode = mode;
      this.chosen = [];
      this.hot = null;
      this.fresh();
    },

    setGround(ground) {
      this.ground = ground;
      this.fresh();
    },

    first() { return this.mode === 'island' && this.chosen.length ? this.chosen[this.chosen.length - 1] : null; },

    // What the pane says and offers; a tool that cannot be used says why.
    state() {
      const layer = this.layer();
      if (!this.node || !layer) return;
      const { painter } = this;
      const busy = Boolean(GL.texturer.baking);
      const bare = this.data ? '' : t('Press Unwrap first - there are no islands to work on yet.');
      const old = this.stale(layer);
      const late = t('Out of date - the paint, the seams or the seam angle changed since this unwrap was made. Press to unwrap again.');
      const shut = bare || (old ? late : '');
      const alone = shut || (this.first() !== null ? '' : t('Click an island on the canvas first, in Island mode.'));
      const set = (name, why, on) => {
        const node = this.tools[name];
        node.setAttribute('aria-disabled', String(Boolean(why) || busy));
        if (on !== undefined) node.setAttribute('aria-pressed', String(on));
        node.title = why ? `${node.dataset.tip}\n\n${why}` : node.dataset.tip;
      };
      for (const ground of ['height', 'checker', 'distortion']) set(ground, '', this.ground === ground);
      for (const mode of ['island', 'vertex', 'edge']) set(mode, bare, this.mode === mode);
      set('seams', '', this.marking);
      set('path', this.marking ? '' : t('Turn Mark seams on first - Path is a quicker way of marking them.'), this.along);
      set('clear', layer.unwrap.seams.length ? '' : t('No seams are marked on this layer.'));
      set('average', shut);
      for (const name of ['cut', 'join', 'unjoin']) set(name, alone);
      set('undo', layer.unwrap.moved ? '' : t('No islands have been reshaped by hand, so there is nothing to discard.'));
      set('snap', bare, this.snap);
      set('frame', bare);
      this.tools.unwrap.setAttribute('aria-disabled', String(busy));
      this.tools.unwrap.classList.toggle('late', old);
      this.tools.unwrap.title = old ? late : t('Flatten the painted area into UV islands. It is computed only when you press this, not on every edit - so paint, change the seam angle or mark seams first, then press Unwrap.');
      this.nameNode.textContent = layer.name || '—';
      this.nameNode.disabled = busy;
      this.tileNode.textContent = fmt(t('%.1f mm tile'), layer.tiling_scale);
      this.picture.hidden = !layer.image;
      if (layer.image) {
        const { open } = painter;
        const key = GL.texturer.key(open, layer);
        if (this.picture.dataset.key !== key) {
          this.picture.dataset.key = key;
          this.picture.onload = () => { this.height = null; this.fresh(); };
          GL.texturer.show(this.picture, `pane:${key}`, { project: open.project, object: open.objectId, part: open.part, slot: layer.slot }, 512);
        }
      }
      for (const input of [this.angle, this.connect]) input.disabled = busy;
      if (document.activeElement !== this.angle) this.angle.value = String(Math.round(layer.unwrap.angle));
      this.connect.checked = layer.unwrap.connect;
      this.count.textContent = this.data ? fmt(t('%d islands, %s faces'), this.data.pieces, this.data.triangles.length / 3) : '';
      this.count.title = this.data ? t('How the painted area came out of the unwrap: the number of separate pieces it was cut into (at the seams and at edges sharper than the seam angle), and how many triangles they hold in total.') : '';
      this.say();
      this.draw();
    },

    // The line at the foot (`update_status`).
    say() {
      const { hold } = this;
      const many = this.chosen.length;
      const kind = hold ? hold.kind : null;
      let words;
      if (kind === 'move') words = t('Moving island  |  release to drop, Esc to cancel');
      else if (kind === 'turn') words = fmt(t('Rotating island: %d°  |  Shift = snap 15°, click to confirm, Esc to cancel'), Math.round(this.lie[hold.piece][2]));
      else if (kind === 'size') words = t('Scaling island  |  click to confirm, Esc to cancel');
      else if (kind === 'corners') words = this.mode === 'vertex' ? t('Moving vertex  |  release to drop') : t('Moving edge  |  release to drop');
      else if (kind === 'pan') words = t('Panning');
      else {
        if (!this.data) words = t('Paint the area on the model, then press Unwrap');
        else if (this.mode === 'vertex') words = many > 1 ? fmt(t('%d vertices selected  |  drag = move together, Shift/Ctrl click = add/remove'), many) : t('Vertex mode: drag a vertex to reshape  |  Shift/Ctrl click = multi-select, wheel = zoom, Home = frame');
        else if (this.mode === 'edge') words = many > 1 ? fmt(t('%d edges selected  |  drag = move together, Shift/Ctrl click = add/remove'), many) : t('Edge mode: drag an island edge to reshape  |  Shift/Ctrl click = multi-select, wheel = zoom, Home = frame');
        else if (many > 1) words = fmt(t('%d islands selected  |  drag = move together, Shift/Ctrl click = add/remove, R/S = rotate/scale primary'), many);
        else if (many) words = fmt(t('Island %d selected  |  drag = move, R = rotate, S = scale, Shift/Ctrl click = multi-select, Home = frame'), this.first() + 1);
        else words = t('Click an island to select  |  Shift/Ctrl click = multi-select, wheel = zoom, middle-drag = pan, Home = frame all');
        if (this.snap && this.data) words += t('  |  snap ON');
      }
      this.words.textContent = words;
    },

    // ---- from mm to the image and to the pane ----

    // The layer's turn, tile and offset (`apply_uv_transform`): the image is
    // a tile wide and as high as its shape makes it.
    image() {
      const layer = this.layer();
      const turn = ((layer ? layer.rotation_deg : 0) * Math.PI) / 180;
      const { naturalWidth: wide, naturalHeight: high } = this.picture || {};
      const tile = layer ? Math.max(layer.tiling_scale, 1e-3) : 10;
      return { sin: Math.sin(turn), cos: Math.cos(turn), wide: tile, high: wide && high ? (tile * high) / wide : tile, offset: layer ? layer.offset : [0, 0], layer };
    },

    // Where a corner lies: turned as the layer is, in mm.
    at(corner, image) {
      const { data } = this;
      const piece = data.piece[corner];
      const moved = this.hold && this.hold.corners && this.hold.corners.get(corner);
      const own = moved || [data.places[2 * corner], data.places[2 * corner + 1]];
      const [x, y] = laid(own, [data.centres[2 * piece], data.centres[2 * piece + 1]], this.lie[piece]);
      return [x * image.cos - y * image.sin, x * image.sin + y * image.cos];
    },

    middle(piece, image) {
      const at = [this.data.centres[2 * piece], this.data.centres[2 * piece + 1]];
      const [x, y] = laid(at, at, this.lie[piece]);
      return [x * image.cos - y * image.sin, x * image.sin + y * image.cos];
    },

    // All of it in view.
    whole(image) {
      const box = [Infinity, Infinity, -Infinity, -Infinity];
      for (const rims of this.data.rims) {
        for (const corner of rims.flat()) {
          const at = this.at(corner, image);
          for (let k = 0; k < 2; k += 1) { box[k] = Math.min(box[k], at[k]); box[2 + k] = Math.max(box[2 + k], at[k]); }
        }
      }
      if (!(box[2] > box[0])) return { x: 0, y: 0, by: 8 };
      const { clientWidth: wide, clientHeight: high } = this.canvas;
      return { x: (box[0] + box[2]) / 2, y: (box[1] + box[3]) / 2, by: Math.max(1e-3, Math.min((wide - 40) / (box[2] - box[0]), (high - 40) / (box[3] - box[1]))) };
    },

    toPane([x, y]) {
      const { view, canvas } = this;
      return [(x - view.x) * view.by + canvas.clientWidth / 2, (y - view.y) * view.by + canvas.clientHeight / 2];
    },

    fromPane([x, y]) {
      const { view, canvas } = this;
      return [(x - canvas.clientWidth / 2) / view.by + view.x, (y - canvas.clientHeight / 2) / view.by + view.y];
    },

    // ---- drawing the pane ----

    outline(piece, image) {
      const path = new Path2D();
      for (const ring of this.data.rims[piece]) {
        ring.forEach((corner, k) => { const at = this.toPane(this.at(corner, image)); if (k) path.lineTo(...at); else path.moveTo(...at); });
        path.closePath();
      }
      return path;
    },

    draw() {
      if (!this.node || this.drawing) return;
      this.drawing = true;
      requestAnimationFrame(() => { this.drawing = false; if (this.node) this.paint(); });
    },

    paint() {
      const { canvas, data } = this;
      const [wide, high] = [canvas.clientWidth, canvas.clientHeight];
      if (!wide || !high) return;
      const ratio = window.devicePixelRatio || 1;
      const size = [Math.round(wide * ratio), Math.round(high * ratio)];
      if (canvas.width !== size[0] || canvas.height !== size[1]) [canvas.width, canvas.height] = size;
      const pen = canvas.getContext('2d');
      const look = getComputedStyle(this.node);
      const colour = (name) => look.getPropertyValue(name).trim();
      pen.setTransform(ratio, 0, 0, ratio, 0, 0);
      pen.clearRect(0, 0, wide, high);
      const image = this.image();
      if (!this.view) this.view = data ? this.whole(image) : { x: image.wide / 2, y: image.high / 2, by: (Math.min(wide, high) * 0.6) / Math.max(image.wide, image.high) };
      this.back(pen, image, colour, wide, high);
      if (!data) return;
      const chosen = new Set(this.mode === 'island' ? this.chosen : []);
      this.paths = data.rims.map((_, piece) => this.outline(piece, image));
      this.paths.forEach((path, piece) => {
        const on = chosen.has(piece);
        if (this.ground === 'distortion') pen.fillStyle = css(heat(data.stretch[piece]), on ? 0.85 : 0.6);
        else pen.fillStyle = css(on ? PICKED.slice(0, 3) : [0.35, 0.62, 1], on ? 0.42 : 0.26);
        pen.fill(path, 'evenodd');
      });
      if (data.triangles.length / 3 <= FINE) {
        pen.beginPath();
        for (let k = 0; k < data.triangles.length; k += 3) {
          const three = [0, 1, 2].map((j) => this.toPane(this.at(data.triangles[k + j], image)));
          pen.moveTo(...three[0]);
          pen.lineTo(...three[1]);
          pen.lineTo(...three[2]);
          pen.lineTo(...three[0]);
        }
        pen.lineWidth = 0.6;
        pen.strokeStyle = 'rgba(255,255,255,0.28)';
        pen.stroke();
      }
      this.paths.forEach((path, piece) => {
        const on = chosen.has(piece) || (this.hot && this.hot.piece === piece);
        pen.lineWidth = on ? 3.5 : 2.5;
        pen.strokeStyle = 'rgba(0,0,0,0.55)';
        pen.stroke(path);
        pen.lineWidth = on ? 2 : 1.2;
        pen.strokeStyle = on ? colour('--accent') : '#e8edf5';
        pen.stroke(path);
      });
      const dot = (corner, strong) => {
        pen.beginPath();
        pen.arc(...this.toPane(this.at(corner, image)), strong ? 4.5 : 3.5, 0, 2 * Math.PI);
        pen.fillStyle = strong ? colour('--accent') : '#ffe626';
        pen.fill();
        pen.lineWidth = 1;
        pen.strokeStyle = 'rgba(0,0,0,0.7)';
        pen.stroke();
      };
      const line = ([a, b], strong) => {
        pen.beginPath();
        pen.moveTo(...this.toPane(this.at(a, image)));
        pen.lineTo(...this.toPane(this.at(b, image)));
        pen.lineWidth = 3.5;
        pen.strokeStyle = strong ? colour('--accent') : '#ffe626';
        pen.stroke();
      };
      if (this.mode === 'vertex') {
        for (const corner of this.chosen) dot(corner, true);
        if (this.hot && this.hot.corner !== undefined && !this.chosen.includes(this.hot.corner)) dot(this.hot.corner, false);
      } else if (this.mode === 'edge') {
        for (const key of this.chosen) line(this.ends(key), true);
        if (this.hot && this.hot.edge !== undefined && !this.chosen.includes(this.hot.edge)) line(this.ends(this.hot.edge), false);
      }
      if (this.hold && this.hold.kind === 'turn') this.dial(pen, image, colour);
    },

    // The image under the pieces, repeated as the layer repeats it.
    back(pen, image, colour, wide, high) {
      const { layer } = image;
      pen.fillStyle = colour('--surface-well');
      pen.fillRect(0, 0, wide, high);
      const [w, h] = [image.wide * this.view.by, image.high * this.view.by];
      const corner = this.toPane([-image.offset[0] * image.wide, -image.offset[1] * image.high]);
      const from = [Math.floor(-corner[0] / w), Math.floor(-corner[1] / h)];
      const to = [Math.floor((wide - corner[0]) / w), Math.floor((high - corner[1]) / h)];
      const once = layer && !layer.tile_enabled;
      const mirrored = layer && layer.tile_enabled && layer.tile_method === 1;
      const many = (to[0] - from[0] + 1) * (to[1] - from[1] + 1);
      const picture = this.ground === 'checker' ? this.checks() : this.ground === 'height' && this.picture.naturalWidth && !this.picture.hidden ? this.picture : null;
      pen.imageSmoothingEnabled = true;
      if (picture && many <= 4000) {
        pen.globalAlpha = this.ground === 'checker' ? 0.7 : 0.8;
        for (let x = once ? 0 : from[0]; x <= (once ? 0 : to[0]); x += 1) {
          for (let y = once ? 0 : from[1]; y <= (once ? 0 : to[1]); y += 1) {
            const flip = [mirrored && x & 1 ? -1 : 1, mirrored && y & 1 ? -1 : 1];
            pen.save();
            pen.translate(corner[0] + (x + (flip[0] < 0 ? 1 : 0)) * w, corner[1] + (y + (flip[1] < 0 ? 1 : 0)) * h);
            pen.scale(...flip);
            pen.drawImage(picture, 0, 0, w, h);
            pen.restore();
          }
        }
        pen.globalAlpha = 1;
      }
      if (many > 4000) return;
      pen.beginPath();
      for (let x = from[0]; x <= to[0] + 1; x += 1) { pen.moveTo(corner[0] + x * w, 0); pen.lineTo(corner[0] + x * w, high); }
      for (let y = from[1]; y <= to[1] + 1; y += 1) { pen.moveTo(0, corner[1] + y * h); pen.lineTo(wide, corner[1] + y * h); }
      pen.lineWidth = 1;
      pen.strokeStyle = colour('--line-2') || colour('--line-1');
      pen.stroke();
      // The tile the image begins in.
      pen.strokeStyle = colour('--accent');
      pen.globalAlpha = 0.7;
      pen.strokeRect(corner[0], corner[1], w, h);
      pen.globalAlpha = 1;
    },

    // A test grid of eight by eight.
    checks() {
      if (!this.grid) {
        const canvas = document.createElement('canvas');
        [canvas.width, canvas.height] = [256, 256];
        const pen = canvas.getContext('2d');
        for (let x = 0; x < 8; x += 1) for (let y = 0; y < 8; y += 1) { pen.fillStyle = (x + y) % 2 ? '#d7dbe2' : '#4b525d'; pen.fillRect(32 * x, 32 * y, 32, 32); }
        this.grid = canvas;
      }
      return this.grid;
    },

    // While a piece is turned: a mark at every 15 degrees
    // (`rebuild_rotation_dial`).
    dial(pen, image, colour) {
      const at = this.toPane(this.middle(this.hold.piece, image));
      const long = 64;
      pen.beginPath();
      for (let k = 0; k < 24; k += 1) {
        const [sin, cos] = [Math.sin((k * Math.PI) / 12), Math.cos((k * Math.PI) / 12)];
        const from = long - (k % 6 ? 5 : 11);
        pen.moveTo(at[0] + from * cos, at[1] + from * sin);
        pen.lineTo(at[0] + long * cos, at[1] + long * sin);
      }
      const turn = ((this.lie[this.hold.piece][2] + (image.layer ? image.layer.rotation_deg : 0)) * Math.PI) / 180;
      pen.moveTo(...at);
      pen.lineTo(at[0] + long * Math.cos(turn), at[1] + long * Math.sin(turn));
      pen.lineWidth = 1.5;
      pen.strokeStyle = colour('--accent');
      pen.stroke();
    },

    // ---- the pointer over the pane ----

    pieceAt(place) {
      const pen = this.canvas.getContext('2d');
      const ratio = window.devicePixelRatio || 1;
      const { paths } = this;
      if (!paths) return null;
      for (let k = paths.length - 1; k >= 0; k -= 1) if (pen.isPointInPath(paths[k], place[0] * ratio, place[1] * ratio, 'evenodd')) return k;
      return null;
    },

    cornerAt(place) {
      const image = this.image();
      let [best, least] = [null, REACH * REACH];
      for (let corner = 0; corner < this.data.corners; corner += 1) {
        const at = this.toPane(this.at(corner, image));
        const far = (at[0] - place[0]) ** 2 + (at[1] - place[1]) ** 2;
        if (far < least) [best, least] = [corner, far];
      }
      return best;
    },

    // An edge as one number, and its two corners.
    ends(key) { return [Math.floor(key / this.data.corners), key % this.data.corners]; },

    edgeAt(place) {
      const image = this.image();
      const { triangles, corners } = this.data;
      let [best, least] = [null, REACH * REACH];
      for (let k = 0; k < triangles.length; k += 3) {
        const three = [0, 1, 2].map((j) => this.toPane(this.at(triangles[k + j], image)));
        for (let j = 0; j < 3; j += 1) {
          const [a, b] = [three[j], three[(j + 1) % 3]];
          const way = [b[0] - a[0], b[1] - a[1]];
          const long = way[0] ** 2 + way[1] ** 2;
          const on = long ? Math.max(0, Math.min(1, ((place[0] - a[0]) * way[0] + (place[1] - a[1]) * way[1]) / long)) : 0;
          const far = (a[0] + on * way[0] - place[0]) ** 2 + (a[1] + on * way[1] - place[1]) ** 2;
          if (far < least) {
            const ids = [triangles[k + j], triangles[k + ((j + 1) % 3)]];
            [best, least] = [Math.min(...ids) * corners + Math.max(...ids), far];
          }
        }
      }
      return best;
    },

    whatAt(place) {
      if (!this.data || !this.view) return null;
      if (this.mode === 'vertex') { const corner = this.cornerAt(place); return corner === null ? null : { corner, id: corner }; }
      if (this.mode === 'edge') { const edge = this.edgeAt(place); return edge === null ? null : { edge, id: edge }; }
      const piece = this.pieceAt(place);
      return piece === null ? null : { piece, id: piece };
    },

    // Whether the pieces may be changed: not those of other paint, which
    // the session would refuse.
    ready() {
      const layer = this.layer();
      return Boolean(this.data && layer && !this.stale(layer) && !GL.texturer.baking && !(this.hold && this.hold.sent));
    },

    listen() {
      const { canvas } = this;
      const place = (event) => { const box = canvas.getBoundingClientRect(); return [event.clientX - box.left, event.clientY - box.top]; };
      canvas.addEventListener('contextmenu', (event) => event.preventDefault());
      canvas.addEventListener('pointerdown', (event) => {
        event.preventDefault();
        event.stopPropagation();
        canvas.focus({ preventScroll: true });
        const at = place(event);
        // A turn or a size begun by a key ends with a press.
        if (this.hold && this.hold.modal) { this.done(); return; }
        if (this.hold || !this.view) return;
        canvas.setPointerCapture(event.pointerId);
        this.press(at, event);
      });
      canvas.addEventListener('pointermove', (event) => {
        this.pointer = place(event);
        if (this.hold) { this.move(this.pointer, event); return; }
        const hot = this.whatAt(this.pointer);
        if ((hot && hot.id) !== (this.hot && this.hot.id)) { this.hot = hot; this.draw(); }
      });
      canvas.addEventListener('pointerup', () => { if (this.hold && !this.hold.modal) this.done(); });
      canvas.addEventListener('pointercancel', () => this.cancel());
      canvas.addEventListener('pointerleave', () => { if (!this.hold && this.hot) { this.hot = null; this.draw(); } });
      canvas.addEventListener('wheel', (event) => {
        event.preventDefault();
        if (!this.view) return;
        const at = place(event);
        const before = this.fromPane(at);
        const by = Math.min(2, Math.max(0.5, Math.exp(-event.deltaY * (event.deltaMode ? 0.05 : 0.0015))));
        this.view.by = Math.min(5000, Math.max(1e-3, this.view.by * by));
        const after = this.fromPane(at);
        this.view.x += before[0] - after[0];
        this.view.y += before[1] - after[1];
        this.draw();
      }, { passive: false });
      canvas.addEventListener('keydown', (event) => this.pressKey(event));
    },

    press(at, event) {
      const [from, view] = [this.fromPane(at), { ...this.view }];
      if (event.button === 2) {
        if (this.mode === 'island' && this.first() !== null && this.ready()) this.begin('turn', at, false);
        return;
      }
      if (event.button === 1) { this.hold = { kind: 'pan', at, view }; this.say(); return; }
      if (event.button !== 0) return;
      const hit = this.whatAt(at);
      const before = this.chosen;
      const held = hit && this.chosen.includes(hit.id);
      const others = this.chosen.filter((id) => !hit || id !== hit.id);
      // The one pressed is the last, with those chosen beside it.
      if (hit) {
        if (event.ctrlKey || event.metaKey) this.chosen = held ? others : [...others, hit.id];
        else this.chosen = event.shiftKey || held ? [...others, hit.id] : [hit.id];
      } else if (!event.shiftKey && !event.ctrlKey && !event.metaKey) this.chosen = [];
      const grabbed = hit && this.chosen.includes(hit.id);
      if (!grabbed || !this.ready()) this.hold = { kind: 'pan', at, view };
      else if (this.mode === 'island') this.hold = { kind: 'move', from, was: this.lie.map((own) => [...own]), pieces: this.together() };
      else this.hold = { kind: 'corners', from, corners: new Map(), pick: [...new Set(this.mode === 'vertex' ? this.chosen : this.chosen.flatMap((key) => this.ends(key)))] };
      if (String(before) !== String(this.chosen)) this.fresh(); else { this.say(); this.draw(); }
    },

    // Those chosen, and those that were joined to one of them
    // (`build_island_move_set`).
    together() {
      const layer = this.layer();
      const groups = layer && layer.unwrap.groups.length === this.lie.length ? layer.unwrap.groups : this.lie.map((_, k) => k);
      const own = new Set(this.chosen.map((piece) => groups[piece]));
      return this.lie.map((_, k) => k).filter((k) => own.has(groups[k]));
    },

    // Turns or sizes the first by the pointer (R, S, or the right button).
    begin(kind, at, modal) {
      const piece = this.first();
      const image = this.image();
      const middle = this.toPane(this.middle(piece, image));
      const way = [at[0] - middle[0], at[1] - middle[1]];
      this.hold = { kind, modal, piece, middle, was: this.lie.map((own) => [...own]), angle: Math.atan2(way[1], way[0]), far: Math.max(4, Math.hypot(...way)), turned: 0 };
      this.say();
      this.draw();
    },

    move(at, event) {
      const { hold } = this;
      if (hold.sent) return;
      if (hold.kind === 'pan') {
        this.view.x = hold.view.x - (at[0] - hold.at[0]) / hold.view.by;
        this.view.y = hold.view.y - (at[1] - hold.at[1]) / hold.view.by;
      } else if (hold.kind === 'turn') {
        const angle = Math.atan2(at[1] - hold.middle[1], at[0] - hold.middle[0]);
        let by = angle - hold.angle;
        by -= 2 * Math.PI * Math.round(by / (2 * Math.PI));
        hold.angle = angle;
        hold.turned += (by * 180) / Math.PI;
        const turn = hold.was[hold.piece][2] + hold.turned;
        this.lie[hold.piece][2] = event.shiftKey ? Math.round(turn / 15) * 15 : turn;
      } else if (hold.kind === 'size') {
        const far = Math.max(1e-3, Math.hypot(at[0] - hold.middle[0], at[1] - hold.middle[1]));
        this.lie[hold.piece][3] = Math.min(1000, Math.max(0.001, (hold.was[hold.piece][3] * far) / hold.far));
      } else {
        const image = this.image();
        const now = this.fromPane(at);
        const by = [now[0] - hold.from[0], now[1] - hold.from[1]];
        // Without the layer's turn.
        const own = [by[0] * image.cos + by[1] * image.sin, by[1] * image.cos - by[0] * image.sin];
        if (hold.kind === 'move') {
          for (const piece of hold.pieces) for (let k = 0; k < 2; k += 1) this.lie[piece][k] = hold.was[piece][k] + own[k];
        } else {
          for (const corner of hold.pick) {
            const [, , turn, size] = this.lie[this.data.piece[corner]];
            const [sin, cos] = [Math.sin((turn * Math.PI) / 180) / size, Math.cos((turn * Math.PI) / 180) / size];
            hold.corners.set(corner, [this.data.places[2 * corner] + own[0] * cos + own[1] * sin, this.data.places[2 * corner + 1] - own[0] * sin + own[1] * cos]);
          }
        }
      }
      this.say();
      this.draw();
      if (hold.kind !== 'pan') this.skinLater();
    },

    // What the pieces moved go by to stick to another: of all pairs of
    // corners of the rims the nearest (`snap_correction`).
    stick(hold) {
      const image = this.image();
      const mine = new Set(hold.pieces);
      const reach = STICK / this.view.by;
      const cells = new Map();
      const cell = (at) => at.map((c) => Math.floor(c / reach));
      this.data.rims.forEach((rims, piece) => {
        if (mine.has(piece)) return;
        for (const corner of rims.flat()) {
          const at = this.at(corner, image);
          const key = cell(at).join();
          if (!cells.has(key)) cells.set(key, []);
          cells.get(key).push(at);
        }
      });
      let [best, least] = [null, reach * reach];
      for (const piece of mine) {
        for (const corner of this.data.rims[piece].flat()) {
          const at = this.at(corner, image);
          const [x, y] = cell(at);
          for (let k = 0; k < 9; k += 1) {
            for (const to of cells.get(`${x - 1 + (k % 3)},${y - 1 + Math.floor(k / 3)}`) || []) {
              const by = [to[0] - at[0], to[1] - at[1]];
              const far = by[0] ** 2 + by[1] ** 2;
              if (far < least) [best, least] = [by, far];
            }
          }
        }
      }
      return best ? [best[0] * image.cos + best[1] * image.sin, best[1] * image.cos - best[0] * image.sin] : [0, 0];
    },

    done() {
      const { hold } = this;
      if (!hold || hold.sent) return;
      if (hold.kind === 'pan') { this.hold = null; this.say(); return; }
      if (hold.kind === 'corners') {
        if (!hold.corners.size) { this.hold = null; this.say(); return; }
        this.send(hold, { op: 'corners', corners: [...hold.corners].map(([corner, [x, y]]) => [corner, x, y]) });
        return;
      }
      if (String(hold.was) === String(this.lie)) { this.hold = null; this.say(); this.draw(); return; }
      if (hold.kind === 'move' && this.snap) {
        const by = this.stick(hold);
        for (const piece of hold.pieces) for (let k = 0; k < 2; k += 1) this.lie[piece][k] += by[k];
      }
      this.send(hold, { op: 'islands', islands: this.lie });
    },

    // What was let go stays where it is until the session has it.
    async send(hold, args) {
      hold.sent = true;
      hold.kind = null;
      hold.before = this.painter.open.texture;
      this.hold = hold;
      this.say();
      this.draw();
      if (await this.edit(args) || this.hold !== hold) return;
      if (hold.was) this.lie = hold.was;
      this.hold = null;
      this.fresh();
    },

    cancel() {
      const { hold } = this;
      if (!hold || hold.sent) return;
      if (hold.was) this.lie = hold.was;
      this.hold = null;
      this.fresh();
    },

    pressKey(event) {
      const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const arrows = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[key];
      const used = () => { event.preventDefault(); event.stopPropagation(); };
      if (key === 'Escape' && this.hold) { used(); this.cancel(); return; }
      if (key === 'Enter' && this.hold && this.hold.modal) { used(); this.done(); return; }
      if (key === 'Home' || key === 'f') { used(); if (!this.hold) { this.view = null; this.draw(); } return; }
      if (this.mode !== 'island' || this.first() === null || this.hold) return;
      if (key === 'r' || key === 's') {
        used();
        if (this.ready()) this.begin(key === 'r' ? 'turn' : 'size', this.pointer || [this.canvas.clientWidth / 2, 0], true);
      } else if (arrows) {
        used();
        if (!this.ready()) return;
        // By hundredths of a tile's width, with Shift by tenths.
        const image = this.image();
        const by = arrows.map((c) => (c * image.wide) / (event.shiftKey ? 10 : 100));
        const was = this.lie.map((own) => [...own]);
        for (const piece of this.together()) {
          this.lie[piece][0] += by[0] * image.cos + by[1] * image.sin;
          this.lie[piece][1] += by[1] * image.cos - by[0] * image.sin;
        }
        this.send({ kind: 'move', was }, { op: 'islands', islands: this.lie });
      }
    },

    // ---- seams, on the model ----

    mark(on) {
      if (this.marking === on) return;
      this.marking = on;
      this.from = null;
      this.hot = null;
      this.edge = null;
      if (on) this.painter.leave();
      this.state();
      this.painter.stage.frame();
    },

    seams(layer) {
      const key = JSON.stringify(layer.unwrap.seams);
      if (this.shapes.seams && this.shapes.seams.key === key) return;
      this.dropShapes(['seams']);
      if (layer.unwrap.seams.length) this.shapes.seams = { key, line: this.painter.stage.renderer.lines(layer.unwrap.seams.flat(2)) };
    },

    // The pointer over the model while seams are marked.
    hover(x, y) {
      const { painter } = this;
      painter.queue(() => painter.send({ op: 'edge', ray: painter.rayAt(x, y) }).then((answer) => {
        const edge = this.marking && answer ? answer.edge || null : null;
        if (JSON.stringify(edge) === JSON.stringify(this.edge)) return;
        this.edge = edge;
        this.dropShapes(['edge']);
        if (edge) this.shapes.edge = { line: painter.stage.renderer.lines(edge.ends.flat()) };
        painter.stage.frame();
      }), true);
    },

    // A press on it: marks the edge or takes the mark off, or for "Path"
    // begins at a corner and goes on to the next.
    pressed(x, y) {
      const { painter } = this;
      if (!painter.over(x, y)) return false;
      painter.queue(() => painter.send({ op: 'edge', ray: painter.rayAt(x, y) }).then((answer) => {
        const edge = answer && answer.edge;
        if (!edge || !this.marking) return;
        if (!this.along) { this.edit({ op: 'seam', edge: edge.ids }); return; }
        const from = this.from;
        this.from = { corner: edge.corner, at: edge.at };
        painter.stage.frame();
        if (from && from.corner !== edge.corner) this.edit({ op: 'seam_path', from: from.corner, to: edge.corner });
      }));
      return true;
    },

    // ---- on the model ----

    dropShapes(names) {
      const { renderer } = this.painter.stage;
      for (const name of names) {
        const shape = this.shapes[name];
        if (!shape) continue;
        for (const thing of [shape.line, shape.fill]) if (thing) renderer.drop(thing);
        if (shape.picture) renderer.gl.deleteTexture(shape.picture);
        delete this.shapes[name];
      }
    },

    // While a piece is dragged the model is drawn anew once a frame.
    skinLater() {
      this.dropShapes(['skin']);
      this.painter.stage.frame();
    },

    // The painted area with the image as the pieces lie, or each piece in
    // the colour of its stretching.
    skin() {
      const { data } = this;
      const r = this.painter.stage.renderer;
      const image = this.image();
      const many = data.triangles.length;
      const [on, of] = [new Float32Array(3 * many), new Float32Array(2 * many)];
      data.triangles.forEach((corner, k) => {
        on.set(data.on.subarray(3 * corner, 3 * corner + 3), 3 * k);
        if (this.ground === 'distortion') { of.set([(data.piece[corner] + 0.5) / data.pieces, 0.5], 2 * k); return; }
        const [x, y] = this.at(corner, image);
        of.set([x / image.wide + image.offset[0], 1 - (y / image.high + image.offset[1])], 2 * k);
      });
      let source = this.ground === 'checker' ? this.checks() : this.picture;
      if (this.ground === 'distortion') {
        source = document.createElement('canvas');
        source.width = data.pieces;
        const pen = source.getContext('2d');
        data.stretch.forEach((by, piece) => { pen.fillStyle = css(heat(by), 1); pen.fillRect(piece, 0, 1, source.height); });
      }
      const { layer } = image;
      const own = this.ground === 'height' && layer;
      const bare = source === this.picture && !this.picture.naturalWidth;
      return { fill: r.textured(on, of), picture: bare ? null : r.wrapped(source, Boolean(own && layer.tile_method === 1)), once: Boolean(own && !layer.tile_enabled) };
    },

    draw3d(frame, matrix) {
      if (!this.shown) return;
      const r = this.painter.stage.renderer;
      const { gl } = r;
      const plain = M.multiply(frame.projection, frame.view);
      const placed = M.multiply(plain, matrix);
      const { data, shapes } = this;
      gl.enable(gl.POLYGON_OFFSET_FILL);
      r.blend(true);
      if (data) {
        if (!shapes.skin) shapes.skin = this.skin();
        gl.polygonOffset(-2, -4);
        if (shapes.skin.picture) r.drawTextured(shapes.skin.fill, shapes.skin.picture, placed, M.multiply(frame.view, matrix), { alpha: 0.9, once: shapes.skin.once });
        const chosen = this.mode === 'island' ? this.chosen : [];
        if (chosen.length && !shapes.picked) {
          const own = new Set(chosen);
          const [fill, line] = [[], []];
          for (let k = 0; k < data.triangles.length; k += 3) {
            if (!own.has(data.piece[data.triangles[k]])) continue;
            for (let j = 0; j < 3; j += 1) fill.push(...data.on.subarray(3 * data.triangles[k + j], 3 * data.triangles[k + j] + 3));
          }
          for (const piece of own) {
            for (const ring of data.rims[piece]) {
              ring.forEach((corner, k) => { for (const v of [corner, ring[(k + 1) % ring.length]]) line.push(...data.on.subarray(3 * v, 3 * v + 3)); });
            }
          }
          shapes.picked = { fill: r.triangles(fill), line: r.lines(line) };
        }
        if (shapes.picked) {
          gl.polygonOffset(-3, -6);
          r.drawFlat(shapes.picked.fill, placed, PICKED);
          gl.polygonOffset(-4, -10);
          r.drawLines(shapes.picked.line, placed, [...PICKED.slice(0, 3), 1], 2.5);
        }
      }
      gl.polygonOffset(-4, -12);
      if (shapes.seams) r.drawLines(shapes.seams.line, placed, SEAM, 3.5);
      if (this.marking && this.edge && !this.along && shapes.edge) r.drawLines(shapes.edge.line, plain, HOT, 5);
      if (this.marking && this.along) {
        // The corner a path begins at, and the one a click would take.
        const ball = (at, colour) => {
          const size = 5 * this.painter.pixelAt(at, ...GL.edit.toView(frame, at));
          r.drawMesh(this.painter.sphere(), frame, M.chain(M.translation(...at), M.scaling(size, size, size)), { tint: colour });
        };
        if (this.from) ball(this.from.at, SEAM);
        if (this.edge) ball(this.edge.at, HOT);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);
      r.blend(false);
    },
  };

  GL.unwrapper = unwrapper;
})(window.EdgeGL);
