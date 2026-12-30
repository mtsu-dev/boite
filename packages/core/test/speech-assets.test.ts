import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { SPEECH_CATALOGUE } from '@boite/contracts';
import { NEMOTRON_FILES, sherpaModel } from '../src/speech-artifacts.ts';
import { defaultSpeechModel, usableMemory } from '../src/speech-models.ts';
import { WINDOW_MAX, speechWindows } from '../src/speech-native-worker.ts';
import { DEFAULT_SPEECH, SpeechStore, decodeSpeechAudio } from '../src/speech.ts';
import { transcribeWhistle } from '../src/speech-whistle.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';
let harness: TestCore;
let restore: (() => void) | undefined;
beforeEach(async () => { harness = await startTestCore(); });
afterEach(async () => { restore?.(); restore = undefined; await harness.stop(); });

test('a partial multi-file model stays unavailable until retry completes all components, and removal deletes every file', async () => {
  const speech = harness.core.speech, local = speech.local;
  if (!local.canInstallModel('nemotron-streaming')) return;
  mkdirSync(local.nativeRuntime, { recursive: true });
  writeFileSync(join(local.nativeRuntime, 'ready.json'), '{}');
  const urls: string[] = [];
  let fail = true;
  const download = spyOn(local, 'download' as any).mockImplementation(async (spec: any, target: string) => {
    urls.push(spec.url);
    if (fail && spec.file === 'decoder.int8.onnx') throw new Error('fixture disconnect');
    writeFileSync(target, 'fixture');
  });
  restore = () => download.mockRestore();
  speech.install({ model: 'nemotron-streaming' });
  await waitFor(() => !local.installing);
  expect(speech.status().ready).toBe(false);
  expect(speech.status().models.find(model => model.id === 'nemotron-streaming')?.installed).toBe(false);
  fail = false;
  speech.install({ model: 'nemotron-streaming' });
  await waitFor(() => !local.installing);
  expect(urls.filter(url => url.endsWith('/encoder.int8.onnx'))).toHaveLength(1);
  expect(speech.status().ready).toBe(true);
  expect(speech.status().streaming).toBe(true);
  for (const file of NEMOTRON_FILES) expect(existsSync(join(local.root, 'nemotron', file.file))).toBe(true);
  await speech.uninstall({ model: 'nemotron-streaming' });
  expect(existsSync(join(local.root, 'nemotron'))).toBe(false);
  for (const file of ['bindings.tgz', 'native.tgz.part', 'native.tgz.part.json']) writeFileSync(join(local.root, file), 'fixture');
  await speech.uninstall({});
  for (const file of ['bindings.tgz', 'native.tgz.part', 'native.tgz.part.json']) expect(existsSync(join(local.root, file))).toBe(false);
});

test('Whistle splits long audio, keeps the final samples, joins overlapping words and closes its processes', async () => {
  const local = harness.core.speech.local;
  const spawn = harness.core.procs.spawn.bind(harness.core.procs);
  const injected = spyOn(harness.core.procs, 'spawn').mockImplementation((id, _exe, args, options) => spawn(id, process.execPath, [join(import.meta.dir, 'fixtures/speech-whistle.ts'), ...args], options));
  restore = () => injected.mockRestore();
  const audio = Buffer.alloc(44 + 31 * 32000);
  audio.write('RIFF'); audio.writeUInt32LE(audio.length - 8, 4); audio.write('WAVEfmt ', 8);
  audio.writeUInt32LE(16, 16); audio.writeUInt16LE(1, 20); audio.writeUInt16LE(1, 22);
  audio.writeUInt32LE(16000, 24); audio.writeUInt32LE(32000, 28); audio.writeUInt16LE(2, 32); audio.writeUInt16LE(16, 34);
  audio.write('data', 36); audio.writeUInt32LE(audio.length - 44, 40); audio[audio.length - 1] = 71;
  const canonical = decodeSpeechAudio(audio.toString('base64'));
  expect(await transcribeWhistle(harness.core, local, canonical, 'fr', new AbortController().signal)).toEqual({ text: 'Voici une phrase avec des mots communs et la fin.', language: 'fr' });
  const windows = readFileSync(join(local.root, 'whistle-windows.jsonl'), 'utf8').trim().split('\n').map(line => JSON.parse(line));
  expect(windows.map(window => window.bytes)).toEqual([44 + 25 * 32000, 44 + 7 * 32000]);
  expect(windows[1].final).toBe(71);
  expect(harness.core.procs.liveThreads().some(id => id.startsWith('speech:'))).toBe(false);
  expect(await thrown(transcribeWhistle(harness.core, local, canonical, 'ja', new AbortController().signal))).toThrow('Whistle supports');
});

