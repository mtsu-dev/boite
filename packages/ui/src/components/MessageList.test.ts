import { afterEach, beforeEach, expect, onTestFinished, vi } from 'vitest';
import { test } from '../test/fake-client';
import { flushSync, mount, unmount } from 'svelte';
import { DEFAULT_DELEGATION_CONFIG, type AgentLetter, type Message, type MessagePart, type Turn } from '@boite/contracts';
import { toggleTurn } from '../lib/agent-turns';
import { strings } from '../lib/strings';
import { setLocaleSetting } from '../lib/i18n.svelte';
import MessageList from './MessageList.svelte';
import JumpLatest from './JumpLatest.svelte';
import { OVERSCAN, slotClasses, windowStats } from '../lib/message-window';
import { TurnFileCache } from '../lib/turn-files';
import { turnProgressStats } from '../lib/turn-progress.svelte';
import { viewStats } from '../lib/inline-view';
import { findHits } from '../lib/find';
import type { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { RightPanelStore } from '../lib/right-panel.svelte';
import AgentMessagesSurface from './AgentMessagesSurface.svelte';
import { AgentsView, openAgent } from '../lib/agents.svelte';
import * as messageOrder from '../lib/message-order';
import { TimelineRows } from '../lib/timeline-rows';
import { reactive } from '../test/reactive.svelte';
import { threadList } from '../test/thread-list';

/**
 * jsdom has no layout, so the three numbers the window is computed from are
 * stubbed on the prototype: a 600 px viewport, a scroll height of the whole
 * estimated list, and a scrollTop that actually keeps what is written to it.
 * There is no ResizeObserver either, which is exactly the case where every
 * message is still worth its 80 px estimate.
 */
const VIEW_HEIGHT = 600;
const ESTIMATE = 80;

const tops = new WeakMap<Element, number>();
let scrollHeight = 0;

/**
 * What the component asked the layout for. The pin effect is the one thing that
 * reads `scrollHeight` and writes `scrollTop`, so these two count its runs, and
 * the bench below asserts a streaming answer does not run it once per token.
 */
const layout = { reads: 0, writes: 0 };

const original = {
  clientHeight: Object.getOwnPropertyDescriptor(Element.prototype, 'clientHeight'),
  scrollHeight: Object.getOwnPropertyDescriptor(Element.prototype, 'scrollHeight'),
  scrollTop: Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')
};

function stubLayout(total: number): void {
  scrollHeight = total;
  layout.reads = 0;
  layout.writes = 0;
  Object.defineProperty(Element.prototype, 'clientHeight', {
    configurable: true,
    get: () => VIEW_HEIGHT
  });
  Object.defineProperty(Element.prototype, 'scrollHeight', {
    configurable: true,
    get: () => {
      layout.reads += 1;
      return scrollHeight;
    }
  });
  Object.defineProperty(Element.prototype, 'scrollTop', {
    configurable: true,
    get(this: Element) {
      return tops.get(this) ?? 0;
    },
    set(this: Element, value: number) {
      layout.writes += 1;
      tops.set(this, value);
    }
  });
}

function restoreLayout(): void {
  for (const [name, descriptor] of Object.entries(original)) {
    if (descriptor) Object.defineProperty(Element.prototype, name, descriptor);
    else Reflect.deleteProperty(Element.prototype, name);
  }
}

let running: Record<string, unknown> | null = null;

test('the parent timeline keeps one grouped row per launch, its counts live, that unfolds on its subagents and opens one', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0, delegationDemo: true });
  owner.attach(client);
  await owner.connect();
  await owner.open('t-trace');
  await owner.loadDelegation();
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: 't-trace', messages: owner.openThread!.messages } });
  flushSync();
  // One row where they started, at work or not: three marks, "+1", how many and where they stand.
  const rows = document.querySelectorAll<HTMLButtonElement>('[data-testid=delegation-activity]');
  expect(rows).toHaveLength(1);
  const row = rows[0]!;
  expect(row.dataset.count).toBe('4');
  expect(row.querySelector('.heading')?.textContent).toBe('4 subagents');
  expect(row.querySelectorAll('.stack > .logo')).toHaveLength(3);
  expect(row.querySelector('.more')?.textContent).toBe('+1');
  // The one waiting on its background run still works; the interrupted one stopped, the word Activity uses.
  expect(row.querySelector('[data-testid=delegation-progress]')?.textContent).toBe('2 working, 1 done, 1 stopped');
  const settle = (id: string) => {
    const agent = owner.delegation!.agents.find(agent => agent.thread.id === id)!;
    agent.thread.status = 'idle';
    agent.thread.backgroundWait = null;
    agent.lastTurn!.status = 'done';
    agent.lastTurn!.finishedAt = agent.thread.createdAt + 60_000;
  };
  settle('t-team-waiting');
  settle('t-team-running');
  flushSync();
  expect(row.querySelector('[data-testid=delegation-progress]')?.textContent).toBe('3 done, 1 stopped');
  // A click unfolds it in place, one row per subagent with its state, and opens no panel.
  expect(row.getAttribute('aria-expanded')).toBe('false');
  row.click();
  flushSync();
  expect(row.getAttribute('aria-expanded')).toBe('true');
  expect(owner.panel.isOpen).toBe(false);
  const agents = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=delegation-agent]')];
  expect(agents.map(agent => agent.dataset.state).sort()).toEqual(['done', 'done', 'done', 'stopped']);
  // A subagent's row opens its own conversation.
  const child = agents.find(agent => agent.title === owner.delegation!.agents.find(agent => agent.thread.id === 't-team-done')!.thread.title)!;
  child.click();
  await vi.waitFor(() => expect(owner.openThread?.id).toBe('t-team-done'));
  // A child transcript must not claim that it launched its siblings.
  await unmount(running); running = null;
  await owner.loadDelegation();
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: 't-team-done', messages: owner.openThread!.messages } });
  flushSync();
  expect(document.querySelector('[data-testid=delegation-activity]')).toBeNull();
});

// The way back to the latest message lives in the strip above the composer;
// the list only says when it is needed.
let jumpHost: ReturnType<typeof mount> | null = null;
beforeEach(() => {
  // The class means are the page's: one test's measures would move the next one's estimates.
  slotClasses.clear();
  const target = document.createElement('div');
  document.body.appendChild(target);
  jumpHost = mount(JumpLatest, { target });
});

afterEach(async () => {
  if (running) await unmount(running, { outro: false });
  running = null;
  if (jumpHost) await unmount(jumpHost, { outro: false });
  jumpHost = null;
  restoreLayout();
  document.body.innerHTML = '';
});

test('one model label covers a turn split across text and separate attachments, which close the finished turn, and the next turn names its own model', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client);
  await owner.connect();
  await owner.open('t-trace');
  const thread = owner.openThread!;
  const first = thread.turns[0]!;
  first.execution = { ...thread, providerId: 'codex', accountId: 'a-codex', model: 'gpt-6.1-sol', sessionGeneration: 0, selectionVersion: 0 };
  thread.turns.push({ ...first, id: 'turn-next', execution: { ...first.execution, model: 'gpt-6-astra' } });
  const files = ['README.md', 'review-small.mp4', 'NOTES.md'].map((name, index): Message => ({
    id: `m-file-${index}`, threadId: thread.id, turnId: first.id, role: 'assistant', state: 'complete', createdAt: index * 2 + 1,
    parts: [{ type: 'file', name, mimeType: name.endsWith('.mp4') ? 'video/mp4' : 'text/markdown', data: 'ZmlsZQ==' }]
  }));
  // Published before, between and after what the agent wrote: the finished turn shows them under its last words.
  thread.messages = [
    files[0]!,
    { id: 'm-intro', threadId: thread.id, turnId: first.id, role: 'assistant', state: 'complete', createdAt: 2, parts: [{ type: 'text', text: 'Here are the files.' }] },
    files[1]!,
    { id: 'm-outro', threadId: thread.id, turnId: first.id, role: 'assistant', state: 'complete', createdAt: 4, parts: [{ type: 'text', text: 'That is all.' }] },
    files[2]!,
    { id: 'm-next', threadId: thread.id, turnId: 'turn-next', role: 'assistant', state: 'streaming', createdAt: 7, parts: [{ type: 'text', text: 'Next answer.\n\n' }] }
  ];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  const labels = [...document.querySelectorAll('[data-testid=message-model]')];
  expect(labels).toHaveLength(2);
  expect(labels[0]!.closest('[data-mid]')?.getAttribute('data-mid')).toBe('m-intro');
  expect(labels[1]!.textContent).toContain('gpt-6-astra');
  expect([...document.querySelectorAll('[data-mid^=m-]')].map(node => node.getAttribute('data-mid')))
    .toEqual(['m-intro', 'm-outro', 'm-file-0', 'm-file-1', 'm-file-2', 'm-next']);
  expect(document.querySelector('[data-mid=m-file-2]')?.querySelector('[data-testid=turn-summary]')).not.toBeNull();
});

test('an answer another model gave after a refusal is signed by that model and says so', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client);
  await owner.connect();
  await owner.open('t-trace');
  const thread = owner.openThread!;
  const turn = thread.turns[0]!;
  turn.execution = { ...thread, providerId: 'claude', accountId: 'a-claude-main', model: 'claude-fable-5-2', sessionGeneration: 0, selectionVersion: 0 };
  thread.messages = [{ id: 'm-fallback', threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: 1, parts: [
    { type: 'notice', notice: { kind: 'model_fallback', from: 'claude-fable-5-2', to: 'claude-opus-4-8' }, detail: 'model_refusal_fallback: claude-fable-5-2 to claude-opus-4-8; category cyber' },
    { type: 'text', text: 'The audit is done.' },
  ] }];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  expect(document.querySelector('[data-testid=notice-part]')?.textContent).toContain('Fable 5.2 refused this message under its safety filter, so it went to Opus 4.8');
  expect([...document.querySelectorAll('[data-testid=message-model]')].map(node => node.textContent?.trim())).toEqual(['Opus 4.8']);
});

/**
 * Nothing in this component touches the store unless a permission part is
 * rendered or the list is paged: `messagesBefore` null is a thread whose first
 * message is already loaded, which is every test but the paging ones.
 */
const store = {
  permissionRequests: {},
  answer: async () => {},
  messagesBefore: null,
  messagesAfter: null,
  messagePlacement: () => ({ first: null, gaps: new Map() }),
  loadingOlder: false,
  loadOlder: async () => 0,
  releaseOlder: () => 0,
  workflowsOf: () => [],
  // What the timeline's decision card counts: nothing waits here.
  ...threadList([]),
  pendingQuestions: [],
  pendingPermissions: [],
  pendingSecrets: [],
  subagentQuestions: () => []
} as unknown as Store;

test('a workflow the thread started is one grouped row from its start, that says where it stands and opens its graph, and a step shows none', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0, delegationDemo: true });
  owner.attach(client);
  try {
    await owner.connect();
    await owner.open('t-trace');
    await owner.loadWorkflows('t-trace');
    running = mount(MessageList, { target: document.body, props: { store: owner, threadId: 't-trace', messages: owner.openThread!.messages } });
    flushSync();
    const run = owner.workflowsOf('t-trace')[0]!;
    expect(run.status).toBe('running');
    // Running, it already has its row, where it began.
    const cards = document.querySelectorAll<HTMLButtonElement>('[data-testid=workflow-activity]');
    expect(cards).toHaveLength(1);
    expect(cards[0]!.querySelector('.heading')?.textContent).toBe('Review the parser');
    expect(cards[0]!.textContent).toContain('Running · 1 of 5 done');
    run.status = 'failed';
    flushSync();
    expect(cards[0]!.textContent).toContain('Failed · 1 of 5 done');
    expect(cards[0]!.querySelectorAll('.phases i')).toHaveLength(4);
    cards[0]!.click();
    flushSync();
    expect(owner.panel.active).toMatchObject({ kind: 'agents', runId: run.id });
    await unmount(running); running = null;
    const step = run.nodes.find(node => node.id === 'review')!.instances[1]!.threadId!;
    await owner.open(step);
    await owner.loadWorkflows(step);
    running = mount(MessageList, { target: document.body, props: { store: owner, threadId: step, messages: owner.openThread!.messages } });
    flushSync();
    expect(document.querySelector('[data-testid=workflow-activity]')).toBeNull();
  } finally { window.localStorage.clear(); }
});

test('the top fade is told the padding a sent prompt gets, so it stays at the header instead of crossing the prompt', () => {
  stubLayout(400);
  const messages: Message[] = [{ id: 'm-prompt', threadId: 't-short', turnId: 'turn-prompt', role: 'user', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'A long first prompt' }] }];
  const focused = { ...store, providerOf: () => undefined, promptFocus: { threadId: 't-short', turnId: 'turn-prompt', after: null } } as unknown as Store;
  running = mount(MessageList, { target: document.body, props: { store: focused, threadId: 't-short', messages } });
  flushSync();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  // A sent prompt is led down from the header by padding: the sticky fade stops at that padding and must be told the same number.
  expect(timeline.style.paddingTop).not.toBe('');
  expect(timeline.style.getPropertyValue('--scroll-edge-top')).toBe(timeline.style.paddingTop);
});

test('a receipt before turn.started keeps the prompt in place until the agent starts work', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const current = owner.openThread!;
  const threadId = current.id;
  const messages = reactive<Message[]>([]);
  stubLayout(VIEW_HEIGHT);
  vi.spyOn(owner, 'landedFrom').mockImplementation(id => id === 'receipt' ? 'local:pending' : undefined);
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId, messages } });
  flushSync();
  const prompt: Message = { id: 'local:pending', threadId, turnId: 'local:pending', role: 'user', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'Review the layout' }] };
  messages.push(prompt);
  flushSync();
  const room = () => document.querySelector('[data-testid=prompt-room]');
  expect(room()).not.toBeNull();
  messages[0] = { ...prompt, id: 'receipt', turnId: 'accepted' };
  flushSync();
  expect(room()).not.toBeNull();
  current.turns.push({ ...current.turns[0]!, id: 'accepted', status: 'queued' });
  flushSync();
  expect(room()).not.toBeNull();
  current.turns.at(-1)!.status = 'running';
  flushSync();
  expect(room()).not.toBeNull();
  messages.push({ ...prompt, role: 'assistant', id: 'work', turnId: 'accepted', parts: [{ type: 'thinking', text: 'Checking' }] });
  flushSync();
  expect(room()).toBeNull();
});

test('a prompt that begins by itself keeps the room its answer begins in, through its work, until the turn is over', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const current = owner.openThread!, threadId = current.id;
  const said = (id: string, turnId: string, role: Message['role'], type: 'text' | 'thinking' = 'text'): Message => ({ id, threadId, turnId, role, state: 'complete', createdAt: 1, parts: [{ type, text: id }] });
  const messages = reactive<Message[]>([said('first', 'turn-1', 'user'), said('answer', 'turn-1', 'assistant')]);
  stubLayout(VIEW_HEIGHT);
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId, messages } });
  flushSync();
  const room = () => document.querySelector('[data-testid=prompt-room]');
  // Opened on a finished turn, and a word added to the turn that runs: no prompt begins.
  expect(room()).toBeNull();
  messages.push(said('added', 'turn-1', 'user'));
  flushSync();
  expect(room()).toBeNull();
  current.turns.push({ ...current.turns[0]!, id: 'turn-2', status: 'running' });
  messages.push(said('queued', 'turn-2', 'user'));
  flushSync();
  expect(room()).not.toBeNull();
  messages.push(said('work', 'turn-2', 'assistant', 'thinking'));
  flushSync();
  expect(room()).not.toBeNull();
  current.turns.at(-1)!.status = 'done';
  flushSync();
  expect(room()).toBeNull();
});

test('a press inside a sent prompt\'s answer that already took the bottom keeps following it, as Allow once on a card under a long message', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const threadId = owner.openThread!.id;
  const messages: Message[] = [
    { id: 'm-prompt', threadId, turnId: 'turn-prompt', role: 'user', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: '[permission]' }] },
    ...Array.from({ length: 12 }, (_, at): Message => ({ id: `m-long-${at}`, threadId, turnId: 'turn-prompt', role: 'assistant', state: 'complete', createdAt: 2 + at, parts: [{ type: 'text', text: `Line ${at} of a long answer` }] })),
  ];
  stubLayout(messages.length * ESTIMATE);
  // The store's prompt focus, as Send sets it, without sending.
  const focus = reactive({ value: null as Store['promptFocus'] });
  const sent = new Proxy(owner, { get: (target, key) => {
    if (key === 'promptFocus') return focus.value;
    const value: unknown = Reflect.get(target, key, target);
    return typeof value === 'function' ? value.bind(target) : value;
  } });
  running = mount(MessageList, { target: document.body, props: { store: sent, threadId, messages } });
  const box = document.querySelector<HTMLDivElement>('[data-testid=timeline]')!;
  const frames = async () => { for (let frame = 0; frame < 4; frame += 1) { flushSync(); await new Promise(resolve => requestAnimationFrame(resolve)); } flushSync(); };
  await frames();
  box.scrollTop -= 800;
  box.dispatchEvent(new Event('scroll'));
  flushSync();
  expect(box.classList.contains('below')).toBe(true);
  // A local send returns to the live end, even when its long answer is already here.
  focus.value = { threadId, turnId: 'turn-prompt', after: null };
  await frames();
  expect(box.classList.contains('below')).toBe(false);
  expect(box.scrollTop).toBe(box.scrollHeight);
  // A button pressed in the answer (the card's Allow once) is no reader leaving the bottom.
  box.querySelector('[data-mid="m-long-11"]')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse', buttons: 1 }));
  window.dispatchEvent(new PointerEvent('pointerup', { pointerType: 'mouse' }));
  flushSync();
  expect(box.classList.contains('below')).toBe(false);
});

test('system coordination messages show their display text outside the user bubble', () => {
  stubLayout(200);
  const messages: Message[] = [{
    id: 'm-system', threadId: 't-short', turnId: 'turn-system', role: 'system', state: 'complete', createdAt: 1,
    parts: [{ type: 'text', text: 'Boite agent coordination. Internal delivery envelope', displayText: 'Agent coordination' }]
  }];
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-short', messages } });
  flushSync();
  expect(document.querySelector('[data-testid="message-system"]')?.getAttribute('aria-label')).toBe('System');
  expect(document.querySelector('[data-testid="message-system"]')?.textContent?.trim()).toBe('Agent coordination');
  expect(document.querySelector('[data-testid="message"]')?.textContent).toContain('Agent coordination');
  expect(document.querySelector('[data-testid="message"]')?.textContent).not.toContain('Internal delivery envelope');
  expect(document.querySelector('.bubble')).toBeNull();
});

