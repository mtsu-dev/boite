/**
 * Runs the end-to-end files that start a core on the Rust one, and says what
 * it still cannot do: which tests fail, and the methods they asked in vain.
 *
 *     bun scripts/port/suite.ts [--jobs 3] [--core target/debug/boite] [--keep folder] [file name]...
 *
 * `--core ts` runs them on today's core instead, to tell what fails here with
 * both. `--keep` leaves in that folder all that each file and its cores said.
 */
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const ROOT = join(import.meta.dir, '..', '..');
const SUITE = join(ROOT, 'tests/e2e');
const DURATIONS = (JSON.parse(readFileSync(join(ROOT, 'scripts/ci/e2e-durations.json'), 'utf8')) as { seconds: Record<string, number> }).seconds;
/** A file that hangs on a missing method is a failure like another. */
const patience = (file: string): number => 60_000 + 3000 * usual(file);
/** How many seconds it takes on the TypeScript core. */
const usual = (file: string): number => DURATIONS[`tests/e2e/${file}`] ?? 10;

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { jobs: { type: 'string', default: '3' }, core: { type: 'string', default: 'target/debug/boite' }, keep: { type: 'string' } },
});

/** The files that start the suite's core, the longest first so that none is alone at the end. */
function files(): string[] {
  const starts = (file: string): boolean => /\bstart(Core|Journal|Production|Suite)\w*\(/.test(readFileSync(join(SUITE, file), 'utf8'));
  const named = (file: string): boolean => positionals.length === 0 || positionals.some((name) => file.startsWith(name));
  const chosen = readdirSync(SUITE).filter((file) => file.endsWith('.test.ts') && named(file) && starts(file));
  return chosen.sort((a, b) => usual(b) - usual(a));
}

interface Outcome {
  file: string;
  passed: number;
  /** Each with the first line of its reason. */
  failed: string[];
  missing: string[];
}

const text = (file: string): Promise<string> => Bun.file(file).text().catch(() => '');

/** Asks a core that a stopped test left to end, with its agents. */
function end(core: number): void {
  try {
    process.kill(core, 'SIGTERM');
  } catch {
    /* it already has */
  }
}

/** All that the cores reach of the web: what the tests serve on this machine. */
const web = Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  fetch(request) {
    const { hostname } = new URL(request.url);
    if (hostname !== '127.0.0.1' && hostname !== 'localhost') return new Response(null, { status: 503 });
    return fetch(new Request(request, { redirect: 'manual' })).catch(() => new Response(null, { status: 502 }));
  },
});

/**
 * What a file and its cores run with: a home of their own and no internet, so
 * that no core finds a login of whoever runs this, or asks a provider about it.
 */
function alone(folder: string, file: string): Record<string, string | undefined> {
  const home = join(folder, `${file}.home`);
  mkdirSync(home);
  // Under an agent, bun leaves out the tests that pass.
  const foreign = /^(CLAUDE|ANTHROPIC|OPENAI|CODEX|OPENCODE|GEMINI|GOOGLE|XAI|GH_|GITHUB_|XDG_|AGENT$|BOITE_(?!E2E_))/;
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !foreign.test(name)));
  return { ...env, HOME: home, USERPROFILE: home, BOITE_WEB: `127.0.0.1:${web.port}` };
}

async function run(file: string, folder: string): Promise<Outcome> {
  // The core says on its error output what it was asked and does not have. The tests read there too.
  const [core, log, pids] = ['sh', 'log', 'pids'].map((kind) => join(folder, `${file}.${kind}`)) as [string, string, string];
  const env = alone(folder, file);
  env['BOITE_E2E_CORE'] = values.core === 'ts' ? 'ts' : core;
  if (values.core !== 'ts') {
    writeFileSync(core, `#!/bin/bash\necho $$ >>"${pids}"\nexec "${resolve(ROOT, values.core)}" "$@" 2> >(tee -a "${log}" >&2)\n`, { mode: 0o755 });
  }
  const command = ['bun', 'test', `tests/e2e/${file}`];
  const test = Bun.spawn(command, { cwd: ROOT, env, stdout: 'ignore', stderr: 'pipe', timeout: patience(file) });
  const output = await new Response(test.stderr).text();
  const said = output.split('\n');
  for (const pid of (await text(pids)).split('\n').filter(Boolean)) end(Number(pid));

  const outcome: Outcome = { file, passed: 0, failed: [], missing: [] };
  let reason = '';
  for (const line of said) {
    const [, end, name] = /^\((pass|fail)\) (.*?)( \[[\d.]+m?s\])?$/.exec(line) ?? [];
    if (end === 'pass') outcome.passed += 1;
    if (end === 'fail') outcome.failed.push(`${name}: ${reason}`);
    if (end !== undefined) reason = '';
    else if (reason === '' && /^\w*[eE]rror: /.test(line)) reason = line.slice(0, 160);
  }
  if (test.signalCode !== null) outcome.failed.push(`(stopped after ${patience(file) / 1000} s) ${reason}`);
  const missing = (await text(log)).matchAll(/: missing: (\S+)$/gm);
  outcome.missing = [...new Set([...missing].map(([, name]) => name ?? ''))];
  if (values.keep !== undefined) writeFileSync(join(values.keep, `${file}.txt`), `${output}\n--- the cores\n${await text(log)}`);
  return outcome;
}

// Once for all the files, where each that needs it would make it again beside another.
if (!Bun.spawnSync(['bun', 'tests/e2e/lib/prod-ui.ts'], { cwd: ROOT, stdout: 'ignore', stderr: 'inherit' }).success) process.exit(1);
if (values.keep !== undefined) mkdirSync(values.keep, { recursive: true });
const folder = mkdtempSync(join(tmpdir(), 'boite-suite-'));
const waiting = files();
const outcomes: Outcome[] = [];
await Promise.all(Array.from({ length: Number(values.jobs) }, async () => {
  for (let file = waiting.shift(); file !== undefined; file = waiting.shift()) {
    const outcome = await run(file, folder);
    outcomes.push(outcome);
    console.log(`${outcome.failed.length === 0 ? 'ok   ' : 'FAILS'} ${file} ${outcome.passed}/${outcome.passed + outcome.failed.length}`);
    for (const name of outcome.failed) console.log(`        ${name}`);
    if (outcome.missing.length > 0) console.log(`        missing: ${outcome.missing.join(', ')}`);
  }
}));
rmSync(folder, { recursive: true, force: true });
void web.stop(true);

const asked = new Map<string, number>();
for (const name of outcomes.flatMap(({ missing }) => missing)) asked.set(name, (asked.get(name) ?? 0) + 1);
for (const [name, times] of [...asked].sort(([, a], [, b]) => b - a)) console.log(`missing in ${times} files: ${name}`);
const count = (of: (outcome: Outcome) => number): number => outcomes.reduce((sum, outcome) => sum + of(outcome), 0);
console.log(`${count(({ passed }) => passed)} pass, ${count(({ failed }) => failed.length)} fail, in ${outcomes.length} files`);
