// "Send" and "Send all" for a Bambu Lab printer (SendToPrinter.cpp
// `SendToPrinterDialog`): the sliced file of the plate shown, or of every
// plate, put on the printer's card under a name; nothing is started. The
// session writes and sends it (bambu_store.rs), its progress as a print's.
'use strict';

const BambuStore = (() => {
  // The dialog as it stands: `{ project, all, crossing, answer, task }`;
  // null while it is closed.
  let now = null;
  let timer = null;
  let asked = 0;
  const at = (id) => $(`bambu-store-${id}`);

  async function open(all) {
    const project = activeId();
    if (!project) return;
    const crossing = await crossingAsked({ project, all });
    if (crossing === null) return;
    now = { project, all, crossing, answer: null, task: null };
    at('progress').hidden = true;
    at('code').hidden = true;
    at('name').value = '';
    at('name').disabled = false;
    said(t('Synchronizing device information'), 'quiet');
    at('go').disabled = true;
    at('cancel').textContent = t('Cancel');
    at('dialog').showModal();
    await refresh(true);
  }

  function said(text, kind) {
    at('status').textContent = text;
    at('status').className = kind;
  }

  // Asked again while the dialog is open, as the reference's timer does.
  async function refresh(connect = false, devId = null) {
    clearTimeout(timer);
    const mine = now;
    if (!mine || mine.task) return;
    const args = { project: mine.project, all: mine.all, connect };
    const chosen = devId || at('printer').value;
    if (chosen && !chosen.startsWith('@')) args.dev_id = chosen;
    const number = ++asked;
    let answer;
    try {
      answer = await call('bambu_store_prepare', args);
    } catch (error) {
      if (number === asked && mine === now) {
        said(error.message, 'error');
        at('go').disabled = true;
      }
      return;
    }
    if (number !== asked || mine !== now || mine.task) return;
    // The name offered is the person's to change: set once.
    if (!mine.answer) at('name').value = answer.name;
    mine.answer = answer;
    drawBambuPrinterChoices(at('printer'), answer.printers, answer.account_printers, answer.printer, answer.nearby);
    code(answer.refused, false);
    said(answer.status.message, answer.status.warning ? 'warn' : 'quiet');
    at('go').disabled = !answer.status.can_send;
    timer = setTimeout(() => refresh(false), 2000);
  }

  function code(refused, offered) {
    at('code').hidden = !refused && !offered;
    at('code').textContent = refused ? t('The printer refused the access code. Re-enter it') : t('Input access code');
  }

  async function send() {
    const mine = now;
    const devId = at('printer').value;
    if (!mine || mine.task || !devId || devId.startsWith('@')) return;
    clearTimeout(timer);
    asked += 1;
    at('go').disabled = true;
    let answer;
    try {
      const pictures = await window.slicedPictures(mine.project, mine.all).catch(() => ({}));
      answer = await callOut('bambu_store', { project: mine.project, all: mine.all, dev_id: devId, name: at('name').value, pictures, covers: await window.sentCovers(mine.project, mine.all), crossing: mine.crossing });
    } catch (error) {
      await inform(t('Send to Printer SD card'), error.message);
    }
    if (mine !== now) return;
    if (!answer) {
      await refresh(false);
      return;
    }
    mine.task = { id: answer.task, done: false };
    at('name').disabled = true;
    at('detail').textContent = '';
    at('progress').hidden = false;
    follow(mine);
  }

  async function follow(mine) {
    const p = await call('bambu_task', { task: mine.task.id });
    if (p.done && p.ok) await refreshSent();
    if (mine !== now) return;
    at('bar').style.width = `${Math.max(0, p.percent)}%`;
    at('message').textContent = p.message;
    at('message').className = p.done && !p.ok ? 'error' : '';
    if (!p.done) {
      setTimeout(() => attempt(() => follow(mine)), 250);
      return;
    }
    at('cancel').textContent = t('Close');
    mine.task.done = true;
    if (p.ok) {
      setTimeout(() => { if (mine === now) at('dialog').close(); }, 3000);
      return;
    }
    // Why it failed stays to be read; it can be sent again.
    at('detail').textContent = p.detail || '';
    code(p.refused, p.ask_code);
    mine.task = null;
    at('name').disabled = false;
    at('go').disabled = false;
  }

  at('go').addEventListener('click', () => attempt(send));
  at('refresh').addEventListener('click', () => attempt(() => refresh(true)));
  at('printer').addEventListener('change', () => attempt(async () => {
    const answer = (now && now.answer) || {};
    const picked = await pickBambuAccountPrinter(at('printer'), answer.account_printers, answer.printer, answer.nearby);
    if (picked !== null) {
      await refresh(false, picked || null);
      return;
    }
    await call('bambu_select', { dev_id: at('printer').value });
    await refresh(true);
  }));
  at('code').addEventListener('click', () => attempt(async () => {
    if (await askBambuCode(at('printer').value)) await refresh(false);
  }));
  // Enter in the name sends nothing: the file goes by "Send" alone.
  at('form').addEventListener('submit', (event) => event.preventDefault());
  at('cancel').addEventListener('click', () => attempt(async () => {
    if (now && now.task && !now.task.done) await call('bambu_task_cancel', { task: now.task.id });
    else at('dialog').close();
  }));
  // Escape while it is sent stops the send, as "Cancel" does.
  at('dialog').addEventListener('cancel', (event) => {
    if (!now || !now.task || now.task.done) return;
    event.preventDefault();
    call('bambu_task_cancel', { task: now.task.id }).catch(() => {});
  });
  at('dialog').addEventListener('close', () => {
    if (at('dialog').open) return;
    clearTimeout(timer);
    now = null;
  });

  return { open };
})();
