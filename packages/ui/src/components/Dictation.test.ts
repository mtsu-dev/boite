import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../lib/client';
import { Store } from '../lib/store.svelte';
import { FakeClient } from '../lib/fake-client';
import { recordingFormat } from '../lib/voice-note';
import { strings } from '../lib/strings';
import VoiceNoteChip from './VoiceNoteChip.svelte';
import type { SpokenBox } from '../lib/spoken-words';
import Dictation from './Dictation.svelte';
import DictationElsewhere from './DictationElsewhere.svelte';
import VoiceInputSettings from './VoiceInputSettings.svelte';
import { voice } from '../lib/voice-prefs.svelte';
import { setExperiment } from '../lib/experiments';
import { chatCovers } from '../lib/keep-screen-on.svelte';
import { dictations } from '../lib/dictations.svelte';
import { parts } from '../lib/deferred-parts';
import { reactive } from '../test/reactive.svelte';

type Heard = { audio: Uint8Array; to: number } | null;
const recorder = vi.hoisted(() => ({
  voice: 1, end: 1, ended: () => {}, finish: vi.fn(async () => {}), stop: vi.fn(async () => new Uint8Array(3244)), dispose: vi.fn(), fetched: vi.fn(),
  piece: async (_from: number, _heard: number): Promise<Heard & { cut: boolean } | null> => null,
  part: async (_from: number, _least: number): Promise<Heard> => null,
}));
vi.mock('../lib/speech-recorder', () => ({
  SPEECH_PART_SECONDS: 100,
  SpeechRecorder: class {
    async start(_level: unknown, ended: () => void) { recorder.ended = ended; }
    finish = recorder.finish;
    stop = recorder.stop;
    dispose = recorder.dispose;
    get voice() { return recorder.voice; }
    get end() { return recorder.end; }
    piece = (from: number, heard: number) => recorder.piece(from, heard);
    part = (from: number, least: number) => recorder.part(from, least);
    chunk = async () => null;
    after = async () => new Uint8Array(1);
    rests = () => false;
    forget() {}
  },
  fetchCaptureScript: recorder.fetched,
  audioBase64: () => 'AQ==', microphoneError: (error: Error) => error.message,
}));
const shell = vi.hoisted(() => ({ linux: false }));
vi.mock('../lib/shell-platform', async (original) => ({ ...await original<typeof import('../lib/shell-platform')>(), linuxShell: () => shell.linux }));
/** The message box, with its caret at the end. */
const written = { text: '' };
const draft = (): SpokenBox => ({
  text: () => written.text, selection: () => ({ start: written.text.length, end: written.text.length }), write(text) { written.text = text; },
});
let mounted: ReturnType<typeof mount> | undefined;
// The recording's menu floats at the microphone, and jsdom has no ResizeObserver to follow it with.
beforeEach(() => { vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} }); setExperiment('raw-audio', true); });
afterEach(async () => { for (const one of dictations.all) one.cancel(); dictations.covered = false; if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; vi.clearAllMocks(); vi.unstubAllGlobals(); vi.useRealTimers(); hide(false); written.text = ''; recorder.voice = recorder.end = 1; recorder.piece = async () => null; recorder.part = async () => null; shell.linux = false; voice.setRawAudio(true); setExperiment('raw-audio', false); });

const phase = () => document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase');
const press = (name: string) => { document.querySelector<HTMLButtonElement>(`[data-testid="${name}"]`)!.click(); flushSync(); };
/** The page goes out of sight, or comes back. */
function hide(hidden: boolean) {
  if (document.hidden === hidden) return;
  Object.defineProperty(document, 'hidden', { configurable: true, value: hidden });
  document.dispatchEvent(new Event('visibilitychange')); flushSync();
}
/** A dictation whose core answers each request with the next of these texts. */
function dictation(...texts: string[]) {
  const asked: { method: string; preview: boolean }[] = [], onerror = vi.fn();
  const call = vi.fn(async (method: string, params: { preview?: boolean } = {}) => {
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'revision', previewIntervalMs: 1500 };
    if (method !== 'speech.transcribe') return { ok: true };
    asked.push({ method, preview: !!params.preview });
    return { text: texts.shift() ?? '' };
  });
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror,
  } });
  flushSync();
  return { asked, onerror };
}
/** A core that gives these texts, one after the other. */
const answers = (...texts: string[]) => vi.fn(async (method: string) =>
  method === 'speech.status' ? { ready: true, engine: 'local', revision: 'revision', previewIntervalMs: 1500 } : method === 'speech.transcribe' ? { text: texts.shift() ?? '' } : { ok: true });
