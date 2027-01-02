import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import { AWAY_MAX } from '../lib/find-whole.svelte';
import type { Store } from '../lib/store.svelte';
import FindBar from './FindBar.svelte';

let running: ReturnType<typeof mount> | null = null;

afterEach(async () => {
  if (running) await unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  vi.useRealTimers();
});

const message = (index: number, text: string): Message =>
  ({ id: `m-${index}`, threadId: 't', turnId: `turn-${index}`, role: index % 2 ? 'assistant' : 'user', parts: [{ type: 'text', text }], state: 'complete', createdAt: Date.UTC(2026, 10, 1, 9, index) });

const THREAD = [message(0, 'befivabe was said first'), message(1, 'an answer'), message(2, 'parser one'), message(3, 'parser two'), message(4, 'parser three')];

/** The bar over the last two messages of five, and a core that finds in all of them, one message an answer. */
function part(held = THREAD.slice(3), features = { messageFind: true }) {
  Range.prototype.getBoundingClientRect ??= () => new DOMRect(0, 0, 0, 0);
  const viewport = document.createElement('div');
  document.body.append(viewport);
  const view = $state({ messages: held, loading: false });
  const place = (id: string) => THREAD.findIndex(entry => entry.id === id);
  const call = vi.fn(async (_method: string, { query, before }: { query: string; before?: string }) => {
    const older = THREAD.slice(0, before === undefined ? undefined : place(before)).filter(entry => JSON.stringify(entry.parts).includes(query));
    const found = older.slice(-1);
    return { messages: found, offsets: found.map(entry => place(entry.id)), before: older.length > 1 ? found[0]!.id : null };
  });
  /** How many of the next pages never land. */
  const lost = { pages: 0 };
  const store = {
    connection: 'ready', core: { features }, client: { state: 'ready', call }, openThread: { id: 't' },
    messagesAfter: null, loadingNewer: false, get loadingRange() { return view.loading; }, loadLatest: vi.fn(), rangeSettled: async () => {}, reportError: vi.fn(),
    get messagesBefore() { return view.messages[0]!.id === 'm-0' ? null : view.messages[0]!.id; },
    messagePlacement: (_id: string, messages: Message[]) => {
      let last = -1;
      const gaps = new Map(messages.flatMap(entry => {
        const at = place(entry.id), from = last + 1;
        last = at;
        return at > from ? [[entry.id, { from, count: at - from }] as const] : [];
      }));
      return { first: place(messages[0]!.id), gaps };
    },
    loadRange: vi.fn(async (from: number) => {
      view.loading = true;
      await Promise.resolve();
      if (lost.pages > 0) lost.pages -= 1;
      else view.messages = [THREAD[from]!, ...view.messages];
      view.loading = false;
      return 1;
    })
  };
  const jump = vi.fn();
  running = mount(FindBar, { target: document.body, props: { get messages() { return view.messages; }, store: store as unknown as Store, threadId: 't', viewport, request: 0, jump, rowOf: (id: string) => ({ id }), onclose: vi.fn() } });
  flushSync();
  const input = document.querySelector<HTMLInputElement>('[data-testid=find-input]')!;
  const count = () => document.querySelector('[data-testid=find-count]')!.textContent!.trim();
  return { store, view, lost, call, jump, count, press: (key: string) => input.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })), type: (text: string) => { input.value = text; input.dispatchEvent(new Event('input', { bubbles: true })); flushSync(); } };
}

test('a word said before the loaded page is found, and its message read where it stands', async () => {
  const { store, jump, count, type } = part();
  type('befivabe');
  expect(count()).toBe('Searching');
  await vi.waitFor(() => expect(count()).toBe('1 of 1'));
  await vi.waitFor(() => expect(store.loadRange).toHaveBeenCalledWith(0, expect.any(Number)));
  // In the window from then on, the bar goes to it as to any other.
  await vi.waitFor(() => expect(jump).toHaveBeenCalledWith('m-0', 0, 0));
  expect(count()).toBe('1 of 1');
  expect(store.loadRange).toHaveBeenCalledTimes(1);
  type('nowhere');
  await vi.waitFor(() => expect(count()).toBe('No match'));
});

test('matches found before the one on screen move its number, not the reader', async () => {
  const { store, call, count, type } = part();
  type('parser');
  expect(count()).toBe('2 of 2');
  await vi.waitFor(() => expect(count()).toBe('3 of 3'));
  expect(call).toHaveBeenCalledTimes(3);
  expect(store.loadRange).not.toHaveBeenCalled();
});

