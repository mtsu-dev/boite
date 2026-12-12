/**
 * A fake pi in RPC mode over stdio, the counterpart of `codex-server.ts`: it
 * speaks the protocol `docs/rpc.md` of `@earendil-works/pi-coding-agent`
 * describes (the `prompt` and `abort` commands answered by a `response` with the
 * same id, the `message_update` deltas, the `tool_execution_*` events,
 * `message_end` and `agent_settled`, and the `extension_ui_request` an extension
 * dialog sends back to the client) and obeys prompt directives, so the pi driver
 * is proved without the real binary and without a login.
 *
 * Run as `bun <this file>`. `PI_FAKE_LOG` names a file it appends to: one
 * `argv sessionId=<id> sessionDir=<dir> model=<m> provider=<p> thinking=<t>` line per process at start,
 * then one line per command it receives (`prompt`, `abort`), and one
 * `image <mimeType> <byte length>` line per `images` entry a `prompt` command
 * carries. The argv line is what tells a test how many agent processes a warm
 * session did or did not save.
 *
 * The framing is copied from the real mode on purpose: strict JSONL, LF only.
 */
import { appendFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { piArgs, piArgValue } from '../../src/drivers/pi/args.ts';
import { instructionsOf } from './history.ts';

const DIRECTIVE = /\[(agents|background-work|tool|thought|usage|slow|crash|splitcrash|ask|select|input|editor|retry|giveup|deaf|noclear|notify|timeout|compacted|swapped|taken|switch-quick)\]/g;
const CHUNKS = 3;

/**
 * `retry` and `giveup` play pi's own auto-retry after a 529, recovered or not.
 * `deaf` never settles and ignores `abort`, like a pi stuck in a tool that
 * ignores the signal. `noclear` makes `clear_queue` fail. `notify` sends the
 * fire-and-forget UI methods, `timeout` a confirm that pi gives up on after
 * 50 ms, `compacted` an automatic compaction inside the run. `swapped` is the
 * compaction entry Boite's extension appends at a `turn_end`, after an entry
 * of another extension, and `taken` pi's threshold compaction handing over the
 * extension's copy.
 */
type Directive =
  | 'agents'
  | 'background-work'
  | 'tool'
  | 'thought'
  | 'usage'
  | 'slow'
  | 'crash'
  | 'splitcrash'
  | 'ask'
  | 'select'
  | 'input'
  | 'editor'
  | 'retry'
  | 'giveup'
  | 'deaf'
  | 'noclear'
  | 'notify'
  | 'timeout'
  | 'compacted'
  | 'swapped'
  | 'taken'
  | 'switch-quick';

let toolCounter = 0;
let dialogCounter = 0;
/** What `get_state` reports as `isStreaming`: true from the prompt's answer to `agent_settled`, as in pi. */
let streaming = false;
/** Set by `[deaf]`: `abort` gets no answer at all. */
let deaf = false;
/** Set by `[noclear]`: `clear_queue` is refused. */
let noClear = false;
let hangClear = false;
let modelStatePending = false;
let hangStats = false;
/** Like pi, a copy swapped in leaves the context unmeasured until an answer reports usage. */
let unmeasured = false;
const CURRENT_LEVELS = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];
const launchEffort = (() => {
  // As pi's parser: the last valid `--thinking` value, a warning for any other.
  let level: string | undefined;
  for (let i = 0; i < process.argv.length - 1; i++) {
    if (process.argv[i] === '--append-system-prompt') { i++; continue; }
    if (process.argv[i] !== '--thinking') continue;
    const value = process.argv[++i]!;
    if (CURRENT_LEVELS.includes(value)) level = value;
  }
  return level;
})();
const effortDefaults = JSON.parse(process.env['PI_FAKE_EFFORT_DEFAULTS'] ?? '{}') as {
  defaultThinkingLevel?: string;
  modelThinkingLevels?: Record<string, string>;
};
const configuredEffort = (model: {provider: string; id: string}) =>
  effortDefaults.modelThinkingLevels?.[`${model.provider}/${model.id}`] ?? effortDefaults.defaultThinkingLevel;
let lateEffortId: unknown;
let sentEffortAckHook = false;
const heldEffortOutput: Record<string, unknown>[] = [];
let heldEffortWrites = 0;
/** Resolves when an `abort` arrives, for the one directive that waits on it. */
let waitingAbort: (() => void) | null = null;
/**
 * An abort that arrived before the run reached its first await. A real pi knows
 * about the run from the moment it answers the `prompt` command, so one that
 * lands in that window is remembered rather than dropped: the driver sends it
 * the instant the core asks for a stop, which can be before the first event.
 */
let pendingAbort = false;

function awaitAbort(): Promise<void> {
  if (pendingAbort) {
    pendingAbort = false;
    return Promise.resolve();
  }
  return new Promise<void>((resolve) => {
    waitingAbort = resolve;
  });
}

function log(line: string): void {
  const file = process.env['PI_FAKE_LOG'];
  if (file === undefined || file.length === 0) return;
  appendFileSync(file, `${line}\n`, 'utf8');
}

/** What this test's fake processes logged so far, a session's earlier prompts included. */
function loggedLines(): string[] {
  const file = process.env['PI_FAKE_LOG'];
  return file === undefined || file.length === 0 || !existsSync(file) ? [] : readFileSync(file, 'utf8').split('\n');
}

// ---------------------------------------------------------------------------
// What it was launched with
// ---------------------------------------------------------------------------

/** The last value of `name`, read as pi's parser walks the arguments, which pi keeps. */
function flag(name: string): string {
  return piArgValue(process.argv.slice(2), name) ?? '';
}

/** Whether pi reads the switch `name` itself, not as another option's value. */
function has(name: string): boolean {
  return piArgs(process.argv.slice(2)).some(({ words }) => words.length === 1 && words[0] === name);
}

const sessionId = flag('--session-id');
const sessionDir = flag('--session-dir');
const model = flag('--model');
const sideCopy = flag('--session');
const oneShot = has('--no-session') || Boolean(sideCopy);
const sessionFile = sideCopy || (sessionId && join(sessionDir,
  readdirSync(sessionDir).find(name => name.endsWith(`_${sessionId}.jsonl`)) ?? `2026-01-01T00-00-00-000Z_${sessionId}.jsonl`));
