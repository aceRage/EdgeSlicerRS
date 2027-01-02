'use strict';

// The pages of settings of the three kinds of preset, drawn from data by
// one renderer: the process's in the sidebar ("Quality", "Strength",
// "Speed", "Support", "Multimaterial", "Others"; Tab.cpp `TabPrint::build`),
// and a filament's or the printer's in the panel that takes the
// sidebar's place when one of them is opened ("Filament", "Cooling",
// "Setting Overrides", …; "Basic information", "Machine G-code",
// "Extruder 1", …; `TabFilament::build`, `TabPrinter::build_fff`).
//
// Nothing here names an option: the pages, the groups, every option's
// label, tooltip, kind, unit, limits and list come from `settings_pages`
// (made from the reference's source by tools/make_settings_pages.py), and
// what holds for the project shown comes from `settings` (`process` for
// the process): each option's value by the preset, what is set over it,
// which options the reference's rules hide or grey out, and what the
// engine does with each. An extruder's own option is named `key#n` (n
// from 0), on a page of its own for each extruder.
//
// Loaded before app.js, whose `call`, `$`, `el`, `state`, `listbox`,
// `say` and the rest are used once the page runs.

// The "Advanced" switch, one for every page as the reference's is.
const settingsMode = { advanced: false };

// The words over the "Speed" page (Tab.cpp `refresh_flow_variant_view`,
// `enter_flow_variant_both`, `on_copy_standard_to_high_flow`); the last
// ones are this app's own.
const FLOW_WORDS = {
  standard: t('Standard flow'),
  high_flow: t('High flow'),
  both: t('Both'),
  nozzle: t('Nozzle'),
  nozzleTip: t('The nozzle whose speed settings this page shows'),
  copy: t('Copy Standard to High flow'),
  overwrite: t('High flow settings already differ from Standard. Overwrite High flow with Standard values?'),
  differTitle: t('Flow settings differ'),
  differ: t('Standard and High flow settings differ. Choose which values to keep for both flow modes. This will overwrite the other mode.'),
  differNozzle: t('Standard and High flow settings of this nozzle differ. Choose which values to keep for both flow modes. This will overwrite the other mode.'),
  useStandard: t('Use Standard values'),
  useHigh: t('Use High-flow values'),
  separate: t('Edit nozzles separately'),
  separateTip: t('Give each nozzle its own speeds, accelerations and jerk in this process. Every nozzle starts from the values it prints with now.'),
  link: t('Link nozzles'),
  linkTip: t('Edit all nozzles together again: every nozzle takes the values of the nozzle shown.'),
  bySize: t('Edit by nozzle size'),
  bySizeTip: t('Give each nozzle size its own speeds, accelerations and jerk in this process. Every filament printing on a nozzle of that size, on any tool, uses them.'),
  linkSizes: t('Link nozzle sizes'),
  linkSizesTip: t('Edit all nozzle sizes together again: every size takes the values of the size shown.'),
  processSizeTip: 'The nozzle size whose speed settings this page shows',
  label: 'Nozzle flow whose speeds are shown',
  readers: 'Printing with these values now: filament',
  noReaders: 'No filament prints with these values now.',
  unknownReaders: 'Which filaments print with these values is settled while slicing, by the nozzle each is put on.',
  bothTip: 'A change is made for both flows.',
  size: t('Nozzle size'),
  all: t('All'),
  filamentFlow: 'Nozzle flow whose filament values are shown',
  filamentBothTip: 'A change is made for both flows. The values shown are those this filament prints with.',
  filamentFlowTip: 'What is changed here is used on nozzles of this flow only.',
  allTip: 'A change is made for every nozzle size, but for the sizes that have a value of their own.',
  sizeTip: 'What is changed here is used on nozzles of this size only.',
};

// The words over the pages where the printer has several nozzles (Tab.cpp
// `create_tool_selector`, `use_one_process`); the last ones are this
// app's own.
const TOOL_WORDS = {
  title: t('Process per nozzle'),
  about: t('Give each nozzle a process profile of its own: walls, infill, line widths, speeds and the other settings that can differ per nozzle. Layer height, supports, prime tower and the other plate-wide settings stay shared.'),
  plate: t('Plate'),
  shared: t('Settings shared by all nozzles'),
  changed: t('Changed in this project'),
  one: t('Use one process'),
  oneTip: t("Print every nozzle with the plate's process again."),
  oneAsk: t("Use the plate's process for every nozzle?"),
  reset: t('Reset choices'),
  resetAsk: t('Reset the processes chosen per nozzle and their changes?'),
  sharedOut: 'Not printed yet: which nozzle of the rack a filament prints from is settled while slicing, so every nozzle prints with the plate\'s process. Put each filament on a nozzle ("Print on" in the menu of its row) to use what is changed here.',
};

// One kind of preset's pages, drawn into the elements named `${prefix}-…`.
function settingsBook(kind, prefix) {
  return {
    kind,
    prefix,
    data: null,          // { pages, options }, asked for once
    built: new Map(),    // page title -> { node, groups: [{ head, body, lines: [{ node, rows }] }] }
    rows: new Map(),     // name (key, or key#n) -> a row of a built page
    answer: null,        // what was last said of the project shown
    page: null,          // the page open
    filament: 1,         // of a filament's pages, which filament
    seen: new Map(),     // "project:filament" -> the preset its settings were last shown over
    asked: 0,            // answers asked for, counted
    taken: 0,            // the number of the one shown
    found: [],           // what the search lists
    at: 0,               // the row of that list the keys are on
  };
}

const processPages = settingsBook('process', 'process');
const filamentPages = settingsBook('filament', 'preset');
const printerPages = settingsBook('printer', 'preset');
// The panel and what it shows: { book } while it is open.
const presetPanel = { book: null };

// What the marks beside an option say.
const NOT_FOLLOWED = 'Not followed yet: changing it changes nothing in the print.';
const WITH_A_NOTE = 'Followed with a note';
// The reference's own words (Tab.cpp `m_tt_value_revert`, Field.cpp `get_formatted_tooltip_text`).
const REVERT = t('Click to drop current modify and reset to saved value.');
const PARAMETER = t('parameter name');
// The overrides page: an option's tick box turns the filament's own value on.
const OVERRIDE_OFF = { printer: 'Off: the printer\'s value for this filament\'s extruder is used.', process: 'Off: the process\'s value is used.' };

const svg = (path, box = '0 0 16 16') => {
  const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  node.setAttribute('viewBox', box);
  node.setAttribute('aria-hidden', 'true');
  const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  line.setAttribute('d', path);
  node.append(line);
  return node;
};
const REVERT_ICON = 'M3.5,8a4.5,4.5 0 1 0 1.4,-3.3M3.2,2.6v2.5h2.5';
const EDIT_ICON = 'M10.6,2.4l3,3l-8.1,8.1H2.5v-3ZM9,4l3,3';

// The process's fields keep the names they had (po-…); a filament's are
// fo-…, the printer's mo-… (a machine's).
const bookId = (book, name) => `${{ process: 'po', filament: 'fo', printer: 'mo', item: 'io' }[book.kind]}-${name.replace('#', '-')}`;
const baseKey = (name) => name.split('#')[0];
const extruderOf = (name) => (name.includes('#') ? Number(name.split('#')[1]) : null);

async function loadPages(book) {
  if (book.data) return book.data;
  // An object's, a part's or a height range's pages are the process's,
  // fewer (objsettings.js).
  if (book.kind === 'item') {
    book.data = await loadPages(processPages);
    return book.data;
  }
  const data = book.kind === 'process' ? await call('process_pages') : await call('settings_pages', { kind: book.kind });
  if (!settingsMode.loaded) {
    settingsMode.loaded = true;
    settingsMode.advanced = remembered.get('process.advanced') === '1';
  }
  for (const id of ['process-advanced', 'preset-advanced']) $(id).checked = settingsMode.advanced;
  book.data = translatedBook(data);
  return book.data;
}

// The pages' words in the language: the file holds the reference's
// message ids (one file for every language), put in the language here,
// once, as the reference shows each through `_()` (an option's label,
// full label, tooltip and list labels; a group's title; a line's label
// and tooltip). What the code looks things up by stays as it is: the
// keys, the values of a list, the pages' titles (shown with `pageTitle`)
// and the units (shown with `unitFor`).
function translatedBook(data) {
  for (const option of Object.values(data.options)) {
    for (const field of ['label', 'full_label', 'tooltip']) if (option[field]) option[field] = t(option[field]);
    if (option.labels) option.labels = option.labels.map((label) => t(label));
  }
  for (const page of data.pages) {
    for (const group of page.groups) {
      // The message id stays as the group's own name, which its folding is kept by.
      group.id = group.title;
      if (group.title) group.title = t(group.title);
      for (const line of group.lines) {
        if (line.label) line.label = t(line.label);
        if (line.tooltip) line.tooltip = t(line.tooltip);
        if (line.labels) for (const key of Object.keys(line.labels)) line.labels[key] = t(line.labels[key]);
      }
    }
  }
  return data;
}

