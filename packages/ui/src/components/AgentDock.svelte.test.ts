import { afterEach, expect, test, vi } from 'vitest';
import { mount, tick, unmount } from 'svelte';
import { workingChildren, type DelegatedAgent } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import AgentDock from './AgentDock.svelte';
import { confirm } from '../lib/confirm.svelte';
import { AgentsView } from '../lib/agents.svelte';
import { FakeAgents } from '../lib/fake-agents';
import { agentProgress } from '../lib/delegation-progress';

let component: ReturnType<typeof mount> | undefined;
let store: Store;
let client: FakeClient;
afterEach(async () => {
  if (component) await unmount(component, { outro: false });
  store?.detach();
  client?.close();
  document.body.innerHTML = '';
});

const line = () => document.querySelector<HTMLElement>('[data-testid=agent-dock]');
const label = () => document.querySelector('[data-testid=agent-dock-label]')?.textContent;
/** The names of those the line counts, in the tooltip of its marks. */
const names = () => (document.querySelector<HTMLElement>('[data-testid=agent-dock-names]')?.title ?? '').split(', ').filter(Boolean);
const marks = () => document.querySelectorAll('[data-testid=agent-dock-mark]').length;
const stop = () => document.querySelector<HTMLButtonElement>('[data-testid=agent-dock-stop]');

test('a subagent between turns stays visible through PR checks and the merge queue, then leaves', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  component = mount(AgentDock, { target: document.body, props: { store, threadId: 't-trace' } });
  // Two subagents, and the two steps at work of its workflow.
  await vi.waitFor(() => expect(line()?.dataset.count).toBe('4'));
  // The line is a live region: the clock in it is not announced each second.
  expect.soft(line()!.querySelector('[data-testid=agent-elapsed]')!.closest('[aria-live], [role=status]')!.getAttribute('aria-live')).toBe('off');
  const child = store.delegation!.agents.find(agent => agent.thread.id === 't-team-done')!;
  const counted = () => workingChildren([child.thread]).get('t-trace');
  child.thread.requestSince = Date.now() - 10_000;
  const seen = { checkedAt: Date.now(), head: 'abc1234', base: 'main', checks: { total: 1, running: 1, failed: 0 }, conflicting: false };
  child.thread.pullRequestWatches = [{ url: 'https://github.com/example/app/pull/7', repository: 'example/app', number: 7, since: Date.now(), paused: null, seen }];
  await tick();
  expect(names()).toContain(child.thread.title);
  expect(counted()).toMatchObject({ count: 1, since: child.thread.requestSince });
  expect(agentProgress(child)).toMatchObject({ active: true, status: 'background', finishedAt: null });
  const watch = child.thread.pullRequestWatches[0]!;
  watch.paused = { reason: 'unreachable', until: Date.now() + 60_000, message: 'Offline' };
  await tick();
  expect(names()).toContain(child.thread.title);
  expect(counted()?.count).toBe(1);
  child.thread.backgroundWait = { state: 'interrupted', for: 'tests', reason: 'core-restarted', at: Date.now() };
  await tick();
  expect(names()).not.toContain(child.thread.title);
  expect(counted()).toBeUndefined();
  expect(agentProgress(child).status).toBe('interrupted');
  child.thread.backgroundWait = null;
  watch.paused = null;
  watch.seen = { ...seen, checks: { ...seen.checks, running: 0 }, queue: { position: 1 } };
  await tick();
  expect(names()).toContain(child.thread.title);
  watch.seen.queue = null;
  await tick();
  expect(names()).not.toContain(child.thread.title);
  expect(counted()).toBeUndefined();
  expect(agentProgress(child).status).toBe('done');
});

