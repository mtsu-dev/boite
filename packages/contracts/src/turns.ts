import type { ThreadId, Timestamp, TurnId } from './ids';
import type { Attachment, Message, PreviewReference } from './messages';
import type { ThreadStatus, ThreadSummary } from './threads';
import type { AgentTotals, Usage } from './usage';

export type TurnStatus = 'queued' | 'running' | 'done' | 'stopped' | 'error';

export interface ThreadRecovery {
  turnId: TurnId;
  kind: 'usage-limit' | 'interrupted';
  resetsAt?: Timestamp | null;
  detail?: string;
}

/** Execution target frozen at admission; permissionMode follows the user's live selection. */
export type TurnExecution = Pick<ThreadSummary,
  'providerId' | 'accountId' | 'model' | 'effort' | 'speed' | 'permissionMode' | 'sessionId' | 'sessionResumeAt'
> & {
  sessionGeneration: number;
  selectionVersion: number;
  /** A server-owned queued prompt keeps its captured effort and speed while the next picker changes. */
  frozenSelection?: true;
  /** The live native session acknowledged cancellation for queued input. A later load may predate it. */
  queuedInputSession?: string;
  /** The turn ended after a queued-input cancellation without a native receipt. */
  queuedInputInterrupted?: true;
  /** The original user turn whose request the resume note already includes. */
  resumeSourceTurnId?: TurnId;
  /** One attempt to tell the agent which background jobs its previous CLI lost. */
  backgroundRecovery?: true;
  /**
   * A resume's: the user turn whose request it carries, on any provider. A
   * later resume or handoff of this turn, whose note may hold none of that
   * request's attachments since a fresh session read them from history, finds
   * them there (`ThreadHandoff.continuation`). Unlike `resumeSourceTurnId`,
   * it moves no ACP cutoff and stops no carry of stopped input.
   */
  requestTurnId?: TurnId;
  /**
   * The model the agent runs this turn when it is not `model`, the selection
   * the turn keeps: a usage limit resume of Codex left to its own model runs
   * the model its quota check read from Codex's configuration. Quota readings
   * and the driver use this one; the divider, a mochi's policy and the plans
   * that guard the selection use `model`.
   */
  effectiveModel?: string;
  /**
   * A usage limit resume, or a restart's continuation of one: what a later
   * restart continues on another selection checks that selection's quota
   * first (`threads/handoff-admission.ts`), whatever model it ran.
   */
  quotaResume?: true;
  /**
   * `reset`: a usage limit resume admitted, with no quota read, on the reset
   * its provider reported, on the selection that hit the limit (or a
   * restart's continuation of one on that same selection). Its launch guard
   * keeps that basis across a queue wait or a restart, where a provider with
   * no quota reader could confirm no room; a switch's admission reads. It
   * holds only on the route recorded with it (`quotaRoute`).
   */
  quotaBasis?: 'reset';
  /**
   * The route a usage limit resume was admitted for, anchored when its plan
   * was made: `native`, or a gateway's kind and origin, never a credential.
   * Another route reads the room before it goes.
   */
  quotaRoute?: string;
  /**
   * The route the turn's last attempt launched on, recorded at the launch
   * boundary as `quotaRoute` names one (`native`, or a gateway's kind and API
   * address, never a credential). The reset of a usage limit it hit is that
   * route's; a turn from an older core has none.
   */
  launchRoute?: string;
  /**
   * `background`: the agent resumed on its own after background work it
   * started finished; the turn carries no prompt of the user's.
   * `resume`: the core restarted over a running turn and opened this one so
   * the agent carries on (`docs/internals/restart-handoff.md`).
   * `pull-request`: a pull request the agent watches needs a look; the turn
   * carries what changed (`threads.watchPullRequest`).
   * `keepalive`: a minimal turn the core sent so the prompt cache stays warm
   * while the thread waits on its agents (`cacheKeepalive`); always `automatic`.
   * `routine`: a persistent agent's routine came due; the prompt is the
   * routine's, the opening message reads `Routine · <name>`.
   * `event`: the core woke a persistent agent: something happened on its desk
   * or in its projects, it was just created, or its instructions changed.
   */
  operation?: 'compact' | 'coordination' | 'delegation' | 'background' | 'resume' | 'pull-request' | 'keepalive' | 'routine' | 'event';
  /** The command that triggered this routine failed, even if the wake itself succeeds. */
  checkFailed?: true;
  /** This wake left news in the conversation, but its notification waits for the morning brief. */
  deferNotification?: true;
  /** A workflow summary committed with its delivery record. Its unsent turn survives a restart. */
  workflowSummary?: true;
  /** A `compact` the core opened by the `autoCompact` setting, or a `keepalive`: not one the user asked for. */
  automatic?: true;
  /**
   * Another agent's message that found the thread at rest: no turn under way, no
   * background work, no pull request whose checks it waits on, no delegated agent
   * or workflow at work. It starts a request of its own (`continuesRequest`). Set at
   * admission, since what the thread was doing then is not in its turns.
   */
  opensRequest?: true;
  /**
   * Older cores switched accounts at admission after sign-out or removal.
   * Keep the reason for the divider on those turns (`TurnSwitch.reason`).
   */
  accountLeft?: 'signed-out' | 'removed';
  /**
   * The effort and speed the turn started on, kept once a change reached it
   * while it ran (`docs/internals/model-switching.md`): what the transcript
   * said last, so the next turn's divider starts from it.
   */
  startedOn?: { effort: string | null; speed: string | null };
};

