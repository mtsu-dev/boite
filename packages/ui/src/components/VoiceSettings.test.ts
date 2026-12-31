import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode, SPEECH_CATALOGUE, type SpeechConfig, type SpeechStatus } from '@boite/contracts';
import { RpcFailure } from '../lib/client';
import type { Store } from '../lib/store.svelte';
import VoiceSettings from './VoiceSettings.svelte';
import { phoneWidth } from '../test/phone-width';
import { confirm } from '../lib/confirm.svelte';
import { strings } from '../lib/strings';

const shell = vi.hoisted(() => ({ linux: false }));
vi.mock('../lib/shell-platform', async (original) => ({ ...await original<typeof import('../lib/shell-platform')>(), linuxShell: () => shell.linux }));

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; shell.linux = false; });

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const models = (installed: string[] = []) => SPEECH_CATALOGUE.map(entry => ({ id: entry.id, kind: 'catalogue' as const, name: entry.name, bytes: entry.bytes, tier: entry.tier, legacy: entry.legacy, backend: entry.backend, streaming: entry.streaming, installed: installed.includes(entry.id) }));
const status = (patch: Partial<SpeechStatus> = {}): SpeechStatus => ({
  revision: 'r1', engine: 'local', ready: false, localReady: false, groqKeySet: false, openrouterKeySet: false,
  installing: false, downloadedBytes: 0, totalBytes: 198279932, error: null, canInstallRuntime: true,
  models: models(), downloading: null, runtimeOutdated: false, ...patch,
});
const config: SpeechConfig = { engine: 'local', language: '', apiProvider: 'groq', fallback: false, executable: '', modelPath: '', model: 'small-q5_1' };
const show = (call: (method: string, params?: unknown) => Promise<unknown>, extra: { readOnly?: boolean; owner?: boolean; showSettings?: (tab: string) => void } = {}) => {
  mounted = mount(VoiceSettings, { target: document.body, props: {
    store: { client: { call }, connection: 'ready', owner: extra.owner ?? true, core: { hostname: 'build-box' }, showSettings: extra.showSettings } as unknown as Store,
    readOnly: extra.readOnly,
  } });
};
const text = (id: string) => document.querySelector(`[data-testid="${id}"]`)?.textContent ?? '';
const click = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid="${id}"]`)!.click();

test('a core without the voice engine names the machine to update, not the raw RPC error', async () => {
  show(async () => { throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method speech.status' }); });
  await settle();
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('unsupported');
  expect(text('voice-status')).toContain('newer Boite on build-box');
  expect(document.body.textContent).not.toContain('unknown method');
});

test('an engine that is not there yet is one click away, and choices apply without a save button', async () => {
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return status();
    if (method === 'speech.config') return config;
    if (method === 'speech.install') return status({ installing: true, downloading: 'small-q5_1', downloadedBytes: 50_000_000 });
    if (method === 'speech.configure') return status({ engine: (params as SpeechConfig).engine });
    throw new Error(method);
  });
  show(call);
  await settle();
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('local');
  expect(text('voice-status')).toContain('Whisper Small, 190 MB');
  expect(text('voice-install')).toContain('Set up dictation');

  click('voice-install');
  await settle();
  expect(call).toHaveBeenCalledWith('speech.install', {});
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('downloading');
  expect(text('voice-status')).toContain('Downloading Whisper Small');
  expect(text('voice-status')).toContain('50 / 198 MB');

  click('voice-api');
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ engine: 'api' }));
  expect(document.querySelector('[data-testid="voice-api"]')?.getAttribute('aria-checked')).toBe('true');
  expect(document.querySelector('.saved')).not.toBeNull();
  // Keys wait for their button, which shows only once one is typed.
  expect(document.querySelector('[data-testid="voice-save"]')).toBeNull();
  const key = document.querySelector<HTMLInputElement>('[data-testid="voice-groq-key"]')!;
  key.value = 'gsk-fixture'; key.dispatchEvent(new Event('input'));
  await settle();
  click('voice-save');
  await settle();
  expect(call).toHaveBeenLastCalledWith('speech.configure', expect.objectContaining({ engine: 'api', groqKey: 'gsk-fixture' }));
  expect(call.mock.calls.at(-1)![1]).not.toHaveProperty('openrouterKey');
});

test('on a phone the engine is a label and its value, the row opening a sheet whose pick applies at once', async () => {
  const restore = phoneWidth();
  try {
    const call = vi.fn(async (method: string, params?: unknown) => {
      if (method === 'speech.status') return status();
      if (method === 'speech.config') return config;
      if (method === 'speech.configure') return status({ engine: (params as SpeechConfig).engine });
      throw new Error(method);
    });
    show(call);
    await settle();
    // No segmented pair: the value sits at the row's end.
    expect(document.querySelector('[data-testid="voice-local"]')).toBeNull();
    expect(text('voice-engine-current')).toContain('Local');
    click('voice-engine-current');
    await settle();
    click('voice-api');
    await settle();
    expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ engine: 'api' }));
  } finally { restore(); }
});

test('a model already here is used at once, one that is not downloads, and a link goes to the core as typed', async () => {
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['small-q5_1', 'base-q5_1']) });
    if (method === 'speech.config') return config;
    if (method === 'speech.configure') return status({ ready: true, localReady: true, models: models(['small-q5_1', 'base-q5_1']) });
    if (method === 'speech.install') {
      if ((params as { url?: string }).url?.startsWith('http:')) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'speech.url must be an https:// link to a ggml Whisper model' });
      return status({ ready: true, localReady: true, installing: true, downloading: 'cohere-nano', totalBytes: 517940087 });
    }
    throw new Error(method);
  });
  show(call);
  await settle();
  expect(text('voice-status')).toContain('Ready, Whisper Small on this machine');
  expect(document.querySelector('[data-testid="voice-model-small-q5_1"] [role=radio]')?.getAttribute('aria-checked')).toBe('true');
  expect(text('voice-model-base-q5_1')).toContain('60 MB · Small download');
  expect(document.querySelector('[data-testid="voice-model-small-q5_1"]')?.closest('details')?.open).toBe(true);
  expect(document.querySelector('[data-testid="voice-model-base-q5_1"]')?.closest('details')).not.toBeNull();
  expect(document.querySelectorAll('[aria-label="Model"] > .model')).toHaveLength(4);

  document.querySelector<HTMLButtonElement>('[data-testid="voice-model-base-q5_1"] [role=radio]')!.click();
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ model: 'base-q5_1', modelPath: '' }));
  expect(document.querySelector('[data-testid="voice-model-base-q5_1"] [role=radio]')?.getAttribute('aria-checked')).toBe('true');

  click('voice-model-download-cohere-nano');
  await settle();
  expect(call).toHaveBeenCalledWith('speech.install', { model: 'cohere-nano' });
  expect(text('voice-status')).toContain('Downloading Cohere Nano');

  const input = document.querySelector<HTMLInputElement>('[data-testid="voice-model-url"]')!;
  input.value = ' http://models.example/ggml-tiny.bin '; input.dispatchEvent(new Event('input'));
  await settle();
  input.closest('form')!.requestSubmit();
  await settle();
  // The page refuses a link that is not https with the core's own rule, in its own words, under the field.
  expect(call).not.toHaveBeenCalledWith('speech.install', { url: 'http://models.example/ggml-tiny.bin' });
  expect(text('voice-model-url-error')).toBe(strings.speech.linkInvalid);
  expect(input.getAttribute('aria-invalid')).toBe('true');
  expect(document.querySelector('.page > .error')).toBeNull();
  // A refused link stays in the field to be corrected, and typing clears the error.
  expect(input.value).toBe('http://models.example/ggml-tiny.bin');
  input.value = 'https://models.example/ggml-tiny.bin'; input.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid="voice-model-url-error"]')).toBeNull();
  input.closest('form')!.requestSubmit();
  await settle();
  expect(call).toHaveBeenCalledWith('speech.install', { url: 'https://models.example/ggml-tiny.bin' });
});

test('a link the core refuses says why under the link field, not above the page', async () => {
  show(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['small-q5_1']) });
    if (method === 'speech.config') return config;
    if (method === 'speech.install') throw new Error('disk full');
    throw new Error(method);
  });
  await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid="voice-model-url"]')!;
  input.value = 'https://models.example/ggml-tiny.bin'; input.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  input.closest('form')!.requestSubmit();
  await settle();
  expect(text('voice-model-url-error')).toBe('disk full');
  expect(document.querySelector('.page > .error')).toBeNull();
});

test('a link that failed while another model is ready keeps the ready line and says why below it', async () => {
  const reason = 'speech.url: ggml-medium.bin is a web page, not the file itself';
  show(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['small-q5_1']), error: reason });
    if (method === 'speech.config') return config;
    throw new Error(method);
  });
  await settle();
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('ready');
  expect(text('voice-download-error')).toBe(reason);
});

test('a status poll that succeeds keeps the error of a failed action, and a hidden window polls nothing', async () => {
  vi.useFakeTimers();
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  try {
    const call = vi.fn(async (method: string) => {
      if (method === 'speech.status') return status();
      if (method === 'speech.config') return config;
      if (method === 'speech.install') throw new Error('disk full');
      throw new Error(method);
    });
    show(call);
    await settle();
    click('voice-install');
    await settle();
    expect(document.querySelector('.error')?.textContent).toBe('disk full');

    const polls = () => call.mock.calls.filter(([method]) => method === 'speech.status').length;
    const before = polls();
    await vi.advanceTimersByTimeAsync(5000);
    await settle();
    expect(polls()).toBe(before + 1);
    expect(document.querySelector('.error')?.textContent).toBe('disk full');

    hidden.mockReturnValue(true);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(polls()).toBe(before + 1);
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event('visibilitychange'));
    await settle();
    expect(polls()).toBe(before + 2);
  } finally {
    hidden.mockRestore();
    vi.useRealTimers();
  }
});

test('the main choices run from the most accurate to the smallest, and Whisper Turbo moves under Advanced', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['nemotron-streaming']) });
    if (method === 'speech.config') return { ...config, model: 'nemotron-streaming' };
    if (method === 'speech.install') return status({ installing: true, downloading: 'cohere-nano' });
    throw new Error(method);
  });
  show(call);
  await settle();
  const choices = [...document.querySelectorAll('[aria-label="Model"] > .model')].map(row => row.textContent);
  expect(choices).toEqual([
    expect.stringContaining('Cohere Nano'), expect.stringContaining('Parakeet v3'), expect.stringContaining('Nemotron 3.5 Streaming'), expect.stringContaining('TinyASR'),
  ]);
  expect(choices[0]).toContain('518 MB · Most accurate · 14 languages');
  expect(choices[1]).toContain('671 MB · Fast and accurate · 25 European languages');
  expect(choices[2]).toContain('682 MB · Live text');
  expect(choices[2]).not.toContain('Live transcription');
  expect(choices[3]).toContain('70 MB · Small download · English, Spanish, Italian, Portuguese, French and German, detected');
  for (const legacy of ['cohere-transcribe', 'whistle', 'base-q5_1', 'small-q5_1', 'large-v3-turbo-q5_0']) expect(document.querySelector(`[data-testid="voice-model-${legacy}"]`)).toBeNull();
  click('voice-model-download-cohere-nano');
  await settle();
  expect(call).toHaveBeenCalledWith('speech.install', { model: 'cohere-nano' });
});

test('a path typed while the previous path save is on its way stays in its field and is saved after it, in order', async () => {
  const sent: SpeechConfig[] = [];
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  show(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return status({ localReady: true, ready: true });
    if (method === 'speech.config') return config;
    if (method === 'speech.configure') {
      sent.push(params as SpeechConfig);
      if (sent.length === 1) await held;
      return status({ localReady: true, ready: true });
    }
    throw new Error(`unexpected ${method}`);
  });
  await settle();
  const field = (id: string) => document.querySelector<HTMLInputElement>(`[data-testid="${id}"]`)!;
  const type = (id: string, value: string) => {
    field(id).value = value;
    field(id).dispatchEvent(new Event('input', { bubbles: true }));
    field(id).dispatchEvent(new Event('change', { bubbles: true }));
  };
  type('voice-executable', '/opt/whisper-cli');
  await settle();
  type('voice-model-path', '/models/small.bin');
  await settle();
  // The second save waits for the first: two answers can never come back in the other order.
  expect(sent).toHaveLength(1);
  release();
  await settle();
  expect(sent.map(c => [c.executable, c.modelPath])).toEqual([['/opt/whisper-cli', ''], ['/opt/whisper-cli', '/models/small.bin']]);
  expect(field('voice-model-path').value).toBe('/models/small.bin');
  expect(field('voice-executable').value).toBe('/opt/whisper-cli');
});

test('a model picked while a path is typed afterwards: the answer to the pick never erases the path, which is saved next', async () => {
  const sent: SpeechConfig[] = [];
  let persisted = { ...config };
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  const ready = () => status({ ready: true, localReady: true, models: models(['small-q5_1', 'base-q5_1']) });
  show(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return ready();
    if (method === 'speech.config') return { ...persisted };
    if (method === 'speech.configure') {
      sent.push({ ...params as SpeechConfig });
      if (sent.length === 1) await held;
      persisted = { ...params as SpeechConfig };
      return ready();
    }
    throw new Error(`unexpected ${method}`);
  });
  await settle();
  // Picking an installed model clears the hand-set path; the custom path is typed while that pick saves.
  document.querySelector<HTMLButtonElement>('[data-testid=voice-model-base-q5_1] [role=radio]')!.click();
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=voice-model-path]')!;
  field.value = '/models/custom.bin';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(sent).toHaveLength(1);
  release();
  await settle();
  expect(sent.map(c => c.modelPath)).toEqual(['', '/models/custom.bin']);
  expect(persisted.modelPath).toBe('/models/custom.bin');
  expect(field.value).toBe('/models/custom.bin');
});

test('a path typed away and back to its old value while a model pick saves is still an edit the pick\'s answer keeps', async () => {
  const original = '/models/original.bin';
  let persisted = { ...config, modelPath: original };
  const sent: SpeechConfig[] = [];
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  const ready = () => status({ ready: true, localReady: true, models: models(['small-q5_1', 'base-q5_1']) });
  show(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return ready();
    if (method === 'speech.config') return { ...persisted };
    if (method === 'speech.configure') {
      sent.push({ ...params as SpeechConfig });
      if (sent.length === 1) await held;
      persisted = { ...params as SpeechConfig };
      return ready();
    }
    throw new Error(`unexpected ${method}`);
  });
  await settle();
  document.querySelector<HTMLDetailsElement>('[data-testid=voice-models] details')!.open = true;
  document.querySelector<HTMLButtonElement>('[data-testid=voice-model-base-q5_1] [role=radio]')!.click();
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=voice-model-path]')!;
  expect(field.value).toBe(original);
  // Two edits while the pick saves: to another path, then back to the one it held.
  for (const value of ['/models/intermediate.bin', original]) {
    field.value = value;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    field.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
  }
  expect(sent).toHaveLength(1);
  release();
  await settle();
  expect(persisted.modelPath).toBe(original);
  expect(field.value).toBe(original);
  expect(sent.slice(1).map(c => c.modelPath)).toEqual([original, original]);
});

test('a saved key reads as checked at the first dictation, and one the provider refused as refused, not ready', async () => {
  let current = status({ engine: 'api', ready: true, groqKeySet: true, groqKeyState: 'unchecked', openrouterKeyState: 'unchecked' });
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return current;
    if (method === 'speech.config') return { ...config, engine: 'api' };
    throw new Error(method);
  });
  const again = async () => { if (mounted) await unmount(mounted); mounted = undefined; show(call); await settle(); };
  await again();
  expect(text('voice-status')).toContain('Key saved for Groq: it is checked at the first dictation');
  expect(text('voice-status')).not.toContain('Ready');
  current = status({ engine: 'api', ready: false, groqKeySet: true, groqKeyState: 'rejected', openrouterKeyState: 'unchecked' });
  await again();
  expect(text('voice-status')).toContain('Groq refused this key. Paste a working key, then save it.');
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('rejected');
  expect(text('voice-groq-refused')).toBe('Refused by the provider');
  current = status({ engine: 'api', ready: true, groqKeySet: true, groqKeyState: 'working', openrouterKeyState: 'unchecked' });
  await again();
  expect(text('voice-status')).toContain('Ready, Groq transcribes');
  // An older core does not say: its saved key reads as before.
  current = status({ engine: 'api', ready: true, groqKeySet: true });
  await again();
  expect(text('voice-status')).toContain('Ready, Groq transcribes');
});

test('fall back to the other provider turns on only with both keys saved, and always turns off', async () => {
  let current = status({ engine: 'api', groqKeySet: true });
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return current;
    if (method === 'speech.config') return { ...config, engine: 'api' };
    throw new Error(method);
  });
  show(call);
  await settle();
  const fallback = () => document.querySelector<HTMLInputElement>('[data-testid="voice-fallback"]')!;
  expect(fallback().disabled).toBe(true);
  expect(document.querySelector('[data-testid="voice-settings"]')?.textContent).toContain('Save both keys to turn this on.');
  await unmount(mounted!); mounted = undefined;
  current = status({ engine: 'api', groqKeySet: true, openrouterKeySet: true });
  show(call);
  await settle();
  expect(fallback().disabled).toBe(false);
  expect(document.querySelector('[data-testid="voice-settings"]')?.textContent).not.toContain('Save both keys');
});

test('removing a downloaded model asks first, and Cancel keeps it', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['parakeet-v3']) });
    if (method === 'speech.config') return { ...config, model: 'parakeet-v3' };
    if (method === 'speech.uninstall') return status();
    throw new Error(method);
  });
  show(call);
  await settle();
  click('voice-model-remove-parakeet-v3');
  await settle();
  expect(confirm.current?.title).toBe('Remove Parakeet v3?');
  expect(confirm.current?.body).toContain('This frees 671 MB.');
  confirm.answer(false);
  await settle();
  expect(call).not.toHaveBeenCalledWith('speech.uninstall', expect.anything());
  click('voice-model-remove-parakeet-v3');
  await settle();
  confirm.answer(true);
  await settle();
  expect(call).toHaveBeenCalledWith('speech.uninstall', { model: 'parakeet-v3' });
});

test('removing a key asks first and says what stops, Cancel keeps it and a refusal is said', async () => {
  const saved = status({ engine: 'api', ready: true, groqKeySet: true, openrouterKeySet: true });
  let fallback = true;
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return saved;
    if (method === 'speech.config') return { ...config, engine: 'api', fallback };
    if (method === 'speech.configure') throw new Error('the keys file cannot be written');
    throw new Error(method);
  });
  show(call);
  await settle();
  click('voice-groq-remove');
  await settle();
  expect(call).not.toHaveBeenCalledWith('speech.configure', expect.anything());
  expect(confirm.current?.title).toBe('Remove the Groq key?');
  expect(confirm.current?.body).toBe('Dictation through Groq stops until you save a key again. Falling back to the other provider turns off too.');
  confirm.answer(false);
  await settle();
  expect(call).not.toHaveBeenCalledWith('speech.configure', expect.anything());

  click('voice-groq-remove');
  await settle();
  confirm.answer(true);
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ groqKey: '', fallback: false }));
  expect(text('voice-key-error')).toContain('the keys file cannot be written');
  expect(document.querySelector('[data-testid="voice-groq-remove"]')).not.toBeNull();

  // Without the fallback, only the provider itself stops.
  await unmount(mounted!);
  mounted = undefined;
  fallback = false;
  show(call);
  await settle();
  click('voice-openrouter-remove');
  await settle();
  expect(confirm.current?.body).toBe('Dictation through OpenRouter stops until you save a key again.');
  confirm.answer(false);
});

test('a saved or removed key says Saved by the key fields', async () => {
  let current = status({ engine: 'api', ready: false });
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return current;
    if (method === 'speech.config') return { ...config, engine: 'api' };
    if (method === 'speech.configure') {
      current = status({ engine: 'api', ready: true, groqKeySet: (params as { groqKey?: string }).groqKey !== '' });
      return current;
    }
    throw new Error(method);
  });
  show(call);
  await settle();
  const key = document.querySelector<HTMLInputElement>('[data-testid="voice-groq-key"]')!;
  key.value = 'gsk_test'; key.dispatchEvent(new Event('input'));
  await settle();
  key.closest('form')!.requestSubmit();
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ groqKey: 'gsk_test' }));
  expect(text('voice-keys-saved')).toBe(strings.speech.saved);
  click('voice-groq-remove');
  await settle();
  confirm.answer(true);
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ groqKey: '' }));
  expect(text('voice-keys-saved')).toBe(strings.speech.saved);
});

test('a failed link download on the API engine stays a download error, never unreadable settings', async () => {
  show(async (method: string) => {
    if (method === 'speech.status') return status({ engine: 'api', error: 'speech download: HTTP 404' });
    if (method === 'speech.config') return { ...config, engine: 'api' };
    throw new Error(method);
  });
  await settle();
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('api');
  expect(document.querySelector('[data-testid="voice-repair"]')).toBeNull();
  expect(text('voice-download-error')).toBe('speech download: HTTP 404');
});

test('removing a key turns the fallback off in the same write, and the line names the provider that transcribes', async () => {
  const writes: unknown[] = [];
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return status({ engine: 'api', ready: true, groqKeySet: false, openrouterKeySet: true, groqKeyState: 'unchecked', openrouterKeyState: 'working' });
    if (method === 'speech.config') return { ...config, engine: 'api', fallback: true };
    if (method === 'speech.configure') { writes.push(params); return status({ engine: 'api', openrouterKeySet: true }); }
    throw new Error(method);
  });
  show(call);
  await settle();
  // Groq is chosen but has no key: OpenRouter transcribes through the fallback.
  expect(text('voice-status')).toContain('Ready, OpenRouter transcribes');
  click('voice-openrouter-remove');
  await settle();
  confirm.answer(true);
  await settle();
  expect(writes).toEqual([expect.objectContaining({ openrouterKey: '', fallback: false })]);
});

test('a model picked to download shows as the pick, with Downloading beside it, until it lands', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['base-q5_1']) });
    if (method === 'speech.config') return { ...config, model: 'base-q5_1' };
    if (method === 'speech.install') return status({ ready: true, localReady: true, installing: true, downloading: 'parakeet-v3', models: models(['base-q5_1']) });
    throw new Error(method);
  });
  show(call);
  await settle();
  const radio = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid="voice-model-${id}"] [role=radio]`)!;
  radio('parakeet-v3').click();
  await settle();
  expect(radio('parakeet-v3').getAttribute('aria-checked')).toBe('true');
  expect(radio('base-q5_1').getAttribute('aria-checked')).toBe('false');
  expect(text('voice-model-parakeet-v3')).toContain(strings.speech.downloading);
  // It stays the one stop in the group for Tab, and a second press asks nothing more.
  expect(radio('parakeet-v3').tabIndex).toBe(0);
  radio('parakeet-v3').click();
  await settle();
  expect(call.mock.calls.filter(([method]) => method === 'speech.install')).toHaveLength(1);
});

