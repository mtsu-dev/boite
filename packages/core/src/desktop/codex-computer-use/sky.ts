/*
 * Windows: the core's end of the `@oai/sky` host process (sky-host.ts). It
 * sends calls and turn ends as JSON lines, answers the host's approval
 * requests with the conversation's permission card, and turns the official
 * results into the MCP-shaped answer the macOS broker gives (results.ts).
 */
import type { Approve, Broker, BrokerProcess, BrokerToolResult } from './app-server.ts';
import type { HostMessage, HostRequest } from './sky-host.ts';
import { windowsResultContent } from './results.ts';

const READY_TIMEOUT_MS = 30_000;
const TURN_END_TIMEOUT_MS = 5_000;
const STDERR_KEPT = 16_384;

interface Waiter { resolve(message: Extract<HostMessage, { type: 'done' }>): void; reject(error: Error): void }

/** Waits for the host's `ready`; rejects, with the process stopped, when it fails first. */
export async function startSkyHost(proc: BrokerProcess): Promise<Broker> {
  let nextId = 1;
  let stderr = '';
  let ending: string | null = null;
  let approve: Approve | null = null;
  let approvalRefusal: string | null = null;
  let callRunning = false;
  let endTurnRunning: Promise<void> | null = null;
  const pending = new Map<number, Waiter>();
  let markEnded!: (reason: string) => void;
  const ended = new Promise<string>(resolve => { markEnded = resolve; });
  let markReady!: () => void;
  const ready = new Promise<void>(resolve => { markReady = resolve; });

  const fail = (reason: string, stop = true): void => {
    if (ending !== null) return;
    ending = reason;
    for (const waiter of pending.values()) waiter.reject(new Error(reason));
    pending.clear();
    markEnded(reason);
    if (stop) void proc.stop().catch(() => {});
  };
  const send = (message: HostRequest): void => {
    try { proc.write(`${JSON.stringify(message)}\n`); } catch (error) { fail(`the Computer Use host's input closed: ${error instanceof Error ? error.message : String(error)}`); }
  };
  const request = (message: Omit<Extract<HostRequest, { type: 'call' }>, 'id'> | { type: 'end_turn' }, timeoutMs: number, fatal: boolean): Promise<Extract<HostMessage, { type: 'done' }>> => {
    if (ending !== null) return Promise.reject(new Error(ending));
    const id = nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        const reason = `the Computer Use helper did not answer ${message.type === 'call' ? message.tool : 'end_turn'} within ${Math.round(timeoutMs / 1000)} s`;
        reject(new Error(reason));
        // A late answer could still act on the screen: the session ends.
        if (fatal) fail(reason);
      }, timeoutMs);
      pending.set(id, {
        resolve: (done) => { clearTimeout(timer); resolve(done); },
        reject: (error) => { clearTimeout(timer); reject(error); },
      });
      send({ ...message, id } as HostRequest);
    });
  };

  const onApproval = async (message: Extract<HostMessage, { type: 'approval' }>): Promise<void> => {
    let allow = false;
    if (approve) {
      const decision = await approve({ message: message.message, toolTitle: message.toolTitle, toolParams: message.toolParams })
        .catch((error: unknown) => error instanceof Error ? error.message : String(error));
      allow = decision === true;
      if (decision !== true) approvalRefusal ??= decision;
    } else {
      approvalRefusal ??= 'the helper asked to use an app outside a command';
    }
    if (ending === null) send({ type: 'approval', id: message.id, allow });
  };

  const onLine = (line: string): void => {
    if (line.trim() === '') return;
    let message: HostMessage;
    try { message = JSON.parse(line) as HostMessage; } catch { fail('the Computer Use host wrote a line that is not JSON'); return; }
    if (message?.type === 'ready') { markReady(); return; }
    if (message?.type === 'approval' && typeof message.id === 'string') { void onApproval(message); return; }
    if (message?.type === 'done' && typeof message.id === 'number') {
      const waiter = pending.get(message.id);
      if (!waiter) return;
      pending.delete(message.id);
      waiter.resolve(message);
    }
  };

  void (async () => {
    const decoder = new TextDecoder();
    let buffer = '';
    try {
      for await (const chunk of proc.stdout) {
        buffer += decoder.decode(chunk, { stream: true });
        for (let end = buffer.indexOf('\n'); end !== -1; end = buffer.indexOf('\n')) {
          onLine(buffer.slice(0, end));
          buffer = buffer.slice(end + 1);
        }
      }
    } catch { /* closed */ }
  })();
  void (async () => {
    const decoder = new TextDecoder();
    try {
      for await (const chunk of proc.stderr) if (stderr.length < STDERR_KEPT) stderr += decoder.decode(chunk, { stream: true }).slice(0, STDERR_KEPT - stderr.length);
    } catch { /* closed */ }
  })();
  void proc.exited.then(code => fail(`the Computer Use host exited (code ${code ?? 'none'})${stderr.trim() ? `: ${stderr.trim().split('\n').at(-1)}` : ''}`));

  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    await Promise.race([
      ready,
      ended.then(reason => { throw new Error(reason); }),
      new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error(`the Computer Use host was not ready after ${READY_TIMEOUT_MS / 1000} s`)), READY_TIMEOUT_MS); }),
    ]);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    fail(reason);
    await proc.stop().catch(() => {});
    throw new Error(`the Codex Computer Use broker did not start: ${reason}`);
  } finally {
    clearTimeout(timer);
  }

  const endTurn = (): Promise<void> => {
    if (ending !== null) return Promise.resolve();
    endTurnRunning ??= request({ type: 'end_turn' }, TURN_END_TIMEOUT_MS, false).then(() => {}, () => {}).finally(() => { endTurnRunning = null; });
    return endTurnRunning;
  };

  return {
    ended,
    async call(tool, args, approveCall, timeoutMs): Promise<BrokerToolResult> {
      if (ending !== null) throw new Error(ending);
      if (callRunning) throw new Error('another Codex Computer Use command of this conversation is still running');
      callRunning = true;
      approve = approveCall;
      approvalRefusal = null;
      try {
        if (endTurnRunning) await endTurnRunning;
        const done = await request({ type: 'call', tool, arguments: args }, timeoutMs, true);
        if (approvalRefusal !== null) throw new Error(approvalRefusal);
        if (!done.ok) {
          if (done.fatal) { fail(done.error); throw new Error(done.error); }
          // The helper refused the request: its own words are the answer.
          return { content: [{ type: 'text', text: done.error }], isError: true };
        }
        return { ...windowsResultContent(tool, done.value), isError: false };
      } finally {
        approve = null;
        callRunning = false;
      }
    },
    endTurn,
    async close() {
      if (ending === null) await endTurn();
      fail('the broker was stopped', false);
      // Closing its input lets the host end the turn and close the helper; the stop then takes what is left.
      try { proc.closeInput(); } catch { /* already closed */ }
      await Promise.race([proc.exited, Bun.sleep(TURN_END_TIMEOUT_MS)]);
      await proc.stop().catch(() => {});
    },
  };
}
