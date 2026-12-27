/**
 * A fake Codex app-server over stdio, the counterpart of `acp-agent.ts`: it
 * speaks the real app-server protocol as `codex app-server generate-ts` writes
 * it (`initialize`, `thread/start`, `thread/resume`, `turn/start`,
 * `turn/interrupt`, the `item/*` notifications and the `item/*` approval
 * requests) and obeys prompt directives, so the Codex driver is proved without
 * the real binary and without a login.
 *
 * Run as `bun <this file>`. `CODEX_FAKE_LOG` names a file it appends one line
 * per incoming request to: `initialize`, `initialized`,
 * `thread/start approvalPolicy=<p> sandbox=<s> model=<m>`,
 * `thread/resume <threadId> ... cwd=<cwd>`, `turn/start model=<m> effort=<e>`,
 * `turn/interrupt <turnId>` and `model/list`. One `initialize` line per process,
 * so a test can count the agent processes a warm session did or did not save.
 * `CODEX_FAKE_LOST=1` makes every `thread/resume` fail the way a missing
 * rollout does, `CODEX_FAKE_SLOW_START=<ms>` delays the answer to
 * `thread/start` and `thread/resume`, and `CODEX_FAKE_DEAF=1` answers `turn/interrupt` without
 * ending the turn.
 * `CODEX_FAKE_NO_LIVE_SETTINGS=1` is a server with no `turn/settings/update`.
 * `CODEX_FAKE_SLOW_MODELS=<ms>` delays the answer to `model/list`.
 * `CODEX_FAKE_MODALITIES=<json>` replaces the `inputModalities` of the models it
 * names (`{"fake-smart":["text","image","audio"]}`); each `localAudio` item of
 * `turn/start` and `turn/steer` is logged as `localAudio <path>`.
 * `CODEX_FAKE_SKILLS=<json>` is what `skills/list` lists for the folder, and
 * each skill item of `turn/start` is logged as `skill <name> <path> text=<text>`.
 * `CODEX_FAKE_SLOW_SKILLS=<ms>` delays that answer.
 * `CODEX_FAKE_STARTUP_GATE=<path>` holds the `thread/start` reply until the file exists.
 * `CODEX_FAKE_OUTPUT_GATE=<path>` holds turn output until the file exists.
 * `CODEX_FAKE_REPLAY=<file>` answers every turn with a real server's recorded
 * one (`replay.ts`), under the recorded thread id.
 *
 * The wire is copied from the real server on purpose: responses and
 * notifications carry no `jsonrpc` member, which is what the driver has to
 * survive.
 */
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { instructionsOf } from './history.ts';
import { codexReplay, replayPause } from './replay.ts';

/** The last token info a compaction sent, which `replay-last` sends again. */
let lastTokenUsage: Record<string, unknown> | null = null;

/** Usage a turn sends after its completion waits for the test: sent on a timer, a slow core still has the turn open. */
async function usageGate(): Promise<void> {
  const gate = process.env['CODEX_FAKE_USAGE_GATE'];
  if (!gate) throw new Error('a turn with late usage needs holdLateUsage() before it starts');
  while (!existsSync(gate)) await Bun.sleep(10);
}

/** Keeps the token info Codex may send again, for this process and, in the thread's history, a new one. */
function keepUsage(usage: Record<string, unknown>): Record<string, unknown> {
  lastTokenUsage = usage;
  if (process.env['CODEX_FAKE_LOG']) writeFileSync(`${process.env['CODEX_FAKE_LOG']}.last-usage`, JSON.stringify(usage));
  return usage;
}

/** The token info kept, which a new process restores from the thread's history. */
function keptUsage(): Record<string, unknown> | null {
  lastTokenUsage ??= existsSync(`${process.env['CODEX_FAKE_LOG']}.last-usage`) ? JSON.parse(readFileSync(`${process.env['CODEX_FAKE_LOG']}.last-usage`, 'utf8')) : null;
  return lastTokenUsage;
}
const DIRECTIVE = /\[(agents|background-work|command|command-failed|approve|thought|summary|usage|late-context|partial-usage|slow|slow-usage|crash|input|async|stream|elicit|elicit-url|permissions|time|hook-block|limits|flood|cut|replay-last|usage-big|usage-same|usage-after)\]/g;
const CHUNKS = 3;

type Directive =
  | 'command' | 'command-failed' | 'approve' | 'thought' | 'summary' | 'usage' | 'replay-last' | 'usage-big' | 'usage-same' | 'usage-after' | 'late-context' | 'partial-usage' | 'slow' | 'slow-usage' | 'crash' | 'input' | 'async' | 'stream'
  | 'elicit' | 'elicit-url' | 'permissions' | 'time' | 'hook-block' | 'agents' | 'background-work' | 'limits' | 'flood' | 'cut';

let threadCounter = 0;
let turnCounter = 0;
let itemCounter = 0;
let threadId = '';
let forkBoundary = '';
let planEnabled = false;
let experimentalApi = false;
/** The thread was opened `ephemeral`, the way the core asks for a title. */
let ephemeral = false;
/** `CODEX_FAKE_ARCHIVED=1`: every thread is archived outside Boite until this process unarchives it. */
const unarchived = new Set<string>();
const replay = process.env['CODEX_FAKE_REPLAY'] ? codexReplay(process.env['CODEX_FAKE_REPLAY']) : null;

/** The config overrides of a thread open, on a line of its own so the counts of the open lines stay. */
function logConfig(method: string, params: Record<string, unknown>): void {
  threadConfig = (params['config'] ?? {}) as Record<string, unknown>;
  reviewer = textOf(params['approvalsReviewer']) || (params['approvalPolicy'] === 'on-request' ? 'auto_review' : 'user');
  log(`config:${method} ${JSON.stringify(params['config'] ?? null)}`);
  // Codex's own background compaction, as the thread asked for it.
  const background = Object.entries(threadConfig).filter(([key]) => key.startsWith('features.async_compaction.'));
  if (background.length > 0) log(`background-compaction ${background.map(([key, value]) => `${key}=${String(value)}`).join(' ')}`);
  // What the real 0.135.0 and 0.162.1 answer to a key they read as something else.
  const minor = Number(process.env['CODEX_FAKE_VERSION']?.split('.')[1] ?? Infinity);
  if (minor < 145 && 'agents.enabled' in threadConfig) throw new Error('failed to load configuration: invalid type: boolean `false`, expected struct AgentRoleToml');
  if (minor < 163 && background.length > 0) throw new Error('failed to load configuration: invalid type: map, expected a boolean');
}
/** The `config` the last thread opened with, which the real server layers over `config.toml` and the launch arguments. */
let threadConfig: Record<string, unknown> = {};
/**
 * The turns an interrupt already arrived for, and what is waiting on one. A
 * real server knows a turn from the moment it answers `turn/start`, so an
 * interrupt that lands before the turn reaches its first await is remembered
 * rather than dropped: the driver sends one the instant it learns the turn id.
 */
const interrupted = new Set<string>();
/** Resolved once the next `account/rateLimits/read` is answered, so a rolling update can follow the answer. */
let rateLimitsRead: (() => void) | null = null;
/** Runs right after the answer it was set for is written. */
let afterAnswer: (() => void) | null = null;

const waiting = new Map<string, () => void>();
/** Admission precedes streamed output and the point where a slow turn waits for interruption. */
const activeTurns = new Set<string>();
/** `[latency-stream]` keeps writing until Stop and echoes a steer on its next beat. */
const latencyInputs = new Map<string, string[]>();

async function latencyStream(turnId: string, say: (text: string) => void): Promise<void> {
  const inputs: string[] = [];
  latencyInputs.set(turnId, inputs);
  try {
    await Bun.sleep(25);
    while (!interrupted.has(turnId)) {
      say(inputs.shift() ?? '0123456789abcdef');
      await Bun.sleep(8);
    }
    await Bun.sleep(24);
    notify('turn/completed', { threadId, turn: turnRecord(turnId, 'interrupted') });
  } finally {
    latencyInputs.delete(turnId);
    interrupted.delete(turnId);
  }
}

