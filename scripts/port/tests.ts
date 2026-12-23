/**
 * Runs the TypeScript core's own tests (`packages/core/test`, those that start a whole core) on another core, and
 * says what became of each. No test is changed: `tests-harness.ts` takes the place of their harness.
 *
 *     bun scripts/port/tests.ts --core target/debug/boite [--jobs 3] [--limit 60] [--out table.tsv]
 *         [--keep folder] [--wire folder] [pattern]...
 *     bun scripts/port/tests.ts --core ts [--cli target/debug/boite] [pattern]...
 *
 * A pattern is a part of the name of a file, or of a test. `--core ts` is the true harness on the TypeScript core: a
 * test that is red there too says nothing of the other one. `--limit` is for how many seconds a file may run, on top
 * of what it takes on the TypeScript core. `--keep` leaves in that folder all that each file printed, `--wire` which
 * fields the core's answers and events had, for `keys.ts`. `--cli` runs the files that use the command line, with that
 * program in its place, on either core.
 *
 * The table has a line for each test: file, test, verdict, reason.
 * - `pass`
 * - `fail`: the core answers something else, or too late. A bug of the core, or a sentence that changed.
 * - `missing`: the core says that it has no such method.
 * - `inside`: the test looks at something of the TypeScript core that the contract does not tell (`tests-answers.ts`
 *   has what it does), puts something in its place, or starts no core. It says nothing of the other core.
 *   `inside: perhaps`: it failed, and may do so because it shortens a wait of the TypeScript core
 *   (`CAPACITY_RETRY.delaysMs = `), or has a driver that the other core takes another way (`tests-driver.ts`).
 * - `skipped`: the test skips itself here.
 * A file that is stopped at its limit, or falls, has a line `(the file)` with `fail`. The tests after that did not run.
 */
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const ROOT = join(import.meta.dir, '..', '..');
const CORE = join(ROOT, 'packages/core');
const VERDICTS = ['pass', 'fail', 'missing', 'inside', 'skipped'] as const;
/** How long a test may take that does not say so itself. */
const TEST_MS = 15_000;
/** How many lines the screen gets. */
const LINES = 60;

type Verdict = (typeof VERDICTS)[number];
interface Result {
  file: string;
  test: string;
  verdict: Verdict;
  reason: string;
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    core: { type: 'string', default: 'target/debug/boite' },
    cli: { type: 'string' },
    jobs: { type: 'string', default: '3' },
    limit: { type: 'string', default: '60' },
    out: { type: 'string' },
    keep: { type: 'string' },
    wire: { type: 'string' },
  },
});
const isTypeScript = values.core === 'ts';

const SECONDS = (JSON.parse(readFileSync(join(ROOT, 'scripts/ci/core-durations.json'), 'utf8')) as { seconds: Record<string, Record<string, number>> })
  .seconds['linux-x64'] ?? {};
const usual = (file: string): number => SECONDS[file] ?? 10;

interface Run {
  file: string;
  /** The names of the tests to run, as an expression: all of them without. */
  only?: string;
}

/** Whether a test starts a core, by itself or through a file it shares with others. */
function startsCore(text: string): boolean {
  if (text.includes('startTestCore')) return true;
  const shared = [...text.matchAll(/ from '\.\/((?:browser\/)?[\w-]+\.ts)'/g)].filter(([, name]) => name !== 'harness.ts');
  return shared.some(([, name]) => readFileSync(join(CORE, 'test', name!), 'utf8').includes('startTestCore'));
}

/** The files that start a core and are named, or have a test that is. The longest come first. */
function chosen(): Run[] {
  const runs: Run[] = [];
  for (const file of readdirSync(join(CORE, 'test')).filter((name) => name.endsWith('.test.ts'))) {
    const text = readFileSync(join(CORE, 'test', file), 'utf8');
    if (!startsCore(text) || (values.cli !== undefined && !text.includes('runCli'))) continue;
    if (positionals.length === 0 || positionals.some((pattern) => file.includes(basename(pattern)))) runs.push({ file });
    else {
      const tests = positionals.filter((pattern) => text.includes(pattern));
      if (tests.length > 0) runs.push({ file, only: tests.map((name) => name.replace(/[$()*+.?[\\\]^{|}]/g, '\\$&')).join('|') });
    }
  }
  return runs.sort((a, b) => usual(b.file) - usual(a.file));
}

