'use strict';

// "Color set" of the preferences (GUI_Colors.cpp, `ui_color_set`): the
// colours that tell things apart by hue alone. The scales of the sliced
// preview, the axes, the two of a pair in the measure, assembly and cut
// tools, and what the painting tools brush and mark; as they always were,
// or in a set for eyes that are weak in green, red or blue. A set's axes
// are lighter on the dark theme.
(function (GL) {
  const rgb = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
  const one = (hex) => rgb(hex).map((part) => part / 255);
  const opaque = (hex) => [...one(hex), 1];

  // libslic3r/Color.hpp ColorRGB::X, Y, Z; TriangleSelectorGUI::enforcers_color,
  // blockers_color; mm_gouraud.fs; GLGizmoMeasure.cpp, GLGizmoCut.cpp;
  // libvgcode include/ColorRange.hpp DEFAULT_RANGES_COLORS, least first.
  const AXES = ['#ff3c5b', '#64c818', '#2f88e9'].map(opaque);
  const plain = {
    axes: { light: AXES, dark: AXES },
    enforcer: [0.5, 1, 0.5, 1],
    blocker: [1, 0.5, 0.5, 1],
    overhang: [0.78, 0, 0],
    pair: [[0.25, 0.75, 0.75], [0.75, 0.25, 0.75]],
    cut: [[0, 1, 1], [1, 0, 1]],
    ranges: [[11, 44, 122], [19, 89, 133], [28, 136, 145], [4, 214, 15], [170, 242, 0], [252, 249, 3], [245, 206, 10], [227, 136, 32], [209, 104, 48], [194, 82, 60], [148, 38, 22]],
  };
  const pair = ['#0070D2', '#0FAD4E'].map(one);
  const deutan = {
    axes: { light: ['#FF5A87', '#5EA600', '#0075FF'].map(opaque), dark: ['#FA7DA2', '#B6FF00', '#0075FF'].map(opaque) },
    enforcer: opaque('#78FF00'),
    blocker: opaque('#A9000A'),
    overhang: one('#00729B'),
    pair,
    cut: pair,
    ranges: ['#1A0684', '#4126CA', '#1281D5', '#0DB7D8', '#19E8FE', '#E7FFC9', '#FEF000', '#D9BE20', '#CC8600', '#DA4C5F', '#AA2E37'].map(rgb),
  };
  const SETS = {
    default: plain,
    deutan,
    protan: { ...deutan, enforcer: opaque('#00FF00'), blocker: opaque('#D93A15'), overhang: one('#004BBC') },
    tritan: {
      ...plain,
      axes: { light: ['#FF0200', '#06AD1D', '#9F00F8'].map(opaque), dark: ['#F67271', '#37FC5E', '#934FFF'].map(opaque) },
      enforcer: opaque('#009AE6'),
      blocker: opaque('#FF003F'),
      overhang: one('#AC00FF'),
      ranges: deutan.ranges,
    },
  };
  // Each once for either theme, so that a set can be told by what it is.
  const shown = {};
  for (const [name, set] of Object.entries(SETS)) {
    for (const theme of ['light', 'dark']) shown[`${name} ${theme}`] = { ...set, axes: set.axes[theme] };
  }

  // The colours of the set chosen, a name that is not known being the
  // default one's.
  GL.colours = () => {
    const name = typeof Prefs !== 'undefined' && Prefs.get('ui_color_set');
    return shown[`${Object.hasOwn(SETS, name || '') ? name : 'default'} ${EdgeTheme.light() ? 'light' : 'dark'}`];
  };

  // The axes' letters beside their numbers take the same (edit.css, gl.css).
  function letters() {
    GL.colours().axes.forEach((colour, at) => {
      document.documentElement.style.setProperty(`--axis-${'xyz'[at]}`, `rgb(${colour.slice(0, 3).map((part) => Math.round(part * 255)).join(',')})`);
    });
  }
  document.addEventListener('scripts-loaded', () => {
    letters();
    Prefs.onChange(letters);
    document.addEventListener('themechange', letters);
  });
})(window.EdgeGL);
