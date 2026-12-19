import { expect, test, vi } from 'vitest';
import { ArrowRightLeft } from '@lucide/svelte';
import type { AgentsSnapshot, ThreadSummary } from '@boite/contracts';
import { agentDirectory } from './agent-directory.svelte';
import { pickThreadAction, threadMenuItems, threadToolItems } from './thread-menu';
import type { Store } from './store.svelte';
import type { MenuItem } from './menu';


const thread = (patch: Partial<ThreadSummary> = {}) => ({ id: 't1', title: 'Port', cwd: '/w', projectId: 'p1', parentThreadId: null, agentSessionId: null, archived: false, incognito: false, pinned: false, status: 'idle', ...patch } as ThreadSummary);
const stub = () => ({
  owner: true,
  connection: 'ready',
  retitling: [],
  composerStates: {},
  threads: [thread()],
  projects: [],
  moveBlocked: () => false,
  openThread: null,
  panelOpen: false,
  panel: { active: null },
  keyLabel: () => '',
  terminalShown: () => false,
  boardAvailable: () => false,
  client: { call: vi.fn(async () => ({})) }
}) as unknown as Store & { client: { call: ReturnType<typeof vi.fn> } };

test('every thread menu offers Move only to a thread the core lets change project', () => {
  const store = stub();
  const ids = (t: ThreadSummary) => threadToolItems(store, t, { open: false, showDone: true, prLoading: false }).map(item => item.id);
  expect(ids(thread())).toContain('move');
  // Outside any project, a persistent agent's session, a sub-thread, archived or incognito: the core refuses each.
  for (const other of [thread({ projectId: null }), thread({ agentSessionId: 's1' }), thread({ parentThreadId: 't0' }), thread({ archived: true }), thread({ incognito: true })])
    expect(ids(other)).not.toContain('move');
});

test('a pick from any thread menu, the phone list included, reaches the entrust rows', () => {
  const store = stub();
  agentDirectory(store).snapshot = { profiles: [{ id: 'mira', name: 'Mira', status: 'active', domain: '', avatar: '' }], entrusted: [{ threadId: 't1', agentId: 'mira', objective: 'Ship', at: 1 }] } as unknown as AgentsSnapshot;
  // Hand-off sits in the named group, with what is done to a thread less often.
  expect(threadToolItems(store, thread()).map(item => item.id)).toContain('entrust-back');
  const rename = vi.fn();
  expect(pickThreadAction(store, thread(), 'entrust-back', { rename })).toBe(true);
  expect(store.client.call).toHaveBeenCalledWith('agents.entrust', { threadId: 't1', agentId: null });
  expect(pickThreadAction(store, thread(), 'rename', { rename })).toBe(true);
  expect(rename).toHaveBeenCalledOnce();
  // A row the view added itself stays the view's.
  expect(pickThreadAction(store, thread(), 'coordination', { rename })).toBe(false);
});

test('a phone menu has the short first level, find first, and the same named group without path or pull request', () => {
  const store = stub();
  agentDirectory(store).snapshot = { profiles: [{ id: 'mira', name: 'Mira', status: 'active', domain: '', avatar: '' }], entrusted: [] } as unknown as AgentsSnapshot;
  const t = thread({ branch: 'boite/port' });
  const options = { phone: true, showDone: true, prLoading: false, tools: [{ id: 'find', label: 'Find' }] };
  const ids = (items: MenuItem[]) => items.filter(item => !item.separator).map(item => item.id);
  const main = threadMenuItems(store, t, options);
  expect(ids(main)).toEqual(['find', 'rename', 'retitle', 'pin', 'copy-thread-id', 'snooze', 'done', 'archive', 'more', 'delete']);
  // The group carries its own rows: the phone's sheet opens it in place, no caller state.
  const group = main.find(item => item.id === 'more')?.items ?? [];
  expect(ids(group)).toEqual(['back', 'entrust', 'move']);
  expect(ids(threadToolItems(store, t, options))).toEqual(ids(group));
});

test('the row, header and phone menus share one order and grouping for what they all have', () => {
  const store = stub();
  agentDirectory(store).snapshot = { profiles: [{ id: 'mira', name: 'Mira', status: 'active', domain: '', avatar: '' }], entrusted: [] } as unknown as AgentsSnapshot;
  const shared = new Set(['rename', 'retitle', 'pin', 'copy-thread-id', 'snooze', 'done', 'archive', 'more', 'delete']);
  const order = (items: MenuItem[]) => items.filter(item => item.separator || shared.has(item.id))
    .map(item => item.separator ? '|' : item.id).join(' ').replace(/(\| )+/g, '| ').replace(/^\| |( \|)+$/g, '');
  const row = order(threadMenuItems(store, thread(), { open: false, showDone: true, prLoading: false }));
  const header = order(threadMenuItems(store, thread(), { showDone: true }));
  const phone = order(threadMenuItems(store, thread(), { phone: true, showDone: true }));
  // A new title sits with Rename, both name the thread; Hide until later sits with what takes the row off the list; the group holds where it goes.
  expect(row).toBe('rename retitle pin copy-thread-id | snooze done archive | more | delete');
  expect(header).toBe(row);
  expect(phone).toBe(row);
});

