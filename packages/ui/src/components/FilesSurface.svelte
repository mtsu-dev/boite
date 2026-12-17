<script lang="ts">
  import Notice from './Notice.svelte';
  // The working directory as a tree. One `files.list` per directory, on the
  // expand and never before: a repository with ten thousand files costs the
  // same as a small one until someone opens a folder.
  import { tick, untrack } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { ChevronRight, File, FileAudio, FileImage, FileText, FileVideo, Folder, FolderOpen, FolderSearch, FolderTree, RefreshCw, CircleAlert } from '@lucide/svelte';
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

  let word = $derived(filter.trim().toLowerCase());
  let rows = $derived(collect('', 0, word));

  /**
   * A walk of the whole working directory for the filter's word, asked for by
   * hand once the loaded rows miss it: one `files.list` per directory, a few at
   * a time, so a remote machine answers it as slowly as it lists. Cancel stops
   * asking at once. The folders on the way to each match open in the tree.
   */
  const SEARCH_BATCH = 400;
  const SEARCH_PARALLEL = 4;
  const SEARCH_SKIPPED = new Set(['.git', '.boite', 'node_modules']);
  type Search = {
    read: number; found: number; incomplete: boolean;
    state: 'running' | 'paused' | 'done' | 'cancelled';
  };
  let search = $state.raw<Search | null>(null);
  let stopSearch: (() => void) | null = null;
  let more: (() => void) | null = null;

  function cancelSearch(): void {
    stopSearch?.();
    stopSearch = null;
    more = null;
  }

  function searchProject(): void {
    const owner = visit;
    const wanted = word;
    if (!owner || wanted === '') return;
    cancelSearch();
    let live = true;
    const listed = new Map<string, FileEntry[]>();
    const queue = [''];
    let read = 0, found = 0, incomplete = false;
    const report = (state: Search['state']) => { search = { state, read, found, incomplete }; };
    stopSearch = () => { live = false; report('cancelled'); };

    // Open only the paths that have matches, and keep results already displayed on Cancel.
    async function walk(root: Visit): Promise<void> {
      more = null;
      report('running');
      const until = read + SEARCH_BATCH;
      while (queue.length && read < until) {
        const batch = queue.splice(0, Math.min(SEARCH_PARALLEL, until - read));
        const answers = await Promise.all(batch.map(async path => {
          const known = loaded.get(path) ?? root.listings.peek(root.id, root.cwd, path);
          if (known) return known;
          const answer = await root.listings.read(root.id, root.cwd, path);
          return answer.ok ? answer.value : null;
        }));
        if (!live || visit !== root) return;
        read += batch.length;
        const opened = new Set<string>();
        batch.forEach((path, index) => {
          const entries = answers[index];
          if (!entries || entries.length >= FILES_LIST_MAX) incomplete = true;
          if (!entries) return;
          listed.set(path, entries);
          for (const entry of entries) {
            if (entry.kind === 'dir' && !SEARCH_SKIPPED.has(entry.name)) queue.push(entry.path);
            if (!entry.name.toLowerCase().includes(wanted)) continue;
            found++;
            let dir = path;
            while (dir && !opened.has(dir)) {
              opened.add(dir);
              dir = dir.slice(0, Math.max(0, dir.lastIndexOf('/')));
            }
          }
        });
        if (opened.size) {
          const next = { ...expanded };
          for (const dir of opened) {
            next[dir] = true;
            const entries = listed.get(dir);
            if (entries && !loaded.has(dir)) loaded.set(dir, entries);
          }
          expanded = next;
        }
        report('running');
      }
      if (queue.length) {
        more = () => void walk(root);
        report('paused');
      } else {
        stopSearch = null;
        report('done');
      }
    }
    void walk(owner);
  }

  let searchLine = $derived(
    !search ? null
    : search.state === 'running' ? fill(strings.files.searching, { count: String(search.read) })
    : search.state === 'cancelled' ? strings.files.searchCancelled
    : search.state === 'paused' ? fill(strings.files.searchCapped, { count: String(search.read) })
    : search.incomplete ? strings.files.searchIncomplete
    : search.found === 0 ? strings.files.searchNone
    : null
  );
  let offerSearch = $derived(word !== '' && (!search ? rows.length === 0 : search.state === 'cancelled' || (search.state === 'done' && search.incomplete)));

  $effect(() => {
    void word;
    void threadId;
    return () => { cancelSearch(); search = null; };
  });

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
    cancelSearch();
    search = null;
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
        cancelSearch();
        search = null;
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
    <span class="spacer"></span>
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
  <!-- The filter has its own row, full width: its scope reads in full whatever the strip leaves beside the tabs. -->
  <div class="filter-row">
    <input
      class="filter"
      type="search"
      bind:value={filter}
      placeholder={strings.files.filter}
      title={strings.files.filterHint}
      aria-label={strings.files.filterHint}
      data-testid="files-filter"
      onkeydown={(event) => { if (event.key === 'Escape' && filter !== '') { event.stopPropagation(); filter = ''; } }}
    />
  </div>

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
        <span class="name ui-label" class:dir={row.entry.kind === 'dir'}>{row.entry.name}</span>
        {#if row.entry.kind === 'file'}
          <span class="size ui-label" data-testid="files-size">{bytes(row.entry.bytes)}</span>
        {/if}
      </PanelListRow>
    {/each}

    {#if rows.length === 0 && problem === null}
      <EmptyState compact testid="files-empty" line={word === '' ? strings.files.empty : strings.files.noMatch} />
    {/if}
    {#if word !== '' && problem === null && (searchLine !== null || offerSearch)}
      <!-- The filter reads the loaded rows only: a miss there offers the whole project, a walk that can be cancelled. -->
      <div class="project-search" data-testid="files-project-search">
        {#if searchLine !== null}<span class="search-state ui-label" role="status" data-testid="files-search-state">{searchLine}</span>{/if}
        {#if search?.state === 'paused'}
          <button type="button" class="small" data-testid="files-search-more" onclick={() => more?.()}>{strings.files.searchMore}</button>
        {/if}
        {#if search?.state === 'running' || search?.state === 'paused'}
          <button type="button" class="small" data-testid="files-search-cancel" onclick={cancelSearch}>{strings.common.cancel}</button>
        {:else if offerSearch}
          <button type="button" class="small" data-testid="files-search" onclick={searchProject}>
            <FolderSearch size={13} strokeWidth={1.75} />
            <span>{strings.files.searchProject}</span>
          </button>
        {/if}
      </div>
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

  /* Short on room the root's name ends in an ellipsis rather than cut mid-letter, its full path in the tooltip and a press away. */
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

  .spacer {
    flex: 1;
    min-width: 4px;
  }
  .root :global(svg) { flex: none; }
  .root-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* Too narrow for its glyph, a letter and the ellipsis: the folder gives its place up whole, never half a glyph or a letter cut. */
  @container files-root (max-width: 36px) { .root > :global(*) { display: none; } }

  .filter-row {
    display: flex;
    flex: none;
    padding: 6px 6px 2px;
  }
  .filter {
    flex: 1;
    min-width: 0;
    height: var(--control-sm);
    padding: 0 8px;
    font-size: var(--text-sm);
    text-overflow: ellipsis;
  }

  /* Under 16px Safari zooms the page into the field on focus. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .filter { font-size: var(--text-md); }
  }

  .tree {
    --empty-inline-padding: 6px;
    flex: 1;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    padding: 6px;
  }

  /* Every row keeps the chevron's gutter, a file's empty, so glyphs and names
     line up; a child row moves in by one gutter (PanelListRow's 16 px step). */
  .chev {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 16px;
    color: var(--color-subtle);
  }

  .glyph {
    display: inline-flex;
    flex: none;
    margin-right: 2px;
    color: var(--color-subtle);
  }

  /* A folder reads apart from a file: its glyph in the accent, its name in the foreground's weight. */
  .glyph[data-file-kind='dir'] {
    color: var(--color-accent);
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

  .name.dir {
    color: var(--color-foreground);
    font-weight: 500;
  }

  /* Sizes in one column on the right edge, their digits aligned. */
  .size {
    flex: none;
    min-width: 8ch;
    padding-left: 8px;
    text-align: right;
    color: var(--color-subtle);
    font-variant-numeric: tabular-nums;
  }

  .project-search {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 0 6px 8px;
  }

  .project-search button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .search-state {
    flex: 1 1 100%;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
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
