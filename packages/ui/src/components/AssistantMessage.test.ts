import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { messageSearchTerms, proofPart, type Message, type RequestId } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { strings } from '../lib/strings';
import { findHits, findRanges, paintMessageSearch, unfold } from '../lib/find';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import AssistantMessage from './AssistantMessage.svelte';
import UnaskedChoices from './UnaskedChoices.svelte';
import { SPLIT_FROM, TimelineRows, textSlice, type TextSlice } from '../lib/timeline-rows';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });
let live: { client: FakeClient; store: Store } | undefined;
// Registered after the unmount above, so it runs before it, where each test's finally used to.
afterEach(() => {
  if (live) {
    live.store.detach();
    live.client.close();
    live = undefined;
  }
});

/** A store on a fake client, opened on `t-trace`; the afterEach above detaches and closes both, failed or not. */
async function openTrace(): Promise<{ client: FakeClient; store: Store }> {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  live = { client, store };
  await store.connect();
  await store.open('t-trace');
  return live;
}

/** Mounts `message` the way the list draws it, then flushes. */
function show(store: Store, message: Message): void {
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, signedOut: null, showModel: false } });
  flushSync();
}

test('a proof keeps the result and note visible while its literal command opens on demand', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const command = "/bin/bash -lc 'python3 - <<PY\n# " + 'a'.repeat(SPLIT_FROM) + "\nprint(\"<b>```</b>\")\nPY'";
  const line = '**3 passed**';
  const proof = proofPart({ threadId: message.threadId, messageId: message.id, line, unchecked: 'Windows command pending.' }, [
    { type: 'tool', toolId: 'tool', name: 'Bash', status: 'done', input: { command }, output: line }
  ]);
  message.parts = [proof];
  expect(new TimelineRows().build([message])).toHaveLength(1);
  show(store, message);
  expect(document.querySelector('[data-testid=proof-output] summary')?.textContent).toContain('Command completed');
  expect(document.body.textContent).toContain(line);
  expect(document.body.textContent).toContain('Windows command pending.');
  expect(findRanges(document.body, 'command').map(range => range.startContainer.textContent)).toEqual(['Windows command pending.']);
  expect(document.body.textContent).not.toContain('python3');
  const toggle = document.querySelector<HTMLButtonElement>('button[aria-expanded=false]')!;
  toggle.click();
  flushSync();
  expect(toggle.getAttribute('aria-expanded')).toBe('true');
  await vi.waitFor(() => expect(document.querySelector('pre .hljs-built_in')?.textContent).toBe('print'));
  expect(document.querySelector('pre')?.textContent).toBe(command);
  expect(document.querySelector('pre b')).toBeNull();
  const writeText = vi.fn();
  const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
  try {
    document.querySelector<HTMLButtonElement>('.command button')!.click();
    expect(writeText).toHaveBeenCalledWith(command);
  } finally {
    if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard);
    else Reflect.deleteProperty(navigator, 'clipboard');
  }
  toggle.click();
  flushSync();
  expect(document.querySelector('pre')).toBeNull();
  message.parts = [{ type: 'text', text: proof.text }];
  flushSync();
  expect(document.querySelector('pre')?.textContent).toContain(command);
});

test('live paragraphs update without rebuilding completed prose when tools and reasoning arrive', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'streaming';
  message.parts = [
    { type: 'text', text: 'A complete paragraph.\n\nStill writing' },
    { type: 'tool', toolId: 'read', name: 'Read', input: {}, output: null, status: 'running' },
    { type: 'thinking', text: 'Checking files' }
  ];
  show(store, message);
  expect(document.querySelectorAll('[data-testid=paragraph]')).toHaveLength(1);
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('Still writing');
  const first = document.querySelector('[data-testid=paragraph]');
  if (message.parts[0]?.type !== 'text') throw new Error('missing text');
  message.parts[0].text += ' this paragraph';
  flushSync();
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('Still writing this paragraph');
  message.parts[0].text += '.\n\n';
  flushSync();
  expect(document.querySelectorAll('[data-testid=paragraph]')).toHaveLength(2);
  expect(document.querySelector('[data-testid=paragraph]')).toBe(first);
});

test('a view block being written shows a placeholder, never its half-written HTML, until it closes', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'streaming';
  message.parts = [{ type: 'text', text: 'Here it is.\n\nA card:\n```view\n<svg width="40" height="40"><circle' }];
  show(store, message);
  const part = () => document.querySelector('[data-testid=text-part]')!;
  expect(document.querySelectorAll('[data-testid=paragraph]')).toHaveLength(1);
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('A card:');
  expect(document.querySelector('[data-testid=drawing-pending]')).not.toBeNull();
  expect(part().textContent).not.toContain('<svg');
  if (message.parts[0]?.type !== 'text') throw new Error('missing text');
  message.parts[0].text += ' r="20"/></svg>\n```\n\nDone';
  flushSync();
  expect(document.querySelector('[data-testid=drawing-pending]')).toBeNull();
  expect(document.querySelector<HTMLElement>('.md-view')?.dataset.source).toBe('<svg width="40" height="40"><circle r="20"/></svg>');
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('Done');
});

