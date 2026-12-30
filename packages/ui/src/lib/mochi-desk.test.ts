import { expect, test } from 'vitest';
import type { AgentWatch, ThreadState } from '@boite/contracts';
import { deskTells, deskThreads, DrawnDesks } from './mochi-desk';
import { ProjectHold } from './project-hold.svelte';
import type { Machine } from './workspace.svelte';

const states: Record<string, ThreadState | null> = { rests: null, works: 'working', failed: 'error', old: 'error' };

/** The card of one mochi that handles these threads, as the list draws it. */
function card(unread: Set<string>) {
  const gone = new Set<string>();
  const store = { rowOf: (id: string) => gone.has(id) ? undefined : ({ id, unread: unread.has(id) }), stateOf: (id: string) => states[id] };
  const machine = { id: 'm', store } as unknown as Machine;
  const hold = new ProjectHold(), desks = new DrawnDesks();
  let watched = Object.keys(states);
  const live = () => deskThreads(machine, watched.map(threadId => ({ threadId })) as unknown as AgentWatch[], [machine]);
  const drawn = (open = true) => desks.of('mochi', live(), open, [machine], hold).map(({ thread }) => thread.id);
  return { hold, live, drawn, gone, watch: (...ids: string[]) => { watched = ids; } };
}

test('a failure needs the user until they read it, and the click that reads it leaves its row in place while the mouse is over the list', () => {
  const unread = new Set(['failed']);
  const { hold, live, drawn } = card(unread);
  expect(drawn()).toEqual(['failed', 'works', 'rests', 'old']);
  expect(deskTells(live())).toEqual([{ kind: 'error', count: 1 }, { kind: 'working', count: 1 }]);
  hold.held = true;
  unread.clear();
  expect(deskTells(live())).toEqual([{ kind: 'working', count: 1 }]);
  expect(drawn()).toEqual(['failed', 'works', 'rests', 'old']);
  // Folded and unfolded by the user, or the mouse gone, they are in order again.
  expect(drawn(false)).toEqual(['works', 'rests', 'failed', 'old']);
});

test('a thread that is over keeps its place under the mouse, the last one too, and goes once the mouse has left', () => {
  const { hold, drawn, gone, watch } = card(new Set());
  expect(drawn()).toEqual(['works', 'rests', 'failed', 'old']);
  hold.held = true;
  watch('rests', 'old');
  expect(drawn()).toEqual(['works', 'rests', 'failed', 'old']);
  watch();
  expect(drawn()).toEqual(['works', 'rests', 'failed', 'old']);
  // A deleted one has nothing to draw.
  gone.add('rests');
  expect(drawn()).toEqual(['works', 'failed', 'old']);
  hold.held = false;
  expect(drawn()).toEqual([]);
});
