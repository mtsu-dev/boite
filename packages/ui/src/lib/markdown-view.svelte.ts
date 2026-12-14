/** How a Markdown file tab shows: its rendered page, its source, or both side by side. */
export type MarkdownView = 'preview' | 'source' | 'split';

/** A file tab's surface id names its path, so the pick outlives the editor a tab switch unmounts. */
const picks = new Map<string, MarkdownView>();

const MARKDOWN_PATH = /\.(?:md|markdown|mdx|mdown|mkd|mkdn)$/i;

/** A file the panel draws as a page: its language or its extension says Markdown. */
export function isMarkdown(path: string, language: string | null): boolean {
  return language === 'markdown' || MARKDOWN_PATH.test(path);
}

export function pickMarkdownView(surfaceId: string, view: MarkdownView): void {
  picks.set(surfaceId, view);
}

/**
 * One file tab's view. A new tab shows the page, or both when it opens at a
 * line: the page alone has no line numbers to point at.
 */
export class MarkdownTab {
  view = $state<MarkdownView>('preview');
  /** The single view the split button goes back to. */
  #single: 'preview' | 'source' = 'preview';
  readonly #id: string;

  constructor(surfaceId: string, line: number | undefined) {
    this.#id = surfaceId;
    this.view = picks.get(surfaceId) ?? (line !== undefined ? 'split' : 'preview');
    if (this.view !== 'split') this.#single = this.view;
  }

  /** The page and the source swap; from both, the page alone. */
  toggle(): void {
    this.#show(this.view === 'preview' ? 'source' : 'preview');
  }

  /** Both side by side, or back to the view the split was opened from. */
  split(): void {
    this.#show(this.view === 'split' ? this.#single : 'split');
  }

  #show(next: MarkdownView): void {
    if (next !== 'split') this.#single = next;
    this.view = next;
    picks.set(this.#id, next);
  }
}
