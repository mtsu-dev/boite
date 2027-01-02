import { expect, vi } from 'vitest';
import { AGENT_MEMORY_MAX, nextAgentOccurrence, type AgentProfile, type AgentRoutine, type AgentSchedule, type Message } from '@boite/contracts';
import { test } from '../test/fake-client';
import { deskState } from './agent-desk';
import { FakeAgents } from './fake-agents';
import type { FakeNotebooks } from './fake-client/notebooks';
import type { FakeOpenItems } from './fake-client/open-items';

const selection = { providerId: 'echo', accountId: 'a-echo', model: null, effort: null, permissionMode: 'default' as const };
const promptOf = (messages: Message[], turnId: string) => messages.find(m => m.turnId === turnId && m.role !== 'assistant')?.parts.find(p => p.type === 'text');

test('webhook triggers return fresh secrets once and replay a test request without another wake', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));

  const { trigger, secret } = await client.call('agents.trigger.save', { value: {
    agentId: agent.id, name: 'Builds', prompt: 'Review the build.', enabled: true, cooldownSeconds: 60, source: { kind: 'webhook' },
  } });
  expect(secret).toMatch(/^[a-f0-9]{64}$/);
  expect(trigger).toMatchObject({ hasSecret: true, webhookPath: `/hooks/mochi/${trigger.id}` });
  const rotated = await client.call('agents.trigger.rotateSecret', { triggerId: trigger.id });
  expect(rotated.secret).toMatch(/^[a-f0-9]{64}$/);
  expect(rotated.secret).not.toBe(secret);
  const snapshot = await client.call('agents.snapshot', {});
  expect(snapshot.triggers).toEqual([rotated.trigger]);
  expect(JSON.stringify(snapshot)).not.toContain(secret!);
  expect(JSON.stringify(snapshot)).not.toContain(rotated.secret);

  const params = { triggerId: trigger.id, requestId: 'test-builds-1' };
  const fired = await client.call('agents.trigger.test', params);
  expect(fired).toMatchObject({ outcome: 'fired', turnId: expect.any(String) });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  expect(await client.call('agents.trigger.test', params)).toEqual(fired);
  const thread = await client.call('threads.get', { threadId });
  expect(thread.turns.map(turn => promptOf(thread.messages, turn.id)?.displayText)).toEqual(['Just created', 'Trigger · Builds']);
  expect((await client.call('agents.snapshot', {})).triggers).toEqual([expect.objectContaining({ lastOutcome: 'fired', lastFiredAt: expect.any(Number) })]);
  await expect(client.call('agents.trigger.remove', { triggerId: trigger.id })).resolves.toEqual({ removed: true });
  expect((await client.call('agents.snapshot', {})).triggers).toEqual([]);
});

test('the fake saves calendar reminders with the same next date as the core', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const schedules: AgentSchedule[] = [
    { kind: 'monthly', day: 31, time: '09:00', timezone: 'Europe/Paris' },
    { kind: 'yearly', month: 2, day: 29, time: '09:00', timezone: 'Asia/Tokyo' },
    { kind: 'once', at: Date.parse('2030-11-14T08:00:00Z') },
  ];
  for (const schedule of schedules) {
    const routine = await client.call('agents.routine.save', { value: { agentId: agent.id, name: schedule.kind, prompt: 'Review the notes', schedule, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
    expect(routine.schedule).toEqual(schedule);
    expect(routine.nextAt).toBe(nextAgentOccurrence(schedule));
  }
});

test('creating an agent makes its thread and starts its first turn there, labelled in the conversation', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: 'Check the issues every morning.', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  const thread = await client.call('threads.get', { threadId });
  expect(thread.agentSessionId).toBeTruthy();
  expect(thread.projectId).toBeNull();
  const intro = thread.turns[0]!;
  expect(intro.execution?.operation).toBe('event');
  expect(promptOf(thread.messages, intro.id)).toMatchObject({ displayText: 'Just created', text: expect.stringContaining('Check the issues every morning.') });
  // The same thread comes back on every open.
  expect((await client.call('agents.open', { agentId: agent.id })).threadId).toBe(threadId);
  const snapshot = await client.call('agents.snapshot', {});
  expect(snapshot.sessions).toEqual([expect.objectContaining({ agentId: agent.id, threadId })]);
  expect(snapshot.status[0]).toMatchObject({ agentId: agent.id, threadId });
});

test('two mochis never have one name in the fake, as in the core', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const save = (name: string, rest: object = {}) => client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'active' }, ...rest });
  const pixel = await save('Pixel one'), ink = await save('Ink one');
  await expect(save(' pixel ONE ')).rejects.toMatchObject({ data: { says: 'mochi-name', name: 'Pixel one' } });
  await expect(save('Pixel one', { id: ink.id, expectedRevision: ink.revision })).rejects.toMatchObject({ data: { says: 'mochi-name' } });
  expect((await save('PIXEL one', { id: pixel.id, expectedRevision: pixel.revision })).name).toBe('PIXEL one');
});

