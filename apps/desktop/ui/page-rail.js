'use strict';

// "Settings pages" (Preferences): the pages of the process settings as
// tabs with names over the settings, or as icons that stick out of the
// sidebar into the stage, like the index tabs of a folder
// (SettingsPageTabs.cpp). The icons are the same row of tabs, stood in the
// stage at the sidebar's edge: what the keys, a screen reader and an
// agent's test copy do with the tabs they do with the icons (the
// reference draws its icons in the 3D view, out of the keys' reach).
// The pages of a filament and of the printer keep their names.
//
// They stand beside the Process section: at the stage's left edge, or at
// its right where the section is in the column there. With another column
// between the sidebar and the stage the tabs with names are shown.
//
// Loaded before app.js, whose `$`, `t` and `showMenu` are used once the
// page runs.

/* global $, t, attempt, showMenu, I18n, Prefs, SideColumns, layPageTabs */

const PageRail = (() => {
  // A page's icon, by its message id; one of none of them has the last.
  const ICONS = {
    Quality: 'M2.5,12.5h11M2.5,9.5h11M2.5,6.5h11M5,3.5h6',
    Strength: 'M2.5,2.5h11v11h-11zM2.5,8l5.5,-5.5M2.5,13.5l11,-11M8,13.5l5.5,-5.5',
    Speed: 'M2.5,12a6.2,6.2 0 1 1 11,0M8,10.5l3,-4.5',
    Support: 'M2.5,3h11M4.5,3v10.5M8,3v10.5M11.5,3v10.5M2.5,13.5h11',
    Multimaterial: 'M8,2l5.5,3l-5.5,3l-5.5,-3zM2.5,8l5.5,3l5.5,-3M2.5,11l5.5,3l5.5,-3',
    Others: 'M3.5,8h0.01M8,8h0.01M12.5,8h0.01',
    Frequent: 'M8,2l1.8,3.8l4.2,0.5l-3.1,2.9l0.8,4.1l-3.7,-2l-3.7,2l0.8,-4.1l-3.1,-2.9l4.2,-0.5z',
    'Plate Settings': 'M2.5,4h11v9h-11zM2.5,7h11M6,4v9',
  };
  const OTHER = 'M3,4h10M3,8h10M3,12h6';

  // Where the page is one column there is no edge to stand at.
  const wide = window.matchMedia('(min-width: 761px)');
  const tabs = () => $('process-tabs');
  // What keeps the place of the tabs in the sidebar.
  const place = document.createComment('process-tabs');
  let on = false;
  // The stage's edge the Process section is at: 'left', 'right' or null.
  function edge() {
    const place = SideColumns.of('process');
    return place !== 'side' ? place : SideColumns.shown.places.left.length ? null : 'left';
  }

  // The tabs made anew are given their icons (settings.js `showSettingsPage`).
  function dress() {
    if (!on) return;
    for (const tab of tabs().querySelectorAll('[role="tab"]')) {
      if (tab.querySelector('svg')) continue;
      tab.dataset.name = [...tab.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.nodeValue).join('');
      tab.insertAdjacentHTML('afterbegin', `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${ICONS[tab.dataset.page] || OTHER}"/></svg>`);
    }
  }

  // Beside the top of the page's settings, and higher where the window is
  // too low for all of them; the stage's own panels keep clear (style.css,
  // `--under-left`).
  function stand() {
    const stage = $('stage');
    const plater = $('plater').classList;
    // A preset's pages take the place of the sidebar's sections, not of a column's.
    const covered = plater.contains('presets-open') && SideColumns.of('process') === 'side';
    const shown = on && !plater.contains('side-off') && !covered && !I18n.sectionFolded('process');
    tabs().classList.toggle('away', on && !shown);
    tabs().classList.toggle('right', on && edge() === 'right');
    for (const side of ['left', 'right']) plater.toggle(`rail-${side}`, shown && !tabs().hidden && edge() === side);
    if (!shown || tabs().hidden) return;
    const box = stage.getBoundingClientRect();
    const head = $('s-process').querySelector('.fold-pin').getBoundingClientRect();
    const lowest = box.height - tabs().offsetHeight - 12;
    tabs().style.top = `${Math.round(Math.max(12, Math.min(head.bottom - box.top, lowest)))}px`;
  }

  function refresh() {
    const wanted = Prefs.get('settings_pages') === 'icons' && wide.matches && edge() !== null;
    if (wanted !== on) {
      on = wanted;
      const row = tabs();
      for (const svg of row.querySelectorAll('svg')) svg.remove();
      if (on) { row.before(place); $('view3d').after(row); } else { place.replaceWith(row); row.style.top = ''; }
      row.classList.toggle('rail', on);
      row.classList.remove('away');
      if (on) row.setAttribute('aria-orientation', 'vertical'); else row.removeAttribute('aria-orientation');
      dress();
      layPageTabs(row);
    }
    stand();
  }

  // The two looks, from a right click on a tab or an icon.
  function menu(event) {
    event.preventDefault();
    let { clientX: x, clientY: y } = event;
    if (!x && !y) {
      // From the keys: beside the tab.
      const box = event.target.getBoundingClientRect();
      [x, y] = [box.right, box.top];
    }
    const choose = (value) => () => attempt(() => Prefs.set('settings_pages', value));
    showMenu(x, y, [
      t('Settings pages'),
      [t('Text tabs'), choose('tabs'), { checked: Prefs.get('settings_pages') !== 'icons' }],
      [t('Icons beside the sidebar'), choose('icons'), { checked: Prefs.get('settings_pages') === 'icons', disabled: !wide.matches }],
    ]);
  }

  function init() {
    tabs().addEventListener('contextmenu', menu);
    Prefs.onChange(refresh);
    SideColumns.onChange(refresh);
    wide.addEventListener('change', refresh);
    const moved = () => { if (on) stand(); };
    // Whichever column scrolls.
    $('plater').addEventListener('scroll', moved, { passive: true, capture: true });
    const sizes = new ResizeObserver(moved);
    for (const node of [$('stage'), $('side-scroll'), tabs(), ...document.querySelectorAll('.fold, #s-process .fold-pin')]) sizes.observe(node);
    const states = new MutationObserver(moved);
    for (const node of [$('plater'), $('s-process')]) states.observe(node, { attributes: true, attributeFilter: ['class'] });
    states.observe(tabs(), { attributes: true, attributeFilter: ['hidden'] });
  }

  return { init, dress, get on() { return on; } };
})();
