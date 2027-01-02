'use strict';

// The sidebar's list of filaments as an editor (Plater.cpp `Sidebar`): a
// row for each filament with its colour ("Click to select filament
// color"), its preset and its pages; "Add one filament" and "Remove last
// filament" in the head; a row's menu ("Edit", "Delete", "Merge with");
// "Apply All"; "Flushing volumes" and its dialog. Every change is one
// `filament_edit`, which the session answers as it answers an edit of the
// scene, so it is taken as one.
//
// Loaded before app.js, whose helpers (`$`, `el`, `call`, `attempt`,
// `modal`, `showMenu`, `listbox`, `fill`, `svg`) it uses when it runs.
const Filaments = (() => {
  // The reference's most (libslic3r.h `MAXIMUM_FILAMENT_NUMBER`).
  const MAX = 64;
  // The colours the picker offers to begin with: the reference's palette
  // for a filament added (Plater.cpp `get_next_color_for_filament`), with
  // white, greys and black.
  const PALETTE = [
    '#00C1AE', '#F4E2C1', '#ED1C24', '#00FF7F', '#F26722', '#FFEB31', '#7841CE', '#115877',
    '#ED1E79', '#2EBDEF', '#345B2F', '#800080', '#FA8173', '#800000', '#F7B763', '#A4C41E',
    '#FFFFFF', '#C0C0C0', '#808080', '#000000',
  ];
  // The most a box of the flushing volumes takes (WipeTowerDialog.cpp
  // `MAX_FLUSH_VALUE`).
  const FLUSH_MOST = 2147483520;
  const PLUS = 'M8,3.5v9M3.5,8h9';
  const MINUS = 'M3.5,8h9';
  const SYNC = 'M3,7a5,5 0 0 1 9,-2.5M12,2v2.8H9.2M13,9a5,5 0 0 1 -9,2.5M4,14v-2.8h2.8';

  let shown = null;          // the project the rows were made for

  // A colour the page can show: `#RRGGBB` of what the project holds.
  const plain = (colour) => (/^#[0-9a-f]{6}/i.test(colour || '') ? colour.slice(0, 7).toUpperCase() : null);

  // What a filament is called in a menu: its preset's name, else its number
  // (GUI_Factories.cpp `create_filament_action_menu`).
  function presetName(project, index) {
    const choices = project.choices;
    if (choices.source === 'presets') {
      const named = choices.filaments;
      return named.length ? named[Math.min(index, named.length - 1)] : null;
    }
    return (project.saved.filaments || [])[index] || null;
  }

  // Makes an edit and shows what came of it, as an edit of the scene is.
  async function edit(args) {
    const project = state.project;
    if (!project) return;
    const answer = await call('filament_edit', { project: project.id, ...args });
    if (answer.done === null) return;
    // Taken as an edit of the scene is: the sidebar and the object list
    // are drawn again with the filaments as they now are (`editApplied`).
    window.EdgeGL.editor.take(answer);
  }

  // ---- "Delete" and "Remove last filament" of a filament in use ----

  // The most names a list shows; a count stands for the rest.
  const NAMES = 5;

  // What is used, and what comes of it (`filament_uses`).
  function useWords(use) {
    const goes = use.to === null ? ''
      : use.to === use.new ? fmt(t('will print in filament %d'), use.new)
        : fmt(t('will print in filament %1%, then number %2%'), use.to, use.new);
    switch (use.kind) {
      case 'mix': return [t('Mixed Filaments'), t('go with it')];
      case 'object': return [t('Objects'), goes || t('will print in the filaments the process names')];
      case 'part': return [t('Parts'), t("will print in their object's filament")];
      case 'modifier': return [t('Modifiers'), t('will print in the filament around them')];
      case 'range': return [t('Height ranges'), t("will print in their object's filament")];
      case 'paint': return [t('Painted objects'), t('the paint in it is removed')];
      case 'process': return [t('Process settings'), goes || t('will go back to "Default"')];
      case 'setting': return [t('Object settings'), t('will go by the process again')];
      default: return [t('Filament changes'), t('will be removed')];
    }
  }

  // Asks before a filament that is used goes, saying where it is used;
  // one that is not goes at once. A colour that is gone cannot be told
  // from the object's own afterwards, so this comes first, Undo or not.
  async function askRemove(args) {
    const project = state.project;
    if (!project) return;
    const { filament, uses } = await call('filament_uses', { project: project.id, filament: args.filament || null });
    if (uses.length && !(await confirmGone(project, filament, uses))) return;
    await edit(args);
  }

  function confirmGone(project, filament, uses) {
    const dialog = $('filament-gone');
    const colour = plain((project.colours || [])[filament - 1]);
    const swatch = el('span', { className: 'swatch', textContent: String(filament) });
    if (colour) {
      swatch.style.background = colour;
      swatch.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
    }
    $('filament-gone-title').replaceChildren(swatch, fmt(t('Delete filament %d?'), filament));
    $('filament-gone-text').textContent = t('It is in use here:');
    $('filament-gone-uses').replaceChildren(...uses.flatMap((use) => {
      const [what, then] = useWords(use);
      const more = use.names.length - NAMES;
      const names = use.names.slice(0, more > 0 ? NAMES : undefined);
      const list = el('ul', {}, ...names.map((name) => el('li', { textContent: name, title: name })));
      if (more > 0) list.append(el('li', { className: 'more', textContent: fmt(t('and %d more'), more) }));
      return [el('dt', { textContent: what }), el('dd', {}, list, el('p', { textContent: then }))];
    }));
    $('filament-gone-ok').textContent = t('OK');
    $('filament-gone-cancel').textContent = t('Cancel');
    return modal(dialog);
  }

  // ---- the head ----

  function head(project) {
    const count = project.filament_count;
    const add = $('filament-add');
    const remove = $('filament-remove');
    add.disabled = count >= MAX;
    // There while there is more than one to take away, as in the reference.
    remove.hidden = count <= 1;
    // "Flushing volumes" too (Plater.cpp `on_filaments_change`).
    $('flush-open').hidden = count <= 1;
  }

  // ---- the section folded ----

  // How many of `count` colours stand in `width`, the rest being a "+n" of
  // `more` (SidebarLayout.hpp `swatches_shown`).
  const swatchesShown = (count, width, swatch, gap, more) => (count * swatch + (count - 1) * gap <= width
    ? count : Math.max(0, Math.min(Math.floor((width - more) / (swatch + gap)), count - 1)));

  // Folded, the title is the filaments' colours, by their numbers; the
  // tooltip names them.
  function showFolded() {
    const folded = I18n.sectionFolded('filament') && Boolean(state.project);
    const title = $('s-filament').querySelector('.fold-title');
    const box = $('filaments-folded');
    title.querySelector('.fold-word').hidden = folded;
    box.hidden = !folded;
    const names = folded ? [...$('filaments').querySelectorAll('.filament')].map((node, index) => {
      const list = node.querySelector('select');
      const named = list ? list.selectedOptions[0] : node.querySelector('.value');
      return `${index + 1}: ${named ? (named.textContent || '').trim() : ''}`;
    }) : [];
    title.title = [...names, t('Click to collapse / expand')].join('\n');
    if (folded) title.setAttribute('aria-label', `${t('Filaments')}: ${names.join(', ')}`); else title.removeAttribute('aria-label');
    if (!folded) { box.replaceChildren(); return; }
    const count = state.project.filament_count;
    const shown = swatchesShown(count, box.clientWidth, 20, 2, 26);
    const chips = Array.from({ length: shown }, (_, index) => {
      const chip = el('span', { className: 'swatch', textContent: String(index + 1) });
      const colour = plain((state.project.colours || [])[index]);
      if (colour) {
        chip.style.background = colour;
        chip.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
      }
      return chip;
    });
    if (shown < count) chips.push(el('span', { className: 'more', textContent: `+${count - shown}` }));
    box.replaceChildren(...chips);
  }

  // ---- "Sync Filament Information" (SyncFilamentColorDialog.cpp) ----
  //
  // What a U1's toolheads hold, taken for the project's filaments: each
  // filament from the toolhead chosen for it ("Match Mapping"), or the
  // toolheads as they are ("Direct Override"). Nothing is sent to the
  // printer. A project without a model takes them as they are, unasked.

  let sync = null;           // { answer, mapping }

  const syncModes = () => [...$('sync-mode').querySelectorAll('button')];
  const overriding = () => sync.whole;

  function syncMode(whole) {
    sync.whole = whole;
    for (const button of syncModes()) button.setAttribute('aria-pressed', String((button.dataset.mode === 'override') === whole));
    syncDraw();
  }

  // The toolheads "Direct Override" takes: those that hold something, no
  // more than the project has filaments.
  const taken = () => sync.answer.toolheads.filter((head) => !head.empty).slice(0, sync.answer.filaments.length);

  function syncChip(colour, text) {
    const chip = el('span', { className: 'swatch' });
    chip.style.background = plain(colour) || 'transparent';
    return el('span', { className: 'sync-chip' }, chip, el('span', { textContent: text }));
  }

  function syncDraw() {
    const { filaments, toolheads, mixes } = sync.answer;
    const whole = overriding();
    const heads = taken();
    const label = (head) => `${head.index + 1}: ${head.empty ? t('Empty') : head.name}`;
    $('sync-map').replaceChildren(...filaments.map((filament, at) => {
      const from = syncChip(filament.colour, `${at + 1} ${filament.type}`);
      const to = whole ? heads[at % heads.length] : toolheads.find((head) => head.index === sync.mapping[at]);
      let shows;
      if (whole) {
        shows = syncChip(to.colour, label(to));
      } else {
        const select = el('select', { ariaLabel: fmt(t('Filament %d'), at + 1) });
        const offered = toolheads.filter((head) => !head.empty);
        fill(select, offered.map((head) => String(head.index)), String(sync.mapping[at]), offered.map(label));
        select.addEventListener('change', () => { sync.mapping[at] = Number(select.value); syncDraw(); });
        const chip = syncChip(to && to.colour, '');
        chip.append(select);
        shows = chip;
      }
      // The preset it comes to; without one the filament's own stays.
      const preset = to && (to.preset || t('No preset for it: the one there is stays'));
      return el('tr', {}, el('td', {}, from), el('td', { textContent: '→' }), el('td', {}, shows), el('td', { className: 'quiet', textContent: preset || '' }));
    }));
    $('sync-rest-row').hidden = whole || !toolheads.some((head) => !head.empty && !sync.mapping.includes(head.index));
    $('sync-reset').hidden = whole;
    $('sync-warn').hidden = !(whole && mixes);
  }

  async function openSync() {
    const project = state.project;
    if (!project) return;
    const answer = await call('filament_sync', { project: project.id });
    if (answer.problem) {
      await inform(t('Sync Filament Information'), answer.problem, t('Got it'));
      return;
    }
    sync = { answer, mapping: answer.mapping.slice() };
    const { bare } = answer;
    if (!bare) {
      $('sync-title').textContent = t('Sync Filament Information');
      $('sync-note').textContent = t('Note: Only filament types and colors are synchronized. Nozzle assignments are not included.');
      $('sync-match').textContent = t('Match Mapping');
      $('sync-override').textContent = t('Direct Override');
      $('sync-rest-label').textContent = t('Add filaments from the remaining toolheads to the software filament list');
      $('sync-warn').textContent = t('The mixed filaments are deleted with the filaments they are made of.');
      $('sync-reset').textContent = t('Reset');
      $('sync-cancel').textContent = t('Cancel');
      $('sync-ok').textContent = t('Sync Now');
      $('sync-rest').checked = false;
      syncMode(false);
      if (!(await modal($('filament-sync-dialog')))) return;
    }
    const whole = bare || overriding();
    const { toolheads, filaments } = sync.answer;
    const as = (head) => ({ preset: head.preset || null, colour: head.colour });
    let list;
    if (whole) {
      list = taken().map(as);
    } else {
      list = filaments.map((filament, at) => as(toolheads.find((head) => head.index === sync.mapping[at])));
      if ($('sync-rest').checked) list.push(...toolheads.filter((head) => !head.empty && !sync.mapping.includes(head.index)).map(as));
    }
    await edit({ op: 'sync', override: whole, filaments: list });
    say(t('Filament types and colors have been successfully synced from the printer.'));
  }

  // ---- "Synchronize filament list from AMS" (Plater.cpp `sync_ams_list`) ----
  //
  // What the AMS of the Bambu Lab printer picked in Device holds, taken for
  // the project's filaments. Shown before it is done: each slot and the
  // preset it comes to, and the slots left out.

  // "12:30" today, "2026-12-30 12:30" of another day
  // (BambuConnectStatus.cpp `time_label`).
  function seenAt(seconds, now = new Date()) {
    const at = new Date(seconds * 1000);
    const two = (value) => String(value).padStart(2, '0');
    const time = Prefs.clock(at);
    return at.toDateString() === now.toDateString() ? time : `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())} ${time}`;
  }

  function amsDraw(answer) {
    const again = answer.again;
    $('ams-title').textContent = t('Sync filaments with AMS');
    $('ams-from').textContent = answer.printer;
    $('ams-ask').textContent = again
      ? t('Already did a synchronization, do you want to sync only changes or resync all?')
      : t('Sync filaments with AMS will drop all current selected filament presets and colors. Do you want to continue?');
    const row = (slot, preset, note) => {
      const chip = syncChip(slot.colour, slot.name);
      if (slot.colours && slot.colours.length > 1) {
        const step = 100 / slot.colours.length;
        chip.querySelector('.swatch').style.background = `linear-gradient(90deg, ${slot.colours.map((colour, at) => `${plain(colour)} ${at * step}% ${(at + 1) * step}%`).join(', ')})`;
      }
      chip.title = slot.unit;
      return el('tr', {}, el('td', {}, chip), el('td', { textContent: slot.type }), el('td', {}, preset, note ? el('div', { className: 'quiet', textContent: note }) : ''));
    };
    const note = (slot) => {
      if (slot.stays) return t('No preset for it: the one there is stays');
      if (slot.generic) return t('Unknown filament: the generic preset is used');
      return again && slot.kept && slot.kept !== slot.preset ? fmt(t('"Sync" keeps %s'), slot.kept) : '';
    };
    $('ams-map').replaceChildren(
      ...answer.slots.map((slot) => row(slot, slot.preset, note(slot))),
      ...answer.left.map((slot) => {
        const line = row({ ...slot, colour: '' }, t(slot.why), '');
        line.className = 'quiet';
        return line;
      }),
    );
    $('ams-warn').hidden = !answer.unknowns;
    $('ams-warn').textContent = t('There are some unknown filaments mapped to generic preset. Please update EdgeSlicer or restart EdgeSlicer to check if there is an update to system presets.');
    $('ams-cancel').textContent = t('Cancel');
    $('ams-all').hidden = !again;
    $('ams-all').textContent = t('Resync');
    $('ams-ok').textContent = again ? t('Sync') : t('Yes');
  }

  async function openAms() {
    const project = state.project;
    if (!project) return;
    const answer = await call('ams_sync', { project: project.id });
    if (answer.problem) {
      await inform(t('Sync filaments with AMS'), answer.problem);
      return;
    }
    // None connected: what the slots held when the printer was last seen.
    const seen = typeof answer.seen === 'number';
    if (seen) {
      answer.printer = fmt(t('%s as of %s'), answer.printer, seenAt(answer.seen));
      if (!(await confirmBox(t('Sync filaments with AMS'), fmt(t('No printer is connected. Use the AMS of %s? It may have changed since; you can change any filament in the list afterwards.'), answer.printer), t('Yes'), t('No')))) return;
      if (!state.project || state.project.id !== project.id) return;
    }
    amsDraw(answer);
    const dialog = $('ams-sync-dialog');
    let all = !answer.again;
    const resync = () => { all = true; dialog.close('ok'); };
    $('ams-all').addEventListener('click', resync);
    try {
      if (!(await modal(dialog))) return;
    } finally {
      $('ams-all').removeEventListener('click', resync);
    }
    if (!state.project || state.project.id !== project.id) return;
    await edit({
      op: 'sync',
      override: true,
      filaments: answer.slots.map((slot) => ({ preset: (!all && slot.kept) || slot.preset, colour: slot.colour, colours: slot.colours })),
      ams: { dev_id: answer.dev_id, slots: answer.slots.map(({ name, id }) => ({ name, id })) },
    });
    say(fmt(seen ? t('Filaments synced from the AMS of %s. Change any filament in the list if the AMS has changed since.') : t('Filaments synced from the AMS of %s.'), answer.printer));
  }

  // ---- "Read from multiACE" (GUI/MultiAceSyncDialog.cpp) ----
  //
  // The spools on a U1's multiACE for the project's filaments, by tool
  // number: a row for each tool, with what it holds and the preset it comes
  // to. Labels of an earlier print ("hints") start unticked. Read at once
  // where an address is known; nothing changes before "Use these filaments".

  let mace = null;           // { project, info, place, told, address, turn }

  const maceTicked = () => [...$('mace-map').querySelectorAll('input:checked')].map((box) => Number(box.value));

  function maceSay(lines, kind = 'quiet') {
    $('mace-status').replaceChildren(...lines.map((text) => el('p', { className: kind, textContent: text })));
  }

  // What OK would leave: the number of filaments, and mixes that would go.
  function maceCount() {
    const ticked = maceTicked();
    const { count, bare, mixes } = mace.place;
    const highest = Math.max(-1, ...ticked) + 1;
    const after = bare ? highest : Math.max(count, highest);
    $('mace-ok').disabled = !ticked.length;
    $('mace-count').hidden = !ticked.length || after === count;
    $('mace-count').textContent = fmt(t('The project will have %d filaments.'), after);
    $('mace-warn').hidden = !(ticked.length && mixes && after < count);
  }

  function maceDraw() {
    const tools = mace.told ? mace.told.tools : [];
    $('mace-scroll').hidden = !tools.length;
    $('mace-map').replaceChildren(...tools.map((tool) => {
      const name = `T${tool.tool}`;
      const tick = el('td', {});
      if (tool.loaded) {
        const box = el('input', { type: 'checkbox', value: String(tool.tool), checked: tool.ticked, ariaLabel: `${name}, ${tool.where}: ${tool.name}` });
        box.addEventListener('change', maceCount);
        tick.append(box);
      }
      const chip = tool.name ? syncChip(tool.colour, tool.name) : '';
      if (chip && !tool.colour) chip.querySelector('.swatch').classList.add('unknown');
      const row = el('tr', {}, tick, el('td', { textContent: name }), el('td', { textContent: tool.where }), el('td', {}, chip),
        el('td', {}, el('div', { className: 'quiet', textContent: tool.standing }),
          tool.name ? el('div', { textContent: tool.preset || t('no matching preset, keeps its preset') }) : ''));
      if (!tool.name) row.className = 'none';
      return row;
    }));
    maceCount();
  }

  async function maceRead() {
    const asked = mace;
    const turn = asked.turn += 1;
    const address = $('mace-address').value.trim();
    asked.told = null;
    maceDraw();
    maceSay([t('Reading the loaded spools from multiACE...')]);
    let answer;
    try {
      answer = await call('multiace_sync', { project: asked.project, address });
    } catch (error) {
      answer = { problem: String(error.message || error) };
    }
    // The dialog was closed, or another address read meanwhile.
    if (mace !== asked || asked.turn !== turn) return;
    if (answer.problem) {
      maceSay(answer.problem.split('\n').filter(Boolean), 'error');
      return;
    }
    asked.told = answer;
    asked.address = address;
    maceSay(answer.notes);
    maceDraw();
  }

  async function openMultiace() {
    const project = state.project;
    if (!project) return;
    const info = await call('print_host', { project: project.id });
    const place = await call('multiace_sync', { project: project.id, typed: multiaceAddress(info) });
    if (place.problem) {
      await inform(t('Read from multiACE'), place.problem);
      return;
    }
    const opened = { project: project.id, info, place, told: null, address: '', turn: 0 };
    mace = opened;
    $('mace-title').textContent = t('Read from multiACE');
    $('mace-intro').textContent = t("Fills the project's filaments from the spools loaded on multiACE. Nothing on the printer changes.");
    $('mace-address-label').textContent = t('Printer address');
    $('mace-address').title = t("The printer's IP address or host name. EdgeSlicer only reads from multiACE.");
    $('mace-address').value = place.addresses[0] || '';
    $('mace-addresses').replaceChildren(...place.addresses.map((address) => el('option', { value: address })));
    $('mace-read').textContent = t('Read');
    $('mace-head').replaceChildren(...['', t('Tool'), t('Where'), t('Filament'), t('Status / preset')].map((text) => el('th', { scope: 'col', textContent: text })));
    $('mace-warn').textContent = t('The mixed filaments are deleted with the filaments they are made of.');
    $('mace-cancel').textContent = t('Cancel');
    $('mace-ok').textContent = t('Use these filaments');
    maceDraw();
    if (place.addresses.length) maceRead();
    else maceSay([t("Enter the printer's address, then press Read.")]);
    const ok = await modal($('multiace-sync-dialog'));
    mace = null;
    if (!ok || !opened.told || !state.project || state.project.id !== opened.project) return;
    const ticked = maceTicked();
    rememberMultiace(info, opened.address);
    const taken = opened.told.tools.filter((tool) => ticked.includes(tool.tool));
    await edit({ op: 'sync', multiace: taken.map(({ tool, preset, colour }) => ({ tool, preset, colour })) });
    say(fmt(t('Filled %1% filaments from the spools loaded on multiACE.'), taken.length));
  }

  // ---- "Flushing volumes" (WipeTowerDialog.cpp `WipingDialog`) ----
  //
  // A box for each pair, from a filament (a row) to another (a column),
  // shows its volume times the multiplier, cut to a whole number, as the
  // reference shows it. The volumes are kept as they are before the
  // multiplier: one typed in is that number over the multiplier, and one
  // not touched is kept exactly. (The reference reads every box back over
  // the multiplier on OK, so a dialog opened and closed with OK rounds
  // every volume; and with the multiplier at 0 it keeps nothing. Neither
  // is done here: a box not touched keeps its volume, and with the
  // multiplier at 0 the boxes cannot be typed in.)

  let flush = null;          // { project, count, colours, matrix, multiplier, minimums, ... }

  const shownVolume = (volume, multiplier) => Math.trunc(volume * multiplier + 1e-9);

  function flushBoxes() {
    return [...$('flush-table').querySelectorAll('input')];
  }

  // The boxes from the volumes and the multiplier.
  function flushFill() {
    const { count, matrix, multiplier } = flush;
    for (const box of flushBoxes()) {
      const from = Number(box.dataset.from);
      const to = Number(box.dataset.to);
      if (from === to) continue;
      box.value = String(shownVolume(matrix[from * count + to], multiplier));
      box.readOnly = multiplier === 0;
    }
    flushWarn();
  }

  // A volume under what its filament flushes at least, or over the most,
  // in --danger, and the suggestion with it (`update_warning_texts`; the
  // least is the filament flushed out's, as "Re-calculate" takes it,
  // where the reference measures against the one flushed in).
  function flushWarn() {
    let any = false;
    for (const box of flushBoxes()) {
      const from = Number(box.dataset.from);
      if (from === Number(box.dataset.to)) continue;
      const value = Number(box.value);
      const out = value < (flush.minimums[from] || 0) || value > flush.max_volume;
      box.classList.toggle('out', out);
      box.setAttribute('aria-invalid', String(out));
      any ||= out;
    }
    $('flush-suggest').classList.toggle('out', any);
  }

  // A box typed in: a whole number, at least 0 (`EVT_TEXT`), kept over
  // the multiplier (`on_apply_text_modify`).
  function flushTyped(box) {
    const { count, multiplier } = flush;
    const from = Number(box.dataset.from);
    const to = Number(box.dataset.to);
    let value = parseInt(box.value, 10);
    if (!Number.isFinite(value) || value < 0) value = 0;
    value = Math.min(value, FLUSH_MOST);
    box.value = String(value);
    if (multiplier > 0 && value !== shownVolume(flush.matrix[from * count + to], multiplier)) {
      flush.matrix[from * count + to] = value / multiplier;
    }
    flushWarn();
  }

  // The multiplier typed in: from 0 to 3, or put there and said.
  async function flushMultiplier() {
    const field = $('flush-multiplier');
    let value = parseFloat(field.value.replace(',', '.'));
    if (!Number.isFinite(value)) value = flush.multiplier;
    const most = flush.max_multiplier;
    if (value < 0 || value > most) {
      value = value < 0 ? 0 : most;
      field.value = value.toFixed(2);
      await inform(t('Warning'), fmt(t('The multiplier should be in range [%.2f, %.2f].'), 0, most));
    }
    flush.multiplier = value;
    field.value = value.toFixed(2);
    flushFill();
  }

  function flushTable() {
    const { count, colours } = flush;
    const swatchOf = (index) => {
      const colour = plain(colours[index]);
      const swatch = el('span', { className: 'swatch', textContent: String(index + 1) });
      if (colour) {
        swatch.style.background = colour;
        swatch.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
      }
      return swatch;
    };
    const corner = el('th', { className: 'flush-corner', scope: 'col' },
      el('span', { className: 'to', textContent: t('To') }),
      el('span', { className: 'from', textContent: t('From') }));
    const head = el('tr', {}, corner);
    for (let to = 0; to < count; to += 1) {
      const cell = el('th', { scope: 'col' }, swatchOf(to));
      cell.setAttribute('aria-label', `${t('To')} ${fmt(t('Filament %d'), to + 1)}`);
      head.append(cell);
    }
    const body = el('tbody');
    for (let from = 0; from < count; from += 1) {
      const row = el('tr', {}, el('th', { scope: 'row', ariaLabel: `${t('From')} ${fmt(t('Filament %d'), from + 1)}` }, swatchOf(from)));
      for (let to = 0; to < count; to += 1) {
        const box = el('input', { type: 'text', inputMode: 'numeric', autocomplete: 'off', spellcheck: false });
        box.dataset.from = String(from);
        box.dataset.to = String(to);
        box.setAttribute('aria-label', `${t('From')} ${fmt(t('Filament %d'), from + 1)} ${t('To')} ${fmt(t('Filament %d'), to + 1)}`);
        if (from === to) {
          box.value = '0';
          box.readOnly = true;
          box.tabIndex = -1;
        } else {
          box.addEventListener('change', () => flushTyped(box));
          box.addEventListener('keydown', (event) => {
            if (event.key === 'Enter') { event.preventDefault(); flushTyped(box); }
          });
        }
        row.append(el('td', {}, box));
      }
      body.append(row);
    }
    $('flush-table').replaceChildren(el('thead', {}, head), body);
  }

  async function openFlush() {
    const project = state.project;
    if (!project) return;
    const shown = await call('flush_volumes', { project: project.id });
    flush = { project: project.id, ...shown, matrix: shown.matrix.slice() };
    $('flush-multiplier').value = flush.multiplier.toFixed(2);
    // The least any filament flushes, and the most a flush typically is
    // (Orca #11778: not the most a box takes).
    const least = Math.min(...flush.minimums);
    $('flush-suggest').textContent = fmt(t('Suggestion: Flushing Volume in range [%d, %d]'), Number.isFinite(least) ? least : 0, flush.typical_max);
    $('flush-tip').textContent = t('Orca would re-calculate your flushing volumes every time the filaments color changed. You could disable the auto-calculate in EdgeSlicer > Preferences');
    $('flush-tip').hidden = !shown.automatic;
    $('flush-error').hidden = true;
    flushTable();
    flushFill();
    $('flush-dialog').showModal();
  }

  async function flushCalc() {
    const answer = await call('flush_calc', { project: flush.project, colours: flush.colours });
    flush.matrix = answer.matrix.slice();
    flushFill();
  }

  async function flushOk() {
    // What was typed and not yet left.
    const focused = document.activeElement;
    if (focused && focused.closest && focused.closest('#flush-table')) flushTyped(focused);
    if (focused === $('flush-multiplier') && focused.value !== flush.multiplier.toFixed(2)) await flushMultiplier();
    const { project, matrix, multiplier } = flush;
    try {
      const answer = await call('filament_edit', { project, op: 'flush', matrix, multiplier });
      $('flush-dialog').close();
      if (answer.done !== null) window.EdgeGL.editor.take(answer);
    } catch (error) {
      const shown = $('flush-error');
      shown.textContent = String(error.message || error);
      shown.hidden = false;
    }
  }

  // ---- a row ----

  function row(project, index, name) {
    const colour = plain((project.colours || [])[index]);
    const swatch = el('button', {
      type: 'button',
      className: 'swatch swatch-pick',
      textContent: String(index + 1),
      title: t('Click to select filament color'),
      ariaLabel: `${fmt(t('Filament %d'), index + 1)}: ${t('Color')}${colour ? ` ${colour}` : ''}`,
    });
    if (colour) {
      swatch.style.background = colour;
      swatch.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
    }
    swatch.addEventListener('click', () => openPicker(swatch, index, colour || '#F2754E'));
    // Its own pages of settings ("Edit" in the reference's row menu).
    const editButton = el('button', { type: 'button', className: 'icon tool', title: t('Click to edit preset'), ariaLabel: `${fmt(t('Filament %d'), index + 1)}: ${t('Filament settings')}` }, svg(EDIT_ICON));
    editButton.addEventListener('click', () => attempt(() => openPresetPanel('filament', index + 1)));
    const node = el('div', { className: 'filament' }, swatch, name, editButton);
    node.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      let { clientX: x, clientY: y } = event;
      // From the keys (the menu key, Shift+F10): beside the row.
      if (!x && !y) {
        const box = node.getBoundingClientRect();
        x = box.left + 24;
        y = box.bottom;
      }
      rowMenu(project, index, x, y);
    });
    return node;
  }

  // What a rack holds, a line for each size and flow that differ, with the
  // slots they are in, for 1.75 mm filament.
  function rackKinds(rack) {
    const { sizes, kinds } = rack || { sizes: [], kinds: [] };
    const usual = sizes.map((_, at) => at).filter((at) => kinds[at] !== 'TPU285');
    const [several, flows] = [sizes, kinds].map((list) => new Set(usual.map((at) => list[at])).size > 1);
    const held = new Map();
    for (const at of usual) {
      const place = { ...(several ? { size: Number(sizes[at]) } : {}), ...(flows ? { kind: kinds[at] } : {}) };
      const key = `${sizes[at]} ${kinds[at]}`;
      if (!held.has(key)) held.set(key, { place, size: sizes[at], text: `${sizes[at]}${flows ? ` ${t(kinds[at])}` : ''}`, slots: [] });
      held.get(key).slots.push(at + 1);
    }
    return [...held.values()];
  }

  // A side whose rack holds nozzles of several sizes or flows: each of them,
  // and each slot of one held more than once (Plater.cpp
  // `append_filament_side_menu`, which has the sizes and slots). A side
  // chosen as a whole, without either, is told by its size alone.
  function rackItems(tile, at, index, here, pin) {
    const held = rackKinds(tile.rack);
    if (held.length < 2) return null;
    const set = (place) => () => attempt(() => edit({ op: 'nozzle', filament: index + 1, nozzle: at + 1, ...place }));
    const own = pin.size || tile.size;
    const flows = held.some(({ place }) => place.kind);
    return [
      ...(flows ? [[`${tile.name}  ${tile.size} mm`, set({}), { checked: here && !pin.slot && !pin.kind && !pin.size }]] : []),
      ...held.flatMap(({ place, size, text, slots }) => [
        [`${tile.name} ${text} (${fmt(slots.length === 1 ? t('slot %s') : t('slots %s'), runs(slots))})`, set(place),
          { checked: here && !pin.slot && size === own && (!flows || pin.kind === place.kind) }],
        ...(slots.length > 1 ? slots.map((slot) => [`\u2003${fmt(t('slot %d'), slot)}`, set({ slot }), { checked: here && pin.slot === slot }]) : []),
      ])];
  }

  // "1-5", "1, 3, 6": three or more in a row are shortened.
  function runs(list) {
    const parts = [];
    for (let i = 0; i < list.length;) {
      let j = i;
      while (list[j + 1] === list[j] + 1) j += 1;
      parts.push(...(j > i + 1 ? [`${list[i]}-${list[j]}`] : list.slice(i, j + 1)));
      i = j + 1;
    }
    return parts.join(', ');
  }

  // "Print on nozzle" on a toolchanger, "Print on" left or right.
  function nozzleMenu(index) {
    const nozzles = (state.settled || {}).nozzles;
    if (!nozzles) return [];
    const now = nozzles.by_hand[index] || 0;
    const set = (nozzle) => () => attempt(() => edit({ op: 'nozzle', filament: index + 1, nozzle }));
    const size = (tile) => `${tile.size} mm`;
    // One extruder with a rack: a size in it, or one of its slots
    // (Plater.cpp `append_filament_rack_menu`).
    if (nozzles.alone) {
      const { sizes, kinds } = nozzles.tiles[0].rack || { sizes: [], kinds: [] };
      if (sizes.length < 2) return [];
      const pin = nozzles.pins[index] || { size: '', slot: 0 };
      const on = (place) => () => attempt(() => edit({ op: 'nozzle', filament: index + 1, nozzle: 1, ...place }));
      const held = rackKinds(nozzles.tiles[0].rack);
      const several = held.length > 1 ? [...held].sort((a, b) => a.size - b.size) : [];
      const flows = held.some(({ place }) => place.kind);
      const items = [[t('Auto'), on({}), { checked: !pin.slot && !pin.size && !pin.kind }],
        ...several.map(({ place, text }) => [place.kind ? text.replace(' ', ' mm ') : `${text} mm`, on(place),
          { checked: !pin.slot && (!place.size || pin.size === String(place.size)) && (pin.kind || '') === (place.kind || '') }]),
        null,
        ...sizes.map((size, at) => [`${fmt(t('Slot %d'), at + 1)}  ${size} mm${flows || kinds[at] === 'TPU285' ? `  ${t(kinds[at])}` : ''}`,
          on({ slot: at + 1 }), { checked: pin.slot === at + 1 }])];
      return [[t('Print on'), null, { items, title: 'The nozzle of the rack this filament prints with.' }]];
    }
    if (nozzles.sides) {
      const pin = nozzles.pins[index] || { size: '', slot: 0 };
      const items = [[t('Auto'), set(0), { checked: now === 0 }],
        ...nozzles.tiles.flatMap((tile, at) => rackItems(tile, at, index, now === at + 1, pin)
          || [[`${tile.name}  ${size(tile)}`, set(at + 1), { checked: now === at + 1 }]])];
      return [[t('Print on'), null, { items, title: t('The side (nozzle) this filament prints on.') }]];
    }
    // More filaments than tools: one without a tool is on none of its own.
    const own = index < nozzles.tiles.length ? index + 1 : 0;
    const items = nozzles.tiles.map((tile, at) => [
      `${tile.label}  ${size(tile)}${at + 1 === own ? `  ${t('(its own)')}` : ''}`,
      set(at + 1), { checked: at + 1 === (now || own) }]);
    return [[t('Print on nozzle'), null, { items, title: t("The nozzle (tool) this filament prints on. It slices with that nozzle's diameter, line widths and process.") }]];
  }

  // The row's menu (GUI_Factories.cpp `create_filament_action_menu`).
  function rowMenu(project, index, x, y) {
    const count = project.filament_count;
    const colours = project.colours || [];
    const targets = [];
    for (let other = 0; other < count; other += 1) {
      if (other === index) continue;
      const label = presetName(project, other) || fmt(t('Filament %d'), other + 1);
      targets.push([`${other + 1}  ${label}`, () => attempt(() => edit({ op: 'merge', filament: index + 1, into: other + 1 })),
        { swatch: plain(colours[other]) || 'transparent' }]);
    }
    const nozzles = nozzleMenu(index);
    showMenu(x, y, [
      [t('Edit'), () => attempt(() => openPresetPanel('filament', index + 1))],
      [t('Delete'), () => attempt(() => askRemove({ op: 'delete', filament: index + 1 })), { title: t('Delete this filament'), disabled: count <= 1 }],
      [t('Merge with'), null, { items: targets, disabled: targets.length === 0 }],
      ...nozzles,
      ...(typeof favouriteMenuItem === 'function' ? favouriteMenuItem(index + 1) : []),
    ]);
  }

  // ---- "Apply All" ----

  // Grouped and starred as each filament's own list is (Plater.cpp
  // l.3999, `FavoriteComboList`).
  function applyAll(project, lists) {
    const { inside_filaments: inside = [], user_filaments: user = [], favorite_filaments: favorites = [], shadowed_filaments: shadowed = [] } = lists || {};
    const system = ((lists && lists.filaments) || []).filter((one) => !shadowed.includes(one));
    const offered = [...inside, ...user, ...system];
    const box = $('apply-all');
    const fromPresets = project.choices.source === 'presets';
    // Only where the filaments' presets are chosen here: a project on its
    // own settings has none to choose.
    box.hidden = !fromPresets || offered.length === 0;
    if (box.hidden) return;
    const list = $('apply-all-preset');
    const first = presetName(project, 0);
    // What was picked stays picked while it is still offered.
    const kept = list.value && offered.includes(list.value) && shown === project.id ? list.value : first;
    Presets.fillList(list, { inside, user, system, favorites, value: offered.includes(kept) ? kept : null });
    list.title = t('Filament preset to apply to all filaments');
    shown = project.id;
  }

  // ---- the colour picker ----

  let picking = null;        // { index, from, hue, saturation, value }

  const hex = (n) => Math.round(n).toString(16).padStart(2, '0').toUpperCase();
  function fromHsv(h, s, v) {
    const f = (n) => {
      const k = (n + h / 60) % 6;
      return v - v * s * Math.max(0, Math.min(k, 4 - k, 1));
    };
    return `#${hex(f(5) * 255)}${hex(f(3) * 255)}${hex(f(1) * 255)}`;
  }
  function toHsv(colour) {
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16) / 255);
    const max = Math.max(r, g, b);
    const delta = max - Math.min(r, g, b);
    let h = 0;
    if (delta) {
      if (max === r) h = 60 * (((g - b) / delta) % 6);
      else if (max === g) h = 60 * ((b - r) / delta + 2);
      else h = 60 * ((r - g) / delta + 4);
    }
    return { hue: (h + 360) % 360, saturation: max ? delta / max : 0, value: max };
  }

  function picker() {
    let node = $('colour-picker');
    if (node) return node;
    node = el('div', { id: 'colour-picker', className: 'colour-picker', hidden: true });
    node.setAttribute('role', 'dialog');
    node.setAttribute('aria-label', t('Click to select filament color'));
    const title = el('h3', { id: 'cp-title' });
    const chips = el('div', { className: 'cp-chips', role: 'group', ariaLabel: t('Colours') },
      ...PALETTE.map((colour) => {
        const chip = el('button', { type: 'button', className: 'swatch cp-chip', title: colour, ariaLabel: colour });
        chip.style.background = colour;
        chip.addEventListener('click', () => setPicked(colour));
        chip.addEventListener('dblclick', () => setPicked(colour, true));
        return chip;
      }));
    const area = el('div', { className: 'cp-area', tabIndex: 0, ariaLabel: 'Saturation and brightness' });
    area.setAttribute('role', 'slider');
    const knob = el('span', { className: 'cp-knob' });
    area.append(knob);
    const hue = el('input', { type: 'range', min: 0, max: 359, step: 1, className: 'cp-hue', ariaLabel: t('Hue') });
    hue.style.background = `linear-gradient(to right, ${[0, 60, 120, 180, 240, 300, 360].map((at) => fromHsv(at % 360, 1, 1)).join(', ')})`;
    const field = el('input', { type: 'text', className: 'cp-hex', maxLength: 7, spellcheck: false, ariaLabel: t('Colour'), autocomplete: 'off' });
    const sample = el('span', { className: 'swatch cp-sample' });
    const ok = el('button', { type: 'button', className: 'primary', textContent: t('OK') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    node.append(title, chips, area, hue, el('div', { className: 'cp-line' }, sample, field), el('div', { className: 'row end' }, ok, cancel));

    const drag = (event) => {
      const box = area.getBoundingClientRect();
      picking.saturation = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
      picking.value = 1 - Math.min(1, Math.max(0, (event.clientY - box.top) / box.height));
      draw();
    };
    area.addEventListener('pointerdown', (event) => {
      area.setPointerCapture(event.pointerId);
      drag(event);
      area.focus();
    });
    area.addEventListener('pointermove', (event) => { if (area.hasPointerCapture(event.pointerId)) drag(event); });
    area.addEventListener('keydown', (event) => {
      const step = event.shiftKey ? 0.1 : 0.02;
      const moves = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
      if (!moves[event.key]) return;
      event.preventDefault();
      picking.saturation = Math.min(1, Math.max(0, picking.saturation + moves[event.key][0]));
      picking.value = Math.min(1, Math.max(0, picking.value + moves[event.key][1]));
      draw();
    });
    hue.addEventListener('input', () => { picking.hue = Number(hue.value); draw(); });
    field.addEventListener('input', () => {
      const typed = field.value.trim().startsWith('#') ? field.value.trim() : `#${field.value.trim()}`;
      if (/^#[0-9a-f]{6}$/i.test(typed)) setPicked(typed.toUpperCase(), false, true);
    });
    field.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); ok.click(); } });
    ok.addEventListener('click', () => {
      const { index, from } = picking;
      const colour = picked();
      closePicker();
      if (colour !== from) attempt(() => edit({ op: 'colour', filament: index + 1, colour }));
    });
    cancel.addEventListener('click', closePicker);
    node.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); closePicker(); }
    });
    document.addEventListener('pointerdown', (event) => {
      if (!node.hidden && !node.contains(event.target) && !(picking && picking.button.contains(event.target))) closePicker();
    });
    document.body.append(node);
    return node;
  }

  const picked = () => fromHsv(picking.hue, picking.saturation, picking.value);

  function setPicked(colour, accept = false, typed = false) {
    Object.assign(picking, toHsv(colour));
    draw(typed);
    if (accept) $('colour-picker').querySelector('.primary').click();
  }

  function draw(typed = false) {
    const node = $('colour-picker');
    const colour = picked();
    const area = node.querySelector('.cp-area');
    // The square's colours are of the hue picked: data, not the page's.
    area.style.background = `linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, ${fromHsv(picking.hue, 1, 1)})`;
    const knob = node.querySelector('.cp-knob');
    knob.style.left = `${picking.saturation * 100}%`;
    knob.style.top = `${(1 - picking.value) * 100}%`;
    area.setAttribute('aria-valuetext', colour);
    node.querySelector('.cp-hue').value = String(Math.round(picking.hue));
    node.querySelector('.cp-sample').style.background = colour;
    if (!typed) node.querySelector('.cp-hex').value = colour;
    for (const chip of node.querySelectorAll('.cp-chip')) chip.setAttribute('aria-pressed', String(chip.title === colour));
  }

  function openPicker(button, index, colour) {
    const node = picker();
    picking = { index, from: colour, button, ...toHsv(colour) };
    node.querySelector('#cp-title').textContent = fmt(t('Filament %d'), index + 1);
    node.hidden = false;
    draw();
    const at = button.getBoundingClientRect();
    const box = node.getBoundingClientRect();
    node.style.left = `${Math.max(4, Math.min(at.left, window.innerWidth - box.width - 4))}px`;
    const below = at.bottom + 4 + box.height <= window.innerHeight;
    node.style.top = `${below ? at.bottom + 4 : Math.max(4, at.top - box.height - 4)}px`;
    node.querySelector('.cp-hex').focus();
  }

  function closePicker() {
    const node = $('colour-picker');
    if (!node || node.hidden) return;
    node.hidden = true;
    if (picking && picking.button.isConnected) picking.button.focus();
    picking = null;
  }

  // ---- set up once ----

  function init() {
    const add = $('filament-add');
    const remove = $('filament-remove');
    add.append(svg(PLUS));
    remove.append(svg(MINUS));
    // The lines the process's row has for its list too.
    // A nozzle letting go of a strand.
    $('flush-open').append(svg('M4.5,1.5h7v3L9.3,7.5H6.7L4.5,4.5zM8,9.5v1M5.5,10.5h5a1.5,1.5 0 0 1 0,3.5h-5a1.5,1.5 0 0 1 0,-3.5z'));
    new ResizeObserver(showFolded).observe($('filaments-folded'));
    $('filaments-manage').append(svg('M2,4h12M2,8h12M2,12h8'));
    $('filaments-manage').addEventListener('click', () => attempt(() => Setup.openFilamentManager()));
    $('filament-sync').append(svg(SYNC));
    const syncs = { ams: openAms, multiace: openMultiace, heads: openSync };
    // What comes of it is seen in the list: a folded section opens.
    $('filament-sync').addEventListener('click', () => { openSection('filament'); attempt(syncs[$('filament-sync').dataset.from]); });
    $('mace-read').addEventListener('click', () => attempt(maceRead));
    $('mace-address').addEventListener('keydown', (event) => {
      if (event.key === 'Enter') { event.preventDefault(); attempt(maceRead); }
    });
    for (const button of syncModes()) button.addEventListener('click', () => syncMode(button.dataset.mode === 'override'));
    $('sync-reset').addEventListener('click', () => { sync.mapping = sync.answer.mapping.slice(); syncDraw(); });
    add.addEventListener('click', () => attempt(() => edit({ op: 'add' })));
    remove.addEventListener('click', () => attempt(() => askRemove({ op: 'remove_last' })));
    listbox($('apply-all-preset'), { bare: true, decorate: decorateAction, onClose: regroupFavourites });
    $('apply-all-button').addEventListener('click', () => attempt(() => edit({ op: 'apply_all', preset: $('apply-all-preset').value })));
    $('flush-open').addEventListener('click', () => attempt(openFlush));
    $('flush-calc').addEventListener('click', () => attempt(flushCalc));
    $('flush-ok').addEventListener('click', () => attempt(flushOk));
    $('flush-cancel').addEventListener('click', () => $('flush-dialog').close());
    const multiplier = $('flush-multiplier');
    multiplier.addEventListener('change', () => attempt(flushMultiplier));
    multiplier.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') { event.preventDefault(); attempt(flushMultiplier); }
    });
  }

  return { init, head, showFolded, row, applyAll, closePicker, askRemove, presetName, edit };
})();