test('a compaction a background copy made says so beside its counts', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const message: Message = { ...last, id: 'm-background', role: 'system', parts: [{ type: 'compaction', trigger: 'auto', preTokens: 184_000, postTokens: 31_000, background: true }] };
  show(store, message);
  expect(document.querySelector('[data-testid=compaction-part]')?.textContent?.replace(/\s+/g, ' ').trim()).toBe('Older messages summarized to make room, 184K to 31K tokens (in the background)');
});

test('a line naming a page the turn published cuts the answer there, without drawing again what is above it', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const view: Message = { id: 'm-orbit', threadId: message.threadId, turnId: message.turnId, role: 'assistant', state: 'complete', createdAt: message.createdAt, parts: [
    { type: 'artifact', id: 'a-orbit', name: 'orbit.html', mimeType: 'text/html', bytes: 10, view: { title: 'Orbit', height: 300, source: '.boite/views/orbit.html' } },
  ] };
  message.state = 'streaming';
  message.parts = [{ type: 'text', text: 'The orbit first.\n\n![Orbit](.boite/views/orbit.html)' }];
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, signedOut: null, showModel: false, views: [view] } });
  flushSync();
  const order = () => Array.from(document.querySelectorAll('[data-testid=text-run], [data-testid=inline-view], [data-testid=chat-file]')).map(node => node.getAttribute('data-testid') === 'text-run' ? 'text' : 'page');
  // The line being written is not shown as a raw link: the page takes its place once the line is complete.
  expect(document.querySelector('[data-testid=paragraph-pending]')).toBeNull();
  expect(order()).toEqual(['text']);
  const first = document.querySelector('[data-testid=paragraph]');
  if (message.parts[0]?.type !== 'text') throw new Error('missing text');
  message.parts[0].text += '\n\nThen the bars.';
  flushSync();
  expect(order()).toEqual(['text', 'page', 'text']);
  expect(document.querySelector('[data-testid=paragraph]')).toBe(first);
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('Then the bars.');
  expect(document.querySelector('[data-testid=text-part]')!.textContent).not.toContain('orbit.html');
  // A line naming no page of the turn stays text where it is.
  message.parts[0].text += '\n\n![Gone](gone.html)\n\nThe end.';
  message.state = 'complete';
  flushSync();
  expect(order()).toEqual(['text', 'page', 'text']);
  expect(document.querySelector('[data-testid=text-part]')!.textContent).toContain('GoneThe end.');
});

test('a line naming a file the turn attached draws its card there, with the line\'s caption under it', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const file = (id: string, source: string): Message => ({ id, threadId: message.threadId, turnId: message.turnId, role: 'assistant', state: 'complete', createdAt: message.createdAt, parts: [
    { type: 'file', name: source.split('/').at(-1)!, mimeType: 'application/pdf', data: 'JVBERi0=', source },
  ] });
  message.state = 'complete';
  message.parts = [{ type: 'text', text: 'The report.\n\n![The review, page 2 has the numbers](reports/review.pdf)\n\nThe log.\n\n![run.log](logs/run.log)\n\nDone.' }];
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, signedOut: null, showModel: false, views: [file('m-review', 'reports/review.pdf'), file('m-log', 'logs/run.log')] } });
  flushSync();
  const order = Array.from(document.querySelectorAll('[data-testid=text-run], [data-testid=placed-file]')).map(node => node.getAttribute('data-testid') === 'text-run' ? 'text' : 'file');
  expect(order).toEqual(['text', 'file', 'text', 'file', 'text']);
  expect(document.querySelectorAll('[data-testid=placed-file] [data-testid=chat-file]')).toHaveLength(2);
  // The caption is what the brackets say; a caption that only repeats the file's name is left out.
  expect(Array.from(document.querySelectorAll('[data-testid=placed-file-caption]')).map(node => node.textContent)).toEqual(['The review, page 2 has the numbers']);
  expect(Array.from(document.querySelectorAll('[data-testid=text-run]')).map(node => node.textContent?.trim())).toEqual(['The report.', 'The log.', 'Done.']);
  message.parts = [{ type: 'text', proof: true, text: '```\ncheck\npassed\n```\n\n![The review](reports/review.pdf)' }];
  flushSync();
  expect(document.querySelectorAll('[data-testid=placed-file] [data-testid=chat-file]')).toHaveLength(1);
});

test('a line naming a file that is no longer kept says so there, and asks for nothing', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const clip: Message = { id: 'm-clip', threadId: message.threadId, turnId: message.turnId, role: 'assistant', state: 'complete', createdAt: message.createdAt, parts: [
    { type: 'artifact', id: 'clip', name: 'demo.mp4', mimeType: 'video/mp4', bytes: 9, source: 'demo.mp4', gone: true },
  ] };
  const read = vi.spyOn(store, 'readArtifact');
  message.state = 'complete';
  message.parts = [{ type: 'text', text: 'The clip.\n\n![One prompt, two agents](demo.mp4)\n\nDone.' }];
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, signedOut: null, showModel: false, views: [clip] } });
  flushSync();
  const placed = document.querySelector('[data-testid=placed-file]')!;
  expect(placed.querySelector('[data-testid=gone-file]')?.textContent).toContain(strings.chat.gone.file);
  expect(placed.querySelector('[data-testid=placed-file-caption]')?.textContent).toBe('One prompt, two agents');
  expect(placed.querySelector('button')).toBeNull();
  expect(read).not.toHaveBeenCalled();
});

