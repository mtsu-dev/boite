/**
 * What the installed smoke prints when the core never published its endpoint:
 * the shell's process group with CPU and age, a stack sample of the shell on
 * macOS, and the end of every log the shell and core wrote. Likewise when the
 * terminal it opens never exits. The data directory is deleted afterwards, so
 * this is the only trace a failed run keeps.
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const LOG_LINES = 40;
/** What the terminal printed, at most: its end, where it stopped. */
const OUTPUT_CHARACTERS = 4_000;
/** `ps` columns read by `processTree`, in this order; the command is last because it has spaces. */
export const TREE_COLUMNS = 'pid,ppid,pgid,tpgid,stat,%cpu,etime,tty,command';

/** The header and the rows of `ps -A -o pid,ppid,pgid,...` whose group is `group`. */
export function groupRows(ps: string, group: number): string {
  const [header = '', ...rows] = ps.split('\n');
  const members = rows.filter(row => Number(row.trim().split(/\s+/)[2]) === group);
  return [header, ...members].join('\n');
}

/** Rows of the machine's busiest processes the terminal evidence keeps, and how much of each command. */
const BUSIEST = 12;
const COMMAND_CHARACTERS = 200;
/** Lines of Rosetta's log the terminal evidence keeps. */
const ROSETTA_LINES = 60;

/**
 * Asynchronous, so a launch timed by `timedLaunch` meanwhile is read when it
 * ends, not when the command before it ends.
 */
async function run(command: string[], timeoutMs = 20_000): Promise<string> {
  try {
    const child = Bun.spawn(command, { stdin: 'ignore', stdout: 'pipe', stderr: 'pipe', timeout: timeoutMs });
    const [stdout, stderr] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
    return `${stdout}${stderr}`.trimEnd();
  } catch (error) {
    return `${command[0]} failed: ${error instanceof Error ? error.message : String(error)}`;
  }
}

/**
 * How long `command` took from its spawn to its exit, or that it was still
 * running after `seconds`, when it is stopped. Begun before the rest of the
 * evidence and read after it, so it measures a launch during the stall.
 */
export async function timedLaunch(command: string[], seconds: number): Promise<string> {
  const at = performance.now();
  let child: Bun.Subprocess<'ignore', 'ignore', 'pipe'>;
  try {
    child = Bun.spawn(command, { stdin: 'ignore', stdout: 'ignore', stderr: 'pipe' });
  } catch (error) {
    return `did not start: ${error instanceof Error ? error.message : String(error)}`;
  }
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<'late'>(resolve => { timer = setTimeout(() => resolve('late'), seconds * 1000); });
  const code = await Promise.race([child.exited, late]);
  clearTimeout(timer);
  const ms = Math.round(performance.now() - at);
  if (code === 'late') {
    child.kill('SIGKILL');
    return `still running after ${seconds} s, stopped`;
  }
  const stderr = (await new Response(child.stderr).text()).trim();
  return `exited with ${code} after ${ms} ms${stderr ? `: ${stderr.slice(0, COMMAND_CHARACTERS)}` : ''}`;
}

/** The header and the `count` rows of `ps -A -o pid,ppid,stat,%cpu,...` with the most CPU, each line cut. */
export function busiest(ps: string, count: number): string {
  const [header = '', ...rows] = ps.split('\n');
  const cpu = (row: string) => Number(row.trim().split(/\s+/)[3]) || 0;
  const top = rows.filter(row => row.trim()).sort((a, b) => cpu(b) - cpu(a)).slice(0, count);
  return [header, ...top].map(line => line.slice(0, COMMAND_CHARACTERS)).join('\n');
}

function tail(file: string): string {
  const lines = readFileSync(file, 'utf8').trimEnd().split('\n');
  return lines.slice(-LOG_LINES).join('\n');
}

function logTails(logs: string): string[] {
  if (!existsSync(logs)) return [`--- no log directory at ${logs}`];
  return readdirSync(logs).sort().map(name => `--- ${name}, last ${LOG_LINES} lines\n${tail(join(logs, name))}`);
}

export interface TreeRow { pid: number; ppid: number; pgid: number; tty: string; command: string }

/**
 * The header and the rows of `ps -A -o TREE_COLUMNS` that `root` picks, with
 * every process below them, in `ps` order.
 */
export function processTree(ps: string, root: (row: TreeRow) => boolean): { text: string; rows: TreeRow[] } {
  const [header = '', ...lines] = ps.split('\n');
  const rows = lines.flatMap(line => {
    const fields = line.trim().split(/\s+/);
    if (fields.length < 9) return [];
    const [pid, ppid, pgid, , , , , tty] = fields;
    return [{ line, row: { pid: Number(pid), ppid: Number(ppid), pgid: Number(pgid), tty: tty!, command: fields.slice(8).join(' ') } }];
  });
  const picked = new Set(rows.filter(({ row }) => root(row)).map(({ row }) => row.pid));
  // A child can come before its parent in `ps` order: grow until nothing is added.
  for (let grew = true; grew;) {
    grew = false;
    for (const { row } of rows) if (!picked.has(row.pid) && picked.has(row.ppid)) { picked.add(row.pid); grew = true; }
  }
  const kept = rows.filter(({ row }) => picked.has(row.pid));
  return { text: [header, ...kept.map(({ line }) => line)].join('\n'), rows: kept.map(({ row }) => row) };
}

