import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../lib/client';
import { Store } from '../lib/store.svelte';
import { FakeClient } from '../lib/fake-client';
import { recordingFormat } from '../lib/voice-note';
import { strings } from '../lib/strings';
import VoiceNoteChip from './VoiceNoteChip.svelte';
import Dictation from './Dictation.svelte';
import { voice } from '../lib/voice-prefs.svelte';
import { setExperiment } from '../lib/experiments';
import { reactive } from '../test/reactive.svelte';

const recorder = vi.hoisted(() => ({ ended: () => {}, stop: vi.fn(async () => new Uint8Array(3244)), dispose: vi.fn(), fetched: vi.fn() }));
vi.mock('../lib/speech-recorder', () => ({
  SpeechRecorder: class {
    async start(_level: unknown, ended: () => void) { recorder.ended = ended; }
    stop = recorder.stop;
    dispose = recorder.dispose;
    async snapshot() { return null; }
    async takeChunk() { return null; }
  },
  fetchCaptureScript: recorder.fetched,
  audioBase64: () => 'AQ==', microphoneError: (error: Error) => error.message,
}));
const shell = vi.hoisted(() => ({ linux: false }));
vi.mock('../lib/shell-platform', async (original) => ({ ...await original<typeof import('../lib/shell-platform')>(), linuxShell: () => shell.linux }));
let mounted: ReturnType<typeof mount> | undefined;
// The recording's menu floats at the microphone, and jsdom has no ResizeObserver to follow it with.
beforeEach(() => { vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} }); setExperiment('raw-audio', true); });
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; vi.clearAllMocks(); vi.unstubAllGlobals(); shell.linux = false; voice.setRawAudio(true); setExperiment('raw-audio', false); });

test('the capture script is fetched once the page is idle, before any press', () => {
  vi.useFakeTimers();
  try {
    mounted = mount(Dictation, { target: document.body, props: {
      store: { client: { call: vi.fn() }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
      ontext: vi.fn(), onbusy: vi.fn(), onpreview: vi.fn(),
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
  const ontext = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    ontext, onbusy: vi.fn(), onpreview: vi.fn(),
  } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  await Promise.resolve(); flushSync();
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('opening');
  recorder.ended(); ready({ ready: true, engine: 'local', revision: 'revision' });
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect(recorder.stop).toHaveBeenCalledOnce();
  expect(ontext).toHaveBeenCalledWith('Captured before unplugging.');
  // The model started loading when the recording did; no preview ran, so the final request detects the language.
  expect(call).toHaveBeenCalledWith('speech.warm', {});
  expect(call).toHaveBeenLastCalledWith('speech.transcribe', { requestId: expect.any(String), revision: 'revision', audio: 'AQ==', appLanguage: 'en' });
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('idle');
});

test('a core without the voice engine names the machine to update instead of the raw RPC error', async () => {
  const call = vi.fn(async () => { throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method speech.status' }); });
  const onpreview = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true, core: { hostname: 'build-box' } } as unknown as Store,
    ontext: vi.fn(), onbusy: vi.fn(), onpreview,
  } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('error');
  expect(onpreview).toHaveBeenLastCalledWith('', expect.stringContaining('newer Boite on build-box'), true);
  expect(JSON.stringify(onpreview.mock.calls)).not.toContain('unknown method');
});

test('cancelling a streaming finalization cancels its request and suppresses the late transcript', async () => {
  let finish!: (result: { text: string }) => void;
  const call = vi.fn((method: string) => method === 'speech.status'
    ? Promise.resolve({ ready: true, engine: 'local', streaming: true, revision: 'revision' })
    : method === 'speech.streamFinish' ? new Promise(resolve => { finish = resolve; }) : Promise.resolve({ ok: true }));
  const ontext = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    ontext, onbusy: vi.fn(), onpreview: vi.fn(),
  } });
  flushSync(); document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  for (let i = 0; i < 25; i++) { await Promise.resolve(); flushSync(); }
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-stop"]')!.click();
  for (let i = 0; i < 25; i++) { await Promise.resolve(); flushSync(); }
  expect(call).toHaveBeenCalledWith('speech.streamFinish', expect.objectContaining({ sequence: 0 }));
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-cancel"]')!.click();
  finish({ text: 'Too late.' });
  for (let i = 0; i < 25; i++) { await Promise.resolve(); flushSync(); }
  expect(call).toHaveBeenCalledWith('speech.cancel', expect.objectContaining({ requestId: expect.any(String) }));
  expect(ontext).not.toHaveBeenCalled();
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
    const ontext = vi.fn(), onpreview = vi.fn();
    mounted = mount(Dictation, { target: document.body, props: { store, ontext, onbusy: vi.fn(), onpreview } });
    flushSync();
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('recording'); });
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-stop"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(ontext).toHaveBeenCalledWith('Please add a test for this change.'); });
    expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('idle');
    // Entropy failures use the same visible recording error boundary.
    vi.stubGlobal('crypto', { getRandomValues: () => { throw new Error('Random source unavailable'); } });
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('recording'); });
    document.querySelector<HTMLButtonElement>('[data-testid="dictation-stop"]')!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="dictation"]')?.getAttribute('data-phase')).toBe('error'); });
    expect(onpreview).toHaveBeenLastCalledWith('', 'Random source unavailable', true);
    expect(ontext).toHaveBeenCalledOnce();
  } finally {
    if (mounted) { await unmount(mounted); mounted = undefined; }
    store.detach(); client.close();
  }
});

