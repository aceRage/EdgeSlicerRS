'use strict';

// "Mixed Filaments" under the list of filaments (Plater.cpp, "Add Gradient",
// "Add Pattern", "Add Color"; MixedFilamentDialog.cpp): a row for each, with the
// colour it looks like, and one dialog to make or change one. The session has
// them and mixes the colours (`src/api/mixed.rs`); numbers go on after the
// loaded filaments', and wherever a filament is chosen these are offered too.
//
// Loaded before app.js, whose helpers it uses when it runs, as filaments.js.
const Mixes = (() => {
  const PLUS = 'M8,3.5v9M3.5,8h9';
  const SWAP = 'M3,5.5h10M10.5,3l2.5,2.5l-2.5,2.5M13,10.5h-10M5.5,8l-2.5,2.5l2.5,2.5';
  let asked = 0;             // the last preview asked for
  let done = null;           // what closes the dialog
  let editing = 0;           // the number of the mix it changes
  let ticked = false;        // whether the bias was switched in it

  const colourOf = (project, number) => {
    const colour = (project.colours || [])[number - 1] || '';
    return /^#[0-9a-f]{6}/i.test(colour) ? colour.slice(0, 7) : null;
  };

  function paint(node, colour) {
    node.style.background = colour || '';
    node.style.color = colour ? (brightness(colour) > 0.55 ? '#1c2026' : '#ffffff') : '';
  }

  // What a mix is made of, in short: "1 + 2  75 : 25".
  function words(mix) {
    if (mix.way === 'cycle') return [mix.made.join(' + '), mix.pattern];
    if (mix.way === 'gradient') return [`${mix.a} → ${mix.b}`, `${mix.from} → ${mix.to} %`];
    if (mix.way === 'ratio') {
      // With a bias, what it looks like (Plater.cpp's "~").
      const how = mix.apparent ? `~${mix.apparent.join(' : ')}` : `${100 - mix.mix} : ${mix.mix}`;
      return [`${mix.a} + ${mix.b}`, how];
    }
    return [mix.made.join(' + '), mix.weights ? mix.weights.join(' : ') : ''];
  }

  function edit(args) {
    return call('filament_edit', { project: state.project.id, ...args }).then((answer) => {
      if (answer.done !== null) window.EdgeGL.editor.take(answer);
    });
  }

  function row(project, mix) {
    const swatch = el('span', { className: 'swatch', textContent: String(mix.number) });
    paint(swatch, mix.colour);
    const [made, how] = words(mix);
    const name = el('button', {
      type: 'button',
      className: 'mix-name',
      disabled: !mix.way,
      title: mix.way ? t('Edit Mix') : t('This mix cannot be changed here.'),
      ariaLabel: `${fmt(t('Mixed Filament %d'), mix.number)}: ${made} ${how}`,
    }, el('span', { textContent: made }), el('span', { className: 'mix-how', textContent: how }));
    name.addEventListener('click', () => attempt(() => open(mix)));
    const remove = el('button', { type: 'button', className: 'icon tool', title: t('Delete mixed filament'), ariaLabel: `${t('Delete mixed filament')} ${mix.number}` }, svg('M3.5,8h9'));
    remove.addEventListener('click', () => attempt(() => Filaments.askRemove({ op: 'mix_delete', filament: mix.number })));
    return el('div', { className: 'filament mix' }, swatch, name, remove);
  }

  // The rows, and the head with "Add Mix" once there are two to mix.
  function show(project) {
    const mixes = project.mixed || [];
    $('mixes-head').hidden = project.filament_count < 2 && !mixes.length;
    $('mix-add').disabled = project.filament_count < 2;
    $('mixes').hidden = !mixes.length;
    $('mixes').replaceChildren(...mixes.map((mix) => row(project, mix)));
  }

  // ---- "Add Mix", "Edit Mix" ----

  const ways = () => [...$('mix-ways').querySelectorAll('button')];
  // A mix of three or more by weight has none of the three pages.
  const way = () => ways().find((button) => button.getAttribute('aria-pressed') === 'true')?.dataset.way || 'several';

  // What is said of each method (MixedFilamentDialog.cpp `update_sublayer_card`).
  const LAID = {
    whole: 'The filaments alternate whole layers.',
    split: 'Each layer prints in thin passes within the mixed filament height bounds (Subdivide Mix Layer).',
    shared: "Each layer prints once per filament, each pass as thick as that filament's share of the mix. The first layer prints whole. Every pass is a tool change.",
  };
  const NAMED = { whole: 'Cadence', split: 'Subdivide', shared: 'Ratio' };

  // How its layers are laid, and that a method that splits them is for what is
  // painted unless whole parts are asked for too.
  function method(answer) {
    const laid = answer.laid || 'whole';
    $('mix-method').options[0].textContent = answer.auto ? fmt(t('Auto (%s)'), t(NAMED[answer.auto])) : t('Auto');
    $('mix-method-row').hidden = answer.splits === false;
    $('mix-order-row').hidden = laid !== 'shared';
    const said = [t(answer.splits === false ? 'Cycle patterns keep their own order and print whole layers.' : LAID[laid])];
    if (laid !== 'whole' && !answer.whole_parts) {
      said.push(t('This is for what is painted in the mix; a whole part in it needs "Full domain" as well.'));
    }
    $('mix-info').textContent = said.join(' ');
  }

  // The bias: whose surface it moves in, how far it may, and what the pair
  // looks like with it. A pattern has none, and splitting layers in turns
  // leaves the surface where it is.
  function biased(answer, project) {
    const { asked: used, most, split, of, apparent } = answer.bias;
    const field = $('mix-bias');
    [field.min, field.max] = [-most, most];
    if (!ticked) $('mix-bias-on').checked = used;
    $('mix-bias-on').disabled = split;
    field.disabled = split || !$('mix-bias-on').checked;
    $('mix-bias-of').textContent = String(of);
    paint($('mix-bias-of'), colourOf(project, of));
    $('mix-bias-text').textContent = apparent ? `~${apparent.join(':')}` : '';
  }

  // What the dialog holds beside the filaments and their shares.
  const beside = () => ({
    method: $('mix-method').value,
    in_order: $('mix-order').checked,
    bias: Number($('mix-bias').value) || 0,
    // Only as it was ticked here: it is the process's, for all mixes.
    ...(ticked ? { bias_on: $('mix-bias-on').checked } : {}),
  });

  function held() {
    const now = way();
    if (now === 'several') return { way: now, ...beside(), limit: $('mix-limited').checked ? Number($('mix-limit').value) || 2 : 0 };
    if (now === 'cycle') return { way: now, pattern: $('mix-pattern').value.trim() };
    const pair = { way: now, ...beside(), a: Number($('mix-a').value), b: Number($('mix-b').value) };
    if (now === 'gradient') return { ...pair, from: Number($('mix-from').value), to: Number($('mix-to').value), each_part: $('mix-each-part').checked };
    return { ...pair, mix: Number($('mix-share').value) };
  }

  // The colour it would have, or why it cannot be made.
  async function preview() {
    asked += 1;
    const mine = asked;
    const now = held();
    $('mix-pair').hidden = now.way === 'cycle' || now.way === 'several';
    $('mix-limit-part').hidden = now.way !== 'several';
    $('mix-limit').disabled = !$('mix-limited').checked;
    $('mix-bias-part').hidden = now.way === 'cycle';
    $('mix-ratio-row').hidden = now.way !== 'ratio';
    $('mix-cycle-row').hidden = now.way !== 'cycle';
    $('mix-gradient-row').hidden = now.way !== 'gradient';
    $('mix-share-text').textContent = `${100 - $('mix-share').value} : ${$('mix-share').value}`;
    $('mix-from-text').textContent = `${$('mix-from').value} %`;
    $('mix-to-text').textContent = `${$('mix-to').value} %`;
    const answer = await call('mix_preview', { project: state.project.id, ...(editing ? { filament: editing } : {}), ...now });
    if (mine !== asked) return;
    const project = state.project;
    const [a, b] = [colourOf(project, now.a), colourOf(project, now.b)];
    // A gradient is shown as one, from the bottom up.
    $('mix-colour').style.background = now.way === 'gradient' && a && b && !answer.error
      ? `linear-gradient(to right, ${answer.ends[0]}, ${answer.colour}, ${answer.ends[1]})` : answer.colour || '';
    if (!answer.error) {
      method(answer);
      biased(answer, project);
    }
    $('mix-error').textContent = answer.error || '';
    $('mix-error').hidden = !answer.error;
    $('mix-ok').disabled = Boolean(answer.error);
  }

  function pick(name) {
    for (const button of ways()) button.setAttribute('aria-pressed', String(button.dataset.way === name));
  }

  async function open(mix = null) {
    const project = state.project;
    if (!project) return;
    const count = project.filament_count;
    for (const id of ['mix-a', 'mix-b']) {
      $(id).replaceChildren(...Array.from({ length: count }, (_, at) => el('option', {
        value: String(at + 1), textContent: `${at + 1}  ${Filaments.presetName(project, at) || fmt(t('Filament %d'), at + 1)}`,
      })));
    }
    const now = { way: 'ratio', a: 1, b: 2, mix: 50, pattern: '12', from: 100, to: 0, method: 'auto', in_order: false, each_part: false, bias: 0, limit: 0, ...(mix || {}) };
    editing = mix ? mix.number : 0;
    $('mix-title').textContent = mix ? t('Edit Mix') : t('Add Mix');
    $('mix-ways').hidden = now.way === 'several';
    $('mix-limited').checked = now.limit > 0;
    $('mix-limit').value = String(now.limit || 6);
    $('mix-bias').value = String(now.bias);
    ticked = false;
    $('mix-bias-on').checked = false;
    $('mix-a').value = String(now.a);
    $('mix-b').value = String(now.b);
    $('mix-share').value = String(now.mix);
    $('mix-pattern').value = now.pattern;
    $('mix-from').value = String(now.from);
    $('mix-to').value = String(now.to);
    $('mix-each-part').checked = now.each_part;
    $('mix-method').value = now.method;
    $('mix-order').checked = now.in_order;
    pick(now.way);
    const dialog = $('mix-dialog');
    done = async () => {
      await edit(mix ? { op: 'mix_change', filament: mix.number, ...held() } : { op: 'mix_add', ...held() });
      dialog.close();
    };
    dialog.showModal();
    await preview();
  }

  function init() {
    $('mix-add').append(svg(PLUS));
    $('mix-swap').append(svg(SWAP));
    $('mix-bias-on').addEventListener('input', () => { ticked = true; });
    $('mix-bias-on').parentNode.title = t('Show and apply the per-row mixed filament Bias control.\n\nWhen enabled, the selected filament in a mixed pair is recessed slightly so the other component becomes more visible.\n\nBias is ignored for grouped wall patterns, same-layer pointillisme, and Local Z dithering.');
    $('mix-bias-row').title = t('Positive bias recesses the second filament in the pair; negative bias recesses the first filament.\n\nThe color chip shows which filament the current value affects.\n\nGrouped wall patterns and Local-Z dithering ignore it.');
    $('mix-add').addEventListener('click', () => attempt(() => open()));
    for (const button of ways()) {
      button.addEventListener('click', () => { pick(button.dataset.way); attempt(preview); });
    }
    for (const id of ['mix-a', 'mix-b', 'mix-share', 'mix-pattern', 'mix-from', 'mix-to', 'mix-method', 'mix-order', 'mix-limited', 'mix-limit', 'mix-bias', 'mix-bias-on']) {
      $(id).addEventListener('input', () => attempt(preview));
    }
    $('mix-swap').addEventListener('click', () => {
      [$('mix-a').value, $('mix-b').value] = [$('mix-b').value, $('mix-a').value];
      attempt(preview);
    });
    $('mix-cancel').addEventListener('click', () => $('mix-dialog').close());
    $('mix-form').addEventListener('submit', (event) => {
      event.preventDefault();
      if (!$('mix-ok').disabled && done) attempt(done);
    });
  }

  return { init, show };
})();