// A page's title in the language; an extruder's ("Extruder 2") is the
// reference's "Extruder %d" with its number.
function pageTitle(book, title) {
  const pages = (book.data && book.data.pages) || [];
  if (pages.some((page) => page.title === title)) return t(title);
  const template = pages.find((page) => page.per === 'extruder' && new RegExp(`^${page.title.replace('%d', '(\\d+)')}$`).test(title));
  if (!template) return t(title);
  return fmt(t(template.title), Number(new RegExp(template.title.replace('%d', '(\\d+)')).exec(title)[1]));
}

// The pages as they stand: of the printer's, an extruder's page for each
// extruder (its options named for it), and not "Motion ability" for a
// flavor it is not shown for. Each is { title, groups, extruder }.
function bookPages(book) {
  const data = book.data;
  if (!data) return [];
  if (book.kind === 'item') return itemBookPages(book);
  const answer = book.answer;
  if (!answer || !answer.pages) return data.pages.map((page) => ({ title: page.title, id: page.title, groups: page.groups, extruder: null }));
  const away = new Set(answer.away || []);
  return answer.pages.filter((title) => !away.has(title)).map((title) => {
    const own = data.pages.find((page) => page.title === title);
    if (own) return { title, id: title, groups: own.groups, extruder: null };
    const template = data.pages.find((page) => page.per === 'extruder' && new RegExp(`^${page.title.replace('%d', '(\\d+)')}$`).test(title));
    const number = Number(new RegExp(template.title.replace('%d', '(\\d+)')).exec(title)[1]);
    // Every extruder's page folds its groups alike: kept by "Extruder %d".
    return { title, id: template.title, groups: template.groups, extruder: number - 1 };
  });
}

const nameIn = (page, key) => (page.extruder === null ? key : `${key}#${page.extruder}`);

// ---- a value as it is typed and as it is kept ----

// What is typed for an option, as the session takes it, or the reason
// it cannot be taken: the same limits the session holds to, said before
// anything is sent. Nothing typed gives the option back to the preset.
function typedValue(option, typed) {
  const label = option.label;
  const text = typed.trim();
  if (text === '') return { value: null };
  const range = (number, shown, most) => {
    const under = option.min !== undefined && number < option.min;
    const over = most !== undefined && number > most;
    if (!under && !over) return null;
    // As the session says it (settings.rs `out_of_range`): Field.cpp's
    // words, with both limits or with the one there is.
    if (option.min !== undefined && most !== undefined) {
      return `${label}: ${fmt(t('Value %s is out of range. The valid range is from %d to %d.'), shown, option.min, most)}`;
    }
    return option.min !== undefined
      ? `${label}: ${t('Value is out of range.')} (≥ ${option.min})`
      : `${label}: ${t('Value is out of range.')} (≤ ${most})`;
  };
  const number = (written) => (/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(written.trim()) ? Number(written) : NaN);
  switch (option.type) {
    case 'int': {
      const value = number(text);
      if (!Number.isFinite(value) || !Number.isInteger(value)) return { error: `${label}: ${t('Invalid numeric.')}` };
      return { value: String(value), error: range(value, text, option.max) };
    }
    case 'float': {
      if (text.endsWith('%')) return { error: fmt(t("%s can't be a percentage"), label) };
      const value = number(text);
      if (!Number.isFinite(value)) return { error: `${label}: ${t('Invalid numeric.')}` };
      return { value: String(value), error: range(value, text, option.max) };
    }
    case 'percent': {
      const value = number(text.replace(/%$/, ''));
      if (!Number.isFinite(value)) return { error: `${label}: ${t('Invalid numeric.')}` };
      return { value: `${value}%`, error: range(value, `${value}%`, option.max) };
    }
    case 'float_or_percent': {
      const percent = text.endsWith('%');
      const value = number(text.replace(/%$/, ''));
      if (!Number.isFinite(value)) return { error: `${label}: ${t('Invalid numeric.')}` };
      const most = percent ? option.max : (option.max_literal !== undefined ? option.max_literal : option.max);
      return { value: percent ? `${value}%` : String(value), error: range(value, percent ? `${value}%` : text, most) };
    }
    default:
      return { value: typed };
  }
}

// The unit after a field: the reference's own, and of a length that may
// be a percentage the one that fits what is typed ("mm or %": "mm", and
// nothing after a value that carries its own %).
function unitFor(option, value) {
  const unit = option.unit || '';
  if (option.type !== 'float_or_percent') return unit === '%' && option.type === 'percent' ? '%' : t(unit);
  return String(value).trim().endsWith('%') ? '' : t(unit.replace(/ or %$/, ''));
}

// ---- one option's row ----

// What 0 stands for in a setting that names a filament (Plater.cpp
// `DynamicFilamentList`, its `default_label`).
const NO_FILAMENT = {
  default: t('Default'),
  walls: t('Same as walls'),
  ironed: t('Same as the ironed surface'),
};

// What a setting that names a filament offers: 0 where it may be, then
// each of the project's by number and preset. A mixed one is not offered,
// but `value` is, whatever it is. The reference offers mixed ones for the
// walls.
function filamentsToPick(option, value) {
  const project = state.project || {};
  const choices = project.choices || {};
  const names = (choices.source === 'presets' ? choices.filaments : (project.saved || {}).filaments) || [];
  const values = option.min >= 1 ? [] : ['0'];
  for (let filament = 1; filament <= (project.filament_count || 1); filament += 1) values.push(String(filament));
  if (!values.includes(value)) values.push(value);
  return [values, values.map((each) => {
    if (each === '0') return NO_FILAMENT[option.filament];
    return names[each - 1] ? `${each}: ${names[each - 1]}` : each;
  })];
}

// The control for an option, by its kind: a tick box, a number with its
// unit, a list (the page's own), a line of text, or a box of text.
// `commit(value)` sets the option (null gives it back to the preset). A
// process's "strings" are lines, a filament's or an extruder's one text.
function settingsControl(book, option, id, commit, gcode = false) {
  const field = el('span', { className: 'opt-field' });
  let read;
  let show;
  let input;
  const lines = option.type === 'strings' && book.kind === 'process';
  if (option.type === 'bool') {
    input = el('input', { type: 'checkbox', id });
    input.addEventListener('change', () => commit(input.checked ? '1' : '0'));
    field.append(input);
    show = (value) => { input.checked = value === '1'; };
  } else if (option.type === 'enum' && option.values && option.values.length) {
    input = el('select', { id });
    // Named outright: the row is not in the page yet when its list is made.
    input.setAttribute('aria-label', option.label);
    input.addEventListener('change', () => commit(input.value));
    field.append(input);
    // `among`: the values offered, where the other settings leave out some.
    show = (value, preset, among) => {
      const values = among || [...option.values];
      const label = (each) => option.labels[option.values.indexOf(each)] || each;
      // A value the list does not have is shown as it is named.
      const labels = values.map(label);
      if (!values.includes(value)) { values.push(value); labels.push(label(value)); }
      if (input.options.length !== values.length || !values.every((each, index) => input.options[index].value === each)) fill(input, values, value, labels);
      input.value = value;
      // The list's closed face follows what is done to the <select>'s
      // children and attributes; a value alone it would not see.
      input.dataset.shown = value;
    };
  } else if (option.filament) {
    input = el('select', { id });
    input.setAttribute('aria-label', option.label);
    input.addEventListener('change', () => commit(input.value));
    field.append(input);
    show = (value) => {
      const [values, labels] = filamentsToPick(option, value);
      fill(input, values, value, labels);
      input.value = value;
      input.dataset.shown = value;
    };
  } else if (option.multiline || option.full_width || option.code || lines) {
    input = el('textarea', { id, spellcheck: false, rows: Math.max(2, Math.min(12, Math.round((option.height || 5) / 2))) });
    if (option.code || lines) input.classList.add('code');
    // A G-code may be set empty over the preset's; anything else left empty goes back to it.
    input.addEventListener('change', () => commit(input.value === '' && !gcode ? null : input.value));
    field.append(input);
    field.classList.add('wide');
    show = (value, preset) => { input.value = value; input.placeholder = gcode ? '' : preset; };
  } else {
    const numeric = option.type === 'int' || option.type === 'float';
    const texty = option.type === 'string' || option.type === 'strings' || option.type === 'points' || option.type === 'point';
    input = el('input', { id, type: numeric ? 'number' : 'text', autocomplete: 'off', spellcheck: false });
    if (numeric) input.step = 'any';
    if (!numeric && !texty) input.inputMode = 'decimal';
    const unit = el('span', { className: 'opt-unit' });
    const framed = !texty || Boolean(option.unit);
    const frame = framed ? el('span', { className: 'unit' }, input, unit) : input;
    if (!numeric && (!texty || option.type.startsWith('point'))) input.classList.add('number');
    // The percent sign of a percentage is the field's unit, not typed.
    const bare = (value) => (option.type === 'percent' ? String(value).replace(/%$/, '') : value);
    read = () => typedValue(option, input.value);
    input.addEventListener('change', () => {
      const typed = read();
      if (typed.error) { commit(undefined, typed.error); return; }
      commit(typed.value);
    });
    input.addEventListener('input', () => { unit.textContent = unitFor(option, input.value); });
    field.append(frame);
    // A list of values to pick from beside what can be typed.
    if (option.values && option.values.length) {
      const more = el('button', { type: 'button', className: 'icon opt-more', title: option.label, ariaLabel: `${option.label}: values to pick from` });
      more.addEventListener('click', () => {
        const box = more.getBoundingClientRect();
        showMenu(box.left, box.bottom + 2, option.values.map((value, index) => [option.labels[index], () => commit(typedValue(option, value).value), { checked: bare(input.value) === bare(value) }]));
      });
      if (frame === input) {
        const wrap = el('span', { className: 'unit' }, input, more);
        field.replaceChildren(wrap);
      } else {
        frame.append(more);
      }
    }
    show = (value, preset) => {
      input.value = bare(value);
      input.placeholder = bare(preset);
      unit.textContent = unitFor(option, value);
    };
  }
  return { field, input, show };
}

