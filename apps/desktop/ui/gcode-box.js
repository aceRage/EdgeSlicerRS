'use strict';

// "Edit Custom G-code" (EditGCodeDialog.cpp): the window a G-code of the
// printer's, the filament's or the process's pages is edited in, with the
// placeholders it may use beside it, coloured and checked as it is typed.
// The list, the colours and the check are the session's
// (src/api/settings/gcode_box.rs); the check never stops a save.

/* global t, fmt, el, svg, call, attempt, modal, inform, activeId */

(() => {
  const PENCIL = 'M10.6,2.4l3,3l-8.1,8.1H2.5v-3ZM9,4l3,3';
  const PLUS = 'M8 3v10M3 8h10';
  const WAIT = 300; // ms after the last key, as the C++ waits

  const isGcode = (key, option) => Boolean(option.code) && key.endsWith('_gcode');

  // ---- the placeholders ----

  const leafText = (param) => param.key + (param.list ? '[]' : '');

  // The tree beside the text. `picked(param)` hears of the one chosen,
  // `add(param)` of one to put in the text.
  function placeholders(tree, { picked, add }) {
    const list = el('div', { className: 'gb-tree', tabIndex: -1 });
    const opened = new Set();
    let search = '';
    let chosen = null;

    const choose = (param, node) => {
      if (chosen) chosen.classList.remove('on');
      chosen = node;
      node.classList.add('on');
      picked(param);
    };

    const leaf = (param) => {
      const words = leafText(param);
      const at = search ? words.toLowerCase().indexOf(search) : -1;
      const node = el('button', { type: 'button', className: 'gb-leaf' },
        ...(at < 0 ? [words] : [words.slice(0, at), el('mark', { textContent: words.slice(at, at + search.length) }), words.slice(at + search.length)]));
      node.addEventListener('focus', () => choose(param, node));
      node.addEventListener('click', () => { node.focus(); choose(param, node); });
      node.addEventListener('dblclick', () => add(param));
      node.addEventListener('keydown', (event) => {
        if (event.key !== 'Enter') return;
        event.preventDefault();
        add(param);
      });
      return node;
    };

    // What of a group the search finds; all of it without one.
    const found = (group) => {
      const params = (group.params || []).filter((param) => !search || leafText(param).toLowerCase().includes(search));
      const groups = (group.groups || []).map(found).filter(Boolean);
      return params.length || groups.length ? { ...group, params, groups } : null;
    };

    const branch = (group, path, depth) => {
      const id = `${path}/${group.title}`;
      const node = el('details', { className: 'gb-group' });
      node.style.setProperty('--depth', depth);
      // "Extruder %d" is one page of settings for every extruder.
      const title = group.name ? fmt(t(group.title), group.name) : t(group.title).replace(/\s*%d/, '');
      node.append(el('summary', { textContent: title }));
      // Filled when it is opened: the presets' settings are a thousand.
      const fill = () => {
        if (node.childElementCount > 1) return;
        node.append(...group.groups.map((each) => branch(each, id, depth + 1)), el('div', { className: 'gb-leaves' }, ...group.params.map(leaf)));
      };
      node.addEventListener('toggle', () => {
        if (node.open) fill();
        if (search) return;
        if (node.open) opened.add(id); else opened.delete(id);
      });
      if (search || opened.has(id)) { fill(); node.open = true; }
      return node;
    };

    const show = () => {
      chosen = null;
      const groups = tree.map(found).filter(Boolean);
      list.replaceChildren(...groups.map((group) => branch(group, '', 0)));
    };

    // Up and down go through what is to be seen.
    list.addEventListener('keydown', (event) => {
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      const rows = [...list.querySelectorAll('summary, .gb-leaf')].filter((row) => row.checkVisibility());
      const next = rows[rows.indexOf(document.activeElement) + (event.key === 'ArrowDown' ? 1 : -1)];
      if (!next) return;
      event.preventDefault();
      next.focus();
    });

    for (const group of tree) if (group.open) opened.add(`/${group.title}`);
    show();
    return { list, search: (words) => { search = words.trim().toLowerCase(); show(); }, chosen: () => chosen };
  }

  // ---- the text ----

  // A text area with its text drawn, coloured, behind it.
  function editor(value, checked) {
    const area = el('textarea', { className: 'gb-text', spellcheck: false, wrap: 'off', value });
    area.setAttribute('aria-label', t('Edit Custom G-code'));
    area.setAttribute('autocapitalize', 'off');
    const drawn = el('pre', { className: 'gb-drawn' });
    const numbers = el('pre', { className: 'gb-numbers' });
    drawn.setAttribute('aria-hidden', 'true');
    numbers.setAttribute('aria-hidden', 'true');
    const box = el('div', { className: 'gb-editor' }, el('div', { className: 'gb-gutter' }, numbers), el('div', { className: 'gb-page' }, drawn, area));
    let last = value;
    let spans = [];  // [start, length, style]
    let issues = [];
    let timer = 0;
    let asked = 0;

    const draw = () => {
      const text = area.value;
      // Where a colour or a mark begins or ends.
      const cuts = new Set([0, text.length]);
      for (const [start, length] of spans) { cuts.add(start); cuts.add(start + length); }
      for (const issue of issues) { cuts.add(issue.start); cuts.add(issue.start + issue.length); }
      const places = [...cuts].filter((at) => at <= text.length).sort((a, b) => a - b);
      const nodes = [];
      let span = 0;
      for (let index = 0; index + 1 < places.length; index += 1) {
        const [from, to] = [places[index], places[index + 1]];
        while (span < spans.length && spans[span][0] + spans[span][1] <= from) span += 1;
        const names = [];
        if (span < spans.length && spans[span][0] <= from) names.push(`gb-${spans[span][2]}`);
        const issue = issues.find((each) => each.start <= from && from < each.start + each.length);
        if (issue) names.push(issue.error ? 'gb-error' : 'gb-warning');
        const piece = text.slice(from, to);
        nodes.push(names.length ? el('span', { className: names.join(' '), textContent: piece }) : piece);
      }
      // A last line that is empty has its height all the same.
      drawn.replaceChildren(...nodes, '\n');
      const lines = text.split('\n').length;
      const marks = new Map();
      for (const issue of issues) {
        const mark = marks.get(issue.line) || { error: false, says: [] };
        mark.error = mark.error || issue.error;
        mark.says.push(issue.message);
        marks.set(issue.line, mark);
      }
      const rows = [];
      for (let line = 1; line <= lines; line += 1) {
        const mark = marks.get(line);
        rows.push(mark ? el('span', { className: mark.error ? 'gb-line-error' : 'gb-line-warning', textContent: line, title: mark.says.join('\n') }) : String(line), '\n');
      }
      numbers.replaceChildren(...rows);
      follow();
    };

    const follow = () => {
      drawn.style.transform = `translate(${-area.scrollLeft}px, ${-area.scrollTop}px)`;
      numbers.style.transform = `translateY(${-area.scrollTop}px)`;
    };

    // Until the session answers, the pieces after an edit keep their colours where they moved to.
    const moved = () => {
      const text = area.value;
      const most = Math.min(text.length, last.length);
      let head = 0;
      while (head < most && text[head] === last[head]) head += 1;
      let tail = 0;
      while (tail < most - head && text[text.length - 1 - tail] === last[last.length - 1 - tail]) tail += 1;
      const [end, by] = [last.length - tail, text.length - last.length];
      const shift = (start, length) => (start + length <= head ? [start, length] : start >= end ? [start + by, length] : start < head ? [start, head - start] : null);
      spans = spans.map(([start, length, style]) => { const at = shift(start, length); return at && [...at, style]; }).filter(Boolean);
      issues = issues.map((issue) => { const at = shift(issue.start, issue.length); return at && { ...issue, start: at[0], length: at[1] }; }).filter(Boolean);
      last = text;
    };

    const check = async () => {
      const order = ++asked;
      const answer = await call('gcode_check', { project: activeId(), text: area.value });
      if (order !== asked) return;
      last = area.value;
      ({ spans, issues } = answer);
      draw();
      checked(answer);
    };

    area.addEventListener('scroll', follow);
    area.addEventListener('input', () => {
      asked += 1;
      moved();
      draw();
      clearTimeout(timer);
      timer = setTimeout(() => attempt(check), WAIT);
    });
    // What is wrong where the pointer is, by the face's fixed width.
    area.addEventListener('mousemove', (event) => {
      if (!issues.length) { if (area.title) area.title = ''; return; }
      const style = getComputedStyle(drawn);
      const probe = el('span', { textContent: '0'.repeat(50) });
      drawn.append(probe);
      const wide = probe.getBoundingClientRect().width / 50;
      probe.remove();
      const page = drawn.getBoundingClientRect();
      const line = Math.floor((event.clientY - page.top - parseFloat(style.paddingTop)) / parseFloat(style.lineHeight));
      const column = Math.floor((event.clientX - page.left - parseFloat(style.paddingLeft)) / wide);
      const rows = area.value.split('\n');
      let at = -1;
      if (line >= 0 && line < rows.length && column >= 0 && column < rows[line].length) at = rows.slice(0, line).reduce((sum, row) => sum + row.length + 1, column);
      const says = issues.filter((issue) => issue.start <= at && at < issue.start + issue.length).map((issue) => issue.message).join('\n');
      if (area.title !== says) area.title = says;
    });

    return {
      box,
      area,
      check,
      stop: () => clearTimeout(timer),
      goTo(issue) {
        area.focus();
        area.setSelectionRange(issue.start, issue.start + issue.length);
        const height = parseFloat(getComputedStyle(drawn).lineHeight);
        area.scrollTop = Math.max(0, (issue.line - 1) * height - area.clientHeight / 3);
        const column = issue.start - (area.value.lastIndexOf('\n', issue.start - 1) + 1);
        area.scrollLeft = column > 60 ? area.scrollWidth : 0;
      },
    };
  }

  // Puts a placeholder where the caret is, in braces unless it stands in an
  // expression already (the C++ leaves the braces out, and the name alone
  // is plain text to it). At the end of a text not touched since the last
  // one it goes on a line of its own.
  function put(area, param, fresh) {
    const [from, to] = [area.selectionStart, area.selectionEnd];
    const before = area.value.slice(0, from);
    const inside = before.lastIndexOf('{') > before.lastIndexOf('}');
    const name = leafText(param);
    const line = fresh && from === area.value.length && before !== '' && !before.endsWith('\n') ? '\n' : '';
    const words = line + (inside ? name : `{${name}}`);
    area.focus();
    area.setSelectionRange(from, to);
    // The one way that keeps the text area's own undo.
    if (!document.execCommand('insertText', false, words)) {
      area.setRangeText(words, from, to, 'end');
      area.dispatchEvent(new Event('input'));
    }
    // Into the brackets of a list.
    if (param.list) {
      const caret = from + line.length + (inside ? 0 : 1) + name.length - 1;
      area.setSelectionRange(caret, caret);
    }
  }

  // ---- the window ----

  // The text as it was left with "OK"; null when it was called off.
  async function edited(key, value) {
    const { groups } = await call('gcode_placeholders', { key });
    const dialog = el('dialog', { className: 'gb-dialog' });
    dialog.setAttribute('aria-labelledby', 'gb-title');
    const status = el('button', { type: 'button', className: 'gb-status' });
    status.setAttribute('role', 'status');
    let first = null;
    const text = editor(value, (answer) => {
      [first] = answer.issues;
      status.textContent = answer.status;
      status.classList.toggle('error', answer.errors > 0);
      status.classList.toggle('warns', Boolean(first) && !answer.errors);
      status.title = first ? t('Click to go to the first problem. Saving is never blocked.') : '';
    });
    status.addEventListener('click', () => { if (first) text.goTo(first); });

    const label = el('strong', { textContent: t('Select placeholder') });
    const kind = el('span', { className: 'quiet' });
    const says = el('p');
    let param = null;
    let fresh = true;
    for (const event of ['keydown', 'pointerdown']) text.area.addEventListener(event, () => { fresh = false; });
    const add = el('button', { type: 'button', className: 'icon gb-add', title: t('Add selected placeholder to G-code'), ariaLabel: t('Add selected placeholder to G-code'), disabled: true }, svg(PLUS));
    const insert = (which) => { put(text.area, which, fresh); fresh = true; };
    add.addEventListener('click', () => insert(param));
    const tree = placeholders(groups, {
      picked: (which) => {
        param = which;
        add.disabled = false;
        const names = [which.full_label, which.label].filter(Boolean).map((name) => t(name));
        label.textContent = [...new Set(names)].join(' > ') || which.key;
        kind.textContent = `${which.type}${which.list ? '[]' : ''}`;
        says.textContent = which.tooltip ? t(which.tooltip) : '';
      },
      add: insert,
    });
    const search = el('input', { type: 'search', placeholder: t('Search G-code placeholders'), autocomplete: 'off', spellcheck: false });
    search.setAttribute('aria-label', t('Search G-code placeholders'));
    search.addEventListener('input', () => tree.search(search.value));

    const ok = el('button', { type: 'button', className: 'primary', textContent: t('OK') });
    const cancel = el('button', { type: 'button', textContent: t('Cancel') });
    ok.addEventListener('click', () => dialog.close('ok'));
    cancel.addEventListener('click', () => dialog.close('cancel'));
    dialog.append(
      el('h2', { id: 'gb-title', textContent: fmt(t('Edit Custom G-code (%1%)'), key) }),
      el('div', { className: 'gb-parts' },
        el('div', { className: 'gb-side' },
          el('div', { className: 'gb-find' }, search, add),
          el('p', { className: 'quiet', textContent: t('Built-in placeholders (Double click item to add to G-code)') }),
          tree.list,
          el('div', { className: 'gb-about' }, el('div', {}, label, ' ', kind), says)),
        el('div', { className: 'gb-main' }, text.box, status)),
      el('div', { className: 'dialog-foot' }, el('div', { className: 'grow' }), ok, cancel));
    document.body.append(dialog);
    const done = modal(dialog);
    text.area.focus();
    text.area.setSelectionRange(value.length, value.length);
    text.area.scrollTop = text.area.scrollHeight;
    attempt(text.check);
    const said = await done;
    text.stop();
    const now = text.area.value;
    dialog.remove();
    return said ? now : null;
  }

  window.GcodeBox = {
    is: isGcode,

    // The button of a G-code's row that opens the window.
    button(key, option, input, commit) {
      const node = el('button', { type: 'button', className: 'icon opt-edit', title: t('Edit Custom G-code'), ariaLabel: `${option.label}: ${t('Edit Custom G-code')}` }, svg(PENCIL));
      node.addEventListener('click', () => attempt(async () => {
        const was = input.value;
        const now = await edited(key, was);
        if (now !== null && now !== was) await commit(now);
      }));
      return node;
    },

    // After a G-code is set, in its row or in the window: comments only the
    // slicer may write are told of (Tab.cpp `validate_custom_gcode`).
    async warn(title, text) {
      const { reserved } = await call('gcode_check', { project: activeId(), text });
      if (reserved) await inform(`${t('Reserved keywords found')} ${t(title)}`, reserved);
    },
  };
})();
