import { expect, test, vi } from 'vitest';
import { mount, tick, unmount } from 'svelte';
import type { FileEntry } from '@boite/contracts';
import FilesSurface from './FilesSurface.svelte';

test('a double click leaves a folder open, and a press on the root shows the whole folder', async () => {
  const dir: FileEntry = { name: 'src', path: 'src', kind: 'dir', bytes: null, modifiedAt: 0 };
  const listFiles = vi.fn(async (_threadId: string, path?: string) => ({
    ok: true,
    value: path ? [{ name: 'a.ts', path: 'src/a.ts', kind: 'file', bytes: 0, modifiedAt: 0 }] : [dir],
  }));
  const cwd = '/home/user/Drafts/2026-12-11 Draft-a-rather-long-folder-name';
  const props = { store: { openThread: { id: 't', cwd, projectId: 'p-drafts', turns: [] }, projects: [{ id: 'p-drafts', kind: 'drafts' }], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const row = (path: string) => document.querySelector<HTMLButtonElement>(`[data-path="${path}"]`);
  const app = mount(FilesSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(row('src')).not.toBeNull());
    row('src')!.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
    row('src')!.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 2 }));
    await vi.waitFor(() => expect(row('src/a.ts')).not.toBeNull());
    expect(row('src')!.getAttribute('aria-expanded')).toBe('true');

    expect(document.querySelector('[data-testid=files-path]')).toBeNull();
    // A draft's own folder reads as Drafts, not the dated name the core gave it.
    expect(document.querySelector('[data-testid=files-root]')?.textContent?.trim()).toBe('Drafts');
    document.querySelector<HTMLButtonElement>('[data-testid=files-root]')!.click();
    await tick();
    expect(document.querySelector('[data-testid=files-path]')?.textContent).toBe(cwd);
    document.querySelector<HTMLButtonElement>('[data-testid=files-root]')!.click();
    await tick();
    expect(document.querySelector('[data-testid=files-path]')).toBeNull();
  } finally {
    await unmount(app);
  }
});

/** A tree of directories `files.list` answers one at a time, the way a remote machine would. */
function tree(layout: Record<string, string[]>) {
  const entry = (path: string): FileEntry => {
    const name = path.split('/').pop()!;
    return name.endsWith('/') || layout[path] ? { name, path, kind: 'dir', bytes: null, modifiedAt: 0 } : { name, path, kind: 'file', bytes: 12, modifiedAt: 0 };
  };
  return (path = '') => (layout[path] ?? []).map((name) => entry(path ? `${path}/${name}` : name));
}

const typeIn = async (field: HTMLInputElement, text: string) => {
  field.value = text;
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await tick();
};

