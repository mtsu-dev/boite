import { SPEECH_MAX_SECONDS } from '@boite/contracts';
import { microphoneConstraints, microphoneContext } from './microphone';
import { SpeechRecorder } from './speech-recorder';
import { strings } from './strings';

export type RecordingFormat = 'webm' | 'ogg' | 'm4a' | 'wav';
const recorderTypes = { webm: 'audio/webm;codecs=opus', ogg: 'audio/ogg;codecs=opus', m4a: 'audio/mp4' } as const;

export function recordingFormat(extensions: readonly string[]): RecordingFormat | null {
  for (const ext of ['webm', 'ogg', 'm4a'] as const) {
    if (extensions.includes(ext) && globalThis.MediaRecorder?.isTypeSupported?.(recorderTypes[ext])) return ext;
  }
  // The dictation recorder writes PCM WAV when no common compressed format is available.
  return extensions.includes('wav') ? 'wav' : null;
}

export class VoiceNote {
  private pcm?: SpeechRecorder;
  private recorder?: MediaRecorder;
  private stream?: MediaStream;
  private context?: AudioContext;
  private timer?: ReturnType<typeof setInterval>;
  private chunks: Blob[] = [];
  private disposed = false;
  private failed = false;
  private started = 0;
  private meter: AnalyserNode | null = null;
  get analyser() { return this.pcm?.analyser ?? this.meter; }

  constructor(private format: RecordingFormat) {}

  async start(progress: (seconds: number) => void, ended: () => void, device: string) {
    if (this.format === 'wav') {
      this.pcm = new SpeechRecorder(true);
      return this.pcm.start((_, elapsed) => progress(elapsed), ended, device);
    }
    const context = this.context = microphoneContext();
    const resumed = context.resume();
    void resumed.catch(() => {});
    const stream = await navigator.mediaDevices.getUserMedia(microphoneConstraints(device));
    if (this.disposed) { stream.getTracks().forEach(track => track.stop()); return; }
    this.stream = stream;
    await resumed;
    if (this.disposed) return;
    const analyser = this.meter = context.createAnalyser();
    analyser.fftSize = 512;
    analyser.smoothingTimeConstant = 0.6;
    context.createMediaStreamSource(stream).connect(analyser);
    const recorder = this.recorder = new MediaRecorder(stream, { mimeType: recorderTypes[this.format], audioBitsPerSecond: 48000 });
    recorder.ondataavailable = event => { if (!this.disposed && event.data.size) this.chunks.push(event.data); };
    recorder.onerror = () => { this.failed = true; ended(); };
    recorder.onstop = ended;
    recorder.start();
    this.started = performance.now();
    this.timer = setInterval(() => {
      const elapsed = (performance.now() - this.started) / 1000;
      progress(elapsed);
      if (elapsed >= SPEECH_MAX_SECONDS) ended();
    }, 100);
  }

  async stop(): Promise<File> {
    try {
      let length = Math.round(performance.now() - this.started);
      if (this.pcm) {
        const wav = await this.pcm.stop();
        // SpeechRecorder writes a 44-byte header followed by mono 16 kHz, 16-bit samples.
        length = Math.round((wav.length - 44) / 32);
        this.chunks.push(new Blob([new Uint8Array(wav)]));
      } else {
        const recorder = this.recorder!;
        if (recorder.state !== 'inactive') await new Promise<void>(resolve => {
          recorder.addEventListener('stop', () => resolve(), { once: true });
          recorder.stop();
        });
        if (this.failed || !this.chunks.length) throw new Error(strings.speech.failed);
        if (performance.now() - this.started < 200) throw new Error(strings.speech.silence);
      }
      const type = this.format === 'm4a' ? 'audio/mp4' : 'audio/' + this.format;
      return new File(this.chunks, 'voice-note-' + Date.now() + '-' + length + '.' + this.format, { type });
    } finally { this.dispose(); }
  }

  dispose() {
    this.disposed = true;
    clearInterval(this.timer);
    this.pcm?.dispose();
    if (this.recorder) {
      this.recorder.onstop = this.recorder.ondataavailable = this.recorder.onerror = null;
      if (this.recorder.state !== 'inactive') this.recorder.stop();
    }
    this.stream?.getTracks().forEach(track => track.stop());
    this.meter?.disconnect();
    if (this.context && this.context.state !== 'closed') void this.context.close().catch(() => {});
    this.chunks = [];
  }
}
