/**
 * The nightly's proof that its commit passed CI, instead of running CI again:
 * accepts a successful `ci` run for this exact SHA on main or its merge queue,
 * including manual runs on main. A merge-queue merge's push run can be dropped
 * or fail to start; the queue's own run covers the same commit tree. Any green
 * candidate passes; otherwise unfinished candidates wait, and the newest
 * completed candidate gets its failed jobs rerun once before a failure.
 *
 * A run cancelled on main has no verdict: main runs are only cancelled while
 * pending, when a newer push replaces them. With COMMIT_CI_FOLLOW=1 (the
 * nightly) the gate then moves to the newest main run that was not cancelled,
 * normally the push that replaced it, or with none newer to the newest older
 * main commit whose run passed, and writes the commit it passed as `sha` to
 * GITHUB_OUTPUT: the caller builds that commit, not GITHUB_SHA.
 *
 * Env: GITHUB_REPOSITORY, GITHUB_SHA, GH_TOKEN. COMMIT_CI_DRY_RUN=1 accepts the
 * pull request run of a branch commit and never reruns: the nightly's dry run.
 *
 * COMMIT_CI_SCOPE=release is release.yml's gate instead: it accepts a
 * `release-candidate.yml` run of this exact SHA that is not a dry run, on a
 * release branch push or a dispatch, and also writes that run's id, attempt,
 * event and branch, whose files the draft takes. Its dry run accepts any.
 */
import { appendFileSync } from 'node:fs';

export type CiRun = {
  id: number; head_sha: string; head_branch: string | null; event: string;
  status: string; conclusion: string | null; run_attempt: number; html_url: string;
  display_title?: string; created_at?: string;
};
export type Scope = 'main' | 'release';
export type Options = { sha: string; dryRun: boolean; follow?: boolean; scope?: Scope; now?: number };
/**
 * `sha` is the commit followed after a cancelled run, `retriedRunId` and
 * `retriedAttempt` identify the run and attempt the gate reran; `elapsedMs`
 * counts from the gate's start.
 */
export type State = { sha?: string; retriedRunId?: number; retriedAttempt?: number; elapsedMs: number };
export type Decision = { action: 'wait' | 'pass' | 'rerun' | 'follow' | 'fail'; run?: CiRun; message: string };

/** A dispatch right after a merge can start before GitHub creates the push's run. */
export const NO_RUN_GRACE_MS = 10 * 60_000;
/**
 * The longest CI job may take 35 minutes. A followed run may first wait that
 * long behind the main run ahead of it, then take as long, and a rerun again.
 */
export const DEADLINE_MS = 120 * 60_000;
const POLL_MS = 30_000;

const onMain = (run: CiRun) => run.event === 'push' && run.head_branch === 'main';
const onMainOrQueue = (run: CiRun) => run.head_branch === 'main' || run.head_branch?.startsWith('gh-readonly-queue/main/');
/** release-candidate.yml's run-name for a dry run, built with throwaway keys and no image. */
export const DRY_RUN_TITLE = /\bdry run\b/i;
/** A candidate keeps its files 30 days from its uploads, all after the run was created; past 29 the draft could find them gone. */
export const CANDIDATE_FILES_MS = 29 * 24 * 60 * 60_000;
const releaseCandidate = (run: CiRun) => !DRY_RUN_TITLE.test(run.display_title ?? '')
  && ((run.event === 'push' && !!run.head_branch?.startsWith('release/')) || run.event === 'workflow_dispatch');
const filesKept = (run: CiRun, now: number) => !run.created_at || now - Date.parse(run.created_at) < CANDIDATE_FILES_MS;
/** The workflow whose runs each scope accepts. */
export const WORKFLOW: Record<Scope, string> = { main: 'ci.yml', release: 'release-candidate.yml' };
const cancelled = (run: CiRun) => run.status === 'completed' && run.conclusion === 'cancelled';

/** The main run that answers for a cancelled one: the newest newer run not cancelled, else the newest older green one. */
export function successor(runs: CiRun[], gone: CiRun): CiRun | undefined {
  const live = runs.filter((run) => onMain(run) && run.head_sha !== gone.head_sha && !cancelled(run)).sort((a, b) => b.id - a.id);
  return live.find((run) => run.id > gone.id)
    ?? live.find((run) => run.id < gone.id && run.status === 'completed' && run.conclusion === 'success');
}

