import { secureId } from '../secure-id';
/** Voice input: its configuration, the local models, their downloads and a transcription. */
import { RpcErrorCode, SPEECH_CATALOGUE, isSpeechModelId, speechDefaultModel, speechUrlProblem, type SpeechModel, type SpeechStatus } from '@boite/contracts';

import { RpcFailure } from '../client';
import { policyRefusal } from './policy';
import type { FakeContext, FakeMethods } from './context';

/** The fake core runs on a 16 GiB machine, so it starts on the model such a core picks. */
export const FAKE_SPEECH_MODEL = speechDefaultModel(16 * 1024 ** 3);

/** The catalogue as the fake core first holds it, with the default model installed. */
export function fakeSpeechModels(): SpeechModel[] {
  return SPEECH_CATALOGUE.map(entry => ({ id: entry.id, kind: 'catalogue', name: entry.name, bytes: entry.bytes, tier: entry.tier, installed: entry.id === FAKE_SPEECH_MODEL, ...(entry.backend ? { backend: entry.backend } : {}), ...(entry.streaming ? { streaming: true } : {}), ...(entry.legacy ? { legacy: true } : {}) }));
}

/** What a fake link weighs once its server answers: a large-v3-turbo at q8_0. */
const CUSTOM_BYTES = 874188075;
/** One simulated download per fake core, advanced by a timer. */
const downloads = new WeakMap<FakeContext, ReturnType<typeof setInterval>>();
const streams = new WeakMap<FakeContext, { id: string; sequence: number }>();
/** The providers whose saved key the demo's provider refuses: a key with `refused` in it, as a made-up key is at the first dictation. */
const refusedKeys = new WeakMap<FakeContext, Set<'groq' | 'openrouter'>>();

const invalid = (message: string) => new RpcFailure({ code: RpcErrorCode.InvalidParams, message });
const refused = (message: string) => new RpcFailure({ code: RpcErrorCode.Refused, message });

/** A stable id per link, the shape the core gives it. */
function customId(url: string): string {
  let hash = 0xcbf29ce484222325n;
  for (const char of url) hash = BigInt.asUintN(64, (hash ^ BigInt(char.codePointAt(0)!)) * 0x100000001b3n);
  return `custom-${hash.toString(16).padStart(16, '0').slice(0, 12)}`;
}

function snapshot(ctx: FakeContext): SpeechStatus {
  settle(ctx);
  return { ...ctx.speechStatus, models: ctx.speechStatus.models.map(model => ({ ...model })) };
}

/** The ready flags follow the chosen engine and whether its model is here. */
function settle(ctx: FakeContext): void {
  const status = ctx.speechStatus;
  status.localReady = ctx.speech.modelPath !== '' || status.models.some(model => model.id === ctx.speech.model && model.installed);
  status.engine = ctx.speech.engine;
  status.streaming = ctx.speech.engine === 'local' && !ctx.speech.modelPath && ctx.speech.model === 'nemotron-streaming';
  status.previewIntervalMs = ctx.speech.engine === 'api' ? 2500 : ctx.speech.model === 'whistle' ? 1000 : ctx.speech.model === 'cohere-transcribe' ? 3000 : 1500;
  // As the core: a key the provider refused cannot transcribe.
  const usable = (provider: 'groq' | 'openrouter') => (provider === 'groq' ? status.groqKeySet : status.openrouterKeySet) && (provider === 'groq' ? status.groqKeyState : status.openrouterKeyState) !== 'rejected';
  status.ready = ctx.speech.engine === 'local' ? status.localReady : usable(ctx.speech.apiProvider) || (ctx.speech.fallback && usable(ctx.speech.apiProvider === 'groq' ? 'openrouter' : 'groq'));
}

function activate(ctx: FakeContext, id: string): void {
  if (ctx.speech.model !== id || ctx.speech.modelPath) ctx.speechStatus.revision = secureId();
  ctx.speech = { ...ctx.speech, model: id, modelPath: '' };
  settle(ctx);
}

function stopDownload(ctx: FakeContext): void {
  clearInterval(downloads.get(ctx));
  downloads.delete(ctx);
  const status = ctx.speechStatus;
  const id = status.downloading;
  status.installing = false;
  status.downloading = null;
  // A link that never finished leaves no row, as on the core.
  status.models = status.models.filter(model => model.kind !== 'custom' || model.installed || model.id !== id);
}