const saved = sessionFile && existsSync(sessionFile)
  ? readFileSync(sessionFile, 'utf8').trim().split('\n').flatMap(line => { try { return [JSON.parse(line)]; } catch { return []; } }) : [];
const persistEffort = process.env['PI_FAKE_PERSIST_EFFORT'] === '1';
const savedEffort = persistEffort ? saved.findLast(entry => entry.type === 'thinking_level_change')?.thinkingLevel : undefined;
let leaf: string | null = saved.at(-1)?.id ?? null;
let activePrompt = '';
log(`argv sessionId=${sessionId} sessionDir=${sessionDir} model=${model} provider=${flag('--provider')} thinking=${flag('--thinking')}`);
if (oneShot) log(`one-shot ${JSON.stringify(process.argv.slice(2))}`);
// pi 1.6.1 refuses a `--provider` without a `--model` before it reads a request.
if (flag('--provider') && !model) {
  process.stderr.write(`Error: --provider requires --model (for example: --provider ${flag('--provider')} --model <pattern>)\n`);
  process.exit(1);
}
// `PI_FAKE_EXTENSION_PROVIDER` is a provider an extension registers: pi launched without extensions does not know it.
const extensionProvider = process.env['PI_FAKE_EXTENSION_PROVIDER'];
if (extensionProvider && has('--no-extensions') && (flag('--provider') === extensionProvider || model.startsWith(`${extensionProvider}/`))) {
  process.stderr.write(`Error: Unknown provider "${extensionProvider}". Use --list-models to see available providers/models.\n`);
  process.exit(1);
}
// `PI_FAKE_ONE_SHOT_REFUSAL`: a one-shot warns of a custom model id at startup, as pi does and runs on, then refuses the prompt.
const oneShotRefusal = oneShot && Boolean(process.env['PI_FAKE_ONE_SHOT_REFUSAL']);
if (oneShotRefusal) process.stderr.write(`Warning: Model "${model}" not found for provider "fake-a". Using custom model id.\n`);
for (const { words: [arg, path] } of piArgs(process.argv.slice(2))) {
  if (arg === '--extension' || arg === '-e') log(`extension ${path ?? ''}`);
}
if (process.env['BOITE_COMPACTION'] !== undefined) log(`compaction ${process.env['BOITE_COMPACTION']}`);

// ---------------------------------------------------------------------------
// The transport
// ---------------------------------------------------------------------------

function send(...payloads: unknown[]): void {
  process.stdout.write(payloads.map(payload => `${JSON.stringify(payload)}\n`).join(''));
}

/** The dialog answers a client sends back, keyed by the id the request carried. */
const dialogs = new Map<string, (answer: Record<string, unknown>) => void>();

function askDialog(method: string, extra: Record<string, unknown>): Promise<Record<string, unknown>> {
  dialogCounter += 1;
  const id = `ui-${dialogCounter}`;
  return new Promise<Record<string, unknown>>((resolve) => {
    dialogs.set(id, resolve);
    send({ type: 'extension_ui_request', id, method, ...extra });
  });
}

// ---------------------------------------------------------------------------
// The protocol
// ---------------------------------------------------------------------------

