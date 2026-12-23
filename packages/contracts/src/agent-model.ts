import { tierOf, type ModelInfo, type Protocol } from './providers';
import type { QuestionOption } from './questions';
import { switchResetsCache } from './switch-warning';
import type { ThreadSummary } from './threads';
import type { Turn } from './turns';

export interface AgentModelRequest {
  threadId: string;
  target?: string;
  /**
   * Exact provider/model from a catalog. A model of the target's current
   * provider stays on its account; another provider's runs on one of its
   * connected accounts the target's routes allow.
   */
  model?: string;
  /**
   * The account for another provider's model: required when that provider has
   * more than one connected account the target may use, never a silent pick.
   */
  account?: string;
  effort?: string;
  /**
   * A direct delegate switches without waiting for the turns to end: its
   * running turn stops and the same conversation goes on with a note on the
   * new model. An idle delegate switches at once.
   */
  now?: boolean;
}

interface Picked { model: string | null; effort: string | null; speed: string | null }
export interface AgentModelResult extends Picked {
  threadId: string;
  providerId: string;
  /** The account the pick runs on: the current one unless the change moves to another provider. */
  accountId: string;
  /**
   * `turn-end`: once the source's turn and any running target turn succeed,
   * or when `delegate resume` continues a stopped delegate. `now`: applied
   * already, or (`running`) once the target's stopped turn has ended.
   */
  when: 'current' | 'unchanged' | 'turn-end' | 'now';
  /** What the target's current turn runs on until a requested change applies; set while one runs. */
  running?: Picked;
  /** The owner was asked to approve the change in the source conversation. */
  asked?: boolean;
  /**
   * `now` on a target whose turn someone else asked to stop: the change waits
   * for that turn to end, and the stop stays final until `delegate resume`.
   */
  stopping?: boolean;
}

interface Snapshot {
  thread: ThreadSummary;
  turn: Turn | null;
  user: string | null;
  pinging: boolean;
  /** Its running turn was asked to stop. */
  stopping?: boolean;
}
/** A provider and one of its accounts. */
interface Route { providerId: string; accountId: string }
interface Catalog {
  protocol: Protocol;
  models: ModelInfo[];
  /** The account is billed per token (an API key): a switch onto it can spend money. */
  perToken?: boolean;
}
interface ModelHost {
  read(id: string): Snapshot;
  reachable(source: string, target: string): boolean;
  /** Installed provider ids, to split a provider/model. */
  providers(): string[];
  /** Connected accounts of `providerId` on which `thread` may run `model` (mochi routes and account grants). */
  accounts(thread: ThreadSummary, providerId: string, model: string): { id: string; label: string }[];
  catalog(route: Route): Catalog;
  /** Checks the pick on `route` as it would apply now: account signed in, catalog, input waiting, mochi routes. */
  validate(thread: ThreadSummary, pick: Picked, route: Route): void;
  /** Writes the selection; another account goes through the ordinary account switch (fresh session, context from the journal). */
  apply(thread: ThreadSummary, pick: Picked, route: Route): void;
  ask(source: string, text: string, options: QuestionOption[]): string;
  withdraw(source: string, id: string): void;
  refused(message: string): Error;
  dropped(source: string, error: unknown): void;
  /** Stops a delegate's running turn for a `now` change; its end calls `finished`. False when no stop went: a queued turn is left alone. */
  interrupt(target: string): boolean;
  /** Continues a delegate whose turn a `now` change stopped, on what it runs on now. */
  carryOn(source: string, target: string, switched: boolean): void;
}

interface Change {
  source: string;
  target: string;
  stamp: string;
  sourceVersion: number;
  targetVersion: number;
  pick: Picked;
  /** Where the pick runs, and the account the target was on when asked. */
  route: Route & { label: string; from: string };
  card?: { id: string; warned: boolean; reusable: boolean; choice?: 'once' | 'allow' };
  /** The target's task turn when asked: a stop that ends it keeps the change for a resume. */
  targetTurn?: string;
  /** `now`: applies without waiting for the source; `interrupted` once the target's turn was asked to stop. */
  now?: { interrupted: boolean };
  /** A `delegate resume` held for this change: sent once it applies or is dropped. */
  resume?: () => void;
}

