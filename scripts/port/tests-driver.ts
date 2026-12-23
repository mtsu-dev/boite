/**
 * The driver a test puts in place of the test agent (`setDriver('echo', { startTurn })`), where the core is another
 * program: the core then starts `tests-agent.ts` as its agent, which asks here what to say. What a driver does that
 * this agent has no words for is `inside`.
 */
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { createServer, type Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { MessagePart, ThreadSummary, Turn } from '../../packages/contracts/src/index.ts';
import * as drivers from '../../packages/core/src/drivers/index.ts';
import type { Driver, TurnContext, TurnHandle, TurnResult } from '../../packages/core/src/drivers/types.ts';
import echo from '../../packages/core/src/providers/shipped/echo.json';
import { Inside } from './tests-answers.ts';

/** What the driver of a turn has to know. */
interface Known {
  thread: ThreadSummary;
  turn: Turn;
  /** Whether its prompt has more than words. */
  hasFiles: boolean;
}
/** Where a conversation is, by its name: each core that is up has its own. */
const cores = new Set<(thread: string) => Known | undefined>();

/** The true one, kept from before this one stands in its place. */
const trulySet = drivers.setDriver;
const usual = drivers.getDriver('echo');
let playing: Driver | undefined;
/** The session each conversation was left in. */
const sessions = new Map<string, string>();
/** The TypeScript core asks a driver to compact as it asks anything else. */
const COMPACT = '[compact]';
/** The conversations whose turn the driver of the test has now. */
const atWork = new Set<string>();

export const isPlayed = (thread: string): boolean => playing === undefined || atWork.has(thread);

/** Stands for the function of the TypeScript core. */
export function setDriver(protocol: Driver['protocol'], driver: Driver): () => void {
  if (protocol !== 'echo') throw new Inside(`setDriver('${protocol}')`);
  const own = Object.entries(driver).find(([name, value]) => !['protocol', 'startTurn'].includes(name) && value !== usual[name as keyof Driver]);
  if (own !== undefined) throw new Inside(`setDriver('echo', { ${own[0]} })`);
  if (process.env.BOITE_TEST_PLAYS === undefined) throw new Inside(`setDriver('echo')`);
  const [before, restore] = [playing, trulySet(protocol, driver)];
  playing = driver === usual ? undefined : driver;
  return () => {
    playing = before;
    restore();
  };
}

/** Gives what puts the driver of now back: a test that is `inside` ends before it does so itself. */
export function kept(): () => void {
  const now = playing;
  return () => { playing = now; };
}

/** Has a core that starts in this folder take the agent of the test for the test agent. Gives what makes it forget. */
export function play(dataDir: string, program: string, find: (thread: string) => Known | undefined): () => void {
  const folder = mkdtempSync(join(tmpdir(), 'agent-'));
  const [socket, launcher] = [join(folder, 'socket'), join(folder, 'agent')];
  const server = createServer((link) => { answer(link); }).listen(socket);
  server.unref();
  writeFileSync(launcher, `#!/bin/sh\nexec '${process.execPath}' '${join(import.meta.dir, 'tests-agent.ts')}' '${socket}' '${program}'\n`);
  chmodSync(launcher, 0o755);
  const place = { detect: {}, executable: [{ kind: 'file', value: launcher }], isolation: {} };
  mkdirSync(join(dataDir, 'providers'), { recursive: true });
  writeFileSync(join(dataDir, 'providers/echo.json'), JSON.stringify({ ...echo, profiles: { linux: place, macos: place } }));
  cores.add(find);
  return () => {
    cores.delete(find);
    server.close();
  };
}

/** Speaks for an agent as long as its process lives. */
function answer(link: Socket): void {
  let rest = '';
  let thread: string | undefined;
  let turn: TurnHandle | undefined;
  const say = (output: unknown): void => { link.write(`${JSON.stringify(output)}\n`); };
  const hear = (input: unknown): void => {
    if (input === 'interrupt') turn?.stop();
    else if (input === 'compact') void take(thread as string, COMPACT, say, (started) => { turn = started; });
    else if (typeof input === 'object' && input !== null && 'prompt' in input) {
      void take(thread as string, input.prompt === '/compact' ? COMPACT : String(input.prompt), say, (started) => { turn = started; });
    }
  };
  link.on('error', () => undefined);
  link.on('data', (data) => {
    const lines = (rest + data.toString()).split('\n');
    rest = lines.pop() ?? '';
    for (const line of lines) {
      const said = JSON.parse(line) as unknown;
      if (thread !== undefined) hear(said);
      else {
        const { thread: id, isBare } = said as { thread: string; isBare: boolean };
        thread = id;
        link.write(playing === undefined || isBare ? 'real\n' : 'mine\n');
      }
    }
  });
}

/** One turn of the driver. */
async function take(thread: string, prompt: string, say: (output: unknown) => void, started: (turn: TurnHandle) => void): Promise<void> {
  try {
    const known = [...cores].map((find) => find(thread)).find((found) => found !== undefined);
    if (known === undefined || playing === undefined) throw new Inside('a driver that is gone');
    const turn = playing.startTurn(contextOf(known, prompt, say));
    // The core adds nothing to the turn of this agent: what the test wants to come during it comes after.
    if (turn.steer !== undefined || turn.steerUser !== undefined) console.error('perhaps inside: a driver that takes more during its turn');
    started(turn);
    atWork.add(thread);
    const result = await turn.done;
    if (result.sessionId !== null) {
      sessions.set(thread, result.sessionId);
      say({ session: result.sessionId });
    }
    say(endOf(result));
  } catch (error) {
    say({ failed: error instanceof Error ? error.message : String(error) });
  } finally {
    atWork.delete(thread);
  }
}

/** The last word of a turn. */
function endOf(result: TurnResult): unknown {
  const { status, error = '', refusal, sessionLost, usage, sessionId: _, ...more } = result;
  const other = Object.entries(more).find(([, value]) => value !== undefined && value !== null)?.[0];
  if (other !== undefined) throw new Inside(`a turn that ends with its ${other}`);
  if (usage !== null && Object.values(usage).some((value) => typeof value === 'number' && value > 0)) throw new Inside('a turn that ends with its usage');
  if (status === 'stopped') return 'stopped';
  if (status === 'done') return { done: { words: 0 } };
  if (sessionLost === true) return 'lost';
  if (refusal?.kind === 'capacity') return { busy: error };
  if (refusal?.kind === 'usage-limit') {
    if (refusal.resetsAt === null) throw new Inside('a limit without its end');
    return { limit: refusal.resetsAt };
  }
  return { failed: error };
}

function contextOf({ thread, turn, hasFiles }: Known, prompt: string, say: (output: unknown) => void): TurnContext {
  const parts = new Map<string, MessagePart>();
  let messages = 0;
  /** The text a part has more than before. */
  const more = (before: MessagePart | undefined, text: string): string => {
    const known = before !== undefined && 'text' in before ? before.text : '';
    if (!text.startsWith(known)) throw new Inside('ctx.emit.part() that takes back what it said');
    return text.slice(known.length);
  };
  const part = (message: string, index: number, now: MessagePart): void => {
    const place = `${message} ${index}`;
    const before = parts.get(place);
    if (now.type === 'text') say({ text: more(before, now.text) });
    else if (now.type === 'thinking') say({ thinking: more(before, now.text) });
    else if (now.type === 'tool') say({ tool: { ...now, type: undefined } });
    else if (now.type === 'compaction') say({ compacted: { before: now.preTokens, after: now.postTokens ?? 0 } });
    else if (now.type === 'error') say({ notice: now.message });
    else throw new Inside(`ctx.emit.part({ type: '${now.type}' })`);
    parts.set(place, structuredClone(now));
  };
  const known: Partial<TurnContext> = {
    thread, turn, prompt,
    sessionId: sessions.get(thread.id) ?? null,
    ...(hasFiles ? {} : { attachments: [] }),
    emit: {
      startMessage: () => `msg_${(messages += 1)}`,
      delta(message, index, text) {
        const before = parts.get(`${message} ${index}`);
        part(message, index, before !== undefined && 'text' in before ? { ...before, text: before.text + text } as MessagePart : { type: 'text', text });
      },
      part,
      patchTool: (message, index, fields) => { part(message, index, { ...parts.get(`${message} ${index}`), ...fields } as MessagePart); },
      complete: () => undefined,
    },
    context: ({ tokens }) => { say({ context: tokens }); },
    background: (tasks) => {
      if (tasks.length > 1) throw new Inside('ctx.background() of several');
      console.error('perhaps inside: ctx.background()');
      say({ left: tasks[0]?.description ?? null });
    },
    commands: () => undefined,
    log: () => undefined,
    reportProgress: () => undefined,
  };
  return new Proxy(known as TurnContext, {
    get(it, key) {
      // What a driver does without when it is not there.
      if (key in it || typeof key === 'symbol' || ['step', 'resumeAt', 'coordination', 'nameBranch'].includes(key)) return Reflect.get(it, key) as unknown;
      throw new Inside(`ctx.${key}`);
    },
  });
}
