import { afterEach, beforeEach, expect, onTestFinished, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { MessagePart, Turn } from '@boite/contracts';
import { test } from '../test/fake-client';
import { AgentTimeline } from '../lib/agent-turns';
import { setChatPref } from '../lib/chat-prefs.svelte';
import type { Store } from '../lib/store.svelte';
import MessageList from './MessageList.svelte';

let mounted: ReturnType<typeof mount> | undefined;
beforeEach(() => window.localStorage.clear());
afterEach(async () => {
  // An opened turn stays open for the app session.
  document.querySelector<HTMLButtonElement>('[data-testid=turn-steps][aria-expanded=true]')?.click();
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.replaceChildren();
});

const TURN = 'turn-live';
const text = (words: string): MessagePart => ({ type: 'text', text: words });
const thought = (words: string): MessagePart => ({ type: 'thinking', text: words, startedAt: 0, finishedAt: 5000 });
const thinks = (words: string): MessagePart => ({ type: 'thinking', text: words, startedAt: Date.now(), finishedAt: null });
const call = (id: string, command = 'ls'): MessagePart => ({ type: 'tool', toolId: id, name: 'Bash', input: { command }, output: 'ok', status: 'done' });
const runs = (id: string): MessagePart => ({ type: 'tool', toolId: id, name: 'Bash', input: { command: `make ${id}` }, output: null, status: 'running' });
const says = 'The first mail left already, so a longer wait would only hide the second one.';

/** The timeline of a turn, at work unless it says otherwise. `reads`: somebody scrolled up in it. */
async function draw(store: Store, client: Parameters<Store['attach']>[0], parts: MessagePart[], status: Turn['status'] = 'running', reads = false) {
  store.attach(client); await store.connect(); await store.open('t-trace');
  const thread = store.openThread!;
  thread.memoryEvents = [];
  thread.background = [];
  thread.turns = [{ ...thread.turns[0]!, id: TURN, startedAt: Date.now() - 80_000, finishedAt: status === 'running' ? null : Date.now(), status }];
  thread.messages = [
    { id: 'asks', threadId: thread.id, turnId: TURN, role: 'user', state: 'complete', createdAt: 1, parts: [text('Fix it')] },
    { id: 'works', threadId: thread.id, turnId: TURN, role: 'assistant', state: status === 'running' ? 'streaming' : 'complete', createdAt: 2, parts },
  ];
  if (reads) store.readingPositions.set(thread.id, { top: 0, pinned: false, heights: new Map(), anchor: { id: 'works', offset: 0 } });
  mounted = mount(MessageList, { target: document.body, props: { store, threadId: thread.id, get messages() { return thread.messages; } } });
  flushSync();
  return thread;
}

/** What the answers of the turn say, line by line, from its first word to the last thing over its own line. */
const lines = () => [...document.querySelectorAll('[data-role=assistant] :is(.prose, [data-testid=tool-group-label], [data-testid=tool-toggle] .line, [data-testid=tool-besides], [data-testid=thinking-label], [data-testid=permission-card])')]
  .filter(line => !line.closest('.disclosure-fold:not(.open)')).map(line => line.matches('[data-testid=permission-card]') ? '(asks)' : line.textContent!.trim()).filter(Boolean);
const press = (selector: string) => { document.querySelector<HTMLButtonElement>(selector)!.click(); flushSync(); };

test('a turn at work keeps all it said, counts its steps between two sentences and says under the last what it thinks and what it is at', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const thread = await draw(store, client, [text('Reading first.'), thought('Where is it?'), call('a'), call('b'), text('Found it.'), thought('Only a longer wait.'), call('c'), thought('The queue has them too.'), runs('check')]);
  const now = ['The queue has them too.', 'Running make check'];
  expect(lines()).toEqual(['Reading first.', 'Ran 2 commands', 'Found it.', 'Ran 1 command', ...now]);
  // The thoughts before the last one are among the steps it counts.
  const counts = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=tool-group-toggle]')];
  counts[1]!.click(); flushSync();
  expect(lines()).toEqual(['Reading first.', 'Ran 2 commands', 'Found it.', 'Ran 1 command', 'Only a longer wait', 'ls', ...now]);
  // Its own line lays out each step, in the order they came.
  press('[data-testid=turn-steps]');
  const all = ['Reading first.', 'Where is it?', 'ls', 'ls', 'Found it.', 'Only a longer wait', 'ls', 'The queue has them too'];
  expect(lines()).toEqual([...all, 'make check']);
  expect(document.querySelector('[data-testid=turn-steps]')!.textContent).toMatch(/^Working for 1m 2\ds$/);
  press('[data-testid=turn-steps]');
  counts[1] = document.querySelectorAll<HTMLButtonElement>('[data-testid=tool-group-toggle]')[1]!;
  counts[1].click(); flushSync();
  expect(lines()).toEqual(['Reading first.', 'Ran 2 commands', 'Found it.', 'Ran 1 command', ...now]);
  // Over, it is what it was: its answer.
  thread.messages[1]!.parts.splice(8, 1, call('check'), text('Fixed.'));
  thread.messages[1]!.state = 'complete';
  Object.assign(thread.turns[0]!, { status: 'done', finishedAt: Date.now() });
  flushSync();
  expect(lines()).toEqual(['Fixed.']);
});

