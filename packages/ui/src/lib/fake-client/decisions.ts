/**
 * Decision cards on the in-memory client, as `packages/core/src/agents/decisions.ts`
 * keeps them: only a mochi asks one, from its own conversation; Not yet holds
 * the same card back for a day; only the owner answers; a Go lets the mochi
 * propose one line for its Alone list, and a line the user refused there is
 * never proposed again.
 */
import {
  checkDecisionAsk, DECISION_HOLD_MS, DECISION_TITLE_MAX, RpcErrorCode, rightLine, sameDecision, sameRight,
  type AgentProfile, type DecisionAsk, type DecisionReview, type PanelSurface, type Principal, type QuestionAnswer, type QuestionRequest, type Thread,
} from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';

interface Kept { id: string; lines: string[]; notDone: string; answer: 'go' | 'later' | 'skipped' | null; answeredAt: number | null; proposed?: true }
interface Book { decisions: Kept[]; refusedAlone: string[] }
/** workdir.ts's `checkSurface`, handed in by fake-client.ts: workdir.ts reaches this module back through the demo seeds. */
export type SurfaceCheck = (ctx: FakeContext, thread: Thread, surface: PanelSurface) => PanelSurface;

const books = new WeakMap<FakeContext, Map<string, Book>>();
const refused = (message: string, data?: Record<string, unknown>) => new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data ? { data } : {}) });

function bookOf(ctx: FakeContext, agentId: string): Book {
  let all = books.get(ctx);
  if (all === undefined) books.set(ctx, (all = new Map()));
  let book = all.get(agentId);
  if (book === undefined) all.set(agentId, (book = { decisions: [], refusedAlone: [] }));
  return book;
}

const ownAgent = (ctx: FakeContext, thread: Thread): string | null => (thread.parentThreadId ? null : ctx.agents.ownerOf(thread.id));

/** What Review opens, checked as `boite show`, `boite diff` or `boite browse` would check it. */
function checkReview(ctx: FakeContext, thread: Thread, review: DecisionReview, checkSurface: SurfaceCheck): DecisionReview {
  const surface = checkSurface(ctx, thread, review);
  if (surface.kind === 'browser') {
    const url = new URL(surface.url);
    if (url.username || url.password) throw refused('decision.review: an address with a user name or password in it is refused', { field: 'decision.review' });
    return { kind: 'browser', url: surface.url };
  }
  if (surface.kind === 'file' || surface.kind === 'diff') return surface;
  throw refused(`decision.review: expected a file, a diff or a browser page, got ${surface.kind}`, { field: 'decision.review' });
}

/** `questions.ask` with `decision`, checked as the core checks it. */
export function checkDecision(ctx: FakeContext, thread: Thread, params: { text: unknown; decision?: unknown; options?: unknown; multiple?: unknown; open?: unknown }, checkSurface: SurfaceCheck): { agentId: string; text: string; decision: DecisionAsk } {
  const agentId = ownAgent(ctx, thread);
  if (agentId === null) throw refused('decision: a decision card is a mochi\'s, asked from its own conversation; ask a plain question with boite ask', { field: 'decision', threadId: thread.id });
  if (params.options !== undefined || params.multiple !== undefined || params.open !== undefined) throw refused('decision: a decision card offers Go and Not yet only; leave options, --multiple and --open out', { field: 'decision' });
  const text = typeof params.text === 'string' ? params.text.trim() : '';
  if (text.length === 0 || text.length > DECISION_TITLE_MAX) throw refused(`text: a decision card's title holds 1 to ${DECISION_TITLE_MAX} characters`, { field: 'text' });
  const checked = checkDecisionAsk(params.decision);
  if (!checked.ok) throw refused(checked.message, { field: checked.field });
  const decision: DecisionAsk = { lines: checked.value.lines, notDone: checked.value.notDone, ...(checked.value.review === undefined ? {} : { review: checkReview(ctx, thread, checked.value.review, checkSurface) }) };
  const waiting = [...ctx.pendingQuestions.values()].find(pending => pending.request.threadId === thread.id && pending.request.decision !== undefined && sameDecision(pending.request.decision, decision));
  if (waiting !== undefined) throw refused(`decision: this same card is still open (${waiting.request.id}); wait for the user's answer`, { field: 'decision', questionId: waiting.request.id });
  const now = ctx.now();
  const held = bookOf(ctx, agentId).decisions.filter(entry => entry.answer === 'later' && entry.answeredAt !== null && now - entry.answeredAt < DECISION_HOLD_MS && sameDecision(entry, decision)).at(-1);
  if (held !== undefined) throw refused(`decision: the user answered Not yet to this same card (${held.id}); the same lines may come back a day later, or a card for what changed`, { field: 'decision', questionId: held.id });
  return { agentId, text, decision };
}

