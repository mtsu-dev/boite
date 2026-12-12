/**
 * Decision cards (`boite ask --decide`): a mochi shows the user exactly what
 * it is about to send, push, merge or spend, what it leaves undone, and what
 * Review opens, then waits. The card is a question asked without stopping
 * (threads/cards.ts) whose options are Go and Not yet, and only the owner
 * answers it: the app or a paired device, never an agent, a delegate or a
 * plugin. The core keeps each decision of a mochi (id, lines, answer, date) in
 * its journal settings. Go is good once, for the lines shown, as the answer
 * the mochi reads says; Not yet holds the same card back for a day. A Go also
 * lets the mochi propose, once, one line for its Alone list (setting-cards.ts,
 * `alone`); a line the user refused there is never proposed again.
 */
import {
  checkDecisionAsk, DECISION_HOLD_MS, DECISION_OPTIONS, DECISION_TITLE_MAX, rightLine, sameDecision, sameRight,
  type AgentMailPlan, type AgentProfile, type DecisionAsk, type DecisionReview, type QuestionAnswer, type QuestionRequest, type RequestId, type ThreadSummary,
} from '@boite/contracts';
import { checkSurface } from '../agent.ts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';
import type { AgentStore } from './store.ts';

const BOOK = 'agents:decisions:';
/** The decisions a mochi's book keeps, newest last, and the Alone lines the user refused. */
const DECISIONS_KEPT = 200;
const REFUSED_KEPT = 100;

export interface DecisionRecord {
  id: RequestId;
  threadId: string;
  title: string;
  lines: string[];
  notDone: string;
  askedAt: number;
  /** `skipped`: the owner dismissed it. Null while it waits, and after it closed with its conversation. */
  answer: 'go' | 'later' | 'skipped' | null;
  answeredAt: number | null;
  /** This Go was spent on a proposal for the Alone list. */
  proposed?: true;
  /** A Mail trigger's plan card (`agents.mail.plan`): what its Go covers. */
  mail?: AgentMailPlan;
  /** What of that plan its Go was spent on: the client imported, the connected Gmail linked, the trigger created; each once. */
  mailSpent?: ('client' | 'access' | 'trigger')[];
}

interface DecisionBook { decisions: DecisionRecord[]; refusedAlone: string[] }

const iso = (at: number): string => new Date(at).toISOString().replace(/\.\d{3}Z$/, 'Z');

export class AgentDecisions {
  readonly #core: Core;
  readonly #store: AgentStore;
  constructor(core: Core, store: AgentStore) {
    this.#core = core;
    this.#store = store;
  }

