'use strict';

// "multiACE" on a Snapmaker U1's "Status" (GUI/MultiAceDevicePanel.cpp): the
// filament changers' slots, the heads and the file waiting for the preflight,
// as `multiace_device` answers (src/api/multiace_device.rs). It only reads.
// Shown where the project's printer preset has tools that multiACE feeds; one
// of the Snapmaker account's is reached over Snapmaker's service, where the
// add-on is not.
// **Differs**: a card under the printer's panels, not a tab beside them, and
// without an address of its own: it is that of the printer looked at, or the
// one last typed for it to send to multiACE.

const MULTIACE_EVERY = 10000;
const aceCard = { of: null, turn: 0, busy: false, asked: 0, at: '', told: null, trouble: null, drawn: '' };

const aceHere = () => Boolean(!isBambu() && !accountPrinter() && hostsState.info && hostsState.info.multiace);
const aceLooked = () => state.tab === 'device' && hostsState.native && hostsState.deviceTab === 'status' && !document.hidden;

// With every reading of the printer while Device is looked at (`drawU1`):
// multiACE itself is asked ten seconds after it was last.
function drawMultiace() {
  const here = aceHere();
  $('u1-multiace').hidden = !here;
  const of = here ? JSON.stringify([onDevice(), multiaceAddress(hostsState.info)]) : null;
  if (aceCard.of !== of) {
    // An answer still to come is another printer's.
    Object.assign(aceCard, { of, turn: aceCard.turn + 1, busy: false, asked: 0, at: '', told: null, trouble: null });
    if (here) showMultiace();
  }
  if (here && aceLooked() && Date.now() - aceCard.asked >= MULTIACE_EVERY) readMultiace();
}

async function readMultiace() {
  if (aceCard.busy) return;
  const { turn } = aceCard;
  Object.assign(aceCard, { busy: true, asked: Date.now() });
  showMultiace();
  let answer;
  try {
    answer = await call('multiace_device', { ...onDevice(), address: multiaceAddress(hostsState.info) });
  } catch (error) {
    answer = { problem: String(error.message || error) };
  }
  if (aceCard.turn !== turn) return;
  aceCard.busy = false;
  aceCard.trouble = answer.problem ? answer : null;
  // One that stops answering for a moment does not empty the card.
  if (!answer.problem) {
    aceCard.told = answer;
    aceCard.at = Prefs.clock(new Date(), { seconds: true });
  } else if (!answer.unreachable) {
    aceCard.told = null;
  }
  showMultiace();
}

function showMultiace() {
  const { told, trouble, busy } = aceCard;
  const last = trouble || told;
  $('u1-ace-refresh').disabled = busy;
  $('u1-ace-preflight').classList.toggle('primary', Boolean(last && last.waiting));
  $('u1-ace-inbox').textContent = (last && last.inbox) || '';
  $('u1-ace-inbox').classList.toggle('waiting', Boolean(last && last.waiting));
  $('u1-ace-said').textContent = told ? [told.title, fmt(t('read at %1%'), aceCard.at)].join(' · ')
    : trouble ? '' : t('Reading multiACE on the printer...');
  $('u1-ace-trouble').textContent = trouble ? trouble.problem : (told && told.notes) || '';
  $('u1-ace-trouble').className = trouble ? 'error' : 'quiet';
  // Drawn again only when something in it changed.
  const drawn = JSON.stringify(told && [told.heads, told.units]);
  if (aceCard.drawn === drawn) return;
  aceCard.drawn = drawn;
  $('u1-ace-body').hidden = !told;
  if (!told) return;
  $('u1-ace-heads').replaceChildren(...told.heads.map(aceHead));
  $('u1-ace-units').replaceChildren(...(told.units.length ? told.units.map(aceUnit)
    : [el('p', { className: 'quiet', textContent: t('multiACE reports no connected units.') })]));
}

function aceHead(head) {
  const swatch = el('span', { className: 'swatch' });
  if (head.colour) swatch.style.background = head.colour;
  const held = [head.material, head.holds].filter(Boolean).join(' · ');
  return el('div', { className: 'u1-ace-head' },
    el('p', {}, el('b', { textContent: head.name }), ...(head.nozzle ? [el('span', { className: 'quiet num', textContent: `${head.nozzle} mm` })] : [])),
    el('p', { className: 'quiet', textContent: head.feed }),
    el('p', { className: head.failed ? 'error' : '' }, ...(held || head.colour ? [...(head.failed ? [] : [swatch]), el('span', { textContent: held })] : [])));
}

function aceUnit(unit) {
  return el('div', { className: `dv-unit${unit.off ? ' off' : ''}` },
    el('div', { className: 'dv-unit-head' }, el('span', { className: 'dv-unit-name', textContent: unit.name }), el('span', { className: 'quiet dv-air', textContent: unit.said })),
    el('div', { className: 'dv-cans' }, ...unit.slots.map((slot) => {
      const tile = slotTile({ name: slot.name, loaded: slot.loaded, type: slot.material, color: slot.colour, remain: -1 });
      const can = tile.querySelector('.dv-can');
      // Nothing said of a slot is not an empty one.
      if (!slot.loaded && !slot.empty) can.querySelector('.dv-can-type').textContent = '?';
      tile.classList.toggle('hint', slot.hint);
      can.title = slot.detail;
      can.setAttribute('role', 'img');
      can.setAttribute('aria-label', slot.detail);
      return tile;
    })));
}

$('u1-ace-refresh').addEventListener('click', () => readMultiace());
// multiACE's own page, where the swaps are checked and the print is started:
// it picks up the file that waits.
$('u1-ace-preflight').addEventListener('click', () => {
  const page = (aceCard.trouble || aceCard.told || {}).page;
  if (page) openPreflight({ page, title: t('multiACE preflight'), message: t("multiACE's preflight page: check the filament swaps and start the print") });
  else inform(t('multiACE preflight'), (aceCard.trouble || {}).problem || t('Not read yet.'));
});
