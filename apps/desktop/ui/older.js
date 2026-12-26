'use strict';

// "Keep project values" (Plater.cpp `notify_project_value_resets`): what of
// a project opened was put to the installed presets' values, said in the
// stage until it is kept or put aside (src/api/older_projects.rs).

/* global t, $, el, call, attempt, state, say, applyListing */

window.OlderProjects = (() => {
  let node = null;

  async function answer(id, keep) {
    const listing = await call('project_keep_values', { project: id, keep });
    if (keep) state.project = null;
    await applyListing(listing);
    if (listing.said) say(listing.said);
  }

  // The notice of the project shown.
  function show(listing) {
    if (!node) {
      node = el('div', { className: 'stage-notices-part', hidden: true });
      $('stage-notices').append(node);
    }
    const shown = listing.projects.find((project) => project.id === listing.active);
    const said = shown && shown.put_back;
    node.hidden = !said;
    if (!said) {
      node.replaceChildren();
      return;
    }
    const link = el('button', { type: 'button', className: 'link', textContent: said.keep });
    link.addEventListener('click', () => attempt(() => answer(shown.id, true)));
    const shut = el('button', { type: 'button', className: 'icon tool', textContent: '✕', title: t('Close') });
    shut.setAttribute('aria-label', t('Close'));
    shut.addEventListener('click', () => attempt(() => answer(shown.id, false)));
    node.replaceChildren(el('div', { className: 'simplify-notice overlay', role: 'status' },
      el('div', {}, el('span', { textContent: said.text }),
        ...said.lines.map((line) => el('div', { className: 'quiet', textContent: line }))),
      link, shut));
  }

  return { show };
})();
