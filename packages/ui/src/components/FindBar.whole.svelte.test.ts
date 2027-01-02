import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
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
function part(held = THREAD.slice(3)) {
  Range.prototype.getBoundingClientRect ??= () => new DOMRect(0, 0, 0, 0);
  const viewport = document.createElement('div');
  document.body.append(viewport);
  const view = $state({ messages: held });
  const place = (id: string) => THREAD.findIndex(entry => entry.id === id);
  const call = vi.fn(async (_method: string, { query, before }: { query: string; before?: string }) => {
    const older = THREAD.slice(0, before === undefined ? undefined : place(before)).filter(entry => JSON.stringify(entry.parts).includes(query));
    const found = older.slice(-1);
    return { messages: found, offsets: found.map(entry => place(entry.id)), before: older.length > 1 ? found[0]!.id : null };
  });
  const store = {
    connection: 'ready', core: { features: { messageFind: true } }, client: { state: 'ready', call }, openThread: { id: 't' },
    messagesAfter: null, loadingNewer: false, loadingRange: false, loadLatest: vi.fn(), reportError: vi.fn(),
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
    loadRange: vi.fn(async (from: number) => { view.messages = [THREAD[from]!, ...view.messages]; return 1; })
  };
  const jump = vi.fn();
  running = mount(FindBar, { target: document.body, props: { get messages() { return view.messages; }, store: store as unknown as Store, threadId: 't', viewport, request: 0, jump, rowOf: (id: string) => ({ id }), onclose: vi.fn() } });
  flushSync();
  const input = document.querySelector<HTMLInputElement>('[data-testid=find-input]')!;
  const count = () => document.querySelector('[data-testid=find-count]')!.textContent!.trim();
  return { store, call, jump, count, type: (text: string) => { input.value = text; input.dispatchEvent(new Event('input', { bubbles: true })); flushSync(); } };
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

test('a conversation held whole, or an older core, is searched here alone', async () => {
  vi.useFakeTimers();
  const { call, count, type } = part(THREAD);
  type('befivabe');
  expect(count()).toBe('1 of 1');
  await vi.advanceTimersByTimeAsync(1000);
  expect(call).not.toHaveBeenCalled();
});
