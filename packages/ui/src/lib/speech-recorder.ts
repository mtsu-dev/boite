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

/** A core takes two minutes at once: a longer dictation has its last hearing in parts of this length at most. */
export const SPEECH_PART_SECONDS = 100;

/** A piece of a recording to be heard before it ends. Times are seconds of the recording. */
export interface Piece {
  audio: Uint8Array;
  /** How far it goes. */
  to: number;
  /** More was said after it: it ends where the voice was quietest. */
  cut: boolean;
}

/** As much of a dictation is kept for an engine that gives no words: then the microphone closes, and it can be heard again. */
const HELD_SECONDS = 600;
/** Louder than this is a voice. */
const VOICE = 0.008;

/**
 * What a person said so far, in the order it was said. A note ends after two minutes, which a core takes at once. A
 * dictation goes on for as long as somebody speaks and is understood: it ends after two minutes without a voice, lets go
 * of what had its last hearing (`forget`), and holds ten minutes at most.
 */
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
  private rate = 1;
  /** How many samples came before the chunks that are still here. */
  private gone = 0;
  private disposed = false;
  /** Until when somebody spoke, in seconds: zero while nobody did. */
  voice = 0;
  /** When that was, on the page's clock. */
  private spoke = 0;
  private flush: (() => void) | null = null;
  private deadline: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly note = false) {}

  /** How long it is, in seconds. */
  get end(): number { return this.samples / this.rate; }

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
      const rate = this.rate = context.sampleRate;
      this.node = new AudioWorkletNode(context, 'boite-dictation');
      this.node.port.onmessage = event => {
        if (event.data === null) { this.flush?.(); return; }
        const remaining = this.note ? Math.floor(rate * SPEECH_MAX_SECONDS) - this.samples : Infinity;
        if (remaining <= 0) return;
        const chunk = (event.data as Float32Array).slice(0, remaining);
        this.chunks.push(chunk);
        this.samples += chunk.length;
        let sum = 0;
        for (const sample of chunk) sum += sample * sample;
        const rms = Math.sqrt(sum / chunk.length);
        this.levels.push(rms);
        if (rms > VOICE) { this.voice = this.end; this.spoke = performance.now(); }
        level(Math.min(1, rms * 8), this.end);
        if (this.samples - (this.note ? 0 : Math.round(this.voice * rate)) >= rate * SPEECH_MAX_SECONDS || this.samples - this.gone >= rate * HELD_SECONDS) ended();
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
      this.spoke = performance.now();
      this.watch(ended);
    } catch (error) { this.dispose(); throw error; }
  }
  /** The same by the clock: a microphone that gives nothing is closed too. */
  private watch(ended: () => void): void {
    const left = this.spoke + SPEECH_MAX_SECONDS * 1000 - performance.now();
    this.deadline = setTimeout(() => {
      if (this.note || performance.now() - this.spoke >= SPEECH_MAX_SECONDS * 1000 - 1) ended(); else this.watch(ended);
    }, left);
  }
  /** Closes the microphone. What was said stays, to be listened to. */
  async finish(): Promise<void> {
    if (!this.context || this.disposed) throw new Error(strings.speech.failed);
    try {
      if (this.node) await new Promise<void>(resolve => {
        const timer = setTimeout(resolve, 250);
        this.flush = () => { clearTimeout(timer); resolve(); };
        this.node!.port.postMessage('flush');
      });
    } finally { this.close(); }
    if (!this.voice || this.end < 0.2) throw new Error(strings.speech.silence);
  }
  /** The same, and all of it. */
  async stop(): Promise<Uint8Array> {
    try { await this.finish(); return await this.after(0); }
    finally { this.dispose(); }
  }
  /** What was said from one time on, `most` seconds of it. Nothing when nobody spoke since `heard`. */
  async piece(from: number, heard: number, most: number): Promise<Piece | null> {
    if (this.disposed || this.voice <= heard) return null;
    const start = this.at(from), last = start + most * this.rate;
    if (this.samples - start < this.rate * 0.4) return null;
    const cut = this.samples > last;
    const end = cut ? this.quietest(last - most * this.rate / 2, last) : this.samples;
    return { audio: await this.render(start, end), to: end / this.rate, cut };
  }
  /**
   * The first part of what was said from one time on, once there are `least` seconds of it: up to the last of these cuts,
   * or else through no word. A hundred seconds at most.
   */
  async part(from: number, least: number, cuts: readonly number[]): Promise<Omit<Piece, 'cut'> | null> {
    if (this.disposed || this.end - from < least) return null;
    const cut = cuts.findLast(at => at > from && at - from <= SPEECH_PART_SECONDS), last = this.at(from) + SPEECH_PART_SECONDS * this.rate;
    const end = cut !== undefined ? this.at(cut) : this.samples >= last ? this.quietest(last - SPEECH_PART_SECONDS * this.rate / 2, last) : 0;
    return end ? { audio: await this.render(this.at(from), end), to: end / this.rate } : null;
  }
  /** The next second of it at most, silence too: an engine that writes meanwhile hears every sample, and each once. */
  async chunk(from: number): Promise<Omit<Piece, 'cut'> | null> {
    const start = this.at(from);
    if (this.disposed || this.samples - start < this.rate * 0.1) return null;
    const end = Math.min(this.samples, start + Math.floor(this.rate));
    return { audio: await this.render(start, end), to: end / this.rate };
  }
  /** All that was said from one time on. */
  after(from: number): Promise<Uint8Array> { return this.render(this.at(from), this.samples); }
  /** Whether nobody spoke in the last moment before this time. */
  rests(at: number): boolean {
    let offset = this.gone;
    return !this.chunks.some((chunk, index) => {
      const start = offset;
      offset += chunk.length;
      return offset > this.at(at - 0.1) && start < this.at(at) && this.levels[index]! > VOICE;
    });
  }
  /** Lets go of what comes before this time. */
  forget(to: number): void {
    while (this.chunks.length && this.gone + this.chunks[0]!.length <= this.at(to)) { this.gone += this.chunks.shift()!.length; this.levels.shift(); }
  }
  private at(seconds: number): number { return Math.round(seconds * this.rate); }
  /** Between two samples, where two chunks in a row are the quietest: a cut there goes through no word. */
  private quietest(from: number, to: number): number {
    let best = Math.floor(to), least = Infinity, before = Infinity, offset = this.gone;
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
  private async render(start: number, end: number): Promise<Uint8Array> {
      const count = end - start, sampleRate = this.rate;
      const length = Math.min(16000 * SPEECH_MAX_SECONDS, Math.floor(end * 16000 / sampleRate) - Math.floor(start * 16000 / sampleRate));
      const offline = new OfflineAudioContext(1, length, 16000);
      const buffer = offline.createBuffer(1, count, sampleRate);
      const data = buffer.getChannelData(0);
      let offset = this.gone;
      for (const chunk of this.chunks) {
        const from = Math.max(0, start - offset), to = Math.min(chunk.length, end - offset);
        if (to > from) data.set(chunk.subarray(from, to), Math.max(0, offset - start));
        offset += chunk.length;
        if (offset >= end) break;
      }
      const source = offline.createBufferSource(); source.buffer = buffer; source.connect(offline.destination); source.start();
      return pcmWav((await offline.startRendering()).getChannelData(0));
  }
  private close(): void {
    if (this.deadline) clearTimeout(this.deadline);
    this.deadline = null;
    this.stream?.getTracks().forEach(track => { track.onended = null; if (track.readyState !== 'ended') track.stop(); });
    this.node?.disconnect();
    this.source?.disconnect(); this.source = null;
    this.analyser?.disconnect(); this.analyser = null;
    if (this.node) this.node.port.onmessage = null;
    if (this.context && this.context.state !== 'closed') void this.context.close().catch(() => {});
    this.context = null; this.stream = null; this.node = null; this.flush?.(); this.flush = null;
  }
  dispose(): void {
    this.disposed = true;
    this.close();
    this.chunks = []; this.levels = [];
  }
}