// The title of the group a setting stands in, which names a G-code better
// than its label: the printer's and the filament's are both "Start G-code".
function groupOf(book, key) {
  const groups = book.data.pages.flatMap((page) => page.groups);
  const group = groups.find((each) => each.lines.some((line) => line.keys.includes(key)));
  return group ? group.title : key;
}

// A row for an option, named `name` (its key, or key#n of extruder n).
// `label` is the line's own name for it, where it has one.
function settingsRow(book, name, option, label = null) {
  const id = bookId(book, name);
  const row = el('div', { className: 'opt' });
  row.dataset.key = name;
  const labelNode = el('label', { className: 'opt-label', htmlFor: id, textContent: label || option.label });
  const follow = el('span', { className: 'opt-follow', hidden: true });
  follow.setAttribute('role', 'img');
  const reset = el('button', { type: 'button', className: 'icon opt-reset', title: book.revert || REVERT, ariaLabel: `${option.label}: ${book.revertLabel || 'reset to the preset\'s value'}` }, svg(REVERT_ICON));
  const commit = (value, error) => attempt(async () => {
    if (error) {
      // Refused here, with the reason: nothing is sent, and the field
      // goes back to what holds.
      showSettingsRow(book, name, { force: true });
      throw new Error(error);
    }
    try {
      await setSettings(book, { key: name, value });
      say('');
      if (gcode && value) await GcodeBox.warn(groupOf(book, baseKey(name)), value);
    } catch (refused) {
      showSettingsRow(book, name, { force: true });
      throw refused;
    }
  });
  reset.addEventListener('click', () => commit(null));
  const gcode = GcodeBox.is(baseKey(name), option);
  const control = FlowCurves.control(book, option, name, id, commit) || NozzleTable.control(book, option, name, id, commit) || settingsControl(book, option, id, commit, gcode);
  const head = el('span', { className: 'opt-head' });
  // A filament's override: its tick box turns the filament's own value
  // on (starting from the value in force) and off ("nil").
  let tick = null;
  if (option.override) {
    tick = el('input', { type: 'checkbox', className: 'opt-override' });
    tick.setAttribute('aria-label', `${option.label}: the filament's own value`);
    tick.addEventListener('change', () => {
      const answer = book.answer;
      const from = (answer && answer.fallback && answer.fallback[name]) || '';
      commit(tick.checked ? (from === 'nil' ? '0' : from) : 'nil');
    });
    head.append(tick);
  }
  head.append(labelNode, follow);
  if (gcode) head.append(GcodeBox.button(baseKey(name), option, control.input, commit));
  row.append(head, control.field, reset);
  if (control.field.classList.contains('wide')) row.classList.add('wide');
  // The list is the page's own; made once the <select> stands in its row with its label.
  if (control.input.tagName === 'SELECT') {
    const face = listbox(control.input).querySelector('.lb-trigger');
    labelNode.addEventListener('click', (event) => { event.preventDefault(); face.focus(); });
  }
  return { key: name, option, node: row, label: labelNode, follow, reset, control, tick };
}

// Puts what holds for one option on its row: its value, whether it is
// set by hand, hidden or greyed out, and what the engine does with it.
// A field that is being typed in is left as it is, unless `force`d back
// to what holds (a value that was refused).
function showSettingsRow(book, name, { force = false, row: given = null } = {}) {
  const row = given || book.rows.get(name);
  const answer = book.answer;
  if (!row || !answer) return;
  const option = row.option;
  const key = baseKey(name);
  const preset = answer.values[name] === undefined ? (option.default || '') : answer.values[name];
  const own = Object.prototype.hasOwnProperty.call(answer.set, name);
  let value = own ? answer.set[name] : preset;
  // An override that is off shows what stands in its place.
  const nil = Boolean(row.tick) && (value === 'nil' || value === '');
  if (nil) value = (answer.fallback && answer.fallback[name]) || '';
  const input = row.control.input;
  const typing = document.activeElement === input && input.type !== 'checkbox' && input.value !== row.shown;
  if (force || !typing) {
    const among = answer.among && answer.among[key];
    row.control.show(value, preset === 'nil' ? '' : preset, among && [...among]);
    row.shown = input.value;
  }
  row.node.classList.toggle('set', own);
  row.reset.hidden = !own;
  const fixed = answer.fixed && answer.fixed[key];
  const off = answer.off.has(name) || Boolean(option.readonly) || Boolean(fixed);
  row.node.classList.toggle('off', off);
  row.node.classList.toggle('fixed', Boolean(fixed));
  input.disabled = off || nil;
  if (row.tick) {
    row.tick.checked = !nil;
    row.tick.disabled = off;
    row.tick.title = nil ? OVERRIDE_OFF[option.override] : '';
  }
  // On a nozzle's pages, one the nozzles share is the plate's.
  const shared = Boolean(answer.tool && answer.tool.shared && answer.tool.shared.includes(key));
  if (shared) row.label.dataset.shared = `(${TOOL_WORDS.plate})`; else delete row.label.dataset.shared;
  const more = row.node.querySelector('.opt-more');
  if (more) more.disabled = off || nil;
  // What the engine does with it. Nothing is said of one the rules have
  // greyed out, or of one not set here: it is off, whoever reads it.
  const notes = answer.notes[name];
  const unread = !off && answer.unread.has(name);
  row.node.classList.toggle('unread', unread);
  row.node.classList.toggle('noted', Boolean(notes));
  // The session says why (`why`; an item's pages also `unread_note`).
  const notFollowed = answer.unread_note || (answer.why && answer.why[name]) || NOT_FOLLOWED;
  // One that is followed and that this print has no use for has no mark;
  // its tooltip says when it counts.
  const when = (!off && !notes && !unread && answer.when && answer.when[name]) || '';
  const said = notes ? `${WITH_A_NOTE}: ${notes.join('\n')}` : (unread ? notFollowed : '');
  row.follow.hidden = !said;
  row.follow.title = said;
  row.follow.setAttribute('aria-label', said);
  // Some say why they are greyed out.
  const grey = (off && answer.grey && answer.grey[key]) || '';
  const tip = [grey, said, when, shared ? TOOL_WORDS.shared : '', fixed || '', nil ? OVERRIDE_OFF[option.override] : '', option.tooltip, `${PARAMETER}: ${key}`].filter(Boolean).join('\n\n');
  row.label.title = tip;
}

// ---- a page ----

// ---- groups that fold ----

// Each titled group of options folds from its title (the owner's choice;
// the reference's do not). Kept by the session (`layout_set`, with the
// sidebar's width) for each kind, page and group by their message ids, so
// the process's, a filament's, the printer's and an item's pages each
// have their own and a change of language changes nothing; a group never
// folded or unfolded by hand is as `folded_at_first` has it (the rarely
// touched: src/api/layout.rs). A group searched for and gone to is opened
// for the while (`book.peek`) and put back as it was once the search is
// used again or another page is opened.
const groupFolds = { kept: new Map(), first: new Set() };
const foldKey = (kind, page, group) => `${kind}\u0001${page}\u0001${group}`;
let groupSerial = 0;

function takeFolds(layout) {
  if (!layout) return;
  groupFolds.kept = new Map((layout.groups || []).map((each) => [foldKey(each.kind, each.page, each.group), each.open]));
  groupFolds.first = new Set((layout.folded_at_first || []).map((each) => foldKey(each.kind, each.page, each.group)));
}
takeFolds(I18n.layout);

function groupOpen(book, group) {
  if (book.peek === group.key) return true;
  const kept = groupFolds.kept.get(group.key);
  return kept !== undefined ? kept : !groupFolds.first.has(group.key);
}

// Folds or unfolds groups of the page shown, keeping it.
async function foldGroups(book, groups, open) {
  if (!groups.length) return;
  for (const group of groups) {
    groupFolds.kept.set(group.key, open);
    if (book.peek === group.key) book.peek = null;
  }
  showSettingsPage(book);
  const answer = await attempt(() => call('layout_set', { groups: groups.map((group) => ({ ...group.named, open })) }));
  if (answer) takeFolds(answer);
}

// The titled groups of the page shown that are in sight.
const shownGroups = (book) => {
  const built = book.built.get(book.page);
  return built ? built.groups.filter((group) => group.fold && !group.head.hidden) : [];
};

// What a group's title shows: whether it is open, and how many of its
// settings are set by hand, open or folded, so nothing set is hidden.
function showGroupHead(book, group) {
  if (!group.fold) return;
  const open = groupOpen(book, group);
  group.fold.setAttribute('aria-expanded', String(open));
  group.head.classList.toggle('folded', !open);
  group.body.classList.toggle('folded', !open);
  const set = book.answer ? group.lines.reduce((sum, line) => sum + line.rows.filter((row) => Object.prototype.hasOwnProperty.call(book.answer.set, row.key)).length, 0) : 0;
  group.count.hidden = set === 0;
  group.count.textContent = String(set);
  group.count.title = set === 1 ? '1 setting changed' : `${set} settings changed`;
}

