import { expect, vi } from 'vitest';
import { store } from '../lib/store.svelte';
import { work } from '../lib/work-prefs.svelte';
import { count } from '../lib/format';
import { query, test, waitFor } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

test('the composer keeps the context ring and adds its reading from the threshold, a compaction is a divider, and a turn moves the meter', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors');

  // 31k of 200k, just compacted: under the threshold the row keeps only the ring, and the "+" holds actions only.
  const bar = () => document.querySelector<HTMLElement>('[data-testid=composer] .bar [data-testid=context-meter]');
  await waitFor(() => document.querySelector('[data-testid=composer-options]') !== null);
  expect(bar()?.dataset.percent).toBe('16');
  expect(bar()!.textContent?.trim()).toBe('');
  expect(bar()!.querySelector('[data-testid=context-trigger] svg.ring')).not.toBeNull();
  query<HTMLButtonElement>('[data-testid=composer-options]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-options-sheet]') !== null);
  expect(document.querySelector('[data-testid=composer-context]')).toBeNull();
  query<HTMLButtonElement>('[data-testid=composer-options]').click();

  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'one more turn';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();
  await waitFor(() => store.openThread?.status === 'idle' && (store.openThread?.context?.tokens ?? 0) > 31_000);
  // 31_000 + 600 + 13 * 4 = 31_652 of 200_000: still 16 percent, still only the ring in the row.
  expect(bar()?.dataset.percent).toBe('16');
  expect(bar()!.textContent?.trim()).toBe('');

  // From 70 percent the reading stands in the row as its own item: a still ring and what is left, in words.
  store.openThread!.context = { ...store.openThread!.context!, tokens: 140_000, window: 200_000 };
  await waitFor(() => bar()?.dataset.percent === '70');
  expect(bar()!.dataset.percent).toBe('70');
  expect(bar()!.textContent?.trim()).toBe('30% context left');
  expect(bar()!.querySelector('[data-testid=context-trigger] svg.ring')).not.toBeNull();
  expect(bar()!.querySelector('[data-testid=context-trigger]')!.getAttribute('aria-label')).toContain('Context: 30% left');
  // Its own item, not a part of the model's chip.
  expect(bar()!.closest('.picker')).toBeNull();
  query<HTMLButtonElement>('[data-testid=context-trigger]').click();
  await waitFor(() => document.querySelector('[data-testid=context-popup]') !== null);
  expect(query('[data-testid=context-popup]').textContent).toContain(count(140_000));
  expect(query('[data-testid=compaction-part]').textContent?.replace(/\s+/g, ' ').trim()).toBe(
    'Older messages summarized to make room, 184K to 31K tokens'
  );

  // At 69 the reading hides and the ring stays.
  store.openThread!.context = { ...store.openThread!.context!, tokens: 138_000, window: 200_000 };
  await waitFor(() => bar()?.dataset.percent === '69');
  expect(bar()!.querySelector('[data-testid=context-trigger]')!.textContent?.trim()).toBe('');
  expect(bar()!.querySelector('[data-testid=context-trigger] svg.ring')).not.toBeNull();

  // A thread with a pending permission keeps the chip named: the row is the same in every state.
  query<HTMLButtonElement>('[data-thread-id="t-bench"]').click();
  await waitFor(() => store.openThread?.id === 't-bench');
  await waitFor(() => document.querySelector('[data-testid=timeline] [data-testid=permission-card]') !== null);
  expect(query('[data-testid=composer-picker]').querySelector('.label')).not.toBeNull();
});

test('a compaction that names no size leaves the ring empty and broken until the next answer measures it', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors');
  const bar = () => document.querySelector<HTMLElement>('[data-testid=composer] .bar [data-testid=context-meter]');
  const send = async (text: string) => {
    const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
    input.value = text;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
    query<HTMLButtonElement>('[data-testid=composer-send]').click();
  };
  // Nearly full: the words stand beside the ring.
  // Measured now: a reading hours old would be a cold cache, and the send would ask to compact first.
  store.openThread!.context = { ...store.openThread!.context!, tokens: 190_000, window: 200_000, at: Date.now() };
  await waitFor(() => bar()?.dataset.percent === '95');
  expect(bar()!.textContent?.trim()).toBe('5% context left');

  await send('[compact-unmeasured]');
  await waitFor(() => store.openThread?.status === 'idle' && store.openThread.context?.pending === true);
  // The old count is gone at once: no share, no words, a name that says why.
  await waitFor(() => bar()?.dataset.pending === 'true');
  expect(bar()!.dataset.percent).toBe('');
  expect(bar()!.dataset.level).toBe('low');
  expect(bar()!.textContent?.trim()).toBe('');
  expect(bar()!.querySelector('[data-testid=context-trigger]')!.getAttribute('title')).toBe('Compacted. The new size is not measured yet.');
  query<HTMLButtonElement>('[data-testid=context-trigger]').click();
  await waitFor(() => document.querySelector('[data-testid=context-pending]') !== null);
  expect(document.querySelector('[data-testid=context-popup] .total')).toBeNull();
  expect(document.querySelector('[data-testid=context-info]')).toBeNull();

  await send('next answer');
  await waitFor(() => store.openThread?.status === 'idle' && store.openThread.context?.pending !== true);
  await waitFor(() => bar()?.dataset.pending === undefined);
  expect(Number(bar()!.dataset.percent)).toBeGreaterThan(0);
});

test('a first prompt has no context ring, even with an image, until it belongs to a thread', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors');
  const bar = () => document.querySelector<HTMLElement>('[data-testid=composer] .bar [data-testid=context-meter]');
  query<HTMLButtonElement>('[data-testid=new-thread]').click();
  await waitFor(() => store.draft !== null && store.openThread === null);
  await waitFor(() => document.querySelector('[data-testid=composer-input]') !== null);
  expect(bar()).toBeNull();
  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'Describe this picture';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  store.composerStates.draft!.attachments = [{ kind: 'image', mimeType: 'image/png', data: 'aW1hZ2U=', name: 'scene.png' }];
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(bar()).toBeNull();

  await store.open('t-descriptors');
  await waitFor(() => bar()?.dataset.percent === '16');
});

test('a thread without a session keeps its empty context details', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors');
  store.openThread!.sessionId = null;
  store.openThread!.context = null;
  await waitFor(() => document.querySelector('[data-testid=context-meter]')?.getAttribute('data-percent') === '');
  query<HTMLButtonElement>('[data-testid=context-trigger]').click();
  await waitFor(() => document.querySelector('[data-testid=context-popup]') !== null);
  expect(query('[data-testid=context-popup]').textContent).toContain('No measurement received from this agent yet.');
  expect(query<HTMLButtonElement>('[data-testid=context-compact]').disabled).toBe(true);
});

test('a nearly full context still warns when the meter is hidden', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors');
  work.show('header.context', false);
  await waitFor(() => document.querySelector('[data-testid=context-meter]') === null);
  store.openThread!.context = { tokens: 190_000, window: 200_000, at: Date.now() };
  await waitFor(() => document.querySelector('[data-testid=context-meter]') !== null);
  expect(query('[data-testid=context-trigger]').textContent?.trim()).toBe('5% context left');
});
