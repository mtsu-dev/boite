/**
 * What the installed smoke prints when the core never published its endpoint:
 * the shell's process group with CPU and age, a stack sample of the shell on
 * macOS, and the end of every log the shell and core wrote. Likewise when the
 * terminal it opens never exits; and the failed calls the core logged when it
 * answers the smoke with -32603, masked. The data directory is deleted
 * afterwards, so this is the only trace a failed run keeps.
 */
import { closeSync, constants, existsSync, fstatSync, openSync, readdirSync, readFileSync, readSync, statSync } from 'node:fs';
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
  // The core has its socket there, which is no file to read.
  const files = readdirSync(logs, { withFileTypes: true }).filter(entry => entry.isFile()).map(({ name }) => name);
  return files.sort().map(name => `--- ${name}, last ${LOG_LINES} lines\n${tail(join(logs, name))}`);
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

/** The JSON-RPC code of an internal error: the handler threw, and only the core's log says what. */
const INTERNAL_ERROR = -32603;
/** How long before the client received the answer the core may have logged its failure. */
const MATCH_BEFORE_MS = 1000;
/** How far the client's clock reading may come before the core's, on the same machine. */
const MATCH_AFTER_MS = 50;
/** How long after the last answer the core's log buffer has surely reached the file: it writes every 250 ms. */
const DRAIN_MS = 1000;
/** The newest core logs read, newest first: the current one and the one a rotation just set aside. */
const LOG_FILES = ['core.0.ndjson', 'core.1.ndjson'];
/** How much of the end of each of them is read. */
const READ_BYTES = 512 * 1024;
/** How much of one cause is printed, of one line, and of the whole evidence. */
const CAUSE_BYTES = 600;
const LINE_BYTES = 700;
const OUTPUT_BYTES = 8 * 1024;
/** Room kept for the line that says what was left out. */
const NOTE_BYTES = 64;
/** How many answers get a header, the first ones. */
const MAX_ANSWERS = 20;
/** How many failed calls matching no answer are printed, the latest. */
const UNMATCHED_RECORDS = 5;
/** The latest time a `Date` holds. */
const MAX_DATE_MS = 8.64e15;
const MASK = '[masked]';

/** When the test's client received an internal error, and for which of its requests. */
export interface InternalAnswer { id: number; at: number }
export interface FailedRecord { at: number; requestId: string; message: string }

/**
 * The request id of `raw` if it is an internal error answer to a request of
 * this client, which numbers them from 1: nothing else of the frame is kept.
 */
export function internalErrorId(raw: string): number | undefined {
  try {
    const frame = JSON.parse(raw) as { id?: unknown; error?: { code?: unknown } } | null;
    return Number.isSafeInteger(frame?.id) && (frame!.id as number) > 0 && frame!.error?.code === INTERNAL_ERROR ? frame!.id as number : undefined;
  } catch { return undefined; }
}

/** A request id as the core logs one of a client's: a positive safe integer in decimal, nothing around it. */
const isRequestId = (value: unknown): value is string =>
  typeof value === 'string' && /^[1-9]\d{0,15}$/.test(value) && Number.isSafeInteger(Number(value));

/**
 * The `rpc.failed` records of a core log, in its order: the method and what it
 * threw, under the request id. A record whose time is no date, or whose
 * request id is no positive safe decimal integer, is skipped.
 */
export function failedRecords(ndjson: string): FailedRecord[] {
  return ndjson.split('\n').flatMap(line => {
    try {
      const record = JSON.parse(line) as { at?: unknown; event?: unknown; message?: unknown; requestId?: unknown } | null;
      return record?.event === 'rpc.failed' && typeof record.at === 'number' && Number.isFinite(record.at) && Math.abs(record.at) <= MAX_DATE_MS
        && isRequestId(record.requestId) && typeof record.message === 'string'
        ? [{ at: record.at, requestId: record.requestId, message: record.message }] : [];
    } catch { return []; }
  });
}

/**
 * Each of the test's answers with the records that can be its own: the same
 * request id, logged just before the answer arrived. Every connection numbers
 * its requests from 1, so the shell's own failure can carry the same id; an
 * older one goes with the others, a close one stays a candidate.
 */