const passes = async (ms: number) => { await vi.advanceTimersByTimeAsync(ms); flushSync(); };

test('Android hides the page behind its question about the microphone: the dictation begins once it shows again', async () => {
  vi.useFakeTimers();
  dictation('Bonjour.');
  press('dictation-start'); hide(true); await passes(200);
  expect(phase()).toBe('opening');
  hide(false); await passes(0);
  expect(phase()).toBe('recording');
  press('dictation-stop'); await passes(0);
  expect(written.text).toBe('Bonjour.');
});

test('a page left while the microphone opens gets no recording', async () => {
  vi.useFakeTimers();
  dictation();
  press('dictation-start'); hide(true); await passes(900);
  expect(phase()).toBe('opening');
  await passes(200);
  expect(phase()).toBe('idle');
  expect(recorder.dispose).toHaveBeenCalled();
});

test('a page left while the core is slow to say that it listens closes the microphone at once', async () => {
  vi.useFakeTimers();
  const call = vi.fn((method: string) => method === 'speech.status' ? new Promise(() => {}) : Promise.resolve({ ok: true }));
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  press('dictation-start'); await passes(5000);
  expect(phase()).toBe('opening');
  hide(true); await passes(0);
  expect(phase()).toBe('idle');
  expect(recorder.dispose).toHaveBeenCalled();
});

test('a stream that fails leaves the recording, which the end has transcribed as a whole', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return { ready: true, engine: 'local', streaming: true, revision: 'revision' };
    if (method === 'speech.streamFinish') throw new Error('the model ended');
    return method === 'speech.transcribe' ? { text: 'Bonjour.' } : { ok: true };
  });
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  press('dictation-start'); await vi.waitFor(() => expect(phase()).toBe('recording'));
  press('dictation-stop'); await vi.waitFor(() => expect(phase()).toBe('idle'));
  expect(written.text).toBe('Bonjour.');
});

test('a page left while someone speaks closes the microphone and writes what was said, or nothing after a silence', async () => {
  vi.useFakeTimers();
  dictation('Bonjour.');
  press('dictation-start'); await passes(0);
  hide(true); await passes(0);
  expect(recorder.finish).toHaveBeenCalledOnce();
  expect(written.text).toBe('Bonjour.');
  expect(phase()).toBe('idle');
  hide(false); recorder.voice = 0;
  press('dictation-start'); await passes(0);
  hide(true); await passes(0);
  expect(phase()).toBe('idle');
  expect(recorder.finish).toHaveBeenCalledOnce();
});

test('the words are in the box while they are spoken, and the final ones take their place', async () => {
  vi.useFakeTimers();
  written.text = 'Draft.';
  let to = 0;
  recorder.piece = async () => ({ audio: new Uint8Array(1), to: ++to, cut: false });
  const { asked } = dictation('one', 'one two', 'One, two.', 'again');
  press('dictation-start'); await passes(1500);
  expect(written.text).toBe('Draft. one');
  await passes(1500);
  expect(written.text).toBe('Draft. one two');
  press('dictation-stop'); await passes(0);
  expect(written.text).toBe('Draft. One, two.');
  expect(asked.map(({ preview }) => preview)).toEqual([true, true, false]);
  // The bin takes back all that was said, and only that.
  press('dictation-start'); await passes(1500);
  expect(written.text).toBe('Draft. One, two. again');
  press('dictation-cancel');
  expect(written.text).toBe('Draft. One, two.');
});

