'use strict';

// Where the sidebar's sections are: in the sidebar, or in a column at the
// left or the right of the stage (`layout`, src/api/layout/places.rs; the
// C++ application's SidebarSections). A section is moved by its title's
// menu, by dragging its title, by View > "Sidebar sections", and back to
// the sidebar with "Reset Window Layout".
//
// A column with the Process section is as high as the page, and the stage
// stands beside it. One without is only as high as its sections: it lies
// over the edge of the 3D view, which goes on below it. The stage's own
// panels keep clear of both (style.css, `--under-left`).
//
// Preview's layers slider keeps to the edge of the view: under a low
// column at the right, in what height that leaves it, and at the left,
// the legend with it, where the column leaves too little (`sliderPlace`).
//
// What is kept does not change with the window: where there is no room
// for a column, its sections are shown in the sidebar until there is.
//
// Loaded before i18n.js, which puts the sections in their places before
// the page is first shown; `init` is for app.js, whose functions are used
// from then on.

/* global t, attempt, call, showMenu, menuGroups, inform, Menu, I18n, sideWidth, showSideWidth, showSide, widthGrip */

const SideColumns = (() => {
  const TITLES = { printer: 'Printer', filament: 'Filaments', objects: 'Objects', process: 'Process' };
  const MOVING = Object.keys(TITLES);
  const node = (id) => document.getElementById(id);
  const holder = { side: () => node('side'), left: () => node('column-left'), right: () => node('column-right') };
  const scroller = { side: () => node('side-scroll'), left: () => node('column-left').querySelector('.sections'), right: () => node('column-right').querySelector('.sections') };

  // What is kept, and what there is room for: { side, left, right }, each
  // a list of sections, and the columns' widths.
  let kept = null;
  let shown = { places: { side: MOVING, left: [], right: [] }, widths: { left: 0, right: 0 } };
  const listeners = [];
  const slider = { top: 0 };
  const sliderListeners = [];

  // ---- what there is room for; no page here ----

  const copy = (places) => ({ side: [...places.side], left: [...places.left], right: [...places.right] });
  const placeOf = (places, section) => ['side', 'left', 'right'].find((place) => places[place].includes(section));

  // Below the last section that usually stands above it (places.rs).
  function putUsual(column, section) {
    const order = MOVING.indexOf(section);
    const above = column.findLastIndex((each) => MOVING.indexOf(each) < order);
    column.splice(above + 1, 0, section);
  }

  // The places with a section moved as places.rs moves it: `before` a
  // section, null for the end, undefined for its usual place.
  function moved(places, section, to, before) {
    const out = copy(places);
    if (before === section) return out;
    const from = out[placeOf(out, section)];
    from.splice(from.indexOf(section), 1);
    if (before === undefined) putUsual(out[to], section);
    else out[to].splice(before === null ? out[to].length : out[to].indexOf(before), 0, section);
    return out;
  }

  // `page`: its width, the width the sidebar needs with something in it
  // (`side`) and with a preset's pages open (`panel`, else 0), the least
  // and the most a column has, its usual width, and the least the stage
  // has. A column there is no room for goes back into the sidebar: the one
  // without Process first, and the right one of two alike.
  function fit(places, widths, page) {
    const out = copy(places);
    const back = (place) => { for (const section of out[place].splice(0)) putUsual(out.side, section); };
    const columns = () => ['left', 'right'].filter((place) => out[place].length);
    const room = () => page.width - page.stage - Math.max(page.panel, out.side.length ? page.side : 0);
    while (columns().length && columns().length * page.least > room()) {
      const there = columns();
      back(there.findLast((place) => !out[place].includes('process')) || there[0]);
    }
    const sizes = { left: 0, right: 0 };
    let free = room();
    const there = columns();
    there.forEach((place, at) => {
      const others = (there.length - at - 1) * page.least;
      sizes[place] = Math.max(page.least, Math.min(widths[place] || page.usual, page.most, free - others));
      free -= sizes[place];
    });
    return { places: out, widths: sizes };
  }

  // Where Preview's layers slider stands, in a stage `height` high: at the
  // 'right', 'under' a low column there from `top` on, or at the 'left',
  // beside a column as high as the page or too high to leave it room.
  // `column`: the right column's height, 0 where none is shown.
  const SLIDER = { least: 160, foot: 126, label: 40 };
  function sliderPlace(column, compact, height) {
    if (!column) return { at: 'right', top: 0 };
    const top = Math.round(column) + SLIDER.label;
    if (compact && height - SLIDER.foot - top >= SLIDER.least) return { at: 'under', top };
    return { at: 'left', top: 0 };
  }

  // ---- the page ----

  function page() {
    const plater = node('plater');
    const narrow = window.matchMedia('(max-width: 760px)').matches;
    const panel = plater.classList.contains('presets-open') ? parseInt(getComputedStyle(plater).getPropertyValue('--side-panel-min'), 10) || 340 : 0;
    return {
      width: narrow ? 0 : plater.clientWidth || window.innerWidth,
      side: kept.sidebar_min,
      panel,
      least: kept.sidebar_min,
      most: kept.sidebar_max,
      usual: Math.round(Math.max(kept.sidebar_min, Math.min(window.innerWidth * 0.24, 380))),
      stage: kept.stage_min,
    };
  }

  // Puts the sections where they are kept, as far as there is room.
  function show() {
    if (!kept) return;
    const plater = node('plater');
    const at = page();
    // Not laid out (another tab is shown): asked again once it is.
    if (!at.width && !window.matchMedia('(max-width: 760px)').matches) return;
    const now = fit(kept.places, kept.column_widths, at);
    const same = JSON.stringify(now) === JSON.stringify(shown);
    shown = now;
    const focused = document.activeElement;
    for (const place of ['side', 'left', 'right']) {
      const into = scroller[place]();
      now.places[place].forEach((name, index) => {
        const section = node(`s-${name}`);
        // Only what is out of its place is moved: the others keep their focus and lists.
        if (into.children[index] !== section) into.insertBefore(section, into.children[index] || null);
      });
    }
    for (const place of ['left', 'right']) {
      const column = holder[place]();
      const there = now.places[place].length > 0;
      const compact = there && !now.places[place].includes('process');
      column.hidden = !there;
      column.classList.toggle('compact', compact);
      column.style.width = there ? `${now.widths[place]}px` : '';
      plater.style.setProperty(`--over-${place}`, `${compact ? now.widths[place] : 0}px`);
    }
    plater.style.setProperty('--columns', `${now.widths.left + now.widths.right}px`);
    const empty = !now.places.side.length;
    plater.classList.toggle('side-empty', empty && !at.panel);
    // The status line and the profiles folder are at the foot of the first that is shown.
    const foot = holder[!empty || at.panel ? 'side' : now.places.left.length ? 'left' : 'right']();
    const status = node('status-line');
    if (status.parentElement !== foot) {
      const grip = foot.querySelector(':scope > [role="separator"]');
      grip.before(status, node('side-foot'));
    }
    if (focused && focused !== document.activeElement && document.contains(focused)) focused.focus({ preventScroll: true });
    showSlider();
    if (!same) for (const listener of listeners) listener();
  }

  function showSlider() {
    const stage = node('stage');
    if (!stage.clientHeight) return;
    const column = holder.right();
    const { at, top } = sliderPlace(column.offsetHeight, column.classList.contains('compact'), stage.clientHeight);
    if (stage.dataset.slider === at && slider.top === top) return;
    slider.top = top;
    stage.dataset.slider = at;
    stage.style.setProperty('--slider-top', `${top}px`);
    for (const listener of sliderListeners) listener();
  }

  function take(layout) {
    kept = layout;
    show();
  }

  // ---- moving ----

  const fits = (section, to, before) => {
    const places = fit(moved(kept.places, section, to, before), kept.column_widths, page()).places;
    return places[to].includes(section);
  };

  async function change(asked, section) {
    take(await call('layout_set', asked));
    const title = section && I18n.sectionTitle(section);
    if (title) {
      // The menu has closed, whose entry had the keys: they go on from the title.
      const at = document.activeElement;
      if (!at || at === document.body || !at.offsetParent) title.focus({ preventScroll: true });
      title.scrollIntoView({ block: 'nearest' });
    }
    Menu.refresh(true).catch(() => {});
  }

  const noRoom = () => t('There is no room for it beside the 3D view in this window.');

  // One of the title menu's moves: a place, "up" or "down".
  async function move(section, to) {
    if ((to === 'left' || to === 'right') && !fits(section, to)) {
      await inform(t(TITLES[section]), noRoom());
      return;
    }
    await change({ move: { section, to } }, section);
  }

  // "Reset Window Layout": everything in the sidebar at its usual width, which is shown.
  async function reset() {
    await change({ reset: true });
    sideWidth.width = null;
    showSideWidth(null);
    showSide(true);
  }

  const LABELS = { left: 'Own column on the left', right: 'Own column on the right', up: 'Move up', down: 'Move down', side: 'Back to the sidebar' };

  function menu(section, x, y) {
    const can = kept.moves[section];
    const entry = (to) => {
      const room = (to !== 'left' && to !== 'right') || !can.includes(to) || fits(section, to);
      return [t(LABELS[to]), () => attempt(() => move(section, to)), { disabled: !can.includes(to) || !room, why: room ? '' : noRoom() }];
    };
    showMenu(x, y, menuGroups(
      [entry('left'), entry('right')],
      [entry('up'), entry('down')],
      [entry('side')],
      [[t('Reset Window Layout'), () => attempt(reset)]],
    ));
  }

  // ---- dragging a title ----

  // So far inside the 3D view its edges take a column, and so far a
  // pressed title moves before it is a drag.
  const EDGE = 72;
  const FAR = 6;

  // What letting go at a point of the page does: { to, before } as
  // places.rs has them, with the section it is shown above (`above`), or
  // null where nothing would change or there is no place.
  function dropAt(section, x, y) {
    const { places } = shown;
    const panel = node('plater').classList.contains('presets-open');
    for (const place of ['left', 'right', 'side']) {
      const column = places[place];
      if (!column.length || (place === 'side' && panel)) continue;
      const box = holder[place]().getBoundingClientRect();
      if (x < box.left || x >= box.right || y < box.top || y >= box.bottom) continue;
      const at = column.findIndex((name) => {
        const each = node(`s-${name}`).getBoundingClientRect();
        return y < each.top + each.height / 2;
      });
      const index = at < 0 ? column.length : at;
      const own = column.indexOf(section);
      if (own >= 0 && (index === own || index === own + 1)) return null;
      // Above the next one that is kept there: one shown here for want of
      // room is kept elsewhere.
      const before = column.slice(index).find((name) => name !== section && kept.places[place].includes(name)) || null;
      return { to: place, before, above: column[index] || null };
    }
    const view = node('view3d').getBoundingClientRect();
    if (x < view.left || x >= view.right || y < view.top || y >= view.bottom) return null;
    for (const place of ['left', 'right']) {
      const inside = place === 'left' ? x - view.left : view.right - x;
      // Below a low column: at its end.
      const reach = places[place].length ? Math.max(EDGE, shown.widths[place]) : EDGE;
      if (inside >= reach) continue;
      if (places[place].at(-1) === section || !fits(section, place, null)) return null;
      return { to: place, before: null, above: null };
    }
    return null;
  }

  // Where that is, in the window: a bar between two sections, or the
  // column as it will be, from the places with the drop made.
  function frameOf(section, drop) {
    const column = shown.places[drop.to];
    if (column.length) {
      const box = scroller[drop.to]().getBoundingClientRect();
      const last = node(`s-${drop.above || column.at(-1)}`).getBoundingClientRect();
      const y = Math.max(box.top, Math.min(drop.above ? last.top : last.bottom, box.bottom) - 2);
      return { left: box.left, top: y, width: box.width, height: 4, bar: true };
    }
    const at = page();
    const now = fit(moved(kept.places, section, drop.to, drop.before), kept.column_widths, at);
    const plater = node('plater').getBoundingClientRect();
    const width = now.widths[drop.to];
    const room = at.width - at.stage - now.widths.left - now.widths.right;
    const side = now.places.side.length || at.panel ? Math.min(holder.side().offsetWidth, Math.max(at.side, room)) : 0;
    const height = section === 'process' ? plater.height : Math.min(plater.height, node(`s-${section}`).offsetHeight + 1);
    return { left: drop.to === 'left' ? plater.left + side : plater.right - width, top: plater.top, width, height, bar: false };
  }

  let drag = null;
  let frame = null;
  function showFrame(place) {
    if (!frame) {
      frame = document.createElement('div');
      frame.id = 'section-drop';
      frame.hidden = true;
      document.body.append(frame);
    }
    frame.hidden = !place;
    if (!place) return;
    frame.classList.toggle('bar', place.bar);
    for (const key of ['left', 'top', 'width', 'height']) frame.style[key] = `${Math.round(place[key])}px`;
  }

  // Ends a drag; `done` lets the section go where it is.
  function endDrag(done) {
    if (!drag) return;
    const { section, head, pointer, dragging, drop } = drag;
    drag = null;
    if (!dragging) return;
    showFrame(null);
    document.body.classList.remove('section-dragging');
    if (head.hasPointerCapture(pointer)) head.releasePointerCapture(pointer);
    // The release is no click on the title: it would fold the section.
    const stop = (event) => { event.stopPropagation(); event.preventDefault(); };
    window.addEventListener('click', stop, { capture: true, once: true });
    setTimeout(() => window.removeEventListener('click', stop, { capture: true }), 0);
    if (done && drop) attempt(() => change({ move: { section, to: drop.to, before: drop.before } }, section));
  }

  function dragFrom(section, head) {
    head.addEventListener('pointerdown', (event) => {
      const title = I18n.sectionTitle(section);
      // A finger scrolls the sidebar; the title's menu is there for it.
      if (event.button !== 0 || event.pointerType === 'touch') return;
      if (!title.contains(event.target) && event.target.closest('button, label, input, select, [role="combobox"]')) return;
      if (window.matchMedia('(max-width: 760px)').matches) return;
      drag = { section, head, pointer: event.pointerId, x: event.clientX, y: event.clientY, dragging: false, drop: null };
    });
    head.addEventListener('lostpointercapture', () => endDrag(false));
  }

  // On the window: a quick hand has left the title before its first move.
  function followDrag(event) {
    if (!drag || event.pointerId !== drag.pointer) return;
    const { section, head } = drag;
    if (!drag.dragging) {
      if (!(event.buttons & 1)) { drag = null; return; }
      if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) <= FAR) return;
      drag.dragging = true;
      head.setPointerCapture(event.pointerId);
      document.body.classList.add('section-dragging');
    }
    drag.drop = dropAt(section, event.clientX, event.clientY);
    showFrame(drag.drop && frameOf(section, drag.drop));
  }

  // ---- once app.js runs ----

  function init() {
    for (const section of MOVING) {
      const head = node(`s-${section}`).querySelector('h2');
      const title = I18n.sectionTitle(section);
      dragFrom(section, head);
      head.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        const box = title.getBoundingClientRect();
        menu(section, event.clientX || box.left, event.clientY || box.bottom);
      });
      title.addEventListener('keydown', (event) => {
        if (event.key !== 'ContextMenu' && !(event.key === 'F10' && event.shiftKey)) return;
        event.preventDefault();
        const box = title.getBoundingClientRect();
        menu(section, box.left, box.bottom);
      });
    }
    for (const place of ['left', 'right']) {
      const column = holder[place]();
      const other = place === 'left' ? 'right' : 'left';
      const keep = (width) => attempt(async () => take(await call('layout_set', { column_widths: { [place]: width } })));
      widthGrip(column.querySelector('.column-grip'), {
        at: () => Math.round(column.getBoundingClientRect().width),
        limits: () => {
          const at = page();
          const room = at.width - at.stage - Math.max(at.panel, shown.places.side.length ? at.side : 0) - shown.widths[other];
          return [at.least, Math.max(at.least, Math.min(at.most, room))];
        },
        show: (width) => {
          kept.column_widths[place] = width;
          show();
        },
        keep,
        from: place === 'left' ? 1 : -1,
      });
    }
    window.addEventListener('pointermove', followDrag);
    window.addEventListener('pointerup', () => endDrag(true));
    window.addEventListener('pointercancel', () => endDrag(false));
    // Escape leaves the section where it was.
    window.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape' || !drag || !drag.dragging) return;
      event.preventDefault();
      event.stopPropagation();
      endDrag(false);
    }, { capture: true });
    window.addEventListener('blur', () => endDrag(false));
    const again = () => show();
    new ResizeObserver(again).observe(node('plater'));
    const sizes = new ResizeObserver(showSlider);
    for (const each of [holder.right(), node('stage')]) sizes.observe(each);
    new MutationObserver(again).observe(node('plater'), { attributes: true, attributeFilter: ['class'] });
    show();
  }

  return {
    MOVING, take, show, move, reset, menu, init, fit, moved, dropAt, sliderPlace,
    get shown() { return shown; },
    // Where a section is shown now: 'side', 'left' or 'right'.
    of: (section) => placeOf(shown.places, section),
    onChange: (listener) => listeners.push(listener),
    // The layers slider, and the legend with it, has moved.
    onSlider: (listener) => sliderListeners.push(listener),
  };
})();
