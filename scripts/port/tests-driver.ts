/**
 * The driver a test puts in place of the test agent (`setDriver('echo', { startTurn })`), where the core is another
 * program: the core then starts `tests-agent.ts` as its agent, which asks here what to say. What a driver does that
 * this agent has no words for is `inside`.
 */
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createServer, type Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { MessagePart, QuestionAnswer, QuestionOption, ThreadSummary, Turn } from '../../packages/contracts/src/index.ts';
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
  /** The card of a question or of a permission that its agent asked with these words, once it is there. */
  card(text: string): string | undefined;
}
/** What an agent waits for, in the order it asked: it is given an answer without the name of its question. */
type Waits = ((answer: string | null) => void)[];
interface Talk {
  thread: string;
  say(output: unknown): void;
  waits: Waits;
  /** What Boite adds to the instructions of this agent. */
  told: string;
  /** The turn that the driver has now. */
  turn?: TurnHandle;
}
/** Where a conversation is, by its name: each core that is up has its own. */
const cores = new Set<(thread: string) => Known | undefined>();

/** The true one, kept from before this one stands in its place. */
const trulySet = drivers.setDriver;
const usual = drivers.getDriver('echo');
let playing: Driver | undefined;
/** The session each conversation was left in. */
const sessions = new Map<string, string>();
/** What each conversation was told last in place of instructions, which the TypeScript core writes before a prompt. */
const lessons = new Map<string, string>();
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

/**
 * Has a core that starts in this folder take the agent of the test for the test agent. Gives what makes it forget, and
 * what does the same for the providers that the test wrote for its driver.
 */
export function play(dataDir: string, program: string, find: (thread: string) => Known | undefined): { forget(): void; settle(): void } {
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
  return {
    forget() {
      cores.delete(find);
      server.close();
    },
    settle() {
      for (const name of readdirSync(join(dataDir, 'providers')).filter((name) => name.endsWith('.json'))) {
        const file = join(dataDir, 'providers', name);
        const text = readFileSync(file, 'utf8');
        if (!text.includes('"protocol":"echo"') || text.includes(launcher)) continue;
        writeFileSync(file, JSON.stringify({ ...JSON.parse(text) as object, profiles: { linux: place, macos: place } }));
      }
    },
  };
}

/** Speaks for an agent as long as its process lives. */
function answer(link: Socket): void {
  let rest = '';
  let talk: Talk | undefined;
  const hear = (talk: Talk, input: unknown): void => {
    if (input === 'interrupt') talk.turn?.stop();
    else if (input === 'compact') void take(talk, COMPACT);
    else if (typeof input !== 'object' || input === null) return;
    else if ('prompt' in input) void take(talk, input.prompt === '/compact' ? COMPACT : String(input.prompt));
    else if ('answer' in input) talk.waits.shift()?.(input.answer as string | null);
    else if ('add' in input) void add(talk, input.add as { text: string; message: number | null });
  };
  link.on('error', () => undefined);
  link.on('data', (data) => {
    const lines = (rest + data.toString()).split('\n');
    rest = lines.pop() ?? '';
    for (const line of lines) {
      const said = JSON.parse(line) as unknown;
      if (talk !== undefined) hear(talk, said);
      else {
        const { thread, isBare, told = '' } = said as { thread: string; isBare: boolean; told?: string };
        talk = { thread, waits: [], told, say: (output) => { link.write(`${JSON.stringify(output)}\n`); } };
        link.write(playing === undefined || isBare ? 'real\n' : 'mine\n');
      }
    }
  });
}

/** What comes during a turn. What the driver does not take comes again after it. */
async function add({ turn, say }: Talk, { text, message }: { text: string; message: number | null }): Promise<void> {
  const isTaken = await (turn?.steerUser?.(text) ?? turn?.steer?.(text))?.catch(() => false);
  if (isTaken !== true && message !== null) say({ untold: message });
}

