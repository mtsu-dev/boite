import { expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { GitDiff, GitStatus } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { FAKE_DRAFTS_PATH } from '../lib/fake-client/shared';
import type { BoundPanel, Surface } from '../lib/right-panel.svelte';
import { Store, type FileAnswer } from '../lib/store.svelte';
import { reactive } from '../test/reactive.svelte';
import { strings } from '../lib/strings';
import ChangesSurface from './ChangesSurface.svelte';

const PATH = 'src/components/RightPanel.svelte';

/** Holds every git read until the test lets it through, so the order of the requests can be seen. */
function gate(store: Store) {
  const held: { kind: 'status' | 'diff'; release: () => void }[] = [];
  /** The rename origin each diff request carried, in order. */
  const origins: (string | null | undefined)[] = [];
  /** Each diff request's thread and file, in order. */
  const diffs: { id: string; path: string }[] = [];
  /** Rewrites the next status answers, as a staged rename would. */
  let edit: (status: GitStatus) => GitStatus = (status) => status;
  const realStatus = store.gitStatus.bind(store);
  const realDiff = store.gitDiff.bind(store);
  store.gitStatus = (id) =>
    new Promise<FileAnswer<GitStatus>>((resolve) => held.push({
      kind: 'status', release: () => resolve(realStatus(id).then(answer => answer.ok ? { ...answer, value: edit(answer.value) } : answer)),
    }));
  store.gitDiff = (id, path, ref, oldPath) => {
    origins.push(oldPath);
    diffs.push({ id, path });
    return new Promise<FileAnswer<GitDiff>>((resolve) => held.push({ kind: 'diff', release: () => resolve(realDiff(id, path, ref, oldPath)) }));
  };
  return {
    origins,
    diffs,
    editStatus(next: (status: GitStatus) => GitStatus) { edit = next; },
    pending: () => held.map((one) => one.kind),
    async releaseAll() {
      for (const one of held.splice(0)) one.release();
      for (let round = 0; round < 10; round++) await new Promise((done) => setTimeout(done, 0));
      flushSync();
    }
  };
}

function detail(): string {
  return document.querySelector('.detail')?.textContent ?? '';
}

test('a replacement connection finishes the first diff for the file already on screen', async () => {
  const first = new FakeClient({ delayMs: 0 });
  const second = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(first);
  let component;
  let resolveOld!: (answer: FileAnswer<GitDiff>) => void;
  const old = new Promise<FileAnswer<GitDiff>>(resolve => { resolveOld = resolve; });
  try {
    await store.connect();
    await store.open('t-trace');
    const diff = vi.spyOn(store, 'gitDiff').mockReturnValueOnce(old);
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    await vi.waitFor(() => expect(document.querySelector('[data-file] [aria-busy=true]')).not.toBeNull());
    expect(diff).toHaveBeenCalledTimes(1);

    store.attach(second);
    flushSync();
    expect(diff).toHaveBeenCalledTimes(1);
    await store.connect();
    expect(store.connection).toBe('ready');
    expect(store.openThread?.id).toBe('t-trace');
    await vi.waitFor(() => {
      expect(diff).toHaveBeenCalledTimes(2);
      expect(document.querySelector('[data-testid=diff-view]')?.getAttribute('data-path')).toBe(PATH);
    });

    resolveOld({ ok: false, error: 'The old connection is gone' });
    await old;
    flushSync();
    expect(document.querySelector('[data-testid=diff-view]')?.getAttribute('data-path')).toBe(PATH);
    expect(document.querySelector('[data-testid=changes-diff-error]')).toBeNull();
  } finally {
    if (component) await unmount(component);
    store.detach(); first.close(); second.close(); document.body.innerHTML = '';
  }
});

test('a refresh reads the diff beside the status and keeps the old diff on screen until the new one lands', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const reads = gate(store);
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    flushSync();
    // Both reads leave together: the diff never waits for the status to answer.
    expect(reads.pending().sort()).toEqual(['diff', 'status']);
    await reads.releaseAll();
    expect(document.querySelector('[data-testid=diff-view]')?.getAttribute('data-path')).toBe(PATH);
    // Before the list, the core finds the origin itself; the list landing asks nothing more.
    expect(reads.origins).toEqual([undefined]);
    expect(reads.pending()).toEqual([]);

    document.querySelector<HTMLButtonElement>('[data-testid=changes-refresh]')!.click();
    flushSync();
    expect(reads.pending().sort()).toEqual(['diff', 'status']);
    // While both are out, the diff already read stays: no blank flash.
    expect(document.querySelector('[data-testid=diff-view]')).not.toBeNull();
    expect(detail()).not.toContain(strings.changes.loading);
    await reads.releaseAll();
    expect(document.querySelector('[data-testid=diff-view]')?.getAttribute('data-path')).toBe(PATH);
    // The refresh sends the origin the list gave, so the core walks no status of its own.
    expect(reads.origins).toEqual([undefined, null]);
    expect(reads.pending()).toEqual([]);

    // A rename staged meanwhile: the diff sent with the old list's origin is read once more with the new one.
    reads.editStatus((status) => ({ ...status, changes: status.changes.map((change) => (change.path === PATH ? { ...change, status: 'renamed', oldPath: 'src/components/OldPanel.svelte' } : change)) }));
    document.querySelector<HTMLButtonElement>('[data-testid=changes-refresh]')!.click();
    flushSync();
    await reads.releaseAll();
    expect(reads.origins).toEqual([undefined, null, null, 'src/components/OldPanel.svelte']);
    await reads.releaseAll();
    expect(reads.pending()).toEqual([]);
    expect(document.querySelector('[data-testid=diff-view]')?.getAttribute('data-path')).toBe(PATH);

    // Another thread starts from an empty list, not the previous thread's files.
    expect(document.querySelectorAll('[data-testid=changes-row]').length).toBeGreaterThan(0);
    await store.open('t-scheduler');
    flushSync();
    expect(document.querySelectorAll('[data-testid=changes-row]')).toHaveLength(0);
    expect(document.querySelector('[data-testid=changes-count]')?.textContent).toContain(strings.changes.loading);
    expect(document.querySelector('[data-testid=diff-view]')).toBeNull();
    await reads.releaseAll();
    expect(document.querySelectorAll('[data-testid=changes-row]').length).toBeGreaterThan(0);
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('the open file counts the lines its diff draws, not a figure from another read', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const reads = gate(store);
    // git's own figure for the file disagrees with the texts the diff is drawn from.
    reads.editStatus((status) => ({ ...status, changes: status.changes.map((change) => (change.path === PATH ? { ...change, additions: 99, deletions: 98 } : change)) }));
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    flushSync();
    await reads.releaseAll();
    const added = document.querySelectorAll('[data-testid=diff-row][data-kind=add]').length;
    const removed = document.querySelectorAll('[data-testid=diff-row][data-kind=remove]').length;
    expect(added + removed).toBeGreaterThan(0);
    const row = document.querySelector(`[data-testid=changes-row][data-path="${PATH}"]`)!;
    expect(row.querySelector('.count.added')?.textContent).toBe(added ? `+${added}` : '');
    expect(row.querySelector('.count.removed')?.textContent).toBe(removed ? `−${removed}` : '');
    expect(row.textContent).not.toContain('+99');
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('every changed file reads as one document, each diff read once it nears the screen', async () => {
  const native = globalThis.IntersectionObserver;
  const observed: Element[] = [];
  let fire: IntersectionObserverCallback | null = null;
  globalThis.IntersectionObserver = class {
    constructor(callback: IntersectionObserverCallback) { fire = callback; }
    observe(node: Element) { observed.push(node); }
    unobserve() {}
    disconnect() {}
  } as unknown as typeof IntersectionObserver;
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const reads = gate(store);
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    flushSync();
    await reads.releaseAll();
    const headers = [...document.querySelectorAll<HTMLElement>('[data-testid=changes-row]')];
    expect(headers.length).toBeGreaterThan(1);
    // Before any file nears the screen, only the one asked for is read.
    expect([...document.querySelectorAll('[data-testid=diff-view]')].map((view) => view.getAttribute('data-path'))).toEqual([PATH]);
    fire!(observed.map((target) => ({ target, isIntersecting: true }) as IntersectionObserverEntry), {} as IntersectionObserver);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    flushSync();
    await reads.releaseAll();
    // Each file under its own header, in the list's order, in one scroll.
    const drawn = [...document.querySelectorAll('[data-file]')].filter((file) => file.querySelector('[data-testid=diff-view]')).map((file) => file.getAttribute('data-file'));
    expect(drawn.length).toBeGreaterThan(1);
    // Every file is read: a diff under its header, or the binary note for one that has no text.
    const binary = [...document.querySelectorAll('[data-file]')].filter((file) => file.querySelector('[data-testid=changes-binary]')).map((file) => file.getAttribute('data-file'));
    expect(drawn.length + binary.length).toBe(headers.length);
    expect(drawn).toEqual(headers.map((header) => header.dataset['path']).filter((path) => !binary.includes(path!)));
    // A header folds its file away.
    headers[0]!.click();
    flushSync();
    expect(headers[0]!.getAttribute('aria-expanded')).toBe('false');
    expect(headers[0]!.closest('[data-file]')!.querySelector('[data-testid=diff-view]')).toBeNull();

    // Another thread reads only the file asked for: the files seen near the screen in the last one are not wanted here.
    const before = reads.diffs.length;
    await store.open('t-scheduler');
    flushSync();
    await reads.releaseAll();
    expect(reads.diffs.slice(before)).toEqual([{ id: 't-scheduler', path: PATH }]);
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
    globalThis.IntersectionObserver = native;
  }
});

test('outside Git with nothing changed yet, the panel says so in one line, with no list notice and no diff options', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    const drafts = await client.call('projects.add', { path: FAKE_DRAFTS_PATH });
    const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
    const thread = await client.call('threads.create', { projectId: drafts.id, providerId: 'echo', accountId: account.id });
    await store.open(thread.id);
    const surface: Surface = { id: 'changes', kind: 'changes' };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    await vi.waitFor(() => expect(document.querySelector('[data-testid=changes-empty]')?.textContent).toContain(strings.changes.agentClean));
    expect(document.querySelector('[data-testid=changes-own]')).toBeNull();
    expect(document.querySelector('[data-testid=diff-options]')).toBeNull();
    expect(document.querySelector('[data-testid=changes-count]')?.textContent).toBe(strings.changes.noFile);
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

/** A thread in the drafts folder, outside any repository, whose agent edited one file. */
async function draftWithEdit(client: FakeClient, store: Store): Promise<string> {
  const drafts = await client.call('projects.add', { path: FAKE_DRAFTS_PATH });
  const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: drafts.id, providerId: 'echo', accountId: account.id });
  await client.call('turns.start', { threadId: thread.id, prompt: '[diff]' });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId: thread.id })).turns.some((turn) => turn.status === 'done')).toBe(true), { timeout: 10_000 });
  await store.open(thread.id);
  return thread.id;
}

