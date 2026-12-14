/*
 * Commands the user runs from the composer, typed after `!` (`terminals.run`).
 * Each runs once in the thread's working directory, in the shell its terminal
 * starts, with that terminal's environment, and ends as a `system` message of
 * the thread holding the command and what it printed. No agent turn starts and
 * no model reads it then. Each run has its own trace id under the thread's
 * terminals (`threadRunId`), so stopping one never takes a shell or a turn.
 */

import { existsSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import {
  MAX_THREAD_RUNS, TERMINAL_RUN_COMMAND_MAX, TERMINAL_RUN_OUTPUT_MAX, TERMINAL_RUN_TIMEOUT_MS, threadRunId,
  type Message, type MessageId, type MessagePart, type ThreadId, type UserRun,
} from '@boite/contracts';
import type { Core } from './core.ts';
import { invalidParams, messageOf, refused } from './errors.ts';
import { newId } from './ids.ts';
import type { Shell } from './terminals.ts';

/** CSI and OSC sequences and the two-byte escapes: a pipe gets few, but some tools color anyway. */
const ESCAPES = /\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]/g;

/** What the shell is given to run `command` once and exit. */
export function runArgs(shell: Shell, command: string): string[] {
  if (shell.kind === 'powershell') return [...shell.args, '-NonInteractive', '-Command', command];
  if (shell.kind === 'cmd') return ['/d', '/s', '/c', command];
  return [...shell.args, '-c', command];
}

/**
 * Output as a reader sees it: escapes dropped, Windows line ends made plain,
 * and a line a progress bar rewrote with `\r` kept as it was last drawn.
 */
export function plainOutput(text: string): string {
  return text.replace(ESCAPES, '').replace(/\r\n/g, '\n')
    .split('\n').map(line => line.includes('\r') ? line.split('\r').filter(Boolean).at(-1) ?? '' : line).join('\n');
}

/** The last `max` characters of what came, and how many before them went. */
export class OutputTail {
  #chunks: string[] = [];
  #length = 0;
  dropped = 0;
  constructor(private readonly max = TERMINAL_RUN_OUTPUT_MAX) {}

  push(text: string): void {
    if (!text) return;
    this.#chunks.push(text);
    this.#length += text.length;
    while (this.#chunks.length > 1 && this.#length - this.#chunks[0]!.length >= this.max) {
      const first = this.#chunks.shift()!;
      this.#length -= first.length;
      this.dropped += first.length;
    }
  }

  text(): string {
    const whole = this.#chunks.join('');
    if (whole.length <= this.max) return whole;
    // A cut inside a line starts on the next one, so the tail reads from a line's start.
    const cut = whole.length - this.max;
    const next = whole.indexOf('\n', cut);
    const at = next >= 0 && next - cut < 4096 ? next + 1 : cut;
    this.dropped += at;
    return whole.slice(at);
  }
}

interface Run {
  threadId: ThreadId;
  procId: ThreadId;
  stopped: UserRun['stopped'] | undefined;
  done: Promise<void>;
}

export class TerminalRuns {
  readonly #runs = new Map<string, Run>();

  constructor(private readonly core: Core, private readonly shell: () => Shell, private readonly env: (threadId: ThreadId) => Record<string, string | undefined>) {}