test.for<[string, MessagePart[], string[]]>([
  ['a thought alone', [thought(says)], [says, 'Thinking']],
  ['its first step, a thought with no word and no time', [{ type: 'thinking', text: '' }], ['Thinking']],
  ['a call beside a thought', [thought(says), runs('a')], [says, 'Running make a']],
  ['what ended last keeps its place until something else begins', [thought(says), call('a')], [says, 'Ran ls']],
  ['a thought without a word yet', [thought(says), call('a'), thinks('')], ['Ran 1 command', says, 'Thinking']],
  ['one that has hardly begun', [thought(says), call('a'), thinks('Now the')], ['Ran 1 command', says, 'Thinking']],
  ['one long enough to read', [thought(says), call('a'), thinks('The queue on the disk still holds what was written before the key.')], ['Ran 1 command', 'The queue on the disk still holds what was written before the key.', 'Thinking']],
  ['several calls at once', [runs('a'), call('b'), runs('c'), runs('d')], ['Ran 1 command', 'Running make d', 'and 2 more']],
  ['thoughts alone between two sentences', [text('Hm.'), thought(says), text('Yes.')], ['Hm.', 'Yes.']],
  ['new words', [call('a'), call('b'), text('Both pass.')], ['Ran 2 commands', 'Both pass.']],
  ['a blank text after its steps', [call('a'), call('b'), text(' ')], ['Ran 1 command', 'Ran ls']],
  ['a call that waits for the user', [thought(says), call('a'), runs('b'), { type: 'permission', requestId: 'p', toolName: 'Bash', decision: null }], [says, 'Ran ls', '(asks)']],
  ['a call the user allowed', [call('a'), runs('b'), { type: 'permission', requestId: 'p', toolName: 'Bash', decision: 'allow' }], ['Ran 1 command', 'Running make b']],
])('at work: %s', async ([, parts, wanted], { createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  await draw(store, client, parts);
  await vi.waitFor(() => expect(lines()).toEqual(wanted));
});

test('the one thought of a turn, once words stand after it, opens from the line of that turn', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const thread = await draw(store, client, [thought('Where is it?')]);
  expect([lines(), document.querySelector('[data-testid=turn-steps]')]).toEqual([['Where is it?', 'Thinking'], null]);
  thread.messages[1]!.parts.push(text('Found it.'));
  flushSync();
  expect(lines()).toEqual(['Found it.']);
  // A word more of the answer builds nothing of the conversation again.
  const builds = vi.spyOn(AgentTimeline.prototype, 'build');
  onTestFinished(() => builds.mockRestore());
  const answer = thread.messages[1]!.parts[1] as Extract<MessagePart, { type: 'text' }>;
  for (const word of [' It', ' was', ' there.']) { answer.text += word; flushSync(); }
  expect([lines(), builds.mock.calls.length]).toEqual([['Found it. It was there.'], 0]);
  press('[data-testid=turn-steps]');
  expect(lines()).toEqual(['Where is it?', 'Found it. It was there.']);
});