test('a running workflow puts the waiting line up by name, and Stop stops it', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-native');
  const [run] = await client.call('workflows.list', { threadId: 't-trace' });
  component = mount(AgentDock, { target: document.body, props: { store, threadId: 't-native' } });
  await vi.waitFor(() => expect(store.workflowsThreadId).toBe('t-native'));
  await tick();
  expect(line()).toBeNull();

  store.workflows = [{ ...run!, rootThreadId: 't-native', status: 'running', createdAt: Date.now() - 62_000, nodes: [] }];
  await tick();
  expect(line()?.dataset.runs).toBe('1');
  // The only one is told by its name.
  expect(label()).toBe(run!.name);
  expect(names()).toEqual([run!.name]);
  const control = vi.spyOn(store, 'controlWorkflow').mockResolvedValue(true);
  // Stopping a run asks first, as the run's own Stop does: Cancel stops nothing.
  stop()!.click();
  await tick();
  expect(confirm.current?.title).toBe(`Stop "${run!.name}"?`);
  expect(document.activeElement).toBe(stop());
  confirm.answer(false);
  await tick();
  expect(control).not.toHaveBeenCalled();
  stop()!.click();
  await tick();
  confirm.answer(true);
  await vi.waitFor(() => expect(control).toHaveBeenCalledWith(expect.objectContaining({ id: run!.id }), 'stop'));

  // Finished, it no longer holds the conversation: the line leaves at once.
  store.workflows[0]!.status = 'done';
  await tick();
  expect(line()).toBeNull();
});

test('a memory pass another machine names leaves this machine\'s subagent of the same id on the line', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  const child = store.threads.find(thread => thread.id === 't-team-running')!;
  await store.open(child.parentThreadId!);
  component = mount(AgentDock, { target: document.body, props: { store, threadId: child.parentThreadId! } });
  const count = () => line()?.dataset.count;
  // The running child, the one waiting on its background run and the two steps of its workflow, each counted.
  await vi.waitFor(() => expect(count()).toBe('4'));
  // Another machine's snapshot: its agent's memory pass happens to carry the same thread id.
  const snapshot = new FakeAgents(() => {}).snapshot();
  const other = { client: { call: vi.fn().mockResolvedValue({ ...snapshot, status: [{ agentId: 'agt-elsewhere', threadId: 'elsewhere', state: 'idle', memory: { threadId: child.id, status: 'running', summary: null, at: 1 } }] }), on: () => () => {} } } as unknown as Store;
  const view = new AgentsView(other);
  try {
    await view.refresh();
    await tick();
    expect(count()).toBe('4');
    // Its running workflow is no fifth one.
    expect(names()).toHaveLength(4);
  } finally { view.close(); }
});

test('the work a thread waits on reads "Waiting on N" with its names, and Stop stops the subagents and the workflow', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  const parent = store.threads.find(thread => thread.id === 't-team-running')!.parentThreadId!;
  await store.open(parent);
  const props = $state({ store, threadId: parent, open: false });
  component = mount(AgentDock, { target: document.body, props });
  await vi.waitFor(() => expect(line()?.dataset.count).toBe('4'));
  // Two subagents and the two steps at work of the workflow it started.
  expect(line()?.dataset.runs).toBe('1');
  expect(label()).toBe('Waiting on 4 subagents');
  // Stop names its reach, and its tooltip that the agent itself goes on.
  expect(stop()?.textContent?.trim()).toBe('Stop all');
  expect(stop()?.title).toBe('Stops the subagents and workflows this conversation waits on. The agent itself is not stopped.');
  const titles = [...store.delegation!.agents.map(agent => agent.thread.title), ...store.workflowsOf(parent).flatMap(run => run.nodes.map(node => node.title))];
  // Every one of them by name in the tooltip, never a count alone.
  expect(names()).toHaveLength(4);
  for (const name of names()) expect(titles).toContain(name.split(' · ')[0]);
  // Without a strip to fold into, the line still offers the panel and Stop.
  expect(document.querySelector('[data-testid=agent-dock] [aria-expanded]')).toBeNull();
  expect([...document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-dock] button')].map(button => button.dataset.testid)).toEqual(['agent-dock-panel', 'agent-dock-stop']);

  const running = store.delegation!.agents.find(agent => agent.thread.id === 't-team-running')!;
  running.lastTurn!.execution = { ...running.thread, model: 'claude-opus-5-5', effort: null, sessionGeneration: 0, selectionVersion: 0 };
  const waiting = store.delegation!.agents.find(agent => agent.thread.id === 't-team-waiting')!;
  waiting.thread.model = null;
  waiting.thread.effort = null;
  props.open = true;
  await tick();
  // The workflow's steps have their own rows.
  const told = (what: string) => [...document.querySelectorAll('[data-testid=agent-dock-row]')].filter(row => [running, waiting].some(agent => agent.thread.title === row.getAttribute('title')))
    .flatMap(row => [...row.querySelectorAll<HTMLElement>(`[data-testid=agent-dock-${what}]`)]);
  expect(told('model').map(node => node.textContent)).toEqual(['Opus 5.5']);
  expect(told('effort').map(node => node.textContent)).toEqual(['Medium']);
  expect(told('effort').map(node => node.title)).toEqual(['Reasoning level: Medium']);

  // At the root, one call stops every subagent of the team.
  const stopAll = vi.spyOn(store, 'stopDelegatedAgent').mockResolvedValue();
  const control = vi.spyOn(store, 'controlWorkflow').mockResolvedValue(true);
  stop()!.click();
  await tick();
  confirm.answer(true);
  await vi.waitFor(() => expect(stopAll).toHaveBeenCalledTimes(1));
  expect(stopAll).toHaveBeenCalledWith();
  expect(control).toHaveBeenCalledWith(expect.objectContaining({ rootThreadId: parent }), 'stop');
  await vi.waitFor(() => expect(stop()?.disabled).toBe(false));

  // A subagent's own line counts what it sent, never itself or its siblings.
  props.threadId = 't-team-running';
  await vi.waitFor(() => expect(store.delegation?.rootThreadId).toBe(parent));
  await tick();
  expect(line()).toBeNull();
});