test('a word the keyboard is composing is not broken off, and one left unfinished holds nothing back', async () => {
  vi.useFakeTimers();
  let to = 0;
  recorder.piece = async () => ({ audio: new Uint8Array(1), to: ++to, cut: false });
  dictation('one', 'one two');
  press('dictation-start'); await passes(1000);
  document.body.dispatchEvent(new CompositionEvent('compositionupdate', { bubbles: true }));
  await passes(500);
  expect(written.text).toBe('');
  await passes(1500);
  expect(written.text).toBe('one two');
});

test('words changed while speaking are kept: the end hears only what comes after them', async () => {
  vi.useFakeTimers();
  recorder.voice = 5;
  recorder.piece = async (_from, heard) => heard < 2 ? { audio: new Uint8Array(1), to: 2, cut: false } : null;
  const { asked } = dictation('for two', 'For two and the rest.', 'and the rest.');
  press('dictation-start'); await passes(1500);
  written.text = 'four two';
  press('dictation-stop'); await passes(0);
  expect(written.text).toBe('four two and the rest.');
  expect(asked).toHaveLength(3);
});

test('a model that gives no words is started again while the person speaks, and its words come all the same', async () => {
  vi.useFakeTimers();
  let works = false, to = 0;
  recorder.piece = async () => { if (!works) throw new Error('the model ended'); return to++ ? null : { audio: new Uint8Array(1), to, cut: false }; };
  const { onerror } = dictation('All', 'All of it.');
  press('dictation-start'); await passes(1500);
  // Once is nothing to say: the next hearing has the same words.
  expect(onerror).not.toHaveBeenCalledWith(expect.stringContaining('the model ended'));
  await passes(4500);
  expect(onerror).toHaveBeenLastCalledWith(expect.stringMatching(/starts it again and keeps listening.*the model ended/));
  expect(phase()).toBe('recording');
  works = true; await passes(8000);
  expect(written.text).toBe('All');
  expect(onerror).toHaveBeenLastCalledWith('');
  press('dictation-stop'); await passes(0);
  expect(written.text).toBe('All of it.');
});

test('a dictation goes on under a picture and under the settings, where Escape is for what is over it', async () => {
  await parts.DictationPanel.load();
  vi.useFakeTimers();
  const store = reactive({ client: { call: answers('Still here.') }, connection: 'ready', connectionShown: 'ready', owner: true, page: 'chat', rowOf: () => ({ title: 'Boats' }) });
  mounted = mount(Dictation, { target: document.body, props: { store: store as unknown as Store, box: draft, onbusy: vi.fn(), onerror: vi.fn() } });
  flushSync();
  const escape = () => { const event = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }); document.body.dispatchEvent(event); flushSync(); return event.defaultPrevented; };
  press('dictation-start'); await passes(0);
  chatCovers.open++; flushSync();
  try {
    expect(escape()).toBe(false);
    expect(phase()).toBe('recording');
    // The microphone's button is under the picture: the menu has one.
    expect(document.querySelector('[data-testid="dictation-finish"]')).not.toBeNull();
  } finally { chatCovers.open--; flushSync(); }
  expect(document.querySelector('[data-testid="dictation-finish"]')).toBeNull();
  const beside = mount(DictationElsewhere, { target: document.body, props: { covered: true, onopen() {} } });
  store.page = 'settings'; flushSync();
  expect(escape()).toBe(false);
  await passes(3000);
  expect(phase()).toBe('recording');
  // The message box is hidden with all that hangs from it: the menu stands by itself.
  expect(document.querySelectorAll('[data-testid="dictation-panel"]').length).toBe(1);
  press('dictation-finish'); await passes(0);
  await unmount(beside);
  expect(written.text).toBe('Still here.');
  expect(phase()).toBe('idle');
});