// A finished thread drew its summary line and a second "Done · Worked for" line under it: one footer now, the resting turn's own line.
test('a finished thread ends on one footer, its last turn\'s summary at rest, a new conversation after it included', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const done = (id: string, at: number) => ({ ...thread.turns[0]!, id, startedAt: at, finishedAt: at + 120_000, status: 'done' as const });
  thread.turns = [done('turn-a', 1), done('turn-b', 200_000)];
  thread.memoryEvents = [];
  const message = (id: string, turnId: string, role: Message['role'], parts: MessagePart[]): Message => ({ id, threadId: thread.id, turnId, role, state: 'complete', createdAt: 1, parts });
  thread.messages = [
    message('m-ask', 'turn-a', 'user', [{ type: 'text', text: 'Check the welcome screen' }]),
    message('m-answer', 'turn-a', 'assistant', [{ type: 'text', text: 'It fits in three lines.' }]),
    message('m-next', 'turn-b', 'user', [{ type: 'text', text: 'Now the review' }]),
    message('m-read', 'turn-b', 'assistant', [{ type: 'text', text: 'Read [the guide](https://example.com/guide).' }]),
    message('m-reply', 'turn-b', 'assistant', [{ type: 'text', text: 'Reviewed.' }]),
    message('m-fresh', 'turn-b', 'system', [{ type: 'text', text: 'New conversation', newConversation: { by: 'user' } }]),
  ];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages, resting: 'turn-b' } });
  flushSync();
  const footers = [...document.querySelectorAll<HTMLElement>('[data-testid=turn-summary]')];
  expect(footers.map(footer => [footer.closest('article')?.getAttribute('data-turn'), footer.classList.contains('resting')])).toEqual([['turn-a', false], ['turn-b', true]]);
  expect(footers[1]!.querySelector('[data-testid=turn-elapsed]')?.textContent).toBe('Worked for 2m 00s');
  expect([...document.querySelectorAll('[data-testid=timeline] *')].filter(node => node.children.length === 0 && /Worked for/.test(node.textContent ?? ''))).toHaveLength(2);
  expect(document.querySelector('[data-testid=new-conversation-marker]')).not.toBeNull();
  // The keyboard on a link in the turn's first block brings the footer of its last block up, as the pointer does.
  const link = document.querySelector<HTMLElement>('[data-mid="m-read"] a')!;
  link.focus(); flushSync();
  expect(footers[1]!.classList.contains('pointed')).toBe(true);
  link.blur(); flushSync();
  expect(footers[1]!.classList.contains('pointed')).toBe(false);
});

test('cache pings are one quiet line between the turns they sit in, with no answer, summary or bubble', () => {
  stubLayout(400);
  const ping = (n: number) => ({ id: `turn-ping-${n}`, threadId: 't-short', status: 'done', queuedAt: n, startedAt: n, finishedAt: n, usage: null, error: null, execution: { operation: 'keepalive', automatic: true } });
  const messages: Message[] = [
    { id: 'm-answer', threadId: 't-short', turnId: 'turn-real', role: 'assistant', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'Agents started' }] },
    ...[2, 3].flatMap((n): Message[] => [
      { id: `m-ping-${n}`, threadId: 't-short', turnId: `turn-ping-${n}`, role: 'system', state: 'complete', createdAt: n * 10, parts: [{ type: 'text', text: 'Reply with the single word ok.', displayText: 'Prompt cache kept warm' }] },
      { id: `m-ok-${n}`, threadId: 't-short', turnId: `turn-ping-${n}`, role: 'assistant', state: 'complete', createdAt: n * 10 + 1, parts: [{ type: 'text', text: 'ok' }] },
    ]),
  ];
  const pinged = { ...store, openThread: { id: 't-short', turns: [ping(2), ping(3)], messages } } as unknown as Store;
  running = mount(MessageList, { target: document.body, props: { store: pinged, threadId: 't-short', messages } });
  flushSync();
  const markers = document.querySelectorAll('[data-testid="keepalive-marker"]');
  expect(markers).toHaveLength(1);
  expect(markers[0]!.textContent).toContain('Prompt cache kept warm 2 times');
  expect(document.querySelectorAll('[data-testid="message"]')).toHaveLength(2);
  expect(document.querySelector('[data-testid="timeline"]')?.textContent).not.toContain('ok');
  expect(document.querySelector('[data-testid="message-system"]')).toBeNull();
});

test('the turn that brings a council round back to its thread names it in the reader\'s language and opens its salon', async () => {
  await setLocaleSetting('fr');
  onTestFinished(() => setLocaleSetting('en'));
  stubLayout(400);
  const turn = { id: 'turn-round', threadId: 't-short', status: 'done', queuedAt: 2, startedAt: 2, finishedAt: 3, usage: null, error: null, execution: { operation: 'delegation', automatic: true } };
  const messages: Message[] = [
    { id: 'm-answer', threadId: 't-short', turnId: 'turn-real', role: 'assistant', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'Started the council' }] },
    { id: 'm-round', threadId: 't-short', turnId: 'turn-round', role: 'system', state: 'complete', createdAt: 20, parts: [{ type: 'text', text: 'Council cnl_1, round 1: the answers.', displayText: 'Council round 1: Review the plan', council: { councilId: 'cnl_1', topic: 'Review the plan', round: 1 } }] },
  ];
  const openCouncil = vi.fn();
  const council = { ...store, composerStates: {}, panel: { openCouncil }, openThread: { id: 't-short', cwd: '/work', turns: [turn], messages } } as unknown as Store;
  running = mount(MessageList, { target: document.body, props: { store: council, threadId: 't-short', messages } });
  flushSync();
  const marker = document.querySelector<HTMLElement>('[data-testid="wake-marker"]')!;
  expect(marker.textContent).toContain('Conseil, tour 1 : Review the plan');
  expect(marker.textContent).not.toContain('Council round');
  marker.querySelector<HTMLButtonElement>('[data-testid="wake-council-open"]')!.click();
  expect(openCouncil).toHaveBeenCalledWith('cnl_1', 'Review the plan');
});

test('an agent thread folds a finished turn\'s steps behind the time on its summary line and a quiet wake to one line, each opening on a click', async ({ ready }) => {
  const { store: owner } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(owner);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
  await openAgent(owner, mira.id);
  stubLayout(1200);
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: owner.openThread!.id, messages: owner.openThread!.messages } });
  flushSync();
  const timeline = () => document.querySelector('[data-testid="timeline"]')!.textContent ?? '';
  const folds = () => [...document.querySelectorAll<HTMLElement>('[data-testid="turn-fold"]')];
  // What it checked last had nothing to report, evening and CI alike: one line, with the count and what the last one said.
  const checks = folds().find(fold => fold.dataset.series === '5')!;
  expect(checks.textContent).toContain('Checked 5 times, last: Release builds green');
  expect(checks.querySelector('[data-testid="turn-fold-compaction"]')?.textContent).toBe('summarized 48.9K → 11.2K');
  expect(folds()).toHaveLength(2);
  checks.querySelector('button')!.click();
  flushSync();
  // Opened, each has its line again, its opening and its calls folded inside.
  const quiet = folds().find(fold => fold.dataset.kind === 'quiet' && fold.textContent?.includes('4 issues'))!;
  expect(quiet.textContent).toContain('Checked: 4 issues, 2 pull requests, nothing new');
  expect(quiet.textContent).not.toContain('Ran 2 commands');
  // The automatic compaction after each is a mark on its line, not a row of its own.
  expect(folds().filter(fold => fold.dataset.kind === 'quiet' && !fold.dataset.series).flatMap(fold => fold.querySelector('[data-testid="turn-fold-compaction"]')?.textContent ?? [])).toEqual(['summarized 51.1K → 10.8K', 'summarized 48.9K → 11.2K']);
  expect(document.querySelector('[data-testid="compaction-part"]')).toBeNull();
  expect(timeline()).not.toContain('Automatic compaction');
  expect(document.querySelector('[data-testid="wake-marker"]')).toBeNull();
  expect(timeline()).not.toContain('[quiet] 4 issues');
  expect(document.querySelectorAll('[data-testid="tool-group"], [data-testid="tool-card"]')).toHaveLength(0);
  const members = folds().filter(fold => !fold.dataset.series && fold.textContent?.includes('Release builds green'));
  expect(members).toHaveLength(4);
  members[1]!.querySelector('button')!.click();
  flushSync();
  expect(timeline()).toContain('Routine · Check CI');
  members[1]!.querySelector('button')!.click();
  flushSync();
  expect(timeline()).not.toContain('Routine · Check CI');
  // Its last memory pass is a mark on the summary line of the answer it followed, its summary in the tooltip.
  const pass = document.querySelector<HTMLElement>('[data-testid="memory-pass"]')!;
  expect(pass.title).toBe('Memory updated · Noted that the welcome screen fits in three lines on a phone.');
  expect(pass.closest('article')?.textContent).toContain('Noted in my memory');
  quiet.querySelector('button')!.click();
  flushSync();
  expect(document.querySelector('[data-testid="wake-marker"]')?.textContent).toContain('Routine · Evening review');
  // The mark is for the core: its words read without it.
  expect(timeline()).toContain('4 issues, 2 pull requests, nothing new');
  expect(timeline()).not.toContain('[quiet]');
  expect(document.querySelectorAll('[data-testid="tool-group"], [data-testid="tool-card"]').length).toBeGreaterThan(0);
  quiet.querySelector('button')!.click();
  checks.querySelector('button')!.click();
  flushSync();
  expect(folds()).toHaveLength(2);
  await unmount(running);

  // Nova's event turn: its four calls and the narration between them behind "Worked", its answer as its message.
  const nova = view.snapshot!.profiles.find(p => p.name === 'Nova')!;
  await openAgent(owner, nova.id);
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: owner.openThread!.id, messages: owner.openThread!.messages } });
  flushSync();
  // No row above the answer: the time on the line under it opens the steps, and says in its tooltip what they were.
  expect(folds().filter(fold => fold.dataset.kind === 'worked')).toHaveLength(0);
  const worked = [...document.querySelectorAll<HTMLElement>('[data-testid="turn-steps"]')];
  // Its answers are signed with its name, not the provider's.
  expect([...document.querySelectorAll('[data-testid="message-model"]')].map(node => node.textContent?.trim())).toContain('Nova');
  // With its face beside the name, grey at rest by the owner's rule: no colour until the pointer or a notice lights it.
  const signed = [...document.querySelectorAll('[data-testid="message-model"]')].find(node => node.textContent?.trim() === 'Nova')!;
  expect(signed.querySelector('[data-testid="message-bot"] .agent-avatar')?.hasAttribute('data-lit')).toBe(false);
  expect(timeline()).not.toMatch(/^Echo|\bEcho\b/);
  expect(worked).toHaveLength(3);
  expect(worked.map(button => button.title.split(' · ').at(-1))).toEqual(['Ran 2 commands', 'Ran 3 commands and read 1 file', 'Show the steps']);
  expect(worked[1]!.textContent).toMatch(/^Worked for 2m 0\ds/);
  expect(worked[1]!.closest('[data-testid="turn-summary"]')?.textContent).toMatch(/Worked for 2m 0\ds.*done/);
  expect(timeline()).toContain('The login fix opened PR #482');
  expect(timeline()).not.toContain('The e2e job fails; its log names the redirect test.');
  // The running turn shows the sentence it is on, and its line opens the calls.
  expect(timeline()).toContain('Checking the release branch first');
  expect(document.querySelectorAll('[data-testid="tool-group"], [data-testid="tool-card"]')).toHaveLength(0);
  worked[1]!.click();
  flushSync();
  expect(timeline()).toContain('The e2e job fails; its log names the redirect test.');
  expect(document.querySelectorAll<HTMLElement>('[data-testid="turn-steps"]')[1]?.getAttribute('aria-expanded')).toBe('true');
  document.querySelectorAll<HTMLElement>('[data-testid="turn-steps"]')[1]!.click();
  flushSync();
  expect(timeline()).not.toContain('The e2e job fails; its log names the redirect test.');
});

test('a line Boite writes on a wake turn stays a line of its own: only the prompt that opened the turn is its wake row', async ({ ready }) => {
  const { store: owner } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(owner);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(p => p.name === 'Nova')!;
  await openAgent(owner, nova.id);
  stubLayout(1200);
  const thread = owner.openThread!;
  const wake = thread.turns.findLast(turn => turn.execution?.operation === 'event' || turn.execution?.operation === 'routine')!;
  const opening = thread.messages.find(message => message.turnId === wake.id)!;
  // The runtime's notice lands on the thread's latest turn, here the wake turn.
  const notice: Message = { id: 'msg_budget_notice', threadId: thread.id, turnId: wake.id, role: 'system', parts: [{ type: 'text', text: 'Skipped routine: past the daily budget.' }], state: 'complete', createdAt: opening.createdAt + 1 };
  const messages = [...thread.messages.filter(message => message.turnId !== wake.id), opening, notice, ...thread.messages.filter(message => message.turnId === wake.id && message.id !== opening.id)];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages } });
  flushSync();
  const markers = [...document.querySelectorAll<HTMLElement>('[data-testid="wake-marker"]')];
  // The opening prompt is the wake row; the notice under it is not a second one.
  expect(markers.map(marker => marker.textContent?.includes('Skipped routine'))).toEqual([false]);
  expect(document.querySelector('[data-testid="timeline"]')!.textContent).toContain('Skipped routine: past the daily budget.');
});

test.for([false, true])('the outline rail is left of the bubbles on a desktop and not drawn on a phone (phone: %s)', async (phone, { createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client);
  await owner.connect();
  stubLayout(400);
  const query = vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), {
    media, matches: phone && media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {}
  }));
  onTestFinished(() => query.mockRestore());
  const messages: Message[] = ['first', 'second'].map((text, index) => ({
    id: `m-${text}`, threadId: 't-trace', turnId: `turn-${index}`, role: 'user', state: 'complete', createdAt: index,
    parts: [{ type: 'text', text }]
  }));
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: 't-trace', messages } });
  flushSync();
  expect(document.querySelectorAll('[data-testid=message]')).toHaveLength(2);
  expect(document.querySelector('[data-testid=message-outline]') !== null).toBe(!phone);
});

test('agent exchange summaries retain chronology without exposing their letters or delivery envelopes', () => {
  stubLayout(400);
  const messages: Message[] = [
    { id: 'm-before', threadId: 't-short', turnId: 'turn-before', role: 'assistant', state: 'complete', createdAt: 10, parts: [{ type: 'text', text: 'Before coordination' }] },
    { id: 'm-envelope', threadId: 't-short', turnId: 'turn-envelope', role: 'system', state: 'complete', createdAt: 21, parts: [{ type: 'text', text: 'Boite agent coordination. Agent messages (JSON data):\n[{"id":"letter-in"}]', displayText: 'Agent coordination' }] },
    { id: 'm-after', threadId: 't-short', turnId: 'turn-after', role: 'assistant', state: 'complete', createdAt: 30, parts: [{ type: 'text', text: 'After coordination' }] }
  ];
  const letters: AgentLetter[] = [
    {
      id: 'letter-in',
      from: { coreId: 'core-build', threadId: 't-deploy', title: 'Deployment agent', machine: 'Build PC', resources: '', status: 'idle', mode: 'team' },
      to: { coreId: 'core-local', threadId: 't-short' }, toTitle: 'Current agent', text: 'Wait before restart.', replyTo: null,
      createdAt: 20, expiresAt: 1000, status: 'received', error: 'Awaiting provider turn trn_internal'
    },
    {
      id: 'letter-out',
      from: { coreId: 'core-local', threadId: 't-short', title: 'Current agent', machine: 'This PC', resources: '', status: 'idle', mode: 'team' },
      to: { coreId: 'core-build', threadId: 't-deploy' }, toTitle: 'Deployment agent', text: 'Restart postponed.', replyTo: 'letter-in',
      createdAt: 40, expiresAt: 1000, status: 'delivered', error: null
    }
  ];
  const coordinated = {
    ...store,
    coordination: {
      self: { coreId: 'core-local', threadId: 't-short' },
      config: { mode: 'team', resources: '', remote: true, paused: false },
      messages: letters, sent: 1, sendLimit: null, wakes: 0, wakeLimit: null
    }
  } as unknown as Store;

  running = mount(MessageList, { target: document.body, props: { store: coordinated, threadId: 't-short', messages } });
  flushSync();

  const rows = articles().map(node => node.textContent ?? '');
  expect(rows).toHaveLength(4);
  expect(rows[0]).toContain('Before coordination');
  // Each exchange stays where it happened, as a row of the discussion with its last words.
  expect(rows[1]).toContain('Deployment agent');
  expect(rows[1]).toContain('Wait before restart.');
  expect(rows[2]).toContain('After coordination');
  expect(rows[3]).toContain('Deployment agent');
  expect(rows[3]).toContain('Restart postponed.');
  const exchanges = [...document.querySelectorAll<HTMLElement>('[data-testid=agent-discussion-row]')];
  expect(exchanges.map(node => node.dataset.peer)).toEqual(['core-build/t-deploy', 'core-build/t-deploy']);
  // Each row says which way it went: received on the right in the accent, sent on this agent's side.
  expect(exchanges.map(node => [node.dataset.way, node.querySelector('[data-testid=agent-discussion-way]')?.textContent?.trim()]))
    .toEqual([['in', 'Received from'], ['out', 'Sent to']]);
  expect(document.body.textContent).not.toContain('Boite agent coordination');
  expect(document.body.textContent).not.toContain('Awaiting provider turn');
});