function awaitInterrupt(turnId: string): Promise<void> {
  if (interrupted.has(turnId)) return Promise.resolve();
  return new Promise<void>((resolve) => {
    waiting.set(turnId, resolve);
  });
}

function log(line: string): void {
  const file = process.env['CODEX_FAKE_LOG'];
  if (file === undefined || file.length === 0) return;
  appendFileSync(file, `${line}\n`, 'utf8');
}

const limitRefusals = new Set<string>();

/** Fail once per marker, across server restarts when a log is configured. */
function hitLimitOnce(marker: string): boolean {
  if (limitRefusals.has(marker)) return false;
  const file = process.env['CODEX_FAKE_LOG'];
  if (file && existsSync(file) && readFileSync(file, 'utf8').includes(`${marker}\n`)) return false;
  limitRefusals.add(marker);
  log(marker);
  return true;
}

/** The `model_provider` this process was started with, `openai` without one, as the real server reads it. */
function providerOf(): string {
  const flag = process.argv.find(arg => arg.startsWith('model_provider='));
  if (flag !== undefined) return JSON.parse(flag.slice('model_provider='.length)) as string;
  return JSON.parse(process.env['CODEX_FAKE_CONFIG'] ?? '{}').model_provider ?? 'openai';
}

/**
 * The real server writes the provider a thread opened under into its rollout
 * and refuses to resume it under another. Kept beside the log, across processes.
 */
function recordProvider(id: string): void {
  const file = process.env['CODEX_FAKE_LOG'];
  if (file) appendFileSync(`${file}.providers`, `${id} ${providerOf()}\n`, 'utf8');
}

function recordedProvider(id: string): string | null {
  const file = process.env['CODEX_FAKE_LOG'];
  if (!file || !existsSync(`${file}.providers`)) return null;
  const row = readFileSync(`${file}.providers`, 'utf8').split('\n').findLast(line => line.startsWith(`${id} `));
  return row === undefined ? null : row.slice(id.length + 1);
}

// ---------------------------------------------------------------------------
// The transport
// ---------------------------------------------------------------------------

interface Pending {
  resolve(value: unknown): void;
  reject(error: Error): void;
}

const pending = new Map<number, Pending>();
let nextId = 1;

function send(payload: unknown): void {
  process.stdout.write(`${JSON.stringify(payload)}\n`);
}

/** No `jsonrpc` member, exactly like the real app-server. */
function notify(method: string, params: unknown): void {
  send({ method, params, emittedAtMs: Date.now() });
}

/**
 * Who reviews the open thread's approval requests. Unnamed under `on-request`, codex 0.180 has a model decide
 * and the client never sees the request.
 */
let reviewer = 'user';

function request<T>(method: string, params: unknown): Promise<T> {
  if (reviewer === 'auto_review' && /requestApproval$|elicitation\/request$/.test(method)) {
    log(`auto_review ${method}`);
    return Promise.resolve({ decision: 'accept', action: 'accept', permissions: (params as Record<string, unknown>)['permissions'] } as T);
  }
  const id = nextId;
  nextId += 1;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
    send({ id, method, params });
  });
}

// ---------------------------------------------------------------------------
// The protocol
// ---------------------------------------------------------------------------

