'use strict';

// "Texture displacement" (Gizmos/GLGizmoTextureDisplacement.cpp), its
// "Standard" mode: a texture for a layer, painted where it goes with the
// painting tool (paint.js, the kind `texture`), and "Bake", which makes
// relief of it. The layers, their images and the bake are the session's
// (api/texture.rs).
//
// Each part has its own layers. The panel is on one part of the object at a
// time, and the paint is the paint of the layer chosen in it: another layer,
// another part, or a part whose mesh has become another (a bake, or one
// undone) opens the painting tool anew.
(function (GL) {
  // How often the progress is asked for while the session bakes.
  const POLL_MS = 120;
  // The longest side of an image of one's own; a larger one is made smaller.
  const LONGEST = 2048;

  // What a layer is set to: the limits of the number, and of the slider
  // where that ends sooner or goes by powers.
  const DEPTH = { min: 0.01, max: 10, step: 0.05, power: true };
  const TILE = { min: 0.2, max: 200, step: 0.5, power: true };
  const ROTATION = { min: 0, max: 360, step: 1 };
  const MIDLEVEL = { min: 0, max: 10, step: 0.05, most: 1 };
  const SMOOTHING = { min: 0, max: 1, step: 0.05 };
  const RESOLUTION = { min: 0.05, max: 5, step: 0.05, power: true };
  const OPACITY = { min: 20, max: 255, step: 1 };
  const BUDGET = { min: 1, max: 4000, step: 50, power: true };

  const PROJECTIONS = [
    [0, t('Triplanar (blended)'), t('Triplanar - projects the texture from all three axes at once and blends between them, so a patch wrapping around a sharp edge has no seam.')],
    [1, t('Cylindrical'), t("Cylindrical - wraps the texture around the painted area's own center, for round shapes.")],
    [2, t('Spherical'), t("Spherical - wraps the texture around the painted area's own center in both directions.")],
    [3, t('Unwrap (LSCM)'), t('Unwrap - flattens the painted area and maps the texture onto it with as little stretching as possible. The area is cut into pieces at its sharp edges first (see Seam angle), so each piece can lie flat on its own.')],
    [4, t('From view'), t('From view - projects straight onto the painted area from where you are looking, like a slide projector.')],
  ];
  const FROM_VIEW = 4;
  const UNWRAPPED = 3;
  // In the order of the reference's list, by the numbers projects have.
  const BLENDS = [
    [0, tc('Texture Displacement', 'Add')], [4, tc('Texture Displacement', 'Override')], [1, tc('Texture Displacement', 'Subtract')],
    [2, tc('Texture Displacement', 'Multiply')], [3, t('Divide')],
  ];
  const ICON = {
    up: 'M8,13.5v-11M3.5,7l4.5-4.5l4.5,4.5', down: 'M8,2.5v11M3.5,9l4.5,4.5l4.5-4.5', remove: 'M3.5,3.5l9,9M12.5,3.5l-9,9',
  };

  const texture = {
    host: null,
    painter: null,
    // The layer and the part last chosen, by project and object.
    chosen: new Map(),
    // Images as data URLs, by what they are.
    images: new Map(),
    // The choice of a texture is open.
    choosing: false,
    // The bake under way: { progress, stopped }, or null. It goes on when
    // the tool closes, as the reference's job does.
    baking: null,
    // "Project only on visible".
    visible: false,

    init(host, painter) {
      this.host = host;
      this.painter = painter;
    },

    choice(open) {
      const key = `${open.project}:${open.objectId}`;
      if (!this.chosen.has(key)) this.chosen.set(key, { part: null, slots: {} });
      return this.chosen.get(key);
    },

    // What the panel shows, asked for anew, and the layer it is on.
    async load(open) {
      const choice = this.choice(open);
      const state = await this.host.call('texture_state', { project: open.project, copy: open.copy, part: choice.part });
      open.texture = state;
      open.part = state.part;
      const wanted = state.layers.find((layer) => layer.slot === choice.slots[state.part]) || state.layers[0];
      open.slot = wanted ? wanted.slot : null;
    },

    // The model changed: by this tool, or an undo or a redo.
    async follow(open) {
      const { painter } = this;
      const before = { mesh: open.texture && open.texture.mesh, part: open.part, slot: open.slot };
      open.asked = (open.asked || 0) + 1;
      const mine = open.asked;
      try {
        await this.load(open);
      } catch (error) {
        this.host.say(error.message, true);
        return;
      }
      if (painter.open !== open || open.asked !== mine) return;
      if (open.texture.mesh !== before.mesh || open.part !== before.part || open.slot !== before.slot) {
        painter.start('texture', open.copy);
        return;
      }
      if (open.ready) painter.queue(() => painter.send({ op: 'refresh' }).then(() => painter.panel()));
      else painter.panel();
    },

    // Whether it was done. What the layers are now comes after it
    // (`follow`).
    async edit(args) {
      const { open } = this.painter;
      if (!open || this.baking) return false;
      try {
        const answer = await this.host.call('texture_edit', { project: open.project, object: open.objectId, part: open.part, ...args });
        if (answer.slot !== null && answer.slot !== undefined) this.choice(open).slots[open.part] = answer.slot;
        GL.editor.take(answer);
        return true;
      } catch (error) {
        this.host.say(error.message, true);
        // The field shows what still holds.
        if (this.painter.open === open) this.painter.panel();
        return false;
      }
    },

    // Another "Mapping": from here on from where the page looks, or
    // unwrapped, which opens the pane it is laid out in.
    async lay(way, set) {
      if (way === FROM_VIEW) { this.look(); return; }
      if (await set(way)) GL.unwrapper.wanted = way === UNWRAPPED || GL.unwrapper.shown;
    },

    // ---- "From view" ----

    // Lays the layer on from where the page looks (`capture_view_projection`),
    // with `frame` through the projection frame.
    async look(frame = false) {
      const { painter } = this;
      const { open } = painter;
      if (!open || !open.ready || this.baking) return;
      const { camera, renderer } = painter.stage;
      painter.stage.matrices();
      const args = { op: 'look', right: camera.right, up: camera.up, ahead: camera.perspective ? null : camera.forward, seen: this.visible };
      if (frame) args.frame = camera.through(GL.projector.over(renderer.canvas));
      await painter.queue(async () => {
        const answer = await painter.send(args);
        if (!answer || painter.open !== open) return;
        if (!answer.seen) {
          this.host.say(frame ? t('Nothing of the model is inside the frame - move it over the part you want to project onto.')
            : t('Nothing is visible from this angle - turn the model to face the part you want to project onto.'), true);
        }
        await this.follow(open);
      });
    },

    // The projection frame, over a layer that is laid on from a view.
    frame(open, layer) {
      const { projector } = GL;
      if (!projector.shown) return;
      if (!layer || layer.projection_method !== FROM_VIEW) { projector.hide(); return; }
      this.project(open, layer);
    },

    project(open, layer) {
      const picture = (image) => {
        const key = `whole:${this.key(open, layer)}`;
        if (image.dataset.key === key) return;
        image.dataset.key = key;
        this.show(image, key, { project: open.project, object: open.texture.object, part: open.part, slot: layer.slot }, LONGEST);
      };
      GL.projector.show(this.host.el, picture, () => { if (this.painter.open === open) this.painter.panel(); });
    },

    // The rows of a layer laid on from a view.
    viewed(open, layer, busy) {
      const { el } = this.host;
      const { projector } = GL;
      const off = busy || !open.ready;
      const button = (label, title, act) => {
        const node = el('button', { type: 'button', textContent: label, title, disabled: off });
        node.addEventListener('click', act);
        return node;
      };
      const rows = [
        el('div', { className: 'paint-foot texture-view' }, button(t('Capture current view'), t('Projects the texture onto the painted area from where you are looking now, like a slide projector. Faces turned away from you stretch, so line the view up with the surface you care about first.'), () => this.look())),
        el('div', { className: 'paint-checks texture-looks' },
          this.check(t('Project only on visible'), this.visible, t('Paints only the faces you can actually see right now - facing you and not hidden behind anything - and projects onto those. Replaces what the layer had painted.'), (on) => {
            this.visible = on;
            // What a frame has placed stays until the next view is taken.
            if (on && !layer.framed) this.look();
          }, off),
          this.check(t('Projection frame'), projector.shown, t('Opens a window you drag over the model. Whatever you can see through it is what gets the texture, and its border becomes the edge of the projection.'), (on) => {
            if (on) this.project(open, layer); else projector.hide();
            this.painter.panel();
          }, off)),
      ];
      if (projector.shown) {
        rows.push(
          this.number(t('Opacity'), OPACITY, projector.opacity, '', t('How solid the frame window looks while you place it. Lower to see the model through it; it does not affect the result.'), (value) => projector.fade(Math.round(value)), off),
          el('div', { className: 'paint-foot texture-view' }, button(t('Apply projection frame'), t('Projects the texture through the frame from where you are looking now and paints the faces inside it. Replaces what the layer had painted; the result sticks to the model, so you can orbit afterwards.'), () => this.look(true))),
        );
      }
      if (layer.framed) {
        rows.push(el('div', { className: 'texture-framed' }, el('span', { className: 'edit-hint', textContent: t('Placed by projection frame.') }),
          button(t('Clear'), '', () => this.edit({ op: 'unframe', slot: layer.slot }))));
      }
      return rows;
    },

    choose(part, slot) {
      const { open } = this.painter;
      if (!open || this.baking) return;
      const choice = this.choice(open);
      choice.part = part;
      if (slot !== null) choice.slots[part] = slot;
      this.choosing = false;
      this.painter.start('texture', open.copy);
    },

    // ---- the images ----

    // Shows an image in `node` once it is here, small unless `most` says
    // otherwise.
    async show(node, key, args, most = 96) {
      if (!this.images.has(key)) {
        this.images.set(key, (async () => {
          const bytes = new Uint8Array(await this.host.bytes('texture_image', args));
          let text = '';
          for (let at = 0; at < bytes.length; at += 32768) text += String.fromCharCode(...bytes.subarray(at, at + 32768));
          const image = await picture(`data:image/png;base64,${btoa(text)}`);
          return drawn(image, most).toDataURL('image/png');
        })());
      }
      try {
        node.src = await this.images.get(key);
      } catch (error) {
        this.images.delete(key);
        node.classList.add('none');
      }
    },

    // An image of one's own, whatever the page can show, as a PNG.
    async import(file) {
      let data;
      try {
        const url = await new Promise((done, failed) => {
          const reader = new FileReader();
          reader.onload = () => done(reader.result);
          reader.onerror = () => failed(reader.error);
          reader.readAsDataURL(file);
        });
        data = drawn(await picture(url), LONGEST).toDataURL('image/png');
      } catch (error) {
        this.host.say(t('Could not load the selected texture.'), true);
        return;
      }
      this.choosing = false;
      await this.edit({ op: 'image', slot: this.painter.open.slot, data, name: file.name.replace(/\.[^.]*$/, '') });
    },

    // ---- the bake ----

    async bake() {
      const { open } = this.painter;
      if (!open || this.baking) return;
      const mine = { progress: 0 };
      this.baking = mine;
      this.painter.panel();
      this.poll(mine);
      try {
        const answer = await this.host.call('texture_bake', { project: open.project, object: open.objectId, part: open.part });
        this.baking = null;
        GL.editor.take(answer);
        this.host.say(answer.note || '', false);
      } catch (error) {
        this.baking = null;
        // "stopped" without a word from here: another mesh tool's work
        // took its place, there being one at a time.
        if (error.message !== 'stopped') this.host.say(error.message, true);
        else if (!mine.stopped) this.host.say('The bake was stopped by another tool working on a mesh. The paint is as it was.', true);
      }
      const now = this.painter.open;
      if (now && now.kind === 'texture') this.painter.panel();
    },

    async poll(mine) {
      while (this.baking === mine) {
        await new Promise((done) => setTimeout(done, POLL_MS));
        if (this.baking !== mine) return;
        try {
          const answer = await this.host.call('mesh_progress', {});
          if (answer.running && this.baking === mine) {
            mine.progress = answer.progress;
            const bar = document.getElementById('texture-progress');
            if (bar) bar.value = answer.progress;
          }
        } catch (error) {
          return;
        }
      }
    },

    stop() {
      if (!this.baking) return;
      this.baking.stopped = true;
      this.host.call('mesh_cancel', {}).catch(() => {});
    },

    // The tool closes: a bake under way goes on, and says when it is done.
    closed() {
      if (this.baking && !this.baking.stopped) this.host.say('The bake goes on. "Texture displacement" shows how far it is and can stop it.', false);
      this.choosing = false;
      GL.projector.hide();
      GL.unwrapper.hide();
    },

    // ---- the panel ----

    layer(open) {
      return open.texture ? open.texture.layers.find((one) => one.slot === open.slot) : null;
    },

    // A number with its slider; `set` is called once it is let go.
    number(label, limits, value, unit, title, set, off = false) {
      const { el } = this.host;
      const most = limits.most || limits.max;
      const [to, from] = limits.power ? [Math.log, Math.exp] : [Number, Number];
      const round = (x) => Number(Math.min(limits.max, Math.max(limits.min, x)).toPrecision(3));
      const range = el('input', { type: 'range', min: String(to(limits.min)), max: String(to(most)), step: 'any', value: String(to(Math.max(value, limits.min))), disabled: off });
      const number = el('input', { type: 'number', min: String(limits.min), max: String(limits.max), step: String(limits.step), value: String(Number(value.toPrecision(4))), disabled: off });
      for (const node of [range, number]) node.setAttribute('aria-label', label);
      range.addEventListener('input', () => { number.value = String(round(from(Number(range.value)))); });
      range.addEventListener('change', () => set(round(from(Number(range.value)))));
      number.addEventListener('change', () => {
        const wanted = Number(number.value);
        if (number.value === '' || !Number.isFinite(wanted)) { number.value = String(value); return; }
        set(Math.min(limits.max, Math.max(limits.min, wanted)));
      });
      return el('div', { className: `paint-row${off ? ' dim' : ''}`, title }, el('span', { className: 'edit-label', textContent: label }),
        el('span', { className: 'paint-slide' }, range, el('span', { className: 'unit' }, number, unit ? ` ${unit}` : '')));
    },

    list(label, options, value, title, set, off = false) {
      const { el } = this.host;
      const select = el('select', { disabled: off });
      select.setAttribute('aria-label', label);
      for (const [key, name] of options) select.append(el('option', { value: String(key), textContent: name, selected: String(key) === String(value) }));
      select.addEventListener('change', () => set(Number(select.value)));
      return el('div', { className: `paint-row${off ? ' dim' : ''}`, title }, el('span', { className: 'edit-label', textContent: label }), select);
    },

    check(label, on, title, set, off = false) {
      const { el } = this.host;
      const box = el('input', { type: 'checkbox', checked: on, disabled: off });
      box.setAttribute('aria-label', label);
      box.addEventListener('change', () => set(box.checked));
      return el('label', { className: 'edit-check', title }, box, ` ${label}`);
    },

    // The layers, and what the one chosen is set to.
    layers(open) {
      const { el } = this.host;
      const state = open.texture;
      if (!state) return [];
      const busy = Boolean(this.baking);
      const rows = [];
      if (state.parts > 1) {
        // Which part: the next one that is printed.
        const parts = this.parts(open);
        rows.push(this.list(t('Part'), parts, state.part, '', (part) => this.choose(part, null), busy));
      }
      const list = el('div', { className: 'texture-layers', role: 'radiogroup' });
      list.setAttribute('aria-label', t('Texture layers'));
      state.layers.forEach((layer, at) => {
        const on = layer.slot === open.slot;
        const label = fmt(t('Layer %1%'), at + 1);
        const image = el('img', { alt: '' });
        if (layer.image) this.show(image, this.key(open, layer), { project: open.project, object: state.object, part: state.part, slot: layer.slot });
        else image.classList.add('none');
        const painted = on && open.ready ? open.states.length > 0 : layer.painted;
        const choose = el('button', { type: 'button', className: 'texture-layer', disabled: busy, title: layer.name || label },
          image, el('span', { className: 'texture-name', textContent: label }), painted ? '' : el('span', { className: 'texture-bare', textContent: t('not painted') }));
        choose.setAttribute('aria-label', label);
        choose.setAttribute('aria-pressed', String(on));
        choose.addEventListener('click', () => { if (!on) this.choose(state.part, layer.slot); });
        const row = el('div', { className: 'texture-item' }, choose);
        const act = (icon, name, title, args, off) => {
          const button = el('button', { type: 'button', className: 'icon tool', title, disabled: busy || off });
          button.setAttribute('aria-label', `${name}: ${label}`);
          button.append(GL.painter.icon(ICON[icon]));
          button.addEventListener('click', () => this.edit({ slot: layer.slot, ...args }));
          row.append(button);
        };
        if (state.layers.length > 1) {
          act('up', t('Move up'), t('Move up - applied earlier'), { op: 'move', by: -1 }, at === 0);
          act('down', t('Move down'), t('Move down - applied later'), { op: 'move', by: 1 }, at === state.layers.length - 1);
        }
        act('remove', t('Remove'), t('Remove this layer'), { op: 'remove' }, false);
        list.append(row);
      });
      const full = state.layers.length >= state.most;
      const add = el('button', { type: 'button', textContent: full ? fmt(t('All %1% layers used'), state.most) : t('Add layer'), disabled: busy || full });
      add.addEventListener('click', () => this.edit({ op: 'add' }));
      rows.push(list, el('div', { className: 'paint-foot' }, add));
      const layer = this.layer(open);
      this.frame(open, layer);
      GL.unwrapper.follow(open, layer);
      if (layer) rows.push(...this.settings(open, layer, busy));
      return rows;
    },

    // The parts of the object that are printed, by name.
    parts(open) {
      const data = this.host.data();
      const object = data && data.objects.find((one) => one.id === open.objectId);
      return ((object && object.part_list) || []).filter((part) => part.kind === 'part').map((part) => [part.id, part.name]);
    },

    // An image is another one when its layer says so: a step taken back may
    // give a slot another image under the same name.
    key(open, layer) {
      const project = this.host.project();
      return `${open.project}:${open.part}:${layer.slot}:${layer.name}:${project.edit ? project.edit.revision : 0}`;
    },

    settings(open, layer, busy) {
      const { el } = this.host;
      const set = (key) => (value) => this.edit({ op: 'set', slot: layer.slot, says: { [key]: value } });
      const rows = [];
      const pick = el('button', { type: 'button', className: 'texture-pick', textContent: layer.name || '—', title: t('Pick a different image for this layer. The paint, depth and tiling stay as they are.'), disabled: busy });
      pick.setAttribute('aria-expanded', String(this.choosing));
      pick.addEventListener('click', () => { this.choosing = !this.choosing; this.painter.panel(); });
      rows.push(el('div', { className: 'paint-row' }, el('span', { className: 'edit-label', textContent: t('Texture') }), pick));
      if (this.choosing) rows.push(this.gallery(open, layer, busy));
      rows.push(
        this.number(t('Depth'), DEPTH, layer.depth_mm, t('mm'), t('Height of the relief: how far white in the texture lifts the surface, in millimetres. Black does not move it at all, unless Midlevel says otherwise.'), set('depth_mm'), busy),
        this.number(t('Tile size'), TILE, layer.tiling_scale, t('mm'), t('How wide one copy of the texture is on the model. Smaller repeats the pattern more often and makes its detail finer; with Tile off, this is the size of the single copy.'), set('tiling_scale'), busy || layer.framed),
        this.number(t('Rotation'), ROTATION, layer.rotation_deg, '°', t('Turns the texture on the surface, in degrees - for lining a pattern up with an edge of the model.'), set('rotation_deg'), busy || layer.framed),
      );
      const more = el('button', { type: 'button', className: 'link', textContent: this.more ? t('Fewer settings') : t('More settings') });
      more.addEventListener('click', () => { this.more = !this.more; this.painter.panel(); });
      if (this.more) {
        rows.push(this.number(t('Midlevel'), MIDLEVEL, layer.midlevel, '', t('Which gray stays where the surface already is. At 0 the texture only pushes outwards; at 0.5 mid-gray stays put, so darker grays cut in and lighter ones still push out - one image both embosses and engraves.\n\nWhat cuts in has to fit: inside a sharp corner or through a thin wall, a deep cut can pass through the other side.'), set('midlevel'), busy));
        if (layer.midlevel > 0 && layer.depth_mm > 1) rows.push(el('p', { className: 'warn', textContent: t('Deep inward displacement may self-intersect.') }));
        rows.push(
          this.number(t('Smoothing'), SMOOTHING, layer.smoothing, '', t('Blurs the image before it is used, which rounds off hard steps and removes speckle from a noisy photo. Raise it if the relief looks harsh or grainy; it costs fine detail.'), set('smoothing'), busy),
          el('div', { className: 'paint-checks' },
            this.check(t('Invert'), layer.invert, t('Turns the relief inside out: what stood out is cut in, and the other way round. The same as using a negative of the image.'), set('invert'), busy),
            this.check(t('Tile'), layer.tile_enabled, t('Repeats the texture across the painted area. Off places one copy, like a decal, at the size set by Tile size.'), set('tile_enabled'), busy)),
          this.list(t('Tile'), [[0, t('Repeat')], [1, t('Mirrored repeat')]], layer.tile_method, layer.tile_enabled ? t('Mirrored repeat - every other tile is flipped, so edges meet seamlessly') : t('Turn Tile on to choose how the texture repeats.'), set('tile_method'), busy || !layer.tile_enabled));
        // A project of the C++ application's may have a way that is not here.
        const known = PROJECTIONS.find(([way]) => way === layer.projection_method);
        const ways = known ? PROJECTIONS : [[layer.projection_method, '—'], ...PROJECTIONS];
        rows.push(this.list(tc('Texture Displacement', 'Mapping'), ways, layer.projection_method, known ? known[2] : '', (way) => this.lay(way, set('projection_method')), busy));
        if (layer.projection_method === FROM_VIEW) rows.push(...this.viewed(open, layer, busy));
        if (layer.unwrap) rows.push(...GL.unwrapper.rows(open, layer, busy));
        const base = open.texture.layers[0] === layer;
        rows.push(this.list(t('Blend'), BLENDS, base ? 0 : layer.blend_mode,
          base ? t('The base layer has nothing beneath it to combine with, so it always adds.') : t('What this layer does where it overlaps the ones below. Add and Subtract pile relief on or carve it away. Override replaces them, so only this layer\'s relief is left where it is painted. Multiply and Divide scale what is underneath, which turns this layer into a mask over it - there, Depth acts as a strength, and 1 mm leaves white areas untouched.'),
          set('blend_mode'), busy || base));
      }
      if (!layer.known) rows.push(el('p', { className: 'warn', textContent: "This layer's projection is not one that can be baked here: choose another." }));
      if (!layer.image) rows.push(el('p', { className: 'warn', textContent: "This layer's image cannot be read here: choose another." }));
      rows.push(more);
      return rows;
    },

    // The textures there are, and "+" for one of one's own.
    gallery(open, layer, busy) {
      const { el } = this.host;
      const grid = el('div', { className: 'texture-gallery' });
      for (const name of open.texture.library) {
        const image = el('img', { alt: '' });
        this.show(image, `library:${name}`, { library: name });
        const button = el('button', { type: 'button', className: 'texture-tile', title: name, disabled: busy }, image);
        button.setAttribute('aria-label', name);
        button.setAttribute('aria-pressed', String(name === layer.name));
        button.addEventListener('click', () => { this.choosing = false; this.edit({ op: 'image', slot: layer.slot, library: name }); });
        grid.append(button);
      }
      const file = el('input', { type: 'file', accept: 'image/png,image/jpeg,image/bmp,image/webp', hidden: true });
      file.addEventListener('change', () => { if (file.files.length) this.import(file.files[0]); });
      const own = el('button', { type: 'button', className: 'texture-tile', textContent: '+', title: 'An image of your own', disabled: busy });
      own.setAttribute('aria-label', 'An image of your own');
      own.addEventListener('click', () => file.click());
      grid.append(own, file);
      return grid;
    },

    // "Select whole model", how finely it is baked, and "Bake".
    foot(open) {
      const { el } = this.host;
      const state = open.texture;
      const { painter } = this;
      if (!state || !state.layers.length) return [];
      const busy = Boolean(this.baking);
      const whole = (label, title, args, off) => {
        const button = el('button', { type: 'button', textContent: label, title, disabled: busy || off || !open.ready });
        button.addEventListener('click', () => painter.queue(() => painter.send(args).then(() => painter.panel())));
        return button;
      };
      const rows = [el('div', { className: 'paint-foot texture-whole' },
        whole(t('Select whole model'), t('Select whole model - paint every face of the model with the active layer'), { op: 'paint_all', state: 1, name: 'Select whole model for texture displacement' }, false),
        whole(t('Erase whole model'), t("Erase whole model - clear the active layer's paint from every face"), { op: 'paint_all', state: 0, name: 'Reset texture displacement selection' }, !open.states.length))];
      const auto = state.edge === null;
      const fine = (more) => this.edit({ op: 'fineness', edge: state.edge, budget: state.budget, ...more });
      rows.push(
        el('hr', {}),
        this.check(`${t('Resolution')}: ${t('Auto')}`, auto, t('On: the resolution follows the size of the model and the budget is left at its default. Untick to set both yourself - worth doing for a texture much finer or much coarser than the part it sits on.'),
          (on) => (on ? this.edit({ op: 'fineness', edge: null }) : fine({ edge: Number(state.own_edge.toPrecision(3)) })), busy),
        this.number(t('Resolution'), RESOLUTION, auto ? state.own_edge : state.edge, t('mm'), t('How fine the mesh is made under the paint, in millimetres. It has to be smaller than the detail you want out of the texture - a 0.5 mm groove needs triangles well under 0.5 mm. Smaller costs triangles fast: halving it needs four times as many, and once they no longer fit the budget the bake simplifies back down and the detail goes with it.'), (edge) => fine({ edge }), busy || auto),
        this.number(t('Budget'), BUDGET, state.budget, 'k', '', (budget) => fine({ budget: Math.round(budget) }), busy || auto));
      const painted = state.layers.some((layer) => (layer.slot === open.slot && open.ready ? open.states.length > 0 : layer.painted));
      if (busy) {
        const bar = el('progress', { id: 'texture-progress', max: 100, value: this.baking.progress });
        bar.setAttribute('aria-label', t('Baking...'));
        const stop = el('button', { type: 'button', textContent: t('Stop') });
        stop.addEventListener('click', () => this.stop());
        rows.push(el('div', { className: 'texture-end' }, el('p', { className: 'edit-hint', textContent: t('Baking...') }), el('div', { className: 'texture-bake' }, bar, stop)));
      } else {
        if (state.text || state.svg) rows.push(el('p', { className: 'edit-hint', textContent: 'Baking makes the part a plain mesh: its text or drawing can no longer be changed.' }));
        const bake = el('button', { type: 'button', className: 'primary', textContent: tc('Texture Displacement', 'Bake'), disabled: !painted, title: painted ? t('Turn the painted height maps into real geometry. The mesh is remeshed to an even density and refined where the texture bends first, so the detail has vertices to land on - all in one step.') : GL.unwrapper.marking ? t("Nothing is painted yet. The UV editor's seam tool is on, so strokes on the model mark seams instead of painting - turn it off in the pane to paint.") : t('Nothing is painted yet.') });
        bake.addEventListener('click', () => this.bake());
        rows.push(el('div', { className: 'texture-end' }, el('div', { className: 'texture-bake' }, el('span', { className: 'edit-hint', textContent: fmt(t('%d triangles'), state.triangles), title: fmt(t('Model: %1% triangles - the bake refines to the resolution above, up to its budget'), state.triangles) }), bake)));
      }
      return rows;
    },
  };

  function picture(url) {
    return new Promise((done, failed) => {
      const image = new Image();
      image.onload = () => done(image);
      image.onerror = () => failed(new Error(t('Could not load the selected texture.')));
      image.src = url;
    });
  }

  // An image on a canvas, no side longer than `most`; what shines through
  // is on black, the height that does not move.
  function drawn(image, most) {
    const [wide, high] = [image.naturalWidth, image.naturalHeight];
    const by = Math.min(1, most / Math.max(wide, high));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(wide * by));
    canvas.height = Math.max(1, Math.round(high * by));
    const pen = canvas.getContext('2d');
    pen.fillStyle = '#000';
    pen.fillRect(0, 0, canvas.width, canvas.height);
    pen.drawImage(image, 0, 0, canvas.width, canvas.height);
    return canvas;
  }

  GL.texturer = texture;
})(window.EdgeGL);
