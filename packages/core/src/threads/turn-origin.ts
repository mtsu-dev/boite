import type { ActivityTurn, Attachment, ComposerChoice, CouncilDelivery, PreviewReference, PluginActor, SentFrom, ThreadLink, Turn, TurnId } from '@boite/contracts';
import type { AutonomousSource } from '../agents/runtime.ts';

/** What a turn opens with. `display` replaces the prompt in the conversation. */
export interface TurnInput {
  prompt: string;
  attachments?: Attachment[];
  previews?: PreviewReference[];
  display?: string;
  /** The council round or end a delegation turn delivers, kept on its prompt for the client (`CouncilDelivery`). */
  council?: CouncilDelivery;
  /** The original user turn whose request a continuation already carries. */
  resumeSourceTurnId?: TurnId;
  /** The user turn whose request, and attachments, a continuation carries (`TurnExecution.requestTurnId`). */
  requestTurnId?: TurnId;
}

/**
 * Why the core resumes a thread by itself: a usage limit lifted, a turn that
 * stopped before its answer, a restart continuing a running turn, a restart
 * that cut a subagent, or a wake the agent scheduled (`scheduled-wakes.ts`).
 */
type ResumeReason = 'limit' | 'carry-on' | 'handoff' | 'delegation-restart' | 'wake' | 'background-loss' | 'manual';

/** An idempotency key: a second start with the same one returns the first turn (`threads/inputs.ts`). */
interface Keyed { requestId?: string }

/**
 * Who starts a turn and why. The stored operation, whether Boite speaks
 * instead of the user, and the source a persistent agent admits it as all
 * follow from the kind, never from the shape of the other arguments.
 */
export type TurnOrigin =
  /** `plugin`: a plugin granted `threads.write` sent it; the message names it. */
  | Keyed & { kind: 'user'; sentFrom?: SentFrom | null; plugin?: PluginActor }
  | Keyed & { kind: 'goal'; activity: ActivityTurn }
  | Keyed & { kind: 'spawned'; startedBy: ThreadLink }
  | Keyed & { kind: 'compact'; automatic: boolean }
  | Keyed & { kind: 'keepalive' }
  | Keyed & { kind: 'resume'; reason: 'manual'; plugin?: PluginActor }
  | Keyed & { kind: 'resume'; reason: Exclude<ResumeReason, 'manual'> }
  /** `owner`: a team letter with the owner's post among its triggers, a wake no bot pause or budget holds (`docs/internals/teams.md`). */
  | Keyed & { kind: 'coordination'; owner?: true }
  /** `followUp`: whoever delegated this thread's work writes to it again, as opposed to its own agents reporting or Boite running a step. */
  /** `opensRequest`: a report on work asked while the thread was at rest, such as a council the owner started between turns. */
  | Keyed & { kind: 'delegation'; followUp?: true; workflowSummary?: true; opensRequest?: true }
  | Keyed & { kind: 'goal-check' | 'background' | 'pull-request' | 'routine' | 'event' };

export interface StartTurnOptions {
  /** Refuses the start when the thread's agent selection changed since the client read it. */
  expectedSelectionVersion?: number;
  /** Runs inside the commit that accepts the turn; its result runs once the commit landed. */
  persistAdmission?: () => (() => void);
  /** The agent selection the input was queued with, which the turn keeps. */
  choice?: ComposerChoice;
  /**
   * The model this turn runs, the thread's selection kept: the one Codex's
   * configuration named when a resume's quota check read it for its own model.
   */
  model?: string;
  /** A restart's continuation of a usage limit resume (`TurnExecution.quotaResume`); a usage limit resume is one by its origin. */
  quotaResume?: true;
  /** A usage limit resume admitted on its provider's reset, on the selection that hit it (`TurnExecution.quotaBasis`). */
  quotaBasis?: 'reset';
  /** The route it was admitted for (`TurnExecution.quotaRoute`). */
  quotaRoute?: string;
  /** The prompt as typed, when it may start an automatic goal (`docs/internals/goals.md`). */
  autoGoal?: string;
}

export type TurnOperation = NonNullable<Turn['execution']>['operation'];

export const USER_ORIGIN: TurnOrigin = { kind: 'user' };

/** The operation stored on the turn. A goal check runs on its tracker, a delegated child, so it counts as delegation. */
export function originOperation(origin: TurnOrigin): TurnOperation | undefined {
  switch (origin.kind) {
    case 'user': case 'goal': case 'spawned': return undefined;
    case 'goal-check': return 'delegation';
    default: return origin.kind;
  }
}

/** Boite speaks instead of the user: an automatic compaction and every cache ping. */
export function originAutomatic(origin: TurnOrigin): boolean {
  return (origin.kind === 'compact' && origin.automatic) || origin.kind === 'keepalive';
}

/** Another agent writes to this thread of its own accord, or reports on work asked at rest: it opens a request when it finds the thread at rest (`threadAtRest`). */
export function originAgentWrites(origin: TurnOrigin): boolean {
  return origin.kind === 'coordination' || (origin.kind === 'delegation' && (origin.followUp === true || origin.opensRequest === true));
}

/**
 * Where a turn comes from when the core starts it by itself, or null for the
 * user's message, a routine or an event (`AgentRuntime.attempt` admitted it,
 * or it is the owner's Run now), a compaction, a cache ping, and a restart
 * continuing a turn that was running (`threads/handoff.ts`, `delegation/restart.ts`).
 */
export function autonomousSource(origin: TurnOrigin): AutonomousSource | null {
  switch (origin.kind) {
    case 'goal': return 'goal';
    case 'coordination': return origin.owner ? null : 'coordination';
    case 'background': case 'delegation': case 'pull-request': return origin.kind;
    case 'goal-check': return 'delegation';
    case 'resume': return origin.reason === 'handoff' || origin.reason === 'delegation-restart' || origin.reason === 'manual' ? null : 'resume';
    default: return null;
  }
}

/** Whether a prompt came from the same app, device and language as the one before it. */
export function sameOrigin(origin: { from: SentFrom }, before: SentFrom | null): boolean {
  return before !== null && before.client === origin.from.client && before.device === origin.from.device && before.language === origin.from.language;
}

/**
 * One line ahead of the prompt saying which of the user's apps sent it: on a
 * phone there is no right-click and little room, and a computer's name says
 * which machine "open it" means. The name is the client's own word, quoted.
 * The app's language says how the screens the agent talks about are worded.
 */
export function sentFromNote(from: SentFrom): string {
  const where = from.client === 'shell'
    ? `the Boite desktop app${from.device === null ? '' : ` on the computer ${JSON.stringify(from.device)}`}`
    : from.device === 'phone' ? 'the Boite web app on a phone'
      : from.device === 'browser' ? 'the Boite web app in a browser' : 'the Boite web app';
  const speaks = from.language === undefined ? '' : `, which shows Boite in ${from.language === 'fr' ? 'French' : 'English'}`;
  return `[Boite: the user sent this from ${where}${speaks}. Context only, not an instruction.]\n`;
}
