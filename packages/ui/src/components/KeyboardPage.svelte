<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import { errorText } from '../lib/errors';
  import { isWheelCommand, parseChord, parseChordFor, type KeybindingCommand } from '@boite/contracts';
  import { RotateCcw, Search, X } from '@lucide/svelte';
  import SyncMark from './SyncMark.svelte';
  import { commandLabel } from '../lib/commands.svelte';
  import { openOwnFile } from '../lib/links';
  import { COMMAND_GROUPS, chordFromEvent, chordFromWheel, chordParts, isMac, scopeOf } from '../lib/keybindings';
  import { recordingWheel } from '../lib/zoom';
  import { explainKeybindingError } from '../lib/keybinding-problems';
  import { tick } from 'svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  let { store }: { store: Store } = $props();

  const mac = isMac();
  let filter = $state('');
  /** The row listening for keys, and what is held so far. */
  let recording = $state<KeybindingCommand | null>(null);
  let held = $state<string[]>([]);
  /** A chord another command already answers to, waiting for the user's word. */
  let conflict = $state<{ id: KeybindingCommand; chord: string; other: KeybindingCommand } | null>(null);
  let problem = $state<{ id: KeybindingCommand; message: string } | null>(null);
  let busy = $state(false);

  function partsOf(id: KeybindingCommand): string[] | null {
    const chord = store.bindings[id].chord;
    return chord === null ? null : chordParts(chord, mac);
  }

  let groups = $derived.by(() => {
    const needle = filter.trim().toLowerCase();
    return COMMAND_GROUPS.map((group) => ({
      id: group.id,
      rows: group.commands
        .map((id) => ({ id, label: commandLabel(id), parts: partsOf(id), custom: store.bindings[id].custom, wheel: isWheelCommand(id) }))
        .filter((row) => needle === '' || row.label.toLowerCase().includes(needle) || row.id.includes(needle) || (row.parts?.join('+').toLowerCase().includes(needle) ?? false))
    })).filter((group) => group.rows.length > 0);
  });
  /** The lines the core left out, each told as a command, the keys it asked for and why, in the app's language. */
  let refused = $derived((store.keybindings?.errors ?? []).map((raw) => explainKeybindingError(raw, mac)));
  let page = $state<HTMLElement>();
  let anyCustom = $derived(Object.keys(store.keybindings?.bindings ?? {}).length > 0);

  function start(id: KeybindingCommand) {
    recording = id;
    held = [];
    conflict = null;
    problem = null;
  }

  /**
   * From a refused line to its row, listening: the filter clears so the row is
   * there, and the focus moves into it so the recording outlives the move. The
   * chord pressed then goes through `save`, conflicts included; the file only
   * changes once the user has pressed one.
   */
  async function recordFor(id: KeybindingCommand) {
    filter = '';
    start(id);
    await tick();
    const row = page?.querySelector<HTMLElement>(`[data-testid=keybinding-row][data-command="${id}"]`);
    row?.scrollIntoView({ block: 'center' });
    row?.querySelector<HTMLButtonElement>('.keys button')?.focus({ preventScroll: true });
  }

  function stop() {
    recording = null;
    held = [];
  }

  /**
   * Who else answers to this chord: the table's own matcher decides, so
   * `mod+k` and `ctrl+k` meet here. A terminal's command shares its chord with
   * a command of the page's, as Ctrl+N does, but never with Ctrl+J, the way
   * back out of the terminal.
   */
  function takenBy(id: KeybindingCommand, text: string): KeybindingCommand | null {
    const parsed = parseChord(text);
    if (!parsed.ok) return null;
    const wanted = chordParts(parsed.chord, mac).join('+');
    // A wheel chord and a key's never meet: one is turned, the other pressed.
    const meets = (other: KeybindingCommand) => isWheelCommand(other) === isWheelCommand(id) && (scopeOf(other) === scopeOf(id) || other === 'terminal' || id === 'terminal');
    for (const group of COMMAND_GROUPS) {
      for (const other of group.commands) {
        if (other !== id && meets(other) && partsOf(other)?.join('+') === wanted) return other;
      }
    }
    return null;
  }

  async function apply(id: KeybindingCommand, chord: string | null | 'default') {
    busy = true;
    try {
      const failure = await store.setKeybinding(id, chord);
      problem = failure === null ? null : { id, message: failure };
    } finally {
      busy = false;
    }
  }

  async function replace() {
    if (!conflict) return;
    const { id, chord, other } = conflict;
    conflict = null;
    busy = true;
    try {
      const failure = (await store.setKeybinding(other, null)) ?? (await store.setKeybinding(id, chord));
      problem = failure === null ? null : { id, message: failure };
    } finally {
      busy = false;
    }
  }

  async function resetAll() {
    busy = true;
    try {
      const failure = await store.resetKeybindings();
      problem = failure === null ? null : { id: 'new-thread', message: failure };
    } finally {
      busy = false;
    }
  }

  /** Ahead of the app's own shortcuts, so the chord being recorded runs nothing. */
  function onkeydown(event: KeyboardEvent) {
    const id = recording;
    if (id === null) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    const bare = !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    if (event.key === 'Escape' && bare) {
      stop();
      return;
    }
    const text = chordFromEvent(event, mac);
    if (text === null) {
      held = [event.ctrlKey && 'Ctrl', event.altKey && (mac ? 'Option' : 'Alt'), event.shiftKey && 'Shift', event.metaKey && (mac ? 'Cmd' : 'Win')].filter(
        (part): part is string => typeof part === 'string'
      );
      return;
    }
    // The wheel's row takes no key: the modifiers above wait for the wheel, the rest is refused.
    if (isWheelCommand(id)) {
      problem = { id, message: strings.keyboard.wheelOnly };
      held = [];
      return;
    }
    const parsed = parseChord(text);
    if (!parsed.ok) {
      problem = { id, message: strings.keyboard.needsModifier };
      held = [];
      return;
    }
    save(id, text);
  }

  /** A chord heard on the row: saved, unless another command answers to it and the user has to say. */
  function save(id: KeybindingCommand, text: string) {
    stop();
    problem = null;
    const other = takenBy(id, text);
    if (other !== null) {
      conflict = { id, chord: text, other };
      return;
    }
    void apply(id, text);
  }

  /**
   * The wheel's row records the first turn of the wheel with the modifiers
   * held. Listened to, and cancellable, only while that row records, so the
   * page does not scroll under it and the zoom's old chord zooms nothing.
   */
  function onwheel(event: WheelEvent) {
    const id = recording;
    if (id === null || !isWheelCommand(id)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    const text = chordFromWheel(event, mac);
    if (!parseChordFor(id, text).ok) {
      problem = { id, message: strings.keyboard.wheelNeedsModifier };
      held = [];
      return;
    }
    save(id, text);
  }

  $effect(() => {
    if (recording === null || !isWheelCommand(recording)) return;
    recordingWheel(true);
    window.addEventListener('wheel', onwheel, { capture: true, passive: false });
    return () => {
      window.removeEventListener('wheel', onwheel, true);
      recordingWheel(false);
    };
  });

  function onkeyup(event: KeyboardEvent) {
    if (recording === null) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey) held = [];
  }

  /** A press or a focus anywhere but the row being recorded ends the recording, so the filter gets its keys back. */
  function onoutside(event: Event) {
    if (recording === null) return;
    if (event.target instanceof Element && event.target.closest('[data-recording]')) return;
    stop();
  }

  /** The shell on its own core opens the file; anywhere else the path is all this window can hand over. */
  async function openFile() {
    const path = store.keybindings?.path;
    if (!path) return;
    try {
      await openOwnFile(path);
    } catch (error) {
      store.reportError(fill(strings.keyboard.openFailed, { reason: errorText(error) }), 'minor');
    }
  }
