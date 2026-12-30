/**
 * Reruns the failed jobs of a failed `boite (de nuit)` run when GitHub, not the
 * code, failed them: no hosted runner was acquired for the job, or a registry
 * was down or rate limited. The nightly has no other retry, so each of
 * 2026-11-08, 11-10 and 11-12 lost its build to macOS x64 never getting a
 * runner, and 2026-11-16's dispatch needed three attempts.
 *
 * Every job of the attempt that did not succeed or skip is judged. A job no
 * runner picked up ends `cancelled`, with GitHub's annotation among its
 * annotations and no log: that annotation makes it infrastructure, nothing else does for a
 * cancelled job. A failed job is infrastructure when that annotation is there
 * or when its failed step's log holds a registry's 429, server error or lost
 * connection (INFRA_PATTERNS), or artifacts Gradle could not find that their
 * registry serves now (missingArtifacts, nowServed). A refused request (REFUSED)
 * or an artifact still missing beside an outage makes the failure real. One job
 * judged otherwise keeps the whole run failed: rerun-failed-jobs would run it
 * again too. A job of SPARE is not judged at all. A dry run is never rerun, nor
 * an event older than the run's current attempt, nor attempt MAX_ATTEMPTS, and
 * the run is read once more just before the rerun call (confirmRerun).
 *
 * Env: GITHUB_REPOSITORY, GH_TOKEN, GITHUB_EVENT_PATH (a workflow_run event).
 */
import { appendFileSync, readFileSync } from 'node:fs';

/**
 * A job of the attempt; `log` is its failed step's log (failedStepLog), and
 * `nowServed` says every artifact it could not find is served since.
 */
export type Job = { name: string; conclusion: string | null; annotations: string[]; log?: string; nowServed?: boolean };
/** A step as the jobs API lists it. */
export type Step = { name: string; conclusion: string | null; started_at: string | null; completed_at: string | null };
/** `runAttempt` is the event's attempt, `currentAttempt` the run's when the retry reads it. */
export type RetryInput = { runAttempt: number; currentAttempt: number; dryRun: boolean; jobs: Job[] };
export type RetryDecision = { rerun: boolean; reason: string };

/** The only cause a cancelled job may have: GitHub never placed it. */
export const NOT_ACQUIRED = /The job was not acquired by Runner of type hosted/i;

/**
 * Each message that means a job never got to fail on its own. `annotation` is
 * read in the job's annotations; every other entry is a registry refusing or
 * dropping a transfer, read in the failed step's log only, so a test that names
 * a 429 or a request retried earlier in the job is not mistaken for one. A 401,
 * 403 or 404 is an answer about the request, never listed here.
 */
