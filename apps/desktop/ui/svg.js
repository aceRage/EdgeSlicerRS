'use strict';

// "SVG": a drawing made into a part of an object, or an object of its own
// (Gizmos/GLGizmoSVG.cpp with Jobs/EmbossJob.cpp). Like the reference's
// tool it has no button in the toolbar: "Add part" / "Add negative part" /
// "Add modifier" ▸ "SVG" in the object menu adds one where the menu was
// opened, "Add Primitive" ▸ "SVG", File > Import and a file dropped on the
// view add one as well, and "Edit SVG" in a part's menu opens the panel.
//
// The panel is the reference's: the drawing with its file's name and what
// can be done with the file (reload, change, forget its path, bake, save),
// what of it is not made as it is drawn, "Depth", "Size", "Use surface",
// "From surface", "Rotation", "Mirror", "Face the camera" and "Operation".
// Every change remakes or moves the part in the session at once and is a
// step of the history. The file is read by the session (`svg_edit`,
// src/api/svg.rs); the page is given the outline to show. A browser gives
// the page a dropped file's text and no path, so that is sent instead.
//
// "SVG (Split)" beside "SVG" adds a drawing as one part for each of its
// shapes, and "Shape..." a circle, a star or another simple shape made
// without a file, whose row in the panel opens its dialog again. What they
// ask before is svg-made.js's.
//
// "Image..." beside them traces a picture into such drawings, one for each
// of its colours (image-trace.js); the panel of one moves them all.
//
// Not here: QR codes, dragging the drawing over the
// surface and the 3D handles.
(function (GL) {

  // GLGizmoSVG.cpp `limits`.
  const DEPTH = [0.01, 1e4];
  const SIZE = [0.01, 1e4];
  const ANGLE = [-180, 180];
  // The most lines of warnings shown; the rest are the tooltip's.
  const SHOWN = 3;

  const svger = {
    open: null,

    init(host, editor) {
      this.host = host;
      this.editor = editor;
      this.stage = host.stage;
      this.asked = new Set();
      this.listen();
    },

    active() {
      return Boolean(this.open);
    },

    call(name, args) {
      return this.host.call(name, { project: this.host.project().id, ...args });
    },

    fail(error) {
      this.host.say(error.message, true);
    },

    // "Choose SVG file for emboss:".
    async choose() {
      const path = await this.host.pick('svg', this.host.remembered.get('svg') || '');
      if (path) this.host.remembered.set('svg', path);
      return path ? { path } : null;
    },

    // ---- a file dropped ----

    listen() {
      const node = this.host.stageNode;
      const isSvg = (name) => /\.svg$/i.test(name);
      const isModel = (name) => /\.(3mf|stl|obj|step|stp|glb|gltf|amf)$/i.test(name);
      const ready = () => this.editor.editing() && !this.editor.busy;
      // In a browser: the file's text.
      node.addEventListener('dragover', (event) => {
        if (![...event.dataTransfer.types].includes('Files')) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = ready() ? 'copy' : 'none';
      });
      node.addEventListener('drop', async (event) => {
        const files = [...event.dataTransfer.files];
        if (!files.length) return;
        event.preventDefault();
        if (!ready()) return;
        const how = this.asking(files.filter((file) => isSvg(file.name)).length);
        for (const file of files) {
          if (isModel(file.name)) { this.host.say(t('A browser does not tell where a dropped file is. Add it with Import instead.'), true); continue; }
          if (window.ImageObject.isPicture(file.name)) { await window.ImageTrace.dropped(file, event.clientX, event.clientY); continue; }
          if (!isSvg(file.name)) { this.host.say(fmt(t('Filename has to end with ".svg" but you selected %1%'), file.name), true); continue; }
          // The session says no to a larger one (`SVG_MAX_FILE_BYTES`); it
          // is not read here to find out.
          const data = file.size > 8 * 1024 * 1024 ? ' '.repeat(8 * 1024 * 1024 + 1) : await file.text();
          await this.drop({ data, name: file.name }, event.clientX, event.clientY, how);
        }
      });
      // In the window: its path, and where in the window's own pixels.
      const tauri = window.__TAURI__;
      if (!tauri || !tauri.event) return;
      tauri.event.listen('tauri://drag-drop', async (event) => {
        const { paths, position } = event.payload;
        if ((paths || []).length && await Home.dropped(paths)) return;
        if (!ready()) return;
        const scale = window.devicePixelRatio || 1;
        const drawings = (paths || []).filter(isSvg);
        const how = this.asking(drawings.length);
        for (const path of drawings) await this.drop({ path }, position.x / scale, position.y / scale, how);
        for (const path of (paths || []).filter(window.ImageObject.isPicture)) await window.ImageTrace.dropped({ path }, position.x / scale, position.y / scale);
        // The models after the drawings (`import_svg_files` comes first).
        const models = (paths || []).filter(isModel);
        if (models.length) await this.editor.takeFiles(models);
        for (const path of (paths || []).filter(window.ZipImport.is)) await attempt(() => window.ZipImport.open(path));
      });
    },

    // On the object under the pointer, else beside the others
    // (Plater.cpp `emboss_svg`).
    async drop(source, x, y, how) {
      const { copy, at } = this.under(x, y);
      await this.bring('part', copy, at, source, how);
    },

    // The copy and the part at a place of the page, and the pixel there.
    under(x, y) {
      const rect = this.stage.canvas.getBoundingClientRect();
      const at = [x - rect.left, y - rect.top];
      const data = this.editor.data();
      const frame = this.stage.matrices();
      const hit = data && this.stage.scene.pick(this.stage.camera, frame, at[0], at[1], { plates: false });
      const copy = hit && hit.placing !== undefined ? data.placings[hit.placing] : null;
      const index = copy ? this.stage.scene.pickPart(frame, at[0], at[1], hit.placing) : null;
      const part = index === null ? null : (data.objects[copy.object].part_list || [])[index];
      return { copy, at, part: part ? part.id : null };
    },

    // Asks how each of `count` drawings of one import comes in, until an
    // answer is for all of them (SvgSplitDialog.cpp
    // `import_svg_files_by_gizmo`).
    asking(count) {
      let left = count;
      let all = null;
      return async (name) => {
        left -= 1;
        if (all) return all;
        const answer = await window.SvgAsk.askImport(name, left > 0);
        if (answer && answer.all) all = answer;
        return answer;
      };
    },

    // Adds a drawing the way the person says: whole, or taken apart. Only
    // a part is asked about; the others are the same either way.
    async bring(kind, copy, at, source, how = this.asking(1)) {
      if (this.editor.busy) return;
      if (kind !== 'part') { await this.add(kind, copy, at, source); return; }
      const answer = await how(source.name || source.path.split(/[\\/]/).pop());
      if (!answer) return;
      if (answer.split) await this.split(copy, at, source);
      else await this.add(kind, copy, at, source);
    },

    // ---- adding ----

    // Adds the drawing of `source` (asked for when none is given) as `kind`
    // to `copy`'s object through the pixel `at`, or as an object of its own
    // when no copy is given, near where the pixel is on the plate.
    async add(kind, copy, at, source = null) {
      const from = source || await this.choose();
      if (from) await this.put(copy, at, { kind, ...from });
    },

    // "SVG (Split)": a part for each shape of the drawing, once it is said
    // which filament each of its colours has (`create_volume_split`).
    async split(copy, at, source = null) {
      const from = source || await this.choose();
      if (!from || this.editor.busy) return;
      let filaments;
      try {
        filaments = await window.SvgAsk.askFilaments(
          () => this.call('svg_split', from),
          (colour) => this.send('filament_edit', { op: 'add', colour }),
        );
      } catch (error) {
        this.fail(error);
        return;
      }
      await this.put(copy, at, { kind: 'part', split: true, filaments, ...from });
    },

    // "Shape...": a simple shape, asked for first (`create_shape`).
    async addShape(kind, copy, at) {
      const asked = await window.SvgAsk.askShape({
        colours: kind === 'negative' ? null : this.filaments(),
        surface: Boolean(copy),
        ...this.drawing(),
      });
      if (asked) await this.put(copy, at, { kind, ...asked });
    },

    // The colours of the project's filaments, the mixed ones left out.
    filaments() {
      const project = this.host.project();
      const colours = project.colours || [];
      return Array.from({ length: Math.max(project.filament_count || 1, 1) }, (_, at) => colours[at] || '');
    },

    // How the dialog of a shape draws one.
    drawing() {
      return { draw: (shape) => this.call('svg_shape', { shape }), picture: (shape) => this.picture(shape) };
    },

    // "Edit shape...": the shape a part was made of, changed.
    async editShape() {
      const o = this.open;
      const asked = await window.SvgAsk.askShape({
        was: { ...o.info.shape, depth: o.info.own_depth },
        colours: o.info.kind === 'negative' ? null : this.filaments(),
        filament: o.info.filament,
        ...this.drawing(),
      });
      if (!asked || this.open !== o) return;
      const ids = { object: o.object, part: o.part, copy: o.copy };
      const own = o.info.kind === 'negative' ? {} : { filament: asked.filament };
      if (await this.send('svg_edit', { op: 'shape', ...ids, shape: asked.shape, ...own })) this.reread();
    },

    // Adds what `asked` says to `copy`'s object through the pixel `at`, or
    // as an object of its own.
    async put(copy, at, asked) {
      if (this.editor.busy) return;
      const answer = await this.send('svg_edit', { op: 'add', ...asked, ...this.placeOf(copy, at) });
      if (answer) await this.show(answer, copy);
    },

    // Where a call adds something: into `copy`'s object through the pixel
    // `at`, or near there on the plate.
    placeOf(copy, at) {
      const args = {};
      if (copy) {
        args.object = this.editor.data().objects[copy.object].id;
        args.copy = copy.id;
        if (at) {
          const ray = this.stage.camera.ray(at[0], at[1]);
          args.origin = ray.origin;
          args.direction = ray.direction;
        }
      } else if (at) {
        const ground = this.stage.camera.onGround(at[0], at[1]);
        if (ground) args.at = [ground[0], ground[1]];
      }
      return args;
    },

    // Selects the part an edit made, in `copy`'s object or one of its own,
    // and opens the panel on it.
    async show(answer, copy) {
      const data = this.editor.data();
      const id = copy ? copy.id : answer.made[0];
      const placing = data.placings.find((each) => each.id === id);
      if (!placing || answer.part === null) return;
      const object = data.objects[placing.object];
      if ((object.part_list || []).length > 1) this.stage.selectParts(placing.id, [answer.part]);
      else this.stage.select([placing.id]);
      if (this.editor.tool !== 'svg') { this.editor.setTool(null); this.editor.tool = 'svg'; }
      await this.edit(object.id, answer.part, placing.id);
    },

    // One call that edits: its answer taken, or what refused it said.
    async send(name, args) {
      this.editor.busy = true;
      try {
        const answer = await this.call(name, args);
        this.editor.take(answer);
        return answer;
      } catch (error) {
        this.fail(error);
        return null;
      } finally {
        this.editor.busy = false;
        this.editor.refresh();
      }
    },

    // ---- the part the panel is on ----

    // The drawing selected: a part, or an object of one drawing.
    selected() {
      const editor = this.editor;
      const items = editor.partItems();
      if (items.length === 1) return items[0].part.svg ? { object: items[0].objectId, part: items[0].id, copy: items[0].copy.id } : null;
      const chosen = editor.chosen();
      if (!chosen || editor.partMode() || chosen.copies.length !== 1) return null;
      const object = editor.data().objects[chosen.copies[0].object];
      const list = object.part_list || [];
      return list.length === 1 && list[0].svg ? { object: object.id, part: list[0].id, copy: chosen.copies[0].id } : null;
    },

    // The copy the panel is on.
    copy() {
      return this.editor.data().placings.find((each) => each.id === this.open.copy);
    },

    async start() {
      const at = this.selected();
      if (at) await this.edit(at.object, at.part, at.copy);
      else this.editor.setTool(null);
    },

    async edit(object, part, copy) {
      let info;
      try {
        info = await this.call('svg_part', { object, part, copy });
      } catch (error) {
        this.fail(error);
        this.editor.setTool(null);
        return;
      }
      const lock = this.open && this.open.part === part ? this.open.lock : info.even;
      this.open = { object, part, copy, info, lock, error: null };
      this.editor.refresh();
      this.panel();
    },

    close() {
      this.open = null;
      if (this.panelNode) this.panelNode.hidden = true;
    },

    // What is selected changed, or the scene.
    follow() {
      const o = this.open;
      if (!o) return;
      const at = this.selected();
      if (!at) { this.editor.setTool(null); return; }
      if (at.part !== o.part || at.copy !== o.copy) this.edit(at.object, at.part, at.copy);
    },

    reread() {
      const o = this.open;
      if (o) this.edit(o.object, o.part, o.copy);
    },

    // Changes the part, then describes it again: a turn moves the figure
    // for its distance, a scale its curves and so its warnings.
    async set(change) {
      const o = this.open;
      if (!o || this.editor.busy) return;
      this.editor.busy = true;
      try {
        const answer = await this.call('svg_edit', { op: 'set', object: o.object, part: o.part, copy: o.copy, ...change });
        this.editor.take(answer);
        o.error = null;
      } catch (error) {
        o.error = error.message;
      } finally {
        this.editor.busy = false;
        this.editor.refresh();
      }
      if (this.open !== o) return;
      const error = o.error;
      await this.edit(o.object, o.part, o.copy);
      if (error && this.open) { this.open.error = error; this.panel(); }
    },

    // ---- its file ----

    fileMenu(anchor) {
      const o = this.open;
      const i = o.info;
      const box = anchor.getBoundingClientRect();
      const ids = { object: o.object, part: o.part };
      this.host.menu(box.left, box.bottom + 4, [
        [t('Reload SVG file from disk.'), () => this.set({ file: 'reload' }), { disabled: !i.on_disk }],
        [`${t('Change file')}...`, async () => { const file = await this.choose(); if (file) await this.set({ file }); }, { title: t('Change to another .svg file') }],
        [t('Forget the file path'), async () => { if (await this.send('svg_edit', { op: 'forget', ...ids })) this.reread(); }, { disabled: !i.path, title: t("Do NOT save local path to 3MF file.\nAlso disables 'reload from disk' option.") }],
        null,
        [t('Bake'), async () => { if (await this.send('svg_edit', { op: 'bake', ...ids })) this.editor.setTool(null); }, { title: t('Bake into model as uneditable part') }],
        [`${t('Save as')}...`, async () => {
          const path = await this.host.pick('svg_save', `${i.name || 'drawing'}.svg`);
          if (path && await this.send('svg_save_as', { ...ids, path })) this.reread();
        }, { title: t("Save as '.svg' file") }],
        window.ImageTrace.outlineItem(o.object, o.part, o.copy),
      ]);
    },

    // Asked before a project is saved that would hold where a drawing's
    // file is on this computer for the first time (Plater.cpp, "Private
    // protection"). Not as the reference: "No" leaves out the path alone,
    // where there it leaves every drawing in the project uneditable. False
    // when the person changed their mind.
    async beforeSaving(project) {
      const { parts } = await this.host.call('svg_paths', { project });
      if (!parts.some((part) => !this.asked.has(part))) return true;
      const { answer } = await window.askThree({
        title: t('Private protection'),
        text: 'The project holds the SVG drawings themselves. Should it also hold where their files are on this computer, so that they can be reloaded from there?',
        answers: [['yes', t('Yes')], ['no', t('No')], ['cancel', t('Cancel')]],
      });
      if (answer === 'cancel') return false;
      if (answer === 'no') {
        const changed = await this.host.call('svg_edit', { project, op: 'forget_all' });
        const shown = this.host.project();
        if (shown && shown.id === project) { this.editor.take(changed); this.reread(); }
      } else {
        for (const part of parts) this.asked.add(part);
      }
      return true;
    },

    faceCamera() {
      const camera = this.stage.camera;
      const view = camera.perspective ? { eye: camera.position, forward: camera.forward } : { forward: camera.forward };
      this.set({ face_camera: view, keep_up: true });
    },

    // ---- the panel ----

    panel() {
      const { el } = this.host;
      if (!this.panelNode) {
        this.panelNode = el('div', { className: 'edit-panel overlay cut-panel text-panel svg-panel', id: 'svg-panel', hidden: true });
        this.panelNode.setAttribute('role', 'group');
        this.panelNode.setAttribute('aria-label', t('SVG'));
        this.host.stageNode.append(this.panelNode);
      }
      const node = this.panelNode;
      const o = this.open;
      if (!o) { node.hidden = true; return; }
      const i = o.info;
      const rows = [GL.panels.head(t('SVG'))];
      // The drawing, its name and its file's menu.
      const head = el('div', { className: 'svg-file' });
      const picture = this.picture(i.picture);
      if (picture) head.append(picture);
      const name = el('span', { className: 'svg-name', textContent: !i.name ? t('Unknown filename') : i.made ? i.name : `${i.name}.svg` });
      if (i.path) name.title = fmt(t('SVG file path is "%1%"'), i.path);
      const more = el('button', { type: 'button', className: 'icon tool', textContent: '⋯', title: t('SVG actions') });
      more.setAttribute('aria-label', t('SVG actions'));
      more.setAttribute('aria-haspopup', 'menu');
      more.addEventListener('click', () => this.fileMenu(more));
      head.append(name, more);
      rows.push(head);
      // One that is a simple shape: what it is, and its dialog
      // (`draw_simple_shape`).
      if (i.shape) {
        const change = el('button', { type: 'button', textContent: `${t('Edit shape')}...`, title: t('Change the shape, its proportions or corners.') });
        change.addEventListener('click', () => this.editShape());
        rows.push(this.row(t('Shape'), [change]));
      }
      // A colour of a traced picture (`draw_image_trace`).
      if (i.trace) {
        const change = el('button', { type: 'button', textContent: `${t('Edit trace')}...`, title: t('Change the colours, threshold, smoothing or size of the traced image.') });
        change.addEventListener('click', () => window.ImageTrace.edit(o.object, o.part, this.copy()));
        const which = i.trace[1] > 1 ? ` (${fmt(t('colour %1% of %2%'), ...i.trace)})` : '';
        rows.push(this.row(`${t('Traced image')}${which}`, [change], t('Moving, rotating, scaling and surface projection of this part is applied to all colours of the image. Depth and filament are set per part.')));
      }
      if (o.error) rows.push(el('p', { className: 'cut-note cut-warning', textContent: o.error }));
      if (i.warnings.length) {
        const note = el('p', { className: 'cut-note', textContent: i.warnings.slice(0, SHOWN).join('\n') + (i.warnings.length > SHOWN ? '\n…' : ''), title: i.warnings.join('\n') });
        rows.push(note);
      }
      rows.push(this.row(t('Depth'), [this.number(i.depth, DEPTH, 0.1, t('Depth'), (depth) => this.set({ depth }))], t('Size in emboss direction.')));
      // "Size", the two kept in proportion while they are locked.
      if (i.size) {
        const [w, h] = i.size;
        const sized = (axis) => (value) => {
          const size = [w, h];
          size[axis] = value;
          const other = 1 - axis;
          if (o.lock && i.size[axis] > 1e-6) size[other] = Math.min(Math.max(i.size[other] * value / i.size[axis], SIZE[0]), SIZE[1]);
          this.set({ size });
        };
        const lock = el('button', { type: 'button', className: 'icon tool', title: t('Lock/unlock the aspect ratio of the SVG.') });
        lock.setAttribute('aria-label', lock.title);
        lock.setAttribute('aria-pressed', String(o.lock));
        lock.append(icon(o.lock ? 'M4,7h8v6.5h-8ZM5.5,7v-2.5a2.5,2.5,0,0,1,5,0v2.5' : 'M4,7h8v6.5h-8ZM5.5,7v-2.5a2.5,2.5,0,0,1,4.8-1'));
        lock.addEventListener('click', () => { o.lock = !o.lock; this.panel(); });
        const reset = this.button('M3,8a5,5,0,1,0,1.7-3.8M3,2.5v3h3', t('Reset scale'), () => this.set({ reset_scale: true }), !i.scaled);
        rows.push(this.row(t('Size'), [
          this.number(w, SIZE, 0.1, t('Width of SVG.'), sized(0), '×'),
          this.number(h, SIZE, 0.1, t('Height of SVG.'), sized(1)),
          lock, reset,
        ]));
      }
      const surface = el('input', { type: 'checkbox', checked: i.use_surface, disabled: !i.use_surface && !i.ground });
      surface.addEventListener('change', () => this.set({ use_surface: surface.checked }));
      const tip = i.kind === 'part'
        ? t('Wrap the shape onto the curved surface under it. As a part it stands Depth out of the surface.')
        : t('Wrap the shape onto the curved surface under it. As a modifier or cut it reaches Depth into the object, following the surface (a modifier on another filament colours the surface it covers).');
      rows.push(el('label', { className: 'edit-check', title: tip }, surface, ` ${t('Use surface')}`));
      if (i.ground && !i.use_surface) {
        rows.push(this.slider(t('From surface'), i.distance || 0, [-2 * i.depth, 2 * i.depth], 0.01, 'mm', t('Distance of the center of the SVG to the model surface.'), (distance) => this.set({ distance }), t('Reset distance')));
      }
      rows.push(this.slider(t('Rotation'), i.angle, ANGLE, 0.1, '°', t('Rotate text Clock-wise.'), (angle) => this.set({ angle }), t('Reset rotation')));
      const face = el('button', { type: 'button', textContent: t('Face the camera') });
      face.addEventListener('click', () => this.faceCamera());
      rows.push(this.row(t('Mirror'), [
        this.button('M8,1.5v13M6,4v8h-4.5ZM10,4v8h4.5Z', t('Mirror vertically'), () => this.set({ mirror: 'x' })),
        this.button('M1.5,8h13M4,6h8v-4.5ZM4,10h8v4.5Z', t('Mirror horizontally'), () => this.set({ mirror: 'y' })),
        face,
      ]));
      // "Operation": the last solid part stays one.
      const kinds = el('div', { className: 'joined segmented text-kinds' });
      kinds.setAttribute('role', 'group');
      kinds.setAttribute('aria-label', t('Operation'));
      for (const [value, label, title] of [['part', t('Join'), t('Click to change text into object part.')], ['negative', tc('EmbossOperation', 'Cut'), t('Click to change part type into negative volume.')], ['modifier', t('Modifier'), t('Click to change part type into modifier.')]]) {
        const stays = i.only_part && value !== 'part';
        const button = el('button', { type: 'button', textContent: label, title: stays ? t("You can't change a type of the last solid part of the object.") : title, disabled: stays });
        button.setAttribute('aria-pressed', String(i.kind === value));
        button.addEventListener('click', () => { if (i.kind !== value) this.set({ kind: value }); });
        kinds.append(button);
      }
      rows.push(this.row(t('Operation'), [kinds]));
      const focus = document.activeElement && node.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') : null;
      node.replaceChildren(...rows);
      node.hidden = false;
      // The control in use keeps the keys though it is drawn anew.
      if (focus) [...node.querySelectorAll('[aria-label]')].find((each) => each.getAttribute('aria-label') === focus)?.focus();
    },

    picture(shape) {
      if (!shape || !shape.d) return null;
      const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      svg.setAttribute('viewBox', shape.box.join(' '));
      svg.setAttribute('aria-hidden', 'true');
      svg.setAttribute('class', 'svg-picture');
      const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      path.setAttribute('d', shape.d);
      path.setAttribute('fill-rule', 'evenodd');
      svg.append(path);
      return svg;
    },

    row(label, controls, title = '') {
      const { el } = this.host;
      return el('div', { className: 'cut-row', title }, el('span', { className: 'cut-part', textContent: label }), el('span', { className: 'cut-line' }, ...controls));
    },

    button(path, label, run, disabled = false) {
      const button = this.host.el('button', { type: 'button', className: 'icon tool', title: label, disabled });
      button.setAttribute('aria-label', label);
      button.append(icon(path));
      button.addEventListener('click', run);
      return button;
    },

    number(value, [lo, hi], step, label, done, unit = 'mm') {
      const { el } = this.host;
      const input = el('input', { type: 'number', className: 'text-number', min: lo, max: hi, step, value: round(value, 2) });
      input.setAttribute('aria-label', label);
      input.addEventListener('change', () => {
        const wanted = Number(input.value);
        if (!Number.isFinite(wanted) || input.value === '') { input.value = round(value, 2); return; }
        done(Math.min(Math.max(wanted, lo), hi));
      });
      return el('span', { className: 'text-unit' }, input, el('span', { className: 'quiet', textContent: unit }));
    },

    slider(label, value, [lo, hi], step, unit, tip, done, resets) {
      const { el } = this.host;
      const said = (number) => `${round(number, 2)} ${unit}`;
      const range = el('input', { type: 'range', min: lo, max: hi, step, value });
      range.setAttribute('aria-label', label);
      const out = el('span', { className: 'simplify-value', textContent: said(value) });
      range.addEventListener('input', () => { out.textContent = said(range.value); });
      range.addEventListener('change', () => done(Number(range.value)));
      const reset = this.button('M3,8a5,5,0,1,0,1.7-3.8M3,2.5v3h3', resets, () => done(0), Math.abs(value) < 1e-3);
      return this.row(label, [range, out, reset], tip);
    },
  };

  const round = (value, digits) => {
    const power = 10 ** digits;
    const rounded = Math.round((Number(value) || 0) * power) / power;
    return Object.is(rounded, -0) ? 0 : rounded;
  };

  const icon = (path) => {
    const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    node.setAttribute('viewBox', '0 0 16 16');
    node.setAttribute('aria-hidden', 'true');
    const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    line.setAttribute('d', path);
    node.append(line);
    return node;
  };

  GL.svger = svger;
})(window.EdgeGL);
