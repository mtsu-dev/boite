<script lang="ts">
  import Notice from './Notice.svelte';
  import WindowList from './WindowList.svelte';
  // One file per tab: a text editor with a gutter and a save, a picture with
  // zoom and pan, the native player for a sound or a video, and a download for
  // anything else. Everything reaches the disk through the core, never through
  // the browser's own file system.
  import { tick, untrack } from 'svelte';
  import { AtSign, Download, Maximize2, Minus, Plus, Save, Scan, CircleAlert, FileX } from '@lucide/svelte';
  import type { FileContent } from '@boite/contracts';
  import { bytes } from '../lib/format';
  import { baseName } from '../lib/right-panel.svelte';
  import type { BoundPanel, Surface } from '../lib/right-panel.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import SurfaceHead from './SurfaceHead.svelte';
  import { panelTools } from '../lib/panel-tools.svelte';
  import { decodeBase64, saveAttachmentUrl } from '../lib/attachment-save';
  import { fileKind } from '../lib/file-links';
  import { desktopShell } from '../lib/shell-platform';
  import { errorText } from '../lib/errors';
  import { addMentionFromPanel, mentionText, type MentionSource } from '../lib/composer-mention.svelte';
  import { codeLanguage, codeRow, highlightCode } from '../lib/code-highlight';

  let { store, surface, panel }: { store: Store; surface: Surface; panel: BoundPanel } = $props();

  /** The editor's own line box, in pixels: the gutter and the highlight do this maths. */
  const LINE = 20;
  /** The padding both the gutter and the text start under. */
  const PAD = 6;
  const MIN_SCALE = 0.1;
  const MAX_SCALE = 20;
  const STEP = 1.25;
  /** Past this many lines a paired device's list mounts only the lines near its view. */
  const WINDOW_LINES = 1000;
  /** One unwrapped read-only line, `--text-xs` at a line height of 1.6: what an unmeasured row is worth. */
  const ROW = 21;

  let content = $state<FileContent | null>(null);
  let problem = $state<string | null>(null);
  /**
   * The file is not there, or is no regular file (a socket, a pipe, a device the tree lists):
   * a page of its own, with the path, rather than the core's error.
   */
  let missing = $state<'gone' | 'special' | null>(null);
  let loading = $state(false);

  // The editor
  let area = $state<HTMLTextAreaElement | undefined>(undefined);
  let offset = $state(0);
  let horizontal = $state(0);
  let colored = $state.raw<string[] | null>(null);

  $effect(() => {
    // The editor's textarea shows a lone CR as a line break (its value turns it into LF), so the colors
    // painted under it break there too. The read-only list splits rows on LF alone, as `codeRow` reads them.
    const text = content?.kind === 'text' ? (store.owner ? draft.replace(/\r(?!\n)/g, '\n') : draft) : null;
    const grammar = language;
    colored = null;
    if (text === null || grammar === null) return;
    let cancelled = false;
    const timer = setTimeout(() => {
      void highlightCode(text, grammar).then(lines => { if (!cancelled) colored = lines; })
        .catch(() => { /* Keep the editable plain text when a grammar cannot load. */ });
    }, 100);
    return () => { cancelled = true; clearTimeout(timer); };
  });

  // The image viewer
  let natural = $state<{ width: number; height: number } | null>(null);
  let scale = $state(1);
  let left = $state(0);
  let top = $state(0);
  let fitted = $state(true);
  let viewport = $state<HTMLDivElement | undefined>(undefined);
  let dragFrom: { x: number; y: number } | null = null;

  let threadId = $derived(store.openThread?.id ?? null);
  let path = $derived(surface.path ?? null);
  const tools = panelTools();
  /**
   * A head under 420 px gives the file's name the room of its type and of
   * Save's word (its icon stays, named by its tooltip): "markdown" and
   * "Enregistrer" took the whole head at the strip's `tight` width and cut
   * the name to its last letters.
   */
  const brief = $derived(!!tools && tools.room > 0 && tools.room < 420);
  /** The open file, named in the message box from the head's button: the phone's and the keyboard's way to what a drag of its tab does. */
  let mention = $derived<MentionSource | null>(path ? { kind: 'file', store, path } : null);
  let mentionable = $derived(mention !== null && mentionText(mention, store) !== null);
  const language = $derived(codeLanguage(path ?? '', content?.kind === 'text' ? content.language : null));
  /**
   * What the disk last confirmed and the edit over it, both held by the panel
   * for the file rather than by this editor: one mounted while another's save
   * was out learns what that save wrote, and a tab switch keeps the edit. The
   * dirty dot is the distance between them.
   */
  let stored = $derived(content?.kind === 'text' ? ((path === null ? undefined : panel.disk(path)) ?? content.text) : '');
  let draft = $derived(content?.kind === 'text' ? (panel.draft(surface.id) ?? stored) : '');
  let dirty = $derived(content?.kind === 'text' && draft !== stored);
  /** This very text is leaving: another edit can be saved behind it. */
  let saving = $derived(dirty && path !== null && panel.outgoing(path) === draft);
  let readOnly = $derived(content?.kind === 'text' && (content.truncated || !store.owner));
  let lines = $derived(content?.kind === 'text' ? draft.split('\n') : []);
  let lineCount = $derived(lines.length);
  /** A line the file does not have draws no band: an agent can name one past the end. */
  let highlight = $derived(
    surface.line !== undefined && surface.line >= 1 && surface.line <= lineCount ? surface.line : null
  );

  function directory(full: string): string {
    const cut = full.lastIndexOf('/');
    return cut < 0 ? '' : full.slice(0, cut + 1);
  }

  async function load(id: string, wanted: string): Promise<void> {
    loading = true;
    const answer = await panel.read(
      wanted,
      () => store.readFile(id, wanted),
      (read) => (read.ok && read.value.kind === 'text' ? read.value.text : null)
    );
    loading = false;
    // The tab may have been asked for another file while the call was out.
    if (threadId !== id || path !== wanted) return;
    if (!answer.ok) {
      content = null;
      missing = /is not a file/.test(answer.error) ? 'special' : /does not exist|no longer a directory/.test(answer.error) ? 'gone' : null;
      problem = missing === 'special' ? fill(strings.files.notRegularDetail, { path: wanted })
        : missing === 'gone' ? fill(strings.files.notFoundDetail, { path: wanted, folder: store.openThread?.cwd ?? '' })
        : fill(strings.files.readFailed, { reason: answer.error });
      return;
    }
    missing = null;
    problem = null;
    content = answer.value;
    if (answer.value.kind === 'text') {
      // An edit made before this tab was last unmounted comes back over the
      // disk's text, and the dirty dot with it.
      offset = 0;
    } else {
      natural = null;
      fitted = true;
    }
  }

  /**
   * A PDF the core sent with its bytes, drawn from them in the browser's own
   * viewer as the chat draws one: its ticket only downloads. Only bytes that
   * start as a PDF get there.
   */
  let pdf = $state('');
  $effect(() => {
    const file = content;
    if (file?.kind !== 'binary' || file.mime !== 'application/pdf' || !file.data) return;
    const body = decodeBase64(file.data);
    if (new TextDecoder().decode(body.subarray(0, 5)) !== '%PDF-') return;
    const url = URL.createObjectURL(new Blob([body], { type: 'application/pdf' }));
    pdf = url;
    return () => { URL.revokeObjectURL(url); pdf = ''; };
  });

  /** Where the app saved the file shown: the binary's Download then says so. */
  let saved = $state<{ path: string; at: string } | null>(null);

  /** A text file leaves as what the editor shows, unsaved edits included, through the browser's own download. */
  function downloadText(): void {
    if (content?.kind !== 'text') return;
    const url = URL.createObjectURL(new Blob([draft], { type: 'text/plain;charset=utf-8' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = baseName(content.path);
    link.click();
    // Firefox and Safari start the download after this task, so the URL lives a second.
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  /**
   * The app saves a file it cannot show into Downloads, as it does a file of
   * the chat: its webview would hand the link to the system browser. A
   * browser downloads it through the link itself.
   */
  async function downloadBinary(event: MouseEvent, file: { path: string; url: string }): Promise<void> {
    if (!desktopShell()) return;
    event.preventDefault();
    try {
      const result = await saveAttachmentUrl(baseName(file.path), file.url, false);
      if (result) saved = { path: result.path, at: file.path };
    } catch (reason) { store.error = errorText(reason); }
  }

  async function save(): Promise<void> {
    const id = threadId;
    const wanted = path;
    const file = content;
    if (id === null || wanted === null || file?.kind !== 'text' || readOnly || !dirty || saving) return;
    // The panel sends it once the file's write out answered, and settles the
    // draft from the disk, not from this editor: a key typed meanwhile, here or
    // in an editor mounted after this one was closed, stays a draft.
    const { text, answer } = await panel.save(wanted, draft, (sent) => store.writeFile(id, wanted, sent));
    if (!answer.ok) {
      missing = null;
      problem = fill(strings.files.writeFailed, { reason: answer.error });
      return;
    }
    problem = null;
    content = { ...file, text, bytes: answer.value.bytes, modifiedAt: answer.value.modifiedAt };
  }

  /**
   * The edit, held by the panel rather than by this component: a tab switch, a
   * hidden panel or another thread unmounts the editor, and the text typed
   * since the last save used to go with it.
   */
  function edit(text: string): void {
    if (path !== null) panel.edited(path, text);
  }

  /** Tab writes two spaces rather than leaving the editor for the next control. */
  function onEditorKey(event: KeyboardEvent): void {
    if (!readOnly && (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 's') {
      // Saving belongs to the focused editor; elsewhere Ctrl+S folds the sidebar.
      event.preventDefault();
      event.stopPropagation();
      void save();
      return;
    }
    if (event.key !== 'Tab' || event.ctrlKey || event.metaKey || event.altKey) return;
    const node = area;
    if (!node || readOnly) return;
    event.preventDefault();
    const start = node.selectionStart;
    const end = node.selectionEnd;
    edit(`${draft.slice(0, start)}  ${draft.slice(end)}`);
    void tick().then(() => node.setSelectionRange(start + 2, start + 2));
  }

  function clamp(value: number): number {
    return Math.min(MAX_SCALE, Math.max(MIN_SCALE, value));
  }

  function box(): { width: number; height: number } {
    const rect = viewport?.getBoundingClientRect();
    return { width: rect?.width ?? 0, height: rect?.height ?? 0 };
  }

  /** The whole picture inside the surface, measured rather than left to `object-fit`. */
  function fit(): void {
    const size = natural;
    if (!size || size.width === 0 || size.height === 0) return;
    const { width, height } = box();
    // jsdom lays nothing out, so a box of nothing keeps the picture at its size.
    // A bitmap smaller than the panel stays at 100%: enlarged, a 48 px logo opened at 871% and blurred.
    const vector = content?.kind === 'image' && content.mime === 'image/svg+xml';
    const next = width > 0 && height > 0 ? Math.min(width / size.width, height / size.height, vector ? Infinity : 1) : 1;
    scale = clamp(next);
    left = (width - size.width * scale) / 2;
    top = (height - size.height * scale) / 2;
    fitted = true;
  }

  /** A new scale with one point of the viewport held still under it. */
  function zoomAt(next: number, x: number, y: number): void {
    const to = clamp(next);
    if (to === scale) return;
    left = x - (x - left) * (to / scale);
    top = y - (y - top) * (to / scale);
    scale = to;
    fitted = false;
  }

  function zoomBy(factor: number): void {
    const { width, height } = box();
    zoomAt(scale * factor, width / 2, height / 2);
  }

  function actual(): void {
    const { width, height } = box();
    zoomAt(1, width / 2, height / 2);
    fitted = false;
  }

  function onImageLoad(event: Event): void {
    const node = event.currentTarget as HTMLImageElement;
    natural = { width: node.naturalWidth, height: node.naturalHeight };
    fit();
  }

  function onWheel(event: WheelEvent): void {
    if (!natural) return;
    event.preventDefault();
    const rect = viewport?.getBoundingClientRect();
    zoomAt(scale * Math.pow(0.999, event.deltaY), event.clientX - (rect?.left ?? 0), event.clientY - (rect?.top ?? 0));
  }

  function onPointerDown(event: PointerEvent): void {
    if (!natural || event.button !== 0) return;
    event.preventDefault();
    dragFrom = { x: event.clientX - left, y: event.clientY - top };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent): void {
    if (dragFrom === null) return;
    left = event.clientX - dragFrom.x;
    top = event.clientY - dragFrom.y;
    fitted = false;
  }

  function onPointerUp(event: PointerEvent): void {
    if (dragFrom === null) return;
    dragFrom = null;
    (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
  }

  // On mount, and again whenever the tab is asked for another path.
  $effect(() => {
    const id = threadId;
    const wanted = path;
    if (id === null || wanted === null) return;
    untrack(() => void load(id, wanted));
  });

  // The line whoever opened the tab named, brought to the middle of the view.
  // It runs again when the same tab is asked for another line.
  $effect(() => {
    const line = highlight;
    const node = area;
    if (line === null || !node || content?.kind !== 'text') return;
    const wanted = Math.max(0, PAD + (line - 1) * LINE - node.clientHeight / 2);
    node.scrollTop = wanted;
    offset = node.scrollTop;
  });

  // The same line in the read-only view a paired device gets.
  let lineList = $state<HTMLElement | undefined>(undefined);
  let windowed = $derived(!store.owner && lineCount > WINDOW_LINES);
  let lineNumbers = $derived(windowed ? Array.from({ length: lineCount }, (_, index) => index + 1) : []);
  /** Measured row heights, by key. A new text or width keys every row anew, so the heights measured for another go. */
  const lineHeights = new Map<string, number>();
  let resized = $state(0);
  let revisions = 0;
  let lineKey = $derived.by(() => {
    void lines;
    void resized;
    const revision = ++revisions;
    return (line: number) => `${revision}:${line}`;
  });
  let reveals = 0;

  /**
   * Brings a line of the windowed list into view, mounted or not: the list moves by the
   * estimated height of the lines above it, then aligns the row each frame until the rows
   * mounted around it are measured and it stays put. `start` puts the share `within` of the
   * row above the top edge. The reader's own scroll ends it.
   */
  async function reveal(list: HTMLElement, line: number, block: 'center' | 'start', within = 0): Promise<void> {
    const token = ++reveals;
    const key = lineKey;
    let above = 0;
    for (let at = 1; at < line; at++) above += lineHeights.get(key(at)) ?? ROW;
    list.scrollTop = block === 'center' ? above - list.clientHeight / 2 : above;
    const stop = () => { if (token === reveals) reveals++; };
    const inputs = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const;
    for (const input of inputs) list.addEventListener(input, stop, { passive: true });
    const frame = () => new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    try {
      let moved = true;
      for (let frames = 0; frames < 20; frames++) {
        await frame();
        if (token !== reveals || !list.isConnected) return;
        const node = list.querySelector<HTMLElement>(`[data-line="${line}"]`);
        if (!node) continue;
        const row = node.getBoundingClientRect();
        const view = list.getBoundingClientRect().top + list.clientTop;
        const off = row.top - view + (block === 'center' ? (row.height - list.clientHeight) / 2 : within * row.height);
        if (Math.abs(off) < 1 && !moved) return;
        moved = Math.abs(off) >= 1;
        if (moved) list.scrollTop += off;
      }
    } finally {
      for (const input of inputs) list.removeEventListener(input, stop);
    }
  }

  $effect(() => {
    const line = highlight;
    const list = lineList;
    if (line === null || !list) return;
    if (!untrack(() => windowed)) {
      list.querySelector<HTMLElement>(`[data-line="${line}"]`)?.scrollIntoView?.({ block: 'center' });
      return;
    }
    untrack(() => void reveal(list, line, 'center'));
    return () => { reveals++; };
  });

  // A turned phone or a dragged panel wraps the lines anew: the line at the top stays there. This observer is made
  // before the list's own, so it reads that line from the heights measured at the old width, before they change.
  let listWidth: number | null = null;
  let rewrap = 0;
  const widths = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(([entry]) => {
    const list = lineList;
    const next = Math.round(entry?.contentRect.width ?? 0);
    if (!list || entry?.target !== list || listWidth === null || next === listWidth) { listWidth = next; return; }
    listWidth = next;
    const rows = list.firstElementChild;
    const view = list.getBoundingClientRect().top + list.clientTop;
    const y = rows ? view - rows.getBoundingClientRect().top : list.scrollTop;
    const key = lineKey;
    let line = 1, top = 0;
    for (; line < lineCount && top + (lineHeights.get(key(line)) ?? ROW) <= y; line++) top += lineHeights.get(key(line)) ?? ROW;
    const within = Math.max(0, y - top) / (lineHeights.get(key(line)) ?? ROW);
    cancelAnimationFrame(rewrap);
    rewrap = requestAnimationFrame(() => {
      resized++;
      void reveal(list, line, 'start', within);
    });
  });
  $effect(() => {
    const list = lineList;
    if (!list || !windowed || !widths) return;
    listWidth = null;
    widths.observe(list);
    return () => { widths.unobserve(list); cancelAnimationFrame(rewrap); };
  });
  $effect(() => () => widths?.disconnect());

  // The picture follows the panel's width: a fitted one is fitted again.
  $effect(() => {
    const node = viewport;
    if (!node || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      if (fitted) fit();
    });
    observer.observe(node);
    return () => observer.disconnect();
  });
</script>


<div class="file-surface" data-testid="file-panel" data-path={path ?? ''} data-kind={content?.kind ?? ''}>
  <SurfaceHead>
    <span class="path" title={path ?? ''} data-testid="file-path">
      <span class="dir">{directory(path ?? '')}</span><span class="base">{baseName(path ?? '')}</span>
    </span>
    {#if dirty}
      <span class="dot" title={strings.files.unsaved} aria-label={strings.files.unsaved} data-testid="file-dirty"></span>
    {/if}
    <span class="spacer"></span>

    {#if content?.kind === 'image'}
      <button
        type="button"
        class="ghost small icon"
        title={strings.files.zoomOut}
        aria-label={strings.files.zoomOut}
        data-testid="file-zoom-out"
        onclick={() => zoomBy(1 / STEP)}
      >
        <Minus size={13} strokeWidth={1.75} />
      </button>
      <span class="percent ui-label" data-testid="file-zoom">{Math.round(scale * 100)}%</span>
      <button
        type="button"
        class="ghost small icon"
        title={strings.files.zoomIn}
        aria-label={strings.files.zoomIn}
        data-testid="file-zoom-in"
        onclick={() => zoomBy(STEP)}
      >
        <Plus size={13} strokeWidth={1.75} />
      </button>
      <button
        type="button"
        class="ghost small icon"
        title={strings.files.fit}
        aria-label={strings.files.fit}
        data-testid="file-fit"
        onclick={fit}
      >
        <Maximize2 size={13} strokeWidth={1.75} />
      </button>
      <button
        type="button"
        class="ghost small icon"
        title={strings.files.actual}
        aria-label={strings.files.actual}
        data-testid="file-actual"
        onclick={actual}
      >
        <Scan size={13} strokeWidth={1.75} />
      </button>
    {/if}

    {#if content}
      <span class="details">
        {#if content.kind === 'image' && natural}
          <span class="meta ui-label" data-testid="file-natural">
            {fill(strings.files.natural, { width: String(natural.width), height: String(natural.height) })}
          </span>
        {:else if content.kind === 'text' && (content.language || language)}
          <span class="meta ui-label" class:gone={brief} data-testid="file-language">{content.language ?? language}</span>
        {/if}
        <span class="meta ui-label" data-testid="file-size">{bytes(content.bytes)}</span>
      </span>
    {/if}

    {#if mentionable}
      <button
        type="button"
        class="ghost small icon"
        data-testid="file-add-to-message"
        title={strings.mention.addToMessage}
        aria-label={strings.mention.addToMessage}
        onclick={() => { if (mention) addMentionFromPanel(store, mention, panel); }}
      >
        <AtSign size={13} strokeWidth={1.75} />
      </button>
    {/if}

    {#if content?.kind === 'text'}
      <button
        type="button"
        class="ghost small icon"
        data-testid="file-download-text"
        title={strings.files.download}
        aria-label={strings.files.download}
        onclick={downloadText}
      >
        <Download size={13} strokeWidth={1.75} />
      </button>
    {/if}

    {#if content?.kind === 'text' && !readOnly}
      <button
        type="button"
        class="small"
        data-testid="file-save"
        aria-label={saving ? strings.files.saving : strings.common.save}
        title={saving ? strings.files.saving : strings.common.save}
        disabled={!dirty || saving}
        onclick={() => void save()}
      >
        <Save size={13} strokeWidth={1.75} />
        <span class="ui-label" class:gone={brief}>{saving ? strings.files.saving : strings.common.save}</span>
      </button>
    {/if}
  </SurfaceHead>

  {#if problem !== null && missing}
    <div class="problem"><Notice icon={FileX} tone="caution" testid="file-missing" title={missing === 'special' ? strings.files.notRegular : strings.files.notFound} detail={problem} /></div>
  {:else if problem !== null}
    <div class="problem"><Notice icon={CircleAlert} tone="danger" testid="file-error" detail={problem} /></div>
  {:else if path === null}
    <p class="notice">{strings.files.noFile}</p>
  {:else if content === null}
    <p class="notice">{loading ? strings.files.readingFile : strings.files.noFile}</p>
  {:else if content.kind === 'text'}
    {#if content.truncated}
      <p class="notice" data-testid="file-truncated">{strings.files.truncated}</p>
    {:else if readOnly}
      <p class="notice" data-testid="file-readonly">{strings.files.readOnly}</p>
    {/if}
    {#snippet numbered(line: number, text: string)}
      <span class="line-number" aria-hidden="true">{line}</span>
      <!-- highlightCode escapes the file and emits only token spans. -->
      <span class="line-text code-syntax">{#if colored?.[line - 1] !== undefined}{@html colored[line - 1]}{:else}{codeRow(text)}{/if}</span>
    {/snippet}
    {#if windowed}
    <!-- A long file mounts only the lines near the view, each still told where it sits in the whole. -->
    <div role="list" class="lines mono" data-testid="file-lines" aria-label={strings.files.editorLabel} bind:this={lineList}>
      <WindowList items={lineNumbers} keyOf={lineKey} scrollRoot={lineList} estimate={ROW} measurements={lineHeights}>
        {#snippet row(line)}
          <div role="listitem" class="line" class:on={line === highlight} data-testid="file-line" data-line={line}
            aria-posinset={line} aria-setsize={lineCount}>{@render numbered(line, lines[line - 1] ?? '')}</div>
        {/snippet}
      </WindowList>
    </div>
    {:else if !store.owner}
    <!-- A paired device only reads: no editor, and lines that wrap to the
         panel's width, each under its own number, so a phone never scrolls sideways. -->
    <ol class="lines mono" data-testid="file-lines" aria-label={strings.files.editorLabel} bind:this={lineList}>
      {#each lines as text, index (index)}
        <li class="line" class:on={index + 1 === highlight} data-testid="file-line" data-line={index + 1}>{@render numbered(index + 1, text)}</li>
      {/each}
    </ol>
    {:else}
    <div class="code" data-testid="file-editor" style="--line: {LINE}px; --pad: {PAD}px">
      <div class="gutter" aria-hidden="true">
        <div class="numbers" style="transform: translateY({-offset}px)">
          {#each Array.from({ length: lineCount }, (_, index) => index + 1) as at (at)}
            <span class="num" class:on={at === highlight} data-testid="file-line" data-line={at}>{at}</span>
          {/each}
        </div>
      </div>
      {#if highlight !== null}
        <div
          class="band"
          data-testid="file-highlight"
          data-line={highlight}
          style="top: calc(var(--pad) + {(highlight - 1) * LINE - offset}px)"
        ></div>
      {/if}
      <div class="editor" class:colored={colored !== null}>
        {#if colored !== null}
          <div class="paint" aria-hidden="true">
            <!-- highlightCode escapes the file and emits only token spans. -->
            <pre class="code-syntax" data-testid="file-syntax" data-language={language}
              style:transform={`translate(${-horizontal}px, ${-offset}px)`}>{@html colored.join('\n')}<br /></pre>
          </div>
        {/if}
        <textarea
        class="text mono"
        data-own-scroll
        wrap="off"
        spellcheck="false"
        aria-label={strings.files.editorLabel}
        data-testid="file-text"
        readonly={readOnly}
        bind:this={area}
        bind:value={() => draft, edit}
        onkeydown={onEditorKey}
        onscroll={() => { offset = area?.scrollTop ?? 0; horizontal = area?.scrollLeft ?? 0; }}
      ></textarea>
      </div>
    </div>
    {/if}
  {:else if content.kind === 'image'}
    <!-- The picture is placed by hand: `object-fit` would hide the numbers the
         zoom, the pan and the 1:1 button all work on. -->
    <div
      class="viewport"
      data-testid="file-viewport"
      data-wheel-zoom={natural ? '' : undefined}
      bind:this={viewport}
      onwheel={onWheel}
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointercancel={onPointerUp}
      ondblclick={() => (fitted ? actual() : fit())}
      role="presentation"
    >
      <img
        class="picture"
        src={content.url}
        alt={strings.files.picture}
        data-testid="file-image"
        draggable="false"
        style="left: {left}px; top: {top}px; width: {(natural?.width ?? 0) * scale}px; height: {(natural?.height ?? 0) * scale}px"
        onload={onImageLoad}
      />
    </div>
  {:else if content.kind === 'video'}
    <div class="player">
      <!-- svelte-ignore a11y_media_has_caption -->
      <video class="media" controls preload="metadata" src={content.url} data-testid="file-video"></video>
    </div>
  {:else if content.kind === 'audio'}
    <div class="player">
      <audio class="media sound" controls preload="metadata" src={content.url} data-testid="file-audio"></audio>
    </div>
  {:else if pdf}
    {@const binary = content}
    <iframe class="pdf" title={baseName(content.path)} src={pdf} referrerpolicy="no-referrer" data-testid="file-pdf"></iframe>
    <div class="pdf-foot">
      <a class="download" href={content.url} download={baseName(content.path)} data-testid="file-download" title={saved?.at === content.path ? saved.path : undefined} onclick={(event) => downloadBinary(event, binary)}>
        <Download size={13} strokeWidth={1.75} />
        <span class="ui-label">{saved?.at === content.path ? strings.artifacts.saved : strings.files.download}</span>
      </a>
    </div>
  {:else}
    {@const binary = content}
    <div class="blob" data-testid="file-binary">
      <p class="notice">{fileKind(content.path) === 'archive' ? strings.files.archive : strings.files.binary}</p>
      <p class="meta">{bytes(content.bytes)}</p>
      <a class="download" href={content.url} download={baseName(content.path)} data-testid="file-download" title={saved?.at === content.path ? saved.path : undefined} onclick={(event) => downloadBinary(event, binary)}>
        <Download size={13} strokeWidth={1.75} />
        <span class="ui-label">{saved?.at === content.path ? strings.artifacts.saved : strings.files.download}</span>
      </a>
    </div>
  {/if}
</div>

<style>
  .file-surface { display: flex; flex-direction: column; min-height: 0; height: 100%; }

  .path {
    min-width: 0;
    flex: 0 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }

  /* `direction: rtl` keeps the file name in view when the path is cut; each
     span reads left to right again so the text itself is not reversed. */
  .dir,
  .base {
    direction: ltr;
    unicode-bidi: embed;
  }

  .dir {
    color: var(--color-subtle);
  }

  .base {
    color: var(--color-foreground);
  }

  .dot {
    width: 6px;
    height: 6px;
    flex: none;
    border-radius: 50%;
    background: var(--color-live);
  }

  .spacer {
    flex: 1;
    min-width: 4px;
  }

  .details { display: contents; }

  /* The desktop tab already names the file. Stack its details before they
     can push the final action past the edge of a narrow panel. */
  @container right-panel (width < 480px) {
    :global(.in-strip) .path { flex: 1; }
    :global(.in-strip) .spacer,
    :global(.in-strip) .path:has(~ .percent) { display: none; }
    :global(.in-strip) .details { display: grid; gap: 4px; min-width: 0; }
    :global(.in-strip) .percent ~ .details { margin-inline: auto; }
    :global(.in-strip) .meta { font-size: var(--text-xs); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  }
  @container right-panel (width < 340px) {
    :global(.in-strip) .path { display: none; }
    :global(.in-strip) .details { margin-right: auto; }
  }

  .meta,
  .percent {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  /* In a narrow strip the file's name and Save come first: the type and
     Save's word go (`brief`), then the size. */
  .gone,
  :global(.surface-head.tighter) .meta { display: none; }

  .percent {
    min-width: 40px;
    text-align: center;
  }

  button.small { gap: 4px; display: inline-flex; align-items: center; flex: none; }

  .notice {
    margin: 0;
    padding: 6px 12px;
    flex: none;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }

  .problem {
    flex: none;
    padding: 6px 8px;
  }

  /* -------------------------------------------------------------- the editor */

  .code {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    line-height: var(--line);
  }

  .gutter {
    flex: none;
    width: 44px;
    padding: var(--pad) 8px var(--pad) 0;
    overflow: hidden;
    border-right: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-subtle);
    text-align: right;
    user-select: none;
    z-index: 2;
  }

  .num { display: block; height: var(--line); font-variant-numeric: tabular-nums; }

  .num.on {
    color: var(--color-foreground);
    font-weight: 600;
  }

  /* The band sits under the transparent text, so the highlighted line reads
     without a second copy of the file drawn over it. */
  .band {
    position: absolute;
    left: 44px;
    right: 0;
    height: var(--line);
    background: var(--color-selection);
    pointer-events: none;
    z-index: 0;
  }

  .text {
    flex: 1;
    min-width: 0;
    height: auto;
    padding: var(--pad) 10px;
    border: none;
    border-radius: 0;
    background: transparent;
    color: var(--color-foreground);
    font-family: inherit;
    font-size: inherit;
    line-height: inherit;
    /* Soft wrap off: a long line scrolls sideways rather than folding, which is
       what keeps a line number honest. */
    white-space: pre;
    overflow: auto;
    resize: none;
    z-index: 1;
    width: 100%;
    height: 100%;
    tab-size: 2;
  }

  .editor { position: relative; flex: 1; min-width: 0; min-height: 0; }
  .paint { position: absolute; inset: 0; overflow: hidden; pointer-events: none; }
  .paint pre { margin: 0; padding: var(--pad) 10px; width: max-content; min-width: 100%;
    font: inherit; line-height: inherit; white-space: pre; tab-size: 2; }
  /* Follows the editor's scroll: reduced motion's blanket transition would paint each step a frame late. */
  .code-syntax { transition-property: none; }
  .colored .text { color: transparent; caret-color: var(--color-foreground); }
  .colored .text::selection { color: transparent; background: var(--color-selection); }

  .text:focus-visible {
    outline: none;
  }

  /* Long lines run past the side: the editor keeps the app's native bars, drawn
     whether or not the pointer nears them, so a cut line reads as one that
     continues (the edge thumbs only show near an edge). */
  :global(:root.edge-scrollbars) .text { scrollbar-width: auto; }
  :global(:root.edge-scrollbars) .text::-webkit-scrollbar { display: block; width: 10px; height: 10px; }

  /* ------------------------------------------------- the read-only line view */

  .lines {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 6px 0;
    overflow-y: auto;
    overflow-x: hidden;
    list-style: none;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface-2);
    font-size: var(--text-xs);
    line-height: 1.6;
  }

  .line {
    display: flex;
    align-items: flex-start;
  }

  .line.on {
    background: var(--color-selection);
  }

  .line-number {
    flex: none;
    width: 44px;
    padding-right: 8px;
    text-align: right;
    color: var(--color-subtle);
    font-variant-numeric: tabular-nums;
    user-select: none;
  }

  .line.on .line-number { color: var(--color-foreground); font-weight: 600; }

  .line-text {
    flex: 1;
    min-width: 0;
    padding-right: 10px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    tab-size: 2;
  }

  /* ------------------------------------------------------------- the picture */

  .viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    border-top: 1px solid var(--color-border);
    touch-action: none;
    cursor: grab;
    /* The checkerboard is what tells a transparent picture from a white one. */
    background-color: var(--color-surface-2);
    background-image:
      linear-gradient(45deg, var(--color-surface-3) 25%, transparent 25%),
      linear-gradient(-45deg, var(--color-surface-3) 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, var(--color-surface-3) 75%),
      linear-gradient(-45deg, transparent 75%, var(--color-surface-3) 75%);
    background-size: 16px 16px;
    background-position:
      0 0,
      0 8px,
      8px -8px,
      -8px 0;
  }

  .viewport:active {
    cursor: grabbing;
  }

  .picture {
    position: absolute;
    /* The size is the one the zoom computed, never the browser's own fit. */
    image-rendering: auto;
    user-select: none;
  }

  /* --------------------------------------------------------- the two players */

  .player {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 12px;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface-2);
  }

  .media {
    max-width: 100%;
    max-height: 100%;
  }

  .sound {
    width: 100%;
  }

  .pdf { flex: 1; min-height: 0; width: 100%; border: 0; border-top: 1px solid var(--color-border); background: var(--color-surface-2); }
  .pdf-foot { flex: none; padding: 6px 12px; border-top: 1px solid var(--color-border); }

  .blob {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 10px 12px;
    border-top: 1px solid var(--color-border);
  }

  .blob .meta { margin: 0; padding: 0 0 4px; color: var(--color-muted-foreground); }

  .download {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: var(--control-sm);
    padding: 0 10px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: var(--text-xs);
    text-decoration: none;
  }

  .download:hover {
    background: var(--color-surface-3);
  }
</style>
