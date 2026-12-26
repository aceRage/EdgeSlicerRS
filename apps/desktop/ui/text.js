'use strict';

// "Emboss" [T]: text made into a part of an object, or an object of its
// own (Gizmos/GLGizmoEmboss.cpp with Jobs/EmbossJob.cpp). As the
// reference's tool, it works on a text part that exists: opened with a
// text part selected, it edits it; opened with an object selected, it
// first adds a text where the line of sight through the middle of the
// object's box meets it (`start_create_volume_without_position`), or
// below the object when it meets nothing; opened with nothing selected,
// it makes an object of a text on the plate (`CreateObjectJob`). "Add
// part" / "Add negative part" / "Add modifier" ▸ "Text" in the object
// menu add one where the menu was opened (`create_volume` at the mouse).
//
// The panel is the reference's: the text, "Font" with italic and bold,
// "Height", "Depth", "Advanced" (alignment, gaps, boldness, skew, the
// distance from the surface, the rotation and "Set text to face camera")
// and "Operation" ("Join", "Cut", "Modifier"). Every change remakes the
// part in the session at once, as the reference's jobs do; the changes
// made while the tool stays open on one text are one step of the
// history ("Emboss attribute change"). The fonts are the session's
// (`text_fonts`): their names, and each drawn in itself for the list.
//
// "Use surface" cuts the text from the surface it stands on and remakes
// it on every change, as `UpdateSurfaceVolumeJob` does; the session keeps
// the surface between changes.
//
// "Per glyph" sets every letter out on the object by itself; while the
// tool is open the outlines its lines are laid along are drawn
// (TextLines.cpp `TextLinesModel::render`).
//
// "Curve" bends the text along an arc, whose circle and middle are drawn
// while the tool is open (GLGizmoEmboss.cpp `draw_curve`,
// `render_bend_overlay`).
//
// "Insert" puts shapes, symbols and SVGs among the letters
// (EmbossInsert.cpp). A drawing stands for a character of the text that no
// font has; the box the text is typed in gets a font of the text's own
// drawings, so that they stand there as in the reference's box.
//
// Not here yet, and so not offered: the style list, dragging the text over
// the surface and the 3D handles.
(function (GL) {
  const M = GL.math;

  // How long the panel waits after a change before the part is made again.
  const SETTLE_MS = 250;
  // GLGizmoEmboss.cpp `limits`.
  const LIMITS = { size: [0.1, 1000], depth: [0.01, 1e4], skew: [-1, 1], boldness: [-0.5, 0.5], angle: [-180, 180] };

  // The outlines a text is laid along (`TextLinesModel::init`'s grey).
  const LINES = [0.7, 0.7, 0.7, 0.85];
  const LINES_WIDTH = 4;
  // The circle of a curved text (`render_bend_overlay`).
  const ARC = [0, 0.59, 0.53, 1];
  const ARC_WIDTH = 2;

  // Where a curve starts, and how large its circle may be, in mm.
  const CURVE = { angle: 120, radius: 20, radii: [0.1, 10000] };

  const texter = {
    open: null,
    lines: null,
    lastCurve: null,
    fonts: null,
    previews: new Map(),

    init(host, editor) {
      this.host = host;
      this.editor = editor;
      this.stage = host.stage;
    },

    active() {
      return Boolean(this.open);
    },

    data() {
      return this.editor.data();
    },

    call(name, args) {
      return this.host.call(name, { project: this.host.project().id, ...args });
    },

    async loadFonts() {
      if (this.fonts) return this.fonts;
      this.fonts = await this.host.call('text_fonts', {});
      this.faces = new Map();
      for (const family of this.fonts.families) {
        for (const face of family.faces) this.faces.set(face.id, { ...face, family });
      }
      return this.fonts;
    },

    // ---- opening ----

    // The tool opened from the toolbar or by T: what is selected decides.
    async start() {
      const editor = this.editor;
      const items = editor.partItems();
      if (items.length === 1 && items[0].part.text) { await this.edit(items[0].objectId, items[0].id, items[0].copy.id); return; }
      const chosen = editor.chosen();
      if (chosen && !editor.partMode() && chosen.copies.length === 1) {
        await this.add('part', chosen.copies[0], this.middleOf(chosen.copies[0]));
        return;
      }
      if (!chosen) { await this.add('part', null, null); return; }
      editor.setTool(null);
    },

    // The pixel at the middle of a copy's box as the view shows it: what
    // the reference casts its ray through (`find_closest`: the middle of
    // the copy's outline on the screen).
    middleOf(copy) {
      if (!copy.box) return null;
      const frame = this.stage.matrices();
      const at = this.editor.toView(frame, M.centre(copy.box));
      return at;
    },

    // Adds a text of `kind` to `copy`'s object through the pixel `at`, or
    // an object of a text when no copy is given.
    async add(kind, copy, at) {
      try {
        await this.loadFonts();
      } catch (error) {
        this.host.say(error.message, true);
        this.editor.setTool(null);
        return;
      }
      if (this.fonts.default === null || this.fonts.default === undefined) {
        this.host.say(t('No font is installed that the text can be written in.'), true);
        this.editor.setTool(null);
        return;
      }
      const style = { ...this.fonts.style, face: this.fonts.default, angle: 0 };
      const args = { op: 'add', kind, style };
      if (copy) {
        const data = this.data();
        args.object = data.objects[copy.object].id;
        args.copy = copy.id;
        if (at) {
          const ray = this.stage.camera.ray(at[0], at[1]);
          args.origin = ray.origin;
          args.direction = ray.direction;
        }
      }
      this.editor.busy = true;
      let answer;
      try {
        answer = await this.call('text_edit', args);
      } catch (error) {
        this.host.say(error.message, true);
        this.editor.setTool(null);
        return;
      } finally {
        this.editor.busy = false;
      }
      this.editor.take(answer);
      const data = this.data();
      let placing;
      if (copy) {
        placing = data.placings.find((each) => each.id === copy.id);
      } else {
        placing = data.placings.find((each) => each.id === answer.made[0]);
      }
      if (!placing || answer.part === null) return;
      const object = data.objects[placing.object];
      // The part made is selected, the tool on it; an object of one text
      // is selected whole.
      if ((object.part_list || []).length > 1) this.stage.selectParts(placing.id, [answer.part]);
      else this.stage.select([placing.id]);
      if (this.editor.tool !== 'text') this.editor.tool = 'text';
      await this.edit(object.id, answer.part, placing.id, true);
    },

    // Opens the panel on a text part: its description from the session.
    async edit(objectId, part, copy, fresh = false) {
      let info;
      try {
        await this.loadFonts();
        info = await this.call('text_part', { object: objectId, part, copy });
      } catch (error) {
        this.host.say(error.message, true);
        this.editor.setTool(null);
        return;
      }
      const face = info.face ?? this.fonts.default;
      this.open = {
        object: objectId, part, copy,
        style: { ...info.style, face, angle: round(info.angle, 2), distance: info.distance },
        kind: info.kind, onlyPart: info.only_part,
        // A font not found here: only the font can be chosen, then "Apply"
        // (`m_is_unknown_font`).
        unknown: info.face === null ? (info.face_name || '') : null,
        lost: info.lost,
        // The first change made after opening is a step of its own; the
        // rest join it.
        merge: fresh,
        timer: null, error: null, sent: 0, touched: {},
      };
      this.editor.refresh();
      this.panel();
      this.askLines();
      this.askBoxFont();
    },

    // ---- drawings among the letters ----

    // The font of the text's drawings, for its box (`create_text_box_glyphs`).
    async askBoxFont() {
      const o = this.open;
      if (!o) return;
      const { face, inline } = o.style;
      const key = inline && inline.length ? JSON.stringify([face, inline]) : '';
      if (key === this.boxKey) return;
      this.boxKey = key;
      let made = null;
      if (key) {
        try {
          const { font } = await this.call('text_box_font', { face, inline });
          const bytes = new Uint8Array(font.length / 2).map((_, at) => parseInt(font.substr(2 * at, 2), 16));
          made = await new FontFace('text-drawings', bytes.buffer).load();
        } catch {
          // The box shows a mark for a character without a font; the part
          // itself is not touched by it.
        }
      }
      if (this.boxKey !== key) return;
      if (this.boxFont) document.fonts.delete(this.boxFont);
      this.boxFont = made;
      if (made) document.fonts.add(made);
    },

    toggleInsert(anchor) {
      const { el } = this.host;
      if (!this.insertNode) {
        this.insertNode = el('div', { className: 'overlay text-insert', hidden: true });
        this.insertNode.setAttribute('role', 'dialog');
        this.insertNode.setAttribute('aria-label', t('Insert'));
        this.insertNode.addEventListener('keydown', (event) => {
          if (event.key !== 'Escape') return;
          this.closeInsert();
          event.stopPropagation();
        });
        this.host.stageNode.append(this.insertNode);
      }
      const node = this.insertNode;
      if (!node.hidden) { this.closeInsert(); return; }
      if (this.listNode) this.listNode.hidden = true;
      this.insertNote = '';
      this.offered = null;
      const box = anchor.getBoundingClientRect();
      const stage = this.host.stageNode.getBoundingClientRect();
      node.style.left = `${box.left - stage.left}px`;
      node.style.top = `${box.bottom - stage.top + 4}px`;
      node.hidden = false;
      this.offer();
    },

    closeInsert() {
      if (this.insertNode) this.insertNode.hidden = true;
    },

    // Asks what there is to insert and shows it: the shapes and symbols, and
    // the drawings of the project's texts.
    async offer() {
      this.insertPanel();
      try {
        this.offered = await this.call('text_shapes', { face: this.open.style.face });
      } catch (error) {
        this.insertNote = error.message;
      }
      if (this.open) this.insertPanel();
    },

    insertPanel() {
      const { el } = this.host;
      const node = this.insertNode;
      const all = this.offered;
      const focused = document.activeElement && document.activeElement.id;
      const tabs = el('div', { className: 'joined segmented' });
      tabs.setAttribute('role', 'tablist');
      const tab = this.insertTab || 'shapes';
      for (const [value, label] of [['shapes', t('Shapes')], ['symbols', t('Symbols')], ['own', t('My SVGs')]]) {
        const button = el('button', { type: 'button', textContent: label, id: `text-insert-${value}` });
        button.setAttribute('role', 'tab');
        button.setAttribute('aria-selected', String(tab === value));
        button.setAttribute('aria-pressed', String(tab === value));
        button.addEventListener('click', () => { this.insertTab = value; this.insertPanel(); });
        tabs.append(button);
      }
      const rows = [tabs];
      const body = el('div', { className: 'text-insert-body' });
      const group = (title, buttons) => {
        const grid = el('div', { className: 'text-insert-grid' }, ...buttons);
        grid.setAttribute('role', 'group');
        grid.setAttribute('aria-label', title);
        body.append(el('p', { className: 'quiet', textContent: title }), grid);
      };
      const button = (shape, label, run, scale) => {
        const one = el('button', { type: 'button', className: 'icon tool', title: label, disabled: !shape.d });
        one.setAttribute('aria-label', label.split('\n')[0]);
        if (shape.d) one.append(sample(shape, scale));
        one.addEventListener('click', run);
        return one;
      };
      const note = (text, warn = false) => el('p', { className: warn ? 'quiet text-held' : 'quiet', textContent: text });
      if (all && tab === 'shapes') {
        if (!all.shapes.length) body.append(note(t('The shape library is missing from the installation.'), true));
        const groups = new Map();
        for (const shape of all.shapes) groups.set(shape.category, [...(groups.get(shape.category) || []), shape]);
        for (const [title, shapes] of groups) group(title, shapes.map((shape) => button(shape, shape.name, (event) => this.insertDrawing({ id: shape.id }, event.shiftKey))));
      } else if (all && tab === 'symbols') {
        if (!all.symbols.length) body.append(note(t('The symbol font is missing from the installation.'), true));
        for (const { title, marks } of all.symbols) {
          group(title, marks.map((mark) => {
            const tip = mark.lacking ? `${mark.code}\n${t('The selected font lacks it: drawn with the bundled symbol font.')}` : mark.code;
            return button(mark, tip, (event) => this.insertText(mark.ch, event.shiftKey), 100);
          }));
        }
      } else if (all) {
        const from = el('button', { type: 'button', textContent: `${t('From SVG file')}...` });
        from.title = t('The SVG is embedded into the project (not its location on disk). Colours are ignored: the drawing becomes one solid silhouette.');
        from.addEventListener('click', () => this.insertFile());
        body.append(from);
        if (all.own.length) group(t('Used in this project'), all.own.map((own) => button(own, own.name, (event) => this.insertDrawing({ key: own.key }, event.shiftKey))));
        else body.append(note(t('SVGs used in this project are listed here.')));
      }
      rows.push(body);
      rows.push(this.insertNote ? note(this.insertNote, true) : note(t('Shift + click inserts more than one.')));
      node.replaceChildren(...rows);
      const again = focused && document.getElementById(focused);
      if (again && node.contains(again)) again.focus();
    },

    async insertFile() {
      const path = await this.host.pick('svg', this.host.remembered.get('svg') || '');
      if (!path || !this.open) return;
      this.host.remembered.set('svg', path);
      await this.insertDrawing({ path }, false);
    },

    // A drawing gets its place in the text's table, then its character goes
    // where the caret is (`insert_shape`).
    async insertDrawing(what, more) {
      const o = this.open;
      if (!o) return;
      let made;
      try {
        made = await this.call('text_insert', { face: o.style.face, inline: o.style.inline || [], text: o.style.text, what });
      } catch (error) {
        this.insertNote = error.message;
        this.insertPanel();
        return;
      }
      if (this.open !== o) return;
      this.insertNote = '';
      o.style.inline = made.inline;
      this.askBoxFont();
      this.insertText(made.ch, more);
    },

    insertText(ch, more) {
      const o = this.open;
      const input = document.getElementById('text-input');
      if (!o || !input) return;
      const [from, to] = o.caret || [input.value.length, input.value.length];
      input.setRangeText(ch, from, to, 'end');
      o.caret = [from + ch.length, from + ch.length];
      o.style.text = input.value;
      if (!more) this.closeInsert();
      this.changed(true);
      if (!more) {
        const box = document.getElementById('text-input');
        box.focus();
        box.setSelectionRange(...o.caret);
      }
    },

    // ---- the outlines the lines of the text are laid along ----

    async askLines() {
      const o = this.open;
      if (!o || !(o.style.per_glyph || o.style.curve) || o.unknown !== null) { this.dropLines(); return; }
      let found;
      try {
        found = await this.call('text_lines', { object: o.object, part: o.part, copy: o.copy });
      } catch {
        // Only a drawing: the text itself says what is wrong with it.
        found = { lines: [], curve: null };
      }
      if (this.open !== o) return;
      this.dropLines();
      o.arc = found.curve;
      this.arcNotes();
      if (found.lines.length) this.lines = this.stage.renderer.lines(found.lines);
      this.stage.frame();
    },

    dropLines() {
      if (!this.lines) return;
      this.stage.renderer.drop(this.lines);
      this.lines = null;
      this.stage.frame();
    },

    draw(frame) {
      if (!this.lines || !this.open) return;
      const { renderer } = this.stage;
      renderer.blend(true);
      const curved = Boolean(this.open.style.curve);
      renderer.drawLines(this.lines, M.multiply(frame.projection, frame.view), curved ? ARC : LINES, curved ? ARC_WIDTH : LINES_WIDTH);
      renderer.blend(false);
    },

    close() {
      const o = this.open;
      if (!o) return;
      if (o.timer) this.flush();
      this.open = null;
      this.dropLines();
      if (this.listNode) this.listNode.hidden = true;
      this.closeInsert();
      if (this.panelNode) this.panelNode.hidden = true;
    },

    // What is selected changed, or the scene: the tool stays on its part
    // while it is there and selected (an undo may take it away).
    follow() {
      const o = this.open;
      if (!o) return;
      const data = this.data();
      const object = data && data.objects.find((each) => each.id === o.object);
      const part = object && (object.part_list || []).find((each) => each.id === o.part);
      if (!part || !part.text) { this.editor.setTool(null); return; }
      const items = this.editor.partItems();
      const whole = !this.editor.partMode() && (object.part_list || []).length === 1 && this.stage.selection().size === 1;
      const selected = whole || (items.length === 1 && items[0].id === o.part);
      if (!selected) {
        // Another text part selected: the tool goes to it.
        if (items.length === 1 && items[0].part.text) { this.edit(items[0].objectId, items[0].id, items[0].copy.id); return; }
        this.editor.setTool(null);
      }
    },

    // After an undo or a redo the part is described again.
    reread() {
      const o = this.open;
      if (o) this.edit(o.object, o.part, o.copy, false);
    },

    // ---- making the part again ----

    changed(now = false) {
      const o = this.open;
      if (!o || o.unknown !== null) { this.panel(); return; }
      if (o.timer) clearTimeout(o.timer);
      o.timer = setTimeout(() => this.flush(), now ? 0 : SETTLE_MS);
      this.panel();
    },

    async flush(extra = {}) {
      const o = this.open;
      if (!o) return;
      if (o.timer) { clearTimeout(o.timer); o.timer = null; }
      if (this.editor.busy) { o.timer = setTimeout(() => this.flush(extra), SETTLE_MS); return; }
      o.sent += 1;
      const sent = o.sent;
      const args = { op: 'set', object: o.object, part: o.part, copy: o.copy, kind: o.kind, style: { ...o.style }, merge: o.merge, ...extra };
      // The turn and the distance are sent once the person set them: they
      // move the part, and the panel shows them rounded.
      if (!o.touched.angle) delete args.style.angle;
      if (!o.touched.distance || o.style.distance === null || o.style.distance === undefined) delete args.style.distance;
      this.editor.busy = true;
      try {
        const answer = await this.call('text_edit', args);
        if (this.open !== o) return;
        o.merge = true;
        o.error = null;
        this.editor.take(answer);
        this.askLines();
      } catch (error) {
        if (this.open === o && sent === o.sent) o.error = error.message;
      } finally {
        this.editor.busy = false;
        this.panel();
      }
    },

    // ---- the fonts ----

    face() {
      return this.faces ? this.faces.get(this.open.style.face) : null;
    },

    // A face of the family nearest the weight and slant asked for.
    faceOf(family, weight, italic) {
      let best = null;
      for (const face of family.faces) {
        const score = (face.italic === italic ? 0 : 10000) + Math.abs(face.weight - weight);
        if (!best || score < best.score) best = { score, face };
      }
      return best ? best.face : null;
    },

    // The family's sample, drawn in itself: asked for once.
    preview(face, node) {
      const key = face.id;
      const draw = (shape) => {
        if (!shape || !shape.d) return;
        const [x, y, w, h] = shape.box;
        const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        svg.setAttribute('viewBox', `${x} ${y} ${w} ${h}`);
        svg.setAttribute('aria-hidden', 'true');
        svg.setAttribute('class', 'text-sample');
        const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
        path.setAttribute('d', shape.d);
        path.setAttribute('fill-rule', 'nonzero');
        svg.append(path);
        node.replaceChildren(svg);
      };
      if (this.previews.has(key)) { draw(this.previews.get(key)); return; }
      this.previews.set(key, null);
      this.host.call('text_font_preview', { face: key }).then((shape) => {
        this.previews.set(key, shape);
        if (node.isConnected) draw(shape);
      }).catch(() => {});
    },

    // The list of families (`draw_font_list`): each by its name, drawn in
    // itself as it scrolls into view, with a filter.
    toggleList(anchor) {
      const { el } = this.host;
      if (!this.listNode) {
        this.listNode = el('div', { className: 'overlay text-fonts', hidden: true });
        this.listNode.setAttribute('role', 'listbox');
        this.listNode.setAttribute('aria-label', t('Font'));
        this.host.stageNode.append(this.listNode);
      }
      const node = this.listNode;
      if (!node.hidden) { node.hidden = true; return; }
      this.closeInsert();
      const filter = el('input', { type: 'search', className: 'text-filter' });
      filter.setAttribute('aria-label', t('Font'));
      const list = el('div', { className: 'text-font-list' });
      const observer = new IntersectionObserver((entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          const row = entry.target;
          observer.unobserve(row);
          this.preview(this.faces.get(Number(row.dataset.face)), row.querySelector('.text-font-sample'));
        }
      }, { root: list });
      const fill = () => {
        const wanted = filter.value.trim().toLowerCase();
        const rows = [];
        const current = this.face();
        for (const family of this.fonts.families) {
          if (wanted && !family.name.toLowerCase().includes(wanted)) continue;
          const face = this.faceOf(family, 400, false);
          const row = el('button', { type: 'button', className: 'text-font', title: family.name });
          row.dataset.face = String(face.id);
          row.setAttribute('role', 'option');
          row.setAttribute('aria-selected', String(Boolean(current && current.family === family)));
          row.append(el('span', { className: 'text-font-name', textContent: family.name }), el('span', { className: 'text-font-sample' }));
          row.addEventListener('click', () => {
            node.hidden = true;
            const was = this.face();
            const chosen = this.faceOf(family, was ? was.weight : 400, was ? was.italic : false);
            this.chooseFace(chosen.id);
          });
          rows.push(row);
        }
        list.replaceChildren(...rows);
        for (const row of rows) observer.observe(row);
      };
      filter.addEventListener('input', fill);
      filter.addEventListener('keydown', (event) => { if (event.key === 'Escape') { node.hidden = true; event.stopPropagation(); } });
      fill();
      const skipped = this.fonts.skipped ? el('p', { className: 'quiet text-skipped', textContent: fmt(t('%d fonts could not be read and are not listed.'), this.fonts.skipped) }) : null;
      node.replaceChildren(filter, list, ...(skipped ? [skipped] : []));
      const box = anchor.getBoundingClientRect();
      const stage = this.host.stageNode.getBoundingClientRect();
      node.style.left = `${box.left - stage.left}px`;
      node.style.top = `${box.bottom - stage.top + 4}px`;
      node.hidden = false;
      filter.focus();
    },

    chooseFace(id) {
      const o = this.open;
      if (!o) return;
      o.style.face = id;
      this.askBoxFont();
      if (o.unknown !== null) { this.panel(); return; }
      this.changed(true);
    },

    // "Set italic" / "Unset italic" (`draw_italic_button`): the family's
    // italic face, else a skew of 0.2; and back.
    toggleItalic() {
      const o = this.open;
      const face = this.face();
      if (!face) return;
      const on = face.italic || Math.abs(o.style.skew || 0) > 1e-9;
      if (on) {
        o.style.skew = 0;
        if (face.italic) o.style.face = this.faceOf(face.family, face.weight, false).id;
      } else {
        const italic = this.faceOf(face.family, face.weight, true);
        if (italic.italic) o.style.face = italic.id;
        else o.style.skew = 0.2;
      }
      this.changed(true);
    },

    // "Set bold" / "Unset bold" (`draw_bold_button`): the family's bold
    // face, else a boldness of 20; and back.
    toggleBold() {
      const o = this.open;
      const face = this.face();
      if (!face) return;
      const bold = face.weight > 450;
      const on = bold || Math.abs(o.style.boldness || 0) > 1e-9;
      if (on) {
        o.style.boldness = 0;
        if (bold) o.style.face = this.faceOf(face.family, 400, face.italic).id;
      } else {
        const heavy = this.faceOf(face.family, 700, face.italic);
        if (heavy.weight > 450) o.style.face = heavy.id;
        else o.style.boldness = 20;
      }
      this.changed(true);
    },

    // "Mirror" about the text's middle, along its own X or Y. The panel's
    // turn is read again, as a mirrored text is turned the other way.
    async mirror(axis) {
      const o = this.open;
      if (!o || o.unknown !== null) return;
      // Its own step of the history.
      o.merge = false;
      await this.flush({ mirror: axis });
      if (this.open === o && !o.error) this.reread();
    },

    // The fonts of the file the chosen one is of, by their numbers.
    collection() {
      const face = this.face();
      if (!face) return [];
      return [...this.faces.values()].filter((each) => each.file === face.file).sort((a, b) => a.number - b.number);
    },

    // "Set text to face camera" (`face_selected_volume_to_camera`).
    faceCamera() {
      const camera = this.stage.camera;
      const view = camera.perspective ? { eye: camera.position, forward: camera.forward } : { forward: camera.forward };
      this.flush({ face_camera: view, keep_up: this.keepUp !== false });
    },

    // ---- the panel ----

    panel() {
      const { el } = this.host;
      if (!this.panelNode) {
        this.panelNode = el('div', { className: 'edit-panel overlay cut-panel text-panel', id: 'text-panel', hidden: true });
        this.panelNode.setAttribute('role', 'group');
        this.panelNode.setAttribute('aria-label', t('Emboss'));
        this.host.stageNode.append(this.panelNode);
      }
      const node = this.panelNode;
      const o = this.open;
      if (!o || !this.faces) { node.hidden = true; return; }
      // A text box being typed in keeps its place: only the rest is drawn.
      const typing = document.activeElement && document.activeElement.id === 'text-input';
      node.hidden = false;
      const s = o.style;
      const face = this.face();
      const locked = o.unknown !== null;
      const rows = [GL.panels.head(t('Emboss'))];
      // The text.
      let input = typing ? document.getElementById('text-input') : null;
      if (!input) {
        input = el('textarea', { id: 'text-input', className: 'text-input', rows: 3, value: s.text, disabled: locked });
        input.setAttribute('aria-label', t('Text'));
        if (o.caret) input.setSelectionRange(...o.caret);
        const caret = () => { o.caret = [input.selectionStart, input.selectionEnd]; };
        input.addEventListener('input', () => { s.text = input.value; caret(); this.changed(); });
        for (const event of ['keyup', 'pointerup', 'select', 'blur']) input.addEventListener(event, caret);
      }
      rows.push(input);
      const insert = el('button', { type: 'button', className: 'text-insert-button', textContent: `${t('Insert')}...`, disabled: locked });
      insert.title = t('Insert a shape, a symbol or an SVG at the cursor of the text.');
      insert.setAttribute('aria-haspopup', 'dialog');
      insert.addEventListener('click', () => this.toggleInsert(insert));
      rows.push(insert);
      const warnings = [];
      if (!/[^ \n\t\r]/.test(s.text)) warnings.push(t('Embossed text cannot contain only white spaces.'));
      if (o.error) warnings.push(o.error);
      if (o.lost) warnings.push(fmt(t('%d drawings of this text are missing here and leave a gap in it.'), o.lost));
      if (locked) warnings.push(fmt(t("Can't load exactly same font (\"%1%\"). Application selected a similar one (\"%2%\"). You have to specify font for enable edit text."), o.unknown, face ? face.family.name : ''));
      for (const text of warnings) rows.push(el('p', { className: 'cut-note', textContent: text }));
      // "Font", the family list, italic and bold (or "Apply" for a font
      // not found).
      const fontButton = el('button', { type: 'button', className: 'text-font-button', textContent: face ? face.family.name : '' });
      fontButton.addEventListener('click', () => this.toggleList(fontButton));
      const faceSelect = el('select', { className: 'text-face', disabled: !face });
      faceSelect.setAttribute('aria-label', t('Font'));
      if (face) {
        for (const each of face.family.faces) faceSelect.append(new Option(each.style, String(each.id)));
        faceSelect.value = String(face.id);
      }
      faceSelect.addEventListener('change', () => this.chooseFace(Number(faceSelect.value)));
      const fontLine = [fontButton, faceSelect];
      if (locked) {
        const apply = el('button', { type: 'button', textContent: t('Apply') });
        apply.addEventListener('click', () => { o.unknown = null; this.changed(true); });
        fontLine.push(apply);
      } else {
        const italic = el('button', { type: 'button', className: 'icon tool text-style', textContent: 'I', disabled: !face });
        const isItalic = face && (face.italic || Math.abs(s.skew || 0) > 1e-9);
        italic.title = isItalic ? t('Unset italic') : t('Set italic');
        italic.setAttribute('aria-pressed', String(Boolean(isItalic)));
        italic.addEventListener('click', () => this.toggleItalic());
        const bold = el('button', { type: 'button', className: 'icon tool text-style text-bold', textContent: 'B', disabled: !face });
        const isBold = face && (face.weight > 450 || Math.abs(s.boldness || 0) > 1e-9);
        bold.title = isBold ? t('Unset bold') : t('Set bold');
        bold.setAttribute('aria-pressed', String(Boolean(isBold)));
        bold.addEventListener('click', () => this.toggleBold());
        fontLine.push(italic, bold);
      }
      rows.push(this.row(t('Font'), fontLine));
      // "Height", "Depth".
      rows.push(this.row(t('Height'), [this.number(s, 'size', 0.1, LIMITS.size, 'mm', locked)]));
      rows.push(this.row(t('Depth'), [this.number(s, 'depth', 0.1, LIMITS.depth, 'mm', locked)]));
      // "Advanced".
      const advanced = el('details', { className: 'text-advanced', open: Boolean(this.advancedOpen) && !locked });
      advanced.addEventListener('toggle', () => { this.advancedOpen = advanced.open; });
      advanced.append(el('summary', { textContent: t('Advanced') }));
      // "Use surface": the text cut from the surface it stands on. Not for
      // an object's only printed part, unless it is on already, so that it
      // can be taken off (`can_use_surface`); turned on, "From surface" is
      // let go of, as the surface takes its place.
      const surface = el('input', { type: 'checkbox', checked: Boolean(s.use_surface), disabled: locked || (!s.use_surface && o.onlyPart) });
      surface.addEventListener('change', () => {
        s.use_surface = surface.checked;
        // A curved text goes letter by letter on the surface unless told
        // not to, and never without it.
        if (s.curve) s.per_glyph = s.use_surface;
        if (s.use_surface) { s.distance = null; o.touched.distance = false; }
        this.changed(true);
      });
      const surfaceLabel = el('label', { className: 'edit-check' }, surface, ` ${t('Use surface')}`);
      // "Per glyph": every letter on the object by itself. Not for an
      // object's only printed part, unless it is on already
      // (`can_use_per_glyph`).
      const noGlyph = o.onlyPart || (s.curve && !s.use_surface);
      const glyph = el('input', { type: 'checkbox', checked: Boolean(s.per_glyph), disabled: locked || (!s.per_glyph && noGlyph) });
      glyph.addEventListener('change', () => { s.per_glyph = glyph.checked; this.changed(true); });
      let glyphTip = s.per_glyph ? t('Set global orientation for whole text.') : t('Set position and orientation per glyph.');
      if (s.curve && s.use_surface) glyphTip = t('Curved text: place and orient every letter on the surface along the arc (the same as Projection: Per letter in the Curve section).');
      else if (s.curve) glyphTip = t('Curved text is placed letter by letter only on the surface. Turn on "Use surface" first.');
      const glyphLabel = el('label', { className: 'edit-check', title: glyphTip }, glyph, ` ${t('Per glyph')}`);
      advanced.append(el('div', { className: 'text-checks' }, surfaceLabel, glyphLabel));
      // "Alignment": three across, three down.
      const align = (key, value, label, path) => {
        const button = el('button', { type: 'button', className: 'icon tool', title: label, disabled: locked });
        button.setAttribute('aria-label', label);
        button.setAttribute('aria-pressed', String(s[key] === value));
        button.append(icon(path));
        button.addEventListener('click', () => { s[key] = value; this.changed(true); });
        return button;
      };
      advanced.append(this.row(t('Alignment'), [
        align('horizontal', 'left', tc('Alignment', 'Left'), 'M2,3h12M2,6.5h7M2,10h12M2,13.5h7'),
        align('horizontal', 'center', tc('Alignment', 'Center'), 'M2,3h12M4.5,6.5h7M2,10h12M4.5,13.5h7'),
        align('horizontal', 'right', tc('Alignment', 'Right'), 'M2,3h12M7,6.5h7M2,10h12M7,13.5h7'),
        align('vertical', 'top', tc('Alignment', 'Top'), 'M2,2h12M8,5v9M5,8l3-3l3,3'),
        align('vertical', 'middle', tc('Alignment', 'Middle'), 'M2,8h12M8,2v4M8,10v4'),
        align('vertical', 'bottom', tc('Alignment', 'Bottom'), 'M2,14h12M8,2v9M5,8l3,3l3-3'),
      ]));
      // The gaps, boldness and skew in the font's units ("points"), within
      // half its ascent each way (`draw_advanced`).
      const half = face ? Math.round(face.ascent / 2) : 500;
      const points = `${t('points')}`;
      const multiline = s.text.includes('\n');
      advanced.append(this.slider(s, 'char_gap', t('Char gap'), [-half, half], 1, points, t('Distance between characters'), locked));
      advanced.append(this.slider(s, 'line_gap', t('Line gap'), [-half, half], 1, points, t('Distance between lines'), locked || !multiline));
      const ascent = face ? face.ascent : 1000;
      advanced.append(this.slider(s, 'boldness', t('Boldness'), [Math.trunc(ascent * LIMITS.boldness[0]), Math.trunc(ascent * LIMITS.boldness[1])], 1, points, t('Tiny / Wide glyphs'), locked));
      advanced.append(this.slider(s, 'skew', t('Skew ratio'), LIMITS.skew, 0.01, '', t('Italic strength ratio'), locked));
      // "From surface": up to twice the depth each way; not for an object
      // of one text, nor with "Use surface".
      const depth = Number(s.depth) || 1;
      const away = s.distance ?? 0;
      advanced.append(this.slider(s, 'distance', t('From surface'), [-2 * depth, 2 * depth], 0.01, 'mm', t('Distance of the center of the text to the model surface.'), locked || o.onlyPart || s.use_surface, away));
      advanced.append(this.slider(s, 'angle', t('Rotation'), LIMITS.angle, 0.01, '°', t('Rotate text Clock-wise.'), locked));
      // "Mirror", the SVG tool's.
      const flip = (axis, label, path) => {
        const button = el('button', { type: 'button', className: 'icon tool', title: label, disabled: locked });
        button.setAttribute('aria-label', label);
        button.append(icon(path));
        button.addEventListener('click', () => this.mirror(axis));
        return button;
      };
      advanced.append(this.row(t('Mirror'), [
        flip('x', t('Mirror vertically'), 'M8,1.5v13M6,4v8h-4.5ZM10,4v8h4.5Z'),
        flip('y', t('Mirror horizontally'), 'M1.5,8h13M4,6h8v-4.5ZM4,10h8v4.5Z'),
      ]));
      // "Collection": the fonts of a file that holds several, each by its
      // number there, as the reference lists them, and its name.
      const collection = this.collection();
      if (collection.length > 1) {
        const pick = el('select', { className: 'text-face wide', disabled: locked, title: t('Select from True Type Collection.') });
        pick.setAttribute('aria-label', t('Collection'));
        for (const each of collection) pick.append(new Option(`${each.number} · ${each.full || each.style}`, String(each.id)));
        pick.value = String(face.id);
        pick.addEventListener('change', () => this.chooseFace(Number(pick.value)));
        advanced.append(this.row(t('Collection'), [pick]));
      }
      // "Keep up" (the lock) and "Set text to face camera".
      const keep = el('input', { type: 'checkbox', checked: this.keepUp !== false, disabled: locked || o.onlyPart });
      keep.addEventListener('change', () => { this.keepUp = keep.checked; });
      const keepLabel = el('label', { className: 'edit-check', title: this.keepUp !== false ? t("Unlock the text's rotation when moving text along the object's surface.") : t("Lock the text's rotation when moving text along the object's surface.") }, keep, ` ${t('Keep up')}`);
      const faceCamera = el('button', { type: 'button', textContent: t('Set text to face camera'), title: t('Orient the text towards the camera.'), disabled: locked });
      faceCamera.addEventListener('click', () => this.faceCamera());
      advanced.append(el('div', { className: 'text-checks' }, keepLabel, faceCamera));
      rows.push(advanced);
      rows.push(this.curve(locked));
      // "Operation": not for an object of one text (`is_the_only_one_part`).
      if (!o.onlyPart || o.kind !== 'part') {
        const kinds = el('div', { className: 'joined segmented text-kinds' });
        kinds.setAttribute('role', 'group');
        kinds.setAttribute('aria-label', t('Operation'));
        for (const [value, label, tip] of [['part', t('Join'), t('Click to change text into object part.')], ['negative', tc('EmbossOperation', 'Cut'), t('Click to change part type into negative volume.')], ['modifier', t('Modifier'), t('Click to change part type into modifier.')]]) {
          const button = el('button', { type: 'button', textContent: label, title: tip, disabled: locked });
          button.setAttribute('aria-pressed', String(o.kind === value));
          button.addEventListener('click', () => { if (o.kind !== value) { o.kind = value; this.changed(true); } });
          kinds.append(button);
        }
        rows.push(el('div', { className: 'cut-row' }, el('span', { className: 'cut-part', textContent: t('Operation') }), el('span', { className: 'cut-line' }, kinds)));
      }
      if (typing) {
        // Everything but the box itself, which keeps its caret.
        const keepNode = input;
        node.replaceChildren(...rows.map((row) => (row === input ? keepNode : row)));
        keepNode.focus();
      } else {
        node.replaceChildren(...rows);
      }
    },

    // "Curve" (`draw_curve`).
    curve(locked) {
      const { el } = this.host;
      const o = this.open;
      const s = o.style;
      const node = el('details', { className: 'text-advanced', open: Boolean(this.curveOpen) && !locked });
      node.addEventListener('toggle', () => { this.curveOpen = node.open; });
      node.append(el('summary', { textContent: t('Curve') }));
      const on = el('input', { type: 'checkbox', checked: Boolean(s.curve), disabled: locked });
      on.addEventListener('change', () => this.setCurve(on.checked));
      node.append(el('label', { className: 'edit-check', title: t('Bend the text along a circular arc. With "Use surface" the letters follow the arc on the surface.') }, on, ` ${t('Curve text')}`));
      this.arcNode = null;
      if (!s.curve) return node;
      const c = s.curve;
      const either = (label, choices) => {
        const group = el('div', { className: 'joined segmented' });
        group.setAttribute('role', 'group');
        group.setAttribute('aria-label', label);
        for (const [name, tip, chosen, choose] of choices) {
          const button = el('button', { type: 'button', textContent: name, title: tip, disabled: locked });
          button.setAttribute('aria-pressed', String(chosen));
          button.addEventListener('click', () => { if (!chosen) { choose(); this.changed(true); } });
          group.append(button);
        }
        return this.row(label, [group]);
      };
      const byAngle = c.by === 'angle';
      node.append(either(t('Define by'), [
        // The other figure starts as what the arc has now.
        [t('Angle'), t('Set the span of the text; the radius follows the text length.'), byAngle, () => {
          c.by = 'angle';
          c.amount = o.arc ? Math.min(Math.max(Math.round(o.arc.span), 1), 359) : CURVE.angle;
        }],
        [t('Radius'), t('Set the radius of the circle; the span follows the text length. Best for text along the edge of a disc.'), !byAngle, () => {
          c.by = 'radius';
          c.amount = (o.arc && Math.round(o.arc.radius * 10) / 10) || CURVE.radius;
        }],
      ]));
      if (byAngle) node.append(this.slider(c, 'amount', t('Arc angle'), [0, 359], 1, '°', t('Span of the longest text line around the circle. 0 is straight text.'), locked));
      else {
        // A disc's radius is a figure to be typed as often as tried.
        const typed = this.number(c, 'amount', 0.1, CURVE.radii, 'mm', locked);
        typed.title = t("Radius of the circle through the text's middle line (the vertical alignment line).");
        node.append(this.row(t('Radius'), [typed]));
      }
      this.arcNode = el('div', { className: 'text-arc' });
      node.append(this.arcNode);
      node.append(either(t('Side'), [
        [t('Arch'), t('Text on the outside of the circle, reading clockwise over the top.'), !c.inside, () => { c.inside = false; }],
        [t('Smile'), t('Text on the inside of the circle, reading along the bottom.'), c.inside, () => { c.inside = true; }],
      ]));
      node.append(either(t('Letters'), [
        [t('Bent'), t('Letters follow the arc and become slightly wedge-shaped.'), !c.rigid, () => { c.rigid = false; }],
        [t('Rigid'), t('Letters keep their shape; each one is only turned to follow the arc.'), c.rigid, () => { c.rigid = true; }],
      ]));
      if (s.use_surface && !o.onlyPart) {
        node.append(either(t('Projection'), [
          [t('Per letter'), t('Every letter is placed on the surface along the arc and projected along the local surface normal. Letters keep their shape all the way round, also past the edge seen from the text.'), Boolean(s.per_glyph), () => { s.per_glyph = true; }],
          [t('Parallel'), t('The arc is laid out in the text plane and the whole text is projected onto the surface in one direction. Letters stretch where the surface gets steep.'), !s.per_glyph, () => { s.per_glyph = false; }],
        ]));
      }
      const centre = el('button', { type: 'button', textContent: t('Centre arc on object'), disabled: locked || o.onlyPart });
      centre.title = o.onlyPart ? t('The text is an object of its own, so there is nothing to centre it on.') : t('Move the text so the centre of its arc lies on the centre of the round face under the text, or of the object.');
      centre.addEventListener('click', () => this.centreArc());
      node.append(centre);
      this.arcNotes();
      return node;
    },

    // What the arc came to, and what held it back.
    arcNotes() {
      const o = this.open;
      if (!this.arcNode || !o || !o.style.curve) return;
      const { el } = this.host;
      const notes = [];
      const say = (text, warn = false) => notes.push(el('p', { className: warn ? 'quiet text-held' : 'quiet', textContent: text }));
      const { arc } = o;
      if (arc) {
        if (o.style.curve.by === 'angle') say(fmt(t('Radius: %1% mm'), round(arc.radius, 1)));
        else say(fmt(t('Span: %1% °'), Math.round(arc.span)));
        if (arc.too_long) say(fmt(t('Text is too long for this radius; the minimum is %1% mm.'), round(arc.radius, 1)), true);
        if (arc.too_tall) say(t('The text is too tall for a tighter curve; the curve was limited.'), true);
        if (arc.surface) {
          // A text no arc there is long enough for has no span on it.
          if (arc.surface.span) say(fmt(t('On the surface: radius %1% mm, span %2% °'), round(arc.surface.radius, 1), Math.round(arc.surface.span)));
          if (arc.surface.limited) say(t('The surface has no arc of that size; the curve was limited.'), true);
        }
      }
      this.arcNode.replaceChildren(...notes);
    },

    // Turned on, the session finds what is round under the text and starts
    // with it; what it chose is read back.
    async setCurve(on) {
      const o = this.open;
      if (!o) return;
      if (!on) {
        // Kept for when it is turned on again.
        this.lastCurve = o.style.curve;
        o.style.curve = null;
        o.arc = null;
        this.changed(true);
        return;
      }
      o.style.curve = this.lastCurve || null;
      this.curveOpen = true;
      await this.flush({ curve_on: true });
      if (this.open === o && !o.error) this.reread();
    },

    // Its own step of the history, as every move is.
    async centreArc() {
      const o = this.open;
      if (!o || o.unknown !== null) return;
      o.merge = false;
      await this.flush({ curve_center: true });
      if (this.open === o && !o.error) this.reread();
    },

    row(label, controls) {
      const { el } = this.host;
      return el('div', { className: 'cut-row' }, el('span', { className: 'cut-part', textContent: label }), el('span', { className: 'cut-line' }, ...controls));
    },

    // A number of the style, in its limits, with its unit.
    number(s, key, step, [lo, hi], unit, disabled) {
      const { el } = this.host;
      const input = el('input', { type: 'number', className: 'text-number', min: lo, max: hi, step, value: round(Number(s[key]), 2), disabled });
      input.addEventListener('change', () => {
        const value = Number(input.value);
        if (!Number.isFinite(value)) { input.value = s[key]; return; }
        s[key] = Math.min(Math.max(value, lo), hi);
        this.changed(true);
      });
      return el('span', { className: 'text-unit' }, input, el('span', { className: 'quiet', textContent: unit }));
    },

    // A slider of the style with its value, made again when let go.
    slider(s, key, label, [lo, hi], step, unit, tip, disabled, shown = s[key]) {
      const { el } = this.host;
      const value = Number(shown) || 0;
      const range = el('input', { type: 'range', min: lo, max: hi, step, value, disabled });
      range.setAttribute('aria-label', label);
      const out = el('span', { className: 'simplify-value', textContent: `${round(value, 2)}${unit ? ` ${unit}` : ''}` });
      range.addEventListener('input', () => { out.textContent = `${round(Number(range.value), 2)}${unit ? ` ${unit}` : ''}`; });
      range.addEventListener('change', () => {
        s[key] = Number(range.value);
        if (this.open) this.open.touched[key] = true;
        this.changed(true);
      });
      const row = this.row(label, [range, out]);
      row.title = tip;
      return row;
    },
  };

  const round = (value, digits) => {
    const power = 10 ** digits;
    const rounded = Math.round((Number(value) || 0) * power) / power;
    return Object.is(rounded, -0) ? 0 : rounded;
  };

  // An outline in a square, as large as it fits; with `most`, one of that
  // many units is as large as that, and a smaller one smaller.
  const sample = (shape, most = 0) => {
    const [x, y, w, h] = shape.box;
    const side = Math.max(w, h, most);
    const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    node.setAttribute('viewBox', `${x + (w - side) / 2} ${y + (h - side) / 2} ${side} ${side}`);
    node.setAttribute('aria-hidden', 'true');
    node.setAttribute('class', 'text-shape');
    const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    path.setAttribute('d', shape.d);
    path.setAttribute('fill-rule', 'evenodd');
    node.append(path);
    return node;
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

  GL.texter = texter;
})(window.EdgeGL);
