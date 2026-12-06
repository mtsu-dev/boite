import {
  AGENT_MAILBOXES_MAX, AGENT_MAIL_FILTERS, RpcErrorCode,
  type AgentMailbox, type AgentMailFilter, type AgentMailPlan, type AgentProfile, type AgentTrigger, type AgentTriggerConfig,
} from '@boite/contracts';
import { RpcFailure } from './client';

/** The address a fake sign-in connects: a demo one, never a real mailbox. */
export const FAKE_MAIL_ADDRESS = 'contact@example.com';
/** How long a Go on a plan card covers its steps, as the core's `MAIL_PLAN_GO_MS`. */
const GO_MS = 7 * 86_400_000;

interface Plan { questionId: string; agentId: string; plan: AgentMailPlan; spent: Set<'client' | 'trigger'> }

const refuse = (message: string, data?: Record<string, unknown>): never => {
  throw new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data ? { data } : {}) });
};

/**
 * A mochi's mailboxes on the in-memory core, as `packages/core/src/agents/mail/mailboxes.ts`
 * keeps them: records only, no client or token, and the plans its cards asked,
 * whose Go covers a client and one Mail trigger once. The RPC methods that draw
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
    const box: AgentMailbox = { id: `fake-mailbox-${++this.#sequence}`, revision: 1, createdAt: now, updatedAt: now, agentId: agent.id, provider: 'google', address: null, status: 'waiting', hasClient: false, connectedAt: null };
    this.#boxes.set(box.id, box);
    this.changed();
    return structuredClone(box);
  }

  update(id: string, change: Partial<Pick<AgentMailbox, 'address' | 'status' | 'hasClient' | 'connectedAt'>>): AgentMailbox {
    const box = this.get(id);
    const next = { ...box, ...change, revision: box.revision + 1, updatedAt: Date.now() };
    this.#boxes.set(id, next);
    this.changed();
    return structuredClone(next);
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
    if (value.name.trim() !== planned.name || value.prompt.trim() !== planned.prompt || value.source.filter !== planned.filter || value.cooldownSeconds !== planned.cooldownSeconds) {
      refuse(`trigger: the Go on ${go!.questionId} covers the trigger "${planned.name}" with exactly the prompt, filter and cooldown its card showed; create that one, or ask with a new plan card`, { field: 'value', floor: 'mail-trigger', questionId: go!.questionId });
    }
    return () => { go!.spent.add('trigger'); };
  }

  /** As the core's `checkMailSource`: a Mail trigger reads one of its own mochi's mailboxes. */
  checkSource(agent: AgentProfile, mailboxId: unknown, filter: unknown): { mailboxId: string; filter: AgentMailFilter } {
    const box = typeof mailboxId === 'string' ? this.#boxes.get(mailboxId) : undefined;
    if (!box || box.agentId !== agent.id) refuse(`source.mailboxId: expected a mailbox of ${agent.name}; connect one first`, { field: 'source.mailboxId' });
    if (!AGENT_MAIL_FILTERS.includes(filter as AgentMailFilter)) refuse(`source.filter: expected one of ${AGENT_MAIL_FILTERS.join(', ')}`, { field: 'source.filter' });
    return { mailboxId: box!.id, filter: filter as AgentMailFilter };
  }

  spendClient(plan: Plan): void { plan.spent.add('client'); }

  /** The enabled Mail triggers that read the mailbox. */
  readers(triggers: AgentTrigger[], mailboxId: string): AgentTrigger[] {
    return triggers.filter(trigger => trigger.enabled && trigger.source.kind === 'mail' && trigger.source.mailboxId === mailboxId);
  }
}
