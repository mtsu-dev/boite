/*
 * The local dictation models a core offers, and the rules for one added from a
 * link. The core downloads and checks them; the in-memory client reads the
 * same list, so the settings page shows the same rows on both.
 */

// Both supported hosts expose URL; contracts otherwise need no DOM or Node types.
declare const URL: new (value: string) => { protocol: string; username: string; password: string; hostname: string };

/** `live` writes the text while the user speaks; an older client shows no tier for it. */
export type SpeechModelTier = 'fast' | 'balanced' | 'accurate' | 'live';
export type SpeechBackend = 'whisper' | 'whistle' | 'nemotron' | 'parakeet' | 'cohere' | 'tinyasr';
/** Backends run by the sherpa-onnx runtime, each from a directory of components under speech/. */
export const SHERPA_BACKENDS: readonly SpeechBackend[] = ['nemotron', 'parakeet', 'cohere'];
/** The Cohere models are told the language: they transcribe one of these, named in advance. */
export const COHERE_LANGUAGES: readonly string[] = ['ar', 'de', 'el', 'en', 'es', 'fr', 'it', 'ja', 'ko', 'nl', 'pl', 'pt', 'vi', 'zh'];

export interface SpeechCatalogueModel {
  id: string;
  /** The primary file under speech/; a sherpa-onnx model holds its other components beside it. */
  file: string;
  name: string;
  /** Total model bytes, including every component of a multi-file model. */
  bytes: number;
  sha256: string;
  tier: SpeechModelTier;
  /** Absent on older cores and custom ggml files, which use whisper.cpp. */
  backend?: SpeechBackend;
  /** Incremental audio decoding, rather than repeated preview windows. */
  streaming?: boolean;
  /** Kept for existing configurations rather than offered as a main choice. */
  legacy?: boolean;
}

/**
 * Word error rates in French, on the same 60 FLEURS clips with four threads
 * (2026-12-30): with sherpa-onnx 1.13.8, Cohere Nano 5.8 % and Parakeet TDT
 * 0.6B v3 8.1 %; with its own code, TinyASR 8.5 %. An 11 s clip decoded in
 * 0.55 s with Cohere Nano (0.8 GiB resident), 0.53 s with Parakeet (1.3 GiB),
 * 0.14 s with TinyASR and 2.2 s with Cohere Transcribe (3.7 GiB). Nemotron
 * stays for text written while the user speaks; TinyASR for a small download,
 * on every system. Whistle, the small one before it, got 20.2 % of the words
 * wrong in 20 of the clips. The ggml models come from
 * huggingface.co/ggerganov/whisper.cpp.
 */
export const SPEECH_CATALOGUE: readonly SpeechCatalogueModel[] = [
  { id: 'cohere-nano', file: 'cohere-nano/encoder.onnx.data', name: 'Cohere Nano', bytes: 517940087, sha256: '3598ea22525ec29c7a4f59b13833fd98c68efb9df9cb84702de1c848307ddece', tier: 'accurate', backend: 'cohere' },
  { id: 'cohere-transcribe', file: 'cohere/encoder.int8.onnx.data', name: 'Cohere Transcribe', bytes: 2888052036, sha256: 'bcf1b7148c8518ae52df1ad2d2fc2b4e89261ea23e6c874eef1d9f55bcbaa4a3', tier: 'accurate', backend: 'cohere', legacy: true },
  { id: 'parakeet-v3', file: 'parakeet/encoder.int8.onnx', name: 'Parakeet v3', bytes: 670576784, sha256: '1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479', tier: 'balanced', backend: 'parakeet' },
  { id: 'nemotron-streaming', file: 'nemotron/encoder.int8.onnx', name: 'Nemotron 3.5 Streaming', bytes: 682215356, sha256: '012e9321373af99021415e0b0eb3ec827b4be3153be6f30d9b448fe65e896e68', tier: 'live', backend: 'nemotron', streaming: true },
  { id: 'tinyasr', file: 'tinyasr/fr-de.tzf.gz', name: 'TinyASR', bytes: 70291291, sha256: 'bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226', tier: 'fast', backend: 'tinyasr' },
  { id: 'whistle', file: 'whistle.cact', name: 'Whistle', bytes: 16919407, sha256: 'b6e02f048568ac5d01a2042556c658061e699acbc0aa2a1439f52f3d461dffeb', tier: 'fast', backend: 'whistle', legacy: true },
  { id: 'base-q5_1', file: 'ggml-base-q5_1.bin', name: 'Whisper Base', bytes: 59707625, sha256: '422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898', tier: 'fast', legacy: true },
  { id: 'small-q5_1', file: 'ggml-small-q5_1.bin', name: 'Whisper Small', bytes: 190085487, sha256: 'ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb', tier: 'fast', legacy: true },
  { id: 'large-v3-turbo-q5_0', file: 'ggml-large-v3-turbo-q5_0.bin', name: 'Whisper Large v3 Turbo', bytes: 574041195, sha256: '394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2', tier: 'accurate', legacy: true },
];

/** The model a new configuration uses where sherpa-onnx has a build. */
export const SPEECH_DEFAULT_MODEL = 'cohere-nano';

/** A model added from a link is named by a digest of that link. */
export const SPEECH_CUSTOM_ID = /^custom-[a-f0-9]{12}$/;

export function isSpeechModelId(value: unknown): value is string {
  return typeof value === 'string' && (SPEECH_CATALOGUE.some(model => model.id === value) || SPEECH_CUSTOM_ID.test(value));
}

/** Why a link cannot be downloaded as a model, or null when it can. */
export function speechUrlProblem(value: unknown): string | null {
  const expected = 'speech.url must be an https:// link to a ggml Whisper model, without a user name or password, at most 2048 characters';
  if (typeof value !== 'string' || value.length === 0 || value.length > 2048 || /\s/.test(value)) return expected;
  let url: InstanceType<typeof URL>;
  try { url = new URL(value); } catch { return expected; }
  if (url.protocol !== 'https:' || url.username || url.password || !url.hostname) return expected;
  return null;
}
