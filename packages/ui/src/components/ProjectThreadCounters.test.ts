import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Project } from '@boite/contracts';
import { Store } from '../lib/store.svelte';
import { recentPreferences } from '../lib/recent.svelte';
import ProjectThreadCounters from './ProjectThreadCounters.svelte';
import countersSource from './ProjectThreadCounters.svelte?raw';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(() => {
  if (mounted) unmount(mounted, { outro: false });
  mounted = undefined;
  document.body.innerHTML = '';
});

function head(props: { waiting: number; listed: number; collapsed?: boolean; failed?: number }) {
  const project = { id: 'p1', name: 'orbit', path: '/src/orbit' } as Project;
  const entry = { machine: { id: 'local', label: 'Local', store: new Store() }, project } as never;
  mounted = mount(ProjectThreadCounters, { target: document.body, props: { entry, working: 0, controls: 'c', ...props } });
  flushSync();
  const counter = document.querySelector<HTMLElement>('[data-testid=project-waiting-count]')!;
  return { counter, word: counter.querySelector<HTMLElement>('.word')! };
}

test('the head counts what its rows already say, and says Needs you in words once one of those rows is out of sight', () => {
  // Every row that needs the user is on screen and says it: the head keeps the dot and the count.
  let { counter, word } = head({ waiting: 2, listed: 2 });
  expect(word.classList.contains('spare')).toBe(true);
  expect(counter.querySelector('.number')?.textContent).toBe('2');
  expect(counter.getAttribute('aria-label')).toBe('orbit: 2 need you');
  unmount(mounted!, { outro: false }); mounted = undefined;
  // One of them is not drawn as a row: the head says the state itself.
  ({ counter, word } = head({ waiting: 2, listed: 1 }));
  expect(word.classList.contains('spare')).toBe(false);
  expect(word.textContent).toBe('Needs you');
  unmount(mounted!, { outro: false }); mounted = undefined;
  // A folded card shows no rows at all.
  ({ counter, word } = head({ waiting: 2, listed: 2, collapsed: true }));
  expect(word.classList.contains('spare')).toBe(false);
  expect(counter.getAttribute('aria-label')).toBe('orbit: 2 need you');
});

test('a head that counts only failures wears the failure\'s mark and colour; a mix keeps amber and names both counts', () => {
  let { counter, word } = head({ waiting: 1, failed: 1, listed: 0 });
  expect(counter.dataset['state']).toBe('error');
  expect(counter.classList.contains('failed')).toBe(true);
  expect(counter.querySelector('.fail')).not.toBeNull();
  expect(counter.querySelector('.dot')).toBeNull();
  expect(word.textContent).toBe('Failed');
  expect(counter.getAttribute('aria-label')).toBe('orbit: 1 failed');
  unmount(mounted!, { outro: false }); mounted = undefined;
  // The user's turn ranks first: one waiting beside one failure keeps the amber dot and its word.
  ({ counter, word } = head({ waiting: 2, failed: 1, listed: 0 }));
  expect(counter.dataset['state']).toBe('waiting');
  expect(counter.classList.contains('failed')).toBe(false);
  expect(counter.querySelector('.dot')).not.toBeNull();
  expect(word.textContent).toBe('Needs you');
  expect(counter.querySelector('.number')?.textContent).toBe('2');
  expect(counter.getAttribute('aria-label')).toBe('orbit: 1 need you, 1 failed');
});