// "Use Bambu defaults" under "Enable prime tower" (Tab.cpp
// `tower_defaults_create_widget`): on a Bambu Lab printer while its tower
// is on, and not on one nozzle's own process.
let towerDefaultsNode = null;
function towerDefaultsRow() {
  const button = el('button', { type: 'button', textContent: t('Use Bambu defaults') });
  button.addEventListener('click', () => attempt(async () => {
    const book = processPages;
    const order = ++book.asked;
    const answer = await answered((answers) => call('tower_defaults', { project: activeId(), ...flowArgs(book), answers }));
    if (!answer) return;
    if (answer.told) await inform(answer.told.title, answer.told.text);
    if (answer.settings) await settingsPut(book, answer.settings, order);
  }));
  towerDefaultsNode = el('div', { className: 'tower-defaults', hidden: true }, button);
  return towerDefaultsNode;
}

// "Nozzles in this project", under an extruder's size: what this project
// has on it, and the window that sets it for every extruder (Tab.cpp
// `build_unregular_pages`). `at` is the extruder's place, from 0.
const nozzleLines = [];
function projectNozzleRow(at) {
  const held = el('span', { className: 'held' });
  const button = el('button', { type: 'button', textContent: `${t('Extruder settings')}…` });
  button.setAttribute('aria-haspopup', 'dialog');
  button.addEventListener('click', () => attempt(extruderSettings));
  const title = t('The nozzle size and type each extruder carries in the current project, and the nozzles in a nozzle rack. The printer preset is not changed. Saved with the project and remembered for this printer model. Also in the Prepare sidebar\'s nozzle strip, or synced from a connected printer.');
  const node = el('div', { className: 'project-nozzle', hidden: true, title },
    el('span', { textContent: t('Nozzles in this project') }), held, button);
  nozzleLines.push({ node, held, at });
  return node;
}
function showProjectNozzles() {
  const fitted = state.settled && state.settled.nozzles;
  for (const { node, held, at } of nozzleLines) {
    const tile = fitted && fitted.tiles[at];
    node.hidden = !tile;
    held.textContent = tile ? `${tile.size} mm, ${flowName(tile.flow)}` : '';
    held.classList.toggle('own', Boolean(tile && tile.own));
  }
}

// A page's groups and rows, built when the page is first opened.
function buildSettingsPage(book, page) {
  const options = book.data.options;
  const node = el('div', { className: 'process-page' });
  if (book === processPages && page.title === 'Support') node.append(SupportSets.row());
  const groups = page.groups.map((group) => {
    const body = el('div', { className: 'opt-group', id: `${book.prefix}-group-${groupSerial += 1}` });
    const head = el('h3');
    const named = { kind: book.kind, page: page.id || page.title, group: group.id };
    let fold = null;
    let count = null;
    if (group.title) {
      fold = el('button', { type: 'button', className: 'group-fold', textContent: group.title, title: t('Click to collapse / expand') });
      fold.setAttribute('aria-expanded', 'true');
      fold.setAttribute('aria-controls', body.id);
      count = el('span', { className: 'group-count', hidden: true });
      head.append(fold, count);
    }
    const lines = group.lines.map((line) => {
      const rows = line.keys.map((key) => {
        const option = options[key];
        // A line's own name for an option ("Target"), the option's full
        // name where it stands alone in the reference ("Maximum speed X").
        const label = (line.labels && line.labels[key]) || (line.full && option.full_label) || null;
        const row = settingsRow(book, nameIn(page, key), option, label);
        book.rows.set(row.key, row);
        return row;
      });
      // Several options under one label: the label, then a row each.
      let box = rows[0].node;
      let title = null;
      if (line.label) {
        title = el('div', { className: 'opt-line-label', textContent: line.label, title: line.tooltip || '' });
        box = el('div', { className: 'opt-line' }, title, ...rows.map((row) => row.node));
      }
      body.append(box);
      if (book === processPages && line.keys[0] === 'enable_prime_tower') body.append(towerDefaultsRow());
      if ((book === filamentPages && line.keys[0] === 'filament_cost') || (book === printerPages && line.keys[0] === 'time_cost')) body.append(CostsWindow.noteRow(book));
      if (book === printerPages && line.keys[0] === 'nozzle_diameter' && page.extruder !== null) body.append(projectNozzleRow(page.extruder));
      return { node: box, rows, title, label: line.label, first: line.keys[0] };
    });
    node.append(head, body);
    const built = { head, body, lines, fold, count, named, key: foldKey(named.kind, named.page, named.group) };
    if (fold) fold.addEventListener('click', () => foldGroups(book, [built], !groupOpen(book, built)));
    // Every group of the page at once (TabCustomView.cpp `fold_all_entries`).
    if (fold) head.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      const box = head.getBoundingClientRect();
      const shown = shownGroups(book);
      const all = (words, open) => [words, () => foldGroups(book, shown, open), { disabled: shown.every((group) => groupOpen(book, group) === open) }];
      showMenu(event.clientX || box.left, event.clientY || box.bottom, [all(t('Fold all on this page'), false), all(t('Unfold all on this page'), true)]);
    });
    return built;
  });
  return { node, groups };
}

// Whether an option is shown in the mode the "Advanced" switch is in.
// Developer options are shown with it on in Preferences' "Develop mode"
// (`user_mode` "develop", GUI_App.cpp `save_mode`).
const inMode = (option) => option.mode === 'simple'
  || (settingsMode.advanced && (option.mode === 'advanced' || (settingsMode.develop && option.mode === 'developer')));

function showSettingsPage(book) {
  const data = book.data;
  const answer = book.answer;
  if (!data || !answer) return;
  const prefix = book.prefix;
  // A page with nothing to show in this mode is not among the tabs, as
  // the reference leaves it out.
  const all = bookPages(book);
  const offered = all.filter((each) => each.groups.some((group) => group.lines.some((line) => line.keys.some((key) => inMode(data.options[key])))));
  const page = offered.find((each) => each.title === book.page) || offered[0] || all[0];
  book.page = page.title;
  if (!book.built.has(page.title)) book.built.set(page.title, buildSettingsPage(book, page));
  const built = book.built.get(page.title);
  let shown = 0;
  for (const group of built.groups) {
    let any = false;
    for (const line of group.lines) {
      let lineShown = false;
      for (const row of line.rows) {
        const visible = inMode(row.option) && !answer.hidden.has(row.key);
        row.node.hidden = !visible;
        if (visible) { showSettingsRow(book, row.key, { row }); lineShown = true; }
      }
      // The rules may name a line their own way ("Cool Steel Plate").
      if (line.title) line.title.textContent = (answer.labels && answer.labels[line.first] && t(answer.labels[line.first])) || line.label;
      line.node.hidden = !lineShown;
      any = any || lineShown;
      if (lineShown) shown += 1;
    }
    group.head.hidden = !any;
    group.body.hidden = !any;
    showGroupHead(book, group);
  }
  $(`${prefix}-none`).hidden = shown !== 0;
  if (book === processPages && page.title === 'Support') SupportSets.show(Boolean(shownTool()));
  if (book === processPages && towerDefaultsNode) towerDefaultsNode.hidden = !answer.bambu_tower;
  if (book === printerPages) showProjectNozzles();
  CostsWindow.note(book);
  // Put in only when it is another page's turn: taking a page out and in
  // again would take the keys from the field they are in.
  if (built.node.parentNode !== $(`${prefix}-page`)) $(`${prefix}-page`).replaceChildren(built.node);
  const tabId = (title) => `${prefix}-tab-${title.replace(/\s+/g, '-')}`;
  $(`${prefix}-page`).setAttribute('aria-labelledby', tabId(page.title));
  // The tabs, each with how many of its options are set by hand.
  $(`${prefix}-tabs`).replaceChildren(...offered.map((each) => {
    const count = answer.counts[each.title] || 0;
    const tab = el('button', { type: 'button', id: tabId(each.title), className: 'process-tab', textContent: pageTitle(book, each.title) });
    tab.dataset.page = each.title;
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-selected', String(each.title === page.title));
    tab.tabIndex = each.title === page.title ? 0 : -1;
    if (count) {
      tab.append(el('span', { className: 'process-count', textContent: String(count) }));
      tab.title = count === 1 ? '1 setting changed' : `${count} settings changed`;
    }
    tab.addEventListener('click', () => openSettingsPage(book, each.title));
    return tab;
  }));
  if (prefix === 'process') PageRail.dress();
  layPageTabs($(`${prefix}-tabs`));
  showTools(book);
  showFlows(book);
  $(`${prefix}-reset`).hidden = answer.changed === 0;
  const refused = $(`${prefix}-refused`);
  refused.hidden = !answer.refused;
  refused.textContent = answer.refused ? `The engine will not slice with these settings: ${answer.refused}` : '';
}

