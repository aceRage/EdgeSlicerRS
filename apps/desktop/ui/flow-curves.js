'use strict';

// Two settings with an editor of their own: "Max flow by layer height"
// (FlowTableField.cpp), rows typed in the filament's pages, and "Flow
// Compensation Model" (CurveEditorDialog.cpp), a curve through points on a
// graph and in a table. What an edit makes of the setting is the
// session's to say (src/api/settings/flow_curves.rs).

/* global t, fmt, el, call, pick, attempt, say, activeId */

(() => {
  const SVG = 'http://www.w3.org/2000/svg';
  const CROSS = 'M4.5 4.5l7 7M11.5 4.5l-7 7';
  const draw = (tag, attributes, ...children) => {
    const node = document.createElementNS(SVG, tag);
    for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
    node.append(...children);
    return node;
  };

  // ---- rows of a layer height, a flow and a speed ----

  // The control of a filament's `filament_adaptive_flow_table`. Its
  // `input` is a fieldset: turned off, all in it is.
  function table(book, option, id, commit) {
    const input = el('fieldset', { id, className: 'flow-table' });
    input.setAttribute('aria-label', option.label);
    const grid = el('div', { className: 'flow-rows' });
    const speed = el('span');
    const add = el('button', { type: 'button', textContent: t('Add row') });
    const unread = el('p', { className: 'set-note warns', hidden: true });
    unread.setAttribute('role', 'status');
    const fromTest = el('button', { type: 'button', textContent: `${t('From a test')}…`, title: t('Adds the result of a Calibration > Max flowrate print, for the layer height it was printed with.') });
    // The preset changes there, which shows these rows anew.
    fromTest.addEventListener('click', () => attempt(async () => {
      await MaxFlow.open({ slot: book.filament });
      if (fromTest.isConnected) fromTest.focus();
    }));
    input.append(unread, grid, el('div', { className: 'row' }, add, fromTest));
    let rows = [];     // [{ cells: [input], remove }]
    let shown = [];    // the texts of each row, as the session gave them
    let asked = 0;
    const where = () => ({ project: activeId(), filament: book.filament });
    const names = { height: t('Layer height'), flow: t('Max flow'), speed: t('Speed') };
    const columns = Object.keys(names);
    const units = [t('mm'), 'mm³/s', 'mm/s'];

    // Sets what an edit makes of the table; an edit that makes nothing
    // shows the rows again.
    async function edit(change, focus) {
      const next = await call('flow_table', { ...where(), ...change });
      const now = await call('flow_table', where());
      if (next.value === now.value) { put(now); return; }
      await commit(next.value);
      put(await call('flow_table', where()));
      if (focus) focus();
    }

    function build(count) {
      rows = Array.from({ length: count }, (_, at) => {
        const cells = columns.map((column, index) => {
          const cell = el('input', { type: 'text', inputMode: 'decimal', autocomplete: 'off', spellcheck: false, className: 'number', title: option.tooltip });
          cell.setAttribute('aria-label', `${names[column]} ${at + 1}`);
          cell.addEventListener('change', () => {
            if (cell.value === shown[at][index]) return;
            attempt(() => edit({ edit: { row: at, column, value: cell.value } }));
          });
          return cell;
        });
        const remove = el('button', { type: 'button', className: 'icon', title: t('Remove this row'), ariaLabel: `${t('Remove this row')} ${at + 1}` },
          draw('svg', { viewBox: '0 0 16 16', 'aria-hidden': 'true' }, draw('path', { d: CROSS })));
        remove.addEventListener('click', () => attempt(() => edit({ remove: at }, () => {
          const next = rows[Math.min(at, rows.length - 1)];
          if (next) next.remove.focus();
        })));
        return { cells, remove };
      });
      grid.replaceChildren(
        el('span', { textContent: names.height }), el('span', { textContent: names.flow }), speed, el('span'),
        ...rows.flatMap((row) => [...row.cells.map((cell, index) => el('span', { className: 'unit' }, cell, el('span', { className: 'opt-unit', textContent: units[index] }))), row.remove]),
      );
    }

    function put(answer) {
      shown = answer.rows;
      unread.textContent = answer.unread || '';
      unread.hidden = !answer.unread;
      if (rows.length !== shown.length) build(shown.length);
      speed.textContent = fmt(t('Speed at %1% mm line'), answer.line_width);
      rows.forEach((row, at) => {
        row.cells.forEach((cell, index) => { cell.value = shown[at][index]; });
        // The one row shown without a table is the flow limit itself.
        row.remove.disabled = rows.length < 2 && !answer.own;
      });
    }

    add.addEventListener('click', () => attempt(() => edit({ add: true }, () => {
      const last = rows[rows.length - 1].cells[0];
      last.focus();
      last.select();
    })));
    const field = el('span', { className: 'opt-field wide' }, input);
    // Asked anew with every answer: the process's line and the filament's
    // flow ratio change what is shown, not the setting.
    const show = () => attempt(async () => {
      const turn = ++asked;
      const answer = await call('flow_table', where());
      const typing = rows.some((row, at) => row.cells.some((cell, index) => cell === document.activeElement && shown[at] && cell.value !== shown[at][index]));
      if (turn === asked && !typing) put(answer);
    });
    return { field, input, show };
  }

  // ---- the curve ----

  const BOX = { width: 560, height: 300, left: 44, right: 14, top: 12, bottom: 38 };

  // Round steps for an axis, `about` of them.
  function ticks(from, to, about) {
    const raw = (to - from) / about;
    const ten = 10 ** Math.floor(Math.log10(raw));
    const step = [1, 2, 5, 10].map((times) => times * ten).find((each) => each >= raw);
    const found = [];
    for (let at = Math.ceil(from / step - 1e-9); at * step <= to + step * 1e-9; at += 1) found.push(Number((at * step).toPrecision(12)));
    return found;
  }

  // Asks for a curve, from the text of the setting; its new text, or null
  // when it is called off or left as it was.
  async function editCurve(option, value) {
    let now = await call('flow_curve', { value });
    const first = now.value;
    let row = 0;
    let view = null;
    let drag = null;
    const dialog = el('dialog', { className: 'curve-dialog' });
    dialog.setAttribute('aria-label', option.label);
    const chart = draw('svg', { viewBox: `0 0 ${BOX.width} ${BOX.height}`, class: 'curve-chart', role: 'img', 'aria-label': option.label });
    const body = el('tbody');
    const status = el('p', { className: 'curve-status' });
    status.setAttribute('role', 'status');
    const button = (label, act, title = '') => {
      const node = el('button', { type: 'button', textContent: t(label), title });
      node.addEventListener('click', () => attempt(act));
      return node;
    };
    const most = fmt(t('Maximum number of points: %d.'), now.most);

    // The lengths shown: all of the curve and a tenth more. While a cell
    // is wrong, those of the curve as it last was.
    let longest = 1;
    const whole = () => {
      if (now.points.length) longest = Math.max(...now.points.map((point) => point[0]), 0.001) * 1.1;
      return { from: 0, to: longest };
    };
    const low = () => Math.min(0, ...now.points.map((point) => point[1]));
    const wide = BOX.width - BOX.left - BOX.right;
    const high = BOX.height - BOX.top - BOX.bottom;
    const toX = (length) => BOX.left + ((length - view.from) / (view.to - view.from)) * wide;
    const toY = (share) => BOX.top + ((1 - share) / (1 - low())) * high;
    const at = (event) => {
      const box = chart.getBoundingClientRect();
      const x = ((event.clientX - box.left) / box.width) * BOX.width;
      const y = ((event.clientY - box.top) / box.height) * BOX.height;
      return [view.from + ((x - BOX.left) / wide) * (view.to - view.from), 1 - ((y - BOX.top) / high) * (1 - low())];
    };

    function paint() {
      const parts = [draw('clipPath', { id: 'curve-clip' }, draw('rect', { x: BOX.left - 7, y: 0, width: wide + 14, height: BOX.height }))];
      const word = (x, y, text, anchor, more = {}) => {
        const node = draw('text', { x, y, 'text-anchor': anchor, ...more });
        node.textContent = text;
        return node;
      };
      for (const length of ticks(view.from, view.to, 8)) {
        parts.push(draw('line', { class: 'curve-line', x1: toX(length), x2: toX(length), y1: BOX.top, y2: BOX.top + high }), word(toX(length), BOX.top + high + 15, String(length), 'middle'));
      }
      for (const share of ticks(low(), 1, 5)) {
        parts.push(draw('line', { class: 'curve-line', x1: BOX.left, x2: BOX.left + wide, y1: toY(share), y2: toY(share) }), word(BOX.left - 7, toY(share) + 4, String(share), 'end'));
      }
      parts.push(word(BOX.left + wide / 2, BOX.height - 5, t('Extrusion length (mm)'), 'middle', { class: 'curve-name' }),
        word(0, 0, t('Flow correction factor'), 'middle', { class: 'curve-name', transform: `translate(11 ${BOX.top + high / 2}) rotate(-90)` }));
      const inside = draw('g', { 'clip-path': 'url(#curve-clip)' });
      if (now.line.length) inside.append(draw('polyline', { class: 'curve', points: now.line.map(([x, y]) => `${toX(x).toFixed(2)},${toY(y).toFixed(2)}`).join(' ') }));
      now.points.forEach(([x, y], index) => {
        const tip = draw('title', {});
        tip.textContent = `${t('Extrusion length (mm)')}: ${now.rows[index][0]}\n${t('Flow correction factor')}: ${now.rows[index][1]}`;
        inside.append(draw('circle', { class: `curve-point${index === row ? ' on' : ''}`, cx: toX(x), cy: toY(y), r: index === row ? 5.5 : 4.5, 'data-row': index }, tip));
      });
      chart.replaceChildren(...parts, inside);
    }

    // The table's rows, made again only when their number changes.
    function list() {
      if (body.children.length !== now.rows.length) {
        body.replaceChildren(...now.rows.map((_, index) => {
          const cells = [t('Extrusion length (mm)'), t('Flow correction factor')].map((name, column) => {
            const cell = el('input', { type: 'text', inputMode: 'decimal', autocomplete: 'off', spellcheck: false, className: 'number' });
            cell.setAttribute('aria-label', `${name} ${index + 1}`);
            cell.addEventListener('focus', () => { row = index; mark(); paint(); });
            cell.addEventListener('input', () => attempt(() => {
              const rows = now.rows.map((each) => [...each]);
              rows[index][column] = cell.value;
              return take({ rows });
            }));
            return el('td', {}, cell);
          });
          return el('tr', {}, el('td', { textContent: String(index + 1) }), ...cells);
        }));
      }
      [...body.children].forEach((line, index) => line.querySelectorAll('input').forEach((cell, column) => {
        if (cell !== document.activeElement || drag) cell.value = now.rows[index][column];
      }));
      mark();
    }

    function mark() {
      [...body.children].forEach((line, index) => {
        line.classList.toggle('on', index === row);
        line.classList.toggle('wrong', index === now.error_row);
      });
    }

    let turn = 0;
    async function take(change, { fit = false } = {}) {
      const mine = ++turn;
      const answer = await call('flow_curve', { rows: now.rows, ...change });
      if (mine !== turn) return;
      now = answer;
      if (answer.row !== null) row = answer.row;
      row = Math.max(0, Math.min(row, now.rows.length - 1));
      if (fit || !view) view = whole();
      show();
    }

    function show() {
      list();
      paint();
      status.textContent = now.error || now.note || '';
      status.classList.toggle('error', Boolean(now.error));
      ok.disabled = Boolean(now.error);
      save.disabled = Boolean(now.error) || !now.rows.length;
      more.disabled = Boolean(now.error && now.rows.length > 1) || now.rows.length >= now.most;
      fewer.disabled = !now.rows.length;
    }

    const more = button('Add point', () => take({ add: row }), most);
    const fewer = button('Remove point', () => take({ rows: now.rows.filter((_, index) => index !== row) }));
    const save = button('Export CSV', async () => {
      const path = await pick('csv_save');
      if (path) { await call('flow_curve', { rows: now.rows, save: path }); say(''); }
    }, t('Export the current points to CSV. This does not save changes to the preset.'));
    const load = button('Import CSV', async () => {
      const path = await pick('csv_open');
      if (path) await take({ load: path }, { fit: true });
    }, `${t('Import points from two CSV columns in table order. Comma or semicolon separators are supported.')}\n${most}`);
    const ok = el('button', { type: 'submit', value: 'ok', className: 'primary', textContent: t('OK') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    cancel.addEventListener('click', () => dialog.close('cancel'));

    chart.addEventListener('pointerdown', (event) => {
      const point = event.target.closest('[data-row]');
      if (!point || event.button !== 0) return;
      event.preventDefault();
      row = Number(point.dataset.row);
      // Held where it was taken hold of; an axis not moved stays as it is.
      const [x, y] = at(event);
      drag = { row, from: [x, y], point: [...now.points[row]] };
      chart.setPointerCapture(event.pointerId);
      mark();
      paint();
    });
    chart.addEventListener('pointermove', (event) => {
      if (!drag) return;
      const [x, y] = at(event);
      const to = [drag.point[0] + x - drag.from[0], drag.point[1] + y - drag.from[1]];
      attempt(() => take({ move: { row: drag.row, x: Math.max(view.from, Math.min(view.to, to[0])), y: to[1] } }));
    });
    for (const end of ['pointerup', 'pointercancel']) chart.addEventListener(end, () => { drag = null; });
    // The wheel moves along the lengths, with Ctrl or Cmd it zooms there.
    chart.addEventListener('wheel', (event) => {
      event.preventDefault();
      const span = view.to - view.from;
      const limit = whole().to;
      const turned = event.deltaY || event.deltaX;
      if (event.ctrlKey || event.metaKey) {
        const wanted = Math.max(0.01, Math.min(limit, span * (turned > 0 ? 1.15 : 1 / 1.15)));
        const here = Math.max(view.from, Math.min(view.to, at(event)[0]));
        const from = Math.max(0, Math.min(limit - wanted, here - ((here - view.from) / span) * wanted));
        view = { from, to: from + wanted };
      } else {
        const from = Math.max(0, Math.min(Math.max(0, limit - span), view.from + Math.sign(turned) * span * 0.08));
        view = { from, to: from + span };
      }
      paint();
    }, { passive: false });
    // Points copied from a sheet or a CSV file take the place of these.
    dialog.addEventListener('paste', (event) => {
      const text = event.clipboardData.getData('text/plain');
      if (!/[\n;]/.test(text.trim())) return;
      event.preventDefault();
      attempt(() => take({ csv: text.replace(/\t/g, text.includes(';') ? ';' : ',') }, { fit: true }));
    });

    const form = el('form', { method: 'dialog' },
      el('h2', { textContent: option.label }),
      el('p', { textContent: t('Drag points on the graph or edit their extrusion length and flow correction factor in the table.\nLengths and factors must strictly increase. The first length must be 0 and the last factor must be 1.') }),
      el('div', { className: 'curve-parts' },
        el('div', { className: 'curve-graph' }, chart, el('div', { className: 'row' },
          more, fewer,
          button('Reset to defaults', () => take({ reset: true }, { fit: true })),
          button('Reset View', () => { view = whole(); paint(); }, t('Show the full curve.')))),
        el('div', { className: 'curve-table' },
          el('div', { className: 'curve-scroll' }, el('table', {}, el('thead', {}, el('tr', {}, el('th'), el('th', { textContent: t('Extrusion length (mm)') }), el('th', { textContent: t('Flow correction factor') }))), body)),
          el('div', { className: 'row' }, load, save))),
      status,
      el('div', { className: 'row end' }, ok, cancel));
    dialog.append(form);
    document.body.append(dialog);
    view = whole();
    show();
    const answer = await new Promise((resolve) => {
      dialog.returnValue = 'cancel';
      dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), { once: true });
      dialog.showModal();
      ok.focus();
    });
    dialog.remove();
    return answer && now.value !== first ? now.value : null;
  }

  // The control of the setting: a button that opens the editor.
  function curve(option, id, commit) {
    let text = '';
    const input = el('button', { type: 'button', id, textContent: `${t('Set')}…` });
    input.addEventListener('click', () => attempt(async () => {
      const next = await editCurve(option, text);
      if (next !== null) await commit(next);
    }));
    return { field: el('span', { className: 'opt-field' }, input), input, show: (value) => { text = value; } };
  }

  window.FlowCurves = {
    // The control of a setting that has an editor here; null of any other.
    control(book, option, name, id, commit) {
      const key = name.split('#')[0];
      if (key === 'filament_adaptive_flow_table' && book.kind === 'filament') return table(book, option, id, commit);
      if (key === 'small_area_infill_flow_compensation_model') return curve(option, id, commit);
      return null;
    },
  };
})();
