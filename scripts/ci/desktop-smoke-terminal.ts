/**
 * The terminal step of the installed smoke: the line it types, and the facts a
 * failure prints. The data directory is deleted after the run, so these facts
 * are all a failed run keeps; they hold counts and yes or no, never a path, an
 * output line or a log message.
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { CoreClient } from '../../packages/core/src/client.ts';
import type { ThreadId } from '../../packages/contracts/src/index.ts';

const MARKER = 'boite-terminal-ok';

/**
 * The line typed into the shell. The PTY echoes it before the shell reads it,
 * so the marker is split in it and only the command's own output joins it:
 * printf fills in `ok`, cmd drops the caret.
 */
export function terminalCommand(platform: NodeJS.Platform): string {
  return platform === 'win32' ? 'echo boite-terminal^-ok & cd & exit\r' : "printf 'boite-terminal-%s\\n' ok; pwd; exit\n";
}

export interface TerminalFacts {
  markerRan: boolean;
  cwdShown: boolean;
  exited: boolean;
  outputChars: number;
}

export function terminalFacts(output: string, cwd: string, exited: boolean): TerminalFacts {
  return { markerRan: output.includes(MARKER), cwdShown: output.includes(cwd), exited, outputChars: output.length };
}

const yes = (value: boolean): string => (value ? 'yes' : 'no');

/** Milestones `keeper/server.ts` logs, counted by these patterns only. */
const KEEPER_MILESTONES: [string, RegExp][] = [
  ['listening', / keeper pid \d+ listening on /],
  ['cores attached', / core pid \d+ \(.*\) attached, /],
  ['cores detached', / core detached, /],
  ['shells started', / started \S+ pid \d+: /],
  ['pipes started', / started \S+ pid \d+ on pipes: /],
  ['stopping', / stopping: /],
  ['another keeper', /^another keeper holds /],
  ['socket errors', / socket error: /],
];

/** A file's text, or null when it cannot be read: the reason would name its path. */
function readable(file: string): string | null {
  try { return readFileSync(file, 'utf8'); } catch { return null; }
}

function keeperLine(logs: string): string {
  const file = join(logs, 'keeper.log');
  if (!existsSync(file)) return 'keeper.log: absent';
  const text = readable(file);
  if (text === null) return 'keeper.log: unreadable';
  const lines = text.split('\n');
  return `keeper.log: ${KEEPER_MILESTONES.map(([name, pattern]) => `${name} ${lines.filter(line => pattern.test(line)).length}`).join(', ')}`;
}

/** The terminal and keeper events among core log records; anything that is not a record object is skipped. */
function coreCounts(records: unknown[]): string {
  const counts = { keptOpened: 0, directOpened: 0, exited: 0, terminalDirect: 0, agentDirect: 0 };
  for (const record of records) {
    if (typeof record !== 'object' || record === null || Array.isArray(record)) continue;
    const { event, data } = record as { event?: unknown; data?: unknown };
    const kept = typeof data === 'object' && data !== null ? (data as { kept?: unknown }).kept : undefined;
    if (event === 'terminal.opened' && kept === true) counts.keptOpened++;
    else if (event === 'terminal.opened' && kept === false) counts.directOpened++;
    else if (event === 'terminal.exited') counts.exited++;
    else if (event === 'keeper.terminal-direct') counts.terminalDirect++;
    else if (event === 'keeper.agent-direct') counts.agentDirect++;
  }
  return `terminal.opened kept ${counts.keptOpened}, terminal.opened direct ${counts.directOpened}, terminal.exited ${counts.exited}, `
    + `keeper.terminal-direct ${counts.terminalDirect}, keeper.agent-direct ${counts.agentDirect}`;
}

function coreFileLine(logs: string): string {
  let names: string[];
  try { names = existsSync(logs) ? readdirSync(logs) : []; } catch { return 'core log (files): unreadable'; }
  const files = names.filter(name => /^core\.\d+\.ndjson$/.test(name));
  if (files.length === 0) return 'core log (files): absent';
  const records: unknown[] = [];
  for (const name of files) {
    const text = readable(join(logs, name));
    if (text === null) return 'core log (files): unreadable';
    for (const line of text.split('\n')) {
      try { records.push(JSON.parse(line)); } catch { /* a cut or foreign line */ }
    }
  }
  return `core log (files): ${coreCounts(records)}`;
}

/**
 * What a failed terminal step prints: whether the command ran, whether its exit
 * came, and how far the keeper got. `records` are the core's own, from
 * `core.logs`, which still holds what it has not written yet; null falls back
 * to its files.
 */
export function terminalReport(facts: TerminalFacts, logs: string, records: unknown[] | null = null): string {
  return [
    `terminal: marker ran ${yes(facts.markerRan)}, working directory shown ${yes(facts.cwdShown)}, terminal.exited received ${yes(facts.exited)}, ${facts.outputChars} characters of output`,
    keeperLine(logs),
    Array.isArray(records) ? `core log (rpc): ${coreCounts(records)}` : coreFileLine(logs),
  ].join('\n');
}

/** `core.logs` within `waitMs`, or null when it fails, times out or answers something else. */
export async function coreRecords(read: () => Promise<unknown>, waitMs: number): Promise<unknown[] | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const answer = await Promise.race([read(), new Promise<null>(resolve => { timer = setTimeout(() => resolve(null), waitMs); })]);
    return Array.isArray(answer) ? answer : null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

/** Prints the report, then throws `error` itself: a report that fails never replaces the failure it describes. */
export async function rethrowWithReport(error: unknown, report: () => Promise<string>, print: (text: string) => void): Promise<never> {
  try { print(await report()); } catch { print('terminal report: unavailable'); }
  throw error;
}

/**
 * Opens the thread's terminal, types the command and waits for its exit: the
 * command must print the marker in `projectDirectory`.
 */
export async function runTerminalStep(client: CoreClient, threadId: ThreadId, projectDirectory: string, logs: string,
  print: (text: string) => void = text => console.error(text)): Promise<void> {
  let terminalOutput = '';
  const terminalId = `terminal:${threadId}`;
  const unwatch = client.on('terminal.output', event => { if (event.id === terminalId) terminalOutput += event.data; });
  let failed = false;
  try {
    const terminal = await client.call('terminals.open', { threadId, cols: 160, rows: 30 });
    if (terminal.cwd !== projectDirectory) throw new Error('The installed terminal opened in the wrong directory');
    const exited = client.next('terminal.exited', event => event.id === terminal.id, 15_000);
    // Awaited below; until then, a failed write must not leave it rejecting unheard.
    exited.catch(() => undefined);
    await client.call('terminals.write', { id: terminal.id, data: terminalCommand(process.platform) });
    const report = async (received: boolean) => terminalReport(terminalFacts(terminalOutput, projectDirectory, received), logs,
      await coreRecords(() => client.call('core.logs', { limit: 1000 }), 2000));
    await exited.catch((error: unknown) => rethrowWithReport(error, () => report(false), print));
    const facts = terminalFacts(terminalOutput, projectDirectory, true);
    if (!facts.markerRan || !facts.cwdShown) {
      await rethrowWithReport(new Error('The installed terminal did not execute in the project'), () => report(true), print);
    }
  } catch (error) {
    failed = true;
    throw error;
  } finally {
    // A close that fails too would replace the failure that explains it; alone, it fails the step.
    try { unwatch(); } finally { await client.call('terminals.close', { id: terminalId }).catch((error: unknown) => { if (!failed) throw error; }); }
  }
}
