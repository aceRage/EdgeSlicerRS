'use strict';

// "Align" and "Distribute" under the Move tool's fields
// (Gizmos/GizmoObjectManipulation.cpp `do_render_move_window`,
// Gizmos/GLGizmoAlignment.cpp): what is selected brought to a side or the
// middle of the plate, of the object its parts are of, or of one another.
// The arithmetic is the session's (edge_engine align.rs).

/* global t, fmt, el, Prefs */

(function (GL) {
  const SIDES = ['low', 'middle', 'high'];
  // What each does, by axis and side (`_L` of the C++ window).
  const TIPS = [
    [t('Align left'), t('Align left-right center'), t('Align right')],
    [t('Align front'), t('Align front-back center'), t('Align back')],
    [t('Align bottom'), t('Align top-bottom center'), t('Align top')],
  ];
  const SPREADS = [t('Distribute left-right'), t('Distribute front-back'), t('Distribute top-bottom')];
  // `align_origin_labels`, `align_face_name`.
  const PLACES = [[t('Left'), t('Right')], [t('Front'), t('Back')], [t('Bottom'), t('Top')]];
  const FACES = [[t('left face'), t('right face')], [t('front face'), t('back face')], [t('bottom face'), t('top face')]];
  const face = (axis, side) => (side === 'middle' ? t('center') : FACES[axis][side === 'low' ? 0 : 1]);
  // 16 by 16: across for X, up for Y and Z; the low side, the middle, the
  // high side, and spread.
  const ACROSS = ['M2.5,2v12M5,4h8v3h-8ZM5,9.5h5v3h-5Z', 'M8,1.5v13M3.5,4h9v3h-9ZM5.5,9.5h5v3h-5Z', 'M13.5,2v12M3,4h8v3h-8ZM6,9.5h5v3h-5Z', 'M2.5,2v12M13.5,2v12M6.5,4.5h3v7h-3Z'];
  const UP = ['M2,13.5h12M4,3v8h3v-8ZM9.5,6v5h3v-5Z', 'M1.5,8h13M4,3.5v9h3v-9ZM9.5,5.5v5h3v-5Z', 'M2,2.5h12M4,5v8h3v-8ZM9.5,5v5h3v-5Z', 'M2,2.5h12M2,13.5h12M4.5,6.5h7v3h-7Z'];
  // Kept in the app's settings under the reference's keys, with its words.
  const ORIGIN_KEYS = ['align_origin_x', 'align_origin_y', 'align_origin_z'];
  const WORDS = { auto: 'auto', center: 'middle', min: 'low', max: 'high' };

  const NS = 'http://www.w3.org/2000/svg';
  function icon(path) {
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 16 16');
    svg.setAttribute('aria-hidden', 'true');
    const line = document.createElementNS(NS, 'path');
    line.setAttribute('d', path);
    svg.append(line);
    return svg;
  }

  GL.align = {
    // Whether what is selected goes by one another and not by the plate,
    // and which of them stays when that was picked by name: neither is kept.
    selected: false,
    stays: null,

    origin(axis) { return WORDS[Prefs.get(ORIGIN_KEYS[axis])] || 'auto'; },
    anchor() { const mode = Prefs.get('align_anchor_mode'); return ['first', 'none'].includes(mode) ? mode : 'last'; },

    // What moves by itself, in the order it was selected: copies, parts, or
    // the parts of one object selected whole, its modifiers left out.
    items(edit, chosen) {
      const named = (id, name, number) => ({ id, name, number });
      let list;
      if (edit.partMode()) {
        const order = [...edit.stage.parts()];
        list = [...chosen.copies].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id)).map((item) => named(item.id, item.part.name, item.at + 1));
      } else {
        const { objects, placings } = edit.data();
        const order = [...edit.stage.selection()];
        if (chosen.copies.length === 1) {
          list = (objects[chosen.copies[0].object].part_list || []).map((part, at) => [part, at]).filter(([part]) => part.kind !== 'modifier').map(([part, at]) => named(part.id, part.name, at + 1));
        } else {
          list = [...chosen.copies].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id)).map((copy) => {
            // Numbered among all of that name: objects alike are often
            // several with one copy each.
            const { name } = objects[copy.object];
            const same = placings.filter((placing) => objects[placing.object].name === name);
            return named(copy.id, name, same.findIndex((placing) => placing.id === copy.id) + 1);
          });
        }
      }
      // `disambiguate_names`.
      return list.map((item) => ({ ...item, label: list.filter((other) => other.name === item.name).length > 1 ? `${item.name} #${item.number}` : item.name }));
    },

    // The rows under the Move tool's fields, none for nothing to move.
    rows(edit, chosen) {
      const parts = edit.partMode();
      const items = this.items(edit, chosen);
      const several = items.length > 1;
      const within = this.selected && several;
      const again = () => { edit.fields.of = ''; edit.showFields(); };
      const keep = (key, value) => Prefs.set(key, value).then(again, (error) => edit.host.say(error.message, true));
      const copies = parts ? [chosen.copies[0].copy.id] : chosen.copies.map((copy) => copy.id);
      const named = { copies, ...(parts ? { parts: chosen.copies.map((item) => item.id) } : {}) };

      const to = el('select', { className: 'align-to', title: t('Hold down the Ctrl key and click with the left mouse button to select multiple objects, or hold down the Alt key and click with the left mouse button to select multiple parts') });
      to.setAttribute('aria-label', t('Align'));
      if (several) to.append(new Option(t('Align selected'), 'selected'));
      to.append(new Option(parts ? t('Align Object') : t('Align Plate'), 'parent'));
      to.value = within ? 'selected' : 'parent';
      to.addEventListener('change', () => { this.selected = to.value === 'selected'; again(); });
      const nodes = [to];

      // The one that stays (`resolve_anchor`): it counts for an origin that
      // is not "Auto".
      if (!items.some((item) => item.id === this.stays)) this.stays = null;
      const mode = this.anchor();
      const anchor = this.stays !== null ? items.find((item) => item.id === this.stays) : mode === 'none' ? null : mode === 'first' ? items[0] : items[items.length - 1];
      if (within) {
        const tip = t("The item that stays where it is while the other selected items move to it. It is only used when an origin below is not Auto. None aligns every item to the selection's own extremes with nothing fixed.");
        const pick = el('select', { className: 'align-wide', title: tip });
        pick.setAttribute('aria-label', t('Anchor'));
        const shown = (words, which) => (which === mode && this.stays === null && anchor ? `${words}: ${anchor.label}` : words);
        pick.append(new Option(shown(t('Last selected'), 'last'), 'last'), new Option(shown(t('First selected'), 'first'), 'first'),
          ...items.map((item) => new Option(item.label, `item ${item.id}`)), new Option(t('None (selection bounds)'), 'none'));
        pick.value = this.stays !== null ? `item ${this.stays}` : mode;
        pick.addEventListener('change', () => {
          const item = items.find((one) => pick.value === `item ${one.id}`);
          this.stays = item ? item.id : null;
          if (item) again(); else keep('align_anchor_mode', pick.value);
        });
        nodes.push(el('span', { className: 'edit-label', textContent: t('Anchor'), title: tip }), pick);
      }

      const tip = within
        ? t('Which point of each moved item is brought to the target. Auto uses the same side as the button (edge to edge, center to center). Anything else is applied against the anchor.')
        : t("Which point of the selection's bounding box is brought to the target. Auto uses the same side as the button (edge to edge, center to center).");
      nodes.push(el('span', { className: 'edit-label', textContent: t('Origin'), title: tip }));
      for (const axis of [0, 1, 2]) {
        const pick = el('select', { title: tip });
        pick.setAttribute('aria-label', `${t('Origin')} ${'XYZ'[axis]}`);
        pick.append(new Option(t('Auto'), 'auto'), new Option(t('Center'), 'center'), new Option(PLACES[axis][0], 'min'), new Option(PLACES[axis][1], 'max'));
        pick.value = Object.keys(WORDS).find((word) => WORDS[word] === this.origin(axis));
        pick.addEventListener('change', () => keep(ORIGIN_KEYS[axis], pick.value));
        nodes.push(pick);
      }
      nodes.push(el('span'));

      const button = (path, words, act, disabled) => {
        const node = el('button', { type: 'button', className: 'icon tool', title: words, disabled: disabled || edit.busy }, icon(path));
        node.setAttribute('aria-label', words.split('\n')[0]);
        node.addEventListener('click', act);
        return node;
      };
      nodes.push(el('span', { className: 'edit-label', textContent: t('Align') }));
      for (const axis of [0, 1, 2]) {
        const origin = this.origin(axis);
        const stays = within && origin !== 'auto' && anchor;
        nodes.push(el('span', { className: 'align-group' }, ...SIDES.map((side, at) => {
          const sign = at === 1 ? 'XYZ'[axis] : `${at ? '+' : '-'}${'XYZ'[axis]}`;
          let words = `${TIPS[axis][at]} (${sign})`;
          if (origin !== 'auto') {
            const target = stays ? stays.label : within ? t('the selection bounds') : parts ? t('the object') : t('the plate');
            words += `\n${fmt(t('Brings the %s of %s to the %s of %s.'), face(axis, origin), within ? t('each moved item') : t('the selection'), face(axis, side), target)}`;
            if (stays) words += `\n${t('The anchor stays in place.')}`;
          }
          return button((axis ? UP : ACROSS)[at], words, () => edit.commit({
            op: 'align', ...named, axis, side, ...(origin === 'auto' ? {} : { origin }), to: stays ? 'item' : within ? 'selected' : parts ? 'object' : 'plate', ...(stays ? { item: stays.id } : {}),
          }));
        })));
      }
      nodes.push(el('span'));

      if (within) {
        nodes.push(el('span', { className: 'edit-label', textContent: t('Distribute') }));
        const few = items.length < 3;
        for (const axis of [0, 1, 2]) {
          const words = `${SPREADS[axis]} (${'XYZ'[axis]})${few ? `\n${t('Please select at least 3 parts or objects')}` : ''}`;
          nodes.push(el('span', { className: 'align-group' }, button((axis ? UP : ACROSS)[3], words, () => edit.commit({ op: 'distribute', ...named, axis }), few)));
        }
        nodes.push(el('span'));
      }
      return el('div', { className: 'edit-grid align-rows' }, ...nodes);
    },
  };
})(window.EdgeGL);
