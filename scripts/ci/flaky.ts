import { readFileSync } from 'node:fs';
import { relative, resolve } from 'node:path';
import type { Subprocess } from 'bun';
import { killProcessTree } from '../../tests/e2e/lib/cleanup.ts';
import { deadlineFor, inspectedTestCommand, inspectorAddress, sampleEveryMinute, TestInspector, TestProgress, writeHangReport } from './hang-watch.ts';

// A quarantined test that fails is run once more, alone, in a fresh process; the
// job passes only if that run passes. A failure outside the list, a failure bun
// cannot name, or a count that disagrees with the named failures fails at once.
// In the merge queue (BOITE_TEST_RETRY=failed) every failure bun names gets that
// one retry, listed or not, unless more than RETRY_LIMIT failed: a test that then
// passes leaves a "Flaky test passed on retry" warning on the run. A failed
// beforeAll or afterAll has no name to select: its whole file runs again.
//
// With --job-started (epoch ms) and --job-minutes (the job's timeout-minutes),
// a run still going near the job's limit is stopped with a report in
// tests/e2e/.artifacts/hang/ and fails (hang-watch.ts).
const USAGE = 'usage: bun scripts/ci/flaky.ts [--job-started <epoch ms> --job-minutes <n>] <test files...>';
export type Quarantined = { file: string; test: string; reason: string };
/** A failed test to run again: a quarantined one with its reason, or any named failure in the merge queue. */
export type Retry = { file: string; test: string; reason?: string };

/** The merge queue retries every named failure once; other runs only the quarantined ones (ci.yml sets it). */
export const RETRY_FAILED = process.env.BOITE_TEST_RETRY === 'failed';
/** More failures than this in one file (core) or shard (E2E) are a broken change, not flaky tests. */
export const RETRY_LIMIT = 5;
/** The warning a test outside the quarantine leaves when its retry passes; queue-health.ts counts them. */
export const FLAKY_TITLE = 'Flaky test passed on retry';

const ROOT = resolve(import.meta.dir, '../..');
/** Where a run stopped at its deadline leaves its report; the shard's failure captures upload it. Tests point it at a temporary folder. */
const HANG_REPORT = resolve(ROOT, process.env.BOITE_HANG_REPORT ?? 'tests/e2e/.artifacts/hang');

export const QUARANTINE: Quarantined[] = JSON.parse(readFileSync(resolve(import.meta.dir, 'quarantine.json'), 'utf8')).tests;

const FAILED = /^\(fail\) (.+?)(?: \[[\d.]+m?s\])?$/;
const PASSED = /^\(pass\) (.+?)(?: \[[\d.]+m?s\])?$/;
/** What bun names a failed beforeAll or afterAll, alone or after its groups: `group > (unnamed)`. */
const HOOK = '(unnamed)';
const isHook = ({ test }: { test: string }) => test === HOOK || test.endsWith(` > ${HOOK}`);
const repoPath = (file: string, from = ROOT) => relative(ROOT, resolve(from, file)).replaceAll('\\', '/');