// The pages' tabs on as few rows as hold them (the owner's choice; they
// were one row that scrolled): one row where they fit, else two, and so
// on, the tabs kept in their order and shared out between the rows as
// evenly as they can be (the widest row as narrow as it can be: six on
// two rows are three and three where that fits), each row filled to the
// track's width. A row of tabs is measured as the open one is drawn (in
// bold), so that opening another moves none to another row.
function layPageTabs(row) {
  for (const old of row.querySelectorAll('.tab-break')) old.remove();
  // Icons beside the sidebar stand in one column (page-rail.js).
  if (row.classList.contains('rail')) return;
  const tabs = [...row.children].filter((each) => each.getAttribute('role') === 'tab');
  const style = getComputedStyle(row);
  const room = row.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
  if (tabs.length < 2 || room <= 0) return;
  row.classList.add('measuring');
  const widths = tabs.map((tab) => tab.getBoundingClientRect().width);
  row.classList.remove('measuring');
  const gap = parseFloat(style.columnGap) || 0;
  const span = (from, to) => widths.slice(from, to).reduce((sum, width) => sum + width, 0) + gap * (to - from - 1);
  const count = tabs.length;
  // widest[k][i]: the narrowest the widest row can be with the first i
  // tabs on k rows; cut[k][i]: where its last row starts.
  const widest = [Array.from({ length: count + 1 }, (_, i) => (i === 0 ? 0 : Infinity))];
  const cut = [[]];
  for (let rows = 1; rows <= count; rows += 1) {
    widest.push(Array(count + 1).fill(Infinity));
    cut.push(Array(count + 1).fill(0));
    for (let i = 1; i <= count; i += 1) {
      for (let from = rows - 1; from < i; from += 1) {
        const worst = Math.max(widest[rows - 1][from], span(from, i));
        if (worst < widest[rows][i]) { widest[rows][i] = worst; cut[rows][i] = from; }
      }
    }
    if (widest[rows][count] > room + 0.5 && rows < count) continue;
    const starts = [];
    for (let k = rows, i = count; k > 1; k -= 1) { i = cut[k][i]; starts.push(i); }
    for (const at of starts) {
      const mark = el('span', { className: 'tab-break' });
      mark.setAttribute('aria-hidden', 'true');
      tabs[at].before(mark);
    }
    return;
  }
}

function openSettingsPage(book, title, { focus = false } = {}) {
  if (title !== book.page) book.peek = null;
  book.page = title;
  if (state.project) kept(state.project.id)[`${book.kind}Page`] = title;
  showSettingsPage(book);
  if (focus) {
    const tab = [...$(`${book.prefix}-tabs`).querySelectorAll('[role="tab"]')].find((each) => each.dataset.page === title);
    if (tab) tab.focus();
  }
}

// ---- whose process: the plate's, or one nozzle's ----

const nozzleTiles = () => (state.settled && state.settled.nozzles && state.settled.nozzles.tiles) || [];

// The nozzle whose process is shown, from 1; 0 for the plate's.
function shownTool() {
  const picked = (state.project && kept(state.project.id).tool) || 0;
  return picked <= nozzleTiles().length && nozzleTiles().length > 1 ? picked : 0;
}

// Whether a nozzle has a process of its own, or changes to it.
const ownTool = (tile) => tile.edited || Boolean(tile.process && tile.process.chosen);
const toolsMixed = () => Boolean(state.settled && state.settled.nozzles && state.settled.nozzles.mixed);

// Whether the nozzles are shown one by one: opened, or told apart already.
function toolsOpen() {
  return toolsMixed() || nozzleTiles().some(ownTool) || shownTool() > 0
    || Boolean(state.project && kept(state.project.id).toolsOpen);
}

async function pickTool(tool) {
  // A value typed just before the click is set first, where it was typed.
  await processPages.setting;
  if (!state.project) return;
  Object.assign(kept(state.project.id), { tool, toolsOpen: true });
  await showSettings(processPages);
}

// Every nozzle on the plate's process again, or the one picked for its
// size, once that is said yes to: what is changed for single nozzles goes.
async function resetTools() {
  const mixed = toolsMixed();
  const id = activeId();
  if (!mixed && !nozzleTiles().some(ownTool)) {
    // Nothing is set for one: only put away.
    Object.assign(kept(id), { tool: 0, toolsOpen: false });
    showNozzleProcesses();
    await showSettings(processPages);
    return;
  }
  const [title, text] = mixed ? [TOOL_WORDS.reset, TOOL_WORDS.resetAsk] : [TOOL_WORDS.one, TOOL_WORDS.oneAsk];
  if (!await confirmBox(title, text, t('Yes'), t('No')) || id !== activeId()) return;
  if (!mixed) Object.assign(kept(id), { tool: 0, toolsOpen: false });
  await nozzlesChanged(call('nozzle_processes_reset', { project: id }));
}

// The icon after the process's preset: the nozzles one by one, or, while
// they are shown, one process for all of them again.
async function perNozzle() {
  if (toolsOpen()) return resetTools();
  kept(state.project.id).toolsOpen = true;
  showNozzleProcesses();
  showTools(processPages);
}

// The plate and the printer's nozzles over the pages, once the icon after
// the preset has opened them, or something is set for one of them. The
// icon goes where the nozzles are of two sizes: they always stand there.
function showTools(book) {
  if (book.prefix !== 'process') return;
  const box = $('process-tools');
  const tiles = nozzleTiles();
  const several = book.kind === 'process' && tiles.length > 1;
  const open = several && toolsOpen();
  const icon = $('process-per-nozzle');
  icon.hidden = !several || toolsMixed();
  icon.setAttribute('aria-pressed', String(open));
  icon.title = open ? `${TOOL_WORDS.one}\n${TOOL_WORDS.oneTip}` : `${TOOL_WORDS.title}\n${TOOL_WORDS.about}`;
  icon.setAttribute('aria-label', TOOL_WORDS.title);
  box.hidden = !open;
  if (box.hidden) {
    // Put away from its own button: the keys go back to the icon.
    if (several && box.contains(document.activeElement)) icon.focus();
    box.replaceChildren();
    return;
  }
  const tool = shownTool();
  const mixed = toolsMixed();
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.pick : null;
  const parts = [];
  const chip = (pick, words, title, set) => {
    const node = el('button', { type: 'button', title }, ...words);
    node.dataset.pick = pick;
    node.setAttribute('aria-pressed', String(tool === pick));
    node.classList.toggle('set', set);
    node.addEventListener('click', () => { if (tool !== pick) attempt(() => pickTool(pick)); });
    return node;
  };
  const chips = el('div', { className: 'joined segmented' },
    chip(0, [TOOL_WORDS.plate], TOOL_WORDS.shared, false),
    ...tiles.map((tile, index) => {
      const about = [`${tile.name}: ${tile.size} mm, ${flowName(tile.flow)}`, (tile.process && tile.process.name) || t("The plate's process")];
      if (tile.filaments.length) about.push(fmt(t('Filaments on this nozzle: %s'), tile.filaments.join(', ')));
      if (tile.edited) about.push(TOOL_WORDS.changed);
      const words = mixed ? [`${tile.label} `, el('small', { textContent: tile.size })] : [tile.label];
      return chip(index + 1, words, about.join('\n'), ownTool(tile));
    }));
  chips.setAttribute('role', 'group');
  chips.setAttribute('aria-label', TOOL_WORDS.title);
  parts.push(chips);
  if (!mixed) {
    const one = el('button', { type: 'button', className: 'quiet', title: TOOL_WORDS.oneTip, textContent: TOOL_WORDS.one });
    one.dataset.pick = 'one';
    one.addEventListener('click', () => attempt(resetTools));
    parts.push(one);
  }
  const said = book.answer && book.answer.tool;
  if (said && said.nozzle === tool && (said.refused || said.shared_out)) {
    parts.push(el('p', { className: 'np-note warn', textContent: said.refused || TOOL_WORDS.sharedOut }));
  }
  box.replaceChildren(...parts);
  if (focused !== null) {
    const again = box.querySelector(`[data-pick="${focused}"]`) || box.querySelector('[aria-pressed="true"]') || box.querySelector('button');
    if (again) again.focus();
  }
}

// ---- whose speeds: the nozzle flows ----

// The pages with a value for each nozzle flow: "Speed", as the reference's
// selector is only over that one (Tab.cpp l.3881).
const FLOW_PAGE = 'Speed';

// What a call is to answer for: what was picked over the page, kept with
// the project. An item's pages have no "Both".
function flowArgs(book) {
  if (book.kind === 'filament' && state.project) return { flow: 'both', size: null, ...kept(state.project.id).filamentNozzles };
  if (!['process', 'item'].includes(book.kind) || !state.project) return {};
  const tool = book.kind === 'process' ? shownTool() : 0;
  if (tool) {
    // The flow the nozzle has, until another is picked.
    const own = nozzleTiles()[tool - 1].flow === 'High Flow' ? 'high_flow' : 'standard';
    return { tool, flow: (kept(state.project.id).toolFlows || {})[tool] || own };
  }
  const { flow = 'standard', nozzle = 1 } = kept(state.project.id).flows || {};
  return { flow: book.kind === 'item' && flow === 'both' ? 'standard' : flow, nozzle };
}