  #book(agentId: string): DecisionBook {
    const raw = this.#core.journal.getSetting(`${BOOK}${agentId}`) as Partial<DecisionBook> | undefined;
    return { decisions: Array.isArray(raw?.decisions) ? raw.decisions : [], refusedAlone: Array.isArray(raw?.refusedAlone) ? raw.refusedAlone : [] };
  }

  #write(agentId: string, book: DecisionBook): void {
    this.#core.journal.setSetting(`${BOOK}${agentId}`, { decisions: book.decisions.slice(-DECISIONS_KEPT), refusedAlone: book.refusedAlone.slice(-REFUSED_KEPT) });
  }

  /** Every decision the mochi asked, oldest first, with its answer. */
  records(agentId: string): DecisionRecord[] {
    return this.#book(agentId).decisions;
  }

  /**
   * A mochi made of others (`agents/merge.ts`) inherits their books: a card
   * held back stays held, and an Alone line one of them was refused is never
   * proposed again. Theirs stay as they are.
   */
  gather(agentId: string, from: readonly string[]): void {
    const books = from.map(id => this.#book(id));
    const decisions = books.flatMap(book => book.decisions).sort((a, b) => a.askedAt - b.askedAt);
    const refusedAlone: string[] = [];
    for (const line of books.flatMap(book => book.refusedAlone)) if (!refusedAlone.some(kept => sameRight(kept, line))) refusedAlone.push(line);
    if (decisions.length || refusedAlone.length) this.#write(agentId, { decisions, refusedAlone });
  }

  /** The mochi whose own conversation this is: not a subagent's, not a project thread's. */
  #ownAgent(thread: Pick<ThreadSummary, 'id' | 'parentThreadId'>): string | null {
    return thread.parentThreadId ? null : this.#store.resident.ownerOf(thread.id);
  }

  /** `questions.ask` with `decision`: checked, refused while the same card waits or was held back, then drawn and written down. */
  ask(thread: ThreadSummary, params: { text: unknown; decision?: unknown; options?: unknown; multiple?: unknown; open?: unknown }, mail?: AgentMailPlan): { questionId: RequestId } {
    const agentId = this.#ownAgent(thread);
    if (agentId === null) throw refused('decision: a decision card is a mochi\'s, asked from its own conversation; ask a plain question with boite ask', { field: 'decision', threadId: thread.id });
    if (params.options !== undefined || params.multiple !== undefined || params.open !== undefined) {
      throw refused('decision: a decision card offers Go and Not yet only; leave options, --multiple and --open out', { field: 'decision' });
    }
    const title = typeof params.text === 'string' ? params.text.trim() : '';
    if (title.length === 0 || title.length > DECISION_TITLE_MAX) throw refused(`text: a decision card's title holds 1 to ${DECISION_TITLE_MAX} characters`, { field: 'text' });
    const checked = checkDecisionAsk(params.decision);
    if (!checked.ok) throw refused(checked.message, { field: checked.field });
    const review = checked.value.review === undefined ? undefined : this.#review(thread, checked.value.review);
    // A plan card's lines are the core's (mail/mailboxes.ts); `boite ask --decide` never brings `mail`.
    const decision: DecisionAsk = { lines: checked.value.lines, notDone: checked.value.notDone, ...(review === undefined ? {} : { review }), ...(mail === undefined ? {} : { mail }) };
    const waiting = this.#core.threads.listQuestions(thread.id).find(question => question.decision !== undefined && sameDecision(question.decision, decision));
    if (waiting !== undefined) throw refused(`decision: this same card is still open (${waiting.id}); wait for the user's answer`, { field: 'decision', questionId: waiting.id });
    const now = Date.now();
    const held = this.#book(agentId).decisions.filter(record => record.answer === 'later' && record.answeredAt !== null && now - record.answeredAt < DECISION_HOLD_MS && sameDecision(record, decision)).at(-1);
    if (held !== undefined) {
      throw refused(`decision: the user answered Not yet to this same card (${held.id}) at ${iso(held.answeredAt!)}; the same lines may come back after ${iso(held.answeredAt! + DECISION_HOLD_MS)}, or a card for what changed`, { field: 'decision', questionId: held.id });
    }
    const asked = this.#core.threads.cards.drawAsync(thread, { text: title, options: DECISION_OPTIONS.map(option => ({ ...option })), allowText: false, multiple: false, async: true, decision });
    const book = this.#book(agentId);
    book.decisions.push({ id: asked.questionId, threadId: thread.id, title, lines: decision.lines, notDone: decision.notDone, askedAt: now, answer: null, answeredAt: null, ...(mail === undefined ? {} : { mail }) });
    this.#write(agentId, book);
    return asked;
  }

  /** What Review opens, checked as `boite show`, `boite diff` or `boite browse` would check it. */
  #review(thread: ThreadSummary, review: DecisionReview): DecisionReview {
    const surface = checkSurface(thread.cwd, review);
    if (surface.kind === 'browser') {
      const url = new URL(surface.url);
      if (url.username || url.password) throw refused('decision.review: an address with a user name or password in it is refused', { field: 'decision.review' });
      return { kind: 'browser', url: surface.url };
    }
    if (surface.kind === 'file' || surface.kind === 'diff') return surface;
    throw refused(`decision.review: expected a file, a diff or a browser page, got ${surface.kind}`, { field: 'decision.review' });
  }

  /**
   * A card settled: a decision's answer is written down (null: the owner
   * dismissed it), and an Alone line the user refused is remembered for good.
   * Runs in the transaction that records the answer.
   */
  settled(request: QuestionRequest, answer: QuestionAnswer | null): void {
    const setting = request.agentSetting;
    if (setting?.key === 'alone' && answer?.optionIds[0] === 'refuse' && Array.isArray(setting.value) && setting.value.length > 0) {
      const line = rightLine(String(setting.value.at(-1)));
      const book = this.#book(setting.agentId);
      if (!book.refusedAlone.some(refusedLine => sameRight(refusedLine, line))) book.refusedAlone.push(line);
      this.#write(setting.agentId, book);
      return;
    }
    if (request.decision === undefined) return;
    const agentId = this.#store.resident.ownerOf(request.threadId);
    if (agentId === null) return;
    const book = this.#book(agentId);
    const record = book.decisions.find(entry => entry.id === request.id);
    if (record === undefined) return;
    const picked = answer?.optionIds[0];
    record.answer = picked === 'go' ? 'go' : picked === 'later' ? 'later' : 'skipped';
    record.answeredAt = Date.now();
    this.#write(agentId, book);
  }

  /**
   * Whether a mochi may propose this line for its own Alone list now: from
   * its own conversation, after a Go not spent on a proposal yet, and never a
   * line the user refused there before. Throws why not.
   */
  checkProposal(thread: ThreadSummary, agent: AgentProfile, value: unknown): void {
    if (this.#ownAgent(thread) !== agent.id) throw refused(`alone: only ${agent.name} proposes a line for its own Alone list, from its own conversation; the user edits the lists in its settings`, { field: 'key', key: 'alone' });
    const line = typeof value === 'string' ? rightLine(value) : '';
    const book = this.#book(agent.id);
    if (book.refusedAlone.some(refusedLine => sameRight(refusedLine, line))) throw refused(`alone: the user refused ${JSON.stringify(line)} for Alone before; it is never proposed again`, { field: 'value', key: 'alone' });
    if (!book.decisions.some(record => record.answer === 'go' && record.proposed !== true)) {
      throw refused('alone: propose a line for Alone only after the user answered Go on one of your decision cards, once per Go', { field: 'key', key: 'alone' });
    }
  }

  /** The card is drawn: the newest Go not spent yet is. */
  spendGo(agentId: string): void {
    const book = this.#book(agentId);
    const go = book.decisions.filter(record => record.answer === 'go' && record.proposed !== true).at(-1);
    if (go === undefined) return;
    go.proposed = true;
    this.#write(agentId, book);
  }

  /**
   * The newest Go on a Mail plan card for this mailbox, answered within
   * `within` ms, with what it still covers: null when there is none.
   */
  mailGo(agentId: string, mailboxId: string, within: number, now = Date.now()): DecisionRecord | null {
    return this.#book(agentId).decisions.filter(record => record.answer === 'go' && record.mail?.mailboxId === mailboxId
      && record.answeredAt !== null && now - record.answeredAt < within).at(-1) ?? null;
  }

  /** That Go spent on one step of its plan; runs in the transaction of the step. */
  spendMail(agentId: string, questionId: RequestId, part: 'client' | 'access' | 'trigger'): void {
    const book = this.#book(agentId);
    const record = book.decisions.find(entry => entry.id === questionId);
    if (record === undefined) return;
    record.mailSpent = [...new Set([...(record.mailSpent ?? []), part])];
    this.#write(agentId, book);
  }
}
