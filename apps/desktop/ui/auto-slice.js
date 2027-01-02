// "Auto slice after changes" (Preferences > Slicing & Presets; Plater.cpp
// `schedule_auto_reslice_if_needed`): while Preview is shown, the plate
// shown is sliced again by itself when something it is sliced with has
// changed. Changes within the delay asked for make one slice.
const AutoSlice = (() => {
  let timer = null;
  // The project last looked at, and how often it had changed by then.
  let seen = { id: null, changed: null };

  function stop() {
    clearTimeout(timer);
    timer = null;
  }

  const asked = (project) => Boolean(project) && state.tab === 'preview' && Prefs.flag('auto_slice_after_change');

  // Each time the page shows how a project stands (app.js `showButtons`).
  function look(project) {
    const was = seen;
    seen = project ? { id: project.id, changed: project.changed } : { id: null, changed: null };
    if (!asked(project) || was.id !== seen.id) {
      stop();
      return;
    }
    if (was.changed === seen.changed) return;
    stop();
    const seconds = Number.parseInt(Prefs.get('auto_slice_change_delay_seconds'), 10);
    timer = setTimeout(go, Math.max(0, Number.isFinite(seconds) ? seconds : 0) * 1000);
  }

  function go() {
    timer = null;
    const project = state.project;
    if (!asked(project)) return;
    // The slice the change made useless is still stopping.
    if (slicingNow()) {
      timer = setTimeout(go, 150);
      return;
    }
    const plate = plateKey();
    if (project.sliced || !sliceable(project).some((held) => held === plate && !heldBack(held))) return;
    attempt(() => slice(false, true));
  }

  return { look };
})();
