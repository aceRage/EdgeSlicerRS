'use strict';

// Preferences (Preferences.cpp `PreferencesDialog`): the dialog, drawn
// from the session's description of it (`preferences`, src/api/prefs.rs):
// six pages of sections that fold, and a search through all of them;
// and what the page does for each setting: the theme, the size of the text,
// how clock times are written, the camera's
// buttons and wheel (gl/stage.js reads `Prefs.get`), the units, the view
// type Preview opens with, the print button's last action, and the
// timers of "Auto-Backup" and "Auto-Save project". Every value is kept
// by the session in the app's own settings.
//
// Loaded before app.js: `call`, `t`, `el`, `$`, `confirmBox` and the like
// are app.js's, and are only used once the page runs.

/* global call, t, el, $, attempt, say, confirmBox, listbox, pick, I18n, drawnCovers, applyListing, refreshStrip, showProject,
   showButtons, saveProject, EdgeTheme, presetsByMachine */

const Prefs = (() => {
  let values = {};
  let described = null;
  const listeners = [];
  const timers = { backup: 0, autosave: 0 };

  const flag = (key) => values[key] === 'true' || values[key] === '1';

  // What the session keeps, put to work.
  function apply() {
    // "Enable Dark mode": none kept follows the system.
    const dark = values.dark_color_mode;
    EdgeTheme.set(dark === 'true' ? 'dark' : dark === 'false' ? 'light' : null);
    document.documentElement.style.setProperty('--text', String(textFactor()));
    // "Gizmo panel opacity" (edit.css).
    const opacity = Number(values.gizmo_panel_opacity) || 1;
    document.documentElement.style.setProperty('--panel-opacity', `${Math.round(opacity * 100)}%`);
    document.documentElement.classList.toggle('panels-clear', opacity < 1);
    schedule();
    for (const listener of listeners) listener(values);
  }

  async function load() {
    const answer = await call('preferences');
    described = answer;
    values = answer.values;
    apply();
    return values;
  }

  async function set(key, value) {
    const answer = await call('preference_set', { key, value: String(value) });
    values = answer.values;
    apply();
    return values[key];
  }

  // "Auto-Backup" every `backup_interval` seconds, "Auto-Save project"
  // every `autosave_interval` (MainFrame.cpp `update_autosave_timer`).
  function schedule() {
    clearInterval(timers.backup);
    clearInterval(timers.autosave);
    timers.backup = 0;
    timers.autosave = 0;
    const seconds = (key) => Math.max(1, Number(values[key]) || 0) * 1000;
    if (flag('backup_switch')) {
      timers.backup = setInterval(() => call('backup_write').catch(() => {}), seconds('backup_interval'));
    }
    if (flag('autosave_switch')) {
      timers.autosave = setInterval(() => attempt(autosave), seconds('autosave_interval'));
    }
  }

  // Each project already saved once to a project file, with unsaved
  // changes: saved to it as "Save Project" saves it, quietly. One that
  // would ask (something its file held would not be kept) is left.
  async function autosave() {
    const { due } = await call('autosave_due');
    for (const id of due) {
      const answer = await call('project_save', { project: id, covers: await drawnCovers(id) });
      if (answer.saved) say(`Auto-saved ${answer.path}.`);
    }
    if (due.length) await refreshStrip();
  }

  // At the start: a backup left by a run that did not end as it should
  // is offered back (Plater.cpp: "Previous unsaved project detected, do
  // you want to restore it?").
  async function offerBackups() {
    const { backups } = await call('backup_list');
    if (!backups.length) return;
    const names = backups.map((backup) => backup.name).join('\n');
    const yes = await confirmBox(`EdgeSlicerRS - ${t('Restore')}`, `${t('Previous unsaved project detected, do you want to restore it?')}\n\n${names}`, t('Yes'), t('No'));
    if (yes) {
      const listing = await call('backup_restore');
      if (state.tab === 'home') state.tab = 'prepare';
      await applyListing(listing);
      await showProject();
    } else {
      await call('backup_clear');
    }
  }

  // ---- units (Preferences > Units, `use_inches`) ----

  const IN = 25.4;
  const OZ = 28.34952;
  const imperial = () => values.use_inches === '1';
  // GizmoObjectManipulation.cpp: mm or in, a field's number and its unit.
  const lengthUnit = () => (imperial() ? t('in') : t('mm'));
  const fromMm = (mm) => (imperial() ? mm / IN : mm);
  const toMm = (shown) => (imperial() ? shown * IN : shown);
  // GCodeViewer.cpp: "%.2f in" and "%.2f oz", or "%.2f m" and "%.2f g".
  const filamentText = (metres, grams, number) => {
    const length = imperial() ? `${number((metres * 1000) / IN, 2)} in` : `${number(metres, 2)} m`;
    if (grams === null || grams === undefined) return length;
    return `${length}  ${imperial() ? `${number(grams / OZ, 2)} oz` : `${number(grams, 2)} g`}`;
  };

  // ---- clock times ("Use 12-hour time format", `use_12h_time_format`) ----

  // Every clock time of the page: "21:05", or "9:05 PM" in the words of the
  // language shown (the reference's `format_clock_time` has AM and PM in
  // every one). `zone`: another than this computer's.
  function clock(date, { seconds = false, zone } = {}) {
    const twelve = flag('use_12h_time_format');
    const form = { hour: twelve ? 'numeric' : '2-digit', minute: '2-digit', hourCycle: twelve ? 'h12' : 'h23', timeZone: zone };
    if (seconds) form.second = '2-digit';
    return new Intl.DateTimeFormat(document.documentElement.lang || undefined, form).format(date);
  }

  // ---- "Text size" (`text_size`, TextSize.hpp) ----

  // style.css makes every size of text, and what holds it, of `--text`.
  const textFactor = () => (Number(values.text_size) || 100) / 100;
  // One of the sizes of text in pixels, for what is drawn on a canvas.
  function textPx(name) {
    const probe = el('span', { hidden: true });
    probe.style.fontSize = `var(${name})`;
    document.body.append(probe);
    const px = parseFloat(getComputedStyle(probe).fontSize);
    probe.remove();
    return px;
  }

  // ---- the view type Preview opens with (`preview_default_view_type`) ----

  // A calibration opens in the view of what it varies, whatever is chosen
  // (GCodeViewer.cpp `apply_default_view_type`).
  function defaultViewType(filaments, calibration) {
    const types = (described && described.view_types) || [];
    const named = (key) => (types.find((type) => type.key === key) || {}).name;
    if (calibration && named(calibration)) return named(calibration);
    const chosen = values.preview_default_view_type || 'auto';
    if (chosen === 'last') return named(values.preview_last_view_type) || 'Line Type';
    return named(chosen) || (filaments > 1 ? 'Filament' : 'Line Type');
  }

  function viewTypePicked(name) {
    const types = (described && described.view_types) || [];
    const type = types.find((one) => one.name === name);
    if (type && values.preview_last_view_type !== type.key) set('preview_last_view_type', type.key).catch(() => {});
  }

  // ---- the print button's last action (`remember_print_action`) ----

  let printChoice = null;
  function printAction() {
    if (printChoice) return printChoice;
    return flag('remember_print_action') ? values.print_action_last || null : null;
  }
  function choosePrintAction(what) {
    printChoice = what;
    if (flag('remember_print_action')) set('print_action_last', what).catch(() => {});
  }

  // ---- the dialog ----

  let page = 0;

  function control(item, shown) {
    const value = shown[item.key] ?? '';
    if (item.kind === 'flag') {
      const box = el('input', { type: 'checkbox', checked: value === 'true' || value === '1' });
      // The theme's box shows the theme in force while none is kept.
      if (item.key === 'dark_color_mode' && value === '') box.checked = !EdgeTheme.light();
      box.addEventListener('change', async () => {
        // One that brings a risk is asked about before it is turned on.
        if (box.checked && item.ask) box.checked = await confirmBox(t(item.ask.title), t(item.ask.text), t('Confirm'), t('Cancel'));
        shown[item.key] = box.checked ? 'true' : 'false';
        draw(shown);
      });
      return box;
    }
    if (item.kind === 'choice') {
      const select = el('select');
      for (const option of item.options) select.append(new Option(t(option.label).replace('%d%%', `${option.value}%`) + option.after, option.value));
      select.value = value;
      select.dataset.value = value;
      select.addEventListener('change', () => { shown[item.key] = select.value; });
      return select;
    }
    if (item.kind === 'text') {
      const words = el('input', { type: 'text', value, maxLength: item.most, autocomplete: 'off', spellcheck: false });
      words.addEventListener('change', () => { shown[item.key] = words.value.trim(); });
      return words;
    }
    if (item.kind === 'folder') {
      // The folder itself is chosen, not typed; none kept is the usual one.
      const browse = el('button', { type: 'button', textContent: t('Browse') });
      browse.addEventListener('click', () => attempt(async () => {
        const picked = await pick('folder', shown[item.key], t('Choose the folder for stored G-code files'));
        if (!picked) return;
        shown[item.key] = picked;
        draw(shown);
      }));
      return browse;
    }
    if (item.kind === 'percent') {
      const part = el('input', { type: 'number', value: String(Math.round(Number(value) * 100)), step: '1', min: String(item.least), max: '100' });
      part.addEventListener('change', () => { if (part.value.trim()) shown[item.key] = (Number(part.value) / 100).toFixed(2); });
      return part;
    }
    const field = el('input', { type: 'number', value, step: item.whole ? '1' : 'any', min: String(item.least), max: String(item.most) });
    field.addEventListener('change', () => { shown[item.key] = field.value.trim(); });
    return field;
  }

  const value = (item, shown) => shown[item.key] || described.folders[item.key] || '';

  // ---- its sections, which fold (Preferences.cpp `load_section_states`) ----

  // `preferences_sections`, "general.startup=0;view.camera=1": one that was
  // never folded is open.
  function folded() {
    const kept = (values.preferences_sections || '').split(';').map((one) => one.split('='));
    return new Set(kept.filter(([id, open]) => id && open === '0').map(([id]) => id));
  }
  // Kept at once, whatever becomes of the dialog.
  function fold(ids, shut) {
    const now = folded();
    for (const id of ids) { if (shut) now.add(id); else now.delete(id); }
    values.preferences_sections = [...now].map((id) => `${id}=0`).join(';');
    call('preference_set', { key: 'preferences_sections', value: values.preferences_sections }).catch(() => {});
  }

  // ---- what is looked for, in every page (`apply_search`) ----

  const LANGUAGE = 'general.language';
  const searched = () => $('prefs-search').value.trim().toLocaleLowerCase();
  const has = (query, ...words) => words.some((text) => t(text || '').toLocaleLowerCase().includes(query));
  // The settings of a section with the words in their name, in what their
  // tooltip says or among their choices, each with the one it goes under,
  // without which it may be off. All of a section whose title has them.
  function found(group, query) {
    if (!query || has(query, group.title)) return group.items;
    const hit = (item) => has(query, item.label, item.tip, ...(item.options || []).map((option) => option.label));
    const hits = new Set(group.items.filter(hit).flatMap((item) => [item.key, item.under]));
    return group.items.filter((item) => hits.has(item.key));
  }

  // ---- drawn ----

  function languageRow(shown) {
    const select = el('select', { id: 'prefs-language' });
    select.append(...I18n.languages.map((language) => new Option(language.name, language.code)));
    select.value = shown.language;
    select.dataset.value = shown.language;
    select.addEventListener('change', () => { shown.language = select.value; });
    const row = el('div', { className: 'card-row' }, el('label', { htmlFor: 'prefs-language', textContent: t('Language') }), select);
    listbox(select, { bare: true });
    return row;
  }
  // The prices and rates themselves are in a window of their own.
  function costsRow() {
    const open = el('button', { type: 'button', id: 'prefs-costs', textContent: `${t('Costs')}…`, title: t('Open the Costs window') });
    open.addEventListener('click', () => attempt(() => CostsWindow.show()));
    return el('div', { className: 'card-row' }, el('label', { htmlFor: 'prefs-costs', textContent: t('Your own costs'), title: t('Filament prices per kilogram and machine rates per hour that apply over the presets\' values') }), open);
  }
  function settingRow(item, shown) {
    const row = el('div', { className: `card-row${item.under ? ' prefs-under' : ''}` });
    const id = `pref-${item.key}`;
    const input = control(item, shown);
    input.id = id;
    const label = el('label', { htmlFor: id, textContent: t(item.label), title: t(item.tip) });
    input.title = t(item.tip);
    // A setting under another ("every") is off while that one is.
    if (item.under) input.disabled = !(shown[item.under] === 'true' || shown[item.under] === '1');
    if (item.kind === 'folder') {
      const path = value(item, shown);
      row.append(label, el('span', { className: 'prefs-path', textContent: path, title: path }), input);
      return row;
    }
    const unit = item.kind === 'percent' ? '%' : item.kind === 'number' && item.unit ? t(item.unit) : null;
    row.append(label, unit ? el('span', { className: 'unit' }, input, ` ${unit}`) : input);
    // The page's own list, not the system's (STYLE.md).
    if (item.kind === 'choice') listbox(input, { bare: true });
    return row;
  }

  // A section of a page, or none when nothing in it is looked for.
  function section(group, shown, query, shut) {
    const rows = found(group, query).map((item) => settingRow(item, shown));
    const whole = !query || has(query, group.title);
    if (group.id === LANGUAGE && (whole || has(query, 'Language'))) rows.unshift(languageRow(shown));
    if (group.id === 'slicing.cost' && (whole || has(query, 'Costs', 'Your own costs'))) rows.push(costsRow());
    if (!rows.length) return null;
    const title = el('summary', { textContent: t(group.title), title: t('Click to collapse or expand this section') });
    const made = el('details', { className: 'prefs-section', open: Boolean(query) || !shut.has(group.id) }, title, el('div', { className: 'card' }, ...rows));
    // Looked for, what was found stays open, and how it is kept is not touched.
    title.addEventListener('click', () => { if (!query) fold([group.id], made.open); });
    return made;
  }

  // The settings shown, as they stand in the dialog (not yet kept).
  function draw(shown) {
    const { pages } = described;
    const query = searched();
    const body = $('prefs-body');
    const { scrollTop } = body;
    const { id } = document.activeElement || {};
    $('prefs-tabs').replaceChildren(...pages.map((one, at) => {
      const tab = el('button', { type: 'button', id: `prefs-tab-${at}`, textContent: t(one.title) });
      tab.setAttribute('role', 'tab');
      tab.setAttribute('aria-selected', String(!query && at === page));
      tab.addEventListener('click', () => {
        page = at;
        $('prefs-search').value = '';
        draw(shown);
        body.scrollTop = 0;
      });
      return tab;
    }));
    for (const name of ['prefs-expand', 'prefs-collapse']) $(name).disabled = Boolean(query);
    const shut = folded();
    const made = pages.flatMap((one, at) => {
      if (!query && at !== page) return [];
      const sections = one.groups.map((group) => section(group, shown, query, shut)).filter(Boolean);
      // Found in several pages: each under its page's name.
      return query && sections.length ? [el('h3', { className: 'caps', textContent: t(one.title) }), ...sections] : sections;
    });
    body.replaceChildren(...(made.length ? made : [el('p', { className: 'quiet', textContent: t('No settings match that search.') })]));
    body.scrollTop = scrollTop;
    // The keys stay where they were.
    const again = id && document.activeElement !== $(id) && $('prefs').contains($(id)) && $(id);
    if (again) again.focus({ preventScroll: true });
  }

  // `key`: the setting to begin at.
  async function show(key = null) {
    if (!described) await load();
    const shown = { ...values, language: I18n.language };
    // Kept as it is folded, not with the rest.
    delete shown.preferences_sections;
    const holds = (group) => group.items.some((item) => item.key === key);
    page = Math.max(0, described.pages.findIndex((one) => one.groups.some(holds)));
    const group = key && described.pages[page].groups.find(holds);
    if (group && folded().has(group.id)) fold([group.id], false);
    const search = $('prefs-search');
    search.value = '';
    search.oninput = () => { draw(shown); $('prefs-body').scrollTop = 0; };
    search.onkeydown = (event) => {
      // Not the dialog's OK; and Escape takes the words away first.
      if (event.key === 'Enter') event.preventDefault();
      if (event.key === 'Escape' && search.value) { event.preventDefault(); event.stopPropagation(); search.value = ''; draw(shown); }
    };
    const all = (shut) => () => { fold(described.pages[page].groups.map((one) => one.id), shut); draw(shown); };
    $('prefs-expand').onclick = all(false);
    $('prefs-collapse').onclick = all(true);
    draw(shown);
    const dialog = $('prefs');
    dialog.returnValue = 'cancel';
    dialog.addEventListener('close', () => {
      if (dialog.returnValue !== 'ok') return;
      attempt(async () => {
        for (const [key, value] of Object.entries(shown)) {
          if (key === 'language' || value === values[key] || (key === 'dark_color_mode' && value === '')) continue;
          await set(key, value);
        }
        // The lists of filaments are another where some are hidden or not.
        presetsByMachine.clear();
        if (shown.language !== I18n.language) await I18n.choose(shown.language);
        // What the page shows that the settings change.
        if (typeof showProject === 'function') await showProject();
      });
    }, { once: true });
    dialog.showModal();
    $('prefs-body').scrollTop = 0;
    const at = key && $(`pref-${key}`);
    if (at) { at.scrollIntoView({ block: 'center' }); at.focus(); }
  }

  return {
    load, set, show, offerBackups,
    get: (key) => values[key],
    flag,
    onChange: (listener) => listeners.push(listener),
    clock, textFactor, textPx,
    imperial, lengthUnit, fromMm, toMm, filamentText,
    defaultViewType, viewTypePicked, printAction, choosePrintAction,
  };
})();
