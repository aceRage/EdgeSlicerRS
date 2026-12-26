'use strict';

// "Bake fins..." and "Bake stabilizers..." of an object's menu: what stands
// beside the object made a part of it or an object of its own, so that any
// slicer prints it (FinBakeDialog.cpp, StabilizerBakeDialog.cpp). The work is
// the session's (src/api/bake.rs), which slices the object for it.

/* global t, fmt, el, $, call, attempt, state, activeId */

(() => {
  const mm = (length) => `${length.toFixed(2)} ${t('mm')}`;

  // What the window is about, as the session told it; null while it is
  // closed.
  let about = null;
  let running = false;

  // The first sentence: what is made of what.
  function intro() {
    const { name, mode, fins, walls, brim, what } = about;
    if (what === 'stabilizers') return fmt(t('Turn the side stabilizers of "%1%" (%2%) into real geometry that prints in any slicer.'), name, mode);
    if (brim && !fins && !walls) return fmt(t('Turn the brim fins of "%1%" (%2%) into real geometry that ships with the model and prints in any slicer.'), name, mode);
    const first = walls
      ? (fins ? fmt(t('Turn the support fins and fin walls of "%1%" (%2%) into real geometry that prints in any slicer.'), name, mode)
        : fmt(t('Turn the fin walls of "%1%" (%2%) into real geometry that prints in any slicer.'), name, mode))
      : fmt(t('Turn the support fins of "%1%" (%2%) into real geometry that prints in any slicer.'), name, mode);
    return brim ? `${first} ${t('Its brim fins are baked with them.')}` : first;
  }

  // Where it can be put, the recommended place first.
  function places() {
    const { what, ribs, as_part: asPart } = about;
    const part = ['part', t('Part of this object')];
    const apart = ['apart', t('Separate object')];
    if (!asPart) return [apart];
    if (what === 'stabilizers' && !ribs) return [['apart', t('Separate object (recommended)')], part];
    return [['part', t('Part of this object (recommended)')], apart];
  }

  function placeTip() {
    if (about.what === 'fins') return t('Part of this object: a new part that moves with the object. Parts of one object fuse where they touch, so the tines fuse into the part as the live tines do, and the walls keep their gap.\n\nSeparate object: a new object beside the part with its own settings (no supports, no brim, in the support filament). Separate objects never fuse, so the tines stop at the part and only catch it. It does not move with the part.');
    if (about.ribs) return t('Separate object: a new object beside the part with its own settings (no supports, no brim, solid, in the support filament). The rib tines stop at the part\'s outline and only touch it. It does not move with the part.\n\nPart of this object: a new part that moves with the object and prints with its settings. Parts of one object fuse where they touch, so the rib tines fuse into the part\'s wall, as the live ribs do.');
    return t('Separate object: a new object over the part with its own settings (no supports, no brim, solid, in the support filament). The tips touch the part and snap off. It does not move with the part.\n\nPart of this object: a new part that moves with the object. Parts of one object fuse where they touch, so its tips always stop short of the wall.');
  }

  function tinesTip() {
    const wide = about.wide.toFixed(1);
    const own = fmt(t('Wide: %1% lines wide, so any wall generator and any slicer prints them.\n\nOne line: exactly the live tine, a single bead that snaps off most easily. Only Arachne walls print a strip one line wide; the classic wall generator (Bambu Studio\'s default) drops it.'), wide);
    return about.brim ? `${own}\n\n${t('The brim fins\' webs follow the same choice: Wide holds more and tears off harder than the live one-line web.')}` : own;
  }

  // How wide the gaps come out for the place chosen.
  function gaps(apart) {
    const least = (gap) => (apart || gap <= 0 ? gap : Math.max(gap, about.least_gap));
    const { what, fins, walls, brim, ribs } = about;
    const rows = [];
    if (what === 'stabilizers') {
      if (!ribs) rows.push([t('Tip diameter'), mm(about.tip)]);
      rows.push(ribs ? [t('Rib gap'), mm(about.rib_gap)] : [t('Tip gap'), mm(apart ? about.tip_gap : Math.max(about.tip_gap, about.least_gap))]);
      return rows;
    }
    if (fins || walls) rows.push([t('Fin gap'), mm(apart ? about.gap : Math.max(about.gap, about.least_gap))]);
    if (brim) {
      const gap = least(about.brim_gap);
      const web = least(about.web_gap);
      rows.push([t('Brim fin gap'), gap > 0 ? mm(gap) : t('0 (attached to the part)')]);
      let end = t('on the part\'s outline (touches)');
      if (gap <= 0) end = t('none (the fin is attached)');
      else if (web > 0) end = fmt(t('%1% short of the part'), mm(web));
      else if (!apart) end = fmt(t('%1% into the part (fuses)'), mm(about.web_into));
      rows.push([t('Web end'), end]);
    }
    if (fins || walls) rows.push([t('Layer height'), mm(about.layer_height)]);
    return rows;
  }

  // What is to be known of the choice made, each with whether it is a
  // warning.
  function notes(apart, wide) {
    const { what, fins, walls, brim, ribs } = about;
    const standing = fins || walls;
    const all = [];
    const say = (text, warned = false) => all.push([text, warned]);
    if (!about.as_part) say(t('Part of this object is not offered: the object\'s copies are rotated or scaled differently.'));
    if (what === 'stabilizers') {
      if (ribs) say(t('Only as a part of this object do the rib tines fuse into the part. As a separate object they only touch it.'));
      else {
        if (about.tip < 1) say(fmt(t('Other slicers can drop tips thinner than %1% mm as too thin to print.'), 1));
        if (!apart && about.tip_gap < about.least_gap) say(fmt(t('The tips will be shortened to keep a %1% mm gap from the part, which a part of the same object needs so it does not fuse to it. The slice used %2% mm.'), about.least_gap, about.tip_gap.toFixed(2)), true);
      }
      if (about.by_object && apart) say(t('This plate prints by object: a separate stabilizer object is printed apart from the part, which defeats it. Choose "Part of this object" or print by layer.'), true);
      say(t('The object\'s live stabilizers are switched off. The baked stabilizers do not follow later moves, rotations or scaling of the part, nor arrange: bake again after changing it.'));
      return all;
    }
    if (about.brim_part) say(fmt(t('This object already has a "%1%" part: baking again adds a second set of brim fins. Undo the earlier bake, or delete that part, first.'), 'Brim fins'), true);
    if (standing && !apart && about.gap < about.least_gap) say(fmt(t('The fin walls will keep a %1% mm gap from the part, which a part of the same object needs so the walls do not fuse to it. The slice used %2% mm.'), about.least_gap, about.gap.toFixed(2)), true);
    if (apart) say(t('As a separate object the tines do not fuse into the part: they stop at its outline and only catch it.'), true);
    if (!wide) say(t('One-line tines print only with Arachne walls. In Bambu Studio, or with classic walls, choose Wide.'), true);
    if (!apart && about.support_filament) say(t('As a part, the fins print in the object\'s own filament, not the support filament, so the tines bond to the part.'));
    if (about.by_object && apart) say(t('This plate prints by object: a separate fin object is printed apart from the part, which defeats it. Choose "Part of this object" or print by layer.'), true);
    if (brim) say(t('Once baked, the brim fins are part of the model: a brim goes round their feet too, auto brim and elephant foot compensation see them, and they are saved in the project and exported with it (3MF and STL).'));
    if (walls) {
      say(t('Baked fin walls are model geometry with a gap under the overhang. Any slicer, this one included once the live walls are off, still sees that overhang and adds its own support under it while support is on: turn support off for this object here and in the other slicer.'), true);
      if (wide) say(fmt(t('Wide also widens the walls\' one-line tops to %1% lines, so classic walls print them.'), about.wide.toFixed(1)));
    }
    say(standing
      ? fmt(t('Each tine is one layer tall at the layer heights the plate was sliced with (%1%): slice the baked fins at the same layer height, here or in another slicer. The object\'s live fins and fin walls are switched off. The baked fins do not follow later moves, rotations or scaling of the part, nor arrange: bake again after changing it.'), mm(about.layer_height))
      : fmt(t('The object\'s live brim fins are switched off, so they are never printed twice. To change the fins, undo the bake, or delete the "%1%" part and turn brim fins back on. The webs are as tall as the fins, so any layer height prints them.'), 'Brim fins'));
    return all;
  }

  function draw() {
    const apart = $('bake-place').value === 'apart';
    const wide = $('bake-tines').value === 'wide';
    $('bake-gaps').replaceChildren(...gaps(apart).map(([name, value]) => el('div', { className: 'card-row' }, el('span', { textContent: name }), el('span', { textContent: value }))));
    $('bake-notes').replaceChildren(...notes(apart, wide).map(([text, warned]) => el('p', { className: warned ? 'match-note' : 'hint', textContent: text })));
  }

  function busy(on) {
    running = on;
    $('bake-dialog').toggleAttribute('aria-busy', on);
    for (const id of ['bake-ok', 'bake-place', 'bake-tines', 'bake-ears']) $(id).disabled = on;
    $('bake-state').textContent = on ? (about.what === 'fins' ? t('Baking the fins') : t('Baking the stabilizers')) : '';
  }

  async function run() {
    const which = { project: about.project, object: about.object, what: about.what };
    const choice = { apart: $('bake-place').value === 'apart', wide: $('bake-tines').value === 'wide', ears_off: about.ears && $('bake-ears').checked };
    busy(true);
    $('bake-error').textContent = '';
    try {
      const answer = await call('bake', { ...which, ...choice });
      if (!answer.cancelled) {
        window.EdgeGL.editor.take(answer);
        $('bake-dialog').close();
        window.EdgeGL.editor.host.say(answer.said);
      }
    } catch (error) {
      $('bake-error').textContent = error.message;
    } finally {
      busy(false);
    }
  }

  function bind() {
    if (bind.done) return;
    bind.done = true;
    const dialog = $('bake-dialog');
    $('bake-place').addEventListener('change', draw);
    $('bake-tines').addEventListener('change', draw);
    $('bake-form').addEventListener('submit', (event) => { event.preventDefault(); if (!running) attempt(run); });
    // While it is at work the button calls that off, and the window stays.
    const leave = (event) => {
      event.preventDefault();
      if (running) call('bake_cancel').catch(() => {});
      else dialog.close();
    };
    $('bake-cancel').addEventListener('click', leave);
    dialog.addEventListener('cancel', leave);
  }

  // Asks how an object's fins or stabilizers (`what`) are to be baked, and
  // does it.
  async function show(object, what) {
    bind();
    const project = activeId();
    about = { ...await call('bake_start', { project, object, what }), project, what };
    const fins = what === 'fins';
    $('bake-title').textContent = fins ? t('Bake fins') : t('Bake stabilizers');
    $('bake-intro').textContent = intro();
    $('bake-place').replaceChildren(...places().map(([value, name], at) => el('option', { value, textContent: name, selected: at === 0 })));
    $('bake-place').closest('.card-row').title = placeTip();
    const tines = $('bake-tines').closest('.card-row');
    tines.hidden = !fins;
    tines.title = fins ? tinesTip() : '';
    const alone = about.brim && !about.fins && !about.walls;
    $('bake-tines-name').textContent = alone ? t('Webs') : about.brim ? t('Tines and webs') : t('Tines');
    $('bake-tines').value = 'wide';
    $('bake-ears').checked = true;
    $('bake-ears').closest('label').hidden = !about.ears;
    $('bake-error').textContent = '';
    busy(false);
    draw();
    $('bake-dialog').showModal();
  }

  window.Baking = { show };
})();