test('the slices of a long answer in a turn that published a page join into one bubble at their continuous ends', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const view: Message = { id: 'm-orbit', threadId: message.threadId, turnId: message.turnId, role: 'assistant', state: 'complete', createdAt: message.createdAt, parts: [
    { type: 'artifact', id: 'a-orbit', name: 'orbit.html', mimeType: 'text/html', bytes: 10, view: { title: 'Orbit', height: 300, source: '.boite/views/orbit.html' } },
  ] };
  const head = 'The first slice.\n\n';
  const middle = 'A middle slice with no page.\n\nIts second paragraph.\n\n';
  const placed = 'Before the page.\n\n![Orbit](.boite/views/orbit.html)\n\nAfter the page.\n\n';
  const text = `${head}${middle}${placed}The last slice.`;
  message.state = 'complete';
  message.parts = [{ type: 'text', text, complete: true }];
  const runs = (start: number, end?: number) => {
    if (mounted) unmount(mounted);
    mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, slice: end === undefined ? { start } : { start, end }, signedOut: null, showModel: false, views: [view] } });
    flushSync();
    return Array.from(document.querySelectorAll('[data-testid=text-run]')).map(node => `${node.classList.contains('joined-above') ? '^' : ''}${node.classList.contains('joined-below') ? 'v' : ''}`);
  };
  // A slice between two others, no page in it: one bubble joined above and below.
  expect(runs(head.length, head.length + middle.length)).toEqual(['^v']);
  // A slice placing a page: the bubble above the page joins the slice above, the one under it the slice below.
  expect(runs(head.length + middle.length, text.length - 'The last slice.'.length)).toEqual(['^', 'v']);
  // The first and the last slices join only on their inner side.
  expect(runs(0, head.length)).toEqual(['v']);
  expect(runs(text.length - 'The last slice.'.length)).toEqual(['^']);
});

test('a page placed exactly at a cut stands between two closed bubbles: the slices on its sides do not join', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const path = '.boite/views/orbit.html';
  const view: Message = { id: 'm-orbit', threadId: message.threadId, turnId: message.turnId, role: 'assistant', state: 'complete', createdAt: message.createdAt, parts: [
    { type: 'artifact', id: 'a-orbit', name: 'orbit.html', mimeType: 'text/html', bytes: 10, view: { title: 'Orbit', height: 300, source: path } },
  ] };
  const text = `Before the page.\n\n![Orbit](${path})\n\nAfter the page.`;
  message.state = 'complete';
  message.parts = [{ type: 'text', text, complete: true }];
  const runs = (slice: TextSlice) => {
    if (mounted) unmount(mounted);
    mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, slice, signedOut: null, showModel: false, views: [view] } });
    flushSync();
    return Array.from(document.querySelectorAll('[data-testid=text-run]')).map(node => `${node.classList.contains('joined-above') ? '^' : ''}${node.classList.contains('joined-below') ? 'v' : ''}`);
  };
  // Cut in front of the page's line: the slice above ends closed, the page opens the slice below.
  const page = text.indexOf('![');
  expect(textSlice(text, 0, page)).toEqual({ start: 0, end: page, pages: { below: [path] } });
  expect(runs(textSlice(text, 0, page))).toEqual(['']);
  expect(runs(textSlice(text, page))).toEqual(['']);
  // Cut under it: the slice below starts with its own top edge.
  const after = text.indexOf('After');
  expect(runs(textSlice(text, 0, after))).toEqual(['']);
  expect(runs(textSlice(text, after))).toEqual(['']);
  // Without the page among the turn's views the line is text, and the slices join.
  if (mounted) unmount(mounted);
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, slice: textSlice(text, after), signedOut: null, showModel: false, views: [] } });
  flushSync();
  expect(document.querySelector('[data-testid=text-part]')!.classList.contains('joined-above')).toBe(true);
});

/** A report cut in three slices, a "Plan" heading opening the middle one, then a call: `draw` mounts one slice the way the list does. */
async function slicedReport(): Promise<{ head: string; plan: string; draw: (slice: TextSlice) => void }> {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const head = `${'A long report the agent wrote before going on. '.repeat(10)}\n\n`;
  const plan = '# Plan\n\nStep one of a section named Plan.\n\n';
  const text = `${head}${plan}Done.`;
  const message: Message = { ...last, id: 'm-sliced-report', role: 'assistant', state: 'complete', parts: [
    { type: 'text', text, complete: true },
    { type: 'tool', toolId: 'b', name: 'Bash', input: { command: 'echo b' }, output: 'ok', status: 'done' },
  ] };
  const draw = (slice: TextSlice) => {
    if (mounted) unmount(mounted);
    mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, from: 0, to: 1, slice, signedOut: null, showModel: false } });
    flushSync();
  };
  return { head, plan, draw };
}