test('arrow keys move through the engine and provider choices; on the model list they move focus without downloading', async () => {
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['small-q5_1']) });
    if (method === 'speech.config') return config;
    if (method === 'speech.configure') return status({ engine: (params as SpeechConfig).engine });
    throw new Error(method);
  });
  show(call);
  await settle();
  const local = document.querySelector<HTMLButtonElement>('[data-testid="voice-local"]')!;
  expect(local.tabIndex).toBe(0);
  expect(document.querySelector<HTMLButtonElement>('[data-testid="voice-api"]')!.tabIndex).toBe(-1);
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[aria-label="Model"] [role=radio]')];
  expect(rows.filter((radio) => radio.tabIndex === 0)).toHaveLength(1);
  // Whisper Small, in use, sits under Advanced: the main list still has its one Tab stop, on its first row.
  expect(rows[0]!.tabIndex).toBe(0);
  const checked = rows[0]!;
  checked.focus();
  checked.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
  await settle();
  expect(document.activeElement).not.toBe(checked);
  expect(call).not.toHaveBeenCalledWith('speech.install', expect.anything());

  local.focus();
  local.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ engine: 'api' }));
  expect(document.activeElement).toBe(document.querySelector('[data-testid="voice-api"]'));
  const groq = document.querySelector<HTMLButtonElement>('[data-testid="voice-provider-groq"]')!;
  groq.focus();
  groq.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  await settle();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ apiProvider: 'openrouter' }));
});