test('changed instructions wake the agent once; a rename does not', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  let agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: 'Old', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  agent = await client.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, name: 'Scouty' } });
  agent = await client.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, instructions: 'New' } });
  const thread = await client.call('threads.get', { threadId });
  expect(thread.turns.map(t => promptOf(thread.messages, t.id)?.displayText)).toEqual(['Just created', 'Instructions changed']);
});

test('an outside event wakes the mochi in the fake as in the core, quoted as data under its key', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  expect(await client.call('agents.event', { agent: 'scout', key: 'ci', text: 'Build failed on main' })).toEqual({ agentId: agent.id, key: 'external:ci' });
  await expect(client.call('agents.event', { agent: 'Scout', key: 'bad key!', text: 'x' })).rejects.toThrow('key');
  const thread = await client.call('threads.get', { threadId });
  expect(promptOf(thread.messages, thread.turns.at(-1)!.id)).toMatchObject({ displayText: 'Outside event ci', text: expect.stringContaining('"Build failed on main"') });
  // As the core: the text is a JSON quote, cut with a note when quoting outgrows the cap.
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  await client.call('agents.event', { agent: 'Scout', key: 'noise', text: '"done"\n' + '\u0001'.repeat(15_000) });
  const noisy = await client.call('threads.get', { threadId });
  const text = promptOf(noisy.messages, noisy.turns.at(-1)!.id)!.text;
  expect(text.length).toBeLessThanOrEqual(16_000);
  expect(JSON.parse(/you: ("(?:[^"\\]|\\.)*")/.exec(text)![1]!)).toMatch(/^"done"\n\u0001+$/);
  expect(text).toMatch(/ of 15007 characters\)$/);
});

test('an outside event for a name two older mochis share is refused', () => {
  const agents = new FakeAgents(() => {}, { create: (agent: AgentProfile) => `t-${agent.id}`, wake: () => { throw new Error('no wakes here'); } });
  for (const name of ['Scout', 'scout']) agents.seedAgent({ name, domain: '', instructions: '', avatar: '', selection, status: 'active' }, 1);
  expect(() => agents.call('agents.event', { agent: 'Scout', text: 'x' })).toThrow('2 mochis are named');
});

