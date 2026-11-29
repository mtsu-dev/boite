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
import { piArgs, piArgValue } from '../../src/drivers/pi/args.ts';
import { instructionsOf } from './history.ts';

const DIRECTIVE = /\[(agents|tool|thought|usage|slow|crash|splitcrash|ask|select|input|editor|retry|giveup|deaf|noclear|notify|timeout|compacted|swapped|taken)\]/g;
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
  | 'taken';

let toolCounter = 0;
let dialogCounter = 0;
/** What `get_state` reports as `isStreaming`: true from the prompt's answer to `agent_settled`, as in pi. */
let streaming = false;
/** Set by `[deaf]`: `abort` gets no answer at all. */
let deaf = false;
/** Set by `[noclear]`: `clear_queue` is refused. */
let noClear = false;
let hangClear = false;
let hangStats = false;
/** Set by `--thinking` and `set_thinking_level`, reset by `set_model` as pi does, reported by `get_state`. */
let thinkingLevel = (() => {
  // As pi's parser: the last valid `--thinking` value, a warning for any other.
  let level = 'medium';
  for (let i = 0; i < process.argv.length - 1; i++) {
    if (process.argv[i] === '--append-system-prompt') { i++; continue; }
    if (process.argv[i] !== '--thinking') continue;
    const value = process.argv[++i]!;
    if (['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'].includes(value)) level = value;
  }
  return level;
})();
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
for (const [index, arg] of process.argv.entries()) {
  if (arg === '--extension') log(`extension ${process.argv[index + 1] ?? ''}`);
}
if (process.env['BOITE_COMPACTION'] !== undefined) log(`compaction ${process.env['BOITE_COMPACTION']}`);

// ---------------------------------------------------------------------------
// The transport
// ---------------------------------------------------------------------------

function send(payload: unknown): void {
  process.stdout.write(`${JSON.stringify(payload)}\n`);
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
  MODELS.splice(at, process.env['PI_FAKE_CASE'] === 'only' ? 1 : 0, { ...MODELS[0]!, provider: 'fake-b', id: 'Plain', name: 'Fake Plain Vision', reasoning: false });
}
// `PI_FAKE_GONE=<provider>/<id>`: that model is no longer listed, and pi runs `--model` naming it as a custom model of
// that id with another model's capabilities, as pi 1.6.1 does for an id its provider does not list: `PI_FAKE_GONE_AS`'s,
// else the first model's.
const gone = process.env['PI_FAKE_GONE'] ?? '';
const goneLike = MODELS.find(model => model.id === process.env['PI_FAKE_GONE_AS']) ?? MODELS[0]!;
if (gone) MODELS.splice(MODELS.findIndex(entry => `${entry.provider}/${entry.id}` === gone), 1);
/** A level as pi bounds it to the model it runs. */
const bounded = (level: string) => caseless && running.reasoning === false ? 'off' : level;
/** The model the session is on, which is the one pi reports as current. */
const CURRENT = MODELS.find(model => model.id === process.env['PI_FAKE_CURRENT']) ?? MODELS[0]!;
/** What `get_state` reports: the pair `--provider`/`--model` named, else the longest provider spelling the text, as pi. */
let running = (() => {
  const text = model.replace(/:[a-z]+$/, ''), provider = flag('--provider');
  const same = (a: string, b: string) => caseless ? a.toLowerCase() === b.toLowerCase() : a === b;
  const spelled = MODELS.filter(entry => same(`${entry.provider}/${entry.id}`, text) && (provider === '' || entry.provider === provider));
  if (gone && text === gone && spelled.length === 0) {
    const [provider, id] = [gone.slice(0, gone.indexOf('/')), gone.slice(gone.indexOf('/') + 1)];
    return { ...goneLike, provider, id, name: id };
  }
  return spelled.sort((a, b) => b.provider.length - a.provider.length)[0] ?? CURRENT;
})();
thinkingLevel = bounded(thinkingLevel);
/** `--model provider/id[:level]` without its level, or the current model. */
const answering = model.length === 0 ? `${CURRENT.provider}/${CURRENT.id}` : model.replace(/:[a-z]+$/, '');
const CURRENT_LEVELS = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];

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
    for (const entry of [{ role: 'user', content: activePrompt }, message]) {
      const id = crypto.randomUUID();
      appendFileSync(sessionFile, `${JSON.stringify({ type: 'message', id, parentId: leaf, timestamp, message: entry })}\n`);
      leaf = id;
    }
  }
  send({ type: 'turn_end', message, toolResults: [] });
  send({ type: 'agent_end', messages: [message], willRetry: false });
  streaming = false;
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
  if (silent && existsSync(silent) && readFileSync(silent, 'utf8').trim() === type) { log(`${type} unanswered`); return; }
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
      running = found;
      thinkingLevel = bounded('medium');
      send({ id, type: 'response', command: 'set_model', success: true, data: found });
      return;
    }
    case 'set_thinking_level': {
      thinkingLevel = bounded(textOf(message['level']));
      log(`level ${thinkingLevel}`);
      send({ id, type: 'response', command: 'set_thinking_level', success: true });
      return;
    }
    case 'get_session_stats': {
      if (hangStats) return;
      send({
        id,
        type: 'response',
        command: 'get_session_stats',
        success: true,
        data: { sessionId, sessionFile, contextUsage: { tokens: 4321, contextWindow: 200000, percent: 2.16 } },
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
      if (caseless || gone) log(`prompt on ${running.provider}/${running.id} ${thinkingLevel}${oneShot ? ' one-shot' : ''}`);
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
      const text = textOf(message['message']);
      if (text.includes('[small]')) log('small-session');
      if (process.env['PI_FAKE_LOG']) rmSync(`${process.env['PI_FAKE_LOG']}.compacted`, { force: true });
      const instructions = oneShot ? '' : instructionsOf(text);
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
      // `PI_FAKE_STATE_REMOVES` names a file removed once pi has started, as a setting changed while a probe runs.
      const removes = process.env['PI_FAKE_STATE_REMOVES'];
      if (removes) rmSync(removes, { force: true });
      // `PI_FAKE_SLOW_STATE` (ms) holds each answer, so a test can act while the driver waits for it.
      const slowState = Number(process.env['PI_FAKE_SLOW_STATE'] ?? 0);
      if (slowState > 0) log('state asked');
      const answer = (): void => send({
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
      });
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

// pi runs its `session_shutdown` hooks before it exits, and they may still write the session file. pi 1.6.1's rpc
// mode shuts down so on SIGTERM and on the end of its input alike (rpc-mode.js `onInputEnd`): a closed stdin read
// first must not let the process slip out without them.
const slowExit = Number(process.env['PI_FAKE_SLOW_EXIT'] ?? 0);
let shuttingDown = false;
function shutDown(): void {
  if (shuttingDown) return;
  shuttingDown = true;
  log(`shutting down ${sessionId}`);
  setTimeout(() => { log(`exited ${sessionId}`); process.exit(0); }, slowExit);
}
if (slowExit > 0 && !oneShot && sessionId) {
  process.on('SIGTERM', shutDown);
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
