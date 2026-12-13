import type { PermissionRequest } from '@boite/contracts';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import MobileThreadRow, { NARROW } from './MobileThreadRow.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  store?.detach(); client?.close();
  document.body.innerHTML = '';
});

test('a phone row that needs you says it beside its dot, and an Activity row reads its command whole', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threads.find(row => !row.parentThreadId && row.projectId && row.id !== store.openThread?.id)!;
  thread.status = 'waiting';
  const command = 'bun run build\n&& bun run deploy --channel nightly';
  store.pendingPermissions = [{ id: 'perm', threadId: thread.id, toolName: 'Bash', input: { command }, description: null, createdAt: Date.now() } as unknown as PermissionRequest];
  const machine = { id: 'local', label: 'Local', store };
  const project = store.projects.find(row => row.id === thread.projectId);
  const props = { machine, thread, project, now: Date.now(), items: [], onopen: () => {}, onaction: () => {} };

  // A list row: the dot in the one slot with its word beside it, named once for a screen reader and the pointer.
  mounted = mount(MobileThreadRow, { target: document.body, props });
  flushSync();
  const mark = document.querySelector('[data-testid=thread-state]')!;
  expect([mark.getAttribute('data-state'), mark.getAttribute('aria-label'), mark.getAttribute('title')]).toEqual(['waiting', 'Needs you', 'Needs you']);
  expect(mark.querySelector('.word')?.textContent).toBe('Needs you');
  await unmount(mounted);

  // Activity: where it comes from, what it asks by what it does (the composer's title), then the command as it will
  // run, both lines of it.
  mounted = mount(MobileThreadRow, { target: document.body, props: { ...props, compact: true, reason: 'Wants to run:', at: Date.now(), verb: 'allow', kind: 'permission', where: { project: 'orbit', text: 'orbit' } } });
  flushSync();
  // Its kind first, over the title, as on the desktop.
  const kind = document.querySelector<HTMLElement>('[data-testid=activity-kind]')!;
  expect([kind.dataset['kind'], kind.textContent]).toEqual(['permission', 'Permission']);
  // Its glyph is the card's one mark: no state dot stacked under it beside the title.
  expect(document.querySelector('[data-testid=thread-state]')).toBeNull();
  const place = document.querySelector('[data-testid=mobile-row-where]')!;
  const ask = document.querySelector('[data-testid=mobile-row-reason]')!;
  expect(place.textContent?.trim()).toBe('orbit');
  expect(ask.textContent?.trim()).toBe('Build the project');
  expect(place.compareDocumentPosition(ask) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(document.querySelector('[data-testid=thread-operation]')!.textContent).toBe(command);
  expect(document.querySelector<HTMLElement>('[data-testid=thread-verb]')!.dataset['verb']).toBe('allow');
  // The desktop's pair: Deny outlined, then Allow solid, right-aligned under the content.
  const deny = document.querySelector<HTMLElement>('[data-testid=thread-verb-secondary]')!;
  expect([deny.dataset['verb'], deny.classList.contains('secondary'), deny.parentElement!.classList.contains('decision-actions')]).toEqual(['deny', true, true]);
  // Allow once approves the request in place, as Deny refuses it; nothing opens.
  const answer = vi.spyOn(store, 'answer').mockResolvedValue(true);
  let opened = false;
  await unmount(mounted);
  mounted = mount(MobileThreadRow, { target: document.body, props: { ...props, compact: true, reason: 'Wants to run:', at: Date.now(), verb: 'allow', kind: 'permission', onverb: () => { opened = true; } } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-verb]')!.click();
  await Promise.resolve(); flushSync();
  expect(answer).toHaveBeenCalledWith('perm', 'allow');
  expect(opened).toBe(false);
  // Always allow, between them as on the card, settles it in place too, with always.
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect([...document.querySelectorAll<HTMLButtonElement>('.decision-actions > button')].map(button => button.textContent?.trim())).toEqual(['Deny', 'Always allow', 'Allow once']);
  document.querySelector<HTMLButtonElement>('[data-testid=thread-verb-always]')!.click();
  await Promise.resolve(); flushSync();
  expect(answer).toHaveBeenCalledWith('perm', 'allow', true);
  expect(opened).toBe(false);
});

test('a phone list row says its state in a word after its mark, before its time: Needs you, Failed; work counts its own time', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threads.find(row => !row.parentThreadId && row.projectId && row.id !== store.openThread?.id)!;
  const project = store.projects.find(row => row.id === thread.projectId);
  const machine = { id: 'local', label: 'Local', store };
  for (const [status, state, word, mark, start] of [['waiting', 'waiting', 'Needs you', '.dot', false], ['running', 'working', 'Working', '.work-ring', true], ['running', 'working', 'Working', '.work-ring', false], ['error', 'error', 'Failed', '.fail', false]] as const) {
    thread.status = status;
    thread.runningSince = start ? Date.now() - 60_000 : null;
    thread.requestSince = null;
    thread.archived = false;
    mounted = mount(MobileThreadRow, { target: document.body, props: { machine, thread, project, now: Date.now(), items: [], onopen: () => {}, onaction: () => {} } });
    flushSync();
    const shown = document.querySelector<HTMLElement>('[data-testid=thread-state]')!;
    expect(shown.dataset['state']).toBe(state);
    // The phone has the room: the word always shows, never the desktop's narrow rule.
    expect(shown.classList.contains('fit')).toBe(false);
    const parts = [...shown.parentElement!.children];
    expect(shown.querySelector(mark)).not.toBeNull();
    if (start) {
      // Work: the clock since the turn began stands for the word, and the last message's age gives way to it.
      expect(shown.querySelector('.word')).toBeNull();
      expect(shown.querySelector('[data-testid=thread-elapsed]')?.textContent).toMatch(/^1m 0\ds$/);
      await unmount(mounted);
      mounted = undefined;
      continue;
    }
    const at = shown.parentElement!.querySelector('.at')!;
    expect(at).not.toBeNull();
    expect(shown.querySelector('[data-testid=thread-elapsed]')).toBeNull();
    expect(shown.querySelector('.word')?.textContent).toBe(word);
    // Mark, word, then the time, on the title's line.
    expect(parts.indexOf(at)).toBe(parts.indexOf(shown) + 1);
    expect(shown.firstElementChild!.compareDocumentPosition(shown.querySelector('.word')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await unmount(mounted);
    mounted = undefined;
  }
  // A turn that ended unread: "Done" in words, then the time.
  thread.status = 'idle'; thread.unread = true; thread.openQuestions = 0; thread.backgroundWork = null; thread.pullRequestWatches = [];
  mounted = mount(MobileThreadRow, { target: document.body, props: { machine, thread, project, now: Date.now(), items: [], onopen: () => {}, onaction: () => {} } });
  flushSync();
  const done = document.querySelector<HTMLElement>('[data-testid=thread-state]')!;
  expect([done.dataset['state'], done.textContent?.trim()]).toEqual(['done', 'Done']);
  expect(done.nextElementSibling?.matches('.at')).toBe(true);
});

test('an Activity row keeps the title on the row\'s width: the ask is whole under it, a sub-agent one line, the verb follows the content', () => {
  const css = readFileSync(resolve('src/components/MobileThreadRow.svelte'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  const headline = readFileSync(resolve('src/components/ThreadHeadline.svelte'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  // No room reserved beside the title for the verb: at 360 that squeezed a title into three lines next to an empty column.
  expect(css).not.toMatch(/\.reason \.thread :global\(\.headline\) \{[^}]*margin-right/);
  expect(css).not.toMatch(/\.verb \{[^}]*position: absolute/);
  // What is asked: whole up to four lines, then Show all (ClampText.svelte), never a cut line; a sub-agent's line
  // under it stays one line, cut with an ellipsis (the headline's lead is a column).
  expect(readFileSync(resolve('src/components/MobileThreadRow.svelte'), 'utf8')).toMatch(/<ClampText text=\{ask\} testid="mobile-row-reason" \/>/);
  expect(css).toMatch(/\.why \.text \{[^}]*white-space: nowrap[^}]*\}/);
  expect(css).toMatch(/\.why \.text \{[^}]*text-overflow: ellipsis/);
  expect(headline).toMatch(/\.lead \{[^}]*flex-direction: column/);
});

test('a mochi\'s own conversation is not named twice: its title says the mochi, a thread it started names it below', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const [own, started] = store.threads.filter(row => !row.parentThreadId && row.projectId);
  const { agentDirectory } = await import('../lib/agent-directory.svelte');
  own!.title = 'Nova'; own!.agentSessionId = 's-nova';
  agentDirectory(store).snapshot = {
    profiles: [{ id: 'a-nova', name: 'Nova', avatar: '', status: 'active' }], sessions: [{ id: 's-nova', agentId: 'a-nova', threadId: own!.id }],
    watches: [{ agentId: 'a-nova', threadId: started!.id, title: started!.title, projectId: started!.projectId, origin: 'started', since: 0, state: 'idle', stalledSince: null, pullRequest: null }],
  } as never;
  const machine = { id: 'local', label: 'Local', store };
  try {
    for (const [thread, named] of [[own!, false], [started!, true]] as const) {
      mounted = mount(MobileThreadRow, { target: document.body, props: { machine, thread, project: store.projects.find(row => row.id === thread.projectId), now: Date.now(), items: [], onopen: () => {}, onaction: () => {} } });
      flushSync();
      expect(document.querySelector('[data-testid=thread-bot]') !== null).toBe(named);
      await unmount(mounted);
      mounted = undefined;
    }
  } finally { agentDirectory(store).snapshot = null; }
});

test('at 330 px a list row gives the title its line: state and time share the line under it, and the branch unfolds from its mark', async () => {
  const original = window.matchMedia;
  window.matchMedia = (media: string) => media === NARROW
    ? Object.assign(new EventTarget(), { media, matches: true, onchange: null, addListener() {}, removeListener() {} }) as unknown as MediaQueryList
    : original(media);
  try {
    client = new FakeClient({ delayMs: 0 });
    store = new Store(); store.attach(client); await store.connect();
    const thread = store.threads.find(row => !row.parentThreadId && row.projectId && row.id !== store.openThread?.id)!;
    thread.status = 'waiting'; thread.requestSince = null; thread.runningSince = null; thread.archived = false;
    thread.branch = 'boite/narrow-rows';
    const project = store.projects.find(row => row.id === thread.projectId);
    const machine = { id: 'local', label: 'Local', store };
    mounted = mount(MobileThreadRow, { target: document.body, props: { machine, thread, project, now: Date.now(), items: [], onopen: () => {}, onaction: () => {} } });
    flushSync();
    // The title's line holds the title alone; the state, its word and the time lead the line under it, before the place.
    const button = document.querySelector<HTMLElement>(`[data-testid="mobile-thread-${thread.id}"]`)!;
    expect(button.querySelector('[data-testid=thread-state]')).toBeNull();
    expect(button.querySelector('.at')).toBeNull();
    const line = document.querySelector<HTMLElement>('[data-testid=mobile-row-state-line]')!;
    const state = line.querySelector<HTMLElement>('[data-testid=thread-state]')!;
    expect([state.dataset['state'], state.querySelector('.word')?.textContent]).toEqual(['waiting', 'Needs you']);
    expect(state.nextElementSibling?.matches('time.at')).toBe(true);
    const meta = line.parentElement!;
    expect(line.compareDocumentPosition(meta.querySelector('[data-testid=mobile-row-where]')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // The branch: a mark on that line, its name folded until a tap or the keyboard opens it on a line of its own.
    expect(document.querySelector('[data-testid=thread-branch]')).toBeNull();
    const toggle = document.querySelector<HTMLButtonElement>('[data-testid=mobile-row-branch-toggle]')!;
    expect(toggle.closest('button.thread')).toBeNull();
    expect([toggle.getAttribute('aria-expanded'), toggle.getAttribute('aria-label')]).toEqual(['false', 'Show branch boite/narrow-rows']);
    toggle.click();
    flushSync();
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    expect(document.querySelector('[data-testid=thread-branch]')!.textContent).toBe('boite/narrow-rows');
    expect(toggle.getAttribute('aria-label')).toBe('Hide branch boite/narrow-rows');
    // The row's button keeps a line of room for it, so the branch's line never covers the next row.
    expect(button.querySelectorAll('.meta-room').length).toBe(2);
    toggle.click();
    flushSync();
    expect(document.querySelector('[data-testid=thread-branch]')).toBeNull();
    await unmount(mounted);
    // Without a branch, no mark.
    thread.branch = null;
    mounted = mount(MobileThreadRow, { target: document.body, props: { machine, thread, project, now: Date.now(), items: [], onopen: () => {}, onaction: () => {} } });
    flushSync();
    expect(document.querySelector('[data-testid=mobile-row-branch-toggle]')).toBeNull();
    expect(document.querySelector('[data-testid=mobile-row-state-line] [data-testid=thread-state]')).not.toBeNull();
  } finally {
    window.matchMedia = original;
  }
});