// The values a change is for: those the page shows now.
function shownFlow(book) {
  const nozzles = book.kind === 'filament' && book.answer && book.answer.nozzles;
  if (nozzles) return { flow: nozzles.flow, size: nozzles.size };
  const { flows = null, tool = null } = book.answer || {};
  return { ...(tool ? { tool: tool.nozzle } : {}), ...(flows ? { flow: flows.flow, nozzle: flows.nozzle } : {}) };
}

async function pickFlow(book, picked) {
  // A value typed just before the click is set first, where it was typed.
  await book.setting;
  if (!state.project) return;
  const mine = kept(state.project.id);
  const { tool, ...now } = flowArgs(book);
  if (book.kind === 'filament') mine.filamentNozzles = { ...now, ...picked };
  else if (tool) mine.toolFlows = { ...mine.toolFlows, [tool]: picked.flow || now.flow };
  else mine.flows = { ...now, ...picked };
  await showSettings(book);
}

// "Both" asks which values both flows are to have where they differ
// (Tab.cpp `enter_flow_variant_both`).
async function pickBoth(book) {
  await book.setting;
  const flows = book.answer && book.answer.flows;
  if (!flows || flows.flow === 'both') return;
  if (flows.differ) {
    const project = activeId();
    const picked = await confirmBox(FLOW_WORDS.differTitle, flows.nozzles.length ? FLOW_WORDS.differNozzle : FLOW_WORDS.differ, t('OK'), t('Cancel'), [FLOW_WORDS.useStandard, FLOW_WORDS.useHigh]);
    if (picked === null || project !== activeId()) return;
    await setSettings(book, { copy: picked === 0 ? 'standard' : 'high_flow' });
  }
  await pickFlow(book, { flow: 'both', nozzle: flows.nozzle });
}

async function copyToHigh(book) {
  await book.setting;
  const flows = book.answer && book.answer.flows;
  if (!flows || !flows.differ) return;
  const project = activeId();
  if (!await confirmBox(FLOW_WORDS.copy, FLOW_WORDS.overwrite, t('Yes'), t('No')) || project !== activeId()) return;
  await setSettings(book, { copy: 'standard' });
}

// "Edit nozzles separately" and "Link nozzles" (Tab.cpp
// `on_apply_nozzle_to_all`): linked, all take the values of the one shown.
// The same by nozzle size (`on_split_by_nozzle_size`); each starts at the
// first.
async function nozzlesApart(book, change) {
  await book.setting;
  await setSettings(book, change);
  if (Object.values(change)[0]) await pickFlow(book, { nozzle: 1 });
}

const COPY_ICON = 'M5.5,5.5h8v8h-8ZM10.5,5.5v-3h-8v8h3';

// The switch over a filament's pages: the values of one nozzle flow or of
// one nozzle size (Tab.cpp `TabFilament`), kept in its "Values per nozzle".
function showNozzles(book) {
  const box = $('preset-nozzles');
  const nozzles = book.kind === 'filament' && book.answer && book.answer.nozzles;
  box.hidden = !nozzles;
  if (!nozzles) { box.replaceChildren(); return; }
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.pick : null;
  const group = (label, choices) => {
    const node = el('div', { className: 'joined segmented' }, ...choices.map(({ pick, word, on, set, title, to }) => {
      const button = el('button', { type: 'button', title }, word);
      button.dataset.pick = pick;
      button.setAttribute('aria-pressed', String(on));
      button.classList.toggle('set', Boolean(set));
      button.addEventListener('click', () => { if (!on) attempt(() => pickFlow(book, to)); });
      return button;
    }));
    node.setAttribute('role', 'group');
    node.setAttribute('aria-label', label);
    node.title = label;
    return node;
  };
  const parts = [];
  if (nozzles.flows.length) {
    parts.push(group(FLOW_WORDS.filamentFlow, [
      { pick: 'both', word: FLOW_WORDS.both, on: nozzles.flow === 'both', title: FLOW_WORDS.filamentBothTip, to: { flow: 'both' } },
      ...nozzles.flows.map(({ flow, set }) => ({ pick: flow, word: FLOW_WORDS[flow], on: nozzles.flow === flow, set, title: FLOW_WORDS.filamentFlowTip, to: { flow } })),
    ]));
  }
  parts.push(group(FLOW_WORDS.size, [
    { pick: 'all', word: FLOW_WORDS.all, on: nozzles.size === null, title: FLOW_WORDS.allTip, to: { size: null } },
    ...nozzles.sizes.map(({ size, set }) => ({ pick: `s${size}`, word: String(size), on: nozzles.size === size, set, title: `${size} mm. ${FLOW_WORDS.sizeTip}`, to: { size } })),
  ]));
  box.replaceChildren(...parts);
  const again = focused && box.querySelector(`[data-pick="${focused}"]`);
  if (again) again.focus();
}

// The selector over the page, where the process has a value for each flow
// or nozzle.
function showFlows(book) {
  if (book.prefix !== 'process') { showNozzles(book); return; }
  const box = $('process-flows');
  const { separate = null, by_size: bySize = null } = book.answer || {};
  // A process with one value of each setting has nothing to pick from, but
  // its nozzles may be told apart.
  const flows = (book.answer && book.answer.flows) || ((separate || bySize) && { flows: [], nozzles: [] });
  const searching = $('process-search').value.trim() !== '';
  box.hidden = !flows || book.page !== FLOW_PAGE || searching;
  if (box.hidden) { box.replaceChildren(); return; }
  const colours = (state.project && state.project.colours) || [];
  // The keys stay on the button they were on when it is drawn anew.
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.pick : null;
  const button = (pick, word, { on, set, title, dots = [], act }) => {
    const node = el('button', { type: 'button', title }, word);
    node.dataset.pick = pick;
    node.setAttribute('aria-pressed', String(on));
    node.classList.toggle('set', Boolean(set));
    if (dots.length) {
      // Four at most, as the row is narrow; the title names them all.
      const row = el('span', { className: 'dots' }, ...dots.slice(0, dots.length > 4 ? 3 : 4).map((filament) => el('span', { style: `background:${/^#[0-9a-f]{6}/i.test(colours[filament - 1] || '') ? colours[filament - 1].slice(0, 7) : 'var(--text-3)'}` })));
      if (dots.length > 4) row.append(`+${dots.length - 3}`);
      row.setAttribute('aria-hidden', 'true');
      node.append(row);
    }
    node.addEventListener('click', () => { if (!on) attempt(act); });
    return node;
  };
  const group = (label, nodes) => {
    const node = el('div', { className: 'joined segmented' }, ...nodes);
    node.setAttribute('role', 'group');
    node.setAttribute('aria-label', label);
    return node;
  };
  const parts = [];
  if (flows.nozzles.length) {
    parts.push(group(flows.by_size ? FLOW_WORDS.size : FLOW_WORDS.nozzle, flows.nozzles.map((nozzle, index) => button(`n${index + 1}`, nozzle.label, {
      on: flows.nozzle === index + 1, set: nozzle.changed, title: flows.by_size ? FLOW_WORDS.processSizeTip : FLOW_WORDS.nozzleTip, act: () => pickFlow(book, { nozzle: index + 1 }),
    }))));
  }
  if (flows.flows.length > 1) {
    const item = book.kind === 'item';
    const nodes = flows.flows.map((each) => button(each.flow, FLOW_WORDS[each.flow], {
      on: flows.flow === each.flow,
      set: each.changed,
      dots: each.filaments,
      title: item ? '' : (each.filaments.length ? `${FLOW_WORDS.readers} ${each.filaments.join(', ')}` : flows.known ? FLOW_WORDS.noReaders : FLOW_WORDS.unknownReaders),
      act: () => pickFlow(book, { flow: each.flow }),
    }));
    if (!item) nodes.push(button('both', FLOW_WORDS.both, { on: flows.flow === 'both', title: FLOW_WORDS.bothTip, act: () => pickBoth(book) }));
    parts.push(group(FLOW_WORDS.label, nodes));
    if (!item && flows.flow === 'standard' && flows.nozzle === 1 && flows.differ) {
      const copy = el('button', { type: 'button', className: 'icon tool', title: FLOW_WORDS.copy, ariaLabel: FLOW_WORDS.copy }, svg(COPY_ICON));
      copy.dataset.pick = 'copy';
      copy.addEventListener('click', () => attempt(() => copyToHigh(book)));
      parts.push(copy);
    }
  }
  // One or the other: the button for the other says why it is off.
  const notes = [];
  for (const [pick, said, words] of [
    ['separate', separate, [FLOW_WORDS.separate, FLOW_WORDS.separateTip, FLOW_WORDS.link, FLOW_WORDS.linkTip]],
    ['by_size', bySize, [FLOW_WORDS.bySize, FLOW_WORDS.bySizeTip, FLOW_WORDS.linkSizes, FLOW_WORDS.linkSizesTip]],
  ]) {
    if (!said) continue;
    const { on, refused } = said;
    const [word, title] = on ? words.slice(2) : words;
    const apart = el('button', { type: 'button', className: 'quiet', title: refused || title, disabled: Boolean(refused) }, word);
    apart.dataset.pick = pick;
    apart.addEventListener('click', () => attempt(() => nozzlesApart(book, { [pick]: !on })));
    parts.push(apart);
    notes.push(...(said.notes || [said.note]).filter(Boolean));
  }
  parts.push(...notes.map((note) => el('p', { className: 'np-note' }, note)));
  box.replaceChildren(...parts);
  if (focused) {
    const again = box.querySelector(`[data-pick="${focused}"]`) || box.querySelector('[aria-pressed="true"]');
    if (again) again.focus();
  }
}

