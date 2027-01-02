import { afterEach, expect, test, vi } from 'vitest';
import { Store } from './store.svelte';
import { FakeClient } from './fake-client';
import { archivedThreads, archiveThread, reopenLastArchived } from './archive';
import { UNDO_MS, undo } from './undo.svelte';
import { confirm } from './confirm.svelte';
import { deleteThread } from './thread-removal';
import { RpcFailure } from './client';
import { RpcErrorCode, type Settings, type ThreadSummary } from '@boite/contracts';
import { strings } from './strings';
import { closed } from './archive-history';
import { fakeCore } from './fake-client/coordination';

const stores: Store[] = [];
afterEach(() => {
  vi.restoreAllMocks();
  undo.dismiss();
  closed.length = 0;
  for (const store of stores.splice(0)) { store.client?.close(); store.detach(); }
});
async function ready() {
  const store = new Store();
  stores.push(store);
  store.attach(new FakeClient({ delayMs: 0 }));
  await store.connect();
  return store;
}
/** A machine whose core is older than the one storage choice, and still follows a mode. */
async function older(settings: Partial<Settings>) {
  const store = await ready();
  store.settings = { ...store.settings!, conversationStorage: undefined, ...settings };
  return store;
}

test.each(['archive', 'removeThread'] as const)('%s leaves the open conversation on its project draft', async (action) => {
  const store = await ready();
  await store.open('t-trace');
  const projectId = store.openThread!.projectId;
  await store[action]('t-trace');
  expect(store.openThread).toBeNull();
  expect(store.draft?.projectId).toBe(projectId);
  expect(store.threads.some(thread => thread.id === 't-descriptors')).toBe(true);
  await store.reload();
  expect(store.openThread).toBeNull();
  expect(store.draft?.projectId).toBe(projectId);
});

test.each(['archive', 'removeThread'] as const)('%s in the background preserves the conversation being read', async (action) => {
  const store = await ready();
  await store.open('t-descriptors');
  await store[action]('t-trace');
  expect(store.openThread?.id).toBe('t-descriptors');
  expect(store.draft).toBeNull();
});

test.each([['archive', false], ['removeThread', false], ['removeThread', true]] as const)('%s yields to newer uncached navigation (target rejected: %s)', async (action, rejected) => {
  const store = await ready();
  await store.open('t-trace');
  store.threads = store.threads.filter(thread => thread.id !== 't-descriptors');
  const call = store.client!.call.bind(store.client);
  let releaseMutation!: () => void, releaseOpen!: () => void;
  const mutationGate = new Promise<void>(resolve => { releaseMutation = resolve; });
  const openGate = new Promise<void>(resolve => { releaseOpen = resolve; });
  vi.spyOn(store.client!, 'call').mockImplementation(async (method, params) => {
    if (method === (action === 'archive' ? 'threads.archive' : 'threads.remove')) await mutationGate;
    const value = await call(method, params);
    if (method === 'threads.get' && (params as { threadId: string }).threadId === 't-descriptors') {
      await openGate;
      if (rejected) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: 'Replacement unavailable' });
    }
    return value;
  });
  const mutation = store[action]('t-trace');
  const opening = store.open('t-descriptors');
  try {
    expect(store.openThread?.id).toBe('t-trace');
    releaseMutation(); await mutation;
    releaseOpen(); await opening;
    if (rejected) {
      expect(store.openThread).toBeNull();
      expect(store.draft?.projectId).toBe('p-boite');
      expect(store.error).toBe('Replacement unavailable');
    } else {
      expect(store.openThread?.id).toBe('t-descriptors');
      expect(store.draft).toBeNull();
    }
  } finally { releaseMutation(); releaseOpen(); await Promise.all([mutation, opening]); }
});

test('removing an unlisted link target during opening uncovers the previous conversation', async () => {
  const store = await ready();
  await store.open('t-trace');
  store.threads = store.threads.filter(thread => thread.id !== 't-descriptors');
  const call = store.client!.call.bind(store.client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(store.client!, 'call').mockImplementation(async (method, params) => {
    const value = await call(method, params);
    if (method === 'threads.get') await gate;
    return value;
  });
  const opening = store.open('t-descriptors');
  try {
    expect(store.showThreadLoading).toBe(true);
    expect(await store.removeThread('t-descriptors')).toBe(true);
    expect(store.loadingThreadId).toBeNull();
  } finally { release(); await opening; }
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.showThreadLoading).toBe(false);
});

