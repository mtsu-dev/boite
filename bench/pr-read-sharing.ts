// How many `gh` processes Boite launches for one pull request over a scripted
// hour, and how many of them repeat an equivalent read made shortly before.
//
//   bun bench/pr-read-sharing.ts [--json]
//
// A real core with its watches, links, badges and merge-proof code runs on a
// virtual clock. GitHub is a script (CI, bot and human reviews, a new head, a
// merge by the user); every process the core asks for is answered in memory
// and recorded by read type, account, repository, pull request and head.
//
// The session: an agent opens #7 and links and watches it; its parent links
// and watches it 20 s to 4 min later; a third conversation watches it 1 to
// 8 min in (drawn from the seed); two other conversations of the repository
// sit in the sidebar; a desktop and a phone poll the badges like the UI does
// (60 s, 15 s while a turn runs). Each woken agent answers within the
// second, so a run repeats exactly. The user refreshes the parent's links by
// hand, then merges. Each session runs once as is and once with a core
// restart at 30 min, like an update. The report ends with the wakes each
// watching thread got and how long after the GitHub event they were queued.
//
// Two launches are equivalent when they make the same request (same read,
// repository, pull request, page and fields) under the same gh account. A
// launch is counted as reusable within W when an equivalent one started at
// most W before it; "same answer" also requires that GitHub answered both
// with the same bytes, so reusing it would have changed nothing.
import { mkdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import type { ThreadId } from '../packages/contracts/src/index.ts';
import { echoThread, startTestCore, type TestCore } from '../packages/core/test/harness.ts';

// Every freshness rule reads Date.now(): the session runs an hour in seconds.
let clock = Date.now();
Date.now = () => clock;
const advance = (ms: number) => { clock += ms; };

const OWNER = 'example', NAME = 'repo', HOST = 'github.com';
const PR = 7;
const PR_URL = `https://${HOST}/${OWNER}/${NAME}/pull/${PR}`;
const ACCOUNT = process.env.GH_HOST ?? 'github.com (the core user\'s gh login)';

// --- GitHub, scripted --------------------------------------------------------

type Run = { name: string; status?: string; conclusion?: string; required?: boolean };
const fresh = () => ({
  state: 'OPEN' as 'OPEN' | 'MERGED' | 'CLOSED',
  head: 'a'.repeat(40),
  runs: [] as Run[],
  comments: [] as unknown[],
  reviews: [] as unknown[],
  inline: [] as unknown[],
  updatedAt: '',
  /** When CI last moved: GitHub's updatedAt follows pushes, comments and reviews, not checks. */
  ciAt: '',
  closedAt: null as string | null,
});
let github = fresh();
const iso = (ms = Date.now()) => new Date(Math.floor(ms / 1000) * 1000).toISOString().replace('.000Z', 'Z');
const touch = () => { github.updatedAt = iso(); github.ciAt = github.updatedAt; };
const ci = () => { github.ciAt = iso(); };
let remarkId = 1000;
const remark = (login: string, body: string, extra: Record<string, unknown> = {}) => ({ id: ++remarkId, user: { login, type: login.endsWith('[bot]') ? 'Bot' : 'User' }, body,
  created_at: iso(), updated_at: iso(), submitted_at: iso(), html_url: `${PR_URL}#r${remarkId}`, ...extra });

const checkRun = (run: Run) => ({ __typename: 'CheckRun', name: run.name, status: run.status ?? 'COMPLETED', conclusion: run.conclusion ?? 'SUCCESS',
  detailsUrl: `https://${HOST}/${OWNER}/${NAME}/actions/runs/1#${run.name}`, startedAt: github.ciAt, completedAt: run.status && run.status !== 'COMPLETED' ? null : github.ciAt,
  isRequired: run.required ?? false, checkSuite: { workflowRun: { workflow: { name: 'CI' } } } });
const counts = () => {
  const by = new Map<string, number>();
  for (const run of github.runs) { const key = run.status && run.status !== 'COMPLETED' ? run.status : run.conclusion ?? 'SUCCESS'; by.set(key, (by.get(key) ?? 0) + 1); }
  return { checkRunCountsByState: [...by].map(([state, count]) => ({ state, count })), statusContextCountsByState: [] };
};
const pageNode = (number: number, branch: string, state: string, updatedAt: string) => ({ number, url: `https://${HOST}/${OWNER}/${NAME}/pull/${number}`, state, updatedAt, title: `Change ${number}`,
  isDraft: false, baseRefName: 'main', headRefName: branch, headRefOid: number === PR ? github.head : 'c'.repeat(40), isCrossRepository: false,
  mergedAt: state === 'MERGED' ? updatedAt : null, headRepository: { name: NAME }, headRepositoryOwner: { login: OWNER } });
const repositoryPage = () => [pageNode(PR, 'topic', github.state, github.updatedAt), pageNode(6, 'other-1', 'OPEN', '2026-11-30T10:00:00Z'), pageNode(5, 'other-2', 'MERGED', '2026-11-29T10:00:00Z')];

/** What gh prints, and what kind of read it was. */
function answer(command: string, args: string[]): { type: string; text: string } {
  if (command === 'git') {
    if (args[0] === 'remote') return { type: 'git remote', text: `origin\thttps://${HOST}/${OWNER}/${NAME}.git (fetch)\norigin\thttps://${HOST}/${OWNER}/${NAME}.git (push)\n` };
    return { type: `git ${args[0]}`, text: '# branch.oid ' + github.head + '\0# branch.head topic\0' };
  }
  const query = args.find(arg => arg.startsWith('query='));
  const path = args.at(-1)!;
  const data = (pullRequest: unknown, viewer = false) => JSON.stringify({ data: { ...(viewer ? { viewer: { login: 'agent' } } : {}), repository: { pullRequest } } });
  if (args[0] === 'pr' && args[1] === 'view') return { type: 'pr view', text: JSON.stringify(repositoryPage()[0]) };
  if (args[0] === 'pr' && args[1] === 'list') return { type: 'pr list --head', text: JSON.stringify(repositoryPage().filter(node => node.headRefName === args[args.indexOf('--head') + 1])) };
  if (query?.includes('pullRequests(first:')) return { type: 'repository page', text: JSON.stringify(repositoryPage()) };
  if (query?.includes('mergedBy')) return { type: 'closer', text: data({ state: github.state, closedAt: github.closedAt, mergedBy: github.state === 'MERGED' ? { login: 'meetsu' } : null, timelineItems: { nodes: [] } }, true) };
  if (query?.includes('viewer')) return { type: 'detail', text: data({ url: PR_URL, state: github.state, isDraft: false, mergeable: 'MERGEABLE', mergeStateStatus: 'CLEAN', headRefOid: github.head, headRefName: 'topic',
    headRepository: { nameWithOwner: `${OWNER}/${NAME}` }, baseRefName: 'main', mergeQueueEntry: null, baseRef: null,
    commits: { nodes: [{ commit: { oid: github.head, statusCheckRollup: { contexts: { totalCount: github.runs.length, nodes: github.runs.map(checkRun) } } } }] } }, true) };
  if (query) return { type: 'fingerprint', text: data({ state: github.state, isDraft: false, mergeable: 'MERGEABLE', mergeStateStatus: 'CLEAN', headRefOid: github.head, updatedAt: github.updatedAt, mergeQueueEntry: null, baseRef: null,
    comments: { totalCount: github.comments.length, nodes: [] }, reviews: { totalCount: github.reviews.length, nodes: [] }, reviewThreads: { totalCount: github.inline.length },
    reviewRequests: { nodes: [] }, changeReviews: { nodes: [] }, commits: { nodes: [{ commit: { statusCheckRollup: { contexts: counts() } } }] } }) };
  if (path.includes('/rules/branches/')) return { type: 'rules', text: JSON.stringify([{ type: 'required_status_checks', parameters: { required_status_checks: [{ context: 'test' }] } }]) };
  if (/\/branches\//.test(path)) return { type: 'protection', text: JSON.stringify({ name: 'main', protected: false }) };
  const page = Number(/[?&]page=(\d+)/.exec(path)?.[1] ?? 1);
  const slice = (all: unknown[]) => JSON.stringify(all.slice((page - 1) * 100, page * 100));
  if (path.includes('/issues/')) return { type: 'remarks: comments', text: slice(github.comments) };
  if (path.includes('/reviews')) return { type: 'remarks: reviews', text: slice(github.reviews) };
  if (path.includes('/files')) return { type: 'review files', text: '[]' };
  if (path.includes('/pulls/') && path.includes('/comments')) return { type: path.includes('page=') ? 'remarks: inline' : 'review comments', text: slice(github.inline) };
  return { type: `other ${args.slice(0, 2).join(' ')}`, text: '{}' };
}

// --- The trace ---------------------------------------------------------------

interface Launch { at: number; type: string; key: string; repository: string; pr: string; head: string; thread: string; text: string }
let launches: Launch[] = [];
let gitLaunches: string[] = [];

function trace(harness: TestCore): void {
  const procs = harness.core.procs as unknown as { spawn: (...args: unknown[]) => unknown };
  procs.spawn = (scope: unknown, command: unknown, args: unknown) => {
    const list = args as string[];
    const { type, text } = answer(String(command), list);
    if (command === 'gh') {
      const pr = list.find(arg => arg.startsWith('number='))?.slice(7) ?? /\/(?:pull|pulls|issues)\/(\d+)/.exec(list.join(' '))?.[1] ?? '';
      // The request itself: the same arguments under the same account and host.
      const key = JSON.stringify([ACCOUNT, ...list]);
      launches.push({ at: Date.now(), type, key, repository: `${OWNER}/${NAME}`, pr, head: github.head.slice(0, 7), thread: String(scope).split(':')[1] ?? '', text });
    } else gitLaunches.push(type);
    const body = (value: string) => new Response(value).body!;
    return { proc: { stdout: body(text), stderr: body(''), pid: 0 }, exited: Promise.resolve(0), record: {}, stop: () => undefined };
  };
}

// --- The session -------------------------------------------------------------

const SECOND = 1_000, MINUTE = 60 * SECOND;
const END = 55 * MINUTE;

/** A small seeded generator, so a run can be repeated. */
function random(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32;
  };
}

/** A watching thread's wake, and how long after the GitHub event before it the wake was queued. */
interface Wake { thread: string; at: number; delay: number | null }
interface Session { seed: number; restart: boolean; parentAt: number; followerAt: number; launches: Launch[]; git: number; wakes: Wake[] }

async function session(seed: number, restart: boolean): Promise<Session> {
  const draw = random(seed);
  // The parent links and watches between 20 s and 4 min after the agent, the follower between 1 and 8 min.
  const parentAt = Math.round(20 + draw() * 220) * SECOND;
  const followerAt = Math.round(60 + draw() * 420) * SECOND;
  github = fresh();
  launches = [];
  gitLaunches = [];
  let harness = await startTestCore();
  const dataDir = harness.dataDir;
  trace(harness);
  let desktop = await harness.connect();
  let phone = await harness.connect();
  const make = async (title: string, folder: string, branch: string) => {
    const { threadId } = await echoThread(harness, desktop, title);
    const cwd = join(dataDir, folder);
    mkdirSync(join(cwd, '.git'), { recursive: true });
    harness.core.journal.putThread({ ...harness.core.threads.require(threadId), cwd, branch });
    return threadId as ThreadId;
  };
  // The agent that opened #7 (a delegated reviewer in the forge flow), its parent in the same worktree, a third follower, two neighbours.
  const agent = await make('agent', 'wt-topic', 'topic');
  const parent = await make('parent', 'wt-topic', 'topic');
  const follower = await make('follower', 'wt-follow', 'follow');
  const others = [await make('other 1', 'wt-other-1', 'other-1'), await make('other 2', 'wt-other-2', 'other-2')];
  const threads = [agent, parent, follower, ...others];

  const start = Date.now();
  github.runs = [{ name: 'test', status: 'QUEUED', conclusion: '' }, { name: 'lint', status: 'QUEUED', conclusion: '' }, { name: 'e2e', status: 'QUEUED', conclusion: '' }];
  touch();
  type Step = { at: number; run: () => Promise<unknown> | void };
  const linkAndWatch = (thread: ThreadId) => async () => {
    await desktop.call('threads.linkPullRequest', { threadId: thread, url: PR_URL });
    await desktop.call('threads.watchPullRequest', { threadId: thread, url: PR_URL });
  };
  const steps: Step[] = [
    { at: 0, run: linkAndWatch(agent) },
    { at: parentAt, run: linkAndWatch(parent) },
    { at: followerAt, run: linkAndWatch(follower) },
    // Checks start, a bot walks through, one check fails, a bot review with two findings, the rest passes.
    { at: 1 * MINUTE, run: () => { github.runs = github.runs.map(run => ({ ...run, status: 'IN_PROGRESS' })); ci(); } },
    { at: 4 * MINUTE, run: () => { github.comments.push(remark('coderabbitai[bot]', 'Walkthrough')); touch(); } },
    { at: 7 * MINUTE, run: () => { github.runs = [{ name: 'test', conclusion: 'FAILURE' }, { name: 'lint' }, { name: 'e2e', status: 'IN_PROGRESS', conclusion: '' }]; ci(); } },
    { at: 8 * MINUTE, run: () => { github.reviews.push(remark('coderabbitai[bot]', '**Actionable comments posted: 2**', { state: 'COMMENTED' }));
      github.inline.push(remark('coderabbitai[bot]', 'Finding one', { path: 'a.ts' }), remark('coderabbitai[bot]', 'Finding two', { path: 'b.ts' })); touch(); } },
    { at: 9 * MINUTE, run: () => { github.runs = [{ name: 'test', conclusion: 'FAILURE' }, { name: 'lint' }, { name: 'e2e' }]; ci(); } },
    // The agent pushes a fix; checks run again and pass; the bot answers on its findings.
    { at: 15 * MINUTE, run: () => { github.head = 'b'.repeat(40); github.runs = github.runs.map(run => ({ name: run.name, status: 'QUEUED', conclusion: '' })); touch(); } },
    { at: 16 * MINUTE, run: () => { github.runs = github.runs.map(run => ({ ...run, status: 'IN_PROGRESS' })); ci(); } },
    { at: 21 * MINUTE, run: () => { github.runs = github.runs.map(run => ({ name: run.name })); ci(); } },
    { at: 22 * MINUTE, run: () => { github.inline.push(remark('coderabbitai[bot]', 'Thanks, resolved', { path: 'a.ts', in_reply_to_id: 1003 })); touch(); } },
    ...(restart ? [{ at: 30 * MINUTE, run: async () => {
      desktop.close(); phone.close();
      await harness.server.stop(); await harness.core.close();
      harness = await startTestCore({ dataDir });
      trace(harness);
      desktop = await harness.connect(); phone = await harness.connect();
    } }] : []),
    // A person approves, the user refreshes the parent's links by hand, then merges.
    { at: 41 * MINUTE, run: () => { github.reviews.push(remark('reviewer', '', { state: 'APPROVED' })); touch(); } },
    { at: 44 * MINUTE, run: () => desktop.call('threads.pullRequests', { threadId: parent, refresh: true }) },
    { at: 50 * MINUTE, run: () => { github.state = 'MERGED'; github.closedAt = iso(); touch(); } },
  ];
  // The UI's badge polling: every row each minute on the desktop, the open thread on the phone, every 15 s for a thread at work.
  const busy = (thread: ThreadId) => harness.core.threads.isBusy(thread);
  const working = (thread: ThreadId) => harness.core.journal.listTurns(thread).some(turn => turn.finishedAt === null);
  const poll = (client: typeof desktop, thread: ThreadId) => client.call('threads.pullRequest', { threadId: thread }).catch(() => undefined);
  for (let elapsed = 0; elapsed <= END; elapsed += SECOND) {
    advance(start + elapsed - Date.now());
    for (const step of steps.filter(entry => entry.at === elapsed)) await step.run();
    const second = elapsed / SECOND;
    if (second % 60 === 7) await Promise.all(threads.map(thread => poll(desktop, thread)));
    else if (second % 15 === 7) await Promise.all(threads.filter(busy).map(thread => poll(desktop, thread)));
    if (second % 60 === 33) await poll(phone, parent);
    await harness.core.pullRequestWatches.pass();
    // Each agent answers its wake within the second: how long an echo turn takes
    // in real time must not decide which events share a wake.
    for (let waited = 0; waited < 5_000 && threads.some(working); waited += 2) await Bun.sleep(2);
  }
  // Each wake of a watching thread, timed from the latest GitHub event it could report.
  const events = [1, 4, 7, 8, 9, 15, 16, 21, 22, 41, 50].map(minute => start + minute * MINUTE);
  const wakes: Wake[] = [];
  for (const [name, thread, from] of [['agent', agent, 0], ['parent', parent, parentAt], ['follower', follower, followerAt]] as const) {
    for (const turn of harness.core.journal.listTurns(thread)) {
      if (turn.execution?.operation !== 'pull-request') continue;
      const event = events.findLast(at => at <= turn.queuedAt && at >= start + from);
      wakes.push({ thread: name, at: turn.queuedAt - start, delay: event === undefined ? null : turn.queuedAt - event });
    }
  }
  desktop.close(); phone.close();
  await harness.server.stop(); await harness.core.close();
  rmSync(dataDir, { recursive: true, force: true });
  return { seed, restart, parentAt, followerAt, launches, git: gitLaunches.length, wakes };
}

// --- The report --------------------------------------------------------------

const WINDOWS = [SECOND, 15 * SECOND, 30 * SECOND, 60 * SECOND];
type Row = { type: string; launches: number; reuse: number[]; same: number[] };

/** Per read type: launches, and how many had an equivalent launch less than each window before them. */
function tally(sessions: Session[]): Row[] {
  const rows = new Map<string, Row>();
  const total: Row = { type: 'all gh reads', launches: 0, reuse: WINDOWS.map(() => 0), same: WINDOWS.map(() => 0) };
  for (const { launches: list } of sessions) {
    const byKey = new Map<string, Launch[]>();
    for (const launch of list) {
      const row = rows.get(launch.type) ?? { type: launch.type, launches: 0, reuse: WINDOWS.map(() => 0), same: WINDOWS.map(() => 0) };
      rows.set(launch.type, row);
      row.launches++; total.launches++;
      const earlier = byKey.get(launch.key) ?? [];
      WINDOWS.forEach((window, index) => {
        const prior = earlier.findLast(entry => launch.at - entry.at < window);
        if (!prior) return;
        row.reuse[index]!++; total.reuse[index]!++;
        if (prior.text === launch.text) { row.same[index]!++; total.same[index]!++; }
      });
      earlier.push(launch);
      byKey.set(launch.key, earlier);
    }
  }
  return [...[...rows.values()].sort((a, b) => b.launches - a.launches), total];
}

const SEEDS = Number(process.env.BENCH_SESSIONS ?? 10);
const variants: { name: string; sessions: Session[] }[] = [];
for (const restart of [false, true]) {
  const sessions: Session[] = [];
  for (let seed = 1; seed <= SEEDS; seed++) sessions.push(await session(seed, restart));
  variants.push({ name: restart ? 'one core restart at 30 min' : 'no restart', sessions });
}

if (process.argv.includes('--json')) {
  console.log(JSON.stringify(variants.map(({ name, sessions }) => ({ name, sessions: sessions.length, rows: tally(sessions), git: sessions.reduce((sum, entry) => sum + entry.git, 0), wakes: sessions.flatMap(entry => entry.wakes) })), null, 2));
} else {
  const pct = (part: number, whole: number) => whole ? `${Math.round(100 * part / whole)}%` : '-';
  console.log(`gh launches for ${OWNER}/${NAME}#${PR}, account ${ACCOUNT}, ${SEEDS} sessions of ${END / MINUTE} min per variant`);
  for (const { name, sessions } of variants) {
    console.log(`\n${name} (parent at ${sessions.map(entry => entry.parentAt / SECOND).join('/')} s, follower at ${sessions.map(entry => entry.followerAt / SECOND).join('/')} s)`);
    console.log(`read type | launches | ${WINDOWS.map(window => `equivalent < ${window / SECOND} s before (same answer)`).join(' | ')}`);
    for (const row of tally(sessions)) console.log(`${row.type} | ${row.launches} | ${WINDOWS.map((_, index) => `${row.reuse[index]} ${pct(row.reuse[index]!, row.launches)} (${row.same[index]})`).join(' | ')}`);
    console.log(`git launches (not counted above): ${sessions.reduce((sum, entry) => sum + entry.git, 0)}`);
    const all = sessions.flatMap(entry => entry.wakes);
    const delays = all.flatMap(wake => wake.delay === null ? [] : [wake.delay / SECOND]).sort((a, b) => a - b);
    const per = (thread: string) => all.filter(wake => wake.thread === thread).length;
    console.log(`wakes: agent ${per('agent')}, parent ${per('parent')}, follower ${per('follower')}; delay after the event: median ${delays[Math.floor(delays.length / 2)] ?? '-'} s, max ${delays.at(-1) ?? '-'} s`);
  }
}