test('a new configuration takes the most accurate model the machine affords, while an explicit choice stays', () => {
  expect(harness.core.speech.get().model).toBe(defaultSpeechModel());
  expect(defaultSpeechModel(16 * 1024 ** 3, true)).toBe('cohere-transcribe');
  expect(defaultSpeechModel(8 * 1024 ** 3, true)).toBe('parakeet-v3');
  expect(defaultSpeechModel(64 * 1024 ** 3, false)).toBe('whistle');
  expect([usableMemory(32 * 1024 ** 3, 4 * 1024 ** 3), usableMemory(16 * 1024 ** 3, 0), usableMemory(8 * 1024 ** 3, 2 ** 53)]).toEqual([4 * 1024 ** 3, 16 * 1024 ** 3, 8 * 1024 ** 3]);
  expect(defaultSpeechModel(usableMemory(32 * 1024 ** 3, 4 * 1024 ** 3), true)).toBe('parakeet-v3');
  expect(harness.core.speech.status().models.filter(model => !model.legacy).map(model => model.id)).toEqual([
    'cohere-transcribe', 'parakeet-v3', 'nemotron-streaming', 'whistle',
  ]);
  harness.core.speech.configure({ ...DEFAULT_SPEECH, model: 'large-v3-turbo-q5_0' });
  expect(harness.core.speech.get().model).toBe('large-v3-turbo-q5_0');
  expect(harness.core.speech.status().models.find(model => model.id === 'large-v3-turbo-q5_0')?.legacy).toBe(true);
});

test('a model that only the Rust core runs leaves the rest of its configuration in use', () => {
  writeFileSync(join(harness.dataDir, 'speech.json'), JSON.stringify({ ...DEFAULT_SPEECH, language: 'fr', model: 'cohere-nano', groqKey: 'kept' }));
  const speech = new SpeechStore(harness.core);
  expect(speech.get()).toEqual({ ...DEFAULT_SPEECH, language: 'fr' });
  expect(speech.status()).toMatchObject({ error: null, groqKeySet: true });
  expect(() => speech.configure({ ...DEFAULT_SPEECH, model: 'cohere-nano' })).toThrow('speech.model must be one of cohere-transcribe');
});

test('a long Cohere recording splits at its pauses into windows the model writes whole', () => {
  const pcm = new Float32Array(70 * 16000).fill(0.3);
  for (const pause of [22, 47]) pcm.fill(0, pause * 16000, pause * 16000 + 1600);
  const windows = speechWindows(pcm);
  expect(windows.map(window => window.length / 16000)).toEqual([22.05, 24.95, 23]);
  expect(windows.every(window => window.length <= WINDOW_MAX)).toBe(true);
  expect(windows.reduce((sum, window) => sum + window.length, 0)).toBe(pcm.length);
  expect(speechWindows(new Float32Array(WINDOW_MAX))).toHaveLength(1);
});

test('each sherpa-onnx catalogue entry weighs its components and names its first one', () => {
  for (const entry of SPEECH_CATALOGUE.filter(model => sherpaModel(model.id))) {
    const { dir, files } = sherpaModel(entry.id)!;
    expect(entry.bytes).toBe(files.reduce((sum, file) => sum + file.bytes!, 0));
    expect([entry.file, entry.sha256]).toEqual([`${dir}/${files[0]!.file}`, files[0]!.sha256!]);
    expect(new Set(files.map(file => file.url.split('/resolve/')[0])).size).toBe(1);
  }
});

test('installing another native engine keeps the already installed engine ready for dictation', async () => {
  const speech = harness.core.speech, local = speech.local;
  if (!local.canInstallModel('nemotron-streaming')) return;
  mkdirSync(join(local.root, 'runtime-whistle'), { recursive: true });
  writeFileSync(local.needle, 'fixture');
  writeFileSync(local.models.file('whistle'), 'fixture');
  speech.configure({ ...DEFAULT_SPEECH, model: 'whistle' });
  expect(speech.status().ready).toBe(true);
  const download = spyOn(local, 'download' as any).mockImplementation((_spec: unknown, _target: string, signal: AbortSignal) =>
    new Promise<void>((_resolve, reject) => signal.addEventListener('abort', () => reject(new Error('cancelled')), { once: true })));
  restore = () => download.mockRestore();
  try {
    const downloading = speech.install({ model: 'nemotron-streaming' });
    expect(downloading.installing).toBe(true);
    expect(downloading.ready).toBe(true);
    expect(speech.get().model).toBe('whistle');
  } finally { await local.cancel(); }
});
