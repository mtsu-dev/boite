import { expect, test } from 'vitest';
import { stateInbox, threadState, workingChildren, type PermissionRequest, type QuestionRequest, type ThreadSummary } from '@boite/contracts';
import { activityFeed, feedAllow, feedOperation, readableThreads, storeNeeds } from './activity-feed';

const NOW = Date.UTC(2026, 10, 7, 12);

function thread(id: string, fields: Partial<ThreadSummary>): ThreadSummary {
  return { id, title: id, status: 'idle', unread: false, parentThreadId: null, projectId: null, updatedAt: NOW - 60_000, ...fields } as ThreadSummary;
}

test('Activity lists what needs the user, failures included, then the threads their agent put in Done, each with its reason; sub-agents sit under their parent', () => {
  // The question opens on a blank line: its first written line is still the reason.
  const questions = [
    { id: 'q', threadId: 'asks', text: '\n  Which retry policy?\nThe second line stays out.', options: [], createdAt: NOW - 5 * 60_000 },
    { id: 'q2', threadId: 'iris', text: 'Merge the fix?', options: [], createdAt: NOW - 20_000 }
  ] as unknown as QuestionRequest[];
  const permissions = [{ id: 'p', threadId: 'push', toolName: 'Bash', input: { command: 'git push' }, description: null, createdAt: NOW - 60_000 }] as unknown as PermissionRequest[];
  const threads = [
    // Its agent put it in Done before the user read the answer: listed until that read.
    thread('done', { unread: true, agentDoneAt: NOW - 1_000, updatedAt: NOW - 1_000 }),
    // A turn that finished, or a helper's stop, is not news: the thread's own row says it.
    thread('finished', { unread: true, updatedAt: NOW - 1_500 }),
    thread('failed', { status: 'error', unread: true, updatedAt: NOW - 2_000 }),
    thread('stopped', { status: 'idle', unread: true, backgroundWait: { state: 'interrupted', for: 'tests', reason: 'core-restarted', at: NOW }, updatedAt: NOW - 500 }),
    thread('asks', { status: 'waiting', openQuestions: 1, updatedAt: NOW - 30_000 }),
    thread('push', { status: 'waiting', updatedAt: NOW - 3_000 }),
    thread('busy', { status: 'running' }),
    thread('quiet', {}),
    // A mochi's own conversation: its picture says how it stands, so only what it asks the user comes in.
    thread('mira', { unread: true, agentSessionId: 'mira' as ThreadSummary['agentSessionId'] }),
    thread('iris', { status: 'waiting', openQuestions: 1, agentSessionId: 'iris' as ThreadSummary['agentSessionId'], updatedAt: NOW - 20_000 }),
    // A parent at work comes in for its sub-agent, which asks.
    thread('parent', { status: 'running', updatedAt: NOW - 90_000 }),
    thread('child', { status: 'waiting', parentThreadId: 'parent' as ThreadSummary['parentThreadId'], updatedAt: NOW - 4_000 })
  ];
  const store = { pendingQuestions: questions, pendingPermissions: permissions, subagents: () => null };
  const machine = { id: 'local', store };
  const feed = activityFeed(threads.map(t => ({ machine, thread: t, project: undefined })));

  // The user's turn first, newest first; a parent pulled in by an asking child ranks with it, the child right under it.
  expect(feed.map(row => row.thread.id)).toEqual(['push', 'iris', 'asks', 'parent', 'child', 'failed', 'done']);
  // Two sections: the user acts on asks and failures, reads what its agent put in Done; a child keeps its parent's.
  expect(feed.map(row => row.section)).toEqual(['needs', 'needs', 'needs', 'needs', 'needs', 'needs', 'updates']);
  // Each Needs you row offers what the user does there: allow a permission, answer a question (a sub-agent's
  // through its parent), review a failure; a parent pulled in at work has nothing of its own to do.
  expect(feed.map(row => row.verb)).toEqual(['allow', 'answer', 'answer', null, 'answer', 'review', null]);
  expect(feed.find(row => row.thread.id === 'child')?.nested).toBe(true);
  expect(feed.filter(row => row.nested)).toHaveLength(1);
  // Work in progress, threads at rest, a finished turn, a stop and a mochi's finished turn are not listed.
  expect(feed.some(row => ['busy', 'quiet', 'mira', 'finished', 'stopped'].includes(row.thread.id))).toBe(false);

  const row = (id: string) => feed.find(row => row.thread.id === id)!;
  // A question is its own reason: the row's state already says it waits on the user.
  expect(row('asks').reason).toBe('Which retry policy?');
  // A command is said in words; the command itself reads whole under the row (feedOperation), never cut into the line.
  expect(row('push').reason).toBe('Wants to run:');
  expect(feedOperation(store, 'push' as ThreadSummary['id'])).toBe('git push');
  expect(feedOperation(store, 'asks' as ThreadSummary['id'])).toBeNull();
  // Since when: the request's own time, not the thread's last change.
  expect(row('asks').at).toBe(NOW - 5 * 60_000);
  expect(row('push').at).toBe(NOW - 60_000);
  // A failure or news says where it lives, and when it last changed.
  expect(row('failed')).toMatchObject({ reason: 'Drafts', at: NOW - 2_000 });
  // Every row knows where it comes from for its place line, the decisions included, not only the news.
  expect(feed.map(row => row.place)).toEqual(feed.map(() => 'Drafts'));
});