test('a desktop menu keeps ten rows at most on its first level and names its one group, find first, no panel', () => {
  const store = stub();
  agentDirectory(store).snapshot = { profiles: [{ id: 'mira', name: 'Mira', status: 'active', domain: '', avatar: '' }], entrusted: [] } as unknown as AgentsSnapshot;
  const options = { open: false, showDone: true, prLoading: false, tools: [{ id: 'find', label: 'Find' }] };
  const t = thread({ branch: 'boite/port' });
  const ids = (items: MenuItem[]) => items.filter(item => !item.separator).map(item => item.id);
  const main = threadMenuItems(store, t, options);
  // A row's menu adds Open: the header's has find in its place, so both stay at ten.
  expect(ids(main)).toEqual(['open', 'find', 'rename', 'retitle', 'pin', 'copy-thread-id', 'snooze', 'done', 'archive', 'more', 'delete']);
  expect(ids(threadMenuItems(store, t, { ...options, open: undefined }))).toHaveLength(10);
  expect(ids(threadMenuItems(store, t, { ...options, tools: [] }))).toHaveLength(10);
  // A transfer sign on the group: it moves the thread or hands it over, it sets nothing.
  expect(main.find(item => item.id === 'more')?.glyph).toBe(ArrowRightLeft);
  // The door says what a user does there, in words to act on: move it, give it to a bot.
  expect(main.find(item => item.id === 'more')).toMatchObject({ submenu: true, label: 'Move to a project or a mochi' });
  expect(main.some(item => item.label === 'More')).toBe(false);
  const tools = threadToolItems(store, t, options);
  // The way back names the level it stands on, as the model picker's levels do.
  expect(tools[0]).toMatchObject({ back: true, label: 'Move to a project or a mochi' });
  // Where the thread goes, in the door's order: the hand-off, then where the thread lives. The panels have their own door.
  expect(ids(tools)).toEqual(['back', 'entrust', 'move', 'copy', 'pr']);
  // What the header says of the thread leads each part: its bot the bot rows, its branch the folder rows.
  expect(ids(threadToolItems(store, t, { ...options, lead: [{ id: 'thread-entrusted-chip', label: 'Open Mira' }], place: [{ id: 'thread-branch', label: 'boite/port' }] })))
    .toEqual(['back', 'thread-entrusted-chip', 'entrust', 'thread-branch', 'move', 'copy', 'pr']);
  // No bot to give it to: the name drops the word, never promising a row that is not there.
  agentDirectory(store).snapshot = { profiles: [], entrusted: [] } as unknown as AgentsSnapshot;
  expect(threadToolItems(store, t, options)[0]).toMatchObject({ back: true, label: 'Move to a project' });
  // A sub-thread cannot move: the name drops the move too, and keeps what is there.
  expect(threadToolItems(store, thread({ branch: 'boite/port', parentThreadId: 't0' }), options)[0]).toMatchObject({ back: true, label: 'Folder and branch' });
});

test('a group of one is a row on the first level, not a submenu', () => {
  const store = stub();
  // A phone with no bot to give it to has no path row: the move is the group's only row.
  const t = thread();
  const ids = (items: MenuItem[]) => items.filter(item => !item.separator).map(item => item.id);
  expect(ids(threadMenuItems(store, t, { showDone: true, phone: true }))).toEqual(['rename', 'retitle', 'pin', 'copy-thread-id', 'snooze', 'done', 'archive', 'move', 'delete']);
  expect(threadToolItems(store, t, { phone: true })).toEqual([]);
});

test('no thread menu opens a panel or a drawer: the panel selector is their one door', async () => {
  const store = stub();
  const open = vi.fn();
  Object.assign(store, { openThread: thread(), panel: { open }, boardAvailable: () => true });
  const all = [...threadMenuItems(store, thread(), { phone: true }), ...threadToolItems(store, thread(), { phone: true }), ...threadToolItems(store, thread(), {})];
  expect(all.filter(item => item.id.startsWith('kind:') || item.id === 'terminal-toggle' || item.id === 'board-toggle')).toEqual([]);
  expect(pickThreadAction(store, thread(), 'kind:changes', { rename: vi.fn() })).toBe(false);
  await Promise.resolve();
  expect(open).not.toHaveBeenCalled();
});