test('a routine run is a routine turn on the agent\'s thread, and a quiet answer sets its outcome and leaves nothing unread', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  await client.call('threads.markRead', { threadId });
  const routine = await client.call('agents.routine.save', { value: { agentId: agent.id, name: 'Night check', prompt: '[quiet] builds green', schedule: { kind: 'daily', time: '20:00', timezone: 'UTC' }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  const { turnId } = await client.call('agents.routine.run', { routineId: routine.id, requestId: 'run-night-check-1' });
  await vi.waitFor(async () => expect((await client.call('agents.snapshot', {})).routines.find(r => r.id === routine.id)!.lastOutcome).toBe('quiet'));
  const thread = await client.call('threads.get', { threadId });
  const turn = thread.turns.find(t => t.id === turnId)!;
  expect(turn.execution?.operation).toBe('routine');
  expect(promptOf(thread.messages, turnId)).toMatchObject({ displayText: 'Routine · Night check' });
  expect(thread.unread).toBe(false);
  expect((await client.call('agents.snapshot', {})).routines.find(r => r.id === routine.id)!.lastTurnId).toBe(turnId);
  await client.call('agents.routine.remove', { routineId: routine.id });
  // Only its morning brief is left.
  expect((await client.call('agents.snapshot', {})).routines.map(r => r.builtin)).toEqual(['morning']);
});

test('news following a quiet marker stays visible and unread', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  const routine = await client.call('agents.routine.save', { value: { agentId: agent.id, name: 'Inbox', prompt: '[quiet] inbox empty\nRelease blocked.', schedule: { kind: 'daily', time: '20:00', timezone: 'UTC' }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  const { turnId } = await client.call('agents.routine.run', { routineId: routine.id, requestId: 'run-inbox-1' });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).turns.find(t => t.id === turnId)?.status).toBe('done'));
  await vi.waitFor(async () => expect((await client.call('agents.snapshot', {})).routines.find(r => r.id === routine.id)!.lastTurnId).toBe(turnId));
  expect((await client.call('agents.snapshot', {})).routines.find(r => r.id === routine.id)!.lastOutcome).toBe('done');
  const thread = await client.call('threads.get', { threadId });
  expect(thread.turns.find(t => t.id === turnId)?.quiet).toBeUndefined();
  expect(thread.unread).toBe(true);
});

test('remember appends a dated line to MEMORY.md, and a desk keeps the threads put on it with their own state', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const brain = await client.call('agents.memory.note', { agentId: agent.id, text: 'Releases ship on Fridays.' });
  expect(brain.memory).toMatch(/^- \d{4}-\d{2}-\d{2}: Releases ship on Fridays\.$/);
  const watch = await client.call('agents.watch', { agentId: agent.id, watchThreadId: 't-trace', watched: true });
  expect(watch).toMatchObject({ threadId: 't-trace', origin: 'followed' });
  expect((await client.call('agents.snapshot', {})).watches.map(w => w.threadId)).toEqual(['t-trace']);
  await client.call('agents.watch', { agentId: agent.id, watchThreadId: 't-trace', watched: false });
  expect((await client.call('agents.snapshot', {})).watches).toEqual([]);
});

test('the fake keeps MEMORY.md under its cap on remember too, as the core does', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const brain = await client.call('agents.brain.get', { agentId: agent.id });
  await client.call('agents.brain.save', { agentId: agent.id, expectedRevision: brain.revision, instructions: brain.instructions, memory: 'x'.repeat(AGENT_MEMORY_MAX - 10) });
  await expect(client.call('agents.memory.note', { agentId: agent.id, text: 'One fact too many.' })).rejects.toThrow(`${AGENT_MEMORY_MAX}`);
  expect((await client.call('agents.brain.get', { agentId: agent.id })).memory).toHaveLength(AGENT_MEMORY_MAX - 10);
});

