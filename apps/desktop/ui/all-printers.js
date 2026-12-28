'use strict';

// "Printers": every printer at a glance (monitor.html, printer_cards.js of
// the reference): the devices of every model, the Bambu printers added and
// the account's, a card each with its state, file, progress, temperatures
// and what it holds, and Pause / Resume / Stop, asked first as on Device.
// The session asks each printer by itself and answers at once with what is
// known (src/api/all_printers.rs), so one that is off holds up no other
// card. Nothing is asked but while the page is looked at.

const AllPrinters = (() => {
  const POLL = 2500;
  // While a printer is asked for the first time, or was just told something.
  const SOON = 400;
  const ACTIVE = ['printing', 'paused', 'preparing'];
  const RANK = { error: 0, paused: 1, printing: 2, preparing: 2, busy: 2, finished: 3, cancelled: 3, idle: 4, waiting: 5, offline: 6 };

  let rows = [];
  let timer = null;
  let turn = 0;
  // The card of each printer, with what it was last drawn from.
  const cards = new Map();
  // Printers a command or a dial is under way for.
  const busy = new Set();
  // What came of the last thing done to a printer, on its card for a while.
  const outcomes = new Map();
  const SAID = 15000;

  const looking = () => state.tab === 'printers' && !document.hidden;

  // The state a card is sorted, counted and coloured by, and its word.
  function stateOf(row) {
    const answer = row.answer;
    if (answer && answer.reading) return { key: answer.reading.state, word: answer.reading.said };
    if (answer && answer.native === false) return { key: 'waiting', word: t('N/A') };
    if (answer) return { key: 'offline', word: answer.said };
    if (row.connecting) return { key: 'waiting', word: t('connecting...') };
    if (row.account) return row.account.online ? { key: 'waiting', word: t('Online') } : { key: 'offline', word: t('Offline') };
    if (row.connect) return { key: 'waiting', word: 'Not connected' };
    return { key: 'waiting', word: '…' };
  }

  // Working ones first, the one that ends first leading; or by name.
  function sorted() {
    const byName = (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });
    if ($('ap-sort').value === 'name') return [...rows].sort(byName);
    const rank = (row) => RANK[stateOf(row).key] ?? 5;
    const left = (row) => (row.answer && row.answer.reading ? row.answer.reading.left ?? Infinity : Infinity);
    return [...rows].sort((a, b) => {
      const by = rank(a) - rank(b);
      if (by) return by;
      const [x, y] = [left(a), left(b)];
      return x !== y ? x - y : byName(a, b);
    });
  }

  function progress(row, r) {
    const running = ACTIVE.includes(r.state);
    if (!running && !r.file) return [];
    const parts = [el('p', { className: 'ap-file', textContent: r.file || t('N/A'), title: r.file })];
    if (running) {
      const percent = r.percent ?? 0;
      const bar = el('div', { className: 'queue-bar' }, el('span', { style: `width:${percent}%` }));
      bar.setAttribute('role', 'progressbar');
      bar.setAttribute('aria-valuenow', String(percent));
      bar.setAttribute('aria-label', row.name);
      parts.push(bar, el('p', { className: 'ap-line num' },
        el('span', { textContent: r.percent === null ? t('N/A') : `${percent}%` }),
        el('span', { textContent: r.total_layers ? t('Layer: %d/%d').replace('%d', r.layer ?? 0).replace('%d', r.total_layers) : '' }),
        el('span', { textContent: r.left_text ? `-${r.left_text}` : '' })));
    }
    return parts;
  }

  function heaters(caps, r) {
    const shown = caps.heaters.map((cap) => [cap, r.heaters.find((h) => h.id === cap.id)]).filter(([, h]) => h);
    if (!shown.length) return [];
    return [el('dl', { className: 'ap-heaters' }, ...shown.map(([cap, h]) => el('div', { className: h.target ? 'on' : '' },
      el('dt', { textContent: cap.label }),
      el('dd', { className: 'num', textContent: `${Math.round(h.now)}${h.target ? ` / ${Math.round(h.target)}` : ''} °C` }))))];
  }

  function held(r) {
    const slots = r.slots.flatMap((group) => group.slots).filter((slot) => slot.loaded);
    if (!slots.length) return [];
    return [el('div', { className: 'ap-slots' }, ...slots.map((slot) => el('span', {
      className: `swatch${slot.active ? ' active' : ''}`,
      style: slot.color ? `background:${slot.color}` : '',
      title: [slot.name, slot.type].filter(Boolean).join(' '),
    })))];
  }

  function button(row, act, text, enabled, run) {
    const node = el('button', { type: 'button', textContent: text, disabled: !enabled || busy.has(row.row) });
    node.dataset.act = act;
    node.setAttribute('aria-label', `${text}: ${row.name}`);
    node.addEventListener('click', run);
    return node;
  }

  function actions(row) {
    const { answer } = row;
    if (row.connect) return [button(row, 'connect', t('Connect'), true, () => connect(row))];
    if (!answer || !answer.caps) return [];
    const { caps } = answer;
    const now = answer.reading ? answer.reading.state : 'offline';
    const out = [];
    if (now === 'paused' ? caps.resume : caps.pause) {
      out.push(now === 'paused'
        ? button(row, 'pause', t('Resume'), true, () => command(row, 'resume'))
        : button(row, 'pause', t('Pause'), now === 'printing', () => command(row, 'pause')));
    }
    if (caps.stop) out.push(button(row, 'stop', t('Stop'), ACTIVE.includes(now), () => command(row, 'stop')));
    return out;
  }

  function note(row) {
    const { answer } = row;
    if (answer && answer.reading) {
      const { message, said } = answer.reading;
      return message.toLowerCase() === said.toLowerCase() ? '' : message;
    }
    if (answer && answer.native === false) return 'What this printer does is shown on its own page only.';
    if (answer) return answer.error;
    if (row.kind === 'account') return 'Of your Bambu Lab account. Add it on Device, by its address, to see what it does.';
    if (row.failed) return 'The printer could not be reached.';
    if (row.kind === 'bambu' && row.connect) return 'One Bambu Lab printer is connected at a time.';
    if (row.connect) return 'Its key is in the system\'s store, which may ask you first.';
    return '';
  }

  function draw(card, row) {
    const said = stateOf(row);
    const r = row.answer && row.answer.reading;
    const focused = card.contains(document.activeElement) ? document.activeElement.dataset.act : null;
    card.className = `card ap-card state-${said.key}`;
    card.setAttribute('aria-label', `${row.name}, ${said.word}`);
    const text = note(row);
    const acts = actions(row);
    const came = outcomes.get(row.row);
    card.replaceChildren(
      el('header', {},
        el('div', {},
          el('h3', { textContent: row.name, title: row.name }),
          el('p', { className: 'quiet', textContent: [row.model, row.address].filter(Boolean).join(' · ') })),
        el('span', { className: 'ap-state', textContent: said.word })),
      ...(r ? [...progress(row, r), ...heaters(row.answer.caps, r), ...held(r)] : []),
      ...(text ? [el('p', { className: said.key === 'error' ? 'ap-note error' : 'ap-note quiet', textContent: text })] : []),
      ...(acts.length ? [el('div', { className: 'row' }, ...acts)] : []),
      ...(came ? [el('p', { className: came.error ? 'ap-note error' : 'ap-note', role: 'status', textContent: came.text })] : []));
    if (focused) {
      const again = card.querySelector(`[data-act="${focused}"]`);
      if (again) again.focus();
    }
  }

  function render() {
    const shown = sorted();
    for (const id of [...cards.keys()]) if (!rows.some((row) => row.row === id)) cards.delete(id);
    const nodes = shown.map((row) => {
      if (!cards.has(row.row)) cards.set(row.row, { node: el('article'), drawn: '' });
      const card = cards.get(row.row);
      // Drawn again only when something of it changed.
      const is = JSON.stringify([row, busy.has(row.row), outcomes.get(row.row)]);
      if (card.drawn !== is) {
        card.drawn = is;
        draw(card.node, row);
      }
      return card.node;
    });
    const box = $('ap-cards');
    if (nodes.length !== box.children.length || nodes.some((node, at) => box.children[at] !== node)) {
      const focused = box.contains(document.activeElement) ? document.activeElement : null;
      box.replaceChildren(...nodes);
      if (focused) focused.focus();
    }
    // How many do what, by the words on the cards, what wants a look first.
    const said = { error: t('Error'), paused: t('Paused'), printing: t('Printing'), offline: t('Offline') };
    const keys = rows.map((row) => stateOf(row).key);
    const line = Object.keys(said).map((key) => [key, keys.filter((is) => is === key).length]).filter(([, count]) => count)
      .map(([key, count]) => `${key}|${count} ${said[key]}`);
    if ($('ap-counts').dataset.is !== line.join()) {
      $('ap-counts').dataset.is = line.join();
      $('ap-counts').replaceChildren(...line.map((entry) => el('li', { className: `state-${entry.split('|')[0]}`, textContent: entry.split('|')[1] })));
    }
  }

  // The Bambu printer selected on Device is dialled once a run, as there;
  // a session that was lost, again.
  function dial(row) {
    if (row.kind !== 'bambu' || busy.has(row.row)) return;
    let name = '';
    if (row.lost) name = 'bambu_state';
    else if (row.dial && !bambuState.dialled.has(row.dev_id)) name = 'bambu_connect';
    if (!name) return;
    bambuState.dialled.add(row.dev_id);
    call(name, { dev_id: row.dev_id, redial: true }).catch(() => {});
  }

  async function look(args = {}) {
    clearTimeout(timer);
    if (!looking()) return;
    const mine = ++turn;
    let soon = false;
    try {
      const { printers } = await call('all_printers', args);
      if (mine !== turn) return;
      rows = printers;
      $('ap-none').hidden = rows.length > 0;
      $('ap-none').textContent = 'No printer has been added. Choose a printer in Prepare and add yours with "Connect to printer".';
      render();
      rows.forEach(dial);
      soon = rows.some((row) => row.kind === 'host' && row.waiting) || rows.some((row) => row.connecting);
    } catch (error) {
      if (mine !== turn) return;
      $('ap-none').hidden = false;
      $('ap-none').textContent = error.message;
    }
    if (looking()) timer = setTimeout(look, soon ? SOON : POLL);
  }

  // What is done to one printer: its buttons are off until it is over, and
  // what came of it is said on its card.
  async function during(row, act, work) {
    const came = { text: '', error: false };
    outcomes.delete(row.row);
    busy.add(row.row);
    render();
    try {
      came.text = await work() || '';
    } catch (error) {
      came.text = error.message;
      came.error = true;
    }
    busy.delete(row.row);
    if (came.text) {
      outcomes.set(row.row, came);
      setTimeout(() => {
        if (outcomes.get(row.row) !== came) return;
        outcomes.delete(row.row);
        render();
      }, SAID);
    }
    render();
    // The keys stay on the button pressed (the dialog gave them to one that
    // was drawn anew since).
    const again = looking() && document.activeElement === document.body && cards.has(row.row)
      ? cards.get(row.row).node.querySelector(`[data-act="${act}"]`) : null;
    if (again) again.focus();
    await look();
  }

  const command = (row, action) => during(row, action === 'stop' ? 'stop' : 'pause', async () => {
    const args = { row: row.row, action };
    const { confirm } = await call('device_command', args);
    if (!confirm) return '';
    // Device's question about stopping names no printer; here there are
    // several.
    if (!await confirmBox(`${confirm.title}: ${row.name}`, confirm.lines.join('\n\n'), confirm.ok, t('Cancel'))) return '';
    await call('device_command', { ...args, confirmed: true });
    return t('Sent to the printer.');
  });

  function connect(row) {
    if (row.kind === 'host') return look({ connect: true });
    return during(row, 'connect', async () => {
      // Selected as well: Device is on the printer that is connected.
      await call('bambu_select', { dev_id: row.dev_id });
      bambuState.dialled.add(row.dev_id);
      const answer = await call('bambu_connect', { dev_id: row.dev_id });
      if (answer.error || answer.session !== 'connected') throw new Error(answer.error || answer.said || 'The printer could not be reached.');
      return '';
    });
  }

  $('ap-sort').value = remembered.get('printers-sort') === 'name' ? 'name' : 'status';
  listbox($('ap-sort'), { bare: true });
  $('ap-sort').addEventListener('change', () => {
    remembered.set('printers-sort', $('ap-sort').value);
    render();
  });
  document.addEventListener('visibilitychange', () => { if (looking()) look(); });

  return { show: () => look() };
})();
