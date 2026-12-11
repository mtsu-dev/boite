import { expect, test, vi } from 'vitest';
import { mount, unmount } from 'svelte';
import FileSurface from './FileSurface.svelte';
import { strings } from '../lib/strings';

// The tree lists sockets and pipes: opening one says what it is, never that it is not there.
test.each([
  ['files.read path is not a file: run/agent.sock', strings.files.notRegular, 'run/agent.sock is not a regular file'],
  ['files.read path does not exist: run/agent.sock', strings.files.notFound, 'Boite looked for run/agent.sock in /work.']
])('a read refused with "%s" is named for what it is', async (error, title, detail) => {
  const props = {
    store: { openThread: { id: 't', cwd: '/work' }, owner: true, readFile: vi.fn(), writeFile: vi.fn() },
    surface: { id: 'file-1', kind: 'file', path: 'run/agent.sock' },
    panel: { read: async () => ({ ok: false, error }), draft: () => null, disk: () => null, outgoing: () => null, edited: () => {}, save: vi.fn() }
  } as unknown as NonNullable<Parameters<typeof FileSurface>[1]>;
  const app = mount(FileSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-testid=file-missing]')?.textContent).toContain(title));
    expect(document.querySelector('[data-testid=file-missing]')?.textContent).toContain(detail);
  } finally {
    await unmount(app);
    document.body.innerHTML = '';
  }
});
