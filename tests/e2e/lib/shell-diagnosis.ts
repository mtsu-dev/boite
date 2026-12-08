import { closeSync, copyFileSync, existsSync, fstatSync, mkdirSync, openSync, readSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Subprocess } from 'bun';
import type { BrowserPage } from './cdp.ts';
import { reportOnHang } from './hang-report.ts';
import { windowsProcessTree } from './process-tree.ts';

/** The webview exposes its page target before the IPC bridge is injected. */
export const TAURI_READY = "typeof window.__TAURI_INTERNALS__?.invoke === 'function'";

/** The newest records of `<dataDir>/logs/shell.0.ndjson` a diagnosis prints. */
const SHELL_LOG_RECORDS = 60;
/** How much of the log's end is read to find them, whatever its size. */
const SHELL_LOG_TAIL_BYTES = 256 * 1024;
const MESSAGE_CHARS = 300;
/** The newest `shell.webview.*` records a page that never got its bridge reports, from the same tail. */
const WEBVIEW_RECORDS = 40;
/** How long each devtools question of that report may take: the page may be what hangs. */
const PROBE_TIMEOUT_MS = 3_000;
const TARGETS_CHARS = 4_000;
/** The Chromium net log a test shell's WebView2 writes under `<dataDir>/logs`. */
const NET_LOG = 'webview-net.json';

/** Events of a shell's log that say how it closed: the window, the quit, the exit, a panic, WebView2, its main thread, its core. */
const CLOSE_EVENTS = /^shell\.(window\.close-requested|quit|exit|panic|webview\.(process-failed|restart)|main-thread\.|core\.(exited|kill-child))/;
/** The newest of those records a closing failure prints. */
const CLOSE_RECORDS = 20;
/** How long a closing failure waits for a shell that may be exiting, for its exit code. */
const EXIT_GRACE_MS = 5_000;

/** Each shell `trackShell` was handed, by pid, with when it exited. */
const tracked = new Map<number, { child: Subprocess; exitedAt: number | null }>();

/** Keeps a spawned shell's handle, so a failure can report its exit code; returns its pid. */
export function trackShell(child: Subprocess): number {
  const entry = { child, exitedAt: null as number | null };
  tracked.set(child.pid, entry);
  void child.exited.then(() => { entry.exitedAt = Date.now(); }, () => undefined);
  return child.pid;
}

/**
 * A test that lost its shell page (`the browser is closed`, a closed devtools
 * socket) has no word on the shell itself. This returns an error with the
 * test's failure as its cause and first line, then the shell's state and exit
 * code (waiting up to `EXIT_GRACE_MS` for one that is exiting), when the
 * devtools socket closed, whether the core runs, the newest close and exit
 * records of the shell's log and, on Windows, its process tree. Times are
 * UTC, as in the log. A diagnosis step that fails adds a line and never
 * replaces the failure.
 */
export async function withShellState(error: unknown, shell: { dataDir: string; pid: number }, page?: BrowserPage, corePid?: number): Promise<Error> {
  const failedAt = Date.now();
  const report = await closeReport(shell, failedAt, page, corePid).catch((diagnosisError: unknown) => `The shell diagnosis failed: ${errorText(diagnosisError)}`);
  // bun test prints the cause after it, with its own code frame and stack.
  return new Error(`${errorText(error)}\n${report}`, { cause: error });
}

