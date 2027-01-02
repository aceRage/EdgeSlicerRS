'use strict';

// How a tool of the MCP endpoint reaches the page (src/mcp/page.rs). Only a
// copy that an agent drives (`--mcp`) is given this script; it runs before
// the page's own. `begin` starts one of the functions below by name and
// gives a number; `take` gives what came of it once: `{ done }`, `{ fail }`,
// or `{}` while it still runs.
//
// The page's own functions and state (`state`, `call`, `selectTab`, ...) are
// read as they are when a question comes, never kept.

/* global state, drawnCovers, activeId */

window.EdgeAgent = (() => {
  // In a browser (`--serve`) the page fetches its questions itself.
  const served = Boolean(document.currentScript && 'served' in document.currentScript.dataset);

  // What the page copies as text stays in this copy: the clipboard is the
  // person's.
  let clip = '';
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (text) => { clip = String(text); }, readText: async () => clip } });

  // The window is never on screen, where a web view draws no frames: they
  // are given by a timer instead, as often as a screen would.
  if (!served) {
    let frames = 0;
    const waiting = new Map();
    window.requestAnimationFrame = (work) => {
      frames += 1;
      const frame = frames;
      waiting.set(frame, setTimeout(() => { waiting.delete(frame); work(performance.now()); }, 16));
      return frame;
    };
    window.cancelAnimationFrame = (frame) => { clearTimeout(waiting.get(frame)); waiting.delete(frame); };
    Object.defineProperty(document, 'hidden', { get: () => false });
    Object.defineProperty(document, 'visibilityState', { get: () => 'visible' });
  }

  // What went wrong in the page, for `app_log`.
  const noted = [];
  const note = (level, text) => {
    noted.push({ level, text: String(text).slice(0, 2000) });
    if (noted.length > 500) noted.shift();
  };
  const written = (value) => {
    if (value instanceof Error) return value.stack ? `${value.message}\n${value.stack}` : value.message;
    if (typeof value === 'object') { try { return JSON.stringify(value); } catch { return String(value); } }
    return String(value);
  };
  for (const [name, level] of [['error', 'error'], ['warn', 'warning'], ['info', 'info'], ['log', 'info']]) {
    const own = console[name].bind(console);
    console[name] = (...parts) => { note(level, parts.map(written).join(' ')); own(...parts); };
  }
  window.addEventListener('error', (event) => {
    if (event.error || event.message) note('error', `${event.message} (${event.filename}:${event.lineno})`);
    else if (event.target && event.target !== window) note('error', `not loaded: ${event.target.src || event.target.href || event.target.tagName}`);
  }, true);
  window.addEventListener('unhandledrejection', (event) => note('error', `not caught: ${written(event.reason)}`));
  // The system's own boxes would hold the page up: each is noted and
  // answered as cancelled.
  window.alert = (text) => { note('warning', `alert: ${text}`); };
  window.confirm = (text) => { note('warning', `confirm, answered no: ${text}`); return false; };
  window.prompt = (text) => { note('warning', `prompt, answered nothing: ${text}`); return null; };

  const refuse = (code, message, data = {}) => Object.assign(new Error(message), { code, data });
  const words = (node) => (node ? node.textContent.replace(/\s+/g, ' ').trim() : '');
  // Whether a control is there to be seen and used.
  const seen = (node) => node.checkVisibility({ visibilityProperty: true, opacityProperty: false }) && node.getClientRects().length > 0;

  // ---- dialogs ----

  let numbers = 0;
  const numbered = new WeakMap();
  const numberOf = (node) => {
    if (!numbered.has(node)) { numbers += 1; numbered.set(node, numbers); }
    return numbered.get(node);
  };
  function titleOf(dialog) {
    const by = dialog.getAttribute('aria-labelledby');
    const heading = (by && document.getElementById(by)) || dialog.querySelector('h1, h2, h3, legend, .title');
    return words(heading) || dialog.getAttribute('aria-label') || words(dialog.querySelector('label, p')).slice(0, 80) || dialog.id;
  }
  const spelled = (text) => (/[\p{L}\p{N}?]/u.test(text) ? text : '');
  const labelOf = (button) => spelled(words(button)) || button.value || button.getAttribute('aria-label') || button.title || words(button) || button.id;
  const buttonsOf = (dialog) => [...dialog.querySelectorAll('button, input[type="submit"], input[type="button"]')].filter(seen);
  // The dialogs open, outermost first: in the order they were opened, which
  // is that of the top layer.
  const opened = [];
  const show = HTMLDialogElement.prototype.showModal;
  HTMLDialogElement.prototype.showModal = function showModal() {
    show.call(this);
    const at = opened.indexOf(this);
    if (at >= 0) opened.splice(at, 1);
    opened.push(this);
  };
  function dialogs() {
    for (let at = opened.length - 1; at >= 0; at -= 1) if (!opened[at].open) opened.splice(at, 1);
    return opened.map((dialog) => ({
      id: numberOf(dialog),
      name: dialog.id,
      title: titleOf(dialog),
      class: 'dialog',
      native: false,
      shown: true,
      buttons: buttonsOf(dialog).map((button) => ({ id: button.id || button.value || labelOf(button), label: labelOf(button), enabled: !button.disabled })),
    }));
  }

  // ---- how the page stands ----

  const loaded = () => { try { return Boolean(state); } catch { return false; } };

  // The status line, and what is said on the stage until it is seen to.
  function notifications() {
    const status = document.getElementById('status');
    const said = [];
    const add = (type, level, text, buttons) => { if (text) said.push({ type, level, text: text.slice(0, 1000), buttons }); };
    add('status', status.classList.contains('error') ? 'error' : 'info', words(status), []);
    const notices = [...document.querySelectorAll('#stage-notices > :not(.stage-notices-part, .object-facts), #stage-notices > .stage-notices-part > *')];
    for (const notice of notices) {
      if (notice.closest('[hidden]')) continue;
      const shown = [...notice.querySelectorAll('button')].filter((button) => !button.closest('[hidden]'));
      const bare = notice.cloneNode(true);
      for (const button of bare.querySelectorAll('button')) button.remove();
      add('notice', 'info', words(bare), shown.map(labelOf));
    }
    return said;
  }

  function stateNow() {
    if (!loaded()) return { ready: false, tab: 'prepare', dialogs: can.dialogs(), view: null, notifications: [] };
    return {
      ready: Boolean(state.started && state.project),
      tab: state.tab,
      dialogs: can.dialogs(),
      view: { tab: state.tab },
      notifications: notifications(),
    };
  }

  const can = {
    dialogs,
    state: stateNow,
    said: () => noted.splice(0),
    refresh,
    question: ({ title, text, yes, no }) => (no ? confirmBox(title || '', text || '', yes || t('Yes'), no) : inform(title || '', text || '')),
    selected: () => [...window.EdgeGL.stage.selection()],
    // What `project_save` is given of the plates whose pictures are out of
    // date, as "Save Project" draws them (save.js), and how long it took.
    async covers({ path }) {
      const since = performance.now();
      const covers = await drawnCovers(activeId(), path);
      return { covers, ms: Math.round(performance.now() - since) };
    },
    async select({ copies }) {
      if (state.tab !== 'prepare') await selectTab('prepare');
      window.EdgeGL.stage.select(copies);
    },
  };

  // Puts a change made past the page on it: every project's pictures and
  // results are fetched anew, and the one shown is shown again.
  async function refresh({ tab }) {
    if (!loaded()) return;
    for (const mine of state.kept.values()) {
      mine.plateViews.clear();
      Object.assign(mine, { summary: null, shown: null });
    }
    if (tab && !['prepare', 'preview'].includes(state.tab)) await selectTab(tab);
    state.project = null;
    await applyListing(await call('projects'));
    if (tab && tab !== state.tab && !(tab === 'prepare' && state.project.preview_only)) await selectTab(tab);
    await refreshHeld();
    if (window.EdgeGL.objects) window.EdgeGL.objects.render();
  }

  // ---- questions ----

  let asked = 0;
  const answers = new Map();
  function begin(name, args) {
    asked += 1;
    const number = asked;
    answers.set(number, {});
    const failed = (error) => answers.set(number, {
      fail: { code: error.code && typeof error.code === 'string' ? error.code : 'page_error', message: error.message || String(error), data: error.data || {} },
    });
    try {
      if (!Object.hasOwn(can, name)) throw refuse('page_error', `the page has no function ${name}`);
      const answer = can[name](args);
      if (answer instanceof Promise) answer.then((done) => answers.set(number, { done: done ?? null }), failed);
      else answers.set(number, { done: answer ?? null });
    } catch (error) {
      failed(error);
    }
    return number;
  }
  function take(number) {
    const answer = answers.get(number) || { fail: { code: 'page_gone', message: 'The page was loaded again' } };
    if ('done' in answer || 'fail' in answer) answers.delete(number);
    return answer;
  }

  async function fetchQuestions() {
    const token = document.querySelector('meta[name="edge-token"]').content;
    const post = (path, body) => fetch(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Edge-Token': token },
      body: JSON.stringify(body),
    });
    for (;;) {
      try {
        const asked = await (await post('/agent/next', {})).json();
        if (!asked) continue;
        const number = begin(asked.name, asked.args);
        // The next is fetched beside a long one.
        (async () => {
          let answer = take(number);
          while (!('done' in answer || 'fail' in answer)) {
            await new Promise((resolve) => { setTimeout(resolve, 5); });
            answer = take(number);
          }
          await post('/agent/answer', { ...answer, number: asked.number });
        })();
      } catch {
        await new Promise((resolve) => { setTimeout(resolve, 1000); });
      }
    }
  }
  if (served) window.addEventListener('DOMContentLoaded', fetchQuestions);

  return { begin, take, can, refuse, words, seen, numberOf, titleOf, labelOf, buttonsOf, opened, loaded, note };
})();