/** One side of a change of selection, as the transcript states it. */
export type SwitchSide = Pick<ThreadSummary, 'providerId' | 'accountId' | 'model' | 'effort'> & {
  speed: string | null;
  /** The account's label when the turn started: the account may be gone since, and a paired device reads no account. */
  account: string;
};

/**
 * What a new native session was handed of the conversation
 * (`docs/internals/model-switching.md#context-transfer`). `fresh`: a session
 * that starts on the journal's bounded excerpts. `resumed`: the session the
 * thread had left on this account, given only the exchanges it missed.
 */
export interface SwitchHandover {
  session: 'fresh' | 'resumed';
  /** Messages carried whole. */
  full: number;
  /** Messages carried with their middle or their tool output cut. */
  cut: number;
  /** Messages left out between the opening and the recent exchanges. */
  omitted: number;
  /** Characters of history put before the request. */
  chars: number;
}

/**
 * The turn started on another model, effort, speed, account or agent than the
 * transcript last stated: the previous turn that started, a cache ping aside.
 * A client draws it as a divider above the turn's first message. It lives on
 * the turn, so it is no message and no agent ever reads it.
 */
export interface TurnSwitch {
  from: SwitchSide;
  to: SwitchSide;
  /** Why the core made the change by itself; absent when the user picked it. */
  reason?: 'signed-out' | 'removed';
  /** Set when the change needed a new native session, once the prompt is built. */
  handover?: SwitchHandover;
}

/** What the transcript states of a turn's selection: its execution, at the effort and speed it started on. */
export function statedSelection(execution: TurnExecution): Pick<SwitchSide, 'providerId' | 'accountId' | 'model' | 'effort' | 'speed'> {
  return {
    providerId: execution.providerId, accountId: execution.accountId, model: execution.model,
    effort: execution.startedOn ? execution.startedOn.effort : execution.effort,
    speed: (execution.startedOn ? execution.startedOn.speed : execution.speed) ?? null,
  };
}

/** The model a turn ran, for its quota and price: its `effectiveModel` when it ran one, else its selection's. */
export function ranModel(turn: Pick<Turn, 'execution'>): string | null {
  return turn.execution ? turn.execution.effectiveModel ?? turn.execution.model : null;
}

/** Whether two selections read differently in the transcript. */
export function selectionDiffers(a: Pick<SwitchSide, 'providerId' | 'accountId' | 'model' | 'effort' | 'speed'>, b: Pick<SwitchSide, 'providerId' | 'accountId' | 'model' | 'effort'> & { speed?: string | null }): boolean {
  return a.providerId !== b.providerId || a.accountId !== b.accountId || a.model !== b.model || a.effort !== b.effort || (a.speed ?? null) !== (b.speed ?? null);
}

