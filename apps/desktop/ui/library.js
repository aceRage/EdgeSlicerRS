'use strict';

// The Library, a section of Home (resources/web/home/home.js,
// `renderLibrary`): the model files in the folders the person picked.
//
// The session has the files, finds and sorts them (`library_files`) and
// scans the folders (`library_state` says how far it is). Here stand only
// the cards near the screen: the others are room in the list, and what they
// show is asked for as they come near.

/* global call, sendBytes, state, $, el, t, fmt, attempt, tauri, say, pick, remembered, listbox, showMenu,
   openProject, selectTab, Home */

const Library = (() => {
  const SORTS = { newest: 'Newest first', oldest: 'Oldest first', added: 'Recently added', name: 'Name', size: 'Largest first' };
  const TYPES = { '3mf': '3MF', stl: 'STL', step: 'STEP', obj: 'OBJ', amf: 'AMF' };
  const ADDED = { week: 'Last 7 days', month: 'Last 30 days', year: 'Last 12 months', older: 'Older' };
  // The filters in the order they stand; the last three wait behind "More
  // filters" until one of them is used.
  const GROUPS = { folder: 'Folders', type: 'Type', category: 'Category', added: 'Added', vendor: 'Vendor', license: 'License', designer: 'Designer' };
  const MORE = ['vendor', 'license', 'designer'];
  const MOST_VALUES = 8;
  const MOST_COVERS = 4;
  const MOST_HELD = 400;
  // The cards asked for at a time, and the sizes they stand in.
  const PAGE = 100;
  const [NARROWEST, GAP, WORDS] = [190, 12, 52];

  const lib = {
    known: null, // `library_state`
    cards: new Map(), // by their place in the list
    total: 0, of: 0, groups: {},
    picked: Object.fromEntries(Object.keys(GROUPS).map((group) => [group, new Set()])),
    more: false, wide: new Set(),
    text: '', sort: 'newest',
    at: -1, chosen: null, // the card picked: its place, and itself
    turn: 0, asked: new Set(), timer: 0,
  };
  const shown = () => state.tab === 'home' && Home.section() === 'library';

  // ---- covers ----

  // By file, its date and the plate: a canvas, or null for none.
  const covers = new Map();
  const wanted = [];
  let [fetching, soon] = [0, 0];
  const coverKey = (card, plate) => `${card.id}|${card.changed}|${card.bytes}|${plate ?? ''}`;

  function coverBox(card, plate = null) {
    const held = covers.get(coverKey(card, plate));
    const box = el('span', { className: 'home-cover' }, held ? copyOf(held) : Home.cube());
    box.dataset.cover = coverKey(card, plate);
    if (held === undefined && card.cover) {
      const waiting = wanted.findIndex((one) => one.key === box.dataset.cover);
      if (waiting >= 0) wanted.splice(waiting, 1);
      // What came into view last is looked at now.
      wanted.unshift({ key: box.dataset.cover, id: card.id, plate });
      // Once the cards stand on the page.
      if (!soon) soon = setTimeout(() => { soon = 0; fetchCovers(); }, 0);
    }
    return box;
  }
  // The same picture may stand in two places: the card and the details.
  function copyOf(picture) {
    const out = el('canvas', { width: picture.width, height: picture.height, className: picture.className });
    out.getContext('2d').drawImage(picture, 0, 0);
    return out;
  }
  const standing = (key) => $('library').querySelectorAll(`[data-cover="${key}"]`);
  function fetchCovers() {
    while (fetching < MOST_COVERS && wanted.length && shown()) {
      const one = wanted.shift();
      // Scrolled away meanwhile.
      if (!standing(one.key).length) continue;
      fetching += 1;
      sendBytes('library_cover', one.plate === null ? { id: one.id } : { id: one.id, plate: one.plate })
        .then((bytes) => (bytes.byteLength ? Home.trimmed(bytes) : null))
        // One that takes long is asked for again when it is next looked at.
        .catch(() => undefined)
        .then((picture) => {
          fetching -= 1;
          if (picture !== undefined) {
            covers.set(one.key, picture);
            if (covers.size > MOST_HELD) covers.delete(covers.keys().next().value);
          }
          if (picture) for (const box of standing(one.key)) box.replaceChildren(copyOf(picture), ...box.querySelectorAll('.lib-tags'));
          fetchCovers();
        });
    }
  }

  // ---- asking ----

  const question = () => ({
    text: lib.text, sort: lib.sort,
    picked: Object.fromEntries(Object.entries(lib.picked).filter(([, values]) => values.size).map(([group, values]) => [group, [...values]])),
  });

  // Asks for the list afresh. `keep`: the place scrolled to stays.
  async function find(keep = false) {
    const turn = lib.turn += 1;
    const scroll = $('lib-scroll');
    const from = keep ? pageOf(firstSeen()) : 0;
    const found = await call('library_files', { ...question(), from, count: PAGE });
    if (turn !== lib.turn) return;
    lib.total = found.total;
    lib.of = found.of;
    lib.groups = found.groups;
    lib.cards.clear();
    lib.asked = new Set([from]);
    found.cards.forEach((card, at) => lib.cards.set(from + at, card));
    // A value no file has any more is not picked any more.
    for (const [group, values] of Object.entries(lib.picked)) {
      for (const value of values) if (!(found.groups[group] || []).some((one) => one.value === value)) values.delete(value);
    }
    if (!keep) scroll.scrollTop = 0;
    // The file picked stays so, wherever it is now.
    lib.at = -1;
    if (lib.chosen) {
      for (const [at, card] of lib.cards) if (card.id === lib.chosen.id) { lib.at = at; lib.chosen = card; }
      if (!keep && lib.at < 0) lib.chosen = null;
    }
    render();
  }
  const pageOf = (at) => Math.floor(at / PAGE) * PAGE;
  async function fetchPage(from) {
    if (lib.asked.has(from)) return;
    lib.asked.add(from);
    const turn = lib.turn;
    const found = await call('library_files', { ...question(), from, count: PAGE }).catch(() => null);
    if (turn !== lib.turn) return;
    if (!found) { lib.asked.delete(from); return; }
    found.cards.forEach((card, at) => lib.cards.set(from + at, card));
    place(true);
  }

  // What is known of the folders; asked again while they are scanned.
  async function know(look = false) {
    clearTimeout(lib.timer);
    const before = lib.known;
    take(await call('library_state', { look }));
    const ended = before && before.scanning && !lib.known.scanning;
    if (!before || ended || before.files !== lib.known.files) await find(Boolean(before));
  }
  function take(known) {
    lib.known = known;
    renderStatus();
    if ($('lib-folders').open) renderFolders();
    clearTimeout(lib.timer);
    if (known.scanning && shown()) lib.timer = setTimeout(() => { if (shown()) know().catch(() => {}); }, 250);
  }
  // A change of the folders or of what is hidden, and what comes of it.
  const change = (name, args = {}) => attempt(async () => {
    take(await call(name, args));
    await find(true);
  });

  // ---- the cards ----

  const grid = { across: 1, width: 0, height: 0 };
  function measure() {
    const wide = $('lib-grid').clientWidth;
    grid.across = Math.max(1, Math.floor((wide + GAP) / (NARROWEST + GAP)));
    grid.width = (wide - GAP * (grid.across - 1)) / grid.across;
    grid.height = Math.round(grid.width * 3 / 4) + Math.round(WORDS * Math.max(1, Prefs.textFactor()));
  }
  const firstSeen = () => (grid.height ? Math.max(0, Math.floor($('lib-scroll').scrollTop / (grid.height + GAP))) * grid.across : 0);

  // Puts the cards near the screen where they belong and takes the others
  // away. `afresh`: what they show may be another.
  const nodes = new Map();
  function place(afresh = false) {
    const list = $('lib-grid');
    const rows = Math.ceil(lib.total / grid.across);
    list.style.height = `${Math.max(0, rows * (grid.height + GAP) - GAP)}px`;
    const scroll = $('lib-scroll');
    const top = scroll.scrollTop - list.offsetTop;
    const from = Math.max(0, Math.floor(top / (grid.height + GAP)) - 2) * grid.across;
    const to = Math.min(lib.total, (Math.ceil((top + scroll.clientHeight) / (grid.height + GAP)) + 2) * grid.across);
    for (const [at, node] of nodes) if (at < from || at >= to || afresh) { node.remove(); nodes.delete(at); }
    const fresh = [];
    for (let at = from; at < to; at += 1) {
      let node = nodes.get(at);
      if (!node) {
        const card = lib.cards.get(at);
        if (!card) fetchPage(pageOf(at));
        node = card ? cardFor(card, at) : el('div', { className: 'home-card lib-card waiting' });
        nodes.set(at, node);
        fresh.push(node);
      }
      node.style.width = `${grid.width}px`;
      node.style.height = `${grid.height}px`;
      node.style.transform = `translate(${(at % grid.across) * (grid.width + GAP)}px, ${Math.floor(at / grid.across) * (grid.height + GAP)}px)`;
    }
    list.append(...fresh);
    mark();
  }

  function cardFor(card, at) {
    const tags = el('span', { className: 'lib-tags' }, ...[TYPES[card.kind], card.sliced && t('Sliced'), card.plates.length > 1 && `${card.plates.length} ${t('plates')}`]
      .filter(Boolean).map((text) => el('span', { textContent: text })));
    const cover = coverBox(card);
    cover.append(tags);
    const node = el('div', { className: `home-card lib-card${card.stale ? ' stale' : ''}`, id: `lib-card-${at}`, title: card.path }, cover,
      el('span', { className: 'home-words' }, el('span', { className: 'home-name', textContent: card.title }), el('span', { className: 'home-sub', textContent: card.place })));
    node.setAttribute('role', 'option');
    node.setAttribute('aria-label', [card.title, TYPES[card.kind], card.place].join(', '));
    node.setAttribute('aria-posinset', at + 1);
    node.setAttribute('aria-setsize', lib.total);
    node.dataset.at = at;
    return node;
  }
  // Shows which card is picked.
  function mark() {
    for (const [at, node] of nodes) node.setAttribute('aria-selected', String(at === lib.at));
    if (nodes.has(lib.at)) $('lib-grid').setAttribute('aria-activedescendant', `lib-card-${lib.at}`);
    else $('lib-grid').removeAttribute('aria-activedescendant');
  }

  function choose(at) {
    const card = lib.cards.get(at);
    if (!card) return;
    lib.at = at;
    lib.chosen = card;
    mark();
    renderDetails();
  }
  // Goes to a card with the keys: it is brought into view.
  function go(at) {
    if (at < 0 || at >= lib.total) return;
    const scroll = $('lib-scroll');
    const top = $('lib-grid').offsetTop + Math.floor(at / grid.across) * (grid.height + GAP);
    if (top < scroll.scrollTop) scroll.scrollTop = at < grid.across ? 0 : top - GAP;
    else if (top + grid.height > scroll.scrollTop + scroll.clientHeight) scroll.scrollTop = top + grid.height - scroll.clientHeight + GAP;
    place();
    choose(at);
  }

  // ---- what is done with a file ----

  // A 3MF is opened as a project; a mesh is put on the plate, as when it is
  // dropped there (`library_open`).
  const open = (card) => attempt(async () => {
    if (card.kind === '3mf') await openProject(card.path);
    else await add(card);
  }).finally(after);
  async function add(card) {
    await selectTab('prepare');
    await window.EdgeGL.editor.takeFiles([card.path]);
  }
  // A file that was not there any more leaves the list.
  function after() { if (shown()) change('library_scan'); }
  async function showInFolder(card) {
    if (tauri) await tauri.core.invoke('show_library', { id: card.id });
    else say(card.path);
  }
  function menuOf(card) {
    return [
      ...(card.kind === '3mf' ? [[t('Open'), () => open(card), { disabled: card.stale }]] : []),
      [t('Add to current project'), () => attempt(() => add(card)), { disabled: card.stale }],
      [t('Show in folder'), () => attempt(() => showInFolder(card)), { disabled: card.stale }],
      null,
      [t('Hide from Library'), () => { if (lib.chosen && lib.chosen.id === card.id) lib.chosen = null; change('library_hide', { id: card.id }); }],
    ];
  }

  function renderDetails() {
    const box = $('lib-details');
    const card = lib.chosen;
    box.hidden = !card;
    $('library').classList.toggle('picked', Boolean(card));
    if (!card) { box.replaceChildren(); return; }
    const facts = [
      [t('Type'), [TYPES[card.kind], card.sliced && t('Sliced')].filter(Boolean).join(' · ')],
      [t('Size'), Home.size(card.bytes)],
      [t('Changed'), Home.when(card.changed)],
      [t('Designer'), card.designer], [t('Category'), card.category], [t('Vendor'), card.vendor], [t('License'), card.license],
    ].filter(([, value]) => value).map(([label, value]) => el('div', {}, el('dt', { textContent: label }), el('dd', { textContent: value, title: value })));
    const first = card.kind === '3mf' ? t('Open') : t('Add to current project');
    const act = el('button', { type: 'button', className: 'primary', textContent: first, disabled: card.stale });
    act.addEventListener('click', () => open(card));
    const more = el('button', { type: 'button', className: 'quiet', textContent: '⋯', title: t('More') });
    more.setAttribute('aria-label', `${t('More')}: ${card.title}`);
    more.setAttribute('aria-haspopup', 'menu');
    more.addEventListener('click', () => { const at = more.getBoundingClientRect(); showMenu(at.left, at.bottom + 2, menuOf(card)); });
    const buttons = el('div', { className: 'home-row' }, act);
    if (card.kind === '3mf') {
      const into = el('button', { type: 'button', textContent: t('Add to project'), title: t('Add to current project'), disabled: card.stale });
      into.addEventListener('click', () => attempt(() => add(card)));
      buttons.append(into);
    }
    buttons.append(more);
    const close = el('button', { type: 'button', className: 'quiet lib-close', textContent: '×', title: t('Close') });
    close.setAttribute('aria-label', t('Close'));
    close.addEventListener('click', () => { lib.chosen = null; lib.at = -1; renderDetails(); layout(); $('lib-grid').focus(); });
    const plates = card.plates.length > 1 ? [el('h4', { className: 'caps', textContent: t('Plates') }),
      el('ul', { className: 'lib-plates' }, ...card.plates.slice(0, 64).map((name, at) => {
        const words = name || `${t('Plate')} ${at + 1}`;
        return el('li', { title: words }, coverBox({ ...card, cover: true }, at + 1), el('span', { className: 'home-sub', textContent: words }));
      }))] : [];
    box.replaceChildren(close, coverBox(card), el('div', { className: 'lib-what' },
      el('h3', { textContent: card.title, title: card.path }), el('p', { className: 'home-sub', textContent: card.place, title: card.path }),
      ...(card.stale ? [el('p', { className: 'home-sub warn', textContent: t('Not reachable, showing the files from the last scan') })] : []),
      el('dl', {}, ...facts), ...plates), buttons);
    layout();
  }

  // ---- the filters ----

  const nameOf = (group, value) => {
    if (group === 'folder') return value.split(/[\\/]/).filter(Boolean).pop() || value;
    if (group === 'type') return TYPES[value] || value;
    if (group === 'added') return t(ADDED[value]);
    return value || t({ license: 'Not set', designer: 'Unknown' }[group] || 'None');
  };
  function renderFilters() {
    const box = $('lib-filters');
    const focused = box.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    const parts = [];
    let folded = false;
    for (const [group, label] of Object.entries(GROUPS)) {
      const values = lib.groups[group] || [];
      const picked = lib.picked[group];
      // One worth showing tells files apart; the folders always stand here.
      if (values.length < (group === 'folder' ? 1 : 2)) continue;
      if (MORE.includes(group) && !lib.more && !picked.size) { folded = true; continue; }
      const rows = [];
      if (group === 'folder') rows.push(filter(group, null, t('All folders'), lib.of, !picked.size));
      const all = lib.wide.has(group) || values.length <= MOST_VALUES + 2;
      for (const [at, one] of values.entries()) {
        if (!all && at >= MOST_VALUES && !picked.has(one.value)) continue;
        rows.push(filter(group, one.value, nameOf(group, one.value), one.files, picked.has(one.value)));
      }
      if (values.length > MOST_VALUES + 2) {
        rows.push(link(`${group}|more`, all ? t('Fewer') : `+${values.length - MOST_VALUES} ${t('more')}`, () => { if (all) lib.wide.delete(group); else lib.wide.add(group); renderFilters(); }));
      }
      const part = el('section', {}, el('h3', { className: 'caps', textContent: t(label) }), ...rows);
      part.setAttribute('role', 'group');
      part.setAttribute('aria-label', t(label));
      parts.push(part);
    }
    if (folded || lib.more) parts.push(link('more', lib.more ? t('Fewer filters') : t('More filters'), () => { lib.more = !lib.more; renderFilters(); }));
    const used = Object.values(lib.picked).some((values) => values.size);
    if (used) parts.push(link('clear', t('Clear filters'), () => { for (const values of Object.values(lib.picked)) values.clear(); attempt(() => find()); }));
    $('lib-filter').classList.toggle('on', used);
    box.replaceChildren(...parts);
    const again = focused && [...box.querySelectorAll('button')].find((one) => one.dataset.key === focused);
    if (again) again.focus();
  }
  function link(key, words, act) {
    const node = el('button', { type: 'button', className: 'lib-link', textContent: words });
    node.dataset.key = key;
    node.addEventListener('click', act);
    return node;
  }
  function filter(group, value, name, files, on) {
    const folder = group === 'folder' && value !== null && lib.known && lib.known.folders.find((one) => one.path === value);
    const node = el('button', { type: 'button', className: 'lib-filter', title: folder ? folder.shown : name },
      el('span', { className: 'home-name', textContent: name }));
    if (folder && folder.reach !== 'whole') node.append(el('span', { className: 'lib-off', textContent: folder.reach === 'offline' ? t('Offline') : t('Incomplete') }));
    node.append(el('span', { className: 'lib-count', textContent: files }));
    node.classList.toggle('off', Boolean(folder) && folder.reach === 'offline');
    node.setAttribute('aria-pressed', String(on));
    node.dataset.key = `${group}|${value}`;
    node.addEventListener('click', () => {
      const picked = lib.picked[group];
      if (value === null) picked.clear();
      else if (picked.has(value)) picked.delete(value);
      else picked.add(value);
      attempt(() => find());
    });
    return node;
  }

  // ---- what stands over the cards ----

  function ago(seconds) {
    const minutes = Math.round((Date.now() / 1000 - seconds) / 60);
    if (minutes >= 24 * 60 || minutes < 0) return Home.when(seconds);
    const words = new Intl.RelativeTimeFormat(document.documentElement.lang || undefined, { numeric: 'auto', style: 'short' });
    return minutes < 60 ? words.format(-minutes, 'minute') : words.format(-Math.round(minutes / 60), 'hour');
  }
  function renderStatus() {
    const { known } = lib;
    const words = [];
    if (known.scanning) {
      const { files, read, of } = known.progress;
      words.push([t('Scanning...'), of ? `${read} / ${of}` : files ? `${files} ${t('files')}` : ''].filter(Boolean).join(' '));
    } else if (known.scanned) words.push(`${known.files} ${t('files')}`, `${t('Scanned')} ${ago(known.scanned)}`);
    const line = $('lib-status');
    line.replaceChildren(el('span', { textContent: words.join(' · ') }));
    if (known.hidden) line.append(el('span', { textContent: ` · ${known.hidden} ${t('hidden')} ` }), link('unhide', t('Show them again'), () => change('library_unhide')));
    $('lib-again').disabled = known.scanning;
    const notes = known.folders.flatMap((folder) => {
      const out = [];
      if (folder.scanned && folder.reach === 'offline') out.push(t('Not reachable, showing the files from the last scan'));
      if (folder.reach === 'part') out.push(fmt(t('%1% places in it could not be read; the files last seen there are shown'), folder.unread));
      if (folder.limited) out.push(t('Too many files: the Library shows the first 100,000'));
      return out.map((text) => el('p', { textContent: `${folder.name}: ${text}`, title: folder.shown }));
    });
    if (known.problem) notes.push(el('p', { textContent: known.problem }));
    $('lib-notes').replaceChildren(...notes);
    $('lib-notes').hidden = !notes.length;
  }

  function render() {
    const none = !lib.known || !lib.known.folders.length;
    $('lib-none').hidden = !none;
    $('lib-full').hidden = none;
    for (const id of ['lib-manage', 'lib-filter', 'lib-search', 'lib-sorting']) $(id).hidden = none;
    if (none) return;
    $('lib-search').placeholder = fmt(t('Search %1% files'), lib.of);
    renderStatus();
    renderFilters();
    renderDetails();
    const empty = $('lib-empty');
    empty.hidden = lib.total > 0;
    empty.textContent = lib.of ? t('Nothing matches your search.') : lib.known.scanning ? t('Scanning...') : t('No model files in your Library folders yet.');
    layout(true);
  }
  function layout(afresh = false) {
    const before = grid.width;
    measure();
    if (grid.width > 0) place(afresh || before !== grid.width);
  }

  // ---- the folders ----

  const addFolder = () => attempt(async () => {
    const path = await pick('folder', '', t('Add a folder to the Library'));
    if (!path) return;
    take(await call('library_folder_add', { path }));
    await find(true);
  });
  function folderRow(folder) {
    const set = (values) => change('library_folder_set', { path: folder.path, ...values });
    const inside = el('input', { type: 'checkbox', checked: folder.recursive });
    inside.addEventListener('change', () => set({ recursive: inside.checked }));
    const fields = [['category', 'Category'], ['vendor', 'Vendor'], ['license', 'License']].map(([key, label]) => {
      const field = el('input', { type: 'text', value: folder[key], maxLength: 80, autocomplete: 'off', spellcheck: false });
      field.dataset.key = `${folder.path}|${key}`;
      field.setAttribute('list', `lib-known-${key}`);
      field.addEventListener('change', () => set({ [key]: field.value }));
      return el('label', {}, el('span', { textContent: t(label) }), field);
    });
    const off = el('button', { type: 'button', textContent: t('Remove') });
    off.setAttribute('aria-label', `${t('Remove')}: ${folder.name}`);
    off.addEventListener('click', () => change('library_folder_remove', { path: folder.path }));
    const facts = [!folder.scanned ? t('Not scanned yet') : folder.reach === 'offline' ? t('Offline') : '', folder.scanned && `${folder.files} ${t('files')}`,
      folder.links && fmt(t('%1% links not followed'), folder.links), folder.deep && fmt(t('%1% folders too deep'), folder.deep)].filter(Boolean);
    return el('li', {}, el('div', { className: 'lib-folder-head' }, el('span', { className: 'lib-folder-path', textContent: folder.shown, title: folder.shown }),
      el('span', { className: 'home-sub', textContent: facts.join(' · ') }), off),
    el('div', { className: 'lib-folder-tags' }, ...fields, el('label', { className: 'check' }, inside, el('span', { textContent: t('Include subfolders') }))));
  }
  function renderFolders() {
    const list = $('lib-folder-list');
    // Not under the hands of who is writing.
    if (list.contains(document.activeElement) && document.activeElement.type === 'text') return;
    list.replaceChildren(...lib.known.folders.map(folderRow));
    for (const key of ['category', 'vendor', 'license']) {
      const words = new Set(lib.known.folders.map((folder) => folder[key]).filter(Boolean));
      if (key === 'license') for (const word of ['Commercial', 'Personal use only']) words.add(t(word));
      $(`lib-known-${key}`).replaceChildren(...[...words].map((value) => el('option', { value })));
    }
  }
  function manage() {
    renderFolders();
    $('lib-folders').showModal();
  }

  // ---- the page ----

  const load = () => know(true);
  // Another section or tab is looked at: no more covers are made.
  function leave() {
    clearTimeout(lib.timer);
    wanted.length = 0;
    call('library_rest').catch(() => {});
  }

  function keys(event) {
    const at = lib.at < 0 ? firstSeen() : lib.at;
    const across = grid.across;
    const rows = Math.max(1, Math.floor($('lib-scroll').clientHeight / (grid.height + GAP)));
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, ArrowDown: at + across, ArrowUp: at - across, Home: 0, End: lib.total - 1,
      PageDown: Math.min(lib.total - 1, at + rows * across), PageUp: Math.max(0, at - rows * across) }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      go(lib.at < 0 && event.key.startsWith('Arrow') ? at : to);
    } else if (event.key === 'Enter' && lib.chosen && !lib.chosen.stale) {
      event.preventDefault();
      open(lib.chosen);
    } else if ((event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) && lib.chosen && nodes.has(lib.at)) {
      event.preventDefault();
      const box = nodes.get(lib.at).getBoundingClientRect();
      showMenu(box.left + 12, box.top + 12, menuOf(lib.chosen));
    }
  }

  function init() {
    lib.sort = SORTS[remembered.get('library.sort')] ? remembered.get('library.sort') : 'newest';
    const sort = $('lib-sort');
    sort.replaceChildren(...Object.entries(SORTS).map(([value, label]) => el('option', { value, textContent: t(label) })));
    sort.value = lib.sort;
    listbox(sort);
    sort.addEventListener('change', () => { lib.sort = sort.value; remembered.set('library.sort', lib.sort); attempt(() => find()); });
    const search = $('lib-search');
    const look = () => { lib.text = search.value.trim(); attempt(() => find()); };
    search.addEventListener('input', look);
    search.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && search.value) { event.preventDefault(); search.value = ''; look(); }
      if (event.key === 'ArrowDown' && lib.total) { event.preventDefault(); $('lib-grid').focus(); go(0); }
    });
    const list = $('lib-grid');
    const cardAt = (event) => { const node = event.target.closest('[data-at]'); return node ? Number(node.dataset.at) : -1; };
    list.addEventListener('click', (event) => { if (cardAt(event) >= 0) choose(cardAt(event)); });
    list.addEventListener('dblclick', (event) => { const card = lib.cards.get(cardAt(event)); if (card && !card.stale) open(card); });
    list.addEventListener('contextmenu', (event) => {
      const at = cardAt(event);
      if (at < 0) return;
      event.preventDefault();
      choose(at);
      showMenu(event.clientX, event.clientY, menuOf(lib.cards.get(at)));
    });
    list.addEventListener('keydown', keys);
    let drawing = 0;
    $('lib-scroll').addEventListener('scroll', () => { if (!drawing) drawing = requestAnimationFrame(() => { drawing = 0; place(); }); }, { passive: true });
    new ResizeObserver(() => requestAnimationFrame(() => { if (shown() && lib.known) layout(); })).observe($('lib-scroll'));
    for (const id of ['lib-add', 'lib-none-add']) $(id).addEventListener('click', addFolder);
    $('lib-manage').addEventListener('click', manage);
    $('lib-filter').addEventListener('click', () => { const open = $('library').classList.toggle('filters'); $('lib-filter').setAttribute('aria-expanded', String(open)); layout(); });
    $('lib-again').addEventListener('click', () => change('library_scan'));
    $('lib-done').addEventListener('click', () => $('lib-folders').close());
  }

  return { init, load, leave, search: () => $('lib-search') };
})();