test('a dictation goes on when another conversation opens, whose box says where the words go', async () => {
  vi.useFakeTimers();
  let to = 0;
  recorder.piece = async () => ({ audio: new Uint8Array(1), to: ++to, cut: false });
  const selected: string[] = [];
  const store = { client: { call: answers('one', 'one two', 'One, two.') }, connection: 'ready', connectionShown: 'ready', owner: true, page: 'chat',
    draftInput: () => undefined, rowOf: (id: string) => ({ title: `The ${id}` }), select: async (id: string) => { selected.push(id); } } as unknown as Store;
  const other = { text: '' };
  const show = (name: string, box: () => SpokenBox) => mount(Dictation, { target: document.body, props: { store, name, box, onbusy: vi.fn(), onerror: vi.fn() } });
  mounted = show('bikes', draft); flushSync();
  press('dictation-start'); await passes(1500);
  expect(written.text).toBe('one');
  expect(document.querySelector('[data-testid="dictation-where"]')).toBeNull();
  await unmount(mounted);
  mounted = show('boats', () => ({ text: () => other.text, selection: () => ({ start: 0, end: 0 }), write(text) { other.text = text; } })); flushSync();
  expect(phase()).toBe('idle');
  expect(document.querySelector('[data-testid="dictation-where"]')?.textContent).toBe('Written in The bikes');
  await passes(1500);
  expect([written.text, other.text]).toEqual(['one two', '']);
  press('dictation-finish'); await passes(0);
  expect([written.text, other.text]).toEqual(['One, two.', '']);
  expect(dictations.all).toEqual([]);
});

test('one microphone: what another box was told is written once somebody speaks here', async () => {
  vi.useFakeTimers();
  const store = { client: { call: answers('The first.', 'The second.') }, connection: 'ready', connectionShown: 'ready', owner: true, page: 'chat',
    draftInput: () => undefined, rowOf: () => undefined } as unknown as Store;
  const other = { text: '' };
  const first = mount(Dictation, { target: document.body, props: { store, name: 'bikes', box: draft, onbusy: vi.fn(), onerror: vi.fn() } });
  flushSync(); press('dictation-start'); await passes(0);
  await unmount(first);
  mounted = mount(Dictation, { target: document.body, props: { store, name: 'boats', onbusy: vi.fn(), onerror: vi.fn(),
    box: () => ({ text: () => other.text, selection: () => ({ start: 0, end: 0 }), write(text) { other.text = text; } }) } });
  flushSync(); press('dictation-start'); await passes(0);
  expect([written.text, phase()]).toEqual(['The first.', 'recording']);
  press('dictation-stop'); await passes(0);
  expect(other.text).toBe('The second.');
});

test('the microphone that is open shows before a dictation that failed, and why its words do not come shows with it', async () => {
  vi.useFakeTimers();
  let works = false;
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'revision', previewIntervalMs: 1500 };
    if (method === 'speech.transcribe' && !works) throw new Error('the model ended');
    return method === 'speech.transcribe' ? { text: 'The second.' } : { ok: true };
  });
  const store = { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true, page: 'chat', draftInput: () => undefined, rowOf: (id: string) => ({ title: `The ${id}` }) } as unknown as Store;
  const other = { text: '' };
  const show = async (name: string, box: () => SpokenBox) => {
    if (mounted) await unmount(mounted);
    mounted = mount(Dictation, { target: document.body, props: { store, name, box, onbusy: vi.fn(), onerror: vi.fn() } }); flushSync();
  };
  const reason = () => document.querySelector('[data-testid="dictation-panel"] [role="alert"]')?.textContent ?? '';
  await show('bikes', draft);
  press('dictation-start'); await passes(0);
  press('dictation-stop'); await passes(0);
  expect(phase()).toBe('error');
  let to = 0;
  recorder.piece = async () => ({ audio: new Uint8Array(1), to: ++to, cut: false });
  await show('boats', () => ({ text: () => other.text, selection: () => ({ start: 0, end: 0 }), write(text) { other.text = text; } }));
  press('dictation-start'); await passes(1500);
  await show('bikes', draft);
  expect(phase()).toBe('error');
  expect(document.querySelector('[data-testid="dictation-where"]')?.textContent).toBe('Written in The boats');
  await passes(6000);
  expect(reason()).toMatch(/keeps listening.*the model ended/);
  works = true; await passes(8000);
  expect(reason()).toBe('');
  press('dictation-finish'); await passes(0);
  expect(other.text).toBe('The second.');
  // The one that failed has its place again.
  expect(document.querySelector('[data-testid="dictation-retry"]')).not.toBeNull();
});

