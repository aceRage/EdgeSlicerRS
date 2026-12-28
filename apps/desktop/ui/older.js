'use strict';

// "Keep project values" (Plater.cpp `notify_project_value_resets`): what of
// a project opened was put to the installed presets' values, said in the
// stage until it is kept or put aside (src/api/older_projects.rs); and that
// it asks for the minimum layer time pause, which is no more.

/* global t, $, el, call, attempt, state, say, applyListing, objectsMode, processPages, showProcess, jumpToSetting */

window.OlderProjects = (() => {
  let node = null;

  async function answer(id, keep) {
    const listing = await call('project_keep_values', { project: id, keep });
    if (keep) state.project = null;
    await applyListing(listing);
    if (listing.said) say(listing.said);
  }

  // To the setting that does what the removed one did, on the process
  // pages of the whole print.
  async function goTo(key) {
    objectsMode.on = false;
    $('process-search').value = '';
    await showProcess();
    const holds = (page) => page.groups.some((group) => group.lines.some((line) => line.keys.includes(key)));
    const page = processPages.data.pages.find(holds);
    if (page) jumpToSetting(processPages, { key, page: page.title });
  }

  // One notice: its words, the lines under them, its link and its cross.
  function notice(text, lines, link, act, seen) {
    const go = el('button', { type: 'button', className: 'link', textContent: link });
    go.addEventListener('click', () => attempt(act));
    const shut = el('button', { type: 'button', className: 'icon tool', textContent: '✕', title: t('Close') });
    shut.setAttribute('aria-label', t('Close'));
    shut.addEventListener('click', () => attempt(seen));
    return el('div', { className: 'simplify-notice overlay', role: 'status' },
      el('div', {}, el('span', { textContent: text }),
        ...lines.map((line) => el('div', { className: 'quiet', textContent: line }))),
      go, shut);
  }

  // The notices of the project shown.
  function show(listing) {
    if (!node) {
      node = el('div', { className: 'stage-notices-part', hidden: true });
      $('stage-notices').append(node);
    }
    const shown = listing.projects.find((project) => project.id === listing.active);
    const said = shown && shown.put_back;
    const gone = shown && shown.removed_pause;
    node.hidden = !said && !gone;
    node.replaceChildren(
      ...(said ? [notice(said.text, said.lines, said.keep,
        () => answer(shown.id, true), () => answer(shown.id, false))] : []),
      ...(gone ? [notice(gone.text, [], gone.show, () => goTo(gone.key),
        async () => applyListing(await call('project_removed_pause_seen', { project: shown.id })))] : []));
  }

  return { show };
})();
