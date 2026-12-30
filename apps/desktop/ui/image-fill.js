'use strict';

// "Apply image fill..." of a part (ImageFillDialog.cpp, Plater.cpp
// `apply_image_fill`): a picture or a gradient of the filaments that are
// loaded, laid on the part as paint and, where asked, along each line. The
// session reads the picture and does the work (`src/api/image_fill.rs`); the
// page turns whatever picture its browser can show into a PNG first.
const ImageFills = (() => {
  // The longest side sent on: a line of 0.4 mm on a bed of half a metre has no
  // use for more.
  const LONGEST = 4096;
  let of = null;             // { project, object, part }
  let own = null;            // what is set, as the session has it
  let colours = [];
  let asked = 0;
  let waiting = 0;

  const boxes = () => [...$('fill-image-filaments').querySelectorAll('input')];
  const value = (id) => Number($(id).value) || 0;
  const source = () => $('fill-image-source').value;

  function held() {
    return {
      picture: source() === 'file' ? own.picture : null,
      gradient: source() === 'file' ? null : Number(source()),
      projecting: $('fill-image-projection').value,
      axis: Number($('fill-image-axis').value),
      through: $('fill-image-faces').value === 'through',
      from_negative: $('fill-image-negative').checked,
      reads_outside: $('fill-image-outside').checked,
      mirror: [$('fill-image-mirror-u').checked, $('fill-image-mirror-v').checked],
      only: Number($('fill-image-only').value),
      filaments: boxes().filter((box) => box.checked).map((box) => Number(box.value)),
      detail: value('fill-image-detail'),
      offset: [value('fill-image-offset-u'), value('fill-image-offset-v')],
      scale: value('fill-image-scale') || 100,
      turned: value('fill-image-turned'),
      keep_aspect: $('fill-image-aspect').checked,
      repeat: $('fill-image-repeat').checked,
      tops: $('fill-image-tops').checked,
      walls: $('fill-image-walls').checked,
      stripes: $('fill-image-method').value === 'stripes',
      swing: value('fill-image-swing') || 40,
    };
  }

  function draw(answer) {
    const canvas = $('fill-image-preview');
    canvas.width = answer.side;
    canvas.height = answer.side;
    const context = canvas.getContext('2d');
    const image = context.createImageData(answer.side, answer.side);
    const rgb = colours.map((colour) => [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16) || 0));
    answer.places.forEach((filament, at) => {
      // Outside the picture nothing is drawn: the well behind shows.
      if (rgb[filament - 1]) image.data.set([...rgb[filament - 1], 255], at * 4);
    });
    context.putImageData(image, 0, 0);
  }

  // What cannot be applied, or nothing.
  function wrong(now) {
    if (!now.filaments.length) return t('Tick at least one filament.');
    if (!now.picture && !now.gradient) return t('Choose an image, or pick a gradient.');
    return '';
  }

  async function preview() {
    asked += 1;
    const mine = asked;
    const now = held();
    const byAxis = now.projecting === 'flat' || now.projecting === 'wrapped';
    $('fill-image-file-row').hidden = source() !== 'file';
    for (const id of ['fill-image-axis', 'fill-image-faces', 'fill-image-negative']) $(id).disabled = !byAxis;
    $('fill-image-outside').disabled = now.projecting !== 'box';
    $('fill-image-aspect').disabled = !byAxis || !now.picture;
    $('fill-image-method-row').hidden = !now.walls;
    $('fill-image-swing-row').hidden = !now.walls || !now.stripes;
    const error = wrong(now);
    $('fill-image-ok').disabled = Boolean(error);
    $('fill-image-error').textContent = '';
    $('fill-image-said').textContent = error;
    $('fill-image-preview').classList.toggle('empty', Boolean(error));
    if (error) return;
    const answer = await call('image_fill_preview', { ...of, fill: now });
    if (mine !== asked) return;
    draw(answer);
    $('fill-image-said').textContent = `${fmt(t('%1% filaments in use\n%2% facets at most (subdivision level %3%)'), answer.filaments, answer.facets.toLocaleString(), answer.cuts)}`;
  }

  const changed = () => {
    clearTimeout(waiting);
    waiting = setTimeout(() => attempt(preview), 120);
  };

  // A picture of any kind the browser shows, as a PNG of its pixels.
  async function taken(file) {
    let picture;
    try {
      picture = await createImageBitmap(file);
    } catch {
      throw new Error(t('This image could not be read.'));
    }
    const share = Math.min(1, LONGEST / Math.max(picture.width, picture.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(picture.width * share));
    canvas.height = Math.max(1, Math.round(picture.height * share));
    const context = canvas.getContext('2d');
    context.drawImage(picture, 0, 0, canvas.width, canvas.height);
    picture.close();
    const answer = await call('image_fill_picture', { data: canvas.toDataURL('image/png') });
    own.picture = answer.picture;
    name(file.name, answer.size);
  }

  // A picture dropped on the plates: `file` as a call names one, by its
  // place or with its bytes.
  async function given({ file, name: called }) {
    const answer = await call('image_fill_picture', { file });
    own.picture = answer.picture;
    own.gradient = 0;
    $('fill-image-source').value = 'file';
    name(called, answer.size);
  }

  function name(file, size) {
    $('fill-image-name').textContent = own.picture ? [file, size && size.join(' × ')].filter(Boolean).join('  ') : t('(none)');
  }

  async function open(project, object, part, picture = null) {
    of = { project, object, part };
    const answer = await call('image_fill_open', of);
    own = answer.fill;
    colours = answer.colours;
    const names = (at) => Filaments.presetName(state.project, at) || fmt(t('Filament %d'), at + 1);
    $('fill-image-only').replaceChildren(
      el('option', { value: '0', textContent: t('The whole part') }),
      ...answer.painted.map((filament) => el('option', { value: String(filament), textContent: fmt(t('Only where filament %1% is painted'), filament) })),
    );
    $('fill-image-filaments').replaceChildren(...colours.map((colour, at) => {
      const swatch = el('span', { className: 'swatch', ariaHidden: 'true' });
      swatch.style.background = colour.slice(0, 7);
      return el('label', { className: 'tick' }, el('input', { type: 'checkbox', value: String(at + 1), checked: own.filaments.includes(at + 1) }), swatch, el('span', { textContent: `${at + 1}  ${names(at)}` }));
    }));
    $('fill-image-source').value = own.gradient ? String(own.gradient) : 'file';
    $('fill-image-projection').value = own.projecting;
    $('fill-image-axis').value = String(own.axis);
    $('fill-image-faces').value = own.through ? 'through' : 'facing';
    $('fill-image-only').value = answer.painted.includes(own.only) ? String(own.only) : '0';
    $('fill-image-method').value = own.stripes ? 'stripes' : 'runs';
    for (const [id, on] of [['negative', own.from_negative], ['outside', own.reads_outside], ['mirror-u', own.mirror[0]], ['mirror-v', own.mirror[1]], ['aspect', own.keep_aspect], ['repeat', own.repeat], ['tops', own.tops], ['walls', own.walls]]) {
      $(`fill-image-${id}`).checked = on;
    }
    for (const [id, number] of [['detail', own.detail], ['offset-u', own.offset[0]], ['offset-v', own.offset[1]], ['scale', own.scale], ['turned', own.turned], ['swing', own.swing]]) {
      $(`fill-image-${id}`).value = String(Number(number.toFixed(3)));
    }
    name('', answer.size);
    if (picture) await given(picture);
    $('fill-image-dialog').showModal();
    await preview();
  }

  async function apply() {
    $('fill-image-ok').disabled = true;
    try {
      const answer = await call('image_fill_apply', { ...of, fill: held() });
      window.EdgeGL.editor.take(answer);
      $('fill-image-dialog').close();
      window.EdgeGL.editor.host.say(fmt(t('Image fill applied: %1% facets, %2% filaments.'), answer.facets.toLocaleString(), answer.filaments));
    } catch (error) {
      $('fill-image-error').textContent = String(error.message || error);
      $('fill-image-ok').disabled = false;
    }
  }

  function init() {
    $('fill-image-form').addEventListener('input', (event) => {
      if (event.target.type !== 'file') changed();
    });
    $('fill-image-choose').addEventListener('click', () => $('fill-image-file').click());
    $('fill-image-file').addEventListener('change', () => attempt(async () => {
      const file = $('fill-image-file').files[0];
      $('fill-image-file').value = '';
      if (!file) return;
      await taken(file);
      await preview();
    }));
    $('fill-image-cancel').addEventListener('click', () => $('fill-image-dialog').close());
    $('fill-image-form').addEventListener('submit', (event) => {
      event.preventDefault();
      if (!$('fill-image-ok').disabled) apply();
    });
  }

  return { init, open };
})();