test('reopening with nothing archived says so', async () => {
  const store = await ready();
  const client = store.client!, call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    const answer = await call(method, params as never);
    return method === 'threads.archived' ? (answer as { archived?: boolean }[]).filter(thread => !thread.archived) as never : answer;
  });
  expect(await reopenLastArchived(store)).toBe(false);
  expect(store.error).toBe('No archived conversation to reopen.');
  expect(store.errorSeverity).toBe('minor');
});

test('the archive of an older core is found in its whole list', async () => {
  const store = await ready();
  const asked = vi.spyOn(store.client!, 'call');
  const alone = await archivedThreads(store);
  store.core!.features!.archivedThreads = false;
  expect(await archivedThreads(store)).toEqual(alone);
  expect(alone.length).toBeGreaterThan(0);
  expect(asked.mock.calls).toEqual([['threads.archived', {}], ['threads.list', { includeArchived: true }]]);
});

test('deleting a just-archived thread removes its undo offer and reopening skips it', async () => {
  const store = await ready();
  expect(await archiveThread(store, 't-trace')).toBe(true);
  const client = store.client!, call = client.call.bind(client);
  const failure = vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'threads.archive'
    ? Promise.reject(new Error('Restore temporarily unavailable')) : call(method, params as never));
  expect(await reopenLastArchived(store)).toBe(false);
  expect(store.error).toBe('Restore temporarily unavailable');
  expect(closed.at(-1)?.threadId).toBe('t-trace');
  failure.mockRestore(); store.error = null;
  expect(await reopenLastArchived(store)).toBe(true);
  expect(store.openThread?.id).toBe('t-trace');
  expect(await archiveThread(store, 't-trace')).toBe(true);
  expect(undo.current).not.toBeNull();
  expect(await store.removeThread('t-trace')).toBe(true);
  expect(undo.current).toBeNull();
  const unavailable = vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'threads.archived'
    ? Promise.reject(new Error('Archive list temporarily unavailable')) : call(method, params as never));
  expect(await reopenLastArchived(store)).toBe(false);
  expect(store.error).toBe('Archive list temporarily unavailable');
  unavailable.mockRestore(); store.error = null;
  expect(await reopenLastArchived(store)).toBe(true);
  expect(store.openThread?.id).toBe('t-parser');
  expect(store.error).toBeNull();
});

test('the active machine failing to list stays silent when another machine reopens a thread', async () => {
  const active = await ready();
  const other = await ready();
  expect(await archiveThread(other, 't-trace')).toBe(true);
  const call = active.client!.call.bind(active.client!);
  vi.spyOn(active.client!, 'call').mockImplementation((method, params) => method === 'threads.archived'
    ? Promise.reject(new Error('Archive list temporarily unavailable')) : call(method, params as never));
  expect(await reopenLastArchived(active)).toBe(true);
  expect(other.threads.some(t => t.id === 't-trace')).toBe(true);
  expect(active.error).toBeNull();
});

test('deletion keeps the unsent text for a restore, clears it once permanent, and leaves colliding IDs on another machine intact', async () => {
  const first = await ready();
  const second = await ready();
  first.editComposerText('t-trace', 'First machine');
  second.editComposerText('t-trace', 'Second machine');
  await second.open('t-trace');
  expect(await first.removeThread('t-trace')).toBe(true);
  expect(first.threads.some(t => t.id === 't-trace')).toBe(false);
  expect(first.composerStates['t-trace']?.text).toBe('First machine');
  expect(second.threads.some(t => t.id === 't-trace')).toBe(true);
  expect(second.openThread?.id).toBe('t-trace');
  expect(second.composerStates['t-trace']?.text).toBe('Second machine');
  const history = await second.client!.call('threads.get', { threadId: 't-trace' });
  await first.restoreDeletedThread('t-trace');
  expect(first.threads.some(t => t.id === 't-trace')).toBe(true);
  expect((await first.client!.call('threads.get', { threadId: 't-trace' })).messages).toEqual(history.messages);
  expect(second.openThread?.id).toBe('t-trace');
  // Erased for good, as the core says once its time is over: nothing can bring the text back.
  fakeCore(first.core!.coreId!)!.emit('thread.removed', { threadId: 't-trace' });
  expect(first.composerStates['t-trace']).toBeUndefined();
  expect(second.composerStates['t-trace']?.text).toBe('Second machine');
});

