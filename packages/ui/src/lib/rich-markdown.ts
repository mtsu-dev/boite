/**
 * Draws the diagrams, formulas and views `lib/markdown.ts` marked
 * (`.md-mermaid`, `.md-math`, `.md-view`, `.md-native`) in a node that shows rendered
 * Markdown, as they arrive in it: the node is watched, so a block an answer
 * completes is drawn on its own.
 *
 * This action is all the startup bundle carries. The drawing code, its styles
 * and the libraries behind it (`lib/rich-markdown-draw.ts`) are imported the
 * first time a node holds something to draw. Until a block is drawn, app.css
 * keeps a placeholder where it goes in place of its source (`data-rich-markdown`
 * scopes that to the nodes this action watches). A block that cannot be drawn
 * shows its source again (`md-source`): when that import fails, a diagram or a
 * view also says it could not be drawn here.
 */
import { strings } from './strings';
import type { MediaItem } from './media-gallery';
import { copySource } from './selection-copy';

type Drawing = typeof import('./rich-markdown-draw');

export interface RichMarkdownOptions {
  /** Shows a drawn diagram over the app (`ImageViewer`). Without it a diagram has no enlarge button. */
  onenlarge?: (item: MediaItem) => void;
  /**
   * The address a ```view block's HTML opens at as a page (`Store.viewBlock`),
   * on the machine that owns the conversation. Without it a view block stays code.
   */
  viewBlock?: (html: string) => Promise<{ ok: true; value: string } | { ok: false; error: string }>;
}

const PENDING = '.md-math:not([data-drawn]), .md-mermaid:not([data-drawn]), .md-view:not([data-drawn]), .md-native:not([data-drawn])';

let drawing: Drawing | null = null;
let loading: Promise<Drawing> | null = null;

/** A failed import is tried again by the next block that needs it: an offline phone may be back online. */
function load(): Promise<Drawing> {
  loading ??= import('./rich-markdown-draw').then(module => drawing = module, (reason: unknown) => { loading = null; throw reason; });
  return loading;
}

export function richMarkdown(node: HTMLElement, options: RichMarkdownOptions = {}) {
  let current = options;
  const settings = () => current;
  node.setAttribute('data-rich-markdown', '');
  // An import that lands after the node is gone (a closed chat, a finished test) draws nothing.
  let live = true;
  const draw = (): void => {
    if (!live || !node.querySelector(PENDING)) return;
    if (!drawing) {
      void load().then(draw, unavailable);
      return;
    }
    for (const element of node.querySelectorAll<HTMLElement>(PENDING)) {
      element.dataset.drawn = '';
      drawing.draw(element, settings);
    }
  };
  // The blocks waiting now show their source; a formula's TeX reads as it is.
  const unavailable = (): void => {
    if (!live) return;
    for (const element of node.querySelectorAll<HTMLElement>(PENDING)) {
      element.dataset.drawn = '';
      element.classList.add('md-source');
      // A formula's TeX and a native block's lines read as they are.
      if (element.classList.contains('md-math') || element.classList.contains('md-native')) continue;
      const line = document.createElement('p');
      line.className = 'md-diagram-error';
      line.dataset.testid = 'diagram-error';
      line.textContent = element.classList.contains('md-view') ? strings.chat.viewBlock.unavailable : strings.chat.diagram.unavailable;
      element.append(line);
    }
  };
  draw();
  let scheduled = false;
  const observer = new MutationObserver((records) => {
    if (scheduled || !live) return;
    let hasElement = false;
    for (const record of records) {
      for (const added of record.addedNodes) {
        if (added.nodeType === 1) { hasElement = true; break; }
      }
      if (hasElement) break;
    }
    if (!hasElement) return;
    scheduled = true;
    queueMicrotask(() => { scheduled = false; draw(); });
  });
  observer.observe(node, { childList: true, subtree: true });
  // A drawing copies as its source, a file chip as its path; any other copy is the browser's own.
  const copy = (event: ClipboardEvent): void => copySource(node, event);
  node.addEventListener('copy', copy);
  return {
    update(next: RichMarkdownOptions = {}) { current = next; },
    destroy() {
      live = false;
      observer.disconnect();
      node.removeEventListener('copy', copy);
    }
  };
}
