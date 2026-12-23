import type { ImageAttachment, AgentCommand, MessageId, ToolDocument, Usage } from '@boite/contracts';
import { newId } from '../ids.ts';
import { answerText } from '../attachments.ts';
import type { Driver, TitleContext, TurnContext, TurnHandle, TurnResult } from './types.ts';
import { EchoProcess } from './echo-process.ts';

const CHUNK_SIZE = 16;
const CHUNK_DELAY_MS = 5;
/** A mochi's text comes in at most this many chunks: its first prompt, echoed whole 16 characters at a time, took 4 s. */
const MOCHI_CHUNKS = 100;
/** What a composed prompt writes between Boite's own text and the request (`threads/turn-context.ts`). */
const REQUEST_MARK = 'User request:\n';
/** Boite's own text comes in pieces this large: a new session's guide, 16 characters at a time, is some 250 waits, which a busy runner stretches past 5 s. */
const GUIDE_CHUNK_SIZE = 512;
const TOOL_DELAY_MS = 5;
/**
 * Between two pieces of a streamed tool input. Long enough that a client, a test
 * or a capture sees the JSON half-typed, short enough to keep the turn under a second.
 */
const TOOL_STREAM_DELAY_MS = 120;
/** What `[tool-stream]` types, one piece at a time, before the parsed input lands. */
const TOOL_STREAM_INPUT = '{"command":"echo streamed","description":"a streamed input"}';
const TOOL_STREAM_PIECES = 4;
const ERROR_MESSAGE = 'echo error requested';
const NOTICE_MESSAGE = 'echo notice requested';
/** The sentences the real agents fail with, so the fake's refusals read like theirs. */
const CAPACITY_MESSAGE = 'Selected model is at capacity. Please try a different model.';
const USAGE_LIMIT_MESSAGE = 'You\'ve hit your usage limit.';
/** Per thread, how many turns `[capacity:n]` already failed. */
const capacityFailures = new Map<string, number>();

/** What `[question]`, or the bare word `question`, asks: two options and a free field. */
const QUESTION_TEXT = 'Which shape should the echo take?';
const QUESTION_OPTIONS = [
  { id: 'short', label: 'Short', description: 'one line back' },
  { id: 'long', label: 'Long', description: 'the whole prompt back' },
];

/** What `[diff]` edits: three lines in, four out, the middle one changed. */
const DIFF_PATH = 'src/app.ts';
const DIFF_OLD = 'export function boot() {\n  return start();\n}';
const DIFF_NEW = "export function boot() {\n  return start({ warm: true });\n  log('booted');\n}";
/** What `[doc]` reads: six lines with a heading, a list and a code fence. */
const DOC_TITLE = 'README.md';
const DOC_TEXT = [
  '# README',
  '- the first item',
  '- the second item',
  '```ts',
  'export const answer = 42;',
  '```',
].join('\n');
/** What `[image]` captures: a 1 by 1 PNG, base64 with no `data:` prefix. */
const IMAGE_MIME = 'image/png';
const IMAGE_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';

/** The one command the fake acts on: `/shout <text>` comes back in capitals. */
const SHOUT = 'shout';
/** What the fake's title is made of: this prefix and the first words of the prompt. */
const TITLE_PREFIX = 'Echo:';
const TITLE_WORDS = 5;
/** What the fake lists as its `/name` commands, the way a real agent would on its first turn. */
const ECHO_COMMANDS: AgentCommand[] = [
  { name: SHOUT, description: 'The prompt back in capitals', hint: '<text>' },
  { name: 'whisper', description: 'The prompt back as it came', hint: null },
];

/** The tool `[permission-file:<path>]` asks for, a file read like an agent's. */
const ECHO_READ_TOOL = 'fake_read';

