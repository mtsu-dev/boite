import { firmerWatch, type AgentWatch, type AgentWatchPullRequest } from '@boite/contracts';

/**
 * One followed thread; older cores saved the time alone. `pr` is the pull
 * request as the agent was last told of it, so a merge or failing checks
 * wake it once. `owner`: the owner put it there, so it holds whatever the
 * agent's projects (an entrusted thread is one too).
 * `lent`: the `owner` flag came with an entrustment of a thread the bot already followed, and leaves with it.
 * `below`: the pull requests of the threads it delegated, by lowercase URL, as the agent was last told of them.
 */
export type Follow = { at: number; origin: AgentWatch['origin']; pr?: AgentWatchPullRequest | null; below?: Record<string, AgentWatchPullRequest>; owner?: true; lent?: true };

/** The owner's grant on a follow: none, one an entrustment lends, or one of its own. */
const grantOf = (follow: Follow): 0 | 1 | 2 => follow.lent || follow.origin === 'entrusted' ? 1 : follow.owner ? 2 : 0;

/** Two follows of one thread as one: the news of the newest, the firmest origin and the strongest grant of either. */
export function joinFollows(a: Follow, b: Follow): Follow {
  const { origin: _origin, owner: _owner, lent: _lent, ...news } = b.at > a.at ? b : a;
  const origin = firmerWatch(b.origin, a.origin) ? b.origin : a.origin;
  const grant = Math.max(grantOf(a), grantOf(b));
  return { ...news, origin, ...(grant > 0 ? { owner: true } : {}), ...(grant === 1 && origin !== 'entrusted' ? { lent: true } : {}) };
}

/** Whether `follow` holds its thread more firmly than `than`: a firmer origin, or a stronger grant. */
export function firmerFollow(follow: Follow, than: Follow): boolean {
  return firmerWatch(follow.origin, than.origin) || grantOf(follow) > grantOf(than);
}

/** Several desks as one, thread by thread. */
export function joinDesks(desks: readonly Readonly<Record<string, Follow>>[]): Record<string, Follow> {
  const joined: Record<string, Follow> = {};
  for (const desk of desks) for (const [id, follow] of Object.entries(desk)) joined[id] = joined[id] ? joinFollows(joined[id], follow) : follow;
  return joined;
}