test('a language code no language has is refused under the field in the page\'s words, and a real one applies', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return status();
    if (method === 'speech.config') return config;
    if (method === 'speech.configure') return status();
    throw new Error(method);
  });
  show(call);
  await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid="voice-language"]')!;
  input.value = 'zz'; input.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(text('voice-language-error')).toBe(strings.speech.languageInvalid);
  expect(input.getAttribute('aria-invalid')).toBe('true');
  expect(call).not.toHaveBeenCalledWith('speech.configure', expect.anything());
  input.value = 'fr'; input.dispatchEvent(new Event('input', { bubbles: true })); input.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid="voice-language-error"]')).toBeNull();
  expect(call).toHaveBeenCalledWith('speech.configure', expect.objectContaining({ language: 'fr' }));
});

test('a key that is too long or has a space is refused under the key fields with its own reason, and a core refusal lands there too', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'speech.status') return status({ engine: 'api' });
    if (method === 'speech.config') return { ...config, engine: 'api' };
    if (method === 'speech.configure') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'refused by the core' });
    throw new Error(method);
  });
  show(call);
  await settle();
  const key = document.querySelector<HTMLInputElement>('[data-testid="voice-groq-key"]')!;
  const send = async (value: string) => { key.value = value; key.dispatchEvent(new Event('input')); await settle(); key.closest('form')!.requestSubmit(); await settle(); };
  await send('a'.repeat(600));
  expect(text('voice-key-error')).toBe(strings.speech.keyTooLong);
  await send('gsk with space');
  expect(text('voice-key-error')).toBe(strings.speech.keySpaces);
  expect(call).not.toHaveBeenCalledWith('speech.configure', expect.anything());
  await send('gsk-fixture');
  expect(text('voice-key-error')).toBe('refused by the core');
  expect(document.querySelector('.page > .error')).toBeNull();
});