test('the fake keeps notebooks as the core does: started with their subject, a missing section added, names refused, and recalled', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  expect((await client.call('agents.notebooks.list', { agentId: agent.id })).notebooks).toEqual([]);
  const started = await client.call('agents.notebook.note', { agentId: agent.id, name: 'Release Train', text: 'Freeze on Monday', about: 'freeze dates' });
  expect(started).toMatchObject({ name: 'release-train', about: 'freeze dates', created: true });
  const placed = await client.call('agents.notebook.note', { agentId: agent.id, name: 'release-train', text: 'Lin signs', section: 'Owners' });
  expect(placed.text).toMatch(/^# release-train: freeze dates\n\n- \S+ Freeze on Monday\n\n## Owners\n- \S+ Lin signs\n$/);
  expect((await client.call('agents.notebook.get', { agentId: agent.id, name: 'release-train' })).text).toBe(placed.text);
  await expect(client.call('agents.notebook.note', { agentId: agent.id, name: '../MEMORY', text: 'x' })).rejects.toThrow('domain: expected a notebook name');
  await expect(client.call('agents.notebook.get', { agentId: agent.id, name: 'garden' })).rejects.toThrow('no notebook garden');
  const found = await client.call('agents.memory.recall', { agentId: agent.id, query: 'lin signs' });
  expect(found.hits).toMatchObject([{ source: 'notebook', where: 'release-train' }]);
  // A day that is no calendar date leaves the line undated, as in the core.
  await client.call('agents.notebook.note', { agentId: agent.id, name: 'odd', about: 'stamped 2026-99-99', text: 'x' });
  expect((await client.call('agents.memory.recall', { agentId: agent.id, query: 'stamped' })).hits).toMatchObject([{ where: 'odd', at: null }]);
  // A mochi's thread acts for that mochi only: naming another one is refused, as in the core.
  const other = await client.call('agents.profile.save', { value: { name: 'Bea', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await expect(client.call('agents.notebook.note', { threadId, agentId: other.id, name: 'garden', text: 'x' })).rejects.toThrow('an agent acts for itself only');
  expect((await client.call('agents.notebooks.list', { agentId: other.id })).notebooks).toEqual([]);
});

test('the fake keeps an open list as the core does: one line per item, a closed one in the archive where recall finds it', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  expect(await client.call('agents.open.list', { agentId: agent.id })).toMatchObject({ exists: false, items: [], count: 0 });
  const mockup = await client.call('agents.open.add', { agentId: agent.id, text: 'Confirm the sidebar mockup', waits: 'user' });
  const invoice = await client.call('agents.open.add', { agentId: agent.id, text: 'Send the invoice to Marc' });
  expect(mockup.item).toMatchObject({ id: expect.stringMatching(/^[a-z2-9]{4}$/), state: 'waits user', text: 'Confirm the sidebar mockup' });
  expect((await client.call('agents.open.list', { agentId: agent.id, waiting: true })).items.map(item => item.id)).toEqual([mockup.item.id]);
  await expect(client.call('agents.open.update', { agentId: agent.id, id: 'zzzz', text: 'x' })).rejects.toThrow('no item zzzz');
  await client.call('agents.open.close', { agentId: agent.id, id: invoice.item.id, reason: 'sent on Friday' });
  expect(await client.call('agents.open.list', { agentId: agent.id })).toMatchObject({ exists: true, count: 1, waiting: 1 });
  const found = await client.call('agents.memory.recall', { agentId: agent.id, query: 'invoice marc' });
  expect(found.hits).toMatchObject([{ source: 'archive', snippet: expect.stringContaining(`closed [${invoice.item.id}] doing: Send the invoice to Marc`) }]);
});

test('entrusting a thread keeps the other mochis\' desks; archiving it ends the entrustment, as in the core', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const save = (name: string) => client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const ada = await save('Ada'), bob = await save('Bob');
  await client.call('agents.watch', { agentId: bob.id, watchThreadId: 't-trace', watched: true });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: ada.id });
  const desk = (await client.call('agents.snapshot', {})).watches.map(w => [w.agentId, w.origin]);
  expect(desk).toEqual(expect.arrayContaining([[bob.id, 'followed'], [ada.id, 'entrusted']]));
  await client.call('threads.archive', { threadId: 't-trace' });
  expect((await client.call('agents.snapshot', {})).entrusted).toEqual([]);
});

test('taking a thread back takes the grant in the fake as in the core: the watch it made goes, a historical project list keeps nothing', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const ada = await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const desk = async () => (await client.call('agents.snapshot', {})).watches.find(w => w.agentId === ada.id && w.threadId === 't-trace')?.origin ?? null;
  await client.call('agents.entrust', { threadId: 't-trace', agentId: ada.id });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: null });
  expect(await desk()).toBeNull();
  // A profile saved with the thread's project by an older client holds no projects: the watch goes all the same.
  const { projectId } = await client.call('threads.get', { threadId: 't-trace' });
  const current = (await client.call('agents.snapshot', {})).profiles.find(a => a.id === ada.id)!;
  const saved = await client.call('agents.profile.save', { id: ada.id, expectedRevision: current.revision, value: { ...current, projectIds: [projectId!] } });
  expect(saved.projectIds).toEqual([]);
  await client.call('agents.entrust', { threadId: 't-trace', agentId: ada.id });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: null });
  expect(await desk()).toBeNull();
});

test('in the fake as in the core, a watch the mochi had before an entrustment survives its end, and an archive ends it like a take-back', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const ada = await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const desk = async () => (await client.call('agents.snapshot', {})).watches.find(w => w.agentId === ada.id && w.threadId === 't-trace')?.origin ?? null;
  await client.call('agents.watch', { agentId: ada.id, watchThreadId: 't-trace', watched: true });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: ada.id });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: null });
  expect(await desk()).toBe('followed');
  await client.call('agents.watch', { agentId: ada.id, watchThreadId: 't-trace', watched: false });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: ada.id });
  await client.call('threads.archive', { threadId: 't-trace' });
  expect(await desk()).toBeNull();
});

test('a removed thread leaves every desk in the fake as in the core, whatever brought it there', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const save = (name: string) => client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const ada = await save('Ada'), bob = await save('Bob');
  await client.call('agents.watch', { agentId: ada.id, watchThreadId: 't-trace', watched: true });
  await client.call('agents.watch', { agentId: bob.id, watchThreadId: 't-trace', watched: true });
  await client.call('agents.entrust', { threadId: 't-trace', agentId: ada.id });
  await client.call('threads.remove', { threadId: 't-trace' });
  expect((await client.call('agents.snapshot', {})).watches.filter(w => w.threadId === 't-trace')).toEqual([]);
});

