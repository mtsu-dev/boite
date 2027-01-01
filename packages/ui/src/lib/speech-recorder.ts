import { SPEECH_MAX_SECONDS } from '@boite/contracts';
import { microphoneConstraints, microphoneContext } from './microphone';
import { strings } from './strings';
import workletUrl from './speech-worklet.js?url';

export function pcmWav(samples: Float32Array): Uint8Array {
  const bytes = new Uint8Array(44 + samples.length * 2);
  const view = new DataView(bytes.buffer);
  const word = (offset: number, text: string) => { for (let i = 0; i < text.length; i++) bytes[offset + i] = text.charCodeAt(i); };
  word(0, 'RIFF'); view.setUint32(4, bytes.length - 8, true); word(8, 'WAVEfmt ');
  view.setUint32(16, 16, true); view.setUint16(20, 1, true); view.setUint16(22, 1, true);
  view.setUint32(24, 16000, true); view.setUint32(28, 32000, true); view.setUint16(32, 2, true); view.setUint16(34, 16, true);
  word(36, 'data'); view.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) { const sample = Math.max(-1, Math.min(1, samples[i]!)); view.setInt16(44 + i * 2, Math.round(sample * (sample < 0 ? 32768 : 32767)), true); }
  return bytes;
}
/** The same recording without its first samples. */
export function wavAfter(wav: Uint8Array, samples: number): Uint8Array {
  const rest = new Uint8Array(Math.max(44, wav.length - samples * 2));
  rest.set(wav.subarray(0, 44)); rest.set(wav.subarray(44 + samples * 2), 44);
  const header = new DataView(rest.buffer);
  header.setUint32(4, rest.length - 8, true); header.setUint32(40, rest.length - 44, true);
  return rest;
}
export function audioBase64(bytes: Uint8Array): string {
  let raw = '';
  for (let i = 0; i < bytes.length; i += 8192) raw += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(raw);
}
export function microphoneError(error: unknown): string {
  if (error instanceof DOMException) {
    if (error.name === 'NotAllowedError' || error.name === 'SecurityError') return strings.speech.denied;
    if (error.name === 'NotFoundError') return strings.speech.noMicrophone;
    if (error.name === 'NotReadableError') return strings.speech.microphoneBusy;
    if (error.name === 'OverconstrainedError') return strings.speech.microphoneUnavailable;
  }
  return error instanceof Error ? error.message : strings.speech.failed;
}

let script: Promise<void> | undefined;
/** Has the browser hold the capture script before the first press: pressed while the link is gone, it could not be fetched. */
export function fetchCaptureScript(): void {
  script ??= (async () => {
    try { await (await fetch(workletUrl)).arrayBuffer(); }
    catch { script = undefined; }
  })();
}

/** A piece of a recording to be heard before it ends. Times are seconds of the recording. */
export interface Piece {
  audio: Uint8Array;
  /** How far it goes. */
  to: number;
  /** More was said after it: it ends where the voice was quietest. */
  cut: boolean;
}

export class SpeechRecorder {
  private stream: MediaStream | null = null;
  private context: AudioContext | null = null;
  private node: AudioWorkletNode | null = null;
  private source: MediaStreamAudioSourceNode | null = null;
  /** What the composer draws its spectrum from, beside the recording path and never on it. */
  analyser: AnalyserNode | null = null;
  private chunks: Float32Array[] = [];
  private levels: number[] = [];
  private samples = 0;
  private disposed = false;
  /** Until when somebody spoke, in seconds: zero while nobody did. */
  voice = 0;
  private streamed = 0;
  private flush: (() => void) | null = null;
  private deadline: ReturnType<typeof setTimeout> | null = null;

