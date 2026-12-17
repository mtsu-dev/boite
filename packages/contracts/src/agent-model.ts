import { tierOf, type ModelInfo, type Protocol } from './providers';
import type { QuestionOption } from './questions';
import { switchResetsCache } from './switch-warning';
import type { ThreadSummary } from './threads';
import type { Turn } from './turns';

export interface AgentModelRequest {
  threadId: string;
  target?: string;
  /** Exact provider/model from the target account's catalog. */
  model?: string;
  effort?: string;
}

interface Picked { model: string | null; effort: string | null; speed: string | null }
export interface AgentModelResult extends Picked {
  threadId: string;
  providerId: string;
  when: 'current' | 'unchanged' | 'turn-end';
}

interface Snapshot {
  thread: ThreadSummary;
  turn: Turn | null;
  user: string | null;
  pinging: boolean;
}
interface ModelHost {
  read(id: string): Snapshot;
  reachable(source: string, target: string): boolean;
  catalog(thread: ThreadSummary): { protocol: Protocol; models: ModelInfo[] };
  validate(thread: ThreadSummary, pick: Picked): void;
  apply(thread: ThreadSummary, pick: Picked): void;
  ask(source: string, text: string, options: QuestionOption[]): string;
  withdraw(source: string, id: string): void;
  refused(message: string): Error;
  dropped(source: string, error: unknown): void;
}

interface Change {
  source: string;
  target: string;
  stamp: string;
  sourceVersion: number;
  targetVersion: number;
  pick: Picked;
  card?: { id: string; warned: boolean; reusable: boolean; choice?: 'once' | 'allow' };
}

// A steering message can join the same turn without moving the selection revision.
function stamp({ thread, turn, user }: Snapshot): unknown[] {
  // Only a successful completion preserves a running turn's stamp. An earlier failure may already be idle.
  const status = turn?.status === 'running' ? 'done' : turn?.status;
  return [thread.id, thread.projectId, thread.parentThreadId, thread.accountId, thread.selectionVersion ?? 0, turn?.id, status, user];
}

function label(provider: string, pick: Picked): string {
  return `${provider}/${pick.model ?? 'default'} (${pick.effort ?? 'default'} effort${pick.speed ? ', ' + pick.speed : ''})`;
}

/** One pending choice per target. Nothing here survives a core restart. All host calls are synchronous. */
export class AgentModelRequests {
  readonly #pending = new Map<string, Change>();
  readonly #grants = new Map<string, { targetVersion: number; sources: Map<string, number> }>();

  constructor(private readonly host: ModelHost) {}

