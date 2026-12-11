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

// A PDF of the folder shows its pages from the bytes the core sent with it; a file only named .pdf stays a download.
test.each([
  ['%PDF-1.4\n%%EOF', true],
  ['<html>not a pdf</html>', false]
])('a .pdf holding %j is previewed: %s', async (text, previewed) => {
  const content = { kind: 'binary', path: 'docs/report.pdf', bytes: text.length, modifiedAt: 0, mime: 'application/pdf', url: '/file/abc', data: btoa(text) };
  const props = {
    store: { openThread: { id: 't', cwd: '/work' }, owner: true, readFile: vi.fn(), writeFile: vi.fn() },
    surface: { id: 'file-1', kind: 'file', path: 'docs/report.pdf' },
    panel: { read: async () => ({ ok: true, value: content }), draft: () => null, disk: () => null, outgoing: () => null, edited: () => {}, save: vi.fn() }
  } as unknown as NonNullable<Parameters<typeof FileSurface>[1]>;
  const app = mount(FileSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-testid=file-download]')).not.toBeNull());
    const frame = document.querySelector<HTMLIFrameElement>('[data-testid=file-pdf]');
    expect(frame !== null).toBe(previewed);
    if (frame) expect(frame.src).toMatch(/^blob:/);
    expect(document.querySelector('[data-testid=file-binary]') !== null).toBe(!previewed);
  } finally {
    await unmount(app);
    document.body.innerHTML = '';
  }
});
