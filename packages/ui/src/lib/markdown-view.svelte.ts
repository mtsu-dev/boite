/** How a Markdown file tab shows: its rendered page, its source, or both side by side. */
export type MarkdownView = 'preview' | 'source' | 'split';

interface Pick { view: MarkdownView; single: 'preview' | 'source' }

/**
 * The pick of each file tab, by its conversation's panel and its surface id:
 * it outlives the editor a tab switch unmounts, and two conversations showing
 * the same path keep their own.
 */
const picks = new WeakMap<object, Map<string, Pick>>();

function picksOf(panel: object): Map<string, Pick> {
  let held = picks.get(panel);
  if (!held) {
    held = new Map();
    picks.set(panel, held);
  }
  return held;
}

const MARKDOWN_PATH = /\.(?:md|markdown|mdx|mdown|mkd|mkdn)$/i;

/** A file the panel draws as a page: its language or its extension says Markdown. */
export function isMarkdown(path: string, language: string | null): boolean {
  return language === 'markdown' || MARKDOWN_PATH.test(path);
}

export function pickMarkdownView(panel: object, surfaceId: string, view: MarkdownView): void {
  picksOf(panel).set(surfaceId, { view, single: view === 'split' ? 'preview' : view });
}

/**
 * One file tab's view. A new tab shows the page, or both when it opens at a
 * line: the page alone has no line numbers to point at.
 */
export class MarkdownTab {
  view = $state<MarkdownView>('preview');
  /** The single view the split button goes back to. */
  #single: 'preview' | 'source' = 'preview';
  readonly #held: Map<string, Pick>;
  readonly #id: string;

  constructor(panel: object, surfaceId: string, line: number | undefined) {
    this.#held = picksOf(panel);
    this.#id = surfaceId;
    const held = this.#held.get(surfaceId);
    this.view = held?.view ?? (line !== undefined ? 'split' : 'preview');
    this.#single = held?.single ?? 'preview';
  }

  /** The page and the source swap; from both, the page alone. */
  toggle(): void {
    this.#show(this.view === 'preview' ? 'source' : 'preview');
  }

  /** Both side by side, or back to the view the split was opened from. */
  split(): void {
    this.#show(this.view === 'split' ? this.#single : 'split');
  }

  /** A line asked for on the page alone: the source joins it, since only the source numbers its lines. */
  reveal(): void {
    if (this.view === 'preview') this.#show('split');
  }

  #show(next: MarkdownView): void {
    if (next !== 'split') this.#single = next;
    this.view = next;
    this.#held.set(this.#id, { view: next, single: this.#single });
  }
}