// A steering message can join the same turn without moving the selection revision.
function stamp({ thread, turn, user }: Snapshot): unknown[] {
  // Only a successful completion preserves a running turn's stamp. An earlier failure may already be idle.
  const status = turn?.status === 'running' ? 'done' : turn?.status;
  return [thread.id, thread.projectId, thread.parentThreadId, thread.accountId, thread.selectionVersion ?? 0, turn?.id, status, user];
}

/** What applying a change needs: `ask` when the owner must approve it first. */
interface Approval {
  before: { accountId: string; protocol: Protocol } & Picked;
  warm: boolean;
  losesSpeed: boolean;
  sources: Map<string, number>;
  /** Another account (so another provider or login): a fresh session, usage counted there. */
  crossing: boolean;
  ask: boolean;
}

function label(provider: string, pick: Picked): string {
  return `${provider}/${pick.model ?? 'default'} (${pick.effort ?? 'default'} effort${pick.speed ? ', ' + pick.speed : ''})`;
}

/** Whether `entry` of `providerId` is the model the thread is on: the one older model a request may name. */
function holds(t: ThreadSummary, providerId: string, entry: ModelInfo): boolean {
  return entry.id === t.model && providerId === t.providerId;
}

/** One pending choice per target. Nothing here survives a core restart. All host calls are synchronous. */
export class AgentModelRequests {
  readonly #pending = new Map<string, Change>();
  readonly #grants = new Map<string, { targetVersion: number; sources: Map<string, number> }>();
  /** Dropped `now` changes whose stopped turn has not ended yet: their continuation goes when it does. */
  readonly #orphans = new Map<string, Change>();

  constructor(private readonly host: ModelHost) {}

