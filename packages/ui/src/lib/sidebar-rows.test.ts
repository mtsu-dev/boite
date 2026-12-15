import { afterEach, expect, test } from 'vitest';
import { drawnProjects, drawnRows, stepAround } from './sidebar-rows.svelte';

afterEach(() => { document.body.replaceChildren(); });

test('the moves count the rows as drawn, cards and Recent alike, and go round', () => {
  document.body.innerHTML = `
    <aside data-region="sidebar">
      <section data-testid="project" data-machine-id="m" data-project-id="p1"><button data-testid="project-row"></button>
        <button data-testid="thread-row" data-machine-id="m" data-thread-id="t1"></button>
        <div data-testid="done-thread" data-machine-id="m" data-thread-id="t2"></div>
      </section>
      <section data-testid="project" data-machine-id="m" data-project-id="p2"><button data-testid="project-row"></button></section>
      <button data-testid="thread-row" data-machine-id="m" data-thread-id="t3" data-project-id="p3"></button>
    </aside>
    <button data-testid="thread-row" data-machine-id="m" data-thread-id="elsewhere"></button>`;
  expect(drawnRows().map(row => row.threadId)).toEqual(['t1', 't2', 't3']);
  const projects = drawnProjects();
  expect(projects.map(project => [project.projectId, project.rows.map(row => row.threadId)])).toEqual([['p1', ['t1']], ['p2', []], ['p3', ['t3']]]);
  // A folded card, or one with nothing on screen, is reached by its own row.
  expect(projects[1]!.header?.dataset.testid).toBe('project-row');
  expect(stepAround(3, 2, 1)).toBe(0);
  expect(stepAround(3, 0, -1)).toBe(2);
  expect(stepAround(3, -1, 1)).toBe(0);
  expect(stepAround(3, -1, -1)).toBe(2);
  expect(stepAround(0, -1, 1)).toBe(-1);
});

test('a folded section stays mounted inert: its projects and rows are out of the walk', () => {
  document.body.innerHTML = `
    <aside data-region="sidebar">
      <div inert><section data-testid="project" data-machine-id="m" data-project-id="gone"><button data-testid="project-row"></button>
        <button data-testid="thread-row" data-machine-id="m" data-thread-id="t0"></button></section></div>
      <section data-testid="project" data-machine-id="m" data-project-id="p1"><button data-testid="project-row"></button>
        <div inert><button data-testid="thread-row" data-machine-id="m" data-thread-id="t1"></button></div>
        <div hidden><button data-testid="thread-row" data-machine-id="m" data-thread-id="t2"></button></div>
      </section>
      <button data-testid="thread-row" data-machine-id="m" data-thread-id="t3" data-project-id="p3"></button>
    </aside>`;
  expect(drawnRows().map(row => row.threadId)).toEqual(['t3']);
  expect(drawnProjects().map(project => [project.projectId, project.rows.length])).toEqual([['p1', 0], ['p3', 1]]);
});
