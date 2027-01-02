import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import type { Client } from './client';
import { SpeechHearing, type Tape } from './speech-hearing';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

type Params = { requestId: string; audio?: string; sequence?: number; preview?: boolean; language?: string; revision?: string };
type Answer = { text: string; language?: string } | Error | Promise<{ text: string }>;

/** The audio of a test is where it begins and ends, in seconds. */
const range = (from: number, to: number) => new TextEncoder().encode(`${from}-${to}`);

/** Somebody who spoke until `end`, and the seconds where an engine may cut. */
class Said implements Tape {
  forgot = 0;
  quiet: number[] = [];
  constructor(public end: number, public voice = end) {}
  piece = async (from: number, heard: number, most: number) => {
    if (this.voice <= heard || this.end - from < 0.4) return null;
    const cut = this.end - from > most, to = cut ? from + most : this.end;
    return { audio: range(from, to), to, cut };
  };
  part = async (from: number, least: number, cuts: readonly number[]) => {
    if (this.end - from < least) return null;
    const to = cuts.findLast(at => at > from && at - from <= 100) ?? (this.end - from >= 100 ? from + 90 : 0);
    return to ? { audio: range(from, to), to } : null;
  };
  chunk = async (from: number) => this.end - from < 0.1 ? null : { audio: range(from, Math.min(this.end, from + 1)), to: Math.min(this.end, from + 1) };
  after = async (from: number) => range(from, this.end);
  rests = (at: number) => this.quiet.includes(at);
  forget = (to: number) => { this.forgot = to; };
}

/** An engine that answers what the test says, and what it was asked: the seconds it heard, and how. */
function engine(answers: Answer[] | ((range: string, preview: boolean) => Answer), status: object = {}) {
  const asked: string[] = [], troubles: unknown[] = [], calls: [string, Params][] = [];
  const call = vi.fn(async (method: string, params: Params) => {
    calls.push([method, params]);
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: `revision ${calls.filter(([name]) => name === method).length + 1}`, previewIntervalMs: 1000, ...status };
    if (method === 'speech.cancel' || method === 'speech.streamStart') return { ok: true };
    const heard = params.audio === undefined ? '' : atob(params.audio);
    asked.push(method === 'speech.transcribe' ? `${params.preview ? 'early' : 'last'} ${heard}` : `${method.slice('speech.stream'.length).toLowerCase()} ${params.sequence} ${heard}`.trim());
    const answer = Array.isArray(answers) ? answers.shift() : answers(heard, !!params.preview);
    if (answer === undefined) throw new Error(`asked once more: ${asked.at(-1)}`);
    if (answer instanceof Error) throw answer;
    return await answer;
  });
  const client = { call } as unknown as Client;
  const listens = (tape: Tape, write: (words: string, joined?: boolean) => boolean | null = () => true, machine: { client: Client | null } = { client }) =>
    new SpeechHearing(machine, { ready: true, engine: 'local', revision: 'revision 1', previewIntervalMs: 1000, ...status } as never, tape, write, cause => troubles.push(cause));
  return { client, asked, troubles, calls, listens, names: () => calls.map(([method]) => method.slice('speech.'.length)) };
}
const settle = () => vi.advanceTimersByTimeAsync(0);
const later = <T>() => { let done!: (value: T) => void; return { promise: new Promise<T>(resolve => { done = resolve; }), done }; };

test('a slow engine skips hearings, and only words that were not heard yet are asked for', async () => {
  const slow = later<{ text: string }>(), { asked, calls, listens } = engine([slow.promise, { text: 'first words again' }]);
  const tape = new Said(2), write = vi.fn(() => true), hearing = listens(tape, write);
  hearing.update(); hearing.update(); await settle(); hearing.update(); await settle();
  expect(asked).toEqual(['early 0-2']);
  expect(calls[0]![1]).toMatchObject({ revision: 'revision 1', preview: true });
  slow.done({ text: ' first words ' }); await settle();
  hearing.update(); await settle();
  expect(asked).toHaveLength(1);
  tape.end = tape.voice = 3; hearing.update(); await settle();
  expect(asked).toEqual(['early 0-2', 'early 0-3']);
  expect(write.mock.calls).toEqual([['first words'], ['first words again']]);
});