export function recordDecision(ctx: FakeContext, agentId: string, questionId: string, decision: DecisionAsk): void {
  bookOf(ctx, agentId).decisions.push({ id: questionId, lines: decision.lines, notDone: decision.notDone, answer: null, answeredAt: null });
}

export const ownerCards = new WeakSet<QuestionRequest>();

/** As the core's `#ownerAnswers`: a decision card is the owner's to answer, from the app or a paired phone. */
export function ownerAnswers(request: QuestionRequest, principal: Principal): void {
  if ((request.modelSwitch || ownerCards.has(request)) && principal !== 'owner' && principal !== 'session') throw refused('only the owner answers this card', { questionId: request.id });
  if (request.decision !== undefined && principal !== 'owner' && principal !== 'session') throw refused(`only the owner answers a decision card; the ${principal} cannot`, { questionId: request.id });
  if (request.mailAccess !== undefined && principal !== 'owner' && principal !== 'session') throw refused(`only the owner answers a mailbox access card; the ${principal} cannot`, { questionId: request.id });
}

/** A card settled: a decision's answer is written down (null: dismissed), an Alone line refused is remembered. */
export function settledDecision(ctx: FakeContext, request: QuestionRequest, answer: QuestionAnswer | null): void {
  const setting = request.agentSetting;
  if (setting?.key === 'alone' && answer?.optionIds[0] === 'refuse' && Array.isArray(setting.value) && setting.value.length > 0) {
    const book = bookOf(ctx, setting.agentId), line = rightLine(String(setting.value.at(-1)));
    if (!book.refusedAlone.some(entry => sameRight(entry, line))) book.refusedAlone.push(line);
    return;
  }
  if (request.decision === undefined) return;
  const agentId = ctx.agents.ownerOf(request.threadId);
  const kept = agentId === null ? undefined : bookOf(ctx, agentId).decisions.find(entry => entry.id === request.id);
  if (kept === undefined) return;
  const picked = answer?.optionIds[0];
  kept.answer = picked === 'go' ? 'go' : picked === 'later' ? 'later' : 'skipped';
  kept.answeredAt = ctx.now();
}

/** As the core's `checkProposal`: its own conversation, after an unspent Go, never a line refused before. */
export function checkAloneProposal(ctx: FakeContext, thread: Thread, agent: AgentProfile, value: unknown): void {
  if (ownAgent(ctx, thread) !== agent.id) throw refused(`alone: only ${agent.name} proposes a line for its own Alone list, from its own conversation; the user edits the lists in its settings`, { field: 'key', key: 'alone' });
  const line = typeof value === 'string' ? rightLine(value) : '';
  const book = bookOf(ctx, agent.id);
  if (book.refusedAlone.some(entry => sameRight(entry, line))) throw refused(`alone: the user refused ${JSON.stringify(line)} for Alone before; it is never proposed again`, { field: 'value', key: 'alone' });
  if (!book.decisions.some(entry => entry.answer === 'go' && entry.proposed !== true)) throw refused('alone: propose a line for Alone only after the user answered Go on one of your decision cards, once per Go', { field: 'key', key: 'alone' });
}

export function spendGo(ctx: FakeContext, agentId: string): void {
  const go = bookOf(ctx, agentId).decisions.filter(entry => entry.answer === 'go' && entry.proposed !== true).at(-1);
  if (go !== undefined) go.proposed = true;
}

/** When the user answered Go on that decision card, or null: the Mail trigger floor reads it (`fake-agent-mail.ts`). */
export function decisionGoAt(ctx: FakeContext, agentId: string, questionId: string): number | null {
  const kept = bookOf(ctx, agentId).decisions.find(entry => entry.id === questionId);
  return kept?.answer === 'go' ? kept.answeredAt : null;
}
