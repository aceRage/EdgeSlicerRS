'use strict';

// "Add Custom Models" (CustomModelsMenu.cpp): the models in a folder of the
// app's data, a sub-menu for each folder in it, and what puts one there
// (custom_models.rs).

/* global t, fmt, call, attempt, askText, confirmBox, say, activeId, Menu */

(function () {
  // What the folder holds, read again before each menu that shows it.
  let held = { files: [], folders: [], more: false };

  // `menu_label`: at most 60 characters.
  const label = (text) => (text.length > 60 ? `${text.slice(0, 57)}...` : text);

  window.CustomModels = {
    async refresh() {
      held = await call('custom_models', {}).catch(() => ({ files: [], folders: [], more: false }));
    },

    // The sub-menu; `add` puts the model of a path in, `copies` are those
    // selected.
    items(add, copies, disabled) {
      const listed = (folder) => [
        ...folder.folders.map((inner) => [label(inner.label), null, { items: listed(inner) }]),
        ...folder.files.map((file) => [label(file.label), () => add(file.path), { disabled }]),
      ];
      const found = listed(held);
      if (!found.length) found.push([t('No custom models yet'), null, { disabled: true }]);
      else if (held.more) found.push([t('More models are in the folder'), null, { disabled: true }]);
      return [...found, null, [`${t('Save selected object to Custom Models')}...`, () => attempt(() => this.save(copies)), this.saves(copies)],
        [t('Open Custom Models folder'), () => attempt(() => Menu.showFolder('custom_models')), { title: t('Open the folder the custom models are kept in') }]];
    },

    // How the entry that saves is shown.
    saves(copies) {
      return { disabled: !copies.length, title: t('Save the selected object, with its parts, modifiers, settings overrides, painting and filament, to the Custom Models folder') };
    },

    // `save_selection_as_custom_model`: `copies` are `{ id, name }`.
    async save(copies) {
      const name = await askText(t('Name for the custom model:'), copies[0].name);
      if (!name) return;
      const args = { project: activeId(), copies: copies.map((copy) => copy.id), name };
      let answer = await call('custom_model_save', args);
      if (answer.exists) {
        const sure = await confirmBox(t('Save to Custom Models'), fmt(t('A custom model named "%1%" already exists. Do you want to replace it?'), answer.name), t('Yes'), t('No'));
        if (!sure) return;
        answer = await call('custom_model_save', { ...args, replace: true });
      }
      say(fmt(t('Saved to Custom Models: %1%'), answer.saved));
    },

  };
})();