test('a completed mail-only turn keeps its footer below received and forwarded messages', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const first = { ...thread.turns[0]!, startedAt: 1, finishedAt: 15, status: 'done' as const };
  const next = { ...first, id: 'turn-mail-only', startedAt: 20, finishedAt: 30 };
  const last = { ...first, id: 'turn-next-mail-only', startedAt: 40, finishedAt: 50 };
  thread.memoryEvents = [];
  thread.turns = [first, next, last];
  thread.messages = [
    { id: 'before-mail', threadId: thread.id, turnId: first.id, role: 'assistant', state: 'complete', createdAt: 10, parts: [{ type: 'text', text: 'Previous answer' }] },
    { id: 'hidden-mail', threadId: thread.id, turnId: next.id, role: 'system', state: 'complete', createdAt: 20,
      parts: [{ type: 'text', text: 'Boite agent coordination. Agent messages (JSON data):\n[{"id":"received-mail"},{"id":"received-batch-mail"}]' }] },
    { id: 'hidden-next-mail', threadId: thread.id, turnId: last.id, role: 'system', state: 'complete', createdAt: 40,
      parts: [{ type: 'text', text: 'Boite agent coordination. Agent messages (JSON data):\n[{"id":"next-received-mail"}]' }] }
  ];
  const self = { coreId: 'core-local', threadId: thread.id };
  const peer = { coreId: 'core-peer', threadId: 'peer' };
  const incoming: AgentLetter = { id: 'received-mail', from: { ...peer, title: 'Peer', machine: 'Peer PC', resources: '', status: 'idle', mode: 'brief' },
    to: self, toTitle: thread.title, text: 'Update', replyTo: null, createdAt: 19, expiresAt: 1000, status: 'delivered', error: null };
  owner.coordination = { self, config: { mode: 'brief', resources: '', remote: true, paused: false },
    messages: [incoming, { ...incoming, id: 'received-batch-mail', createdAt: 19 },
      { ...incoming, id: 'forwarded-mail', from: { ...incoming.from, ...self }, to: peer, createdAt: 25 },
      { ...incoming, id: 'next-received-mail', createdAt: 35 }], sent: 1, sendLimit: null, wakes: 0, wakeLimit: null };
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  const footers = [...document.querySelectorAll('[data-testid=turn-summary]')];
  expect(footers).toHaveLength(3);
  expect(footers[1]!.getAttribute('data-status')).toBe('done');
  const groups = [...document.querySelectorAll('[data-testid=agent-message-group]')];
  expect(groups).toHaveLength(2);
  const group = groups[0]!;
  const discussion = group.querySelector<HTMLElement>('[data-testid=agent-discussion-row]')!;
  expect(group.querySelectorAll('[data-testid=agent-discussion-row]')).toHaveLength(1);
  expect(discussion.dataset).toMatchObject({ peer: 'core-peer/peer', count: '3', way: 'both' });
  expect(discussion.querySelector('[data-testid=agent-discussion-title]')?.textContent).toBe('Peer');
  expect(discussion.querySelector('.counts')?.textContent?.replace(/\s/g, '')).toBe('12');
  expect(group.compareDocumentPosition(footers[1]!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(groups[1]!.compareDocumentPosition(footers[2]!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(document.body.textContent).not.toContain('Boite agent coordination');
});

test('the footer follows outgoing mail at the end of an ordinary answer', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const turn = { ...thread.turns[0]!, startedAt: 1, finishedAt: 30, status: 'done' as const };
  thread.turns = [turn];
  thread.memoryEvents = [];
  thread.messages = [{ id: 'msg-answer-with-mail', threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: 20, parts: [{ type: 'text', text: 'Answer before sending' }] }];
  const self = { coreId: 'core-local', threadId: thread.id };
  owner.coordination = { self, config: { mode: 'brief', resources: '', remote: true, paused: false }, messages: [{
    id: 'tail-mail', from: { ...self, title: thread.title, machine: 'This PC', resources: '', status: 'idle', mode: 'brief' },
    to: { coreId: 'core-peer', threadId: 'peer' }, toTitle: 'Peer', text: 'Result forwarded', replyTo: null,
    createdAt: 20, expiresAt: 1000, status: 'delivered', error: null
  }], sent: 1, sendLimit: null, wakes: 0, wakeLimit: null };
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  const footer = document.querySelector('[data-testid=turn-summary]')!;
  const group = document.querySelector('[data-testid=agent-message-group]')!;
  expect(articles().map(node => node.getAttribute('data-mid'))).toEqual(['msg-answer-with-mail', 'coordination:tail-mail']);
  expect(document.querySelectorAll('[data-testid=turn-summary]')).toHaveLength(1);
  expect(group.compareDocumentPosition(footer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test('a contact request sits where the thread asked, and a letter only sent to a contact still carries its chip', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const turn = { ...thread.turns[0]!, startedAt: 1, finishedAt: 60, status: 'done' as const };
  thread.turns = [turn];
  thread.memoryEvents = [];
  thread.messages = [
    { id: 'msg-before-ask', threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: 10, parts: [{ type: 'text', text: 'Asking the Contacts mochi' }] },
    { id: 'msg-after-ask', threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: 40, parts: [{ type: 'text', text: 'Wrote to the thread it named' }] }
  ];
  const self = { coreId: 'core-local', threadId: thread.id };
  const from = { ...self, title: thread.title, machine: 'This PC', resources: '', status: 'idle' as const, mode: 'brief' as const };
  owner.coordination = { self, config: { mode: 'brief', resources: '', remote: true, paused: false }, messages: [{
    id: 'sent-to-contact', from, to: { coreId: 'core-chris', threadId: 'chris-loader' }, toTitle: 'Harden the loader', text: 'Do you refuse a roots entry outside the directory?', replyTo: null,
    createdAt: 45, expiresAt: 1000, status: 'delivered', error: null, contact: { coreId: 'core-chris', name: 'Chris' }
  }], sent: 1, sendLimit: null, wakes: 0, wakeLimit: null, requests: [{
    id: 'r-ask', direction: 'out', coreId: 'core-chris', contact: 'Chris', from, text: 'Someone who knows the website loader', createdAt: 20, forwardedAt: 25, status: 'pending'
  }] };
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  expect(shownIds()).toEqual(['msg-before-ask', 'contact-request:out:r-ask', 'msg-after-ask', 'coordination:sent-to-contact']);
  const ask = document.querySelector<HTMLElement>('[data-testid=contact-ask-row]')!;
  expect(ask.dataset).toMatchObject({ role: 'asked', state: 'sent', request: 'r-ask' });
  const discussion = document.querySelector('[data-testid=agent-discussion-row]')!;
  expect(discussion.querySelector('[data-testid=agent-remote-chip]')?.textContent?.trim()).toBe('Chris');
});

test('a call finished in the running turn rereads only that turn files, never a finished one', async ({ createStore }) => {
  window.localStorage.clear();
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const done = { ...thread.turns[0]!, startedAt: 1, finishedAt: 15, status: 'done' as const };
  const live = { ...done, id: 'turn-live', startedAt: 20, finishedAt: null, status: 'running' as const };
  const write = (path: string) => ({ type: 'tool' as const, toolId: path, name: 'Write', input: { file_path: path, content: 'x' }, output: null, status: 'done' as const });
  thread.memoryEvents = [];
  thread.turns = [done, live];
  thread.messages = [
    { id: 'answer-done', threadId: thread.id, turnId: done.id, role: 'assistant', state: 'complete', createdAt: 10, parts: [write('a.ts')] },
    { id: 'answer-live', threadId: thread.id, turnId: live.id, role: 'assistant', state: 'streaming', createdAt: 20, parts: [write('b.ts')] }
  ];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  // The files line loads on demand (TurnFilesLoader.svelte): a busy runner can take past the default second to import it.
  await vi.waitFor(() => expect(document.querySelectorAll('[data-testid=turn-files]')).toHaveLength(2), { timeout: 5_000 });
  const read = vi.spyOn(TurnFileCache.prototype, 'read');
  onTestFinished(() => read.mockRestore());
  thread.messages[1]!.parts.push(write('c.ts'));
  flushSync();
  expect(read.mock.calls.map(call => call[0])).toEqual([live.id]);
});

test("a turn's change count sits on the line that says how long it worked, and on the tool line of its last change once the steps show", async ({ createStore }) => {
  window.localStorage.clear();
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const done = { ...thread.turns[0]!, startedAt: 1, finishedAt: 15, status: 'done' as const };
  const read = { type: 'tool' as const, toolId: 'read', name: 'Read', input: { file_path: 'a.ts' }, output: 'x', status: 'done' as const };
  const write = { type: 'tool' as const, toolId: 'write', name: 'Write', input: { file_path: 'b.ts', content: 'one\ntwo' }, output: null, status: 'done' as const };
  thread.memoryEvents = [];
  thread.turns = [done];
  thread.messages = [{ id: 'answer', threadId: thread.id, turnId: done.id, role: 'assistant', state: 'complete', createdAt: 10, parts: [read, write, { type: 'text', text: 'Wrote b.ts.' }] }];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=turn-files]')).not.toBeNull(), { timeout: 5_000 });
  // At rest, one line under the answer: the time and what the turn changed.
  const summary = document.querySelector<HTMLElement>('[data-testid=turn-summary]')!;
  expect(document.querySelector('[data-testid=tool-group]')).toBeNull();
  expect(document.querySelectorAll('[data-testid=turn-files]')).toHaveLength(1);
  expect(summary.querySelector('[data-testid=turn-files-toggle]')?.textContent?.trim()).toBe('1 file, +2');
  summary.querySelector<HTMLButtonElement>('[data-testid=turn-steps]')!.click();
  onTestFinished(() => toggleTurn(done.id));
  await vi.waitFor(() => expect(document.querySelector('[data-testid=tool-group] [data-testid=turn-files]')).not.toBeNull(), { timeout: 5_000 });
  // One row: the run's line says what was done and carries the lines it added; no "Changed files" title repeats it.
  const line = document.querySelector('[data-testid=tool-group] [data-testid=turn-files]')!;
  expect(line).not.toBeNull();
  expect(document.querySelectorAll('[data-testid=turn-files]')).toHaveLength(1);
  expect(document.querySelector('[data-testid=tool-group-label]')?.textContent).toBe('Read 1 file and changed 1 file');
  expect(line.querySelector('[data-testid=turn-files-toggle]')?.textContent?.trim()).toBe('+2');
  expect(line.querySelector<HTMLElement>('[data-testid=turn-files-toggle]')?.title).toBe('Changed files: 1 file, +2');
});

test('delegation mail opens its messages tab with local family identity, without duplicating coordination mail', async () => {
  stubLayout(200);
  const letter: AgentLetter = {
    id: 'delegation-user', origin: 'user',
    from: { coreId: 'local', threadId: 't-short', title: 'Parent', machine: 'Boite', resources: '', status: 'idle', mode: 'team' },
    to: { coreId: 'local', threadId: 't-child' }, toTitle: 'Reviewer', text: 'Check the parser.', replyTo: null,
    createdAt: 20, expiresAt: 1000, status: 'received', error: null
  };
  const coordinated = {
    ...store,
    openThread: { id: 't-short', turns: [] },
    accountOf: () => undefined,
    panel: new RightPanelStore().for('t-short'),
    loadCoordination: vi.fn(),
    ...threadList([{ id: 't-child' as never, projectId: 'p-team' as never }]),
    projects: [{ id: 'p-team', name: 'Review project' }],
    coordination: {
      self: { coreId: 'real-core-id', threadId: 't-short' },
      config: { mode: 'off', resources: '', remote: false, paused: false }, messages: [letter], sent: 0, sendLimit: 0, wakes: 0, wakeLimit: 0
    },
    delegation: {
      rootThreadId: 't-short', config: DEFAULT_DELEGATION_CONFIG, agents: [], messages: [letter], turnsUsed: 0,
      usage: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: 0 }
    }
  } as unknown as Store;

  running = mount(MessageList, { target: document.body, props: { store: coordinated, threadId: 't-short', messages: [] } });
  flushSync();
  expect(document.querySelectorAll('[data-testid=agent-discussion-row]')).toHaveLength(1);
  const discussion = document.querySelector<HTMLButtonElement>('[data-testid=agent-discussion-row]')!;
  expect(discussion.dataset.peer).toBe('here/t-child');
  expect(discussion.querySelector('[data-testid=agent-discussion-title]')?.textContent).toBe('Reviewer');
  expect(discussion.querySelector('[data-testid=agent-discussion-preview]')?.textContent).toContain('Check the parser.');
  discussion.click();
  expect(coordinated.panel.active).toMatchObject({ kind: 'messages', peer: 'here/t-child', letterId: letter.id });
  await unmount(running); running = null;
  running = mount(AgentMessagesSurface, { target: document.body, props: { store: coordinated, surface: coordinated.panel.active!, panel: coordinated.panel } });
  flushSync();
  const row = document.querySelector('[data-letter-id="delegation-user"]');
  expect(row?.getAttribute('data-direction')).toBe('outgoing');
  // The user typed it: the user's side, under the user's name.
  expect(row?.classList.contains('right')).toBe(true);
  expect(row?.querySelector('.label')?.textContent).toBe('You');
  expect(document.querySelector('[data-testid=agent-discussion-where]')?.textContent).toBe('Review project');
  expect(row?.querySelector('[data-testid=agent-letter-status] svg.lucide-check-check')).not.toBeNull();
  const open = vi.spyOn(workspace, 'openAgentThread').mockResolvedValue();
  try {
    document.querySelector<HTMLButtonElement>('[data-testid=agent-letter-open]')?.click();
    expect(open).toHaveBeenCalledWith(coordinated, { coreId: 'local', threadId: 't-short' }, letter.to);
  } finally { open.mockRestore(); }
});

test('a burst of 33 agent messages stays in two counters as new mail arrives, and user messages split bursts', async ({ ready }) => {
  stubLayout(400);
  const { store: owner } = await ready({ delayMs: 0 });
  await owner.open('t-trace');
  const thread = owner.openThread!;
  thread.memoryEvents = [];
  thread.messages = [
    { id: 'before', threadId: thread.id, turnId: 'before', role: 'assistant', state: 'complete', createdAt: 10, parts: [{ type: 'text', text: 'Work begins.' }] },
    { id: 'divider', threadId: thread.id, turnId: 'divider', role: 'user', state: 'complete', createdAt: 50, parts: [{ type: 'text', text: 'Continue with the deployment.' }] }
  ];
  const self = { coreId: 'core-local', threadId: thread.id };
  const peer = { coreId: 'core-remote', threadId: 'remote-agent' };
  const letters: AgentLetter[] = Array.from({ length: 33 }, (_, index) => ({
    id: `burst-${index}`, from: { ...(index < 13 ? self : peer), title: 'Agent', machine: 'PC', resources: '', status: 'idle', mode: 'brief' },
    to: index < 13 ? peer : self, toTitle: 'Agent', text: `Private exchange ${index}`, replyTo: null,
    createdAt: 20 + index / 10, expiresAt: 1000, status: index === 0 ? 'rejected' : 'delivered', error: index === 0 ? 'Recipient unavailable' : null
  }));
  owner.coordination = { self, config: { mode: 'brief', resources: '', remote: true, paused: false }, messages: letters, sent: 13, sendLimit: null, wakes: 0, wakeLimit: null };
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages } });
  flushSync();
  const group = document.querySelector('[data-testid=agent-message-group]')!;
  // Both directions with one agent are one discussion: its counts, its last words.
  const row = () => group.querySelector<HTMLElement>('[data-testid=agent-discussion-row]')!;
  expect(group.querySelectorAll('[data-testid=agent-discussion-row]')).toHaveLength(1);
  expect(row().dataset).toMatchObject({ peer: 'core-remote/remote-agent', count: '33' });
  expect(row().querySelector('.counts')?.textContent?.replace(/\s/g, '')).toBe('1320');
  expect(row().querySelector('[data-testid=agent-discussion-title]')?.textContent).toBe('Agent');
  expect(row().querySelector('[data-testid=agent-discussion-preview]')?.textContent).toContain('Private exchange 32');
  expect(group.textContent).not.toContain('attention');
  expect(document.body.textContent).not.toContain('Private exchange 31');
  expect(document.querySelectorAll('[data-testid=agent-message-group]')).toHaveLength(1);
  expect(articles()).toHaveLength(3);
  owner.coordination!.messages.push({ ...letters[32]!, id: 'extra', createdAt: 24 });
  flushSync();
  expect(document.querySelector('[data-testid=agent-message-group]')).toBe(group);
  expect(row().dataset.count).toBe('34');
  expect(row().querySelector('.counts')?.textContent?.replace(/\s/g, '')).toBe('1321');
  row().click();
  expect(owner.panel.active).toMatchObject({ kind: 'messages', peer: 'core-remote/remote-agent', letterId: 'burst-0' });
  owner.coordination!.messages.push({ ...letters[32]!, id: 'after-prompt', createdAt: 60 });
  flushSync();
  expect(document.querySelectorAll('[data-testid=agent-message-group]')).toHaveLength(2);
  expect(articles().map(article => article.textContent)).toEqual([
    expect.stringContaining('Work begins.'), expect.stringContaining('Agent'),
    expect.stringContaining('Continue with the deployment.'), expect.stringContaining('Agent')
  ]);
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=agent-discussion-row]')].map(node => node.dataset.count)).toEqual(['34', '1']);
});

/** A store whose thread still has older messages behind the window. */
function pagedStore(overrides: Partial<Record<string, unknown>> = {}): {
  store: Store;
  calls: () => number;
} {
  let calls = 0;
  // The real store flips `loadingOlder` for the length of the call and never
  // starts a second one; a page that never resolves is what holds it open here.
  const paged: Record<string, unknown> = {
    ...threadList([]), pendingQuestions: [], pendingPermissions: [], pendingSecrets: [], subagentQuestions: () => [],
    permissionRequests: {},
    answer: async () => {},
    messagesBefore: 'm-before',
    loadingOlder: false,
    loadOlder: (): Promise<number> => {
      calls += 1;
      paged['loadingOlder'] = true;
      return new Promise<number>(() => {});
    },
    releaseOlder: () => 0,
    workflowsOf: () => [],
    ...overrides
  };
  return { store: paged as unknown as Store, calls: () => calls };
}

function thread(count: number): Message[] {
  const messages: Message[] = [];
  for (let index = 0; index < count; index += 1) {
    messages.push({
      id: `m-${index}`,
      threadId: 't-long',
      turnId: 'turn-1',
      role: 'assistant',
      parts: [{ type: 'text', text: `answer number ${index}` }],
      state: 'complete',
      createdAt: index
    });
  }
  return messages;
}

async function settle(): Promise<void> {
  for (let round = 0; round < 6; round += 1) {
    flushSync();
    await Promise.resolve();
  }
  flushSync();
}

function articles(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>('[data-testid=message]'));
}

function shownIds(): string[] {
  return articles().map((node) => node.dataset['mid'] ?? '');
}