export async function startupEvidence(shellPid: number, logs: string): Promise<string> {
  const parts: string[] = [];
  if (process.platform !== 'win32') {
    // The shell was spawned detached, so its pid is its process group.
    const ps = await run(['ps', '-A', '-o', 'pid,ppid,pgid,stat,%cpu,etime,command']);
    parts.push(`--- processes of the shell's group ${shellPid}\n${groupRows(ps, shellPid)}`);
  }
  if (process.platform === 'darwin') parts.push(`--- sample of the shell\n${await run(['/usr/bin/sample', String(shellPid), '3'])}`);
  parts.push(...logTails(logs));
  return parts.join('\n');
}

/**
 * What the smoke prints when the terminal it typed into did not exit: when
 * each step happened, what the terminal printed, every process of the desktop
 * app and of the keeper of `dataDir` with its state and terminal, the
 * settings of each terminal one of them holds, a stack sample of each process
 * on a terminal and of the keeper on macOS, and the logs. A shell stopped
 * (`T`), one still reading its line, one gone with no exit sent back: each
 * reads apart.
 *
 * A shell that never ran its first instruction (on macOS under Rosetta: no
 * image loaded, one frame in the translator) reads apart as well, and what
 * follows tells whether the whole machine stalls or only the keeper's child:
 * the busiest processes of the machine, how long a native `/bin/sh` and, on
 * macOS, an Intel one take when the smoke itself starts them during the
 * stall, the same shells once the rest is collected, and Rosetta's log.
 */
export async function terminalEvidence(options: { appPid: number; dataDir: string; steps: string[]; opened: string; output: string }): Promise<string> {
  const { appPid, dataDir, steps, opened, output } = options;
  const printed = (label: string, text: string) => `--- ${label}, ${text.length} characters${text.length > OUTPUT_CHARACTERS ? `, the last ${OUTPUT_CHARACTERS}` : ''}\n${JSON.stringify(text.slice(-OUTPUT_CHARACTERS))}`;
  const parts = [
    `--- terminal steps: ${steps.join(', ')}; evidence from ${new Date().toISOString()}`,
    printed('terminal output the open returned', opened),
    printed('terminal output sent after', output),
  ];
  if (process.platform !== 'win32') {
    // Started first and read last: each measures a launch while the terminal's shell is still stuck.
    const launches = [{ label: 'a native /bin/sh -c : started by the smoke', launch: timedLaunch(['/bin/sh', '-c', ':'], 30) }];
    if (process.platform === 'darwin') launches.push({ label: 'an Intel /bin/sh -c : (arch -x86_64) started by the smoke', launch: timedLaunch(['/usr/bin/arch', '-x86_64', '/bin/sh', '-c', ':'], 30) });
    const ps = await run(['ps', '-A', '-ww', '-o', TREE_COLUMNS]);
    // The app's group holds the core; the keeper runs in a session of its own, named by its data directory.
    const tree = processTree(ps, row => row.pgid === appPid || row.command.includes(dataDir));
    parts.push(`--- processes of the desktop app's group ${appPid} and of the keeper of ${dataDir}, with their children\n${tree.text}`);
    parts.push(`--- the ${BUSIEST} busiest processes of the machine\n${busiest(await run(['ps', '-A', '-ww', '-o', 'pid,ppid,stat,%cpu,%mem,etime,command']), BUSIEST)}`);
    // The app, the core and the keeper run on pipes: a process there on a terminal is the shell or what it started.
    const onTerminal = tree.rows.filter(row => row.tty !== '?' && row.tty !== '??');
    if (onTerminal.length === 0) parts.push('--- none of them is on a terminal');
    for (const tty of new Set(onTerminal.map(row => row.tty))) {
      parts.push(`--- settings of /dev/${tty}\n${await run(['stty', process.platform === 'darwin' ? '-f' : '-F', `/dev/${tty}`, '-a'])}`);
    }
    if (process.platform === 'darwin') {
      for (const row of onTerminal) parts.push(`--- sample of pid ${row.pid}, ${row.command}\n${await run(['/usr/bin/sample', String(row.pid), '1'])}`);
      const keeper = tree.rows.find(row => row.command.includes(' --keeper '));
      if (keeper !== undefined) parts.push(`--- sample of the keeper pid ${keeper.pid}\n${await run(['/usr/bin/sample', String(keeper.pid), '1'])}`);
    }
    for (const { label, launch } of launches) parts.push(`--- ${label}: ${await launch}`);
    if (onTerminal.length > 0) {
      const pids = onTerminal.map(row => row.pid);
      parts.push(`--- the same processes at ${new Date().toISOString()}, absent once gone\n${await run(['ps', '-ww', '-o', 'pid,stat,%cpu,etime,command', '-p', pids.join(',')])}`);
      if (process.platform === 'darwin') {
        const predicate = ['process BEGINSWITH "oahd"', 'subsystem BEGINSWITH "com.apple.oah"', ...pids.map(pid => `processID == ${pid}`)].join(' OR ');
        const log = await run(['/usr/bin/log', 'show', '--last', '3m', '--info', '--style', 'compact', '--predicate', predicate], 30_000);
        const lines = log.split('\n').slice(-ROSETTA_LINES).map(line => line.slice(0, 2 * COMMAND_CHARACTERS));
        parts.push(`--- Rosetta's log and these processes' own over the last 3 minutes, the last ${ROSETTA_LINES} lines\n${lines.join('\n')}`);
      }
    }
  }
  parts.push(...logTails(join(dataDir, 'logs')));
  return parts.join('\n');
}
