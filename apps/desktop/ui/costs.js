'use strict';

// What a print costs (GCodeViewer.cpp `render_cost_section`,
// CostEstimate.cpp): under "Total Estimation" for the plate shown, and in
// "Statistics of All Plates" for all of them. A line with the total, which
// opens into each filament's part and the machine's time. The session works
// a plate's figures out (src/api/costs.rs).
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
    const all = { hours: 0, material: 0, machine: 0, total: 0, rate: plates.length ? plates[0].rate : 0, varies: false };
    for (const plate of plates) {
      for (const key of ['hours', 'material', 'machine', 'total']) all[key] += plate[key];
      if (plate.rate !== all.rate) all.varies = true;
      for (const one of plate.filaments) {
        if (!filaments.has(one.filament)) filaments.set(one.filament, { filament: one.filament, price: one.price, total: { m: 0, g: 0, cost: 0 }, ...Object.fromEntries(PARTS.map(([key]) => [key, { m: 0, g: 0, cost: 0 }])) });
        const into = filaments.get(one.filament);
        for (const key of ['total', ...PARTS.map(([name]) => name)]) for (const unit of ['m', 'g', 'cost']) into[key][unit] += one[key][unit];
        // A filament priced otherwise on another plate: the average.
        if (one.price !== into.price) into.price = into.total.g > 0 ? (into.total.cost / into.total.g) * 1000 : 0;
      }
    }
    return { ...all, filaments: [...filaments.values()].sort((a, b) => a.filament - b.filament) };
  }

  // The lines a section opens into.
  function lines(costs) {
    const out = [];
    if (!costs.filaments.some((one) => one.price > 0)) {
      out.push([t('Filament: no price set (Filament settings > Price)')]);
    } else {
      for (const one of costs.filaments) {
        const price = one.price > 0 ? `${money(one.price)}/kg` : t('no price');
        out.push([`${fmt(t('Filament %d'), one.filament)}: ${money(one.total.cost)}`, `(${price})`]);
        const parts = PARTS.filter(([key]) => one[key].g > 0);
        if (parts.length > 1 && one.price > 0) out.push([null, parts.map(([key, name]) => `${t(name)} ${money(one[key].cost)}`).join(', ')]);
      }
    }
    if (costs.machine > 0) {
      const rate = costs.varies ? '' : ` × ${money(costs.rate)}/h`;
      out.push([`${t('Machine time')}: ${money(costs.machine)}`, `(${span(costs.hours * 3600)}${rate})`]);
    } else {
      out.push([t('Machine time: not priced (Printer settings > Advanced > Time cost)')]);
    }
    return out;
  }

  // The section, for a list of figures: its name, its total with what
  // opens it, and the lines while it is open. `key` tells the sections
  // apart; `changed` draws it anew.
  function section(costs, name, key, changed) {
    const shown = open.has(key);
    const says = shown ? t('Hide the cost breakdown') : t('Show the cost breakdown');
    const button = el('button', { type: 'button', className: 'cost-open', title: says }, money(costs.total), el('span', { className: 'cost-fold', textContent: shown ? '−' : '+' }));
    button.setAttribute('aria-expanded', String(shown));
    button.setAttribute('aria-label', `${name}: ${money(costs.total)}. ${says}`);
    button.addEventListener('click', () => {
      if (shown) open.delete(key); else open.add(key);
      changed();
    });
    return [
      el('dt', { textContent: `${name}:` }),
      el('dd', {}, button),
      ...(shown ? [el('dd', { className: 'cost-lines' }, ...lines(costs).map(([first, more]) => el('p', { className: first === null ? 'cost-split' : '' }, ...(first === null ? [] : [first]), ...(more ? [el('span', {}, `${first === null ? '' : ' '}${more}`)] : []))))] : []),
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

  return { sum, section, uses, span };
})();