function spacer(testid: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-testid=${testid}]`);
}

test('a long thread renders a window of messages and carries the rest in the spacers', async () => {
  const messages = thread(500);
  stubLayout(messages.length * ESTIMATE);

  running = mount(MessageList, {
    target: document.body,
    props: { store, threadId: 't-long', messages }
  });
  await settle();

  // Pinned to the bottom: a viewport's worth of messages plus the overscan.
  expect(articles().length).toBeGreaterThan(0);
  expect(articles().length).toBeLessThan(60);
  expect(shownIds().at(-1)).toBe('m-499');

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]');
  expect(timeline).not.toBeNull();

  // Halfway down: 20000 px is 250 messages of 80 px each.
  if (timeline) timeline.scrollTop = 20_000;
  timeline?.dispatchEvent(new Event('scroll'));
  await settle();

  const middle = shownIds();
  expect(middle.length).toBeLessThan(60);
  expect(middle).toContain('m-250');
  expect(middle[0]).toBe('m-246');
  expect(middle.at(-1)).toBe('m-261');

  const above = spacer('timeline-above');
  const below = spacer('timeline-below');
  expect(above?.style.height).toBe(`${246 * ESTIMATE}px`);
  expect(below?.style.height).toBe(`${(500 - 262) * ESTIMATE}px`);
});

test('a prompt not measured yet counts its one row of thumbnails', async () => {
  const messages = thread(500);
  messages[10] = {
    ...messages[10]!,
    role: 'user',
    parts: [
      { type: 'text', text: 'two screenshots' },
      { type: 'image', mimeType: 'image/png', data: '', alt: null, dataDeferred: true, bytes: 1, width: 1280, height: 720 },
      { type: 'image', mimeType: 'image/png', data: '', alt: null, dataDeferred: true, bytes: 1, width: 300, height: 100 }
    ]
  };
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.scrollTop = 20_000;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();

  // One 88 px row and its frame for both pictures: 98 px more above, so
  // 20000 px is message 248, not 250, and the window starts 4 rows earlier.
  expect(articles()[0]?.dataset['mid']).toBe('m-244');
  expect(spacer('timeline-above')?.style.height).toBe(`${244 * ESTIMATE + 98}px`);
});

test('a viewer opened from a row stays open, its files readable, once the rows leave the window', async () => {
  const create = URL.createObjectURL, revoke = URL.revokeObjectURL;
  onTestFinished(() => { URL.createObjectURL = create; URL.revokeObjectURL = revoke; });
  const revoked: string[] = [];
  URL.createObjectURL = () => 'blob:capture';
  URL.revokeObjectURL = (url: string) => { revoked.push(url); };
  const messages = thread(500);
  // One turn of their own: a published file goes after the rest of its turn, which would part the two.
  messages[250] = { id: 'm-250', threadId: 't-long', turnId: 'turn-250', role: 'user', parts: [{ type: 'image', mimeType: 'image/png', data: btoa('png'), alt: 'shot.png' }], state: 'complete', createdAt: 250 };
  messages[251] = { ...messages[251]!, turnId: 'turn-250', parts: [{ type: 'file', name: 'capture.png', mimeType: 'image/png', data: btoa('png bytes') }] };
  stubLayout(messages.length * ESTIMATE);
  const owner = { ...store, openThread: null, composerStates: {}, busy: false } as unknown as Store;
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.scrollTop = 20_000;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=image-open]')!.click();
  flushSync();
  const shown = () => document.querySelector<HTMLImageElement>('[data-testid=image-viewer] img')?.getAttribute('src');
  expect(shown()).toMatch(/^data:image\/png/);
  // Both rows leave the window, as they do above a running turn.
  timeline.scrollTop = 0;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(shownIds()).not.toContain('m-250');
  expect(shownIds()).not.toContain('m-251');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  flushSync();
  expect(shown()).toBe('blob:capture');
  expect(revoked).toEqual([]);
  document.querySelector<HTMLButtonElement>('[data-testid=image-viewer-close]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=image-viewer]')).toBeNull();
  expect(revoked).toEqual(['blob:capture']);
});
test('scrolled up, the way to the bottom shows with nothing new below, and takes the reader there', async () => {
  const messages = thread(200);
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  await settle();
  const jumpButton = () => document.querySelector<HTMLButtonElement>('[data-testid=jump-to-latest]');
  expect(jumpButton()).toBeNull();

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.scrollTop = 4_000;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(jumpButton()).not.toBeNull();

  jumpButton()!.click();
  await settle();
  // The button goes at once; the list glides the last screen and a half down and lands at the bottom.
  expect(jumpButton()).toBeNull();
  await vi.waitFor(() => expect(timeline.scrollTop).toBe(messages.length * ESTIMATE), { timeout: 2_000 });
  expect(jumpButton()).toBeNull();
});

test('a viewport clamp keeps the list pinned but a reader scroll during growth releases it', async () => {
  const messages = thread(20);
  stubLayout(messages.length * ESTIMATE);
  let height = VIEW_HEIGHT;
  Object.defineProperty(Element.prototype, 'clientHeight', { configurable: true, get: () => height });
  Object.defineProperty(Element.prototype, 'scrollTop', {
    configurable: true,
    get(this: Element) {
      const top = Math.min(tops.get(this) ?? 0, Math.max(0, scrollHeight - height));
      tops.set(this, top);
      return top;
    },
    set(this: Element, value: number) { tops.set(this, Math.max(0, Math.min(value, scrollHeight - height))); }
  });
  const observers: Array<{ callback: ResizeObserverCallback }> = [];
  vi.stubGlobal('ResizeObserver', class {
    callback: ResizeObserverCallback;
    constructor(callback: ResizeObserverCallback) { this.callback = callback; observers.push(this); }
    observe() {}
    unobserve() {}
    disconnect() {}
  });
  onTestFinished(() => { vi.unstubAllGlobals(); });
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-resize-clamp', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  expect(timeline.scrollTop).toBe(1000);

  // Layout first clamps the old bottom, then narrower text grows before that scroll event is delivered.
  height = 900;
  expect(timeline.scrollTop).toBe(700);
  scrollHeight += 400;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(document.querySelector('[data-testid=jump-to-latest]')).toBeNull();
  const observer = observers.at(-1)!;
  const entries = [{ target: timeline, contentRect: timeline.getBoundingClientRect(), borderBoxSize: [], contentBoxSize: [], devicePixelContentBoxSize: [] }];
  observer.callback(entries, observer as unknown as ResizeObserver);
  expect(timeline.scrollTop).toBe(1100);

  // Growth alone cannot clamp the scroll upward: the reader moved before the busy phone delivered touchstart.
  scrollHeight += 40;
  timeline.scrollTop -= 20;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(document.querySelector('[data-testid=jump-to-latest]')).not.toBeNull();
  observer.callback(entries, observer as unknown as ResizeObserver);
  expect(timeline.scrollTop).toBe(1080);
});

test('a window opened around the reader pages down as they reach its bottom, and "Latest" reads the last page', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  live.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map(), anchor: { id: 'm-long-100', offset: 0 } });
  await live.open('t-long');
  expect(live.messagesAfter).toBe('m-long-119');
  const thread = live.openThread!;
  // The 80 messages above the window are sized too, so the list is that much taller.
  stubLayout((thread.messages.length + 80) * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', get messages() { return thread.messages; } } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const jumpButton = () => document.querySelector<HTMLButtonElement>('[data-testid=jump-to-latest]');

  // The bottom of this window is not the end of the thread: the list does not pin, and the next page comes.
  timeline.scrollTop = scrollHeight - VIEW_HEIGHT;
  timeline.dispatchEvent(new Event('scroll'));
  await vi.waitFor(() => expect(thread.messages.length).toBeGreaterThan(40));
  expect(thread.messages.at(40)?.id).toBe('m-long-120');
  expect(jumpButton()).not.toBeNull();

  // The last page holds the end of the thread: the list spans all 400 messages from then on.
  scrollHeight = 400 * ESTIMATE;
  jumpButton()!.click();
  await vi.waitFor(() => expect(live.messagesAfter).toBeNull());
  expect(thread.messages.at(-1)?.id).toBe('m-long-399');
  expect(thread.messages.some((message) => message.id === 'm-long-100')).toBe(false);
});

test('a short reading window fetches the next page without scrolling and waits after a failed read', async ({ ready }) => {
  const { store: live, client } = await ready({ delayMs: 0, long: true });
  live.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map(), anchor: { id: 'm-long-100', offset: 0 } });
  await live.open('t-long');
  // The reader is within one screen of the bottom but outside the 400 px scroll threshold.
  stubLayout(VIEW_HEIGHT + 500);
  const call = client.call.bind(client);
  const page = vi.spyOn(live, 'loadNewer');
  live.connection = 'connecting';
  const requests = vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'messages.list'
    ? Promise.reject(new Error('offline')) : call(method, params));
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages: live.openThread!.messages } });
  await settle();
  expect(page).not.toHaveBeenCalled();
  live.connection = 'ready';
  await settle();
  await settle();
  expect(page).toHaveBeenCalledTimes(1);
  expect(live.messagesAfter).toBe('m-long-119');

  // On reconnect, a still-short viewport can take several pages without a scroll.
  live.connection = 'connecting';
  await settle();
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  requests.mockImplementation(async (method, params) => {
    if (method === 'messages.list') await gate;
    return call(method, params);
  });
  live.connection = 'ready';
  await settle();
  await settle();
  expect(page).toHaveBeenCalledTimes(2);
  release();
  await vi.waitFor(() => expect(live.messagesAfter).toBeNull());
  expect(page.mock.calls.length).toBeGreaterThan(2);
  expect(live.openThread!.messages.at(-1)?.id).toBe('m-long-399');
});

test('a search jump near the last loaded row keeps its target through a slow page, failure and reconnect', async ({ ready }) => {
  const { store: live, client } = await ready({ delayMs: 0, long: true });
  live.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map(), anchor: { id: 'm-long-100', offset: 0 } });
  await live.open('t-long');
  const thread = live.openThread!;
  expect(live.messagesAfter).toBe('m-long-119');
  stubLayout(200 * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', get messages() { return thread.messages; } } });
  await settle();
  const box = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const target = () => document.querySelector('[data-mid="m-long-118"]');
  const call = client.call.bind(client);
  let attempts = 0;
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'messages.list' && 'after' in params && params.after === 'm-long-119') {
      attempts++;
      if (attempts === 1) {
        await gate;
        throw new Error('page interrupted');
      }
    }
    return call(method, params);
  });
  live.messageSearchJump = { threadId: 't-long', messageId: 'm-long-118', query: 'scheduler' };
  await settle();
  expect(live.messageSearchJump).toBeNull();
  // jsdom does not clamp the jump to the last two rows or fire its scroll event.
  scrollHeight = box.scrollTop + 2 * ESTIMATE;
  box.scrollTop = scrollHeight - VIEW_HEIGHT;
  box.dispatchEvent(new Event('scroll'));
  await settle();
  expect(attempts).toBe(1);
  expect(target()).not.toBeNull();
  release();
  await vi.waitFor(() => expect(live.loadingNewer).toBe(false));
  expect(live.messagesAfter).toBe('m-long-119');
  expect(attempts).toBe(1);
  expect(target()).not.toBeNull();

  live.connection = 'connecting';
  await settle();
  live.connection = 'ready';
  await settle();
  scrollHeight += 40 * ESTIMATE;
  await vi.waitFor(() => expect(thread.messages[40]?.id).toBe('m-long-120'));
  expect(attempts).toBe(2);
  expect(target()).not.toBeNull();
  expect(box.scrollTop).toBeLessThan(scrollHeight - VIEW_HEIGHT - 100);
});

test('opening an unread thread beyond the last page loads the first unread reply', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  await live.open('t-trace');
  live.threads = live.threads.map(row => row.id === 't-long' ? { ...row, unread: true, firstUnreadMessageId: 'm-long-101' } : row);
  await live.open('t-long');
  expect(live.openThread!.messages.some(message => message.id === 'm-long-101')).toBe(true);
  expect(live.messagesAfter).not.toBeNull();
  const messages = live.openThread!.messages;
  stubLayout((messages.length + 81) * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();
  const box = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  box.dispatchEvent(new Event('scroll'));
  await vi.waitFor(() => expect(document.querySelector('[data-testid=unread-divider]')?.closest('article')?.dataset.mid).toBe('m-long-101'));
  expect(document.querySelector('[data-testid=jump-to-latest]')?.textContent?.trim()).toBe(strings.chat.jumpToLatest);
});

test('opening an unread thread marks the first reply, not the prompt or the last reply', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0, long: true });
  const reply = { ...thread(1)[0]!, id: 'm-first', turnId: 'reply' };
  live.threads = live.threads.map(row => row.id === 't-long' ? { ...row, unread: true, firstUnreadMessageId: reply.id } : row);
  await live.open('t-long');
  const messages = [...thread(8), { ...reply, id: 'prompt', role: 'user' as const }, reply, { ...reply, id: 'next', turnId: 'later' }];
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();
  const marker = document.querySelector('[data-testid=unread-divider]');
  expect(marker?.closest('article')?.dataset.mid).toBe(reply.id);
  const box = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  box.dispatchEvent(new WheelEvent('wheel', { deltaY: 100 })); await settle();
  expect(document.querySelector('[data-testid=unread-divider]')).toBeNull();
});

test('a pinned visit does not restore an already visible unread reply or count it on a followed arrival', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  live.openThread!.messages = thread(10);
  live.openThread!.messagesBefore = null;
  const messages = live.openThread!.messages;
  stubLayout(messages.length * ESTIMATE);
  const show = () => mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  const divider = () => document.querySelector('[data-testid=unread-divider]');
  for (const follow of [false, true]) {
    live.readingPositions.set('t-long', { top: 0, pinned: true, heights: new Map(), firstUnreadMessageId: 'm-8' });
    running = show(); await settle();
    expect(divider()).not.toBeNull();
    if (follow) {
      messages.push({ ...thread(1)[0]!, id: 'm-next', turnId: 'next' });
      scrollHeight += ESTIMATE; await settle();
      expect(divider()).toBeNull();
    }
    await unmount(running); running = null;
    expect(live.readingPositions.get('t-long')?.firstUnreadMessageId).toBeUndefined();
    running = show(); await settle();
    expect(divider()).toBeNull();
    await unmount(running); running = null;
  }
});

test('the first new message keeps one divider until the reader reaches the end, even after reopening', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  live.openThread!.messages = thread(10);
  live.openThread!.messagesBefore = null;
  const messages = live.openThread!.messages;
  stubLayout(messages.length * ESTIMATE);
  const show = () => mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  running = show(); await settle();
  const scroll = async (distance: number) => {
    const box = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
    box.scrollTop = scrollHeight - VIEW_HEIGHT - distance;
    box.dispatchEvent(new Event('scroll')); await settle();
  };
  await scroll(180);
  const add = async (id: string) => {
    messages.push({ ...JSON.parse(JSON.stringify(messages.at(-1)!)), id });
    scrollHeight += ESTIMATE; await settle();
  };
  await add('first-new'); await add('second-new');
  const marked = () => [...document.querySelectorAll('[data-testid=unread-divider]')].map(d => d.closest('article')?.dataset.mid);
  expect(marked()).toEqual(['first-new']);
  await unmount(running); running = show(); await settle();
  expect(marked()).toEqual(['first-new']);
  await scroll(35);
  expect(marked()).toEqual(['first-new']);
  await scroll(0);
  expect(marked()).toEqual([]);
  await scroll(180); await add('third-new');
  expect(marked()).toEqual(['third-new']);
});

test('what arrives while the reader is scrolled up is counted on the way back, and the count clears at the bottom', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const messages = live.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.scrollTop = 0;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  const jumpButton = () => document.querySelector<HTMLButtonElement>('[data-testid=jump-to-latest]');
  expect(jumpButton()?.textContent?.trim()).toBe('Jump to newest');

  const last = messages.at(-1)!;
  messages.push({ ...JSON.parse(JSON.stringify(last)), id: 'm-new-1' }, { ...JSON.parse(JSON.stringify(last)), id: 'm-new-2' });
  scrollHeight = messages.length * ESTIMATE;
  await settle();
  expect(jumpButton()?.textContent?.trim()).toBe('2 new messages');

  jumpButton()!.click();
  await settle();
  expect(jumpButton()).toBeNull();
});

test('a thread reopened where the reader left it, above the bottom, counts what arrives after', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const messages = live.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  live.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map() });
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();
  const jumpButton = () => document.querySelector<HTMLButtonElement>('[data-testid=jump-to-latest]');
  expect(jumpButton()?.textContent?.trim()).toBe('Jump to newest');

  messages.push({ ...JSON.parse(JSON.stringify(messages.at(-1)!)), id: 'm-new-1' });
  scrollHeight = messages.length * ESTIMATE;
  await settle();
  expect(jumpButton()?.textContent?.trim()).toBe('1 new message');
});

test('a saved message anchor is rendered even when the old scroll offset points elsewhere', () => {
  const messages = reactive(thread(500));
  stubLayout(messages.length * ESTIMATE);
  const reading = { ...store, readingPositions: new Map([['t-long', { top: 80, pinned: false, heights: new Map(), anchor: { id: 'm-250', offset: 0 }, height: VIEW_HEIGHT }]]) } as unknown as Store;
  running = mount(MessageList, { target: document.body, props: { store: reading, threadId: 't-long', messages } });
  flushSync();
  expect(shownIds()).toContain('m-250');
  const box = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  expect(box.scrollTop).toBe(250 * ESTIMATE);
  // A cached preview paints first. The fresh page brings a different prefix
  // before the saved message, with no user scroll to recalculate the window.
  messages.splice(0, 180);
  scrollHeight = messages.length * ESTIMATE;
  flushSync();
  expect(shownIds()).toContain('m-250');
  expect(box.scrollTop).toBe(70 * ESTIMATE);
});

test('reopening an unchanged reading window reuses its slot totals and turn order', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const { messages, messagesSync } = live.openThread!;
  expect(messagesSync).toBeDefined();
  stubLayout(messages.length * ESTIMATE);
  const mountList = () => mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  running = mountList();
  await settle();
  await unmount(running);
  const previous = windowStats.slots;
  const reads = vi.spyOn(messageOrder, 'firstAssistantByTurn');
  const rebuilt = vi.spyOn(messageOrder, 'readingOrder');
  onTestFinished(() => { reads.mockRestore(); });
  onTestFinished(() => { rebuilt.mockRestore(); });
  running = mountList();
  flushSync();
  expect(windowStats.slots - previous).toBe(0);
  expect(reads).not.toHaveBeenCalled();
  expect(rebuilt).not.toHaveBeenCalled();
  delete live.openThread!.messagesSync;
  flushSync();
  expect(reads).toHaveBeenCalledOnce();
});

test('returning to a loaded thread does not rebuild its timeline rows', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  for (let page = 0; page < 3; page++) await live.loadOlder();
  const loaded = live.openThread!.messages;
  expect(loaded).toHaveLength(400);
  stubLayout(loaded.length * ESTIMATE);
  live.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map() });
  const mountList = () => mount(MessageList, {
    target: document.body,
    props: { store: live, threadId: 't-long', get messages() { return live.openThread!.messages; } },
  });
  running = mountList();
  await settle();
  const first = shownIds()[0];
  await unmount(running);
  running = null;
  await live.open('t-bench');
  const slots = windowStats.slots;
  const build = vi.spyOn(TimelineRows.prototype, 'build');
  onTestFinished(() => { build.mockRestore(); });
  await live.open('t-long');
  expect(live.openThread!.messages).toBe(loaded);
  running = mountList();
  await settle();
  expect(shownIds()[0]).toBe(first);
  expect(build).not.toHaveBeenCalled();
  expect(windowStats.slots - slots).toBe(0);
});

test('Ctrl+F counts matches in messages the window has not drawn, walks to them, and Escape closes it', async ({ ready }) => {
  window.localStorage.clear();
  // jsdom measures no range; the bar only reads one to decide whether to scroll.
  Range.prototype.getBoundingClientRect ??= () => new DOMRect(0, 0, 0, 0);
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const messages = live.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  live.findOpen = true;
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  // The bar's first-use import can take longer than the default one-second wait on CI.
  const input = await vi.waitFor(() => {
    const found = document.querySelector<HTMLInputElement>('[data-testid=find-input]');
    if (!found) throw new Error('the find bar is not drawn yet');
    return found;
  }, { timeout: 8_000 });
  await settle();
  expect(document.activeElement).toBe(input);

  // The oldest message is far above the drawn window.
  const first = messages[0]!;
  expect(document.querySelector(`[data-mid="${first.id}"]`)).toBeNull();
  const word = first.parts.flatMap((part) => (part.type === 'text' ? part.text.split(/\s+/) : [])).find((w) => /^[a-z]{6,}$/i.test(w))!;
  const total = findHits(messages, word).length;
  expect(total).toBeGreaterThan(0);
  input.value = word;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  const count = () => document.querySelector('[data-testid=find-count]')!.textContent?.trim();
  expect(count()).toBe(`${total} of ${total}`);

  // One past the newest wraps to the oldest, which the window then draws.
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await settle();
  expect(count()).toBe(`1 of ${total}`);
  expect(document.querySelector(`[data-mid="${findHits(messages, word)[0]!.messageId}"]`)).not.toBeNull();

  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  expect(live.findOpen).toBe(false);
  expect(document.querySelector('[data-testid=find-bar]')).toBeNull();
});

async function openFind(live: Store, messages: Message[]): Promise<HTMLInputElement> {
  live.findOpen = true;
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  const input = await vi.waitFor(() => {
    const found = document.querySelector<HTMLInputElement>('[data-testid=find-input]');
    if (!found) throw new Error('the find bar is not drawn yet');
    return found;
  }, { timeout: 8_000 });
  await settle();
  return input;
}

function typeFind(input: HTMLInputElement, text: string) {
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

test('the find count opens every match by day, time and author; a pick goes there and closing keeps it', async ({ ready }) => {
  window.localStorage.clear();
  Range.prototype.getBoundingClientRect ??= () => new DOMRect(0, 0, 0, 0);
  const { store: live } = await ready({ delayMs: 0, long: true });
  // The window's own matches alone: those of the rest come whenever they are read (FindBar.whole.svelte.test.ts).
  live.core = { ...live.core!, features: { ...live.core!.features, messageFind: false } };
  await live.open('t-long');
  const messages = live.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  const input = await openFind(live, messages);
  const first = messages[0]!;
  const word = first.parts.flatMap((part) => (part.type === 'text' ? part.text.split(/\s+/) : [])).find((w) => /^[a-z]{6,}$/i.test(w))!;
  const hits = findHits(messages, word);
  typeFind(input, word);
  await settle();
  const count = document.querySelector<HTMLButtonElement>('[data-testid=find-count]')!;
  expect(count.tagName).toBe('BUTTON');
  expect(count.getAttribute('aria-expanded')).toBe('false');

  // The count opens the list: one row a match (up to its cap), each with its time, its author and its words, the match marked.
  count.click();
  await settle();
  expect(count.getAttribute('aria-expanded')).toBe('true');
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=find-result]')];
  expect(rows).toHaveLength(Math.min(hits.length, 200));
  expect(document.querySelectorAll('[data-testid=find-result-day]').length).toBeGreaterThan(0);
  expect(rows[0]!.querySelector('time')?.textContent).toBeTruthy();
  expect(rows[0]!.querySelector('[data-testid=find-result-author]')?.textContent).toBe(strings.chat.findAuthor[first.role]);
  expect(rows[0]!.querySelector('mark')?.textContent?.toLowerCase()).toBe(word.toLowerCase());
  // The newest is the one the bar stands on.
  expect(rows.at(-1)!.getAttribute('aria-current')).toBe('true');

  // From the keyboard: Down from the field lands on the current row, Up walks the list, Escape closes the list only.
  count.click(); await settle();
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
  await settle();
  await vi.waitFor(() => expect(document.activeElement?.getAttribute('aria-current')).toBe('true'));
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(document.querySelector('[data-testid=find-result]'));
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  expect(document.querySelector('[data-testid=find-results]')).toBeNull();
  expect(document.querySelector('[data-testid=find-bar]')).not.toBeNull();
  expect(document.activeElement).toBe(input);

  // A pick goes straight to the oldest match, which the window then draws.
  count.click(); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=find-result]')!.click();
  await settle();
  expect(count.textContent?.trim()).toBe(`1 of ${hits.length}`);
  expect(document.querySelector('[data-testid=find-results]')).toBeNull();
  expect(document.querySelector(`[data-mid="${hits[0]!.messageId}"]`)).not.toBeNull();
  // The reader chose that passage: closing leaves them on it.
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  expect(live.findOpen).toBe(false);
  expect(document.querySelector(`[data-mid="${hits[0]!.messageId}"]`)).not.toBeNull();
});

test('a short thread renders whole, with no spacer at all', async () => {
  const messages = thread(20);
  stubLayout(messages.length * ESTIMATE);

  running = mount(MessageList, {
    target: document.body,
    props: { store, threadId: 't-short', messages }
  });
  await settle();

  expect(articles().length).toBe(20);
  expect(shownIds()[0]).toBe('m-0');
  expect(shownIds().at(-1)).toBe('m-19');
  expect(spacer('timeline-above')).toBeNull();
  expect(spacer('timeline-below')).toBeNull();
});

test('the top of a paged list asks the store for the page above it, once', async () => {
  const messages = thread(200);
  stubLayout(messages.length * ESTIMATE);
  const paged = pagedStore();

  running = mount(MessageList, {
    target: document.body,
    props: { store: paged.store, threadId: 't-paged', messages }
  });
  await settle();

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]');
  // Well above the top: nothing is asked for.
  if (timeline) timeline.scrollTop = 5_000;
  timeline?.dispatchEvent(new Event('scroll'));
  await settle();
  expect(paged.calls()).toBe(0);

  // Under the 400 px trigger: one call, and one only while it is in flight.
  if (timeline) timeline.scrollTop = 120;
  timeline?.dispatchEvent(new Event('scroll'));
  await settle();
  timeline?.dispatchEvent(new Event('scroll'));
  await settle();
  expect(paged.calls()).toBe(1);
});

test('a first page too short to scroll asks for the page above it at once; a list past the screen waits for the reader', async () => {
  // A first page holds about one screen: with nothing to scroll, no scroll event would ever ask.
  const short = thread(3);
  stubLayout(short.length * ESTIMATE);
  const paged = pagedStore({ openThread: { id: 't-short', turns: [], messages: [] } });
  running = mount(MessageList, { target: document.body, props: { store: paged.store, threadId: 't-short', messages: short } });
  await settle();
  expect(paged.calls()).toBe(1);
  await unmount(running); running = null;

  const long = thread(200);
  stubLayout(long.length * ESTIMATE);
  const tall = pagedStore({ openThread: { id: 't-tall', turns: [], messages: [] } });
  running = mount(MessageList, { target: document.body, props: { store: tall.store, threadId: 't-tall', messages: long } });
  await settle();
  expect(tall.calls()).toBe(0);
  await unmount(running); running = null;

  // A list laid out with no height is hidden: it waits until it is shown.
  stubLayout(short.length * ESTIMATE);
  Object.defineProperty(Element.prototype, 'clientHeight', { configurable: true, get: () => 0 });
  const hidden = pagedStore({ openThread: { id: 't-hidden', turns: [], messages: [] } });
  running = mount(MessageList, { target: document.body, props: { store: hidden.store, threadId: 't-hidden', messages: short } });
  await settle();
  expect(hidden.calls()).toBe(0);
});

test('the scrollbar spans the whole thread, and a drag to the top reads the first page directly', async ({ createStore }) => {
  const { store: live, client } = createStore({ delayMs: 0, long: true });
  live.attach(client);
  await live.connect();
  await live.open('t-long');
  const asked = vi.spyOn(live, 'loadRange');
  const older = vi.spyOn(live, 'loadOlder');
  stubLayout(400 * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages: live.openThread!.messages } });
  await settle();

  // Pinned to the first page, the 360 messages above it already worth their place.
  expect(shownIds().at(-1)).toBe('m-long-399');
  expect(Number.parseFloat(document.querySelector<HTMLElement>('[data-testid=timeline-above]')?.style.height ?? '0')).toBeGreaterThanOrEqual(360 * ESTIMATE);
  expect(asked).not.toHaveBeenCalled();

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.dispatchEvent(new WheelEvent('wheel', { deltaY: -100 }));
  timeline.scrollTop = 0;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  // What is on screen is a gap row, and the page asked for starts at the first message.
  expect(document.querySelector<HTMLElement>('[data-testid=timeline-gap]')?.dataset['from']).toBe('0');
  await vi.waitFor(() => expect(asked).toHaveBeenCalledWith(0, 120, expect.any(Function), undefined));
  await vi.waitFor(() => expect(live.openThread!.messages[0]?.id).toBe('m-long-0'));
  // No walk down the cursor: the pages between were never read.
  expect(older).not.toHaveBeenCalled();
  expect(live.openThread!.messages).toHaveLength(160);
});

test('a reader scrolling up without a pause gets the page above before its gap reaches the screen', async ({ createStore }) => {
  const { store: live, client } = createStore({ delayMs: 0, long: true });
  live.attach(client);
  await live.connect();
  await live.open('t-long');
  const asked = vi.spyOn(live, 'loadRange');
  stubLayout(400 * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages: live.openThread!.messages } });
  await settle();

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.dispatchEvent(new WheelEvent('wheel', { deltaY: -100 }));
  // A wheel moves the view more often than frames are drawn. An ask put off by every move was never
  // sent: the reader crossed the 360 unread messages on their estimate and landed at the top.
  const gapBottom = 360 * ESTIMATE;
  for (let top = timeline.scrollTop; top > gapBottom + 2 * VIEW_HEIGHT && asked.mock.calls.length === 0; top -= 40) {
    timeline.scrollTop = top;
    timeline.dispatchEvent(new Event('scroll'));
    await new Promise((resolve) => setTimeout(resolve, 4));
  }
  expect(asked).toHaveBeenCalled();
  expect(timeline.scrollTop).toBeGreaterThan(gapBottom + 2 * VIEW_HEIGHT);
});

test('with history still missing above, a streamed token rebuilds neither the rows nor the window', async ({ createStore }) => {
  const { store: live, client } = createStore({ delayMs: 0, long: true });
  live.attach(client);
  await live.connect();
  await live.open('t-long');
  const thread = live.openThread!;
  stubLayout(400 * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', get messages() { return thread.messages; } } });
  await settle();
  const last = thread.messages.at(-1)!;
  const part = last.parts[0];
  if (part?.type !== 'text') throw new Error('the long thread ends on a text part');
  last.state = 'streaming';
  await settle();
  const before = { ...windowStats };
  for (let delta = 0; delta < 100; delta += 1) { part.text += ' token'; flushSync(); }
  await settle();
  // The gap row in front of the 40 messages is the same row: a delta reads no slot and moves no window.
  expect(windowStats.recomputes - before.recomputes).toBeLessThan(20);
  expect(windowStats.slots - before.slots).toBeLessThan(20);
});

test('a thread whose first message is loaded asks for nothing at the top', async () => {
  const messages = thread(200);
  stubLayout(messages.length * ESTIMATE);
  const paged = pagedStore({ messagesBefore: null });

  running = mount(MessageList, {
    target: document.body,
    props: { store: paged.store, threadId: 't-whole', messages }
  });
  await settle();

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]');
  if (timeline) timeline.scrollTop = 0;
  timeline?.dispatchEvent(new Event('scroll'));
  await settle();

  expect(paged.calls()).toBe(0);
});

/**
 * The bench. Four hundred messages, two hundred deltas into the last one, then
 * ten scroll steps, on the real store over the in-memory client: the timeline
 * has to stream into a `$state` proxy the way it does in the app, and a plain
 * array mutated in a test moves nothing at all.
 *
 * What it holds: the DOM keeps the window and its overscan, never the four
 * hundred articles; a token of a streaming answer recomputes neither the window
 * nor the pin; and a scroll reads no slot height, because the spacers come off
 * the running totals instead of a walk over the list.
 */
test.for([false, true])('four hundred messages, two hundred deltas: the window and the pin stay put (inline view: %s)', { timeout: 20_000 }, async (withView, { ready }) => {
  window.localStorage.clear();
  const { store } = await ready({ delayMs: 0, long: true });
  await store.open('t-long');
  // `threads.get` hands back the last page: the bench wants the whole thread in
  // the list, so the pages above it are pulled in before anything is mounted.
  while (store.messagesBefore !== null) await store.loadOlder();
  const messages = store.openThread?.messages ?? [];
  expect(messages).toHaveLength(400);

  if (withView) {
    const previous = messages.at(-3)!;
    previous.turnId = messages.at(-1)!.turnId;
    previous.parts = [{ type: 'artifact', id: 'stream-view', name: 'chart.html', mimeType: 'text/html', bytes: 10, view: { title: 'Chart', height: 300, source: 'chart.html' } }];
  }

  stubLayout(messages.length * ESTIMATE);
  const mountedAt = performance.now();
  running = mount(MessageList, {
    target: document.body,
    props: { store, threadId: 't-long', messages }
  });
  await settle();
  const mounted = performance.now() - mountedAt;

  // The window and its overscan, not the four hundred articles.
  expect(articles().length).toBeGreaterThan(0);
  expect(articles().length).toBeLessThan(40);
  expect(shownIds()).toContain('m-long-399');
  expect(shownIds().at(-1)).toBe(withView ? 'm-long-397' : 'm-long-399');

  const last = messages.at(-1);
  const part = last?.parts[0];
  if (!last || part?.type !== 'text') throw new Error('the long thread ends on a text part');
  last.state = 'streaming';
  await settle();

  const beforeDeltas = { ...windowStats, ...layout, ...turnProgressStats, ...viewStats };
  expect(turnProgressStats.finishedScans).toBeGreaterThan(0);
  const streamedAt = performance.now();
  for (let delta = 0; delta < 200; delta += 1) {
    part.text += ' token';
    flushSync();
  }
  await settle();
  const streamed = performance.now() - streamedAt;
  const deltas = {
    recomputes: windowStats.recomputes - beforeDeltas.recomputes,
    slots: windowStats.slots - beforeDeltas.slots,
    reads: layout.reads - beforeDeltas.reads,
    writes: layout.writes - beforeDeltas.writes,
    finishedScans: turnProgressStats.finishedScans - beforeDeltas.finishedScans,
    placements: viewStats.placements - beforeDeltas.placements
  };

  expect(articles().length).toBeLessThan(40);
  expect(deltas.recomputes).toBeLessThan(40);
  expect(deltas.slots).toBeLessThan(40);
  // The pin ran on the character count before this: two hundred of each.
  expect(deltas.reads).toBeLessThan(40);
  expect(deltas.writes).toBeLessThan(40);
  // The receipts and reasoning of the other 399 messages are not rebuilt per token.
  expect(deltas.finishedScans).toBe(0);
  // A token that writes no line placing a page leaves the four hundred messages unwalked:
  // the walk ran on every token of a turn that published a view (15.7 s on a CI runner).
  expect(deltas.placements).toBe(0);
  if (withView) {
    // The token that closes the paragraph placing the page is still read: the view leaves its row for the answer.
    const placedBefore = viewStats.placements;
    part.text += '\n\n![Chart](chart.html)\n\n';
    flushSync();
    await settle();
    expect(viewStats.placements - placedBefore).toBe(1);
    expect(shownIds()).not.toContain('m-long-397');
    expect(shownIds().at(-1)).toBe('m-long-399');
  }

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]');
  const beforeScroll = { ...windowStats };
  const scrolledAt = performance.now();
  for (let step = 10; step > 0; step -= 1) {
    if (timeline) timeline.scrollTop = step * 3_000;
    timeline?.dispatchEvent(new Event('scroll'));
    await settle();
    expect(articles().length).toBeLessThan(40);
  }
  const scrolled = performance.now() - scrolledAt;
  const scrolls = {
    recomputes: windowStats.recomputes - beforeScroll.recomputes,
    slots: windowStats.slots - beforeScroll.slots
  };

  // Ten windows found by bisection off the totals, and not one slot read: the
  // walk this replaced was two spacers over four hundred messages a time.
  expect(scrolls.recomputes).toBeLessThan(40);
  expect(scrolls.slots).toBeLessThan(100);

  console.log(
    `[bench] 400 messages (inline view: ${withView}): mount ${mounted.toFixed(1)} ms, ` +
      `200 deltas ${streamed.toFixed(1)} ms (${deltas.recomputes} recomputes, ` +
      `${deltas.slots} slot reads, ${deltas.reads} height reads, ${deltas.writes} scroll writes), ` +
      `10 scroll steps ${scrolled.toFixed(1)} ms (${scrolls.recomputes} recomputes, ` +
      `${scrolls.slots} slot reads), ${articles().length} articles in the DOM`
  );
});

test('the second receipt waits for the first streamed character of the answer', async ({ ready }) => {
  window.localStorage.clear();
  const { store } = await ready({ delayMs: 0, long: true });
  await store.open('t-long');
  const messages = store.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  messages.push({ id: 'm-ask', threadId: 't-long', turnId: 'turn-ask', role: 'user', parts: [{ type: 'text', text: 'go' }], state: 'complete', createdAt: Date.now() });
  messages.push({ id: 'm-reply', threadId: 't-long', turnId: 'turn-ask', role: 'assistant', parts: [{ type: 'text', text: '' }], state: 'streaming', createdAt: Date.now() });
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  await settle();
  const second = () => document.querySelector('[data-mid=m-ask] [data-testid=receipt-responded]');
  expect(second()?.classList.contains('received')).toBe(false);
  const part = messages.at(-1)?.parts[0];
  if (part?.type !== 'text') throw new Error('the reply is a text part');
  part.text += 'H';
  await settle();
  expect(second()?.classList.contains('received')).toBe(true);
});

test('a page in flight shows one line at the top of the list', async () => {
  const messages = thread(200);
  stubLayout(messages.length * ESTIMATE);
  const paged = pagedStore({ loadingOlder: true });

  running = mount(MessageList, {
    target: document.body,
    props: { store: paged.store, threadId: 't-loading', messages }
  });
  await settle();

  const row = document.querySelector<HTMLElement>('[data-testid=loading-older]');
  expect(row?.textContent).toBe('Loading earlier messages');
});

test('a press holds the pinned list, and a release the window never saw still frees it', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const messages = live.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  expect(timeline.scrollTop).toBe(scrollHeight);

  let added = 0;
  const arrive = async () => {
    messages.push({ ...JSON.parse(JSON.stringify(messages.at(-1)!)), id: `m-held-${added++}` });
    scrollHeight = messages.length * ESTIMATE;
    await settle();
  };
  const press = () => timeline.dispatchEvent(Object.assign(new Event('pointerdown', { bubbles: true }), { pointerType: 'mouse', buttons: 1 }));

  // Held under the pointer, the list stays where it is while the answer grows below.
  press();
  await arrive();
  expect(timeline.scrollTop).toBe(scrollHeight - ESTIMATE);
  // The button was let go outside the window, so no pointerup came: the pointer back with no button frees the list.
  window.dispatchEvent(Object.assign(new Event('pointermove'), { buttons: 0 }));
  await arrive();
  expect(timeline.scrollTop).toBe(scrollHeight);

  // The same when the window loses focus mid-press.
  press();
  await arrive();
  expect(timeline.scrollTop).toBe(scrollHeight - ESTIMATE);
  window.dispatchEvent(new Event('blur'));
  await arrive();
  expect(timeline.scrollTop).toBe(scrollHeight);
  expect(document.querySelector('[data-testid=jump-to-latest]')).toBeNull();
});

test('a keyboard step up leaves bottom-following even within its 80 pixel tolerance', async ({ createStore }) => {
  window.localStorage.clear();
  const { store: live, client } = createStore({ delayMs: 0, long: true });
  live.attach(client);
  await live.connect(); await live.open('t-long');
  const messages = live.openThread!.messages;
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  timeline.scrollTop = scrollHeight - VIEW_HEIGHT;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  timeline.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
  timeline.scrollTop -= 30;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(document.querySelector('[data-testid=jump-to-latest]')).not.toBeNull();
  const left = timeline.scrollTop;
  messages.push({ ...JSON.parse(JSON.stringify(messages.at(-1)!)), id: 'm-keyboard-arrival' });
  scrollHeight += ESTIMATE;
  await settle();
  expect(timeline.scrollTop).toBe(left);
  timeline.scrollTop = scrollHeight - VIEW_HEIGHT;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(document.querySelector('[data-testid=jump-to-latest]')).toBeNull();
});

test('the timeline watches the wheel passively, so a notch never waits for the main thread', async () => {
  const messages = thread(30);
  stubLayout(messages.length * ESTIMATE);
  const listen = vi.spyOn(EventTarget.prototype, 'addEventListener');
  try {
    running = mount(MessageList, { target: document.body, props: { store, threadId: 't-short', messages } });
    await settle();
    const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
    const wheels = listen.mock.calls.filter((call, index) => listen.mock.contexts[index] === timeline && call[0] === 'wheel');
    // One listener, and it cannot cancel the scroll: a cancellable one makes the compositor ask this thread first.
    expect(wheels.map((call) => call[2])).toEqual([expect.objectContaining({ passive: true })]);
  } finally {
    listen.mockRestore();
  }
});

/** Every row on the page: a message, or one of the rows a long message is cut in. */
function rowsDrawn(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>('[data-testid=message], [data-testid=message-rest]'));
}

const giantOf = (messages: readonly Message[]) => messages.reduce((a, b) => (b.parts.length > a.parts.length ? b : a));
/** Its steps show above its answer for this test. */
function openSteps(turnId: string): void {
  toggleTurn(turnId);
  onTestFinished(() => toggleTurn(turnId));
}

/** The heavy thread whole: its first page holds about one screen, and the tests below walk rows, not pages. */
async function openWhole(live: Store, threadId: string): Promise<void> {
  await live.open(threadId);
  while (live.messagesBefore !== null) if (await live.loadOlder() === 0) throw new Error(`${threadId} stopped paging`);
}

test('a turn of a thousand calls is drawn as a window of rows, and only its first row names the model', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, heavy: true });
  await openWhole(live, 't-heavy');
  const messages = live.openThread?.messages ?? [];
  // Paged in whole: nothing is left to load above it.
  openSteps(giantOf(messages).turnId);
  expect(messages).toHaveLength(40);
  expect(live.messagesBefore).toBeNull();
  const giant = giantOf(messages);
  expect(giant.parts.length).toBeGreaterThan(1000);

  stubLayout(60_000);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-heavy', messages } });
  await settle();

  // Pinned to the bottom: the last rows, not the thread, and none of the giant message above them.
  expect(rowsDrawn().length).toBeGreaterThan(0);
  expect(rowsDrawn().length).toBeLessThan(24);
  expect(rowsDrawn().at(-1)!.dataset['mid']).toBe(messages.at(-1)!.id);
  expect(spacer('timeline-above')).not.toBeNull();
  expect(document.querySelector(`[data-mid="${giant.id}"]`)).toBeNull();

  // Walk the thread to its top: the giant message is only ever on the page a few rows at a time.
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const seen = new Set<string>();
  let most = 0;
  let labels = 0;
  const top = Number.parseFloat(spacer('timeline-above')!.style.height);
  // One screen per step: every part of the thread passes through the view once.
  for (let at = top; at >= 0; at -= VIEW_HEIGHT) {
    timeline.scrollTop = at;
    timeline.dispatchEvent(new Event('scroll'));
    await settle();
    const mine = rowsDrawn().filter(node => node.dataset['mid'] === giant.id || node.dataset['mid']!.startsWith(`${giant.id}#`));
    for (const node of mine) seen.add(node.dataset['mid']!);
    most = Math.max(most, mine.length);
    labels = Math.max(labels, mine.filter(node => node.querySelector('[data-testid=message-model]')).length);
    expect(document.querySelectorAll('[data-testid=tool-group], [data-testid=tool-card]').length).toBeLessThan(120);
    // The rest of a message is the same message going on: no second label.
    for (const node of mine) {
      if (node.dataset['testid'] === 'message-rest') expect(node.querySelector('[data-testid=message-model]')).toBeNull();
    }
  }
  expect(seen.size).toBeGreaterThan(20);
  expect(most).toBeGreaterThan(1);
  expect(most).toBeLessThan(14);
  expect(labels).toBeLessThanOrEqual(1);
  // About 90 redraws of an 11.5 MiB thread: 4 s alone, over 15 s beside the other suites on a CI runner.
}, 60_000);

