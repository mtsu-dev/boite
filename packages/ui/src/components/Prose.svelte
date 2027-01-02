<script lang="ts">
  import { onDestroy } from 'svelte';
  import { renderBlock } from '../lib/markdown';
  import { workspace } from '../lib/workspace.svelte';
  import { ParagraphScan, answerText } from '../lib/message-display';
  import { strings } from '../lib/strings';
  import { featureOn } from '../lib/features.svelte';
  import type { Store } from '../lib/store.svelte';
  import { fileChecks, linkMenu as fileMenu, openLink, type LinkContext } from '../lib/file-open.svelte';
  import { glides } from '../lib/motion';
  import Draft from './Draft.svelte';
  import TypingIndicator from './TypingIndicator.svelte';
  import { selectionClicks } from '../lib/selection-clicks';
  import { longPress } from '../lib/long-press';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { copyText as writeText } from '../lib/clipboard';
  import { writeClipboardLater } from '../lib/live-input';
  import type { Message } from '@boite/contracts';
  import { answerPieces, filePart, placedCaption, viewAt, viewPart, type AnswerPiece } from '../lib/inline-view';
  import InlineView from './InlineView.svelte';
  import ChatFile from './ChatFile.svelte';
  import GoneFile from './GoneFile.svelte';
  import { richMarkdown, type RichMarkdownOptions } from '../lib/rich-markdown';
  import { viewerHost, type Gallery, type MediaItem } from '../lib/media-gallery';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { experimentOn } from '../lib/experiments.svelte';
  import { incidentLinks } from '../lib/incident-mentions.svelte';

  /**
   * `views` are the pages and files the answer's turn published (`turnViews`):
   * a line of the answer that names one (`answerPieces`) draws it there, a
   * file with the line's caption under it, and the text around it becomes a
   * bubble above it and another under it.
   */
  let { text, live = false, typing = false, bubble = false, joined, headed = false, anchor: elsewhere, store, threadId, views, revision }: {
    text: string; live?: boolean; typing?: boolean; bubble?: boolean | 'plain'; store?: Store; threadId?: string; views?: readonly Message[]; revision?: object;
    /** Set on one slice of a long answer cut in rows: its bubble continues the row above, the row below, or both. `line`: so does its first paragraph. */
    joined?: { above: boolean; below: boolean; line?: boolean };
    /** Set on one slice that starts inside a table: the header it draws again is not read a second time by a search (`lib/find.ts`). */
    headed?: boolean;
    /** Set on one slice of a long answer: goes to the heading `id` when another slice draws it. */
    anchor?: (id: string) => void;
  } = $props();
  const directLinks = $derived(featureOn('open-chat-links'));
  const rich = $derived(featureOn('chat-artifacts') || directLinks);
  let opening = false;
  function follow(event: MouseEvent): void {
    const button = event.target;
    if (button instanceof HTMLButtonElement && button.matches('.code-block > .copy')) {
      const pre = button.previousElementSibling;
      if (pre instanceof HTMLPreElement) void copy(pre, button);
      return;
    }
    const anchor = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[href]') : null;
    if (!anchor || workspace.followThreadLink(event, store, threadId)) return;
    if (!anchor.dataset.filePath) {
      const href = anchor.getAttribute('href');
      if (href?.startsWith('#')) {
        try {
          const id = decodeURIComponent(href.slice(1));
          const heading = host?.querySelector(`[id="${CSS.escape(id)}"]`);
          if (heading) { event.preventDefault(); heading.scrollIntoView({ block: 'nearest', behavior: glides() ? 'smooth' : 'auto' }); }
          else if (elsewhere) { event.preventDefault(); elsewhere(id); }
        } catch { /* A malformed fragment is not a local file. */ }
      }
      return;
    }
    event.preventDefault();
    openFile(anchor.dataset.filePath, anchor.dataset.fileLine);
  }
  /** What a file link's click and menu need: the Store and thread it belongs to, and the viewer. */
  function linkContext(): LinkContext | null {
    if (!store || !threadId) return null;
    return { store, threadId, directLinks, show: showMedia };
  }
  function openFile(written: string, line: string | undefined): void {
    const context = linkContext();
    if (opening || !context) return;
    opening = true;
    void openLink(context, written, line ? Number(line) : undefined)
      .catch(reason => store?.reportError(reason, 'minor'))
      .finally(() => { opening = false; });
  }
  /**
   * A file or thread link's own menu, in place of the webview's: its "Copy
   * link" gave the `#file` placeholder, never the path (#779). A long press
   * opens it on a phone (`longPress`).
   */
  // A web link has a menu of its own too: without one, a right click on it would open nothing (webview-menu.ts).
  const MENU_LINK = 'a[data-file-path], a[data-thread-address], a[href^="http:"], a[href^="https:"]';
  const hasMenu = (target: Element) => target.closest(MENU_LINK) !== null;
  function linkMenu(event: MouseEvent): void {
    const anchor = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>(MENU_LINK) : null;
    if (!anchor) return;
    const thread = anchor.dataset.threadAddress;
    if (thread) {
      contextMenu.open(event, [{ id: 'copy', label: strings.chat.copyThreadAddress }], () => void copyText(thread));
      return;
    }
    if (!anchor.dataset.filePath) {
      const href = anchor.href;
      contextMenu.open(event, [{ id: 'open', label: strings.chat.openLink }, { id: 'copy', label: strings.chat.copyLink }],
        (id) => { if (id === 'open') anchor.click(); else void copyText(href); });
      return;
    }
    const context = linkContext();
    if (!context) return;
    const line = anchor.dataset.fileLine;
    const menu = fileMenu(context, anchor.dataset.filePath!, line ? Number(line) : undefined, text => void copyText(text), reason => store?.reportError(reason, 'minor'));
    contextMenu.open(event, menu.items, menu.pick);
  }
  /** The path is looked up after the pick: the write starts within the gesture, which Safari's clipboard requires. */
  async function copyText(text: string | Promise<string>): Promise<void> {
    try { await writeClipboardLater(Promise.resolve(text)); } catch (reason) { store?.reportError(reason, 'minor'); }
  }
  // The scan resumes where the last delta stopped instead of reading the answer again.
  const scan = new ParagraphScan();
  const answer = $derived(answerText(text, live));
  let blocks = $derived(scan.blocks(answer, live, revision));
  // Completed blocks keep their DOM, and in the unfinished one only the last lines change on a delta.
  // Its text stays plain until complete, so partial Markdown cannot rebuild earlier blocks.

  type Group = { kind: 'text'; key: string; blocks: Array<{ key: string; block: string }> } | { kind: 'view'; key: string; message: Message; caption: string };
  /**
   * The answer cut at the pages it places: runs of text, each its own bubble,
   * and the views between them. A line naming no view of the turn stays text.
   * Null when the turn published no page. Otherwise the answer is drawn this
   * way from its first word, so the line that places a page, once written,
   * adds the page and a bubble under it without drawing again what is above.
   */
  const groups = $derived.by((): Group[] | null => {
    if (!views?.length || !store || !threadId) return null;
    const pieces = answerPieces(blocks) ?? blocks.map((block, index): AnswerPiece => ({ kind: 'text', key: String(index), block }));
    const out: Group[] = [];
    for (const piece of pieces) {
      const message = piece.kind === 'view' ? viewAt(views, piece.path) : null;
      if (message && piece.kind === 'view') { out.push({ kind: 'view', key: `${piece.key}:${message.id}`, message, caption: placedCaption(piece.line) }); continue; }
      const block = piece.kind === 'text' ? piece.block : piece.line;
      const last = out.at(-1);
      if (last?.kind === 'text') last.blocks.push({ key: piece.key, block });
      else out.push({ kind: 'text', key: piece.key, blocks: [{ key: piece.key, block }] });
    }
    return out;
  });
  /** A diagram, formula or view being written shows as a placeholder, not as its source. */
  const drafting = $derived.by(() => {
    void blocks;
    if (!live) return { parts: [], drawing: false };
    const draft = scan.draft(answer, rich);
    // A partial page link waits until its view can replace it.
    return views?.length && !draft.drawing && /^ {0,3}!\[[^\n]*$/.test(draft.text) ? { parts: [], drawing: false } : draft;
  });
  const hasPending = $derived(drafting.parts.length > 0 || drafting.drawing);

  let host = $state<HTMLDivElement>();

  /**
   * A diagram or file opens in the timeline's viewer, or in one of its own
   * (a file preview, a plan). Diagrams have an object URL to give back, while
   * media links load their URL when the viewer opens.
   */
  const viewers = viewerHost();
  /** Who the file links of this answer ask whether their file is there (`fileChecks`). */
  const linkOwner = () => ({ store, threadId });
  /** The `!123` this answer names, read in its thread's project on its own Store (`incidentLinks`). */
  const mentionLinks = $derived({ store, threadId, on: experimentOn('incidents') });
  let viewing = $state<Gallery | null>(null);
  function showMedia(item: MediaItem): void {
    const gallery = { items: [item], index: 0 };
    if (viewers) {
      viewers.open(gallery);
      if (item.src) viewers.release(item.src);
      return;
    }
    closeViewer();
    viewing = gallery;
  }
  /** A ```view block opens as a page the conversation's machine serves. */
  const drawing = $derived.by((): RichMarkdownOptions => {
    const owner = store;
    return { onenlarge: showMedia, viewBlock: owner ? html => owner.viewBlock(html) : undefined };
  });
  function closeViewer(): void {
    const src = viewing?.items[0]?.src;
    if (src) URL.revokeObjectURL(src);
    viewing = null;
  }
  onDestroy(closeViewer);

  /** The label says it landed and goes back on the way out, so nothing times it. */
  async function copy(pre: HTMLPreElement, button: HTMLButtonElement): Promise<void> {
    const code = pre.querySelector('code');
    if (!await writeText((code ?? pre).textContent ?? '')) {
      button.textContent = strings.common.copy;
      store?.reportError(strings.errors.clipboard, 'minor');
      return;
    }
    button.textContent = strings.chat.copied;
    const reset = () => {
      button.textContent = strings.common.copy;
      button.removeEventListener('pointerleave', reset);
      button.removeEventListener('blur', reset);
    };
    button.addEventListener('pointerleave', reset);
    button.addEventListener('blur', reset);
  }
</script>

{#snippet writing()}{#if drafting.parts.length}{#key blocks.length}<div class="draft" data-testid="paragraph-pending"><Draft parts={drafting.parts} /></div>{/key}{/if}{#if drafting.drawing}<div class="drawing-pending" role="status" aria-label={strings.chat.drawingPending} data-testid="drawing-pending"></div>{/if}{#if typing && text.trim().length > 0}<TypingIndicator />{/if}{/snippet}

{#if groups && store && threadId}
  {@const end = groups.at(-1)}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="flow" data-testid="text-part" bind:this={host} use:selectionClicks use:longPress={hasMenu} use:richMarkdown={drawing} use:fileChecks={linkOwner} use:incidentLinks={mentionLinks} onclick={follow} oncontextmenu={linkMenu}>
    {#each groups as group (group.key)}
      {#if group.kind === 'view'}
        {@const file = filePart(group.message)}
        {@const view = viewPart(group.message)}
        {@const gone = file?.gone ? file : view?.gone ? view : null}
        {#if file || gone}
          <!-- A file the answer places: its card where the line stood, the line's caption under it. -->
          <figure class="placed-file" data-testid="placed-file">
            {#if gone}<GoneFile name={gone.name} mimeType={gone.mimeType} />{:else if file}<ChatFile {file} {store} {threadId} messageId={group.message.id} partIndex={0} />{/if}
            {#if group.caption && group.caption !== (file ?? gone)?.name && group.caption !== (file ?? gone)?.source}<figcaption data-testid="placed-file-caption">{group.caption}</figcaption>{/if}
          </figure>
        {:else}
          <InlineView part={view!} {store} {threadId} messageId={group.message.id} partIndex={0} />
        {/if}
      {:else}
        <!-- A slice of a cut answer joins the slices around it at its continuous ends: its first and its last run of text. -->
        <div class="prose" class:live class:answer-plain={bubble === 'plain'} class:answer-bubble={bubble === true} class:joined-above={joined?.above && group === groups[0]} class:same-line={joined?.line && group === groups[0]} class:headed={headed && group === groups[0]} class:joined-below={joined?.below && group === end} data-testid="text-run">
          {#each group.blocks as piece (piece.key)}
            <div class="paragraph" data-testid="paragraph">{@html renderBlock(piece.block, rich, strings.common.copy)}</div>
          {/each}{#if group === end}{@render writing()}{/if}
        </div>
      {/if}
    {/each}
    {#if end?.kind !== 'text' && (hasPending || (typing && text.trim().length > 0))}
      <div class="prose" class:live class:answer-plain={bubble === 'plain' && hasPending} class:answer-bubble={bubble === true && hasPending} data-testid="text-run">{@render writing()}</div>
    {/if}
  </div>
{:else}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="prose" class:live class:answer-plain={bubble === 'plain' && (blocks.length > 0 || hasPending)} class:answer-bubble={bubble === true && (blocks.length > 0 || hasPending)} class:joined-above={joined?.above} class:same-line={joined?.line} class:headed class:joined-below={joined?.below} data-testid="text-part" bind:this={host} use:selectionClicks use:longPress={hasMenu} use:richMarkdown={drawing} use:fileChecks={linkOwner} use:incidentLinks={mentionLinks} onclick={follow} oncontextmenu={linkMenu}>
    {#each blocks as block, index (index)}
      <!-- Completed Markdown blocks stay mounted while the pending paragraph changes. -->
      <div class="paragraph" data-testid="paragraph">{@html renderBlock(block, rich, strings.common.copy)}</div>
    {/each}{@render writing()}
  </div>
{/if}
{#if viewing}{@const view = viewing}<Deferred part={parts.ImageViewer} floating>{#snippet children(ImageViewer)}<ImageViewer items={view.items} index={view.index} onclose={closeViewer} />{/snippet}</Deferred>{/if}

<style>
  /* The answer is the content: it reads one clear step above the tool rows and
     meta around it, at the size the composer types (app.css). */
  .prose {
    word-break: break-word;
    font-size: var(--text-reading);
    line-height: var(--leading-reading);
  }

  /* An answer cut by the pages it places: its text keeps the reading measure,
     each page takes the whole column, as far from the text as two messages are. */
  .flow {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--chat-message-gap);
  }

  .flow > .prose { max-width: min(100%, var(--prose)); }

  /* A placed file keeps the card it has under an answer; its caption reads as a note on it.
     It takes the column: a player sized in percent would otherwise shrink to the file's name. */
  .placed-file {
    margin: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-width: 100%;
  }

  .placed-file figcaption {
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    line-height: 1.4;
    text-wrap: pretty;
    max-width: min(100%, var(--prose));
  }
  /* A drawn block lays out to the width it is given, so its run takes the measure, not its text's width. */
  .flow > .prose:has(:global(.md-native)) { align-self: stretch; }

  /* `pretty` keeps a paragraph from ending on one stranded word. */
  .prose :global(p) {
    white-space: pre-wrap;
    text-wrap: pretty;
    margin: 0 0 var(--chat-block-gap);
  }

  .prose :global(p:last-child) {
    margin-bottom: 0;
  }

  /* `#` to `####` arrive as h3 to h6 (lib/markdown.ts) and step down in size,
     so a section reads above its subsections. A heading sits closer to what it
     names than to what it follows. */
  .prose :global(h3),
  .prose :global(h4),
  .prose :global(h5),
  .prose :global(h6) {
    font-size: 1em;
    line-height: 1.35;
    letter-spacing: -0.005em;
    margin: 22px 0 8px;
  }

  /* The smallest heading still stands one step over the text it heads, in the titles' weight. */
  .prose :global(:is(h3, h4, h5, h6)) { font-weight: var(--weight-title); }
  .prose :global(h3) { font-size: 1.3em; letter-spacing: -0.015em; }
  .prose :global(h4) { font-size: 1.15em; letter-spacing: -0.01em; }
  .prose :global(:is(h5, h6)) { font-size: 1.075em; }
  .prose :global(h6) { color: var(--color-muted-foreground); }

  /* A heading alone in its block: its own bottom margin replaces the block gap under it. */
  .paragraph > :global(:is(h3, h4, h5, h6):last-child) { margin-bottom: -4px; }
  .paragraph:first-child > :global(:is(h3, h4, h5, h6):first-child) { margin-top: 0; }

  .prose :global(ul),
  .prose :global(ol) {
    margin: 0 0 var(--chat-block-gap);
    padding-left: 24px;
  }

  .prose :global(li) {
    text-wrap: pretty;
    margin: 4px 0;
  }

  .prose :global(li::marker) { color: var(--color-muted-foreground); }

  .prose :global(code) {
    font-family: var(--font-mono);
    font-size: 0.875em;
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background: var(--color-code-background);
    color: var(--color-code-foreground);
    border: 1px solid var(--color-border);
  }

  .prose :global(pre) {
    margin: 0 0 var(--chat-block-gap);
    padding: 12px 14px;
    font-size: var(--text-sm);
    line-height: 1.6;
    border-radius: var(--radius-md);
    background: var(--color-code-background);
    color: var(--color-code-foreground);
    border: 1px solid var(--color-border);
    overflow: auto;
  }

  /* The button sits over the block's top right corner and shows for a pointer
     or for the keyboard, never in a capture of the answer at rest. */
  .prose :global(.code-block) {
    position: relative;
  }

  .prose :global(.code-block .copy) {
    position: absolute;
    top: 8px;
    right: 8px;
    opacity: 0;
    transition: opacity var(--dur-2) var(--ease-out-quint);
  }

  .prose :global(.code-block:hover .copy),
  .prose :global(.code-block:focus-within .copy) {
    opacity: 1;
  }

  /* A touch screen has no hover to reveal it: the button stays in view, on the
     block's own fill so the first line of code does not show through it. As tall
     as a block of one line, it stands within its edge, and the code scrolls out from under it. */
  @media (hover: none) {
    .prose :global(.code-block .copy) { top: 1px; right: 1px; opacity: 1; background: var(--color-code-background); }
    .prose :global(.code-block pre) { padding-right: 76px; }
  }

  .prose :global(pre code) {
    font-size: inherit;
    padding: 0;
    border: none;
    background: transparent;
    white-space: pre;
  }

  .prose :global(a) {
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-decoration-color: color-mix(in oklch, currentColor 45%, transparent);
    text-underline-offset: 3px;
    transition: text-decoration-color var(--dur-2) var(--ease-out-quint);
  }

  .prose :global(a:hover) { text-decoration-color: currentColor; }
  /* A thread or a file named in code stays neutral like every other one: its underline says it is a link. */
  .prose :global(code a) { color: inherit; }

  /* A file that is not there keeps the words the agent wrote and loses the
     underline: a click still says where it was looked for. */
  .prose :global(a.file-link[data-missing]) { text-decoration: none; }

  /* A long press opens the link's own menu, not the phone's preview of `#file`. */
  .prose :global(a[data-file-path]), .prose :global(a[data-thread-address]) { -webkit-touch-callout: none; }

  .prose :global(ul ul),
  .prose :global(ol ol),
  .prose :global(ul ol),
  .prose :global(ol ul) {
    margin: 2px 0 0;
  }

  /* A task box reads as a mark, never as a control: it takes no pointer. */
  .prose :global(li.task) {
    list-style: none;
    margin-left: -18px;
  }

  .prose :global(li.task input) {
    width: 13px;
    height: 13px;
    margin: 0 4px 0 0;
    vertical-align: -2px;
    accent-color: var(--color-foreground);
    pointer-events: none;
  }

  .prose :global(blockquote) {
    margin: 0 0 var(--chat-block-gap);
    padding: 8px 12px;
    border-radius: var(--radius-md);
    background: var(--color-surface-2);
    color: var(--color-muted-foreground);
  }

  .prose :global(blockquote > :last-child) {
    margin-bottom: 0;
  }

  .prose :global(hr) {
    border: none;
    border-top: 1px solid var(--color-border);
    margin: 14px 0;
  }

  .prose :global(del) {
    color: var(--color-muted-foreground);
  }

  /* A table sits in the text flow: no box or ground, a hairline under each row, its first
     column on the text's left edge. It takes its content's width up to the column's and its cells wrap their text
     to stay inside it. Only what cannot break, a long path or too many columns,
     scrolls inside the table: a table box ignores overflow, so it is a block here,
     or a wide one pans the whole conversation on a phone. */
  .prose :global(table) {
    display: block;
    width: max-content;
    max-width: 100%;
    overflow-x: auto;
    overscroll-behavior-x: contain;
    margin: 0 0 var(--chat-block-gap);
    border-collapse: separate;
    border-spacing: 0;
    font-size: var(--text-sm);
    line-height: 1.5;
  }

  .prose :global(th),
  .prose :global(td) {
    padding: 6px 10px;
    text-align: left;
    vertical-align: top;
    border-bottom: 1px solid var(--color-border);
    /* The app's data tables keep a row on one line; an answer's table wraps at
       spaces. Not inside a word: the reading text's break-word would let the
       table split a short one to narrow a column, so a path too long for the
       column scrolls instead. */
    white-space: normal;
    word-break: normal;
  }

  .prose :global(:is(th, td):first-child) { padding-left: 0; }

  .prose :global(th) {
    font-weight: 600;
    color: var(--color-muted-foreground);
  }

  .prose :global(tbody tr:last-child td) {
    border-bottom: none;
  }

  .paragraph + :is(.paragraph, .draft) { margin-top: var(--chat-block-gap); }
  /* A long answer cut in rows (lib/timeline-rows.ts) stays one bubble: a slice
     drops the edge it shares with the next one and reaches up through the
     block gap between their rows, where the paragraph gap would have been.
     Every slice takes the whole reading measure: one of them alone fits its
     own blocks, and a short last slice drew narrower than the slices above
     it. A text long enough to be cut has a paragraph that fills the measure,
     so the whole answer was that wide unsplit. */
  .prose:is(.joined-above, .joined-below) { width: auto; }
  .prose.joined-above {
    margin-top: calc(-1 * var(--chat-block-gap));
    padding-top: var(--chat-block-gap);
    border-top: 0;
    border-top-left-radius: 0;
    border-top-right-radius: 0;
  }
  /* Cut at a line break of a paragraph, its next line follows as if it were not. */
  .prose.joined-above.same-line { padding-top: 0; }
  .prose.joined-below {
    padding-bottom: 0;
    border-bottom: 0;
    border-bottom-left-radius: 0;
    border-bottom-right-radius: 0;
  }
  /* Nothing holds the margin of a code block or a table that ends the slice: it opened a gap under the bubble. */
  .prose.joined-below > .paragraph:last-child > :global(:last-child),
  .prose.joined-below > .paragraph:last-child > :global(.code-block:last-child > pre) { margin-bottom: 0; }
  /* Only a paragraph the answer starts to write eases in. One it completes, or
     one mounted from the history as a scroll brings its message back into the
     window, is already there: animating it hid what was being read, and made
     every scroll restyle each paragraph it reached. */
  .draft { animation: paragraph-in var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  @keyframes paragraph-in { from { opacity: 0; transform: translateY(3px); } to { opacity: 1; transform: translateY(0); } }
  /* Four paragraphs a second ease in without a pause, each at the full rate of the monitor: not beside a game. As a
     duration, or the one being written would ease in again for the reader who comes back. */
  :global([data-at-rest]) .draft { animation-duration: 0s; }
  @media (prefers-reduced-motion: reduce) { .draft { animation: none; } }
</style>
