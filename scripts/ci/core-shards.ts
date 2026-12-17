/**
 * Splits the core test files into CI shards of about equal length, the way
 * e2e-shards.ts splits the E2E files: each file gets its recorded seconds on
 * the runner's platform and architecture (`core-durations.json`; a file with no
 * record gets the median) and files go longest first to the lightest shard.
 * `packages/core/bin/test.ts --shard <i>/<n>` runs one shard.
 *
 * Run: bun scripts/ci/core-shards.ts <shard> <count> [<runner key>]   prints that shard's files
 *      bun scripts/ci/core-shards.ts refresh <run id|log>...       records a green run's times
 */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { CORE_ALL } from './changes.ts';
import { assignShards, type Shard } from './shards.mts';
import { readShardJobLogs } from './shard-logs.ts';

const ROOT = join(import.meta.dir, '..', '..');
const TESTS = join(ROOT, 'packages', 'core', 'test');
const DURATIONS = join(import.meta.dir, 'core-durations.json');

/** Seconds per file, by runner key: `linux-x64`, `win32-x64`, `darwin-arm64`. */
export type CoreDurations = { refreshed: string; runs: string[]; seconds: Record<string, Record<string, number>> };

/** The runner key of this process: Node's platform and architecture. */
export const runnerKey = (platform: string = process.platform, arch: string = process.arch) => `${platform}-${arch}`;

/** The key of a core job by its check name, `Core tests (Windows x64) 1/2` -> `win32-x64`. */
export function jobKey(name: string): string | undefined {
  const match = /^Core tests \((Linux|Windows|macOS) (x64|arm64)\)/.exec(name);
  if (!match) return undefined;
  return runnerKey({ Linux: 'linux', Windows: 'win32', macOS: 'darwin' }[match[1]!]!, match[2]!);
}

/** Every core test file, relative to packages/core/test with forward slashes, sorted as the runner sorts them. */
export function coreFiles(root = TESTS): string[] {
  return [...new Bun.Glob('**/*.test.ts').scanSync({ cwd: root })].map((file) => file.replaceAll('\\', '/')).sort();
}

export function readCoreDurations(path = DURATIONS): CoreDurations {
  return JSON.parse(readFileSync(path, 'utf8')) as CoreDurations;
}

/**
 * The shards of these files for a runner, each listed longest first: a slow
 * file that started last would hold the shard alone while the other workers
 * idle. A runner with no record of its own borrows the first one recorded.
 */
export function coreShards(
  files: string[], count: number, key: string, durations = readCoreDurations(),
  queueTests = process.env.GITHUB_EVENT_NAME === 'merge_group' ? process.env.BOITE_QUEUE_CORE_TESTS : undefined,
): Shard[] {
  const seconds = durations.seconds[key] ?? Object.values(durations.seconds)[0] ?? {};
  const shards = assignShards(files, seconds, count);
  // An unrecorded file, new since the last refresh, runs after the recorded ones.
  const known = (file: string) => seconds[file] ?? -1;
  for (const shard of shards) shard.files.sort((a, b) => known(b) - known(a) || (a < b ? -1 : a > b ? 1 : 0));
  // Keep the normal order and shard ownership, including every explicit platform
  // regression. The runner starts each file in its own process.
  if (queueTests && ['darwin-arm64', 'win32-x64', 'linux-arm64'].includes(key)) {
    let changed: unknown;
    try {
      changed = JSON.parse(queueTests);
    } catch {
      return shards;
    }
    if (!Array.isArray(changed) || !changed.length || changed.some(file => !files.includes(file))) return shards;
    // Also keep platform branches (including Windows skips), POSIX tests
    // and consumers of the Mac profile and native audio fixtures.
    const platform = key === 'darwin-arm64'
      ? /darwin|macos|posix|unix|process\.platform|os\.platform|scripted-provider|acp-fixture|silent-tone/i
      : /win32|windows|linux|arm64|x64|x11|platform|process\.arch|posix|unix|native|protected|scripted-provider|acp-fixture|silent-tone/i;
    for (const shard of shards) {
      const selected = shard.files.filter(file => changed.includes(file) ||
        (key !== 'darwin-arm64' && platform.test(file)) || platform.test(readFileSync(join(TESTS, file), 'utf8')));
      if (selected.length) {
        shard.files = selected;
        shard.seconds = assignShards(selected, seconds, 1)[0]!.seconds;
      }
    }
  }
  return shards;
}

/** Parses `<index>/<count>`, refusing anything else. */
export function parseShard(value: string | undefined): { index: number; count: number } {
  const match = /^(\d+)\/(\d+)$/.exec(value ?? '');
  const index = Number(match?.[1]);
  const count = Number(match?.[2]);
  if (!match || index < 1 || count < 1 || index > count) throw new Error(`--shard: expected <index>/<count> with 1 <= index <= count, received ${value}`);
  return { index, count };
}