export const INFRA_PATTERNS: { tool: string; cause: string; pattern: RegExp }[] = [
  { tool: 'annotation', cause: 'no hosted runner was acquired', pattern: NOT_ACQUIRED },
  // Could not GET 'https://repo.maven.apache.org/...pom'. Received status code 429 from server: Too Many Requests
  // Gradle 9 ends the first sentence's line and puts the status on the next.
  { tool: 'gradle', cause: 'a Maven registry answered 429 or a server error', pattern: /\bReceived status code (?:429|5\d\d) from server\b/ },
  // Could not GET 'https://repo.maven.apache.org/...pom'.
  //    > Connect to repo.maven.apache.org:443 [...] failed: Connection timed out
  // Gradle may put one line of its own, a guess at the reason, before the cause.
  { tool: 'gradle connection', cause: 'the connection to a Maven registry failed', pattern: /Could not (?:GET|HEAD|get resource) 'https?:\/\/[^']+'\.\s*\n(?:\s*> .*\n)?\s*> (?:Connect to \S+ .*failed\b|\S+ failed to respond\b|Premature end of Content-Length|Read timed out|Connection (?:reset|timed out)|Remote host terminated the handshake|\S+: (?:Temporary failure in name resolution|Name or service not known))/i },
  // Exception in thread "main" java.io.IOException: Downloading from https://services.gradle.org/distributions/gradle-8.14.3-bin.zip failed: timeout (10000ms)
  // Without the exception, the wrapper only logged an attempt and went on.
  // services.gradle.org redirects to a GitHub release, which a server error then names.
  { tool: 'gradle wrapper', cause: 'the Gradle distribution could not be downloaded', pattern: /Exception in thread "main" java\.io\.IOException: (?:Downloading from https:\/\/services\.gradle\.org\/\S+ failed: timeout|Server returned HTTP response code: (?:429|5\d\d) for URL: https:\/\/(?:services\.gradle\.org|github\.com\/gradle|[\w-]+\.githubusercontent\.com)\/)|Downloading https:\/\/services\.gradle\.org\/\S+[\s.\d%]*(?:Attempt \d+\/\d+ failed\. Reason: .*\s*)?Exception in thread "main" java\.net\.(?:UnknownHost|Connect|Socket|NoRouteToHost)Exception\b/ },
  // npm error 429 Too Many Requests - GET https://registry.npmjs.org/...
  { tool: 'npm', cause: 'the npm registry answered 429 or a server error', pattern: /\bnpm (?:ERR!|error) (?:code E(?:429|5\d\d)\b|(?:429|5\d\d) [A-Z][^\n]* - (?:GET|HEAD) https?:\/\/)/i },
  // error: GET https://registry.npmjs.org/... - 429
  { tool: 'bun', cause: 'a registry answered 429 or a server error to bun install', pattern: /\berror: (?:GET|HEAD) https?:\/\/\S+ - (?:429|5\d\d)\b/ },
  // failed to get successful HTTP response from `https://index.crates.io/...` (...), got 429
  // The same text after "spurious network error" is a warning: cargo tried again.
  { tool: 'cargo', cause: 'a crates registry answered 429 or a server error', pattern: /^(?!.*spurious network error).*failed to get successful HTTP response from `https?:\/\/[^`]+`.*\bgot (?:429|5\d\d)\b/m },
  // What docker push prints, alone on its line, when the registry loses a layer it just took.
  { tool: 'docker', cause: 'the container registry lost a pushed layer', pattern: /^unknown blob$/m },
  { tool: 'docker push', cause: 'the container registry answered a server error', pattern: /\breceived unexpected HTTP status: 5\d\d\b/ },
];

/** A registry's refusal of a request, which no rerun changes even when another registry was down. */
export const REFUSED = /\bReceived status code 4(?!08|29)\d\d from server\b/;

/**
 * Attempts 1 and 2 may be rerun, attempt 3 is the last. 2026-11-16's dispatch
 * got its macOS runner on attempt 3. Each attempt GitHub fails to place costs
 * 15 minutes of queue before its annotation, so two reruns bound the extra wait
 * near 30 minutes plus the rerun jobs. Past that, the outage is long enough
 * that the next night's schedule, which takes any unpublished commit again,
 * is as good a retry, and a human sees the failure.
 */
export const MAX_ATTEMPTS = 3;

/** The nightly's run-name for a dry run matches this; a scheduled or publishing run's does not. */
export const DRY_RUN_TITLE = /\bdry run\b/i;

/** A job the retry judges: anything but a success or a skip (`failure`, `timed_out`, `cancelled`). */
export const judged = (conclusion: string | null) => conclusion !== 'success' && conclusion !== 'skipped' && conclusion !== 'neutral';

/** A job the nightly is published without (`window-apk` of nightly.yml): its end keeps no other from a rerun. */
export const SPARE = /^Window on Android(?: \/|$)/;

const second = (iso: string) => Math.floor(Date.parse(iso) / 1000);

/**
 * The log lines of the job's failed steps, without their timestamps. Each line
 * of a job log starts with one, but a step's started_at and completed_at only
 * bound it to the second, which it can share with another step that ran. A
 * step's own marks cannot be told from its neighbour's (an action step may
 * start without a `##[group]Run` line), so a shared second is left out, with
 * one exception: when the step spans several seconds, its last second's lines
 * up to the first `##[error]` line (the runner's "Process completed with exit
 * code") are its own, since the step before it ended in an earlier second.
 * '' when no step failed, as for a job no runner ran.
 */
export function failedStepLog(log: string, steps: Step[]): string {
  const timed = (step: Step) => step.started_at !== null && step.completed_at !== null;
  const ran = steps.filter((step) => timed(step) && step.conclusion !== 'skipped');
  const lines = log.replace(/^\uFEFF/, '').split('\n').flatMap((line) => {
    const stamp = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z (.*)$/.exec(line);
    return stamp ? [{ at: second(`${stamp[1]}Z`), text: stamp[2]! }] : [];
  });
  const kept = new Set<number>();
  for (const step of ran.filter((step) => step.conclusion !== null && judged(step.conclusion))) {
    const [from, to] = [second(step.started_at!), second(step.completed_at!)];
    const shared = (at: number) => ran.some((other) => other !== step && second(other.started_at!) <= at && at <= second(other.completed_at!));
    const error = from < to ? lines.findIndex((line) => line.at === to && line.text.startsWith('##[error]')) : -1;
    lines.forEach((line, index) => {
      if (line.at < from || line.at > to) return;
      if (from < to && line.at === to && error !== -1) { if (index <= error) kept.add(index); return; }
      if (!shared(line.at)) kept.add(index);
    });
  }
  return [...kept].sort((x, y) => x - y).map((index) => lines[index]!.text).join('\n');
}

/** Where Gradle's plugins are published, Android's on Google's. */
const PLUGIN_REPOSITORIES = ['https://plugins.gradle.org/m2', 'https://dl.google.com/dl/android/maven2'];

/**
 * The artifacts Gradle could not find, each with the addresses it searched.
 * 2026-12-21's nightly got a 404 for Kotlin 2.0.21 from plugins.gradle.org,
 * which served it again within the half hour. Such a log reads like the log of
 * a version that does not exist, so only the registry can tell. A dynamic
 * version keeps no address: the version list searched for it is served whether
 * or not a version matches. A missing plugin's log lists none, so its marker is
 * asked for where plugins are published.
 */
export function missingArtifacts(log: string): string[][] {
  const found: string[][] = [];
  let searched: string[] | undefined;
  let dynamic = false;
  for (const line of log.split('\n')) {
    const plugin = /\bPlugin \[id: '([\w.-]+)'(?:, version: '([^'\s]+)')?.*\] was not found in any of the following sources/.exec(line);
    if (plugin) {
      const [, id = '', version] = plugin;
      const marker = `${id.replaceAll('.', '/')}/${id}.gradle.plugin/${version}/${id}.gradle.plugin-${version}.pom`;
      found.push(version === undefined ? [] : PLUGIN_REPOSITORIES.map((base) => `${base}/${marker}`));
      searched = undefined;
    } else if (/\bCould not find (?:\S+ \()?[^\s:()]+:[^\s:()]+:[^\s()]+\)?\.\s*$/.test(line)) {
      found.push([]);
      searched = undefined;
      dynamic = false;
    } else if (/\bCould not find any (?:version that matches|matches for) /.test(line)) {
      found.push([]);
      searched = undefined;
      dynamic = true;
    } else if (/^\s*Searched in the following locations:\s*$/.test(line)) {
      searched = dynamic ? undefined : found.at(-1);
    } else {
      const address = /^\s*(?:- )?(https:\/\/\S+)\s*$/.exec(line)?.[1];
      if (address === undefined) searched = undefined;
      else searched?.push(address);
    }
  }
  return found;
}

/** Whether a registry serves this address; the request carries no token. */
async function served(url: string): Promise<boolean> {
  try {
    return (await fetch(url, { method: 'HEAD', signal: AbortSignal.timeout(10_000) })).ok;
  } catch {
    return false;
  }
}

/**
 * Whether each missing artifact is served by one of the addresses it was
 * searched at. An outage can outlast the run, so what is still missing is asked
 * for again, a minute apart; a version that does not exist costs those three
 * minutes, within the workflow's ten.
 */
export async function nowServed(artifacts: string[][], { rounds = 4, probe = served, wait = () => Bun.sleep(60_000) }: { rounds?: number; probe?: (url: string) => Promise<boolean>; wait?: () => Promise<unknown> } = {}): Promise<boolean> {
  if (artifacts.length === 0 || artifacts.some((addresses) => addresses.length === 0)) return false;
  const answered = new Set<string>();
  for (let round = 1; ; round++) {
    const left = artifacts.filter((addresses) => !addresses.some((url) => answered.has(url)));
    if (left.length === 0) return true;
    if (round > rounds) return false;
    if (round > 1) await wait();
    await Promise.all([...new Set(left.flat())].map(async (url) => { if (await probe(url)) answered.add(url); }));
  }
}

/** The cause of a judged job's end when it was GitHub's or a registry's, else undefined. */
export function infraCause(job: Job): string | undefined {
  if (job.annotations.some((text) => NOT_ACQUIRED.test(text))) return INFRA_PATTERNS[0]!.cause;
  if (job.conclusion === 'cancelled') return undefined;
  const log = job.log ?? '';
  const missing = missingArtifacts(log).length > 0;
  if (REFUSED.test(log) || (missing && !job.nowServed)) return undefined;
  return INFRA_PATTERNS.slice(1).find(({ pattern }) => pattern.test(log))?.cause
    ?? (missing ? 'a Maven registry could not find artifacts it serves now' : undefined);
}

export function decide({ runAttempt, currentAttempt, dryRun, jobs }: RetryInput): RetryDecision {
  if (dryRun) return { rerun: false, reason: 'a dry run is never rerun' };
  if (runAttempt < currentAttempt) return { rerun: false, reason: `attempt ${runAttempt} is stale: the run is at attempt ${currentAttempt}` };
  if (runAttempt >= MAX_ATTEMPTS) return { rerun: false, reason: `attempt ${runAttempt} is the last one rerun automatically (bound ${MAX_ATTEMPTS})` };
  const ended = jobs.filter((job) => judged(job.conclusion));
  if (ended.length === 0) return { rerun: false, reason: 'no failed job to judge' };
  const real = ended.filter((job) => infraCause(job) === undefined);
  if (real.length > 0) return { rerun: false, reason: `ended on a step or a cancel, not on infrastructure: ${real.map((job) => `${job.name} (${job.conclusion})`).join(', ')}` };
  const causes = ended.map((job) => `${job.name} (${infraCause(job)})`).join(', ');
  return { rerun: true, reason: `failed on infrastructure only: ${causes}; rerunning its failed jobs` };
}

/**
 * The run as read just before the rerun call: the logs take a while, and a
 * manual rerun started or even finished meanwhile must not get one more.
 */
export function confirmRerun(attempt: number, now: { run_attempt: number; status: string; conclusion: string | null }): RetryDecision {
  if (now.run_attempt !== attempt) return { rerun: false, reason: `the run moved to attempt ${now.run_attempt} while attempt ${attempt} was judged` };
  if (now.status !== 'completed' || now.conclusion !== 'failure') return { rerun: false, reason: `the run is now ${now.status} ${now.conclusion ?? ''}`.trimEnd() + `, not a completed failure` };
  return { rerun: true, reason: `attempt ${attempt} is still the run's last, failed` };
}

type ApiJob = { id: number; name: string; conclusion: string | null; steps?: Step[] };
type WorkflowRun = { id: number; run_attempt: number; status: string; head_branch: string | null; display_title: string; conclusion: string | null; html_url: string };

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

/** The job's whole log, or '' when it has none (no runner ran it). */
async function jobLog(repo: string, id: number): Promise<string> {
  const { GITHUB_API_URL: base = 'https://api.github.com', GH_TOKEN: token } = process.env;
  // The answer redirects to signed storage, which must not receive the token.
  const answer = await fetch(`${base}/repos/${repo}/actions/jobs/${id}/logs`, {
    headers: { authorization: `Bearer ${token}`, accept: 'application/vnd.github+json' },
    redirect: 'manual',
    signal: AbortSignal.timeout(30_000),
  });
  if (answer.status === 404 || answer.status === 410) return '';
  const location = answer.headers.get('location');
  if (!location) throw new Error(`GET job ${id} logs answered ${answer.status} without a location: ${await answer.text()}`);
  const log = await fetch(location, { signal: AbortSignal.timeout(60_000) });
  if (!log.ok) throw new Error(`job ${id}'s log download answered ${log.status}`);
  return await log.text();
}

if (import.meta.main) {
  const { GITHUB_REPOSITORY: repo, GH_TOKEN: token, GITHUB_EVENT_PATH: eventPath } = process.env;
  if (!repo || !token || !eventPath) throw new Error('expected GITHUB_REPOSITORY, GH_TOKEN and GITHUB_EVENT_PATH');
  const run = (JSON.parse(readFileSync(eventPath, 'utf8')) as { workflow_run?: WorkflowRun }).workflow_run;
  if (!run) throw new Error(`${eventPath} holds no workflow_run`);
  // Only main publishes: a run anywhere else is a dry run whatever its title.
  const dryRun = run.head_branch !== 'main' || DRY_RUN_TITLE.test(run.display_title);
  let decision: RetryDecision;
  if (run.conclusion !== 'failure') {
    decision = { rerun: false, reason: `the run ended ${run.conclusion ?? 'without a conclusion'}, not failure` };
  } else if (dryRun || run.run_attempt >= MAX_ATTEMPTS) {
    decision = decide({ runAttempt: run.run_attempt, currentAttempt: run.run_attempt, dryRun, jobs: [] });
  } else {
    // A rerun started since this event makes it stale: read the run as it is now.
    const current = await (await api(`/repos/${repo}/actions/runs/${run.id}`)).json() as WorkflowRun;
    const page = current.run_attempt > run.run_attempt
      ? { total_count: 0, jobs: [] as ApiJob[] }
      : await (await api(`/repos/${repo}/actions/runs/${run.id}/attempts/${run.run_attempt}/jobs?per_page=100`)).json() as { total_count: number; jobs: ApiJob[] };
    if (page.total_count > page.jobs.length) throw new Error(`${run.html_url} has ${page.total_count} jobs, more than one page of ${page.jobs.length}`);
    const jobs = await Promise.all(page.jobs.filter((job) => !SPARE.test(job.name)).map(async (job): Promise<Job> => {
      if (!judged(job.conclusion)) return { name: job.name, conclusion: job.conclusion, annotations: [] };
      const annotations = await (await api(`/repos/${repo}/check-runs/${job.id}/annotations?per_page=100`)).json() as { message: string }[];
      const messages = annotations.map((annotation) => annotation.message);
      // A cancelled job is judged on its annotations alone, and one no runner ran has no log.
      const log = job.conclusion === 'cancelled' ? '' : failedStepLog(await jobLog(repo, job.id), job.steps ?? []);
      return { name: job.name, conclusion: job.conclusion, annotations: messages, log };
    }));
    // The registries are asked only when their answer decides the rerun.
    const missing = jobs.flatMap((job) => missingArtifacts(job.log ?? ''));
    const decisive = jobs.every((job) => !judged(job.conclusion) || infraCause({ ...job, nowServed: true }) !== undefined);
    if (missing.length > 0 && decisive && await nowServed(missing)) for (const job of jobs) job.nowServed = true;
    decision = decide({ runAttempt: run.run_attempt, currentAttempt: current.run_attempt, dryRun, jobs });
  }
  if (decision.rerun) {
    const now = await (await api(`/repos/${repo}/actions/runs/${run.id}`)).json() as WorkflowRun;
    const confirmed = confirmRerun(run.run_attempt, now);
    if (!confirmed.rerun) decision = { rerun: false, reason: `${decision.reason}; dropped: ${confirmed.reason}` };
  }
  const message = `${run.html_url} attempt ${run.run_attempt}: ${decision.reason}`;
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${message}\n`);
  console.log(message);
  if (decision.rerun) await api(`/repos/${repo}/actions/runs/${run.id}/rerun-failed-jobs`, { method: 'POST' });
}
