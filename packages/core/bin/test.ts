import { resolve } from 'node:path';
import { coreFiles, coreShards, parseShard, runnerKey } from '../../../scripts/ci/core-shards.ts';
import { announce, announceFlaky, ranAgain, retries, selection } from '../../../scripts/ci/flaky.ts';
import { buildLauncher } from './build-launcher.ts';

// Fresh processes avoid reusing native runtime state between test files.
const core = resolve(import.meta.dir, '..');
const args = process.argv.slice(2);
const workerOption = args.indexOf('--workers');
const workerValue = workerOption < 0
  ? process.env.BOITE_TEST_WORKERS ?? '4'
  : args.splice(workerOption, 2)[1];
const workers = Number(workerValue);
if (!Number.isInteger(workers) || workers < 1 || workers > 8) {
  throw new Error(`BOITE_TEST_WORKERS/--workers: expected an integer from 1 to 8, received ${workerValue}`);
}
// One CI shard of the files, cut on their recorded seconds on this platform (scripts/ci/core-shards.ts).
const shardOption = args.indexOf('--shard');
const shardValue = shardOption < 0 ? process.env.BOITE_TEST_SHARD || undefined : args.splice(shardOption, 2)[1] ?? '';
const shard = shardValue === undefined ? undefined : parseShard(shardValue);
if (!args.some(arg => arg === '--timeout' || arg.startsWith('--timeout='))) {
  args.push('--timeout', '60000');
}

// A file whose process stops answering, its event loop blocked where no test timeout can fire, is
// ended here with what it printed, rather than holding the whole run until the job is cancelled.
const fileDeadlineMs = Number(process.env.BOITE_TEST_FILE_DEADLINE_MS ?? 300_000);
if (!Number.isInteger(fileDeadlineMs) || fileDeadlineMs < 1000) {
  throw new Error(`BOITE_TEST_FILE_DEADLINE_MS: expected at least 1000, received ${process.env.BOITE_TEST_FILE_DEADLINE_MS}`);
}

// The Linux launcher the registry spawns agents through (src/platform/linux-launcher.ts), built from source first.
if (process.platform === 'linux') buildLauncher();

const all = coreFiles(resolve(core, 'test'));
if (!all.length) throw new Error(`${resolve(core, 'test')}: expected at least one .test.ts file`);
// Longest recorded first, so a slow file does not start last and hold the run alone.
const files = coreShards(all, shard?.count ?? 1, runnerKey())[(shard?.index ?? 1) - 1]!.files;
if (shard) console.log(`Core shard ${shard.index}/${shard.count}: ${files.length} of ${all.length} files`);
const running = new Map<Bun.Subprocess, () => Promise<void>>();
const failures: string[] = [];
const retried: string[] = [];
const totals = { pass: 0, skip: 0, fail: 0 };
const started = performance.now();
let next = 0;
let completed = 0;
let halted = false;
let interrupted = false;

function stop() {
  interrupted = true;
  halted = true;
  for (const terminate of running.values()) void terminate();
}
process.once('SIGINT', stop);
process.once('SIGTERM', stop);