test('a Mark done that cannot run says why on its row', () => {
  const store = stub();
  const done = (t: ThreadSummary) => threadMenuItems(store, t, { showDone: true }).find(item => item.id === 'done')!;
  expect(done(thread())).toMatchObject({ disabled: false });
  expect(done(thread()).hint).toBeUndefined();
  expect(done(thread({ status: 'running' }))).toMatchObject({ disabled: true, hint: 'Still working', title: 'Still working' });
  (store as { connection: string }).connection = 'connecting';
  expect(done(thread())).toMatchObject({ disabled: true, hint: 'Not connected' });
});

test('a moved thread is pinned, archived and deleted from its menu, but a transfer in flight offers nothing to change', () => {
  const store = stub();
  const target = { coreId: 'c2', machine: 'Builder', projectId: 'p2', project: 'Port' };
  const ids = (t: ThreadSummary) => threadMenuItems(store, t, { open: false, showDone: true, prLoading: false }).filter(item => !item.separator).map(item => item.id);
  const moved = thread({ machineMove: { status: 'moved', target, thread: { threadId: 't9', title: 'Port', projectId: 'p2', project: 'Port', machine: 'Builder' } } });
  expect(ids(moved)).toEqual(['open', 'pin', 'copy-thread-id', 'archive', 'delete']);
  expect(threadToolItems(store, moved)).toEqual([]);
  for (const status of ['moving', 'confirming'] as const) {
    expect(ids(thread({ machineMove: status === 'moving' ? { status, target } : { status, target, reason: '' } }))).toEqual(['open', 'copy-thread-id']);
  }
});

test('a thread in a folder of its own in Drafts can make that folder a project and stay in it', async () => {
  const store = Object.assign(stub(), {
    projects: [{ id: 'p-drafts', name: 'Drafts', path: '/docs/Boite', kind: 'drafts' }, { id: 'p1', name: 'Port', path: '/w' }],
    addProject: vi.fn(async (path: string) => ({ id: 'p-new', name: 'Plan', path })),
    move: vi.fn(async () => thread({ projectId: 'p-new' }))
  });
  const draft = thread({ projectId: 'p-drafts', cwd: '/docs/Boite/2026-12-08 Plan' });
  const ids = (t: ThreadSummary) => threadToolItems(store, t, { open: false, showDone: true, prLoading: false }).map(item => item.id);
  expect(ids(draft)).toContain('make-project');
  // A thread of a project already has one; the drafts folder itself is no project of its own; a sub-thread follows its parent.
  for (const other of [thread(), thread({ projectId: 'p-drafts', cwd: '/docs/Boite' }), { ...draft, parentThreadId: 't0' }]) expect(ids(other)).not.toContain('make-project');
  expect(threadToolItems(store, draft, { open: false })).toContainEqual(expect.objectContaining({ id: 'make-project', label: 'Make its folder a project' }));
  expect(pickThreadAction(store, draft, 'make-project', { rename: () => {} })).toBe(true);
  await vi.waitFor(() => expect(store.move).toHaveBeenCalledWith('t1', 'p-new'));
  expect(store.addProject).toHaveBeenCalledWith('/docs/Boite/2026-12-08 Plan', { navigate: false });
});

test('a folder still bearing its provisional draft name gives the project the day and the first words of the title', async () => {
  const store = Object.assign(stub(), {
    projects: [{ id: 'p-drafts', name: 'Drafts', path: '/docs/Boite', kind: 'drafts' }],
    addProject: vi.fn(async (path: string, options?: { name?: string }) => ({ id: 'p-new', name: options?.name ?? 'Plan', path })),
    move: vi.fn(async () => thread({ projectId: 'p-new' }))
  });
  const draft = thread({ projectId: 'p-drafts', title: 'Create the project folder', cwd: '/docs/Boite/2026-12-09 Draft-navvz9d1ej7g6dd86t8f' });
  expect(pickThreadAction(store, draft, 'make-project', { rename: () => {} })).toBe(true);
  await vi.waitFor(() => expect(store.move).toHaveBeenCalledWith('t1', 'p-new'));
  // The name rides on the add, so a folder already a project keeps its own: the core only names a new one.
  expect(store.addProject).toHaveBeenCalledWith('/docs/Boite/2026-12-09 Draft-navvz9d1ej7g6dd86t8f', { navigate: false, name: '2026-12-09 Create the project folder' });
  // A folder named after its title already names the project the same way: no name sent.
  pickThreadAction(store, thread({ projectId: 'p-drafts', cwd: '/docs/Boite/2026-12-08 Plan' }), 'make-project', { rename: () => {} });
  await vi.waitFor(() => expect(store.move).toHaveBeenCalledTimes(2));
  expect(store.addProject).toHaveBeenLastCalledWith('/docs/Boite/2026-12-08 Plan', { navigate: false });
});