test('settings that could not be read say so with Retry, which reads them again', async () => {
  let fail = true;
  const call = vi.fn(async (method: string) => {
    if (fail) throw new Error('core is restarting');
    if (method === 'speech.status') return status();
    if (method === 'speech.config') return config;
    throw new Error(method);
  });
  show(call);
  await settle();
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('unread');
  expect(text('voice-status')).toContain('core is restarting');
  fail = false;
  click('voice-reload');
  await settle();
  expect(document.querySelector('[data-testid="voice-status"]')?.getAttribute('data-state')).toBe('local');
});

test('the owner on a read-only device reads where to set dictation up, without opening a tip', async () => {
  show(async (method: string) => {
    if (method === 'speech.status') return status();
    if (method === 'speech.config') return config;
    throw new Error(method);
  }, { readOnly: true });
  await settle();
  expect(text('voice-owner-hint')).toBe(strings.speech.setUpOnComputer);
});

test('the download size says when the engine comes with the model', async () => {
  show(async (method: string) => {
    if (method === 'speech.status') return status({ installing: true, downloading: 'base-q5_1', downloadedBytes: 10_000_000, totalBytes: 120_000_000 });
    if (method === 'speech.config') return config;
    throw new Error(method);
  });
  await settle();
  expect(text('voice-status')).toContain(strings.speech.engineIncluded);
});