async function attempt(file: string, retry?: string[]) {
  // The capture process and its fixtures need a private WinSta0 desktop.
  const desktop = process.platform === 'win32' && file === 'window-capture-windows.test.ts';
  const entry = desktop ? resolve(core, 'test/fixtures/window-capture-desktop.ts') : 'test';
  const child = Bun.spawn([process.execPath, entry, resolve(core, 'test', file), ...args, ...retry ?? []], {
    cwd: core, stdin: 'ignore', stdout: 'pipe', stderr: 'pipe', windowsHide: true,
    // These files prove the core of this package, whichever one builds pack.
    env: { BOITE_E2E_CORE: 'ts', ...process.env, NO_COLOR: '1', FORCE_COLOR: '0' },
  });
  let stopping: Promise<void> | undefined;
  const terminate = () => stopping ??= (async () => {
    if (child.exitCode !== null) return;
    if (desktop) {
      // The launcher starts Bun and its PowerShell fixtures on the private desktop.
      const { treeKill } = await import('../src/platform/windows/tree-kill.ts');
      if (child.exitCode !== null) return;
      await treeKill(child.pid);
    }
    if (child.exitCode === null) child.kill();
  })();
  running.set(child, terminate);
  let overdue = false;
  const begun = performance.now();
  const deadline = setTimeout(() => {
    overdue = true;
    void terminate();
  }, fileDeadlineMs);
  try {
    const [stdout, stderr, code] = await Promise.all([
      new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited,
    ]);
    const label = retry ? `${file}, retry` : file;
    // The seconds feed core-durations.json (bun scripts/ci/core-shards.ts refresh <run id>).
    const seconds = ((performance.now() - begun) / 1000).toFixed(2);
    console.log(`\n=== ${label} (exit ${code}, ${seconds} s${overdue ? `, ended after ${fileDeadlineMs} ms without finishing` : ''}) ===`);
    if (stdout) process.stdout.write(stdout);
    if (stderr) process.stderr.write(stderr);
    return { code, overdue, output: (stdout + '\n' + stderr).replace(/\x1b\[[0-9;]*m/g, '') };
  } finally {
    clearTimeout(deadline);
    // Also reap a captured process if reading its output failed.
    await terminate();
    await child.exited;
    running.delete(child);
  }
}

function count(output: string, sign = 1) {
  for (const field of ['pass', 'skip', 'fail'] as const) {
    totals[field] += sign * Number(output.match(new RegExp(`(?:^|\\n)\\s*(\\d+) ${field}\\s*(?:\\n|$)`))?.[1] ?? 0);
  }
}

async function runFile(file: string) {
  const first = await attempt(file);
  count(first.output);
  // A known flaky test gets one more run on its own (scripts/ci/quarantine.json);
  // in the merge queue, so does any failed test bun named (scripts/ci/flaky.ts).
  const retry = first.code !== 0 && !first.overdue && !halted
    ? retries(first.output, [resolve(core, 'test', file)])
    : undefined;
  if (retry) {
    announce(retry);
    const select = selection(retry);
    const second = await attempt(file, select);
    // bun exits 0 when the pattern selects only some of them: each must have run again.
    if (second.code === 0 && ranAgain(second.output, retry, [resolve(core, 'test', file)])) {
      announceFlaky(retry);
      if (select.length) {
        totals.fail -= retry.length;
        totals.pass += retry.length;
      } else {
        // The whole file ran again, with the tests its failed hook had kept from running.
        count(first.output, -1);
        count(second.output);
      }
      retried.push(...retry.map(entry => `${file} > ${entry.test}`));
    } else failures.push(file);
  } else if (first.code !== 0) failures.push(file);
  completed++;
}

try {
  const results = await Promise.allSettled(Array.from({ length: Math.min(workers, files.length) }, async () => {
    while (!halted) {
      const file = files[next++];
      if (!file) return;
      await runFile(file);
    }
  }));
  const errors = results.filter(result => result.status === 'rejected');
  if (errors.length) throw new AggregateError(errors.map(result => result.reason), 'Core test runner failed');
} finally {
  halted = true;
  await Promise.all([...running.values()].map(terminate => terminate()));
  await Promise.all([...running.keys()].map(child => child.exited));
  process.removeListener('SIGINT', stop);
  process.removeListener('SIGTERM', stop);
}

console.log(`\nCore: ${totals.pass} pass, ${totals.skip} skip, ${totals.fail} fail; ${completed}/${files.length} files; ${((performance.now() - started) / 1000).toFixed(2)} s`);
if (retried.length) console.log(`Passed on retry:\n${retried.join('\n')}`);
if (failures.length) console.error(`Failed files:\n${failures.join('\n')}`);
process.exitCode = interrupted ? 130 : failures.length ? 1 : 0;