test('a sub-agent that failed under a parent still at work, or put away, is the parent\'s business; a thread outside projects says its mochi', () => {
  const threads = [
    thread('parent', { status: 'running' }),
    thread('child', { status: 'error', unread: true, parentThreadId: 'parent' as ThreadSummary['parentThreadId'] }),
    // Its parent is in Done or deleted, so out of the list: the failure went with the parent's work.
    thread('orphan', { status: 'error', unread: true, parentThreadId: 'gone' as ThreadSummary['parentThreadId'] }),
    // Its parent is still held, but in Done: the same as gone, for a list given every thread (the core's) or only the listed ones.
    thread('put-away', { archived: true }),
    thread('left', { status: 'error', unread: true, parentThreadId: 'put-away' as ThreadSummary['parentThreadId'] }),
    thread('bot', { status: 'error', unread: true })
  ];
  const machine = { id: 'local', store: { pendingQuestions: [], pendingPermissions: [], subagents: () => null } };
  const feed = activityFeed(threads.map(t => ({ machine, thread: t, project: undefined })), entry => entry.thread.id === 'bot' ? 'Scout' : null);
  expect(feed.map(row => [row.thread.id, row.reason, row.place])).toEqual([['bot', 'Scout', 'Scout']]);
  // A project's head counts the same row, and knows it is a failure, so it wears the failure's mark.
  expect(storeNeeds(machine.store, threads.map(row => ({ row })))).toEqual({ count: 1, failed: 1 });
  expect(stateInbox(threads, [], [], () => null).map(row => row.threadId)).toEqual(['bot']);
});

test('a PR wait keeps the parent delegating without hiding a failed sibling or a Done reply', () => {
  const parent = thread('parent', { unread: true, agentDoneAt: NOW });
  const failed = thread('failed', { parentThreadId: parent.id, status: 'error', unread: true });
  const watching = thread('watching', { parentThreadId: parent.id, pullRequestWatches: [
    { url: 'https://github.com/example/app/pull/7', repository: 'example/app', number: 7, since: NOW, paused: null, seen: null }
  ] });
  const threads = [parent, failed, watching];
  const children = workingChildren(threads);
  const store = { pendingQuestions: [], pendingPermissions: [], subagents: (id: string) => children.get(id as ThreadSummary['id']) ?? null };
  expect(threadState(parent, store.subagents(parent.id))).toBe('delegating');
  const feed = activityFeed(threads.map(thread => ({ machine: { id: 'local', store }, thread, project: undefined })));
  expect(feed.map(row => [row.thread.id, row.section])).toContainEqual(['failed', 'needs']);
  expect(feed.map(row => [row.thread.id, row.section])).toContainEqual(['parent', 'updates']);
  const inbox = (rows: ThreadSummary[]) => stateInbox(rows, [], [], () => null);
  expect(inbox(threads)).toEqual(inbox([parent, failed]));
  expect(inbox([{ ...parent, remoteSubagents: store.subagents(parent.id) }, failed])).toEqual(inbox([parent, failed]));
});