test('the line names its count and View in words, unfolds its rows over itself, and marks a child that waits on the user', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  const parent = store.threads.find(thread => thread.id === 't-team-running')!.parentThreadId!;
  await store.open(parent);
  const props = $state({ store, threadId: parent, open: false, ontoggle: () => { props.open = !props.open; } });
  component = mount(AgentDock, { target: document.body, props });
  await vi.waitFor(() => expect(line()?.dataset.count).toBe('4'));
  const fold = document.querySelector<HTMLButtonElement>('[data-testid=composer-foot-fold]')!;
  // Cut short on a narrow line, the count keeps its whole words in the tooltip.
  expect(fold.title).toBe('Waiting on 4 subagents · Show each one');
  const view = document.querySelector<HTMLButtonElement>('[data-testid=agent-dock-panel]')!;
  expect(view.textContent?.trim()).toBe('View subagents');
  store.delegation!.agents.find(agent => agent.thread.id === 't-team-waiting')!.needsInput = [{} as never];

  await tick();
  // Folded, the line says that one of them asks.
  expect(line()!.querySelector('[data-testid=agent-dock-asks]')!.getAttribute('aria-label')).toBe('Needs you');
  fold.click();
  await tick();
  const rows = document.querySelector<HTMLElement>('[data-testid=agent-dock-rows]')!;
  // Over the line: a second click on the same spot folds it rather than opening the row that took its place.
  expect(rows.compareDocumentPosition(line()!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  const asking = [...rows.querySelectorAll('[data-testid=agent-dock-row]')].filter(row => row.querySelector('[data-testid=agent-dock-asking]'));
  expect(asking.map(row => row.getAttribute('title'))).toEqual([store.delegation!.agents.find(agent => agent.thread.id === 't-team-waiting')!.thread.title]);
  expect(asking[0]!.querySelector('[data-testid=agent-dock-asking]')!.getAttribute('aria-label')).toBe('Needs you');
  fold.click();
  await tick();
  expect(document.querySelector('[data-testid=agent-dock-rows]')).toBeNull();
});

test('a command\'s own agent keeps the line up without a Stop that could never reach it', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-native');
  component = mount(AgentDock, { target: document.body, props: { store, threadId: 't-native' } });
  await vi.waitFor(() => expect(store.delegation?.nativeAgents.length).toBeGreaterThan(0));
  store.delegation!.nativeAgents = [{ id: 'cli-1', toolId: 'cli-1', name: 'Count the parser lines', status: 'running', startedAt: Date.now(), source: 'process' }];
  await tick();
  expect(label()).toBe('Count the parser lines');
  expect(names()).toEqual(['Count the parser lines']);
  expect(stop()).toBeNull();
  // A provider's own subagent runs inside the turn: Stop ends that turn.
  store.delegation!.nativeAgents = [{ id: 'native-1', toolId: 'native-1', name: 'Review parser boundaries', status: 'running', startedAt: Date.now() }];
  await tick();
  // It stops the turn and what runs in it: Stop says all.
  expect(stop()?.textContent?.trim()).toBe('Stop all');
  const turn = vi.spyOn(store, 'stop').mockResolvedValue();
  stop()!.click();
  await tick();
  expect(turn).toHaveBeenCalledTimes(1);
});