test('what was said for this machine goes to a provider only once the person asks for it', async () => {
  vi.useFakeTimers();
  let engine = 'local';
  const sent: string[] = [], onerror = vi.fn();
  const call = vi.fn(async (method: string, params: { revision?: string } = {}) => {
    if (method === 'speech.status') return { ready: true, engine, revision: engine, previewIntervalMs: 1500 };
    if (method !== 'speech.transcribe') return { ok: true };
    if (params.revision !== engine) throw new Error('the settings changed');
    sent.push(engine);
    return { text: 'All of it.' };
  });
  let to = 0;
  recorder.piece = async () => ({ audio: new Uint8Array(1), to: ++to, cut: false });
  mounted = mount(Dictation, { target: document.body, props: { store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store, box: draft, onbusy: vi.fn(), onerror } });
  flushSync();
  press('dictation-start'); await passes(1500);
  engine = 'api'; await passes(1500);
  expect([phase(), sent]).toEqual(['error', ['local']]);
  expect(onerror).toHaveBeenLastCalledWith(strings.speech.engineLeft);
  press('dictation-retry'); await passes(0);
  expect([phase(), sent, written.text]).toEqual(['idle', ['local', 'api'], 'All of it.']);
});

test('a dictation ends with the voice itself and with a test of the microphone, and what was said is written', async () => {
  vi.useFakeTimers();
  dictation('Before the switch.', 'Before the test.');
  const beside = [mount(DictationElsewhere, { target: document.body, props: { covered: false, onopen() {} } }), mount(VoiceInputSettings, { target: document.body })];
  flushSync();
  try {
    press('dictation-start'); await passes(0);
    expect(phase()).toBe('recording');
    voice.setEnabled(false); await passes(0);
    expect([phase(), written.text]).toEqual(['idle', 'Before the switch.']);
    voice.setEnabled(true); await passes(0);
    press('dictation-start'); await passes(0);
    press('voice-microphone-test'); await passes(0);
    expect([phase(), written.text]).toEqual(['idle', 'Before the switch. Before the test.']);
    // Nothing was said: nobody is told that nothing was heard.
    press('dictation-start'); await passes(0);
    recorder.voice = 0; voice.setEnabled(false); await passes(0);
    expect([phase(), dictations.all.length, written.text]).toEqual(['idle', 0, 'Before the switch. Before the test.']);
  } finally { voice.setEnabled(true); for (const one of beside) await unmount(one); }
});

test('a dictation ends with the conversation it is written in', async () => {
  vi.useFakeTimers();
  let gone = false;
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call: answers('lost') }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: () => ({ ...draft(), gone: () => gone }), onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync(); press('dictation-start'); await passes(1500);
  expect(phase()).toBe('recording');
  gone = true; await passes(1500);
  expect(phase()).toBe('idle');
  expect(recorder.dispose).toHaveBeenCalled();
  // One whose microphone is closed has as little to be written in.
  gone = false; recorder.finish.mockRejectedValueOnce(new Error('the sound is lost'));
  press('dictation-start'); await passes(0); press('dictation-stop'); await passes(0);
  expect(phase()).toBe('error');
  gone = true; await passes(1500);
  expect([phase(), dictations.all.length]).toEqual(['idle', 0]);
});

test('words that come after the conversation is removed do not bring its box back', async () => {
  vi.useFakeTimers();
  let gone = false, tell: (answer: { text: string }) => void = () => {};
  recorder.piece = async () => ({ audio: new Uint8Array(1), to: 1, cut: false });
  const call = vi.fn((method: string) => method === 'speech.transcribe' ? new Promise(resolve => { tell = resolve; })
    : Promise.resolve(method === 'speech.status' ? { ready: true, engine: 'local', revision: 'revision', previewIntervalMs: 1500 } : { ok: true }));
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: () => ({ ...draft(), gone: () => gone }), onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync(); press('dictation-start'); await passes(1600);
  expect(call).toHaveBeenCalledWith('speech.transcribe', expect.anything());
  gone = true; tell({ text: 'too late' }); await passes(0);
  expect([phase(), written.text, dictations.all.length]).toEqual(['idle', '', 0]);
});