export function matchFailures(answers: InternalAnswer[], records: FailedRecord[]): { own: { answer: InternalAnswer; records: FailedRecord[] }[]; others: FailedRecord[] } {
  const own = answers.map(answer => ({
    answer,
    records: records.filter(record => record.requestId === String(answer.id) && record.at >= answer.at - MATCH_BEFORE_MS && record.at <= answer.at + MATCH_AFTER_MS),
  }));
  const matched = new Set(own.flatMap(entry => entry.records));
  return { own, others: records.filter(record => !matched.has(record)) };
}

const notAFile = () => Object.assign(new Error('not a file'), { code: 'not a file' });

/**
 * The last `READ_BYTES` of `file`, from its first whole line. Anything but a
 * regular file is refused before it is opened: opening a named pipe waits for
 * a writer. The open does not wait either, for a pipe put there since.
 */
function readEnd(file: string): string {
  if (!statSync(file).isFile()) throw notAFile();
  const fd = openSync(file, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0));
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile()) throw notAFile();
    const size = stat.size;
    const start = Math.max(0, size - READ_BYTES);
    const buffer = Buffer.alloc(size - start);
    const read = readSync(fd, buffer, 0, buffer.length, start);
    const text = buffer.subarray(0, read).toString('utf8');
    return start === 0 ? text : text.slice(text.indexOf('\n') + 1);
  } finally { closeSync(fd); }
}

/** The failed calls of the newest core logs, oldest first, and the logs that could not be read. */
function readFailures(logs: string): { records: FailedRecord[]; unreadable: string[] } {
  const records: FailedRecord[] = [];
  const unreadable: string[] = [];
  for (const name of [...LOG_FILES].reverse()) {
    const file = join(logs, name);
    if (!existsSync(file)) continue;
    // A rotation may rename or replace the file between the check and this read.
    try { records.push(...failedRecords(readEnd(file))); }
    catch (error) { unreadable.push(`${name} unreadable: ${(error as NodeJS.ErrnoException).code ?? 'error'}`); }
  }
  return { records, unreadable };
}

/**
 * `text` with what looks like a secret replaced: each of `secrets`, a URL's
 * credentials, a bearer or basic credential, the value of a field named like
 * a token, key, secret or password, a known token prefix, a JWT, and any long
 * run of hex or base64.
 */