test('the Linux app, whose webview grants no microphone, keeps the button off with the reason instead of failing in the composer', async () => {
  shell.linux = true;
  const call = vi.fn(async () => ({ ready: true, engine: 'local', revision: 'revision' }));
  const onpreview = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    ontext: vi.fn(), onbusy: vi.fn(), onpreview,
  } });
  flushSync();
  const button = document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!;
  expect(button.disabled).toBe(true);
  expect(button.title).toBe(strings.speech.linux);
  button.click();
  for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); }
  expect(call).not.toHaveBeenCalled();
  expect(onpreview).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid="dictation-panel"]')).toBeNull();
});

test('closing the panel after a failed start clears the red line it left in the composer', async () => {
  const call = vi.fn(async () => ({ ready: false, engine: 'local', revision: 'revision' }));
  const onpreview = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', owner: true } as unknown as Store,
    ontext: vi.fn(), onbusy: vi.fn(), onpreview,
  } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-start"]')!.click();
  for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); }
  expect(onpreview).toHaveBeenLastCalledWith('', expect.stringContaining('not set up'), true);
  document.querySelector<HTMLButtonElement>('[data-testid="dictation-cancel"]')!.click();
  flushSync();
  expect(onpreview).toHaveBeenLastCalledWith('', '', false);
});

test('Escape under Settings leaves the dictation of the hidden conversation alone', async () => {
  const store = reactive({ client: { call: vi.fn(async () => ({ ready: false, engine: 'local', revision: 'revision' })) },
    connection: 'ready', connectionShown: 'ready', owner: true, page: 'chat' });
  mounted = mount(Dictation, { target: document.body, props: { store: store as unknown as Store, ontext: vi.fn(), onbusy: vi.fn(), onpreview: vi.fn() } });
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
  const onfiles = vi.fn(), ontext = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => undefined } as unknown as Store,
    choice, onfiles, ontext, onbusy: vi.fn(), onpreview: vi.fn(),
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
  expect(ontext).not.toHaveBeenCalled();
  expect(document.querySelector('[data-phase=idle]')).not.toBeNull();
});

test('dictation still transcribes when the core has no native format for the model', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'drafts.media') return {};
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'r' };
    return { text: 'Write it here.' };
  });
  const onfiles = vi.fn(), ontext = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => ({ media: ['audio'] }) } as unknown as Store,
    choice, onfiles, ontext, onbusy: vi.fn(), onpreview: vi.fn(),
  } });
  flushSync();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-mode=dictation]:enabled')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-stop]')!.click();
  await vi.waitFor(() => expect(ontext).toHaveBeenCalledWith('Write it here.'));
  expect(onfiles).not.toHaveBeenCalled();
});

test('with Raw audio off, a model that accepts audio gets dictated text and is never asked for its formats', async () => {
  voice.setRawAudio(false);
  const call = vi.fn(async (method: string) => {
    if (method === 'drafts.media') return { audio: ['wav'] };
    if (method === 'speech.status') return { ready: true, engine: 'local', revision: 'r' };
    return { text: 'Typed by voice.' };
  });
  const onfiles = vi.fn(), ontext = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => ({ media: ['audio'] }) } as unknown as Store,
    choice, onfiles, ontext, onbusy: vi.fn(), onpreview: vi.fn(),
  } });
  flushSync();
  expect(document.querySelector('[data-mode=dictation]:enabled')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-stop]')!.click();
  await vi.waitFor(() => expect(ontext).toHaveBeenCalledWith('Typed by voice.'));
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
  const onfiles = vi.fn(), ontext = vi.fn();
  mounted = mount(Dictation, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', connectionShown: 'ready', modelOf: () => ({ media: ['audio'] }) } as unknown as Store,
    choice, onfiles, ontext, onbusy: vi.fn(), onpreview: vi.fn(),
  } });
  flushSync();
  expect(document.querySelector('[data-mode=dictation]:enabled')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-start]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-phase=recording]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=dictation-stop]')!.click();
  await vi.waitFor(() => expect(ontext).toHaveBeenCalledWith('Typed by voice.'));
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