test('the capture script is fetched once the page is idle, before any press', () => {
  vi.useFakeTimers();
  try {
    mounted = mount(Dictation, { target: document.body, props: {
      store: { client: { call: vi.fn() }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
      box: draft, onbusy: vi.fn(), onerror: vi.fn(),
    } });
    flushSync();
    expect(recorder.fetched).not.toHaveBeenCalled();
    vi.advanceTimersByTime(2_000);
    expect(recorder.fetched).toHaveBeenCalledOnce();
    expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('idle');
  } finally { vi.useRealTimers(); }
});

test('a microphone ending before speech status resolves finishes instead of sticking in recording', async () => {
  vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) });
  let ready!: (status: object) => void;
  const call = vi.fn((method: string) => method === 'speech.status'
    ? new Promise(resolve => { ready = resolve; })
    : Promise.resolve({ text: 'Captured before unplugging.' }));
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  await Promise.resolve(); flushSync();
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('opening');
  recorder.ended(); ready({ ready: true, engine: 'local', revision: 'revision' });
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect(recorder.finish).toHaveBeenCalledOnce();
  expect(written.text).toBe('Captured before unplugging.');
  // The model started loading when the recording did; no preview ran, so the final request detects the language.
  expect(call).toHaveBeenCalledWith('speech.warm', {});
  expect(call).toHaveBeenLastCalledWith('speech.transcribe', { requestId: expect.any(String), revision: 'revision', audio: 'AQ==', appLanguage: 'en' });
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('idle');
});

test('a core without the voice engine names the machine to update instead of the raw RPC error', async () => {
  const call = vi.fn(async () => { throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method speech.status' }); });
  const onerror = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true, core: { hostname: 'build-box' } } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror,
  } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('error');
  expect(onerror).toHaveBeenLastCalledWith(expect.stringContaining('newer Boite on build-box'));
  expect(JSON.stringify(onerror.mock.calls)).not.toContain('unknown method');
});

test('cancelling a streaming finalization cancels its request and suppresses the late transcript', async () => {
  vi.useFakeTimers();
  let finish!: (result: { text: string }) => void;
  const call = vi.fn((method: string) => method === 'speech.status'
    ? Promise.resolve({ ready: true, engine: 'local', streaming: true, revision: 'revision' })
    : method === 'speech.streamFinish' ? new Promise(resolve => { finish = resolve; }) : Promise.resolve({ ok: true }));
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync(); press('dictation-start'); await passes(400);
  press('dictation-stop'); await passes(0);
  expect(call).toHaveBeenCalledWith('speech.streamFinish', expect.objectContaining({ sequence: 0 }));
  press('dictation-cancel'); finish({ text: 'Too late.' }); await passes(0);
  expect(call).toHaveBeenCalledWith('speech.cancel', expect.objectContaining({ requestId: expect.any(String) }));
  expect(written.text).toBe('');
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('idle');
});


test('HTTP capabilities boot a real Store and fake core, then finish mounted dictation', async () => {
  vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) });
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  try {
    store.attach(client); await store.connect();
    expect(store.connection).toBe('ready');
    const status = await client.call('speech.status', {});
    const config = await client.call('speech.config', {});
    const changed = await client.call('speech.configure', { ...config, model: 'small-q5_1', modelPath: '/fixture/whisper-model.bin', language: 'french' });
    expect(changed.revision).not.toBe(status.revision);
    const onerror = vi.fn();
    mounted = mount(Dictation, { target: document.body, props: { store, box: draft, onbusy: vi.fn(), onerror } });
    flushSync();
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('recording'); });
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-stop"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(written.text).toBe('Please add a test for this change.'); });
    expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('idle');
    // Entropy failures use the same visible recording error boundary.
    vi.stubGlobal('crypto', { getRandomValues: () => { throw new Error('Random source unavailable'); } });
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('recording'); });
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-stop"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('error'); });
    expect(onerror).toHaveBeenLastCalledWith('Random source unavailable');
    expect(written.text).toBe('Please add a test for this change.');
  } finally {
    if (mounted) { await unmount(mounted); mounted = undefined; }
    store.detach(); client.close();
  }
});

