'use strict';

// "Costs" (CostsDialog.cpp): the person's own price of every filament and
// rate of every printer, and what a project is sold for, its fees and its
// markup; "Set my price" and "Set my rate" beside a preset's own; and the
// line there that says which applies. What is kept, and what applies, is
// the session's (src/api/costs/): the page draws it and reads what is typed.
//
// The reference types an amount into a cell or into a window of its own
// ("Set price..."), and takes one away with "Clear"; here every row has its
// field, and one that is emptied or cleared goes back to the preset's.
//
// Loaded before app.js, whose helpers it uses when it runs, as costs.js.

/* global call, t, fmt, el, $, attempt, say, modal, confirmBox, listbox, state, activeId, applyListing, showProject,
   showLegend, Costs, Prefs, processPages, filamentPages, printerPages */

const CostsWindow = (() => {
  const PAGES = ['filaments', 'machines', 'project'];
  const symbol = () => Prefs.get('cost_currency_symbol') ?? '$';

  // An amount as it is typed: null for none, NaN for what is no amount
  // (`parse_money`): with or without the currency and the unit, and with a
  // comma for the point.
  function parse(text) {
    let rest = text.trim();
    if (symbol() && rest.startsWith(symbol())) rest = rest.slice(symbol().length);
    if (symbol() && rest.endsWith(symbol())) rest = rest.slice(0, -symbol().length);
    rest = rest.trim().replace(/\s*(\/\s*(kg|h)|%|h)$/i, '').trim();
    if (rest === '') return null;
    if (!/^\d*[.,]?\d*$/.test(rest) || !/\d/.test(rest)) return NaN;
    return Number(rest.replace(',', '.'));
  }
  const typed = (value) => (value === null || value === undefined ? '' : String(Math.round(value * 1e6) / 1e6));

  // A field for an amount, marked while what is in it is none: `text` is
  // what was typed when the value is NaN.
  function amountField(value, label, changed, text = '') {
    const input = el('input', { type: 'text', inputMode: 'decimal', className: 'cost-amount', value: Number.isNaN(value) ? text : typed(value), autocomplete: 'off', spellcheck: false });
    input.setAttribute('aria-label', label);
    const mark = (wrong) => {
      input.setAttribute('aria-invalid', String(wrong));
      input.title = wrong ? t('Enter an amount of 0 or more, for example 23.50, or leave it empty to use the preset\'s value.') : '';
    };
    mark(Number.isNaN(value));
    input.addEventListener('input', () => {
      const now = parse(input.value);
      mark(Number.isNaN(now));
      changed(now, input.value);
    });
    // An amount half typed is no reason for Enter to close the window.
    input.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); input.blur(); } });
    return input;
  }

  // What the window holds while it is open.
  let data = null;
  let page = 'filaments';
  const chosen = { filaments: { all: false, mine: false, text: '' }, machines: { all: false, mine: false, text: '' } };

  // ---- the tables ----

  const WORDS = {
    filaments: {
      unit: '/kg',
      find: 'Search vendor, filament or type',
      all: 'Show all installed filaments',
      allTip: 'Off: only the filaments you picked for your printers, and the ones with a price of yours.',
      mine: 'Only my prices',
      heads: ['Vendor', 'Filament', 'Type', 'Preset Price', 'Your Price', 'Applied Price'],
      clearAll: 'Remove every filament price of yours? Slicing goes back to the presets\' prices.',
    },
    machines: {
      unit: '/h',
      find: 'Search vendor or model',
      all: 'Show all installed printers',
      allTip: 'Off: only the printers you added, and the ones with a rate of yours.',
      mine: 'Only my rates',
      heads: ['Vendor', 'Model', 'Preset Time Cost', 'Your Rate', 'Applied Rate'],
      clearAll: 'Remove every machine rate of yours, the default rate included? Slicing goes back to the presets\' time cost.',
    },
  };

  const has = (row) => row.now !== null;

  function shownRows(kind) {
    const { all, mine, text } = chosen[kind];
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    return data[kind].filter((row) => {
      if (mine ? !has(row) && row.yours === null : !(all || row.visible || has(row) || row.yours !== null)) return false;
      const said = `${row.maker} ${row.vendor} ${row.name} ${row.type} ${row.preset || ''}`.toLowerCase();
      return words.every((word) => said.includes(word));
    });
  }

  function presetText(row, unit) {
    if (row.least === null) return '-';
    const low = Costs.money(row.least);
    const high = Costs.money(row.most);
    return low === high ? `${low}${unit}` : `${low} - ${high}${unit}`;
  }

  function appliedText(kind, row, unit) {
    if (Number.isNaN(row.now)) return t('not a number');
    if (has(row)) return `${Costs.money(row.now)}${unit}`;
    if (kind === 'machines' && data.rate.now !== null && !Number.isNaN(data.rate.now)) return `${Costs.money(data.rate.now)}${unit}`;
    return presetText(row, unit);
  }

  function nameOf(row) {
    if (row.preset) return [row.preset, t('(this preset only)')];
    if (row.presets === 0) return [row.name, t('(not installed)')];
    return [row.name, row.presets > 1 ? fmt(t('(%1% presets)'), row.presets) : ''];
  }

  function tableRow(kind, row) {
    const { unit, heads } = WORDS[kind];
    const [name, more] = nameOf(row);
    const applied = el('td', { className: 'num' });
    const clear = el('button', { type: 'button', className: 'icon cost-clear', textContent: '×', title: t('Remove your value from the selected row: the preset\'s value applies again') });
    clear.setAttribute('aria-label', `${t('Clear')}: ${name}`);
    const show = () => {
      applied.textContent = appliedText(kind, row, unit);
      applied.classList.toggle('cost-own', has(row) && !Number.isNaN(row.now));
      clear.style.visibility = has(row) ? '' : 'hidden';
    };
    const input = amountField(row.now, `${t(heads[heads.length - 2])}: ${name}`, (now, text) => { row.now = now; row.text = text; show(); }, row.text);
    clear.addEventListener('click', () => { input.value = ''; row.now = null; input.setAttribute('aria-invalid', 'false'); show(); input.focus(); });
    show();
    row.show = show;
    return el('tr', {},
      el('td', { textContent: row.maker || '-', title: row.maker }),
      el('td', { title: more ? `${name} ${more}` : name }, name, ...(more ? [el('span', { className: 'quiet', textContent: ` ${more}` })] : [])),
      ...(kind === 'filaments' ? [el('td', { textContent: row.type || '-' })] : []),
      el('td', { className: 'num', textContent: presetText(row, unit) }),
      el('td', { className: 'cost-yours' }, el('span', {}, input, clear)),
      applied);
  }

  function drawRows(kind) {
    const rows = shownRows(kind);
    $('costs-rows').replaceChildren(...rows.map((row) => tableRow(kind, row)));
    $('costs-none').hidden = rows.length > 0;
  }

  function checkbox(label, checked, changed, tip = '') {
    const box = el('input', { type: 'checkbox', checked });
    box.addEventListener('change', () => changed(box.checked));
    return el('label', { className: 'check', title: tip }, box, ` ${label}`);
  }

  function drawTable(kind) {
    const words = WORDS[kind];
    const picked = chosen[kind];
    const find = el('input', { type: 'search', placeholder: t(words.find), value: picked.text, autocomplete: 'off', spellcheck: false });
    find.setAttribute('aria-label', t(words.find));
    find.addEventListener('input', () => { picked.text = find.value.trim(); drawRows(kind); });
    const bar = el('div', { className: 'costs-bar' }, find,
      checkbox(t(words.all), picked.all, (on) => { picked.all = on; drawRows(kind); }, t(words.allTip)),
      checkbox(t(words.mine), picked.mine, (on) => { picked.mine = on; drawRows(kind); }));
    const table = el('table', { className: `data-table costs-${kind}` },
      el('thead', {}, el('tr', {}, ...words.heads.map((name, at) => el('th', { className: at >= words.heads.length - 3 ? 'num' : '', textContent: t(name) })))),
      el('tbody', { id: 'costs-rows' }));
    const foot = el('div', { className: 'costs-bar' });
    if (kind === 'machines') {
      const tip = t('Used for every printer that has no rate of yours (model or preset), over the preset\'s time cost. Leave it empty to use the presets\' time cost.');
      const input = amountField(data.rate.now, t('Default rate for every printer without a rate of yours'), (now, text) => {
        data.rate.now = now;
        data.rate.text = text;
        for (const row of data.machines) if (row.show) row.show();
      }, data.rate.text);
      input.placeholder = t('none');
      foot.append(el('label', { className: 'grow costs-default', title: tip }, `${t('Default rate for every printer without a rate of yours')} `, input, el('span', { className: 'quiet', textContent: ' /h' })));
    } else foot.append(el('span', { className: 'grow' }));
    const clear = el('button', { type: 'button', textContent: t('Clear all') });
    clear.addEventListener('click', () => attempt(async () => {
      const any = data[kind].some(has) || (kind === 'machines' && data.rate.now !== null);
      if (!any || !await confirmBox(t('Costs'), t(words.clearAll), t('Yes'), t('No'))) return;
      for (const row of data[kind]) row.now = null;
      if (kind === 'machines') data.rate.now = null;
      draw();
    }));
    foot.append(clear);
    $('costs-body').replaceChildren(bar, el('div', { className: 'costs-scroll' }, table, el('p', { id: 'costs-none', className: 'quiet', textContent: t('No matches') })), foot);
    drawRows(kind);
  }

  // ---- the project's fees and markup ----

  const FEES = [
    ['markup', 'Markup', 'Percent: a markup on cost, 100% doubles it (a margin on the price is markup / (100 + markup)). Of material: only the filament is marked up. Of total cost: material, machine time and every fee below.\nFlat: a fixed amount added once per plate.'],
    ['assembly_hours', 'Assembly time per plate', 'Hours of work (removing supports, assembly, finishing) charged for each plate.'],
    ['assembly_rate_per_h', 'Assembly rate', 'What an hour of that work is charged.'],
    ['fee_per_object', 'Fee per object', 'Charged for every object on the plate: every printable copy counts, so 4 copies of a part pay it 4 times.'],
    ['fee_per_part', 'Fee per part', 'Charged for every part of every object on the plate. Only model parts count: modifiers, negative parts, support blockers and enforcers do not.'],
    ['fee_per_plate', 'Setup fee per plate', 'Charged once for each plate (preparing the printer, the bed, the job).'],
    ['packaging_per_plate', 'Packaging per plate', 'Charged once for each plate. A project of 3 plates pays it 3 times.'],
  ];

  function feeText(key, value) {
    if (key === 'markup') return value.value > 0 ? Costs.markupOf({ markup: value }, 2) : t('none');
    if (key === 'assembly_hours') return `${Costs.plain(value)} h`;
    return `${Costs.money(value)}${key === 'assembly_rate_per_h' ? '/h' : ''}`;
  }
  const feeWrong = (value) => Number.isNaN(typeof value === 'object' ? value.value : value);

  function feeRow([key, name, tip]) {
    const fee = data.fees[key];
    const markup = key === 'markup';
    const id = `cost-fee-${key}`;
    const applied = el('td', { className: 'num' });
    const box = el('input', { type: 'checkbox', checked: !fee.own });
    box.setAttribute('aria-label', `${t('Use Default')}: ${t(name)}`);
    // Empty is 0 here: a project that has its own fee has one.
    const value = () => (fee.own ? fee.now : data.usual[key]);
    const input = amountField(markup ? value().value : value(), t(name), (now, text) => {
      fee.text = text;
      const amount = now === null ? 0 : now;
      fee.now = markup ? { ...fee.now, value: amount } : amount;
      show();
    }, fee.text);
    input.id = id;
    const selects = markup ? [
      ['type', [['percent', 'Percent'], ['flat', 'Flat per plate']]],
      ['basis', [['material', 'of material'], ['overall', 'of total cost']]],
    ].map(([field, options]) => {
      const select = el('select');
      select.setAttribute('aria-label', `${t(name)}: ${t(options[0][1])}, ${t(options[1][1])}`);
      select.append(...options.map(([key, label]) => new Option(t(label), key)));
      select.value = value()[field];
      select.addEventListener('change', () => { fee.now = { ...fee.now, [field]: select.value }; show(); });
      return { field, select };
    }) : [];
    const show = () => {
      applied.textContent = feeWrong(value()) ? t('not a number') : feeText(key, value());
      applied.classList.toggle('cost-own', fee.own);
      input.disabled = !fee.own;
      for (const { field, select } of selects) select.disabled = !fee.own || (field === 'basis' && value().type === 'flat');
    };
    box.addEventListener('change', () => { fee.own = !box.checked; draw(); $('costs-body').querySelector(`#${id}`).focus(); });
    const row = el('tr', { title: t(tip) },
      el('td', {}, el('label', { htmlFor: id, textContent: `${t(name)}${key === 'assembly_hours' ? ' (h)' : ''}` })),
      el('td', { className: 'check' }, box),
      el('td', { className: 'num', textContent: feeText(key, data.usual[key]) }),
      el('td', { className: 'cost-yours' }, el('span', {}, ...selects.map(({ select }) => select), input)),
      applied);
    for (const one of selects) one.list = listbox(one.select, { bare: true });
    show();
    return row;
  }

  function drawProject() {
    const table = el('table', { className: 'data-table costs-project' },
      el('thead', {}, el('tr', {}, ...['Description', 'Use Default', 'Default Cost', 'This Project', 'Applied Cost'].map((name, at) => el('th', { className: at > 1 ? 'num' : '', textContent: t(name) })))),
      el('tbody', {}, ...FEES.map(feeRow)));
    const save = el('button', { type: 'button', textContent: t('Save New Defaults'), title: t('Make the Applied Cost values your defaults, for every project that does not set its own.') });
    save.addEventListener('click', () => {
      if (feesWrong()) return;
      for (const [key] of FEES) if (data.fees[key].own) data.usual[key] = data.fees[key].now;
      draw();
    });
    $('costs-body').replaceChildren(el('div', { className: 'costs-scroll' }, table), el('div', { className: 'costs-bar' }, el('span', { className: 'grow' }), save));
  }

  // Says the first fee that is no amount, and goes to it.
  function feesWrong() {
    const wrong = FEES.find(([key]) => data.fees[key].own && feeWrong(data.fees[key].now));
    if (!wrong) return false;
    page = 'project';
    draw();
    const field = $(`cost-fee-${wrong[0]}`);
    trouble(fmt(t('%1%: "%2%" is not a number of 0 or more.'), t(wrong[1]), data.fees[wrong[0]].text));
    field.focus();
    return true;
  }

  // ---- the window ----

  function trouble(text) {
    $('costs-trouble').textContent = text;
    $('costs-trouble').hidden = !text;
  }

  function draw() {
    trouble('');
    for (const name of PAGES) {
      const tab = $(`costs-tab-${name}`);
      tab.setAttribute('aria-selected', String(name === page));
      tab.tabIndex = name === page ? 0 : -1;
    }
    $('costs-body').setAttribute('aria-labelledby', `costs-tab-${page}`);
    if (page === 'project') drawProject(); else drawTable(page);
  }

  // What was changed, as `costs_save` takes it; none while something typed
  // is no amount, which is shown.
  function changes() {
    const wrong = t('Enter an amount of 0 or more, for example 23.50, or leave it empty to use the preset\'s value.');
    const out = {};
    for (const kind of ['filaments', 'machines']) {
      const rows = data[kind].filter((row) => !Object.is(row.now, row.yours));
      if (rows.some((row) => Number.isNaN(row.now)) || (kind === 'machines' && Number.isNaN(data.rate.now))) {
        page = kind;
        draw();
        trouble(wrong);
        return null;
      }
      if (rows.length) out[kind] = rows.map(({ vendor, type, name, preset, now }) => ({ vendor, type, name, preset, amount: now }));
    }
    if (feesWrong()) return null;
    if (data.rate.now !== data.rate.was) out.default_rate = data.rate.now;
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    if (!same(data.usual, data.was.pricing)) out.pricing = data.usual;
    const own = {};
    for (const [key] of FEES) {
      const fee = data.fees[key];
      const before = data.was.own[key];
      if (fee.own ? !same(fee.now, before) : before !== undefined) own[key] = fee.own ? fee.now : null;
    }
    if (Object.keys(own).length) out.own = own;
    return out;
  }

  // What is shown of costs anywhere is drawn anew.
  async function changed(answer) {
    if (answer.failed) say(answer.failed, true);
    for (const mine of state.kept.values()) mine.summaries.clear();
    await applyListing(answer);
    await showProject();
    for (const book of [filamentPages, printerPages]) note(book);
  }

  async function show(at = 'filaments') {
    if ($('costs-dialog').open) return;
    const project = activeId();
    const answer = await call('costs', { project });
    page = at;
    data = {
      ...answer,
      was: answer,
      rate: { was: answer.default_rate, now: answer.default_rate },
      usual: { ...answer.pricing },
      fees: Object.fromEntries(FEES.map(([key]) => [key, { own: key in answer.own, now: answer.own[key] ?? answer.pricing[key] }])),
    };
    for (const kind of ['filaments', 'machines']) {
      for (const row of data[kind]) row.now = row.yours;
      Object.assign(chosen[kind], { mine: false, text: '' });
    }
    draw();
    if (answer.trouble) trouble(answer.trouble);
    const dialog = $('costs-dialog');
    if (!await modal(dialog)) { data = null; return; }
    const { args } = data;
    data = null;
    if (Object.keys(args).length) await changed(await call('costs_save', { project, ...args }));
  }

  // ---- one preset's price or rate ----

  // "Set my price", "Set my rate" (ScopedValueDialog): for the filament or
  // the model, and for the preset alone.
  async function setOne(kind, filament) {
    const args = { project: activeId(), kind, filament };
    const known = await call('cost_of', args);
    const price = kind === 'filament';
    $('cost-one-title').textContent = price ? t('Your filament price') : t('Your machine rate');
    $('cost-one-note').textContent = known.note;
    const unit = price ? '/kg' : '/h';
    const fields = [
      { alone: false, label: known.all_label, was: known.all, off: !known.all_possible },
      { alone: true, label: known.preset_label, was: known.preset_only, off: false },
    ].map((one) => {
      const field = { ...one, now: one.was };
      field.input = amountField(one.was, one.label, (now) => { field.now = now; });
      field.input.disabled = one.off;
      field.input.placeholder = fmt(t('preset value %1%'), Costs.money(known.preset));
      return field;
    });
    $('cost-one-fields').replaceChildren(...fields.map(({ label, input }) => el('label', { className: 'cost-one-field' }, el('span', { textContent: label }), el('span', { className: 'unit' }, input, ` ${unit}`))));
    $('cost-one-trouble').hidden = true;
    const ready = () => {
      const wrong = fields.find((field) => Number.isNaN(field.now));
      if (!wrong) return true;
      $('cost-one-trouble').textContent = t('Enter an amount of 0 or more, for example 23.50.');
      $('cost-one-trouble').hidden = false;
      wrong.input.focus();
      return false;
    };
    $('cost-one-ok').onclick = (event) => { if (!ready()) event.preventDefault(); };
    if (!await modal($('cost-one'))) return;
    let answer = null;
    for (const { alone, was, now } of fields) if (now !== was) answer = await call('cost_set', { ...args, preset_only: alone, amount: now });
    if (answer) await changed(answer);
  }

  // The lines under "Price" of a filament and "Time cost" of a printer
  // (Tab.cpp `update_price_note`, `update_rate_note`).
  const notes = new Map();
  function noteRow(book) {
    const says = el('p', { className: 'quiet' });
    const price = book === filamentPages;
    const set = el('button', { type: 'button', textContent: `${price ? t('Set my price') : t('Set my rate')}…` });
    set.addEventListener('click', () => attempt(() => setOne(price ? 'filament' : 'printer', price ? book.filament : undefined)));
    const all = el('button', { type: 'button', textContent: `${t('Costs')}…`, title: t('Open the Costs window') });
    all.addEventListener('click', () => attempt(() => show(price ? 'filaments' : 'machines')));
    const node = el('div', { className: 'cost-note' }, says, el('div', { className: 'row end' }, set, all));
    notes.set(book, { node, says, asked: 0 });
    return node;
  }

  // Says anew what applies, when the page has the line.
  function note(book) {
    const line = notes.get(book);
    if (!line || !state.project) return;
    // It goes with the setting it is under, which is an advanced one.
    line.node.hidden = Boolean(line.node.previousElementSibling && line.node.previousElementSibling.hidden);
    const asked = ++line.asked;
    const price = book === filamentPages;
    call('cost_of', { project: activeId(), kind: price ? 'filament' : 'printer', filament: price ? book.filament : undefined })
      .then((known) => { if (asked === line.asked) line.says.textContent = known.note; })
      .catch(() => { if (asked === line.asked) line.says.textContent = ''; });
  }

  document.addEventListener('scripts-loaded', () => {
    const tabs = PAGES.map((name) => $(`costs-tab-${name}`));
    tabs.forEach((tab, at) => {
      tab.addEventListener('click', () => { page = PAGES[at]; draw(); });
      tab.addEventListener('keydown', (event) => {
        const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
        if (!step) return;
        page = PAGES[(at + step + PAGES.length) % PAGES.length];
        draw();
        $(`costs-tab-${page}`).focus();
      });
    });
    $('costs-ok').addEventListener('click', (event) => {
      const args = changes();
      if (args) data.args = args; else event.preventDefault();
    });
  });

  return { show, note, noteRow, parse };
})();