  async start(level: (value: number, seconds: number) => void, ended: () => void, deviceId = ''): Promise<void> {
    try {
      // Create/resume inside the gesture, including Safari's user activation window.
      this.context = microphoneContext();
      const resumed = this.context.resume();
      void resumed.catch(() => {});
      const stream = await navigator.mediaDevices.getUserMedia(microphoneConstraints(deviceId));
      if (this.disposed) { stream.getTracks().forEach(track => track.stop()); return; }
      this.stream = stream;
      await resumed;
      const context = this.context;
      if (!context) return;
      await context.audioWorklet.addModule(workletUrl);
      if (this.disposed) return;
      this.node = new AudioWorkletNode(context, 'boite-dictation');
      this.node.port.onmessage = event => {
        if (event.data === null) { this.flush?.(); return; }
        const remaining = Math.floor(context.sampleRate * SPEECH_MAX_SECONDS) - this.samples;
        if (remaining <= 0) return;
        const chunk = (event.data as Float32Array).slice(0, remaining);
        this.chunks.push(chunk);
        this.samples += chunk.length;
        let sum = 0;
        for (const sample of chunk) sum += sample * sample;
        const rms = Math.sqrt(sum / chunk.length);
        this.levels.push(rms);
        if (rms > 0.008) this.voice = this.samples / context.sampleRate;
        level(Math.min(1, rms * 8), this.samples / context.sampleRate);
        if (this.samples >= context.sampleRate * SPEECH_MAX_SECONDS) ended();
      };
      stream.getTracks().forEach(track => { track.onended = ended; });
      this.source = context.createMediaStreamSource(stream);
      this.source.connect(this.node);
      // A side branch: an analyser with no output is still pulled, as the settings meter's is.
      // It only draws the spectrum, so a context without one records all the same.
      try {
        const analyser = context.createAnalyser();
        analyser.fftSize = 512; analyser.smoothingTimeConstant = 0.6;
        analyser.minDecibels = -88; analyser.maxDecibels = -28;
        this.source.connect(analyser);
        this.analyser = analyser;
      } catch { this.analyser = null; }
      this.node.connect(context.destination);
      this.deadline = setTimeout(ended, SPEECH_MAX_SECONDS * 1000);
    } catch (error) { this.dispose(); throw error; }
  }
  async stop(): Promise<Uint8Array> {
    const context = this.context;
    if (!context || this.disposed) throw new Error(strings.speech.failed);
    try {
      if (this.node) await new Promise<void>(resolve => {
        const timer = setTimeout(resolve, 250);
        this.flush = () => { clearTimeout(timer); resolve(); };
        this.node!.port.postMessage('flush');
      });
      this.stream?.getTracks().forEach(track => { track.onended = null; if (track.readyState !== 'ended') track.stop(); });
      this.node?.disconnect();
      if (!this.voice || this.samples < context.sampleRate * 0.2) throw new Error(strings.speech.silence);
      return await this.render(0, this.samples, context.sampleRate);
    } finally { this.dispose(); }
  }
  /** What was said from one time on, `most` seconds of it. Nothing when nobody spoke since `heard`. */
  async piece(from: number, heard: number, most: number): Promise<Piece | null> {
    const context = this.context;
    if (!context || this.disposed || this.voice <= heard) return null;
    const rate = context.sampleRate, start = Math.round(from * rate), last = start + most * rate;
    if (this.samples - start < rate * 0.4) return null;
    const cut = this.samples > last;
    const end = cut ? this.quietest(last - most * rate / 2, last) : this.samples;
    return { audio: await this.render(start, end, rate), to: end / rate, cut };
  }
  /** Between two samples, where two chunks in a row are the quietest: a cut there goes through no word. */
  private quietest(from: number, to: number): number {
    let best = Math.floor(to), least = Infinity, before = Infinity, offset = 0;
    this.chunks.forEach((chunk, index) => {
      const level = this.levels[index]!;
      if (offset >= from && offset + chunk.length <= to) {
        if (before + level < least) { least = before + level; best = offset; }
        before = level;
      }
      offset += chunk.length;
    });
    return best;
  }
  /** Incremental engines receive silence too, to preserve timing and drain their lookahead. */
  async takeChunk(): Promise<Uint8Array | null> {
    const context = this.context;
    if (!context || this.disposed || this.samples - this.streamed < context.sampleRate * 0.1) return null;
    const start = this.streamed;
    const end = Math.min(this.samples, start + Math.floor(context.sampleRate));
    const wav = await this.render(start, end, context.sampleRate);
    this.streamed = end;
    return wav;
  }
  private async render(start: number, end: number, sampleRate: number): Promise<Uint8Array> {
      const count = end - start;
      const length = Math.min(16000 * SPEECH_MAX_SECONDS, Math.floor(end * 16000 / sampleRate) - Math.floor(start * 16000 / sampleRate));
      const offline = new OfflineAudioContext(1, length, 16000);
      const buffer = offline.createBuffer(1, count, sampleRate);
      const data = buffer.getChannelData(0);
      let offset = 0;
      for (const chunk of this.chunks) {
        const from = Math.max(0, start - offset), to = Math.min(chunk.length, end - offset);
        if (to > from) data.set(chunk.subarray(from, to), Math.max(0, offset - start));
        offset += chunk.length;
        if (offset >= end) break;
      }
      const source = offline.createBufferSource(); source.buffer = buffer; source.connect(offline.destination); source.start();
      return pcmWav((await offline.startRendering()).getChannelData(0));
  }
  dispose(): void {
    this.disposed = true;
    if (this.deadline) clearTimeout(this.deadline);
    this.deadline = null;
    this.stream?.getTracks().forEach(track => { track.onended = null; if (track.readyState !== 'ended') track.stop(); });
    this.node?.disconnect();
    this.source?.disconnect(); this.source = null;
    this.analyser?.disconnect(); this.analyser = null;
    if (this.node) this.node.port.onmessage = null;
    if (this.context && this.context.state !== 'closed') void this.context.close().catch(() => {});
    this.context = null; this.stream = null; this.node = null; this.chunks = []; this.levels = []; this.flush?.(); this.flush = null;
  }
}