test('a scroll inside the rows already drawn redraws nothing and reads no tool call again', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, heavy: true });
  await openWhole(live, 't-heavy');
  const messages = live.openThread?.messages ?? [];
  stubLayout(60_000);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-heavy', messages } });
  await settle();

  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const top = Number.parseFloat(spacer('timeline-above')!.style.height);
  // Into the last finished turn, whose files card is on the page and was read from its calls.
  timeline.scrollTop = top + 40;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  const drawn = rowsDrawn();
  const before = { ...windowStats };

  // Sixty wheel notches that never leave the first row on screen.
  for (let notch = 1; notch <= 60; notch += 1) {
    timeline.scrollTop = top + 40 + notch;
    timeline.dispatchEvent(new Event('scroll'));
    await settle();
  }
  expect(windowStats.turnFiles).toBe(before.turnFiles);
  const after = rowsDrawn();
  expect(after).toHaveLength(drawn.length);
  after.forEach((node, index) => expect(node).toBe(drawn[index]));
});

/**
 * ADEMark's A11 session: a thousand steps of a sentence and a `Read`, one
 * message cut in rows of twenty steps, each taller than the screen. At the
 * bottom the window drew the last row and the two above it, 73 paragraphs and
 * 1,366 nodes for an 830 px view, all built by the click that opens the thread.
 */