test('a remote permission appears in Activity on the subagent that can answer it', () => {
  const remoteSubagents = { count: 1, asking: 1, since: NOW };
  const parent = thread('parent', { remoteSubagents });
  const child = thread('child', { status: 'waiting' });
  const permission = { id: 'p', threadId: child.id, toolName: 'Bash', input: { command: 'bun test' }, createdAt: NOW } as PermissionRequest;
  const local = { id: 'local', store: { pendingQuestions: [], pendingPermissions: [], subagents: () => remoteSubagents } };
  const remote = { id: 'remote', store: { pendingQuestions: [], pendingPermissions: [permission], subagents: () => null } };

  const entries = [{ machine: local, thread: parent, project: undefined }, { machine: remote, thread: child, project: undefined }];
  const rows = activityFeed<typeof local | typeof remote>(entries);
  expect(rows.map(row => [row.thread.id, row.kind, row.verb])).toEqual([[child.id, 'permission', 'allow']]);
  expect(stateInbox([parent], [], [], () => null)).toEqual([]);
});

test('one event per row: a sub-agent shares its parent\'s row only for the same ask, so a permission never carries a failed helper', () => {
  const permissions = [
    { id: 'p1', threadId: 'parent', toolName: 'Bash', input: { command: 'git push' }, description: null, createdAt: NOW - 60_000 },
    { id: 'p2', threadId: 'same', toolName: 'Bash', input: { command: 'npm test' }, description: null, createdAt: NOW - 50_000 }
  ] as unknown as PermissionRequest[];
  const questions = [{ id: 'q', threadId: 'asks', text: 'Which port?', options: [], createdAt: NOW - 40_000 }] as unknown as QuestionRequest[];
  const child = (id: string, fields: Partial<ThreadSummary>) => thread(id, { parentThreadId: 'parent' as ThreadSummary['parentThreadId'], ...fields });
  const threads = [
    thread('parent', { status: 'waiting', updatedAt: NOW - 10_000 }),
    child('failed', { status: 'error', unread: true, updatedAt: NOW - 20_000 }),
    child('same', { status: 'waiting', updatedAt: NOW - 30_000 }),
    child('asks', { status: 'waiting', updatedAt: NOW - 40_000 })
  ];
  const store = { pendingQuestions: questions, pendingPermissions: permissions, subagents: () => null };
  const machine = { id: 'local', store };
  const feed = activityFeed(threads.map(t => ({ machine, thread: t, project: undefined })));
  // The two permissions share the parent's row; the question and the failure lead their own.
  expect(feed.map(row => [row.thread.id, row.nested, row.section, row.verb])).toEqual([
    ['parent', false, 'needs', 'allow'], ['same', true, 'needs', 'allow'],
    ['asks', false, 'needs', 'answer'],
    ['failed', false, 'needs', 'review']
  ]);
});