async function closeReport(shell: { dataDir: string; pid: number }, failedAt: number, page?: BrowserPage, corePid?: number): Promise<string> {
  const clock = (at: number) => new Date(at).toISOString().slice(11, 23);
  const entry = tracked.get(shell.pid);
  if (entry !== undefined && entry.child.exitCode === null && entry.child.signalCode === null) {
    await Promise.race([entry.child.exited.catch(() => undefined), Bun.sleep(EXIT_GRACE_MS)]);
  }
  let state: string;
  if (entry === undefined) state = `${running(shell.pid) ? 'running' : 'gone'}, exit code unknown (not spawned through trackShell)`;
  else if (entry.child.exitCode === null && entry.child.signalCode === null) state = `still running ${Date.now() - failedAt} ms after the failure`;
  else {
    const code = entry.child.exitCode;
    // Windows reports a crash as an NTSTATUS, readable in hexadecimal.
    const shown = code === null ? `signal ${entry.child.signalCode}` : `code ${code}${(code >>> 0) > 0xffff ? ` (0x${(code >>> 0).toString(16).toUpperCase()})` : ''}`;
    state = `exited with ${shown}${entry.exitedAt === null ? '' : ` at ${clock(entry.exitedAt)}, ${entry.exitedAt <= failedAt ? `${failedAt - entry.exitedAt} ms before` : `${entry.exitedAt - failedAt} ms after`} the failure`}`;
  }
  const socket = page?.socketClosed;
  const records = shellRecords(shell.dataDir);
  const closing = typeof records === 'string'
    ? records
    : records.filter(record => CLOSE_EVENTS.test(record.event)).slice(-CLOSE_RECORDS).map(record => record.text).join('\n') || '  (none)';
  const listing = running(shell.pid) ? await processTree(shell.pid).catch((treeError: unknown) => `(could not list it: ${errorText(treeError)})`) : '(not running)';
  return [
    `Failure caught at ${clock(failedAt)}`,
    `Shell ${shell.pid}: ${state}`,
    `Devtools socket: ${page === undefined ? 'no page' : socket === null || socket === undefined ? 'open' : `closed ${socket.code} ${JSON.stringify(socket.reason)} at ${clock(socket.at)}`}`,
    ...(corePid === undefined ? [] : [`Core ${corePid}: ${running(corePid) ? 'running' : 'gone'}`]),
    `Shell ${shell.pid} close and exit records (newest ${CLOSE_RECORDS} of ${join(shell.dataDir, 'logs', 'shell.0.ndjson')}):`,
    closing,
    `Shell ${shell.pid} process tree: ${listing}`,
  ].join('\n');
}

/** A hidden shell a test drives: its debugging port, data directory and pid. */
export interface ShellUnderTest { port: number; dataDir: string; pid: number }

/** What a diagnosis asks the system, which a test can make fail. */
export interface DiagnosisProbes { processTree?: (shellPid: number) => Promise<string> }

/**
 * What a hidden shell that never exposed its page left behind: the end of its
 * own log, which says whether `build_main_window` returned (the `main-window`
 * startup phase), whether the page started and finished loading, whether the
 * watchdog saw the main thread blocked and whether a WebView2 process failed;
 * and on Windows the process tree under the shell, which says whether WebView2
 * ever started a renderer. The text, after the attach `failure` it explains,
 * also goes to `tests/e2e/.artifacts/shell-<pid>-diagnosis.txt`, which CI
 * uploads.
 */
export async function describeShell(dataDir: string, shellPid: number, failure = ''): Promise<string> {
  const text = `${await shellReport(dataDir, shellPid)}\n${keepNetLog(dataDir, shellPid)}`;
  writeArtifact(`shell-${shellPid}-diagnosis.txt`, failure === '' ? text : `${failure}\n${text}`);
  return text;
}

/**
 * Waits for the shell page's IPC bridge (`TAURI_READY`). A page that never
 * gets it fails with what the attach did not show: the target the test
 * attached to, `/json/list` at the failure, the frame and its navigation
 * history as devtools reports them, each main-frame navigation event and
 * document request the page saw since the attach, the shell's `shell.webview.*` records
 * (`shell.webview.page-load` started and finished), its log tail and process
 * tree. The text also goes to `tests/e2e/.artifacts/shell-<pid>-not-ready.txt`,
 * which the desktop job uploads as `desktop-failure-captures`.
 */
