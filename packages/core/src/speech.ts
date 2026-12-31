import { existsSync, readFileSync, writeFileSync, renameSync } from 'node:fs';
import { isAbsolute, join, dirname } from 'node:path';
import { COHERE_LANGUAGES, SHERPA_BACKENDS, SPEECH_MAX_BYTES, isSpeechModelId, speechUrlProblem, type SpeechBackend, type SpeechConfig, type SpeechKeyState, type SpeechStatus } from '@boite/contracts';
import type { Core } from './core.ts';
import { invalidParams, refused } from './errors.ts';
import { SpeechLocal, transcribeLocal, type SpeechTarget } from './speech-local.ts';
import { catalogueEntry, catalogueSpec, customId, customName, defaultSpeechModel, knowsSpeechModel, whisperHeaderProblem, type CustomRecord } from './speech-models.ts';
import type { NativeKind } from './speech-native.ts';
import { SpeechStreams, type SpeechJob } from './speech-streams.ts';
import { transcribeWhistle } from './speech-whistle.ts';

export const DEFAULT_SPEECH: SpeechConfig = { engine: 'local', language: '', apiProvider: 'groq', fallback: false, executable: '', modelPath: '', model: defaultSpeechModel() };
type Credentials = { groqKey: string; openrouterKey: string };
type TranscribeParams = { requestId: string; revision: string; audio: string; preview?: boolean; language?: string; appLanguage?: string };
const nativeKind = (backend: SpeechBackend | undefined): NativeKind | null => backend && SHERPA_BACKENDS.includes(backend) ? backend as NativeKind : null;

/** Cohere cannot detect the language: the one configured, else the client's, else English. */
/** Why Cohere cannot take this configured language, or null when it can. */
function cohereProblem(configured: string): string | null {
  return configured && !COHERE_LANGUAGES.includes(configured) ? `speech: Cohere Transcribe does not transcribe "${configured}"; it supports ${COHERE_LANGUAGES.join(', ')}. Pick Parakeet v3 or another language in Voice settings` : null;
}
export function cohereLanguage(configured: string, app: string | undefined): string {
  const problem = cohereProblem(configured);
  if (problem) throw refused(problem);
  if (configured) return configured;
  return app && COHERE_LANGUAGES.includes(app) ? app : 'en';
}
const ENDPOINTS = {
  groq: { url: 'https://api.groq.com/openai/v1/audio/transcriptions', model: 'whisper-large-v3-turbo' },
  openrouter: { url: 'https://openrouter.ai/api/v1/audio/transcriptions', model: 'openai/whisper-large-v3-turbo' },
};

/** Accept only the bounded PCM format produced by the recorder, before starting any work. */
export function decodeSpeechAudio(value: unknown, short = false): Uint8Array {
  if (typeof value !== 'string' || value.length > Math.ceil(SPEECH_MAX_BYTES / 3) * 4 || value.length % 4 !== 0 || !/^[A-Za-z0-9+/]*={0,2}$/.test(value)) throw invalidParams('speech.audio must be a base64 WAV of at most 120 seconds');
  const data = Buffer.from(value, 'base64');
  if (data.length < (short ? 46 : 3244) || data.length > SPEECH_MAX_BYTES || data.toString('ascii', 0, 4) !== 'RIFF' || data.toString('ascii', 8, 16) !== 'WAVEfmt ' || data.readUInt32LE(16) !== 16 || data.readUInt16LE(20) !== 1 || data.readUInt16LE(22) !== 1 || data.readUInt32LE(24) !== 16000 || data.readUInt32LE(28) !== 32000 || data.readUInt16LE(32) !== 2 || data.readUInt16LE(34) !== 16 || data.toString('ascii', 36, 40) !== 'data' || data.readUInt32LE(40) !== data.length - 44 || data.readUInt32LE(4) !== data.length - 8 || data.length % 2 !== 0) throw invalidParams('speech.audio must be mono, 16 kHz, 16-bit PCM WAV between 0.1 and 120 seconds');
  return data;
}

/** A link has no digest to check: its first bytes must be a Whisper model's header instead. */
function customTarget(record: CustomRecord): SpeechTarget {
  return {
    id: record.id,
    custom: record,
    spec: {
      url: record.url, bytes: null, sha256: null,
      check: head => { const problem = whisperHeaderProblem(head, record.name); if (problem) throw invalidParams(problem); },
    },
  };
}

