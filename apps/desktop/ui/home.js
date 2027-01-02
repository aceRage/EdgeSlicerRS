'use strict';

// The Home tab (GUI/HomePanel.cpp, resources/web/home/home.js): its sections
// in a row, and "Recent", the projects last opened or saved; "Library" is
// library.js and "Print History" history.js. It is the window's, as Device is, and
// belongs to no project: no tile of the strip is marked while it is shown.
//
// The session gives the list at once (`home_recent`). What the files say of
// themselves and their covers are asked for as the cards come near the
// screen, and a card shows as usual until the answer is there; a drive that
// does not answer is asked about again now and then.

/* global call, sendBytes, state, $, el, t, fmt, attempt, tauri, say, pick, remembered, listbox, showMenu,
   openProject, newProject, selectProject, selectTab, Library, PrintLog */

const Home = (() => {
  const SORTS = { opened: 'Last opened', oldest: 'Oldest first', name: 'Name' };
  const MOST_COVERS = 4;
  const LARGEST = 280;
  const CLOSEST = 150;
  const ICON = {
    cube: 'M3.5,12.5l13.3,6.6a1.6,1.6,0,0,0,1.4,0l13.3-6.6L18.2,5.9a1.6,1.6,0,0,0-1.4,0ZM3.5,12.5v12l13.3,6.6a1.6,1.6,0,0,0,1.4,0l13.3-6.6v-12M17.5,19.3v12',
  };
  // `files`: what is known of each, by path; `covers`: their pictures, by
  // path, plate and the file's date (a canvas, or null for none).
  const SECTIONS = ['recent', 'library', 'history'];
  // The sections with a page of their own.
  const pageOf = (section) => ({ library: Library, history: PrintLog })[section];
  const home = { section: 'recent', recent: null, files: new Map(), covers: new Map(), sort: 'opened', search: '', asked: new Set(), turn: 0, tries: 0, timer: 0 };
  const shown = () => state.tab === 'home' && home.section === 'recent' && !document.hidden;

  function icon(path, box = 35) {
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.setAttribute('viewBox', `0 0 ${box} ${box}`);
    svg.setAttribute('aria-hidden', 'true');
    const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    line.setAttribute('d', path);
    svg.append(line);
    return svg;
  }

  // ---- times ----

  const spoken = () => document.documentElement.lang || undefined;
  const startOfDay = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  // "Today 09:14", "Yesterday 21:40", "30 Dec 2026", in the language shown.
  function when(seconds) {
    if (!seconds) return '';
    const date = new Date(seconds * 1000);
    const days = Math.round((startOfDay(new Date()) - startOfDay(date)) / 86400000);
    if (days !== 0 && days !== 1) return new Intl.DateTimeFormat(spoken(), { day: 'numeric', month: 'short', year: 'numeric' }).format(date);
    const day = new Intl.RelativeTimeFormat(spoken(), { numeric: 'auto' }).format(-days, 'day');
    const clock = new Intl.DateTimeFormat(spoken(), { hour: 'numeric', minute: '2-digit' }).format(date);
    return `${day.charAt(0).toLocaleUpperCase(spoken())}${day.slice(1)} ${clock}`;
  }

  // "4.2 MB", in the language shown.
  function size(bytes) {
    const units = ['B', 'KB', 'MB', 'GB'];
    let at = 0;
    let number = bytes;
    while (number >= 1000 && at < units.length - 1) { number /= 1000; at += 1; }
    return `${new Intl.NumberFormat(spoken(), { maximumFractionDigits: number < 10 && at ? 1 : 0 }).format(number)} ${units[at]}`;
  }

  // ---- what the files say ----

  // A picture without the room round what it shows: a plate's shows the
  // whole bed. One with a background is shown as it is.
  async function trimmed(bytes) {
    const picture = await createImageBitmap(new Blob([bytes]));
    const [width, height] = [picture.width, picture.height];
    const canvas = el('canvas', { width, height });
    const context = canvas.getContext('2d', { willReadFrequently: true });
    context.drawImage(picture, 0, 0);
    const { data } = context.getImageData(0, 0, width, height);
    let [left, top, right, bottom] = [width, height, -1, -1];
    for (let y = 0; y < height; y += 1) {
      for (let x = 0; x < width; x += 1) {
        if (data[(y * width + x) * 4 + 3] < 8) continue;
        if (x < left) left = x;
        if (x > right) right = x;
        if (y < top) top = y;
        bottom = y;
      }
    }
    if (right < 0) return null;
    // A small part is shown small: cut closer than this, its few dots would
    // be blown up to blocks.
    const least = Math.min(width, height, CLOSEST);
    const widen = (from, to, size) => {
      const more = Math.max(0, least - (to - from + 1));
      const start = Math.max(0, Math.min(size - least, from - Math.floor(more / 2)));
      return more ? [start, start + least - 1] : [from, to];
    };
    [left, right] = widen(left, right, width);
    [top, bottom] = widen(top, bottom, height);
    // As large as the largest place it stands in shows it: sized once and
    // smoothly, here, rather than roughly with every frame.
    const [wide, high] = [right - left + 1, bottom - top + 1];
    const scale = LARGEST * (window.devicePixelRatio || 1) / Math.max(wide, high);
    const out = el('canvas', { width: Math.max(1, Math.round(wide * scale)), height: Math.max(1, Math.round(high * scale)) });
    const small = out.getContext('2d');
    small.imageSmoothingQuality = 'high';
    small.drawImage(picture, left, top, wide, high, 0, 0, out.width, out.height);
    out.classList.toggle('whole', wide === width && high === height);
    picture.close();
    return out;
  }

  const coverKey = (path, plate) => `${(home.files.get(path) || {}).saved}|${plate ?? ''}|${path}`;
  // The picture in the place of the cube, or of the one before.
  function putCover(box, picture) {
    for (const old of box.querySelectorAll(':scope > svg, :scope > canvas')) old.remove();
    box.prepend(picture);
  }
  const queue = [];
  let fetching = 0;
  // Puts the cover of a file, or of one of its plates, in `box`: at once
  // when it is here, else when it came.
  function wantCover(box, path, plate = null) {
    const file = home.files.get(path);
    if (!file || !file.here || !(plate === null ? file.cover : true)) return;
    const key = coverKey(path, plate);
    const held = home.covers.get(key);
    if (held !== undefined) {
      if (held) putCover(box, held);
      return;
    }
    if (queue.some((one) => one.key === key)) return;
    queue.push({ key, path, plate });
    fetchCovers();
  }
  function fetchCovers() {
    while (fetching < MOST_COVERS && queue.length) {
      const one = queue[0];
      queue.shift();
      fetching += 1;
      home.covers.set(one.key, null);
      sendBytes('home_cover', one.plate === null ? { path: one.path } : { path: one.path, plate: one.plate })
        .then((bytes) => (bytes.byteLength ? trimmed(bytes) : null))
        .catch(() => null)
        .then((picture) => {
          fetching -= 1;
          home.covers.set(one.key, picture);
          if (picture) {
            for (const box of $('home').querySelectorAll('.home-cover')) {
              if (box.dataset.path === one.path && box.dataset.plate === String(one.plate ?? '')) { putCover(box, picture); break; }
            }
          }
          fetchCovers();
        });
    }
  }

  // Asks about the files of the cards near the screen, several at once.
  let gathering = 0;
  const gathered = new Set();
  function ask(path) {
    if (home.asked.has(path)) return;
    home.asked.add(path);
    gathered.add(path);
    if (!gathering) gathering = setTimeout(() => { gathering = 0; check([...gathered.values()]); gathered.clear(); }, 20);
  }
  async function check(paths) {
    const turn = home.turn;
    const waiting = [];
    for (let at = 0; at < paths.length; at += 40) {
      const answer = await call('home_recent_check', { paths: paths.slice(at, at + 40) }).catch(() => null);
      if (turn !== home.turn || !answer) return;
      waiting.push(...answer.waiting);
      for (const [path, file] of Object.entries(answer.files)) {
        const before = home.files.get(path);
        home.files.set(path, file);
        if (JSON.stringify(before) !== JSON.stringify(file)) changed(path);
      }
    }
    if (!waiting.length || !shown()) return;
    // One that is slow, or gone quiet: asked again, less and less often.
    clearTimeout(home.timer);
    home.timer = setTimeout(() => { if (shown() && turn === home.turn) check(waiting); }, Math.min(30000, 500 * 2 ** home.tries));
    home.tries += 1;
  }
  // What a file said is known now: its card is drawn again, and which is
  // the last project may be another.
  function changed(path) {
    const last = lastProject();
    if ((last && last.path) !== home.last || path === home.last) { render(); return; }
    const old = cardOf(path);
    const one = home.recent.find((entry) => entry.path === path);
    if (!old || !one) return;
    const focused = old.contains(document.activeElement);
    const card = cardFor(one);
    old.replaceWith(card);
    watch.observe(card);
    if (focused) focusCard(card);
  }

  // The cards near the screen (`init`).
  let watch = null;

  // ---- the cards ----

  const cardOf = (path) => [...$('home-recent').children].find((card) => card.dataset.path === path);
  const missing = (one) => (home.files.get(one.path) || {}).here === false;

  function coverBox(path, plate = null) {
    const box = el('span', { className: 'home-cover' }, icon(ICON.cube));
    box.dataset.path = path;
    box.dataset.plate = plate === null ? '' : String(plate);
    wantCover(box, path, plate);
    return box;
  }

  const open = (one) => attempt(async () => {
    if (one.project) await selectProject(one.project);
    else await openProject(one.path);
  });
  async function showInFolder(one) {
    if (tauri) await tauri.core.invoke('show_recent', { path: one.path });
    else say(one.path);
  }
  const remove = (one) => attempt(async () => {
    const cards = [...$('home-recent').children];
    const at = cards.findIndex((card) => card.dataset.path === one.path);
    await call('recent_remove', { path: one.path });
    await load();
    const left = [...$('home-recent').children];
    if (left.length && at >= 0) focusCard(left[Math.min(at, left.length - 1)]);
  });
  const find = (one) => attempt(async () => {
    const to = await pick('model', one.path, t('Find the project'));
    if (!to) return;
    take(await call('home_recent_find', { path: one.path, to }));
  });

  function menuOf(one) {
    const gone = missing(one);
    return [
      gone ? [t('Find...'), () => find(one)] : [t('Open'), () => open(one)],
      [t('Show in folder'), () => attempt(() => showInFolder(one)), { disabled: gone }],
      null,
      [t('Remove from list'), () => remove(one)],
    ];
  }

  function cardFor(one) {
    const gone = missing(one);
    const file = home.files.get(one.path);
    const card = el('li', { className: `home-card${gone ? ' gone' : ''}`, title: one.path });
    card.dataset.path = one.path;
    const words = el('span', { className: 'home-words' },
      el('span', { className: 'home-name', textContent: one.name }),
      el('span', { className: 'home-sub', textContent: one.folder }),
      gone ? el('span', { className: 'home-sub warn', textContent: t('File is missing') })
        : el('span', { className: 'home-sub', textContent: when(one.opened || (file && file.saved)) || '\u00a0' }));
    if (gone) {
      const again = el('button', { type: 'button', textContent: t('Find...') });
      again.setAttribute('aria-label', `${t('Find...')} ${one.name}`);
      again.addEventListener('click', () => find(one));
      const off = el('button', { type: 'button', className: 'quiet', textContent: t('Remove') });
      off.setAttribute('aria-label', `${t('Remove')}: ${one.name}`);
      off.addEventListener('click', () => remove(one));
      card.append(el('span', { className: 'home-cover lost' }, icon(ICON.cube), el('span', { className: 'home-row' }, again, off)), words);
    } else {
      const cover = coverBox(one.path);
      if (one.project) cover.append(el('span', { className: 'home-tag', textContent: t('Open') }));
      const face = el('button', { type: 'button', className: 'home-open' }, cover, words);
      face.setAttribute('aria-label', [one.name, one.folder, when(one.opened || (file && file.saved)), one.project && t('Open')].filter(Boolean).join(', '));
      face.addEventListener('click', () => open(one));
      const more = el('button', { type: 'button', className: 'home-more', title: t('More'), textContent: '⋯', tabIndex: -1 });
      more.setAttribute('aria-label', `${t('More')}: ${one.name}`);
      more.setAttribute('aria-haspopup', 'menu');
      more.addEventListener('click', () => { const at = more.getBoundingClientRect(); showMenu(at.left, at.bottom + 2, menuOf(one)); });
      card.append(face, more);
    }
    card.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      // The menu key has no place of its own.
      const at = card.getBoundingClientRect();
      const keyed = !event.clientX && !event.clientY;
      showMenu(keyed ? at.left + 12 : event.clientX, keyed ? at.top + 12 : event.clientY, menuOf(one));
    });
    return card;
  }

  // ---- the last project ----

  // The first that is not open already and is there; none while there is
  // a search.
  const lastProject = () => (home.search || !home.recent ? null : home.recent.find((one) => !one.project && !missing(one)) || null);

  function swatches(filaments) {
    const row = el('span', { className: 'home-films' });
    for (const film of filaments.slice(0, 12)) {
      const dot = el('span', { className: 'swatch', title: film.type });
      dot.style.background = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(film.colour) ? film.colour : 'transparent';
      row.append(dot);
    }
    const kinds = [...new Set(filaments.map((film) => film.type).filter(Boolean))];
    return [row, kinds.join(', ')];
  }

  function renderLast(one) {
    const box = $('home-last');
    $('home-last-part').hidden = !one;
    home.last = one && one.path;
    if (!one) { box.replaceChildren(); return; }
    const file = home.files.get(one.path) || {};
    const facts = [];
    const fact = (label, ...value) => facts.push(el('div', { className: label === t('Process') ? 'home-process' : '' }, el('dt', { textContent: label }), el('dd', {}, ...value)));
    if (file.printer) fact(t('Printer'), [file.printer, ...(file.nozzles.length ? [`${file.nozzles.join(' / ')} mm`] : [])].join(' · '));
    if (file.process) fact(t('Process'), file.process);
    if (file.plates && file.plates.length) fact(t('Plates'), [file.plates.length, ...(file.objects > 1 ? [fmt(t('%1% objects'), file.objects)] : [])].join(' · '));
    if (file.filaments && file.filaments.length) fact(t('Filaments'), ...swatches(file.filaments));
    const go = el('button', { type: 'button', className: 'primary', textContent: t('Open') });
    go.addEventListener('click', () => open(one));
    const folder = el('button', { type: 'button', textContent: t('Show in folder') });
    folder.addEventListener('click', () => attempt(() => showInFolder(one)));
    const saved = when(file.saved);
    const what = el('div', { className: 'home-what' },
      el('h3', { textContent: one.name, title: one.path }),
      el('p', { className: 'home-sub', textContent: [one.folder, saved && `${t('Saved')}: ${saved}`].filter(Boolean).join(' · ') }),
      el('dl', {}, ...facts),
      el('div', { className: 'home-row' }, go, folder));
    box.replaceChildren(coverBox(one.path), what);
    // The project's other plates fill what a wide window leaves.
    const plates = (file.plates || []).filter((plate) => plate.picture);
    if (plates.length > 1) {
      const some = plates.slice(0, 8);
      const list = el('ul', { className: 'home-plates' }, ...some.map((plate) => el('li', { title: plate.name || fmtPlate(plate.plate) },
        coverBox(one.path, plate.plate), el('span', { className: 'home-sub', textContent: plate.name || fmtPlate(plate.plate) }))));
      // In two rows, side by side.
      list.style.gridTemplateColumns = `repeat(${Math.ceil(some.length / 2)}, 104px)`;
      box.append(list);
    }
    box.oncontextmenu = (event) => { event.preventDefault(); showMenu(event.clientX, event.clientY, menuOf(one)); };
    ask(one.path);
  }
  const fmtPlate = (number) => `${t('Plate')} ${number}`;

  // ---- the page ----

  const lower = (text) => text.toLocaleLowerCase();
  function listed(last) {
    const wanted = lower(home.search).split(/\s+/).filter(Boolean);
    const out = home.recent.filter((one) => one !== last && wanted.every((word) => lower(`${one.name} ${one.folder}`).includes(word)));
    if (home.sort === 'oldest') out.reverse();
    if (home.sort === 'name') out.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }));
    return out;
  }

  function render() {
    if (!home.recent) return;
    const at = document.activeElement && document.activeElement.closest('.home-card');
    const focused = at && $('home-recent').contains(at) ? at.dataset.path : null;
    const none = !home.recent.length;
    $('home-empty').hidden = !none;
    $('home-full').hidden = none;
    for (const id of ['home-new', 'home-open', 'home-search', 'home-sorting']) $(id).hidden = none;
    const last = lastProject();
    renderLast(last);
    const rows = listed(last);
    watch.disconnect();
    const cards = rows.map(cardFor);
    $('home-recent').replaceChildren(...cards);
    for (const card of cards) watch.observe(card);
    $('home-recent-part').hidden = !rows.length && !home.search;
    $('home-nothing').hidden = rows.length > 0 || !home.search;
    const again = focused && cardOf(focused);
    if (again) focusCard(again);
  }

  function take(answer) {
    home.recent = answer.recent;
    // The files are asked about afresh: they may have changed since.
    home.turn += 1;
    home.tries = 0;
    home.asked.clear();
    clearTimeout(home.timer);
    const known = new Set(home.recent.map((one) => one.path));
    for (const path of home.files.keys()) if (!known.has(path)) home.files.delete(path);
    for (const key of home.covers.keys()) {
      const path = key.slice(key.indexOf('|', key.indexOf('|') + 1) + 1);
      if (!known.has(path) || key !== coverKey(path, key.split('|')[1] || null)) home.covers.delete(key);
    }
    render();
  }

  async function load() {
    const page = pageOf(home.section);
    if (page) { await page.load(); return; }
    take(await call('home_recent'));
    // Beside it, and never in its way.
    PrintLog.renderLast().catch(() => {});
  }

  // ---- the sections ----

  function showSection(section) {
    const was = home.section;
    home.section = section;
    for (const one of SECTIONS) {
      const tab = $(`home-to-${one}`);
      tab.setAttribute('aria-selected', String(one === section));
      tab.tabIndex = one === section ? 0 : -1;
      for (const part of document.querySelectorAll(`[data-section="${one}"]`)) part.hidden = one !== section;
    }
    if (section !== was && pageOf(was)) pageOf(was).leave();
  }
  function goSection(section) {
    remembered.set('home.section', section);
    showSection(section);
    return attempt(load);
  }
  // Another tab is looked at.
  function leave() { if (pageOf(home.section)) pageOf(home.section).leave(); }

  // ---- the keys ----

  const focusCard = (card) => { const on = card.querySelector('button'); if (on) on.focus(); };

  function walk(event) {
    const card = event.target.closest('.home-card');
    if (!card) return;
    const cards = [...$('home-recent').children];
    const at = cards.indexOf(card);
    // As many in a row as stand as high as the first.
    const across = cards.filter((one) => one.offsetTop === cards[0].offsetTop).length;
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, ArrowDown: at + across, ArrowUp: at - across, Home: 0, End: cards.length - 1 }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      if (cards[to]) focusCard(cards[to]);
      return;
    }
    const one = home.recent.find((entry) => entry.path === card.dataset.path);
    if (one && (event.key === 'Delete' || event.key === 'Backspace')) { event.preventDefault(); remove(one); }
  }

  function init() {
    watch = new IntersectionObserver((entries) => {
      for (const entry of entries) if (entry.isIntersecting) ask(entry.target.dataset.path);
    }, { root: $('home-body'), rootMargin: '300px' });
    Library.init();
    PrintLog.init();
    showSection(SECTIONS.includes(remembered.get('home.section')) ? remembered.get('home.section') : 'recent');
    for (const section of SECTIONS) $(`home-to-${section}`).addEventListener('click', () => goSection(section));
    $('home-sections').addEventListener('keydown', (event) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
      const to = step && SECTIONS[SECTIONS.indexOf(home.section) + step];
      if (!to) return;
      event.preventDefault();
      goSection(to);
      $(`home-to-${to}`).focus();
    });
    home.sort = SORTS[remembered.get('home.sort')] ? remembered.get('home.sort') : 'opened';
    const sort = $('home-sort');
    sort.replaceChildren(...Object.entries(SORTS).map(([value, label]) => el('option', { value, textContent: t(label) })));
    sort.value = home.sort;
    listbox(sort);
    sort.addEventListener('change', () => { home.sort = sort.value; remembered.set('home.sort', home.sort); render(); });
    const search = $('home-search');
    search.addEventListener('input', () => { home.search = search.value.trim(); render(); });
    search.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && search.value) { event.preventDefault(); search.value = ''; home.search = ''; render(); }
      if (event.key === 'ArrowDown' && $('home-recent').firstElementChild) { event.preventDefault(); focusCard($('home-recent').firstElementChild); }
    });
    $('home-recent').addEventListener('keydown', walk);
    for (const id of ['home-new', 'home-empty-new']) $(id).addEventListener('click', () => attempt(newProject));
    for (const id of ['home-open', 'home-empty-open']) $(id).addEventListener('click', () => attempt(() => openProject()));
    document.addEventListener('keydown', (event) => {
      if (state.tab !== 'home' || document.querySelector('dialog[open]')) return;
      const command = event.ctrlKey || event.metaKey;
      const typing = event.target.matches('input, select, textarea');
      if (!event.altKey && !event.shiftKey && ((command && event.key.toLowerCase() === 'f') || (!command && !typing && event.key === '/'))) {
        event.preventDefault();
        const page = pageOf(home.section);
        const field = page ? page.search() : search;
        field.focus();
        field.select();
      }
    });
    document.addEventListener('visibilitychange', () => { if (state.tab === 'home' && !document.hidden) attempt(load); });
  }

  // Files dropped while Home is shown: one project file is opened, anything
  // else goes on the plate. Whether they were taken.
  async function dropped(paths) {
    if (state.tab !== 'home' || document.querySelector('dialog[open]')) return false;
    if (paths.length === 1 && /\.3mf$/i.test(paths[0])) { await attempt(() => openProject(paths[0])); return true; }
    await attempt(() => selectTab('prepare'));
    return false;
  }

  return { init, load, leave, dropped, trimmed, when, size, cube: () => icon(ICON.cube), section: () => home.section, goSection };
})();