test('filing finished threads and failures leaves decisions; a read failure stays off the feed', () => {
  const questions = [{ id: 'q', threadId: 'asks', text: 'Which port?', options: [], createdAt: NOW - 5_000 }] as unknown as QuestionRequest[];
  const permissions = [{ id: 'p', threadId: 'push', toolName: 'Bash', input: { command: 'git push' }, description: null, createdAt: NOW - 5_000 }] as unknown as PermissionRequest[];
  const threads = [
    thread('failed', { status: 'error', unread: true }),
    thread('done', { unread: true, agentDoneAt: NOW }),
    thread('asks', { status: 'waiting', openQuestions: 1 }),
    thread('push', { status: 'waiting' }),
    // Read already: the user opened it, or marked it, so it is no longer news.
    thread('seen', { status: 'error', unread: false }),
    thread('seen-done', { unread: false, agentDoneAt: NOW })
  ];
  const machine = { id: 'local', store: { pendingQuestions: questions, pendingPermissions: permissions, subagents: () => null } };
  const feed = activityFeed(threads.map(t => ({ machine, thread: t, project: undefined })));
  expect(feed.map(row => row.thread.id).sort()).toEqual(['asks', 'done', 'failed', 'push']);
  expect(readableThreads(feed)).toEqual(new Map([[machine, [{ threadId: 'failed' }, { threadId: 'done' }]]]));
  // Once read, only the decisions are left.
  const after = activityFeed(threads.map(t => ({ machine, thread: { ...t, unread: false }, project: undefined })));
  expect(after.map(row => [row.thread.id, row.kind]).sort()).toEqual([['asks', 'question'], ['push', 'permission']]);
});

test('Move to Done clears a failed sub-agent and leaves its parent unread', () => {
  const threads = [
    thread('parent', { unread: true, updatedAt: NOW - 1_000 }),
    thread('child', { status: 'error', unread: true, parentThreadId: 'parent' as ThreadSummary['parentThreadId'] })
  ];
  const machine = { id: 'local', store: { pendingQuestions: [], pendingPermissions: [], subagents: () => null } };
  const feed = activityFeed(threads.map(t => ({ machine, thread: t, project: undefined })));
  expect(feed.map(row => [row.thread.id, row.kind, row.section])).toEqual([['parent', null, 'needs'], ['child', 'failed', 'needs']]);
  expect(readableThreads(feed)).toEqual(new Map([[machine, [{ threadId: 'child' }]]]));
  expect(stateInbox(threads, [], [], () => null).map(row => [row.threadId, row.kind])).toEqual([['parent', 'failed'], ['child', 'failed']]);
});

test('a mochi comes into Activity for its own request only: a permission its sub-agent holds is the sub-agent\'s row', () => {
  const mochi = thread('mochi', { status: 'running', agentSessionId: 'mochi' as ThreadSummary['agentSessionId'] });
  const child = thread('child', { status: 'waiting', parentThreadId: 'mochi' as ThreadSummary['parentThreadId'] });
  const permissions = [{ id: 'p', threadId: 'child', toolName: 'Bash', input: { command: 'pwd' }, description: null, createdAt: NOW }] as unknown as PermissionRequest[];
  const children = workingChildren([mochi, child]);
  const store = { pendingQuestions: [], pendingPermissions: permissions, subagents: (id: string) => children.get(id as ThreadSummary['id']) ?? null };
  const feed = activityFeed([mochi, child].map(t => ({ machine: { id: 'local', store }, thread: t, project: undefined })));
  expect(feed.map(row => [row.thread.id, row.kind, row.verb])).toEqual([['child', 'permission', 'allow']]);
});

test('Activity never allows a root command in place: its row reviews it, as only its card shows its folder and warnings', () => {
  const asking = (toolName: string) => ({ pendingPermissions: [{ id: 'p', threadId: 't', toolName, input: { command: 'systemctl restart nginx' }, createdAt: NOW } as PermissionRequest], pendingQuestions: [], answer: async () => true, skipQuestion: async () => true });
  expect(feedAllow(asking('RootCommand') as never, 't' as ThreadSummary['id'], 'allow')).toBeNull();
  expect(feedAllow(asking('Bash') as never, 't' as ThreadSummary['id'], 'allow')).not.toBeNull();
});
