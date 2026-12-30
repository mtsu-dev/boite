import { afterEach, expect, test, vi } from 'vitest';
import { drawnProjects, drawnRows, rowToShow, stepAround } from './sidebar-rows.svelte';
import { collapseMs, collapseRow } from './row-collapse';
import { listAbsent } from './list-absent';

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

test('a thread comes into view at its first row on screen, else at the stack of the mochi that keeps it folded', () => {
  const list = (unfolded: boolean, mochis = '') => {
    document.body.innerHTML = `
      <div data-testid="sidebar-mochi-card" ${mochis}><button data-testid="sidebar-mochi-stack"></button>
        <div ${unfolded ? '' : 'inert'}><button id="under" data-testid="thread-row" data-machine-id="m" data-thread-id="both"></button>
          <button data-testid="thread-row" data-machine-id="m" data-thread-id="alone"></button></div></div>
      <button id="own" data-testid="thread-row" data-machine-id="m" data-thread-id="both"></button>
      <div inert><button id="folded" data-testid="thread-row" data-machine-id="m" data-thread-id="project"></button></div>`;
  };
  const shown = (id: string, machine?: string) => { const row = rowToShow(document.body, id as never, machine); return row?.id || row?.dataset.testid; };
  list(false);
  expect(['both', 'alone', 'project', 'gone'].map(id => shown(id, 'm'))).toEqual(['own', 'sidebar-mochi-stack', 'folded', undefined]);
  expect(shown('both', 'other')).toBeUndefined();
  list(true);
  expect(shown('both')).toBe('under');
  // The one that the user clicked further down is in view: the list does not go up to the mochi's.
  const at = (selector: string, top: number, height: number) => {
    vi.spyOn(document.querySelector(selector)!, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, top, 300, height));
  };
  document.body.innerHTML = `<div class="scroll">${document.body.innerHTML}</div>`;
  at('.scroll', 40, 600); at('#under', -200, 34); at('#own', 300, 34);
  expect(shown('both')).toBe('own');
  // The whole category folded away holds nothing to show.
  list(false, 'inert');
  expect(shown('both')).toBe('own');
});

afterEach(() => { delete document.documentElement.dataset['motion']; document.documentElement.style.removeProperty('--dur-3'); });

test('a row closes in place only when its thread left the list, in the app\'s --dur-3, and reduced motion is a cut', () => {
  document.documentElement.style.setProperty('--dur-3', '220ms');
  const row = document.createElement('div');
  // Folded away, moved, a page change: the thread is still listed, so the row goes at once.
  expect(collapseRow(row, () => false).duration).toBe(0);
  const closing = collapseRow(row, () => true);
  expect(closing.duration).toBe(220);
  expect(closing.css?.(0, 1)).toContain('height: 0px');
  expect(closing.css?.(0, 1)).toContain('opacity: 0');
  document.documentElement.dataset['motion'] = 'reduced';
  expect(collapseRow(row, () => true).duration).toBe(0);
  expect(collapseMs()).toBe(0);
});

const machine = (over: Partial<{ connection: string; projects: unknown[]; draftEntries: unknown[]; threadListIssue: string }> = {}) =>
  ({ connection: 'ready', projects: [], draftEntries: [], threadListIssue: null, ...over }) as never;

test('the desktop list column is absent only before the first project, once every machine answered', () => {
  expect(listAbsent([machine()], false)).toBe(true);
  // A phone keeps its drawer; a project, a draft or a machine still connecting keeps the column.
  expect(listAbsent([machine()], true)).toBe(false);
  expect(listAbsent([machine(), machine({ projects: [{}] })], false)).toBe(false);
  expect(listAbsent([machine({ draftEntries: [{}] })], false)).toBe(false);
  expect(listAbsent([machine({ connection: 'connecting' })], false)).toBe(false);
  expect(listAbsent([machine({ threadListIssue: 'failed' })], false)).toBe(false);
  expect(listAbsent([], false)).toBe(false);
});