export function decide(runs: CiRun[], { sha: started, dryRun, follow = false, scope = 'main', now = Date.now() }: Options, state: State): Decision {
  const sha = state.sha ?? started;
  // A release takes the candidate's files, so a candidate whose files expired does not count.
  const counts = scope === 'release' ? (run: CiRun) => (dryRun || releaseCandidate(run)) && filesKept(run, now) : onMainOrQueue;
  const candidates = runs.filter((run) => run.head_sha === sha && (scope === 'release' ? counts(run) : dryRun || counts(run))).sort((a, b) => b.id - a.id);
  const passed = candidates.find((run) => run.status === 'completed' && run.conclusion === 'success');
  if (passed) return { action: 'pass', run: passed, message: `${passed.html_url} (${passed.event}) passed on ${sha} (attempt ${passed.run_attempt})` };
  const pending = candidates.find((run) => run.status !== 'completed');
  if (pending) return { action: 'wait', run: pending, message: `${pending.html_url} (${pending.event}) is ${pending.status}` };
  const run = candidates[0];
  const label = scope === 'release' ? 'release candidate' : 'ci';
  const where = dryRun ? '' : scope === 'release' ? ' that is not a dry run' : ' on main or its merge queue';
  const rule = scope === 'release'
    ? `a release drafts only a commit whose release candidate${where} passed within ${CANDIDATE_FILES_MS / 86_400_000} days; push the commit to its release/ branch or dispatch release-candidate.yml on it`
    : `the nightly publishes only a commit whose CI${where} passed`;
  if (!run) {
    return state.elapsedMs < NO_RUN_GRACE_MS
      ? { action: 'wait', message: `${sha} has no ${label} run yet` }
      : { action: 'fail', message: `${sha} has no ${label} run${where} after ${NO_RUN_GRACE_MS / 60_000} minutes: ${rule}` };
  }
  if (state.retriedRunId === run.id && state.retriedAttempt !== undefined && run.run_attempt <= state.retriedAttempt) {
    return { action: 'wait', run, message: `${run.html_url}: waiting for the rerun of attempt ${state.retriedAttempt} to start` };
  }
  if (run.conclusion === 'failure' && !dryRun && state.retriedAttempt === undefined) {
    return { action: 'rerun', run, message: `${run.html_url} (${run.event}) failed (attempt ${run.run_attempt}); rerunning its failed jobs once` };
  }
  const next = follow && !dryRun && cancelled(run) ? successor(runs, run) : undefined;
  if (next) return { action: 'follow', run: next, message: `${run.html_url} was cancelled; following ${next.html_url} on ${next.head_sha}` };
  return { action: 'fail', run, message: `${run.html_url} (${run.event}) ended ${run.conclusion ?? 'without a conclusion'} (attempt ${run.run_attempt}): ${rule}` };
}

async function api(path: string, init: RequestInit = {}): Promise<Response> {
  const { GITHUB_API_URL: base = 'https://api.github.com', GH_TOKEN: token } = process.env;
  const response = await fetch(`${base}${path}`, {
    ...init,
    headers: { authorization: `Bearer ${token}`, accept: 'application/vnd.github+json' },
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`${init.method ?? 'GET'} ${path} answered ${response.status}: ${await response.text()}`);
  return response;
}

if (import.meta.main) {
  const { GITHUB_REPOSITORY: repo, GITHUB_SHA: sha = '', GH_TOKEN: token } = process.env;
  if (!repo || !token || !/^[a-f0-9]{40}$/.test(sha)) throw new Error('expected GITHUB_REPOSITORY, GH_TOKEN and a full GITHUB_SHA');
  const scope: Scope = process.env.COMMIT_CI_SCOPE === 'release' ? 'release' : 'main';
  const options = { sha, dryRun: process.env.COMMIT_CI_DRY_RUN === '1', follow: process.env.COMMIT_CI_FOLLOW === '1', scope };
  const started = Date.now();
  const state: State = { elapsedMs: 0 };
  let last = '';
  for (;;) {
    state.elapsedMs = Date.now() - started;
    let decision: Decision;
    try {
      // Always fetch the exact SHA without event or branch filters. Following
      // also needs other main pushes, without letting their volume hide this SHA.
      const queries = [`head_sha=${state.sha ?? sha}&per_page=50`];
      if (options.follow && !options.dryRun) queries.push('branch=main&event=push&per_page=50');
      const pages = await Promise.all(queries.map(async (query) =>
        await (await api(`/repos/${repo}/actions/workflows/${WORKFLOW[scope]}/runs?${query}`)).json() as { workflow_runs: CiRun[] }));
      const runs = pages.flatMap((page) => page.workflow_runs);
      decision = decide(runs, options, state);
    } catch (error) {
      // One unanswered poll is not a verdict on the commit.
      decision = { action: 'wait', message: `GitHub did not answer: ${error instanceof Error ? error.message : String(error)}` };
    }
    if (decision.action === 'pass' || decision.action === 'fail') {
      if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${decision.message}\n`);
      if (decision.action === 'pass') {
        // The run that passed names the commit: the started one or the one followed.
        const { head_sha: passed, id, run_attempt: attempt, event, head_branch: branch } = decision.run!;
        if (!/^[a-f0-9]{40}$/.test(passed)) throw new Error(`${decision.run!.html_url} names no full commit SHA`);
        // The run and attempt that passed, for a caller that takes its files.
        if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `sha=${passed}\nrun-id=${id}\nrun-attempt=${attempt}\nrun-event=${event}\nrun-branch=${branch ?? ''}\n`);
      }
      console.log(decision.action === 'fail' ? `::error::${decision.message}` : decision.message);
      process.exit(decision.action === 'pass' ? 0 : 1);
    }
    if (decision.message !== last) console.log(decision.message);
    last = decision.message;
    if (decision.action === 'rerun') {
      await api(`/repos/${repo}/actions/runs/${decision.run!.id}/rerun-failed-jobs`, { method: 'POST' });
      state.retriedRunId = decision.run!.id;
      state.retriedAttempt = decision.run!.run_attempt;
    }
    if (decision.action === 'follow') {
      state.sha = decision.run!.head_sha;
      state.retriedRunId = undefined;
      state.retriedAttempt = undefined;
      continue;
    }
    if (Date.now() - started > DEADLINE_MS) {
      console.log(`::error::${state.sha ?? sha}: CI did not finish within ${DEADLINE_MS / 60_000} minutes (${decision.message})`);
      process.exit(1);
    }
    await Bun.sleep(POLL_MS);
  }
}