test('a turn that writes a sentence before each call opens on the one row that fills the screen', async () => {
  const parts: MessagePart[] = [];
  for (let step = 1; step <= 1000; step += 1) {
    parts.push({ type: 'text', text: `Step ${step} of 1000. I read src/invoices.ts again.` },
      { type: 'tool', toolId: `read-${step}`, name: 'Read', input: { file_path: 'src/invoices.ts' }, output: 'ok', status: 'done' });
  }
  const messages: Message[] = [{ id: 'm-steps', threadId: 't-steps', turnId: 'turn-steps', role: 'assistant', parts, state: 'complete', createdAt: 0 }];
  // Fifty rows of twenty paragraphs, each worth 2,000 px until measured.
  stubLayout(100_000);
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-steps', messages } });
  await settle();
  expect(rowsDrawn()).toHaveLength(1);
  expect(rowsDrawn()[0]!.textContent).toContain('Step 1000 of 1000');
  expect(rowsDrawn()[0]!.textContent).not.toContain('Step 980 of 1000');

  // A reader who leaves the bottom has two screens drawn over them, which the row they are in may hold already: the next
  // one is built as its end nears, not four of them in the frame that scrolls.
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const read = async (up: number) => { timeline.scrollTop = 100_000 - VIEW_HEIGHT - up; timeline.dispatchEvent(new Event('scroll')); await settle(); };
  await read(100);
  expect(rowsDrawn()).toHaveLength(1);
  await read(400);
  expect(rowsDrawn()).toHaveLength(2);
  expect(rowsDrawn()[0]!.textContent).toContain('Step 961 of 1000');
});

test('Ctrl+F opens the row of a long message that holds the match, not its first row', async ({ ready }) => {
  window.localStorage.clear();
  Range.prototype.getBoundingClientRect ??= () => new DOMRect(0, 0, 0, 0);
  const { store: live } = await ready({ delayMs: 0, heavy: true });
  await openWhole(live, 't-heavy');
  const messages = live.openThread?.messages ?? [];
  const giant = messages.reduce((a, b) => (b.parts.length > a.parts.length ? b : a));
  // A word no other part holds, in a paragraph deep inside the giant message.
  const at = giant.parts.findIndex((part, index) => index > giant.parts.length / 2 && part.type === 'text');
  const paragraph = giant.parts[at];
  if (paragraph?.type !== 'text') throw new Error('the giant message holds paragraphs');
  paragraph.text = `${paragraph.text} xylophone`;
  // The match is in its steps: the search opens them.
  onTestFinished(() => toggleTurn(giant.turnId));
  expect(findHits(messages, 'xylophone')).toEqual([{ messageId: giant.id, nth: 0, part: at, at: expect.any(Number) }]);

  stubLayout(60_000);
  live.findOpen = true;
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-heavy', messages } });
  const input = await vi.waitFor(() => {
    const found = document.querySelector<HTMLInputElement>('[data-testid=find-input]');
    if (!found) throw new Error('the find bar is not drawn yet');
    return found;
  }, { timeout: 8_000 });
  await settle();
  expect(document.body.textContent).not.toContain('xylophone');

  input.value = 'xylophone';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await vi.waitFor(() => {
    const row = rowsDrawn().find(node => node.textContent?.includes('xylophone'));
    if (!row) throw new Error('the row holding the match is not drawn yet');
    expect(row.dataset['testid']).toBe('message-rest');
    expect(row.dataset['mid']!.startsWith(`${giant.id}#`)).toBe(true);
  }, { timeout: 4_000 });
  expect(document.querySelector('[data-testid=find-count]')!.textContent?.trim()).toBe('1 of 1');
});

test.for(['Escape brings a reader back to the page a search took the place of', 'a reader who went on after Escape is not pulled back'])('%s', async (name, { ready }) => {
  const went = name.startsWith('a reader');
  window.localStorage.clear();
  const ranged = Range.prototype.getBoundingClientRect;
  Range.prototype.getBoundingClientRect = () => new DOMRect(0, 200, 60, 20);
  const { store: live, client } = await ready({ delayMs: 0, long: true });
  live.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map(), anchor: { id: 'm-long-100', offset: 0 } });
  await live.open('t-long');
  expect(live.messagesAfter).toBe('m-long-119');
  stubLayout(400 * ESTIMATE);
  // The page as it is laid out: each row under the ones above it, at the height a paragraph is worth.
  const tall = (node: Element) => node instanceof HTMLElement ? Number.parseFloat(node.style.height) || (node.dataset['mid'] ? 100 : 0) : 0;
  const rects = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    if (!(this instanceof HTMLElement) || !this.dataset['mid']) return new DOMRect(0, 0, 800, VIEW_HEIGHT);
    let above = 0;
    for (let one = this.previousElementSibling; one; one = one.previousElementSibling) above += tall(one);
    return new DOMRect(0, above - document.querySelector('[data-testid=timeline]')!.scrollTop, 800, tall(this));
  });
  onTestFinished(() => { rects.mockRestore(); Range.prototype.getBoundingClientRect = ranged; live.findOpen = false; });
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', get messages() { return live.openThread!.messages; } } });
  await settle();
  const held = (id: string) => live.openThread!.messages.some(message => message.id === id);
  const place = () => document.querySelector('[data-mid="m-long-100"]')?.getBoundingClientRect().top;
  expect(place()).toBe(0);

  live.findOpen = true;
  const input = await vi.waitFor(() => {
    const found = document.querySelector<HTMLInputElement>('[data-testid=find-input]');
    if (!found) throw new Error('the find bar is not drawn yet');
    return found;
  }, { timeout: 8_000 });
  const { messages: [last] } = await client.call('messages.list', { threadId: 't-long', from: 399, limit: 1 });
  const said = { ...last!, parts: [{ type: 'text' as const, text: 'xylophone' }] };
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: never) => {
    if (method === 'messages.find') return { messages: [said], offsets: [399], before: null };
    if (method === 'messages.list') await gate;
    return call(method as never, params);
  }) as never);
  input.value = 'xylophone';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await vi.waitFor(() => expect(held('m-long-399')).toBe(true));
  expect(held('m-long-100')).toBe(false);

  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  if (went) {
    timeline.scrollTop += 300;
    timeline.dispatchEvent(new WheelEvent('wheel', { deltaY: 300, bubbles: true }));
    timeline.dispatchEvent(new Event('scroll'));
    await settle();
  }
  release();
  await vi.waitFor(() => expect(held('m-long-100')).toBe(true), { timeout: 5_000 });
  const back = () => Math.abs(place() ?? Infinity) < ESTIMATE;
  // The pages beside theirs land meanwhile: no late read takes a reader who went on back, and the place of one who waits holds.
  for (let frame = 0; frame < 5; frame += 1) { await new Promise(resolve => requestAnimationFrame(resolve)); await settle(); if (went) expect(back()).toBe(false); }
  if (!went) await vi.waitFor(() => expect(back()).toBe(true), { timeout: 5_000 });
});

test('a match screens below the top of its row stays in view when the rows are measured after the jump', async () => {
  const messages = thread(200);
  const wanted = messages[10]!;
  wanted.parts = [{ type: 'text', text: 'xylophone' }];
  stubLayout(messages.length * ESTIMATE);
  const observers: ResizeObserverCallback[] = [];
  vi.stubGlobal('ResizeObserver', class { constructor(callback: ResizeObserverCallback) { observers.push(callback); } observe() {} unobserve() {} disconnect() {} });
  store.findOpen = true;
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  const input = await vi.waitFor(() => {
    const found = document.querySelector<HTMLInputElement>('[data-testid=find-input]');
    if (!found) throw new Error('the find bar is not drawn yet');
    return found;
  }, { timeout: 8_000 });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const column = articles()[0]!.parentElement!;
  const row = () => document.querySelector<HTMLElement>(`[data-mid="${wanted.id}"]`);
  // The row that holds the match is 3,000 px tall, and the match stands 2,500 px into it.
  const tall = (node: Element) => node === row() ? 3_000 : node instanceof HTMLElement && node.dataset['mid'] ? ESTIMATE : Number.parseFloat((node as HTMLElement).style.height) || 0;
  const above = (node: Element | null) => { let sum = 0; for (let one = node?.previousElementSibling; one; one = one.previousElementSibling) sum += tall(one); return sum; };
  const rects = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    return this.parentElement === column ? new DOMRect(0, above(this) - timeline.scrollTop, 300, tall(this)) : new DOMRect(0, 0, 300, VIEW_HEIGHT);
  });
  const ranged = Range.prototype.getBoundingClientRect;
  const match = () => above(row()) + 2_500 - timeline.scrollTop;
  Range.prototype.getBoundingClientRect = () => new DOMRect(0, match(), 60, 20);
  onTestFinished(() => { rects.mockRestore(); Range.prototype.getBoundingClientRect = ranged; vi.unstubAllGlobals(); store.findOpen = false; });

  input.value = 'xylophone';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await vi.waitFor(() => { expect(row()).not.toBeNull(); expect(match()).toBe(VIEW_HEIGHT / 2); });
  observers.at(-1)!([row()!].map(target => ({ target, borderBoxSize: [{ blockSize: 3_000, inlineSize: 300 }] }) as unknown as ResizeObserverEntry), {} as ResizeObserver);
  await settle();
  for (let frame = 0; frame < 3; frame += 1) { await new Promise(resolve => requestAnimationFrame(resolve)); await settle(); }
  expect(match()).toBe(VIEW_HEIGHT / 2);
});