test('a middle slice that opens on a "Plan" heading stays joined and bare instead of becoming a plan card', async () => {
  const { head, plan, draw } = await slicedReport();
  draw({ start: head.length, end: head.length + plan.length });
  await new Promise(resolve => setTimeout(resolve, 0));
  flushSync();
  expect(document.querySelector('[data-testid=narration] .joined-above.joined-below')?.textContent).toContain('Step one');
  expect(document.querySelector('[data-testid=plan-card]')).toBeNull();
});

test('the last slice of a long report before a call stays joined and bare', async () => {
  const { head, plan, draw } = await slicedReport();
  draw({ start: head.length + plan.length });
  expect(document.querySelector('.answer-bubble')).toBeNull();
  expect(document.querySelector('[data-testid=narration] .joined-above')?.textContent?.trim()).toBe('Done.');
});

test('a link to a heading another slice draws brings that slice up at the heading', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const head = 'Read [the details](#the-details) below.\n\n';
  const text = `${head}Between.\n\n## The details\n\nThey are here.`;
  const message: Message = { ...last, id: 'm-sliced-links', role: 'assistant', state: 'complete', parts: [{ type: 'text', text, complete: true }] };
  const reveal = vi.fn();
  const draw = (slice: TextSlice) => {
    if (mounted) unmount(mounted);
    mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, slice, reveal, signedOut: null, showModel: false } });
    flushSync();
  };
  draw({ start: 0, end: head.length });
  const link = document.querySelector<HTMLAnchorElement>('a[href="#the-details"]')!;
  const click = new MouseEvent('click', { bubbles: true, cancelable: true });
  link.dispatchEvent(click);
  expect(reveal).toHaveBeenCalledWith(0, text.indexOf('## The details'), 'the-details');
  expect(click.defaultPrevented).toBe(true);
});

test('text left out of a long answer is said once, under its last slice', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const text = 'The first slice.\n\nThe last slice.';
  const message: Message = { ...last, id: 'm-sliced-omitted', role: 'assistant', state: 'complete', parts: [{ type: 'text', text, complete: true, omitted: 1200 }] };
  const omitted = (slice: TextSlice) => {
    if (mounted) unmount(mounted);
    mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, slice, signedOut: null, showModel: false } });
    flushSync();
    return document.querySelectorAll('[data-testid=text-omitted]').length;
  };
  const cut = text.indexOf('The last');
  expect([omitted({ start: 0, end: cut }), omitted({ start: cut })]).toEqual([0, 1]);
});

test('reasoning folds with the calls into one line and empty reasoning under a second is not drawn', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'streaming';
  message.parts = [{ type: 'thinking', text: '' }];
  show(store, message);
  expect(document.querySelector('[data-testid=thinking-part]')).not.toBeNull();
  message.parts.push({ type: 'tool', toolId: 'read', name: 'Read', input: {}, output: null, status: 'running' });
  flushSync();
  expect(document.querySelector('[data-testid=thinking-part]')).toBeNull();
  expect(document.querySelector('[data-kind=thinking]')).toBeNull();
  message.parts[0] = { type: 'thinking', text: '', startedAt: 1000, finishedAt: 1400 };
  flushSync();
  expect(document.querySelector('[data-testid=thinking-part]')).toBeNull();
  expect(document.querySelector('[data-testid=tool-group]')).toBeNull();
  message.parts[0] = { type: 'thinking', text: '', startedAt: 1000, finishedAt: 4500 };
  message.parts[1] = { type: 'tool', toolId: 'read', name: 'Read', input: {}, output: '', status: 'done', startedAt: 4600, finishedAt: 9000 };
  message.state = 'complete';
  flushSync();
  expect(document.querySelectorAll('.parts > .part')).toHaveLength(1);
  expect(document.querySelector('[data-testid=tool-group-elapsed]')?.textContent).toBe('8s');
  expect(document.querySelector('[data-testid=thinking-part]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=tool-group-toggle]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=thinking-elapsed]')?.textContent).toBe('3s');
  expect(document.querySelector('[data-testid=thinking-toggle] .caret')).toBeNull();
});

test('a running tool in an earlier message suppresses typing on the latest text', async () => {
  const { store } = await openTrace();
  const thread = store.openThread!;
  const previous = thread.messages.at(-1)!;
  previous.parts = [{ type: 'tool', toolId: 'read', name: 'Read', input: {}, output: null, status: 'running' }];
  thread.status = 'running';
  thread.messages.push({ ...previous, id: 'latest-text', state: 'streaming', parts: [{ type: 'text', text: 'Checking the result' }] });
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: thread.id,
    message: thread.messages.at(-1)!, signedOut: null, showModel: false, latestInTurn: true } });
  flushSync();
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('Checking the result');
  expect(document.querySelector('[data-testid=typing-indicator]')).toBeNull();
  if (previous.parts[0]?.type !== 'tool') throw new Error('missing tool');
  previous.parts[0].status = 'done';
  flushSync();
  expect(document.querySelector('[data-testid=typing-indicator]')).not.toBeNull();
});

