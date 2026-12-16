export interface LinkedPullRequest {
  url: string;
  repository: string;
  number: number;
  title: string;
  state: 'OPEN' | 'CLOSED' | 'MERGED';
  draft: boolean;
  head: string;
  base: string;
  headRepository: string;
  /** When the read that gave these fields began. */
  checkedAt: number;
  /** When a pull request watch's later read of the state and head began; those two fields come from it. */
  observedAt?: number;
  error?: string;
}
export interface PullRequestsRpcMethods {
  'threads.pullRequestReview': { params: { threadId: string; url: string }; result: PullRequestReview };
  /**
   * One page of up to 30 changed files. Their patches share a fixed budget, so
   * a big patch comes back cut with a note; `path` returns that file of the
   * page alone with up to 100,000 characters of its patch.
   */
  'threads.pullRequestFiles': { params: { threadId: string; url: string; page: number; path?: string }; result: PullRequestFiles };
  'threads.pullRequests': { params: { threadId: string; refresh?: boolean }; result: LinkedPullRequest[] };
  'threads.linkPullRequest': { params: { threadId: string; url: string }; result: LinkedPullRequest[] };
  'threads.unlinkPullRequest': { params: { threadId: string; url: string }; result: LinkedPullRequest[] };
  /**
   * Watches a pull request for the thread's agent: Boite reads it on GitHub
   * and wakes the agent when it needs a look. `url` is a linked pull request's
   * URL or number, or a new URL to link first; omitted, the thread's only
   * linked pull request. Answers with what the first read saw.
   */
  'threads.watchPullRequest': { params: { threadId: string; url?: string }; result: PullRequestWatch };
  /** Stops one watch (`url`: its URL or number), or every watch of the thread. Answers with those left. */
  'threads.unwatchPullRequest': { params: { threadId: string; url?: string }; result: PullRequestWatch[] };
}

/**
 * A pull request a thread's agent asked Boite to watch (`boite pr watch`).
 * The core reads it about once a minute and wakes the agent with one message
 * when a check fails, the required checks all passed, a review or a comment
 * landed, or the branch started to conflict. It ends on merge or close, on
 * Stop, on archive and on unwatch, and survives a core restart.
 */
export interface PullRequestWatch {
  url: string;
  repository: string;
  number: number;
  /** When the watch started. */
  since: number;
  /** What the last answer from GitHub showed; null before the first one. */
  seen: PullRequestWatchSeen | null;
  /**
   * Why the last read got no answer and when the next one is tried: GitHub's
   * rate limit, or GitHub or `gh` out of reach. The watch keeps going. Null
   * once GitHub answers again.
   */
  paused: { reason: 'rate-limit' | 'unreachable'; until: number; message: string } | null;
}
/**
 * A watch its agent still waits on: GitHub not read yet, checks still
 * running, or the pull request in the merge queue, whose checks run on its
 * own merge group. Once they settle the agent has its answer to those checks:
 * the request stops counting time and another agent's message may start one.
 * The row still reads as watching, never done, until the watch ends on merge
 * or close (`threadState`).
 */
export function pullRequestWatchWaits(watch: PullRequestWatch): boolean {
  return watch.seen === null || watch.seen.checks.running > 0 || Boolean(watch.seen.queue);
}
export interface PullRequestWatchSeen {
  checkedAt: number;
  /** The head commit, abbreviated. */
  head: string;
  base: string;
  checks: { total: number; running: number; failed: number };
  /** First failing check on the current base tip, when GitHub reports one. */
  baseFailure?: PullRequestBaseFailure;
  conflicting: boolean;
  /** Behind a base that requires branches up to date; absent from what a core older than it saw. */
  behind?: boolean;
  /**
   * Its entry in the base branch's merge queue: 1 is next to merge. Null out
   * of the queue; absent from what a core older than it saw.
   */
  queue?: { position: number } | null;
}
export interface PullRequestBaseFailure { sha: string; name: string; conclusion: string; url: string }
export interface PullRequestComment { author: string; body: string; url: string; at: string; path?: string; line?: number; state?: string }
export interface PullRequestCheck { name: string; state: string; url: string }
export interface PullRequestReview {
  url: string; title: string; body: string; state: string; head: string; base: string; checkedAt: number;
  checks: PullRequestCheck[]; comments: PullRequestComment[]; reviews: PullRequestComment[]; truncated: boolean;
}
export interface PullRequestFile {
  path: string; previousPath?: string; status: string; additions: number; deletions: number; patch: string | null;
  /** Characters of the patch left out to fit the page's budget; absent when the patch is whole. */
  omitted?: number;
}
export interface PullRequestFiles { files: PullRequestFile[]; page: number; hasMore: boolean; truncated: boolean }
export interface PullRequestsRpcEvents {
  'threads.pullRequestsChanged': { threadId: string; pullRequests: LinkedPullRequest[] };
}