test('a workflow\'s steps count as subagents, the workflow does not, and the number is the badge\'s as they end one by one', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store();
  store.attach(client);
  await store.connect();
  const parent = store.threads.find(thread => thread.id === 't-team-running')!.parentThreadId!;
  await store.open(parent);
  const props = $state({ store, threadId: parent, open: false, ontoggle: () => { props.open = !props.open; } });
  component = mount(AgentDock, { target: document.body, props });
  await vi.waitFor(() => expect(store.workflowsOf(parent).length).toBeGreaterThan(0));
  const [sample] = store.delegation!.agents.filter(agent => agent.thread.id === 't-team-running');
  const child = (id: string, title: string) => ({ ...structuredClone($state.snapshot(sample!.thread)), id, title, parentThreadId: parent, status: 'running' as const, backgroundWait: null, openQuestions: 0, pullRequestWatches: [] });
  const loose = ['a', 'b', 'c', 'd'].map(id => child(`t-loose-${id}`, `Loose ${id}`));
  // Its turn ended on a command that will wake it: still at work, in a word of its own.
  const waits = { ...child('t-waits', 'Waits for the build'), status: 'idle' as const, backgroundWait: { state: 'waiting' as const, for: 'the build', since: Date.now() } };
  const stepRows = Array.from({ length: 7 }, (_, index) => child(`t-step-${index}`, `Step ${index}`));
  const run = structuredClone($state.snapshot(store.workflowsOf(parent)[0]!));
  const node = run.nodes[0]!;
  const instance = { ...node.instances[0]!, label: '', providerId: sample!.thread.providerId, status: 'running' as const, startedAt: Date.now(), finishedAt: null };
  store.workflows = [{
    ...run, name: 'Port the screens', status: 'running',
    nodes: stepRows.map((row, index) => ({ ...node, id: `n${index}`, title: row.title, after: [], status: 'running' as const, finishedAt: null, instances: [{ ...instance, key: `n${index}`, threadId: row.id }] }))
  }];
  store.delegation!.nativeAgents = [];
  store.delegation!.agents = [...loose, waits].map(thread => ({ ...structuredClone($state.snapshot(sample!)) as DelegatedAgent, thread: thread as DelegatedAgent['thread'], needsInput: [] }));
  const rows = new Map(stepRows.map(row => [row.id as string, row]));
  const rowOf = store.rowOf.bind(store);
  const state = $state({ at: 0 });
  vi.spyOn(store, 'rowOf').mockImplementation(id => (void state.at, rows.get(id)) ?? rowOf(id));
  state.at += 1;
  await tick();
  const badge = () => workingChildren([...store.delegation!.agents.map(agent => agent.thread), ...rows.values()]).get(parent)?.count;
  const same = (count: number) => { expect(badge()).toBe(count); expect(label()).toBe(`Waiting on ${count} subagents`); expect(line()?.dataset.count).toBe(String(count)); };
  same(12);
  // Twelve of one provider: one mark, never twelve.
  expect(marks()).toBe(1);

  document.querySelector<HTMLButtonElement>('[data-testid=composer-foot-fold]')!.click();
  await tick();
  const shown = [...document.querySelectorAll<HTMLElement>('[data-testid=agent-dock-row]')];
  expect(shown.map(row => row.title)).toEqual(['Port the screens', ...stepRows.map(row => row.title), ...loose.map(row => row.title), 'Waits for the build']);
  const state0 = (row: HTMLElement) => row.querySelector('[data-testid=agent-dock-state]')?.textContent;
  expect(state0(shown[0]!)).toBe('0 of 7 done');
  expect(state0(shown.at(-1)!)).toBe('Waiting');

  const end = async (index: number) => {
    rows.set(`t-step-${index}`, { ...rows.get(`t-step-${index}`)!, status: 'idle' as never });
    Object.assign(store.workflows[0]!.nodes[index]!, { status: 'done' });
    state.at += 1;
    await tick();
  };
  await end(0);
  same(11);
  expect(state0(document.querySelector('[data-testid=agent-dock-row]')!)).toBe('1 of 7 done');
  for (let index = 1; index < 7; index += 1) { await end(index); same(11 - index); }
});
