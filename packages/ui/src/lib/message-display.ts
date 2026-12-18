import { inlineGroups } from '@boite/contracts';
import type { Message, MessagePart, MoveNotice, NewConversationNotice, ThreadLink, ThreadSummary, Turn } from '@boite/contracts';
import { HEADING, ITEM, LIST_CONT, QUOTE, RULE, blockText, continuesOrderedList, listLine, trailingOrderedList, type ListMarker } from './markdown';
import { FenceScan, fenceLanguage, openFence } from './fences';

/** Undo proofPart's Markdown envelope only on a marked proof. Its last fenced line is the result. */
export function readProof(text: string) {
  const fence = /^`{3,}(?=\n)/.exec(text)?.[0];
  if (!fence) return null;
  const end = text.indexOf(`\n${fence}\n\n`, fence.length);
  if (end < 0) return null;
  const split = text.lastIndexOf('\n', end - 1);
  const note = text.slice(end + fence.length + 3);
  if (split <= fence.length + 1 || split + 1 === end || !note) return null;
  return { command: text.slice(fence.length + 1, split), line: text.slice(split + 1, end), note };
}

/** Older cores journalled the whole goal instruction as a user message. */
export function visibleUserText(text: string): string {
  const legacy = /^Work toward this goal: ([\s\S]*?)\r?\nContinue until the objective is achieved\./.exec(text);
  return legacy ? `/goal ${legacy[1]}` : text;
}

/** Hide protocol-only lines, including a marker that is still streaming. */
export function visibleAnswer(text: string): string {
  // Only the last line that is not blank can hold the marker, so the regex reads
  // from the break before it rather than trying every offset of the answer.
  const from = Math.max(0, text.trimEnd().lastIndexOf('\n'));
  const tail = /(?:^|\n)([\t ]*\[BOITE[^\r\n]*?)[\t ]*(?:\r?\n[\t ]*)*$/.exec(text.slice(from));
  if (!tail) return text;
  const marker = tail[1]!.trim();
  if (!['[BOITE_GOAL_COMPLETE]', '[BOITE_GOAL_BLOCKED]'].some(value => value.startsWith(marker))) return text;
  const index = from + tail.index;
  const start = index + (text[index] === '\n' ? 1 : 0);
  // A terminal marker inside an unfinished fenced example is still answer content.
  const fences = new FenceScan();
  for (const line of text.slice(0, start).split('\n')) fences.line(line);
  return fences.inside ? text : text.slice(0, start);
}

export function messagePreview(message: Message): string {
  return message.parts.filter((part): part is Extract<MessagePart, { type: 'text' }> => part.type === 'text').map(part => promptText(part)).join(' ').trim();
}

export function promptText(part: Extract<MessagePart, { type: 'text' }>): string {
  return part.displayText ?? visibleUserText(part.text);
}

export interface PromptSegment {
  text: string;
  kind: 'plain' | 'command' | 'ultrathink' | 'ultracode';
}

/**
 * The words Claude Code acts on anywhere in a prompt: `ultrathink` asks for the
 * deepest thinking on that turn, `ultracode` opts the turn into the Workflow
 * tool. Other harnesses read them as plain words.
 */
const PROMPT_KEYWORDS = /\b(ultrathink|ultracode)\b/gi;

/**
 * Whether the keywords do anything: Claude Code has to run the turn, and on a
 * Claude model. A `claude-sdk` descriptor routed to another model, or a Claude
 * model behind another harness, reads them as plain words. No model is the
 * CLI's own default, a Claude one.
 */
export function claudeKeywords(protocol: string | undefined, model: string | null | undefined): boolean {
  if (protocol !== 'claude-sdk') return false;
  return model == null || /^(claude|opus|sonnet|haiku|fable|default)(?![a-z0-9])/i.test(model);
}

/** A prompt cut where it is drawn differently: the command it opens with, then each keyword. */
export function promptSegments(text: string, command: string | undefined, keywords: boolean): PromptSegment[] {
  const segments: PromptSegment[] = [];
  const start = command && text.startsWith(command) ? command.length : 0;
  if (start > 0) segments.push({ text: command!, kind: 'command' });
  let at = start;
  if (keywords) {
    for (const match of text.slice(start).matchAll(PROMPT_KEYWORDS)) {
      const index = start + match.index;
      if (index > at) segments.push({ text: text.slice(at, index), kind: 'plain' });
      segments.push({ text: match[0], kind: match[0].toLowerCase() as 'ultrathink' | 'ultracode' });
      at = index + match[0].length;
    }
  }
  if (at < text.length) segments.push({ text: text.slice(at), kind: 'plain' });
  return segments;
}

/**
 * The segments that fall in `[start, end)` of the prompt they were cut from, so
 * a piece of the prompt keeps the keyword boundaries of the whole.
 */
export function sliceSegments(segments: PromptSegment[], start: number, end: number): PromptSegment[] {
  const slice: PromptSegment[] = [];
  let at = 0;
  for (const segment of segments) {
    const from = Math.max(at, start);
    const to = Math.min(at + segment.text.length, end);
    if (from < to) slice.push({ text: segment.text.slice(from - at, to - at), kind: segment.kind });
    at += segment.text.length;
  }
  return slice;
}

/** The Boite command a prompt opens with, drawn in the accent wherever the prompt is shown. */
export function promptCommand(text: string): string | undefined {
  return /^\/(goal-reviewed|goal2?|loop)(?=\s|$)/.exec(text)?.[0];
}

export function answerText(text: string, _live: boolean): string {
  return visibleAnswer(text);
}

/** Only complete paragraphs and fenced blocks enter the timeline while streaming. */
export function paragraphBlocks(text: string, live: boolean): string[] {
  return new ParagraphScan().blocks(text, live);
}

interface ListBlock extends ListMarker {
  start: number;
}

/**
 * paragraphBlocks for a text that grows: a new text that extends the last one
 * resumes at the last complete line, so a delta reads only its own lines. The
 * same array comes back until a paragraph completes. Only complete lines are
 * read, because an unfinished line can open a fence but never close a block.
 */
export class ParagraphScan {
  #read = 0;
  #searched = 0;
  #previous = '';
  #finished = false;
  #epoch: object | undefined;
  #start = 0;
  // ParagraphScan never splits inside a fenced block: keeping FenceScan here
  // guarantees a closing fence after a blank line cannot orphan and swallow
  // following paragraphs, even when indented under a list item.
  #fences = new FenceScan();
  #done: string[] = [];
  // The trailing ordered list can grow across paragraph boundaries. Its
  // source starts below any preceding content, which stays mounted.
  #lastList: ListBlock | null = null;
  #hasListItem = false;
  #tail = '';
  #result: string[] | null = null;
  #drawing = new DrawingScan(false);
  #drawAt = -1;
  #rich = false;

  /** The unfinished paragraph, for disclosures that show live text without parsing it. */
  pending(text: string): string { return blockText(text.slice(this.#start)); }

  /**
   * Reuses the completed-line grammar, speculating only on the unfinished
   * line. `rich` is the rendering's (`renderMarkdown`): without it the native
   * blocks stay code, so they hold nothing back.
   */
  drafting(text: string, rich = false): { text: string; drawing: boolean } {
    if (rich !== this.#rich) this.#rescan(text, rich);
    const at = this.#drawAt >= 0 ? this.#drawAt : this.#drawing.line(text.slice(this.#read), false) ? this.#read : -1;
    return at < 0 ? { text: this.pending(text), drawing: false }
      : { text: blockText(text.slice(this.#start, at)).replace(/\r\n/g, '\n'), drawing: true };
  }

  /** Reads the complete lines of the unfinished paragraph again under the other grammar. */
  #rescan(text: string, rich: boolean): void {
    this.#rich = rich;
    this.#drawing = new DrawingScan(rich);
    this.#drawAt = -1;
    for (let offset = this.#start, end = text.indexOf('\n', offset); end !== -1 && end < this.#read; offset = end + 1, end = text.indexOf('\n', offset)) {
      if (this.#drawing.line(text.slice(offset, end))) { this.#drawAt = offset; return; }
    }
  }

  #listBefore(text: string): ListBlock | null {
    const last = this.#lastList;
    if (!last || !text) return null;
    const item = listLine(text.split('\n', 1)[0]!);
    return item && continuesOrderedList(last, item) ? last : null;
  }

  #completeBlock(text: string, end: number): void {
    const block = blockText(text.slice(this.#start, end));
    const previous = this.#listBefore(block);
    const list = this.#hasListItem ? trailingOrderedList(block, previous) : null;
    let start = previous?.start ?? this.#start;
    if (previous) this.#done.pop();
    if (list && list.startLine > 0) {
      // Content before the list gets a stable block of its own.
      let boundary = this.#start;
      for (let line = 0; line < list.startLine; line += 1) boundary = text.indexOf('\n', boundary) + 1;
      this.#done.push(blockText(text.slice(start, boundary)));
      start = boundary;
    }
    this.#lastList = list ? { ...list.marker, start } : null;
    this.#done.push(start === this.#start ? block : blockText(text.slice(start, end)));
    this.#hasListItem = false;
  }

  /** An epoch is supplied only by a writer that records appends and rotates it on replacement. */
  blocks(text: string, live: boolean, epoch?: object): string[] {
    if (!live && this.#finished && text === this.#previous && this.#result) return this.#result;
    // Once the answer is complete we can tell which formula and table lines
    // consumed apparent fences. Rebuild those paragraphs before placing files.
    const complete = !live && (text.includes('$$') || text.includes('\\[') || text.includes('|'))
      ? inlineGroups(text.split(/\r?\n/)).code : undefined;
    const append = epoch !== undefined && epoch === this.#epoch && text.length >= this.#previous.length;
    if (complete || this.#finished || (epoch !== undefined && epoch !== this.#epoch) || (!append && !text.startsWith(this.#previous))) {
      this.#read = 0;
      this.#searched = 0;
      this.#start = 0;
      this.#fences.reset();
      this.#done = [];
      this.#lastList = null;
      this.#hasListItem = false;
      this.#result = null;
      this.#drawing = new DrawingScan(this.#rich);
      this.#drawAt = -1;
    }
    this.#finished = !live;
    this.#previous = text;
    this.#epoch = epoch;
    let offset = this.#read, row = 0;
    let grew = false;
    for (let end = text.indexOf('\n', this.#searched); end !== -1; end = text.indexOf('\n', offset)) {
      const start = offset;
      const line = text.slice(offset, end);
      if (this.#drawAt < 0 && this.#drawing.line(line)) this.#drawAt = offset;
      offset = end + 1;
      if (!complete) this.#fences.line(line);
      const inside = complete ? complete[row++] : this.#fences.inside;
      if (!inside && !line.trim()) {
        if (start > this.#start) {
          this.#completeBlock(text, offset);
          grew = true;
        }
        this.#start = offset;
        this.#drawing = new DrawingScan(this.#rich);
        this.#drawAt = -1;
      } else this.#hasListItem ||= ITEM.test(line);
    }
    this.#read = offset;
    this.#searched = text.length;
    const tail = live ? '' : blockText(text.slice(this.#start));
    if (this.#result && !grew && tail === this.#tail) return this.#result;
    this.#tail = tail;
    const list = this.#listBefore(tail);
    this.#result = list
      ? [...this.#done.slice(0, -1), blockText(text.slice(list.start))]
      : tail ? [...this.#done, tail] : [...this.#done];
    return this.#result;
  }
}

/** The fences `lib/rich-markdown.ts` draws, or a formula on lines of its own (`lib/markdown.ts`), in any rendering. */
const DRAWN = new Set(['mermaid', 'math', 'view']);
/** The fences it draws only in rich rendering: `lib/native-blocks.ts`. */
const DRAWN_RICH = new Set(['steps', 'options', 'bars', 'stats']);
const DISPLAY_MATH = /^(?:\$\$|\\\[)/;

/**
 * The paragraph an answer is still writing (`ParagraphScan.pending`), cut
 * where a diagram, a formula or a view opens outside another fence: what is
 * written of it would show as source, then jump to a drawing, so a placeholder
 * stands there (`drawing`) until its paragraph is complete.
 */
export function pendingDrawing(tail: string, rich = false): { text: string; drawing: boolean } {
  const lines = tail.split(/\r?\n/);
  const at = drawingLine(lines, rich);
  return at < 0 ? { text: tail, drawing: false } : { text: lines.slice(0, at).join('\n').trimEnd(), drawing: true };
}

/**
 * The first of `lines` where a drawing opens, or -1. They are read as
 * `renderMarkdown` reads them: a fence under the shared grammar, and a quote as a
 * document of its own once its marks are off, so what is held back is what
 * it draws.
 */
function drawingLine(lines: string[], rich: boolean): number {
  const scan = new DrawingScan(rich);
  for (let index = 0; index < lines.length; index++) {
    if (scan.line(lines[index]!)) return index;
  }
  return -1;
}

/** Each contiguous quote is its own document, including its own nested fences. */
class DrawingScan {
  #fences = new FenceScan();
  #quote: DrawingScan | null = null;
  #inList = false;
  readonly #rich: boolean;

  constructor(rich: boolean) { this.#rich = rich; }

  line(line: string, complete = true): boolean {
    // pendingDrawing splits CRLF before descending through quote documents.
    if (line.endsWith('\r')) line = line.slice(0, -1);
    if (this.#fences.inside) {
      if (complete) this.#fences.line(line);
      return false;
    }
    if (!line.trim()) {
      if (complete) { this.#quote = null; this.#inList = false; }
      return false;
    }
    // Mirrors `renderMarkdown`: a fence indented under an open list item is
    // code inside the item, never a drawing, but its lines are still code.
    const fence = openFence(line);
    if (fence && (ITEM.test(line) || (this.#inList && LIST_CONT.test(line)))) {
      if (complete) this.#fences.line(line);
      return false;
    }
    if (fence) {
      if (complete) { this.#fences.line(line); this.#quote = null; this.#inList = false; }
      const kind = fenceLanguage(fence).toLowerCase();
      return DRAWN.has(kind) || (this.#rich && DRAWN_RICH.has(kind));
    }
    if (DISPLAY_MATH.test(line.trim())) {
      if (complete) { this.#quote = null; this.#inList = false; }
      return true;
    }
    if (RULE.test(line) || HEADING.test(line)) {
      if (complete) { this.#quote = null; this.#inList = false; }
      return false;
    }
    const quote = QUOTE.exec(line);
    if (quote) {
      const inner = this.#quote ?? new DrawingScan(this.#rich);
      if (complete) { this.#quote = inner; this.#inList = false; }
      return inner.line(quote[1]!, complete);
    }
    if (complete) {
      this.#quote = null;
      if (ITEM.test(line)) this.#inList = true;
      else if (!(this.#inList && LIST_CONT.test(line))) this.#inList = false;
    }
    return false;
  }
}

/** The core's line for a move the agent asked for itself (`boite thread move`), drawn as a marker, not a message. */
export function movedBy(message: Message): MoveNotice | null {
  if (message.role !== 'system') return null;
  for (const part of message.parts) if (part.type === 'text' && part.moved?.by === 'agent') return part.moved;
  return null;
}

/** The core's line where a mochi's new conversation began (`agents.session.new`), drawn as a marker, not a message. */
export function newConversationOf(message: Message): NewConversationNotice | null {
  if (message.role !== 'system') return null;
  for (const part of message.parts) if (part.type === 'text' && part.newConversation) return part.newConversation;
  return null;
}

/**
 * Whether a user row steered an in-progress turn rather than opening it.
 * When older rows are cut above (`cutAbove`), a turn's opening prompt can sit off-page,
 * so a leading user row that closes its turn or arrived after `turn.startedAt` is steered.
 */
export function isSteeringMessage(
  message: Pick<Message, 'id' | 'role' | 'createdAt'>,
  firstInTurnId: string | undefined,
  cutAbove: boolean,
  closes: boolean,
  turn: Pick<Turn, 'startedAt'> | undefined,
): boolean {
  if (message.role !== 'user') return false;
  if (firstInTurnId !== undefined && firstInTurnId !== message.id) return true;
  return cutAbove && (closes || (turn?.startedAt != null && message.createdAt > turn.startedAt));
}

/**
 * The last non-user row's settled turn in `timeline` that carries a summary line, past
 * new-conversation markers, folded wakes (`folds`), cache pings, queued or running turns,
 * and failed or stopped turns with no answer text: an in-progress or interrupted prompt
 * without an answer leaves the previous settled answer's buttons on a phone, while done
 * tool-only wakes still match `lastLined`.
 */
export function lastAnswerTurn(timeline: readonly Message[], folds: ReadonlyMap<string, unknown>, turns: readonly Pick<Turn, 'id' | 'status' | 'execution'>[]): string | null {
  const empty = new Set<string>();
  for (let index = timeline.length - 1; index >= 0; index--) {
    const message = timeline[index]!;
    if (message.role === 'user' || newConversationOf(message) || folds.has(message.id) || (message.turnId !== null && empty.has(message.turnId))) continue;
    const turn = turns.find(current => current.id === message.turnId);
    if (!turn || turn.execution?.operation === 'keepalive' || turn.status === 'queued' || turn.status === 'running') continue;
    if (turn.status !== 'done' && !hasTurnAnswer(timeline, turn.id)) { empty.add(turn.id); continue; }
    return turn.id;
  }
  return null;
}

/**
 * The done turn whose summary line ends `timeline`, past new-conversation markers, folded wakes (`folds`) and cache
 * pings, which draw none; null when the last line drawn is not a done turn's. `lib/resting-turn.ts` says whether
 * the thread rests at all.
 */
export function lastLined(timeline: readonly Message[], folds: ReadonlyMap<string, unknown>, turns: readonly Pick<Turn, 'id' | 'status' | 'execution'>[]): string | null {
  for (let index = timeline.length - 1; index >= 0; index--) {
    const message = timeline[index]!;
    if (newConversationOf(message) || folds.has(message.id)) continue;
    const turn = turns.find(current => current.id === message.turnId);
    if (!turn || turn.execution?.operation === 'keepalive') continue;
    return turn.status === 'done' ? turn.id : null;
  }
  return null;
}

/** The core's line for a thread the agent started (`boite thread new`). */
export function startedFrom(message: Message): ThreadLink | null {
  if (message.role !== 'system') return null;
  for (const part of message.parts) if (part.type === 'text' && part.started) return part.started;
  return null;
}

/**
 * A move the user made that the agent hears of with the next prompt, for the
 * foot of the open thread: null once that prompt went (its own marker takes
 * over), after a move back, after a move the agent made, and for another thread.
 */
export function pendingMoveOf(thread: Pick<ThreadSummary, 'id' | 'moveNote'> | null, threadId: string): MoveNotice | null {
  if (!thread || thread.id !== threadId) return null;
  return thread.moveNote ?? null;
}

/** Whether the agent wrote any copyable answer text in `turnId`. */
export function hasTurnAnswer(messages: readonly Message[], turnId: string): boolean {
  for (const message of messages) {
    if (message.turnId !== turnId || message.role !== 'assistant') continue;
    for (const part of message.parts) if (part.type === 'text' && visibleAnswer(part.text).trim()) return true;
  }
  return false;
}

/** Everything the agent wrote in one turn, its tool cards left out: what a copy of the answer takes. */
export function turnAnswer(messages: readonly Message[], turnId: string): string {
  return messages
    .filter((message) => message.turnId === turnId && message.role === 'assistant')
    .flatMap((message) => message.parts.flatMap((part) => (part.type === 'text' ? [visibleAnswer(part.text).trim()] : [])))
    .filter(Boolean)
    .join('\n\n');
}

/** The newest turn's answer that has any text, or the empty string. */
export function lastAnswer(messages: readonly Message[]): string {
  // A turn with no text is read once, however many messages it spans.
  const read = new Set<string>();
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i]!;
    if (message.role !== 'assistant' || message.turnId === null || read.has(message.turnId)) continue;
    read.add(message.turnId);
    const text = turnAnswer(messages, message.turnId);
    if (text) return text;
  }
  return '';
}