type Segment =
  | { kind: 'text'; text: string }
  | { kind: 'sleep'; ms: number }
  /** `[tool:400]` keeps the call running for 400 ms, the way a long command does. */
  | { kind: 'tool'; ms: number }
  | { kind: 'tool-stream' }
  /**
   * `[command:6000]` runs a command printing 120 lines, one every 50 ms (6 s, longer on a slow runner),
   * its card redrawn with the output's last 4,000 characters once a second:
   * what a driver streaming a command's output sends.
   */
  | { kind: 'command'; ms: number }
  | { kind: 'diff' }
  | { kind: 'doc' }
  | { kind: 'image' }
  /**
   * `[permission:2]` raises two cards at once, the way parallel tool calls do.
   * `[permission-file:/a/b.pdf|/a/c.pdf]` asks to read each file at once, so each card offers its folder.
   */
  | { kind: 'permission'; count: number; paths?: string[] }
  | { kind: 'question' }
  | { kind: 'think' }
  /** `[compact-unmeasured]` compacts and names no size after, like an agent that measures only at its next request. */
  | { kind: 'compact'; measured: boolean }
  | { kind: 'spawn'; command: string }
  /** `[process]`: the turn's text from here on comes through a child, as a real agent's does (`echo-process.ts`). */
  | { kind: 'process' }
  /** `[flood:N]`: N characters from that child as fast as its pipe goes. */
  | { kind: 'flood'; chars: number }
  | { kind: 'error' }
  /** `[notice]`: an error part the turn goes on after, the way pi's error notifications are. */
  | { kind: 'notice' }
  /** `[capacity:2]`: the first two turns of the thread that reach it fail as a model at capacity. */
  | { kind: 'capacity'; times: number }
  /** `[usage-limit:60000]`: the turn fails on a spent usage window that resets this many ms from now. */
  | { kind: 'usage-limit'; inMs: number };

/** What the fake's context meter says: a fixed window, and a token per character of the prompt on top of a floor. */
const CONTEXT_WINDOW = 2_000;

/** A fixed prompt cache lifetime, so the timer and its journal column have something to carry in tests. */
const PROMPT_CACHE = { ttlSeconds: 300, source: 'documented' } as const;
const CONTEXT_FLOOR = 100;
/** What `[compact]` claims it held before compacting and keeps after. */
const COMPACT_PRE_TOKENS = 1_800;
const COMPACT_POST_TOKENS = 300;
/**
 * Line `n` of `[command]`'s output: a build log line whose hash changes on
 * every line, so it deflates like real output rather than like a repeated
 * character.
 */
function commandLine(n: number): string {
  let hash = (Math.imul(n + 1, 2654435761) >>> 0).toString(16).padStart(8, '0');
  hash += (Math.imul(n + 7, 40503) >>> 0).toString(16).padStart(8, '0');
  return `   Compiling crate-${n % 97} v0.${n % 13}.${n % 7} (/work/target/debug/build/crate-${n % 97}-${hash}) in ${(n * 37) % 1000} ms\n`;
}

/** `[command]`: a printed line every 50 ms, a redraw of the last 4,000 characters every second. */
const COMMAND_LINE_MS = 50;
const COMMAND_BEAT_MS = 1_000;
const COMMAND_TAIL_CHARS = 4_000;
/** What a finished `[tool]` adds to the context the next request carries: its call and its result. */
const TOOL_CONTEXT_TOKENS = 25;

/**
 * A directive in brackets, plus the bare word `question`: the fake agent asks
 * one whenever a prompt mentions it, which is what the end to end run types.
 * A quoted `"question"` is a JSON value, such as the origin of the delegation
 * letter that tells a parent its child asks something: data, never a directive.
 */
const DIRECTIVE =
  /\[(?:sleep:\d+|tool-stream|tool(?::\d+)?|command:\d+|diff|doc|image|permission(?::\d+)?|permission-file:[^\]]+|question|think|compact(?:-unmeasured)?|spawn:[^\]]*|process|flood:\d+|error|notice|capacity:\d+|usage-limit:-?\d+)\]|(?<!")\bquestion\b(?!")/g;