export interface Turn {
  id: TurnId;
  threadId: ThreadId;
  status: TurnStatus;
  queuedAt: Timestamp;
  startedAt: Timestamp | null;
  finishedAt: Timestamp | null;
  usage: Usage | null;
  error: string | null;
  /** An unsent prompt retained across an unexpected restart, awaiting an explicit decision. */
  queueHold?: { reason: 'core-restarted'; since: Timestamp } | null;
  /** Absent only for turns saved before execution snapshots were introduced. */
  execution?: TurnExecution;
  /**
   * Where the agent's native transcript stood when this turn ended: the
   * session it ran on and the id of the last entry it wrote there (Claude: the
   * uuid of the last main-chain message). What `threads.rewind` and
   * `threads.fork` resume at. Absent on drivers that report none and on turns
   * finished before it was recorded.
   */
  checkpoint?: { sessionId: string; entry: string } | null;
  /**
   * The agent's own running totals when this turn ended, for an agent that
   * saves them with its session and restores them on resume (Claude: the
   * result's `total_cost_usd` and the tokens of its `modelUsage`). The next
   * process that resumes the session starts from the last of them, not from
   * the sum of the session's turns. Absent on other drivers and on turns
   * finished before it was recorded.
   */
  agentTotals?: AgentTotals | null;
  /**
   * Whether a turn a persistent agent began by itself (`beganByItself`) had
   * nothing for the user: its last words said so, `[quiet] <what it checked>`,
   * and nothing in it failed, asked or was found (`wakeAnswer`). It leaves the
   * thread read, sends no notification and starts no memory pass; clients fold
   * it to one line. False: its last words said so, but the core found something
   * in it for the user, so it shows. Absent: they did not say so, or it ended
   * before this was recorded for its kind of turn, and clients read its words.
   */
  quiet?: boolean;
  /** The selection changed before this turn: the divider above it (`TurnSwitch`). */
  switched?: TurnSwitch;
  /**
   * How long, in ms, this turn stood on the user's answer (a permission, a
   * blocking question or a secret): time the agent did not work. A running
   * turn counts the waits it closed; the one still open is added when the
   * turn ends. Absent when it never waited, and on turns finished before it
   * was recorded.
   */
  waited?: number;
}

/**
 * Whether Boite opened this turn itself to carry on the user's last request:
 * background work it left finished, a delegated agent or another agent wrote
 * back, a pull request it watches changed, the core resumed after a restart,
 * or the context was compacted on its own. The user's message, not this turn, is where the request started.
 * Another agent's message that found the thread at rest (`opensRequest`) carries
 * nothing on: the user's last message may be a day old, and that time is not this
 * work's. `journal/request-since.ts` reads the same rule in SQL.
 */
export function continuesRequest(turn: Pick<Turn, 'execution'>): boolean {
  const execution = turn.execution;
  if (!execution || execution.opensRequest) return false;
  const operation = execution.operation;
  return operation === 'background' || operation === 'delegation' || operation === 'coordination' || operation === 'resume' || operation === 'pull-request' || execution.automatic === true;
}

/** Queue order: `queuedAt`, then id, so every client and the core agree on a tie. */
export function queueOrder(a: Pick<Turn, 'id' | 'queuedAt'>, b: Pick<Turn, 'id' | 'queuedAt'>): number {
  return a.queuedAt - b.queuedAt || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}

/**
 * When the request each turn belongs to started: the start of the last turn
 * that opened one, the user's or another agent's on a thread at rest, carried
 * through the turns Boite opened after it (`continuesRequest`). Turns are ordered by `queuedAt`, then by id for the
 * same millisecond, whatever order the list holds them in. A turn that never started maps to null and moves
 * nothing: a prompt still queued, or cancelled before it ran, has no start to
 * count from. When the user's turn is not in the list, a page not loaded yet,
 * the earliest start of the loaded continuation stands in.
 */
export function requestStarts(turns: readonly Pick<Turn, 'id' | 'queuedAt' | 'startedAt' | 'execution'>[]): Map<TurnId, Timestamp | null> {
  const starts = new Map<TurnId, Timestamp | null>();
  let since: Timestamp | null = null;
  for (const turn of [...turns].sort(queueOrder)) {
    if (turn.startedAt === null) {
      starts.set(turn.id, null);
      continue;
    }
    if (!continuesRequest(turn) || since === null) since = turn.startedAt;
    starts.set(turn.id, since);
  }
  return starts;
}

/**
 * How long the request each turn belongs to had worked before that turn
 * started, in ms: the turns of the request (`requestStarts`) that ran before
 * it, and the time between two of them while the agent's own work went on,
 * background work it left or an agent it delegated to. Waiting on a pull
 * request's watch, another owner's agent, a restart or a compaction counts
 * nothing: a review that lands the next morning did not make the request
 * work all night. Nor does a turn's own wait on the user (`Turn.waited`).
 * A cache ping is skipped: the wait for a delegated agent
 * runs on across it. A turn that opens a request, or never started, maps to 0.
 */
