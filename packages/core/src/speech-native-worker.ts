import { createRequire } from 'node:module';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const RATE = 16000;
/** A window lasts at most this long, and is cut at its quietest 100 ms after the first 18 s. */
export const WINDOW_MAX = 28 * RATE;
const WINDOW_MIN = 18 * RATE;
const FRAME = RATE / 10;

/** Windows of at most 28 s, each ending at the quietest 100 ms frame of its last ten seconds, so no word is cut in two. */
export function speechWindows(pcm: Float32Array): Float32Array[] {
  const windows: Float32Array[] = [];
  let start = 0;
  while (pcm.length - start > WINDOW_MAX) {
    let cut = start + WINDOW_MAX, quietest = Infinity;
    for (let frame = start + WINDOW_MIN; frame + FRAME <= start + WINDOW_MAX; frame += FRAME) {
      let energy = 0;
      for (let i = frame; i < frame + FRAME; i++) energy += pcm[i]! * pcm[i]!;
      if (energy < quietest) { quietest = energy; cut = frame + FRAME / 2; }
    }
    windows.push(pcm.subarray(start, cut));
    start = cut;
  }
  windows.push(pcm.subarray(start));
  return windows;
}

/** Private stdio worker: native decoding never blocks the core's RPC event loop. */
export async function runSpeechWorker(): Promise<void> {
  let recognizer: any;
  let stream: any;
  /** Parakeet and Cohere decode a whole recording at once; Nemotron decodes as audio arrives. */
  let offline = false;
  function samples(audio: string): Float32Array {
    const wav = Buffer.from(audio, 'base64');
    const pcm = new Float32Array((wav.length - 44) / 2);
    for (let i = 0; i < pcm.length; i++) pcm[i] = wav.readInt16LE(44 + i * 2) / 32768;
    return pcm;
  }
  function begin(language: string): void {
    stream = recognizer.createStream();
    if (language) stream.setOption('language', language);
  }
  function decode(audio?: string, finish = false): { text: string } {
    if (!stream) throw new Error('speech stream is not open');
    if (audio) stream.acceptWaveform({ sampleRate: 16000, samples: samples(audio) });
    if (finish) {
      // Drain the acoustic lookahead. This padding is decoded, never played.
      stream.acceptWaveform({ sampleRate: 16000, samples: new Float32Array(16000) });
      stream.inputFinished();
    }
    while (recognizer.isReady(stream)) recognizer.decode(stream);
    const text = recognizer.getResult(stream).text;
    if (finish) stream = undefined;
    return { text };
  }
  function decodeAll(audio: string, language: string): { text: string } {
    const pcm = samples(audio);
    const texts: string[] = [];
    // Past about 30 s in one decode, Cohere skips most of the speech and Parakeet loses accuracy (measured
    // on a two-minute French reading): longer audio goes in windows cut at a pause.
    for (const window of speechWindows(pcm)) {
      const stream = recognizer.createStream();
      // Only Cohere reads it; Parakeet detects the language itself.
      if (language) stream.setOption('language', language);
      stream.acceptWaveform({ sampleRate: 16000, samples: window });
      recognizer.decode(stream);
      const text = recognizer.getResult(stream).text.trim();
      if (text) texts.push(text);
    }
    return { text: texts.join(' ') };
  }
  for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
    let request: any;
    try {
      request = JSON.parse(line);
      let result: unknown;
      switch (request.operation) {
        case 'init': {
          const require = createRequire(join(request.runtime, 'sherpa-onnx.js'));
          const model = request.model;
          const common = { tokens: join(model, 'tokens.txt'), numThreads: request.threads, provider: 'cpu', debug: 0 };
          const transducer = { encoder: join(model, 'encoder.int8.onnx'), decoder: join(model, 'decoder.int8.onnx'), joiner: join(model, 'joiner.int8.onnx') };
          // All three read 128 mel bands at 16 kHz.
          const featConfig = { sampleRate: 16000, featureDim: 128 };
          offline = request.kind !== 'nemotron';
          if (!offline) {
            const { OnlineRecognizer } = require(join(request.runtime, 'streaming-asr.js'));
            recognizer = new OnlineRecognizer({ featConfig, modelConfig: { transducer, ...common } });
          } else {
            const { OfflineRecognizer } = require(join(request.runtime, 'non-streaming-asr.js'));
            const modelConfig = request.kind === 'parakeet'
              ? { transducer, modelType: 'nemo_transducer' }
              : { cohereTranscribe: { encoder: join(model, 'encoder.int8.onnx'), decoder: join(model, 'decoder.int8.onnx'), usePunct: 1, useItn: 1 } };
            recognizer = new OfflineRecognizer({ featConfig, modelConfig: { ...modelConfig, ...common } });
          }
          result = { ok: true }; break;
        }
        case 'start': if (offline) throw new Error('offline model'); begin(request.language); result = { ok: true }; break;
        case 'chunk': result = decode(request.audio); break;
        case 'finish': result = decode(request.audio, true); break;
        case 'transcribe':
          if (offline) result = decodeAll(request.audio, request.language);
          else { begin(request.language); result = decode(request.audio, true); }
          break;
        default: throw new Error('unknown speech worker operation');
      }
      process.stdout.write(`${JSON.stringify({ id: request.id, result })}\n`);
    } catch {
      // Native exceptions can include configuration and transcripts. Report only the operation.
      process.stdout.write(`${JSON.stringify({ id: request?.id, error: 'speech: native decoder failed; reinstall the selected model and runtime' })}\n`);
    }
  }
}