// ---- what holds for the project shown ----

// Answers are numbered as they are asked for; one that comes back after
// a later one has been taken is out of date and is let go.
function takeAnswer(book, answer, asked) {
  if (asked < book.taken) return false;
  book.taken = asked;
  for (const list of ['hidden', 'off', 'unread']) answer[list] = new Set(answer[list]);
  book.answer = answer;
  // "Both" ends where the flows' values part (given back, undone).
  const { flows: picked, toolFlows } = (state.project && kept(state.project.id)) || {};
  if (book.kind === 'process' && answer.flows) {
    const tool = answer.tool && answer.tool.nozzle;
    if (tool) { if (toolFlows && toolFlows[tool] === 'both') toolFlows[tool] = answer.flows.flow; }
    else if (picked && picked.flow === 'both') picked.flow = answer.flows.flow;
  }
  return true;
}

const askFor = (book) => {
  if (book.kind === 'process') return flowArgs(book);
  if (book.kind === 'item') return { ...itemArgs(book.item), ...flowArgs(book) };
  return { kind: book.kind, ...(book.kind === 'filament' ? { filament: book.filament, ...flowArgs(book) } : {}) };
};
const askCall = (book) => ({ process: 'process', item: 'item_settings' }[book.kind] || 'settings');

// Asks what holds for the project shown and shows the page it was on.
async function showSettings(book) {
  const project = state.project;
  const asked = ++book.asked;
  const [, answer] = await Promise.all([loadPages(book), call(askCall(book), { project: project.id, ...askFor(book) })]);
  if (project.id !== activeId() || !takeAnswer(book, answer, asked)) return;
  book.page = kept(project.id)[`${book.kind}Page`] || book.page;
  // Another preset under what was set by hand: said as the reference says
  // it when a change of printer carries the process settings over (Tab.cpp
  // `select_preset`; the sentence is the session's).
  const whose = `${project.id}:${book.filament}`;
  const before = book.seen.get(whose);
  // (A change of the preset itself is said by Presets.beforeLeaving.)
  const another = before !== undefined && before !== answer.name && before;
  if (book.kind === 'process') carried.hold(project.id, answer.taken, another);
  else if (another && answer.changed > 0) {
    const n = answer.changed;
    if (book.kind === 'filament') {
      say(n === 1 ? fmt(t('Kept 1 modified filament setting from "%1%" (revertable).'), before)
        : fmt(t('Kept %1% modified filament settings from "%2%" (revertable).'), n, before));
    } else {
      say(fmt(t('Kept %1% modified settings from "%2%" (revertable).'), n, before));
    }
  }
  book.seen.set(whose, answer.name);
  showSettingsPage(book);
  showSettingsSearch(book);
}

// The sidebar's process pages, with the rest of the sidebar; and the
// panel, when one is open, with them.
async function showProcess() {
  // "Objects": the settings of what is selected (objsettings.js).
  if (objectsMode.on) await showItemSettings();
  else {
    showModeHead(null);
    $('process-search').hidden = false;
    await showSettings(processPages);
  }
  if (presetPanel.book) await showPresetPanel();
}

// Makes a call that sets an option, and puts what the session asks before
// it does: the settings that need one another ("Change these settings
// automatically?", settings/needs.rs). The same call is made again with
// one answer more, until there is nothing left to ask. Nothing is changed
// until then; none when the project was left meanwhile.
async function answered(ask) {
  const project = activeId();
  const answers = [];
  for (;;) {
    const answer = await ask(answers);
    if (project !== activeId()) return null;
    if (!answer || !answer.question) return answer;
    const { title, text, yes, no } = answer.question;
    // One without a No only tells what is changed.
    const said = no ? await confirmBox(title, text, yes, no) : await inform(title, text).then(() => true);
    if (project !== activeId()) return null;
    answers.push(said ? 'yes' : 'no');
  }
}

// Sets an option over the preset, gives it back (value null), or gives
// all of them back (`reset`); then shows what came of it. The slices made
// before go, as with anything else the project is sliced with.
function setSettings(book, args) {
  const set = putSettings(book, { ...args, ...shownFlow(book) });
  // What waits for it (`pickFlow`) is not stopped by a value refused.
  book.setting = set.catch(() => {});
  return set;
}

async function putSettings(book, args) {
  if (book.kind === 'item') { await itemSet(book, args); return; }
  const project = state.project;
  const asked = ++book.asked;
  const answer = await answered((answers) => (book.kind === 'process'
    ? call('process_set', { project: project.id, simple: !settingsMode.advanced, ...args, answers })
    : call('settings_set', { project: project.id, ...askFor(book), ...args, answers })));
  if (answer) await settingsPut(book, answer, asked);
}

// Shows what came of a change to the settings: the pages, the lists'
// marks, the bed.
async function settingsPut(book, answer, asked) {
  if (takeAnswer(book, answer, asked)) {
    showSettingsPage(book);
    showSettingsSearch(book);
    if (book !== processPages) showPresetHead();
  }
  // Before the project is read: it may take a nozzle's process off.
  await refreshNozzleProcesses();
  const before = sidebarOf(state.project);
  state.project = await call('project', { project: state.project.id });
  // Another number of extruders, or a nozzle of another size: the sidebar
  // has the nozzles, and a filament more for each that came.
  if (book === printerPages && sidebarOf(state.project) !== before) await showSidebar();
  refreshHeld();
  // The lists' "* " follows what is now set over each preset.
  Presets.refreshMarks();
  await showStage();
  window.EdgeGL.painter.settingsChanged();
  stage3d.wantOverhangs();
  await refreshStrip();
}

// ---- search ----

// Every word typed must be in an option's label, its group, its page or
// its name, capitals not counting.
function searchSettings(book, text) {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length || !book.data) return [];
  const found = [];
  for (const page of bookPages(book)) {
    for (const group of page.groups) {
      for (const line of group.lines) {
        for (const key of line.keys) {
          const option = book.data.options[key];
          if (!inMode(option)) continue;
          const hay = `${option.label} ${line.label || ''} ${key} ${key.replace(/_/g, ' ')} ${group.title} ${pageTitle(book, page.title)}`.toLowerCase();
          if (words.every((word) => hay.includes(word))) found.push({ key: nameIn(page, key), option, page: page.title, group: group.title, line: line.label });
        }
      }
    }
  }
  return found;
}

function showSettingsSearch(book) {
  const prefix = book.prefix;
  const box = $(`${prefix}-found`);
  const field = $(`${prefix}-search`);
  const text = field.value;
  const searching = text.trim() !== '';
  $(`${prefix}-tabs`).hidden = searching;
  $(`${prefix}-page`).hidden = searching;
  box.hidden = !searching;
  field.setAttribute('aria-expanded', String(searching));
  showFlows(book);
  if (!searching) { book.found = []; return; }
  const found = searchSettings(book, text);
  book.found = found;
  book.at = Math.min(book.at, Math.max(0, found.length - 1));
  const answer = book.answer;
  box.replaceChildren(...(found.length ? found.map((hit, index) => {
    const hidden = answer && answer.hidden.has(hit.key);
    const row = el('button', { type: 'button', className: 'found-row', id: `${prefix}-found-${index}` },
      el('span', { className: 'found-label', textContent: hit.line ? `${hit.line} ${hit.option.label}` : hit.option.label }),
      el('span', { className: 'found-where', textContent: `${pageTitle(book, hit.page)} › ${hit.group}` }),
      el('span', { className: 'found-key', textContent: baseKey(hit.key) }));
    row.setAttribute('role', 'option');
    row.setAttribute('aria-selected', String(index === book.at));
    if (hidden) {
      row.classList.add('away');
      row.title = 'Not shown with the settings as they are: it depends on another setting.';
    }
    row.addEventListener('click', () => jumpToSetting(book, hit));
    return row;
  }) : [el('p', { className: 'quiet', textContent: 'No setting matches.' })]));
  field.setAttribute('aria-activedescendant', found.length ? `${prefix}-found-${book.at}` : '');
}

// Opens the page an option is on and goes to its row.
function jumpToSetting(book, hit) {
  if (book.prefix === 'process') openSection('process');
  $(`${book.prefix}-search`).value = '';
  showSettingsSearch(book);
  openSettingsPage(book, hit.page);
  const row = book.rows.get(hit.key);
  if (!row) return;
  // Its group opened for the while, if it is folded.
  const group = (book.built.get(book.page) || { groups: [] }).groups.find((each) => each.lines.some((line) => line.rows.includes(row)));
  if (group && group.fold && !groupOpen(book, group)) {
    book.peek = group.key;
    showSettingsPage(book);
  }
  // An option the rules hide has no row to show: its group is gone to.
  const target = row.node.hidden ? row.node.closest('.opt-group') : row.node;
  const shownTarget = target && !target.hidden ? target : $(`${book.prefix}-page`);
  shownTarget.scrollIntoView({ block: 'center' });
  if (row.node.hidden) return;
  row.node.classList.remove('found');
  // Read again so the mark starts anew when the same row is gone to twice.
  void row.node.offsetWidth;
  row.node.classList.add('found');
  setTimeout(() => row.node.classList.remove('found'), 1600);
  const face = row.node.querySelector('.lb-trigger') || row.control.input;
  if (face && !row.control.input.disabled) face.focus({ preventScroll: true });
}