test('the demo has an agent at work on a live step, one waiting on a login and one at rest until its routine', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0, agentsDemo: true });
  const snapshot = await client.call('agents.snapshot', {});
  const by = (name: string) => { const agent = snapshot.profiles.find(p => p.name === name)!; return snapshot.status.find(s => s.agentId === agent.id)!; };
  expect(by('Nova')).toMatchObject({ state: 'working', activity: 'Run the UI tests' });
  expect(by('Iris').state).toBe('waiting');
  expect(by('Mira')).toMatchObject({ state: 'idle', nextWake: expect.objectContaining({ label: 'Evening review' }), unread: 1 });
  // Nova's routine carries a check, and its last occurrence found nothing new.
  expect(snapshot.routines.find(r => r.name === 'Release check')).toMatchObject({ check: expect.stringContaining('gh pr list'), lastOutcome: 'nothing' });
  const nova = snapshot.profiles.find(p => p.name === 'Nova')!;
  // Its desk holds every state a desk card has, the question answerable in place, and a thread of another machine.
  const desk = snapshot.watches.filter(w => w.agentId === nova.id);
  expect(desk.map(w => deskState(w)).sort()).toEqual(['idle', 'merged', 'needs-you', 'review', 'stalled', 'working']);
  expect(desk.find(w => w.state === 'needs-you')?.question?.options).toEqual(['Lucide', 'Phosphor']);
  expect(desk.find(w => w.pullRequest?.number === 482)?.pullRequest?.checks).toBe('failing');
  // Stop ends the live step as the core stops a turn.
  await client.call('turns.stop', { threadId: by('Nova').threadId! });
  await vi.waitFor(async () => expect((await client.call('agents.snapshot', {})).status.find(s => s.agentId === nova.id)!.state).toBe('idle'));
});

test('a move counts each machine separately, skips removed local watches and counts unnamed threads without listing them', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const thread = await client.call('threads.get', { threadId: 't-trace' });
  const agents = new FakeAgents(() => {}, {
    create: () => 't-mira', wake: () => { throw new Error('no wakes here'); },
    thread: id => id === thread.id ? thread : undefined,
  });
  const { agent } = agents.seedAgent({ name: 'Mira', domain: '', instructions: '', avatar: '', selection, status: 'active' }, 1);
  const watch = { agentId: agent.id, origin: 'followed', since: 2, stalledSince: null, pullRequest: null } as const;
  agents.seedWatch({ ...watch, threadId: 'removed', title: 'Gone' });
  agents.seedWatch({ ...watch, threadId: thread.id, coreId: 'remote', machine: 'Studio', title: 'Remote' });
  agents.seedWatch({ ...watch, threadId: 'unnamed', coreId: 'remote' });
  agents.call('agents.entrust', { agentId: agent.id, threadId: thread.id });
  expect(agents.call('agents.move.preview', { agentId: agent.id })).toMatchObject({
    left: { threads: 3 }, threadTitles: ['Remote', thread.title],
  });
  expect(agents.snapshot().watches.map(w => w.title).sort()).toEqual(['', 'Remote', thread.title].sort());
  agents.call('agents.watch', { agentId: agent.id, watchThreadId: thread.id, watched: false });
  expect(agents.call('agents.move.preview', { agentId: agent.id })).toMatchObject({
    left: { threads: 3 }, threadTitles: ['Remote', thread.title],
  });
  agents.call('agents.watch', { agentId: agent.id, watchThreadId: thread.id, machine: 'Studio', watched: false });
  expect(agents.call('agents.move.preview', { agentId: agent.id })).toMatchObject({
    left: { threads: 2 }, threadTitles: [thread.title],
  });
});

