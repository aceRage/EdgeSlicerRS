// "Object/Part Setting": every object and part in a table, with the
// settings most often changed (GUI_ObjectTable.cpp). The session says what
// each item has (settings/items.rs `object_table`); each change is the
// `scene_edit` the object list and the item's pages make, so one step of
// the undo history.
(function () {
  const GL = window.EdgeGL;
  // `init_cols`; the settings' columns come after these, and a part has
  // no cell in those marked `whole`.
  const HEADS = {
    printable: t('Printable'),
    plate: t('Plate'),
    name: t('Name'),
    filament: t('Filament'),
    layer_height: t('Layer height'),
    wall_loops: t('Wall loops'),
    sparse_infill_density: t('Infill density(%)'),
    enable_support: t('Support'),
    brim_type: t('Brim'),
    outer_wall_speed: t('Outer wall speed'),
  };
  const SORTS = ['plate', 'name', 'filament'];
  const KINDS = { part: t('Part'), modifier: t('Modifier'), negative: t('Negative Part'), support_blocker: t('Support Blocker'), support_enforcer: t('Support Enforcer') };
  let open = null;

  const itemOf = (row) => (row.part === undefined ? { object: row.object } : { object: row.object, part: row.part });
  const same = (row, other) => row.object === other.object && row.part === other.part;

  // What the session's rows and the scene say of each item, together.
  function joined(table, data) {
    const file = state.project && state.project.file;
    const blocks = [];
    for (const row of table.rows) {
      const object = data.objects.find((held) => held.id === row.object);
      if (!object) continue;
      if (row.part === undefined) {
        const copies = data.placings.filter((placing) => data.objects[placing.object] === object);
        blocks.push([{
          ...row,
          name: object.name || file || t('Object'),
          copies: copies.map((copy) => copy.id),
          printable: copies.every((copy) => copy.printable),
          plate: copies.length && copies[0].plate != null ? copies[0].plate : null,
          filament: object.own_filament || 1,
          own: false,
        }]);
        continue;
      }
      const at = object.part_list.findIndex((held) => held.id === row.part);
      const part = object.part_list[at];
      if (!part) continue;
      blocks[blocks.length - 1].push({
        ...row,
        kind: part.kind,
        name: part.name || `${KINDS[part.kind] || t('Part')} ${at + 1}`,
        filament: part.kind === 'part' || part.kind === 'modifier' ? part.own || object.own_filament || 1 : null,
        own: Boolean(part.own),
      });
    }
    return blocks;
  }

  // `SortRowByCol`: the objects by the column, their parts staying under
  // them; those on no plate come last. Filaments go by number.
  function sorted(blocks, { by, down }) {
    if (!by) return blocks;
    const names = (a, b) => a[0].name.localeCompare(b[0].name, undefined, { numeric: true });
    const order = {
      name: names,
      filament: (a, b) => a[0].filament - b[0].filament,
      plate: (a, b) => (a[0].plate === null) - (b[0].plate === null) || a[0].plate - b[0].plate,
    }[by];
    return [...blocks].sort((a, b) => {
      if (by === 'plate' && (a[0].plate === null) !== (b[0].plate === null)) return order(a, b);
      return (down ? order(b, a) : order(a, b)) || names(a, b);
    });
  }

  function say(text) {
    open.error.textContent = text || '';
    open.error.hidden = !text;
  }

  // One change, then the table as it now is. What the session refuses is
  // said in the window, and the cell shows what it holds again.
  async function change(args) {
    say('');
    try {
      const answer = await call('scene_edit', { project: open.project, ...args });
      GL.edit.take(answer);
    } catch (refused) {
      say(refused.message);
      throw refused;
    } finally {
      await draw();
    }
  }

  async function setCell(row, key, value) {
    const args = { ...itemOf(row), key, value, every: true };
    let needs = { with: {} };
    if (value !== null) {
      try {
        needs = await answered((answers) => call('item_needs', { project: open.project, ...args, answers }));
      } catch (refused) {
        say(refused.message);
        await draw();
        return;
      }
      if (!needs) return;
    }
    await change({ op: 'item_set', ...args, ...(Object.keys(needs.with).length ? { with: needs.with } : {}) });
  }

  function setFilament(row, filament) {
    if (row.part === undefined) return change({ op: 'filament', object: row.object, filament });
    // The object's own number is no filament of the part's own
    // (`update_filament_to_config`).
    const over = open.blocks.find((block) => block[0].object === row.object)[0].filament;
    return change({ op: 'part_filament', object: row.object, parts: [row.part], filament: filament === over ? 0 : filament });
  }

  const quiet = (made) => { made.catch(() => {}); };

  // One cell's value in each of the cells picked.
  async function paste() {
    const { copied, picked } = open;
    if (!copied || !picked.length) return;
    if (picked[0].key !== copied.key) { say(t('one cell can only be copied to one or multiple cells in the same column')); return; }
    for (const { row } of [...picked]) {
      if (copied.key === 'filament') await setFilament(row, copied.value);
      else if (copied.key === 'printable') await change({ op: 'printable', copies: row.copies, value: copied.value });
      else await setCell(row, copied.key, copied.value);
    }
  }

  function copy() {
    if (open.picked.length > 1) { say(t('Copying multiple cells is not supported.')); return; }
    const [cell] = open.picked;
    if (!cell) return;
    const { row, key } = cell;
    say('');
    open.copied = { key, value: ['filament', 'printable'].includes(key) ? row[key] : row.cells[key].value };
    mark();
  }

  function mark() {
    const { picked, copied } = open;
    for (const cell of open.body.querySelectorAll('td[data-key]')) {
      const on = picked.some((held) => held.key === cell.dataset.key && same(held.row, cell.row));
      cell.classList.toggle('picked', on);
    }
    open.dialog.classList.toggle('copied', Boolean(copied));
  }

  // A click picks its cell, and the item in the object list; with Ctrl or
  // Shift the cell joins those picked, of one column.
  function pick(event, row, key) {
    const adding = event.ctrlKey || event.metaKey || event.shiftKey;
    const cell = { row, key };
    if (!adding) open.picked = [cell];
    else {
      event.preventDefault();
      event.stopPropagation();
      const column = open.picked.filter((held) => held.key === key);
      if (event.shiftKey && column.length) {
        const rows = open.rows.filter((held) => has(held, key));
        const [from, to] = [column[0].row, row].map((end) => rows.findIndex((held) => same(held, end)));
        const span = rows.slice(Math.min(from, to), Math.max(from, to) + 1);
        open.picked = [column[0], ...span.filter((held) => !same(held, column[0].row)).map((held) => ({ row: held, key }))];
      } else {
        const without = column.filter((held) => !same(held.row, row));
        open.picked = without.length < column.length ? without : [...column, cell];
      }
    }
    mark();
    if (!adding) select(row);
  }

  function select(row) {
    const copies = open.blocks.find((block) => block[0].object === row.object)[0].copies;
    if (!copies.length) return;
    const stage = GL.edit.stage;
    if (row.part === undefined) stage.select(copies);
    else stage.selectParts(copies[0], [row.part]);
    if (GL.objects) GL.objects.mark();
  }

  function has(row, key) {
    if (key === 'filament') return row.filament !== null;
    if (key === 'printable') return row.part === undefined;
    return Boolean(row.cells && row.cells[key]);
  }

  function swatch(filament) {
    const node = el('span', { className: 'swatch' });
    const [r, g, b] = GL.Scene.filamentColour(GL.edit.data().colours, filament);
    node.style.background = `rgb(${[r, g, b].map((part) => Math.round(part * 255)).join(' ')})`;
    return node;
  }

  const reset = (label, act) => {
    const title = window.ObjectSettings.WORDS.revert;
    const button = el('button', { type: 'button', className: 'icon opt-reset', title }, svg(REVERT_ICON));
    button.setAttribute('aria-label', `${title} ${label}`);
    button.addEventListener('click', () => quiet(act()));
    return button;
  };

  function cellOf(row, key, lists) {
    const cell = el('td', { className: `cell-${key}` });
    const label = `${HEADS[key]}: ${row.name}`;
    const id = `table-${key}-${row.object}-${row.part === undefined ? '' : row.part}`;
    if (key === 'plate') {
      if (row.part === undefined) cell.textContent = row.plate === null ? t('Outside') : String(row.plate);
      return cell;
    }
    if (key === 'name') {
      const input = el('input', { type: 'text', id, value: row.name, title: row.name, spellcheck: false, autocomplete: 'off' });
      input.setAttribute('aria-label', label);
      input.addEventListener('focus', () => select(row));
      input.addEventListener('change', () => {
        const name = input.value.trim();
        if (!name) { input.value = row.name; return; }
        quiet(change(row.part === undefined ? { op: 'rename', object: row.object, name } : { op: 'part_rename', object: row.object, part: row.part, name }));
      });
      cell.append(input);
      return cell;
    }
    if (!has(row, key)) return cell;
    cell.dataset.key = key;
    cell.row = row;
    cell.addEventListener('pointerdown', (event) => pick(event, row, key), true);
    // A click that only picks does nothing to the control under it.
    cell.addEventListener('click', (event) => {
      if (event.ctrlKey || event.metaKey || event.shiftKey) { event.preventDefault(); event.stopPropagation(); }
    }, true);
    cell.addEventListener('focusin', () => { if (!open.picked.some((held) => held.key === key && same(held.row, row))) { open.picked = [{ row, key }]; mark(); } });
    const field = el('div', { className: 'table-field' });
    cell.append(field);
    if (key === 'printable') {
      const box = el('input', { type: 'checkbox', id, checked: row.printable });
      box.setAttribute('aria-label', label);
      box.addEventListener('change', () => quiet(change({ op: 'printable', copies: row.copies, value: box.checked })));
      field.append(box);
      return cell;
    }
    if (key === 'filament') {
      const list = el('select', { id });
      list.setAttribute('aria-label', label);
      const count = Math.max(GL.edit.filamentCount(), row.filament);
      const values = Array.from({ length: count }, (_, at) => String(at + 1));
      fill(list, values, String(row.filament), values);
      list.addEventListener('change', () => quiet(setFilament(row, Number(list.value))));
      field.append(swatch(row.filament), list);
      lists.push([list, { decorate: (item, option) => item.prepend(swatch(Number(option.value))) }]);
      if (row.own) field.append(reset(label, () => setFilament(row, 0)));
      return cell;
    }
    const option = processPages.data.options[key];
    const held = row.cells[key];
    const control = settingsControl({ kind: 'table', prefix: 'table' }, option, id, (value, refused) => {
      if (refused) { say(refused); control.show(held.value, ''); return; }
      if (value !== null) quiet(setCell(row, key, value));
    });
    control.show(held.value, '');
    control.input.setAttribute('aria-label', label);
    field.append(control.field);
    if (control.input.tagName === 'SELECT') lists.push([control.input, {}]);
    if (held.own) {
      cell.classList.add('own');
      field.append(reset(label, () => setCell(row, key, null)));
    }
    return cell;
  }

  async function draw() {
    const table = await call('object_table', { project: open.project });
    const data = GL.edit.data();
    if (!open || !data) return;
    const focus = open.dialog.contains(document.activeElement) ? document.activeElement.id : '';
    open.blocks = sorted(joined(table, data), open.sort);
    open.rows = open.blocks.flat();
    open.picked = open.picked.map(({ row, key }) => ({ key, row: open.rows.find((held) => same(held, row)) })).filter(({ row, key }) => row && has(row, key));
    const keys = ['printable', 'plate', 'name', 'filament', ...table.columns];
    const head = keys.map((key) => {
      const cell = el('th', { scope: 'col', className: `cell-${key}` });
      if (!SORTS.includes(key)) { cell.textContent = HEADS[key]; return cell; }
      const on = open.sort.by === key;
      const button = el('button', { type: 'button', id: `table-sort-${key}`, className: 'th-sort' }, HEADS[key], el('span', { className: 'th-way', textContent: on ? (open.sort.down ? '▼' : '▲') : '' }));
      if (on) cell.setAttribute('aria-sort', open.sort.down ? 'descending' : 'ascending');
      button.addEventListener('click', () => {
        open.sort = { by: key, down: on && !open.sort.down };
        attempt(draw);
      });
      cell.append(button);
      return cell;
    });
    const lists = [];
    const rows = open.rows.map((row) => {
      const node = el('tr', { className: row.part === undefined ? 'whole' : 'child' }, ...keys.map((key) => cellOf(row, key, lists)));
      node.row = row;
      return node;
    });
    open.head.replaceChildren(el('tr', {}, ...head));
    open.body.replaceChildren(...rows);
    for (const [list, more] of lists) listbox(list, { bare: true, ...more });
    mark();
    const back = focus && document.getElementById(focus);
    if (back) back.focus();
    else if (open.dialog.open && !open.dialog.contains(document.activeElement)) open.dialog.focus();
  }

  // `item`: what the menu was opened on, whose row is shown and picked.
  async function show(item = null) {
    if (open || !state.project || !GL.edit.data()) return;
    await loadPages(processPages);
    const dialog = el('dialog', { className: 'object-table', tabIndex: -1 });
    dialog.setAttribute('aria-labelledby', 'table-title');
    const [head, body] = [el('thead'), el('tbody')];
    const error = el('p', { className: 'error', hidden: true });
    const close = el('button', { type: 'button', textContent: t('Close') });
    close.addEventListener('click', () => dialog.close());
    dialog.append(el('h2', { id: 'table-title', textContent: t('Object/Part Setting') }),
      el('div', { className: 'table-scroll' }, el('table', { className: 'data-table' }, head, body)),
      el('div', { className: 'dialog-foot' }, el('div', { className: 'grow' }, error), close));
    open = { dialog, head, body, error, project: state.project.id, sort: { by: null, down: false }, picked: [], copied: null, blocks: [], rows: [] };
    dialog.addEventListener('keydown', (event) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
      const field = event.target;
      const key = event.key.toLowerCase();
      // Text chosen in a field is copied as text.
      const text = field.matches('input[type="text"]') && field.selectionStart !== field.selectionEnd;
      if (!open.picked.length || field.closest('.cell-name')) return;
      if (key === 'c' && !text) { event.preventDefault(); copy(); }
      if (key === 'v' && open.copied) { event.preventDefault(); field.blur(); quiet(paste()); }
    });
    dialog.addEventListener('close', () => {
      dialog.remove();
      open = null;
      attempt(showProcess);
    }, { once: true });
    document.body.append(dialog);
    try {
      await draw();
    } catch (failed) {
      dialog.remove();
      open = null;
      throw failed;
    }
    dialog.showModal();
    const row = item && [...body.children].find((held) => same(held.row, item));
    if (row) {
      row.classList.add('shown');
      row.scrollIntoView({ block: 'center' });
      row.querySelector('.cell-name input').focus();
    }
  }

  window.ObjectTable = { show: (item) => attempt(() => show(item)) };

  document.addEventListener('scripts-loaded', () => {
    const title = t("View all object's settings");
    const button = el('button', { type: 'button', id: 'object-table', className: 'icon tool', title, ariaLabel: title }, svg('M2.5,3h11v10h-11ZM2.5,6.3h11M2.5,9.6h11M6.5,3v10'));
    button.addEventListener('click', () => window.ObjectTable.show());
    $('process-mode').append(button);
  });
}());
