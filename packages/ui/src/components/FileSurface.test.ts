import { expect, test, vi } from 'vitest';
import { mount, unmount } from 'svelte';
import FileSurface from './FileSurface.svelte';
import { strings } from '../lib/strings';

const head = vi.hoisted(() => ({ room: 0 }));
vi.mock('../lib/panel-tools.svelte', () => ({ panelTools: () => ({ back: null, slot: null, room: head.room }) }));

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

// A strip crowded by tabs left the head 260 to 400 px: "markdown" and "Enregistrer" kept their room and cut the name to "md".
test.each([[300, true], [0, false], [480, false]])('a head of %i px gives the file name the room of its type and Save\'s word: %s', async (room, brief) => {
  head.room = room;
  const content = { kind: 'text', path: 'docs/README.md', bytes: 7, modifiedAt: 0, text: '# Notes', language: 'markdown' };
  const props = {
    store: { openThread: { id: 't', cwd: '/work' }, owner: true, readFile: vi.fn(), writeFile: vi.fn() },
    surface: { id: 'file-1', kind: 'file', path: 'docs/README.md' },
    panel: { read: async () => ({ ok: true, value: content }), draft: () => null, disk: () => null, outgoing: () => null, edited: () => {}, save: vi.fn() }
  } as unknown as NonNullable<Parameters<typeof FileSurface>[1]>;
  const app = mount(FileSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-testid=file-save]')).not.toBeNull());
    const save = document.querySelector('[data-testid=file-save]')!;
    expect(save.querySelector('.ui-label')!.classList.contains('gone')).toBe(brief);
    expect(document.querySelector('[data-testid=file-language]')!.classList.contains('gone')).toBe(brief);
    expect(save.getAttribute('aria-label')).toBe(strings.common.save);
    expect(document.querySelector('[data-testid=file-path]')!.textContent).toContain('README.md');
  } finally {
    await unmount(app);
    document.body.innerHTML = '';
    head.room = 0;
  }
});

// A 48 px logo opened at 871%, blurred: a bitmap smaller than the panel stays at its size, a drawing still fills it.
test.each([['image/png', 100], ['image/svg+xml', 871]])('a 48 px %s in a 418 px panel opens at %i%%', async (mime, percent) => {
  const content = { kind: 'image', path: 'pixmaps/logo', bytes: 1000, modifiedAt: 0, mime, url: '/file/logo' };
  const props = {
    store: { openThread: { id: 't', cwd: '/work' }, owner: true, readFile: vi.fn(), writeFile: vi.fn() },
    surface: { id: 'file-1', kind: 'file', path: 'pixmaps/logo' },
    panel: { read: async () => ({ ok: true, value: content }), draft: () => null, disk: () => null, outgoing: () => null, edited: () => {}, save: vi.fn() }
  } as unknown as NonNullable<Parameters<typeof FileSurface>[1]>;
  const app = mount(FileSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-testid=file-image]')).not.toBeNull());
    const viewport = document.querySelector<HTMLElement>('[data-testid=file-viewport]')!;
    viewport.getBoundingClientRect = () => ({ width: 418, height: 600, top: 0, left: 0, right: 418, bottom: 600, x: 0, y: 0, toJSON: () => ({}) });
    const image = document.querySelector<HTMLImageElement>('[data-testid=file-image]')!;
    Object.defineProperty(image, 'naturalWidth', { value: 48 });
    Object.defineProperty(image, 'naturalHeight', { value: 48 });
    image.dispatchEvent(new Event('load'));
    await vi.waitFor(() => expect(document.querySelector('[data-testid=file-zoom]')?.textContent).toBe(`${percent}%`));
  } finally {
    await unmount(app);
    document.body.innerHTML = '';
  }
});
