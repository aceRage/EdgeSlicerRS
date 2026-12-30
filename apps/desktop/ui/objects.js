'use strict';

// The object list of the sidebar: every plate with the objects on it, as
// the reference's list has them (GUI_ObjectList.cpp,
// ObjectDataViewModel.cpp): "Name", whether it is to be printed, and the
// filament ("Fila."). What is selected here is what is selected in the 3D
// scene, both ways. It is drawn from the scene the stage holds, and every
// change goes through scene-edit.js as one `scene_edit` call.
(function (GL) {
  // What a part is, in the reference's words (ModelVolumeType).
  const PART_KINDS = { part: t('Part'), negative: t('Negative Part'), modifier: t('Modifier'), support_blocker: t('Support Blocker'), support_enforcer: t('Support Enforcer'), precise_seam: t('Precise Seam') };
  // What a Precise Seam part asks for (GUI_Factories.cpp
  // `PRECISE_SEAM_MENU_TYPES`).
  const SEAMS = [
    [t('Seam Center'), 'precise_seam_center'], [t('Seam Left'), 'precise_seam_left'], [t('Seam Right'), 'precise_seam_right'],
    [t('Seam Enforced'), 'precise_seam_enforced'], [t('Seam Blocked'), 'precise_seam_blocked'], [t('Seam Neutral'), 'precise_seam_neutral'],
  ];
  // Each kind's own mark before a part's name, as the reference marks
  // its volumes (`ADD_VOLUME_MENU_ITEMS`' icons): the page's own drawings.
  const KIND_ICONS = {
    part: 'M8,1.5l6,3v7l-6,3l-6-3v-7ZM2,4.5l6,3l6-3M8,7.5v7',
    negative: 'M2.5,2.5h11v11h-11ZM5,8h6',
    modifier: 'M2.5,2.5h11v11h-11ZM5,6h6M5,10h6M7,4.5v3M9,8.5v3',
    support_blocker: 'M8,1.5a6.5,6.5,0,1,1,0,13a6.5,6.5,0,1,1,0-13ZM3.4,3.4l9.2,9.2',
    support_enforcer: 'M8,1.5a6.5,6.5,0,1,1,0,13a6.5,6.5,0,1,1,0-13ZM8,4.5v7M4.5,8h7',
    precise_seam: 'M2.5,2.5h11v11h-11ZM8,2.5v2M8,6.5v3M8,11.5v2',
  };
  // The marks of the list's sinking column (`objlist_auto_drop_off`,
  // `objlist_sinking`): a box held over the bed, and one half under it.
  const HEIGHT_ICONS = {
    kept: 'M4.5,1.5h7v6h-7ZM8,9.2v3.2M6.4,10.8l1.6,1.6l1.6-1.6M1.5,14.5h13',
    sunk: 'M4,9.5v-7h8v7M1.5,9.5h13M4,12v2.5h8v-2.5',
  };
  // A spool from the side: its two flanges and what is wound between.
  const SPOOL_ICON = 'M3.5,1.5v13M12.5,1.5v13M3.5,4h9M3.5,12h9M3.5,6.7h9M3.5,9.3h9';
  // GUI_ObjectList.cpp `check_last_selection`: one kind of row at a time.
  const CONFLICT_OBJECT = `${t('Selection conflicts')}\n\n${t('If the first selected item is an object, the second should also be an object.')}`;
  const CONFLICT_PART = `${t('Selection conflicts')}\n\n${t('If the first selected item is a part, the second should be a part in the same object.')}`;
  const icon = (path) => {
    const node = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    node.setAttribute('viewBox', '0 0 16 16');
    node.setAttribute('aria-hidden', 'true');
    node.classList.add('obj-kind');
    const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    line.setAttribute('d', path);
    node.append(line);
    return node;
  };
  const css = (colour) => `rgb(${colour.map((part) => Math.round(part * 255)).join(',')})`;

  const objects = {
    host: null,
    // The row a click last selected, for Shift to select from.
    anchor: null,
    // A height range selected, or "Layers": { object, range } or
    // { object, layers: true }; the scene selects the object meanwhile.
    range: null,

    init(host) {
      this.host = host;
      this.node = document.getElementById('objects');
      this.none = document.getElementById('objects-none');
      // Without the 3D stage there is no scene to list or to edit.
      if (!this.node || !GL.edit) {
        const section = document.getElementById('s-objects');
        if (section) section.hidden = true;
        return;
      }
      GL.objects = this;
      this.render();
    },

    // The rows there are: a plate's objects, then what is on no plate.
    groups(data) {
      const rows = (wanted) => {
        const out = [];
        data.objects.forEach((object, index) => {
          const all = data.placings.filter((placing) => placing.object === index);
          const here = all.filter(wanted);
          if (!here.length) return;
          out.push({ object, index, copies: here, child: false });
          // An object of several parts lists each under it (the reference's
          // volumes), before its instances.
          const parts = object.part_list || [];
          if (parts.length > 1) parts.forEach((part, at) => out.push({ object, index, copies: here, child: true, part, number: at + 1 }));
          // Its height ranges under "Layers" (ObjectDataViewModel.cpp
          // `ObjectDataViewModelNode` of `itLayerRoot`, `itLayer`).
          // Those a "Color Pattern..." made are its row's.
          const ranges = object.ranges || [];
          if (ranges.some((range) => !range.pattern)) {
            out.push({ object, index, copies: here, child: true, layers: true });
            ranges.forEach((range, at) => { if (!range.pattern) out.push({ object, index, copies: here, child: true, range, number: at }); });
          }
          for (const pattern of window.ColorPattern.patterns(object.id)) out.push({ object, index, copies: here, child: true, pattern });
          // An object with several copies lists each under it.
          if (all.length > 1) here.forEach((copy) => out.push({ object, index, copies: [copy], child: true, number: all.indexOf(copy) + 1 }));
        });
        return out;
      };
      if (!data.plates.length) return [{ plate: null, rows: rows(() => true) }];
      const groups = data.plates.map((plate) => ({ plate, rows: rows((placing) => placing.plate === plate.id) }));
      const outside = rows((placing) => placing.plate === null);
      if (outside.length) groups.push({ plate: null, outside: true, rows: outside });
      return groups;
    },

    render() {
      if (!this.node) return;
      const { el } = this.host;
      const project = this.host.project();
      const data = GL.edit.data();
      const has = Boolean(data && data.objects.length);
      this.none.hidden = has;
      this.node.hidden = !has;
      if (!has) {
        this.node.replaceChildren();
        return;
      }
      const filaments = GL.edit.filamentCount();
      const swatch = (filament) => {
        const node = el('span', { className: 'swatch' });
        node.style.background = css(GL.Scene.filamentColour(data.colours, filament));
        return node;
      };
      const parts = [el('div', { className: 'obj-head' }, el('span', { textContent: t('Name') }), el('span'), el('span', { textContent: t('Fila.'), title: t('Filament') }))];
      for (const group of this.groups(data)) {
        if (group.plate || group.outside) {
          const current = group.plate && group.plate.id === project.plate;
          const name = group.outside ? t('Outside') : `${t('Plate')} ${group.plate.id}${group.plate.name ? ` (${group.plate.name})` : ''}`;
          const title = el('button', { type: 'button', className: 'obj-plate-name', textContent: name, disabled: Boolean(group.outside) });
          const head = el('div', { className: `obj-plate${current ? ' current' : ''}` }, title);
          if (group.plate) {
            title.addEventListener('click', () => this.host.plate(group.plate.id));
            title.addEventListener('contextmenu', (event) => { event.preventDefault(); GL.edit.plateMenu(event.clientX, event.clientY, group.plate.id); });
            if (GL.plateTools) title.addEventListener('keydown', (event) => GL.plateTools.keyMenu(event, title, group.plate.id));
            // A locked plate says so (`PartPlate::is_locked`).
            if (group.plate.locked) {
              title.title = `${name}: ${t('Lock')}`;
              const lock = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
              lock.setAttribute('viewBox', '0 0 16 16');
              lock.setAttribute('class', 'lock-mark');
              lock.setAttribute('aria-hidden', 'true');
              const line = document.createElementNS('http://www.w3.org/2000/svg', 'path');
              line.setAttribute('d', 'M3.5,7.5h9v7h-9ZM5.5,7.5v-2.5a2.5,2.5,0,0,1,5,0v2.5');
              lock.append(line);
              head.append(lock);
            }
            if (data.plates.length > 1) {
              const remove = el('button', { type: 'button', className: 'icon tool', title: t('Remove current plate (if not last one)'), textContent: '✕' });
              remove.setAttribute('aria-label', `${t('Remove current plate (if not last one)')}: ${group.plate.id}`);
              remove.addEventListener('click', () => GL.edit.commit({ op: 'delete_plate', plate: group.plate.id }));
              head.append(remove);
            }
          }
          parts.push(head);
          if (!group.rows.length) parts.push(el('p', { className: 'obj-empty quiet', textContent: 'No objects on this plate.' }));
        }
        const rows = group.rows.map((row) => this.row(row, { project, filaments, swatch }));
        this.movable(group.rows, rows);
        parts.push(...rows);
      }
      const held = this.heldKeys();
      this.node.replaceChildren(...parts);
      this.mark();
      if (held) held();
    },

    // Drawn anew, the list drops whatever in it had the keys. They go back
    // to the same control of the same row where a person walks the list by
    // the keyboard, else to the plate, as after a click on it: Tab there
    // changes to the preview. Null where the keys are elsewhere.
    heldKeys() {
      const at = document.activeElement;
      if (!at || !this.node.contains(at)) return null;
      const takes = 'button, select, input, [tabindex="0"]';
      const row = at.closest('.obj-row');
      const [copies, part] = row ? [row.dataset.copies, row.dataset.part] : [];
      const which = row ? [...row.querySelectorAll(takes)].indexOf(at) : -1;
      const walked = which >= 0 && !at.classList.contains('obj-rename') && at.matches(':focus-visible');
      return () => {
        const same = walked && this.rows().find((other) => other.dataset.copies === copies && other.dataset.part === part);
        const control = same && same.querySelectorAll(takes)[which];
        if (control) control.focus({ preventScroll: true });
        else this.toPlate();
      };
    },

    toPlate() {
      const plate = document.getElementById('view3d');
      if (plate && !plate.hidden) plate.focus({ preventScroll: true });
    },

    // An object's row is dragged to the place of another on its plate, a
    // part's to that of another of its object and kind (GUI_ObjectList.cpp
    // `OnBeginDrag`, `can_drop`, `OnDrop`): one row at a time, and
    // nothing else. Alt with Up and Down does the same by the keyboard.
    movable(rows, nodes) {
      const sorts = new Map();
      rows.forEach((row, at) => {
        const sort = row.part ? `${row.object.id} ${row.part.kind}` : row.child ? null : 'object';
        if (sort) sorts.set(sort, [...(sorts.get(sort) || []), { node: nodes[at], id: row.part ? row.part.id : row.object.id, object: row.object.id, part: Boolean(row.part) }]);
      });
      for (const places of sorts.values()) {
        if (places.length < 2) continue;
        places.forEach((place, at) => {
          const name = place.node.querySelector('.obj-name');
          name.addEventListener('pointerdown', (event) => this.drag(event, places, at));
          name.addEventListener('keydown', (event) => {
            const to = at + { ArrowUp: -1, ArrowDown: 1 }[event.key];
            if (!event.altKey || !places[to]) return;
            event.preventDefault();
            this.reorder(place, places[to]);
          });
        });
      }
    },

    async reorder(from, to) {
      const args = from.part ? { object: from.object, part: from.id, to: to.id } : { object: from.id, to: to.id };
      if (!await GL.edit.commit({ op: 'reorder', ...args })) return;
      // The row moved keeps the focus, so that it can be moved on.
      const row = this.rows().find((held) => (from.part ? held.dataset.part === String(from.id) : held.dataset.object === String(from.id) && !held.classList.contains('child')));
      if (row) row.querySelector('.obj-name').focus();
    },

    drag(event, places, at) {
      if (event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey) return;
      const { node } = places[at];
      const start = event.clientY;
      let [moving, over, scroller] = [false, -1, this.node];
      while (scroller && !(scroller.scrollHeight > scroller.clientHeight && /auto|scroll/.test(getComputedStyle(scroller).overflowY))) scroller = scroller.parentElement;
      const mark = (to) => {
        over = to;
        places.forEach((place, index) => {
          place.node.classList.toggle('drop-before', index === to && to < at);
          place.node.classList.toggle('drop-after', index === to && to > at);
        });
      };
      const move = (moved) => {
        if (!moving) {
          if (Math.abs(moved.clientY - start) < 5) return;
          moving = true;
          node.classList.add('dragged');
          document.body.classList.add('row-dragging');
        }
        // Past the last row shown, the list goes on by itself.
        if (scroller) {
          const frame = scroller.getBoundingClientRect();
          if (moved.clientY < frame.top + 16) scroller.scrollTop -= 8;
          if (moved.clientY > frame.bottom - 16) scroller.scrollTop += 8;
        }
        const under = places.findIndex((place) => {
          const box = place.node.getBoundingClientRect();
          return moved.clientY >= box.top && moved.clientY < box.bottom && moved.clientX >= box.left && moved.clientX < box.right;
        });
        mark(under === at ? -1 : under);
      };
      const end = (drop) => {
        document.removeEventListener('pointermove', move);
        document.removeEventListener('pointerup', up);
        document.removeEventListener('pointercancel', cancel);
        document.removeEventListener('keydown', key, true);
        if (!moving) return;
        node.classList.remove('dragged');
        document.body.classList.remove('row-dragging');
        // The click that ends a drag selects nothing.
        const still = (click) => { click.preventDefault(); click.stopPropagation(); };
        window.addEventListener('click', still, { capture: true, once: true });
        setTimeout(() => window.removeEventListener('click', still, true));
        const to = places[over];
        mark(-1);
        if (drop && to) this.reorder(places[at], to);
      };
      const up = () => end(true);
      const cancel = () => end(false);
      const key = (pressed) => { if (pressed.key === 'Escape') { pressed.preventDefault(); pressed.stopPropagation(); end(false); } };
      document.addEventListener('pointermove', move);
      document.addEventListener('pointerup', up);
      document.addEventListener('pointercancel', cancel);
      document.addEventListener('keydown', key, true);
    },

    row(row, { project, filaments, swatch }) {
      const { el, listbox } = this.host;
      const ids = row.copies.map((copy) => copy.id);
      if (row.part) return this.partRow(row, ids, swatch);
      if (row.layers || row.range) return this.rangeRow(row, ids, swatch);
      if (row.pattern) return this.patternRow(row, ids);
      const label = row.child ? `Instance ${row.number}` : (row.object.name || project.file || t('Object'));
      const printable = row.copies.every((copy) => copy.printable);
      const eye = el('button', { type: 'button', className: 'icon tool obj-print', title: t('Printable'), textContent: printable ? '●' : '○' });
      eye.setAttribute('aria-label', `${t('Printable')}: ${label}`);
      eye.setAttribute('aria-pressed', String(printable));
      eye.addEventListener('click', () => GL.edit.commit({ op: 'printable', copies: ids, value: !printable }));
      const name = el('button', { type: 'button', className: 'obj-name', textContent: label, title: label });
      name.addEventListener('click', (event) => this.pick(node, event));
      name.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        if (!ids.every((id) => GL.edit.stage.selection().has(id)) || GL.edit.stage.parts().size) GL.edit.stage.select(ids);
        GL.edit.menu(event.clientX, event.clientY);
      });
      const warn = !row.child && GL.meshTools ? GL.meshTools.warning(row.object.errors) : null;
      if (warn) name.prepend(warn);
      const cell = row.child ? name : this.named(name, row.object.settings, { object: row.object.id });
      if (!row.child) {
        const spool = this.overridesMark(row.object.overrides);
        if (spool) cell.append(spool);
        const height = this.heightMark(row, ids, label);
        if (height) cell.append(height);
        const view = this.viewMark(`object ${row.object.id}`, label);
        if (view) cell.append(view);
      }
      const node = el('div', { className: `obj-row${row.child ? ' child' : ''}${printable ? '' : ' off'}` }, cell, eye);
      node.setAttribute('role', 'treeitem');
      node.dataset.copies = ids.join(',');
      node.dataset.object = String(row.object.id);
      if (!row.child) {
        name.addEventListener('dblclick', () => this.rename(row.object.id));
        name.addEventListener('keydown', (event) => { if (event.key === 'F2') { event.preventDefault(); this.rename(row.object.id); } });
        // The filament the object prints in; its parts may differ, which
        // the list shows as none chosen.
        const select = el('select');
        select.setAttribute('aria-label', `${t('Filament')}: ${label}`);
        if (!row.object.filament) select.append(new Option('…', ''));
        for (let filament = 1; filament <= Math.max(filaments, row.object.filament || 0); filament += 1) select.append(new Option(String(filament), String(filament)));
        select.value = row.object.filament ? String(row.object.filament) : '';
        select.addEventListener('change', () => {
          if (select.value) GL.edit.commit({ op: 'filament', object: row.object.id, filament: Number(select.value) });
        });
        const list = listbox(select, { bare: true, decorate: (item, option) => { if (option.value) item.prepend(swatch(Number(option.value))); } });
        const cell = el('span', { className: 'obj-fila' }, list);
        if (row.object.filament) cell.prepend(swatch(row.object.filament));
        node.append(cell);
      } else {
        node.append(el('span'));
      }
      return node;
    },

    // The mark of an object with values of its own in its filament's
    // place, which it names, a line each (GUI_ObjectList.cpp
    // `filament_overrides_tooltip`).
    overridesMark(overrides) {
      if (!overrides || !overrides.length) return null;
      const says = [t("Filament overrides of this object (instead of the filament's values):"), ...overrides].join('\n');
      const mark = this.host.el('span', { className: 'obj-spool', title: says });
      mark.setAttribute('role', 'img');
      mark.setAttribute('aria-label', says);
      mark.append(icon(SPOOL_ICON));
      return mark;
    },

    // The mark of an object that does not stand on the bed (the list's
    // sinking column, GUI_ObjectList.cpp, with its two icons redrawn):
    // "Auto-Drop" off, which a click turns on, else sunk into the bed, which
    // a click brings up to it.
    heightMark(row, ids, label) {
      const kept = !row.object.auto_drop;
      if (!kept && !row.copies.some((copy) => copy.sunk)) return null;
      const says = kept
        ? t('Auto-Drop is off, so this object keeps its height. Click the icon to turn Auto-Drop on and put it on the bed')
        : t('Click the icon to shift this object to the bed');
      const mark = this.host.el('button', { type: 'button', className: 'icon tool obj-height', title: says });
      mark.setAttribute('aria-label', `${says}: ${label}`);
      mark.append(icon(kept ? HEIGHT_ICONS.kept : HEIGHT_ICONS.sunk));
      mark.addEventListener('click', () => GL.edit.commit(kept
        ? { op: 'auto_drop', objects: [row.object.id], value: true }
        : { op: 'drop', copies: ids, shift: true }));
      return mark;
    },

    // A part of an object (the reference's volume row): the mark of its
    // kind and its name (renamed by a double click or F2), and for a part
    // or a modifier its filament, "default" being its object's. A click
    // selects it as it is in the copies the row is under; its menu is the
    // part menu.
    // How an object or a part is seen, where not as ever: a click goes on
    // to the next of the three (GUI_ObjectList.cpp `toggle_visibility`).
    viewMark(key, label) {
      const { stage } = GL.edit;
      const view = stage.mine().views.get(key);
      if (!view) return null;
      const said = view === 'ghost' ? t('Ghost') : t('Hidden');
      const mark = this.host.el('button', { type: 'button', className: 'obj-view', textContent: said, title: t('Per-object view mode in the Prepare view') });
      mark.setAttribute('aria-label', `${t('Visibility')}: ${label}, ${said}`);
      mark.addEventListener('click', (event) => {
        event.stopPropagation();
        stage.setView([key], view === 'ghost' ? 'hidden' : 'normal');
      });
      return mark;
    },

    partRow(row, ids, swatch) {
      const { el } = this.host;
      const { part } = row;
      const seam = SEAMS.find(([, name]) => name === part.seam);
      const kind = seam ? `${PART_KINDS.precise_seam}: ${seam[0]}` : PART_KINDS[part.kind] || t('Part');
      const label = part.name || `${kind} ${row.number}`;
      const name = el('button', { type: 'button', className: 'obj-name', title: `${label}\n${kind}` }, icon(KIND_ICONS[part.kind] || KIND_ICONS.part), el('span', { className: 'obj-label', textContent: label }));
      const warn = GL.meshTools ? GL.meshTools.warning(part.errors) : null;
      if (warn) name.prepend(warn);
      const badge = window.SupportGroups.badge(part);
      if (badge) name.append(badge);
      const cell = this.named(name, part.settings, { object: row.object.id, part: part.id });
      const view = this.viewMark(`part ${part.id}`, label);
      if (view) cell.append(view);
      const node = el('div', { className: `obj-row child part${part.kind === 'part' ? '' : ' helper'}` }, cell, el('span'));
      name.addEventListener('click', (event) => this.pick(node, event));
      name.addEventListener('dblclick', () => this.renamePart(row.object.id, part.id));
      name.addEventListener('keydown', (event) => { if (event.key === 'F2') { event.preventDefault(); this.renamePart(row.object.id, part.id); } });
      name.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        const stage = GL.edit.stage;
        if (!stage.parts().has(part.id)) stage.selectParts(ids[0], [part.id]);
        GL.edit.partMenu(event.clientX, event.clientY);
      });
      node.setAttribute('role', 'treeitem');
      node.dataset.copies = ids.join(',');
      node.dataset.object = String(row.object.id);
      node.dataset.part = String(part.id);
      node.append(part.kind === 'part' || part.kind === 'modifier' ? this.filamentCell({
        label, own: part.own, follows: row.object.own_filament || 1, shown: part.own || (part.kind === 'part' ? part.filament : null),
        set: (filament) => ({ op: 'part_filament', object: row.object.id, parts: [part.id], filament }),
      }, swatch) : el('span', { className: 'obj-fila' }));
      return node;
    },

    // The filament of a part or a height range (GUI_ObjectList.cpp):
    // "default", which follows the object's, and each filament
    // (ExtraRenderers.cpp `BitmapChoiceRenderer::CreateEditorCtrl`).
    // `own` is its own, none or 0 for "default"; `set` the edit.
    filamentCell({ label, own, follows, shown, set }, swatch) {
      const { el, listbox } = this.host;
      const cell = el('span', { className: 'obj-fila' });
      const filaments = GL.edit.filamentCount();
      const select = el('select');
      select.setAttribute('aria-label', `${t('Filament')}: ${label}`);
      // "default" reads in the list; closed, the cell shows the number
      // it then prints in, as the reference's cell shows the object's.
      const fallback = new Option(t('default'), '');
      fallback.label = String(follows);
      select.append(fallback);
      for (let filament = 1; filament <= Math.max(filaments, own || 0); filament += 1) select.append(new Option(String(filament), String(filament)));
      select.value = own ? String(own) : '';
      select.title = own ? fmt(t('Filament %d'), own) : `${t('default')}: ${fmt(t('Filament %d'), follows)}`;
      select.addEventListener('change', () => { GL.edit.commit(set(Number(select.value) || 0)); });
      const list = listbox(select, { bare: true, decorate: (item, option) => {
        if (!option.value) item.querySelector('.lb-text').textContent = t('default');
        item.prepend(swatch(option.value ? Number(option.value) : follows));
      } });
      cell.append(swatch(shown || own || follows), list);
      return cell;
    },

    // A name with, after it, the mark of an item that has settings of its
    // own: the reference's icon in the list's editing column
    // (GUI_ObjectList.cpp `add_settings_item`), a click on which takes
    // them all away ("Reset Options"), as the reference's does.
    named(name, count, item) {
      const { el } = this.host;
      const cell = el('span', { className: 'obj-name-cell' }, name);
      if (count) {
        const words = window.ObjectSettings.WORDS;
        const mark = el('button', { type: 'button', className: 'icon tool obj-own', title: words.resetAll });
        mark.setAttribute('aria-label', `${words.resetAll}: ${name.textContent}`);
        mark.append(icon(window.ObjectSettings.OWN_ICON));
        mark.addEventListener('click', () => window.ObjectSettings.reset(item));
        cell.append(mark);
      }
      return cell;
    },

    // "Layers" under an object, and each of its height ranges ("Range
    // 0.00-2.00 (mm)", ObjectDataViewModel.cpp): a click selects it, and
    // its settings or the ranges' heights are the Process section's. A
    // range has a filament as a part has one.
    rangeRow(row, ids, swatch) {
      const { el } = this.host;
      const words = window.ObjectSettings.WORDS;
      const label = row.layers ? words.layers : window.ObjectSettings.rangeName(row.range);
      const name = el('button', { type: 'button', className: 'obj-name', title: label }, el('span', { className: 'obj-label', textContent: label }));
      const item = row.layers ? { object: row.object.id, layers: true } : { object: row.object.id, range: row.number };
      const cell = row.layers ? name : this.named(name, row.range.settings, item);
      const node = el('div', { className: `obj-row child ${row.layers ? 'layers' : 'range'}` }, cell, el('span'),
        row.layers ? el('span') : this.filamentCell({
          label, own: row.range.filament, follows: row.object.own_filament || 1,
          set: (filament) => ({ op: 'range_filament', object: row.object.id, range: row.number, filament }),
        }, swatch));
      name.addEventListener('click', () => this.pickRange(item, ids));
      node.setAttribute('role', 'treeitem');
      node.dataset.copies = ids.join(',');
      node.dataset.object = String(row.object.id);
      node.dataset.range = row.layers ? 'layers' : String(row.number);
      return node;
    },

    // A "Color Pattern..." of an object: what it is and what is wrong with
    // it; selected, the scene shows its bands. Opened with a double click or
    // Enter, its menu with the right button.
    patternRow(row, ids) {
      const { el } = this.host;
      const { id, label, well } = row.pattern;
      const name = el('button', { type: 'button', className: `obj-name${well ? '' : ' warned'}`, title: label }, el('span', { className: 'obj-label', textContent: label }));
      const node = el('div', { className: 'obj-row child pattern' }, name);
      name.addEventListener('click', () => { this.pickRange({ object: row.object.id, pattern: id }, ids); GL.edit.stage.frame(); });
      name.addEventListener('dblclick', () => window.ColorPattern.edit(row.object.id, id));
      name.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); window.ColorPattern.edit(row.object.id, id); } });
      name.addEventListener('contextmenu', (event) => { event.preventDefault(); window.ColorPattern.menu(event.clientX, event.clientY, row.object.id, row.pattern); });
      node.setAttribute('role', 'treeitem');
      node.dataset.copies = ids.join(',');
      node.dataset.object = String(row.object.id);
      node.dataset.range = `pattern ${id}`;
      return node;
    },

    // A height range, or "Layers", selected: its object's copies in the
    // scene, the row in the list.
    pickRange(item, ids) {
      const stage = GL.edit.stage;
      this.range = null;
      stage.select(ids);
      this.range = item;
      this.mark();
    },

    // The name of a part becomes a field to type another into.
    renamePart(object, part) {
      const row = this.rows().find((held) => held.dataset.part === String(part));
      const name = row && row.querySelector('.obj-name');
      if (!name) return;
      const { el } = this.host;
      const text = name.querySelector('.obj-label').textContent;
      const input = el('input', { type: 'text', className: 'obj-rename', value: text, spellcheck: false });
      input.setAttribute('aria-label', t('Name'));
      let done = false;
      const end = (take) => {
        if (done) return;
        done = true;
        const next = input.value.trim();
        if (take && next && next !== text) GL.edit.commit({ op: 'part_rename', object, part, name: next }).then((made) => { if (!made) this.render(); });
        else input.replaceWith(name);
      };
      input.addEventListener('keydown', (event) => {
        if (event.key === 'Enter') { event.preventDefault(); end(true); if (!input.isConnected) this.toPlate(); }
        if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); end(false); this.toPlate(); }
      });
      input.addEventListener('blur', () => end(true));
      name.replaceWith(input);
      input.select();
    },

    rows() {
      return [...this.node.querySelectorAll('.obj-row')];
    },

    // A click on a row selects what it stands for; Ctrl adds it or takes
    // it away, Shift selects from the row last clicked to this one.
    pick(node, event) {
      const stage = GL.edit.stage;
      this.range = null;
      const ids = node.dataset.copies.split(',').map(Number);
      const adding = event.ctrlKey || event.metaKey || event.shiftKey;
      const parts = stage.parts();
      if (node.dataset.part) {
        // A part: alone, or with Ctrl or Shift added to the parts of the
        // same object selected, or taken away.
        const part = Number(node.dataset.part);
        const object = node.dataset.object;
        const sameObject = parts.size && this.rows().some((row) => row.dataset.object === object && row.dataset.part && parts.has(Number(row.dataset.part)));
        if (adding && parts.size && !sameObject) { this.host.say(CONFLICT_PART, false); return; }
        if (adding && !parts.size && stage.selection().size) { this.host.say(CONFLICT_OBJECT, false); return; }
        this.anchor = node.dataset.copies;
        if (adding && parts.size) {
          const chosen = new Set(parts);
          if (chosen.has(part)) chosen.delete(part); else chosen.add(part);
          if (chosen.size) stage.selectParts([...stage.selection()][0], chosen); else stage.select([]);
          return;
        }
        stage.selectParts(ids[0], [part]);
        this.mark();
        return;
      }
      if (adding && parts.size) { this.host.say(CONFLICT_PART, false); return; }
      let chosen;
      if (event.shiftKey && this.anchor) {
        const rows = this.rows().filter((row) => !row.dataset.part && !row.dataset.range);
        const [from, to] = [rows.findIndex((row) => row.dataset.copies === this.anchor), rows.indexOf(node)];
        const [low, high] = from < 0 ? [to, to] : [Math.min(from, to), Math.max(from, to)];
        chosen = new Set(rows.slice(low, high + 1).flatMap((row) => row.dataset.copies.split(',').map(Number)));
      } else if (event.ctrlKey || event.metaKey) {
        chosen = new Set(stage.selection());
        const all = ids.every((id) => chosen.has(id));
        for (const id of ids) { if (all) chosen.delete(id); else chosen.add(id); }
        this.anchor = node.dataset.copies;
      } else {
        chosen = new Set(ids);
        this.anchor = node.dataset.copies;
      }
      stage.select(chosen);
      this.mark();
    },

    // Shows which rows are selected, without drawing them anew.
    mark() {
      if (!this.node || !GL.edit) return;
      window.SupportGroups.refresh();
      window.ColorPattern.refresh();
      const selection = GL.edit.stage.selection();
      const parts = GL.edit.stage.parts();
      // A height range stays selected while its object alone is.
      if (this.range) {
        const object = this.rows().find((row) => row.dataset.object === String(this.range.object) && !row.dataset.part && !row.dataset.range);
        const ids = object ? object.dataset.copies.split(',').map(Number) : [];
        const still = ids.length && !parts.size && selection.size === ids.length && ids.every((id) => selection.has(id));
        if (!still) this.range = null;
      }
      const range = this.range;
      for (const row of this.rows()) {
        const ids = row.dataset.copies.split(',').map(Number);
        let on;
        if (row.dataset.range) {
          on = Boolean(range) && String(range.object) === row.dataset.object && row.dataset.range === (range.layers ? 'layers' : range.pattern ? `pattern ${range.pattern}` : String(range.range));
        } else if (range) {
          on = false;
        } else {
          // While parts are selected, their rows and no others.
          on = parts.size ? Boolean(row.dataset.part) && parts.has(Number(row.dataset.part)) && ids.some((id) => selection.has(id)) : !row.dataset.part && ids.every((id) => selection.has(id));
        }
        row.setAttribute('aria-selected', String(on));
      }
      if (this.host.selected) this.host.selected();
    },

    // The name of an object becomes a field to type another into: Enter
    // takes it, Escape leaves it as it was.
    rename(object) {
      const row = this.rows().find((held) => held.dataset.object === String(object) && !held.classList.contains('child'));
      const name = row && row.querySelector('.obj-name');
      if (!name) return;
      const { el } = this.host;
      const input = el('input', { type: 'text', className: 'obj-rename', value: name.textContent, spellcheck: false });
      input.setAttribute('aria-label', t('Name'));
      let done = false;
      const end = (take) => {
        if (done) return;
        done = true;
        const next = input.value.trim();
        if (take && next && next !== name.textContent) GL.edit.commit({ op: 'rename', object, name: next }).then((made) => { if (!made) this.render(); });
        else input.replaceWith(name);
      };
      input.addEventListener('keydown', (event) => {
        if (event.key === 'Enter') { event.preventDefault(); end(true); if (!input.isConnected) this.toPlate(); }
        if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); end(false); this.toPlate(); }
      });
      input.addEventListener('blur', () => end(true));
      name.replaceWith(input);
      input.select();
    },
  };

  GL.objectList = objects;
  GL.SEAMS = SEAMS;
})(window.EdgeGL);
