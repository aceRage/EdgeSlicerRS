'use strict';

// A window of the app's own over the plate: moved by its head, sized by
// its sides and corners, and not in the way of anything else on the page,
// which stays in use beside it (a <dialog> would take the page's keys and
// clicks). It is a child of #plater, so it is there on Prepare and
// Preview, and keeps its head in reach whatever size the page has. Where
// it was put is kept for next time.
//
// Loaded before settings.js, whose window of a filament's or the
// printer's settings is the first of these.

/* global $, el, remembered */

// Where a window `place` ([left, top, width, height]) stands in a page
// `room` ([width, height]) wide and high: no larger than the page, no
// smaller than `least`, all of it on the page.
function windowWithin([left, top, width, height], [wide, high], least) {
  const w = Math.min(Math.max(width, least[0]), Math.max(wide, 0));
  const h = Math.min(Math.max(height, least[1]), Math.max(high, 0));
  return [Math.max(0, Math.min(left, wide - w)), Math.max(0, Math.min(top, high - h)), w, h].map(Math.round);
}

// `node`: the window; `head`: what it is moved by; `title`: what takes the
// keys when it opens, whose arrows move it (with Shift they size it, with
// Alt a pixel at a time); `key`: the name its place is kept by; `least`:
// its smallest size; `usual`: its place the first time, from the page's size.
function floatWindow({ node, head, title, key, least, usual }) {
  const page = () => $('plater');
  const room = () => [page().clientWidth, page().clientHeight];
  // The place wanted; what is shown is that, kept within the page.
  let place = null;

  function read() {
    try {
      const kept = JSON.parse(remembered.get(key));
      return Array.isArray(kept) && kept.length === 4 && kept.every(Number.isFinite) ? kept : null;
    } catch { return null; }
  }
  function show() {
    if (node.hidden || !room()[0]) return;
    const [left, top, width, height] = windowWithin(place, room(), least);
    Object.assign(node.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
  }
  // `from` with the sides that `moves` names (left, top, right, bottom)
  // moved by (x, y): a side stops at the page's edge and at the smallest size.
  function moved(from, moves, x, y) {
    const [wide, high] = room();
    if (moves.every(Boolean)) return windowWithin([from[0] + x, from[1] + y, from[2], from[3]], [wide, high], least);
    let [l, t, r, b] = [from[0], from[1], from[0] + from[2], from[1] + from[3]];
    if (moves[0]) l = Math.max(0, Math.min(l + x, r - least[0]));
    if (moves[1]) t = Math.max(0, Math.min(t + y, b - least[1]));
    if (moves[2]) r = Math.min(wide, Math.max(r + x, l + least[0]));
    if (moves[3]) b = Math.min(high, Math.max(b + y, t + least[1]));
    return [l, t, r - l, b - t];
  }
  const now = () => windowWithin(place, room(), least);
  const keep = () => remembered.set(key, JSON.stringify(place));

  function drag(grip, moves, but) {
    grip.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || (but && event.target.closest(but))) return;
      // Without this a drag selects the page's text.
      event.preventDefault();
      if (!node.contains(document.activeElement)) title.focus({ preventScroll: true });
      grip.setPointerCapture(event.pointerId);
      const from = now();
      const move = (to) => { place = moved(from, moves, to.clientX - event.clientX, to.clientY - event.clientY); show(); };
      const end = () => {
        grip.removeEventListener('pointermove', move);
        for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) grip.removeEventListener(name, end);
        keep();
      };
      grip.addEventListener('pointermove', move);
      for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) grip.addEventListener(name, end);
    });
  }

  node.classList.add('float-window');
  drag(head, [1, 1, 1, 1], 'button, input, select, label, a');
  for (const side of ['n', 's', 'w', 'e', 'nw', 'ne', 'sw', 'se']) {
    const grip = el('div', { className: `float-grip ${side}`, ariaHidden: 'true' });
    drag(grip, ['w', 'n', 'e', 's'].map((each) => Number(side.includes(each))));
    node.append(grip);
  }
  title.addEventListener('keydown', (event) => {
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
    if (!by || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    event.stopPropagation();
    const [x, y] = by.map((each) => each * (event.altKey ? 1 : 16));
    place = moved(now(), event.shiftKey ? [0, 0, 1, 1] : [1, 1, 1, 1], x, y);
    show();
    keep();
  });
  new ResizeObserver(show).observe(page());

  return {
    open() {
      node.hidden = false;
      if (!place) place = read() || usual(...room());
      show();
    },
    close() { node.hidden = true; },
  };
}