</script>

<svelte:window onkeydowncapture={onkeydown} onkeyupcapture={onkeyup} onpointerdowncapture={onoutside} onfocusincapture={onoutside} onblur={stop} />

<div class="page" data-testid="keyboard-page" bind:this={page}>
  {#if anyCustom}<button class="quiet small reset-all" data-testid="keybindings-reset-all" disabled={busy} onclick={() => void resetAll()}><RotateCcw size={14} /><span class="ui-label">{strings.keyboard.resetAll}</span></button>{/if}
  <label class="search">
    <Search size={15} />
    <input bind:value={filter} placeholder={strings.keyboard.search} aria-label={strings.keyboard.search} spellcheck="false" data-testid="keybindings-filter" />
  </label>

  {#if refused.length > 0}
    <SettingsSection class="problems" title={strings.keyboard.problems} testid="keybinding-problems">
      <p class="intro">{strings.keyboard.problemsHint}</p>
      <ul class="problem-list">
        {#each refused as line (line.raw)}
          <li class="problem" data-testid="keybinding-error" data-kind={line.kind} data-command={line.command ?? undefined} title={line.raw}>
            <div class="problem-text">
              <span class="problem-head">
                <span class="ui-label" data-testid="keybinding-error-command">{line.command ? fill(strings.keyboard.refusedFor, { command: commandLabel(line.command) }) : strings.keyboard.wholeFile}</span>
                {#if line.keys}
                  <span class="caps" role="img" aria-label="{strings.keyboard.refusedKeys}: {line.keys.join('+')}" data-testid="keybinding-error-keys">
                    {#each line.keys as part, index (index)}{#if index > 0}<span class="plus ui-label">+</span>{/if}<kbd class="kbd refused">{part}</kbd>{/each}
                  </span>
                {/if}
              </span>
              <span class="problem-reason" data-testid="keybinding-error-reason">{line.reason}</span>
            </div>
            {#if line.command}
              {@const id = line.command}
              <button class="small" data-testid="keybinding-error-record" disabled={busy || recording === id} onclick={() => void recordFor(id)}><span class="ui-label">{strings.keyboard.recordOther}</span></button>
            {/if}
          </li>
        {/each}
      </ul>
    </SettingsSection>
  {/if}

  {#each groups as group (group.id)}
    <SettingsSection id="settings-keys-{group.id}" title={strings.keyboard.groups[group.id]}>
      {#each group.rows as row (row.id)}
        {#snippet conflictNote()}
          {#if conflict?.id === row.id}
            {@const chosen = parseChord(conflict.chord)}
            <div class="row-note" data-testid="keybinding-conflict">
              <span class="ui-label">{fill(strings.keyboard.conflict, { chord: chosen.ok ? chordParts(chosen.chord, mac).join('+') : conflict.chord, command: commandLabel(conflict.other) })}</span>
              <span class="note-actions">
                <button class="primary small" data-testid="keybinding-replace" onclick={() => void replace()}><span class="ui-label">{strings.keyboard.replace}</span></button>
                <button class="quiet small" onclick={() => (conflict = null)}><span class="ui-label">{strings.common.cancel}</span></button>
              </span>
            </div>
          {/if}
        {/snippet}
        <SettingField title={row.label} field={false}
          class={[row.custom && 'custom', recording === row.id && 'recording'].filter(Boolean).join(' ')}
          data-testid="keybinding-row" data-command={row.id} data-recording={recording === row.id || undefined}
          children={conflict?.id === row.id ? conflictNote : undefined}
          hint={row.wheel ? strings.keyboard.wheelHint : undefined}
          error={problem?.id === row.id ? problem.message : undefined}>
          {#snippet actions()}
            {#if row.custom}<span class="tag">{strings.keyboard.custom}</span>{/if}
            <SyncMark {store} key={`keybinding:${row.id}`} />
          {/snippet}
          {#snippet control(attributes)}
            <div class="keys">
              {#if recording === row.id}
                <span class="capture" data-testid="keybinding-capture" role="status">
                  {#if held.length > 0}
                    {#each held as part, index (part)}{#if index > 0}<span class="plus ui-label">+</span>{/if}<kbd class="kbd">{part}</kbd>{/each}<span class="plus ui-label">+</span>{#if row.wheel}<span class="ui-label">{strings.keyboard.wheelKey}</span>{/if}
                  {:else}
                    <span class="ui-label">{row.wheel ? strings.keyboard.recordWheel : strings.keyboard.record}</span>
                  {/if}
                </span>
                <button class="quiet small" onclick={stop}><span class="ui-label">{strings.common.cancel}</span></button>
              {:else}
                <button class="chord" aria-describedby={attributes['aria-describedby']} data-testid="keybinding-edit" title={strings.keyboard.change} disabled={busy} onclick={() => start(row.id)}>
                  <span class="caps" data-testid="keybinding-key">
                    {#if row.parts === null}
                      <span class="none ui-label">{strings.keyboard.none}</span>
                    {:else}
                      {#each row.parts as part, index (index)}{#if index > 0}<span class="plus ui-label">+</span>{/if}<kbd class="kbd">{part}</kbd>{/each}
                    {/if}
                  </span>
                </button>
                <span class="tools">
                  {#if row.custom}
                    <button class="quiet icon-only" data-testid="keybinding-reset" aria-label={strings.keyboard.reset} title={strings.keyboard.reset} disabled={busy} onclick={() => void apply(row.id, 'default')}><RotateCcw size={14} /></button>
                  {/if}
                  {#if row.parts !== null}
                    <button class="quiet icon-only" data-testid="keybinding-clear" aria-label={strings.keyboard.clear} title={strings.keyboard.clear} disabled={busy} onclick={() => void apply(row.id, null)}><X size={14} /></button>
                  {/if}
                </span>
              {/if}
            </div>
          {/snippet}
        </SettingField>
      {/each}
    </SettingsSection>
  {:else}
    <p class="intro">{strings.keyboard.noMatch}</p>
  {/each}

  <SettingsSection id="settings-keybinding-file" title={strings.keyboard.file} info={strings.keyboard.fileHint}>
    <div class="file">
      <span class="mono path" data-testid="keybindings-path">{store.keybindings?.path ?? ''}</span>
      {#if store.pickerAvailable}
        <button type="button" data-testid="keybindings-open" disabled={!store.keybindings} onclick={() => void openFile()}><span class="ui-label">{strings.keyboard.openFile}</span></button>
      {:else}
        <button type="button" data-testid="keybindings-copy" disabled={!store.keybindings} onclick={() => void store.copy(store.keybindings?.path ?? '')}><span class="ui-label">{strings.keyboard.copyPath}</span></button>
      {/if}
    </div>
  </SettingsSection>
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  /* One measure for every block, the settings cards' own. */
  .page > :global(*) {
    width: 100%;
    max-width: var(--settings-width);
  }
  .page > .reset-all { width: auto; align-self: flex-end; }
  .intro {
    margin: 0;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    line-height: 1.6;
  }

  /* The page is a flex column: without flex: none a long list squeezes the field. */
  .search {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    height: var(--input);
    padding: 0 10px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-surface);
    color: var(--color-muted-foreground);
  }
  .search:focus-within {
    border-color: var(--color-edge);
  }
  .search input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    box-shadow: none;
    outline: none;
  }

  .page :global(.recording) { background: var(--color-hover); }
  .tag {
    flex: none;
    margin-inline-start: var(--space-2);
    font-size: var(--text-xs);
    color: var(--color-subtle);
  }
  .keys {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
  }

  /* The caps are the button: a click on the chord is the way to change it.
     Its height is fixed, so a row with caps is as tall as one that reads "Not set". */
  .chord {
    height: var(--control-sm);
    padding: 0 6px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: none;
    font-weight: normal;
  }
  .chord:hover:not(:disabled) {
    border-color: var(--color-border);
    background: var(--color-hover);
  }
  .caps {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .plus {
    color: var(--color-subtle);
    font-size: var(--text-xs);
  }
  /* The app's one keycap (.kbd); a <kbd> would take the browser's mono, and a lone letter stays square. */
  kbd {
    min-width: 21px;
    font-family: var(--font-sans);
  }
  .none {
    font-size: var(--text-sm);
    color: var(--color-subtle);
  }
  .chord:hover .none {
    color: var(--color-muted-foreground);
  }
  .capture {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    min-height: var(--control-sm);
    padding: 0 10px;
    border: 1px dashed var(--color-edge);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
    animation: listen 1.2s var(--ease-out-quint) infinite alternate var(--loops);
  }
  @keyframes listen {
    from { border-color: var(--color-edge); }
    to { border-color: var(--color-muted-foreground); }
  }
  .tools {
    display: inline-flex;
    width: 56px;
    justify-content: flex-end;
    gap: 2px;
  }
  .icon-only {
    width: var(--control-sm);
    height: var(--control-sm);
    padding: 0;
    color: var(--color-muted-foreground);
  }
  .row-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    margin: 0;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }
  .note-actions {
    display: inline-flex;
    gap: 6px;
  }

  .page :global(.problems) {
    border-color: var(--color-danger);
  }
  .problem-list {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: var(--space-2) 0 0;
    padding: 0;
    list-style: none;
  }
  .problem {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    flex-wrap: wrap;
    padding: var(--space-2) 0;
    border-top: 1px solid var(--color-border);
  }
  .problem-text {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    flex: 1 1 16rem;
  }
  .problem-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    font-size: var(--text-sm);
  }
  .problem-reason {
    font-size: var(--text-sm);
    line-height: 1.5;
    color: var(--color-muted-foreground);
  }
  .kbd.refused {
    text-decoration: line-through;
    text-decoration-color: var(--color-danger);
  }
  .problem button { flex: none; }

  .file {
    display: flex;
    align-items: center;
    gap: 16px;
    min-height: var(--control);
  }
  .path {
    flex: 1;
    word-break: break-all;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
  }
  .file button {
    flex: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .capture { animation: none; }
  }
</style>