test('a match held from the keyboard in the list stays the same one when older ones come above it', async () => {
  const { count, type, press } = part();
  type('parser');
  press('ArrowDown');
  await vi.waitFor(() => expect(document.activeElement?.getAttribute('aria-current')).toBe('true'));
  const held = document.activeElement!;
  expect(count()).toBe('2 of 2');
  expect(held.textContent).toContain('parser three');
  await vi.waitFor(() => expect(count()).toBe('3 of 3'));
  expect(document.querySelectorAll('[data-testid=find-result]')).toHaveLength(3);
  expect(document.activeElement).toBe(held);
  expect(held.textContent).toContain('parser three');
  expect(held.getAttribute('aria-current')).toBe('true');
});

test('a page that does not land is asked once more, then by the key', async () => {
  const { store, lost, jump, count, press, type } = part();
  lost.pages = 1;
  type('befivabe');
  await vi.waitFor(() => expect(jump).toHaveBeenCalledWith('m-0', 0, 0));
  expect(store.loadRange).toHaveBeenCalledTimes(2);

  lost.pages = 2;
  type('parser one');
  await vi.waitFor(() => expect(store.loadRange).toHaveBeenCalledTimes(4));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.loadRange).toHaveBeenCalledTimes(4);
  expect(count()).toBe('1 of 1');
  press('Enter');
  await vi.waitFor(() => expect(jump).toHaveBeenCalledWith('m-2', 0, 0));
});

test('a pasted page is asked by its start and counted whole', async () => {
  const pasted = `befivabe ${'and so on '.repeat(40)}`;
  const said = [message(0, `${pasted}end`), message(1, `${pasted}other`), ...THREAD.slice(2)];
  const { lost, call, count, type } = part();
  lost.pages = 2;
  call.mockImplementation(async () => ({ messages: said.slice(0, 2), offsets: [0, 1], before: null }));
  type(`${pasted}end`);
  await vi.waitFor(() => expect(count()).toBe('1 of 1'));
  expect(call).toHaveBeenCalledWith('messages.find', { threadId: 't', query: pasted.slice(0, 200) });
});

test('a window that lets go of its oldest messages keeps their matches', async () => {
  const { view, call, count, type } = part(THREAD);
  type('parser');
  expect(count()).toBe('3 of 3');
  view.messages = THREAD.slice(3);
  flushSync();
  await vi.waitFor(() => expect(count()).toBe('3 of 3'));
  expect(call).toHaveBeenCalled();
});

test('a message a rewind took away is no match any more, nor once another stands at its place', async () => {
  const { view, call, count, type } = part(THREAD.slice(2));
  call.mockImplementation(async () => ({ messages: THREAD.slice(2), offsets: [2, 3, 4], before: null }));
  type('parser');
  await vi.waitFor(() => expect(call).toHaveBeenCalled());
  await vi.waitFor(() => expect(count()).toBe('3 of 3'));
  view.messages = THREAD.slice(2, 4);
  flushSync();
  expect(count()).toBe('2 of 2');
});

test('a letter said everywhere stops the reading, and the count says there may be more', async () => {
  const { call, count, type } = part();
  const many = (index: number) => ({ ...message(index, 'e '.repeat(AWAY_MAX / 2)), id: `m-far-${index}` });
  let page = 3;
  call.mockImplementation(async () => { page -= 1; return { messages: [many(page)], offsets: [page], before: `m-far-${page}` }; });
  type('e');
  await vi.waitFor(() => expect(count()).toMatch(/^\d+ of \d+\+$/));
  expect(call).toHaveBeenCalledTimes(2);
  type('befivabe');
  expect(count()).toBe('Searching');
});

test('a conversation held whole, or an older core, is searched here alone', async () => {
  vi.useFakeTimers();
  const held = part(THREAD);
  held.type('befivabe');
  expect(held.count()).toBe('1 of 1');
  await vi.advanceTimersByTimeAsync(1000);
  expect(held.call).not.toHaveBeenCalled();
  await unmount(running!, { outro: false });
  document.body.innerHTML = '';
  const older = part(THREAD.slice(3), { messageFind: false });
  older.type('befivabe');
  expect(older.count()).toBe('No match');
  await vi.advanceTimersByTimeAsync(1000);
  expect(older.call).not.toHaveBeenCalled();
});