test('local watches preserve stalls during questions and follow the core desk state order', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const thread = await client.call('threads.get', { threadId: 't-trace' });
  const question = { id: 'choice', text: 'Which file?', options: ['A', 'B'] };
  let asking = true;
  const agents = new FakeAgents(() => {}, {
    create: () => 't-mira', wake: () => { throw new Error('no wakes here'); },
    thread: () => thread, waiting: () => asking, question: () => asking ? question : null,
  });
  const { agent } = agents.seedAgent({ name: 'Mira', domain: '', instructions: '', avatar: '', selection, status: 'active' }, 1);
  agents.seedWatch({ agentId: agent.id, threadId: thread.id, origin: 'followed', since: 2, stalledSince: 3, pullRequest: null });
  const watch = () => agents.snapshot().watches[0];
  thread.status = 'running';
  expect(watch()).toMatchObject({ state: 'needs-you', question, stalledSince: 3 });
  thread.status = 'queued';
  expect(watch()).toMatchObject({ state: 'needs-you', question, stalledSince: null });
  asking = false;
  thread.status = 'waiting';
  expect(watch()).toMatchObject({ state: 'working', question: null, stalledSince: 3 });
  thread.status = 'error';
  expect(watch()).toMatchObject({ state: 'failed', stalledSince: null });
  thread.archived = true;
  thread.doneAt = 0;
  expect(watch()).toMatchObject({ state: 'done' });
});

test('a remote watch distinguishes an unknown machine, a missing thread and an offline machine', async ({ createClient }) => {
  const desk = await createClient({ delayMs: 0, coreId: 'desk', coreName: 'Desk', publicUrl: 'https://desk.test' });
  const studio = await createClient({ delayMs: 0, coreId: 'remote', coreName: 'Studio', publicUrl: 'https://studio.test' });
  await desk.call('group.create', { name: 'Home' });
  await studio.call('group.join', { invite: (await desk.call('group.invite', {})).invite });
  const agent = await desk.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const watch = { agentId: agent.id, machine: 'Studio', watchThreadId: 't-trace', watched: true };
  await expect.soft(desk.call('agents.watch', { ...watch, machine: 'Missing' })).rejects.toThrow('agents.watch.machine: no machine Missing');
  await expect(desk.call('agents.watch', { ...watch, watchThreadId: 'gone' })).rejects.toThrow('watchThreadId: unknown thread gone');
  await desk.call('agents.watch', watch);
  studio.close();
  await expect.soft(desk.call('agents.watch', watch)).rejects.toThrow('agents.watch.machine: Studio');
  expect((await desk.call('agents.snapshot', {})).watches).toHaveLength(1);
  await desk.call('agents.watch', { ...watch, watched: false });
  expect((await desk.call('agents.snapshot', {})).watches).toHaveLength(0);
});

test('watching a remote thread twice keeps one distinct entry even when its id exists locally', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const thread = await client.call('threads.get', { threadId: 't-trace' });
  const runner = { create: () => 't-mira', wake: () => { throw new Error('no wakes here'); }, thread: () => thread };
  const peer = new FakeAgents(() => {}, { ...runner, thread: () => ({ ...thread, title: 'Remote' }) });
  const agents = new FakeAgents(() => {}, { ...runner, member: () => ({ name: 'Studio', coreId: 'remote', agents: peer, botMove: true, botMoveBrain: true }) });
  const { agent } = agents.seedAgent({ name: 'Mira', domain: '', instructions: '', avatar: '', selection, status: 'active' }, 1);
  const watch = { agentId: agent.id, watchThreadId: thread.id, watched: true };
  agents.call('agents.watch', watch);
  agents.call('agents.watch', { ...watch, machine: 'Studio' });
  agents.call('agents.watch', { ...watch, machine: 'remote' });
  expect(agents.snapshot().watches).toHaveLength(2);
  agents.call('agents.watch', { ...watch, watched: false });
  expect(agents.snapshot().watches).toMatchObject([{ title: 'Remote', coreId: 'remote', machine: 'Studio' }]);
  agents.call('agents.watch', { ...watch, machine: 'Studio', watched: false });
  expect(agents.snapshot().watches).toHaveLength(0);
});

test('an agent\'s own thread reads only its own agent', () => {
  const agents = new FakeAgents(() => {}, { create: (agent: AgentProfile) => `t-${agent.name}`, wake: () => { throw new Error('no wakes here'); } });
  const one = agents.seedAgent({ name: 'One', domain: '', instructions: '', avatar: '', selection, status: 'active' }, 1);
  agents.seedAgent({ name: 'Two', domain: '', instructions: '', avatar: '', selection, status: 'active' }, 2);
  expect(agents.snapshot(one.threadId).profiles.map(p => p.name)).toEqual(['One']);
  expect(agents.snapshot().profiles.map(p => p.name)).toEqual(['One', 'Two']);
});