function textOf(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function directivesOf(text: string): Directive[] {
  text = instructionsOf(text);
  DIRECTIVE.lastIndex = 0;
  const found: Directive[] = [];
  for (let match = DIRECTIVE.exec(text); match !== null; match = DIRECTIVE.exec(text)) {
    found.push(match[1] as Directive);
  }
  return found;
}

function plainOf(text: string): string {
  return text.replace(DIRECTIVE, '');
}

function chunksOf(text: string): string[] {
  const size = Math.ceil(text.length / CHUNKS);
  const chunks: string[] = [];
  for (let at = 0; at < text.length; at += size) chunks.push(text.slice(at, at + size));
  return chunks;
}

function usageBlock(): Record<string, unknown> {
  return {
    input: 8,
    output: 4,
    cacheRead: 2,
    cacheWrite: 1,
    totalTokens: 15,
    cost: { input: 0.01, output: 0.02, cacheRead: 0, cacheWrite: 0, total: 0.03 },
  };
}

function zeroUsage(): Record<string, unknown> {
  return {
    input: 0,
    output: 0,
    cacheRead: 0,
    cacheWrite: 0,
    totalTokens: 0,
    cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
  };
}

// ---------------------------------------------------------------------------
// What the probe asks: the models and the thinking levels
// ---------------------------------------------------------------------------

/**
 * Three models across two providers, shaped like `Model` of
 * `@earendil-works/pi-ai`: one that maps the two opt-in levels, one that maps
 * neither, and one without reasoning at all, whose only level is `off`.
 */
const MODELS = [
  {
    id: 'smart',
    name: 'Fake Smart',
    api: 'fake',
    provider: 'fake-a',
    baseUrl: 'https://example.invalid',
    reasoning: true,
    input: ['text', 'image'],
    contextWindow: 200000,
    maxTokens: 64000,
    thinkingLevelMap: { xhigh: 'xhigh', max: 'max' },
  },
  {
    id: 'quick',
    name: 'Fake Quick',
    api: 'fake',
    provider: 'fake-a',
    baseUrl: 'https://example.invalid',
    reasoning: true,
    contextWindow: 200000,
    maxTokens: 64000,
  },
  {
    id: 'plain',
    name: 'Fake Plain',
    api: 'fake',
    provider: 'fake-b',
    baseUrl: 'https://example.invalid',
    reasoning: false,
    input: ['text'],
    contextWindow: 32000,
    maxTokens: 8000,
  },
];

// A virtual model as pi lists it: a router that answers through the others.
if (process.env['PI_FAKE_VIRTUAL']) MODELS.push({ ...MODELS[0]!, id: 'router', name: 'Fake Router', api: 'pi-virtual' });
// Ids that end like a thinking level: a text-only one pi matches literally first, and one that reads images
// which `fake-b/plain:low` matches in part before pi drops `:low`.
if (process.env['PI_FAKE_LITERAL']) {
  MODELS.push({ ...MODELS[2]!, provider: 'fake-a', id: 'smart:high', name: 'Fake Smart High' });
  MODELS.push({ ...MODELS[0]!, provider: 'fake-b', id: 'plain:low-plus', name: 'Fake Plain Low Plus' });
  // A provider id may hold a `/`: both spell `fake-a/team/base`, which pi reads as `base` on `fake-a/team`.
  MODELS.push({ ...MODELS[0]!, provider: 'fake-a', id: 'team/base', name: 'Fake Team Base' });
  if (!process.env['PI_FAKE_NO_TEAM']) MODELS.push({ ...MODELS[2]!, provider: 'fake-a/team', id: 'base', name: 'Fake Base', reasoning: true });
}
if (process.env['PI_FAKE_PARTIAL_SUFFIX']) MODELS.push({ ...MODELS[0]!, id: 'smart:high-preview', name: 'Fake Smart Preview' });
// A model loaded in a running conversation can have a narrower scale than the catalog probe saw.
const clampLow = !oneShot && process.env['PI_FAKE_EFFORT_ACK_ORDER']?.startsWith('clamped');
if (clampLow) {
  Object.assign(MODELS[0]!.thinkingLevelMap!, { low: null });
}
if (!oneShot && process.env['PI_FAKE_EFFORT_ACK_ORDER'] === 'model-first-clamped') {
  Object.assign(MODELS[1]!, { thinkingLevelMap: { low: null } });
}
const textOnlySmart = !oneShot && process.env['PI_FAKE_TEXT_ONLY_SMART'] === '1';
if (textOnlySmart) {
  // Keep the choices Boite probed, then give the conversation's two models different bounds.
  MODELS[0]!.reasoning = false;
  Object.assign(MODELS[1]!, { thinkingLevelMap: { low: null } });
}
// The catalog keeps `base` on `fake-a/team` for the text `fake-a/team/base`: a scope's `team/base` is then on
// `fake-a` or on `fake-b`, which only pi picks.
if (process.env['PI_FAKE_SHADOW']) MODELS.push({ ...MODELS[2]!, provider: 'fake-b', id: 'team/base', name: 'Fake Other Base' });
// `PI_FAKE_SPARE`: another model of `fake-b`, which a profile can pin beside the thread's.
if (process.env['PI_FAKE_SPARE']) MODELS.push({ ...MODELS[2]!, id: 'spare', name: 'Fake Spare' });
// `fake-b/plain` gains images, as a `models.json` edited after a launch gives them.
if (process.env['PI_FAKE_PLAIN_IMAGES']) MODELS[2]!.input = ['text', 'image'];
// `PI_FAKE_CASE`: `fake-b/Plain` reads images but does not reason and sits before `fake-b/plain`, which reasons, and
// `--model` matches without regard to case, as pi 1.6.1's resolver: `fake-b/plain` launches on `Plain`. Levels are
// bounded to the model, as pi does. `PI_FAKE_CASE=only` lists `Plain` alone, as a `models.json` edited since a probe.
const caseless = Boolean(process.env['PI_FAKE_CASE']);
if (caseless) {
  const at = MODELS.findIndex(entry => entry.provider === 'fake-b' && entry.id === 'plain');
  MODELS[at]!.reasoning = true;
  MODELS.splice(at, process.env['PI_FAKE_CASE'] === 'only' ? 1 : 0, { ...MODELS[0]!, provider: 'fake-b', id: 'Plain', name: 'Fake Plain Vision', reasoning: process.env['PI_FAKE_CASE'] === 'reasoning' });
}
// `PI_FAKE_GONE=<provider>/<id>`: that model is no longer listed, and pi runs `--model` naming it as a custom model of
// that id with another model's capabilities, as pi 1.6.1 does for an id its provider does not list: `PI_FAKE_GONE_AS`'s,
// else the first model's.
const gone = process.env['PI_FAKE_GONE'] ?? '';
const goneLike = MODELS.find(model => model.id === process.env['PI_FAKE_GONE_AS']) ?? MODELS[0]!;
if (gone) MODELS.splice(MODELS.findIndex(entry => `${entry.provider}/${entry.id}` === gone), 1);
/** A level as pi bounds it to the model it runs. */
function bounded(level: string): string {
  if ((caseless || textOnlySmart) && running.reasoning === false) return 'off';
  const levels = running.thinkingLevelMap;
  return level === 'low' && levels && 'low' in levels && levels.low === null ? 'medium' : level;
}
/** The model the session is on, which is the one pi reports as current. */
const CURRENT = MODELS.find(model => model.id === process.env['PI_FAKE_CURRENT']) ?? MODELS[0]!;
function resolveFakeModel({ cliModel, cliProvider }: { cliModel: string; cliProvider?: string }): {
  model?: typeof MODELS[number]; reference: string; thinkingLevel?: string;
} {
  const reference = cliModel.trim();
  const normalize = (text: string) => caseless ? text.toLowerCase() : text;
  const text = normalize(reference);
  const pool = MODELS.filter(entry => !cliProvider || entry.provider === cliProvider).sort((a, b) => b.provider.length - a.provider.length);
  const name = (entry: typeof MODELS[number]) => normalize(text.includes('/') ? `${entry.provider}/${entry.id}` : entry.id);
  const exact = pool.find(entry => name(entry) === text);
  // A colon-bearing partial match takes precedence over interpreting its suffix.
  const partial = exact ?? (text.includes(':') ? pool.find(entry => name(entry).startsWith(text)) : undefined);
  if (partial) return { model: partial, reference };
  const colon = text.lastIndexOf(':');
  const suffix = reference.slice(colon + 1);
  if (colon < 0 || !CURRENT_LEVELS.includes(suffix)) return { reference };
  return { ...resolveFakeModel({ cliModel: reference.slice(0, colon), cliProvider }), thinkingLevel: suffix };
}

const launchModel = resolveFakeModel({ cliModel: model, cliProvider: flag('--provider') });
/** What `get_state` reports: the selected pair, a custom model, or the account's current model. */
let running = launchModel.model ?? CURRENT;
if (gone && launchModel.reference === gone && !launchModel.model) {
  const [provider, id] = [gone.slice(0, gone.indexOf('/')), gone.slice(gone.indexOf('/') + 1)];
  running = { ...goneLike, provider, id, name: id };
}
/** Pi reports the effective effort after CLI, model and account defaults are resolved. */
let thinkingLevel = bounded(launchEffort ?? launchModel.thinkingLevel ?? savedEffort ?? configuredEffort(running) ?? 'medium');
const pendingEfforts: string[] = [];
if (persistEffort && savedEffort === undefined) pendingEfforts.push(thinkingLevel);

function recordEffort(level: string, emit: (event: Record<string, unknown>) => void = send): void {
  if (level === thinkingLevel) return;
  if (persistEffort) pendingEfforts.push(level);
  thinkingLevel = level;
  emit({ type: 'thinking_level_changed', level });
}
/** `--model provider/id[:level]` without its level, or the current model. */
const answering = launchModel.model ? `${running.provider}/${running.id}` : launchModel.reference || `${CURRENT.provider}/${CURRENT.id}`;

const effortHooks = new Map<string, (event: Record<string, unknown>, ctx: Record<string, unknown>) => void>();
const effortExtension = piArgs(process.argv.slice(2)).find(({ words: [name, path] }) =>
  (name === '--extension' || name === '-e') && path?.endsWith('pi-effort-default.mjs'))?.words[1];
if (effortExtension) {
  // The real Pi loader maps the entrypoint's SDK import. Supply this peer's own resolver to the shared module.
  const { install: installEffort } = await import(pathToFileURL(join(dirname(effortExtension), 'pi-effort-run.mjs')).href);
  installEffort({
    on: (name: string, hook: Parameters<typeof effortHooks.set>[1]) => effortHooks.set(name, hook),
    getSettings: () => effortDefaults,
    getThinkingLevel: () => thinkingLevel,
    setThinkingLevel: (level: string) => {
      recordEffort(bounded(level));
      log(`startup native effort ${thinkingLevel}`);
    },
  }, resolveFakeModel);
}
function emitEffortHook(name: string, event: Record<string, unknown>, emit: (message: Record<string, unknown>) => void = send): void {
  effortHooks.get(name)?.(event, { model: running, modelRegistry: { getAll: () => MODELS, hasConfiguredAuth: () => true }, ui: {
    setStatus: (statusKey: string, statusText: string) => emit({ type: 'extension_ui_request', method: 'setStatus', statusKey, statusText }),
  } });
}
emitEffortHook('session_start', { reason: 'startup' });
const startupEffort = process.env['PI_FAKE_STARTUP_EFFORT'];
const startupEffortFrom = process.env['PI_FAKE_STARTUP_EFFORT_FROM'];
if (startupEffort && savedEffort !== undefined && (startupEffortFrom === undefined || startupEffortFrom === thinkingLevel)) {
  recordEffort(bounded(startupEffort));
  log(`startup hook effort ${thinkingLevel}`);
}

function selectModel(found: typeof running, emit: (message: Record<string, unknown>) => void = send): void {
  const changed = running.provider !== found.provider || running.id !== found.id;
  running = found;
  recordEffort(bounded(configuredEffort(found) ?? (process.env['PI_FAKE_INHERIT_EFFORT'] === '1' ? thinkingLevel : 'medium')), emit);
  if (changed) {
    emitEffortHook('model_select', { model: running }, emit);
    const laterHook = process.env['PI_FAKE_AFTER_MODEL_EFFORT'];
    if (laterHook) {
      recordEffort(bounded(laterHook), emit);
      log(`later hook effort ${thinkingLevel}`);
    }
  }
}

function replyThenSelectQuick(response: Record<string, unknown>): void {
  const batch = [response];
  selectModel(MODELS[1]!, record => { batch.push(record); });
  log(`${response['command']} then model_select fake-a/quick`);
  send(...batch);
}

function assistantMessage(stopReason: string, usage: Record<string, unknown>): Record<string, unknown> {
  return {
    role: 'assistant',
    content: [],
    api: 'fake',
    // As pi records it: the provider and id of the model that answered.
    provider: answering.slice(0, answering.indexOf('/')),
    model: answering.slice(answering.indexOf('/') + 1),
    usage,
    stopReason,
    timestamp: Date.now(),
  };
}

/** The end of a run as pi writes it: `turn_end`, `agent_end` with nothing left to retry, `agent_settled`. */
function endRun(message: Record<string, unknown>): void {
  if (sessionFile) {
    const timestamp = new Date().toISOString();
    if (!existsSync(sessionFile)) writeFileSync(sessionFile, `${JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd: process.cwd(), timestamp })}\n`);
    for (const level of pendingEfforts.splice(0)) {
      const id = crypto.randomUUID();
      appendFileSync(sessionFile, `${JSON.stringify({ type: 'thinking_level_change', id, parentId: leaf, timestamp, thinkingLevel: level })}\n`);
      leaf = id;
    }
    for (const entry of [{ role: 'user', content: activePrompt }, message]) {
      const id = crypto.randomUUID();
      appendFileSync(sessionFile, `${JSON.stringify({ type: 'message', id, parentId: leaf, timestamp, message: entry })}\n`);
      leaf = id;
    }
  }
  send({ type: 'turn_end', message, toolResults: [] });
  send({ type: 'agent_end', messages: [message], willRetry: false });
  streaming = false;
  if (activePrompt.includes('[end-effort-high]')) {
    recordEffort('high');
    log(`end hook effort ${thinkingLevel}`);
  }
  send({ type: 'agent_settled' });
}

/**
 * pi's auto-retry after a 529, in the order `agent-session.js` writes it: the
 * failed message, `agent_end` that will retry, `auto_retry_start`, then the
 * next attempt inside the same run and `auto_retry_end` once it is known.
 */
async function runRetry(giveUp: boolean): Promise<void> {
  send({ type: 'agent_start' });
  const failed = { ...assistantMessage('error', zeroUsage()), errorMessage: '529 overloaded' };
  send({ type: 'message_end', message: failed });
  send({ type: 'turn_end', message: failed, toolResults: [] });
  send({ type: 'agent_end', messages: [failed], willRetry: true });
  send({ type: 'auto_retry_start', attempt: 1, maxAttempts: 3, delayMs: 10, errorMessage: '529 overloaded' });
  await new Promise<void>((resolve) => {
    setTimeout(resolve, 10);
  });
  send({ type: 'agent_start' });
  if (giveUp) {
    const again = { ...assistantMessage('error', zeroUsage()), errorMessage: '529 overloaded' };
    send({ type: 'message_end', message: again });
    send({ type: 'auto_retry_end', success: false, attempt: 3, finalError: '529 overloaded after 3 attempts' });
    endRun(again);
    return;
  }
  send({ type: 'message_start', message: assistantMessage('pending', zeroUsage()) });
  send({
    type: 'message_update',
    usage: zeroUsage(),
    assistantMessageEvent: { type: 'text_delta', contentIndex: 0, delta: 'recovered answer' },
  });
  const answer = assistantMessage('stop', zeroUsage());
  send({ type: 'message_end', message: answer });
  send({ type: 'auto_retry_end', success: true, attempt: 2 });
  endRun(answer);
}

async function runPrompt(text: string): Promise<void> {
  activePrompt = text;
  const directives = oneShot ? [] : directivesOf(text);
  if (directives.includes('retry') || directives.includes('giveup')) {
    await runRetry(directives.includes('giveup'));
    return;
  }

  send({ type: 'agent_start' });
  send({ type: 'turn_start' });
  send({ type: 'message_start', message: assistantMessage('pending', zeroUsage()) });

  const say = (chunk: string): void => {
    send({
      type: 'message_update',
      usage: zeroUsage(),
      assistantMessageEvent: { type: 'text_delta', contentIndex: 0, delta: chunk },
    });
  };

  // A real agent reasons before it answers, so the thinking deltas go first.
  for (const directive of directives) {
    if (directive !== 'thought') continue;
    send({
      type: 'message_update',
      usage: zeroUsage(),
      assistantMessageEvent: { type: 'thinking_delta', contentIndex: 0, delta: 'thinking about it' },
    });
  }

  // `[write <path>] <text>` and `[remove <path>]`: the turn writes or deletes that file under its folder, as an agent's
  // edit would.
  const write = /^\[write ([^\]]+)\] ([\s\S]*)$/.exec(text);
  if (write) {
    mkdirSync(dirname(join(process.cwd(), write[1]!)), { recursive: true });
    writeFileSync(join(process.cwd(), write[1]!), write[2]!);
  }
  const remove = /^\[remove ([^\]]+)\]$/.exec(text);
  if (remove) rmSync(join(process.cwd(), remove[1]!));
  const history = saved.flatMap(entry => entry.message?.role === 'user' ? [entry.message.content] : []).join(', ');
  if (sideCopy) log(`side prompt ${JSON.stringify(text)}`);
  const answer = sideCopy || text === '[read-session]' ? `Native context: ${history}`
    : oneShot && text.startsWith('Title the user') ? '{"title":"Name the feature","needsRefinement":false}' : plainOf(text);
  for (const chunk of chunksOf(answer)) say(chunk);

  let usage = zeroUsage();
  let stopReason = 'stop';

  for (const directive of directives) {
    switch (directive) {
      case 'background-work': {
        for (const [id, description] of [['ended', 'Already reviewed'], ['running', 'Review the async parser']] as const) {
          send({ type: 'tool_execution_start', toolCallId: id, toolName: 'Agent', args: { description, run_in_background: true } });
          send({ type: 'tool_execution_end', toolCallId: id, toolName: 'Agent', isError: false, result: { content: [], details: { status: 'background', agentId: id } } });
        }
        send({ type: 'message_start', message: { role: 'custom', customType: 'subagent-notification', content: 'Already reviewed', details: { id: 'ended', status: 'completed' } } });
        break;
      }
      case 'switch-quick': {
        selectModel(MODELS.find(model => model.provider === 'fake-a' && model.id === 'quick')!);
        break;
      }
      case 'agents': {
        send({ type: 'tool_execution_start', toolCallId: 'native-pi', toolName: 'subagent', args: { agent: 'reviewer', task: 'Review parser boundaries' } });
        send({ type: 'tool_execution_end', toolCallId: 'native-pi', toolName: 'subagent', result: { content: [{ type: 'text', text: 'Parser checked' }], details: {} }, isError: false });
        break;
      }
      case 'tool': {
        toolCounter += 1;
        const toolCallId = `call-${toolCounter}`;
        send({ type: 'tool_execution_start', toolCallId, toolName: 'bash', args: { command: 'echo hello' } });
        send({
          type: 'tool_execution_end',
          toolCallId,
          toolName: 'bash',
          result: { content: [{ type: 'text', text: 'ok' }], details: {} },
          isError: false,
        });
        break;
      }
      case 'select':
      case 'input':
      case 'editor':
      case 'ask': {
        const answer = await askDialog(directive === 'ask' ? 'confirm' : directive, {
          title: 'Do the thing?',
          message: 'the fake extension is asking',
          options: ['First choice', 'Second choice'],
          prefill: 'existing text',
        });
        say(answer['cancelled'] === true ? 'dialog cancelled' : directive === 'ask' ? 'dialog answered' : textOf(answer['value']));
        break;
      }
      case 'usage':
        usage = usageBlock();
        break;
      case 'slow':
        log('waiting for abort');
        await awaitAbort();
        waitingAbort = null;
        stopReason = 'aborted';
        break;
      case 'crash':
        process.stderr.write('boom\n');
        setTimeout(() => {
          process.exit(3);
        }, 20);
        // The exit is what the client sees; this promise never settles.
        await new Promise<void>(() => undefined);
        break;
      case 'splitcrash':
        // One stderr line written in two chunks, as a pipe may hand it over.
        process.stderr.write('half of a ');
        setTimeout(() => {
          process.stderr.write('line\n');
          setTimeout(() => process.exit(3), 20);
        }, 30);
        await new Promise<void>(() => undefined);
        break;
      case 'deaf':
        log('waiting forever');
        await new Promise<void>(() => undefined);
        break;
      case 'notify':
        dialogCounter += 1;
        send({ type: 'extension_ui_request', id: `n-${dialogCounter}`, method: 'notify', message: 'heads up', notifyType: 'warning' });
        send({ type: 'extension_ui_request', id: `s-${dialogCounter}`, method: 'setStatus', statusKey: 'fake', statusText: 'busy' });
        send({ type: 'extension_ui_request', id: `w-${dialogCounter}`, method: 'setWidget', widgetKey: 'fake', widgetLines: ['one'] });
        send({ type: 'extension_ui_request', id: `t-${dialogCounter}`, method: 'setTitle', title: 'fake' });
        send({ type: 'extension_ui_request', id: `e-${dialogCounter}`, method: 'set_editor_text', text: 'draft' });
        send({ type: 'extension_ui_request', id: `x-${dialogCounter}`, method: 'notify', message: 'it broke', notifyType: 'error' });
        break;
      case 'timeout': {
        // pi resolves a dialog with a timeout by itself and goes on.
        const pending = askDialog('confirm', { title: 'Hurry?', message: 'pi waits 50 ms', timeout: 50 });
        const id = `ui-${dialogCounter}`;
        const answer = await Promise.race([
          pending,
          new Promise<null>((resolve) => {
            setTimeout(() => {
              resolve(null);
            }, 50);
          }),
        ]);
        if (answer === null) {
          dialogs.delete(id);
          log('dialog timed out');
          say('dialog timed out');
        }
        break;
      }
      case 'compacted':
        send({ type: 'compaction_start', reason: 'threshold' });
        send({
          type: 'compaction_end',
          reason: 'threshold',
          result: {
            summary: 'earlier work',
            firstKeptEntryId: 'm-2',
            tokensBefore: 180000,
            estimatedTokensAfter: 30000,
            usage: usageBlock(),
            details: {},
          },
          aborted: false,
          willRetry: false,
        });
        break;
      case 'swapped':
        send({ type: 'entry_appended', entry: { type: 'custom', id: 'c-1', customType: 'other', data: {} } });
        send({ type: 'entry_appended', entry: { type: 'compaction', id: 'k-1', summary: 'earlier work', firstKeptEntryId: 'm-3', tokensBefore: 100000,
          details: { readFiles: [], modifiedFiles: [], boiteBackground: true }, usage: usageBlock(), fromHook: true } });
        unmeasured = true;
        break;
      case 'taken':
        send({ type: 'compaction_start', reason: 'threshold' });
        send({ type: 'compaction_end', reason: 'threshold', aborted: false, willRetry: false,
          result: { summary: 'earlier work', firstKeptEntryId: 'm-3', tokensBefore: 170000, estimatedTokensAfter: 40000, usage: usageBlock(), details: { boiteBackground: true } } });
        break;
      case 'retry':
      case 'giveup':
      case 'noclear':
      case 'thought':
        // Handled before the run or when the prompt arrived.
        break;
    }
  }

  const message = { ...assistantMessage(stopReason, usage), content: [{ type: 'text', text: answer }] };
  if (JSON.stringify(usage) !== JSON.stringify(zeroUsage())) unmeasured = false;
  send({ type: 'message_end', message });
  endRun(message);
}