test('a row offers Open in a new tab, off once the thread is a tab, never for an incognito conversation', async () => {
  const { threadTabs } = await import('./thread-tabs.svelte');
  const store = Object.assign(stub(), { pageOf: () => 'chat' as const });
  const ids = (items: MenuItem[]) => items.filter(item => !item.separator).map(item => item.id);
  const row = threadMenuItems(store, thread(), { open: false, tab: true });
  expect(ids(row).slice(0, 2)).toEqual(['open', 'open-tab']);
  expect(row.find(item => item.id === 'open-tab')?.disabled).toBe(false);
  expect(ids(threadMenuItems(store, thread({ incognito: true }), { open: false, tab: true }))).not.toContain('open-tab');
  expect(ids(threadMenuItems(store, thread(), { open: false }))).not.toContain('open-tab');

  threadTabs.openBeside({ machine: 'local', thread: 't0' }, { machine: 'local', thread: 't1' });
  expect(threadMenuItems(store, thread(), { open: false, tab: true }).find(item => item.id === 'open-tab')?.disabled).toBe(true);
});

test('Hide until later opens the times it brings the thread back at, and a hidden thread offers Show now', () => {
  const store = stub();
  const ids = (items: MenuItem[]) => items.filter(item => !item.separator).map(item => item.id);
  const row = threadMenuItems(store, thread(), { open: false, showDone: true }).find(item => item.id === 'snooze');
  expect(row).toMatchObject({ label: 'Hide until later', submenu: true });
  expect(row?.items?.[0]).toMatchObject({ back: true, label: 'Hide until' });
  expect(ids(row?.items ?? []).slice(1)).toEqual(expect.arrayContaining(['snooze:hour', 'snooze:morning', 'snooze:week', 'snooze:custom']));
  const hidden = thread({ snoozedUntil: Date.now() + 3_600_000 });
  const items = threadMenuItems(store, hidden, { open: false, showDone: true });
  expect(items.some(item => item.id === 'snooze')).toBe(false);
  expect(items.find(item => item.id === 'unsnooze')).toMatchObject({ label: 'Show now', hint: expect.stringMatching(/^Back /) });
  // Archived or incognito, nothing to hide from the lists.
  expect(ids(threadMenuItems(store, thread({ archived: true }), { open: false }))).not.toContain('snooze');
  expect(ids(threadMenuItems(store, thread({ incognito: true }), { open: false }))).not.toContain('snooze');
});

test('a picked time hides the thread until then, and Show now lists it again', () => {
  const store = stub();
  const rename = vi.fn();
  const before = Date.now();
  expect(pickThreadAction(store, thread(), 'snooze:hour', { rename })).toBe(true);
  const [method, params] = store.client.call.mock.calls[0] as [string, { threadId: string; until: number }];
  expect(method).toBe('threads.snooze');
  expect(params.threadId).toBe('t1');
  expect(params.until).toBeGreaterThanOrEqual(before + 3_600_000);
  expect(params.until).toBeLessThanOrEqual(Date.now() + 3_600_000);
  expect(pickThreadAction(store, thread(), 'unsnooze', { rename })).toBe(true);
  expect(store.client.call).toHaveBeenLastCalledWith('threads.snooze', { threadId: 't1', until: null });
});

test('a phone row uses the owning machine for activity, snooze and retention', () => {
  const store = Object.assign(stub(), { settings: { threadDoneRetentionDays: 0, threadDeletionRetentionDays: 1 } });
  const row = thread({ activityControls: { loop: 'paused' }, snoozedUntil: Date.now() + 60_000 });
  const menu = threadMenuItems(store, row, { phone: true, shortcuts: true, destinations: true, showDone: true });
  expect(menu.map(item => item.id)).toEqual(expect.arrayContaining(['resume-loop', 'unsnooze', 'archive']));
  expect(menu.find(item => item.id === 'done')?.hint).toContain('No automatic deletion');
  expect(menu.find(item => item.id === 'delete')?.hint).toContain('Purged after 1 day');
  pickThreadAction(store, row, 'resume-loop', { rename: vi.fn() });
  expect(store.client.call).toHaveBeenCalledWith('threads.activity.control', { threadId: 't1', kind: 'loop', action: 'resume' });
  Object.assign(store, { connection: 'offline' });
  expect(threadMenuItems(store, row, { phone: true, shortcuts: true }).some(item => item.id === 'resume-loop')).toBe(false);
});
