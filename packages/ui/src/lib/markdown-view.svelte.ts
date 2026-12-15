/** How a Markdown file tab shows: its rendered page, its source, or both side by side. */
export type MarkdownView = 'preview' | 'source' | 'split';

interface Pick { view: MarkdownView; single: 'preview' | 'source'; asked?: object }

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
  /** The tab as last opened: the panel makes a new one for each line asked for. */
  #asked: object | undefined;
  readonly #held: Map<string, Pick>;
  readonly #id: string;

  constructor(panel: object, surface: { id: string; line?: number }) {
    this.#held = picksOf(panel);
    this.#id = surface.id;
    const held = this.#held.get(surface.id);
    this.view = held?.view ?? (surface.line !== undefined ? 'split' : 'preview');
    this.#single = held?.single ?? 'preview';
    this.#asked = held ? held.asked : surface;
    this.ask(surface);
  }

  /**
   * The tab opened again. A line asked for while it shows the page alone brings
   * the source beside it, since only the source numbers its lines; coming back
   * to the tab keeps the view.
   */
  ask(surface: { line?: number }): void {
    if (surface === this.#asked) return;
    this.#asked = surface;
    if (surface.line !== undefined && this.view === 'preview') this.#show('split');
    else this.#keep();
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
    this.#keep();
  }

  #keep(): void {
    this.#held.set(this.#id, { view: this.view, single: this.#single, asked: this.#asked });
  }
}