// ---- the panel: a filament's or the printer's pages ----

// The reference opens these in a window of their own ("Click to edit
// preset"; MainFrame.hpp `SettingsDialog`). Here it is one over the plate
// (float-window.js), which the sidebar and the plate stay in use beside.
let presetWindow = null;
async function openPresetPanel(kind, filament = 1) {
  const book = kind === 'filament' ? filamentPages : printerPages;
  if (book !== presetPanel.book) $('preset-search').value = '';
  book.filament = filament;
  // What opened the panel, not a swatch in it that moved to another
  // filament: the keys go back there when it is closed.
  if (!presetPanel.book) presetPanel.opener = document.activeElement;
  presetPanel.book = book;
  presetWindow.open();
  await showPresetPanel();
  $('preset-title').focus();
}

function closePresetPanel() {
  if (!presetPanel.book) return;
  presetPanel.book = null;
  presetWindow.close();
  const opener = presetPanel.opener;
  if (opener && opener.isConnected) opener.focus();
}

// The window's head: whose settings, over which preset, and the printer
// and the project's filaments to go to.
function showPresetHead() {
  const book = presetPanel.book;
  const answer = book && book.answer;
  if (!answer) return;
  const filament = book.kind === 'filament';
  $('preset-title').textContent = filament ? fmt(t('Filament %d'), book.filament) : t('Printer');
  const name = answer.name || (filament ? 'The project names no filament preset.' : 'The project names no printer.');
  $('preset-name').textContent = answer.source === 'project' ? `${name} (the project's own settings)` : name;
  // On a High Flow nozzle the values are the preset's for that flow.
  if (answer.reads) $('preset-name').prepend(`${answer.reads} · `);
  $('preset-name').title = $('preset-name').textContent;
  Presets.refreshSave();
  const colours = (state.project && state.project.colours) || [];
  const count = (state.project && state.project.filament_count) || 0;
  const printer = el('button', { type: 'button', className: 'of-printer', textContent: t('Printer') });
  printer.setAttribute('aria-pressed', String(!filament));
  printer.addEventListener('click', () => attempt(() => openPresetPanel('printer')));
  // The one that had the keys keeps them: the row is drawn anew.
  const row = $('preset-filaments');
  const had = row.contains(document.activeElement) ? [...row.children].indexOf(document.activeElement) : -1;
  row.hidden = false;
  row.replaceChildren(printer, ...Array.from({ length: count }, (_, index) => {
    const number = index + 1;
    const swatch = el('button', { type: 'button', className: 'swatch', textContent: String(number), title: fmt(t('Filament %d'), number) });
    swatch.setAttribute('aria-pressed', String(filament && number === book.filament));
    swatch.setAttribute('aria-label', fmt(t('Filament %d'), number));
    const colour = /^#[0-9a-f]{6}/i.test(colours[index] || '') ? colours[index].slice(0, 7) : null;
    if (colour) {
      swatch.style.background = colour;
      swatch.style.color = brightness(colour) > 0.55 ? '#1c2026' : '#ffffff';
    }
    swatch.addEventListener('click', () => attempt(() => openPresetPanel('filament', number)));
    return swatch;
  }));
  if (had >= 0 && row.children[had]) row.children[had].focus({ preventScroll: true });
}

// What holds for the panel's book, asked anew. A filament the project
// no longer has closes it.
async function showPresetPanel() {
  const book = presetPanel.book;
  if (!book || !state.project) return;
  if (book.kind === 'filament' && book.filament > state.project.filament_count) {
    closePresetPanel();
    return;
  }
  await showSettings(book);
  showPresetHead();
}

// The panel's save button and cog: the preset its pages are of, saved, renamed, deleted
// or compared (presets.js).
document.addEventListener('scripts-loaded', () => {
  const whose = () => ({
    kind: presetPanel.book ? presetPanel.book.kind : 'printer',
    filament: presetPanel.book ? presetPanel.book.filament : 1,
  });
  const save = Presets.saveButton(whose);
  save.id = 'preset-save';
  const cog = Presets.cogButton(whose);
  cog.id = 'preset-cog';
  $('preset-reset').before(save, cog);
});

// ---- wiring, once the page stands ----

function wireSettings(book) {
  const prefix = book.prefix;
  const search = $(`${prefix}-search`);
  const current = () => (prefix === 'preset' ? presetPanel.book : (book === processPages ? processBook() : book));
  // A group opened by the last search is put back as it was.
  const unpeek = (each) => {
    if (!each.peek) return;
    each.peek = null;
    showSettingsPage(each);
  };
  search.addEventListener('input', () => { const each = current(); if (!each) return; each.at = 0; unpeek(each); showSettingsSearch(each); });
  search.addEventListener('keydown', (event) => {
    const each = current();
    if (!each) return;
    const found = each.found;
    if (event.key === 'Escape' && search.value) {
      search.value = '';
      unpeek(each);
      showSettingsSearch(each);
      event.preventDefault();
      event.stopPropagation();
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      if (!found.length) return;
      each.at = (each.at + (event.key === 'ArrowDown' ? 1 : found.length - 1)) % found.length;
      showSettingsSearch(each);
      const row = $(`${prefix}-found-${each.at}`);
      if (row) row.scrollIntoView({ block: 'nearest' });
      event.preventDefault();
    } else if (event.key === 'Enter' && found.length) {
      jumpToSetting(each, found[each.at]);
      event.preventDefault();
    }
  });
  // The tabs take the arrows, as a row of tabs does.
  $(`${prefix}-tabs`).addEventListener('keydown', (event) => {
    const each = current();
    if (!each) return;
    // In reading order, across the rows.
    const pages = [...$(`${prefix}-tabs`).querySelectorAll('[role="tab"]')].map((tab) => tab.dataset.page);
    const at = pages.indexOf(each.page);
    let to = -1;
    if (event.key === 'ArrowRight' || (event.key === 'ArrowDown' && PageRail.on)) to = (at + 1) % pages.length;
    else if (event.key === 'ArrowLeft' || (event.key === 'ArrowUp' && PageRail.on)) to = (at + pages.length - 1) % pages.length;
    else if (event.key === 'Home') to = 0;
    else if (event.key === 'End') to = pages.length - 1;
    if (to < 0 || !pages.length) return;
    event.preventDefault();
    openSettingsPage(each, pages[to], { focus: true });
  });
  // "Expand all" / "Collapse all": the groups of the page shown.
  $(`${prefix}-expand`).addEventListener('click', () => { const each = current(); if (each) foldGroups(each, shownGroups(each), true); });
  $(`${prefix}-collapse`).addEventListener('click', () => { const each = current(); if (each) foldGroups(each, shownGroups(each), false); });
  $(`${prefix}-reset`).addEventListener('click', () => attempt(async () => {
    const each = current();
    if (!each) return;
    await setSettings(each, { reset: true });
    say('');
  }));
}

// Once every script of the page has run (i18n.js loads them).
document.addEventListener('scripts-loaded', () => {
  Prefs.onChange((values) => {
    const develop = values.developer_mode === 'true';
    if (develop === Boolean(settingsMode.develop)) return;
    settingsMode.develop = develop;
    for (const book of [processBook(), presetPanel.book]) {
      if (book) { showSettingsPage(book); showSettingsSearch(book); }
    }
  });
  for (const id of ['process-advanced', 'preset-advanced']) {
    $(id).addEventListener('change', () => {
      settingsMode.advanced = $(id).checked;
      for (const other of ['process-advanced', 'preset-advanced']) $(other).checked = settingsMode.advanced;
      remembered.set('process.advanced', settingsMode.advanced ? '1' : '0');
      for (const book of [processBook(), presetPanel.book]) {
        if (!book) continue;
        showSettingsPage(book);
        showSettingsSearch(book);
      }
    });
  }
  wireSettings(processPages);
  wireSettings(filamentPages);
  presetWindow = floatWindow({
    node: $('preset-panel'),
    head: $('preset-head'),
    title: $('preset-title'),
    key: 'window.preset',
    least: [360, 260],
    // Beside the sidebar the first time, and wider than it: these pages
    // hold boxes of G-code.
    usual: (wide, high) => {
      const beside = $('stage').offsetLeft + 12;
      return [beside, 12, Math.min(480, wide - beside - 12), Math.min(760, high - 24)];
    },
  });
  $('preset-close').addEventListener('click', closePresetPanel);
  $('preset-panel').addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && !event.defaultPrevented && !event.target.closest('.lb, textarea')) {
      event.preventDefault();
      closePresetPanel();
    }
  });
  // The printer's cog opens a menu (PresetComboBoxes.cpp `show_edit_menu` l.1498): its settings,
  // and "Add/Remove presets", the guide's printer page alone.
  $('printer-edit').addEventListener('click', (event) => {
    const box = event.currentTarget.getBoundingClientRect();
    showMenu(box.left, box.bottom + 4, [
      [t('Edit preset'), () => attempt(() => openPresetPanel('printer'))],
      [t('Add/Remove presets'), () => attempt(openPrinterSelection)],
    ]);
  });
});