export function maskSecrets(text: string, secrets: readonly string[] = []): string {
  let out = text
    .replace(/(\/\/)[^/\s:@]+:[^/\s@]+@/g, `$1${MASK}@`)
    .replace(/\b(Bearer|Basic)\s+[\w.~+/=-]+/gi, `$1 ${MASK}`)
    .replace(/\b(\w*(?:token|secret|password|passwd|apikey|api_key|auth|cookie|signature)\w*)(["']?\s*[:=]\s*["']?)[^\s"'&,;]+/gi, `$1$2${MASK}`)
    .replace(/\b(?:sk|pk|rk)-[\w-]{16,}|\bgh[pousr]_\w{20,}|\bgithub_pat_\w{20,}|\bxox[abpr]-[\w-]{10,}/g, MASK)
    .replace(/\beyJ[\w-]{10,}\.[\w-]{10,}\.[\w-]{5,}/g, MASK)
    .replace(/\b[A-Fa-f0-9]{32,}\b/g, MASK)
    .replace(/[\w+/-]{40,}={0,2}/g, run => /\d/.test(run) && /[A-Za-z]/.test(run) ? MASK : run);
  // After the patterns, so a known value inside a longer secret leaves none of it.
  for (const secret of secrets) if (secret.length >= 8) out = out.split(secret).join(MASK);
  return out;
}

/** `text` in at most `max` bytes of UTF-8, saying so with its full size when cut. */
function cutBytes(text: string, max: number): string {
  const encoded = Buffer.from(text, 'utf8');
  if (encoded.length <= max) return text;
  const note = ` [cut, ${encoded.length} bytes]`;
  return `${encoded.subarray(0, Math.max(0, max - note.length)).toString('utf8').replace(/\uFFFD+$/, '')}${note}`;
}

/** A logged cause on one line, so none of it can pass for a header of the evidence. */
const oneLine = (text: string) => text.replace(/\r/g, '\\r').replace(/\n/g, '\\n');

/**
 * What the smoke prints when the core answered its own client with -32603:
 * for each such answer the `rpc.failed` records that can be its own, all
 * candidates, read once the core's log buffer has drained and waited for up
 * to `waitMs`; apart, the latest failed calls that match no answer, such as
 * the shell's own. Only these causes are printed, masked and cut, the whole
 * within `OUTPUT_BYTES`. It never throws: the smoke's own error stays the one
 * reported.
 */
export async function rpcFailureEvidence(dataDir: string, answers: InternalAnswer[], waitMs = 3000, secrets: readonly string[] = []): Promise<string> {
  const logs = join(dataDir, 'logs');
  const deadline = Date.now() + waitMs;
  // A failure already written, such as the shell's with the same id, must not end the wait before the test's own is.
  const drained = Math.min(deadline, Math.max(0, ...answers.map(answer => answer.at)) + DRAIN_MS);
  while (Date.now() < drained) await Bun.sleep(Math.min(100, drained - Date.now()));
  let read = readFailures(logs);
  let matched = matchFailures(answers, read.records);
  while (matched.own.some(entry => entry.records.length === 0) && Date.now() < deadline) {
    await Bun.sleep(100);
    read = readFailures(logs);
    matched = matchFailures(answers, read.records);
  }
  const cause = (message: string) => cutBytes(oneLine(maskSecrets(message, secrets)), CAUSE_BYTES);
  const at = (time: number) => new Date(time).toISOString();
  // The section headers and each answer's header are always printed; the records fill what room is left, in order.
  const lines: { text: string; kept: boolean }[] = [
    { text: `--- this test's -32603 answers, each with its candidate rpc.failed records: the same request id, logged from ${MATCH_BEFORE_MS} ms before to ${MATCH_AFTER_MS} ms after it`, kept: true },
  ];
  for (const { answer, records } of matched.own.slice(0, MAX_ANSWERS)) {
    const head = `request ${answer.id} answered at ${at(answer.at)}`;
    if (records.length === 0) { lines.push({ text: `${head}: no candidate within ${waitMs} ms`, kept: true }); continue; }
    lines.push({ text: `${head}, ${records.length} candidate${records.length === 1 ? '' : 's'}:`, kept: true });
    for (const record of records) lines.push({ text: `  ${at(record.at)} ${cause(record.message)}`, kept: false });
  }
  if (matched.own.length > MAX_ANSWERS) lines.push({ text: `--- ${matched.own.length - MAX_ANSWERS} more answers left out`, kept: true });
  const unmatched = matched.others.slice(-UNMATCHED_RECORDS);
  lines.push({ text: unmatched.length ? `--- failed calls matching none of this test's answers, the latest ${unmatched.length} of ${matched.others.length}` : '--- failed calls matching none of this test\'s answers: none', kept: true });
  for (const record of unmatched) lines.push({ text: `${at(record.at)} request ${record.requestId}: ${cause(record.message)}`, kept: false });
  for (const text of read.unreadable) lines.push({ text: `--- ${text}`, kept: true });
  const size = (text: string) => Buffer.byteLength(text) + 1;
  const bounded = lines.map(line => ({ ...line, text: cutBytes(line.text, LINE_BYTES) }));
  let room = OUTPUT_BYTES - NOTE_BYTES - bounded.filter(line => line.kept).reduce((sum, line) => sum + size(line.text), 0);
  let left = 0;
  const out = bounded.filter(line => {
    if (line.kept) return true;
    if (size(line.text) > room) { left += 1; return false; }
    room -= size(line.text);
    return true;
  }).map(line => line.text);
  if (left > 0) out.push(`--- ${left} lines left out to stay within ${OUTPUT_BYTES} bytes`);
  return out.join('\n');
}
