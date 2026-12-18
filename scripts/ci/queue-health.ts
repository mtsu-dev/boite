import { FLAKY_TITLE } from './flaky.ts';

// The merge queue's pass rate over its last validations, and whether that
// freezes it (docs/internals/ci.md#merge-queue): under THRESHOLD, only test and
// CI fixes enter until it recovers. With --flaky, also the tests that passed on
// their merge queue retry, most frequent first. Reads GitHub through `gh api`.
const USAGE = 'usage: bun scripts/ci/queue-health.ts [--flaky]';

/** The validations counted: the newest ones that reached a verdict. */
export const WINDOW = 10;
/** Older validations say nothing about the tests on main now. */
export const HOURS = 12;
/** Fewer verdicts than this in HOURS are no rate: a quiet queue is open. */
export const MINIMUM = 5;
export const THRESHOLD = 0.7;

/** GitHub's annotation on a job stopped at its `timeout-minutes`. */
const TIMED_OUT = 'exceeded the maximum execution time';

type Run = { id: number; head_sha: string; head_branch: string; conclusion: string | null; created_at: string };
type Check = { id: number; name: string; conclusion: string | null; completed_at: string | null; details_url: string | null; output: { annotations_count: number } };
type Annotation = { path: string; title: string | null; message: string | null };
export type Verdict = 'passed' | 'failed';

/**
 * A group passed when its run did, and failed when a job of it did. GitHub
 * cancels the run of a group it drops, so a cancelled run failed only if one
 * of its jobs had; rebuilt behind another group's failure, it has no verdict.
 */
export function verdict(conclusion: string | null, jobs: (string | null)[]): Verdict | undefined {
  if (conclusion === 'success') return 'passed';
  if (conclusion === 'failure' || conclusion === 'timed_out') return 'failed';
  return jobs.some(job => job === 'failure' || job === 'timed_out') ? 'failed' : undefined;
}

/**
 * The cancelled job that stopped first, the only one that can have stopped by
 * itself: a job over its time limit reports `cancelled`, the queue then drops
 * the group and GitHub cancels the rest of its run.
 */
export function stoppedFirst<T extends { conclusion: string | null; completed_at: string | null }>(checks: T[]): T | undefined {
  return checks.filter(check => check.conclusion === 'cancelled' && check.completed_at !== null).sort((a, b) => Date.parse(a.completed_at!) - Date.parse(b.completed_at!))[0];
}

export function health(verdicts: Verdict[]): { passed: number; failed: number; rate: number | undefined; frozen: boolean } {
  const passed = verdicts.filter(result => result === 'passed').length;
  const rate = verdicts.length < MINIMUM ? undefined : passed / verdicts.length;
  return { passed, failed: verdicts.length - passed, rate, frozen: rate !== undefined && rate < THRESHOLD };
}

/** `<count> <file> > <test>` for each flaky warning, most frequent first. */
export function flakyTests(annotations: Annotation[]): string[] {
  const counts = new Map<string, number>();
  for (const { path, title, message } of annotations) {
    if (title !== FLAKY_TITLE || !message) continue;
    const test = `${path} > ${message.replace(/ failed, then passed (?:alone|on retry):.*$/s, '')}`;
    counts.set(test, (counts.get(test) ?? 0) + 1);
  }
  return [...counts].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).map(([test, count]) => `${count} ${test}`);
}

async function api<T>(path: string): Promise<T> {
  const child = Bun.spawn(['gh', 'api', path], { stdin: 'ignore', stdout: 'pipe', stderr: 'pipe' });
  const [stdout, stderr, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  if (code !== 0) throw new Error(`gh api ${path}: ${stderr.trim() || `exit ${code}`}`);
  return JSON.parse(stdout) as T;
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  if (args.some(arg => arg !== '--flaky')) throw new Error(USAGE);
  const since = Date.now() - HOURS * 3_600_000;
  const { workflow_runs: runs } = await api<{ workflow_runs: Run[] }>('repos/{owner}/{repo}/actions/workflows/ci.yml/runs?event=merge_group&status=completed&per_page=100');
  const counted: { run: Run; result: Verdict; checks?: Check[] }[] = [];
  for (const run of runs) {
    if (counted.length === WINDOW || Date.parse(run.created_at) < since) break;
    // One group's commit carries one `ci` run: its checks are that run's jobs.
    const needsJobs = args.includes('--flaky') || verdict(run.conclusion, []) === undefined;
    const checks = needsJobs
      ? (await api<{ check_runs: Check[] }>(`repos/{owner}/{repo}/commits/${run.head_sha}/check-runs?per_page=100`)).check_runs.filter(check => check.details_url?.includes(`/runs/${run.id}/`))
      : undefined;
    let result = verdict(run.conclusion, checks?.map(check => check.conclusion) ?? []);
    const first = result === undefined && checks ? stoppedFirst(checks) : undefined;
    if (first && (await api<Annotation[]>(`repos/{owner}/{repo}/check-runs/${first.id}/annotations`)).some(({ message }) => message?.includes(TIMED_OUT))) result = 'failed';
    if (result) counted.push({ run, result, ...(checks ? { checks } : {}) });
  }
  const { passed, failed, rate, frozen } = health(counted.map(({ result }) => result));
  const oldest = counted.at(-1)?.run.created_at;
  console.log(`Merge queue: ${passed} passed, ${failed} failed of its last ${counted.length} validations with a verdict${oldest ? ` (since ${oldest})` : ''}`);
  if (rate === undefined) console.log(`Open: fewer than ${MINIMUM} verdicts in ${HOURS} h`);
  else console.log(`${frozen ? 'Frozen' : 'Open'}: ${Math.round(rate * 100)} % passed, ${frozen ? `under ${THRESHOLD * 100} %: only test and CI fixes enter` : `${THRESHOLD * 100} % keeps it open`}`);
  for (const { run, result } of counted.filter(({ result }) => result === 'failed')) console.log(`  ${result} ${run.created_at} ${run.head_branch.replace('gh-readonly-queue/main/', '')} run ${run.id}`);
  if (args.includes('--flaky')) {
    const annotated = counted.flatMap(({ checks }) => checks ?? []).filter(check => check.output.annotations_count > 0 && /^(Core tests|E2E|UI tests|Type checks and UI tests)/.test(check.name));
    const annotations = (await Promise.all(annotated.map(check => api<Annotation[]>(`repos/{owner}/{repo}/check-runs/${check.id}/annotations?per_page=100`)))).flat();
    const flaky = flakyTests(annotations);
    console.log(flaky.length ? `Passed on retry in those validations:\n${flaky.map(line => `  ${line}`).join('\n')}` : 'No test passed on retry in those validations');
  }
}
