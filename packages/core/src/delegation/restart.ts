/** Children a restart handoff cut: no result for their parent, a continuation from the next core. */
import type { Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf } from '../errors.ts';
import { RESUME_TEXT } from '../threads/resume-text.ts';
import { RESUME_TIMING } from '../threads/resume.ts';
import { composerOwnsFollowUp } from '../threads/stopped-input.ts';
import { stageComposerResult } from './composer-results.ts';
import { RESTART_CUT, RESTART_REQUEST, restartContinues, restartCuts, resumeOrigin, type RestartCut } from './restart-cut.ts';

/**
 * The teams a dead core left with work pending: mail still to deliver, or a
 * child turn queued or running that recovery does not put back in line. A
 * usage limit resume recovery requeues (`LimitResumes.crashRequeues`, the
 * same rule) holds no team.
 */
export function crashPendingRoots(core: Core): string[] {
  const mail = core.journal.db.query("SELECT root_id FROM delegation_messages WHERE status = 'received'").all() as { root_id: string }[];
  const turns = core.journal.db.query("SELECT a.root_id, t.id FROM delegated_agents a JOIN turns t ON t.thread_id = a.thread_id WHERE t.status IN ('queued', 'running')").all() as { root_id: string; id: string }[];
  const limits = core.threads.limitResumes;
  const held = turns.filter(row => { const turn = core.journal.getTurn(row.id); return !turn || !limits.crashRequeues(turn); });
  return [...mail, ...held].map(row => row.root_id);
}

/** A stopped child has more work after the handoff, so its parent receives no final result. */
export function carryChildTurn(core: Core, turn: Turn): boolean {
  const handoff = core.threads.handoff;
  // A turn the user stopped is final, even one whose handoff entry a failed write left behind.
  if (!handoff.active || composerOwnsFollowUp(turn) || core.journal.stopRequested(turn.id)) return false;
  if (!handoff.carries(turn.id)) {
    // The handoff already carries a remote child's own turns without its parent's letters.
    const cut = restartCuts(core);
    core.journal.setSetting(RESTART_CUT, [...cut.filter(entry => entry.childId !== turn.threadId), { childId: turn.threadId, turnId: turn.id }]);
  }
  return true;
}

/** A child stopped for good: no restart continues its cut turn, from this core's handoff, the previous one's or a cut kept here. */
export function endRestart(core: Core, childId: string): void {
  // The Stop committed first decides (`stageChildStop`, `RestartHandoff.forget`): a record left by a failed write continues nothing, and the Stop goes on to settle.
  try {
    core.threads.handoff.forget(childId);
    const cut = restartCuts(core);
    const rest = cut.filter(entry => entry.childId !== childId);
    if (rest.length === cut.length) return;
    if (rest.length) core.journal.setSetting(RESTART_CUT, rest);
    else core.journal.deleteSetting(RESTART_CUT);
  } catch (error) { core.log('warn', `subagent ${childId}: its restart records were not cleared: ${messageOf(error)}`); }
}

/** The turn a team's mail opened in the parent, or Boite's continuation of it, not over yet: waiting, at work, or ended with a continuation still to come. */
export function mailTurnOpen(core: Core, turn: Turn | null): turn is Turn {
  return turn !== null && resumeOrigin(core, turn).execution?.operation === 'delegation'
    && (turn.status === 'queued' || turn.status === 'running' || restartContinues(core, turn) || resumePlanned(core, turn));
}

function resumePlanned(core: Core, turn: Turn): boolean {
  return core.threads.resumes.entry(turn.threadId)?.plan?.turnId === turn.id;
}

/** Stopping a team ends that turn. The Stop commits first, so no restart carries the turn on. */
export function stopMailTurn(core: Core, turn: Turn | null): boolean {
  if (!mailTurnOpen(core, turn)) return false;
  if (resumePlanned(core, turn)) return core.threads.resumes.cancel(turn.threadId, 'its subagents were stopped');
  if (turn.status === 'stopped') return core.threads.handoff.forget(turn.threadId);
  core.threads.handoff.recordUserStop(turn.id);
  return core.scheduler.stop(turn.threadId);
}

/**
 * The previous core cut these children, but this one does not carry its
 * handoff on (older than an hour, unreadable): none of them resumes, and their
 * parents are returned so recovery holds those teams as after a crash.
 */
export function dropRestartCuts(core: Core): string[] {
  const cut = restartCuts(core);
  if (!cut.length) return [];
  core.journal.deleteSetting(RESTART_CUT);
  return cut.flatMap(({ childId }) => core.journal.getThread(childId)?.parentThreadId ?? []);
}

/**
 * Once the server listens after a restart handoff: each child the handoff
 * cut gets the continuation its parent's cut turn gets. A new instruction,
 * a Stop or an archive since then decides instead, and so does a pause of its
 * team. A cut quota resume goes through the same admission as a conversation's
 * (`RestartHandoff.admission`): until it decides, the cut stays recorded, and
 * a completed check wakes it. A quota continuation refused before admission
 * leaves the stop as the child's result, owed in the commit that clears its
 * cut. Returns how many went on.
 */