test('an archived conversation deleted while an incognito one is open keeps its unsent text for a restore', async () => {
  const store = await ready();
  store.editComposerText('t-trace', 'Kept for the restore');
  await store.archive('t-trace');
  await store.open('t-descriptors');
  store.openThread = { ...store.openThread!, incognito: true };
  expect(await store.removeThread('t-trace')).toBe(true);
  expect(store.composerStates['t-trace']?.text).toBe('Kept for the restore');
});

test('deletion toast expires while Settings restoration, reconnect undo and session invalidation still work', async () => {
  const store = await ready();
  vi.spyOn(confirm, 'choose').mockResolvedValue('confirm');
  vi.useFakeTimers();
  try {
    expect(await deleteThread(store, store.threads.find(t => t.id === 't-trace')!)).toBe(true);
    await vi.advanceTimersByTimeAsync(UNDO_MS - 1);
    expect(undo.current).not.toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(undo.current).toBeNull();
    const client = store.client as FakeClient;
    expect(await client.call('threads.deleted', {})).toHaveLength(1);
    expect(await store.restoreDeletedThread('t-trace')).toMatchObject({ id: 't-trace', archived: false });
    expect((await client.call('threads.get', { threadId: 't-trace' })).archived).toBe(false);
    await deleteThread(store, store.threads.find(t => t.id === 't-trace')!);
    client.drop(); client.restore();
    await store.reload();
    await undo.take();
    expect((await client.call('threads.deleted', {}))).toEqual([]);
    expect((await client.call('threads.get', { threadId: 't-trace' })).archived).toBe(false);
    await deleteThread(store, store.threads.find(t => t.id === 't-trace')!);
    expect(undo.current).not.toBeNull();
    client.core!.startedAt++;
    client.drop(); client.restore();
    await store.reload();
    expect(undo.current).toBeNull();
  } finally { vi.useRealTimers(); vi.restoreAllMocks(); }
});

