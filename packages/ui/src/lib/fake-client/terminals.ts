/** The fake shells a thread or a sign-in opens. */
import { MAX_THREAD_RUNS, MAX_THREAD_TERMINALS, RpcErrorCode, TERMINAL_RUN_COMMAND_MAX, THREAD_TERMINAL_KEY, isThreadTerminal, threadTerminalId, type Message, type MessageId, type ThreadId, type UserRun } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext, FakeMethods } from './context';
import { announceSignIn } from './accounts';
import { refusal } from './shared';

/** The shell goes; a sign-in one leaves its account signed in, as the real CLI would. */
export function closeTerminal(ctx: FakeContext, id: string): void {
  if (!ctx.terminals.delete(id)) return;
  ctx.emit('terminal.exited', { id, exitCode: 0 });
  if (!id.startsWith('login:')) return;
  const account = ctx.accounts.find((a) => `login:${a.id}` === id);
  if (!account) return;
  // As the core's check after the terminal closes: pi wrote its credential
  // store when it started, which names no one.
  account.status = 'ok';
  if (account.providerId !== 'pi' && account.providerId !== 'antigravity') account.identity = 'you@example.com';
  announceSignIn(ctx, account);
}

/** Every shell of the thread goes, as the core's `closeThread` does on archive; its composer's commands stop unrecorded. */
export function closeThreadTerminals(ctx: FakeContext, threadId: ThreadId): void {
  for (const id of [...ctx.terminals.keys()]) if (isThreadTerminal(threadId, id)) closeTerminal(ctx, id);
  for (const [runId, run] of runsOf(ctx)) if (run.threadId === threadId) { clearTimeout(run.timer); runsOf(ctx).delete(runId); }
}

interface FakeRun { threadId: ThreadId; timer: ReturnType<typeof setTimeout>; finish: (stopped?: UserRun['stopped']) => void }
const RUNS = new WeakMap<FakeContext, Map<string, FakeRun>>();
function runsOf(ctx: FakeContext): Map<string, FakeRun> {
  let runs = RUNS.get(ctx);
  if (!runs) RUNS.set(ctx, runs = new Map());
  return runs;
}

/**
 * What a fake command prints and how it ends: `echo` its words, `fail` exit 1,
 * `sleep N` waits N seconds (until Stop), anything else names itself.
 */
function fakeRun(command: string): { output: string; exitCode: number; ms: number } {
  const echo = /^echo\s+(.*)$/.exec(command);
  if (echo) return { output: `${echo[1]}\n`, exitCode: 0, ms: 150 };
  if (command.startsWith('fail')) return { output: `${command}: command failed\n`, exitCode: 1, ms: 150 };
  const sleep = /^sleep\s+(\d+)/.exec(command);
  if (sleep) return { output: '', exitCode: 0, ms: Number(sleep[1]) * 1000 };
  return { output: `ran ${command}\n`, exitCode: 0, ms: 300 };
}

const MARK = '\x1b]133;';

/** The prompt of the core's integrated PowerShell: marked, with the directory it is in. */
function prompt(cwd: string): string {
  return `${MARK}A\x07\x1b]633;P;Cwd=${cwd}\x07PS ${cwd}> ${MARK}B\x07`;
}

