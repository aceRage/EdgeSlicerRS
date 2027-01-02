'use strict';

// Print History, the third section of the Home tab (GUI/HomePanel.cpp
// `send_history`, resources/web/home/home.js `renderHistory`): everything
// that was sent to a printer, from every project (src/api/sent.rs). A table,
// by day, where the reference has cards; a button for each printer and the
// sum of what is shown.
//
// The session gives the whole list at once (`sent_list`). Only the rows near
// the screen are made, so a list of thousands scrolls as one of ten; their
// covers are asked for a moment after they stopped there.
//
// It says "Sent and started" and "Uploaded only", as each plate's own list
// does: whether a print was finished nobody here knows.

/* global call, sendBytes, state, $, el, t, fmt, attempt, tauri, say, remembered, listbox, showMenu, confirmBox,
   openProject, duration, Home, Prefs */

const PrintLog = (() => {
  const SORTS = { newest: 'Newest first', oldest: 'Oldest first', name: 'Name' };
  // The heights of a row and of a day's line, as history.css has them, and
  // how far past the screen rows are made.
  const ROW = 42;
  const DAY = 34;
  const BEYOND = 400;
  const MOST_COVERS = 4;
  const KEPT_COVERS = 600;
  const log = { all: null, answer: null, shown: [], items: [], height: 0, sort: 'newest', printer: null, search: '', at: null, turn: 0, tries: 0, timer: 0 };
  const shown = () => state.tab === 'home' && Home.section() === 'history' && !document.hidden;

  // ---- words ----

  const spoken = () => document.documentElement.lang || undefined;
  let formats = {};
  const format = (name, options) => {
    const key = `${spoken()}|${name}`;
    formats[key] = formats[key] || new Intl.DateTimeFormat(spoken(), { ...options, timeZone: 'UTC' });
    return formats[key];
  };
  // The time on the clock it was sent by, wherever this is read.
  const local = (one) => new Date((one.time + one.offset * 60) * 1000);
  const clock = (one) => format('clock', { hour: 'numeric', minute: '2-digit' }).format(local(one));
  const dayOf = (one) => Math.floor((one.time + one.offset * 60) / 86400);
  function today() {
    const now = new Date();
    return Math.floor((now.getTime() / 60000 - now.getTimezoneOffset()) / 1440);
  }
  function dayName(day, now) {
    const back = now - day;
    if (back === 0 || back === 1) return new Intl.RelativeTimeFormat(spoken(), { numeric: 'auto' }).format(-back, 'day');
    return format('day', { day: 'numeric', month: 'long', year: 'numeric' }).format(new Date(day * 86400000));
  }
  const decimals = (value, digits) => new Intl.NumberFormat(spoken(), { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
  const weight = (grams) => (grams >= 1000 ? `${decimals(grams / 1000, 2)} kg` : `${decimals(grams, 1)} g`);
  const time = (one) => (one.seconds ? duration(Math.max(1, one.seconds / 60)) : '');
  const printerOf = (one) => one.printer || one.model || t('Unknown');
  const nameOf = (one) => one.project || one.file;
  function plateOf(one) {
    if (one.plates.length > 1) return `${t('Plates')} ${one.plates.join(', ')}`;
    return [`${t('Plate')} ${one.plates[0] || 1}`, one.plate_name].filter(Boolean).join(' · ');
  }
  // "34 sent · about 61 h · 1.24 kg": the slicer's own estimates.
  function sum(rows) {
    const seconds = rows.reduce((all, one) => all + one.seconds, 0);
    const grams = rows.reduce((all, one) => all + one.grams, 0);
    const count = new Intl.NumberFormat(spoken()).format(rows.length);
    const hours = seconds >= 3600 ? fmt(t('about %1% h'), new Intl.NumberFormat(spoken(), { maximumFractionDigits: seconds < 36000 ? 1 : 0 }).format(seconds / 3600)) : fmt(t('about %1% min'), Math.round(seconds / 60));
    return [fmt(t('%1% sent'), count), seconds && hours, grams && weight(grams)].filter(Boolean).join(' · ');
  }

  // ---- what is shown ----

  const lower = (text) => text.toLocaleLowerCase();
  const words = (one) => {
    one.words = one.words || lower([one.project, plateOf(one), one.printer, one.model, one.file, ...one.filaments.map((film) => film.type)].join(' '));
    return one.words;
  };
  function choose() {
    const wanted = lower(log.search).split(/\s+/).filter(Boolean);
    const found = wanted.length ? log.all.filter((one) => wanted.every((word) => words(one).includes(word))) : log.all;
    const counts = new Map();
    for (const one of found) counts.set(printerOf(one), (counts.get(printerOf(one)) || 0) + 1);
    // One chosen stays, with nothing under it, until its prints are gone.
    if (log.printer !== null && !log.all.some((one) => printerOf(one) === log.printer)) log.printer = null;
    if (log.printer !== null && !counts.has(log.printer)) counts.set(log.printer, 0);
    const rows = log.printer === null ? [...found] : found.filter((one) => printerOf(one) === log.printer);
    if (log.sort === 'name') {
      const order = new Intl.Collator(spoken(), { numeric: true, sensitivity: 'base' });
      rows.sort((a, b) => order.compare(nameOf(a), nameOf(b)) || b.time - a.time || b.at - a.at);
    } else {
      rows.sort((a, b) => a.time - b.time || a.at - b.at);
      if (log.sort === 'newest') rows.reverse();
    }
    log.shown = rows;
    log.items = [];
    let top = 0;
    let day = null;
    const now = today();
    rows.forEach((one, index) => {
      if (log.sort !== 'name' && dayOf(one) !== day) {
        day = dayOf(one);
        log.items.push({ top, height: DAY, day: dayName(day, now), key: `day ${index}` });
        top += DAY;
      }
      log.items.push({ top, height: ROW, one, index, key: one.id });
      top += ROW;
    });
    log.height = top;
    return { counts, found: found.length };
  }

  // ---- covers ----

  const covers = new Map();
  const queue = [];
  let fetching = 0;
  function draw(box, picture) {
    const side = box.clientHeight || 34;
    const scale = (side * (window.devicePixelRatio || 1)) / Math.max(picture.width, picture.height);
    const canvas = el('canvas', { width: Math.max(1, Math.round(picture.width * scale)), height: Math.max(1, Math.round(picture.height * scale)) });
    const context = canvas.getContext('2d');
    context.imageSmoothingQuality = 'high';
    context.drawImage(picture, 0, 0, canvas.width, canvas.height);
    for (const old of box.querySelectorAll(':scope > svg, :scope > canvas')) old.remove();
    box.prepend(canvas);
  }
  function wantCover(box) {
    const { id } = box.dataset;
    const held = covers.get(id);
    if (held) draw(box, held);
    if (held !== undefined || queue.some((one) => one.dataset.id === id)) return;
    queue.push(box);
    fetchCovers();
  }
  function fetchCovers() {
    while (fetching < MOST_COVERS && queue.length) {
      // The last asked for first, and none that has left the screen.
      const box = queue.pop();
      if (!box.isConnected) continue;
      const { id } = box.dataset;
      fetching += 1;
      covers.set(id, null);
      sendBytes('sent_cover', { id })
        .then((bytes) => (bytes.byteLength ? createImageBitmap(new Blob([bytes])) : null))
        .catch(() => null)
        .then((picture) => {
          fetching -= 1;
          covers.set(id, picture);
          for (const old of covers.keys()) {
            if (covers.size <= KEPT_COVERS) break;
            if (covers.get(old)) covers.get(old).close();
            covers.delete(old);
          }
          if (picture) for (const one of document.querySelectorAll(`.log-cover[data-id="${id}"]`)) draw(one, picture);
          fetchCovers();
        });
    }
  }
  function coverBox(one) {
    const box = el('span', { className: 'home-cover log-cover' }, Home.cube());
    box.dataset.id = one.id;
    return box;
  }

  // ---- the rows ----

  const columns = () => ['Plate', 'Printer', 'Sent', 'What was done', 'Time', 'Filament'];
  const nodes = new Map();

  function swatches(one) {
    const row = el('span', { className: 'home-films' });
    for (const film of one.filaments.slice(0, 8)) {
      const dot = el('span', { className: 'swatch', title: film.type });
      dot.style.background = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(film.colour) ? film.colour : 'transparent';
      row.append(dot);
    }
    return row;
  }

  function rowFor({ one, index }) {
    const cell = (className, ...inside) => {
      const made = el('span', { className: `log-${className}` }, ...inside);
      made.setAttribute('role', 'gridcell');
      return made;
    };
    const started = one.action !== 'uploaded';
    const day = format('short', { day: 'numeric', month: 'short', year: 'numeric' }).format(local(one));
    const facts = [time(one), one.grams ? weight(one.grams) : ''].filter(Boolean);
    const row = el('div', { className: 'log-row', tabIndex: -1 },
      cell('plate', coverBox(one), el('span', { className: 'log-words' },
        el('span', { className: 'home-name', textContent: nameOf(one), title: nameOf(one) }),
        el('span', { className: 'home-sub' }, plateOf(one), el('span', { className: 'log-facts' }, ...facts.map((fact) => ` · ${fact}`))))),
      cell('printer', el('span', { textContent: printerOf(one), title: [printerOf(one), one.model !== one.printer && one.model, one.way].filter(Boolean).join(' · ') })),
      cell('sent', log.sort === 'name' ? `${day} ${clock(one)}` : clock(one)),
      cell(`done${started ? ' started' : ''}`, el('span', { textContent: one.said })),
      cell('time', time(one)),
      cell('film', swatches(one), one.grams ? weight(one.grams) : ''));
    const end = cell('end');
    if (one.copy) {
      const open = el('button', { type: 'button', className: 'log-open', textContent: t('Open in preview'), tabIndex: -1 });
      open.addEventListener('click', () => openCopy(one));
      end.append(open);
    } else if (one.copy === false && !log.answer.waiting) {
      end.append(el('span', { className: 'log-none', textContent: t('No copy of the G-code') }));
    }
    const more = el('button', { type: 'button', className: 'log-more', title: t('More'), textContent: '⋯', tabIndex: -1 });
    more.setAttribute('aria-label', `${t('More')}: ${nameOf(one)}`);
    more.setAttribute('aria-haspopup', 'menu');
    more.addEventListener('click', () => { const at = more.getBoundingClientRect(); showMenu(at.left, at.bottom + 2, menuOf(one)); });
    end.append(more);
    row.append(end);
    row.setAttribute('role', 'row');
    row.setAttribute('aria-rowindex', String(index + 2));
    row.dataset.id = one.id;
    row.addEventListener('focusin', () => { log.at = one.id; stops(); });
    row.addEventListener('dblclick', (event) => { if (!event.target.closest('button')) openEither(one); });
    row.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      // The menu key has no place of its own.
      const at = row.getBoundingClientRect();
      const keyed = !event.clientX && !event.clientY;
      row.focus({ preventScroll: true });
      showMenu(keyed ? at.left + 12 : event.clientX, keyed ? at.top + 12 : event.clientY, menuOf(one));
    });
    return row;
  }
  function dayFor(item) {
    const line = el('div', { className: 'log-day' }, el('span', { textContent: item.day }));
    line.setAttribute('role', 'row');
    line.firstElementChild.setAttribute('role', 'gridcell');
    return line;
  }

  // The first item that reaches below `y`.
  function itemAt(y) {
    let [from, to] = [0, log.items.length];
    while (from < to) {
      const middle = (from + to) >> 1;
      if (log.items[middle].top + log.items[middle].height <= y) from = middle + 1;
      else to = middle;
    }
    return from;
  }
  // Tab stops at one row: the one last in, else the first made.
  function stops() {
    const at = nodes.has(log.at) ? log.at : log.shown.length ? log.shown[0].id : null;
    for (const [key, node] of nodes) if (node.classList.contains('log-row')) node.tabIndex = key === at ? 0 : -1;
  }

  let settling = 0;
  // Puts the rows near the screen where they belong, takes the others away.
  function place(afresh = false) {
    const scroll = $('log-scroll');
    const rows = $('log-rows');
    const top = scroll.scrollTop - BEYOND;
    const bottom = scroll.scrollTop + scroll.clientHeight + BEYOND;
    const wanted = new Map();
    for (let at = itemAt(top); at < log.items.length && log.items[at].top < bottom; at += 1) wanted.set(log.items[at].key, log.items[at]);
    // The row with the keys stays, wherever it is.
    const focused = document.activeElement && document.activeElement.closest('.log-row');
    const held = focused && rows.contains(focused) ? focused.dataset.id : null;
    if (held && !wanted.has(held)) {
      const item = log.items.find((one) => one.key === held);
      if (item) wanted.set(held, item);
    }
    for (const [key, node] of nodes) {
      if (!wanted.has(key) || (afresh && key !== held)) { node.remove(); nodes.delete(key); }
    }
    const fresh = [];
    for (const [key, item] of wanted) {
      let node = nodes.get(key);
      if (!node) {
        node = item.one ? rowFor(item) : dayFor(item);
        nodes.set(key, node);
        fresh.push(node);
      }
      node.style.transform = `translateY(${item.top}px)`;
    }
    rows.append(...fresh);
    if (afresh && held && nodes.has(held)) {
      // What it shows may be another; the keys stay in it.
      const item = wanted.get(held);
      const node = rowFor(item);
      node.style.transform = `translateY(${item.top}px)`;
      const old = nodes.get(held);
      nodes.set(held, node);
      old.replaceWith(node);
      node.focus({ preventScroll: true });
    }
    stops();
    clearTimeout(settling);
    settling = setTimeout(() => { for (const box of rows.querySelectorAll('.log-cover')) if (!box.querySelector('canvas')) wantCover(box); }, afresh ? 0 : 60);
  }

  // ---- what can be done ----

  const openCopy = (one) => attempt(async () => {
    const { path } = await call('sent_open', { id: one.id });
    await openProject(path);
  });
  const openSource = (one) => attempt(async () => {
    const { path } = await call('sent_project', { id: one.id });
    await openProject(path);
  });
  // As a card of the reference does: the print, else its project.
  const openEither = (one) => { if (one.copy) openCopy(one); else if (one.source) openSource(one); };
  const showInFolder = (one) => attempt(async () => {
    if (tauri) await tauri.core.invoke('show_sent', { id: one.id });
    else say((await call('sent_open', { id: one.id })).path);
  });
  const remove = (one) => attempt(async () => {
    const what = `${nameOf(one)}, ${plateOf(one)}`;
    const text = one.copy ? t('%1% is taken off the list, and its copy of the G-code is deleted. This cannot be undone.') : t('%1% is taken off the list. This cannot be undone.');
    if (!(await confirmBox(t('Delete print'), fmt(text, what), t('Delete'), t('Cancel')))) return;
    const index = log.shown.indexOf(log.shown.find((other) => other.id === one.id));
    const answer = await call('sent_delete', { id: one.id });
    const next = log.shown[index + 1] || log.shown[index - 1];
    take(answer);
    if (next) focusRow(next.id);
  });
  function menuOf(one) {
    return [
      ...(one.copy ? [[t('Open in preview'), () => openCopy(one)]] : []),
      ...(one.source ? [[t('Open source project'), () => openSource(one)]] : []),
      ...(one.copy ? [[t('Show in folder'), () => showInFolder(one)]] : []),
      ...(one.copy || one.source ? [null] : []),
      [t('Delete'), () => remove(one)],
    ];
  }

  // Brings a row into sight and gives it the keys.
  function focusRow(id) {
    const item = log.items.find((one) => one.key === id);
    if (!item) return;
    const scroll = $('log-scroll');
    const head = $('log-head').offsetHeight;
    // With the day over the first of it.
    const top = item.top - (item.index && log.items[log.items.indexOf(item) - 1].one ? 0 : DAY);
    if (top < scroll.scrollTop) scroll.scrollTop = Math.max(0, top);
    else if (item.top + ROW > scroll.scrollTop + scroll.clientHeight - head) scroll.scrollTop = item.top + ROW - scroll.clientHeight + head;
    log.at = id;
    place();
    const node = nodes.get(id);
    if (node) node.focus({ preventScroll: true });
  }

  function keys(event) {
    const row = event.target.closest('.log-row');
    if (!row) return;
    const index = log.shown.findIndex((one) => one.id === row.dataset.id);
    const one = log.shown[index];
    if (!one) return;
    const page = Math.max(1, Math.floor($('log-scroll').clientHeight / ROW) - 2);
    const to = { ArrowDown: index + 1, ArrowUp: index - 1, PageDown: index + page, PageUp: index - page, Home: 0, End: log.shown.length - 1 }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      focusRow(log.shown[Math.max(0, Math.min(log.shown.length - 1, to))].id);
      return;
    }
    // Along the buttons of the row, and back to it.
    if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
      const stations = [row, ...row.querySelectorAll('button')];
      const next = stations[stations.indexOf(event.target) + (event.key === 'ArrowRight' ? 1 : -1)];
      if (next) { event.preventDefault(); next.focus(); }
      return;
    }
    if (event.target !== row) return;
    if (event.key === 'Enter') { event.preventDefault(); openEither(one); }
    if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); remove(one); }
  }

  // ---- the page ----

  function renderPrinters(counts, found) {
    const rows = [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0], undefined, { numeric: true }));
    const button = (printer, label, count) => {
      const made = el('button', { type: 'button', className: 'log-printer' }, el('span', { textContent: label }), el('span', { className: 'log-count', textContent: String(count) }));
      made.setAttribute('aria-pressed', String(log.printer === printer));
      made.addEventListener('click', () => {
        log.printer = printer;
        render(true);
        const again = [...$('log-printers').children].find((one) => one.getAttribute('aria-pressed') === 'true');
        if (again) again.focus();
      });
      return made;
    };
    $('log-printers').replaceChildren(button(null, t('All printers'), found), ...rows.map(([printer, count]) => button(printer, printer, count)));
  }

  function renderNotes() {
    const notes = [];
    const { copies, problem, unread } = log.answer;
    if (!copies) {
      const go = el('button', { type: 'button', className: 'link', textContent: t('Preferences') });
      go.addEventListener('click', () => attempt(() => Prefs.show('ultra_gcode_archive')));
      notes.push(el('p', {}, t('Copies of the G-code are not kept. "Store G-Code Files" in Preferences turns that on.'), ' ', go));
    }
    if (unread) notes.push(el('p', { textContent: fmt(t('%1% prints on the list could not be read. They are left as they are.'), unread) }));
    if (problem) notes.push(el('p', { className: 'warn', textContent: fmt(t('The last print could not be kept whole: %1%'), problem) }));
    $('log-notes').replaceChildren(...notes);
    $('log-notes').hidden = !notes.length;
  }

  // `top`: what is shown is another list, seen from its beginning.
  function render(top = false) {
    if (!log.all) return;
    const none = !log.all.length;
    const { counts, found } = choose();
    renderPrinters(counts, found);
    renderNotes();
    for (const id of ['log-bar', 'log-search', 'log-sorting']) $(id).hidden = none;
    $('log-sum').textContent = log.shown.length ? sum(log.shown) : '';
    $('log-table').hidden = !log.shown.length;
    $('log-table').setAttribute('aria-rowcount', String(log.shown.length + 1));
    $('log-table').classList.toggle('dated', log.sort === 'name');
    $('log-empty').hidden = log.shown.length > 0;
    $('log-empty').textContent = none ? t('Files you send to a printer will show up here.') : t('Nothing matches your search.');
    $('log-rows').style.height = `${log.height}px`;
    if (top) $('log-scroll').scrollTop = 0;
    place(true);
  }

  function take(answer) {
    log.answer = answer;
    log.all = answer.entries.map((one, at) => ({ ...one, at }));
    render();
    clearTimeout(log.timer);
    if (!answer.waiting) { log.tries = 0; return; }
    // Something is still being written, or a disk is slow: asked again, less
    // and less often.
    log.timer = setTimeout(() => { if (shown()) load().catch(() => {}); }, Math.min(30000, 500 * 2 ** log.tries));
    log.tries += 1;
  }
  async function load() {
    const turn = ++log.turn;
    const answer = await call('sent_list');
    if (turn === log.turn) take(answer);
  }
  function leave() { clearTimeout(log.timer); log.tries = 0; }

  // ---- "Last prints" on Recent ----

  async function renderLast() {
    const { entries } = await call('sent_list', { last: 4 });
    $('home-top').classList.toggle('prints', entries.length > 0);
    $('home-prints-part').hidden = !entries.length;
    $('home-prints').replaceChildren(...entries.map((one) => {
      const face = el('button', { type: 'button', className: 'log-last' }, coverBox(one),
        el('span', { className: 'log-words' }, el('span', { className: 'home-name', textContent: nameOf(one) }),
          el('span', { className: 'home-sub', textContent: `${printerOf(one)} · ${Home.when(one.time)}` })),
        el('span', { className: 'log-long', textContent: time(one) }));
      face.addEventListener('click', () => attempt(() => reveal(one.id)));
      return el('li', {}, face);
    }));
    for (const box of $('home-prints').querySelectorAll('.log-cover')) wantCover(box);
  }
  // Goes to a print of the list, whatever was looked for there before.
  async function reveal(id = null) {
    if (id) {
      log.search = '';
      $('log-search').value = '';
      log.printer = null;
    }
    await Home.goSection('history');
    if (id) focusRow(id);
  }

  function init() {
    $('log-head').append(...columns().map((name) => {
      const cell = el('span', { textContent: t(name) });
      cell.setAttribute('role', 'columnheader');
      return cell;
    }), el('span', {}));
    log.sort = SORTS[remembered.get('history.sort')] ? remembered.get('history.sort') : 'newest';
    const sort = $('log-sort');
    sort.replaceChildren(...Object.entries(SORTS).map(([value, label]) => el('option', { value, textContent: t(label) })));
    sort.value = log.sort;
    listbox(sort);
    sort.addEventListener('change', () => { log.sort = sort.value; remembered.set('history.sort', log.sort); render(true); });
    const search = $('log-search');
    search.addEventListener('input', () => { log.search = search.value.trim(); render(true); });
    search.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && search.value) { event.preventDefault(); search.value = ''; log.search = ''; render(true); }
      if (event.key === 'ArrowDown' && log.shown.length) { event.preventDefault(); focusRow(log.shown[0].id); }
    });
    $('log-rows').addEventListener('keydown', keys);
    let due = 0;
    $('log-scroll').addEventListener('scroll', () => { if (!due) due = requestAnimationFrame(() => { due = 0; place(); }); }, { passive: true });
    new ResizeObserver(() => { if (shown()) place(); }).observe($('log-scroll'));
    $('home-to-prints').addEventListener('click', () => attempt(() => reveal()));
    Prefs.onChange(() => { if (shown() && log.all) load().catch(() => {}); });
  }

  return { init, load, leave, renderLast, search: () => $('log-search') };
})();
