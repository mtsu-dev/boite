import {
  AGENT_MAILBOXES_MAX, AGENT_MAIL_FILTERS, AGENT_MAIL_SET_ASIDE_KEPT, RpcErrorCode,
  type AgentMailbox, type AgentMailFilter, type AgentMailItem, type AgentMailPlan, type AgentMailSetAside, type AgentMailTriage, type AgentMailTriageModel, type AgentProfile, type AgentTrigger, type AgentTriggerConfig,
} from '@boite/contracts';
import { RpcFailure } from './client';

/** How long a Go on a plan card covers its steps, as the core's `MAIL_PLAN_GO_MS`. */
const GO_MS = 7 * 86_400_000;

interface Plan { questionId: string; agentId: string; plan: AgentMailPlan; spent: Set<'client' | 'access' | 'trigger'> }

const refuse = (message: string, data?: Record<string, unknown>): never => {
  throw new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data ? { data } : {}) });
};

const sameTriage = (a: AgentMailTriage | undefined, b: AgentMailTriage | undefined) =>
  a === undefined || b === undefined ? a === b : a.providerId === b.providerId && a.accountId === b.accountId && a.model === b.model;

/**
 * A mochi's mailboxes on the in-memory core, as `packages/core/src/agents/mail/mailboxes.ts`
 * keeps them: records linked to the Gmail connector of MCP Servers, no client or
 * token, and the plans its cards asked, whose Go covers a client, the access
 * and one Mail trigger once. The RPC methods that draw
 * cards are in `fake-client/agent-mail.ts`.
 */
export class FakeAgentMailboxes {
  readonly #boxes = new Map<string, AgentMailbox>();
  readonly #plans: Plan[] = [];
  #sequence = 0;
  /** When the user answered Go on a plan card, set by `fake-client/agent-mail.ts`, which reads the decision book. */
  goAt: (agentId: string, questionId: string) => number | null = () => null;
  /** The clock the decision book writes its answers with, set with `goAt`. */
  now: () => number = () => Date.now();
  /** The models a mochi may sort its mail with, small families first, set with `goAt`. */
  models: (agent: AgentProfile) => AgentMailTriageModel[] = () => [];

  constructor(private readonly changed: () => void) {}