export class SpeechStore {
  readonly #core: Core;

  #revision = crypto.randomUUID();
  #removing = false;
  readonly local: SpeechLocal;
  #config: SpeechConfig = { ...DEFAULT_SPEECH };
  #keys: Credentials = { groqKey: '', openrouterKey: '' };
  /** What each provider made of its key since it was saved or this core started: a key is known good or bad only once a dictation used it. */
  #keyStates: Record<'groq' | 'openrouter', SpeechKeyState> = { groq: 'unchecked', openrouter: 'unchecked' };
  #loadError: string | null = null;
  /** The model a download just made the one in use, and the choice before it: a Cancel that lands after the last byte undoes it. */
  #landed: { id: string; model: string; modelPath: string } | null = null;
  readonly #running = new Map<string, SpeechJob>();
  readonly streams: SpeechStreams;
  readonly #file: string;
  constructor(core: Core) {
    this.#core = core;
    this.local = new SpeechLocal(core);
    this.streams = new SpeechStreams(this.local, this.#running, () => this.get(), () => this.status(), decodeSpeechAudio);
    this.#file = join(core.dataDir, 'speech.json');
    if (existsSync(this.#file)) {
      try {
        const saved = JSON.parse(readFileSync(this.#file, 'utf8'));
        // The Rust core may have left a model that only it runs.
        if (isSpeechModelId(saved.model) && !knowsSpeechModel(saved.model)) saved.model = DEFAULT_SPEECH.model;
        this.#validate(saved);
        // A speech.json from before the model choice holds Whisper Small, the one model it could have.
        this.#config = this.#publicConfig({ ...saved, model: saved.model ?? 'small-q5_1' });
        this.#keys = { groqKey: saved.groqKey ?? '', openrouterKey: saved.openrouterKey ?? '' };
      } catch {
        this.#config = { ...DEFAULT_SPEECH };
        this.#keys = { groqKey: '', openrouterKey: '' };
        this.#loadError = 'speech.json: invalid voice configuration; choose an engine and save Voice settings to repair it';
      }
    }
  }
  get(): SpeechConfig { return { ...this.#config }; }
  status(): SpeechStatus {
    const backend = this.#config.modelPath ? undefined : catalogueEntry(this.#config.model)?.backend;
    const localReady = this.local.ready(this.#config.executable, this.local.modelFile(this.#config), this.#config.modelPath ? undefined : this.#config.model);
    // A download or a removal can make Cohere the model in use under a language it cannot write.
    const languageProblem = this.#config.engine === 'local' && backend === 'cohere' ? cohereProblem(this.#config.language) : null;
    const groqKeySet = this.#keys.groqKey.length > 0;
    const openrouterKeySet = this.#keys.openrouterKey.length > 0;
    // A key the provider refused cannot transcribe: the engine is ready on it again once another key is saved.
    const usable = (provider: 'groq' | 'openrouter') => (provider === 'groq' ? groqKeySet : openrouterKeySet) && this.#keyStates[provider] !== 'rejected';
    const apiReady = usable(this.#config.apiProvider) || (this.#config.fallback && usable(this.#config.apiProvider === 'groq' ? 'openrouter' : 'groq'));
    return {
      revision: this.#revision, engine: this.#config.engine,
      // Another model may download while this one dictates; only a runtime being replaced stops it.
      ready: this.#loadError === null && languageProblem === null && (this.#config.engine === 'local' ? localReady && !this.#removing && !this.local.updatingRuntimeFor(this.#config.modelPath ? undefined : this.#config.model) : apiReady),
      localReady, groqKeySet, openrouterKeySet, groqKeyState: this.#keyStates.groq, openrouterKeyState: this.#keyStates.openrouter,
      installing: this.local.installing, downloadedBytes: this.local.downloadedBytes, totalBytes: this.local.totalBytes,
      error: this.#loadError ?? languageProblem ?? this.local.error, canInstallRuntime: this.local.canInstallModel(this.#config.model),
      models: this.local.models.list(), downloading: this.local.downloading, runtimeOutdated: !backend && this.local.runtimeOutdated(),
      streaming: this.#config.engine === 'local' && backend === 'nemotron',
      // Cohere decodes twelve seconds in about two on four threads: a slower cadence leaves the CPU breathing room.
      previewIntervalMs: this.#config.engine === 'api' ? 2500 : backend === 'whistle' ? 1000 : backend === 'cohere' ? 3000 : 1500,
    };
  }
  #publicConfig(p: SpeechConfig): SpeechConfig { return { engine: p.engine, language: p.language, apiProvider: p.apiProvider, fallback: p.fallback, executable: p.executable, modelPath: p.modelPath, model: p.model }; }
  #validate(p: Omit<SpeechConfig, 'model'> & { model?: string } & Partial<Credentials>): void {
    if (!p || !['local', 'api'].includes(p.engine) || !['groq', 'openrouter'].includes(p.apiProvider) || typeof p.fallback !== 'boolean') throw invalidParams('speech: expected engine local/api, provider groq/openrouter and boolean fallback');
    if (typeof p.language !== 'string' || !/^([a-z]{2})?$/.test(p.language)) throw invalidParams('speech.language must be empty for detection or a two-letter language code');
    for (const field of ['executable', 'modelPath'] as const) if (typeof p[field] !== 'string' || p[field].length > 4096 || (p[field] && !isAbsolute(p[field]))) throw invalidParams(`speech.${field} must be empty or an absolute path on this core`);
    for (const field of ['groqKey', 'openrouterKey'] as const) {
      const key = p[field];
      if (key === undefined) continue;
      if (typeof key !== 'string') throw invalidParams(`speech.${field} must be a string, or empty to remove the key`);
      if (key.length > 512) throw invalidParams(`speech.${field}: a key is at most 512 characters`);
      if (/\s/.test(key)) throw invalidParams(`speech.${field}: a key has no spaces or line breaks`);
    }
    if (p.model !== undefined && !knowsSpeechModel(p.model)) throw invalidParams(`speech.model must be one of ${this.#catalogueIds()} or custom-<12 hex>`);
  }
  #catalogueIds(): string { return this.local.models.list().filter(model => model.kind === 'catalogue').map(model => model.id).join(', '); }
  configure(p: Omit<SpeechConfig, 'model'> & { model?: string } & Partial<Credentials>): SpeechStatus {
    this.#validate(p);
    // A code no language has is refused when set; one saved before this check still loads.
    if (p.language && p.language !== this.#config.language && new Intl.DisplayNames(['en'], { type: 'language', fallback: 'none' }).of(p.language) === undefined) throw invalidParams(`speech.language: ${p.language} is no language code; use one such as en or fr, or empty for detection`);
    const dictation = this.#core.policy.dictation();
    this.#core.policy.assert(dictation === 'off', 'dictation');
    this.#core.policy.assert(dictation === 'local' && p.engine === 'api', 'dictation', 'cloud engines; only local is allowed');
    const model = p?.model ?? this.#config.model;
    if (model !== this.#config.model && !catalogueEntry(model) && !this.local.models.custom(model)) throw invalidParams(`speech.model: ${model} is not a model on this core; add it from a link first`);
    if (p.engine === 'local' && !p.modelPath && catalogueEntry(model)?.backend === 'cohere') cohereLanguage(p.language, undefined);
    return this.#save({ ...this.#publicConfig({ ...p, model }) }, { groqKey: p.groqKey ?? this.#keys.groqKey, openrouterKey: p.openrouterKey ?? this.#keys.openrouterKey });
  }
  #save(config: SpeechConfig, keys: Credentials): SpeechStatus {
    this.#landed = null;
    writeFileSync(`${this.#file}.tmp`, JSON.stringify({ ...config, ...keys }), { mode: 0o600 });
    renameSync(`${this.#file}.tmp`, this.#file);
    const before = this.#config;
    // A recording made under other settings is refused; the loaded model follows the choice.
    this.#revision = crypto.randomUUID();
    for (const job of this.#running.values()) job.controller.abort();
    if (before.engine !== config.engine || before.model !== config.model || before.modelPath !== config.modelPath || before.executable !== config.executable) void this.local.server.stop();
    if (before.engine !== config.engine || before.model !== config.model || before.modelPath !== config.modelPath) void this.local.native.stop();
    this.#config = config;
    // A new key is unknown until a dictation uses it.
    if (keys.groqKey !== this.#keys.groqKey) this.#keyStates.groq = 'unchecked';
    if (keys.openrouterKey !== this.#keys.openrouterKey) this.#keyStates.openrouter = 'unchecked';
    this.#keys = keys;
    this.#loadError = null;
    return this.status();
  }
  /** A finished download becomes the model in use; a path set by hand gives way to it. */
  #activate(id: string, landed?: { model: string; modelPath: string }): void {
    this.#save({ ...this.#config, model: id, modelPath: '' }, { ...this.#keys });
    if (landed) this.#landed = { id, ...landed };
  }
  /**
   * Stops the download; one that finished while the Cancel was on its way is undone too, its model
   * removed and the choice before it back, so a Cancel never ends on a model the user turned down.
   */
  async cancelInstall(): Promise<SpeechStatus> {
    await this.local.cancel();
    const landed = this.#landed;
    if (landed && landed.id === this.#config.model && !this.#config.modelPath && !this.#removing) {
      this.#removing = true;
      try {
        await this.local.remove(landed.id);
        this.#save({ ...this.#config, model: landed.model, modelPath: landed.modelPath }, { ...this.#keys });
      } finally { this.#removing = false; }
    }
    this.#landed = null;
    return this.status();
  }
  install(p: { model?: string; url?: string } = {}): SpeechStatus {
    if (this.#running.size || this.#removing) throw refused('speech: wait for the current operation to finish before installing');
    if (!p || typeof p !== 'object') throw invalidParams('speech.install takes { model } or { url }');
    if (p.model !== undefined && p.url !== undefined) throw invalidParams('speech.install takes either model or url, not both');
    let target: SpeechTarget;
    if (p.url !== undefined) {
      const problem = speechUrlProblem(p.url);
      if (problem) throw invalidParams(problem);
      const url = new URL(p.url);
      const id = customId(p.url);
      target = customTarget(this.local.models.custom(id) ?? { id, url: p.url, name: customName(url), host: url.hostname, bytes: 0 });
    } else {
      const id = p.model ?? this.#config.model;
      if (!knowsSpeechModel(id)) throw invalidParams(`speech.model must be one of ${this.#catalogueIds()} or custom-<12 hex>`);
      const entry = catalogueEntry(id);
      const custom = entry ? null : this.local.models.custom(id);
      // A finished download becomes the model in use: refuse it now rather than after the first recording.
      if (this.#config.engine === 'local' && entry?.backend === 'cohere') cohereLanguage(this.#config.language, undefined);
      if (entry) target = { id, spec: catalogueSpec(entry) };
      else if (custom) target = customTarget(custom);
      else throw invalidParams(`speech.model: ${id} is not a model on this core; add it from a link first`);
    }
    this.#landed = null;
    // Only a model this download brings is removed by a late Cancel; one already here stays.
    const before = this.local.models.installed(target.id) ? undefined : { model: this.#config.model, modelPath: this.#config.modelPath };
    if (!this.local.start(target, id => this.#activate(id, before))) this.#activate(target.id);
    return this.status();
  }
  async uninstall(p: { model?: string } = {}): Promise<SpeechStatus> {
    if (this.#running.size || this.#removing) throw refused('speech: wait for the current operation to finish before removing the model');
    const model = p?.model;
    if (model !== undefined && !knowsSpeechModel(model)) throw invalidParams(`speech.model must be one of ${this.#catalogueIds()} or custom-<12 hex>`);
    this.#removing = true;
    this.#landed = null;
    try {
      await this.local.remove(model);
      // The model in use went away: another one already here takes over, else a link's row falls back to the default.
      if (model !== undefined && model === this.#config.model) {
        const next = this.local.models.list().find(entry => entry.installed)?.id ?? (catalogueEntry(model) ? model : DEFAULT_SPEECH.model);
        if (next !== model) this.#save({ ...this.#config, model: next }, { ...this.#keys });
      }
      return this.status();
    } finally { this.#removing = false; }
  }
  /** Loads the configured model in the background; a failure is for the request that follows to report. */
  warm(): { ok: true } {
    if (this.#config.engine !== 'local' || this.#removing || this.local.installing || !this.status().ready) return { ok: true };
    const backend = this.#config.modelPath ? undefined : catalogueEntry(this.#config.model)?.backend;
    const kind = nativeKind(backend);
    if (kind) {
      void this.local.native.ensure(this.local.nativeRuntime, dirname(this.local.modelFile(this.#config)), kind).catch(() => {});
      return { ok: true };
    }
    if (backend === 'whistle') return { ok: true };
    const command = this.local.serverCommand(this.#config.executable);
    if (command) void this.local.server.ensure(command, this.local.modelFile(this.#config)).catch(() => {});
    return { ok: true };
  }
  cancel(connection: string, id?: string): void {
    const job = this.#running.get(connection);
    if (job && (id === undefined || job.id === id)) job.controller.abort();
  }
  async close(): Promise<void> {
    for (const job of this.#running.values()) job.controller.abort();
    await this.local.cancel();
    await this.local.server.stop();
    await this.local.native.stop();
  }
  async transcribe(connection: string, p: TranscribeParams): Promise<{ text: string; language?: string }> {
    this.#core.policy.assert(this.#core.policy.dictation() === 'off', 'dictation');
    if (!p || typeof p.requestId !== 'string' || !/^[a-zA-Z0-9-]{1,64}$/.test(p.requestId)) throw invalidParams('speech.requestId must be 1 to 64 letters, digits or hyphens');
    if (p.preview !== undefined && typeof p.preview !== 'boolean') throw invalidParams('speech.preview must be a boolean');
    if (p.language !== undefined && (typeof p.language !== 'string' || p.language.length > 24 || !/^[a-z]+( [a-z]+)*$/.test(p.language))) throw invalidParams('speech.language must be the language a preview returned, in lowercase letters');
    if (p.appLanguage !== undefined && (typeof p.appLanguage !== 'string' || !/^[a-z]{2}$/.test(p.appLanguage))) throw invalidParams('speech.appLanguage must be a two-letter language code such as fr');
    if (this.#running.has(connection) || this.#running.size >= 2 || (this.#config.engine === 'local' && this.#running.size > 0)) throw refused('speech: another transcription is running; try again shortly');
    if (this.#removing || !this.status().ready) throw refused('speech: configure the selected engine in Voice settings first');
    if (p.revision !== this.#revision) throw refused('speech: voice settings changed during recording; record again with the selected engine');
    const audio = decodeSpeechAudio(p.audio);
    const controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(180_000)]);
    this.#running.set(connection, { id: p.requestId, controller });
    const config = this.get(), keys = { ...this.#keys };
    try {
      let result: { text: string; language?: string };
      const backend = config.modelPath ? undefined : catalogueEntry(config.model)?.backend;
      if (config.engine === 'local' && backend === 'whistle') {
        result = await transcribeWhistle(this.#core, this.local, audio, config.language || p.language || '', signal);
      } else if (config.engine === 'local' && nativeKind(backend)) {
        const kind = nativeKind(backend)!;
        const language = kind === 'cohere' ? cohereLanguage(config.language, p.appLanguage) : kind === 'nemotron' ? config.language : '';
        const engine = await this.local.native.ensure(this.local.nativeRuntime, dirname(this.local.modelFile(config)), kind, signal);
        result = await this.local.native.request('transcribe', { audio: p.audio, language }, signal, engine);
      } else if (config.engine === 'local') {
        result = await transcribeLocal(this.#core, this.local, audio, {
          executable: config.executable,
          model: this.local.modelFile(config),
          // A configured language wins; else what a preview of this recording heard, else detection.
          language: config.language || p.language || 'auto',
          preview: p.preview === true,
        }, signal);
      } else {
        let text: string;
        try { text = await this.#api(config.apiProvider, audio, config, keys, signal); }
        catch (error) {
          signal.throwIfAborted();
          const second = config.apiProvider === 'groq' ? 'openrouter' : 'groq';
          if (!config.fallback || !keys[second === 'groq' ? 'groqKey' : 'openrouterKey']) throw error;
          text = await this.#api(second, audio, config, keys, signal);
        }
        result = { text };
      }
      signal.throwIfAborted();
      if (!result || typeof result.text !== 'string' || result.text.length > 100_000) throw refused('speech: decoder returned an invalid transcript');
      return { ...result, text: result.text.trim() };
    } catch (error) {
      if (signal.aborted) throw refused(controller.signal.aborted ? 'speech: transcription cancelled' : 'speech: transcription timed out');
      throw error;
    } finally { this.#running.delete(connection); }
  }
  async #api(provider: 'groq' | 'openrouter', audio: Uint8Array, config: SpeechConfig, keys: Credentials, signal: AbortSignal): Promise<string> {
    // The only call that sends audio off the machine; a saved cloud engine stops here too.
    this.#core.policy.assert(this.#core.policy.dictation() !== null, 'dictation', `the ${provider} cloud engine; only local is allowed`);
    const target = ENDPOINTS[provider];
    const key = provider === 'groq' ? keys.groqKey : keys.openrouterKey;
    // What the provider says of the key is kept only while that key is still the saved one.
    const judge = (state: SpeechKeyState) => { if ((provider === 'groq' ? this.#keys.groqKey : this.#keys.openrouterKey) === key) this.#keyStates[provider] = state; };
    const headers: Record<string, string> = { Authorization: `Bearer ${key}` };
    let body: FormData | string;
    if (provider === 'openrouter') {
      headers['Content-Type'] = 'application/json';
      body = JSON.stringify({ model: target.model, input_audio: { data: Buffer.from(audio).toString('base64'), format: 'wav' }, ...(config.language ? { language: config.language } : {}) });
    } else {
      body = new FormData();
      body.set('file', new Blob([new Uint8Array(audio)], { type: 'audio/wav' }), 'dictation.wav');
      body.set('model', target.model);
      body.set('response_format', 'json');
      if (config.language) body.set('language', config.language);
    }
    let response: Response;
    try { response = await fetch(target.url, { method: 'POST', headers, body, signal: AbortSignal.any([signal, AbortSignal.timeout(60_000)]), redirect: 'error' }); }
    catch { signal.throwIfAborted(); throw refused(`speech: ${provider} could not be reached`); }
    if (!response.ok) {
      await response.body?.cancel();
      if (response.status === 401 || response.status === 403) {
        judge('rejected');
        throw refused(`speech: ${provider} refused the key (HTTP ${response.status}); save a working key in Voice settings`);
      }
      throw refused(`speech: ${provider} returned HTTP ${response.status}${response.status === 429 ? '; rate limit reached, try again later' : ''}`);
    }
    let result: unknown;
    try {
      if (!response.body) throw new Error();
      const reader = response.body.getReader();
      const chunks: Uint8Array[] = [];
      let length = 0;
      try {
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          length += value.length;
          if (length > 512_000) throw new Error();
          chunks.push(value);
        }
      } finally { await reader.cancel(); }
      result = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    } catch { signal.throwIfAborted(); throw refused(`speech: ${provider} returned an invalid transcript`); }
    if (!result || typeof result !== 'object' || !('text' in result) || typeof result.text !== 'string' || result.text.length > 100_000) throw refused(`speech: ${provider} returned an invalid transcript`);
    judge('working');
    return result.text;
  }
}

export function registerSpeechMethods(core: Core): void {
  core.router.register('speech.status', () => core.speech.status());
  core.router.register('speech.config', () => core.speech.get());
  core.router.register('speech.configure', p => core.speech.configure(p));
  core.router.register('speech.install', p => core.speech.install(p));
  core.router.register('speech.installCancel', () => core.speech.cancelInstall());
  core.router.register('speech.uninstall', p => core.speech.uninstall(p));
  core.router.register('speech.warm', () => core.speech.warm());
  core.router.register('speech.transcribe', (p, ctx) => core.speech.transcribe(ctx.connection.id, p));
  core.router.register('speech.streamStart', (p, ctx) => core.speech.streams.start(ctx.connection.id, p));
  core.router.register('speech.streamChunk', (p, ctx) => core.speech.streams.chunk(ctx.connection.id, p));
  core.router.register('speech.streamFinish', (p, ctx) => core.speech.streams.chunk(ctx.connection.id, p, true));
  core.router.register('speech.cancel', (p, ctx) => { if (!p || typeof p.requestId !== 'string') throw invalidParams('speech.requestId is required'); core.speech.cancel(ctx.connection.id, p.requestId); return { ok: true }; });
}
