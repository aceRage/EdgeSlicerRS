// Support groups: parts of an object whose supports have an interface of
// their own (settings/support_groups.rs). The "Support group" sub-menu of
// a part (GUI_Factories.cpp `append_menu_items_support_group`) and the
// window "Support groups" of an object (SupportGroupsDialog.cpp), which
// stays open while parts are picked in the object list. Each change is one
// `scene_edit`, so one step of the undo history.
(function () {
  const GL = window.EdgeGL;
  const HEADS = [t('Group'), t('Members'), t('Interface filament'), t('Top Z distance'), t('Interface layers'), t('Interface pattern'), t('Interface spacing'), t('Support set')];
  // The window: its object, what the session said of it, the row chosen
  // (by its name, '' the object's own settings).
  let open = null;

  const data = () => GL.edit && GL.edit.data();
  const objectOf = (id) => (data() ? data().objects.find((object) => object.id === id) : null);
  const commit = (args) => GL.edit.commit(args);
  const groupable = (part) => part.kind === 'part' || part.kind === 'modifier';

  // The parts selected that can be of a group, of the window's object
  // (`selected_part_volumes`).
  function picked(object) {
    return GL.edit.partItems().filter((item) => item.objectId === object && groupable(item.part)).map((item) => item.id);
  }

  // ---- the part's menu ----

  // "Support group" for these parts of an object; none where none of them
  // can be of a group. `sets`: the support sets there are.
  function menuItem(object, items, sets) {
    const parts = items.filter((item) => groupable(item.part));
    if (!parts.length) return [];
    const ids = parts.map((item) => item.id);
    const put = (to, name) => () => commit({ op: 'support_group_set', object, parts: ids, to, name });
    const all = (group) => parts.every((item) => (item.part.group || '') === group);
    const names = [...new Set(objectOf(object).part_list.map((part) => part.group).filter(Boolean))];
    return [[t('Support group'), null, {
      title: t('Assign the selection to a named support group. On a modifier, the group\'s support interface is printed where the modifier covers the supported surface'),
      items: [
        [t('None (object settings)'), put('none'), { checked: all(''), title: t('Take the selection out of its support group: parts follow the object\'s own support settings again, and a modifier stops acting on supports') }],
        ...(names.length ? [null] : []),
        ...names.map((name) => [name, put('group', name), { checked: all(name), title: fmt(t('Put the selection in the support group "%1%"'), name) }]),
        null,
        // The sets stand under their heading: the menus go one deep.
        ...(sets.length ? [
          [t('New group from support set'), null, { disabled: true, title: t('Create a group named after the set and write its resolved values onto the selection') }],
          ...sets.map((name) => [`  ${name}`, put('set', name)]),
          null,
        ] : []),
        [t('New group'), put('new'), { title: t('Create a support group seeded with the object\'s current support settings') }],
        null,
        [t('Support groups...'), () => show(object), { title: t('Open the Support groups window for this object') }],
      ],
    }]];
  }

  async function sets() {
    try {
      return (await call('support_sets')).sets;
    } catch (_) {
      return [];
    }
  }

  // ---- the window ----

  const chosen = () => open.rows.find((row) => row.name === open.row) || null;

  function buttons() {
    const row = open.gone ? null : chosen();
    const real = Boolean(row && row.name);
    open.tools.create.disabled = open.gone || !picked(open.object).length;
    open.tools.rename.disabled = !real;
    open.tools.remove.disabled = !real;
    open.tools.reapply.disabled = !real || !row.set;
    open.tools.select.disabled = !row || !row.parts.length;
  }

  function choose(name) {
    open.row = name;
    for (const node of open.body.children) {
      const on = node.dataset.group === name;
      node.classList.toggle('on', on);
      node.setAttribute('aria-selected', String(on));
      node.tabIndex = on ? 0 : -1;
    }
    buttons();
  }

  function rowOf(row) {
    const node = el('tr', {}, el('td', { textContent: row.title, title: row.title }), ...row.cells.map((text) => el('td', { textContent: text, title: text })));
    node.dataset.group = row.name;
    node.addEventListener('click', () => choose(row.name));
    node.addEventListener('dblclick', () => { choose(row.name); rename(); });
    node.addEventListener('keydown', (event) => {
      if (event.target !== node) return;
      const next = { ArrowDown: node.nextElementSibling, ArrowUp: node.previousElementSibling }[event.key];
      if (next) { event.preventDefault(); choose(next.dataset.group); next.focus(); }
      if (event.key === 'F2' || event.key === 'Enter') { event.preventDefault(); rename(); }
    });
    return node;
  }

  // Asks the session for the table again; the row chosen stays chosen.
  async function reload() {
    const order = ++open.asked;
    const held = open;
    held.scene = data();
    held.gone = !objectOf(held.object);
    if (held.gone) {
      held.rows = [];
      held.body.replaceChildren();
      held.notices.replaceChildren();
      held.hint.textContent = t('This object is gone. Close this window and open it again from another object.');
      buttons();
      return;
    }
    const answer = await call('support_groups', { project: activeId(), object: held.object });
    if (open !== held || order !== held.asked) return;
    const focused = held.body.contains(document.activeElement);
    held.rows = answer.rows;
    held.hint.textContent = answer.hint;
    held.body.replaceChildren(...answer.rows.map(rowOf));
    held.notices.replaceChildren(...answer.notices.map((text) => el('p', { textContent: text })));
    choose(answer.rows.some((row) => row.name === held.row) ? held.row : '');
    if (focused) held.body.querySelector('.on').focus();
  }

  // The name is edited in its cell (`on_rename_start`).
  function rename() {
    const row = chosen();
    if (!row || !row.name) return;
    const node = open.body.querySelector('.on');
    const cell = node.firstElementChild;
    const input = el('input', { type: 'text', value: row.name });
    input.setAttribute('aria-label', t('Rename'));
    let done = false;
    const finish = async (take) => {
      if (done) return;
      done = true;
      const name = input.value.trim();
      cell.textContent = row.title;
      if (!take || !name || name === row.name) return;
      if (await commit({ op: 'support_group_rename', object: open.object, group: row.name, name })) {
        if (open) { open.row = name; await reload(); }
      }
    };
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter') { event.preventDefault(); attempt(() => finish(true)); }
      if (event.key === 'Escape') { event.preventDefault(); finish(false); node.focus(); }
    });
    input.addEventListener('blur', () => attempt(() => finish(true)));
    cell.replaceChildren(input);
    input.focus();
    input.select();
  }

  // The copy the parts are selected in: the one selected, else the first.
  function selectParts() {
    const row = chosen();
    const scene = data();
    const at = scene.objects.findIndex((object) => object.id === open.object);
    const copies = scene.placings.filter((placing) => placing.object === at);
    const copy = copies.find((placing) => GL.edit.stage.selection().has(placing.id)) || copies[0];
    if (copy) GL.edit.stage.selectParts(copy.id, row.parts);
  }

  function hide() {
    open.node.remove();
    open = null;
  }

  function make(object) {
    const tool = (label, title, act, primary = false) => {
      const node = el('button', { type: 'button', textContent: label, title, className: primary ? 'primary' : '' });
      node.addEventListener('click', () => attempt(act));
      return node;
    };
    const group = () => ({ object: open.object, group: open.row });
    const tools = {
      create: tool(t('New'), t('Make a new group out of the parts or modifiers selected in the object list'), async () => {
        const had = new Set(open.rows.map((row) => row.name));
        if (!await commit({ op: 'support_group_set', object: open.object, parts: picked(open.object), to: 'new' }) || !open) return;
        await reload();
        const made = open.rows.find((row) => !had.has(row.name));
        if (made) choose(made.name);
      }, true),
      rename: tool(t('Rename'), t('Rename the selected group; you can also edit the name in the list'), rename),
      remove: tool(t('Delete'), t('Delete the group: its parts go back to the object\'s own support settings and its modifiers stop acting on supports'), () => commit({ op: 'support_group_delete', ...group() })),
      reapply: tool(t('Re-apply set'), t('Write the saved support set of the same name onto this group\'s parts again'), () => commit({ op: 'support_group_reapply', ...group() })),
      select: tool(t('Select members'), t('Select this group\'s parts and modifiers in the object list'), selectParts),
    };
    const node = el('section', { className: 'overlay groups-panel', id: 'support-groups' });
    node.setAttribute('role', 'dialog');
    node.setAttribute('aria-labelledby', 'groups-title');
    const hint = el('p', { className: 'set-note' });
    const body = el('tbody');
    const notices = el('div', { className: 'groups-notices' });
    notices.setAttribute('role', 'status');
    const close = el('button', { type: 'button', textContent: t('Close') });
    close.addEventListener('click', hide);
    const table = el('table', { className: 'data-table' }, el('thead', {}, el('tr', {}, ...HEADS.map((text) => el('th', { textContent: text, title: text })))), body);
    table.setAttribute('aria-labelledby', 'groups-title');
    node.append(el('h3', { id: 'groups-title', textContent: t('Support groups') }), hint,
      el('div', { className: 'table-scroll' }, table), notices,
      el('div', { className: 'groups-foot' }, ...Object.values(tools), el('span', { className: 'grow' }), close));
    node.addEventListener('keydown', (event) => {
      // Its keys are not the scene's ("Delete", the tools' letters).
      event.stopPropagation();
      if (event.key === 'Escape') { event.preventDefault(); hide(); }
    });
    $('stage').append(node);
    return { node, hint, body, notices, tools, object, row: '', rows: [], asked: 0, scene: null, gone: false };
  }

  // Opens the window for an object, or turns it to that one.
  function show(object) {
    if (!open) open = make(object);
    else if (open.object !== object) Object.assign(open, { object, row: '' });
    attempt(reload);
  }

  // The object "Groups" beside the support sets opens the window for: the
  // one selected, else the first with parts to group, else the first
  // (Tab.cpp `on_support_set_groups`).
  function likely() {
    const scene = data();
    if (!scene || !scene.objects.length) return null;
    const selection = GL.edit.stage.selection();
    const copy = scene.placings.find((placing) => selection.has(placing.id));
    if (copy) return scene.objects[copy.object].id;
    const several = scene.objects.find((object) => (object.part_list || []).filter((part) => part.kind === 'part').length > 1);
    return (several || scene.objects[0]).id;
  }

  window.SupportGroups = {
    menuItem,
    sets,
    show,
    likely,
    // After a set was written: what is "(modified)" may be another.
    reread() { if (open) attempt(reload); },
    // Whatever changed what is selected or the scene.
    refresh() {
      if (!open) return;
      if (open.scene === data()) buttons();
      else attempt(reload);
    },
    // How a part's group is shown after its name
    // (ObjectDataViewModel.cpp `support_group_badge`).
    badge(part) {
      return part.group ? el('span', { className: 'obj-group', textContent: `[${part.group}]`, title: `${t('Support group')}: ${part.group}` }) : null;
    },
  };
})();