test('the language the first hearing found goes with the next ones, and with the last', async () => {
  const { calls, listens } = engine([{ text: 'bonjour', language: 'french' }, { text: 'bonjour à tous' }, { text: 'Bonjour à tous.' }]);
  const tape = new Said(2), hearing = listens(tape);
  hearing.update(); await settle(); tape.end = tape.voice = 3; hearing.update(); await settle();
  expect(await hearing.finish()).toBe('written');
  expect(calls.map(([, params]) => [params.language, params.preview])).toEqual([[undefined, true], ['french', true], ['french', undefined]]);
});

test('the end gives up an early hearing under way before it asks for the last one', async () => {
  const slow = later<{ text: string }>(), { asked, calls, names, listens } = engine([slow.promise, { text: 'All of it.' }]);
  const write = vi.fn(() => true), hearing = listens(new Said(3), write);
  hearing.update(); await settle();
  const end = hearing.finish(); await settle();
  expect(names()).toEqual(['transcribe', 'cancel']);
  expect(calls[1]![1].requestId).toBe(calls[0]![1].requestId);
  slow.done({ text: 'too late' });
  expect(await end).toBe('written');
  expect(asked).toEqual(['early 0-3', 'last 0-3']);
  expect(write.mock.calls).toEqual([['All of it.']]);
});

test('past what an engine hears at once, the words before the cut stay and the next ones follow, in one write', async () => {
  const { asked, listens } = engine([{ text: 'one' }, { text: 'one two three' }, { text: 'four' }, { text: 'four five' }]);
  const tape = new Said(4), write = vi.fn((_words: string) => true), hearing = listens(tape, write);
  // 12 seconds at once from an engine that is asked each second and a half.
  Object.defineProperty(hearing, 'interval', { value: 1500 });
  for (const end of [4, 14, 16]) { tape.end = tape.voice = end; hearing.update(); await settle(); }
  expect(asked).toEqual(['early 0-4', 'early 0-12', 'early 12-14', 'early 12-16']);
  expect(write.mock.calls).toEqual([['one'], ['one two three four'], ['one two three four five']]);
});

test('words the person changed are not heard again: the next ones begin where they end', async () => {
  const { asked, listens } = engine([{ text: 'one' }, { text: 'one two' }, { text: 'two' }, { text: 'two three' }, { text: 'Two, three.' }]);
  const answers = [true, false, null, true, true, true], write = vi.fn((_words: string) => answers.shift()!);
  const tape = new Said(1), hearing = listens(tape, write);
  for (const end of [1, 2, 3, 4]) { tape.end = tape.voice = end; hearing.update(); await settle(); }
  await hearing.finish();
  expect(asked).toEqual(['early 0-1', 'early 0-2', 'early 1-3', 'early 1-4', 'last 1-4']);
  // Those the box did not take yet are written as soon as it does, before the next ones are heard.
  expect(write.mock.calls).toEqual([['one'], ['one two'], ['two'], ['two'], ['two three'], ['Two, three.']]);
});

test('a model that fails is asked again, later each time, and its trouble is told from the second time on', async () => {
  let works = false;
  const ended = new Error('the model ended'), { asked, troubles, calls, listens } = engine(heard => works ? { text: `words of ${heard}` } : ended);
  const tape = new Said(2), write = vi.fn((_words: string) => true), hearing = listens(tape, write);
  const during = async (ms: number) => { for (let at = 0; at < ms; at += 250) { hearing.update(); await vi.advanceTimersByTimeAsync(250); } };
  await during(1000);
  expect([asked.length, troubles]).toEqual([1, []]);
  await during(1500);
  expect([asked.length, troubles]).toEqual([2, [ended]]);
  await during(4000); await during(8000); await during(8000);
  expect(asked).toHaveLength(5);
  works = true; await during(8000);
  expect(write).toHaveBeenLastCalledWith('words of 0-2');
  expect(troubles.at(-1)).toBeNull();
  // The settings may have changed: the last request goes with what the core says now.
  expect(calls.findLast(([method]) => method === 'speech.transcribe')![1].revision).toBe('revision 6');
});

test('the last hearing is asked for twice, then fails, and can be asked for again', async () => {
  const { asked, listens } = engine([new Error('the model ended'), new Error('once more'), { text: 'All of it.' }]);
  const write = vi.fn((_words: string) => true), hearing = listens(new Said(3), write);
  await expect(hearing.finish()).rejects.toThrow('once more');
  expect(write).not.toHaveBeenCalled();
  expect(await hearing.finish()).toBe('written');
  expect([asked, write.mock.calls]).toEqual([['last 0-3', 'last 0-3', 'last 0-3'], [['All of it.']]]);
});