  list(agentId?: string): AgentMailbox[] {
    return [...this.#boxes.values()].filter(box => agentId === undefined || box.agentId === agentId).map(box => structuredClone(box));
  }

  find(id: string): AgentMailbox | undefined { const box = this.#boxes.get(id); return box ? structuredClone(box) : undefined; }

  get(id: unknown): AgentMailbox {
    const box = typeof id === 'string' ? this.#boxes.get(id) : undefined;
    if (!box) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown mailbox ${String(id)}` });
    return structuredClone(box);
  }

  create(agent: AgentProfile): AgentMailbox {
    if (this.list(agent.id).length >= AGENT_MAILBOXES_MAX) refuse(`mailbox: a mochi holds at most ${AGENT_MAILBOXES_MAX} mailboxes; disconnect one it no longer reads`, { field: 'mailboxId' });
    const now = Date.now();
    const box: AgentMailbox = { id: `fake-mailbox-${++this.#sequence}`, revision: 1, createdAt: now, updatedAt: now, agentId: agent.id, provider: 'google', serverId: null, connector: null, status: 'waiting', hasClient: false, connectedAt: null };
    this.#boxes.set(box.id, box);
    this.changed();
    return structuredClone(box);
  }

  update(id: string, change: Partial<Pick<AgentMailbox, 'serverId' | 'connector' | 'status' | 'hasClient' | 'connectedAt' | 'setAside' | 'withheld'>>): AgentMailbox {
    const box = this.get(id);
    const next: AgentMailbox = { ...box, ...change, revision: box.revision + 1, updatedAt: Date.now() };
    for (const key of Object.keys(change) as (keyof typeof change)[]) if (change[key] === undefined) delete next[key];
    this.#boxes.set(id, next);
    this.changed();
    return structuredClone(next);
  }

  /** A merge or its undo gives the mailbox to another mochi, its reading place kept (the core's merge.ts). */
  handOver(id: string, agentId: string): void {
    const box = this.get(id);
    this.#boxes.set(id, { ...box, agentId, revision: box.revision + 1, updatedAt: Date.now() });
    this.changed();
  }

  removeForAgent(agentId: string): void {
    for (const box of this.list(agentId)) this.#boxes.delete(box.id);
    this.changed();
  }

  planned(questionId: string, agentId: string, plan: AgentMailPlan): void { this.#plans.push({ questionId, agentId, plan, spent: new Set() }); }

  /** The newest plan of that mailbox the user answered Go on in the last week, spent or not. */
  go(agentId: string, mailboxId: string): Plan | null {
    const now = this.now();
    return this.#plans.filter(entry => {
      if (entry.agentId !== agentId || entry.plan.mailboxId !== mailboxId) return false;
      const at = this.goAt(agentId, entry.questionId);
      return at !== null && now - at < GO_MS;
    }).at(-1) ?? null;
  }

  /**
   * The floor, as the core's `checkMochiTrigger`: a mochi creates a Mail trigger
   * only with a Go on the plan that names it, once. Answers what spends it.
   */
  checkTrigger(agent: AgentProfile, value: AgentTriggerConfig): () => void {
    if (value.source.kind !== 'mail') return () => undefined;
    const go = this.go(agent.id, value.source.mailboxId);
    if (go === null || go.spent.has('trigger')) {
      refuse('source.kind: a mochi creates a Mail trigger only after the user answered Go on its plan card (boite mochi mail plan), once per Go, whatever its Alone list says', { field: 'source', floor: 'mail-trigger' });
    }
    const planned = go!.plan.trigger;
    if (value.name.trim() !== planned.name || value.prompt.trim() !== planned.prompt || value.source.filter !== planned.filter || !sameTriage(value.source.triage, planned.triage) || value.cooldownSeconds !== planned.cooldownSeconds) {
      refuse(`trigger: the Go on ${go!.questionId} covers the trigger "${planned.name}" with exactly the prompt, filter, sort and cooldown its card showed; create that one, or ask with a new plan card`, { field: 'value', floor: 'mail-trigger', questionId: go!.questionId });
    }
    return () => { go!.spent.add('trigger'); };
  }

  /** As the core's `checkMailSource`: a Mail trigger reads one of its own mochi's mailboxes, and sorts with a model it may run. */
  checkSource(agent: AgentProfile, mailboxId: unknown, filter: unknown, triage?: unknown): { mailboxId: string; filter: AgentMailFilter; triage?: AgentMailTriage } {
    const box = typeof mailboxId === 'string' ? this.#boxes.get(mailboxId) : undefined;
    if (!box || box.agentId !== agent.id) refuse(`source.mailboxId: expected a mailbox of ${agent.name}; connect one first`, { field: 'source.mailboxId' });
    if (!AGENT_MAIL_FILTERS.includes(filter as AgentMailFilter)) refuse(`source.filter: expected one of ${AGENT_MAIL_FILTERS.join(', ')}`, { field: 'source.filter' });
    const sort = triage === undefined || triage === null ? undefined : this.checkTriage(agent, triage, 'source.triage');
    return { mailboxId: box!.id, filter: filter as AgentMailFilter, ...(sort ? { triage: { providerId: sort.providerId, accountId: sort.accountId, model: sort.model } } : {}) };
  }

  /** As the core's `MailSorter.check`: one of the models `agents.mail.models` lists for the mochi. */
  checkTriage(agent: AgentProfile, value: unknown, field: string): AgentMailTriageModel {
    const triage = value as Partial<AgentMailTriage> | null;
    const found = this.models(agent).find(entry => entry.providerId === triage?.providerId && entry.accountId === triage?.accountId && entry.model === triage?.model);
    if (found === undefined) refuse(`${field}: ${String(triage?.model)} is not a model ${agent.name} may sort with; boite mochi mail models lists them`, { field });
    return found!;
  }

  /** The demo sort set a mail aside: listed on its trigger, the oldest past the limit dropped. */
  setAside(mailboxId: string, entry: AgentMailSetAside): void {
    const list = [...(this.get(mailboxId).setAside ?? []), entry];
    const mine = list.filter(item => item.triggerId === entry.triggerId);
    const dropped = new Set(mine.slice(0, Math.max(0, mine.length - AGENT_MAIL_SET_ASIDE_KEPT)));
    this.update(mailboxId, { setAside: list.filter(item => !dropped.has(item)) });
  }

  spend(plan: Plan, part: 'client' | 'access'): void { plan.spent.add(part); }

  /** The enabled Mail triggers that read the mailbox. */
  readers(triggers: AgentTrigger[], mailboxId: string): AgentTrigger[] {
    return triggers.filter(trigger => trigger.enabled && trigger.source.kind === 'mail' && trigger.source.mailboxId === mailboxId);
  }

  /** Mailboxes the demo already wrote to: one mail each. */
  readonly #demoMailed = new Set<string>();
  /**
   * A demo mailbox gets one mail a moment after it is connected and an enabled
   * Mail trigger reads it, and its mochi wakes as with a real one. Nothing
   * reaches a mail provider here.
   */
  deliverDemo(mailboxId: string, triggers: { list(): AgentTrigger[]; mailArrived(triggerId: string, mails: AgentMailItem[]): void }): void {
    if (this.find(mailboxId)?.status !== 'connected' || this.#demoMailed.has(mailboxId) || !this.readers(triggers.list(), mailboxId).length) return;
    this.#demoMailed.add(mailboxId);
    setTimeout(() => {
      const mail: AgentMailItem = {
        id: 'demo-mail-1', from: 'Ana Ruiz <ana@example.com>', to: ['you@example.com'], subject: 'Quote for a new website',
        date: new Date().toISOString(), text: 'Hello, could you send me a quote for a five-page website by Friday? Thanks, Ana', attachments: ['brief.pdf'], link: 'https://mail.google.com/',
      };
      for (const trigger of this.readers(triggers.list(), mailboxId)) {
        // A trigger that sorts: the demo sort sets a promotion aside and keeps the quote.
        if (trigger.source.kind === 'mail' && trigger.source.triage) {
          this.setAside(mailboxId, { triggerId: trigger.id, id: 'demo-mail-0', from: 'Shop <news@example.com>', subject: 'Spring sale: 30% off everything', date: new Date(Date.now() - 60_000).toISOString(), reason: 'An advertisement: nothing the prompt asks about.', at: Date.now() });
        }
        triggers.mailArrived(trigger.id, [mail]);
      }
    }, 1200);
  }
}
