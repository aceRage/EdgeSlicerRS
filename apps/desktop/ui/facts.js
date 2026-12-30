'use strict';

// What is selected, in a few quiet words at the foot of the stage: name,
// size, volume and triangles (Plater.cpp `show_object_info`,
// src/api/facts.rs).

/* global $, el, EdgeGL */

(function () {
  const GL = EdgeGL;
  let node = null;
  let asked = '';
  let seen = null;

  GL.facts = {
    // As the selection and the model now are; asked again only when either
    // is another.
    async follow(edit) {
      const project = edit.host.project();
      const copies = project && edit.data() ? [...edit.stage.selection()] : [];
      const parts = copies.length ? [...edit.stage.parts()] : [];
      const of = copies.length ? JSON.stringify([project.id, copies, parts]) : '';
      if (of === asked && edit.data() === seen) return;
      asked = of;
      seen = edit.data();
      if (!node) {
        node = el('div', { className: 'object-facts overlay', hidden: true });
        node.setAttribute('role', 'status');
        $('stage-notices').append(node);
      }
      if (!of) { node.hidden = true; return; }
      const answer = await edit.host.call('object_facts', { project: project.id, copies, parts }).catch(() => null);
      if (asked !== of) return;
      node.hidden = !answer;
      if (answer) node.replaceChildren(...answer.lines.map((line) => el('span', { textContent: line })));
    },
  };
})();