/** Seconds per file from a core job log: the runner ends each file with `=== <file> (exit <code>, <seconds> s) ===`. */
export function fileDurations(log: string): Record<string, number> {
  const seconds: Record<string, number> = {};
  for (const match of log.matchAll(/=== (\S+\.test\.ts)(, retry)? \(exit -?\d+, ([\d.]+) s(?:,[^)]*)?\) ===/g)) {
    // A retry runs a few tests again; the first attempt is the file's time.
    if (match[2]) continue;
    seconds[match[1]!.replaceAll('\\', '/')] = Math.round(Number(match[3]) * 10) / 10;
  }
  return seconds;
}

/** The mean of each file over the logs it appears in, per runner key. */
export function mergeDurations(
  logs: { key: string; seconds: Record<string, number> }[],
  previous: CoreDurations['seconds'] = {}, current?: ReadonlySet<string>,
): CoreDurations['seconds'] {
  const all: Record<string, Record<string, number[]>> = {};
  for (const { key, seconds } of logs) {
    for (const [file, value] of Object.entries(seconds)) ((all[key] ??= {})[file] ??= []).push(value);
  }
  // A queue log may cover only part of a runner. Old samples fill gaps
  // without contributing to the new mean. Ignore deleted tests in either source.
  for (const [key, seconds] of Object.entries(previous)) {
    for (const [file, value] of Object.entries(seconds)) ((all[key] ??= {})[file] ??= [value]);
  }
  const merged: CoreDurations['seconds'] = {};
  for (const key of Object.keys(all).sort()) {
    const times = all[key]!;
    const record: Record<string, number> = {};
    for (const file of Object.keys(times).sort()) {
      if (current && !current.has(file)) continue;
      const values = times[file]!;
      record[file] = Math.round(values.reduce((sum, value) => sum + value, 0) / values.length * 10) / 10;
    }
    merged[key] = record;
  }
  return merged;
}

function runLogs(run: string): { key: string; log: string }[] {
  return readShardJobLogs(run, 'core', job => Boolean(jobKey(job.name)) && job.conclusion !== 'skipped', true)
    .map(({ name, log }) => ({ key: jobKey(name)!, log }));
}

if (import.meta.main) {
  const [command, ...rest] = process.argv.slice(2);
  if (command === 'refresh') {
    // A saved log is named after its runner key: linux-x64.log, win32-x64-2.log.
    if (rest.length === 0) throw new Error('refresh: name at least one green ci.yml run id or saved core job log named <runner key>[-n].log');
    const logs = rest.flatMap((source) => existsSync(source)
      ? [{ key: /([a-z0-9]+-(?:x64|arm64))[^/\\]*\.log$/.exec(source)?.[1] ?? runnerKey(), log: readFileSync(source, 'utf8') }]
      : runLogs(source));
    const samples = logs.map(({ key, log }) => ({ key, seconds: fileDurations(log) }));
    const files = coreFiles();
    const current = new Set(files);
    if (!samples.some(sample => Object.keys(sample.seconds).some(file => current.has(file)))) {
      throw new Error('refresh: no timings for current core files in those logs');
    }
    const previous = existsSync(DURATIONS) ? readCoreDurations().seconds : {};
    const durations: CoreDurations = {
      refreshed: new Date().toISOString().slice(0, 10),
      runs: rest.map((source) => existsSync(source) ? 'log' : source),
      seconds: mergeDurations(samples, previous, current),
    };
    writeFileSync(DURATIONS, `${JSON.stringify(durations, null, 2)}\n`);
    for (const key of [...new Set(samples.map(sample => sample.key))].sort()) {
      const missing = files.filter((file) => durations.seconds[key]![file] === undefined);
      const count = CORE_ALL.find(runner => jobKey(`Core tests (${runner.name})`) === key)?.shards ?? 2;
      const split = coreShards(files, count, key, durations).map((shard) => `${shard.files.length} files, ${Math.round(shard.seconds)} s`).join(' | ');
      console.log(`${key}: ${Object.keys(durations.seconds[key]!).length} files recorded${missing.length ? `, ${missing.length} without a time` : ''}; ${count} shards: ${split}`);
    }
  } else {
    const { index, count } = parseShard(`${command}/${rest[0]}`);
    const shards = coreShards(coreFiles(), count, rest[1] ?? runnerKey());
    console.error(`Core shard ${index}/${count}: ${shards[index - 1]!.files.length} files, ${Math.round(shards[index - 1]!.seconds)} s recorded (shards: ${shards.map((shard) => Math.round(shard.seconds)).join(', ')} s)`);
    for (const file of shards[index - 1]!.files) console.log(file);
  }
}