function parsePrompt(prompt: string): Segment[] {
  const segments: Segment[] = [];
  // Historical directives are data: a stopped sleep or tool must not run again.
  const history = [...prompt.matchAll(/<(conversation-history|interrupted-user-messages|recent-history)>\n[\s\S]*?\n<\/\1>/g)];
  let last = 0;
  DIRECTIVE.lastIndex = 0;
  for (let match = DIRECTIVE.exec(prompt); match !== null; match = DIRECTIVE.exec(prompt)) {
    const at = match.index;
    if (history.some(block => at >= block.index && at < block.index + block[0].length)) continue;
    if (match.index > last) segments.push({ kind: 'text', text: prompt.slice(last, match.index) });
    const body = match[0].startsWith('[') ? match[0].slice(1, -1) : match[0];
    if (body.startsWith('sleep:')) segments.push({ kind: 'sleep', ms: Number(body.slice('sleep:'.length)) });
    else if (body.startsWith('spawn:')) segments.push({ kind: 'spawn', command: body.slice('spawn:'.length) });
    else if (body === 'process') segments.push({ kind: 'process' });
    else if (body.startsWith('flood:')) segments.push({ kind: 'flood', chars: Number(body.slice('flood:'.length)) });
    else if (body === 'tool-stream') segments.push({ kind: 'tool-stream' });
    else if (body.startsWith('command:')) segments.push({ kind: 'command', ms: Number(body.slice('command:'.length)) });
    else if (body === 'tool' || body.startsWith('tool:')) segments.push({ kind: 'tool', ms: body === 'tool' ? TOOL_DELAY_MS : Number(body.slice('tool:'.length)) });
    else if (body === 'diff') segments.push({ kind: 'diff' });
    else if (body === 'doc') segments.push({ kind: 'doc' });
    else if (body === 'image') segments.push({ kind: 'image' });
    else if (body.startsWith('permission-file:')) {
      const paths = body.slice('permission-file:'.length).split('|');
      segments.push({ kind: 'permission', count: paths.length, paths });
    }
    else if (body.startsWith('permission')) {
      const count = body.startsWith('permission:') ? Number(body.slice('permission:'.length)) : 1;
      segments.push({ kind: 'permission', count: Number.isInteger(count) && count > 0 ? count : 1 });
    }
    else if (body === 'question') segments.push({ kind: 'question' });
    else if (body === 'think') segments.push({ kind: 'think' });
    else if (body === 'compact' || body === 'compact-unmeasured') segments.push({ kind: 'compact', measured: body === 'compact' });
    else if (body === 'notice') segments.push({ kind: 'notice' });
    else if (body.startsWith('capacity:')) segments.push({ kind: 'capacity', times: Number(body.slice('capacity:'.length)) });
    else if (body.startsWith('usage-limit:')) segments.push({ kind: 'usage-limit', inMs: Number(body.slice('usage-limit:'.length)) });
    else segments.push({ kind: 'error' });
    last = match.index + match[0].length;
  }
  if (last < prompt.length) segments.push({ kind: 'text', text: prompt.slice(last) });
  return segments;
}

/** What the fake model claims to reason about: the prompt with its directives cut. */
function thinkingFor(prompt: string): string {
  DIRECTIVE.lastIndex = 0;
  return `thinking about: ${prompt.replace(DIRECTIVE, '').trim()}`;
}

function countWords(text: string): number {
  return text.split(/\s+/).filter((word) => word.length > 0).length;
}

interface RunState {
  stopped: boolean;
  ended: boolean;
  input: { text: string; attachments: ImageAttachment[] }[];
  waiters: Set<() => void>;
  /** The child `[process]` started, which the turn's text goes through. */
  agent: EchoProcess | null;
}

function sleep(ms: number, state: RunState): Promise<void> {
  if (state.stopped || ms <= 0) return Promise.resolve();
  return new Promise<void>((resolve) => {
    const wake = (): void => {
      clearTimeout(timer);
      state.waiters.delete(wake);
      resolve();
    };
    const timer = setTimeout(wake, ms);
    state.waiters.add(wake);
  });
}

/** Resolves null on `stop()`, so a driver waiting on an answer is not stuck. */
function untilStopped(state: RunState): Promise<null> {
  if (state.stopped) return Promise.resolve(null);
  return new Promise<null>((resolve) => {
    state.waiters.add(() => {
      resolve(null);
    });
  });
}

/** `text` in `count` pieces, the last one taking the remainder. */
function splitInto(text: string, count: number): string[] {
  const size = Math.ceil(text.length / count);
  const pieces: string[] = [];
  for (let at = 0; at < text.length; at += size) pieces.push(text.slice(at, at + size));
  return pieces;
}

function shellFor(command: string): { cmd: string; args: string[] } {
  if (process.platform === 'win32') return { cmd: 'cmd', args: ['/c', command] };
  return { cmd: 'sh', args: ['-c', command] };
}

/**
 * What the fake calls a thread: `Echo:` and the first five words of the
 * prompt, its directives cut. Null on a prompt with no word, which is what
 * makes the core fall back to its own cut.
 */
