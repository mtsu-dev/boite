<script lang="ts">
  import Notice from './Notice.svelte';
  // The working directory as a tree. One `files.list` per directory, on the
  // expand and never before: a repository with ten thousand files costs the
  // same as a small one until someone opens a folder.
  import { tick, untrack } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { ChevronRight, File, FileAudio, FileImage, FileText, FileVideo, Folder, FolderOpen, FolderTree, RefreshCw, CircleAlert, Search } from '@lucide/svelte';
  import { FILES_LIST_MAX, type FileEntry } from '@boite/contracts';
  import { bytes } from '../lib/format';
  import type { BoundPanel, Surface } from '../lib/right-panel.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { atOrUnder, fileListings } from '../lib/file-listings';
  import { whenIdle } from '../lib/idle';
  import SurfaceHead from './SurfaceHead.svelte';
  import PanelListRow from './PanelListRow.svelte';
  import EmptyState from './EmptyState.svelte';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { longPress } from '../lib/long-press';
  import { separator } from '../lib/menu';
  import { ADD_MENTION, addMentionFromPanel, mentionItems, startMentionDrag, type MentionSource } from '../lib/composer-mention.svelte';

  let { store, surface, panel }: { store: Store; surface: Surface; panel: BoundPanel } = $props();

  /** One entry per directory already read, keyed by its path. The root is the empty key. */
  const loaded = new SvelteMap<string, FileEntry[]>();
  let expanded = $state<Record<string, boolean>>({});
  let reading = $state(0);
  /** What the last refused directory answered, shown in the surface rather than as a toast. */
  let problem = $state<string | null>(null);
  let filter = $state('');
  let cursor = $state(0);
  /**
   * The tree is still opening on the path it was asked for: no row is marked
   * until that one is, so the mark lands once instead of moving from the
   * first row while the panel fades in.
   */
  let placing = $state(0);
  let list = $state<HTMLDivElement | undefined>(undefined);
  type Visit = { id: string; cwd: string; listings: ReturnType<typeof fileListings> };
  let visit: Visit | null = null;
  const refreshing = new Map<string, () => void>();

  let threadId = $derived(store.openThread?.id ?? null);

  /** The name of the working directory itself, whichever separator the core wrote; a draft's own folder is Drafts'. */
  let rootName = $derived.by(() => {
    const projectId = store.openThread?.projectId;
    if (projectId && store.projects.find((project) => project.id === projectId)?.kind === 'drafts') return strings.drafts.name;
    const cwd = store.openThread?.cwd ?? '';
    const parts = cwd.split(/[\\/]/).filter((part) => part !== '');
    return parts[parts.length - 1] ?? strings.files.noRoot;
  });

  /** The whole working directory, shown under the head while its name is pressed. */
  let showPath = $state(false);

  /** A directory the core cut at its own limit: the footer says so once. */
  let capped = $derived([...loaded.values()].some((entries) => entries.length >= FILES_LIST_MAX));

  interface Row {
    entry: FileEntry;
    depth: number;
  }

  const IMAGES = ['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif', 'svg', 'ico', 'bmp'];
  const VIDEOS = ['mp4', 'webm', 'mov', 'mkv', 'avi', 'm4v'];
  const SOUNDS = ['wav', 'mp3', 'ogg', 'flac', 'm4a', 'aac', 'opus'];
  const TEXTS = [
    'ts', 'tsx', 'js', 'jsx', 'mjs', 'cjs', 'svelte', 'md', 'json', 'css', 'html', 'txt',
    'yml', 'yaml', 'toml', 'rs', 'py', 'sh', 'ps1', 'sql', 'lock', 'xml', 'svg'
  ];

  /** What a row draws for a file, from the only thing a listing carries: its name. */
  function kindOf(name: string): 'image' | 'video' | 'audio' | 'text' | 'other' {
    const dot = name.lastIndexOf('.');
    const extension = dot < 0 ? '' : name.slice(dot + 1).toLowerCase();
    if (extension === 'svg') return 'image';
    if (IMAGES.includes(extension)) return 'image';
    if (VIDEOS.includes(extension)) return 'video';
    if (SOUNDS.includes(extension)) return 'audio';
    if (TEXTS.includes(extension)) return 'text';
    return 'other';
  }

  /** The loaded rows, narrowed by the filter. A directory stays for a match under it. */
  function collect(path: string, depth: number, word: string): Row[] {
    const out: Row[] = [];
    for (const entry of loaded.get(path) ?? []) {
      const children =
        entry.kind === 'dir' && expanded[entry.path] === true ? collect(entry.path, depth + 1, word) : [];
      const hit = word === '' || entry.name.toLowerCase().includes(word);
      if (!hit && children.length === 0) continue;
      out.push({ entry, depth });
      out.push(...children);
    }
    return out;
  }

  let rows = $derived(collect('', 0, filter.trim().toLowerCase()));

  function refreshAtIdle(path: string): void {
    if (refreshing.has(path)) return;
    refreshing.set(path, whenIdle(() => {
      refreshing.delete(path);
      void read(path, true);
    }));
  }

  async function read(path: string, again = false): Promise<void> {
    const owner = visit;
    if (!owner || (!again && loaded.has(path))) return;
    const cached = !again && owner.listings.peek(owner.id, owner.cwd, path);
    if (cached) {
      loaded.set(path, cached);
      refreshAtIdle(path);
      return;
    }
    reading += 1;
    try {
      const answer = await owner.listings.read(owner.id, owner.cwd, path);
      if (visit !== owner || threadId !== owner.id || (store.openThread?.cwd ?? '') !== owner.cwd || fileListings(store) !== owner.listings) return;
      if (answer.ok) { loaded.set(path, answer.value); problem = null; }
      else {
        if (answer.inaccessible) for (const directory of loaded.keys()) if (atOrUnder(directory, path)) loaded.delete(directory);
        problem = answer.error;
      }
    } finally { reading -= 1; }
  }

  /** Every ancestor is already known from the path. Ask for missing directories together. */
  function openAt(path: string): () => void {
    const owner = visit;
    const paths = [''];
    const opened = { ...expanded };
    let at = '';
    for (const part of path.split('/').filter((one) => one !== '')) {
      at = at === '' ? part : `${at}/${part}`;
      opened[at] = true;
      paths.push(at);
    }
    expanded = opened;
    let live = true;
    for (const dir of paths) if (loaded.has(dir)) refreshAtIdle(dir);
    placing += 1;
    void Promise.all(paths.map(dir => read(dir))).then(async () => {
      if (path === '') return;
      await tick();
      if (!live || visit !== owner) return;
      const node = list?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`);
      node?.scrollIntoView?.({ block: 'nearest' });
      const index = rows.findIndex((row) => row.entry.path === path);
      if (index >= 0) cursor = index;
    }).finally(() => { placing -= 1; });
    return () => {
      live = false;
      for (const cancel of refreshing.values()) cancel();
      refreshing.clear();
    };
  }

  function toggle(path: string): void {
    const on = expanded[path] === true;
    expanded = { ...expanded, [path]: !on };
    if (!on) { problem = null; void read(path); }
  }

  function activate(row: Row | undefined): void {
    if (!row) return;
    if (row.entry.kind === 'dir') toggle(row.entry.path);
    else panel.openFile(row.entry.path);
  }

  /**
   * A row's menu, from a right click, a long press or the menu key: open it,
   * or name it in the message box as the `@` menu would. A mouse drags it there too.
   */
  function rowMenu(event: MouseEvent, row: Row, index: number): void {
    cursor = index;
    const source: MentionSource = { kind: 'file', store, path: row.entry.path };
    contextMenu.open(event, [
      { id: 'open', label: strings.common.open, glyph: row.entry.kind === 'dir' ? FolderOpen : File },
      ...mentionItems(store, source).flatMap((item) => [separator('sep-mention'), item])
    ], (action) => {
      if (action === 'open') activate(row);
      else if (action === ADD_MENTION) addMentionFromPanel(store, source, panel);
    });
  }

  function dragRow(event: PointerEvent, row: Row): void {
    startMentionDrag(event, store, { kind: 'file', store, path: row.entry.path }, { label: row.entry.name, kind: row.entry.kind === 'dir' ? 'dir' : 'file' });
  }

  function focusRow(index: number): void {
    const at = Math.max(0, Math.min(rows.length - 1, index));
    cursor = at;
    const nodes = list?.querySelectorAll<HTMLElement>('[data-testid="files-row"]');
    nodes?.[at]?.focus();
  }

  /** The arrows walk the tree, right opens a directory, left shuts it or climbs. */
  function onkeydown(event: KeyboardEvent): void {
    const row = rows[cursor];
    const key = event.key;
    if (key === 'ArrowDown') {
      event.preventDefault();
      focusRow(cursor + 1);
    } else if (key === 'ArrowUp') {
      event.preventDefault();
      focusRow(cursor - 1);
    } else if (key === 'Home') {
      event.preventDefault();
      focusRow(0);
    } else if (key === 'End') {
      event.preventDefault();
      focusRow(rows.length - 1);
    } else if (key === 'ArrowRight') {
      if (!row) return;
      event.preventDefault();
      if (row.entry.kind !== 'dir') return;
      if (expanded[row.entry.path] === true) focusRow(cursor + 1);
      else toggle(row.entry.path);
    } else if (key === 'ArrowLeft') {
      if (!row) return;
      event.preventDefault();
      if (row.entry.kind === 'dir' && expanded[row.entry.path] === true) {
        toggle(row.entry.path);
        return;
      }
      for (let at = cursor - 1; at >= 0; at--) {
        if ((rows[at]?.depth ?? 0) < row.depth) {
          focusRow(at);
          return;
        }
      }
    } else if (key === 'Enter') {
      event.preventDefault();
      activate(row);
    }
  }

  /** The directories on screen: the root, every one read and every one open. */
  function shown(): Set<string> {
    const directories = new Set(['', ...loaded.keys()]);
    for (const [path, open] of Object.entries(expanded)) if (open) directories.add(path);
    return directories;
  }

  function refresh(): void {
    problem = null;
    for (const path of shown()) void read(path, true);
  }

  /**
   * The turns of this thread that have ended: each may have written files, so
   * the tree on screen is read again, at idle, once a turn finishes.
   */
  let finished = $derived(store.openThread?.turns.filter((turn) => turn.finishedAt !== null).length ?? 0);
  let counted: { id: string | null; turns: number } = { id: null, turns: 0 };
  $effect(() => {
    const id = threadId;
    const turns = finished;
    untrack(() => {
      if (visit !== null && counted.id === id && turns > counted.turns) for (const path of shown()) refreshAtIdle(path);
      counted = { id, turns };
    });
  });

  // On mount, and again whenever the tab is asked for another directory: the
  // path it carries is what the tree opens on and scrolls to.
  $effect(() => {
    const id = threadId;
    const cwd = store.openThread?.cwd ?? '';
    // A replaced connection can point at a different filesystem even for the same thread id.
    void store.connection;
    const listings = fileListings(store);
    const wanted = surface.path ?? '';
    if (id === null) return;
    return untrack(() => {
      if (!visit || visit.id !== id || visit.cwd !== cwd || visit.listings !== listings) {
        visit = { id, cwd, listings };
        loaded.clear();
        expanded = {};
        cursor = 0;
        filter = '';
        showPath = false;
      }
      problem = null;
      return openAt(wanted);
    });
  });
</script>

<div class="files-surface" data-testid="files-panel" data-path={surface.path ?? ''}>
  <SurfaceHead>
    <!-- A press shows the whole folder under the head: a phone has no tooltip to read a cut name in. -->
    <button type="button" class="root" title={store.openThread?.cwd ?? ''} aria-expanded={showPath} data-testid="files-root" onclick={() => (showPath = !showPath)}>
      <FolderTree size={13} strokeWidth={1.75} />
      <span class="ui-label root-name">{rootName}</span>
    </button>
    <span class="filter-field files-filter-field" class:active={filter.trim() !== ''}>
      <Search size={13} strokeWidth={1.75} aria-hidden="true" />
      <input
        class="filter"
        bind:value={filter}
        placeholder={strings.files.filter}
        title={strings.files.filterHint}
        aria-label={strings.files.filterHint}
        data-testid="files-filter"
        onkeydown={(event) => { if (event.key === 'Escape' && filter !== '') { event.stopPropagation(); filter = ''; } }}
      />
    </span>
    <button
      type="button"
      class="icon-button"
      title={strings.common.refresh}
      aria-label={strings.common.refresh}
      data-testid="files-refresh"
      disabled={reading > 0}
      onclick={refresh}
    >
      <RefreshCw size={14} strokeWidth={1.75} />
    </button>
  </SurfaceHead>

  {#if showPath && store.openThread?.cwd}
    <p class="path" data-testid="files-path">{store.openThread.cwd}</p>
  {/if}

  {#if problem !== null}
    <div class="problem"><Notice icon={CircleAlert} tone="danger" testid="files-error" detail={fill(strings.files.failed, { reason: problem })} /></div>
  {/if}

  <div
    class="tree"
    role="tree"
    tabindex="-1"
    aria-label={strings.files.tree}
    bind:this={list}
    {onkeydown}
    use:longPress={(target) => target.closest('[data-testid="files-row"]') !== null}
  >
    {#each rows as row, index (row.entry.path)}
      <PanelListRow
        kind="file"
        selected={placing === 0 && index === cursor}
        role="treeitem"
        aria-level={row.depth + 1}
        aria-selected={index === cursor}
        aria-expanded={row.entry.kind === 'dir' ? expanded[row.entry.path] === true : undefined}
        tabindex={index === cursor ? 0 : -1}
        style="--depth: {row.depth}"
        data-testid="files-row"
        data-path={row.entry.path}
        data-kind={row.entry.kind}
        data-depth={row.depth}
        title={row.entry.path}
        onclick={(event) => {
          cursor = index;
          // A double click's second press would fold the folder its first one opened.
          if (event.detail > 1) return;
          activate(row);
        }}
        onfocus={() => (cursor = index)}
        oncontextmenu={(event) => rowMenu(event, row, index)}
        onpointerdown={(event) => dragRow(event, row)}
      >
        <span class="chev fold-caret" class:open={row.entry.kind === 'dir' && expanded[row.entry.path] === true}>
          {#if row.entry.kind === 'dir'}
            <ChevronRight size={12} strokeWidth={2} />
          {/if}
        </span>
        <span class="glyph" data-file-kind={row.entry.kind === 'dir' ? 'dir' : kindOf(row.entry.name)}>
          {#if row.entry.kind === 'dir'}
            {#if expanded[row.entry.path] === true}
              <FolderOpen size={13} strokeWidth={1.75} />
            {:else}
              <Folder size={13} strokeWidth={1.75} />
            {/if}
          {:else if kindOf(row.entry.name) === 'image'}
            <FileImage size={13} strokeWidth={1.75} />
          {:else if kindOf(row.entry.name) === 'video'}
            <FileVideo size={13} strokeWidth={1.75} />
          {:else if kindOf(row.entry.name) === 'audio'}
            <FileAudio size={13} strokeWidth={1.75} />
          {:else if kindOf(row.entry.name) === 'text'}
            <FileText size={13} strokeWidth={1.75} />
          {:else}
            <File size={13} strokeWidth={1.75} />
          {/if}
        </span>
        <span class="name ui-label">{row.entry.name}</span>
        {#if row.entry.kind === 'file'}
          <span class="size ui-label" data-testid="files-size">{bytes(row.entry.bytes)}</span>
        {/if}
      </PanelListRow>
    {/each}

    {#if rows.length === 0 && problem === null}
      <EmptyState compact testid="files-empty" line={filter.trim() === '' ? strings.files.empty : strings.files.noMatch} />
    {/if}
  </div>

  {#if capped}
    <p class="footer" data-testid="files-capped">
      {fill(strings.files.capped, { count: String(FILES_LIST_MAX) })}
    </p>
  {/if}
</div>

<style>
  .files-surface {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }

  /* The folder and the filter share the room the refresh leaves, the name ending in an ellipsis rather than cut mid-letter. */
  .root {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    flex: 1 1 64px;
    justify-content: flex-start;
    padding: 0;
    border: 0;
    background: none;
    text-align: start;
    font: inherit;
    color: var(--color-foreground);
    overflow: hidden;
    cursor: pointer;
    container: files-root / inline-size;
  }
  .path {
    margin: 0;
    padding: 4px 12px;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
    overflow-wrap: anywhere;
    user-select: text;
  }
  .root :global(svg) { flex: none; }
  .root-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* Too narrow for its glyph, a letter and the ellipsis: the folder gives its place up whole, never half a glyph or a letter cut. */
  @container files-root (max-width: 36px) { .root > :global(*) { display: none; } }

  /* The filter gives way before the refresh: its word ends in an ellipsis, then only its glyph says what it is. */
  .filter-field {
    position: relative;
    display: flex;
    align-items: center;
    flex: 0 1 110px;
    min-width: var(--control-sm);
    color: var(--color-muted-foreground);
    container: files-filter / inline-size;
  }
  .filter-field :global(svg) { position: absolute; left: 7px; pointer-events: none; }
  .filter {
    width: 100%;
    min-width: 0;
    height: var(--control-sm);
    padding: 0 6px 0 24px;
    font-size: var(--text-sm);
    text-overflow: ellipsis;
  }
  @container files-filter (max-width: 60px) { .filter:not(:focus)::placeholder { color: transparent; } }
  /* A query on keeps its field wide enough to read and its glyph lit: the folder name gives way first. */
  .filter-field.active { flex: 0 0 110px; color: var(--color-foreground); }
  :global(div.surface-head:has(.files-filter-field)) { min-width: min-content; }

  /* Under 16px Safari zooms the page into the field on focus. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .filter { font-size: var(--text-md); }
  }

  .tree {
    --empty-inline-padding: 6px;
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 6px;
  }

  .chev {
    align-items: center;
    justify-content: center;
    width: 12px;
  }

  .glyph {
    display: inline-flex;
    flex: none;
    color: var(--color-subtle);
  }

  .glyph[data-file-kind='dir'] {
    color: var(--color-muted-foreground);
  }

  .glyph[data-file-kind='image'],
  .glyph[data-file-kind='video'],
  .glyph[data-file-kind='audio'] {
    color: var(--color-muted-foreground);
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .size {
    flex: none;
    color: var(--color-subtle);
    font-variant-numeric: tabular-nums;
  }

  .footer {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }

  .problem {
    padding: 4px 8px 6px;
  }

  .footer {
    flex: none;
    padding: 6px 12px 8px;
    border-top: 1px solid var(--color-border);
  }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .filter { font-size: var(--text-md); }
  }
</style>
