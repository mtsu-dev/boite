/*
 * The local dictation models a core offers, and the rules for one added from a
 * link. The core downloads and checks them; the in-memory client reads the
 * same list, so the settings page shows the same rows on both.
 */

// Both supported hosts expose URL; contracts otherwise need no DOM or Node types.
declare const URL: new (value: string) => { protocol: string; username: string; password: string; hostname: string };

/** `live` writes the text while the user speaks; an older client shows no tier for it. */
export type SpeechModelTier = 'fast' | 'balanced' | 'accurate' | 'live';
export type SpeechBackend = 'whisper' | 'whistle' | 'nemotron' | 'parakeet' | 'cohere';
/** Backends run by the sherpa-onnx runtime, each from a directory of components under speech/. */
export const SHERPA_BACKENDS: readonly SpeechBackend[] = ['nemotron', 'parakeet', 'cohere'];
/** Cohere Transcribe does not detect the language: it transcribes one of these, named in advance. */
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
 * Word error rates in French on the Open ASR Leaderboard (2026-11): Cohere
 * Transcribe 4.0 %, Parakeet TDT 0.6B v3 5.3 %, Whisper Large v3 Turbo 6.7 %,
 * Nemotron 3.5 Streaming 9.4 %. On a Ryzen 7 8745HS with four threads and
 * sherpa-onnx 1.13.8, a 5 s French clip decoded in 0.21 s with Parakeet
 * (1.0 GiB resident) and 0.85 s with Cohere (3.4 GiB), against 7.5 s for an
 * 11 s clip with Whisper Large v3 Turbo on eight threads (2026-11-30).
 * Nemotron stays for text written while the user speaks; Whistle for a small
 * download. The ggml models come from huggingface.co/ggerganov/whisper.cpp.
 */
export const SPEECH_CATALOGUE: readonly SpeechCatalogueModel[] = [
  { id: 'cohere-transcribe', file: 'cohere/encoder.int8.onnx.data', name: 'Cohere Transcribe', bytes: 2888052036, sha256: 'bcf1b7148c8518ae52df1ad2d2fc2b4e89261ea23e6c874eef1d9f55bcbaa4a3', tier: 'accurate', backend: 'cohere' },
  { id: 'parakeet-v3', file: 'parakeet/encoder.int8.onnx', name: 'Parakeet v3', bytes: 670576784, sha256: '1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479', tier: 'balanced', backend: 'parakeet' },
  { id: 'nemotron-streaming', file: 'nemotron/encoder.int8.onnx', name: 'Nemotron 3.5 Streaming', bytes: 682215356, sha256: '012e9321373af99021415e0b0eb3ec827b4be3153be6f30d9b448fe65e896e68', tier: 'live', backend: 'nemotron', streaming: true },
  { id: 'whistle', file: 'whistle.cact', name: 'Whistle', bytes: 16919407, sha256: 'b6e02f048568ac5d01a2042556c658061e699acbc0aa2a1439f52f3d461dffeb', tier: 'fast', backend: 'whistle' },
  { id: 'base-q5_1', file: 'ggml-base-q5_1.bin', name: 'Whisper Base', bytes: 59707625, sha256: '422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898', tier: 'fast', legacy: true },
  { id: 'small-q5_1', file: 'ggml-small-q5_1.bin', name: 'Whisper Small', bytes: 190085487, sha256: 'ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb', tier: 'fast', legacy: true },
  { id: 'large-v3-turbo-q5_0', file: 'ggml-large-v3-turbo-q5_0.bin', name: 'Whisper Large v3 Turbo', bytes: 574041195, sha256: '394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2', tier: 'accurate', legacy: true },
];

/** Below this much memory, Cohere's 3.4 GiB would crowd the machine: Parakeet takes 1 GiB. */
export const SPEECH_COHERE_MIN_MEMORY = 12 * 1024 ** 3;

/** The model a new configuration uses: the most accurate one the machine's memory affords. */
export function speechDefaultModel(totalMemory: number): string {
  return totalMemory >= SPEECH_COHERE_MIN_MEMORY ? 'cohere-transcribe' : 'parakeet-v3';
}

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
