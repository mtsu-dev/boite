import { closeDraftUndo, type EditingHost } from './composer-editing';
import { checkpoint, foldInto, lastStep, settled, type ComposerSnapshot } from './composer-history';
import { DRAFT_STASH_KEY } from './prefs';
import { noteTyping } from './question-reply.svelte';
import type { Store } from './store.svelte';
import { draftKey } from './store/drafts.svelte';

/**
 * Puts all the words that are not the person's yet in the box. False when
 * these were changed meanwhile: they are the person's now, and none was
 * written. Null when the box takes none for now. `joined` words go on with the
 * one before them, without a space.
 */
export type Write = (words: string, joined?: boolean) => boolean | null;

/** The message box as a dictation needs it. */
export interface SpokenBox {
  text(): string;
  selection(): { start: number; end: number };
  /** Writes the whole text. `step` makes what was there one to undo back to; the writes after it, and what is typed between them, are undone with it. */
  write(text: string, selection: { start: number; end: number }, step: boolean): void;
  /** Its conversation is gone, and its words with it. A machine that answers anew on another address has none of its boxes for a moment. */
  gone?(): boolean;
  /** Somebody speaks here, or is done: a draft they leave stays meanwhile, though it holds no word yet. */
  hold?(speaks: boolean): void;
}

/** What names the box of a composer: all drafts share one key, and only the open one has it. */
export function boxName(store: Store, key: string): string {
  return key === DRAFT_STASH_KEY && store.draft ? draftKey(store.draft) : key;
}

/** The box this dictation began in: another one on screen since is never written to. */
export function spokenBox(host: EditingHost): SpokenBox {
  const { store, key } = host, name = boxName(store, key), draft = name === key ? null : name;
  const open = () => draft === null || boxName(store, key) === draft;
  const kept = () => open() ? store.composerStates[key] : store.draftInput(draft!);
  const state = () => kept() ?? host.state;
  let first: ComposerSnapshot | undefined;
  const box = () => (host.box?.isConnected && (host.shown?.() ?? key) === key && open() ? host.box : undefined);
  return {
    gone: () => store.connection === 'ready' && !kept() && (draft !== null || !store.rowOf(key)),
    hold(speaks) { if (draft !== null) store.holdDraft(draft, speaks); },
    text: () => state().text,
    selection() {
      const at = box();
      if (at && at.value === state().text) return { start: at.selectionStart, end: at.selectionEnd };
      const end = state().text.length;
      return state().selection ?? { start: end, end };
    },
    write(text, selection, step) {
      const input = state(), at = box();
      if (open()) noteTyping(store, key);
      if (step) { if (open()) closeDraftUndo(key); checkpoint(input); first = lastStep(input); } else if (first) foldInto(input, first);
      if (open()) store.editComposerText(key, text); else input.text = text;
      input.selection = selection;
      settled(input);
      if (!at) return;
      at.value = text;
      at.setSelectionRange(selection.start, selection.end);
      host.moved(selection.end);
      // A box taller than its room follows the words.
      if (selection.end === text.length) at.scrollTop = at.scrollHeight;
    },
  };
}

/**
 * The words of one dictation, written in the message box while they are
 * spoken: from the caret on, in place of what was selected. Each better
 * hearing of them replaces the one before. The person may write meanwhile:
 * around the words, these follow; inside them, the words are theirs from then
 * on, and what is said next comes after.
 */
export class SpokenWords {
  /** Where the words are in the text this wrote last. */
  private start: number;
  private end: number;
  /** How many of these letters are the space that keeps the next word apart. */
  private trail = 0;
  private last: string;
  /** What was selected, and gives its place to the words. */
  private replaced: string;
  private written = false;
  /** The person made the words before these theirs: a caret beside them is where they write. */
  private taken = false;

  constructor(private box: SpokenBox) {
    ({ start: this.start, end: this.end } = box.selection());
    this.last = box.text();
    // The name of a picture stands for its file: the words come after it.
    if (/\[Image [1-9]\d*\]/.test(this.last.slice(this.start, this.end))) {
      this.start = this.end;
      box.write(this.last, { start: this.end, end: this.end }, false);
    }
    this.replaced = this.last.slice(this.start, this.end);
  }

  /** Puts these words in the place of those before them. Says no, and writes nothing, when the person took those. */
  write(words: string, joined = false): boolean {
    if (this.follow()) return false;
    const before = this.last.slice(0, this.start), after = this.last.slice(this.end);
    const lead = joined || before === '' || /\s$/.test(before) ? '' : ' ', trail = /^[\p{L}\p{N}]/u.test(after) ? ' ' : '';
    const text = before + lead + words + trail + after, caret = this.start + lead.length + words.length;
    const { start, end } = this.box.selection();
    // Only a caret at the end of the words goes along with them: one the person put elsewhere stays with the letters it was beside.
    const stays = this.written || this.taken, until = this.end - this.trail;
    const moved = (at: number) => at < this.start || (at === this.start && stays) ? at
      : at > until ? at + text.length - this.last.length
      : at < until && this.written ? Math.min(at, caret) : caret;
    if (text !== this.last || !this.written) this.box.write(text, { start: moved(start), end: moved(end) }, !this.written);
    this.end = text.length - after.length;
    this.trail = trail.length;
    this.last = text;
    this.written = true;
    return true;
  }

  /** Takes the words out again, and puts back what they replaced. Undo brings them back. */
  discard(): void {
    if (!this.written || this.follow()) return;
    const back = this.start + this.replaced.length, { start, end } = this.box.selection();
    const moved = (at: number) => at < this.start ? at : at > this.end ? at - this.end + back : back;
    this.box.write(this.last.slice(0, this.start) + this.replaced + this.last.slice(this.end), { start: moved(start), end: moved(end) }, true);
    this.written = false;
  }

  /** Goes along with what was written around the words since. Says whether the words themselves were changed. */
  private follow(): boolean {
    const was = this.last, now = this.box.text();
    if (now === was) return false;
    const grew = now.length - was.length, most = Math.min(now.length, was.length);
    let head = 0, tail = 0;
    while (head < most && now[head] === was[head]) head++;
    while (tail < most && now[now.length - 1 - tail] === was[was.length - 1 - tail]) tail++;
    this.last = now;
    if (tail >= was.length - this.start) { this.start += grew; this.end += grew; return false; }
    if (head >= this.end) return false;
    const taken = this.written;
    this.taken = taken && now !== '';
    this.start = this.end = Math.max(this.end - this.trail, was.length - Math.min(tail, most - head)) + grew;
    this.replaced = '';
    this.trail = 0;
    this.written = false;
    return taken;
  }
}