test('a mochi that moves leaves nothing of its brain on the machine it left, its notebooks and open list included, as the core moves the folder out', () => {
  const noWake = () => { throw new Error('no wakes here'); };
  const there = new FakeAgents(() => {}, { create: (agent: AgentProfile) => `t-there-${agent.name}`, wake: noWake });
  const here = new FakeAgents(() => {}, { create: (agent: AgentProfile) => `t-${agent.name}`, wake: noWake, archive: () => {}, member: () => ({ coreId: 'core-there', name: 'There', botMove: true, botMoveBrain: true, agents: there }) });
  const { agent } = here.seedAgent({ name: 'Mira', domain: '', instructions: '', avatar: '', selection, status: 'paused' }, 1);
  here.call('agents.notebook.note', { agentId: agent.id, name: 'sources', text: 'Primary sources first.' });
  here.call('agents.open.add', { agentId: agent.id, text: 'Check the second edition.' });
  const done = here.call('agents.open.add', { agentId: agent.id, text: 'Order the first edition.' }) as { item: { id: string } };
  here.call('agents.open.close', { agentId: agent.id, id: done.item.id });
  here.call('agents.move', { agentId: agent.id, machine: 'core-there' });
  // Where the fake keeps them, read without the profile it no longer has.
  const left = here as unknown as { notebooks: FakeNotebooks; openItems: FakeOpenItems };
  expect(left.notebooks.recall(agent.id, { query: 'sources' }).hits).toEqual([]);
  expect(left.openItems.file(agent.id)).toBeUndefined();
  expect(left.openItems.archived(agent.id)).toEqual([]);
  // All of it went.
  const went = there as unknown as { notebooks: FakeNotebooks; openItems: FakeOpenItems };
  expect(went.notebooks.recall(agent.id, { query: 'sources' }).hits.map(hit => hit.where)).toEqual(['sources', 'sources']);
  expect(went.openItems.file(agent.id)).toContain('Check the second edition.');
  expect(went.openItems.archived(agent.id).join('\n')).toContain('Order the first edition.');
});