export async function waitForShellPage(page: BrowserPage, shell: ShellUnderTest, timeoutMs = 15_000, probes: DiagnosisProbes = {}): Promise<void> {
  try {
    await page.waitFor(TAURI_READY, timeoutMs);
    // A run stopped at its deadline (scripts/ci/hang-watch.ts) reports this
    // shell's page, log tail and process tree while the shell runs.
    const forget = reportOnHang(`shell ${shell.pid}`, async () => {
      if (!running(shell.pid)) {
        forget();
        return '(exited)';
      }
      const [pageText, shellText] = await Promise.all([page.hangReport(), shellReport(shell.dataDir, shell.pid, probes.processTree ?? processTree)]);
      return `${pageText}\n${shellText}`;
    });
  } catch (error) {
    // The wait's failure is what the caller needs: a diagnosis that fails, or
    // cannot be saved, adds a line to it and never takes its place.
    const failure = errorText(error);
    const report = await notReadyReport(page, shell, probes.processTree ?? processTree)
      .catch((diagnosisError: unknown) => `The diagnosis failed: ${errorText(diagnosisError)}`);
    const text = `${failure}\n${report}\n${keepNetLog(shell.dataDir, shell.pid)}`;
    const name = `shell-${shell.pid}-not-ready.txt`;
    let unsaved = '';
    try {
      writeArtifact(name, text);
    } catch (writeError) {
      unsaved = `\nCould not write the artifact ${name}: ${errorText(writeError)}`;
    }
    throw new Error(`${text}${unsaved}`, { cause: error });
  }
}

async function notReadyReport(page: BrowserPage, shell: ShellUnderTest, tree: (shellPid: number) => Promise<string>): Promise<string> {
  const ask = (method: string) => page.send(method, {}, PROBE_TIMEOUT_MS).then(
    result => JSON.stringify(result),
    (error: unknown) => `(no answer: ${error instanceof Error ? error.message.split('\n', 1)[0] : String(error)})`,
  );
  const [targets, frames, history, shellText] = await Promise.all([
    fetch(`http://127.0.0.1:${shell.port}/json/list`, { signal: AbortSignal.timeout(PROBE_TIMEOUT_MS) })
      .then(response => response.text())
      .then(
        text => text.replace(/\s+/g, ' ').slice(0, TARGETS_CHARS),
        (error: unknown) => `(no answer: ${error instanceof Error ? error.message : String(error)})`,
      ),
    ask('Page.getFrameTree'),
    ask('Page.getNavigationHistory'),
    shellReport(shell.dataDir, shell.pid, tree),
  ]);
  const records = shellRecords(shell.dataDir);
  const webview = typeof records === 'string'
    ? records
    : records.filter(record => record.event.startsWith('shell.webview.')).slice(-WEBVIEW_RECORDS).map(record => record.text).join('\n') || '  (none)';
  const navigations = page.navigationLog();
  return [
    `Attached target: ${JSON.stringify(page.target)}`,
    `/json/list of port ${shell.port} now: ${targets}`,
    `Page.getFrameTree: ${frames}`,
    `Page.getNavigationHistory: ${history}`,
    `Main frame navigation since the devtools socket opened (${navigations.length}):`,
    navigations.map(line => `  ${line}`).join('\n') || '  (none: devtools reported no navigation of this page)',
    `Shell ${shell.pid} webview records (newest ${WEBVIEW_RECORDS} shell.webview.* of the log tail):`,
    webview,
    shellText,
  ].join('\n');
}