test('what a run let go is a mark on its count, and a line of its own once its steps are laid flat', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  await draw(store, client, [text('Looking.'), call('a'), call('b'), { type: 'compaction', trigger: 'auto', preTokens: 76_000, postTokens: 9_700 }, runs('c')]);
  const drawn = () => [document.querySelectorAll('[data-testid=tool-group-compaction]').length, document.querySelectorAll('[data-testid=compaction-part]').length];
  expect(drawn()).toEqual([1, 0]);
  press('[data-testid=turn-steps]');
  expect(drawn()).toEqual([0, 1]);
});

test('what was summarized last takes neither the place of a step nor its own mark away', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const summed: MessagePart = { type: 'compaction', trigger: 'auto', preTokens: 76_000, postTokens: 9_700 };
  const thread = await draw(store, client, [text('Looking.'), summed]);
  const marks = () => [document.querySelectorAll('[data-testid=tool-group-compaction]').length, document.querySelectorAll('[data-testid=compaction-part]').length];
  expect([lines(), marks()]).toEqual([['Looking.'], [0, 1]]);
  thread.messages[1]!.parts.splice(1, 1, call('a'), call('b'), summed);
  flushSync();
  expect([lines(), marks()]).toEqual([['Looking.', 'Ran 1 command', 'Ran ls'], [1, 0]]);
});

test('with each edit on a row of its own, what the turn thinks stays under it and no step before it does', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  setChatPref('groupChanges', false);
  onTestFinished(() => setChatPref('groupChanges', true));
  const edit: MessagePart = { type: 'tool', toolId: 'e', name: 'Edit', input: { file_path: 'a.ts', old_string: 'one', new_string: 'two' }, output: null, status: 'running' };
  const thread = await draw(store, client, [text('Looking.'), thought(says), call('a'), edit]);
  expect(lines()).toEqual(['Looking.', 'Ran 1 command', expect.stringContaining('a.ts'), says]);
  thread.messages[1]!.parts.push(runs('b'));
  flushSync();
  expect(lines()).toEqual(['Looking.', 'Ran 1 command', expect.stringContaining('a.ts'), says, 'Running make b']);
  // Edits alone leave nothing for the line of the turn to lay out.
  thread.messages[1]!.parts.splice(1, 4, { ...edit, status: 'done' } as MessagePart, { ...edit, toolId: 'f' } as MessagePart);
  flushSync();
  expect(document.querySelector('[data-testid=turn-summary]')!.textContent).toContain('Working for');
  expect(document.querySelector('[data-testid=turn-steps]')).toBeNull();
});

test('what a turn is at stays under its last answer when the user writes meanwhile or a card or a file of its own comes', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const thread = await draw(store, client, [text('Looking.'), call('a'), runs('b')]);
  const wanted = ['Looking.', 'Ran 1 command', 'Running make b'];
  expect(lines()).toEqual(wanted);
  const message = (id: string, role: 'user' | 'assistant', part: MessagePart) => ({ id, threadId: thread.id, turnId: TURN, role, state: 'complete' as const, createdAt: 3, parts: [part] });
  thread.messages.push(message('file', 'assistant', { type: 'file', name: 'notes.txt', mimeType: 'text/plain', data: '', bytes: 12 }), message('steer', 'user', text('And the phone?')),
    message('council', 'assistant', { type: 'council', councilId: 'c', topic: 'The key' }), message('allowed', 'assistant', { type: 'permission', requestId: 'root', toolName: 'Root', decision: 'allow' }),
    message('asked', 'assistant', { type: 'question', questionId: 'q', text: 'Which key?', options: [{ id: 'a', label: 'The new one' }], allowText: false, multiple: false, async: true, answer: { optionIds: ['a'] } }));
  flushSync();
  // The card of the permission is a line under all that.
  expect(lines()).toEqual([...wanted, '(asks)']);
  // It goes on in an answer of its own: the steps before are counted once they end.
  thread.messages.push(message('next', 'assistant', runs('c')));
  flushSync();
  expect(lines()).toEqual(['Looking.', 'Running make b', '(asks)', 'Running make c']);
  thread.messages[1]!.parts[2] = call('b');
  flushSync();
  expect(lines()).toEqual(['Looking.', 'Ran 2 commands', '(asks)', 'Running make c']);
});