/** A file and its cores have a home and a temporary folder of their own, and none of the agents installed here. */
function alone(folder: string, plays: boolean): Record<string, string> {
  for (const name of ['home', 'bin', 'tmp']) mkdirSync(join(folder, name), { recursive: true });
  // A script that an agent runs has the variables of its test, as `tests-harness.ts` last wrote them.
  const bun = `#!/bin/sh\n. '${join(folder, 'env')}'\nexec '${process.execPath}' "$@"\n`;
  writeFileSync(join(folder, 'bin/bun'), bun, { mode: 0o755 });
  writeFileSync(join(folder, 'env'), '');
  writeFileSync(join(folder, 'pids'), '');
  return {
    PATH: `${join(folder, 'bin')}:/usr/local/bin:/usr/bin:/bin`,
    HOME: join(folder, 'home'),
    TMPDIR: join(folder, 'tmp'),
    LANG: 'C.UTF-8',
    // The Rust core has none in it, and would download one for each test that has a plugin run. It is not the one above:
    // a plugin does not have the variables of its test.
    BOITE_BUN: process.execPath,
    ...(isTypeScript ? {} : { BOITE_TEST_CORE: resolve(values.core), BOITE_TEST_PIDS: join(folder, 'pids') }),
    ...(values.cli === undefined ? {} : { BOITE_TEST_CLI: resolve(values.cli) }),
    ...(values.wire === undefined ? {} : { BOITE_TEST_WIRE: resolve(values.wire) }),
    // The core has an agent of the test's own only where a test asks for it.
    ...(!isTypeScript && plays ? { BOITE_TEST_PLAYS: '1' } : {}),
  };
}

