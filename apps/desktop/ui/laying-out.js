'use strict';

// Copies of what stands on a plate: "Clone" with a number of copies
// (CloneDialog.cpp) and "Fill bed with copies" (FillBedDialog.cpp). What is
// filled with, what it comes to and the filling are the session's
// (`fill_bed`, src/api/edit/fill_bed.rs). And "Scale to build volume"
// (`scale_to_volume`, src/api/edit/fit_volume.rs).

/* global t, el, $, call, attempt, activeId, listbox, Prefs, EdgeGL */

(() => {
  const typed = (field) => {
    const text = field.value.trim().replace(',', '.');
    return text === '' ? NaN : Number(text);
  };
  const edit = () => EdgeGL.edit;

  // ---- "Clone" ----

  let cloned = [];

  function clone(copies) {
    if (!copies.length) return;
    bind();
    cloned = copies;
    $('clone-count').value = '1';
    $('clone-arrange').checked = Prefs.get('auto_arrange') === 'true';
    // For one object alone, as its menu has it.
    $('clone-fill').hidden = !fillable();
    $('clone-dialog').showModal();
    $('clone-count').select();
  }

  function makeClones(event) {
    event.preventDefault();
    const field = $('clone-count');
    const count = Math.round(typed(field));
    if (!Number.isFinite(count)) { field.select(); return; }
    $('clone-dialog').close();
    edit().commit({
      op: 'clone',
      copies: cloned,
      count: Math.min(1000, Math.max(1, count)),
      arrange: $('clone-arrange').checked && edit().hasPrinter(),
    }, { select: true });
  }

  // ---- "Apply Transform..." (ApplyTransformDialog.cpp) ----

  const APPLIED = ['rotation', 'scale', 'position'];
  let applied = null;

  // `copies`, or `object` and `parts` of it; only a part has a position to
  // apply, an object's is its place on the plate.
  function applyTransform(which) {
    bind();
    applied = which;
    for (const what of APPLIED) $(`apply-${what}`).checked = what !== 'position';
    $('apply-position').closest('label').hidden = !which.parts;
    $('apply-ok').disabled = false;
    $('apply-dialog').showModal();
  }

  function makeApplied(event) {
    event.preventDefault();
    if ($('apply-ok').disabled) return;
    $('apply-dialog').close();
    edit().commit({ op: 'apply_transform', ...applied, ...Object.fromEntries(APPLIED.map((what) => [what, $(`apply-${what}`).checked])) });
  }

  // ---- "Split" "By painted colour" ----

  let parted = null;

  // `object` and, for one part of it alone, `part`.
  function splitByColour(which) {
    bind();
    parted = which;
    $('colour-split-depth').value = '';
    $('colour-split-dialog').showModal();
  }

  function makeColourSplit(event) {
    event.preventDefault();
    const field = $('colour-split-depth');
    const depth = typed(field);
    if (field.value.trim() !== '' && !(depth > 0)) { field.select(); return; }
    $('colour-split-dialog').close();
    edit().host.say(t('Splitting...'));
    edit().commit({ op: 'split_by_colour', ...parted, ...(depth > 0 ? { depth } : {}) });
  }

  // ---- "Fill bed with copies" ----

  let filled = null;
  let asked = 0;

  // The copy of the one object selected, where the plate can be filled with
  // it (`can_increase_instances`).
  function fillable() {
    const chosen = edit().chosen();
    const data = edit().data();
    if (!chosen || !edit().hasPrinter() || edit().partMode()) return null;
    const [first] = chosen.copies;
    if (chosen.copies.some((copy) => copy.object !== first.object) || data.objects[first.object].cut) return null;
    return data.placings.every((held) => held.object !== first.object || held.printable) ? first.id : null;
  }

  const NUMBERS = ['gap', 'edge', 'front'];
  const TICKS = { rotate: 'fill-rotate', ignore_clearance: 'fill-ignore', keep_front: 'fill-keep-front' };

  function values() {
    const read = { grid: $('fill-layout').value === 'grid' };
    for (const key of NUMBERS) {
      const number = typed($(`fill-${key}`));
      if (Number.isFinite(number)) read[key] = number;
    }
    for (const [key, id] of Object.entries(TICKS)) read[key] = $(id).checked;
    return read;
  }

  function show(answer) {
    $('fill-copies').textContent = answer.copies;
    $('fill-warnings').replaceChildren(...answer.warnings.map((text) => el('p', { textContent: text })));
    $('fill-front').disabled = !$('fill-keep-front').checked;
  }

  // What the fields come to, the last asked for being the one shown.
  async function estimate() {
    const mine = ++asked;
    const answer = await call('fill_bed', { project: activeId(), copy: filled, values: values() });
    if (mine === asked && $('fill-dialog').open) show(answer);
  }

  async function fill(copy = fillable()) {
    if (copy === null) return;
    bind();
    filled = copy;
    asked += 1;
    const answer = await call('fill_bed', { project: activeId(), copy });
    $('fill-name').textContent = answer.name || '';
    for (const key of NUMBERS) $(`fill-${key}`).value = answer.values[key].toFixed(2);
    for (const [key, id] of Object.entries(TICKS)) $(id).checked = answer.values[key];
    const layout = answer.values.grid ? 'grid' : 'compact';
    // By the attribute too, which the list drawn over the <select> goes by.
    for (const option of $('fill-layout').options) option.toggleAttribute('selected', option.value === layout);
    $('fill-layout').value = layout;
    show(answer);
    $('fill-dialog').showModal();
    $('fill-gap').select();
  }

  // ---- "Scale to build volume" (ScaleToVolumeDialog.cpp) ----

  let scaled = [];
  let weighed = 0;

  // The gaps as typed, 0 to 50 mm; what is no number leaves the last one.
  const volumeValues = () => {
    const read = { uniform: $('volume-mode').value === 'uniform', centre: $('volume-centre').checked };
    for (const key of ['edge', 'top']) {
      const gap = typed($(`volume-${key}`));
      if (Number.isFinite(gap)) read[key] = gap;
    }
    return read;
  };

  function volumeSays({ warning, fits }) {
    $('volume-warning').textContent = warning || '';
    $('volume-warning').hidden = !warning;
    $('volume-ok').disabled = !fits;
  }

  async function volumeWeighed() {
    const mine = ++weighed;
    const answer = await call('scale_to_volume', { project: activeId(), copies: scaled, values: volumeValues() });
    if (mine === weighed && $('volume-dialog').open) volumeSays(answer);
  }

  async function scaleToVolume(copies) {
    bind();
    scaled = copies;
    weighed += 1;
    const answer = await call('scale_to_volume', { project: activeId(), copies });
    const { uniform, edge: gap, top, centre } = answer.values;
    const mode = uniform ? 'uniform' : 'nonuniform';
    for (const option of $('volume-mode').options) option.toggleAttribute('selected', option.value === mode);
    $('volume-mode').value = mode;
    $('volume-edge').value = gap.toFixed(2);
    $('volume-top').value = top.toFixed(2);
    $('volume-centre').checked = centre;
    volumeSays(answer);
    $('volume-dialog').showModal();
    $('volume-edge').select();
  }

  // At the first window opened: app.js, whose `$` this is, loads later.
  let bound = false;
  function bind() {
    if (bound) return;
    bound = true;
    listbox($('fill-layout'));
    listbox($('volume-mode'));
    $('volume-form').addEventListener('submit', (event) => {
      event.preventDefault();
      if ($('volume-ok').disabled) return;
      const values = volumeValues();
      $('volume-dialog').close();
      edit().commit({ op: 'scale_to_volume', copies: scaled, values });
    });
    $('volume-cancel').addEventListener('click', () => $('volume-dialog').close());
    for (const type of ['input', 'change']) $('volume-form').addEventListener(type, () => attempt(volumeWeighed));
    $('colour-split-form').addEventListener('submit', makeColourSplit);
    $('colour-split-cancel').addEventListener('click', () => $('colour-split-dialog').close());
    $('apply-form').addEventListener('submit', makeApplied);
    $('apply-form').addEventListener('change', () => { $('apply-ok').disabled = !APPLIED.some((what) => $(`apply-${what}`).checked); });
    $('apply-cancel').addEventListener('click', () => $('apply-dialog').close());
    $('clone-form').addEventListener('submit', makeClones);
    $('clone-cancel').addEventListener('click', () => $('clone-dialog').close());
    $('clone-fill').addEventListener('click', () => {
      $('clone-dialog').close();
      attempt(() => fill());
    });
    $('fill-form').addEventListener('submit', (event) => {
      event.preventDefault();
      const read = values();
      $('fill-dialog').close();
      edit().commit({ op: 'fill_bed', copy: filled, values: read }, { select: true });
    });
    $('fill-cancel').addEventListener('click', () => $('fill-dialog').close());
    for (const type of ['input', 'change']) $('fill-form').addEventListener(type, () => attempt(estimate));
  }

  window.LayingOut = { applyTransform, clone, splitByColour, fill, fillable, scaleToVolume };
})();
