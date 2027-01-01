import { afterEach, expect, test, vi } from 'vitest';
import { SpeechRecorder, pcmWav, audioBase64, fetchCaptureScript, microphoneError, wavAfter } from './speech-recorder';
import { strings } from './strings';

afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

test('capture cancellation releases a microphone granted after the component was destroyed', async () => {
  Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
  let grant!: (stream: MediaStream) => void;
  const stop = vi.fn();
  const stream = { getTracks: () => [{ stop }] } as unknown as MediaStream;
  const getUserMedia = vi.fn(() => new Promise<MediaStream>(resolve => { grant = resolve; }));
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
  const close = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal('AudioContext', class { state = 'running'; resume = () => Promise.resolve(); close = close; });
  const recorder = new SpeechRecorder();
  const started = recorder.start(vi.fn(), vi.fn(), 'usb-microphone');
  expect(getUserMedia).toHaveBeenCalledWith({ audio: expect.objectContaining({ deviceId: { exact: 'usb-microphone' } }) });
  recorder.dispose(); grant(stream); await started;
  expect(stop).toHaveBeenCalledTimes(1);
  expect(close).toHaveBeenCalledTimes(1);
});

test('the capture script is asked for once, and again only when it did not come', async () => {
  const asked = vi.fn().mockRejectedValueOnce(new TypeError('no link')).mockImplementation(async () => new Response('script'));
  vi.stubGlobal('fetch', asked);
  for (let time = 0; time < 4; time++) { fetchCaptureScript(); await new Promise(resolve => setTimeout(resolve)); }
  expect(asked).toHaveBeenCalledTimes(2);
  expect(String(asked.mock.calls[0]![0])).toContain('speech-worklet');
});

test('microphone denial closes the audio context and reports a useful permission message', async () => {
  Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: () => Promise.reject(new DOMException('denied', 'NotAllowedError')) } });
  const close = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal('AudioContext', class { state = 'running'; resume = () => Promise.resolve(); close = close; });
  await expect(new SpeechRecorder().start(vi.fn(), vi.fn())).rejects.toThrow('denied');
  expect(close).toHaveBeenCalledTimes(1);
  expect(microphoneError(new DOMException('', 'NotAllowedError'))).toBe(strings.speech.denied);
});

test('WAV encoding keeps duration, clamps peaks and preserves signed PCM', () => {
  const bytes = pcmWav(new Float32Array([-2, -1, 0, 1, 2]));
  const view = new DataView(bytes.buffer);
  expect(view.getUint32(24, true)).toBe(16000);
  expect(view.getUint32(40, true)).toBe(10);
  expect([0, 1, 2, 3, 4].map(i => view.getInt16(44 + i * 2, true))).toEqual([-32768, -32768, 0, 32767, 32767]);
  expect(atob(audioBase64(bytes)).length).toBe(bytes.length);
});

test('a piece holds twelve seconds at most, cut where the voice was quietest, while finish keeps the full recording', async () => {
  Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
  const track = { readyState: 'live', stop: vi.fn(), onended: null };
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: async () => ({ getTracks: () => [track] }) } });
  const port: { onmessage: ((event: { data: Float32Array | null }) => void) | null; postMessage: () => void } = {
    onmessage: null, postMessage: () => port.onmessage?.({ data: null }),
  };
  vi.stubGlobal('AudioContext', class {
    state = 'running'; sampleRate = 16000; destination = {};
    resume = async () => {}; close = async () => {};
    audioWorklet = { addModule: async () => {} };
    createMediaStreamSource = () => ({ connect() {}, disconnect() {} });
  });
  vi.stubGlobal('AudioWorkletNode', class { port = port; connect() {} disconnect() {} });
  vi.stubGlobal('OfflineAudioContext', class {
    destination = {}; data = new Float32Array();
    createBuffer(_channels: number, length: number) { this.data = new Float32Array(length); return { getChannelData: () => this.data }; }
    createBufferSource() { return { buffer: null, connect() {}, start() {} }; }
    async startRendering() { return { getChannelData: () => this.data }; }
  });
  const recorder = new SpeechRecorder();
  try {
    await recorder.start(vi.fn(), vi.fn());
    for (let second = 1; second <= 14; second++) port.onmessage!({ data: new Float32Array(16000).fill(second / 100) });
    expect(recorder.voice).toBe(14);
    // Second 1 is the quietest of all, 7 of the half where a cut may go.
    const piece = (await recorder.piece(0, 0, 12))!;
    expect(piece).toMatchObject({ to: 7, cut: true });
    expect(piece.audio.length).toBe(44 + 7 * 16000 * 2);
    const next = (await recorder.piece(piece.to, piece.to, 12))!;
    expect(next).toMatchObject({ to: 14, cut: false });
    expect(new DataView(next.audio.buffer).getInt16(44, true)).toBe(Math.round(0.08 * 32767));
    expect(await recorder.piece(7, 14, 12)).toBeNull();
    // Batch preview and incremental uploads have independent cursors.
    const chunks: Uint8Array[] = [];
    for (;;) { const chunk = await recorder.takeChunk(); if (!chunk) break; chunks.push(chunk); }
    expect(chunks).toHaveLength(14);
    expect(chunks.reduce((sum, chunk) => sum + chunk.length - 44, 0)).toBe(14 * 16000 * 2);
    expect(new DataView(chunks[13]!.buffer).getInt16(44, true)).toBe(Math.round(0.14 * 32767));
    const full = await recorder.stop();
    const rest = wavAfter(full, 13 * 16000);
    expect(rest.length).toBe(44 + 16000 * 2);
    expect(new DataView(rest.buffer).getUint32(40, true)).toBe(16000 * 2);
    expect(new DataView(rest.buffer).getInt16(44, true)).toBe(Math.round(0.14 * 32767));
    expect(full.length).toBe(44 + 14 * 16000 * 2);
    expect(new DataView(full.buffer).getInt16(44, true)).toBe(Math.round(0.01 * 32767));
    expect(track.stop).toHaveBeenCalled();
  } finally { recorder.dispose(); }
});