test('hidden protocol text reserves no row and gains its row when visible text arrives', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'complete';
  message.parts = [
    { type: 'thinking', text: '', startedAt: 1000, finishedAt: 2000 },
    { type: 'text', text: '[BOITE_GOAL_COMPLETE]' },
    { type: 'tool', toolId: 'read', name: 'Read', input: {}, output: '', status: 'done' }
  ];
  show(store, message);
  expect(document.querySelectorAll('.parts > .part')).toHaveLength(2);
  expect(document.querySelector('[data-kind=text]')).toBeNull();
  message.parts[1] = { type: 'text', text: 'Found the file.' };
  flushSync();
  expect(document.querySelectorAll('.parts > .part')).toHaveLength(3);
  expect(document.querySelector('[data-kind=text]')?.textContent).toContain('Found the file.');
});

test('a thread link in reasoning or a tool document starts from the machine and thread of the message, not the page hash', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store(); store.attach(client);
  const opened = vi.spyOn(workspace, 'openThreadLink').mockResolvedValue();
  try {
    await store.connect(); await store.open('t-trace');
    const message = store.openThread!.messages.at(-1)!;
    message.parts = [
      { type: 'tool', toolId: 'plan', name: 'Plan', input: {}, output: 'ok', status: 'done', documents: [{ kind: 'markdown', title: null, text: 'Ask `boite/thr_tkw9n9qt4100rvq2jmg1`' }] },
      { type: 'text', text: 'Between.' },
      { type: 'thinking', text: 'Ask `thr_tkw9n9qt4100rvq2jmg2` first', startedAt: 0, finishedAt: 2000 },
    ];
    mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: message.threadId, message, signedOut: null, showModel: false } });
    flushSync();
    document.querySelector<HTMLButtonElement>('[data-testid=tool-toggle]')!.click();
    document.querySelector<HTMLButtonElement>('[data-testid=thinking-toggle]')!.click();
    flushSync();
    const links = document.querySelectorAll<HTMLAnchorElement>('[data-thread-address]');
    expect(links).toHaveLength(2);
    for (const link of links) {
      const click = new MouseEvent('click', { bubbles: true, cancelable: true });
      link.dispatchEvent(click);
      expect(click.defaultPrevented).toBe(true);
    }
    expect(opened.mock.calls).toEqual([[store, message.threadId, 'boite', 'thr_tkw9n9qt4100rvq2jmg1'], [store, message.threadId, null, 'thr_tkw9n9qt4100rvq2jmg2']]);
  } finally { opened.mockRestore(); store.detach(); client.close(); }
});

test('a permission is one element with its call: the card stands for the call while it waits, a shield on its line once answered', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'streaming';
  message.parts = [
    { type: 'tool', toolId: 'ls', name: 'Bash', input: { command: 'ls -la' }, output: null, status: 'running', startedAt: 1000 },
    { type: 'permission', requestId: 'req-ls', toolName: 'Bash', decision: null }
  ];
  show(store, message);
  expect(document.querySelectorAll('.parts > .part')).toHaveLength(1);
  expect(document.querySelector('[data-testid=permission-card]')?.getAttribute('data-decision')).toBe('pending');
  expect(document.querySelector('[data-testid=tool-card]')).toBeNull();

  message.parts = [
    { type: 'tool', toolId: 'ls', name: 'Bash', input: { command: 'ls -la' }, output: 'total 0', status: 'done', startedAt: 1000, finishedAt: 7000 },
    { type: 'permission', requestId: 'req-ls', toolName: 'Bash', decision: 'allow' }
  ];
  flushSync();
  expect(document.querySelectorAll('.parts > .part')).toHaveLength(1);
  expect(document.querySelector('[data-testid=permission-card]')).toBeNull();
  expect(document.querySelectorAll('[data-testid=tool-card]')).toHaveLength(1);
  const shield = document.querySelector('[data-testid=tool-card] [data-testid=tool-permission]');
  expect(shield?.getAttribute('data-decision')).toBe('allow');
  expect(shield?.getAttribute('title')).toBe('Allowed by you');
  // The verdict reads in words beside the shield, as the receipt line words it.
  expect(shield?.textContent?.trim()).toBe('Allowed');
});

test('a permission with no call of its name keeps its own line under the run, never folded in it', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'complete';
  message.parts = [
    { type: 'tool', toolId: 'read', name: 'Read', input: { file_path: 'a.ts' }, output: '', status: 'done' },
    { type: 'permission', requestId: 'req-x', toolName: 'fake_tool', decision: 'deny' }
  ];
  show(store, message);
  expect(document.querySelectorAll('.parts > .part')).toHaveLength(1);
  expect(document.querySelector('[data-testid=permission-card]')?.getAttribute('data-decision')).toBe('deny');
  expect(document.querySelector('[data-testid=tool-permission]')).toBeNull();
});