  #read(source: string, target: string) {
    const from = this.host.read(source);
    const to = source === target ? from : this.host.read(target);
    const direct = source === target || to.thread.parentThreadId === source;
    if (!direct && !this.host.reachable(source, target)) throw this.host.refused('target: expected a reachable local thread');
    const sourceStamp = JSON.stringify([stamp(from)]).slice(0, -1);
    return { from, to, direct, sourceStamp, stamp: JSON.stringify([stamp(from), stamp(to)]) };
  }

  request(params: AgentModelRequest): AgentModelResult {
    const { threadId: source, target = source, model, effort, account, now = false } = params;
    for (const [field, value] of Object.entries(params)) {
      if (field === 'now' && typeof value === 'boolean') continue;
      if (!['threadId', 'target', 'model', 'effort', 'account'].includes(field) || typeof value !== 'string' || !value || value.length > 512 || /\s/.test(value)) {
        throw this.host.refused(`${field}: expected a thread, target, provider/model, effort or account id`);
      }
    }
    const { from, to, direct, stamp } = this.#read(source, target);
    const t = to.thread;
    const current = { threadId: target, providerId: t.providerId, accountId: t.accountId, model: t.model, effort: t.effort, speed: t.speed ?? null };
    const running = to.turn?.status === 'running' && !to.stopping ? { running: { model: t.model, effort: t.effort, speed: t.speed ?? null } } : {};
    if (model === undefined && account !== undefined) throw this.host.refused('account: name the provider/model to run on that account');
    if (model === undefined && effort === undefined) {
      if (now) throw this.host.refused('now: name the model or effort to switch to');
      return { ...current, when: 'current' };
    }
    if (now && (source === target || !direct)) throw this.host.refused('now: expected a direct delegate of this thread as the target; for this thread or another, the change waits for the turns to end');
    if (from.turn?.status !== 'running') throw this.host.refused('threadId: request a model during a running turn');
    if (from.stopping) throw this.host.refused('threadId: this turn is stopping; ask again in the next one');
    for (const { thread, turn, pinging } of [from, to]) {
      const busy = pinging ? 'a cache keepalive ping is running' : turn?.status === 'queued' ? 'a turn is queued'
        : turn?.status === 'running' && turn.execution?.operation === 'compact' ? 'a compaction is running' : null;
      if (busy) throw this.host.refused(`threadId: wait for a regular turn (${thread.id}: ${busy}); ask again once it ends`);
      if (turn?.status === 'running' && turn.execution?.selectionVersion !== (thread.selectionVersion ?? 0)) {
        throw this.host.refused('threadId: wait for a successful turn on the current selection');
      }
    }
    const route = this.#route(t, model, account);
    const crossing = route.accountId !== t.accountId;
    const entry = this.host.catalog(route).models.find(m => model === undefined ? m.id === t.model : `${route.providerId}/${m.id}` === model);
    if (!entry || (entry.legacy && !holds(t, route.providerId, entry))) throw this.host.refused('model: name an exact provider/model listed for a connected account (boite delegate models)');
    const level = effort ?? (entry.id === t.model && !crossing ? t.effort : null);
    if (level !== null && !entry.effort?.levels.some(l => l.id === level)) throw this.host.refused('effort: expected a level listed for this model');
    const pick = { model: entry.id, effort: level, speed: tierOf(entry.speeds, t.speed) };
    this.host.validate(t, pick, route);
    const held = this.#pending.get(target);
    if (held && (held.source !== source || held.card)) throw this.host.refused('target: another model request is pending');
    // Only a valid replacement can displace our earlier request. Re-selecting the current pick withdraws it.
    if (held) this.#drop(held);
    if (!crossing && pick.model === t.model && pick.effort === t.effort) return { ...current, when: 'unchanged' };
    const change: Change = {
      source, target, stamp, pick, route: { ...route, from: t.accountId }, sourceVersion: from.thread.selectionVersion ?? 0, targetVersion: t.selectionVersion ?? 0,
      ...(to.turn ? { targetTurn: to.turn.id } : {}), ...(now ? { now: { interrupted: false } } : {}),
    };
    this.#pending.set(target, change);
    const picked = { ...pick, providerId: route.providerId, accountId: route.accountId };
    if (!now) return { ...current, ...running, ...picked, when: 'turn-end' };
    // A turn an earlier dropped switch is still stopping: this change continues it instead.
    if (this.#orphans.delete(target)) change.now = { interrupted: true };
    this.#settle(change);
    const after = this.host.read(target);
    const applied = after.thread.accountId === route.accountId && after.thread.model === pick.model && after.thread.effort === pick.effort;
    const waiting = this.#pending.get(target) === change;
    if (!applied && !waiting) throw this.host.refused('model: the switch could not apply; boite thread model --thread <id> shows the current model');
    return {
      ...current, ...picked, when: 'now', ...(applied ? {} : running), ...(change.card && waiting ? { asked: true } : {}),
      ...(!applied && after.stopping && !change.now?.interrupted ? { stopping: true } : {}),
    };
  }

  /**
   * The provider and account a request names. The current provider keeps the
   * thread's account; another needs exactly one connected account the routes
   * allow, or the one `account` names: never a guess among several.
   */
  #route(t: ThreadSummary, model: string | undefined, account: string | undefined): Route & { label: string } {
    const own = { providerId: t.providerId, accountId: t.accountId, label: '' };
    if (model === undefined || model.startsWith(`${t.providerId}/`)) {
      if (account !== undefined && account !== t.accountId) {
        throw this.host.refused(`account: models of ${t.providerId} stay on this thread's account ${t.accountId}; omit account`);
      }
      return own;
    }
    const providerId = this.host.providers().filter(id => model.startsWith(`${id}/`)).sort((a, b) => b.length - a.length)[0];
    if (providerId === undefined) throw this.host.refused('model: name an exact provider/model listed for a connected account (boite delegate models)');
    const usable = this.host.accounts(t, providerId, model.slice(providerId.length + 1));
    const ids = usable.map(a => a.id).join(', ') || 'none';
    if (account !== undefined) {
      const named = usable.find(a => a.id === account);
      if (!named) throw this.host.refused(`account: expected a connected ${providerId} account this thread may use: ${ids}`);
      return { providerId, accountId: named.id, label: named.label };
    }
    if (usable.length !== 1) {
      throw this.host.refused(usable.length ? `account: ${providerId} has ${usable.length} connected accounts this thread may use; name one: ${ids}`
        : `account: ${providerId} has no connected account this thread may use`);
    }
    return { providerId, accountId: usable[0]!.id, label: usable[0]!.label };
  }

  /** `deliver`: a held resume or a stopped `now` turn still goes on, on what the target runs on then. */
  #drop(change: Change, deliver = true): void {
    if (this.#pending.get(change.target) === change) this.#pending.delete(change.target);
    if (change.card && !change.card.choice) this.host.withdraw(change.source, change.card.id);
    if (!deliver) return;
    // The turn this change stopped still ends: its continuation waits for `finished`.
    if (change.now?.interrupted && this.#running(change.target)) {
      this.#orphans.set(change.target, change);
      return;
    }
    this.#release(change, false);
  }

  #running(target: string): boolean {
    try { return this.host.read(target).turn?.status === 'running'; } catch { return false; }
  }

  #release(change: Change, switched: boolean): void {
    const { resume, now } = change;
    change.resume = undefined;
    change.now = undefined;
    try {
      resume?.();
      if (now?.interrupted) this.host.carryOn(change.source, change.target, switched);
    } catch (error) { this.host.dropped(change.source, error); }
  }

  /**
   * `delegate resume` is about to continue a stopped delegate: a change waiting
   * for it applies first, and `send` goes once it is applied, declined or
   * dropped. False when no change waits, and the caller sends at once.
   */
  /** An owner's or parent's Stop of the target: a `delegate resume` held for its change no longer goes. */
  stopped(target: string): void {
    const change = this.#pending.get(target);
    if (change) change.resume = undefined;
    this.#orphans.delete(target);
  }

  resuming(target: string, send: () => void): boolean {
    const change = this.#pending.get(target);
    if (!change) return false;
    change.resume = send;
    this.#settle(change);
    return true;
  }

  updated(thread: ThreadSummary): void {
    const { id, selectionVersion = 0 } = thread;
    if (thread.archived) return this.forget(id);
    for (const change of [...this.#pending.values()]) {
      if ((change.source === id && change.sourceVersion !== selectionVersion)
        || (change.target === id && change.targetVersion !== selectionVersion)) this.#drop(change);
    }
  }

  forget(id: string): void {
    this.#grants.delete(id);
    for (const [target, change] of this.#orphans) if (change.source === id || target === id) this.#orphans.delete(target);
    for (const [target, grant] of this.#grants) {
      grant.sources.delete(id);
      if (!grant.sources.size) this.#grants.delete(target);
    }
    for (const change of [...this.#pending.values()]) if (change.source === id || change.target === id) this.#drop(change, false);
  }

  observeTurn(event: 'turn.started' | 'turn.finished', turn: Turn): void {
    // A ping is absent from the conversation stamp. Only its successful completion preserves a request.
    if (turn.execution?.operation === 'keepalive') {
      if (event === 'turn.finished' && turn.status !== 'done') this.#cancel(turn.threadId);
    } else if (event === 'turn.started') this.#cancel(turn.threadId, true);
  }

  /**
   * A `now` change or one kept for a resume outlives its source's next turn,
   * and a turn its target starts otherwise goes on without it.
   */
  #cancel(id: string, started = false): void {
    for (const change of [...this.#pending.values()]) {
      if (change.target === id) this.#drop(change, !started);
      else if (change.source === id && !(started && change.now)) this.#drop(change);
    }
  }

  finished(id: string): boolean {
    const targeted = this.#pending.has(id);
    const orphan = this.#orphans.get(id);
    const own = this.#pending.get(id);
    // A request filed while a dropped switch's stop was ending owns that delegate's continuation.
    if (orphan && own?.source === orphan.source) {
      this.#orphans.delete(id);
      own.now = { interrupted: true };
    }
    for (const change of [...this.#pending.values()]) {
      if (change.source === id || change.target === id) this.#advance(change);
    }
    const left = this.#orphans.get(id);
    if (left) {
      this.#orphans.delete(id);
      this.#release(left, false);
    }
    return targeted;
  }

  answer(id: string, choice?: string): void {
    for (const change of this.#pending.values()) {
      if (change.card?.id !== id) continue;
      if (choice === 'once' || (choice === 'allow' && change.card.reusable)) {
        change.card.choice = choice;
        this.#advance(change);
      } else {
        // Answered: nothing to withdraw. A turn its switch stopped still goes on once it ends.
        change.card = undefined;
        this.#drop(change);
      }
      return;
    }
  }

  /** The approval a change needs before it applies, or null when it may apply. */
  #approval(change: Change, direct: boolean, t: ThreadSummary, protocol: Protocol): Approval {
    const { source, target, pick, route } = change;
    const crossing = route.accountId !== t.accountId;
    const from = crossing ? this.host.catalog({ providerId: t.providerId, accountId: t.accountId }).protocol : protocol;
    const before = { accountId: t.accountId, protocol: from, model: t.model, effort: t.effort, speed: t.speed ?? null };
    const warm = switchResetsCache(t, before, { ...before, ...pick, accountId: route.accountId, protocol });
    const losesSpeed = !!t.speed && !pick.speed;
    const grant = this.#grants.get(target);
    const sources = grant?.targetVersion === change.targetVersion ? grant.sources : new Map<string, number>();
    const trusted = direct && sources.get(source) === change.sourceVersion;
    // Another account always asks: a fresh session, and usage or money counted there.
    const ask = !change.card?.choice && (!trusted || warm || losesSpeed || crossing);
    return { before, warm, losesSpeed, sources, crossing, ask };
  }

  #ask(change: Change, direct: boolean, t: ThreadSummary, found: { entry: ModelInfo; perToken?: boolean }, approval: Approval): void {
    if (change.card) return;
    const { source, target, pick, route } = change;
    const { entry } = found;
    const { before, warm, losesSpeed, crossing } = approval;
    const reusable = direct && !warm && !losesSpeed && !crossing;
    const options: QuestionOption[] = [{ id: 'refuse', label: 'Keep current settings' }, { id: 'once', label: 'Approve once' }];
    if (reusable) options.push({ id: 'allow', label: 'Allow future model and effort changes', description: 'Only for this agent and target, until you pick again or Boite restarts.' });
    const where = source === target ? 'this conversation' : t.title ? `“${t.title}” (${target})` : target;
    const live = this.host.read(target);
    const running = live.turn?.status === 'running';
    const when = change.now?.interrupted === false && running && !live.stopping ? 'now, stopping its running turn and continuing it on the new model'
      : (change.now || change.resume) && running && live.stopping ? 'once its stopping turn ends'
        : change.now || change.resume ? 'now' : 'from the next turn';
    const held = change.now?.interrupted && !live.stopping ? 'Its turn already stopped for this switch and goes on once you answer.' : '';
    const oldEffort = t.effort ?? entry.effort?.default ?? 'default';
    const effortChange = t.effort === null && entry.effort?.default === pick.effort
      ? `Set effort to ${pick.effort} instead of following the model default in ${where} ${when}?`
      : `Change effort from ${oldEffort} to ${pick.effort ?? 'default'} in ${where} ${when}?`;
    const account = route.label ? `“${route.label}” (${route.accountId})` : route.accountId;
    const text = [
      t.model === pick.model && !crossing ? effortChange
        : `Switch ${where} from ${label(t.providerId, before)} to ${label(route.providerId, pick)}${crossing ? ` on account ${account}` : ''} ${when}?`,
      held,
      crossing ? 'A new session starts on that account with context from this conversation, and its usage counts there.' : '',
      crossing && found.perToken ? 'That account is billed per token.' : '',
      warm ? 'The next turn may resend the entire conversation without its prompt cache.' : '',
      losesSpeed ? 'This model cannot keep the current speed.' : '',
    ].filter(Boolean).join(' ');
    change.card = { id: this.host.ask(source, text, options), warned: warm, reusable };
  }

  #apply(change: Change, t: ThreadSummary, approval: Approval): void {
    const { source, target, pick } = change;
    const choice = change.card?.choice;
    if (this.#pending.get(target) === change) this.#pending.delete(target);
    const version = (t.selectionVersion ?? 0) + 1;
    this.host.apply(t, pick, change.route);
    // An approval of every future change was given for the account the target leaves: on the new one, each agent asks again.
    if (approval.crossing) {
      this.#grants.delete(target);
      return;
    }
    // Any other agent change preserves both approvals for this target. A manual selection breaks the version match.
    const { sources } = approval;
    if (choice === 'allow') sources.set(source, change.sourceVersion);
    if (sources.has(target)) sources.set(target, version);
    if (sources.size) this.#grants.set(target, { targetVersion: version, sources });
  }

  /** The pick as the target's catalog lists it now, or null when it no longer fits. */
  #entry(change: Change, t: ThreadSummary): { entry: ModelInfo; protocol: Protocol; perToken?: boolean } | null {
    const { pick, route } = change;
    // The target left the account it was asked on: the request was for that one.
    if (t.accountId !== route.from) return null;
    const { protocol, models, perToken } = this.host.catalog(route);
    const entry = models.find(m => m.id === pick.model && (!m.legacy || holds(t, route.providerId, m)));
    if (!entry || tierOf(entry.speeds, t.speed) !== pick.speed
      || (pick.effort !== null && !entry.effort?.levels.some(level => level.id === pick.effort))) return null;
    return { entry, protocol, perToken };
  }

  /**
   * A change that does not wait for the source: a `now` change, one whose
   * delegate stopped after the request, or one a resume waits for. Approval
   * comes first, then a running delegate's turn is stopped, and the change
   * applies once the delegate is idle.
   */
  #settle(change: Change): void {
    try {
      const { to, direct } = this.#read(change.source, change.target);
      const t = to.thread;
      if (to.pinging) return;
      const found = this.#entry(change, t);
      if (!found) return this.#drop(change);
      this.host.validate(t, change.pick, change.route);
      const approval = this.#approval(change, direct, t, found.protocol);
      if (approval.ask) return this.#ask(change, direct, t, found, approval);
      // A queued turn carries someone's input: it runs, and the change waits for it.
      if (to.turn?.status === 'queued') return;
      if (to.turn?.status === 'running') {
        // A turn someone else is stopping stays theirs: the change waits for its end.
        if (change.now && !change.now.interrupted && !to.stopping) {
          change.now.interrupted = this.host.interrupt(change.target);
        }
        return;
      }
      if (approval.warm && !change.card?.warned) return this.#drop(change);
      this.#apply(change, t, approval);
      this.#release(change, true);
    } catch (error) {
      this.#drop(change);
      this.host.dropped(change.source, error);
    }
  }

  #advance(change: Change): void {
    if (change.now || change.resume) return this.#settle(change);
    const { source, target, pick } = change;
    const choice = change.card?.choice;
    if (change.card && !choice) return;
    try {
      const { from, to, direct, stamp, sourceStamp } = this.#read(source, target);
      if (stamp !== change.stamp) {
        // A delegate stopped or failed after the request: the change waits for its resume instead of the next turn.
        const stopped = direct && source !== target && to.turn?.id === change.targetTurn && (to.turn?.status === 'stopped' || to.turn?.status === 'error');
        if (!stopped || sourceStamp !== change.stamp.slice(0, sourceStamp.length)) return this.#drop(change);
        change.stamp = stamp;
        change.now = { interrupted: false };
        return this.#settle(change);
      }
      if (from.pinging || to.pinging || from.turn?.status === 'running' || to.turn?.status === 'running') return;
      const t = to.thread;
      const found = this.#entry(change, t);
      if (!found) return this.#drop(change);
      this.host.validate(t, pick, change.route);
      const approval = this.#approval(change, direct, t, found.protocol);
      if (!choice && approval.ask) return this.#ask(change, direct, t, found, approval);
      if (approval.warm && !change.card?.warned) return this.#drop(change);
      this.#apply(change, t, approval);
    } catch (error) {
      this.#drop(change);
      this.host.dropped(source, error);
    }
  }
}