test('while its machine is away, no clock ticks under the last thought', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  await draw(store, client, [text('Looking.'), thought(says), { type: 'thinking', text: '', startedAt: Date.now() - 90_000, finishedAt: null }]);
  const clock = () => document.querySelector('[data-testid=live-work]')!.textContent!.includes('1m 3');
  expect([lines(), clock()]).toEqual([['Looking.', says, 'Thinking'], true]);
  const shown = vi.spyOn(store, 'connectionShown', 'get').mockReturnValue('closed');
  onTestFinished(() => shown.mockRestore());
  await unmount(mounted!);
  mounted = mount(MessageList, { target: document.body, props: { store, threadId: store.openThread!.id, messages: store.openThread!.messages } });
  flushSync();
  expect([lines(), clock()]).toEqual([['Looking.', says, 'Thinking'], false]);
});

test('a word more of a thought changes its line alone, and none once two lines are full', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const thread = await draw(store, client, [text('Looking.'), call('a'), call('b'), text('Found it.'), call('c'), thinks(says)]);
  expect(lines().at(-2)).toBe(says);
  const changed: Node[] = [];
  const watch = new MutationObserver(records => { for (const record of records) changed.push(record.target); });
  watch.observe(document.querySelector('[data-testid=timeline]')!, { subtree: true, childList: true, characterData: true, attributes: true });
  onTestFinished(() => watch.disconnect());
  const part = thread.messages[1]!.parts[5] as Extract<MessagePart, { type: 'thinking' }>;
  part.text += ' It';
  flushSync();
  await Promise.resolve();
  expect(changed.length).toBeGreaterThan(0);
  const label = document.querySelector('[data-testid=live-work] [data-testid=thinking-label]')!;
  expect(changed.every(node => label.contains(node))).toBe(true);
  part.text += ' goes on'.repeat(100);
  flushSync();
  await Promise.resolve();
  changed.length = 0;
  part.text += ' and on';
  flushSync();
  await Promise.resolve();
  expect(changed).toEqual([]);
});

test('the line of a turn at work stands from its first step on, with what it changed so far and no spinner before its words', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const write = (path: string): MessagePart => ({ type: 'tool', toolId: path, name: 'Write', input: { file_path: path, content: 'one\ntwo' }, output: null, status: 'done' });
  const thread = await draw(store, client, [write('a.ts')]);
  const line = () => document.querySelector<HTMLElement>('[data-testid=turn-summary]')!;
  await vi.waitFor(() => expect(line().querySelector('[data-testid=turn-files-toggle]')?.textContent?.trim()).toBe('1 file, +2'), { timeout: 5_000 });
  expect(line().textContent).toContain('Working for');
  expect(line().querySelector('[data-testid=turn-steps]')).toBeNull();
  for (const part of [write('b.ts'), runs('check'), call('check'), text('Both are written.')]) {
    if (part.type === 'tool' && part.toolId === 'check' && part.status === 'done') thread.messages[1]!.parts[2] = part;
    else thread.messages[1]!.parts.push(part);
    flushSync();
    expect(line().firstElementChild!.matches('[data-testid=turn-steps]')).toBe(true);
    expect(line().querySelector('[data-testid=turn-files-toggle]')?.textContent?.trim()).toBe('2 files, +4');
  }
  // Laid out, its steps leave the count where it was.
  press('[data-testid=turn-steps]');
  expect(document.querySelectorAll('[data-testid=turn-files]')).toHaveLength(1);
  expect(line().querySelector('[data-testid=turn-files]')).not.toBeNull();
});