function handle(message: Record<string, unknown>): void {
  const type = textOf(message['type']);
  const id = message['id'];

  if (type === 'extension_ui_response') {
    const resolve = dialogs.get(textOf(id));
    if (resolve !== undefined) {
      dialogs.delete(textOf(id));
      resolve(message);
    } else {
      // An answer to something nothing waits on: a notice, or a dialog pi gave up on.
      log(`ui-response ${textOf(id)}`);
    }
    return;
  }

  log(type);
  // A pi that keeps its pipes open without answering a command, once the file `PI_FAKE_SILENT` names holds its name.
  const silent = process.env['PI_FAKE_SILENT'];
  if (silent && existsSync(silent) && readFileSync(silent, 'utf8').trim() === type) {
    if (type === 'set_thinking_level') {
      recordEffort(bounded(textOf(message['level'])));
      lateEffortId = id;
      log(`unanswered effort ${thinkingLevel}`);
    }
    log(`${type} unanswered`);
    return;
  }
  // `PI_FAKE_END_ON_STATE` names a file: once it exists, a `get_state` asked while the run waits ends that run first.
  const endOnState = process.env['PI_FAKE_END_ON_STATE'];
  if (type === 'get_state' && endOnState && existsSync(endOnState) && waitingAbort) { const end = waitingAbort; waitingAbort = null; end(); }
  switch (type) {
    case 'compact': {
      // pi's own refusal when no entry is old enough to summarize: a test marks such a session with a `[small]` prompt.
      if (loggedLines().includes('small-session')) {
        send({ id, type: 'response', command: 'compact', success: false, error: 'Nothing to compact (session too small)' });
        return;
      }
      // pi's refusal when the last entry is already a summary: a marker beside the log lasts until the next prompt.
      const summarized = process.env['PI_FAKE_LOG'] ? `${process.env['PI_FAKE_LOG']}.compacted` : null;
      if (summarized !== null && existsSync(summarized)) {
        send({ id, type: 'response', command: 'compact', success: false, error: 'Already compacted' });
        return;
      }
      if (summarized !== null) writeFileSync(summarized, '');
      send({ id, type: 'response', command: 'compact', success: true, data: { tokensBefore: 150000, summary: 'remember this', firstKeptEntryId: 'm-1' } });
      return;
    }
    case 'clear_queue': {
      if (hangClear) return;
      if (noClear) {
        send({ id, type: 'response', command: 'clear_queue', success: false, error: 'the fake queue is locked' });
        return;
      }
      send({ id, type: 'response', command: 'clear_queue', success: true, data: { steering: [], followUp: [] } });
      return;
    }
    case 'set_model': {
      log(`model ${textOf(message['provider'])} ${textOf(message['modelId'])}`);
      const found = MODELS.find((entry) => entry.provider === message['provider'] && entry.id === message['modelId']);
      if (found === undefined) {
        send({ id, type: 'response', command: 'set_model', success: false, error: `Model not found: ${textOf(message['provider'])}/${textOf(message['modelId'])}` });
        return;
      }
      selectModel(found);
      modelStatePending = !oneShot;
      const response = { id, type: 'response', command: 'set_model', success: true, data: found };
      if (!oneShot && process.env['PI_FAKE_LATE_MODEL_REPORT'] === 'set_model') replyThenSelectQuick(response);
      else send(response);
      return;
    }
    case 'set_thinking_level': {
      const level = textOf(message['level']);
      if (level === process.env['PI_FAKE_REFUSE_EFFORT']) {
        log(`refused effort ${level}`);
        send({ id, type: 'response', command: type, success: false, error: `synthetic ${level} effort refusal` });
        return;
      }
      const order = process.env['PI_FAKE_EFFORT_ACK_ORDER'];
      const ack = { id, type: 'response', command: type, success: true };
      if (order === 'live-clear-split' && level === 'medium' && !sentEffortAckHook) {
        lateEffortId = id;
        log('held effort medium');
        return;
      }
      if (order?.startsWith('live-clear') && level === 'off' && !sentEffortAckHook) {
        sentEffortAckHook = true;
        if (lateEffortId !== undefined) recordEffort('medium');
        recordEffort('xhigh');
        log('native effort xhigh');
        if (lateEffortId !== undefined) {
          send({ ...ack, id: lateEffortId });
          lateEffortId = undefined;
          log('late effort reply');
        }
      }
      const longBatch = order?.startsWith('clamped-coalesced-');
      const coalesced = order === 'coalesced' || longBatch;
      const batchSize = longBatch ? 4 : order === 'chain' ? 3 : 2;
      const warming = longBatch && heldEffortWrites === 0 && level === 'high';
      if ((coalesced || order === 'superseded' || order === 'crossed' || order === 'chain' || order === 'clamped-noop') && !sentEffortAckHook && !warming) {
        heldEffortWrites += 1;
        const refused = order === 'clamped-coalesced-missing-refusal' && heldEffortWrites <= 2;
        if (!refused) recordEffort(bounded(level), event => heldEffortOutput.push(event));
        if (order === 'clamped-coalesced-native' && heldEffortWrites === 2) {
          recordEffort('xhigh', event => heldEffortOutput.push(event));
          log('native effort xhigh');
        }
        if ((order === 'crossed' || order === 'clamped-noop') && heldEffortWrites === 1) recordEffort('medium', event => heldEffortOutput.push(event));
        if (order === 'chain' && heldEffortWrites === 2) recordEffort('minimal', event => heldEffortOutput.push(event));
        if (!refused) heldEffortOutput.push(ack);
        else if (heldEffortWrites === 2) heldEffortOutput.push({ ...ack, success: false, error: 'synthetic effort refusal' });
        if (heldEffortWrites < batchSize) log(`held effort output ${level}`);
        else {
          sentEffortAckHook = true;
          log(`level ${thinkingLevel}`);
          const batch = heldEffortOutput.splice(0);
          // Real Pi emits both changes before either reply if the input lines arrive together.
          if (coalesced) send(...batch.filter(item => item['type'] !== 'response'), ...batch.filter(item => item['type'] === 'response'));
          else send(...batch);
        }
        return;
      }
      if ((order === 'ack-first' || order === 'event-first' || order === 'hook-first' || order === 'clamped') && level === 'low' && !sentEffortAckHook) {
        sentEffortAckHook = true;
        const events: Record<string, unknown>[] = [];
        const hookFirst = order === 'hook-first' || order === 'clamped';
        if (hookFirst) recordEffort('high', event => events.push(event));
        recordEffort(bounded(level), event => events.push(event));
        if (order === 'ack-first') events.push(ack);
        if (!hookFirst) recordEffort('high', event => events.push(event));
        if (order !== 'ack-first') events.push(ack);
        log('effort ACK hook high');
        send(...events);
        return;
      }
      if (order?.startsWith('model-first') && !sentEffortAckHook) {
        sentEffortAckHook = true;
        const events: Record<string, unknown>[] = [];
        const emit = (event: Record<string, unknown>) => { events.push(event); };
        selectModel(MODELS[1]!, emit);
        log(`model_select fake-a/quick before effort ${level}`);
        recordEffort(bounded(level), emit);
        log(`level ${thinkingLevel}`);
        send(...events, ack);
        return;
      }
      recordEffort(bounded(level));
      log(`level ${thinkingLevel}`);
      const answer = (): void => {
        send(ack);
        if (lateEffortId !== undefined) {
          send({ id: lateEffortId, type: 'response', command: 'set_thinking_level', success: true });
          lateEffortId = undefined;
          log('late effort reply');
        }
      };
      const delay = Number(process.env['PI_FAKE_SLOW_EFFORT'] ?? 0);
      if (delay > 0) setTimeout(answer, delay);
      else answer();
      return;
    }
    case 'get_session_stats': {
      if (hangStats) return;
      send({
        id,
        type: 'response',
        command: 'get_session_stats',
        success: true,
        data: { sessionId, sessionFile, contextUsage: unmeasured ? { tokens: null, contextWindow: 200000, percent: null } : { tokens: 4321, contextWindow: 200000, percent: 2.16 } },
      });
      return;
    }
    case 'steer': {
      if (!waitingAbort) { log('steer without a run'); send({ id, type: 'response', command: 'steer', success: false, error: 'no active turn' }); return; }
      log(`steering ${textOf(message['message'])}`);
      if (Array.isArray(message['images'])) for (const image of message['images']) log(`steer-image ${image.mimeType} ${image.data.length}`);
      const response = { id, type: 'response', command: 'steer', success: true };
      if (textOf(message['message']).includes('[steer-delta]')) {
        const delta = { type: 'message_update', usage: zeroUsage(), assistantMessageEvent: { type: 'text_delta', contentIndex: 0, delta: 'Steer answered' } };
        process.stdout.write(`${JSON.stringify(response)}\n${JSON.stringify(delta)}\n`);
      } else send(response);
      return;
    }
    case 'prompt': {
      const text = textOf(message['message']);
      const readEffort = text.includes('[read-effort]');
      if (readEffort) log(`prompt effort ${thinkingLevel}`);
      if (readEffort || caseless || gone) log(`prompt on ${running.provider}/${running.id} ${thinkingLevel}${oneShot ? ' one-shot' : ''}`);
      const images = message['images'];
      if (Array.isArray(images)) {
        for (const image of images) {
          const entry = image as Record<string, unknown>;
          log(`image ${textOf(entry['mimeType'])} ${textOf(entry['data']).length}`);
        }
      }
      if (oneShotRefusal) {
        send({ id, type: 'response', command: 'prompt', success: false, error: 'No API key found for fake-a' });
        return;
      }
      if (text.includes('[small]')) log('small-session');
      if (process.env['PI_FAKE_LOG']) rmSync(`${process.env['PI_FAKE_LOG']}.compacted`, { force: true });
      const instructions = oneShot ? '' : instructionsOf(text);
      if (instructions.includes('[lingering-tool]')) {
        const tool = Bun.spawn([process.execPath, '-e', 'setTimeout(() => {}, 15_000)'], { stdin: 'ignore', stdout: 'ignore', stderr: 'ignore' });
        tool.unref();
        log(`lingering tool ${tool.pid}`);
      }
      if (!oneShot && text.trimStart().startsWith('/fake-report')) {
        // An extension command: pi runs it, answers the prompt and starts no run,
        // so no event and no `agent_settled` follow.
        send({ id, type: 'response', command: 'prompt', success: true, data: { disposition: 'handled' } });
        log('extension command handled');
        return;
      }
      if (instructions.includes('[preflight]')) {
        // A preflight that never ends (a before_agent_start handler, an auth
        // check on a dead network): real pi holds the prompt's answer until it
        // is over, and stays idle, so it still answers `abort` and `get_state`.
        log('preflight never ends');
        return;
      }
      streaming = true;
      deaf = instructions.includes('[deaf]');
      noClear = instructions.includes('[noclear]');
      hangClear = instructions.includes('[hang-clear]');
      hangStats = instructions.includes('[hang-stats]');
      send({ id, type: 'response', command: 'prompt', success: true });
      // After the response is written, never before: the real mode answers the
      // command and streams the run afterwards.
      setTimeout(() => {
        void runPrompt(text);
      }, 0);
      return;
    }
    case 'get_state': {
      const afterModel = modelStatePending;
      modelStatePending = false;
      if (afterModel && process.env['PI_FAKE_SILENT_MODEL_STATE'] === '1') {
        log('model state unanswered');
        const laterEffort = process.env['PI_FAKE_DURING_MODEL_STATE_EFFORT'];
        if (laterEffort) setTimeout(() => {
          recordEffort(bounded(laterEffort));
          log(`effort during state read ${thinkingLevel}`);
        }, 25);
        return;
      }
      // `PI_FAKE_STATE_REMOVES` names a file removed once pi has started, as a setting changed while a probe runs.
      const removes = process.env['PI_FAKE_STATE_REMOVES'];
      if (removes) rmSync(removes, { force: true });
      // `PI_FAKE_SLOW_STATE` (ms) holds each answer, so a test can act while the driver waits for it.
      const slowState = Number(process.env['PI_FAKE_SLOW_STATE'] ?? 0);
      if (slowState > 0) log('state asked');
      const refusal = process.env['PI_FAKE_REFUSE_STATE'];
      const answer = (): void => {
        if (refusal && existsSync(refusal)) {
          send({ id, type: 'response', command: 'get_state', success: false, error: 'synthetic get_state refusal' });
          return;
        }
        const response = {
          id,
          type: 'response',
          command: 'get_state',
          success: true,
          data: {
            model: running,
            thinkingLevel,
            isStreaming: streaming,
            isCompacting: false,
            sessionId,
            messageCount: 0,
            pendingMessageCount: 0,
          },
        };
        const order = afterModel ? process.env['PI_FAKE_MODEL_STATE_ORDER'] : undefined;
        if (textOnlySmart && running === MODELS[0] && process.env['PI_FAKE_LATE_MODEL_REPORT'] === 'get_state') {
          replyThenSelectQuick(response);
        } else if (order === 'state-first') {
          log('state low then effort high');
          recordEffort('high', event => send(response, event));
        } else if (order === 'event-first') {
          log('effort high then state low');
          send({ type: 'thinking_level_changed', level: 'high' }, response);
        } else send(response);
      };
      if (slowState > 0) setTimeout(answer, slowState);
      else answer();
      return;
    }
    case 'get_available_models': {
      send({ id, type: 'response', command: 'get_available_models', success: true, data: { models: MODELS } });
      return;
    }
    case 'get_available_thinking_levels': {
      // Real pi answers for the model the session is on and for no other.
      send({
        id,
        type: 'response',
        command: 'get_available_thinking_levels',
        success: true,
        data: { levels: CURRENT_LEVELS },
      });
      return;
    }
    case 'get_commands': {
      send({
        id,
        type: 'response',
        command: 'get_commands',
        success: true,
        data: {
          commands: [
            { name: 'fake-report', description: 'Write a status report', source: 'extension' },
            { name: 'skill:fake-search', description: 'Search fake docs', source: 'skill', location: 'user' },
          ],
        },
      });
      return;
    }
    case 'abort': {
      if (deaf) {
        log('abort ignored');
        return;
      }
      const waiter = waitingAbort;
      waitingAbort = null;
      if (waiter === undefined || waiter === null) pendingAbort = true;
      else waiter();
      send({ id, type: 'response', command: 'abort', success: true });
      return;
    }
    default:
      send({ id, type: 'response', command: type, success: false, error: `the fake pi does not implement ${type}` });
  }
}

// pi runs its `session_shutdown` hooks on stdin EOF before it exits. Leave SIGTERM unhandled here to model Windows,
// where sending the signal through ChildProcess.kill terminates the process before its hooks can finish.
const slowExit = Number(process.env['PI_FAKE_SLOW_EXIT'] ?? 0);
let shuttingDown = false;
function shutDown(): void {
  if (shuttingDown) return;
  shuttingDown = true;
  log(`shutting down ${sessionId}`);
  setTimeout(() => { log(`exited ${sessionId}`); process.exit(0); }, slowExit);
}
if (slowExit > 0 && !oneShot && sessionId) {
  process.stdin.on('end', shutDown);
}

let buffer = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', (chunk: string) => {
  buffer += chunk;
  for (;;) {
    const at = buffer.indexOf('\n');
    if (at < 0) break;
    let line = buffer.slice(0, at);
    buffer = buffer.slice(at + 1);
    if (line.endsWith('\r')) line = line.slice(0, -1);
    if (line.trim().length === 0) continue;
    let message: Record<string, unknown>;
    try {
      message = JSON.parse(line) as Record<string, unknown>;
    } catch {
      continue;
    }
    handle(message);
  }
});