test('a place read inside a long message is saved by message with its row, and opened again on that row', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, heavy: true });
  await openWhole(live, 't-heavy');
  const messages = live.openThread?.messages ?? [];
  const giant = giantOf(messages);
  openSteps(giant.turnId);
  stubLayout(60_000);
  // jsdom lays nothing out: every row reports a box that reaches the viewport, so the first one drawn is the anchor.
  const measured = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function (this: Element) {
    return this instanceof HTMLElement && this.dataset['mid'] ? new DOMRect(0, -30, 800, 400) : new DOMRect(0, 0, 800, VIEW_HEIGHT);
  };
  onTestFinished(() => { Element.prototype.getBoundingClientRect = measured; });

  // Opened on a row deep in the giant message: the page draws it, at the place its offset says.
  const row = `${giant.id}#6`;
  live.readingPositions.set('t-heavy', { top: 0, pinned: false, heights: new Map(), anchor: { id: giant.id, offset: -30, row }, height: VIEW_HEIGHT });
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-heavy', messages } });
  await settle();
  expect(document.querySelector(`[data-mid="${CSS.escape(row)}"]`)).not.toBeNull();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  expect(timeline.scrollTop).toBeGreaterThan(1000);

  // Left as it was opened, the place saved is the one restored.
  await unmount(running!); running = null;
  expect(live.readingPositions.get('t-heavy')?.anchor).toEqual({ id: giant.id, offset: -30, row });

  // A press takes the list back from the restore; from then on the anchor is read from the rows on the page.
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-heavy', messages } });
  await settle();
  for (let press = 0; press < 2; press += 1) document.querySelector<HTMLElement>('[data-testid=timeline]')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  const first = rowsDrawn()[0]!.dataset['mid']!;
  expect(first).not.toBe(row);
  expect(first.startsWith(`${giant.id}#`)).toBe(true);
  await unmount(running!); running = null;
  // The store asks the core for the page around a message: the anchor names it, never a row.
  expect(live.readingPositions.get('t-heavy')?.anchor).toEqual({ id: giant.id, offset: -30, row: first });
});

test('a place read on a letter from another agent is saved by the message above it, which the core knows', async ({ ready }) => {
  const { store: live } = await ready({ delayMs: 0 });
  await live.open('t-trace');
  const thread = live.openThread!;
  thread.memoryEvents = [];
  const said = (id: string, createdAt: number): Message => ({ id, threadId: thread.id, turnId: id, role: 'assistant', state: 'complete', createdAt, parts: [{ type: 'text', text: id }] });
  thread.messages = [said('m-first', 10), said('m-above', 20), said('m-below', 40)];
  const self = { coreId: 'core-local', threadId: thread.id };
  live.coordination = {
    self, config: { mode: 'brief', resources: '', remote: true, paused: false }, sent: 0, sendLimit: null, wakes: 0, wakeLimit: null,
    messages: [{
      id: 'ltr_1', from: { coreId: 'core-remote', threadId: 'remote-agent', title: 'Agent', machine: 'PC', resources: '', status: 'idle', mode: 'brief' },
      to: self, toTitle: 'Agent', text: 'Wait before restart.', replyTo: null, createdAt: 30, expiresAt: 1000, status: 'delivered', error: null
    }]
  };
  stubLayout(6_000);
  // The letter is the first row that reaches the viewport.
  const letter = 'coordination:ltr_1', measured = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function (this: Element) {
    const mid = this instanceof HTMLElement ? this.dataset['mid'] : undefined;
    return mid ? new DOMRect(0, mid === letter ? -30 : mid === 'm-below' ? 370 : -900, 800, 400) : new DOMRect(0, 0, 800, VIEW_HEIGHT);
  };
  onTestFinished(() => { Element.prototype.getBoundingClientRect = measured; });
  live.readingPositions.set(thread.id, { top: 900, pinned: false, heights: new Map() });
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: thread.id, messages: thread.messages } });
  await settle();
  expect(rowsDrawn().map(node => node.dataset['mid'])).toContain(letter);
  document.querySelector<HTMLElement>('[data-testid=timeline]')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  await unmount(running!); running = null;
  expect(live.readingPositions.get(thread.id)?.anchor).toEqual({ id: 'm-above', offset: -30, row: letter });
});

test('a phone keeps the buttons under the last prompt and answer, shows another prompt\'s on a tap and offers no fork', async ({ ready }) => {
  window.localStorage.clear();
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {} }));
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const messages = live.openThread?.messages ?? [];
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();

  const prompts = () => [...document.querySelectorAll<HTMLElement>('article.message.user')];
  const last = prompts().at(-1)!, earlier = prompts().at(-2)!;
  expect(last.hasAttribute('data-latest')).toBe(true);
  expect(earlier.hasAttribute('data-latest')).toBe(false);
  expect(document.querySelector('article.message.assistant[data-latest] [data-testid=message-actions]')).not.toBeNull();
  expect(document.querySelector('[data-testid=message-fork]')).toBeNull();

  const bubble = () => earlier.querySelector<HTMLElement>('.bubble')!;
  bubble().click(); flushSync();
  expect(earlier.hasAttribute('data-revealed')).toBe(true);
  // Its own buttons keep the row; a second tap on the bubble, or one anywhere else, puts it away.
  earlier.querySelector<HTMLButtonElement>('[data-testid=message-copy]')!.click(); flushSync();
  expect(earlier.hasAttribute('data-revealed')).toBe(true);
  bubble().click(); flushSync();
  expect(earlier.hasAttribute('data-revealed')).toBe(false);
  bubble().click(); flushSync();
  document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true })); flushSync();
  expect(earlier.hasAttribute('data-revealed')).toBe(false);
});

test.for(['queued', 'running', 'error', 'stopped'] as const)('an unanswered %s prompt behind a finished turn keeps the buttons of the answer before it on a phone', async (status, { ready }) => {
  window.localStorage.clear();
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {} }));
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const thread = live.openThread!;
  const messages = thread.messages;
  const answer = messages.findLast((message) => message.role === 'assistant')!;
  // Its turn has not answered yet: the newest turn has no answer row.
  thread.turns.push({ id: `turn-${status}`, threadId: 't-long', status, queuedAt: Date.now(), startedAt: status === 'queued' ? null : Date.now(), finishedAt: status === 'error' || status === 'stopped' ? Date.now() : null, usage: null, error: status === 'error' ? 'rate limit' : null });
  messages.push({ id: `m-${status}`, threadId: 't-long', turnId: `turn-${status}`, role: 'user', parts: [{ type: 'text', text: 'and then?' }], state: 'complete', createdAt: Date.now() });
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();

  expect(document.querySelector(`[data-mid="m-${status}"]`)?.closest('article')?.hasAttribute('data-latest')).toBe(true);
  expect(document.querySelector(`[data-mid="${answer.id}"]`)?.closest('article')?.hasAttribute('data-latest')).toBe(true);
  expect(document.querySelector(`[data-mid="${answer.id}"]`)?.closest('article')?.querySelector('[data-testid=message-actions]')).not.toBeNull();
});

// A reply the timeline hides was the phone's last answer: the real answer above it lost its buttons and its footer.
const HIDDEN_AFTER: Array<[string, { quiet?: true; execution: object }, string, Message['parts']]> = [
  ['a cache ping', { execution: { operation: 'keepalive' } }, 'Reply with the single word ok.', [{ type: 'text', text: 'ok' }]],
  ['a folded quiet wake', { quiet: true, execution: { operation: 'event', opensRequest: true } }, 'A pull request changed.', [{ type: 'text', text: '[quiet] nothing new' }]],
  ['an automatic compaction', { execution: { operation: 'compact', automatic: true } }, 'Compacting the conversation.', [{ type: 'compaction', trigger: 'auto', preTokens: 51_100, postTokens: 10_800 }]],
];
test.for(HIDDEN_AFTER)('%s after the last answer leaves that answer\'s buttons and resting line on a phone', async ([, turn, opening, parts], { ready }) => {
  window.localStorage.clear();
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {} }));
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const thread = live.openThread!;
  const messages = thread.messages;
  const answer = messages.findLast((message) => message.role === 'assistant')!;
  const answered = thread.turns.find((current) => current.id === answer.turnId)!;
  Object.assign(answered, { status: 'done', finishedAt: answered.finishedAt ?? answered.startedAt });
  const at = Date.now();
  thread.turns.push({ id: 'turn-hidden', threadId: 't-long', status: 'done', queuedAt: at, startedAt: at, finishedAt: at + 1, usage: null, error: null, ...turn, execution: { providerId: thread.providerId, accountId: thread.accountId, model: thread.model, effort: thread.effort, speed: thread.speed ?? null, ...turn.execution } } as Turn);
  messages.push(
    { id: 'm-hidden-open', threadId: 't-long', turnId: 'turn-hidden', role: 'system', parts: [{ type: 'text', text: opening }], state: 'complete', createdAt: at },
    { id: 'm-hidden', threadId: 't-long', turnId: 'turn-hidden', role: 'assistant', parts, state: 'complete', createdAt: at + 1 });
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages, resting: answered.id } });
  await settle();

  expect(document.querySelector('[data-mid="m-hidden"]')).toBeNull();
  const row = document.querySelector(`[data-mid="${answer.id}"]`)?.closest('article');
  expect(row?.hasAttribute('data-latest')).toBe(true);
  expect(row?.querySelector('[data-testid=turn-summary]')?.classList.contains('resting')).toBe(true);
});

test('a tool-only wake on a phone keeps its resting line and buttons on the same row', async ({ ready }) => {
  window.localStorage.clear();
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {} }));
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const { store: live } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(live);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
  await openAgent(live, mira.id);
  const thread = live.openThread!;
  const answer = thread.messages.findLast((message) => message.role === 'assistant')!;
  const at = Date.now();
  thread.turns.push({
    id: 'turn-tool-wake', threadId: thread.id, status: 'done', queuedAt: at, startedAt: at, finishedAt: at + 5_000, usage: null, error: null,
    execution: { providerId: thread.providerId, accountId: thread.accountId, model: thread.model, effort: thread.effort, speed: thread.speed ?? null, operation: 'routine', opensRequest: true },
  } as Turn);
  thread.messages.push(
    { id: 'm-wake-open', threadId: thread.id, turnId: 'turn-tool-wake', role: 'system', state: 'complete', createdAt: at, parts: [{ type: 'text', text: 'Routine check' }] },
    { id: 'm-wake-tool', threadId: thread.id, turnId: 'turn-tool-wake', role: 'assistant', state: 'complete', createdAt: at + 1, parts: [{ type: 'tool', toolId: 't-1', name: 'Bash', input: { command: 'ls' }, output: 'ok', status: 'done' }] },
  );
  stubLayout(thread.messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: thread.id, messages: thread.messages, resting: 'turn-tool-wake' } });
  await settle();

  const wakeRow = document.querySelector<HTMLElement>('article[data-turn="turn-tool-wake"]');
  const priorRow = document.querySelector<HTMLElement>(`[data-mid="${answer.id}"]`)?.closest('article');
  expect(wakeRow?.hasAttribute('data-latest')).toBe(true);
  expect(wakeRow?.querySelector('[data-testid=turn-summary]')?.classList.contains('resting')).toBe(true);
  expect(wakeRow?.querySelector('[data-testid=message-actions]')).not.toBeNull();
  expect(priorRow?.hasAttribute('data-latest')).toBe(false);
});

test('at phone width, keyboard focus inside an earlier unmarked answer mounts its summary, pointer focus does not, and unmount clears it', async ({ createStore }) => {
  window.localStorage.clear();
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {} }));
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const done = (id: string, at: number) => ({ ...thread.turns[0]!, id, startedAt: at, finishedAt: at + 60_000, status: 'done' as const });
  thread.turns = [done('turn-a', 1), done('turn-b', 100_000)];
  thread.memoryEvents = [];
  const msg = (id: string, turnId: string, role: Message['role'], text: string): Message => ({ id, threadId: thread.id, turnId, role, state: 'complete', createdAt: 1, parts: [{ type: 'text', text }] });
  thread.messages = [
    msg('m-u1', 'turn-a', 'user', 'First question'),
    msg('m-a1', 'turn-a', 'assistant', 'See [earlier doc](https://example.com/a).'),
    msg('m-a2', 'turn-a', 'assistant', 'Done with first.'),
    msg('m-u2', 'turn-b', 'user', 'Second question'),
    msg('m-b1', 'turn-b', 'assistant', 'Latest answer.'),
  ];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages, resting: 'turn-b' } });
  flushSync();

  const summaryOf = (turnId: string) => document.querySelector<HTMLElement>(`article[data-turn="${turnId}"] [data-testid=turn-summary]`);
  const link = document.querySelector<HTMLElement>('[data-mid="m-a1"] a')!;
  // A pointer tap on a link in an earlier answer does not mount its summary.
  document.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  link.focus(); flushSync();
  expect(summaryOf('turn-a')).toBeNull();

  // Switching to keyboard on the already-focused link (no new focusin) reveals its summary,
  // and clicking while it stays focused clears it again.
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
  flushSync();
  expect(summaryOf('turn-a')).not.toBeNull();
  expect(summaryOf('turn-a')?.classList.contains('pointed')).toBe(true);
  expect(document.querySelector('[data-mid="m-a2"]')?.closest('article')?.hasAttribute('data-revealed')).toBe(true);
  // Pressing Copy inside a keyboard-revealed narrow summary hands off to tap-reveal instead of unmounting before click.
  const copy = summaryOf('turn-a')!.querySelector<HTMLButtonElement>('[data-testid=message-copy]')!;
  copy.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  flushSync();
  expect(summaryOf('turn-a')).not.toBeNull();
  expect(copy.isConnected).toBe(true);
  // Clicking outside the summary closes it again.
  document.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  flushSync();
  expect(summaryOf('turn-a')).toBeNull();

  // Keyboard navigation mounts the summary and sets data-revealed.
  link.blur(); flushSync();
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
  link.focus(); flushSync();
  expect(summaryOf('turn-a')).not.toBeNull();
  expect(summaryOf('turn-a')?.classList.contains('pointed')).toBe(true);
  expect(document.querySelector('[data-mid="m-a2"]')?.closest('article')?.hasAttribute('data-revealed')).toBe(true);

  // Focusing outside the timeline after an in-place unmount (without focusout) still clears focus state.
  const outside = document.createElement('button');
  document.body.appendChild(outside);
  onTestFinished(() => outside.remove());
  link.remove();
  outside.focus(); flushSync();
  expect(summaryOf('turn-a')).toBeNull();

  // Removing a whole focused row during a render update also clears focus state.
  thread.messages.splice(1, 0, msg('m-a1b', 'turn-a', 'assistant', 'See [second link](https://example.com/b).'));
  flushSync();
  const second = document.querySelector<HTMLElement>('[data-mid="m-a1b"] a')!;
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
  second.focus(); flushSync();
  expect(summaryOf('turn-a')).not.toBeNull();
  thread.messages.splice(1, 1);
  flushSync();
  expect(document.querySelector('[data-mid="m-a1b"]')).toBeNull();
  expect(summaryOf('turn-a')).toBeNull();
});

