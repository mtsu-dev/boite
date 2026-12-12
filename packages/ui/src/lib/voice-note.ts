import { SPEECH_MAX_SECONDS } from '@boite/contracts';
import { microphoneConstraints, microphoneContext } from './microphone';
import { SpeechRecorder } from './speech-recorder';
import { strings } from './strings';

export type RecordingFormat = 'webm' | 'ogg' | 'wav';

export function recordingFormat(extensions: readonly string[]): RecordingFormat | null {
  for (const ext of ['webm', 'ogg'] as const) {
    if (extensions.includes(ext) && globalThis.MediaRecorder?.isTypeSupported?.('audio/' + ext + ';codecs=opus')) return ext;
  }
  // Some phone browsers only encode MP4. The dictation recorder already writes PCM WAV.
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
      this.pcm = new SpeechRecorder();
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
    const recorder = this.recorder = new MediaRecorder(stream, { mimeType: 'audio/' + this.format + ';codecs=opus', audioBitsPerSecond: 48000 });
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
      if (this.pcm) this.chunks.push(new Blob([new Uint8Array(await this.pcm.stop())]));
      else {
        const recorder = this.recorder!;
        if (recorder.state !== 'inactive') await new Promise<void>(resolve => {
          recorder.addEventListener('stop', () => resolve(), { once: true });
          recorder.stop();
        });
        if (this.failed || !this.chunks.length) throw new Error(strings.speech.failed);
        if (performance.now() - this.started < 200) throw new Error(strings.speech.silence);
      }
      return new File(this.chunks, 'voice-note-' + Date.now() + '.' + this.format, { type: 'audio/' + this.format });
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
