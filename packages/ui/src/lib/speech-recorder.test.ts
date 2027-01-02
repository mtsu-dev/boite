import { afterEach, expect, test, vi } from 'vitest';
import { SpeechRecorder, pcmWav, audioBase64, fetchCaptureScript, microphoneError } from './speech-recorder';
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

/** A microphone that hears what the test gives it, one second of one level at a time. */
function listening() {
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
  return { track, second: (level: number) => port.onmessage?.({ data: new Float32Array(16000).fill(level) }) };
}
const seconds = (wav: Uint8Array) => (wav.length - 44) / 32000;
const sample = (wav: Uint8Array) => new DataView(wav.buffer).getInt16(44, true) / 32767;

test('a piece holds twelve seconds at most, cut where the voice was quietest, while the end keeps the whole recording', async () => {
  const { track, second } = listening(), recorder = new SpeechRecorder();
  try {
    await recorder.start(vi.fn(), vi.fn());
    for (let at = 1; at <= 14; at++) second(at / 100);
    expect(recorder.voice).toBe(14);
    // Second 1 is the quietest of all, 7 of the half where a cut may go.
    const piece = (await recorder.piece(0, 0, 12))!;
    expect(piece).toMatchObject({ to: 7, cut: true });
    expect(seconds(piece.audio)).toBe(7);
    const next = (await recorder.piece(piece.to, piece.to, 12))!;
    expect(next).toMatchObject({ to: 14, cut: false });
    expect(sample(next.audio)).toBeCloseTo(0.08, 3);
    expect(await recorder.piece(7, 14, 12)).toBeNull();
    // An engine that writes meanwhile has each second once, whatever was heard before.
    for (let at = 0; at < 14; at++) {
      const chunk = (await recorder.chunk(at))!;
      expect([chunk.to, seconds(chunk.audio)]).toEqual([at + 1, 1]);
      expect(sample(chunk.audio)).toBeCloseTo((at + 1) / 100, 3);
    }
    expect(await recorder.chunk(14)).toBeNull();
    await recorder.finish();
    expect(track.stop).toHaveBeenCalled();
    expect([seconds(await recorder.after(0)), seconds(await recorder.after(13))]).toEqual([14, 1]);
    expect(sample(await recorder.after(13))).toBeCloseTo(0.14, 3);
  } finally { recorder.dispose(); }
});

test('a dictation goes on past two minutes and lets go of what had its last hearing, and a note stops there', async () => {
  const { second } = listening(), ended = vi.fn(), recorder = new SpeechRecorder();
  try {
    await recorder.start(vi.fn(), ended);
    expect(await recorder.part(0, 0.5, [])).toBeNull();
    for (let at = 1; at <= 150; at++) second(at === 90 ? 0.001 : 0.1);
    expect([recorder.end, ended.mock.calls.length]).toEqual([150, 0]);
    // No part is longer than a core takes: it ends at the last cut that fits, or else where nobody spoke.
    const early = (await recorder.part(0, 30, [12, 60, 120]))!;
    expect([early.to, seconds(early.audio)]).toEqual([60, 60]);
    const part = (await recorder.part(0, 100, []))!;
    expect([part.to, seconds(part.audio)]).toEqual([89, 89]);
    expect([recorder.rests(90), recorder.rests(89), recorder.rests(150)]).toEqual([true, false, false]);
    recorder.forget(part.to);
    expect(await recorder.part(part.to, 100, [])).toBeNull();
    const rest = await recorder.after(part.to);
    expect([seconds(rest), sample(rest) < 0.01]).toEqual([61, true]);
    // Nobody speaks for two minutes.
    for (let at = 0; at < 119; at++) second(0);
    expect(ended).not.toHaveBeenCalled();
    second(0);
    expect(ended).toHaveBeenCalled();
  } finally { recorder.dispose(); }
  // Nobody understands them: what they said is kept, and not without end.
  const held = vi.fn(), long = new SpeechRecorder();
  try {
    await long.start(vi.fn(), held);
    for (let at = 0; at < 599; at++) second(0.1);
    expect(held).not.toHaveBeenCalled();
    second(0.1);
    expect(held).toHaveBeenCalled();
  } finally { long.dispose(); }
  const noted = vi.fn(), note = new SpeechRecorder(true);
  try {
    await note.start(vi.fn(), noted);
    for (let at = 0; at < 119; at++) second(0.1);
    expect(noted).not.toHaveBeenCalled();
    for (let at = 0; at < 4; at++) second(0.1);
    expect(noted).toHaveBeenCalled();
    expect(seconds(await note.stop())).toBe(120);
  } finally { note.dispose(); }
});

test('a microphone that gives nothing is closed after two minutes', async () => {
  vi.useFakeTimers();
  const { second } = listening(), ended = vi.fn(), recorder = new SpeechRecorder();
  try {
    await recorder.start(vi.fn(), ended);
    await vi.advanceTimersByTimeAsync(60_000);
    second(0.1);
    await vi.advanceTimersByTimeAsync(119_000);
    expect(ended).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(ended).toHaveBeenCalledOnce();
    await expect(new SpeechRecorder().finish()).rejects.toThrow(strings.speech.failed);
  } finally { recorder.dispose(); vi.useRealTimers(); }
});