test('on a phone, a turn whose summary sits under a steering prompt keeps its buttons reachable by tap, keyboard and when a newer prompt is unanswered', async ({ createStore }) => {
  window.localStorage.clear();
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {} }));
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const { store: owner, client } = createStore({ delayMs: 0 });
  owner.attach(client); await owner.connect(); await owner.open('t-trace');
  const thread = owner.openThread!;
  const base = thread.turns[0]!;
  thread.turns = [
    { ...base, id: 'turn-early-steered', startedAt: 1, finishedAt: 30_000, status: 'done' as const },
    { ...base, id: 'turn-steered', startedAt: 40_000, finishedAt: 60_000, status: 'done' as const },
    { ...base, id: 'turn-next', startedAt: 100_000, finishedAt: null, status: 'running' as const },
  ];
  thread.memoryEvents = [];
  const msg = (id: string, turnId: string, role: Message['role'], text: string, extra: Message['parts'] = []): Message => ({ id, threadId: thread.id, turnId, role, state: 'complete', createdAt: 1, parts: [{ type: 'text', text }, ...extra] });
  thread.messages = [
    msg('m-e0', 'turn-early-steered', 'user', 'Earlier task'),
    msg('m-e1', 'turn-early-steered', 'assistant', 'See [early link](https://example.com/early).'),
    msg('m-e2', 'turn-early-steered', 'user', 'Steer early', [{ type: 'file', mimeType: 'text/plain', data: 'aGVsbG8=', name: 'note.txt' }]),
    msg('m-u1', 'turn-steered', 'user', 'Start task'),
    msg('m-a1', 'turn-steered', 'assistant', 'Working on it.'),
    msg('m-steer', 'turn-steered', 'user', 'Actually skip step 2'),
    msg('m-u2', 'turn-next', 'user', 'Next question'),
  ];
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: thread.id, messages: thread.messages, resting: null } });
  flushSync();

  const steerArticle = document.querySelector<HTMLElement>('[data-mid="m-steer"]')?.closest('article');
  const summary = steerArticle?.querySelector<HTMLElement>('[data-testid=turn-summary]');
  expect(steerArticle?.hasAttribute('data-latest')).toBe(false);
  expect(summary).not.toBeNull();
  expect(summary?.hasAttribute('data-tucked')).toBe(false);
  expect(summary?.querySelector('[data-testid=message-actions]')).not.toBeNull();

  // Earlier steered turn: Tab from the assistant link to Copy inside the steering row's summary keeps the summary mounted.
  const earlySummary = () => document.querySelector<HTMLElement>('[data-mid="m-e2"]')?.closest('article')?.querySelector<HTMLElement>('[data-testid=turn-summary]');
  expect(earlySummary()).toBeNull();
  const earlyLink = document.querySelector<HTMLElement>('[data-mid="m-e1"] a')!;
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
  earlyLink.focus(); flushSync();
  const earlyCopy = earlySummary()?.querySelector<HTMLButtonElement>('[data-testid=message-copy]');
  expect(earlyCopy).not.toBeNull();
  earlyCopy!.focus(); flushSync();
  expect(earlySummary()).not.toBeNull();
  expect(earlyCopy!.isConnected).toBe(true);
  earlyCopy!.blur(); flushSync();
  expect(earlySummary()).toBeNull();

  // Tapping the earlier steered answer and then pressing Copy under its steering prompt keeps it open across pointerdown and click.
  document.querySelector<HTMLElement>('[data-mid="m-e1"]')!.click(); flushSync();
  const tappedCopy = earlySummary()?.querySelector<HTMLButtonElement>('[data-testid=message-copy]');
  expect(tappedCopy).not.toBeNull();
  tappedCopy!.dispatchEvent(new Event('pointerdown', { bubbles: true })); flushSync();
  expect(tappedCopy!.isConnected).toBe(true);
  tappedCopy!.click(); flushSync();
  expect(earlySummary()).not.toBeNull();
  // Tapping outside closes it.
  document.body.dispatchEvent(new Event('pointerdown', { bubbles: true })); flushSync();
  expect(earlySummary()).toBeNull();

  // Tapping the earlier steering prompt itself and then pressing "i" inside its summary keeps the summary open and opens the tip.
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  const earlySteer = document.querySelector<HTMLElement>('[data-mid="m-e2"]')!;
  earlySteer.click(); flushSync();
  const earlyDetails = earlySummary()?.querySelector<HTMLButtonElement>('[data-testid=turn-details]');
  expect(earlyDetails).not.toBeNull();
  earlyDetails!.dispatchEvent(new Event('pointerdown', { bubbles: true })); flushSync();
  expect(earlyDetails!.isConnected).toBe(true);
  earlyDetails!.click(); flushSync();
  expect(earlySummary()).not.toBeNull();
  expect(earlyDetails!.getAttribute('aria-expanded')).toBe('true');
  document.body.dispatchEvent(new Event('pointerdown', { bubbles: true })); flushSync();
  expect(earlySummary()).toBeNull();

  // Keyboard focus on a visible attachment link inside the earlier steering prompt keeps its turn summary mounted.
  const steerAttachment = earlySteer.querySelector<HTMLAnchorElement>('a');
  expect(steerAttachment).not.toBeNull();
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
  steerAttachment!.focus(); flushSync();
  expect(earlySummary()).not.toBeNull();
  steerAttachment!.blur(); flushSync();
  expect(earlySummary()).toBeNull();

  // Once the running next turn streams thinking and even if it stops or fails without a card before answering,
  // the previous settled steered turn keeps its buttons AND the stopped/failed turn stays untucked with its Retry button.
  thread.messages.push({ id: 'm-next-tool', threadId: thread.id, turnId: 'turn-next', role: 'assistant', state: 'streaming', createdAt: 2, parts: [{ type: 'thinking', text: 'checking' }] });
  flushSync();
  const settledAfterStream = () => document.querySelector<HTMLElement>('[data-mid="m-steer"]')?.closest('article')?.querySelector<HTMLElement>('[data-testid=turn-summary]');
  const nextSummary = () => document.querySelector<HTMLElement>('[data-mid="m-next-tool"]')?.closest('article')?.querySelector<HTMLElement>('[data-testid=turn-summary]');
  expect(settledAfterStream()).not.toBeNull();
  expect(settledAfterStream()?.hasAttribute('data-tucked')).toBe(false);
  expect(settledAfterStream()?.querySelector('[data-testid=message-actions]')).not.toBeNull();
  for (const status of ['stopped', 'error'] as const) {
    thread.turns = thread.turns.map(current => current.id === 'turn-next' ? { ...current, status, finishedAt: 105_000, error: null } : current);
    flushSync();
    expect(settledAfterStream()?.hasAttribute('data-tucked')).toBe(false);
    expect(settledAfterStream()?.querySelector('[data-testid=message-actions]')).not.toBeNull();
    expect(nextSummary()).not.toBeNull();
    expect(nextSummary()?.hasAttribute('data-tucked')).toBe(false);
    expect(nextSummary()?.querySelector('[data-testid=message-copy]')).toBeNull();
    expect(nextSummary()?.querySelector('[data-testid=message-retry]')).not.toBeNull();
  }
  // A stopped automatic wake with no user prompt and no answer text hides both Copy and Retry.
  thread.turns = [...thread.turns, { ...base, id: 'turn-wake-stop', startedAt: 110_000, finishedAt: 112_000, status: 'stopped', execution: { providerId: thread.providerId, accountId: thread.accountId, model: thread.model, effort: thread.effort, speed: thread.speed ?? null, operation: 'routine', opensRequest: true } } as Turn];
  thread.messages.push({ id: 'm-wake-stop', threadId: thread.id, turnId: 'turn-wake-stop', role: 'system', state: 'complete', createdAt: 3, parts: [{ type: 'text', text: 'Routine check' }] });
  flushSync();
  const wakeStopSummary = document.querySelector<HTMLElement>('article[data-turn="turn-wake-stop"] [data-testid=turn-summary]');
  expect(wakeStopSummary).not.toBeNull();
  expect(wakeStopSummary?.querySelector('[data-testid=message-copy]')).toBeNull();
  expect(wakeStopSummary?.querySelector('[data-testid=message-retry]')).toBeNull();
});

for (const browser of ['Chrome, which moves the page itself', 'a browser that does not']) test(`rows that weigh more than they were counted for move nothing under a reader who leaves the bottom, in ${browser}`, async () => {
  const messages = thread(200);
  stubLayout(messages.length * ESTIMATE);
  const observers: ResizeObserverCallback[] = [];
  vi.stubGlobal('ResizeObserver', class { constructor(callback: ResizeObserverCallback) { observers.push(callback); } observe() {} unobserve() {} disconnect() {} });
  onTestFinished(() => { vi.unstubAllGlobals(); });
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  // Laid out as a browser does, each row under the ones before it, eight times its estimate and a fraction of a pixel.
  const column = articles()[0]!.parentElement!;
  const tall = (node: Element) => node instanceof HTMLElement && node.dataset['mid'] ? 8 * ESTIMATE + 0.37 + Number(node.dataset['gap']) : Number.parseFloat((node as HTMLElement).style.height) || 0;
  const above = (node: Element | null) => { let sum = 0; for (let one = node?.previousElementSibling; one; one = one.previousElementSibling) sum += tall(one); return sum; };
  const rects = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    if (over !== null) { timeline.scrollTop += above(read) - over; over = above(read); }
    return this.parentElement === column ? new DOMRect(0, above(this) - timeline.scrollTop, 300, tall(this) - Number((this as HTMLElement).dataset['gap'] ?? 0)) : new DOMRect(0, 0, 300, VIEW_HEIGHT);
  });
  onTestFinished(() => rects.mockRestore());
  const read = articles().at(-1)!;
  /** What stood over the row read when the page was last laid out: Chrome takes the difference, its scroll event a frame away. */
  let over: number | null = null;
  // The row at the end is measured alone: the others leave the page at their estimate.
  observers.at(-1)!([read].map(target => ({ target, borderBoxSize: [{ blockSize: target.getBoundingClientRect().height, inlineSize: 300 }] }) as unknown as ResizeObserverEntry), {} as ResizeObserver);
  await new Promise(resolve => requestAnimationFrame(resolve));
  await settle();
  scrollHeight = above(read) + tall(read);
  timeline.scrollTop = scrollHeight - VIEW_HEIGHT;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  const from = read.getBoundingClientRect().top;
  if (browser.startsWith('Chrome')) over = above(read);
  const built = new Set<string>();
  const building = new MutationObserver(records => { for (const { addedNodes } of records) for (const node of addedNodes) if (node instanceof HTMLElement && node.dataset['mid']) built.add(node.dataset['mid']); });
  building.observe(column, { childList: true });
  onTestFinished(() => building.disconnect());
  for (let step = 1; step <= 20; step += 1) {
    const had = built.size;
    timeline.scrollTop -= 90;
    timeline.dispatchEvent(new Event('scroll'));
    await settle();
    expect(read.isConnected).toBe(true);
    expect(Math.abs(read.getBoundingClientRect().top - from - step * 90)).toBeLessThan(1);
    // The rows next to the reader, not one screen of them after the other up to the head of the thread.
    expect(built.size - had).toBeLessThanOrEqual(OVERSCAN);
  }
  // Rows came in above, and none of them pushed what was read.
  expect(built.size).toBeGreaterThan(2);
});

test('a reader who leaves the bottom just as the answer grew by several screens keeps the row they read', async () => {
  const messages = thread(200);
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const [read, before] = [articles().at(-1)!, articles().at(-2)!];
  // The list followed what grew in the frame that drew it, and weighs it in the next one: the wheel comes between.
  scrollHeight += 5 * VIEW_HEIGHT;
  timeline.scrollTop = scrollHeight - VIEW_HEIGHT;
  timeline.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true }));
  timeline.scrollTop -= 300;
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(read.isConnected).toBe(true);
  expect(before.isConnected).toBe(true);
});

test('the rows a selection ends in stay drawn as it is dragged over other screens, until it is gone or left far behind', async () => {
  const messages = thread(400);
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-long', messages } });
  await settle();
  const timeline = document.querySelector<HTMLElement>('[data-testid=timeline]')!;
  const read = async (rows: number) => { timeline.scrollTop = scrollHeight - rows * ESTIMATE; timeline.dispatchEvent(new Event('scroll')); await settle(); };
  await read(20);
  const from = articles().at(-1)!, words = document.createTreeWalker(from, NodeFilter.SHOW_TEXT).nextNode()!;
  const select = async (to: Node | null) => {
    if (to) document.getSelection()!.setBaseAndExtent(words, 0, to, 1); else document.getSelection()!.removeAllRanges();
    document.dispatchEvent(new Event('selectionchange'));
    await settle();
  };
  await select(document.createTreeWalker(articles()[0]!, NodeFilter.SHOW_TEXT).nextNode());
  await read(80);
  expect(from.isConnected).toBe(true);
  // Every row between is there to be copied.
  expect(articles().length).toBeGreaterThan(75);
  await read(300);
  expect(from.isConnected).toBe(false);
  expect(articles().length).toBeLessThan(40);

  await read(80);
  await select(document.createTreeWalker(articles().at(-1)!, NodeFilter.SHOW_TEXT).nextNode());
  await select(null);
  expect(articles().length).toBeLessThan(40);
});

test('a thread over several days reads by day, its wakes on a line each, its compactions on the lines of their turns', async ({ createStore }) => {
  const { store: owner, client } = createStore({ delayMs: 0, readability: true });
  owner.attach(client);
  await owner.connect();
  await owner.open('t-readable');
  stubLayout(1200);
  running = mount(MessageList, { target: document.body, props: { store: owner, threadId: 't-readable', messages: owner.openThread!.messages } });
  flushSync();
  const all = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)].map(node => node.textContent?.replace(/\s+/g, ' ').trim());
  // Two days ago, yesterday, today: a divider where the day changes, the first message's day included.
  expect(all('day-divider').slice(1)).toEqual(['Yesterday', 'Today']);
  expect(all('day-divider')).toHaveLength(3);
  // The pull request's watch and the delegation open on a short line of their own, not a message: where it came from, what happened, its time.
  const wakes = [...document.querySelectorAll<HTMLElement>('[data-testid="wake-marker"]')];
  expect(wakes.map(wake => [wake.querySelector('[data-testid="wake-origin"]')?.textContent, wake.querySelector('[data-testid="wake-result"]')?.textContent ?? ''])).toEqual([['Pull request #904', 'new comments'], ['Pull request #904', 'checks passed'], ['Agent delegation', '']]);
  expect(wakes.every(wake => wake.querySelector('time')?.textContent)).toBe(true);
  // The rule across the column is the date's alone.
  expect(document.querySelectorAll('[data-testid="wake-marker"] .rule')).toHaveLength(0);
  expect(document.querySelectorAll('[data-testid="day-divider"] .rule')).toHaveLength(6);
  // What the agent read unfolds in place, from the line itself.
  const unfold = wakes[1]!.querySelector('button')!;
  expect(unfold.getAttribute('aria-expanded')).toBe('false');
  unfold.click();
  flushSync();
  expect(unfold.getAttribute('aria-expanded')).toBe('true');
  expect(wakes[1]!.nextElementSibling?.classList.contains('open')).toBe(true);
  expect(wakes[1]!.nextElementSibling?.querySelector('[data-testid="wake-prompt"]')?.textContent).toContain('Boite is watching this pull request');
  expect(document.querySelector('[data-testid="message-system"]')).toBeNull();
  // Neither compaction takes a row: the mid-turn one and the automatic one after it are on the line of their turn.
  expect(document.querySelector('[data-testid="compaction-part"]')).toBeNull();
  expect(all('tool-group')).toEqual([]);
  expect(all('turn-compaction')).toEqual(['summarized 201.2K → 13.4K', 'summarized 76K → 9.7K']);
  // The narration between calls is not an answer: it waits with them.
  expect(document.querySelector('[data-testid="timeline"]')!.textContent).not.toContain('Sol reviews it before I open');
  // Every turn that worked folds its steps, the last one only spoke. The request's time adds each turn's own and the hour the delegated review ran, never the night the watch waited.
  expect(all('turn-steps').length).toBe(4);
  // A wake's line names that sum as the total; the reply's own share stands beside it.
  expect(all('turn-elapsed')).toEqual(['Worked for 22m 00s', 'Worked for 29m 00s in total', 'Worked for 30m 00s in total', 'Worked for 1h 38m in total', 'Worked for 1m 00s']);
  expect(all('turn-own-time')).toHaveLength(3);
});

test('a failed turn whose card holds Retry keeps its line\'s copy and fork, without a second Retry', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const thread = live.openThread!;
  const messages = thread.messages;
  const answer = messages.findLast((message) => message.role === 'assistant')!;
  const turn = thread.turns.find((entry) => entry.id === answer.turnId)!;
  turn.status = 'error';
  answer.parts.push({ type: 'error', message: 'Stopped: the tests failed.' });
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
  await settle();

  const article = document.querySelector(`[data-mid="${answer.id}"]`)!.closest('article')!;
  expect(article.querySelector('[data-testid=error-part]')).not.toBeNull();
  expect(article.querySelector('[data-testid=turn-summary] [data-testid=message-copy]')).not.toBeNull();
  expect(article.querySelector('[data-testid=turn-summary] [data-testid=message-fork]')).not.toBeNull();
  expect(article.querySelector('[data-testid=message-retry]')).toBeNull();
  // The card is the failure's one mark: no second alert icon, and the line keeps the time it failed.
  const line = article.querySelector('[data-testid=turn-summary]')!;
  expect(line.querySelector('.lucide-circle-alert')).toBeNull();
  expect(line.querySelector('.spinner')).toBeNull();
  expect(line.textContent).toContain(strings.chat.failedAt.split('{')[0]!.trim());
});

test('a palette match inside a proof reveals the recorded command', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  await store.open('t-trace');
  const messages = store.openThread!.messages;
  const proof = messages.at(-1)!;
  proof.parts = [{ type: 'text', proof: true, text: '```\necho samplecommand\nok\n```\n\nWindows pending.' }];
  store.messageSearchJump = { threadId: 't-trace', messageId: proof.id, query: 'samplecommand' };
  stubLayout(messages.length * ESTIMATE);
  running = mount(MessageList, { target: document.body, props: { store, threadId: 't-trace', messages } });
  await vi.waitFor(() => expect(document.querySelector('.proof pre')?.textContent).toBe('echo samplecommand'));
});

test('mounting a thread with a pending messageSearchJump lands on the target message and highlights it without snapping to bottom', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const thread = live.openThread!;
  const messages = thread.messages;
  const target = messages[10]!;
  const textPart = target.parts.find(part => part.type === 'text')!;
  const word = (textPart.type === 'text' ? textPart.text : '').match(/[A-Za-z]{4,}/)?.[0] ?? 'scheduler';
  const painted = new Map<string, { size: number }>();
  const prevCss = (globalThis as { CSS?: unknown }).CSS;
  const prevHighlight = (globalThis as { Highlight?: unknown }).Highlight;
  (globalThis as { CSS?: unknown }).CSS = { ...(prevCss as object | undefined), highlights: painted };
  (globalThis as { Highlight?: unknown }).Highlight = class FakeHighlight {
    size: number;
    constructor(...ranges: Range[]) { this.size = ranges.length; }
  };
  try {
    live.messageSearchJump = { threadId: 't-long', messageId: target.id, query: word };
    // t-long holds 400 messages in total; the tail page sits near the end.
    stubLayout(400 * ESTIMATE);
    running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
    await settle();
    const box = document.querySelector<HTMLDivElement>('[data-testid="timeline"]')!;
    expect(live.messageSearchJump).toBeNull();
    expect(box.classList.contains('below')).toBe(true);
    expect(box.scrollTop).toBeLessThan(box.scrollHeight - box.clientHeight - 100);
    expect(document.querySelector(`[data-mid="${target.id}"]`)).not.toBeNull();
    expect(painted.get('boite-message-search')?.size).toBeGreaterThan(0);
  } finally {
    (globalThis as { CSS?: unknown }).CSS = prevCss;
    (globalThis as { Highlight?: unknown }).Highlight = prevHighlight;
  }
});

test('a message search mark follows the row when its text draws again after the jump', async ({ ready }) => {
  window.localStorage.clear();
  const { store: live } = await ready({ delayMs: 0, long: true });
  await live.open('t-long');
  const messages = live.openThread!.messages;
  const target = messages[10]!;
  const textPart = target.parts.find(part => part.type === 'text')!;
  const word = (textPart.type === 'text' ? textPart.text : '').match(/[A-Za-z]{4,}/)?.[0] ?? 'scheduler';
  const painted = new Map<string, { ranges: Range[] }>();
  const prevCss = (globalThis as { CSS?: unknown }).CSS;
  const prevHighlight = (globalThis as { Highlight?: unknown }).Highlight;
  (globalThis as { CSS?: unknown }).CSS = { ...(prevCss as object | undefined), highlights: painted };
  (globalThis as { Highlight?: unknown }).Highlight = class FakeHighlight {
    ranges: Range[];
    constructor(...ranges: Range[]) { this.ranges = ranges; }
  };
  try {
    live.messageSearchJump = { threadId: 't-long', messageId: target.id, query: word };
    stubLayout(400 * ESTIMATE);
    running = mount(MessageList, { target: document.body, props: { store: live, threadId: 't-long', messages } });
    await settle();
    expect(painted.get('boite-message-search')?.ranges.length).toBeGreaterThan(0);
    // A long message's markdown lands after the jump: its text nodes are new, the mark is drawn on them again.
    const part = document.querySelector<HTMLElement>(`[data-mid="${target.id}"] [data-testid=text-part]`)!;
    part.replaceChildren(document.createTextNode(`drawn again: ${word}`));
    await vi.waitFor(() => expect(painted.get('boite-message-search')?.ranges[0]?.startContainer.isConnected).toBe(true));
    expect(painted.get('boite-message-search')?.ranges[0]?.toString()).toBe(word);
  } finally {
    (globalThis as { CSS?: unknown }).CSS = prevCss;
    (globalThis as { Highlight?: unknown }).Highlight = prevHighlight;
  }
});
