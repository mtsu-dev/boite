import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import AgentExecutionRow from './AgentExecutionRow.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

test('a right-to-left title takes its own direction, so a cut keeps its start and the ellipsis lands at its end', () => {
  running = mount(AgentExecutionRow, { target: document.body, props: { title: 'مراجعة شاملة للتحليل اللغوي', subtitle: 'Echo' } });
  flushSync();
  const title = document.querySelector<HTMLElement>('.title > .ui-label')!;
  expect(title.textContent).toBe('مراجعة شاملة للتحليل اللغوي');
  expect(title.dir).toBe('auto');
});