/** Exact PR URLs only. A link never provides credentials, a port or CLI flags. */
export function pullRequestAddress(input: string): { url: string; host: string; repository: string; number: number } {
  if (typeof input !== 'string' || input.length > 2048) throw new Error('pull request url must be an HTTPS GitHub pull request URL');
  const match = /^https:\/\/([a-z0-9](?:[a-z0-9.-]*[a-z0-9])?)\/([\w.-]+)\/([\w.-]+)\/pull\/([1-9]\d*)\/?(?:[?#]\S*)?$/i.exec(input.trim());
  if (!match || [match[2], match[3]].some(part => part === '.' || part === '..') || !Number.isSafeInteger(Number(match[4])))
    throw new Error('pull request url must be https://host/owner/repository/pull/number');
  const host = match[1]!.toLowerCase(), repository = `${match[2]}/${match[3]}`;
  return { url: `https://${host}/${repository}/pull/${match[4]}`, host, repository, number: Number(match[4]) };
}

/** A base branch depends only on a head in the same repository, never a fork's identically named branch. */
export function pullRequestParent(pr: LinkedPullRequest, all: LinkedPullRequest[]): LinkedPullRequest | undefined {
  const candidates = all.filter(parent => parent.url !== pr.url && parent.head === pr.base &&
    parent.headRepository.toLowerCase() === pr.repository.toLowerCase() && pullRequestAddress(parent.url).host === pullRequestAddress(pr.url).host);
  return candidates.length === 1 ? candidates[0] : undefined;
}

export function orderPullRequests(all: LinkedPullRequest[]): LinkedPullRequest[] {
  const ordered: LinkedPullRequest[] = [], visited = new Set<string>(), visiting = new Set<string>();
  const visit = (pr: LinkedPullRequest): void => {
    if (visited.has(pr.url) || visiting.has(pr.url)) return;
    visiting.add(pr.url);
    const parent = pullRequestParent(pr, all);
    if (parent) visit(parent);
    visiting.delete(pr.url); visited.add(pr.url); ordered.push(pr);
  };
  all.forEach(visit);
  return ordered;
}

/** The pull requests behind one question: what the agent reads and what is never asked about twice. */
export interface SettledPullRequests { urls: string[]; summary: string }

/** Every linked pull request merged or closed, as last read; null while one is open or none is linked. */
export function settledLinks(links: readonly Pick<LinkedPullRequest, 'url' | 'number' | 'state'>[]): SettledPullRequests | null {
  if (links.length === 0 || links.some(pr => pr.state !== 'MERGED' && pr.state !== 'CLOSED')) return null;
  return { urls: links.map(pr => pr.url), summary: links.map(pr => `#${pr.number} ${pr.state.toLowerCase()}`).join(', ') };
}

/**
 * When an agent keeps its thread open after its pull requests settled. Done is
 * the default: an agent that keeps a thread open with nothing to say leaves the
 * user to close it by hand, and every later turn rereads the whole history.
 */
const DONE_RULE = 'Run `boite thread done` now, unless the user still needs something new from this thread (a result they have not seen, a failure, a decision to make, a build or change to try, something asked or offered they have not answered) or its task has a part left beyond these pull requests (another step they asked for, a parallel PR). Nothing else keeps it open: not a recap of what they already read, main\'s CI, cleanup or an optional idea. The thread goes to Done once this turn ends and the user has read your answer; the user can restore it.';

/** The prompt that asks, and the short line the timeline shows for it. */
export function doneQuestion(settled: SettledPullRequests): { text: string; label: string } {
  return {
    text: [
      `Boite: every pull request of this thread is now merged or closed (${settled.summary}).`,
      DONE_RULE,
      'Answer in one short line: what remains when you keep it open, a few words otherwise.',
    ].join('\n'),
    label: `Is this thread done? ${settled.summary}`,
  };
}

/** The line a pull request watch adds to a wake that tells of a merge or a close, so no second turn asks the same. */
export const WATCH_DONE_HINT = `Every pull request of this thread is now merged or closed. ${DONE_RULE}`;