async function run({ file, only }: Run, folder: string): Promise<Result[]> {
  const env = alone(folder, /setDriver\(|scripted\(/.test(readFileSync(join(CORE, 'test', file), 'utf8')));
  const command = [
    process.execPath, 'test', '--timeout', String(TEST_MS),
    ...(isTypeScript ? [] : ['--preload', join(import.meta.dir, 'tests-harness.ts')]),
    ...(values.cli === undefined ? [] : ['--preload', join(import.meta.dir, 'tests-cli.ts')]),
    ...(values.wire === undefined ? [] : ['--preload', join(import.meta.dir, 'tests-wire.ts')]),
    ...(only === undefined ? [] : ['-t', only]),
    `./test/${file}`,
  ];
  // Not a pipe: a process that a test leaves behind would hold it open.
  const log = join(folder, 'log');
  const patience = 1000 * Math.round(Number(values.limit) + usual(file));
  const test = Bun.spawn(command, { cwd: CORE, env, stdin: 'ignore', stdout: 'ignore', stderr: Bun.file(log), timeout: patience, killSignal: 'SIGKILL' });
  running.add(test);
  await test.exited;
  running.delete(test);
  for (const pid of readFileSync(join(folder, 'pids'), 'utf8').split('\n').filter(Boolean)) end(Number(pid));

  const output = readFileSync(log, 'utf8');
  if (values.keep !== undefined) writeFileSync(join(values.keep, `${file}.txt`), output);
  const results = read(file, output);
  if (test.signalCode !== null) results.push({ file, test: '(the file)', verdict: 'fail', reason: `stopped after ${patience / 1000} s` });
  else if (results.length === 0 && only === undefined) results.push({ file, test: '(the file)', verdict: 'fail', reason: reasonOf(output.split('\n')) });
  return results;
}

/** The files that run now. When this one is stopped, they are, and what ran so far is told. */
const running = new Set<Bun.Subprocess>();
for (const signal of ['SIGINT', 'SIGTERM'] as const) {
  process.on(signal, () => {
    waiting.length = 0;
    for (const test of running) test.kill('SIGKILL');
  });
}

/** Ends a core that a stopped file left, with its agents. */
function end(core: number): void {
  try {
    // Its number may be that of another program by now.
    if (readFileSync(`/proc/${core}/environ`, 'latin1').includes('BOITE_TEST_PIDS=')) process.kill(core, 'SIGTERM');
  } catch {
    /* it has ended */
  }
}

/** What bun says of each test comes after all that the test printed. */
function read(file: string, output: string): Result[] {
  const results: Result[] = [];
  const changed = isTypeScript ? [] : changedIn(file);
  let said: string[] = [];
  // After many tests bun repeats the names of those that failed.
  for (const line of output.split(/^\d+ tests failed:$/m)[0]?.split('\n') ?? []) {
    const [, end, name] = /^\((pass|fail|skip|todo)\) (.*?)(?: \[[\d.]+m?s\])?$/.exec(line) ?? [];
    if (end !== undefined && name !== undefined) {
      const told = why(said);
      // One that passes without what it asked for proves nothing.
      const verdict = end === 'fail' || (end === 'pass' && told === 'inside') ? told : end === 'pass' ? 'pass' : 'skipped';
      const reason = verdict === 'pass' || verdict === 'skipped' ? '' : reasonOf(said, verdict);
      const perhaps = verdict !== 'fail' ? undefined
        : changed.length > 0 && reason.includes('timed out') ? `${changed.join(', ')} =`
        : PERHAPS.exec(said.join('\n'))?.[1];
      results.push({ file, test: name, ...(perhaps === undefined ? { verdict, reason } : { verdict: 'inside', reason: `inside: perhaps, ${perhaps}: ${reason}`.slice(0, 200) }) });
      said = [];
    } else if (/^ {2}\^ this test timed out/.test(line)) {
      const last = results.at(-1);
      if (last !== undefined && last.reason === '') last.reason = line.slice(4);
    } else said.push(line);
  }
  return results;
}

/** The settings of the TypeScript core, most of them waits, that a file changes in its own process: `NAME.key = `. */
function changedIn(file: string): string[] {
  const text = readFileSync(join(CORE, 'test', file), 'utf8');
  const names = [...text.matchAll(/import \{([^}]*)\} from '\.\.\/src\//g)].flatMap(([, list = '']) => list.match(/\b[A-Z][A-Z_]+\b/g) ?? []);
  return names.filter((name) => new RegExp(`\\b${name}\\.\\w+ = |Object\\.assign\\(${name}\\b`).test(text));
}

/** What a driver of the test does that this core may take another way. */
const PERHAPS = /^perhaps inside: (.*)$/m;
const MISSING = /This version of Boite has no [\w.]+\./;

function why(said: string[]): Verdict {
  // What stands behind a number is a line of the test, which bun shows.
  const told = said.filter((line) => !/^\s*\d+ \| /.test(line));
  if (told.some((line) => line.includes('inside: ') && !PERHAPS.test(line))) return 'inside';
  return told.some((line) => MISSING.test(line)) ? 'missing' : 'fail';
}

function reasonOf(said: string[], verdict: Verdict = 'fail'): string {
  const told = said.filter((line) => !/^\s*\d+ \| /.test(line));
  const named = { inside: /^(?!perhaps ).*inside: /, missing: MISSING }[verdict as string];
  const from = told.findIndex((line) => (named ?? /^(\w*[eE]rror|\w+): /).test(line));
  const after = told.slice(from + 1);
  // What was expected and what came say more than the name of the comparison.
  const compared = named !== undefined ? [] : after.filter((line) => /^(Expected|Received|[-+] )/.test(line) && !/^[-+] (Expected|Received)/.test(line)).slice(0, 2);
  const place = after.map((line) => /\/test\/([\w.-]+\.test\.ts:\d+)/.exec(line)?.[1]).find((found) => found !== undefined);
  const line = [told[from], ...compared].join(' ').replace(/\s+/g, ' ').trim();
  return `${line.slice(0, 160)}${place === undefined ? '' : ` (${place})`}`.slice(0, 200);
}

/** Writes the table after each file: a run that is cut leaves what it had. */
function save(): void {
  results.sort((a, b) => a.file.localeCompare(b.file));
  if (values.out === undefined) return;
  const clean = (text: string): string => text.replace(/\s+/g, ' ');
  writeFileSync(values.out, results.map(({ file, test, verdict, reason }) => `${[file, clean(test), verdict, reason].join('\t')}\n`).join(''));
}

for (const kept of [values.keep, values.wire]) if (kept !== undefined) mkdirSync(kept, { recursive: true });
// Short: Chrome puts a socket in the temporary folder of a file, whose address may have 107 letters.
const folder = mkdtempSync(join(tmpdir(), 'bt-'));
let begun = 0;
const started = Date.now();
const waiting = chosen();
const results: Result[] = [];
await Promise.all(Array.from({ length: Number(values.jobs) }, async () => {
  for (let next = waiting.shift(); next !== undefined; next = waiting.shift()) {
    const own = join(folder, String(begun++));
    results.push(...(await run(next, own)));
    rmSync(own, { recursive: true, force: true });
    save();
  }
}));
rmSync(folder, { recursive: true, force: true });

const count = (of: Result[]): string => VERDICTS.map((verdict) => `${of.filter((one) => one.verdict === verdict).length} ${verdict}`).join(', ');
const files = [...new Set(results.map(({ file }) => file))].map((file) => ({ file, of: results.filter((one) => one.file === file) }));
const red = files.filter(({ of }) => of.some(({ verdict }) => verdict !== 'pass' && verdict !== 'skipped'));
// Few enough tests to say why, or else how many of each file.
const lines = red.length === 1 || positionals.length > 0
  ? results.filter(({ verdict }) => verdict !== 'pass' && verdict !== 'skipped').map(({ file, test, verdict, reason }) => `${verdict} ${file} ${test}: ${reason}`)
  : red.map(({ file, of }) => `${file}: ${count(of)}`);
for (const line of lines.slice(0, LINES)) console.log(line);
if (lines.length > LINES) console.log(`and ${lines.length - LINES} more, in the table (--out)`);
console.log(`${count(results)}, in ${files.length} files and ${Math.round((Date.now() - started) / 1000)} s`);