test('the fake core holds an agent to 50 routines, an 80-character name and a 4,000-character prompt, and narrows the desk', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0, agentsDemo: true });
  const all = (await client.call('agents.snapshot', {})).watches;
  expect(all.length).toBeGreaterThan(0);
  expect((await client.call('agents.snapshot', { desk: all[0]!.agentId })).watches).toEqual(all.filter(w => w.agentId === all[0]!.agentId));
  expect((await client.call('agents.snapshot', { desk: null })).watches).toEqual([]);
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  expect((await client.call('agents.snapshot', { desk: agent.id })).watches).toEqual([]);
  const routine = (name: string, prompt = 'Check the builds.') => client.call('agents.routine.save', { value: { agentId: agent.id, name, prompt, schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  await expect(routine('x'.repeat(81))).rejects.toThrow('name: expected 1 to 80 characters');
  await expect(routine('Long', 'x'.repeat(4001))).rejects.toThrow('prompt: expected 1 to 4000 characters');
  // A check is a command of 2,000 characters at most, kept trimmed; an empty one removes it.
  const checked = (check: string | null, from?: { id: string; revision: number }) => client.call('agents.routine.save', { ...(from ? { id: from.id, expectedRevision: from.revision } : {}), value: { agentId: agent.id, name: 'News', prompt: 'Triage.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null, check } });
  await expect(checked('x'.repeat(2001))).rejects.toThrow('check: expected at most 2000 characters');
  const news = await checked('  gh pr list  ');
  expect(news.check).toBe('gh pr list');
  expect((await checked('  ', news)).check).toBeNull();
  const once = await client.call('agents.routine.save', { value: { ...news, name: 'Once', schedule: { kind: 'once', at: Date.now() + 3_600_000 } } });
  await client.call('agents.routine.run', { routineId: once.id, requestId: 'spent-for-cap' });
  await vi.waitFor(async () => expect((await client.call('agents.snapshot', {})).routines.find(r => r.id === once.id)?.lastOutcome).toBe('done'));
  // Its morning brief is one of the 50.
  for (let i = 0; i < 48; i++) await routine(`Check ${i}`);
  await expect(routine('One more')).rejects.toThrow('the most an agent may hold is 50');
  // An edit of one it holds is no new routine.
  const first = (await client.call('agents.snapshot', {})).routines.find(r => r.agentId === agent.id && !r.builtin)!;
  await expect(client.call('agents.routine.save', { id: first.id, expectedRevision: first.revision, value: { ...first, name: 'Renamed' } })).resolves.toMatchObject({ name: 'Renamed' });
  const spent = (await client.call('agents.snapshot', {})).routines.find(r => r.id === once.id)!;
  const kept = await client.call('agents.routine.save', { id: spent.id, expectedRevision: spent.revision, value: { ...spent, name: 'Still done' } });
  const rearm = () => client.call('agents.routine.save', { id: kept.id, expectedRevision: kept.revision, value: { ...kept, schedule: { kind: 'once', at: Date.now() + 7_200_000 } } });
  await expect(rearm()).rejects.toThrow('the most an agent may hold is 50');
  await client.call('agents.routine.remove', { routineId: first.id });
  await expect(rearm()).resolves.toMatchObject({ lastScheduledAt: null });
});

test('the fake preserves a quiet streak on edits, ignores a supplied count and resets it when the check changes', () => {
  const agents = new FakeAgents(() => {}, { create: (agent: AgentProfile) => `t-${agent.name}`, wake: () => { throw new Error('no wakes here'); } });
  const { agent } = agents.seedAgent({ name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' }, 1);
  const value = { agentId: agent.id, name: 'Inbox', prompt: 'Check the inbox', schedule: { kind: 'interval' as const, everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null };
  const created = agents.call('agents.routine.save', { value: { ...value, quietRun: 99 } }) as AgentRoutine;
  expect(created.quietRun).toBe(0);
  const quiet = agents.seedRoutine({ ...value, quietRun: 3 });
  const edited = agents.call('agents.routine.save', { id: quiet.id, expectedRevision: quiet.revision, value: { ...quiet, quietRun: 99, name: 'Renamed' } }) as AgentRoutine;
  expect(edited.quietRun).toBe(3);
  const checked = agents.call('agents.routine.save', { id: edited.id, expectedRevision: edited.revision, value: { ...edited, check: 'echo news' } }) as AgentRoutine;
  expect(checked.quietRun).toBe(0);
});

test('a new conversation drops the mochi\'s session once its turn ends, marks the thread and keeps its routines', async ({ ready }) => {
  const { client } = await ready({ delayMs: 5 });
  const agent = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  const routine = await client.call('agents.routine.save', { value: { agentId: agent.id, name: 'Daily', prompt: 'Review the notes', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  const routines = (await client.call('agents.snapshot', {})).routines;
  expect(routines.map(r => r.id)).toContain(routine.id);
  const generation = (await client.call('threads.get', { threadId })).sessionGeneration ?? 0;
  const markers = (messages: Message[]) => messages.flatMap(m => m.parts.flatMap(p => p.type === 'text' && p.newConversation ? [p.newConversation] : []));
  await expect(client.call('agents.session.new', { agentId: agent.id, note: 'x'.repeat(4001) })).rejects.toMatchObject({ message: 'note: expected 0 to 4000 characters' });

  // Asked during a turn, by the mochi from its thread: nothing moves until the turn ends.
  await client.call('turns.start', { threadId, prompt: 'Wrap up.' });
  expect(await client.call('agents.session.new', { threadId, note: 'Next: the changelog.' })).toEqual({ agentId: agent.id, threadId, when: 'turn-end' });
  expect((await client.call('threads.get', { threadId })).sessionGeneration ?? 0).toBe(generation);
  await vi.waitFor(async () => expect(markers((await client.call('threads.get', { threadId })).messages)).toEqual([{ by: 'mochi', note: 'Next: the changelog.' }]));
  const after = await client.call('threads.get', { threadId });
  expect(after).toMatchObject({ sessionId: null, sessionGeneration: generation + 1 });
  expect((await client.call('agents.snapshot', {})).routines).toEqual(routines);

  // The mochi may not ask again so soon; the user may, and an idle thread goes at once.
  await expect(client.call('agents.session.new', { threadId })).rejects.toMatchObject({ data: { reason: 'too-soon' } });
  expect(await client.call('agents.session.new', { agentId: agent.id })).toEqual({ agentId: agent.id, threadId, when: 'done' });
  expect(markers((await client.call('threads.get', { threadId })).messages)).toEqual([{ by: 'mochi', note: 'Next: the changelog.' }, { by: 'user' }]);
});