export function requestWork(turns: readonly Pick<Turn, 'id' | 'queuedAt' | 'startedAt' | 'finishedAt' | 'execution' | 'waited'>[]): Map<TurnId, number> {
  const work = new Map<TurnId, number>();
  let prior = 0;
  let last: Pick<Turn, 'startedAt' | 'finishedAt' | 'waited'> | null = null;
  for (const turn of [...turns].sort(queueOrder)) {
    // A cache ping is its own: it neither ends the request nor breaks a wait across it.
    if (turn.startedAt === null || turn.execution?.operation === 'keepalive') {
      work.set(turn.id, 0);
      continue;
    }
    if (!continuesRequest(turn) || last === null) prior = 0;
    else {
      const ended = Math.min(last.finishedAt ?? turn.startedAt, turn.startedAt);
      const operation = turn.execution?.operation;
      const ownWork = operation === 'background' || operation === 'delegation';
      prior += Math.max(0, ended - last.startedAt! - (last.waited ?? 0)) + (ownWork ? Math.max(0, turn.startedAt - ended) : 0);
    }
    work.set(turn.id, prior);
    last = turn;
  }
  return work;
}

/** The thread statuses that mean one of its turns is still under way. */
export const ACTIVE_THREAD_STATUSES: readonly ThreadStatus[] = ['queued', 'running', 'waiting'];

/** A thread status that means one of its turns is still under way. */
export function threadActive(status: ThreadStatus): boolean {
  return ACTIVE_THREAD_STATUSES.includes(status);
}

/** The whole of an answer that has nothing for the user: one line behind its mark, in Markdown or not. */
const QUIET_LINE = /^[ \t>*_`]*\[quiet\][*_`]*[ \t:]*(.*)$/i;

