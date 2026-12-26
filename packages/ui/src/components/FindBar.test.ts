import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import FindBar from './FindBar.svelte';

let running: ReturnType<typeof mount> | null = null;

afterEach(async () => {
  if (running) await unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

function message(index: number, text: string, role: Message['role'] = 'assistant'): Message {
  return { id: `m-${index}`, threadId: 't-find', turnId: `turn-${index}`, role, parts: [{ type: 'text', text }], state: 'complete', createdAt: Date.UTC(2026, 10, 1 + index, 9, 30) };
}

async function settle(): Promise<void> {
  for (let round = 0; round < 6; round += 1) {
    flushSync();
    await Promise.resolve();
  }
}

/** The bar alone, over a viewport that draws every message, with the reading point and the close watched. */
async function bar(messages: Message[], rowOf: (id: string, part: number) => { id: string; folded?: boolean } = id => ({ id }), drawn = messages) {
  Range.prototype.getBoundingClientRect ??= () => new DOMRect(0, 0, 0, 0);
  const viewport = document.createElement('div');
  for (const entry of drawn) {
    const article = document.createElement('article');
    article.dataset.mid = entry.id;
    article.textContent = entry.parts.map((part) => (part.type === 'text' ? part.text : '')).join(' ');
    viewport.append(article);
  }
  document.body.append(viewport);
  const back = vi.fn();
  const reading = vi.fn(() => back);
  const onclose = vi.fn();
  const jump = vi.fn();
  running = mount(FindBar, { target: document.body, props: { messages, viewport, request: 0, jump, rowOf, reading, onclose } });
  await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=find-input]')!;
  return { input, back, reading, onclose, jump, type: async (text: string) => { input.value = text; input.dispatchEvent(new Event('input', { bubbles: true })); await settle(); } };
}

const THREAD = [
  message(0, 'The parser drops the trailing comma before the brace.', 'user'),
  message(1, 'I fixed the parser so it keeps the comma and added a test.'),
  message(2, 'Unrelated words here.', 'user'),
  message(3, 'Second pass on the parser: the error message now names the line.')
];

test('the count opens every match by day, with its time, its author and the words around it', async () => {
  const { type } = await bar(THREAD);
  await type('parser');
  const count = document.querySelector<HTMLButtonElement>('[data-testid=find-count]')!;
  expect(count.textContent?.trim()).toBe('3 of 3');
  count.click();
  await settle();
  const rows = [...document.querySelectorAll('[data-testid=find-result]')];
  expect(rows.map((row) => row.querySelector('[data-testid=find-result-author]')?.textContent)).toEqual(['You', 'Agent', 'Agent']);
  expect(rows.map((row) => row.querySelector('mark')?.textContent)).toEqual(['parser', 'parser', 'parser']);
  expect(rows[0]!.querySelector('[data-testid=find-result-words]')?.textContent).toBe('The parser drops the trailing comma before the brace.');
  // One day header a day, oldest first.
  expect(document.querySelectorAll('[data-testid=find-result-day]')).toHaveLength(3);
  expect(rows[2]!.getAttribute('aria-current')).toBe('true');
});

test('cancelling the search puts the reader back where they were; a pick from the list keeps them on it', async () => {
  const first = await bar(THREAD);
  // The reading point is read once, as the bar opens.
  expect(first.reading).toHaveBeenCalledTimes(1);
  await first.type('parser');
  first.input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  expect(first.onclose).toHaveBeenCalledTimes(1);
  expect(first.back).toHaveBeenCalledTimes(1);
  await unmount(running!, { outro: false });
  running = null;
  document.body.innerHTML = '';

  const second = await bar(THREAD);
  await second.type('parser');
  document.querySelector<HTMLButtonElement>('[data-testid=find-count]')!.click();
  await settle();
  document.querySelectorAll<HTMLButtonElement>('[data-testid=find-result]')[0]!.click();
  await settle();
  expect(document.querySelector('[data-testid=find-count]')?.textContent?.trim()).toBe('1 of 3');
  expect(document.querySelector('[data-testid=find-results]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=find-close]')!.click();
  expect(second.onclose).toHaveBeenCalledTimes(1);
  expect(second.back).not.toHaveBeenCalled();
});

test('the list closes on Escape and leaves the bar open', async () => {
  const { input, type, onclose, back } = await bar(THREAD);
  await type('parser');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
  await settle();
  await vi.waitFor(() => expect(document.activeElement?.getAttribute('data-testid')).toBe('find-result'));
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true, cancelable: true }));
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  expect(document.querySelector('[data-testid=find-results]')).toBeNull();
  expect(document.activeElement).toBe(input);
  expect(onclose).not.toHaveBeenCalled();
  expect(back).not.toHaveBeenCalled();
});

test('Escape on the match count closes the list first, then restores the reading point', async () => {
  const { type, onclose, back } = await bar(THREAD);
  await type('parser');
  const count = document.querySelector<HTMLButtonElement>('[data-testid=find-count]')!;
  count.focus();
  count.click();
  await settle();
  const escape = () => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  escape();
  await settle();
  expect(document.querySelector('[data-testid=find-results]')).toBeNull();
  expect(onclose).not.toHaveBeenCalled();
  escape();
  expect(onclose).toHaveBeenCalledTimes(1);
  expect(back).toHaveBeenCalledTimes(1);
});

test('a match is the nth its own row draws: those a fold leaves out count for nothing', async () => {
  const highlights = new Map<string, Range[]>();
  vi.stubGlobal('CSS', { highlights, escape: (id: string) => id });
  vi.stubGlobal('Highlight', class extends Array<Range> {});
  const answer = (texts: string[]): Message => ({ ...message(0, ''), parts: texts.map(text => ({ type: 'text', text })) });
  const { type, jump } = await bar([answer(['foo in a step', 'foo one', 'foo in another step', 'foo two, foo three'])],
    (id, part) => ({ id, folded: part % 2 === 0 }), [answer(['foo one', 'foo two, foo three'])]);
  await type('foo');
  /** Where the current match stands in "foo one foo two, foo three". */
  const at = () => highlights.get('boite-find-current')?.[0]?.startOffset;
  const previous = async () => { document.querySelector<HTMLButtonElement>('[data-testid=find-previous]')!.click(); await settle(); };
  expect(at()).toBe(17);
  await previous();
  expect(at()).toBe(8);
  await previous();
  // Out of sight: the jump opens its fold, and nothing drawn passes for it meanwhile.
  expect(at()).toBeUndefined();
  expect(jump).toHaveBeenLastCalledWith('m-0', 2, 0);
  await previous();
  expect(at()).toBe(0);
  vi.unstubAllGlobals();
});

test('closing the bar gives the keys back to what held them, or to the message box', async () => {
  const origin = document.createElement('button');
  document.body.append(origin);
  origin.focus();
  const first = await bar(THREAD);
  expect(document.activeElement).toBe(first.input);
  await unmount(running!, { outro: false });
  expect(document.activeElement).toBe(origin);

  origin.remove();
  const box = document.createElement('textarea');
  box.dataset.testid = 'composer-input';
  document.body.append(box);
  await bar(THREAD);
  await unmount(running!, { outro: false });
  running = null;
  expect(document.activeElement).toBe(box);
});
