'use strict';

// "Image to object..." (ImageToObjectDialog.cpp): a cookie cutter, a box
// with a lid or a clicker made from the outline of a picture, the object
// from above and in 3D as it will be, and "Edit image object..." with the
// settings and the picture the project keeps. The session reads the picture
// and makes the shapes (src/api/image_objects.rs); nothing of the file but
// a small copy of its points goes into the project.

/* global t, fmt, el, listbox, remembered, confirmBox, sendBytes */

(() => {
  const KEPT = 'image-to-object';
  // Not read here only to be told that it is too large (`MAX_BYTES`).
  const MOST = 64 * 1024 * 1024;
  const PICTURE = /\.(png|jpe?g)$/i;
  const MOST_COLOURS = 8;
  // Which control a setting has: its key (with its part of the settings in
  // front), its name, what follows the name, the step, and what it is for.
  const N = (key, label, unit, step, title = '') => ({ key, label, unit, step, title });
  const B = (key, label, title = '') => ({ key, label, title, tick: true });
  const C = (key, label, names, title) => ({ key, label, names, title });
  const automatic = () => t('Automatic');

  const shapeFields = () => [
    C('shape_from', t('Shape from'), [automatic(), t('Transparency'), t('Brightness')], t('Automatic uses the transparency of an image with transparent background, otherwise the brightness.')),
    { key: 'threshold', label: t('Threshold'), slider: true },
    B('invert', t('Invert (use the light part)')),
    N('blur', t('Smoothing'), 'px', 0.25, t('Blur the image before the outline is traced. Smooths jagged and noisy edges.')),
    N('size', t('Size'), 'mm', 5, t('Longest side of the shape: the size of the cookie, or of the box or the clicker without the overhang of the lid or the cap.')),
    N('close_gaps', t('Close gaps'), 'mm', 0.1, t('Gaps narrower than this are closed and parts closer than this are joined. 0 = off.')),
    N('min_feature', t('Remove thin parts'), 'mm', 0.1, t('Parts of the shape narrower than this are removed: dough does not come out of thin slots, and a thin arm of a box has no room inside. Removed parts are red in the preview. 0 = off.')),
    B('fill_holes', t('Fill holes'), t('Use only the outer outline. Untick to keep the holes of the shape: a blade around every hole of a cutter, a pillar in a box.')),
    B('largest_only', t('Largest part only'), t('An image with separate parts: use only the largest one. Untick to keep all of them.')),
  ];
  const ofKind = () => [
    [
      B('mirror', t('Mirror'), t('A cookie cutter is turned over when it is used. Mirrored, the cookie looks like the image.')),
      N('cutter.blade_height', t('Height'), 'mm', 0.5, t('Height of the whole cutter, from the bed to the cutting edge.')),
      N('cutter.blade_thickness', t('Blade thickness'), 'mm', 0.1, t('Thickness of the blade. Two lines of the nozzle (0.8 mm for a 0.4 mm nozzle) print well.')),
      N('cutter.handle_width', t('Handle width'), 'mm', 0.5, t('Width of the flange around the blade, which is pressed by hand. It lies on the bed.')),
      N('cutter.handle_height', t('Handle height'), 'mm', 0.5),
      B('cutter.sharp_edge', t('Sharp cutting edge'), t('The last 2 mm of the blade get thinner, down to one line of the nozzle (0.4 mm).')),
      C('cutter.braces', t('Braces'), [automatic(), t('Always'), t('Never')], t('Bars across the opening, at the handle, keep a large cutter in shape. Automatic adds them to cutters over 90 mm.')),
    ],
    [
      N('box.height', t('Height'), 'mm', 1, t('Outer height of the base, without the lid.')),
      N('box.wall', t('Wall'), 'mm', 0.2, t('Thickness of the wall. Four lines of the nozzle (1.6 mm for a 0.4 mm nozzle) make a stiff box.')),
      N('box.lid_overhang', t('Lid overhang'), 'mm', 0.5, t('The lid is larger than the base by this distance on every side. 0 = flush with the base.')),
      N('box.clearance', t('Lid fit gap'), 'mm', 0.05, t('Gap between the lip of the lid and the wall, on every side. Raise it when the lid is too tight, lower it when it is loose.')),
    ],
    [
      N('clicker.body_height', t('Body height'), 'mm', 0.5, t('Height of the body. The switch needs 8.5 mm above the floor, so about 10 mm is the minimum.')),
      N('clicker.socket_fit', t('Switch fit'), 'mm', 0.05, t('Added to every side of the 14 mm opening of the switch. Raise it when the switch does not go in, lower it when it is loose. The fit test piece has 0, 0.1 and 0.2 mm.')),
      N('clicker.stem_fit', t('Cap fit'), 'mm', 0.05, t('Added to every side of the cross in the cap, which is pushed onto the stem of the switch. The fit test piece has 0, 0.05 and 0.1 mm.')),
      { key: 'clicker.switch_x', also: 'clicker.switch_y', label: t('Move switch X, Y'), unit: 'mm', step: 1, title: t('The switch is placed in the widest part of the shape. Move it from there to the right (X) and up (Y).') },
      N('clicker.cap_overhang', t('Cap overhang'), 'mm', 0.5, t('The cap is larger than the body by this distance on every side. 0 = flush with the body.')),
      { key: 'clicker.keyring_angle', on: 'clicker.keyring', label: t('Key ring tab'), unit: '°', step: 15, title: t('A tab with a 5 mm hole for a key ring at the bottom of the body. The angle is its direction from the middle of the shape: 0 = right, 90 = up.') },
    ],
  ];
  const kinds = () => [t('Cookie cutter'), t('Box with lid'), t('Clicker')];

  const held = (settings, key) => key.split('.').reduce((of, one) => of[one], settings);
  function put(settings, key, value) {
    const [first, second] = key.split('.');
    if (second) settings[first][second] = value; else settings[first] = value;
  }
  const mm = (value) => value.toFixed(1);

  // ---- from above ----

  const NS = 'http://www.w3.org/2000/svg';
  function fromAbove(layers) {
    const drawn = layers.filter((one) => one.d);
    const low = [0, 1].map((k) => Math.min(...drawn.map((one) => one.box[k])));
    const high = [0, 1].map((k) => Math.max(...drawn.map((one) => one.box[k] + one.box[k + 2])));
    const room = Math.max(high[0] - low[0], high[1] - low[1]) * 0.03;
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', [low[0] - room, low[1] - room, high[0] - low[0] + 2 * room, high[1] - low[1] + 2 * room].map((v) => v.toFixed(2)).join(' '));
    for (const one of drawn) {
      const path = document.createElementNS(NS, 'path');
      path.setAttribute('d', one.d);
      path.setAttribute('fill-rule', 'evenodd');
      path.setAttribute('class', `io-is-${one.role}`);
      if (one.colour) path.style.fill = one.colour;
      svg.append(path);
    }
    return svg;
  }

  // ---- in 3D ----

  // A picture of the meshes that can be turned; one for as long as the
  // dialog is open.
  function turntable(canvas) {
    const gl = canvas.getContext('webgl2', { antialias: true, alpha: true });
    if (!gl) return null;
    const shader = (kind, text) => {
      const made = gl.createShader(kind);
      gl.shaderSource(made, text);
      gl.compileShader(made);
      return made;
    };
    const program = gl.createProgram();
    gl.attachShader(program, shader(gl.VERTEX_SHADER, `#version 300 es
      layout(location=0) in vec3 at; layout(location=1) in vec3 facing; layout(location=2) in vec3 colour;
      uniform mat3 turn; uniform vec3 middle; uniform vec3 scale; out vec3 lit;
      void main() {
        vec3 p = turn * (at - middle); vec3 n = turn * facing;
        gl_Position = vec4(p.x * scale.x, p.y * scale.y, -p.z * scale.z, 1.0);
        lit = colour * (0.42 + 0.5 * max(dot(n, normalize(vec3(-0.35, 0.6, 0.75))), 0.0) + 0.14 * max(n.z, 0.0));
      }`));
    gl.attachShader(program, shader(gl.FRAGMENT_SHADER, `#version 300 es
      precision mediump float; in vec3 lit; out vec4 colour; void main() { colour = vec4(lit, 1.0); }`));
    gl.linkProgram(program);
    const buffer = gl.createBuffer();
    const array = gl.createVertexArray();
    gl.bindVertexArray(array);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    for (const place of [0, 1, 2]) {
      gl.enableVertexAttribArray(place);
      gl.vertexAttribPointer(place, 3, gl.FLOAT, false, 36, place * 12);
    }
    const where = (name) => gl.getUniformLocation(program, name);
    const places = { turn: where('turn'), middle: where('middle'), scale: where('scale') };
    let count = 0;
    let middle = [0, 0, 0];
    let reach = 1;
    const view = { yaw: -30, pitch: 35 };

    // As `image_object_meshes` writes them.
    function take(bytes) {
      const from = new DataView(bytes);
      let at = 4;
      const parts = [];
      count = 0;
      for (let part = 0; part < from.getUint32(0, true); part += 1) {
        const colour = [0, 4, 8].map((k) => from.getFloat32(at + k, true));
        const triangles = from.getUint32(at + 12, true);
        parts.push([colour, triangles, at + 16]);
        at += 16 + triangles * 36;
        count += triangles * 3;
      }
      const data = new Float32Array(count * 9);
      const low = [Infinity, Infinity, Infinity];
      const high = [-Infinity, -Infinity, -Infinity];
      let to = 0;
      for (const [colour, triangles, start] of parts) {
        for (let one = 0; one < triangles; one += 1) {
          const p = [0, 1, 2].map((c) => [0, 1, 2].map((k) => from.getFloat32(start + one * 36 + c * 12 + k * 4, true)));
          const u = [0, 1, 2].map((k) => p[1][k] - p[0][k]);
          const v = [0, 1, 2].map((k) => p[2][k] - p[0][k]);
          const n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
          const length = Math.hypot(...n) || 1;
          for (const corner of p) {
            for (let k = 0; k < 3; k += 1) {
              data[to + k] = corner[k];
              data[to + 3 + k] = n[k] / length;
              data[to + 6 + k] = colour[k];
              low[k] = Math.min(low[k], corner[k]);
              high[k] = Math.max(high[k], corner[k]);
            }
            to += 9;
          }
        }
      }
      if (count) {
        middle = low.map((value, k) => (value + high[k]) / 2);
        // However it is turned, all of it is in the picture.
        reach = Math.hypot(...low.map((value, k) => high[k] - value)) / 2 || 1;
      }
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      draw();
    }

    function draw() {
      const density = window.devicePixelRatio || 1;
      const [w, h] = [canvas.clientWidth, canvas.clientHeight].map((side) => Math.max(1, Math.round(side * density)));
      if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
      gl.viewport(0, 0, w, h);
      gl.clearColor(0, 0, 0, 0);
      gl.enable(gl.DEPTH_TEST);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      if (!count) return;
      const [yaw, pitch] = [view.yaw, view.pitch].map((angle) => (angle * Math.PI) / 180);
      const [sy, cy, sp, cp] = [Math.sin(yaw), Math.cos(yaw), Math.sin(pitch), Math.cos(pitch)];
      gl.useProgram(program);
      // Column by column: to the right, up and out of the screen.
      gl.uniformMatrix3fv(places.turn, false, [cy, sy * sp, -sy * cp, -sy, cy * sp, -cy * cp, 0, cp, sp]);
      gl.uniform3fv(places.middle, middle);
      const side = Math.min(w, h) / reach;
      gl.uniform3f(places.scale, side / w, side / h, 1 / (reach * 1.05));
      gl.bindVertexArray(array);
      gl.drawArrays(gl.TRIANGLES, 0, count);
    }

    const done = () => {
      const lost = gl.getExtension('WEBGL_lose_context');
      if (lost) lost.loseContext();
    };
    return { take, draw, view, done };
  }

  // ---- the fields of a dialog ----

  // The controls that hold `settings`, each number within its `limits`;
  // `changed` is called after each change. Used by "Trace to shapes"
  // (image-trace.js) too.
  function fieldsOf(settings, limits, changed) {
    const controls = [];     // what shows a setting as it is now
    const number = (key, step, title, label) => {
      const [least, most] = limits.get(key);
      const field = el('input', { type: 'number', min: least, max: most, step: 'any', title });
      field.setAttribute('aria-label', label);
      const show = () => { field.value = String(Math.round(held(settings, key) * 1000) / 1000); };
      // The arrows go in the steps of the setting; any number between can
      // be typed.
      const set = (value) => {
        if (!Number.isFinite(value)) return;
        put(settings, key, Math.min(most, Math.max(least, value)));
        changed();
      };
      field.addEventListener('keydown', (event) => {
        if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
        event.preventDefault();
        const by = event.key === 'ArrowUp' ? step : -step;
        set(Math.round((held(settings, key) + by) * 1000) / 1000);
        show();
      });
      field.addEventListener('input', () => { if (field.checkValidity()) set(field.valueAsNumber); });
      field.addEventListener('change', () => { set(field.valueAsNumber); show(); });
      controls.push(show);
      show();
      return field;
    };
    const tick = (key, label, title) => {
      const box = el('input', { type: 'checkbox' });
      const show = () => { box.checked = held(settings, key); };
      box.addEventListener('change', () => { put(settings, key, box.checked); changed(); });
      controls.push(show);
      show();
      return el('label', { className: 'tick', title }, box, el('span', { textContent: label }));
    };
    const choice = (key, names, title, label, values = names.map((_, at) => at)) => {
      const select = el('select', { title });
      select.setAttribute('aria-label', label);
      names.forEach((name, at) => select.append(new Option(name, String(values[at]))));
      const show = () => { select.value = String(held(settings, key)); };
      show();
      select.addEventListener('change', () => { put(settings, key, values[select.selectedIndex]); changed(); });
      const list = listbox(select);
      list.title = title;
      return list;
    };
    const row = (label, control, title = '') => el('div', { className: 'io-field', title }, el('span', { textContent: label }), control);
    const withUnit = (unit, ...of) => el('span', { className: 'unit' }, ...of, el('span', { textContent: unit }));

    const slider = el('input', { type: 'range', min: 0, max: 255, step: 1, title: t('Pixels with brightness up to this value become the shape.') });
    slider.setAttribute('aria-label', t('Threshold'));
    const level = el('output');
    slider.addEventListener('input', () => {
      settings.threshold = slider.valueAsNumber;
      settings.auto_threshold = false;
      for (const show of controls) show();
      level.textContent = slider.value;
      changed();
    });
    const threshold = () => {
      const auto = tick('auto_threshold', t('Auto'), t('Find the threshold which separates the dark and the light part best (Otsu).'));
      return el('span', { className: 'io-threshold' }, slider, level, auto);
    };
    const showThreshold = () => {
      slider.value = String(settings.threshold);
      level.textContent = String(settings.threshold);
    };
    return { number, tick, choice, row, withUnit, threshold, showThreshold };
  }

  // ---- the dialog ----

  const tool = {
    init(host, editor) {
      this.host = host;
      this.editor = editor;
    },

    call(name, args) {
      return this.host.call(name, { project: this.host.project().id, ...args });
    },

    ready() {
      return this.editor.editing() && !this.editor.busy;
    },

    isPicture: (name) => PICTURE.test(name),

    async choose() {
      const path = await this.host.pick('image', remembered.get('image') || '');
      if (path) remembered.set('image', path);
      return path ? { path } : null;
    },

    // What a dropped file is sent as by a page that is given no paths.
    async read(file) {
      if (file.size > MOST) throw new Error(t('The image file is too large.'));
      const data = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.onerror = () => reject(new Error(t('The image file could not be read.')));
        reader.readAsDataURL(file);
      });
      return { data, name: file.name };
    },

    last() {
      try { return JSON.parse(remembered.get(KEPT) || 'null'); } catch { return null; }
    },

    keep(settings, solid) {
      // Which filaments it had is of that project.
      const { body_filament: _, level_filaments: __, ...rest } = settings;
      remembered.set(KEPT, JSON.stringify({ ...rest, view_3d: solid }));
    },

    // "Image to object...", on a plate where one was clicked.
    async add(plate = null, source = null) {
      try {
        const from = source || await this.choose();
        if (!from || !this.ready()) return;
        const answer = await this.call('image_object_open', { ...from, settings: this.last() || {} });
        await this.show(answer, { plate });
      } catch (error) {
        this.host.say(error.message, true);
      }
    },

    // "Edit image object...": with another picture where the project does
    // not keep this one.
    async edit(object) {
      try {
        let answer = await this.call('image_object_open', { object });
        if (answer.missing) {
          const yes = await confirmBox(t('Edit image object'), `${t('The image of this object is not stored in the project.')}\n${t('Choose the image file again to change the object?')}`, t('Yes'), t('No'));
          const from = yes && await this.choose();
          if (!from) return;
          answer = await this.call('image_object_open', { ...from, object });
        }
        await this.show(answer, { object });
      } catch (error) {
        this.host.say(error.message, true);
      }
    },

    // Gives the colours `found` filaments by `how`, adding filaments and
    // giving them other colours as it says, once the person agrees to
    // `lines`: the filament of each colour (0 where there was no room for
    // one) and what there is to say; null when it is called off.
    async matchFilaments(found, how, lines) {
      const send = async (more) => this.editor.take(await this.call('filament_edit', more));
      const plan = await this.call('image_object_match', { colours: found, how });
      if (how === 'replace' && plan.recolour.length
        && !await confirmBox(t('Replace filament colours'), lines(plan).join('\n'), t('Yes'), t('No'))) return null;
      for (const [filament, colour] of plan.recolour) await send({ op: 'colour', filament, colour });
      let added = 0;
      try {
        for (const colour of plan.add) {
          await send({ op: 'add', colour });
          added += 1;
        }
      } catch (error) {
        this.host.say(error.message, true);
      }
      const there = plan.count + added;
      return {
        filaments: plan.filaments.map((filament) => (filament <= there ? filament : 0)),
        said: added < plan.add.length ? fmt(t("Only %1% of %2% filaments could be added, the slicer's maximum is reached. The other colours use the nearest filament."), added, plan.add.length) : '',
      };
    },

    fieldsOf,

    opened(dialog) {
      document.body.append(dialog);
      return new Promise((resolve) => {
        dialog.addEventListener('close', () => { dialog.remove(); resolve(dialog.returnValue); }, { once: true });
        dialog.showModal();
      });
    },

    async show(first, { plate = null, object = null }) {
      const editing = object !== null;
      let picture = first;
      const settings = first.settings;
      const own = Array(MOST_COLOURS).fill(editing);
      const limits = new Map(first.limits.map(([section, key, least, most]) => [section ? `${section}.${key}` : key, [least, most]]));
      let seen = null;         // the last answer of `image_object_preview`
      let filaments = [];
      let asked = 0;
      let waiting = 0;
      let making = false;
      let table = null;

      // ---- the fields ----

      const { number, tick, choice, row, withUnit, threshold, showThreshold } = fieldsOf(settings, limits, () => changed());
      const field = (one) => {
        if (one.slider) {
          return row(one.label, threshold());
        }
        if (one.tick) return tick(one.key, one.label, one.title);
        if (one.names) return row(one.label, choice(one.key, one.names, one.title, one.label), one.title);
        const fields = [number(one.key, one.step, one.title, one.label)];
        if (one.also) {
          fields[0].setAttribute('aria-label', `${one.label}: X`);
          fields.push(number(one.also, one.step, one.title, `${one.label}: Y`));
        }
        if (one.on) return row(one.label, el('span', { className: 'io-with-tick' }, tick(one.on, t('at'), one.title), withUnit(one.unit, ...fields)), one.title);
        return row(one.label, withUnit(one.unit, ...fields), one.title);
      };
      const group = (title, ...of) => el('section', {}, el('h3', { textContent: title }), ...of);

      const shape = shapeFields().map((one) => [one.key, field(one)]);
      const byKey = Object.fromEntries(shape);
      const groups = ofKind().map((fields, at) => group(kinds()[at], ...fields.map(field)));
      const fit = el('button', { type: 'button', textContent: t('Add fit test piece'), title: t('Adds a small test print instead of the clicker: a tile with three switch openings and three cap stubs, each with another fit. The notches (1, 2, 3) tell them apart. Print it once per printer and filament, then set Switch fit and Cap fit to the ones which fit best.') });
      fit.hidden = editing;
      groups[2].append(el('div', { className: 'row' }, fit));

      const pictures = [t('None')];
      for (let count = 2; count <= MOST_COLOURS; count += 1) pictures.push(fmt(t('%d colours'), count));
      const onTop = t('The image is inlaid into the top face of the lid or the cap, one filament per colour. That part is printed with its top face on the bed, so the picture is in the first layers.');
      const colours = el('div', { className: 'io-colours' });
      const matches = [
        ['add', t('Add new filaments'), t('Add a filament of every colour of the picture; a filament of a very close colour is used instead of a new one.')],
        ['replace', t('Replace filament colours'), t('Give filaments 1, 2, ... the colours of the picture, adding filaments when there are fewer.')],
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
      const match = el('div', { className: 'io-match', role: 'group' }, el('span', { textContent: t('Match filaments') }), ...matches);
      match.setAttribute('aria-label', t('Match filaments'));
      match.title = t('Add filaments of the colours of the picture, give the project filaments these colours, or use the nearest existing filaments.');
      const top = group(t('Picture on top'),
        row(t('Colours'), choice('picture_colors', pictures, onTop, t('Picture on top'), [0, 2, 3, 4, 5, 6, 7, 8]), onTop),
        colours, match);

      const name = el('span', { className: 'io-name' });
      const change = el('button', { type: 'button', textContent: `${t('Change image')}...` });
      const fields = el('div', { className: 'io-fields' },
        el('div', { className: 'io-image' }, name, change),
        row(t('Object'), choice('type', kinds(), t('What is made from the outline of the image.'), t('Object')), t('What is made from the outline of the image.')),
        group(t('Shape'), ...shape.map((one) => one[1])), ...groups, top);

      // ---- what is shown ----

      const source = el('img', { alt: t('Image') });
      const above = el('div', { className: 'io-above' });
      const canvas = el('canvas', { title: t('Turn the objects. The picture can also be dragged with the mouse.') });
      const turn = el('input', { type: 'range', min: -180, max: 180, step: 1, value: -30, title: t('Turn the objects. The picture can also be dragged with the mouse.') });
      turn.setAttribute('aria-label', t('Turn'));
      const turning = el('label', { className: 'io-turn' }, el('span', { textContent: t('Turn') }), turn);
      const well = el('div', { className: 'io-well' }, above, canvas);
      let solid = Boolean((this.last() || {}).view_3d);
      const views = el('div', { className: 'segmented io-views', role: 'group' });
      views.setAttribute('aria-label', t('Object'));
      const viewed = [[false, t('Object from above')], [true, t('Object in 3D')]].map(([is, label]) => {
        const button = el('button', { type: 'button', textContent: label, title: t('From above shows the cross-sections and what is removed. 3D shows the objects as they are added to the plate; it follows the settings a little slower.') });
        button.addEventListener('click', () => { solid = is; showView(); });
        views.append(button);
        return [is, button];
      });
      const info = el('p', { className: 'io-info' });
      const warning = el('p', { className: 'io-warning', role: 'status' });
      const ok = el('button', { type: 'button', className: 'primary', textContent: editing ? t('Apply') : t('Add') });

      const args = (more = {}) => ({ picture: picture.picture, settings, own, ...more });
      const problem = (text) => {
        warning.textContent = text;
        warning.hidden = !text;
      };

      const showPicture = () => {
        name.textContent = `${picture.name || t('Image')} (${picture.size[0]} × ${picture.size[1]} px)`;
        name.title = name.textContent;
        source.src = picture.shown;
      };

      const showColours = () => {
        const found = (seen && seen.colours) || [];
        const body = window.SvgAsk.filamentList(filaments, settings.body_filament, t('Body filament'), t('Filament of everything but the picture.'));
        body.select.addEventListener('change', () => { settings.body_filament = Number(body.select.value); changed(); });
        const rows = settings.picture_colors >= 2 ? found : [];
        colours.replaceChildren(
          row(t('Body filament'), body.node),
          ...rows.map((one, at) => {
            const label = fmt(t('Colour %d'), at + 1);
            const list = window.SvgAsk.filamentList(filaments, one.filament, label, t('Filament of this colour of the picture. By default the loaded filament with the nearest colour.'));
            list.select.addEventListener('change', () => {
              settings.level_filaments[at] = Number(list.select.value);
              own[at] = true;
              changed();
            });
            const swatch = el('span', { className: 'swatch', ariaHidden: 'true', title: one.colour });
            swatch.style.background = one.colour;
            const line = row(label, list.node);
            line.firstChild.prepend(swatch);
            return line;
          }),
        );
        match.hidden = !rows.length;
        for (const one of matches) one.disabled = false;
      };

      // Which settings there are for what is made.
      const showFields = () => {
        groups.forEach((one, at) => { one.hidden = settings.type !== at; });
        top.hidden = settings.type === 0;
        const coloured = settings.type !== 0 && settings.picture_colors >= 2;
        byKey.shape_from.hidden = coloured;
        byKey.invert.hidden = coloured;
        const bright = !coloured && (settings.shape_from === 2 || (settings.shape_from === 0 && !picture.alpha));
        byKey.threshold.hidden = !bright;
      };

      const told = () => {
        const size = (text, ...values) => fmt(text, ...values.map(mm));
        const { width, height } = seen;
        if (settings.type === 0) {
          const wide = 2 * seen.handle_width;
          return [size(t('Cookie: %.1f x %.1f mm'), width, height), size(t('Cutter: %.1f x %.1f x %.1f mm'), width + wide, height + wide, seen.tall),
            ...(seen.braces ? [t('With braces across the opening.')] : []), t('Print it as it is: handle on the bed, no supports.')];
        }
        const wide = 2 * seen.overhang;
        if (settings.type === 1) {
          return [size(t('Base: %.1f x %.1f x %.1f mm'), width, height, seen.tall), size(t('Lid: %.1f x %.1f x %.1f mm'), width + wide, height + wide, seen.lid_tall),
            ...(seen.cavity ? [] : [t('The shape is too thin for a cavity at this wall thickness.')]),
            ...(seen.picture ? [t('The lid is printed with the picture on the bed.')] : []), t('Two objects are added: base and lid. No supports.')];
        }
        return [size(t('Body: %.1f x %.1f x %.1f mm'), width, height, seen.tall), size(t('Cap: %.1f x %.1f mm'), width + wide, height + wide),
          t('The square is the switch. Two objects are added: body and cap. No supports.')];
      };

      const settle = () => { ok.disabled = making || !seen || Boolean(seen.error) || !seen.fits; };

      // The meshes are only asked for where they are looked at.
      const showSolid = async (mine) => {
        if (!solid || !seen || seen.error) return;
        table = table || turntable(canvas);
        if (!table) return;
        const bytes = await sendBytes('image_object_meshes', { project: this.host.project().id, ...args() });
        if (mine === asked) table.take(bytes);
      };
      const showView = () => {
        for (const [is, button] of viewed) button.ariaPressed = String(is === solid);
        above.hidden = solid;
        canvas.hidden = !solid;
        turning.hidden = !solid;
        showSolid(asked).catch((error) => problem(error.message));
      };

      const preview = async () => {
        asked += 1;
        const mine = asked;
        try {
          const answer = await this.call('image_object_preview', args());
          if (mine !== asked) return;
          seen = answer;
          filaments = answer.filaments;
          well.classList.toggle('empty', Boolean(answer.error));
          if (answer.error) {
            above.replaceChildren();
            info.textContent = '';
            problem(answer.error);
          } else {
            above.replaceChildren(fromAbove(answer.layers));
            info.textContent = told().join('\n');
            const wrong = [...answer.warnings];
            if (!answer.fits) {
              wrong.push(answer.needs ? fmt(t('The shape is too small for the switch. Set Size to at least %.0f mm.'), answer.needs)
                : t('The switch is too close to the edge here. Move it back towards the middle.'));
            }
            problem(wrong.join('\n'));
            if (settings.auto_threshold && answer.threshold !== null) settings.threshold = answer.threshold;
            showThreshold();
            (answer.colours || []).forEach((one, at) => { settings.level_filaments[at] = one.filament; });
          }
          showColours();
          await showSolid(mine);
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
          const from = await this.choose();
          if (!from) return;
          const next = await this.call('image_object_open', { ...from, settings });
          picture = next;
          // The filaments that were chosen are for the colours that were.
          own.fill(false);
          showPicture();
          changed();
        } catch (error) {
          problem(error.message);
        }
      });

      // ---- "Match filaments" (`match_filaments`) ----

      const matching = async (how) => {
        const found = seen.colours.map((one) => one.colour);
        const matched = await this.matchFilaments(found, how, (plan) => [
          fmt(t('The picture has %1% colours, which go to filaments 1 to %1%.'), found.length),
          `${fmt(t('%1% existing filaments (from %2% to %3%) get a new colour.'), plan.recolour.length, plan.recolour[0][0], plan.recolour[plan.recolour.length - 1][0])} ${t('Other objects printed with these filaments change their colour too.')}`,
          ...(plan.add.length ? [fmt(t('%1% new filaments are added.'), plan.add.length)] : []),
          t('Continue?'),
        ]);
        if (!matched) return;
        matched.filaments.forEach((filament, at) => {
          own[at] = filament > 0;
          if (own[at]) settings.level_filaments[at] = filament;
        });
        clearTimeout(waiting);
        await preview();
        if (matched.said) problem([warning.textContent, matched.said].filter(Boolean).join('\n'));
      };

      // ---- turning ----

      const turned = () => {
        if (!table) return;
        turn.value = String(Math.round(table.view.yaw));
        table.draw();
      };
      turn.addEventListener('input', () => { if (table) { table.view.yaw = turn.valueAsNumber; table.draw(); } });
      canvas.addEventListener('pointerdown', (event) => canvas.setPointerCapture(event.pointerId));
      canvas.addEventListener('pointermove', (event) => {
        if (!table || !canvas.hasPointerCapture(event.pointerId)) return;
        table.view.yaw = ((table.view.yaw + event.movementX * 0.5 + 540) % 360) - 180;
        table.view.pitch = Math.min(90, Math.max(5, table.view.pitch + event.movementY * 0.5));
        turned();
      });

      // ---- "Add", "Apply" ----

      const dialog = el('dialog', { className: 'image-object' },
        el('h2', { textContent: editing ? t('Edit image object') : t('Image to object') }),
        el('div', { className: 'io-body' }, fields,
          el('div', { className: 'io-shown' }, el('div', { className: 'io-source' }, source), views, well, turning, info, warning)),
        el('div', { className: 'dialog-foot' },
          el('div', { className: 'grow' }), ok,
          el('button', { type: 'button', textContent: t('Cancel'), onclick: () => dialog.close() })));
      const make = async (more) => {
        if (making) return;
        making = true;
        settle();
        dialog.classList.add('working');
        this.editor.busy = true;
        try {
          const answer = await this.call('image_object_make', args({ ...(plate === null ? {} : { plate }), ...(editing ? { object } : {}), ...more }));
          this.keep(settings, solid);
          dialog.close();
          this.editor.take(answer, { select: true });
          if (answer.warnings.length) this.host.say(answer.warnings.join('\n'), true);
        } catch (error) {
          problem(error.message);
        } finally {
          this.editor.busy = false;
          this.editor.refresh();
          making = false;
          dialog.classList.remove('working');
          settle();
        }
      };
      ok.addEventListener('click', () => make({}));
      fit.addEventListener('click', () => make({ fit_test: true }));

      showPicture();
      showFields();
      showColours();
      problem('');
      settle();
      const closed = this.opened(dialog);
      showView();
      preview();
      await closed;
      clearTimeout(waiting);
      asked += 1;
      if (table) table.done();
    },
  };

  window.ImageObject = tool;
})();