export function echoTitle(prompt: string): string | null {
  DIRECTIVE.lastIndex = 0;
  const words = prompt.replace(DIRECTIVE, ' ').split(/\s+/).filter((word) => word.length > 0);
  if (words.length === 0) return null;
  return `${TITLE_PREFIX} ${words.slice(0, TITLE_WORDS).join(' ')}`;
}

/** Deterministic driver for tests and benches. It never reaches the network. */
export const echoDriver: Driver = {
  sideQuestion: async ctx => `Side answer: ${ctx.question}`,
  protocol: 'echo',
  // A step boundary follows each `[tool]`, where the core may swap in a copy compacted in the background.
  capabilities: { stepSwap: true },
  startTurn(ctx: TurnContext): TurnHandle {
    const state: RunState = { stopped: false, ended: false, input: [], waiters: new Set(), agent: null };
    const done = run(ctx, state).finally(() => state.agent?.end(state.stopped));
    return {
      done,
      async setPermissionMode(mode) {
        if (state.stopped || state.ended) return false;
        ctx.thread.permissionMode = mode;
        return true;
      },
      async applySettings(change) {
        if (state.stopped || state.ended) return {};
        if ('effort' in change) ctx.thread.effort = change.effort ?? null;
        if ('speed' in change) ctx.thread.speed = change.speed ?? null;
        return change;
      },
      async steer(text, attachments = []) {
        if (state.stopped || state.ended) return false;
        state.input.push({ text, attachments });
        return true;
      },
      stop(): void {
        state.stopped = true;
        state.agent?.cancel();
        for (const wake of [...state.waiters]) wake();
      },
    };
  },
  title(ctx: TitleContext): Promise<string | null> {
    const title = echoTitle(ctx.prompt);
    if (title === null || !ctx.nameBranch) return Promise.resolve(title);
    const slug = title.slice(TITLE_PREFIX.length).trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').slice(0, 40).replace(/^-+|-+$/g, '') || 'update';
    return Promise.resolve(JSON.stringify({ title, needsRefinement: false, branch: slug }));
  },
};

