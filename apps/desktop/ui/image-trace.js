'use strict';

// "Trace to shapes" (ImageTraceDialog.cpp): a picture traced into its
// colours, each a part of its own that is raised as a drawing is, and "Edit
// trace..." with the settings and the picture the project keeps. "Image..."
// beside "SVG" in the menus opens it, and a picture dropped on the plates
// after the question what is to become of it (`ask_image_drop_action`).
// The outlines go into a DXF file for CAD and laser software as well.
//
// The session reads the picture and traces it (src/api/image_trace.rs), one
// picture open at a time with "Image to object" (image-object.js), whose
// fields and way to match filaments these are too.

/* global t, fmt, el, remembered, confirmBox, attempt, ImageFills */

(() => {
  const KEPT = 'image-trace';
  const NS = 'http://www.w3.org/2000/svg';
  const mm = (value) => value.toFixed(1);

  // The levels one over the other in the picture's place, in the colours of
  // the filaments or of the picture.
  function shapes(seen, filaments, own) {
    const svg = document.createElementNS(NS, 'svg');
    const [x, y, w, h] = seen.box;
    const room = Math.max(w, h) * 0.03;
    svg.setAttribute('viewBox', [x - room, y - room, w + 2 * room, h + 2 * room].map((v) => v.toFixed(2)).join(' '));
    for (const one of seen.layers) {
      const path = document.createElementNS(NS, 'path');
      path.setAttribute('d', one.d);
      path.setAttribute('fill-rule', 'evenodd');
      path.setAttribute('class', 'it-level');
      path.style.fill = ((!own && filaments[one.filament - 1]) || one.colour).slice(0, 7);
      svg.append(path);
    }
    return svg;
  }

  const tool = {
    init(host, editor) {
      this.host = host;
      this.editor = editor;
    },

    call(name, args) {
      return this.host.call(name, { project: this.host.project().id, ...args });
    },

    last() {
      try { return JSON.parse(remembered.get(KEPT) || 'null') || {}; } catch { return {}; }
    },

    // Asks for a picture where none is given, and shows it.
    async add(kind, copy, at, source = null) {
      const where = window.EdgeGL.svger.placeOf(copy, at);
      await attempt(async () => {
        const from = source || await window.ImageObject.choose();
        if (!from || !window.ImageObject.ready()) return;
        const answer = await this.call('image_trace_open', { ...from, settings: this.last() });
        await this.show(answer, { kind, copy, where });
      });
    },

    // "Edit trace...": with the file again where the project does not keep
    // the picture.
    async edit(object, part, copy) {
      await attempt(async () => {
        const edit = { object, part };
        let answer = await this.call('image_trace_open', edit);
        if (answer.missing) {
          const yes = await confirmBox(t('Edit trace'), `${t('The image of this trace is not stored in the project.')}\n${t('Choose the image file again to change the trace?')}`, t('Yes'), t('No'));
          const from = yes && await window.ImageObject.choose();
          if (!from) return;
          answer = await this.call('image_trace_open', { ...from, ...edit });
        }
        await this.show(answer, { kind: answer.kind, copy, edit });
      });
    },

    // ---- a picture dropped on the plates ----

    // `source` is the picture's place, or the file where a page is given no
    // places; `at` where on the page.
    async dropped(source, x, y) {
      if (document.querySelector('dialog[open]')) return;
      const { svger } = window.EdgeGL;
      const { copy, at, part } = svger.under(x, y);
      const file = source instanceof File ? source : null;
      const name = file ? file.name : source.path.split(/[\\/]/).pop();
      const target = this.fillable(copy, part);
      const answer = await this.ask(name, Boolean(target));
      if (!answer) return;
      await attempt(async () => {
        const from = file ? await window.ImageObject.read(file) : source;
        if (answer === 'trace') await this.add('part', copy, at, from);
        else if (answer === 'object') await window.ImageObject.add(null, from);
        else await ImageFills.open(this.host.project().id, target.object, target.part, { file: from, name });
      });
    },

    // The part a colour fill goes on: of the object under the pointer the
    // one there, else the first; without one, of the object selected.
    fillable(copy, part) {
      const data = this.editor.data();
      if (!data) return null;
      const chosen = this.editor.chosen();
      const one = copy || (chosen && chosen.copies.length === 1 ? chosen.copies[0] : null);
      const object = one && data.objects[one.object];
      if (!object || !this.editor.filamentCount()) return null;
      const printed = (object.part_list || []).filter((held) => held.kind === 'part');
      const own = printed.find((held) => held.id === part) || printed[0];
      return own ? { object: object.id, part: own.id } : null;
    },

    async ask(name, fills) {
      const choice = (value, label, text, disabled = false) => el('button', { type: 'submit', value, className: 'svg-choice', disabled },
        el('strong', { textContent: label }), el('span', { textContent: text }));
      const dialog = el('dialog', { className: 'svg-ask' }, el('form', { method: 'dialog' },
        el('h2', { textContent: t('Image dropped') }),
        el('p', { textContent: fmt(t('What should be done with "%1%"?'), name) }),
        choice('trace', `${t('Trace to shapes')}...`, t('Trace the image into shapes (one part per colour) which are embossed like an SVG.')),
        choice('object', `${t('Make an object')}...`, t('Make a printable object from the outline of the image: a cookie cutter, a box with a lid or a clicker.')),
        choice('fill', `${t('Colour fill (Image Fill)')}...`, fills ? t('Paint the image onto the object with the loaded filaments.') : t('Drop the image onto an object (or select one) to paint it with the image.'), !fills),
        el('div', { className: 'row end' }, el('button', { type: 'submit', value: 'cancel', textContent: t('Cancel') }))));
      const answer = await window.ImageObject.opened(dialog);
      return answer && answer !== 'cancel' ? answer : null;
    },

    // ---- the dialog ----

    async show(first, { kind, copy, where = {}, edit = null }) {
      let picture = first;
      const settings = first.settings;
      const limits = new Map(first.limits.map(([key, least, most]) => [key, [least, most]]));
      const negative = kind === 'negative';
      let chosen = first.chosen || [];     // the filaments given to colours
      let seen = null;                     // the last answer of `image_trace_preview`
      let filaments = [];
      let asked = 0;
      let waiting = 0;
      let working = false;
      let follows = true;
      let ownColours = Boolean(this.last().own_colours);

      // ---- the fields ----

      const { number, tick, choice, row, withUnit, threshold, showThreshold } = window.ImageObject.fieldsOf(settings, limits, () => changed());
      const numbered = (key, label, unit, step, title = '') => row(label, withUnit(unit, number(key, step, title, label)), title);
      const counts = Array.from({ length: 8 }, (_, at) => String(at + 1));
      const many = t('Number of colours (parts). Every colour of the image becomes its own part, which can be printed with its own filament.\n1 = one shape from the transparency or the brightness of the image.');
      const sides = first.resolutions;
      const side = t('The image is downscaled so its longer side has at most this many pixels before tracing.');
      const height = el('span', { className: 'quiet it-height' });
      const deep = t('Height of the shapes above the surface (depth for negative volume).');
      const fields = {
        shape_from: row(t('Shape from'), choice('shape_from', [t('Automatic'), t('Transparency'), t('Brightness')], t('Automatic uses the transparency of an image with transparent background, otherwise the brightness.'), t('Shape from'), ['auto', 'alpha', 'brightness'])),
        threshold: row(t('Threshold'), threshold()),
        invert: tick('invert', t('Invert (trace the light part)'), ''),
        on_top: tick('invert', t('Darkest colour on top'), ''),
        ground: tick('remove_background', t('Leave out the background'), t('The colour which covers most of the image border is not traced (e.g. white paper behind a logo).')),
        step: numbered('depth_step', t('Step'), 'mm', 0.1),
      };
      const steps = el('input', { type: 'checkbox', checked: settings.layout === 'stacked' });
      steps.addEventListener('change', () => { settings.layout = steps.checked ? 'stacked' : 'flat'; changed(); });
      const stepped = el('label', { className: 'tick', title: t('Colours are stacked like steps instead of side by side: every level covers the levels above it and is higher by the step. The lightest colour is on the top.') }, steps, el('span', { textContent: t('Stepped relief') }));
      const surface = el('input', { type: 'checkbox', checked: true });
      surface.addEventListener('change', () => { follows = surface.checked; });
      const onto = el('label', { className: 'tick', title: t('Wrap the shapes onto the curved surface of the object instead of a flat plate.') }, surface, el('span', { textContent: t('Project onto surface') }));
      onto.hidden = !copy || Boolean(edit);
      const keeping = tick('keep_source', t('Keep the image in the project'), t('Store a reduced copy of the image (at most 1024 px) inside of the project, so the trace can be changed later by "Edit trace". Untick it to store only the traced shapes. The file path is never stored.'));

      const colours = el('div', { className: 'io-colours' });
      const matches = [
        ['add', t('Add new filaments'), t('Add a filament of every traced colour; a filament of a very close colour is used instead of a new one.')],
        ['replace', t('Replace filament colours'), t('Give filaments 1, 2, ... the traced colours, adding filaments when there are fewer.')],
        ['nearest', t('Nearest existing filaments'), t('Use the filament of the nearest colour, nothing changes.')],
      ].map(([how, label, title]) => {
        const button = el('button', { type: 'button', textContent: label, title });
        button.addEventListener('click', async () => {
          // One at a time: each adds to the project's filaments.
          for (const one of matches) one.disabled = true;
          try { await matching(how); } catch (error) { problem(error.message); } finally { showColours(); }
        });
        return button;
      });
      const match = el('div', { className: 'io-match', role: 'group', title: t('Add filaments of the traced colours, give the project filaments these colours, or use the nearest filaments.') }, el('span', { textContent: t('Match filaments') }), ...matches);
      match.setAttribute('aria-label', t('Match filaments'));

      const name = el('span', { className: 'io-name' });
      const change = el('button', { type: 'button', textContent: `${t('Change image')}...` });
      const group = (title, ...of) => el('section', {}, el('h3', { textContent: title }), ...of);
      const settingRows = el('div', { className: 'io-fields' },
        el('div', { className: 'io-image' }, name, change),
        row(t('Colours'), choice('colors', counts, many, t('Colours'), counts.map(Number)), many),
        fields.shape_from, fields.threshold, fields.invert, fields.ground,
        numbered('blur', t('Smoothing'), 'px', 0.25, t('Blur the image before tracing [in pixels of the resolution below]. Smooths jagged and noisy edges, removes thin details.')),
        numbered('despeckle', t('Remove specks'), 'mm²', 0.05, t('Islands and holes smaller than this area are removed.')),
        numbered('detail', t('Simplify'), 'px', 0.1, t('Allowed deviation of the outline [in pixels]. Bigger value = fewer points, smaller file.')),
        row(t('Resolution'), choice('max_side', sides.map((one) => `${one} px`), side, t('Resolution'), sides), side),
        group(t('Size'),
          numbered('width', t('Width'), 'mm', 1), height,
          numbered('depth', t('Depth'), 'mm', 0.1, deep),
          stepped, fields.step, fields.on_top, onto),
        group(t('Filaments'), colours, match),
        keeping);

      // ---- what is shown ----

      const source = el('img', { alt: t('Image') });
      const above = el('div', { className: 'io-above' });
      const well = el('div', { className: 'io-well' }, above);
      const views = el('div', { className: 'segmented io-views', role: 'group', title: t('Paint the shapes in the colours of their filaments, or in the colours traced from the image.') });
      views.setAttribute('aria-label', t('Show'));
      const viewed = [[false, t('Filament colours')], [true, t('Image colours')]].map(([is, label]) => {
        const button = el('button', { type: 'button', textContent: label });
        button.addEventListener('click', () => { ownColours = is; showShapes(); });
        views.append(button);
        return [is, button];
      });
      // A cut has no filament to be shown in.
      views.hidden = negative;
      const info = el('p', { className: 'io-info' });
      const warning = el('p', { className: 'io-warning', role: 'status' });
      const save = el('button', { type: 'button', textContent: `${t('Export DXF')}...`, title: t('Save the outlines of the colours as a DXF file in millimetres, one layer per colour, for CAD and laser software.') });
      const ok = el('button', { type: 'button', className: 'primary', textContent: edit ? t('Apply') : t('Add') });

      const args = (more = {}) => ({ picture: picture.picture, settings, chosen, ...more });
      const problem = (text) => {
        warning.textContent = text;
        warning.hidden = !text;
      };
      const showPicture = () => {
        name.textContent = `${picture.name || t('Image')} (${picture.size[0]} × ${picture.size[1]} px)`;
        name.title = name.textContent;
        source.src = picture.shown;
      };
      const drawn = () => Boolean(seen && !seen.error);
      const showShapes = () => {
        for (const [is, button] of viewed) button.ariaPressed = String(is === ownColours);
        well.classList.toggle('empty', !drawn());
        if (drawn()) above.replaceChildren(shapes(seen, filaments, ownColours || negative)); else above.replaceChildren();
      };

      // Gives a colour a filament, in the place of what it had.
      const give = (colour, filament) => {
        chosen = chosen.filter((one) => one.colour !== colour);
        if (filament) chosen.push({ colour, filament });
      };
      const showColours = () => {
        const found = drawn() ? seen.layers : [];
        colours.replaceChildren(...found.map((one, at) => {
          const label = fmt(t('Colour %d'), at + 1);
          const swatch = el('span', { className: 'swatch', ariaHidden: 'true', title: one.colour });
          swatch.style.background = one.colour;
          let control;
          if (negative) {
            control = el('span', { className: 'quiet', textContent: one.colour });
          } else {
            const list = window.SvgAsk.filamentList(filaments, one.filament, label, t('Filament of this colour. By default the loaded filament with the nearest colour.'));
            list.select.addEventListener('change', () => { give(one.colour, Number(list.select.value)); changed(); });
            control = list.node;
          }
          const line = row(label, control);
          line.firstChild.prepend(swatch);
          return line;
        }));
        match.hidden = negative || !found.length;
        for (const one of matches) one.disabled = false;
      };

      // Which settings there are for what is made.
      const showFields = () => {
        const one = settings.colors === 1;
        const steppedNow = !one && settings.layout === 'stacked';
        fields.shape_from.hidden = !one;
        const bright = one && (settings.shape_from === 'brightness' || (settings.shape_from === 'auto' && !picture.alpha));
        fields.threshold.hidden = !bright;
        fields.invert.hidden = !one;
        fields.ground.hidden = one;
        // What is clear is left out already.
        fields.ground.querySelector('input').disabled = picture.alpha;
        stepped.hidden = one;
        fields.step.hidden = !steppedNow;
        fields.on_top.hidden = !steppedNow;
      };
      const settle = () => {
        ok.disabled = working || !drawn();
        save.disabled = ok.disabled;
      };

      const preview = async () => {
        asked += 1;
        const mine = asked;
        try {
          const answer = await this.call('image_trace_preview', args());
          if (mine !== asked) return;
          seen = answer;
          filaments = answer.filaments;
          if (answer.error) {
            info.textContent = '';
            height.textContent = '';
            problem(answer.error);
          } else {
            height.textContent = fmt(t('Height %.1f mm'), mm(answer.height));
            info.textContent = [
              fmt(t('Size: %.1f x %.1f mm'), mm(answer.width), mm(answer.height)),
              fmt(t('1 pixel = %.3f mm'), answer.point.toFixed(3)),
              ...(settings.colors > 1 ? [fmt(t('Colours found: %d'), answer.found)] : []),
              fmt(t('Preview: %d outlines, %d points'), answer.outlines, answer.points),
            ].join('\n');
            problem(answer.warnings.join('\n'));
            if (settings.auto_threshold && answer.threshold !== null) settings.threshold = answer.threshold;
            showThreshold();
          }
          showShapes();
          showColours();
        } catch (error) {
          if (mine === asked) problem(error.message);
        } finally {
          if (mine === asked) settle();
        }
      };
      function changed() {
        showFields();
        clearTimeout(waiting);
        // What is shown is not what is set until the answer is here.
        asked += 1;
        waiting = setTimeout(preview, 150);
      }

      change.addEventListener('click', async () => {
        try {
          const from = await window.ImageObject.choose();
          if (!from) return;
          picture = await this.call('image_trace_open', { ...from, settings });
          // The filaments that were chosen are for the colours that were.
          chosen = [];
          showPicture();
          changed();
        } catch (error) {
          problem(error.message);
        }
      });

      const matching = async (how) => {
        const found = seen.layers.map((one) => one.colour);
        const matched = await window.ImageObject.matchFilaments(found, how, (plan) => [
          fmt(t('Change the colour of filaments %1% to %2% to the traced colours?'), plan.recolour[0][0], plan.recolour[plan.recolour.length - 1][0]),
          t('Other objects printed with these filaments change their colour too.'),
          ...(plan.add.length ? [fmt(t('%1% filaments are added.'), plan.add.length)] : []),
        ]);
        if (!matched) return;
        matched.filaments.forEach((filament, at) => give(found[at], filament));
        clearTimeout(waiting);
        await preview();
        if (matched.said) problem([warning.textContent, matched.said].filter(Boolean).join('\n'));
      };

      // ---- "Add", "Apply", "Export DXF..." ----

      const dialog = el('dialog', { className: 'image-object image-trace' },
        el('h2', { textContent: edit ? t('Edit image trace') : t('Import image') }),
        el('div', { className: 'io-body' }, settingRows,
          el('div', { className: 'io-shown' }, el('div', { className: 'io-source' }, source), views, well, info, warning)),
        el('div', { className: 'dialog-foot' }, save,
          el('div', { className: 'grow' }), ok,
          el('button', { type: 'button', textContent: t('Cancel'), onclick: () => dialog.close() })));
      // One thing at a time, the settings left alone while it is made.
      const doing = async (work) => {
        if (working) return;
        working = true;
        settle();
        dialog.classList.add('working');
        this.editor.busy = true;
        try {
          await work();
        } catch (error) {
          problem(error.message);
        } finally {
          this.editor.busy = false;
          this.editor.refresh();
          working = false;
          dialog.classList.remove('working');
          settle();
        }
      };
      let answer = null;
      ok.addEventListener('click', () => doing(async () => {
        answer = await this.call('image_trace_make', args(edit ? { edit } : { kind, use_surface: follows, ...where }));
        if (!edit) remembered.set(KEPT, JSON.stringify({ ...answer.settings, own_colours: ownColours }));
        this.editor.take(answer);
        dialog.close();
      }));
      save.addEventListener('click', () => doing(async () => {
        const path = await this.host.pick('dxf_save', `${picture.name || 'image'}.dxf`);
        if (path) await this.call('image_trace_dxf', args({ path }));
      }));

      showPicture();
      showFields();
      showShapes();
      showColours();
      problem('');
      settle();
      const closed = window.ImageObject.opened(dialog);
      preview();
      await closed;
      clearTimeout(waiting);
      asked += 1;
      if (answer) await window.EdgeGL.svger.show(answer, copy);
    },

    // "Export outline as DXF...", of a part made of a text or a drawing.
    async outline(object, part, copy) {
      await attempt(async () => {
        const of = { object, part, copy };
        const { suggested } = await this.call('outline_dxf', of);
        const path = await this.host.pick('dxf_save', suggested);
        if (path) await this.call('outline_dxf', { ...of, path });
      });
    },

    // Its row in a part's menu.
    outlineItem(object, part, copy) {
      return [`${t('Export outline as DXF')}...`, () => this.outline(object, part, copy), { title: t('Save the 2D shape of this SVG or text part as a DXF file in millimetres') }];
    },
  };

  window.ImageTrace = tool;
})();
