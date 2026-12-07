import { mailCooldownText, mailExcerpt, type AgentMailPlan } from '@boite/contracts';
import { fill, strings } from './strings';

/**
 * A Mail trigger's plan card in the user's language: the same plan the core
 * wrote the card's English lines from (`mailPlanLines`), line for line.
 */
export function mailPlanText(plan: AgentMailPlan): { title: string; lines: string[]; notDone: string } {
  const words = strings.decisions.mail;
  const { trigger } = plan;
  return {
    title: words.title,
    lines: [
      plan.client === 'create' ? words.clientCreate : words.clientExisting,
      plan.connector === undefined ? words.scope : fill(words.scopeConnector, { name: mailExcerpt(plan.connector.name, 60) }),
      plan.connector?.connected ? words.mailboxConnected : words.mailboxNew,
      fill(words.trigger, { name: mailExcerpt(trigger.name, 60), filter: words.filters[trigger.filter], cooldown: mailCooldownText(trigger.cooldownSeconds) }),
      fill(words.prompt, { count: String(trigger.prompt.length), text: mailExcerpt(trigger.prompt, 140) }),
      trigger.triage !== undefined ? fill(words.sorted, { model: mailExcerpt(plan.triageName ?? trigger.triage.model, 30) }) : words.unsorted,
    ],
    notDone: words.notDone,
  };
}