test('outside Git, the panel lists the files the conversation changed, each with its diff', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    const threadId = await draftWithEdit(client, store);
    expect(await store.gitStatus(threadId)).toMatchObject({ ok: true, value: { branch: null, own: true } });
    const surface: Surface = { id: 'changes', kind: 'changes' };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    await vi.waitFor(() => expect(document.querySelector('[data-testid=changes-own]')?.textContent).toBe(strings.changes.agentChanges));
    const row = document.querySelector('[data-testid=changes-row]');
    expect(row?.getAttribute('data-path')).toBe('src/app.ts');
    expect(row?.getAttribute('data-status')).toBe('modified');
    expect(document.querySelector('[data-testid=changes-error]')).toBeNull();
    // Without an observer only the file asked for is read: ask for it as the menu does.
    surface.path = 'src/app.ts';
    await unmount(component);
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    await vi.waitFor(() => expect(document.querySelector('[data-testid=diff-view]')?.getAttribute('data-path')).toBe('src/app.ts'));
    expect(document.querySelectorAll('[data-testid=diff-row][data-kind=add]').length).toBe(2);
    expect(document.querySelectorAll('[data-testid=diff-row][data-kind=remove]').length).toBe(1);
    expect(document.querySelector('[data-testid=changes-diff-error]')).toBeNull();
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('outside Git, a core without the conversation\'s list still says the folder has no repository', async () => {
  const client = new FakeClient({ delayMs: 0, missing: ['files.changes'] });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await draftWithEdit(client, store);
    const surface: Surface = { id: 'changes', kind: 'changes' };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    await vi.waitFor(() => expect(document.querySelector('[data-testid=changes-error]')?.textContent).toBe(strings.changes.outsideRepository));
    expect(document.querySelector('[data-testid=changes-own]')).toBeNull();
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('past thirty changed files each diff starts folded, the file asked for open, and a folded file is read once opened', async () => {
  const native = globalThis.IntersectionObserver;
  const observed: Element[] = [];
  let fire: IntersectionObserverCallback | null = null;
  globalThis.IntersectionObserver = class {
    constructor(callback: IntersectionObserverCallback) { fire = callback; }
    observe(node: Element) { observed.push(node); }
    unobserve() {}
    disconnect() {}
  } as unknown as typeof IntersectionObserver;
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const reads = gate(store);
    const many = Array.from({ length: 31 }, (_, index) => ({ path: `src/many/file-${index}.ts`, status: 'modified' as const, oldPath: null, staged: false, additions: 1, deletions: 0 }));
    reads.editStatus((status) => ({ ...status, changes: [...status.changes, ...many] }));
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    flushSync();
    await reads.releaseAll();
    const header = (path: string) => document.querySelector<HTMLElement>(`[data-testid=changes-row][data-path="${path}"]`)!;
    expect(header(PATH).getAttribute('aria-expanded')).toBe('true');
    expect(header('src/many/file-3.ts').getAttribute('aria-expanded')).toBe('false');
    // Every header near the screen: only the open file's diff is drawn, and the folded ones are not read.
    fire!(observed.map((target) => ({ target, isIntersecting: true }) as IntersectionObserverEntry), {} as IntersectionObserver);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    flushSync();
    await reads.releaseAll();
    expect([...document.querySelectorAll('[data-testid=diff-view]')].map((view) => view.getAttribute('data-path'))).toEqual([PATH]);
    expect(reads.diffs.map((one) => one.path)).not.toContain('src/many/file-3.ts');
    header('src/many/file-3.ts').click();
    flushSync();
    await reads.releaseAll();
    expect(header('src/many/file-3.ts').getAttribute('aria-expanded')).toBe('true');
    expect(reads.diffs.map((one) => one.path)).toContain('src/many/file-3.ts');
    header('src/many/file-3.ts').click();
    flushSync();
    expect(header('src/many/file-3.ts').getAttribute('aria-expanded')).toBe('false');
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
    globalThis.IntersectionObserver = native;
  }
});

test('a file more than the diffs drawn open takes no row, and no focus, from the list', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const reads = gate(store);
    const upTo = (total: number) => reads.editStatus((status) => ({ ...status, changes: [...status.changes, ...Array.from({ length: total - status.changes.length }, (_, index) => ({ path: `src/many/file-${index}.ts`, status: 'modified' as const, oldPath: null, staged: false, additions: 1, deletions: 0 }))] }));
    upTo(30);
    const panel = { update() {} } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface: { id: 'changes', kind: 'changes', path: PATH }, panel } });
    flushSync();
    await reads.releaseAll();
    const rows = () => [...document.querySelectorAll<HTMLElement>('[data-testid=changes-row]')];
    const row = rows().find((one) => one.dataset.path === PATH)!;
    expect(rows()).toHaveLength(30);
    row.focus();
    upTo(31);
    document.querySelector<HTMLButtonElement>('[data-testid=changes-refresh]')!.click();
    flushSync();
    await reads.releaseAll();
    expect(rows().find((one) => one.dataset.path === 'src/many/file-3.ts')?.getAttribute('aria-expanded')).toBe('false');
    expect(row.isConnected).toBe(true);
    expect(document.activeElement).toBe(row);
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('of two answers for one file, the newer read stays on screen though the older lands last', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const answers: ((text: string) => void)[] = [];
    store.gitDiff = (_id, path) => new Promise(resolve => answers.push(text => resolve({ ok: true, value: { path, oldText: '', newText: text, binary: false } as GitDiff })));
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel: { update() {} } as unknown as BoundPanel } });
    const settle = async () => { for (let round = 0; round < 10; round++) await new Promise(done => setTimeout(done, 0)); flushSync(); };
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=changes-refresh]')!.click();
    await settle();
    expect(answers).toHaveLength(2);
    answers[1]!('newer text');
    await settle();
    answers[0]!('older text');
    await settle();
    expect(document.querySelector('[data-testid=diff-view]')?.textContent).toContain('newer text');
    expect(document.querySelector('[data-testid=diff-view]')?.textContent).not.toContain('older text');
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('three thousand changed files draw the rows in view, in the list and in its menu, and each stays in reach', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    const reads = gate(store);
    const many = Array.from({ length: 3000 }, (_, index) => ({ path: `src/many/file-${index}.ts`, status: 'modified' as const, oldPath: null, staged: false, additions: 1, deletions: 0 }));
    reads.editStatus((status) => ({ ...status, changes: many }));
    const surface = reactive<Surface>({ id: 'changes', kind: 'changes' });
    const panel = { update(_id: string, patch: Partial<Surface>) { Object.assign(surface, patch); } } as unknown as BoundPanel;
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel } });
    flushSync();
    await reads.releaseAll();
    const rows = () => [...document.querySelectorAll<HTMLElement>('[data-testid=changes-row]')].map((row) => row.dataset['path']);
    const items = () => [...document.querySelectorAll<HTMLElement>('[data-testid=changes-outline-file]')].map((row) => row.dataset['value']);
    expect(rows()[0]).toBe('src/many/file-0.ts');
    expect(rows().length).toBeLessThan(60);

    const trigger = document.querySelector<HTMLButtonElement>('[data-testid=changes-pager]')!;
    const press = async (key: string) => {
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
      for (let round = 0; round < 4; round++) { flushSync(); await tick(); }
      return (document.activeElement as HTMLElement).dataset['value'];
    };
    trigger.focus();
    expect(await press('ArrowDown')).toBe('src/many/file-0.ts');
    expect(items().length).toBeLessThan(60);
    // The keys walk every file, the ones not drawn included, and go round at both ends.
    expect(await press('ArrowDown')).toBe('src/many/file-1.ts');
    expect(await press('End')).toBe('src/many/file-2999.ts');
    expect(await press('ArrowDown')).toBe('src/many/file-0.ts');
    expect(await press('ArrowUp')).toBe('src/many/file-2999.ts');
    expect(items().length).toBeLessThan(60);
    // A pick far down the list draws that file and opens it.
    await press('Enter');
    await reads.releaseAll();
    expect(rows()).toContain('src/many/file-2999.ts');
    expect(document.querySelector('[data-path="src/many/file-2999.ts"]')?.getAttribute('aria-expanded')).toBe('true');
    expect(rows().length).toBeLessThan(60);
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('a count wider than its chip makes the head drop words until every digit shows', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  const head = () => document.querySelector<HTMLElement>('.surface-head');
  // jsdom lays nothing out: the chip fits once the head dropped two of its words.
  const content = vi.spyOn(Element.prototype, 'scrollWidth', 'get').mockImplementation(() => (Number(head()?.dataset['squeeze'] ?? 0) < 2 ? 200 : 160));
  const box = vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(160);
  try {
    await store.connect();
    await store.open('t-trace');
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel: { update() {} } as unknown as BoundPanel } });
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=changes-count]')).not.toBeNull(); });
    await vi.waitFor(() => { flushSync(); expect(head()?.dataset['squeeze']).toBe('2'); });
  } finally {
    if (component) await unmount(component);
    content.mockRestore(); box.mockRestore();
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});

test('a file that only took the right to run says so, in place of two texts that are the same', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  let component;
  try {
    await store.connect();
    await store.open('t-trace');
    let answer: Partial<GitDiff> = { oldText: 'echo one', newText: 'echo one', binary: false, executable: true };
    store.gitDiff = async (_id, path) => ({ ok: true, value: { path, ...answer } as GitDiff });
    const surface: Surface = { id: 'changes', kind: 'changes', path: PATH };
    component = mount(ChangesSurface, { target: document.body, props: { store, surface, panel: { update() {} } as unknown as BoundPanel } });
    const notice = () => document.querySelector('[data-testid=changes-executable]')?.textContent;
    await vi.waitFor(() => expect(notice()).toBe(strings.changes.executable));
    expect(document.querySelector('[data-testid=diff-view]')).toBeNull();
    answer = { oldText: 'echo one', newText: 'echo two', binary: false, executable: false };
    document.querySelector<HTMLButtonElement>('[data-testid=changes-refresh]')!.click();
    await vi.waitFor(() => expect(notice()).toBe(strings.changes.notExecutable));
    expect(document.querySelector('[data-testid=diff-view]')).not.toBeNull();
  } finally {
    if (component) await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = '';
  }
});