export function terminalMethods(ctx: FakeContext) {
  return {
    'terminals.open': async (params) => {
      const thread = ctx.threads.get(params.threadId);
      if (!thread) throw ctx.notFound('thread', params.threadId);
      if (params.terminalId !== undefined && !THREAD_TERMINAL_KEY.test(params.terminalId)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `terminalId must be term-2 to term-${MAX_THREAD_TERMINALS}, not ${JSON.stringify(params.terminalId)}`, data: { field: 'terminalId', expected: `term-2 to term-${MAX_THREAD_TERMINALS}` } });
      }
      if (thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `the thread ${thread.id} is archived`, data: { threadId: thread.id, field: 'archived', expected: false } });
      const id = threadTerminalId(thread.id, params.terminalId);
      if (!ctx.terminals.has(id)) ctx.terminals.set(id, { cwd: thread.cwd, output: prompt(thread.cwd), line: '', history: [] });
      const shell = ctx.terminals.get(id)!;
      return { id, cwd: shell.cwd, output: shell.output, sequence: shell.sequence ?? 0, shell: { name: 'pwsh', kind: 'powershell' as const, integrated: true } };
    },
    'terminals.list': async (params) => {
      const thread = ctx.threads.get(params.threadId);
      if (!thread) throw ctx.notFound('thread', params.threadId);
      const first = threadTerminalId(thread.id);
      return [...ctx.terminals].filter(([id]) => isThreadTerminal(thread.id, id)).map(([id, shell]) => ({
        id,
        ...(id === first ? {} : { terminalId: id.slice(first.length + 1) }),
        cwd: shell.cwd,
      }));
    },
    'terminals.write': async (params) => {
      const shell = ctx.terminals.get(params.id);
      if (!shell) throw ctx.notFound('terminal', params.id);
      let echo = '';
      for (const char of params.data) {
        if (char === '\r') {
          const typed = shell.line.trim();
          shell.line = '';
          if (typed === 'exit') {
            closeTerminal(ctx, params.id);
            return { ok: true };
          }
          if (params.id.startsWith('login:')) {
            // A sign-in shell starts without the integration, as the core's does: no marks.
            echo += `\r\n${typed.length > 0 ? `${typed}\r\n` : ''}PS ${shell.cwd}> `;
          } else if (typed.length === 0) {
            echo += `\r\n${MARK}D;0\x07${prompt(shell.cwd)}`;
          } else {
            shell.history.push(typed);
            // `fail` stands for any command that ends badly, so the red dot can be seen.
            const status = typed.startsWith('fail') ? 1 : 0;
            echo += `\r\n${MARK}C\x07${typed}\r\n${MARK}D;${status}\x07${prompt(shell.cwd)}`;
          }
        } else if (char === '\x7f') {
          if (shell.line.length > 0) { shell.line = shell.line.slice(0, -1); echo += '\b \b'; }
        } else if (char >= ' ') {
          shell.line += char;
          echo += char;
        }
      }
      shell.output += echo;
      if (echo.length > 0) {
        shell.sequence = (shell.sequence ?? 0) + 1;
        ctx.emit('terminal.output', { id: params.id, data: echo, sequence: shell.sequence });
      }
      return { ok: true };
    },
    'terminals.resize': async (params) => {
      if (!ctx.terminals.has(params.id)) throw ctx.notFound('terminal', params.id);
      return { ok: true };
    },
    'terminals.history': async (params) => {
      const shell = ctx.terminals.get(params.id);
      if (!shell) throw ctx.notFound('terminal', params.id);
      return { commands: [...new Set([...shell.history].reverse())] };
    },
    'terminals.close': async (params) => {
      closeTerminal(ctx, params.id);
      return { ok: true };
    },
    'terminals.run': async (params) => {
      const raw = typeof params.command === 'string' ? params.command : '';
      const command = raw.trim();
      if (!command) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'terminals.run.command: expected a command line', data: { field: 'command', expected: 'a command line' } });
      if (raw.length > TERMINAL_RUN_COMMAND_MAX || raw.includes('\0')) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `terminals.run.command: expected at most ${TERMINAL_RUN_COMMAND_MAX} characters and no NUL`, data: { field: 'command', expected: `at most ${TERMINAL_RUN_COMMAND_MAX} characters` } });
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw refusal(`terminals.run needs an active thread, ${thread.id} is archived`, { threadId: thread.id, field: 'archived', expected: false });
      if (!thread.turns.length) throw refusal('terminals.run needs a thread with a turn', { threadId: thread.id });
      const runs = runsOf(ctx);
      if ([...runs.values()].filter(run => run.threadId === thread.id).length >= MAX_THREAD_RUNS) {
        throw refusal(`terminals.run runs at most ${MAX_THREAD_RUNS} commands per thread at once`, { threadId: thread.id, field: 'running', expected: `fewer than ${MAX_THREAD_RUNS}` });
      }
      const runId = `run-${++ctx.seq}`, messageId = `m-${++ctx.seq}` as MessageId, startedAt = Date.now();
      const planned = fakeRun(command);
      const finish = (stopped?: UserRun['stopped']) => {
        const run = runs.get(runId);
        if (!run) return;
        clearTimeout(run.timer);
        runs.delete(runId);
        const turn = thread.turns.at(-1);
        if (!turn || thread.archived) return;
        const exitCode = stopped ? null : planned.exitCode;
        const message: Message = { id: messageId, threadId: thread.id, turnId: turn.id, role: 'system', state: 'complete', createdAt: Date.now(), parts: [{
          type: 'tool', toolId: `user-${messageId}`, name: 'Bash', input: { command }, output: stopped ? '' : planned.output,
          status: exitCode === 0 ? 'done' : 'error', exitCode, startedAt, finishedAt: Date.now(), userRun: stopped ? { stopped } : {},
        }] };
        thread.messages.push(message);
        ctx.emitToThread(thread.id, 'message.started', structuredClone(message));
        ctx.emitToThread(thread.id, 'message.completed', { threadId: thread.id, messageId, state: 'complete' });
      };
      runs.set(runId, { threadId: thread.id, timer: setTimeout(() => finish(), planned.ms), finish });
      return { runId, messageId };
    },
    'terminals.runStop': async (params) => {
      ctx.thread(params.threadId);
      const run = runsOf(ctx).get(params.runId);
      if (!run || run.threadId !== params.threadId) return { stopped: false };
      run.finish('user');
      return { stopped: true };
    },
  } satisfies Partial<FakeMethods>;
}
