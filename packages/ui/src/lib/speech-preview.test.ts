import { afterEach, expect, test, vi } from 'vitest';
import type { Client } from './client';
import { SpeechPreview } from './speech-preview';
import type { Piece } from './speech-recorder';

afterEach(() => vi.unstubAllGlobals());

const tick = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };
/** Everything said so far, longer each time. */
let far = 0;
const snapshot = async (): Promise<Piece | null> => ({ audio: new Uint8Array([1, 2]), to: ++far, cut: false });

test('slow previews skip ticks, preserve the recording revision and publish only current text', async () => {
  vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) });
  let resolve!: (result: { text: string }) => void;
  const call = vi.fn(() => new Promise<{ text: string }>(done => { resolve = done; }));
  const ontext = vi.fn(() => true), onerror = vi.fn();
  const preview = new SpeechPreview({ call } as unknown as Client, 'recording-revision', ontext, onerror);
  const take = vi.fn(snapshot);
  preview.update(take); preview.update(take); await tick();
  expect(take).toHaveBeenCalledTimes(1);
  expect(call).toHaveBeenCalledWith('speech.transcribe', expect.objectContaining({ revision: 'recording-revision', audio: 'AQI=' }));
  resolve({ text: ' first words ' }); await tick();
  expect(ontext).toHaveBeenCalledWith('first words');
  preview.update(take); await tick();
  expect(call).toHaveBeenCalledTimes(2);
  resolve({ text: 'first words revised' }); await tick(); await preview.stop();
  expect(ontext).toHaveBeenLastCalledWith('first words revised');
  expect(onerror).not.toHaveBeenCalled();
});

test('previews are marked as such, and the language the first one heard goes with the next', async () => {
  const call = vi.fn(async () => ({ text: 'bonjour', language: 'french' }));
  const preview = new SpeechPreview({ call } as unknown as Client, 'revision', () => true, vi.fn());
  preview.update(snapshot); await tick();
  expect(call).toHaveBeenLastCalledWith('speech.transcribe', expect.not.objectContaining({ language: expect.anything() }));
  expect(call).toHaveBeenLastCalledWith('speech.transcribe', expect.objectContaining({ preview: true }));
  expect(preview.language).toBe('french');
  preview.update(snapshot); await tick();
  expect(call).toHaveBeenLastCalledWith('speech.transcribe', expect.objectContaining({ preview: true, language: 'french' }));
  await preview.stop();
});

test('stop cancels its own request and drains it before final transcription can start', async () => {
  let resolve!: (result: { text: string }) => void;
  const call = vi.fn((method: string) => method === 'speech.cancel' ? Promise.resolve({ ok: true }) : new Promise(done => { resolve = done; }));
  const ontext = vi.fn(() => true), onerror = vi.fn();
  const preview = new SpeechPreview({ call } as unknown as Client, 'revision', ontext, onerror);
  preview.update(snapshot); await tick();
  const requestId = (call.mock.calls[0] as unknown as [string, { requestId: string }])[1].requestId;
  let drained = false;
  const stopped = preview.stop().then(() => { drained = true; }); await tick();
  expect(call).toHaveBeenLastCalledWith('speech.cancel', { requestId });
  expect(drained).toBe(false);
  resolve({ text: 'late result' }); await stopped;
  expect(ontext).not.toHaveBeenCalled();
  preview.update(snapshot); await tick(); expect(call).toHaveBeenCalledTimes(2);
  expect(onerror).not.toHaveBeenCalled();
});

test('cancellation during resampling never starts an RPC', async () => {
  let resolve!: (value: Piece) => void;
  const call = vi.fn(), ontext = vi.fn(() => true);
  const preview = new SpeechPreview({ call } as unknown as Client, 'revision', ontext, vi.fn());
  preview.update(() => new Promise(done => { resolve = done; }));
  const stopped = preview.stop(); resolve({ audio: new Uint8Array([1]), to: 1, cut: false }); await stopped;
  expect(call).not.toHaveBeenCalled(); expect(ontext).not.toHaveBeenCalled();
});

test('silence skips network work and a provider error pauses previews without repeated calls', async () => {
  const call = vi.fn().mockRejectedValue(new Error('rate limited'));
  const onerror = vi.fn();
  const preview = new SpeechPreview({ call } as unknown as Client, 'revision', () => true, onerror);
  preview.update(() => Promise.resolve(null)); await tick(); expect(call).not.toHaveBeenCalled();
  preview.update(snapshot); await tick(); expect(onerror).toHaveBeenCalledOnce();
  preview.update(snapshot); await tick(); expect(call).toHaveBeenCalledOnce();
  await preview.stop();
});

test('past what an engine hears at once, the words before the cut stay and the next ones follow, in one write', async () => {
  const texts = ['one', 'one two three', 'four', 'four five'], call = vi.fn(async () => ({ text: texts.shift()! }));
  const pieces: Piece[] = [[4, false], [11, true], [14, false], [16, false]].map(([to, cut]) => ({ audio: new Uint8Array(1), to: to as number, cut: cut as boolean }));
  const listen = vi.fn(async (_from: number, _heard: number) => pieces.shift() ?? null), write = vi.fn((_words: string) => true);
  const preview = new SpeechPreview({ call } as unknown as Client, 'revision', write, vi.fn());
  for (let time = 0; time < 3; time++) { preview.update(listen); await tick(); await tick(); }
  expect(listen.mock.calls).toEqual([[0, 0], [0, 4], [11, 11], [11, 14]]);
  expect(write.mock.calls).toEqual([['one'], ['one two three four'], ['one two three four five']]);
  expect(preview.rest).toBe(0);
});

test('words the person changed are not heard again: the next ones begin where they end', async () => {
  const texts = ['one', 'one two', 'two', 'two three'], call = vi.fn(async () => ({ text: texts.shift()! }));
  const answers = [true, false, null, true], write = vi.fn((_words: string) => answers.shift()!);
  let to = 0;
  const listen = vi.fn(async (_from: number, _heard: number) => ({ audio: new Uint8Array(1), to: ++to, cut: false }));
  const preview = new SpeechPreview({ call } as unknown as Client, 'revision', write, vi.fn());
  for (let time = 0; time < 4; time++) { preview.update(listen); await tick(); }
  expect(listen.mock.calls).toEqual([[0, 0], [0, 1], [1, 1], [1, 3]]);
  expect(write.mock.calls).toEqual([['one'], ['one two'], ['two'], ['two three']]);
  expect(preview.rest).toBe(1);
  // A box that took nothing for a while keeps none of it for written.
  preview.taken();
  expect(preview.rest).toBe(4);
});
