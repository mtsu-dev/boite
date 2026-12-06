import type { AgentMailPlan } from './agent-mail';
import type { QuestionAnswer, QuestionOption } from './questions';

/*
 * A decision card (`boite ask --decide`): a mochi shows the user exactly what
 * it is about to send, push, merge or spend, says what it leaves undone, and
 * waits. Only the owner answers it, from the app or a paired device. Go is
 * good once, for exactly the lines the card shows; after Not yet, the core
 * refuses the same card for a day. The core and the in-memory client share
 * these checks (docs/internals/mochis.md, Decision cards).
 */

/** What Review opens beside the conversation, as `boite show`, `boite diff` and `boite browse` would. */
export type DecisionReview =
  | { kind: 'file'; path: string; line?: number }
  | { kind: 'diff'; path?: string }
  | { kind: 'browser'; url: string };

/** What a decision card carries beside the question's text, which is its title. */
export interface DecisionAsk {
  /** Exactly what goes, one short line each. */
  lines: string[];
  /** What the mochi leaves undone, in one line. */
  notDone: string;
  /** What Review opens: a file at a line, the changes, or a page. */
  review?: DecisionReview;
  /**
   * A Mail trigger's plan card (`agents.mail.plan`): the core composed the
   * lines from it, and the app draws it in the user's language. Never taken
   * from `boite ask --decide`.
   */
  mail?: AgentMailPlan;
}

export const DECISION_LINES_MAX = 6;
export const DECISION_LINE_MAX = 200;
export const DECISION_TITLE_MAX = 200;
/** How long Not yet holds the same card back. */
export const DECISION_HOLD_MS = 24 * 60 * 60 * 1000;
/** Go is the option a card's primary button answers, Not yet its secondary. Review answers nothing. */
export const DECISION_OPTIONS: readonly QuestionOption[] = [{ id: 'go', label: 'Go' }, { id: 'later', label: 'Not yet' }];
const REVIEW_KINDS = ['file', 'diff', 'browser'] as const;

type Checked<T> = { ok: true; value: T } | { ok: false; message: string; field: string };

/**
 * A decision as `questions.ask` takes it, trimmed, or why it is refused. The
 * review's path or address is checked by whoever opens it (`checkSurface`).
 */
export function checkDecisionAsk(raw: unknown): Checked<DecisionAsk> {
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) return { ok: false, message: 'decision: expected { lines, notDone, review? }', field: 'decision' };
  const { lines, notDone, review } = raw as { lines?: unknown; notDone?: unknown; review?: unknown };
  if (!Array.isArray(lines) || lines.length === 0 || lines.length > DECISION_LINES_MAX
    || lines.some(line => typeof line !== 'string' || line.trim().length === 0 || line.trim().length > DECISION_LINE_MAX)) {
    return { ok: false, message: `decision.lines: expected 1 to ${DECISION_LINES_MAX} lines of 1 to ${DECISION_LINE_MAX} characters, exactly what goes`, field: 'decision.lines' };
  }
  const undone = typeof notDone === 'string' ? notDone.trim() : '';
  if (undone.length === 0 || undone.length > DECISION_LINE_MAX) return { ok: false, message: `decision.notDone: expected one line of 1 to ${DECISION_LINE_MAX} characters on what you leave undone`, field: 'decision.notDone' };
  const kind = (review as { kind?: unknown } | undefined)?.kind;
  if (review !== undefined && (review === null || typeof review !== 'object' || !(REVIEW_KINDS as readonly unknown[]).includes(kind))) {
    return { ok: false, message: `decision.review: expected a file, a diff or a browser page, got ${String(kind)}`, field: 'decision.review' };
  }
  return { ok: true, value: { lines: lines.map(line => (line as string).trim()), notDone: undone, ...(review === undefined ? {} : { review: review as DecisionReview }) } };
}

/** Two cards ask the same thing when what goes and what stays are the same, word for word; the title and the review are not compared. */
export function sameDecision(a: Pick<DecisionAsk, 'lines' | 'notDone'>, b: Pick<DecisionAsk, 'lines' | 'notDone'>): boolean {
  return a.notDone === b.notDone && a.lines.length === b.lines.length && a.lines.every((line, index) => line === b.lines[index]);
}

/** What the mochi reads once the user answered: one line saying what the answer allows. */
export function decisionAnswerText(questionId: string, answer: QuestionAnswer): string {
  if (answer.optionIds[0] === 'go') return `Go (${questionId}), once, for exactly the lines of this card. Anything else, or the same again, needs another card.`;
  return `Not yet (${questionId}): nothing goes. The same card asked again within 24 h is refused.`;
}