test('the filter names its scope, and a miss offers a search of the whole project that opens the folders it found', async () => {
  const list = tree({ '': ['src', 'node_modules', 'README.md'], src: ['lib'], 'src/lib': ['deep-target.ts'], node_modules: ['deep-target.ts'] });
  const listFiles = vi.fn(async (_threadId: string, path?: string) => ({ ok: true, value: list(path) }));
  const props = { store: { openThread: { id: 't', cwd: '/search', turns: [] }, projects: [], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const app = mount(FilesSurface, { target: document.body, props });
  const row = (path: string) => document.querySelector(`[data-path="${path}"]`);
  try {
    await vi.waitFor(() => expect(row('src')).not.toBeNull());
    const filter = document.querySelector<HTMLInputElement>('[data-testid=files-filter]')!;
    expect(filter.placeholder).toBe('Filter files');
    await typeIn(filter, 'target');
    expect(document.querySelector('[data-testid=files-empty]')?.textContent).toBe('Nothing matches in the open folders');
    document.querySelector<HTMLButtonElement>('[data-testid=files-search]')!.click();
    await vi.waitFor(() => expect(row('src/lib/deep-target.ts')).not.toBeNull());
    // The folders on the way open; node_modules is never walked.
    expect(row('src')?.getAttribute('aria-expanded')).toBe('true');
    expect(row('src/lib')?.getAttribute('aria-expanded')).toBe('true');
    expect(listFiles.mock.calls.map(([, path]) => path ?? '')).not.toContain('node_modules');
    expect(document.querySelector('[data-testid=files-empty]')).toBeNull();
    // A word found nowhere says so once the walk is over.
    await typeIn(filter, 'nowhere');
    document.querySelector<HTMLButtonElement>('[data-testid=files-search]')!.click();
    await vi.waitFor(() => expect(document.querySelector('[data-testid=files-search-state]')?.textContent).toBe('Nothing in the project matches'));
  } finally {
    await unmount(app);
  }
});

test('a project search on a slow machine can be cancelled, and asks for nothing after', async () => {
  const list = tree({ '': ['a', 'b'], a: ['one'], b: ['two'], 'a/one': ['x.ts'], 'b/two': ['y.ts'] });
  const waiting: (() => void)[] = [];
  let slow = false;
  const listFiles = vi.fn((_threadId: string, path?: string) => slow
    ? new Promise((resolve) => waiting.push(() => resolve({ ok: true, value: list(path) })))
    : Promise.resolve({ ok: true, value: list(path) }));
  const props = { store: { openThread: { id: 't', cwd: '/remote', turns: [] }, projects: [], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const app = mount(FilesSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-path="a"]')).not.toBeNull());
    slow = true;
    await typeIn(document.querySelector<HTMLInputElement>('[data-testid=files-filter]')!, 'y.ts');
    document.querySelector<HTMLButtonElement>('[data-testid=files-search]')!.click();
    await vi.waitFor(() => expect(waiting.length).toBeGreaterThan(0));
    expect(document.querySelector('[data-testid=files-search-state]')?.textContent).toContain('Searching the project');
    const asked = listFiles.mock.calls.length;
    document.querySelector<HTMLButtonElement>('[data-testid=files-search-cancel]')!.click();
    await tick();
    for (const resolve of waiting.splice(0)) resolve();
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(listFiles.mock.calls.length).toBe(asked);
    expect(document.querySelector('[data-testid=files-search-state]')?.textContent).toBe('Search cancelled');
    expect(document.querySelector('[data-path="b/two/y.ts"]')).toBeNull();
    // The search can start again.
    expect(document.querySelector('[data-testid=files-search]')).not.toBeNull();
  } finally {
    await unmount(app);
  }
});

test('folders and files keep their columns: the chevron in its gutter, children one step in, sizes on the right', async () => {
  const list = tree({ '': ['src', 'README.md'], src: ['main.ts'] });
  const listFiles = vi.fn(async (_threadId: string, path?: string) => ({ ok: true, value: list(path) }));
  const props = { store: { openThread: { id: 't', cwd: '/columns', turns: [] }, projects: [], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files', path: 'src' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const app = mount(FilesSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-testid=files-row][data-path="src/main.ts"]')).not.toBeNull());
    const folder = document.querySelector<HTMLElement>('[data-testid=files-row][data-path="src"]')!;
    const file = document.querySelector<HTMLElement>('[data-testid=files-row][data-path="README.md"]')!;
    // Every row has the gutter, a file's empty, so names line up.
    expect(folder.querySelector('.chev svg')).not.toBeNull();
    expect(file.querySelector('.chev')).not.toBeNull();
    expect(file.querySelector('.chev svg')).toBeNull();
    expect(folder.dataset.kind).toBe('dir');
    expect(folder.querySelector('.name')!.classList.contains('dir')).toBe(true);
    expect(file.querySelector('.name')!.classList.contains('dir')).toBe(false);
    expect(document.querySelector<HTMLElement>('[data-testid=files-row][data-path="src/main.ts"]')!.style.getPropertyValue('--depth')).toBe('1');
    // A folder has no size; a file's is its own column.
    expect(folder.querySelector('[data-testid=files-size]')).toBeNull();
    expect(file.querySelector('[data-testid=files-size]')?.classList.contains('size')).toBe(true);
  } finally {
    await unmount(app);
  }
});

test('a failed directory makes a project search incomplete and retryable', async () => {
  const list = tree({ '': ['src'], src: ['target.ts'] });
  let offline = true;
  const listFiles = vi.fn(async (_id: string, path?: string) => path === 'src' && offline
    ? { ok: false, error: 'Offline' } : { ok: true, value: list(path) });
  const props = { store: { openThread: { id: 't', cwd: '/incomplete', turns: [] }, projects: [], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const app = mount(FilesSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-path="src"]')).not.toBeNull());
    await typeIn(document.querySelector<HTMLInputElement>('[data-testid=files-filter]')!, 'target');
    const start = () => document.querySelector<HTMLButtonElement>('[data-testid=files-search]')!.click();
    start();
    await vi.waitFor(() => expect(document.querySelector('[data-testid=files-search-state]')?.textContent).toContain('Incomplete search'));
    offline = false;
    start();
    await vi.waitFor(() => expect(document.querySelector('[data-path="src/target.ts"]')).not.toBeNull());
  } finally { await unmount(app); }
});

test.each(['Continue search', 'Cancel'])('%s at the folder limit does not revisit the first batch', async action => {
  const dirs = Array.from({ length: 400 }, (_, i) => String(i));
  const list = tree({ '': dirs, ...Object.fromEntries(dirs.map(dir => [dir, dir === '399' ? ['last.ts'] : []])) });
  const listFiles = vi.fn(async (_id: string, path?: string) => ({ ok: true, value: list(path) }));
  const props = { store: { openThread: { id: 't', cwd: '/many', turns: [] }, projects: [], clientGeneration: 0, listFiles },
    surface: { id: 'files', kind: 'files' }, panel: {} } as unknown as NonNullable<Parameters<typeof FilesSurface>[1]>;
  const app = mount(FilesSurface, { target: document.body, props });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-path="0"]')).not.toBeNull());
    await typeIn(document.querySelector<HTMLInputElement>('[data-testid=files-filter]')!, 'last.ts');
    document.querySelector<HTMLButtonElement>('[data-testid=files-search]')!.click();
    const more = () => document.querySelector<HTMLButtonElement>('[data-testid=files-search-more]');
    await vi.waitFor(() => expect(more()).not.toBeNull());
    expect(listFiles).toHaveBeenCalledTimes(400);
    if (action === 'Cancel') {
      const cancel = document.querySelector<HTMLButtonElement>('[data-testid=files-search-cancel]');
      expect(cancel).not.toBeNull();
      cancel!.click();
      await tick();
      expect(document.querySelector('[data-testid=files-search-state]')?.textContent).toBe('Search cancelled');
      expect(more()).toBeNull();
      expect(document.querySelector('[data-testid=files-search]')).not.toBeNull();
      expect(listFiles).toHaveBeenCalledTimes(400);
      return;
    }
    more()!.click();
    await vi.waitFor(() => expect(document.querySelector('[data-path="399/last.ts"]')).not.toBeNull());
    expect(listFiles).toHaveBeenCalledTimes(401);
  } finally { await unmount(app); }
});