async function shellReport(dataDir: string, shellPid: number, tree = processTree): Promise<string> {
  const records = shellRecords(dataDir);
  const tail = typeof records === 'string' ? records : records.slice(-SHELL_LOG_RECORDS).map(record => record.text).join('\n');
  // A probe that cannot read the processes throws: the log tail stays.
  const listing = await tree(shellPid).catch((error: unknown) => `(could not list it: ${errorText(error)})`);
  return `Shell ${shellPid} log (newest ${SHELL_LOG_RECORDS} records of ${join(dataDir, 'logs', 'shell.0.ndjson')}):\n${tail}\n`
    + `Shell ${shellPid} process tree: ${listing}`;
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function running(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function writeArtifact(name: string, text: string): void {
  const artifacts = join(import.meta.dir, '..', '.artifacts');
  mkdirSync(artifacts, { recursive: true });
  writeFileSync(join(artifacts, name), text);
}

/**
 * Copies the shell's WebView2 net log (`--log-net-log` in `test_browser_args`,
 * `apps/shell/src-tauri/src/window.rs`) beside the report, since the data
 * directory goes with the test. The browser is still writing it: the copy
 * ends without its closing bracket, which `chrome://net-export` viewers accept.
 */
function keepNetLog(dataDir: string, shellPid: number): string {
  const from = join(dataDir, 'logs', NET_LOG);
  if (!existsSync(from)) return `Net log: none at ${from}`;
  const name = `shell-${shellPid}-${NET_LOG}`;
  try {
    const artifacts = join(import.meta.dir, '..', '.artifacts');
    mkdirSync(artifacts, { recursive: true });
    copyFileSync(from, join(artifacts, name));
    return `Net log: ${name}, ${statSync(from).size} bytes`;
  } catch (error) {
    return `Net log: could not keep ${from}: ${errorText(error)}`;
  }
}

/** The records of the log's tail, each with its event and printed line; a string says why there are none. */
function shellRecords(dataDir: string): Array<{ event: string; text: string }> | string {
  const path = join(dataDir, 'logs', 'shell.0.ndjson');
  if (!existsSync(path)) return '  (none: the shell never started its log)';
  let lines: string[];
  try {
    lines = readTail(path).split('\n').filter(line => line.trim() !== '');
  } catch (error) {
    return `  (unreadable: ${error instanceof Error ? error.message : String(error)})`;
  }
  return lines.map((line) => {
    try {
      const record = JSON.parse(line) as { at?: number; level?: string; event?: string; message?: string; runId?: string; data?: Record<string, unknown> };
      const at = typeof record.at === 'number' ? new Date(record.at).toISOString().slice(11, 23) : '?';
      // `shell.webview.page-load` says started or finished only in its data.
      const data = record.data !== undefined && Object.keys(record.data).length > 0 ? ` ${JSON.stringify(record.data).slice(0, MESSAGE_CHARS)}` : '';
      return { event: record.event ?? '?', text: `  ${at} ${record.runId?.slice(0, 8) ?? '?'} ${record.level ?? '?'} ${record.event ?? '?'} ${(record.message ?? '').slice(0, MESSAGE_CHARS)}${data}` };
    } catch {
      return { event: '?', text: `  ${line.slice(0, MESSAGE_CHARS)}` };
    }
  });
}

/** The last `SHELL_LOG_TAIL_BYTES` of a file, its first partial line dropped. */
function readTail(path: string): string {
  const fd = openSync(path, 'r');
  try {
    const size = fstatSync(fd).size;
    const start = Math.max(0, size - SHELL_LOG_TAIL_BYTES);
    const buffer = Buffer.alloc(size - start);
    const read = readSync(fd, buffer, 0, buffer.length, start);
    // Cut on the newline byte before decoding, so a window that starts inside
    // a character drops its broken record with the rest of that line.
    const from = start === 0 ? 0 : buffer.subarray(0, read).indexOf(0x0a) + 1;
    return buffer.subarray(from, read).toString('utf8');
  } finally {
    closeSync(fd);
  }
}

/** The shell and every descendant, WebView2's processes with their `--type`. */
async function processTree(shellPid: number): Promise<string> {
  if (process.platform !== 'win32') return '(only collected on Windows)';
  const tree = await windowsProcessTree(shellPid);
  return tree.length === 0 ? `(none: pid ${shellPid} is not running)` : JSON.stringify(tree, null, 2);
}