test('five minutes are heard for the last time once each, in parts a core takes, while the person goes on', async () => {
  const { asked, listens } = engine((heard, preview) => ({ text: preview ? `(${heard})` : heard }));
  const tape = new Said(0), box = { text: '' }, hearing = listens(tape, words => { box.text = words; return true; });
  for (tape.end = tape.voice = 1; tape.end < 300; tape.end = tape.voice = tape.end + 1) { hearing.update(); await settle(); }
  expect(await hearing.finish()).toBe('written');
  const last = asked.filter(heard => heard.startsWith('last')).map(heard => heard.split(/[ -]/).slice(1).map(Number) as [number, number]);
  let to = 0;
  for (const [from, until] of last) { expect(from).toBe(to); expect(until - from).toBeLessThanOrEqual(100); to = until; }
  expect(to).toBe(300);
  expect(box.text).toBe(last.map(([from, until]) => `${from}-${until}`).join(' '));
  expect(tape.forgot).toBeGreaterThan(200);
});

test('a pause is when the first half minute has its last hearing, and a voice that went on is heard first', async () => {
  const { asked, listens } = engine((heard, preview) => ({ text: preview ? 'early' : heard }));
  const tape = new Said(40), hearing = listens(tape);
  hearing.update(); await settle();
  expect(asked.at(-1)).toMatch(/^early/);
  const before = asked.length;
  hearing.update(); await settle();
  expect(asked.slice(before)).toEqual([expect.stringMatching(/^last 0-/)]);
});

test('a dictation without a word is a silence, and one that had some is written', async () => {
  const silent = engine([{ text: ' ' }]);
  expect(await silent.listens(new Said(3)).finish()).toBe('silence');
  const { listens } = engine([{ text: 'one' }, { text: '' }]), hearing = listens(new Said(3));
  hearing.update(); await settle();
  expect(await hearing.finish()).toBe('written');
});

test('nothing is written nor asked once nobody wants it', async () => {
  const slow = later<{ text: string }>(), { names, listens } = engine([slow.promise]);
  const write = vi.fn(() => true), hearing = listens(new Said(3), write);
  hearing.update(); await settle(); hearing.stop(); slow.done({ text: 'too late' }); await settle();
  hearing.update(); await settle();
  expect([names(), write.mock.calls]).toEqual([['transcribe', 'cancel'], []]);
});

test('an engine that writes meanwhile gets each second once, and ends with what is left', async () => {
  const { asked, calls, listens } = engine([{ text: 'Bonjour' }, { text: 'Bonjour le' }, { text: 'Bonjour le monde.' }], { streaming: true });
  const tape = new Said(2.5), write = vi.fn((_words: string, _joined?: boolean) => true), hearing = listens(tape, write);
  expect(hearing.interval).toBe(400);
  for (let time = 0; time < 3; time++) { hearing.update(); await settle(); }
  expect(await hearing.finish()).toBe('written');
  expect(asked).toEqual(['chunk 0 0-1', 'chunk 1 1-2', 'finish 2 2-2.5']);
  expect(new Set(calls.map(([, params]) => params.requestId)).size).toBe(1);
  expect(write.mock.calls).toEqual([['Bonjour', false], ['Bonjour le', false], ['Bonjour le monde.', false]]);
});

test('an engine that writes meanwhile and ends begins anew, and loses nothing', async () => {
  const { asked, names, listens } = engine([{ text: 'one' }, new Error('the model ended'), { text: 'one' }, { text: 'one two' }, new Error('again'), { text: 'One, two.' }], { streaming: true });
  const box: string[] = [], tape = new Said(2), hearing = listens(tape, words => { box.push(words); return true; });
  for (let time = 0; time < 3; time++) { hearing.update(); await settle(); }
  await vi.advanceTimersByTimeAsync(2000);
  for (let time = 0; time < 3; time++) { hearing.update(); await settle(); }
  expect(asked).toEqual(['chunk 0 0-1', 'chunk 1 1-2', 'chunk 0 0-1', 'chunk 1 1-2']);
  // At the end too: then the recording is heard as a whole.
  await hearing.finish();
  expect(asked.slice(4)).toEqual(['finish 2', 'last 0-2']);
  expect(names().filter(name => name === 'cancel')).toHaveLength(2);
  expect(box).toEqual(['one', 'one', 'one two', 'One, two.']);
});