  #read(source: string, target: string) {
    const from = this.host.read(source);
    const to = source === target ? from : this.host.read(target);
    const direct = source === target || to.thread.parentThreadId === source;
    if (!direct && !this.host.reachable(source, target)) throw this.host.refused('target: expected a reachable local thread');
    return { from, to, direct, stamp: JSON.stringify([stamp(from), stamp(to)]) };
  }

  request(params: AgentModelRequest): AgentModelResult {
    const { threadId: source, target = source, model, effort } = params;
    for (const [field, value] of Object.entries(params)) {
      if (!['threadId', 'target', 'model', 'effort'].includes(field) || typeof value !== 'string' || !value || value.length > 512 || /\s/.test(value)) {
        throw this.host.refused(`${field}: expected a thread, target, provider/model or effort id`);
      }
    }
    const { from, to, stamp } = this.#read(source, target);
    const t = to.thread;
    const current = { threadId: target, providerId: t.providerId, model: t.model, effort: t.effort, speed: t.speed ?? null };
    if (model === undefined && effort === undefined) return { ...current, when: 'current' };
    if (from.turn?.status !== 'running') throw this.host.refused('threadId: request a model during a running turn');
    for (const { thread, turn, pinging } of [from, to]) {
      if (pinging || turn?.status === 'queued' || (turn?.status === 'running' && turn.execution?.operation === 'compact')) {
        throw this.host.refused('threadId: wait for a regular turn');
      }
      if (turn?.status === 'running' && turn.execution?.selectionVersion !== (thread.selectionVersion ?? 0)) {
        throw this.host.refused('threadId: wait for a successful turn on the current selection');
      }
    }
    const entry = this.host.catalog(t).models.find(m => model === undefined ? m.id === t.model : `${t.providerId}/${m.id}` === model);
    if (!entry || entry.legacy) throw this.host.refused('model: name an exact provider/model listed for this account (boite delegate models)');
    const level = effort ?? (entry.id === t.model ? t.effort : null);
    if (level !== null && !entry.effort?.levels.some(l => l.id === level)) throw this.host.refused('effort: expected a level listed for this model');
    const pick = { model: entry.id, effort: level, speed: tierOf(entry.speeds, t.speed) };
    this.host.validate(t, pick);
    const held = this.#pending.get(target);
    if (held && (held.source !== source || held.card)) throw this.host.refused('target: another model request is pending');
    // Only a valid replacement can displace our earlier request. Re-selecting the current pick withdraws it.
    if (held) this.#drop(held);
    if (pick.model === t.model && pick.effort === t.effort) return { ...current, when: 'unchanged' };
    this.#pending.set(target, { source, target, stamp, pick, sourceVersion: from.thread.selectionVersion ?? 0, targetVersion: t.selectionVersion ?? 0 });
    return { ...current, ...pick, when: 'turn-end' };
  }

  #drop(change: Change): void {
    this.#pending.delete(change.target);
    if (change.card) this.host.withdraw(change.source, change.card.id);
  }

  updated(thread: ThreadSummary): void {
    const { id, selectionVersion = 0 } = thread;
    if (thread.archived) return this.forget(id);
    for (const change of this.#pending.values()) {
      if ((change.source === id && change.sourceVersion !== selectionVersion)
        || (change.target === id && change.targetVersion !== selectionVersion)) this.#drop(change);
    }
  }

  forget(id: string): void {
    this.#grants.delete(id);
    for (const [target, grant] of this.#grants) {
      grant.sources.delete(id);
      if (!grant.sources.size) this.#grants.delete(target);
    }
    this.#cancel(id);
  }

  observeTurn(event: 'turn.started' | 'turn.finished', turn: Turn): void {
    // A ping is absent from the conversation stamp. Only its successful completion preserves a request.
    if (turn.execution?.operation === 'keepalive') {
      if (event === 'turn.finished' && turn.status !== 'done') this.#cancel(turn.threadId);
    } else if (event === 'turn.started') this.#cancel(turn.threadId);
  }

  #cancel(id: string): void {
    for (const change of this.#pending.values()) if (change.source === id || change.target === id) this.#drop(change);
  }

  finished(id: string): boolean {
    const targeted = this.#pending.has(id);
    for (const change of this.#pending.values()) {
      if (change.source === id || change.target === id) this.#advance(change);
    }
    return targeted;
  }

  answer(id: string, choice?: string): void {
    for (const change of this.#pending.values()) {
      if (change.card?.id !== id) continue;
      if (choice === 'once' || (choice === 'allow' && change.card.reusable)) {
        change.card.choice = choice;
        this.#advance(change);
      } else this.#pending.delete(change.target);
      return;
    }
  }

  #advance(change: Change): void {
    const { source, target, pick, card } = change;
    const choice = card?.choice;
    if (card && !choice) return;
    try {
      const { from, to, direct, stamp } = this.#read(source, target);
      if (stamp !== change.stamp) return this.#drop(change);
      if (from.pinging || to.pinging || from.turn?.status === 'running' || to.turn?.status === 'running') return;
      const t = to.thread;
      const { protocol, models } = this.host.catalog(t);
      const entry = models.find(m => m.id === pick.model && !m.legacy);
      if (!entry || tierOf(entry.speeds, t.speed) !== pick.speed
        || (pick.effort !== null && !entry.effort?.levels.some(level => level.id === pick.effort))) return this.#drop(change);
      this.host.validate(t, pick);
      const before = { accountId: t.accountId, protocol, model: t.model, effort: t.effort, speed: t.speed ?? null };
      const warm = switchResetsCache(t, before, { ...before, ...pick });
      const losesSpeed = !!t.speed && !pick.speed;
      const grant = this.#grants.get(target);
      const sources = grant?.targetVersion === change.targetVersion ? grant.sources : new Map<string, number>();
      const trusted = direct && sources.get(source) === change.sourceVersion;
      if (!choice && (!trusted || warm || losesSpeed)) {
        const reusable = direct && !warm && !losesSpeed;
        const options: QuestionOption[] = [{ id: 'refuse', label: 'Keep current settings' }, { id: 'once', label: 'Approve once' }];
        if (reusable) options.push({ id: 'allow', label: 'Allow future model and effort changes', description: 'Only for this agent and target, until you pick again or Boite restarts.' });
        const where = source === target ? 'this conversation' : t.title ? `“${t.title}” (${target})` : target;
        const oldEffort = t.effort ?? entry.effort?.default ?? 'default';
        const effortChange = t.effort === null && entry.effort?.default === pick.effort
          ? `Set effort to ${pick.effort} instead of following the model default in ${where} from the next turn?`
          : `Change effort from ${oldEffort} to ${pick.effort ?? 'default'} in ${where} from the next turn?`;
        const text = [
          t.model === pick.model ? effortChange
            : `Switch ${where} from ${label(t.providerId, before)} to ${label(t.providerId, pick)} from the next turn?`,
          warm ? 'The next turn may resend the entire conversation without its prompt cache.' : '',
          losesSpeed ? 'This model cannot keep the current speed.' : '',
        ].filter(Boolean).join(' ');
        change.card = { id: this.host.ask(source, text, options), warned: warm, reusable };
        return;
      }
      if (warm && !change.card?.warned) return this.#drop(change);
      this.#pending.delete(target);
      const version = (t.selectionVersion ?? 0) + 1;
      this.host.apply(t, pick);
      // An agent change preserves both approvals for this target. A manual selection breaks the version match.
      if (choice === 'allow') sources.set(source, change.sourceVersion);
      if (sources.has(target)) sources.set(target, version);
      if (sources.size) this.#grants.set(target, { targetVersion: version, sources });
    } catch (error) {
      this.#drop(change);
      this.host.dropped(source, error);
    }
  }
}
