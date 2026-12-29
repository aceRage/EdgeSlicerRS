'use strict';

// Generic shapes: the menu's list of them ("Cube" to "Torus";
// GUI_Factories.cpp `append_submenu_add_generic`) and the dialog that asks
// for a shape's dimensions before it is added (PrimitiveSizeDialog.cpp).
// The shapes, their sizes and those kept for them are the session's
// (`primitive`, src/api/edit/primitives.rs).

/* global t, el, $, call, attempt, say, activeId, Prefs */

(() => {
  const SHAPES = ['Cube', 'Cylinder', 'Sphere', 'Cone', 'Disc', 'Torus'];

  // "Add Handy models" (`append_submenu_add_handy_model`): the models
  // shipped with the app, whose files the session knows (`handy_model`).
  const HANDY = ['Orca Cube', 'OrcaSliced Combo', 'Orca Badge', 'Orca Tolerance Test', '3DBenchy', 'Cali Cat',
    'Autodesk FDM Test', 'Voron Cube', 'Stanford Bunny', 'Orca String Hell'];

  // A number as typed, with either decimal separator; NaN when it is none.
  const typed = (field) => {
    const text = field.value.trim().replace(',', '.');
    return text === '' ? NaN : Number(text);
  };

  // Asks for the dimensions; null when it is called off.
  function ask(described) {
    const dialog = $('shape-dialog');
    $('shape-title').textContent = t(described.shape);
    $('shape-error').hidden = true;
    const uniform = $('shape-uniform');
    uniform.checked = false;
    uniform.closest('label').hidden = described.sizes.length < 2;
    $('shape-keep').checked = false;
    $('shape-quiet').checked = false;
    // What each was before it was typed over, for "Uniform scale".
    const last = described.sizes.map((one) => one.size);
    const fields = described.sizes.map((one, at) => {
      const field = el('input', { type: 'text', inputMode: 'decimal', autocomplete: 'off', spellcheck: false, value: one.size.toFixed(2), id: `shape-size-${at}` });
      field.addEventListener('input', () => {
        const value = typed(field);
        if (!(value > 0) || !Number.isFinite(value)) return;
        if (uniform.checked) {
          const times = value / last[at];
          fields.forEach((other, index) => {
            if (index === at) return;
            last[index] *= times;
            other.value = last[index].toFixed(2);
          });
        }
        last[at] = value;
      });
      return field;
    });
    $('shape-sizes').replaceChildren(...described.sizes.map((one, at) => el('div', { className: 'shape-size' },
      el('label', { htmlFor: `shape-size-${at}`, textContent: t(one.label) }),
      el('span', { className: 'unit' }, fields[at], ` ${t('mm')}`))));
    return new Promise((resolve) => {
      let size = null;
      $('shape-form').onsubmit = (event) => {
        event.preventDefault();
        const read = fields.map(typed);
        const wrong = read.findIndex((value) => !Number.isFinite(value) || value <= 0);
        if (wrong >= 0) {
          $('shape-error').textContent = Number.isFinite(read[wrong]) ? t('The size must be greater than zero') : t('Invalid numeric input.');
          $('shape-error').hidden = false;
          fields[wrong].focus();
          fields[wrong].select();
          return;
        }
        size = read;
        dialog.close();
      };
      $('shape-cancel').onclick = () => dialog.close();
      dialog.addEventListener('close', () => resolve(size), { once: true });
      dialog.showModal();
      fields[0].focus();
      fields[0].select();
    });
  }

  // The size to add a shape in: the one kept for it, or its own, asked for
  // first unless that is turned off. Null when it is called off.
  async function sizeOf(shape) {
    const described = await call('primitive', { project: activeId(), shape });
    if (!described.ask) return described.sizes.map((one) => one.size);
    const size = await ask(described);
    if (!size) return null;
    if ($('shape-keep').checked) await call('primitive_keep', { project: activeId(), shape, size });
    if ($('shape-quiet').checked) await Prefs.set('enable_primitive_size_dialog', 'false');
    return size;
  }

  window.Shapes = {
    // The menu's entries, `add` being given the shape and its size.
    items(add, disabled) {
      return SHAPES.map((shape) => [t(shape), () => attempt(async () => {
        const size = await sizeOf(shape);
        if (size) await add(shape, size);
      }), { disabled }]);
    },

    // The shipped models' entries, `add` being given the files of the one
    // picked and whether they are to be arranged.
    handy(add, disabled) {
      return HANDY.map((name) => [t(name), () => attempt(async () => {
        const { paths, arrange } = await call('handy_model', { name });
        await add(paths, arrange);
      }), { disabled }]);
    },
  };
})();