test('several answered asks with no call read as their decisions, not as one folded Thinking row', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'complete';
  message.parts = [
    { type: 'permission', requestId: 'req-a', toolName: 'fake_tool', decision: 'allow' },
    { type: 'permission', requestId: 'req-b', toolName: 'fake_tool', decision: 'deny' },
    { type: 'permission', requestId: 'req-c', toolName: 'fake_tool', decision: 'deny', unanswered: true },
    { type: 'text', text: 'denied' }
  ];
  show(store, message);
  // Before, the three folded into a closed run whose line read Thinking.
  expect(document.querySelector('[data-testid=tool-group-toggle]')).toBeNull();
  const cards = [...document.querySelectorAll('[data-testid=permission-card]')];
  expect(cards.map((card) => card.getAttribute('data-decision'))).toEqual(['allow', 'deny', 'deny']);
  expect(cards[2]?.hasAttribute('data-unanswered')).toBe(true);
});

test('what a script allowed says so on its call, on the line of its run and on an ask with no call', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const call = (id: string) => ({ type: 'tool' as const, toolId: id, name: 'Bash', input: { command: `echo ${id}` }, output: 'ok', status: 'done' as const });
  const ask = (id: string, toolName: string, byScript?: true) => ({ type: 'permission' as const, requestId: id as RequestId, toolName, decision: 'allow' as const, byScript });
  const text = { type: 'text' as const, text: 'Done.' };
  show(store, { ...last, id: 'm-script', role: 'assistant', state: 'complete', parts: [call('a'), ask('1', 'Bash', true), text, call('b'), ask('2', 'Bash', true), call('c'), ask('3', 'Bash'), text, call('d'), ask('4', 'Bash'), text, ask('5', 'fake_tool', true)] } as Message);
  const shields = [...document.querySelectorAll<HTMLElement>('[data-testid=tool-permission]')];
  expect(shields.map(shield => [shield.textContent?.trim(), shield.title])).toEqual([['Allowed by a script', 'Allowed by a script'], ['Allowed', 'Allowed by you']]);
  expect(document.querySelector('[data-testid=tool-group-permission]')?.textContent?.trim()).toBe('Allowed by a script');
  expect(document.querySelector('[data-testid=permission-verdict]')?.textContent).toBe('Allowed by a script: ');
});

test('a compaction between calls rides on their line instead of taking a row', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const call = (id: string) => ({ type: 'tool' as const, toolId: id, name: 'Bash', input: { command: `echo ${id}` }, output: 'ok', status: 'done' as const });
  const message: Message = { ...last, id: 'm-mid-compaction', role: 'assistant', state: 'complete', parts: [call('a'), { type: 'compaction', trigger: 'auto', preTokens: 201_200, postTokens: 13_400 }, call('b'), { type: 'text', text: 'Done.' }] };
  show(store, message);
  expect(document.querySelector('[data-testid=compaction-part]')).toBeNull();
  expect(document.querySelectorAll('[data-testid=tool-group]')).toHaveLength(1);
  const mark = document.querySelector('[data-testid=tool-group-compaction]');
  expect(mark?.textContent?.trim()).toBe('summarized 201.2K → 13.4K');
  expect(mark?.getAttribute('title')).toBe('Older messages summarized to make room, 201.2K to 13.4K tokens');
});

test('streamed text stays bare across a call and only the finished answer gets a bubble', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'streaming';
  message.parts = [{ type: 'text', text: 'Checking the tests.' }];
  show(store, message);
  const prose = document.querySelector('[data-testid=text-part]')!;
  expect(prose.textContent).toContain('Checking the tests.');
  expect(prose.classList.contains('answer-plain')).toBe(true);
  expect(document.querySelector('.answer-bubble')).toBeNull();
  message.parts.push({ type: 'tool', toolId: 'test', name: 'Bash', status: 'done', input: { command: 'bun test' }, output: 'ok' });
  flushSync();
  expect(document.querySelector('[data-testid=narration] .prose')).toBe(prose);
  message.parts.push({ type: 'text', text: 'Tests passed.', complete: true });
  flushSync();
  const answer = document.querySelectorAll('.answer-plain')[1];
  expect(answer?.textContent?.trim()).toBe('Tests passed.');
  expect(document.querySelector('.answer-bubble')).toBeNull();
  message.state = 'complete';
  flushSync();
  expect(document.querySelector('.answer-bubble')).toBe(answer);
  expect([...document.querySelectorAll('.answer-bubble')].map(node => node.textContent?.trim())).toEqual(['Tests passed.']);
});

test('text before a call stays bare regardless of length, only the answer gets a bubble', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const call = (id: string) => ({ type: 'tool' as const, toolId: id, name: 'Bash', input: { command: `echo ${id}` }, output: 'ok', status: 'done' as const });
  const report = 'A long report the agent wrote before going on. '.repeat(10);
  const message: Message = { ...last, id: 'm-narration', role: 'assistant', state: 'complete', parts: [{ type: 'text', text: 'Now the tests.' }, call('a'), { type: 'text', text: report }, call('b'), { type: 'text', text: 'Fixed.' }] };
  show(store, message);
  expect([...document.querySelectorAll('[data-testid=narration]')].map(node => node.textContent?.trim())).toEqual(['Now the tests.', report.trim()]);
  expect([...document.querySelectorAll('.answer-bubble')].map(node => node.textContent?.trim())).toEqual(['Fixed.']);
});