test('offline, the last known working count drops the live accent for the header\'s grey', () => {
  // The component's own rules, its two colours as sentinels: jsdom does not resolve var() in a border shorthand.
  const style = document.createElement('style');
  style.textContent = countersSource.match(/<style>([\s\S]*)<\/style>/)![1]!
    .replaceAll('var(--color-accent)', 'rgb(1, 2, 3)').replaceAll('var(--color-muted-foreground)', 'rgb(4, 5, 6)');
  document.head.append(style);
  const project = { id: 'p1', name: 'orbit', path: '/src/orbit' } as Project;
  const entry = { machine: { id: 'local', label: 'Local', store: new Store() }, project } as never;
  const ring = (away: boolean) => {
    mounted = mount(ProjectThreadCounters, { target: document.body, props: { entry, working: 2, controls: 'c', collapsed: true, away } });
    flushSync();
    const computed = getComputedStyle(document.querySelector<HTMLElement>('[data-testid=project-working-toggle] .work-ring')!);
    const colours = { side: computed.borderRightColor, top: computed.borderTopColor };
    unmount(mounted, { outro: false }); mounted = undefined;
    return colours;
  };
  try {
    expect(ring(false)).toEqual({ side: 'rgb(1, 2, 3)', top: 'rgba(0, 0, 0, 0)' });
    expect(ring(true)).toEqual({ side: 'rgb(4, 5, 6)', top: 'rgba(0, 0, 0, 0)' });
  } finally { style.remove(); }
});

test('a phone\'s list writes Done and Archived beside their marks, where no pointer shows the tooltip', () => {
  const project = { id: 'p1', name: 'orbit', path: '/src/orbit', doneThreads: 1, archivedThreads: 2 } as Project;
  const entry = { machine: { id: 'local', label: 'Local', store: new Store() }, project } as never;
  for (const worded of [false, true]) {
    mounted = mount(ProjectThreadCounters, { target: document.body, props: { entry, working: 0, controls: 'c', worded } });
    flushSync();
    const done = document.querySelector<HTMLElement>('[data-testid=project-done-toggle]')!.textContent!.trim();
    const archived = document.querySelector<HTMLElement>('[data-testid=project-archived-toggle]')!.textContent!.trim();
    expect([done, archived]).toEqual(worded ? ['Done1', 'Archived1'] : ['1', '1']);
    unmount(mounted, { outro: false }); mounted = undefined;
  }
});

test('a count that opens its group under a long list brings the group into sight, and closing it scrolls nothing', async () => {
  const project = { id: 'p1', name: 'orbit', path: '/src/orbit', doneThreads: 1, archivedThreads: 2 } as Project;
  const entry = { machine: { id: 'local', label: 'Local', store: new Store() }, project } as never;
  mounted = mount(ProjectThreadCounters, { target: document.body, props: { entry, working: 0, controls: 'c' } });
  flushSync();
  for (const kind of ['done', 'archived']) {
    const group = document.createElement('div'), shown = vi.fn();
    group.id = `c-${kind}`; group.scrollIntoView = shown;
    document.body.append(group);
    const toggle = document.querySelector<HTMLButtonElement>(`[data-testid=project-${kind}-toggle]`)!;
    toggle.click();
    await vi.waitFor(() => expect(shown).toHaveBeenCalledWith(expect.objectContaining({ block: 'nearest' })));
    shown.mockClear(); group.hidden = true;
    toggle.click();
    await new Promise(resolve => setTimeout(resolve));
    expect(shown).not.toHaveBeenCalled();
  }
});

test('the working count keeps its place in the head when a thread starts to need the user', () => {
  const project = { id: 'p1', name: 'orbit', path: '/src/orbit' } as Project;
  const entry = { machine: { id: 'local', label: 'Local', store: new Store() }, project } as never;
  const previous = recentPreferences.groupWorking;
  recentPreferences.groupWorking = true;
  try {
    for (const place of ['head', 'archived'] as const) {
      mounted = mount(ProjectThreadCounters, { target: document.body, props: { entry, working: 1, waiting: 1, listed: 1, controls: 'c', place } });
      flushSync();
      const toggles = [...document.querySelectorAll<HTMLElement>('[data-testid=project-working-toggle]')];
      // The head draws Working beside Needs you; the card's own row (a narrow sidebar's) has an id of its own.
      expect(toggles.map(toggle => toggle.closest('.counters') !== null)).toEqual(place === 'head' ? [true] : []);
      expect(document.querySelectorAll('[data-testid=project-working-fold-toggle]').length).toBe(0);
      if (place === 'head') expect(document.querySelector('.counters')!.firstElementChild?.getAttribute('data-testid')).toBe('project-waiting-count');
      unmount(mounted, { outro: false }); mounted = undefined; document.body.innerHTML = '';
    }
  } finally { recentPreferences.groupWorking = previous; }
});