test('the Linux app, whose webview grants no microphone, keeps the button off with the reason instead of failing in the composer', async () => {
  shell.linux = true;
  const call = vi.fn(async () => ({ ready: true, engine: 'local', revision: 'revision' }));
  const onerror = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror,
  } });
  flushSync();
  const button = document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!;
  expect(button.disabled).toBe(true);
  expect(button.title).toBe(strings.speech.linux);
  button.click();
  for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); }
  expect(call).not.toHaveBeenCalled();
  expect(onerror).not.toHaveBeenCalledWith(expect.stringMatching(/./));
  expect(document.querySelector('[data-testid="dictation-panel"]')).toBeNull();
});

test('closing the panel after a failed start clears the red line it left in the composer', async () => {
  const call = vi.fn(async () => ({ ready: false, engine: 'local', revision: 'revision' }));
  const onerror = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    box: draft, onbusy: vi.fn(), onerror,
  } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect(onerror).toHaveBeenLastCalledWith(expect.stringContaining('not set up'));
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-cancel"]')!.click();
  flushSync();
  expect(onerror).toHaveBeenLastCalledWith('');
});

test('Escape under Settings leaves the dictation of the hidden conversation alone', async () => {
  const store = reactive({ client: { call: vi.fn(async () => ({ ready: false, engine: 'local', revision: 'revision' })) },
    connection: 'ready', connectionShown: 'ready', owner: true, page: 'chat' });
  mounted = mount(Dictation, { target: document.body, props: { store: store as unknown as Store, box: draft, onbusy: vi.fn(), onerror: vi.fn() } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  const phase = () => document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase');
  const escape = () => { const event = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }); document.body.dispatchEvent(event); flushSync(); return event; };
  expect(phase()).toBe('error');
  store.page = 'settings';
  expect(escape().defaultPrevented).toBe(false);
  expect(phase()).toBe('error');
  store.page = 'chat';
  expect(escape().defaultPrevented).toBe(true);
  expect(phase()).toBe('idle');
});

const choice = { providerId: 'codex', accountId: 'voice', model: 'selected', effort: null, permissionMode: 'default' } as const;

test('a native note attaches only on stop and never starts transcription', async () => {
  const call = vi.fn(async () => ({ audio: ['wav'] }));
  const onfiles = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => undefined } as unknown as Store,
    choice, filesInto: () => onfiles, box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-mode=note]:enabled')).not.toBeNull(); });
  expect(call).toHaveBeenCalledWith('drafts.media', { providerId: 'codex', accountId: 'voice', model: 'selected' });
  async function record() {
    document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  }
  await record();
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-cancel]')!.click();
  flushSync();
  expect(onfiles).not.toHaveBeenCalled();
  expect(recorder.dispose).toHaveBeenCalled();
  await record();
  expect(document.querySelector('[data-testid=dictation-panel]')).toBeNull();
  expect(document.querySelector('[data-testid=dictation-stop]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=recording-finish]')!.click();
  await vi.waitFor(() => { flushSync(); expect(onfiles).toHaveBeenCalledOnce(); });
  expect(onfiles).toHaveBeenCalledWith([expect.objectContaining({ type: 'audio/wav', name: expect.stringMatching(/^voice-note-\d+-\d+\.wav$/), size: 3244 })]);
  expect(call).toHaveBeenCalledOnce();
  expect(written.text).toBe('');
  expect(document.querySelector('[data-phase=idle]')).not.toBeNull();
});

test('dictation still transcribes when the core has no native format for the model', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'drafts.media') return {};
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'r' };
    return { text: 'Write it here.' };
  });
  const onfiles = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => ({ media: ['audio'] }) } as unknown as Store,
    choice, filesInto: () => onfiles, box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-mode=dictation]:enabled')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-stop]')!.click();
  await vi.waitFor(() => expect(written.text).toBe('Write it here.'));
  expect(onfiles).not.toHaveBeenCalled();
});