test('in the Linux app, a ready model reads as ready for the browser and phone, and Add a phone opens the pairing page', async () => {
  shell.linux = true;
  const showSettings = vi.fn();
  show(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['small-q5_1']) });
    if (method === 'speech.config') return config;
    throw new Error(method);
  }, { showSettings });
  await settle();
  expect(text('voice-status')).toContain('Ready for the browser and phone, Whisper Small');
  click('voice-pair-phone');
  expect(showSettings).toHaveBeenCalledWith('machines');
});

test('Local clicked while the switch to API is still saving wins: its choice shows at once and the API form goes', async () => {
  const answers: (() => void)[] = [];
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === 'speech.status') return status();
    if (method === 'speech.config') return config;
    if (method === 'speech.configure') {
      await new Promise<void>((resolve) => answers.push(resolve));
      return status({ engine: (params as SpeechConfig).engine });
    }
    throw new Error(method);
  });
  show(call);
  await settle();

  click('voice-api');
  await settle();
  expect(document.querySelector('[data-testid="voice-api"]')?.getAttribute('aria-checked')).toBe('true');
  // The slow host still answers the first click when the second comes.
  click('voice-local');
  await settle();
  expect(document.querySelector('[data-testid="voice-local"]')?.getAttribute('aria-checked')).toBe('true');
  expect(document.querySelector('[data-testid="voice-provider-groq"]')).toBeNull();
  while (answers.length) { answers.shift()!(); await settle(); }
  expect(call.mock.calls.filter(([method]) => method === 'speech.configure').map(([, params]) => (params as SpeechConfig).engine)).toEqual(['api', 'local']);
  expect(document.querySelector('[data-testid="voice-local"]')?.getAttribute('aria-checked')).toBe('true');
  expect(document.querySelector('[data-testid="voice-provider-groq"]')).toBeNull();
});

test('Advanced stays as the user left it when the status is read again', async () => {
  vi.useFakeTimers();
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  try {
    show(async (method: string) => {
      if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['nemotron-streaming']) });
      if (method === 'speech.config') return { ...config, model: 'nemotron-streaming' };
      throw new Error(method);
    });
    await settle();
    const advanced = document.querySelector<HTMLDetailsElement>('details.disclosure')!;
    expect(advanced.open).toBe(false);
    advanced.open = true;
    await vi.advanceTimersByTimeAsync(5000);
    await settle();
    expect(advanced.open).toBe(true);
  } finally {
    hidden.mockRestore();
    vi.useRealTimers();
  }
});

test('Advanced opens by itself on a model listed there', async () => {
  show(async (method: string) => {
    if (method === 'speech.status') return status({ ready: true, localReady: true, models: models(['small-q5_1']) });
    if (method === 'speech.config') return config;
    throw new Error(method);
  });
  await settle();
  expect(document.querySelector<HTMLDetailsElement>('details.disclosure')!.open).toBe(true);
});