export function resumeRestartCuts(core: Core): number {
  const cut = restartCuts(core);
  if (!cut.length) return 0;
  let resumed = 0;
  const waiting: RestartCut[] = [];
  const ended: Turn[] = [];
  for (const entry of cut) {
    const { childId, turnId } = entry;
    const child = core.journal.getThread(childId);
    const last = core.journal.db.query('SELECT id FROM turns WHERE thread_id = ? ORDER BY rowid DESC LIMIT 1').get(childId) as { id: string } | null;
    const turn = last ? core.journal.getTurn(last.id) : null;
    if (!child || !turn || child.archived || turn.id !== turnId || turn.status !== 'stopped' || composerOwnsFollowUp(turn)) continue;
    if (!child.parentThreadId) {
      // A child for a parent on another machine: that machine holds its team, and a Stop or an archive there reaches it as a stop.
      if (!core.delegation.remote.parentOf(childId)) continue;
    } else {
      // A Stop during the handoff's grace paused the team after the cut: that pause decides.
      const root = core.journal.getThread(child.parentThreadId), config = core.delegation.config(child.parentThreadId);
      if (!root || root.archived || !config.enabled || config.paused) continue;
    }
    try {
      // Its turns open with the parent's brief or letters, not a prompt of the user's: the brief goes along, ahead of the
      // messages the continuation quotes, which another cut reads back from the end of this prompt.
      const decision = core.threads.handoff.admission.decide(turn, child, () => {
        const task = (core.journal.db.query('SELECT task FROM delegated_agents WHERE thread_id = ?').get(childId) as { task: string } | null)?.task;
        const brief = task ? `\n\nYour task from the parent agent, supplied as JSON data:\n${JSON.stringify(task)}` : '';
        return core.threads.handoff.continuation(turn, `${RESUME_TEXT.handoff.prompt}${brief}`);
      }, () => wake(core));
      if (decision.kind === 'wait') { waiting.push(entry); continue; }
      if (decision.kind === 'refuse') {
        core.log('info', `subagent ${childId} was not resumed after the restart: ${decision.reason}`);
        ended.push(turn);
        continue;
      }
      core.threads.startTurn(childId, decision.input, { kind: 'resume', reason: 'delegation-restart', requestId: `${RESTART_REQUEST}${turnId}` }, decision.options);
      resumed += 1;
    } catch (error) {
      core.log('warn', `subagent ${childId} was not resumed after the restart: ${messageOf(error)}`);
      // The quota continuation may have committed before scheduler dispatch failed: the next handoff carries that queued turn as it is.
      if (core.threads.handoff.admission.quotaOrigin(turn) && core.journal.turnRequest(childId, `${RESTART_REQUEST}${turnId}`) === null) ended.push(turn);
    }
  }
  // Cuts recorded meanwhile stay, beside those still waiting.
  const now = restartCuts(core);
  const kept = [...now.filter(entry => !cut.some(done => done.childId === entry.childId && done.turnId === entry.turnId)), ...waiting];
  // A refused cut's result is owed in the commit that clears it, and sent once that landed: a failed write leaves the
  // cut to decide again and sends nothing. A committed Stop owns its result policy already.
  let committed = false;
  try {
    core.journal.db.transaction(() => {
      for (const turn of ended) if (!core.journal.stopRequested(turn.id)) stageComposerResult(core, turn);
      if (kept.length) core.journal.setSetting(RESTART_CUT, kept);
      else core.journal.deleteSetting(RESTART_CUT);
    })();
    committed = true;
  } catch (error) {
    // Nothing of it committed: this core decides those cuts again, a bounded number of times.
    if (ended.length) retryRefusals(core, ended);
    throw error;
  } finally {
    // A stopped cut's result goes even then, once from this core: no admission continues it.
    const delivered = stopDeliveries(core);
    for (const turn of ended) {
      const stopped = core.journal.stopRequested(turn.id);
      if (!committed && !stopped) continue;
      if (stopped && delivered.has(turn.id)) continue;
      if (stopped && !committed) delivered.add(turn.id);
      core.delegation.quotaResumeEnded(turn);
    }
  }
  for (const turn of ended) refusalRetries.get(core)?.delete(turn.id);
  if (resumed > 0) core.log('info', `restart handoff: resumed ${resumed} subagents`);
  return resumed;
}

/** How many times one core decides again refused cuts whose commit failed. */
const REFUSAL_RETRIES = 3;
const refusalRetries = new WeakMap<Core, Map<string, number>>();
/** Stopped cuts whose staged result went though their cut could not be cleared: a retry does not send it again. */
const stopDeliveries = (core: Core): Set<string> => {
  let set = deliveredStops.get(core);
  if (!set) deliveredStops.set(core, set = new Set());
  return set;
};
const deliveredStops = new WeakMap<Core, Set<string>>();

/** A wake after `RESUME_TIMING.limit.maxStepMs`, at most `REFUSAL_RETRIES` per cut: past that, the cut stays durable for a later wake or core. */
function retryRefusals(core: Core, ended: Turn[]): void {
  let tries = refusalRetries.get(core);
  if (!tries) refusalRetries.set(core, tries = new Map());
  const due = ended.filter(turn => (tries.get(turn.id) ?? 0) < REFUSAL_RETRIES);
  if (!due.length) return;
  for (const turn of due) tries.set(turn.id, (tries.get(turn.id) ?? 0) + 1);
  setTimeout(() => wake(core), RESUME_TIMING.limit.maxStepMs).unref?.();
}

/** A cut whose continuation waited, for a quota read or a start of the user's: the cuts go on again, and a parent elsewhere hears what became of them. */
function wake(core: Core): void {
  if (core.stopping || core.journal.isClosed()) return;
  // Called from a read that resolved: a failure is logged, and the cut it could not clear waits for the next wake or core.
  try { resumeRestartCuts(core); } catch (error) { core.log('warn', `restart handoff: subagent cuts were not settled: ${messageOf(error)}`); }
  core.delegation.remote.restate();
}