/** bun test output without colors, or the failures it lists again under "N tests failed:" before the counts of several files. */
function lines(output: string): string[] {
  return output.replace(/\x1b\[[0-9;]*m/g, '').replace(/^\d+ tests? failed:\r?\n(?:\(fail\) .*\r?\n)*/gm, '').split(/\r?\n/);
}

/** Names of the failed tests in bun test output, or undefined unless every counted failure has one. */
export function failedTests(output: string): string[] | undefined {
  const clean = lines(output);
  const names = clean.flatMap(line => line.match(FAILED)?.[1] ?? []);
  const count = clean.reduce((sum, line) => sum + Number(line.match(/^\s*(\d+) fail$/)?.[1] ?? 0), 0);
  return names.length > 0 && names.length === count ? names : undefined;
}

/**
 * The failed tests with the file each ran in, or undefined unless every one has
 * a name and a file: over several files bun prints `<path>:`, relative to `cwd`,
 * before the tests of each, as `::group::<path>:` on GitHub Actions.
 */
export function failedIn(output: string, files: string[], cwd = process.cwd()): { file: string; test: string }[] | undefined {
  if (!failedTests(output)) return undefined;
  const failed = namedIn(output, FAILED, files, cwd);
  return failed.every((entry): entry is { file: string; test: string } => entry.file !== undefined) ? failed : undefined;
}

/** The tests `marker` names, each with the file it ran in when the output tells. */
function namedIn(output: string, marker: RegExp, files: string[], cwd: string): { file: string | undefined; test: string }[] {
  const ran = files.map(file => repoPath(file));
  const named: { file: string | undefined; test: string }[] = [];
  let file = ran.length === 1 ? ran[0] : undefined;
  for (const line of lines(output)) {
    const header = ran.length === 1 ? undefined : line.match(/^(?:::group::)?(\S.*\.test\.ts):$/)?.[1];
    const test = line.match(marker)?.[1];
    if (header !== undefined) file = ran.find(candidate => candidate === repoPath(header, cwd));
    else if (test !== undefined) named.push({ file, test });
  }
  return named;
}

/**
 * Whether a retry that exited 0 ran every test it was for: bun exits 0 when
 * its pattern selects only some of them, so a test it could not select again
 * would pass unseen. A failed hook ran again when a test of its group, or of
 * its file outside any, passed. bun names no passing test to an agent: its
 * count then stands in.
 */
export function ranAgain(output: string, entries: Retry[], files: string[], cwd = process.cwd()): boolean {
  const passed = namedIn(output, PASSED, files, cwd);
  if (!passed.length) return lines(output).reduce((sum, line) => sum + Number(line.match(/^\s*(\d+) pass$/)?.[1] ?? 0), 0) >= entries.length;
  return entries.every(entry => passed.some(({ file, test }) => (file === undefined || file === entry.file)
    && (isHook(entry) ? test.startsWith(entry.test.slice(0, -HOOK.length)) : test === entry.test)));
}

/** The entries that cover every failed test of these files (absolute or repo-relative), or undefined when one is not quarantined. */
export function quarantined(names: string[] | undefined, files: string[], list = QUARANTINE): Quarantined[] | undefined {
  if (!names?.length) return undefined;
  const ran = new Set(files.map(file => repoPath(file)));
  const entries = names.map(name => list.find(entry => entry.test === name && ran.has(entry.file)));
  return entries.every(Boolean) ? [...new Set(entries as Quarantined[])] : undefined;
}

/**
 * What a failed run runs again: its quarantined tests when every failure is
 * one. With `any`, every failure bun named, RETRY_LIMIT at most.
 */
export function retries(output: string, files: string[], any = RETRY_FAILED, list = QUARANTINE, cwd = process.cwd()): Retry[] | undefined {
  const failed = failedIn(output, files, cwd);
  // No file per failure (bun prints none to an agent): the names alone find the quarantined ones.
  if (!failed) return quarantined(failedTests(output), files, list);
  const entries: Retry[] = failed.map(({ file, test }) => list.find(entry => entry.file === file && entry.test === test) ?? { file, test });
  const once = entries.filter((entry, at) => entries.findIndex(other => other.file === entry.file && other.test === entry.test) === at);
  if (once.every(entry => entry.reason !== undefined)) return once;
  return any && failed.length <= RETRY_LIMIT ? once : undefined;
}

/**
 * A `bun test -t` pattern selecting these tests: bun prints `a > b` and matches
 * `a b` for a test `b` in a group `a`, and `a > b` for a test of that very name.
 */
export function namePattern(entries: { test: string }[]): string {
  const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return `^(?:${entries.map(entry => entry.test.split(' > ').map(escape).join('(?: > | )')).join('|')})$`;
}

/** The `bun test` arguments that run these entries again: no pattern selects a failed hook, so its file runs whole. */
export function selection(entries: { test: string }[]): string[] {
  return entries.some(isHook) ? [] : ['-t', namePattern(entries)];
}

/** Before the retry: the quarantined tests it runs again, with their reason. */
export function announce(entries: Retry[]): void {
  for (const entry of entries) if (entry.reason !== undefined) console.log(`::warning file=${entry.file},title=Quarantined test retried::${entry.test} (${entry.reason})`);
}

/** After a retry that passed: the tests no list excused, which are flaky until fixed or quarantined. */
export function announceFlaky(entries: Retry[]): void {
  for (const entry of entries) {
    const fix = isHook(entry) ? 'fix this beforeAll or afterAll' : 'fix it or list it in scripts/ci/quarantine.json';
    if (entry.reason === undefined) console.log(`::warning file=${entry.file},title=${FLAKY_TITLE}::${entry.test} failed, then passed alone: ${fix}`);
  }
}

interface Tests {
  child: Subprocess;
  output: () => string;
  stderr: () => string;
  exited: Promise<number>;
}

/** `bun test` with its output shown as it comes and kept, stdout and stderr apart. */
function spawnTests(command: string[]): Tests {
  const child = Bun.spawn(command, { stdin: 'ignore', stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  const text = { stdout: '', stderr: '' };
  const forward = async (stream: ReadableStream<Uint8Array>, sink: NodeJS.WriteStream, into: keyof typeof text) => {
    const decoder = new TextDecoder();
    for await (const chunk of stream) {
      sink.write(chunk);
      text[into] += decoder.decode(chunk, { stream: true });
    }
    text[into] += decoder.decode();
  };
  const streams = Promise.all([forward(child.stdout, process.stdout, 'stdout'), forward(child.stderr, process.stderr, 'stderr')]);
  return {
    child,
    output: () => `${text.stdout}\n${text.stderr}`,
    stderr: () => text.stderr,
    exited: Promise.all([streams, child.exited]).then(([, code]) => code),
  };
}

/**
 * Runs `command`; with a deadline, under the watch, and stopped with a report
 * in HANG_REPORT when it passes. `stopped` is the report's summary.
 */
async function run(command: string[], deadline?: number): Promise<{ code: number; output: string; stopped?: string }> {
  if (deadline === undefined) {
    const tests = spawnTests(command);
    return { code: await tests.exited, output: tests.output() };
  }
  const progress = new TestProgress();
  const sampling = sampleEveryMinute(progress);
  let tests = spawnTests(inspectedTestCommand(command));
  let inspector: TestInspector | undefined;
  let missing: string | undefined;
  let stopped: Promise<string> | undefined;
  // The deadline covers the inspector's start too, and whichever bun runs then.
  const stop = () => {
    const pid = tests.child.pid;
    stopped ??= writeHangReport({ dir: HANG_REPORT, pid, deadline, progress, inspector, missing, output: tests.output(), samples: sampling.samples })
      .finally(() => killProcessTree(pid));
  };
  const timer = setTimeout(stop, Math.max(0, deadline - Date.now()));
  try {
    inspector = await connect(tests, progress);
  } catch (error) {
    missing = error instanceof Error ? error.message : String(error);
    // `--inspect-wait` has run no test yet: they run once, without the inspector.
    if (stopped === undefined && tests.child.exitCode === null) {
      console.log(`::warning title=Test run without the inspector::${missing}; the tests run without it, and a hang report then names no test`);
      killProcessTree(tests.child.pid);
      await tests.exited;
      // The deadline may pass while its output closes: then the run ends
      // stopped. Otherwise `timer`, still armed on it, now covers this bun.
      if (stopped === undefined && Date.now() < deadline) tests = spawnTests(command);
      else stop();
    }
  }
  const code = await tests.exited;
  clearTimeout(timer);
  sampling.stop();
  const summary = await stopped;
  inspector?.close();
  return { code, output: tests.output(), ...(summary === undefined ? {} : { stopped: summary }) };
}

/** The watch on the inspector of `tests`, once bun printed its address and accepted the socket. */
async function connect(tests: Tests, progress: TestProgress): Promise<TestInspector> {
  const until = Date.now() + 60_000;
  let url: string | undefined;
  while ((url = inspectorAddress(tests.stderr())) === undefined && tests.child.exitCode === null && Date.now() < until) await Bun.sleep(50);
  if (url !== undefined) return TestInspector.connect(url, progress);
  throw new Error(tests.child.exitCode === null ? 'bun test never printed its inspector address within 60 s' : `bun test exited ${tests.child.exitCode} before its inspector listened`);
}

/** Value of `--name <value>` in `args`, removed from them. */
function option(args: string[], name: string): string | undefined {
  const at = args.indexOf(name);
  if (at < 0) return undefined;
  const value = args[at + 1];
  if (value === undefined || value.startsWith('--')) throw new Error(`${name} needs a value`);
  args.splice(at, 2);
  return value;
}

if (import.meta.main) {
  const files = process.argv.slice(2);
  const started = option(files, '--job-started');
  const minutes = option(files, '--job-minutes');
  if ((started === undefined) !== (minutes === undefined)) throw new Error('--job-started and --job-minutes go together');
  const deadline = started === undefined ? undefined : deadlineFor(Number(started), Number(minutes));
  if (deadline !== undefined && !Number.isFinite(deadline)) throw new Error(`--job-started ${started} --job-minutes ${minutes} is not a time`);
  if (!files.length) throw new Error(USAGE);
  const first = await run([process.execPath, 'test', ...files], deadline);
  const retry = first.code === 0 || first.stopped !== undefined ? undefined : retries(first.output, files);
  if (first.stopped !== undefined) {
    fail(first.stopped);
    process.exitCode = 1;
  } else if (retry) {
    announce(retry);
    const again = [...new Set(retry.map(entry => entry.file))];
    const select = selection(retry);
    console.log(`\nRetrying ${retry.length} failed test(s) once in ${again.join(', ')}${select.length ? '' : ', every test: a failed beforeAll or afterAll has no name to select'}`);
    const second = await run([process.execPath, 'test', ...again.map(file => resolve(ROOT, file)), ...select], deadline);
    const ran = second.code !== 0 || ranAgain(second.output, retry, again);
    if (second.stopped !== undefined) fail(second.stopped);
    else if (second.code === 0 && ran) {
      console.log('Failed tests passed on retry');
      announceFlaky(retry);
    } else console.log(ran ? 'Failed tests failed again' : 'A failed test did not run again');
    process.exitCode = second.stopped === undefined && ran ? second.code : 1;
  } else process.exitCode = first.code;
}

function fail(summary: string): void {
  console.log(`\n${summary}\nReport: ${relative(ROOT, HANG_REPORT)}`);
  // One annotation per line of the summary would drown the run page: the first two name the stop and the test.
  console.log(`::error title=Test run stopped at its deadline::${summary.split('\n').slice(0, 2).join(' ').replace(/[\r\n%]/g, ' ')}`);
}
