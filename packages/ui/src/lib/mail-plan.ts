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
      words.scope,
      plan.address !== undefined ? fill(words.mailboxConnected, { address: mailExcerpt(plan.address, 180) }) : words.mailboxNew,
      fill(words.trigger, { name: mailExcerpt(trigger.name, 60), filter: words.filters[trigger.filter], cooldown: mailCooldownText(trigger.cooldownSeconds) }),
      fill(words.prompt, { count: String(trigger.prompt.length), text: mailExcerpt(trigger.prompt, 140) }),
      trigger.triage !== undefined ? fill(words.sorted, { model: mailExcerpt(plan.triageName ?? trigger.triage.model, 30) }) : words.unsorted,
    ],
    notDone: words.notDone,
  };
}
