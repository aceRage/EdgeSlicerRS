'use strict';

// What a print costs (GCodeViewer.cpp `render_cost_section`,
// CostEstimate.cpp): under "Total Estimation" for the plate shown, and in
// "Statistics of All Plates" for all of them. A line with the total, which
// opens into each filament's part, the machine's time, the project's fees
// and its markup. The session works a plate's figures out (src/api/costs.rs)
// by the prices and rates of the person's own ("Costs", costs-window.js).
//
// Loaded before app.js, whose helpers it uses when it runs, as prefs.js.
const Costs = (() => {
  const PARTS = [['model', 'Model'], ['support', 'Support'], ['flushed', 'Flushed'], ['tower', 'Tower']];
  // Which of the sections are open.
  const open = new Set();

  const money = (value) => `${Prefs.get('cost_currency_symbol') ?? '$'}${(Math.round(value * 100 + 1e-9) / 100).toFixed(2)}`;

  // A time as the reference writes it short: to the second under an hour.
  const span = (seconds) => {
    const whole = Math.round(seconds);
    if (whole < 60) return `${whole}s`;
    return whole < 3600 ? `${Math.floor(whole / 60)}m ${whole % 60}s` : duration(seconds / 60);
  };

  // Several plates' costs as one (`sum_costs`): a filament's grams and
  // money added up, the totals those shown for the plates.
  function sum(plates) {
    const filaments = new Map();
    const first = plates[0] || {};
    const all = { hours: 0, material: 0, machine: 0, total: 0, rate: first.rate || 0, varies: false };
    // What is told of a plate goes for all of them where it does for each.
    for (const key of ['prices_known', 'rate_known', 'your_rate']) all[key] = plates.every((plate) => plate[key]);
    // Every line of the fees added up: those of one project, so that what
    // each is worked out by is the same.
    const priced = { plates: plates.length, by: first.priced ? first.priced.by : null };
    for (const { priced: one } of plates) for (const [key, value] of Object.entries(one)) if (typeof value === 'number') priced[key] = (priced[key] || 0) + value;
    all.priced = priced;
    for (const plate of plates) {
      for (const key of ['hours', 'material', 'machine', 'total']) all[key] += plate[key];
      if (plate.rate !== all.rate) all.varies = true;
      for (const one of plate.filaments) {
        if (!filaments.has(one.filament)) filaments.set(one.filament, { filament: one.filament, price: one.price, yours: one.yours, total: { m: 0, g: 0, cost: 0 }, ...Object.fromEntries(PARTS.map(([key]) => [key, { m: 0, g: 0, cost: 0 }])) });
        const into = filaments.get(one.filament);
        for (const key of ['total', ...PARTS.map(([name]) => name)]) for (const unit of ['m', 'g', 'cost']) into[key][unit] += one[key][unit];
        if (!one.yours) into.yours = false;
        // A filament priced otherwise on another plate: the average.
        if (one.price !== into.price) into.price = into.total.g > 0 ? (into.total.cost / into.total.g) * 1000 : 0;
      }
    }
    return { ...all, filaments: [...filaments.values()].sort((a, b) => a.filament - b.filament) };
  }

  // An amount as it is typed: at most two places, and none that say nothing.
  const plain = (value) => String(Math.round(value * 100) / 100);

  // What the markup is on.
  function markupOf({ markup }, plates) {
    if (markup.type === 'flat') return plates > 1 ? fmt(t('%1% per plate'), money(markup.value)) : t('flat');
    return fmt(markup.basis === 'material' ? t('%1%%% of material') : t('%1%%% of total cost'), plain(markup.value));
  }

  // The lines a section opens into: each what it is and, quieter, how it
  // comes to that.
  function lines(costs) {
    const out = [];
    const priced = costs.priced;
    if (!costs.prices_known) {
      out.push([t('Filament: prices not in this G-code')]);
    } else if (!costs.filaments.some((one) => one.price > 0 || one.yours)) {
      out.push([t('Filament: no price set (Filament settings > Price)')]);
    } else {
      for (const one of costs.filaments) {
        const price = one.price > 0 || one.yours ? `${money(one.price)}/kg${one.yours ? `, ${t('your price')}` : ''}` : t('no price');
        out.push([`${fmt(t('Filament %d'), one.filament)}: ${money(one.total.cost)}`, `(${price})`]);
        const parts = PARTS.filter(([key]) => one[key].g > 0);
        if (parts.length > 1 && one.price > 0) out.push([null, parts.map(([key, name]) => `${t(name)} ${money(one[key].cost)}`).join(', ')]);
      }
    }
    if (costs.machine > 0 || costs.your_rate) {
      const rate = costs.varies ? '' : ` × ${money(costs.rate)}/h${costs.your_rate ? `, ${t('your rate')}` : ''}`;
      out.push([`${t('Machine time')}: ${money(costs.machine)}`, `(${span(costs.hours * 3600)}${rate})`]);
    } else {
      out.push([costs.rate_known ? t('Machine time: not priced (Printer settings > Advanced > Time cost)') : t('Machine time: machine rate not in file')]);
    }
    const { by } = priced;
    const plates = priced.plates || 1;
    const each = (fee) => (plates > 1 ? `(${plates} ${t('plates')} × ${money(fee)})` : null);
    for (const [name, amount, how] of [
      [t('Assembly'), priced.assembly, `(${plain(priced.assembly_hours)} h × ${money(by.assembly_rate_per_h)}/h)`],
      [t('Object fee'), priced.object_fees, `(${priced.objects} × ${money(by.fee_per_object)})`],
      [t('Part fee'), priced.part_fees, `(${priced.parts} × ${money(by.fee_per_part)})`],
      [t('Setup fee'), priced.setup_fees, each(by.fee_per_plate)],
      [t('Packaging'), priced.packaging, each(by.packaging_per_plate)],
    ]) if (amount > 0) out.push([`${name}: ${money(amount)}`, how]);
    if (priced.fees > 0 || by.markup.value > 0) out.push([`${t('Total cost')}: ${money(priced.total_cost)}`]);
    if (by.markup.value > 0) out.push([`${t('Markup')}: ${money(priced.markup)}`, `(${markupOf(by, plates)})`]);
    return out;
  }

  // The section, for a list of figures: its name, its total with what
  // opens it, the lines while it is open, and with a markup the selling
  // price. `key` tells the sections apart; `changed` draws it anew.
  function section(costs, name, key, changed) {
    const shown = open.has(key);
    const says = shown ? t('Hide the cost breakdown') : t('Show the cost breakdown');
    const { priced } = costs;
    // Without its prices a file still tells what its time and the fees come to.
    const rest = priced.total_cost > 0 ? `${money(priced.total_cost)} ${priced.fees > 0 ? t('(machine time and fees only)') : t('(machine time only)')}` : t('not in file');
    const total = costs.prices_known ? money(priced.total_cost) : rest;
    const button = el('button', { type: 'button', className: 'cost-open', title: says }, total, el('span', { className: 'cost-fold', textContent: shown ? '−' : '+' }));
    button.setAttribute('aria-expanded', String(shown));
    button.setAttribute('aria-label', `${name}: ${total}. ${says}`);
    button.addEventListener('click', () => {
      if (shown) open.delete(key); else open.add(key);
      changed();
    });
    const sold = costs.prices_known && priced.by.markup.value > 0;
    return [
      el('dt', { textContent: `${name}:` }),
      el('dd', {}, button),
      ...(shown ? [el('dd', { className: 'cost-lines' }, ...lines(costs).map(([first, more]) => el('p', { className: first === null ? 'cost-split' : '' }, ...(first === null ? [] : [first]), ...(more ? [el('span', {}, `${first === null ? '' : ' '}${more}`)] : []))))] : []),
      ...(sold ? [el('dt', { textContent: `${t('Selling price')}:` }), el('dd', { className: 'cost-sold', textContent: money(priced.selling_price) })] : []),
    ];
  }

  // What a filament went into, in m and g, where it is more than one thing
  // (the columns of the reference's "Filament" view).
  function uses(costs, slot) {
    const one = costs && costs.filaments.find((known) => known.slot === slot);
    if (!one) return [];
    const parts = PARTS.filter(([key]) => one[key].m > 0);
    return [
      [t('Total'), one.total],
      ...(parts.length > 1 ? parts.map(([key, name]) => [t(name), one[key]]) : []),
    ].map(([name, used]) => [name, Prefs.filamentText(used.m, used.g, number)]);
  }

  return { sum, section, uses, span, money, plain, markupOf };
})();