function textOf(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function promptOf(params: Record<string, unknown>): string {
  const input = params['input'];
  if (!Array.isArray(input)) return '';
  return input
    .map((entry) => textOf((entry as Record<string, unknown>)['text']))
    .join('');
}

/** Every `{ type: 'image', url: ... }` entry of `turn/start`'s `input`, logged as `image <url>`. */
function imageUrlsOf(params: Record<string, unknown>): string[] {
  const input = params['input'];
  if (!Array.isArray(input)) return [];
  return input
    .filter((entry) => (entry as Record<string, unknown>)['type'] === 'image')
    .map((entry) => textOf((entry as Record<string, unknown>)['url']));
}

/** Every `{ type: 'localAudio', path }` entry of an `input`, as the server would read the file. */
function localAudioOf(params: Record<string, unknown>): string[] {
  const input = params['input'];
  if (!Array.isArray(input)) return [];
  return input
    .filter((entry) => (entry as Record<string, unknown>)['type'] === 'localAudio')
    .map((entry) => textOf((entry as Record<string, unknown>)['path']));
}

function directivesOf(text: string): Directive[] {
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

function turnRecord(turnId: string, status: string): unknown {
  return {
    id: turnId,
    items: [],
    itemsView: 'notLoaded',
    status,
    error: status === 'failed' ? { message: 'the fake failed', codexErrorInfo: null } : null,
    startedAt: Math.floor(Date.now() / 1000),
    completedAt: status === 'inProgress' ? null : Math.floor(Date.now() / 1000),
    durationMs: status === 'inProgress' ? null : 1,
  };
}

/**
 * What `model/list` answers, shaped like the real `Model` record: an id, a
 * display name, a per-model effort scale with its own default, and one model
 * flagged `isDefault`. Three of them, so a probe test can tell the order and the
 * flag apart. `fake-plain` lists no effort at all, which is the case a model
 * with no reasoning control has to survive.
 */
const MODELS = [
  {
    id: 'fake-fast',
    model: 'fake-fast',
    displayName: 'Fake Fast',
    additionalSpeedTiers: ['fast', 'ultrafast'],
    description: 'the quick one',
    hidden: false,
    supportedReasoningEfforts: [
      { reasoningEffort: 'low', description: 'quick' },
      { reasoningEffort: 'medium', description: 'balanced' },
    ],
    defaultReasoningEffort: 'medium',
    inputModalities: ['text', 'image'],
    isDefault: false,
  },
  {
    id: 'fake-smart',
    model: 'fake-smart',
    displayName: 'Fake Smart',
    serviceTiers: [{ id: 'default', name: 'Standard' }, { id: 'fast', name: 'Fast', description: 'Priority processing' }, { id: 'ultrafast', name: 'Ultrafast', description: 'Access-controlled tier' }],
    description: 'the slow one',
    hidden: false,
    supportedReasoningEfforts: [
      { reasoningEffort: 'low', description: 'quick' },
      { reasoningEffort: 'medium', description: 'balanced' },
      { reasoningEffort: 'high', description: 'deep' },
    ],
    defaultReasoningEffort: 'high',
    inputModalities: ['text', 'image'],
    isDefault: true,
  },
  {
    id: 'fake-plain',
    model: 'fake-plain',
    displayName: 'Fake Plain',
    description: 'no reasoning control',
    hidden: false,
    supportedReasoningEfforts: [],
    defaultReasoningEffort: 'medium',
    inputModalities: ['text', 'image'],
    isDefault: false,
  },
];

function threadRecord(): unknown {
  return { id: threadId, sessionId: threadId, model: 'fake-codex', cwd: process.cwd(), turns: [] };
}

function commandItem(itemId: string, status: string, output: string | null): unknown {
  return {
    type: 'commandExecution',
    id: itemId,
    pluginId: null,
    scriptPath: null,
    command: 'echo hello',
    cwd: process.cwd(),
    processId: null,
    source: 'agent',
    status,
    commandActions: [],
    aggregatedOutput: output,
    exitCode: status === 'completed' ? 0 : status === 'failed' ? 128 : null,
    durationMs: 1,
  };
}

async function waitForGate(path: string): Promise<void> {
  while (!existsSync(path)) await Bun.sleep(10);
}

async function runTurn(turnId: string, text: string): Promise<void> {
  const outputGate = process.env['CODEX_FAKE_OUTPUT_GATE'];
  if (outputGate) await waitForGate(outputGate);
  const instructions = instructionsOf(text);
  notify('turn/started', { threadId, turn: turnRecord(turnId, 'inProgress') });
  if (instructions.includes('[retry-progress]')) {
    notify('error', { threadId, turnId: 'previous-native-turn', error: { message: 'stale retry' }, willRetry: true });
    notify('error', { threadId, turnId, error: { message: 'provider overloaded' }, willRetry: true });
  }
  // The first `[at-capacity]` turn of a test is refused the way GPT models are when overloaded; the next one passes.
  const refusedBefore = existsSync(process.env['CODEX_FAKE_LOG'] ?? '') && readFileSync(process.env['CODEX_FAKE_LOG']!, 'utf8').includes('at-capacity refused');
  if (instructions.includes('[at-capacity]') && !refusedBefore) {
    log('at-capacity refused');
    const error = { message: 'Selected model is at capacity. Please try a different model.', codexErrorInfo: 'serverOverloaded', additionalDetails: null };
    notify('error', { threadId, turnId, error, willRetry: false });
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  // `[usage-limited-once]`: as `[usage-limited]` the first time only, so a resume that carries the request does not hit it again.
  const limitedOnce = instructions.includes('[usage-limited-once]') && hitLimitOnce('usage limited once');
  // A spent five-hour window, reported the way the app-server does before the turn fails on it.
  if (instructions.includes('[usage-limited]') || limitedOnce) {
    notify('account/rateLimits/updated', { rateLimits: { limitId: 'codex', primary: { usedPercent: 100, windowDurationMins: 300, resetsAt: 4_102_444_800 }, secondary: { usedPercent: 40, windowDurationMins: 10080, resetsAt: 4_102_444_000 } } });
    const error = { message: 'You\'ve hit your usage limit. Try again at 3:45 PM.', codexErrorInfo: 'usageLimitExceeded', additionalDetails: null };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (instructions.includes('[usage-limited-text]')) {
    const error = { message: 'You have hit your usage limit. Try again in 2 hours 15 minutes.', codexErrorInfo: 'usage_limit_exceeded', additionalDetails: null };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (instructions.includes('[usage-limited-stale-window]')) {
    const expiredSec = Math.floor(Date.now() / 1000) - 3600;
    notify('account/rateLimits/updated', { rateLimits: { limitId: 'codex', primary: { usedPercent: 100, windowDurationMins: 300, resetsAt: expiredSec } } });
    const error = { message: "You've hit your usage limit. Try again in 3 hours.", codexErrorInfo: 'usageLimitExceeded', additionalDetails: null };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  // `CODEX_FAKE_BUCKET_RESETS={"spark":<s>,"codex":<s>}`: Spark's bucket and the general one both spent, each with both windows, then a limit that names no reset.
  if (instructions.includes('[usage-limited-buckets]')) {
    const resets = JSON.parse(process.env['CODEX_FAKE_BUCKET_RESETS'] ?? '{}') as { spark: number; codex: number };
    const windows = (resetsAt: number) => ({ primary: { usedPercent: 100, windowDurationMins: 300, resetsAt }, secondary: { usedPercent: 40, windowDurationMins: 10080, resetsAt: resetsAt + 86_400 } });
    notify('account/rateLimits/updated', { rateLimits: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', ...windows(resets.spark) } });
    notify('account/rateLimits/updated', { rateLimits: { limitId: 'codex', limitName: null, ...windows(resets.codex) } });
    const error = { message: "You've hit your usage limit.", codexErrorInfo: 'usageLimitExceeded', additionalDetails: null };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  // A limit that names no reset: the core reads the reset from the account's quota.
  if (instructions.includes('[usage-limited-no-reset]')) {
    const error = { message: "You've hit your usage limit.", codexErrorInfo: 'usageLimitExceeded', additionalDetails: null };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  // `[spend-limit <code>]`: a spend cap, which Codex reports with no reset. The text is a gateway administrator's own, times included.
  const spendLimit = /\[spend-limit (\w+)\]/.exec(instructions)?.[1];
  if (spendLimit !== undefined) {
    const error = { message: 'Request access at https://example.com/budget. Approvals take effect in 15 minutes.', codexErrorInfo: spendLimit, additionalDetails: null };
    notify('error', { threadId, turnId, error, willRetry: false });
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  // A rate limit that passes, as Codex reports it once its own retries ran out.
  if (instructions.includes('[rate-limited]')) {
    const error = { message: 'exceeded retry limit, last status: 429 Too Many Requests', codexErrorInfo: { responseTooManyFailedAttempts: { httpStatusCode: 429 } }, additionalDetails: null };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (instructions.includes('[douane-503]')) {
    const error = {
      message: 'unexpected status 503 Service Unavailable: {"error":{"type":"proxy_error","message":"no available subscription for this model; connect an account or wait for its quota reset"}}',
      codexErrorInfo: { httpConnectionFailed: { httpStatusCode: 503 } },
      additionalDetails: null,
    };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (instructions.includes('[douane-ws-exhausted]')) {
    const error = {
      message: 'no available subscription for this model; connect an account or wait for its quota reset',
      codexErrorInfo: 'other',
      additionalDetails: null,
    };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (instructions.includes('[douane-429]')) {
    const error = {
      message: 'unexpected status 429 Too Many Requests: {"error":{"type":"proxy_error","message":"all accounts for this provider are unavailable; check their quotas and connection status"}}',
      codexErrorInfo: { httpConnectionFailed: { httpStatusCode: 429 } },
      additionalDetails: null,
    };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (instructions.includes('[douane-503-outage]')) {
    const error = {
      message: 'unexpected status 503 Service Unavailable: {"error":{"type":"proxy_error","message":"all accounts for this provider are unavailable; check their quotas and connection status"}}',
      codexErrorInfo: { httpConnectionFailed: { httpStatusCode: 503 } },
      additionalDetails: null,
    };
    notify('turn/completed', { threadId, turn: { ...(turnRecord(turnId, 'failed') as object), error } });
    return;
  }
  if (planEnabled && instructions.includes('[tasks]')) notify('turn/plan/updated', { threadId, turnId, plan: [{ step: 'Inspect source', status: 'completed' }, { step: 'Run checks', status: 'inProgress' }] });
  const directives = directivesOf(instructions);
  if (instructions.includes('[silent-reasoning]')) {
    notify('item/agentMessage/delta', { threadId, turnId, itemId: 'stored-answer', delta: 'Message already stored.' });
    notify('item/completed', { threadId, turnId, item: { type: 'agentMessage', id: 'stored-answer', text: 'Message already stored.' } });
    for (let index = 0; index < 35; index++) {
      const item = { type: 'reasoning', id: `private-reasoning-${index}`, summary: [], encryptedContent: 'opaque-do-not-render' };
      notify('item/started', { threadId, turnId, item });
      await Bun.sleep(Number(process.env['CODEX_FAKE_SILENT_DELAY'] ?? 8));
      notify('item/completed', { threadId, turnId, item });
    }
    notify('item/started', { threadId, turnId, item: commandItem('silent-tool', 'inProgress', null) });
    await Bun.sleep(100);
    notify('item/completed', { threadId, turnId, item: commandItem('silent-tool', 'completed', 'Filesystem copied') });
    log('silent tool complete');
    for (let index = 0; index < 15; index++) {
      await Bun.sleep(100);
      notify('thread/status/changed', { threadId, status: { type: 'active', activeFlags: [] } });
    }
    await awaitInterrupt(turnId);
    waiting.delete(turnId); interrupted.delete(turnId);
    notify('turn/completed', { threadId, turn: turnRecord(turnId, 'interrupted') });
    return;
  }
  const say = (chunk: string): void => {
    notify('item/agentMessage/delta', { threadId, turnId, itemId: 'msg-1', delta: chunk });
  };
  if (instructions.includes('[latency-stream]')) return latencyStream(turnId, say);

  // A real agent reasons before it answers, so the reasoning deltas go first.
  for (const directive of directives) {
    if (directive !== 'thought') continue;
    notify('item/reasoning/textDelta', {
      threadId,
      turnId,
      itemId: 'reasoning-1',
      delta: 'thinking about it',
      contentIndex: 0,
    });
  }

  // Two summary sections of one reasoning item, the first in two deltas: the
  // real server streams each section as its own `summaryIndex`.
  if (directives.includes('summary')) {
    const summary = (summaryIndex: number, delta: string): void => {
      notify('item/reasoning/summaryTextDelta', { threadId, turnId, itemId: 'reasoning-2', delta, summaryIndex });
    };
    summary(0, '**Reading**');
    summary(0, ' the file');
    notify('item/reasoning/summaryPartAdded', { threadId, turnId, itemId: 'reasoning-2', summaryIndex: 1 });
    summary(1, '**Editing** it');
  }

  // An ephemeral thread is a title call: it answers in a few words, not with the request.
  for (const chunk of chunksOf(ephemeral ? '{"title":"Pelican notes.","needsRefinement":false}' : plainOf(text))) say(chunk);

  for (const directive of directives) {
    switch (directive) {
      case 'background-work': {
        notify('item/completed', { threadId, turnId, item: {
          type: 'collabAgentToolCall', id: 'spawn-async', tool: 'spawnAgent', status: 'completed',
          receiverThreadIds: ['native-async'], prompt: 'Review the async parser', agentsStates: { 'native-async': { status: 'running' } },
        } });
        for (const [command, processId] of [['watch the build', '123'], ['already ended', '456']] as const) {
          const item = { type: 'commandExecution', id: `exec-${processId}`, command, source: 'unifiedExecStartup', processId };
          notify('item/started', { threadId, turnId, item: { ...item, exitCode: null, status: 'inProgress' } });
          if (processId === '456') notify('item/completed', { threadId, turnId, item: { ...item, processId: null, exitCode: 0, status: 'completed' } });
        }
        break;
      }
      case 'agents': {
        const item = { type: 'collabAgentToolCall', id: 'spawn-reviewer', tool: 'spawnAgent', status: 'completed', senderThreadId: threadId, receiverThreadIds: ['native-reviewer'], prompt: 'Review parser boundaries', model: 'fake-smart', agentsStates: { 'native-reviewer': { status: 'running', message: null } } };
        notify('item/completed', { threadId, turnId, item });
        notify('item/agentMessage/delta', { threadId: 'native-reviewer', turnId: 'child-turn', itemId: 'child-text', delta: 'Private child work' });
        notify('item/completed', { threadId: 'native-reviewer', turnId: 'child-turn', item: commandItem('child-command', 'completed', 'Private command output') });
        notify('item/completed', { threadId, turnId, item: { ...item, id: 'wait-reviewer', tool: 'wait', prompt: null, model: null, agentsStates: { 'native-reviewer': { status: 'completed', message: 'Parser checked' } } } });
        notify('item/completed', { threadId, turnId, item: { type: 'subAgentActivity', id: 'activity-other', agentThreadId: 'native-other', agentPath: '/root/research', kind: 'started' } });
        notify('item/completed', { threadId, turnId, item: { type: 'subAgentActivity', id: 'activity-other-done', agentThreadId: 'native-other', agentPath: '/root/research', kind: 'completed' } });
        break;
      }
      case 'command':
      case 'command-failed': {
        itemCounter += 1;
        const itemId = `item-${itemCounter}`;
        notify('item/started', {
          item: commandItem(itemId, 'inProgress', null),
          threadId,
          turnId,
          startedAtMs: Date.now(),
        });
        notify('item/completed', {
          item: commandItem(itemId, directive === 'command-failed' ? 'failed' : 'completed', 'ok'),
          threadId,
          turnId,
          completedAtMs: Date.now(),
        });
        break;
      }
      case 'approve': {
        itemCounter += 1;
        const itemId = `item-${itemCounter}`;
        const answer = await request<{ decision: string }>('item/commandExecution/requestApproval', {
          kind: 'command',
          threadId,
          turnId,
          itemId,
          startedAtMs: Date.now(),
          approvalId: null,
          environmentId: null,
          reason: 'the fake wants to run a command',
          command: 'echo hello',
          cwd: process.cwd(),
          commandActions: [],
        });
        const accepted = answer.decision === 'accept' || answer.decision === 'acceptForSession';
        notify('item/completed', {
          item: commandItem(itemId, accepted ? 'completed' : 'declined', accepted ? 'ok' : null),
          threadId,
          turnId,
          completedAtMs: Date.now(),
        });
        say(accepted ? 'allowed' : 'denied');
        break;
      }
      case 'input': {
        itemCounter += 1;
        const answer = await request<{ answers: Record<string, unknown> }>('item/tool/requestUserInput', {
          threadId,
          turnId,
          itemId: `item-${itemCounter}`,
          questions: [
            {
              id: 'q1',
              header: 'Pick',
              question: 'which one?',
              isOther: true,
              isSecret: false,
              options: [
                { id: 'red', label: 'Red' },
                { id: 'blue', label: 'Blue' },
              ],
            },
          ],
          isBlocking: true,
          autoResolutionMs: null,
        });
        const given = answer.answers ?? {};
        const q1 = typeof given['q1'] === 'string' ? given['q1'] : '';
        say(q1.length === 0 ? 'input refused' : `input answered ${q1}`);
        break;
      }
      case 'elicit':
      case 'elicit-url': {
        // An MCP tool approval the way Codex asks for one, or a url elicitation
        // nothing in boite can show. The answer is logged whole and said back.
        const params = directive === 'elicit'
          ? {
              threadId, turnId, serverName: 'fake-mcp', mode: 'form', message: 'Allow the fake tool to run?',
              requestedSchema: { type: 'object', properties: {} },
              _meta: { codex_approval_kind: 'mcp_tool_call', tool_title: 'Fake tool', tool_params: { path: 'a.txt' } },
            }
          : { threadId, turnId, serverName: 'fake-mcp', mode: 'url', message: 'Sign in', url: 'https://example.invalid', elicitationId: 'e1' };
        const answer = await request<{ action: string }>('mcpServer/elicitation/request', params).catch(() => ({ action: 'error' }));
        log(`${directive} ${JSON.stringify(answer)}`);
        say(`${directive} ${answer.action}`);
        break;
      }
      case 'permissions': {
        itemCounter += 1;
        const permissions = { network: { enabled: true }, fileSystem: null };
        const answer = await request<{ permissions: unknown }>('item/permissions/requestApproval', {
          threadId, turnId, itemId: `item-${itemCounter}`, environmentId: null, cwd: process.cwd(),
          reason: 'the fake wants the network', permissions,
        }).catch(() => ({ permissions: 'error' }));
        log(`permissions ${JSON.stringify(answer)}`);
        say(JSON.stringify(answer.permissions) === JSON.stringify(permissions) ? 'permissions granted' : 'permissions refused');
        break;
      }
      case 'time': {
        const answer = await request<{ currentTimeAt: unknown }>('currentTime/read', { threadId }).catch(() => ({ currentTimeAt: null }));
        const at = answer.currentTimeAt;
        say(typeof at === 'number' && Number.isInteger(at) && Math.abs(at - Date.now() / 1000) < 60 ? 'time ok' : `time wrong ${JSON.stringify(at)}`);
        break;
      }
      case 'async': {
        // GPT-6 Astra's asynchronous question: an agentMessage with
        // `delivery: "async"`, its text streamed like any other, and no wait.
        const item = {
          type: 'agentMessage', id: 'async-1', phase: 'final_answer', memoryCitation: null, delivery: 'async',
          questions: [{ title: 'Which name?', options: ['later.txt', 'extra.txt'] }],
          text: 'Which name?\n- later.txt\n- extra.txt',
        };
        notify('item/started', { item: { ...item, text: '' }, threadId, turnId, startedAtMs: Date.now() });
        notify('item/agentMessage/delta', { threadId, turnId, itemId: 'async-1', delta: item.text });
        notify('item/completed', { item, threadId, turnId, completedAtMs: Date.now() });
        break;
      }
      case 'stream': {
        itemCounter += 1;
        const itemId = `item-${itemCounter}`;
        notify('item/started', { item: commandItem(itemId, 'inProgress', null), threadId, turnId, startedAtMs: Date.now() });
        notify('item/commandExecution/outputDelta', { threadId, turnId, itemId, delta: 'line one\n' });
        notify('item/started', { item: { type: 'sleep', id: 'sleep-1', durationMs: 50 }, threadId, turnId, startedAtMs: Date.now() });
        // Longer than one redraw beat, so the running card is drawn once.
        await Bun.sleep(1_200);
        notify('item/completed', { item: { type: 'sleep', id: 'sleep-1', durationMs: 50 }, threadId, turnId, completedAtMs: Date.now() });
        notify('item/completed', { item: commandItem(itemId, 'completed', 'line one\nline two\n'), threadId, turnId, completedAtMs: Date.now() });
        break;
      }
      case 'limits': {
        // Sparse rolling updates: only the weekly window, and no reset credits.
        const update = (usedPercent: number) => notify('account/rateLimits/updated', { rateLimits: {
          limitId: 'codex', limitName: null, primary: null, secondary: { usedPercent, windowDurationMins: 10080, resetsAt: 1_900_000_000 },
          credits: null, planType: null, rateLimitReachedType: null, individualLimit: null, spendControlReached: null, normalModelSlug: null } });
        const read = new Promise<void>((resolve) => { rateLimitsRead = resolve; });
        update(30);
        // The next update follows the answer at once, as it may share its chunk of stdout.
        await read;
        update(35);
        await Bun.sleep(50);
        break;
      }
      case 'flood': {
        // A chatty command: 200 deltas of 100 characters, faster than one redraw beat.
        itemCounter += 1;
        const itemId = `item-${itemCounter}`;
        notify('item/started', { item: commandItem(itemId, 'inProgress', null), threadId, turnId, startedAtMs: Date.now() });
        for (let index = 0; index < 200; index++) {
          notify('item/commandExecution/outputDelta', { threadId, turnId, itemId, delta: `${String(index).padStart(4, '0')}${'x'.repeat(95)}\n` });
        }
        await Bun.sleep(1_300);
        notify('item/completed', { item: commandItem(itemId, 'completed', 'flood done'), threadId, turnId, completedAtMs: Date.now() });
        break;
      }
      case 'usage-big':
      case 'usage-same': {
        // One request billed after a cut whose reading is above the count before it (a large attachment), or
        // exactly that count and naming no window.
        const last = directive === 'usage-big'
          ? { inputTokens: 105000, cachedInputTokens: 0, outputTokens: 5000, totalTokens: 110000 }
          : { inputTokens: 90000, cachedInputTokens: 0, outputTokens: 5000, totalTokens: 95000 };
        const total = { inputTokens: 400000, cachedInputTokens: 0, outputTokens: 20000, totalTokens: 420000 };
        notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: { modelContextWindow: directive === 'usage-big' ? 200000 : null, total, last } });
        break;
      }
      case 'usage-after': {
        // The request after `usage-same`, naming no window either.
        const last = { inputTokens: 92000, cachedInputTokens: 0, outputTokens: 5000, totalTokens: 97000 };
        const total = { inputTokens: 492000, cachedInputTokens: 0, outputTokens: 25000, totalTokens: 517000 };
        notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: { modelContextWindow: null, total, last } });
        break;
      }
      case 'replay-last':
        // Codex sends its token info again (with a rate-limit update): the last reading under this turn, no request billed.
        // A new process restores it from the thread's history (`<log>.last-usage`).
        if (keptUsage()) notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: keptUsage() });
        break;
      case 'partial-usage':
      case 'late-context': {
        if (directive === 'partial-usage') {
          const first = { inputTokens: 10, outputTokens: 2 };
          notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: { total: first, last: first } });
        }
        notify('turn/completed', { threadId, turn: turnRecord(turnId, 'completed') });
        await usageGate();
        for (let i = 0; i < 2; i++) notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: { last: { inputTokens: 80, cachedInputTokens: 20, outputTokens: 10 }, modelContextWindow: 200000 } });
        return;
      }
      case 'usage': {
        // Like a real turn: one update per model request, `last` for that
        // request alone, `total` cumulative over the thread's earlier turns
        // too, and the final update sent twice.
        const first = { totalTokens: 12, inputTokens: 8, cachedInputTokens: 2, cacheWriteInputTokens: 1, outputTokens: 4, reasoningOutputTokens: 0 };
        const second = { totalTokens: 26, inputTokens: 20, cachedInputTokens: 15, cacheWriteInputTokens: 0, outputTokens: 6, reasoningOutputTokens: 0 };
        const history = { inputTokens: 1000, cachedInputTokens: 500, cacheWriteInputTokens: 0, outputTokens: 100 };
        const sum = (...parts: Record<string, number>[]) => {
          const out: Record<string, number> = {};
          for (const part of parts) for (const [key, value] of Object.entries(part)) out[key] = (out[key] ?? 0) + value;
          return out;
        };
        notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: { total: sum(history, first), last: first, modelContextWindow: null } });
        const final = { threadId, turnId, tokenUsage: { total: sum(history, first, second), last: second, modelContextWindow: null } };
        notify('thread/tokenUsage/updated', final);
        notify('thread/tokenUsage/updated', final);
        break;
      }
      case 'slow-usage':
      case 'slow':
        log('waiting for interrupt');
        await awaitInterrupt(turnId);
        waiting.delete(turnId);
        interrupted.delete(turnId);
        notify('turn/completed', { threadId, turn: turnRecord(turnId, 'interrupted') });
        if (directive === 'slow-usage') {
          await usageGate();
          notify('thread/tokenUsage/updated', { threadId, turnId, tokenUsage: { last: { inputTokens: 80, cachedInputTokens: 20, outputTokens: 10 } } });
        }
        return;
      case 'hook-block':
        // A userPromptSubmit hook that exits 2: the turn ends with nothing said (0.157.1).
        notify('hook/completed', {
          threadId,
          turnId,
          run: {
            id: 'hook-run-1', eventName: 'userPromptSubmit', handlerType: 'command', executionMode: 'sync', scope: 'turn',
            sourcePath: join(process.cwd(), 'hooks.json'), source: 'user', displayOrder: 0, status: 'blocked', statusMessage: null,
            startedAt: Date.now(), completedAt: Date.now(), durationMs: 3,
            entries: [{ kind: 'feedback', text: 'blocked by test hook' }],
          },
        });
        break;
      case 'cut': {
        // Killed in a command that wrote output the client has not redrawn yet (2026-10-29: a service stop).
        itemCounter += 1;
        const itemId = `item-${itemCounter}`;
        notify('item/started', { item: commandItem(itemId, 'inProgress', null), threadId, turnId, startedAtMs: Date.now() });
        await Bun.sleep(300);
        notify('item/commandExecution/outputDelta', { threadId, turnId, itemId, delta: 'half done\n' });
        setTimeout(() => process.exit(143), 20);
        await new Promise<void>(() => undefined);
        break;
      }
      case 'crash':
        process.stderr.write(`${process.env['CODEX_FAKE_CRASH_ERROR'] ?? 'boom'}\n`);
        setTimeout(() => {
          process.exit(process.env['CODEX_FAKE_CRASH_ERROR'] ? 1 : 3);
        }, 20);
        // The exit is what the client sees; this promise never settles.
        await new Promise<void>(() => undefined);
        break;
      case 'thought':
      case 'summary':
        // Already sent above, before the answer.
        break;
    }
  }

  notify('turn/completed', { threadId, turn: turnRecord(turnId, 'completed') });
}

function handle(method: string, raw: unknown): unknown {
  const params = (raw ?? {}) as Record<string, unknown>;
  switch (method) {
    case 'initialize': {
      log('initialize');
      experimentalApi = (params['capabilities'] as Record<string, unknown> | null)?.['experimentalApi'] === true;
      if (process.env['CODEX_FAKE_INIT_EXIT']) {
        // What osd's launcher does when it refuses to start the agent: one line, then its own code.
        process.stderr.write(`${process.env['CODEX_FAKE_INIT_ERROR']}\n`);
        process.exit(Number(process.env['CODEX_FAKE_INIT_EXIT']));
      }
      if (process.env['CODEX_FAKE_INIT_FAILURES']) {
        const attempts = readFileSync(process.env['CODEX_FAKE_LOG']!, 'utf8').split('\n').filter(line => line === 'initialize').length;
        if (attempts <= Number(process.env['CODEX_FAKE_INIT_FAILURES'])) {
          const error = process.env['CODEX_FAKE_INIT_ERROR'] ?? 'failed to initialize sqlite state runtime under test-home: failed to initialize state runtime at test-home';
          if (process.env['CODEX_FAKE_INIT_RPC_ERROR']) {
            log('initialize RPC error');
            if (process.env['CODEX_FAKE_INIT_RPC_ERROR'] === 'exit') {
              setTimeout(() => {
                process.stderr.write(`Error: ${error}\nCaused by: database is locked\n`);
                process.exit(1);
              }, 100);
            }
            throw new Error('SQLite initialization failed');
          }
          process.stderr.write(`Error: ${error}\nCaused by: database is locked\n`);
          process.exit(1);
        }
      }
      return {
        // `CODEX_FAKE_VERSION=<version>`: the release it answers as.
        userAgent: `codex-fake/${process.env['CODEX_FAKE_VERSION'] ?? '0'} (test) boite`,
        codexHome: process.cwd(),
        platformFamily: process.platform === 'win32' ? 'windows' : 'unix',
        platformOs: process.platform === 'win32' ? 'windows' : 'linux',
      };
    }
    case 'account/rateLimits/read':
      log(`account/rateLimits/read ${JSON.stringify(params)}`);
      afterAnswer = rateLimitsRead;
      rateLimitsRead = null;
      return { rateLimits: { limitId: 'codex', primary: { usedPercent: 100, windowDurationMins: 300 },
        credits: { hasCredits: true, unlimited: false, balance: '42.5' } },
        rateLimitResetCredits: process.env['CODEX_FAKE_RESET_CREDITS']
          ? JSON.parse(process.env['CODEX_FAKE_RESET_CREDITS']) : { availableCount: 2, credits: null } };
    case 'account/rateLimitResetCredit/consume':
      if (!experimentalApi) throw new Error('Reset credits require experimentalApi during initialization');
      log(`account/rateLimitResetCredit/consume ${JSON.stringify(params)}`);
      if (process.env['CODEX_FAKE_RESET_ERROR']) throw new Error(process.env['CODEX_FAKE_RESET_ERROR']);
      return { outcome: 'reset' };
    case 'skills/list':
      log(`skills/list ${JSON.stringify(params)}`);
    {
      const listed = { data: [{ cwd: process.cwd(), errors: [], skills: JSON.parse(process.env['CODEX_FAKE_SKILLS'] ?? '[]') }] };
      const slow = Number(process.env['CODEX_FAKE_SLOW_SKILLS'] ?? '0');
      return slow > 0 ? new Promise((resolve) => setTimeout(() => resolve(listed), slow)) : listed;
    }
    case 'hooks/list':
      log('hooks/list');
      // `CODEX_FAKE_HOOKS=1`: one hook the user never reviewed, one they did.
      if (process.env['CODEX_FAKE_HOOKS'] !== '1') return { data: [] };
      return {
        data: [{
          cwd: process.cwd(),
          warnings: [],
          errors: [],
          hooks: [
            { key: 'a', eventName: 'preToolUse', sourcePath: join(process.cwd(), 'hooks.json'), enabled: true, trustStatus: 'untrusted' },
            { key: 'b', eventName: 'stop', sourcePath: join(process.cwd(), 'hooks.json'), enabled: true, trustStatus: 'trusted' },
          ],
        }],
      };
    case 'account/read':
      log(`account/read refresh=${params['refreshToken'] === true}`);
      // `CODEX_FAKE_LOGIN_EMAIL`: another login signed in to the same account folder.
      return { account: existsSync(join(process.cwd(), 'fake-login.json')) ? { type: 'chatgpt', email: process.env['CODEX_FAKE_LOGIN_EMAIL'] ?? 'work@example.com', planType: 'plus' } : null, requiresOpenaiAuth: true };
    case 'account/login/start':
      log('account/login/start ' + params['type']);
      if (process.env['CODEX_FAKE_LOGIN_WAIT'] !== '1') setTimeout(() => {
        writeFileSync(join(process.cwd(), 'fake-login.json'), '{}');
        notify('account/login/completed', { loginId: 'fake-login', success: true, error: null });
      }, 200);
      return { type: 'chatgptDeviceCode', loginId: 'fake-login', verificationUrl: 'https://example.invalid/device', userCode: 'TEST-CODE' };
    case 'model/list': {
      log('model/list');
      // One page, and a null cursor: the driver stops asking on that.
      const slow = Number(process.env['CODEX_FAKE_SLOW_MODELS'] ?? '0');
      const modalities = JSON.parse(process.env['CODEX_FAKE_MODALITIES'] ?? '{}') as Record<string, string[]>;
      const page = { data: MODELS.map(model => modalities[model.id] ? { ...model, inputModalities: modalities[model.id] } : model), nextCursor: null };
      return slow > 0 ? new Promise((resolve) => setTimeout(() => resolve(page), slow)) : page;
    }
    case 'config/read': {
      // A process launched under another model provider (a gateway's) says which.
      log(`config/read cwd=${textOf(params['cwd'])} noPlugins=${process.argv.includes('features.plugins=false') && process.argv.includes('features.apps=false')}${providerOf() === 'openai' ? '' : ` provider=${providerOf()}`}`);
      if (process.env['CODEX_FAKE_CONFIG_READ_ERROR'] === '1') throw new Error('unknown method config/read');
      // `CODEX_FAKE_CONFIG_READ_HANG=1`: a Codex that never answers it.
      if (process.env['CODEX_FAKE_CONFIG_READ_HANG'] === '1') return new Promise(() => undefined);
      // `CODEX_FAKE_MCP=<json>`: the `mcp_servers` table of the effective config.
      // `CODEX_FAKE_GRACE=<ms>`: the user's own `mcp_optional_startup_grace_ms`; Codex answers null when unset.
      // `CODEX_FAKE_CONFIG=<json>`: further keys of the effective config, `model`, `profile` and `profiles` as Codex names them; null and empty when unset.
      const grace = process.env['CODEX_FAKE_GRACE'];
      return { config: { model: null, profile: null, profiles: {}, mcp_servers: JSON.parse(process.env['CODEX_FAKE_MCP'] ?? '{}'), mcp_optional_startup_grace_ms: grace === undefined ? null : Number(grace), ...JSON.parse(process.env['CODEX_FAKE_CONFIG'] ?? '{}') }, origins: {}, layers: null };
    }
    case 'thread/unarchive':
      log(`thread/unarchive ${textOf(params['threadId'])}`);
      unarchived.add(textOf(params['threadId']));
      return { thread: threadRecord() };
    case 'thread/start': {
      logConfig(method, params);
      planEnabled = (params['config'] as Record<string, unknown> | undefined)?.['tools.update_plan.enabled'] === true;
      threadCounter += 1;
      ephemeral = params['ephemeral'] === true;
      threadId = replay && !ephemeral ? replay.threadId : `codex-fake-${crypto.randomUUID().slice(0, 8)}-${threadCounter}`;
      log(
        `thread/start approvalPolicy=${textOf(params['approvalPolicy'])} sandbox=${textOf(params['sandbox'])} model=${textOf(params['model'])}${ephemeral ? ' ephemeral' : ''}`,
      );
      recordProvider(threadId);
      const opened = { thread: threadRecord(), model: 'fake-codex', modelProvider: providerOf(), serviceTier: null };
      const startupGate = process.env['CODEX_FAKE_STARTUP_GATE'];
      if (startupGate) return waitForGate(startupGate).then(() => opened);
      // `CODEX_FAKE_SLOW_START=<ms>`: an app-server slow to open its thread.
      const slow = Number(process.env['CODEX_FAKE_SLOW_START'] ?? '0');
      if (slow > 0) return Bun.sleep(slow).then(() => opened);
      return opened;
    }
    case 'thread/turns/list': {
      log(`thread/turns/list threadId=${textOf(params['threadId'])} limit=${params['limit']} sortDirection=${textOf(params['sortDirection'])}`);
      if (process.env['CODEX_FAKE_FORK_NO_LIST'] === '1') throw new Error('unknown method thread/turns/list');
      if (process.env['CODEX_FAKE_FORK_VERIFY_ERROR'] === '1') throw Object.assign(new Error('verification failed internally'), { code: -32603 });
      return { data: [{ id: process.env['CODEX_FAKE_FORK_IGNORE_CUT'] === '1' ? 'later-native-turn' : forkBoundary }], nextCursor: null };
    }
    case 'thread/fork': {
      logConfig(method, params);
      log(`thread/fork threadId=${textOf(params['threadId'])} lastTurnId=${textOf(params['lastTurnId'])} cwd=${textOf(params['cwd'])} model=${textOf(params['model'])} approvalPolicy=${textOf(params['approvalPolicy'])} sandbox=${textOf(params['sandbox'])} approvalsReviewer=${reviewer} excludeTurns=${params['excludeTurns'] === true} planEnabled=${(params['config'] as Record<string, unknown> | undefined)?.['tools.update_plan.enabled'] === true} accountHome=${process.env['CODEX_HOME'] ?? ''}`);
      if (process.env['CODEX_FAKE_FORK_ERROR'] === '1') throw new Error('native fork refused');
      forkBoundary = textOf(params['lastTurnId']);
      threadId = process.env['CODEX_FAKE_FORK_SAME'] === '1' ? textOf(params['threadId']) : `codex-fork-${crypto.randomUUID()}`;
      recordProvider(threadId);
      const answer = { thread: threadRecord(), model: textOf(params['model']), modelProvider: 'fake' };
      return answer;
    }
    case 'thread/archive':
      log(`thread/archive ${textOf(params['threadId'])}`);
      if (process.env['CODEX_FAKE_FORK_ARCHIVE_ERROR'] === '1') throw new Error('archive refused');
      return {};
    case 'thread/resume': {
      logConfig(method, params);
      planEnabled = (params['config'] as Record<string, unknown> | undefined)?.['tools.update_plan.enabled'] === true;
      ephemeral = false;
      threadId = textOf(params['threadId']);
      log(
        `thread/resume ${threadId} approvalPolicy=${textOf(params['approvalPolicy'])} sandbox=${textOf(params['sandbox'])} cwd=${textOf(params['cwd'])}`,
      );
      const answer = (): unknown => {
        // `CODEX_FAKE_LOST=1`: the rollout of every thread is gone, in the real server's words.
        if (process.env['CODEX_FAKE_LOST'] === '1') throw new Error(`no rollout found for thread id ${threadId}`);
        const recorded = recordedProvider(threadId);
        if (recorded !== null && recorded !== providerOf()) {
          throw new Error(`This chat uses ${recorded}, but your current provider is ${providerOf()}. Switch to ${recorded} to continue.`);
        }
        // The real server's refusal of a thread archived in the Codex app or CLI.
        if (process.env['CODEX_FAKE_ARCHIVED'] === '1' && !unarchived.has(threadId)) {
          throw new Error(`session ${threadId} is archived. Run \`codex unarchive ${threadId}\` to unarchive it.`);
        }
        // `CODEX_FAKE_RESUMED_MODEL`: the model the resumed session keeps, which can differ from what config/read names.
        return { thread: threadRecord(), model: process.env['CODEX_FAKE_RESUMED_MODEL'] ?? 'fake-codex', modelProvider: providerOf(), serviceTier: null };
      };
      // `CODEX_FAKE_RESUME_USAGE=1`: Codex sends its kept token info again soon after the thread resumes, before any turn.
      if (process.env['CODEX_FAKE_RESUME_USAGE'] === '1') setTimeout(() => { if (keptUsage()) notify('thread/tokenUsage/updated', { threadId, tokenUsage: keptUsage() }); log('resume usage sent'); }, 20);
      const slow = Number(process.env['CODEX_FAKE_SLOW_START'] ?? '0');
      if (slow > 0) return Bun.sleep(slow).then(answer);
      return answer();
    }
    case 'thread/compact/start': {
      log('thread/compact/start');
      const compactId = `compact-${++turnCounter}`;
      // Like Codex 0.172: after the summary request it counts the compacted
      // history again (`recompute_token_usage`) and reports that count before
      // the compaction item completes: every component of `last` is zero and
      // only its total holds the estimate.
      // `CODEX_FAKE_COMPACT=silent` sends no reading inside the item; `summary`
      // sends only the summary request's own reading; `cold` sends that one
      // alone, with no reading before it; `billed-zero` sends a reading shaped
      // like the recount whose cumulative total grew; `billed-zero-twice` sends
      // that notification again; `billed-zero-new-turn` sends the reading before
      // it under an earlier turn; `recount-twice` sends two recounts, 32000 then 10000;
      // `silent-late` is `silent`, then a late reading of an earlier turn arrives after the item;
      // `silent-resend` counts nothing and sends the token info it kept again inside the item.
      const mode = process.env['CODEX_FAKE_COMPACT'];
      const kept = mode === 'silent-resend' ? keptUsage() : null;
      setTimeout(() => {
        const item = { id: 'compact-item', type: 'contextCompaction' };
        const before = { inputTokens: 90000, cachedInputTokens: 0, outputTokens: 5000, totalTokens: 95000 };
        notify('turn/started', { threadId, turn: turnRecord(compactId, 'inProgress') });
        const beforeTurn = mode === 'billed-zero-new-turn' ? 'codex-fake-earlier' : compactId;
        if (mode !== 'cold' && mode !== 'silent-resend') notify('thread/tokenUsage/updated', { threadId, turnId: beforeTurn, tokenUsage: keepUsage({ modelContextWindow: 200000, total: before, last: before }) });
        notify('item/started', { threadId, turnId: compactId, item });
        if (kept) notify('thread/tokenUsage/updated', { threadId, turnId: compactId, tokenUsage: kept });
        if (mode === 'summary' || mode === 'cold') {
          const summary = { inputTokens: 95000, cachedInputTokens: 0, outputTokens: 3000, totalTokens: 98000 };
          const total = { inputTokens: 185000, cachedInputTokens: 0, outputTokens: 8000, totalTokens: 193000 };
          // The summary request's reading is the last token info Codex keeps, and sends again.
          notify('thread/tokenUsage/updated', { threadId, turnId: compactId, tokenUsage: keepUsage({ modelContextWindow: 200000, total, last: summary }) });
        } else if (mode?.startsWith('billed-zero')) {
          // Shaped like the recount, but the thread's total grew: a request was billed, so it is no recount.
          const total = { ...before, inputTokens: 122000, totalTokens: 127000 };
          // It is the last token info Codex keeps, and sends again.
          const billed = { threadId, turnId: compactId, tokenUsage: keepUsage({ modelContextWindow: 200000, total, last: { inputTokens: 0, cachedInputTokens: 0, outputTokens: 0, reasoningOutputTokens: 0, totalTokens: 32000 } }) };
          notify('thread/tokenUsage/updated', billed);
          if (mode === 'billed-zero-twice') notify('thread/tokenUsage/updated', billed);
        } else if (mode !== 'silent' && mode !== 'silent-late' && mode !== 'silent-resend') {
          notify('thread/tokenUsage/updated', { threadId, turnId: compactId, tokenUsage: { modelContextWindow: 200000, total: before, last: { inputTokens: 0, cachedInputTokens: 0, outputTokens: 0, reasoningOutputTokens: 0, totalTokens: 32000 } } });
          if (mode === 'recount-twice') notify('thread/tokenUsage/updated', { threadId, turnId: compactId, tokenUsage: { modelContextWindow: 200000, total: before, last: { inputTokens: 0, cachedInputTokens: 0, outputTokens: 0, reasoningOutputTokens: 0, totalTokens: 10000 } } });
        }
        log('compaction counted');
        notify('item/completed', { threadId, turnId: compactId, item });
        if (mode === 'silent-late') {
          const late = { inputTokens: 70000, cachedInputTokens: 0, outputTokens: 1000, totalTokens: 71000 };
          notify('thread/tokenUsage/updated', { threadId, turnId: `codex-fake-turn-${turnCounter - 1}`, tokenUsage: { modelContextWindow: 200000, total: { ...before, inputTokens: 160000, totalTokens: 166000 }, last: late } });
        }
        notify('turn/completed', { threadId, turn: turnRecord(compactId, 'completed') });
      }, 0);
      return {};
    }
    case 'turn/start': {
      turnCounter += 1;
      const turnId = `codex-fake-turn-${turnCounter}`;
      activeTurns.add(turnId);
      log(`turn/start model=${textOf(params['model'])} effort=${textOf(params['effort'])}`);
      // The login the turn spends, when a test signs another one in (`CODEX_FAKE_LOGIN_EMAIL`).
      if (process.env['CODEX_FAKE_LOGIN_EMAIL']) log(`turn/login ${process.env['CODEX_FAKE_LOGIN_EMAIL']}`);
      log(JSON.stringify({ serviceTier: params['serviceTier'] }));
      for (const url of imageUrlsOf(params)) log(`image ${url}`);
      for (const path of localAudioOf(params)) log(`localAudio ${path}`);
      for (const skill of Array.isArray(params['input']) ? params['input'] : []) if (skill['type'] === 'skill') log(`skill ${skill['name']} ${skill['path']} text=${promptOf(params)}`);
      if (replay && !ephemeral) {
        setTimeout(async () => { for (const [index, notification] of replay.notifications.entries()) { await replayPause(index); send(notification); } }, 0);
        return { turn: replay.turn };
      }
      if (instructionsOf(promptOf(params)).includes('[usage-limited-rpc]')) {
        throw new Error('You have hit your usage limit. Try again at 2030-05-01T15:00:00Z');
      }
      // After the response is written, never before: a real server answers the
      // request and streams the turn afterwards.
      // `CODEX_FAKE_LIMITED_MODEL`: the first turn sent on that model fails on a usage limit that names no reset.
      const limitedModel = process.env['CODEX_FAKE_LIMITED_MODEL'];
      const limitedNow = limitedModel !== undefined && params['model'] === limitedModel
        && hitLimitOnce(`limited model ${limitedModel}`);
      setTimeout(() => {
        void runTurn(turnId, limitedNow ? `${promptOf(params)}\n[usage-limited-no-reset]` : promptOf(params)).finally(() => activeTurns.delete(turnId));
      }, 0);
      return { turn: turnRecord(turnId, 'inProgress') };
    }
    case 'turn/steer': {
      const active = textOf(params['expectedTurnId']);
      if (!activeTurns.has(active) || params['threadId'] !== threadId) throw new Error('no matching active turn');
      const prompt = promptOf(params);
      log(`turn/steer ${active} ${prompt}`);
      latencyInputs.get(active)?.push(prompt);
      const images = Array.isArray(params['input']) ? params['input'].filter((input: Record<string, unknown>) => input['type'] === 'image') : [];
      if (images.length) log(`steer-images ${images.length} ${String(images[0]['url']).slice(0, 22)}`);
      for (const path of localAudioOf(params)) log(`localAudio ${path}`);
      return { turnId: active };
    }
    case 'turn/settings/update': {
      // The real server's two refusals (0.160.1), then its two answers.
      if (process.env['CODEX_FAKE_NO_LIVE_SETTINGS'] === '1') throw new Error('Method not found: turn/settings/update');
      if (!experimentalApi) throw new Error('turn/settings/update requires experimentalApi capability');
      if (threadConfig['features.step_model_switching'] !== true) throw new Error('turn settings updates require the step_model_switching feature');
      const turnId = textOf(params['turnId']);
      log(`turn/settings/update ${turnId} effort=${'effort' in params ? String(params['effort']) : '-'} serviceTier=${'serviceTier' in params ? String(params['serviceTier']) : '-'}`);
      return { status: waiting.has(turnId) && params['threadId'] === threadId ? 'applied' : 'targetUnavailable' };
    }
    case 'thread/prediction/request': {
      // The composer prediction (experimental): `CODEX_FAKE_PREDICTION=completed` answers empty, then a
      // notification with the text; `=failed` notifies `failed`; unset refuses the method like codex 0.169.
      const sourceTurnId = textOf(params['sourceTurnId']);
      log(`thread/prediction/request ${textOf(params['threadId'])} ${sourceTurnId}`);
      const mode = process.env['CODEX_FAKE_PREDICTION'];
      if (mode !== 'completed' && mode !== 'failed') throw new Error('thread/prediction/request is not implemented yet');
      if (!experimentalApi) throw new Error('thread/prediction/request requires experimentalApi capability');
      setTimeout(() => send({ method: 'thread/prediction/updated', params: { threadId: params['threadId'], sourceTurnId, result: mode === 'failed' ? { type: 'failed' } : { type: 'completed', text: `next after ${sourceTurnId}` } } }), 0);
      return {};
    }
    case 'turn/interrupt': {
      const turnId = textOf(params['turnId']);
      log(`turn/interrupt ${turnId}`);
      // `CODEX_FAKE_DEAF=1`: the request is answered and the turn goes on regardless.
      if (process.env['CODEX_FAKE_DEAF'] === '1') return {};
      const waiter = waiting.get(turnId);
      if (waiter === undefined) interrupted.add(turnId);
      else waiter();
      return {};
    }
    default:
      throw new Error(`the fake codex server does not implement ${method}`);
  }
}

let buffer = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', (chunk: string) => {
  buffer += chunk;
  for (;;) {
    const at = buffer.indexOf('\n');
    if (at < 0) break;
    const line = buffer.slice(0, at).trim();
    buffer = buffer.slice(at + 1);
    if (line.length === 0) continue;
    let message: Record<string, unknown>;
    try {
      message = JSON.parse(line) as Record<string, unknown>;
    } catch {
      continue;
    }
    const method = message['method'];
    const id = message['id'];
    if (typeof method === 'string' && id !== undefined && id !== null) {
      const params = message['params'];
      // A handler may answer later (a slow thread/start); the others answer in order.
      void Promise.resolve()
        .then(() => handle(method, params))
        .then(
          (result) => {
            if (method === 'turn/steer' && promptOf(params as Record<string, unknown>).includes('[steer-delta]')) {
              const turnId = (result as { turnId: string }).turnId;
              const delta = { method: 'item/agentMessage/delta', params: { threadId, turnId, itemId: 'msg-1', delta: 'Steer answered' } };
              process.stdout.write(`${JSON.stringify({ id, result })}\n${JSON.stringify(delta)}\n`);
            } else send({ id, result });
            const after = afterAnswer; afterAnswer = null; after?.();
          },
          (error: unknown) => send({ id, error: { code: (error as { code?: number }).code ?? -32601, message: (error as Error).message } }),
        );
      continue;
    }
    if (typeof method === 'string') {
      log(method);
      continue;
    }
    if (typeof id !== 'number') continue;
    const entry = pending.get(id);
    if (entry === undefined) continue;
    pending.delete(id);
    const error = message['error'];
    if (error !== undefined && error !== null) entry.reject(new Error(JSON.stringify(error)));
    else entry.resolve(message['result']);
  }
});
