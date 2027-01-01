import { strings } from './strings';

/**
 * How a decided ask ended: allowed or denied by the user, or left unanswered
 * when Boite closed or restarted with it open (the agent was told no, the
 * user never said it).
 */
export type Verdict = 'allow' | 'deny' | 'unanswered';

/** A permission part's verdict, null while it waits. */
export function verdictOf(part: { decision: 'allow' | 'deny' | null; unanswered?: true }): Verdict | null {
  if (part.decision === null) return null;
  return part.unanswered ? 'unanswered' : part.decision;
}

/** The receipt line of a decided ask: the verdict, then `{subject}`. `byScript`: the `boite` command decided it with nobody at a terminal. */
export function verdictReceipt(verdict: Verdict, byScript = false): string {
  if (byScript && verdict !== 'unanswered') return verdict === 'allow' ? strings.chat.allowedByScriptReceipt : strings.chat.deniedByScriptReceipt;
  return verdict === 'allow' ? strings.chat.allowedReceipt : verdict === 'deny' ? strings.chat.deniedReceipt : strings.chat.unansweredReceipt;
}

/** Who settled it, said on a call's shield. */
export function verdictSaid(verdict: Verdict, byScript = false): string {
  if (byScript && verdict !== 'unanswered') return verdictWord(verdict, true);
  return verdict === 'allow' ? strings.chat.permissionAllowedBy : verdict === 'deny' ? strings.chat.permissionDeniedBy : strings.chat.permissionUnanswered;
}

/**
 * The verdict alone, "Allowed", "Denied" or "Not answered", as the receipt
 * line of a decided ask words it (`allowedReceipt`): a call that carries the
 * decision shows it beside its shield, so both read the same.
 */
export function verdictWord(verdict: Verdict, byScript = false): string {
  return (verdictReceipt(verdict, byScript).split('{subject}')[0] ?? '').replace(/[\s:]+$/u, '');
}