/** One turn of the driver. */
async function take(talk: Talk, prompt: string): Promise<void> {
  const { thread, say } = talk;
  try {
    const known = [...cores].map((find) => find(thread)).find((found) => found !== undefined);
    if (known === undefined || playing === undefined) throw new Inside('a driver that is gone');
    const isNew = talk.told !== '' && prompt !== COMPACT && (lessons.get(thread) !== talk.told || !sessions.has(thread));
    if (isNew) lessons.set(thread, talk.told);
    const turn = playing.startTurn(contextOf(known, isNew ? `${talk.told}\n\n${prompt}` : prompt, talk));
    if ((turn.steerUser ?? turn.steer) !== undefined) say('hears');
    talk.turn = turn;
    atWork.add(thread);
    const result = await turn.done;
    if (result.sessionId !== null) {
      sessions.set(thread, result.sessionId);
      say({ session: result.sessionId });
    }
    if (result.usage !== null) say({ cost: result.usage });
    say(endOf(result));
  } catch (error) {
    say({ failed: error instanceof Error ? error.message : String(error) });
  } finally {
    atWork.delete(thread);
  }
}

/** A turn that the agent starts by itself. */
async function wake(talk: Talk, before: string, text: string): Promise<void> {
  talk.say({ begin: text });
  const turnOf = (): string | undefined => [...cores].map((find) => find(talk.thread)?.turn.id).find((found) => found !== undefined);
  for (const until = Date.now() + 5000; turnOf() === before && Date.now() < until;) await Bun.sleep(5);
  await take(talk, text);
}

/** The last word of a turn. */
function endOf(result: TurnResult): unknown {
  const { status, error = '', refusal, sessionLost, usage: _, sessionId: __, ...more } = result;
  const other = Object.entries(more).find(([, value]) => value !== undefined && value !== null)?.[0];
  if (other !== undefined) throw new Inside(`a turn that ends with its ${other}`);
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

/** What the driver asked, as it reads the answer: the ids of options, then words of its own. */
function chosen(answer: string | null, options: QuestionOption[], multiple: boolean): QuestionAnswer | null {
  if (answer === null) return null;
  const words = answer.split(' ');
  const count = words.findIndex((word) => !options.some(({ id }) => id === word));
  const optionIds = words.slice(0, count === -1 ? undefined : multiple ? count : Math.min(count, 1));
  const text = words.slice(optionIds.length).join(' ');
  return { optionIds, ...(text === '' ? {} : { text }) };
}

function contextOf({ thread, turn, hasFiles, card }: Known, prompt: string, talk: Talk): TurnContext {
  const { say, waits } = talk;
  let asked = 0;
  /** Asks, and gives the promise of the answer with the name that the core gave to the question. */
  const ask = <T>(name: string, text: string, output: (id: string) => unknown, read: (answer: string | null) => T): Promise<T> => {
    const answered = new Promise<T>((resolve) => { waits.push((answer) => { resolve(read(answer)); }); });
    say(output(`asked-${turn.id}-${(asked += 1)}`));
    let id: string | undefined;
    const get = (): string | undefined => {
      for (const until = Date.now() + 1000; id === undefined && Date.now() < until;) {
        id = card(text);
        if (id === undefined) Bun.sleepSync(10);
      }
      return id;
    };
    return Object.defineProperty(answered, name, { get });
  };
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
    // A turn goes on with what it was asked for, whatever the conversation was given since.
    thread: { ...thread, ...turn.execution }, turn, prompt,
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
    background: (tasks) => { say({ beside: tasks.map(({ id, kind, description, toolId }) => ({ id, kind, description, tool_id: toolId ?? null })) }); },
    backgroundFinished: (id, state) => { say({ over: { id, state } }); },
    wake: (text) => { void wake(talk, turn.id, text); },
    askQuestion: ({ text, options, allowText, multiple, ...more }) => {
      const other = Object.entries(more).find(([, value]) => value !== undefined)?.[0];
      if (other !== undefined) throw new Inside(`ctx.askQuestion({ ${other} })`);
      return ask('questionId', text, (id) => ({ ask: { id, text, options, closed: !allowText, multiple } }),
        (answer) => chosen(answer, options, multiple)) as ReturnType<TurnContext['askQuestion']>;
    },
    requestPermission: (tool, input, description, filePath) => {
      if (filePath !== undefined) throw new Inside('ctx.requestPermission(filePath)');
      return ask('requestId', tool, (id) => ({ allow: { id, tool, input, description } }),
        (answer) => (answer === 'allowed' ? 'allow' : 'deny')) as ReturnType<TurnContext['requestPermission']>;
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