export function speechMethods(ctx: FakeContext) {
  return {
    'speech.config': async () => ({ ...ctx.speech }),
    'speech.status': async () => snapshot(ctx),
    'speech.configure': async (params) => {
      const p = params;
      // As the core: the admin policy's dictation refuses every engine, or the cloud ones.
      const dictation = ctx.policy.present ? ctx.policy.values.dictation : undefined;
      if (dictation === 'off') throw policyRefusal(ctx, 'dictation');
      if (dictation === 'local' && p.engine === 'api') throw policyRefusal(ctx, 'dictation', 'cloud engines; only local is allowed');
      const model = p.model ?? ctx.speech.model;
      if (!isSpeechModelId(model)) throw invalid(`speech.model must be one of ${SPEECH_CATALOGUE.map(model => model.id).join(', ')} or custom-<12 hex>`);
      if (model !== ctx.speech.model && !ctx.speechStatus.models.some(entry => entry.id === model)) throw invalid(`speech.model: ${model} is not a model on this core; add it from a link first`);
      ctx.speech = { engine: p.engine, language: p.language, apiProvider: p.apiProvider, fallback: p.fallback, executable: p.executable, modelPath: p.modelPath, model };
      const refusing = refusedKeys.get(ctx) ?? new Set();
      refusedKeys.set(ctx, refusing);
      if (p.groqKey !== undefined) { ctx.speechStatus.groqKeySet = !!p.groqKey; ctx.speechStatus.groqKeyState = 'unchecked'; if (p.groqKey.includes('refused')) refusing.add('groq'); else refusing.delete('groq'); }
      if (p.openrouterKey !== undefined) { ctx.speechStatus.openrouterKeySet = !!p.openrouterKey; ctx.speechStatus.openrouterKeyState = 'unchecked'; if (p.openrouterKey.includes('refused')) refusing.add('openrouter'); else refusing.delete('openrouter'); }
      ctx.speechStatus.revision = secureId();
      streams.delete(ctx); ctx.speechRequests.clear();
      settle(ctx);
      return snapshot(ctx);
    },
    'speech.install': async (params) => {
      const status = ctx.speechStatus;
      if (status.installing) throw refused('speech: a download is already running');
      if (params.model !== undefined && params.url !== undefined) throw invalid('speech.install takes either model or url, not both');
      let id: string;
      if (params.url !== undefined) {
        const problem = speechUrlProblem(params.url);
        if (problem) throw invalid(problem);
        const url = new URL(params.url);
        const name = decodeURIComponent(url.pathname.split('/').filter(Boolean).at(-1) ?? '') || url.hostname;
        // A Hugging Face page instead of its file fails the header check, as it does on the core.
        if (url.pathname.includes('/blob/')) {
          status.error = `speech.url: ${name} is a web page, not the file itself (on Hugging Face, use the resolve link); expected a whisper.cpp ggml model such as ggml-base-q5_1.bin`;
          return snapshot(ctx);
        }
        id = customId(params.url);
        if (!status.models.some(model => model.id === id)) status.models.push({ id, kind: 'custom', name, bytes: 0, host: url.hostname, installed: false });
      } else {
        id = params.model ?? ctx.speech.model;
        if (!status.models.some(model => model.id === id)) throw invalid(`speech.model: ${id} is not a model on this core; add it from a link first`);
      }
      const model = status.models.find(entry => entry.id === id)!;
      status.error = null;
      if (model.installed) { activate(ctx, id); return snapshot(ctx); }
      status.installing = true;
      status.downloading = id;
      status.downloadedBytes = 0;
      status.totalBytes = model.kind === 'custom' ? 0 : model.bytes;
      let ticks = 0;
      downloads.set(ctx, setInterval(() => {
        ticks += 1;
        // A link's size is known once its server answers.
        if (model.kind === 'custom' && ticks === 1) { model.bytes = CUSTOM_BYTES; status.totalBytes = CUSTOM_BYTES; }
        status.downloadedBytes = Math.min(status.totalBytes, status.downloadedBytes + Math.ceil(status.totalBytes / 40));
        if (status.totalBytes === 0 || status.downloadedBytes < status.totalBytes) return;
        model.installed = true;
        stopDownload(ctx);
        activate(ctx, id);
      }, 250));
      return snapshot(ctx);
    },
    'speech.installCancel': async () => {
      stopDownload(ctx);
      return snapshot(ctx);
    },
    'speech.uninstall': async (params) => {
      const status = ctx.speechStatus;
      if (params.model === undefined) {
        stopDownload(ctx);
        status.models = status.models.filter(model => model.kind === 'catalogue').map(model => ({ ...model, installed: false }));
      } else {
        if (status.downloading === params.model) stopDownload(ctx);
        status.models = status.models
          .filter(model => model.kind === 'catalogue' || model.id !== params.model)
          .map(model => (model.id === params.model ? { ...model, installed: false } : model));
        if (ctx.speech.model === params.model) {
          const next = status.models.find(model => model.installed)?.id ?? (params.model.startsWith('custom-') ? FAKE_SPEECH_MODEL : params.model);
          if (next !== params.model) activate(ctx, next);
        }
      }
      status.error = null;
      settle(ctx);
      return snapshot(ctx);
    },
    'speech.warm': async () => ({ ok: true }),
    'speech.cancel': async (params) => {
      ctx.speechRequests.delete(params.requestId);
      if (streams.get(ctx)?.id === params.requestId) streams.delete(ctx);
      return { ok: true };
    },
    'speech.streamStart': async (params) => {
      settle(ctx);
      if (params.revision !== ctx.speechStatus.revision) throw refused('Voice settings changed during recording');
      if (!ctx.speechStatus.ready || !ctx.speechStatus.streaming) throw refused('Select and install Nemotron Streaming first');
      if (ctx.speechRequests.size) throw refused('Another transcription is running');
      streams.set(ctx, { id: params.requestId, sequence: 0 });
      ctx.speechRequests.set(params.requestId, Symbol(params.requestId));
      return { ok: true };
    },
    'speech.streamChunk': async (params) => {
      const stream = streams.get(ctx);
      if (params.revision !== ctx.speechStatus.revision || stream?.id !== params.requestId) throw refused('No active stream with this requestId');
      if (params.sequence !== stream.sequence) throw invalid(`speech.sequence must be ${stream.sequence}`);
      stream.sequence++;
      return { text: 'Please add a test for this change.' };
    },
    'speech.streamFinish': async (params) => {
      const stream = streams.get(ctx);
      if (params.revision !== ctx.speechStatus.revision || stream?.id !== params.requestId) throw refused('No active stream with this requestId');
      if (params.sequence !== stream.sequence) throw invalid(`speech.sequence must be ${stream.sequence}`);
      streams.delete(ctx); ctx.speechRequests.delete(params.requestId);
      return { text: 'Please add a test for this change.' };
    },
    'speech.transcribe': async (params) => {
      const p = params;
      const dictation = ctx.policy.present ? ctx.policy.values.dictation : undefined;
      if (dictation === 'off') throw policyRefusal(ctx, 'dictation');
      if (!ctx.speechStatus.ready) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'Configure Voice first' });
      if (dictation === 'local' && ctx.speech.engine === 'api') throw policyRefusal(ctx, 'dictation', `the ${ctx.speech.apiProvider} cloud engine; only local is allowed`);
      if (p.revision !== ctx.speechStatus.revision) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'Voice settings changed during recording; record again with the selected engine' });
      if (ctx.speechRequests.size) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'Another transcription is running; try again shortly' });
      const request = Symbol(p.requestId);
      ctx.speechRequests.set(p.requestId, request);
      await new Promise(resolve => setTimeout(resolve, p.preview ? 120 : 250));
      if (ctx.speechRequests.get(p.requestId) !== request) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'Transcription cancelled' });
      ctx.speechRequests.delete(p.requestId);
      if (ctx.speech.engine === 'api') {
        // As the core: a refused key hands the recording to the other provider when Fallback is on and it has a key.
        const judge = (provider: 'groq' | 'openrouter') => {
          const state = refusedKeys.get(ctx)?.has(provider) ? 'rejected' : 'working';
          if (provider === 'groq') ctx.speechStatus.groqKeyState = state; else ctx.speechStatus.openrouterKeyState = state;
          return state === 'working';
        };
        const provider = ctx.speech.apiProvider;
        const second = provider === 'groq' ? 'openrouter' : 'groq';
        const secondKey = second === 'groq' ? ctx.speechStatus.groqKeySet : ctx.speechStatus.openrouterKeySet;
        const heard = judge(provider) || (ctx.speech.fallback && secondKey && judge(second));
        settle(ctx);
        if (!heard) throw refused(`speech: ${provider} refused the key (HTTP 401); save a working key in Voice settings`);
      }
      const text = 'Please add a test for this change.';
      return ctx.speech.engine === 'local' ? { text, language: ctx.speech.language || p.language || 'english' } : { text };
    },
  } satisfies Partial<FakeMethods>;
}