const wrote: MessagePart = { type: 'tool', toolId: 'w', name: 'Write', input: { file_path: 'a.ts', content: 'one\ntwo' }, output: null, status: 'done' };
test.for<[string, MessagePart[]]>([
  ['while a question waits', [wrote, { type: 'question', questionId: 'q', text: 'Which key?', options: [], allowText: true, multiple: false, answer: null }]],
  ['in a message that begins with a proof', [{ type: 'text', text: 'ok', proof: true }, wrote]],
])('what a turn changed still shows when its line has no place for it: %s', async ([, parts], { createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const thread = await draw(store, client, parts);
  if (parts.some(part => part.type === 'question')) store.pendingQuestions = [{ id: 'q', threadId: thread.id, turnId: TURN, text: 'Which key?', options: [], allowText: true, multiple: false, createdAt: 3 }];
  flushSync();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=turn-files-toggle]')?.textContent).toContain('1 file, +2'), { timeout: 5_000 });
});

/** Puts the rows of the page where a reader has them: `answer` is where the answer of the turn stands under the top of a list 800 px high. */
function place(answer: readonly [top: number, bottom: number]) {
  const box = (top: number, bottom: number) => ({ top, bottom, height: bottom - top, left: 0, right: 0, width: 0, x: 0, y: top }) as DOMRect;
  const at = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return this.dataset['testid'] === 'timeline' ? box(0, 800) : this.dataset['role'] === 'assistant' ? box(...answer) : box(0, 0);
  });
  onTestFinished(() => at.mockRestore());
}

const closed = ['Fixed.'], kept = ['Looking.', 'Ran 1 command', 'Found it.', 'So.', 'Ran 1 command', 'Fixed.'];
const flat = ['Looking.', 'ls', 'Found it.', says.slice(0, -1), 'So.', 'ls', 'Fixed.'];
test.for<[string, { reads: boolean; answer: [number, number]; lays?: boolean }, string[]]>([
  ['whoever follows it finds the answer alone', { reads: false, answer: [-500, 780] }, closed],
  ['whoever scrolled up in it keeps it as it was', { reads: true, answer: [-500, 1500] }, kept],
  ['so does whoever has only its first lines on screen', { reads: true, answer: [700, 2000] }, kept],
  ['it folds under whoever reads far above it', { reads: true, answer: [900, 2000] }, closed],
  ['each step stays on its line for whoever laid them out', { reads: true, answer: [-500, 1500], lays: true }, flat],
])('a turn that ends: %s', async ([, { reads, answer, lays }, wanted], { createStore }) => {
  const { store, client } = createStore({ delayMs: 0 });
  const thread = await draw(store, client, [text('Looking.'), call('a'), text('Found it.'), thought(says), text('So.'), runs('b')], 'running', reads);
  if (lays) press('[data-testid=turn-steps]');
  place(answer);
  thread.messages[1]!.parts.splice(5, 1, call('b'), text('Fixed.'));
  thread.messages[1]!.state = 'complete';
  Object.assign(thread.turns[0]!, { status: 'done', finishedAt: Date.now() });
  flushSync();
  expect(lines()).toEqual(wanted);
  if (wanted === closed) return;
  // Its line folds it, and opens it from then on as that of any turn that ended.
  press('[data-testid=turn-steps]');
  expect(lines()).toEqual(closed);
  press('[data-testid=turn-steps]');
  expect(lines()).toEqual(['Looking.', 'Ran 1 command', 'Found it.', says.slice(0, -1), 'So.', 'Ran 1 command', 'Fixed.']);
});
