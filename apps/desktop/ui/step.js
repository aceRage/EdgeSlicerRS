'use strict';

// A STEP file, before it is opened: what its curves are cut into triangles
// by, asked for unless that is turned off (StepMeshDialog.cpp). The limits,
// what is kept and the count are the session's (src/api/step.rs).

/* global t, el, $, tauri, call, say, attempt */

(() => {
  const FIELDS = [
    { name: 'linear', digits: 3, low: 0.001, high: 0.1, wrong: 'Please input a valid value (0.001 < linear deflection < 0.1)' },
    { name: 'angular', digits: 2, low: 0.01, high: 1, wrong: 'Please input a valid value (0.01 < angle deflection < 1.0)' },
  ];

  // A number as typed, with either decimal separator; null when it is none
  // or out of range.
  function typed(field) {
    const text = $(`step-${field.name}`).value.trim().replace(',', '.');
    const value = text === '' ? NaN : Number(text);
    return value >= field.low && value <= field.high ? value : null;
  }

  function wrong(field) {
    $('step-error').textContent = field ? t(field.wrong) : '';
    $('step-error').hidden = !field;
  }

  // The dialog: `{ linear, angular, split }`, or null when it is called off.
  function ask(path, look) {
    const dialog = $('step-dialog');
    $('step-split').checked = look.split;
    $('step-quiet').checked = false;
    wrong(null);
    let timer = 0;
    // Which count is waited for: a later one takes its place.
    let asked = 0;
    async function count() {
      const values = FIELDS.map(typed);
      if (values.includes(null)) return;
      asked += 1;
      const mine = asked;
      $('step-count').textContent = t('Calculating, please wait...');
      let text;
      try {
        const answer = await call('step_count', { path, linear: values[0], angular: values[1] });
        text = answer.count.toLocaleString();
      } catch (error) {
        // The reference goes on saying it calculates.
        text = error.message;
      }
      if (mine === asked && dialog.open) $('step-count').textContent = text;
    }
    const soon = () => { clearTimeout(timer); timer = setTimeout(count, 200); };
    for (const field of FIELDS) {
      const box = $(`step-${field.name}`);
      const slide = $(`step-${field.name}-slide`);
      box.value = look[field.name].toFixed(field.digits);
      slide.value = look[field.name];
      slide.oninput = () => { box.value = Number(slide.value).toFixed(field.digits); wrong(FIELDS.find((one) => typed(one) === null)); soon(); };
      box.oninput = () => {
        const value = typed(field);
        if (value !== null) slide.value = value;
        wrong(FIELDS.find((one) => typed(one) === null));
        soon();
      };
    }
    $('step-wiki').onclick = (event) => {
      event.preventDefault();
      const page = event.currentTarget.href;
      attempt(async () => { if (tauri) await tauri.core.invoke('hand_off', { page }); else say(page); });
    };
    return new Promise((resolve) => {
      let chosen = null;
      $('step-form').onsubmit = (event) => {
        event.preventDefault();
        const bad = FIELDS.find((field) => typed(field) === null);
        wrong(bad);
        if (bad) { $(`step-${bad.name}`).focus(); return; }
        chosen = { linear: typed(FIELDS[0]), angular: typed(FIELDS[1]), split: $('step-split').checked };
        dialog.close();
      };
      $('step-cancel').onclick = () => dialog.close();
      dialog.addEventListener('close', () => {
        clearTimeout(timer);
        asked += 1;
        resolve(chosen);
      }, { once: true });
      dialog.showModal();
      $('step-ok').focus();
      count();
    });
  }

  // The notice about names that are not UTF-8 (Plater.cpp l.16404).
  function told() {
    const dialog = $('step-names');
    $('step-names-quiet').checked = false;
    return new Promise((resolve) => {
      dialog.addEventListener('close', async () => {
        if ($('step-names-quiet').checked) await call('step_keep', { quiet_names: true }).catch(() => {});
        resolve();
      }, { once: true });
      dialog.showModal();
    });
  }

  window.StepFiles = {
    // What to open a file with, to go with its path in the call: nothing
    // more for a file that is no STEP file or when it is not asked about,
    // null when the person called it off or it cannot be read (said here).
    async options(path) {
      let look;
      try {
        look = await call('step_look', { path });
      } catch (error) {
        say(error.message, true);
        return null;
      }
      if (!look) return {};
      if (look.garbled) await told();
      if (!look.ask) return {};
      const step = await ask(path, look);
      if (!step) {
        await call('step_done');
        return null;
      }
      await call('step_keep', { ...step, quiet: $('step-quiet').checked });
      return { step };
    },
  };
})();