test('an answer has its bubble whatever the user wrote meanwhile, wherever the core filed that', async () => {
  const { store } = await openTrace();
  const last = store.openThread!.messages.at(-1)!;
  const call = (id: string) => ({ type: 'tool' as const, toolId: id, name: 'Bash', input: { command: `echo ${id}` }, output: 'ok', status: 'done' as const });
  const words = (text: string) => ({ type: 'text' as const, text });
  const answer = 'The notes go out now, and the sale needs no post of its own. '.repeat(8).trim();
  const says = (id: string, role: Message['role'], parts: Message['parts'], state: Message['state'] = 'complete'): Message => ({ ...last, id, role, parts, state });
  const bubbles = async (messages: Message[]) => {
    store.openThread!.messages = messages;
    const found: (string | undefined)[] = [];
    for (const message of messages.filter(message => message.role === 'assistant')) {
      show(store, message);
      found.push(...[...document.querySelectorAll('.answer-bubble')].map(node => node.textContent?.trim()));
      await unmount(mounted!);
      mounted = undefined;
    }
    return found;
  };
  for (const again of [['And that branch?'], ['And that branch?', 'The old one']]) {
    const asks = again.map((text, at) => says(`m-again-${at}`, 'user', [words(text)]));
    for (const state of ['streaming', 'complete'] as const) {
      const looks = [words('Looking at the branch.'), call('b')];
      const ask = says('m-ask', 'user', [words('Which day?')]);
      const read = [ask, says('m-before', 'assistant', [words('Reading.'), call('a'), words(answer)]), ...asks, says('m-after', 'assistant', looks, state)];
      expect(await bubbles(read)).toEqual([answer]);
      const written = [ask, says('m-before', 'assistant', [words('Reading.'), call('a')]), ...asks, says('m-after', 'assistant', [words(answer), ...looks], state)];
      expect(await bubbles(written)).toEqual([answer]);
    }
  }
  // A word on its next step is no answer, and neither is what a turn begins with.
  const ask = says('m-ask', 'user', [words('Which day?')]);
  expect(await bubbles([says('m-before', 'assistant', [call('a')]), ask, says('m-after', 'assistant', [words('Looking.'), call('b')])])).toEqual([]);
  expect(await bubbles([ask, says('m-after', 'assistant', [words(answer), call('b')])])).toEqual([]);
});

test('a paragraph still being written shows its closed code spans as code, never raw backticks', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.state = 'streaming';
  message.parts = [{ type: 'text', text: 'Reading `src/app.ts` then `lib' }];
  show(store, message);
  const pending = document.querySelector('[data-testid=paragraph-pending]')!;
  expect(pending.querySelector('code')?.textContent).toBe('src/app.ts');
  expect(pending.textContent).toBe('Reading src/app.ts then `lib');
});

test('a run that stopped on a failed command says the stop once: the exit code sits in the error card fold, not on the call', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const turn = store.openThread!.turns.find((entry) => entry.id === message.turnId)!;
  turn.status = 'error';
  message.parts = [
    { type: 'tool', toolId: 'ok', name: 'Bash', input: { command: 'ls' }, output: 'a', status: 'done', exitCode: 0 },
    { type: 'tool', toolId: 'stop', name: 'Bash', input: { command: 'bun test' }, output: 'boom', status: 'error', exitCode: 2 },
    { type: 'error', message: 'Stopped: the tests failed.' }
  ];
  show(store, message);
  expect(document.querySelector('[data-testid=tool-exit-code]')).toBeNull();
  expect(document.querySelector('[data-testid=tool-group-issues]')).toBeNull();
  expect(document.querySelector('[data-testid=error-diagnostic]')?.textContent).toContain('Exit code 2\nboom');
});

test('a running turn on a machine out of reach marks its words stale; back in reach they read as the answer again', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const turn = store.openThread!.turns.find((entry) => entry.id === message.turnId)!;
  turn.status = 'running';
  message.parts = [{ type: 'text', text: 'Frames 1 to 1312 are done. About 40 minutes left.' }];
  show(store, message);
  const parts = () => document.querySelector<HTMLElement>('.parts')!;
  expect(parts().dataset.stale).toBeUndefined();
  store.connection = 'closed';
  flushSync();
  expect(parts().dataset.stale).toBe('true');
  store.connection = 'ready';
  flushSync();
  expect(parts().dataset.stale).toBeUndefined();
});