test('an older core keeps the conversation and explains which machine needs an update', async () => {
  const store = await ready();
  const call = store.client!.call.bind(store.client);
  vi.spyOn(store.client!, 'call').mockImplementation((method, params) => method === 'threads.remove'
    ? Promise.reject(new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method threads.remove' }))
    : call(method, params));
  expect(await store.removeThread('t-trace')).toBe(false);
  expect(store.threads.some(t => t.id === 't-trace')).toBe(true);
  expect(store.error).toBe(strings.sidebar.deleteUnavailable);
  expect(undo.current).toBeNull();
});

test.each([
  [{ conversationStorage: 'persistent' }, 'You can restore it anytime in Settings > General.'],
  [{ conversationStorage: 'thirty-days' }, 'Restore it in Settings > General within 30 days.'],
  // A core older than the choice has any number of days.
  [{ threadDeletionRetentionDays: 1 }, 'Restore it in Settings > General within 1 day.'],
  [{ threadDeletionRetentionDays: 12 }, 'Restore it in Settings > General within 12 days.'],
] as const)('deletion explains how long you can restore it (%o) and offers Archive', async (kept, explanation) => {
  const store = await ready();
  if ('conversationStorage' in kept) await store.saveSettings(kept);
  else store.settings = { ...store.settings!, ...kept };
  const thread = store.threads.find(t => t.id === 't-trace')!;
  const removal = deleteThread(store, thread);
  try {
    expect(confirm.current?.body).toBe(explanation);
    expect(confirm.current?.danger).toBeFalsy();
    expect(confirm.current?.focusCancel).toBe(true);
    expect(confirm.current?.altLabel).toBe(strings.sidebar.archive);
  } finally { confirm.answer('alt'); await removal; }
  expect(await store.client!.call('threads.deleted', {})).toEqual([]);
  expect((await store.client!.call('threads.get', { threadId: thread.id })).archived).toBe(true);
});

test('a paired phone deletes a conversation and undo brings it back', async () => {
  const store = new Store();
  stores.push(store);
  store.attach(new FakeClient({ delayMs: 0, principal: 'session' }));
  await store.connect();
  expect(store.owner).toBe(false);
  const choose = vi.spyOn(confirm, 'choose').mockResolvedValue('confirm');
  expect(await deleteThread(store, store.threads.find(t => t.id === 't-trace')!)).toBe(true);
  expect(store.threads.some(t => t.id === 't-trace')).toBe(false);
  // Its own Settings have no list of deleted conversations: both lines name the machine that has it.
  const host = store.core!.hostname;
  expect(choose.mock.calls[0]![0].body).toBe(`Restore it in Settings > General on ${host} within 30 days.`);
  expect(undo.current?.message).toContain(`in Settings, General, on ${host}.`);
  await undo.take();
  expect(store.threads.some(t => t.id === 't-trace')).toBe(true);
  expect(store.error).toBeNull();
});

test('reopening skips a thread the core archived itself after its PR merged', async () => {
  const store = await ready();
  // The skipped thread is the newer one and the window's own: without the filter it wins on time and on a tie.
  await store.client!.call('threads.archive', { threadId: 't-trace' });
  await new Promise((resolve) => setTimeout(resolve, 5));
  expect(await archiveThread(store, 't-descriptors')).toBe(true);
  const call = store.client!.call.bind(store.client!);
  vi.spyOn(store.client!, 'call').mockImplementation((async (method: string, params: unknown) => {
    const result = await call(method as never, params as never);
    if (method !== 'threads.archived') return result;
    const reason = { type: 'pr-merged', number: 1, url: 'https://github.com/o/r/pull/1', archivedAt: Date.now() };
    return (result as ThreadSummary[]).map((t) => (t.id === 't-descriptors' ? { ...t, archiveReason: reason } : t));
  }) as never);
  expect(await reopenLastArchived(store)).toBe(true);
  expect(store.openThread?.id).toBe('t-trace');
});

test('deleting offline before the settings arrived says why nothing happened', async () => {
  const store = await ready();
  const thread = store.threads.find(t => t.id === 't-trace')!;
  store.settings = null;
  store.client!.close();
  store.detach();
  expect(await deleteThread(store, thread)).toBe(false);
  expect(confirm.current).toBeNull();
  expect(store.error).toBe(strings.connection.unavailable);
});

test.each([
  ['classic', 'Restore it in Settings > General within 7 days. After that, only an audit copy remains.', false],
  ['storage', 'Restore it in Settings > General within 30 days. After that, only an audit copy remains.', false],
  ['delete', 'You can undo this until the next cleanup. The history is erased after 7 days.', true],
] as const)('deletion follows the %s storage policy instead of the legacy delay', async (mode, line, nextCleanup) => {
  const store = await older({ threadDeletionRetentionDays: 12, transcriptStorage: { mode } });
  const removal = deleteThread(store, store.threads.find(t => t.id === 't-trace')!);
  try {
    expect(confirm.current?.body).toContain(line);
    expect(confirm.current?.body).not.toContain('12 days');
    expect(confirm.current?.danger).toBeFalsy();
    if (nextCleanup) expect(confirm.current?.body).not.toContain('Settings');
  } finally { confirm.answer(false); await removal; }
});

test('a custom rule can end recovery before permanent deletion', async () => {
  const store = await older({ transcriptStorage: { mode: 'custom', custom: {
    idleCompactDays: null, deletedCompactDays: 1, deletedEraseDays: 14, imagesEraseDays: null,
  } } });
  const removal = deleteThread(store, store.threads.find(t => t.id === 't-trace')!);
  try {
    expect(confirm.current?.body).toBe('Restore it in Settings > General within 1 day. The history is erased after 14 days.');
  } finally { confirm.answer(false); await removal; }
});

test('deletion due for cleanup still offers undo while the core can restore it', async () => {
  const store = await older({ transcriptStorage: { mode: 'delete' } });
  const removal = deleteThread(store, store.threads.find(t => t.id === 't-trace')!);
  confirm.answer(true);
  expect(await removal).toBe(true);
  expect(undo.current?.message).toContain('cleanup');
  await undo.take();
  expect(store.threads.some(t => t.id === 't-trace')).toBe(true);
});

test('one undo restores consecutive archives on their own machines, even for identical thread ids', async () => {
  const a = await ready(), b = await ready();
  await archiveThread(a, 't-trace');
  await archiveThread(b, 't-trace');
  await undo.take();
  for (const owner of [a, b]) expect(owner.threads.some(thread => thread.id === 't-trace')).toBe(true);
  expect(undo.current).toBeNull();
});
