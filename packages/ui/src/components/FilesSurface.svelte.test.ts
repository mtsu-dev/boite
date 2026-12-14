import { expect, test, vi } from 'vitest';
import { mount, tick, unmount } from 'svelte';
import FilesSurface from './FilesSurface.svelte';

test('a turn that ends reads the tree on screen again, so files it wrote show without Refresh', async () => {
  const callbacks = new Map<number, IdleRequestCallback>();
  let sequence = 0;
  vi.stubGlobal('requestIdleCallback', (run: IdleRequestCallback) => {
    callbacks.set(++sequence, run);
    return sequence;
  });
  vi.stubGlobal('cancelIdleCallback', (id: number) => callbacks.delete(id));
  let names = ['old.txt'];
  const listFiles = vi.fn(async () => ({ ok: true, value: names.map(name => ({ name, path: name, kind: 'file', bytes: 0, modifiedAt: 0 })) }));
  const thread = $state({ id: 't', cwd: '/work', turns: [{ finishedAt: 1 }, { finishedAt: null }] });
  const props = { store: { openThread: thread, projects: [], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const row = (path: string) => document.querySelector(`[data-path="${path}"]`);
  const app = mount(FilesSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(row('old.txt')).not.toBeNull());
    names = ['old.txt', 'avatar.png'];
    thread.turns[1]!.finishedAt = 2;
    await tick();
    for (const [id, run] of callbacks) {
      callbacks.delete(id);
      run({ didTimeout: false, timeRemaining: () => 50 });
    }
    await vi.waitFor(() => expect(row('avatar.png')).not.toBeNull());
    expect(listFiles).toHaveBeenCalledTimes(2);
  } finally {
    await unmount(app);
    vi.unstubAllGlobals();
  }
});