test('choices the agent made unasked are one note under the whole answer once it settles; a row hands its other reading to the composer unsent', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  const fence = '```decisions\nKept the CSV export | Drop CSV, keep JSON only\nRead `fast` as a warm start\n```';
  message.state = 'streaming';
  message.parts = [
    { type: 'text', text: `${fence}\n\nI made the export faster.` },
    { type: 'tool', toolId: 'tool', name: 'Bash', status: 'done', input: { command: 'bun test' }, output: 'ok' },
    { type: 'text', text: 'Tests pass.\n\n```decisions\nSkipped the Windows run | Run it on [Windows](https://example.com/ci) too\n```' }
  ];
  show(store, message);
  // While the answer is written its fences stay where they stand, and no note is drawn yet.
  expect(document.querySelector('[data-testid=unasked-choices]')).toBeNull();
  message.state = 'complete';
  flushSync();
  const note = document.querySelector('[data-testid=unasked-choices]')!;
  // Closed, it is one pill that counts the choices; its rows stay out of reach until it opens.
  const pill = note.querySelector<HTMLButtonElement>('[data-testid=unasked-choices-toggle]')!;
  const drawer = note.querySelector<HTMLElement>('[data-fold]')!;
  expect(pill.textContent).toBe("3 choices you didn't ask for");
  expect(pill.getAttribute('aria-expanded')).toBe('false');
  expect(drawer.inert).toBe(true);
  expect(pill.getAttribute('aria-controls')).toBe(drawer.id);
  // Find counts the note as drawn: the pill's words and the rows, never the "or" between a choice and its reading.
  const read = findHits([message], 'or').filter(hit => hit.part === message.parts.length);
  expect(read).toHaveLength(2);
  expect(findRanges(note, 'or')).toHaveLength(read.length);
  // A match in the closed note opens it, so the words found are seen.
  const found = paintMessageSearch(document.body, messageSearchTerms('warm start'));
  expect(note.contains(found?.startContainer ?? null)).toBe(true);
  expect(unfold(found!)).toBe(true);
  flushSync();
  expect(pill.getAttribute('aria-expanded')).toBe('true');
  expect(drawer.inert).toBe(false);
  pill.click();
  flushSync();
  expect(drawer.inert).toBe(true);
  pill.click();
  flushSync();
  expect(drawer.inert).toBe(false);
  // Under every part of the message, the fence at the top included, and gone from the text.
  expect(note.closest('.part')).toBe(document.querySelector('.parts > .part:last-child'));
  expect([...document.querySelectorAll('[data-testid=unasked-choice]')].map(row => row.querySelector('.chosen')!.textContent)).toEqual(['Kept the CSV export', 'Read fast as a warm start', 'Skipped the Windows run']);
  expect(document.querySelector('[data-testid=unasked-choice] code')?.textContent).toBe('fast');
  expect(document.body.textContent).not.toContain('Drop CSV, keep JSON only |');
  expect(document.querySelectorAll('pre')).toHaveLength(0);
  // A choice with no other reading has nothing to press.
  const others = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=unasked-choice-other]')];
  expect(others.map(button => button.querySelector('.other-text')!.textContent)).toEqual(['Drop CSV, keep JSON only', 'Run it on Windows too']);
  // Its name is the prompt it writes, in the words shown: no Markdown read aloud, and no hidden text for find to count.
  expect(others[1]!.getAttribute('aria-label')).toBe('Take the other reading: Run it on Windows too');
  expect(others[1]!.textContent).toBe('Run it on Windows too');
  expect(others[1]!.previousElementSibling?.getAttribute('aria-hidden')).toBe('true');
  // A link in a reading is its words: a press on them takes the reading, it never opens a page.
  expect(others[1]!.querySelector('a')).toBeNull();
  const sent = vi.spyOn(store, 'send');
  store.composerStates[message.threadId] = { text: 'Also:', attachments: [], queued: [], sending: false, paused: false };
  others[0]!.click();
  flushSync();
  const prefilled = 'Also:\n\nTake the other reading: Drop CSV, keep JSON only';
  expect(store.composerStates[message.threadId]?.text).toBe(prefilled);
  expect(store.composerStates[message.threadId]?.selection).toEqual({ start: prefilled.length, end: prefilled.length });
  expect(sent).not.toHaveBeenCalled();
});

test('in a conversation with no composer the other reading is words, not a button that would fill a box nobody sees', () => {
  mounted = mount(UnaskedChoices, { target: document.body, props: { choices: [{ chosen: 'Kept CSV', other: 'Drop CSV' }] } });
  flushSync();
  expect(document.querySelector('[data-testid=unasked-choice-other]')).toBeNull();
  expect(document.querySelector('[data-testid=unasked-choice-text]')?.textContent).toBe('Drop CSV');
  // With no button to name the reading, a screen reader hears the "or" between the two.
  expect(document.querySelector('[data-testid=unasked-choice] .or')?.hasAttribute('aria-hidden')).toBe(false);
});

test('an empty or malformed decisions fence draws nothing at all; one quoted inside another block stays in the answer as written', async () => {
  const { store } = await openTrace();
  const message = store.openThread!.messages.at(-1)!;
  message.parts = [{ type: 'text', text: 'The format:\n\n````md\n```decisions\nA | B\n```\n````\n\n```decisions\nA | B | C\n```\n\n```decisions\n```' }];
  show(store, message);
  expect(document.querySelector('[data-testid=unasked-choices]')).toBeNull();
  expect(document.querySelectorAll('pre')).toHaveLength(1);
  expect(document.querySelector('pre')!.textContent).toContain('A | B');
  expect(document.body.textContent).not.toContain('A | B | C');
});