  /** How many commands the thread's composer runs now. */
  running(threadId: ThreadId): number {
    return [...this.#runs.values()].filter(run => run.threadId === threadId).length;
  }

  start(threadId: ThreadId, command: unknown): { runId: string; messageId: MessageId } {
    if (typeof command !== 'string' || command.trim().length === 0) {
      throw invalidParams('terminals.run.command: expected a command line', { field: 'command', expected: 'a command line' });
    }
    if (command.length > TERMINAL_RUN_COMMAND_MAX || command.includes('\0')) {
      throw invalidParams(`terminals.run.command: expected at most ${TERMINAL_RUN_COMMAND_MAX} characters and no NUL`, { field: 'command', expected: `at most ${TERMINAL_RUN_COMMAND_MAX} characters` });
    }
    const thread = this.core.threads.require(threadId);
    this.core.threads.machineMoves.assertWritable(threadId);
    if (thread.archived) throw refused(`terminals.run needs an active thread, ${threadId} is archived`, { threadId, field: 'archived', expected: false });
    if (!this.core.journal.lastTurn(threadId, true)) throw refused('terminals.run needs a thread with a turn', { threadId });
    if (!existsSync(thread.cwd)) throw refused(`the working directory ${thread.cwd} does not exist any more`, { threadId, cwd: thread.cwd });
    if (this.running(threadId) >= MAX_THREAD_RUNS) {
      throw refused(`terminals.run runs at most ${MAX_THREAD_RUNS} commands per thread at once`, { threadId, field: 'running', expected: `fewer than ${MAX_THREAD_RUNS}` });
    }
    const line = command.trim();
    const runId = `run-${randomBytes(6).toString('hex')}`;
    const procId = threadRunId(threadId, runId) as ThreadId;
    const shell = this.shell();
    let spawned;
    try {
      spawned = this.core.procs.spawnPiped(procId, shell.exe, runArgs(shell, line), { cwd: thread.cwd, env: this.env(threadId), agentRoot: false });
    } catch (error) {
      throw refused(`terminals.run could not start ${shell.exe}: ${messageOf(error)}`, { threadId, field: 'shell' });
    }
    spawned.proc.stdin.end();
    const messageId = newId('msg_') as MessageId, startedAt = Date.now();
    const run: Run = { threadId, procId, stopped: undefined, done: Promise.resolve() };
    const tail = new OutputTail();
    const read = async (stream: ReadableStream<Uint8Array>) => {
      const decoder = new TextDecoder();
      for await (const chunk of stream) tail.push(decoder.decode(chunk, { stream: true }));
      tail.push(decoder.decode());
    };
    const timer = setTimeout(() => { run.stopped ??= 'timeout'; this.core.procs.killTree(procId); }, TERMINAL_RUN_TIMEOUT_MS);
    timer.unref?.();
    run.done = Promise.all([spawned.exited, read(spawned.proc.stdout), read(spawned.proc.stderr)])
      .then(([code]) => this.#finish(run, messageId, line, plainOutput(tail.text()), tail.dropped, code, startedAt))
      .catch(error => this.core.bus.emit('core.log', { level: 'warn', message: `terminals.run ${runId} could not record its result: ${messageOf(error)}`, source: 'process', event: 'run.failed', at: Date.now() }))
      .finally(() => { clearTimeout(timer); this.#runs.delete(runId); });
    this.#runs.set(runId, run);
    return { runId, messageId };
  }

  stop(threadId: ThreadId, runId: unknown): { stopped: boolean } {
    if (typeof runId !== 'string' || runId.length === 0) throw invalidParams('terminals.runStop.runId: expected a run id', { field: 'runId' });
    this.core.threads.require(threadId);
    const run = this.#runs.get(runId);
    if (!run || run.threadId !== threadId) return { stopped: false };
    run.stopped ??= 'user';
    this.core.procs.killTree(run.procId);
    return { stopped: true };
  }

  /** Stops the thread's commands: it was archived or removed. Their results are dropped. */
  async stopThread(threadId: ThreadId): Promise<void> {
    const runs = [...this.#runs.values()].filter(run => run.threadId === threadId);
    for (const run of runs) { run.stopped ??= 'user'; this.core.procs.killTree(run.procId); }
    await Promise.allSettled(runs.map(run => run.done));
  }

  async closeAll(): Promise<void> {
    const runs = [...this.#runs.values()];
    for (const run of runs) this.core.procs.killTree(run.procId);
    await Promise.allSettled(runs.map(run => run.done));
  }

  #finish(run: Run, messageId: MessageId, command: string, output: string, omitted: number, code: number | null, startedAt: number): void {
    const core = this.core, threadId = run.threadId;
    if (core.stopping || core.journal.isClosed()) return;
    const thread = core.journal.getThread(threadId);
    const turn = thread && !thread.archived ? core.journal.lastTurn(threadId, true) : null;
    if (!turn) return;
    const finishedAt = Date.now();
    const exitCode = run.stopped ? null : code;
    const userRun: UserRun = { ...(run.stopped ? { stopped: run.stopped } : {}), ...(omitted > 0 ? { omitted } : {}) };
    const part: MessagePart = core.secrets.maskPart(threadId, {
      type: 'tool', toolId: `user-${messageId}`, name: 'Bash', input: { command }, output,
      status: exitCode === 0 ? 'done' : 'error', exitCode, startedAt, finishedAt, userRun,
    });
    const message: Message = { id: messageId, threadId, turnId: turn.id, role: 'system', parts: [part], state: 'complete', createdAt: finishedAt };
    core.journal.append({ type: 'terminal.ran', threadId, version: 1, payload: { messageId, exitCode, stopped: run.stopped ?? null } }, () => core.journal.putMessage(message));
    if (core.threads.runner.handles.has(threadId) && core.journal.getTurn(turn.id)?.status === 'running') {
      core.threads.runner.answerAfter.set(turn.id, message.createdAt);
    }
    core.bus.emit('message.started', message);
    core.bus.emit('message.completed', { threadId, messageId, state: 'complete' });
  }
}