test('with Raw audio off, a model that accepts audio gets dictated text and is never asked for its formats', async () => {
  voice.setRawAudio(false);
  const call = vi.fn(async (method: string) => {
    if (method === 'drafts.media') return { audio: ['wav'] };
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'r' };
    return { text: 'Typed by voice.' };
  });
  const onfiles = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => ({ media: ['audio'] }) } as unknown as Store,
    choice, filesInto: () => onfiles, box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  expect(document.querySelector('[data-mode=dictation]:enabled')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-stop]')!.click();
  await vi.waitFor(() => expect(written.text).toBe('Typed by voice.'));
  expect(call).not.toHaveBeenCalledWith('drafts.media', expect.anything());
  expect(onfiles).not.toHaveBeenCalled();
});

test('without the Raw audio experiment, a model that accepts audio gets dictated text and is never asked for its formats', async () => {
  setExperiment('raw-audio', false);
  const call = vi.fn(async (method: string) => {
    if (method === 'drafts.media') return { audio: ['wav'] };
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'r' };
    return { text: 'Typed by voice.' };
  });
  const onfiles = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => ({ media: ['audio'] }) } as unknown as Store,
    choice, filesInto: () => onfiles, box: draft, onbusy: vi.fn(), onerror: vi.fn(),
  } });
  flushSync();
  expect(document.querySelector('[data-mode=dictation]:enabled')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-stop]')!.click();
  await vi.waitFor(() => expect(written.text).toBe('Typed by voice.'));
  expect(call).not.toHaveBeenCalledWith('drafts.media', expect.anything());
  expect(onfiles).not.toHaveBeenCalled();
});

test('voice notes use a codec the browser can record and the selected model accepts', () => {
  vi.stubGlobal('MediaRecorder', { isTypeSupported: (mime: string) => mime === 'audio/ogg;codecs=opus' });
  expect(recordingFormat(['webm', 'ogg', 'wav'])).toBe('ogg');
  expect(recordingFormat(['webm', 'wav'])).toBe('wav');
  expect(recordingFormat(['webm'])).toBeNull();
  vi.stubGlobal('MediaRecorder', { isTypeSupported: (mime: string) => mime === 'audio/mp4' });
  expect(recordingFormat(['m4a', 'wav'])).toBe('m4a');
  vi.stubGlobal('MediaRecorder', { isTypeSupported: () => true });
  expect(recordingFormat(['ogg', 'webm'])).toBe('webm');
});

test('a restored note plays through a desktop-safe blob URL and releases it on removal', async () => {
  const create = vi.fn(() => 'blob:note');
  const revoke = vi.fn();
  vi.stubGlobal('URL', class extends URL { static override createObjectURL = create; static override revokeObjectURL = revoke; });
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  try {
    mounted = mount(VoiceNoteChip, { target: document.body, props: {
      attachment: { kind: 'file', name: 'voice-note-123-4800.webm', mimeType: 'audio/webm', data: 'AQ==' },
    } });
    flushSync();
    expect(create).toHaveBeenCalledWith(expect.objectContaining({ type: 'audio/webm', size: 1 }));
    const player = document.querySelector('audio')!;
    expect(player.src).toBe('blob:note');
    expect(document.querySelector('button')!.textContent).toContain('0:05');
    document.querySelector('button')!.click();
    await vi.waitFor(() => expect(play).toHaveBeenCalledOnce());
    await Promise.resolve();
    player.dispatchEvent(new Event('playing'));
    player.currentTime = 2;
    player.dispatchEvent(new Event('timeupdate'));
    flushSync();
    expect(document.querySelector('button')!.textContent).toContain('0:02 / 0:05');
    document.querySelector('button')!.click();
    expect(pause).toHaveBeenCalledOnce();
    await unmount(mounted); mounted = undefined;
    expect(revoke).toHaveBeenCalledWith('blob:note');
  } finally { play.mockRestore(); pause.mockRestore(); }
});