async function run(ctx: TurnContext, state: RunState): Promise<TurnResult> {
  // Resuming at an entry forks, as Claude does: the copy is named after the cut.
  let sessionId = ctx.sessionId !== null && ctx.resumeAt ? `${ctx.sessionId}~${ctx.resumeAt}` : ctx.sessionId ?? `echo-${ctx.thread.id}`;
  const messageId: MessageId = ctx.emit.startMessage('assistant');
  let nextIndex = 0;
  let textIndex: number | null = null;
  let streamed = '';
  let contextTokens = CONTEXT_FLOOR + ctx.prompt.length;
  /** False after `[compact-unmeasured]` until a tool's request measures again. */
  let measured = true;

  const usage = (): Usage => ({
    inputTokens: countWords(ctx.prompt),
    outputTokens: countWords(streamed),
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    costUsdEquivalent: null,
  });

  const delta = (chunk: string): void => {
    if (textIndex === null) {
      textIndex = nextIndex;
      nextIndex += 1;
      ctx.emit.part(messageId, textIndex, { type: 'text', text: '' });
    }
    streamed += chunk;
    ctx.emit.delta(messageId, textIndex, chunk);
  };

  const writeText = async (text: string): Promise<void> => {
    if (text.length === 0) return;
    if (state.agent !== null) {
      await state.agent.stream({ text }, delta);
      return;
    }
    const size = ctx.thread.agentSessionId === undefined ? CHUNK_SIZE : Math.max(CHUNK_SIZE, Math.ceil(text.length / MOCHI_CHUNKS));
    const request = text.indexOf(REQUEST_MARK), guideEnd = request < 0 ? 0 : request + REQUEST_MARK.length;
    for (let at = 0; at < text.length;) {
      if (state.stopped) return;
      const end = at < guideEnd ? Math.min(at + GUIDE_CHUNK_SIZE, guideEnd) : at + size;
      delta(text.slice(at, end));
      at = end;
      await sleep(CHUNK_DELAY_MS, state);
    }
  };

  const takeIndex = (): number => {
    textIndex = null;
    const index = nextIndex;
    nextIndex += 1;
    return index;
  };

  /** One thinking part, in two deltas, so a client sees it grow like real reasoning. */
  const writeThinking = async (text: string): Promise<void> => {
    const index = takeIndex();
    ctx.emit.part(messageId, index, { type: 'thinking', text: '' });
    const cut = Math.ceil(text.length / 2);
    for (const chunk of [text.slice(0, cut), text.slice(cut)]) {
      if (state.stopped || chunk.length === 0) return;
      ctx.emit.delta(messageId, index, chunk);
      await sleep(CHUNK_DELAY_MS, state);
    }
  };

  /** One tool that lands whole, carrying the documents it produced. */
  const documentTool = async (
    name: string,
    input: unknown,
    output: string,
    documents: ToolDocument[],
  ): Promise<void> => {
    const index = takeIndex();
    const toolId = newId('tool_');
    ctx.emit.part(messageId, index, {
      type: 'tool',
      toolId,
      name,
      input,
      output: null,
      status: 'running',
      documents,
    });
    await sleep(TOOL_DELAY_MS, state);
    if (state.stopped) return;
    ctx.emit.part(messageId, index, {
      type: 'tool',
      toolId,
      name,
      input,
      output,
      status: 'done',
      documents,
    });
  };

  // What a real agent lists on its first message: the fake takes two commands.
  ctx.commands(ECHO_COMMANDS);
  const shouted = ctx.prompt.startsWith(`/${SHOUT} `) ? ctx.prompt.slice(SHOUT.length + 2) : null;
  const prompt = shouted === null ? ctx.prompt : shouted.toUpperCase();

  // An image is named back the way an agent that read it would: format and weight.
  for (const attachment of ctx.attachments) {
    if (state.stopped) break;
    const bytes = Buffer.from(attachment.data, 'base64').length;
    await writeText(`[image ${attachment.mimeType}, ${bytes} bytes${attachment.name === null ? '' : `, ${attachment.name}`}] `);
  }

  for (const segment of parsePrompt(prompt)) {
    if (state.stopped) break;
    switch (segment.kind) {
      case 'text':
        await writeText(segment.text);
        break;
      case 'sleep':
        await sleep(segment.ms, state);
        break;
      case 'think':
        await writeThinking(thinkingFor(ctx.prompt));
        break;
      case 'compact':
        ctx.emit.part(messageId, takeIndex(), {
          type: 'compaction',
          // threads.compact sends `[compact]` too: that one is the user's.
          trigger: ctx.turn.execution?.operation === 'compact' ? 'manual' : 'auto',
          preTokens: COMPACT_PRE_TOKENS,
          postTokens: segment.measured ? COMPACT_POST_TOKENS : null,
        });
        contextTokens = COMPACT_POST_TOKENS;
        measured = segment.measured;
        break;
      case 'tool': {
        const index = takeIndex();
        const toolId = newId('tool_');
        ctx.emit.part(messageId, index, {
          type: 'tool',
          toolId,
          name: 'fake_tool',
          input: { echo: true },
          output: null,
          status: 'running',
        });
        await sleep(segment.ms, state);
        if (state.stopped) break;
        ctx.emit.part(messageId, index, {
          type: 'tool',
          toolId,
          name: 'fake_tool',
          input: { echo: true },
          output: 'ok',
          status: 'done',
        });
        contextTokens += TOOL_CONTEXT_TOKENS;
        measured = true;
        // The step's tool result is in; the next model request would go out now.
        if (ctx.step) {
          ctx.context({ tokens: contextTokens, window: CONTEXT_WINDOW });
          const decision = await Promise.race([ctx.step({ checkpoint: { sessionId, entry: toolId }, tokens: contextTokens, window: CONTEXT_WINDOW }), untilStopped(state)]);
          // The compacted session goes on from here: the summary, then the tail as its first message.
          if (decision) {
            sessionId = decision.swap.sessionId;
            // A copy that named no size leaves the meter pending until a later request measures it.
            contextTokens = decision.swap.postTokens ?? COMPACT_POST_TOKENS;
            measured = decision.swap.postTokens !== null;
          }
        }
        break;
      }
      case 'command': {
        const index = takeIndex();
        const toolId = newId('tool_');
        const input = { command: 'echo build' };
        const draw = (output: string | null, status: 'running' | 'done'): void =>
          ctx.emit.part(messageId, index, { type: 'tool', toolId, name: 'Bash', input, output, status });
        draw(null, 'running');
        let output = '';
        let line = 0;
        // A line per beat of the clock, counted: a slow runner takes longer but prints the same lines.
        const lines = Math.ceil(segment.ms / COMMAND_LINE_MS);
        let beat = Date.now() + COMMAND_BEAT_MS;
        while (!state.stopped && line < lines) {
          await sleep(COMMAND_LINE_MS, state);
          if (state.stopped) break;
          output += commandLine(line++);
          if (Date.now() < beat) continue;
          beat += COMMAND_BEAT_MS;
          draw(output.slice(-COMMAND_TAIL_CHARS), 'running');
        }
        if (state.stopped) break;
        draw(output, 'done');
        contextTokens += TOOL_CONTEXT_TOKENS;
        break;
      }
      case 'tool-stream': {
        // The Claude driver's shape: the block opens with no input, the JSON
        // arrives as deltas, then the parsed input replaces the streamed text.
        const index = takeIndex();
        const toolId = newId('tool_');
        ctx.emit.part(messageId, index, {
          type: 'tool',
          toolId,
          name: 'Bash',
          input: {},
          inputText: '',
          output: null,
          status: 'running',
        });
        for (const piece of splitInto(TOOL_STREAM_INPUT, TOOL_STREAM_PIECES)) {
          await sleep(TOOL_STREAM_DELAY_MS, state);
          if (state.stopped) break;
          ctx.emit.delta(messageId, index, piece);
        }
        // The whole json is on screen for one cadence before the parsed input
        // takes its place, the way a block stop precedes the assistant frame.
        await sleep(TOOL_STREAM_DELAY_MS, state);
        if (state.stopped) break;
        const parsed: unknown = JSON.parse(TOOL_STREAM_INPUT);
        ctx.emit.part(messageId, index, {
          type: 'tool',
          toolId,
          name: 'Bash',
          input: parsed,
          inputText: null,
          output: null,
          status: 'running',
        });
        await sleep(TOOL_DELAY_MS, state);
        if (state.stopped) break;
        ctx.emit.part(messageId, index, {
          type: 'tool',
          toolId,
          name: 'Bash',
          input: parsed,
          inputText: null,
          output: 'streamed',
          status: 'done',
        });
        break;
      }
      case 'diff':
        await documentTool(
          'Edit',
          { file_path: DIFF_PATH, old_string: DIFF_OLD, new_string: DIFF_NEW },
          'edited 1 file',
          [{ kind: 'diff', path: DIFF_PATH, oldText: DIFF_OLD, newText: DIFF_NEW }],
        );
        break;
      case 'doc':
        await documentTool('Read', { file_path: DOC_TITLE }, `read ${DOC_TITLE}`, [
          { kind: 'markdown', title: DOC_TITLE, text: DOC_TEXT },
        ]);
        break;
      case 'image':
        await documentTool('Screenshot', { region: 'window' }, 'captured the window', [
          { kind: 'image', mimeType: IMAGE_MIME, data: IMAGE_BASE64, alt: 'one pixel' },
        ]);
        break;
      case 'permission': {
        // Auto hands the agent its own mode that runs every call: like Claude
        // under it, the fixture asks nothing, so Auto never waits on a card.
        if (ctx.thread.permissionMode === 'yolo' || ctx.thread.permissionMode === 'bypassPermissions') {
          await writeText('allowed');
          break;
        }
        // Every card is raised before any is awaited, so `[permission:2]` is
        // two open at once: what an agent asking for two parallel tool calls
        // does, and what the thread status has to survive.
        const cards = [];
        for (let card = 0; card < segment.count; card += 1) {
          const path = segment.paths?.[card];
          const toolName = path === undefined ? 'fake_tool' : ECHO_READ_TOOL;
          const ticket = path === undefined
            ? ctx.requestPermission(toolName, { echo: true }, 'the echo driver asks for a fake tool')
            : ctx.requestPermission(toolName, { file_path: path }, `the echo driver asks to read ${path}`, path);
          const index = takeIndex();
          ctx.emit.part(messageId, index, {
            type: 'permission',
            requestId: ticket.requestId,
            toolName,
            decision: null,
          });
          cards.push({ ticket, index, toolName });
        }
        // Each card settles as its own answer lands, the way an agent's call
        // goes on once approved: answering one leaves no stale part behind.
        const decisions = await Promise.all(cards.map(async ({ ticket, index, toolName }) => {
          const decision = await ticket;
          ctx.emit.part(messageId, index, {
            type: 'permission',
            requestId: ticket.requestId,
            toolName,
            decision,
          });
          return decision;
        }));
        await writeText(decisions.every((decision) => decision === 'allow') ? 'allowed' : 'denied');
        break;
      }
      case 'question': {
        const ticket = ctx.askQuestion({
          text: QUESTION_TEXT,
          options: QUESTION_OPTIONS,
          allowText: true,
          multiple: false,
        });
        const index = takeIndex();
        ctx.emit.part(messageId, index, {
          type: 'question',
          questionId: ticket.questionId,
          text: QUESTION_TEXT,
          options: QUESTION_OPTIONS,
          allowText: true,
          multiple: false,
          answer: null,
        });
        // A stop while the card is open ends the wait: the pending question is
        // cancelled with the turn, and the driver settles instead of hanging.
        const answer = await Promise.race([ticket, untilStopped(state)]);
        ctx.emit.part(messageId, index, {
          type: 'question',
          questionId: ticket.questionId,
          text: QUESTION_TEXT,
          options: QUESTION_OPTIONS,
          allowText: true,
          multiple: false,
          answer,
        });
        // The answer echoed back, which is what a test and a capture read.
        if (answer === null) await writeText('question cancelled');
        else await writeText(`answered ${[...answer.optionIds, answerText(answer)].filter((p) => p.length > 0).join(' ')}`);
        break;
      }
      case 'spawn': {
        const shell = shellFor(segment.command);
        const child = ctx.spawn(shell.cmd, shell.args, { agentRoot: false });
        const output = await Promise.race([new Response(child.proc.stdout).text(), untilStopped(state)]);
        if (output === null || state.stopped) {
          // A stop does not wait for the child: the thread's tree goes, and
          // nothing is written, the way a real driver ends its tool.
          ctx.killTree?.();
          break;
        }
        await child.exited;
        await writeText(output);
        break;
      }
      case 'process':
        state.agent ??= new EchoProcess(ctx, ctx.thread.cwd);
        break;
      case 'flood':
        state.agent ??= new EchoProcess(ctx, ctx.thread.cwd);
        await state.agent.stream({ flood: segment.chars }, delta);
        break;
      case 'notice':
        ctx.emit.part(messageId, takeIndex(), { type: 'error', message: NOTICE_MESSAGE });
        break;
      case 'error': {
        const index = takeIndex();
        ctx.emit.part(messageId, index, { type: 'error', message: ERROR_MESSAGE });
        ctx.emit.complete(messageId, 'error');
        state.ended = true;
        return { status: 'error', sessionId, usage: usage(), error: ERROR_MESSAGE };
      }
      case 'capacity': {
        const failed = capacityFailures.get(ctx.thread.id) ?? 0;
        if (failed >= segment.times) break;
        capacityFailures.set(ctx.thread.id, failed + 1);
        ctx.emit.part(messageId, takeIndex(), { type: 'error', message: CAPACITY_MESSAGE });
        ctx.emit.complete(messageId, 'error');
        state.ended = true;
        return { status: 'error', sessionId, usage: usage(), error: CAPACITY_MESSAGE, refusal: { kind: 'capacity' } };
      }
      case 'usage-limit': {
        ctx.emit.part(messageId, takeIndex(), { type: 'error', message: USAGE_LIMIT_MESSAGE });
        ctx.emit.complete(messageId, 'error');
        state.ended = true;
        return { status: 'error', sessionId, usage: usage(), error: USAGE_LIMIT_MESSAGE, refusal: { kind: 'usage-limit', resetsAt: Date.now() + segment.inMs } };
      }
    }
    while (!state.stopped && state.input.length) {
      const input = state.input.shift()!;
      for (const image of input.attachments) await writeText(`[image ${image.mimeType}, ${Buffer.from(image.data, 'base64').length} bytes] `);
      await writeText(input.text);
    }
    const notice = state.stopped ? null : ctx.coordination?.();
    if (notice) await writeText(notice);
  }

  state.ended = true;
  ctx.emit.complete(messageId, 'complete');
  if (measured) ctx.context({ tokens: contextTokens, window: CONTEXT_WINDOW });
  return { status: state.stopped ? 'stopped' : 'done', sessionId, usage: usage(), promptCache: PROMPT_CACHE };
}