/** From this length on, what an agent wrote is something to read, not a word on its next step. */
const CONTENT_CHARS = 400;
/** So is a text that lays something out: a heading, a list, a quote, a table, a code block, a picture; or a find of a persistent agent. */
const LAID_OUT = /^[ \t]*(?:#{1,6}[ \t]|[-*+][ \t]|\d+[.)][ \t]|>|`{3}|~{3}|\||!\[)|\[spotted\]/im;

/** Whether a text an agent wrote before the last one of its turn is a message of its own, which nothing may fold away. */
export function isMessageOnTheWay(text: string): boolean {
  return text.length >= CONTENT_CHARS || LAID_OUT.test(text);
}

/**
 * What an answer says it checked when it has nothing for the user: the words
 * behind its `[quiet]` mark, empty when the mark is bare, null when the answer
 * is anything but that one short line. A report that ends on the mark, or that
 * goes on under it, is still a report.
 */
export function quietWakeReason(text: string): string | null {
  const line = text.trim();
  if (line.length >= CONTENT_CHARS || /\[spotted\]/i.test(line)) return null;
  return QUIET_LINE.exec(line)?.[1]!.replace(/[\s:*_`]+$/, '') ?? null;
}

/**
 * Whether nobody asked a persistent agent for this turn: a routine, news, or
 * the words of another agent woke it. One that resumes a cut turn may owe the
 * user its answer.
 */
export function beganByItself(turn: Pick<Turn, 'execution'>): boolean {
  switch (turn.execution?.operation) {
    case 'routine': case 'event': case 'coordination': case 'delegation': case 'pull-request': case 'background': return true;
    default: return false;
  }
}

/** Both a wake and a routine running apart must surface failures, findings and cards. A step that failed is not one: the agent went on past it, or its answer says what broke. */
export function wakeAlert(message: Message): boolean {
  return message.state === 'error' || message.parts.some(part => {
    switch (part.type) {
      case 'text':
        return !!part.backgroundLost || part.proofSource?.status === 'error'
          || (message.role === 'assistant' && /\[spotted\]/i.test(part.text));
      case 'tool':
        return !!part.userRun;
      case 'thinking':
      case 'compaction':
        return false;
      default:
        return true;
    }
  });
}

/** What a turn an agent began by itself came to. Its last words decide, unless it wrote a message on its way (`isMessageOnTheWay`): the short sentences before them were how it worked. */
export function wakeAnswer(messages: Iterable<Message>): { kind: 'attention' | 'news' | 'empty' } | { kind: 'quiet'; reason: string } {
  let answer = '';
  let told = false;
  let opened = false;
  for (const message of messages) {
    // The first message is what woke it. A user who wrote after it waits for an answer.
    if (wakeAlert(message) || (opened && message.role === 'user')) return { kind: 'attention' };
    opened = true;
    if (message.role !== 'assistant') continue;
    for (const part of message.parts) {
      if (part.type !== 'text' || !part.text.trim()) continue;
      told ||= isMessageOnTheWay(answer);
      answer = part.text;
    }
  }
  const reason = told ? null : quietWakeReason(answer);
  if (reason !== null) return { kind: 'quiet', reason };
  return { kind: answer ? 'news' : 'empty' };
}

/**
 * Whether a settled turn left something to read: an answer or a failure. A
 * stop is the user's own doing or the core's restart, compacting the context
 * and a cache keepalive are housekeeping, and a persistent agent's quiet wake
 * had nothing to say. Only news marks a thread unread.
 */
export function turnIsNews(turn: Pick<Turn, 'status' | 'execution' | 'quiet'>): boolean {
  if (turn.status !== 'done' && turn.status !== 'error') return false;
  if (turn.execution?.operation === 'compact' || turn.execution?.operation === 'keepalive') return false;
  return turn.status === 'error' || turn.quiet !== true;
}

/**
 * Whether a finished turn is worth a notification, for the core's Web Push and
 * a client's own toast alike. A delegated agent's result goes to its parent,
 * whose next turn reports it; a parent's turn that ends while `activeChildren`
 * of its agents still work is not the answer yet; a persistent agent's quiet
 * wake had nothing to say; compacting the context is housekeeping. A stop is
 * the user's own doing. Requests that wait for an answer are notified whatever
 * the thread.
 */
export function notifiesOnFinish(
  thread: Pick<ThreadSummary, 'parentThreadId'>,
  turn: Pick<Turn, 'status' | 'execution' | 'quiet'>,
  activeChildren: number,
): boolean {
  if (!turnIsNews(turn) || thread.parentThreadId) return false;
  return turn.status === 'error' || (!turn.execution?.deferNotification && activeChildren === 0);
}

export interface TurnsRpcMethods {

  /** `attachments` are journalled with the prompt. Files become host paths; images use native provider payloads. */
  'turns.start': { params: { threadId: ThreadId; prompt: string; attachments?: Attachment[]; attachmentIds?: (string | null)[]; previewReferences?: PreviewReference[]; expectedSelectionVersion?: number; clientRequestId?: string }; result: Turn };
  /** Sends user input into the active turn; false leaves it queued for a later boundary or turn. */
  'turns.steer': { params: { threadId: ThreadId; turnId: TurnId; prompt: string; attachments?: Attachment[]; previewReferences?: PreviewReference[]; expectedSelectionVersion?: number; clientRequestId: string }; result: { accepted: boolean } };
  /** Stop the thread unless a supplied target turn is no longer the one it would stop. */
  'turns.stop': { params: { threadId: ThreadId; expectedTurnId?: TurnId }; result: { stopped: boolean; pending?: number } };
  /** Resume or discard exactly one unsent prompt held after restart, retaining its execution selection. */
  'turns.recover': { params: { threadId: ThreadId; turnId: TurnId; action: 'resume' | 'discard' }; result: Turn };
  /** Resume the latest interrupted or failed turn in its session, optionally with another model of the selected account after a usage limit. */
  'turns.resume': { params: { threadId: ThreadId; turnId: TurnId; model?: string | null; effort?: string | null; expectedSelectionVersion?: number }; result: Turn };
  /**
   * Cancels the retry the core planned for the thread (`ThreadSummary.retry`).
   * A capacity retry's turn then fails with the provider's refusal; a usage
   * limit resume is dropped. False when nothing was planned.
   */
  'turns.cancelRetry': { params: { threadId: ThreadId }; result: { cancelled: boolean } };
}

export interface TurnsRpcEvents {

  'turn.started': Turn;
  /** A small broadcast lets queued input advance even when its conversation is off screen. */
  'turn.toolCompleted': { threadId: ThreadId; turnId: TurnId; boundary: string };
  'turn.finished': Turn;
  /** A running turn's divider or its effort at first prompt changed. An effort omitted here stays as it was. */
  'turn.switched': { threadId: ThreadId; turnId: TurnId; switched: TurnSwitch | null; effort?: TurnExecution['effort'] };
}
