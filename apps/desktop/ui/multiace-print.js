'use strict';

// "Check and print": a plate checked by the multiACE on the printer and
// started from here (src/api/multiace_preflight.rs). The report first: which
// spool each filament gets, each changeable among those that fit; then a
// question that names the printer, the file and every spool; then the start,
// once; then what became of it. The reference leaves all of it to multiACE's
// own page, which "Send to multiACE" still opens.

const acePrint = { turn: 0, args: null, told: null, chosen: {}, run: null, busy: false, ended: '' };

function openAcePrint(args) {
  Object.assign(acePrint, { turn: acePrint.turn + 1, args, ended: '' });
  const dialog = $('ace-print-dialog');
  dialog.returnValue = 'cancel';
  $('ace-print-title').textContent = t('Print with multiACE');
  if (!dialog.open) dialog.showModal();
  return reviewAcePrint();
}

function acePrintSays(text, kind = 'quiet') {
  $('ace-print-status').className = kind;
  $('ace-print-status').textContent = text;
}

// Sends the plate to be checked, which starts nothing.
async function reviewAcePrint() {
  const turn = ++acePrint.turn;
  Object.assign(acePrint, { told: null, chosen: {}, run: null, busy: true, ended: '' });
  showAcePrint();
  acePrintSays(t('multiACE is checking the plate. This can take a few minutes; nothing prints yet.'));
  let answer;
  try {
    answer = await callOut('multiace_review', acePrint.args);
  } catch (error) {
    answer = { problem: String(error.message || error) };
  }
  if (turn !== acePrint.turn) return;
  acePrint.busy = false;
  if (!answer) {
    $('ace-print-dialog').close('cancel');
    return;
  }
  if (answer.problem) {
    acePrintSays(answer.problem, 'error');
  } else {
    acePrint.told = answer;
    for (const one of answer.filaments) acePrint.chosen[one.t] = one.target || '';
    acePrintSays(answer.notes.join('\n'), 'warn');
  }
  showAcePrint();
}

function showAcePrint() {
  const { told, busy, run, ended } = acePrint;
  $('ace-print-what').textContent = told ? `${told.file} → ${told.printer} · multiACE ${told.version}` : '';
  $('ace-print-map').replaceChildren(...(told ? told.filaments.map(acePrintRow) : []));
  const whole = Boolean(told) && told.filaments.every((one) => acePrint.chosen[one.t]);
  $('ace-print-start').hidden = Boolean(run || ended);
  $('ace-print-start').disabled = busy || !whole;
  $('ace-print-again').hidden = Boolean(run) || ['started', 'handed', 'unknown'].includes(ended);
  $('ace-print-again').disabled = busy;
}

function acePrintRow(one) {
  const { told, chosen, busy, run, ended } = acePrint;
  const fits = told.targets.filter((target) => !one.refused[target.id]);
  const picked = told.targets.find((target) => target.id === chosen[one.t]);
  const select = el('select', { ariaLabel: fmt(t('Spool for filament %1%'), one.number) });
  fill(select, ['', ...fits.map((target) => target.id)], chosen[one.t], [t('No spool'), ...fits.map((target) => target.said)]);
  select.disabled = Boolean(busy || run || ended || !fits.length);
  // Why the others are not offered.
  select.title = Object.values(one.refused).join('\n');
  select.addEventListener('change', () => {
    chosen[one.t] = select.value;
    showAcePrint();
  });
  const why = one.missing || (!picked && one.why) || '';
  return el('tr', {},
    el('td', {}, swatch(one.colour), ` ${one.number} ${one.type}`),
    el('td', { textContent: '→' }),
    el('td', {}, picked ? swatch(picked.colour) : '', ' ', select, why ? el('p', { className: 'warn', textContent: why }) : ''));
}

async function startAcePrint() {
  const { turn, told } = acePrint;
  if (!told || acePrint.busy) return;
  const args = { review: told.review, assignment: { ...acePrint.chosen } };
  acePrint.busy = true;
  showAcePrint();
  let answer = null;
  try {
    const asked = await call('multiace_start', args);
    if (asked.problem) answer = asked;
    else if (await confirmBox(asked.confirm.title, asked.confirm.lines.join('\n'), asked.confirm.ok, t('Cancel')) && turn === acePrint.turn) {
      acePrintSays(t('Asking the printer once more, then starting…'));
      answer = await call('multiace_start', { ...args, confirmed: true });
    }
  } finally {
    if (turn === acePrint.turn) acePrint.busy = false;
    showAcePrint();
  }
  if (!answer || turn !== acePrint.turn) return;
  if (answer.problem) {
    if (answer.again) acePrint.told = null;
    acePrintSays(answer.problem, 'error');
    showAcePrint();
    return;
  }
  acePrint.run = answer.run;
  showAcePrint();
  followAcePrint(answer.run);
}

// What became of it, asked of the session until it is known; told in a box
// when the dialog was closed meanwhile.
async function followAcePrint(run) {
  let now;
  try {
    now = await call('multiace_became', { run });
  } catch (error) {
    now = { state: 'unknown', said: String(error.message || error) };
  }
  const here = acePrint.run === run && $('ace-print-dialog').open;
  if (now.state === 'working') {
    if (here) acePrintSays(`${t('multiACE is preparing the print…')} ${Math.round(now.percent)}% ${now.said}`);
    setTimeout(() => followAcePrint(run), 700);
    return;
  }
  refreshSent().catch(() => {});
  if (!here) {
    inform(t('Print with multiACE'), now.said);
    return;
  }
  Object.assign(acePrint, { run: null, ended: now.state, told: now.state === 'failed' ? null : acePrint.told });
  acePrintSays(now.said, { failed: 'error', unknown: 'warn' }[now.state] || 'quiet');
  showAcePrint();
}

$('ace-print-start').addEventListener('click', () => attempt(startAcePrint));
$('ace-print-again').addEventListener('click', () => attempt(reviewAcePrint));
$('ace-print-dialog').addEventListener('close', () => {
  // An answer still to come is for nobody; a start goes on, and is told.
  acePrint.turn += 1;
  if (!acePrint.run && !['started', 'handed', 'unknown'].includes(acePrint.ended)) return;
  $('send-dialog').close('ok');
  const toDevice = $('send-device').checked;
  remembered.set('open_device_tab_post_upload', toDevice ? '1' : '0');
  if (toDevice) attempt(() => selectTab('device'));
});
