import type { AgentDomain, AgentDomains } from '@boite/contracts';
import { calendarDay } from './agent-desk';
import { errorText } from './errors';
import { count } from './format';
import { RpcFailure } from './rpc-error';
import { fill, strings } from './strings';

/**
 * A merged mochi's domains in its settings (`AgentDomains.svelte`): the line
 * over the cards, and what a refused save says. `agents.domain.save` refuses
 * with a `reason` (`AgentDomainRefusal`); a card offers Reload for the reasons
 * a fresh read settles.
 */

/** "3 domains, from the merge of 9 Dec": the merge's day when the core knows it. */
export function domainsLine(list: AgentDomains, now = Date.now()): string {
  const words = strings.agents.domains;
  const many = list.domains.length !== 1;
  if (list.at === null) return many ? fill(words.countManyUndated, { count: count(list.domains.length) }) : words.countOneUndated;
  const date = calendarDay(list.at, now);
  return many ? fill(words.countMany, { count: count(list.domains.length), date }) : fill(words.countOne, { date });
}

export interface DomainRefusal {
  text: string;
  /** Whether reading the domain again is the way out: it changed, or its notebook is not what the card can write. */
  reload: boolean;
}

/** What a card says when its save wrote nothing. */
export function domainRefusal(error: unknown, domain: Pick<AgentDomain, 'notebook'>): DomainRefusal {
  const words = strings.agents.domains.refused;
  const data = error instanceof RpcFailure && error.data && typeof error.data === 'object' ? error.data as Record<string, unknown> : {};
  switch (data.reason) {
    case 'changed': return { text: words.changed, reload: true };
    case 'busy': return { text: words.busy, reload: false };
    case 'full': return { text: fill(words.full, { characters: count(Number(data.characters)), max: count(Number(data.max)) }), reload: false };
    case 'missing': return { text: fill(words.missing, { name: domain.notebook }), reload: true };
    case 'shape': return { text: words.shape, reload: true };
    default: return { text: errorText(error), reload: false };
  }
}