test('an engine that begins each time and never writes is one that fails, asked later each time', async () => {
  const ended = new Error('the model ended'), { names, troubles, listens } = engine(() => ended, { streaming: true });
  const hearing = listens(new Said(3));
  for (let at = 0; at < 20_000; at += 400) { hearing.update(); await vi.advanceTimersByTimeAsync(400); }
  expect(names().filter(name => name === 'streamStart').length).toBeLessThan(7);
  expect(troubles.length).toBeGreaterThan(1);
  expect(troubles).not.toContain(null);
});

test('words that the box did not take are written at the end, when nobody spoke after them', async () => {
  const { asked, listens } = engine(heard => ({ text: `words of ${heard}` }));
  let composes = true;
  const write = vi.fn((_words: string) => composes ? null : true), tape = new Said(3), hearing = listens(tape, write);
  hearing.update(); await settle();
  tape.end = 130; hearing.update(); await settle(); hearing.update(); await settle();
  expect(asked.filter(heard => heard.startsWith('last'))).toEqual(['last 0-90']);
  composes = false;
  expect(await hearing.finish()).toBe('written');
  expect(asked.filter(heard => heard.startsWith('last'))).toHaveLength(1);
  expect(write).toHaveBeenLastCalledWith('words of 0-90');
});

test('words that the box did not take are written as soon as it takes some, whoever speaks or not', async () => {
  for (const streaming of [false, true]) {
    const { listens } = engine([{ text: 'What I said' }], { streaming });
    let composes = true;
    const write = vi.fn((_words: string) => composes ? null : true), tape = new Said(1), hearing = listens(tape, write);
    hearing.update(); await settle(); hearing.update(); await settle();
    composes = false; write.mockClear();
    hearing.update(); await settle(); hearing.update(); await settle();
    expect(write.mock.calls.map(([words]) => words)).toEqual(['What I said']);
    hearing.stop();
  }
});

test('a machine that answers on another connection is asked there from then on', async () => {
  const before = vi.fn(async () => { throw new Error('closed'); }), { client, listens } = engine([{ text: 'What I said' }]);
  const machine: { client: Client | null } = { client: { call: before } as unknown as Client }, write = vi.fn(() => true);
  const hearing = listens(new Said(3), write, machine);
  hearing.update(); await settle();
  expect(before).toHaveBeenCalled();
  machine.client = null;
  await expect(hearing.finish()).rejects.toThrow('not connected');
  machine.client = client;
  expect(await hearing.finish()).toBe('written');
  expect(write).toHaveBeenLastCalledWith('What I said');
});

test('an engine that writes meanwhile begins anew at a pause once it has heard much', async () => {
  let heard = 0;
  const { asked, listens } = engine(() => ({ text: `${++heard}` }), { streaming: true });
  const tape = new Said(85), hearing = listens(tape);
  tape.quiet = [83];
  for (let time = 0; time < 87; time++) { hearing.update(); await settle(); }
  expect(asked.slice(-3)).toEqual(['chunk 82 82-83', 'finish 83', 'chunk 0 83-84']);
  expect(tape.forgot).toBe(83);
});

test('once the person took the words, only those after them are written, from a whole word on', async () => {
  const { listens } = engine([{ text: 'Bonjour le' }, { text: 'Bonjour le monde' }, { text: 'Bonjour le monde. Ça' }, { text: 'Bonjour le monde, ça va' }], { streaming: true });
  const answers = [true, false, true, true, true], write = vi.fn((_words: string, _joined?: boolean) => answers.shift()!);
  const hearing = listens(new Said(3), write);
  for (let time = 0; time < 4; time++) { hearing.update(); await settle(); }
  await hearing.finish();
  expect(write.mock.calls).toEqual([['Bonjour le', false], ['Bonjour le monde', false], ['monde', false], ['monde. Ça', false], ['monde, ça va', false]]);
});

test('what goes on with the last word taken is written without a space, and a shorter text writes nothing', async () => {
  for (const [taken, text, more] of [
    ['Bonj', 'Bonjour le', ['our le', true]], ['le monde', 'le monde, ça', [', ça', true]],
    ['le mondes', 'le monde est', ['est', false]], ['le monde est', 'le monde', undefined],
  ] as const) {
    const { listens } = engine([{ text: taken }, { text: `${taken}X` }, { text }], { streaming: true });
    const answers = [true, false], write = vi.fn((_words: string, _joined?: boolean) => answers.shift() ?? true), hearing = listens(new Said(3), write);
    for (let time = 0; time < 3; time++) { hearing.update(); await settle(); }
    write.mockClear();
    hearing.update(); await settle();
    expect(write.mock.calls[0], taken).toEqual(more);
    hearing.stop();
  }
});
