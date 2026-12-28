'use strict';

// "Spool Manager" (SpoolmanDialog.cpp): the spools of the person's own
// Spoolman server and the filament slot each is bound to. Everything about
// the server goes through the session (src/api/spoolman.rs); the page asks
// it for nothing itself, and shows what it is given as text only.
//
// The reference binds with a double click and a menu; here each row has its
// slot to pick, "None" included, which the reference does not have. It also
// waits for the server with the window frozen.
//
// Loaded before app.js, whose helpers it uses when it runs, as matching.js.

/* global call, t, el, $, attempt, say, inform, listbox, number, state, svg */

const Spools = (() => {
  // A spool from the side: its two flanges, the hub and what is wound on it.
  const SPOOL = 'M4,2.5v11M12,2.5v11M4,5h8M4,11h8M7,5v6M9.5,5v6';

  let spools = [];
  let bound = new Map();     // the slot of each spool, by its number
  let asked = 0;             // the last question to the server

  function status(text, isError = false) {
    $('spools-status').textContent = text;
    $('spools-status').className = isError ? 'grow error' : 'grow quiet';
  }

  const take = (list) => { bound = new Map(list.map((one) => [one.spool, one.slot])); };

  // The slots there are to pick: the project's filaments, and one beyond
  // them that has a spool from another project.
  function slotsOf() {
    const count = (state.project && state.project.filament_count) || 0;
    const slots = Array.from({ length: count }, (_, at) => at + 1);
    for (const slot of bound.values()) if (!slots.includes(slot)) slots.push(slot);
    return slots.sort((a, b) => a - b);
  }

  function row(spool, slots) {
    const name = [spool.vendor, spool.name, `#${spool.id}`].filter(Boolean).join(' ');
    const color = el('td', { textContent: spool.color ? ` ${spool.color.toUpperCase()}` : '-' });
    if (spool.color) {
      const swatch = el('span', { className: 'swatch' });
      swatch.style.background = spool.color;
      color.prepend(swatch);
    }
    const select = el('select');
    select.setAttribute('aria-label', `${t('Bound to')}: ${name}`);
    select.append(new Option(t('None'), ''), ...slots.map((slot) => new Option(t('Slot %d').replace('%d', slot), slot)));
    select.value = String(bound.get(spool.id) || '');
    select.addEventListener('change', () => attempt(() => bind(spool.id, select.value)));
    const cell = el('td', {}, select);
    listbox(select, { bare: true });
    const line = el('tr', { className: spool.missing ? 'spool-missing' : '' },
      el('td', { textContent: name, title: spool.missing ? t('The server does not list this spool.') : name }),
      el('td', { textContent: spool.material || '-', title: spool.material || '' }),
      color,
      el('td', { className: 'num', textContent: typeof spool.remaining === 'number' ? `${number(spool.remaining, 0)} g` : '-' }),
      el('td', { textContent: spool.location || '-', title: spool.location || '' }),
      cell);
    line.dataset.spool = spool.id;
    return line;
  }

  function draw() {
    const slots = slotsOf();
    // A spool that is bound and gone from the server can be let go here.
    const known = new Set(spools.map((spool) => spool.id));
    const gone = [...bound.keys()].filter((id) => !known.has(id)).map((id) => ({ id, missing: true }));
    const rows = [...spools, ...gone];
    $('spools-body').replaceChildren(...rows.map((spool) => row(spool, slots)));
    $('spools-table').hidden = rows.length === 0;
  }

  async function bind(spool, slot) {
    try {
      take((await call('spoolman_bind', { spool, slot: slot ? Number(slot) : null })).bound);
    } catch (error) {
      status(error.message, true);
    }
    draw();
    const face = $('spools-body').querySelector(`tr[data-spool="${spool}"] .lb-trigger`);
    if (face) face.focus();
  }

  async function refresh() {
    const own = ++asked;
    $('spools-refresh').disabled = true;
    status(t('Connecting...'));
    try {
      const answer = await call('spoolman_spools');
      if (own !== asked) return;
      spools = answer.spools;
      take(answer.bound);
      draw();
      status(t('Connected - %d spools').replace('%d', spools.length));
    } catch (error) {
      if (own !== asked) return;
      spools = [];
      $('spools-body').replaceChildren();
      $('spools-table').hidden = true;
      status(error.message, true);
    } finally {
      if (own === asked) $('spools-refresh').disabled = false;
    }
  }

  async function deduct() {
    const button = $('spools-deduct');
    button.disabled = true;
    try {
      const answer = await call('spoolman_deduct');
      await refresh();
      status(answer.text, answer.error);
    } catch (error) {
      status(error.message, true);
    } finally {
      button.disabled = false;
    }
  }

  function open() {
    $('spools-dialog').showModal();
    return refresh();
  }

  // ---- what was taken off after a send ----

  let watching = false;
  let again = false;

  // Says what became of the weights under way, each once, until none is.
  async function watch() {
    again = true;
    if (watching) return;
    watching = true;
    try {
      while (again) {
        again = false;
        const answer = await call('spoolman_said');
        // One line for what came off and what did not; that is also asked to be read.
        const wrong = answer.said.filter((one) => one.error).map((one) => one.text).join('\n');
        if (answer.said.length) say(answer.said.map((one) => one.text).join(' · '), Boolean(wrong));
        if (wrong && !$('confirm').open) inform(t('Spool Manager'), wrong);
        if (answer.said.length && $('spools-dialog').open) refresh();
        if (answer.pending) {
          again = true;
          await new Promise((done) => { setTimeout(done, 700); });
        }
      }
    } catch {
      // The session is gone: there is nobody to ask.
    } finally {
      watching = false;
    }
  }

  function init() {
    $('spools-open').append(svg(SPOOL));
    $('spools-open').addEventListener('click', () => attempt(open));
    $('spools-refresh').addEventListener('click', () => attempt(refresh));
    $('spools-deduct').addEventListener('click', () => attempt(deduct));
    $('spools-close').addEventListener('click', () => $('spools-dialog').close());
    // An answer still on its way is for a window that is closed.
    $('spools-dialog').addEventListener('close', () => { asked += 1; $('spools-refresh').disabled = false; });
    watch();
  }

  return { init, watch };
})();
