<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import { errorText } from '../lib/errors';
  import { KEYBINDING_COMMANDS, isWheelCommand, parseChord, parseChordFor, reservedChord, type KeybindingCommand } from '@boite/contracts';
  import { RotateCcw, Search, X } from '@lucide/svelte';
  import SyncMark from './SyncMark.svelte';
  import { commandLabel } from '../lib/commands.svelte';
  import { openOwnFile } from '../lib/links';
  import { COMMAND_GROUPS, chordFromEvent, chordFromWheel, chordParts, commandsMeet, isMac } from '../lib/keybindings';
  import { recordingWheel } from '../lib/zoom';
  import { experimentOn } from '../lib/experiments.svelte';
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
  /** The row whose recording Escape just cancelled: it says so until the next press. */
  let cancelled = $state<KeybindingCommand | null>(null);
  /** Reset all waits for a second word: it drops every change at once. */
  let confirmingReset = $state(false);

  function partsOf(id: KeybindingCommand): string[] | null {
    const chord = store.bindings[id].chord;
    return chord === null ? null : chordParts(chord, mac);
  }

  let groups = $derived.by(() => {
    const needle = filter.trim().toLowerCase();
    return COMMAND_GROUPS.map((group) => ({
      id: group.id,
      rows: group.commands
        // Import a session is an experiment: off, it has nothing to run, as the palette offers it nothing.
        .filter((id) => id !== 'import-session' || experimentOn('session-import'))
        .map((id) => ({ id, label: commandLabel(id), parts: partsOf(id), custom: store.bindings[id].custom, wheel: isWheelCommand(id) }))
        .filter((row) => needle === '' || row.label.toLowerCase().includes(needle) || row.id.includes(needle) || (row.parts?.join('+').toLowerCase().includes(needle) ?? false))
    })).filter((group) => group.rows.length > 0);
  });
  let customCount = $derived(Object.keys(store.keybindings?.bindings ?? {}).length);
  let anyCustom = $derived(customCount > 0);
  /** File entries on keys another command holds: refused here, since only one of the two could run. */
  let duplicates = $derived(KEYBINDING_COMMANDS.flatMap((id) => {
    const other = store.bindings[id].refused;
    const written = store.keybindings?.bindings[id];
    if (other === undefined || typeof written !== 'string') return [];
    const chosen = parseChord(written);
    const keys = chosen.ok ? chordParts(chosen.chord, mac).join('+') : written;
    return [{ id, text: fill(strings.keyboard.duplicate, { keys, command: commandLabel(id), other: commandLabel(other) }) }];
  }));

  function start(id: KeybindingCommand) {
    recording = id;
    held = [];
    conflict = null;
    problem = null;
    cancelled = null;
    confirmingReset = false;
  }

  function stop() {
    recording = null;
    held = [];
  }

  /** Who else answers to this chord: the table's own matcher decides, so `mod+k` and `ctrl+k` meet here. */
  function takenBy(id: KeybindingCommand, text: string): KeybindingCommand | null {
    const parsed = parseChord(text);
    if (!parsed.ok) return null;
    const wanted = chordParts(parsed.chord, mac).join('+');
    for (const group of COMMAND_GROUPS) {
      for (const other of group.commands) {
        if (other !== id && commandsMeet(id, other) && partsOf(other)?.join('+') === wanted) return other;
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
    confirmingReset = false;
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
      cancelled = id;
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
    // The desktop app's quit and zoom keys: the core refuses them too, this says it in the user's words.
    const reserved = reservedChord(parsed.chord);
    if (reserved !== null) {
      problem = { id, message: fill(strings.keyboard.reserved[reserved], { keys: chordParts(parsed.chord, mac).join('+') }) };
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

<div class="page" data-testid="keyboard-page">
  {#if anyCustom}
    {#if confirmingReset}
      <div class="row-note reset-confirm" role="alert" data-testid="keybindings-reset-confirm">
        <span class="ui-label">{fill(customCount === 1 ? strings.keyboard.resetAllAskOne : strings.keyboard.resetAllAsk, { count: String(customCount) })}</span>
        <span class="note-actions">
          <button class="primary small" data-testid="keybindings-reset-all-confirm" disabled={busy} onclick={() => void resetAll()}><span class="ui-label">{strings.keyboard.resetAll}</span></button>
          <button class="quiet small" onclick={() => (confirmingReset = false)}><span class="ui-label">{strings.common.cancel}</span></button>
        </span>
      </div>
    {:else}
      <button class="quiet small reset-all" data-testid="keybindings-reset-all" disabled={busy} onclick={() => { confirmingReset = true; cancelled = null; }}><RotateCcw size={14} /><span class="ui-label">{strings.keyboard.resetAll}</span></button>
    {/if}
  {/if}
  <label class="search">
    <Search size={15} />
    <input bind:value={filter} placeholder={strings.keyboard.search} aria-label={strings.keyboard.search} spellcheck="false" data-testid="keybindings-filter" />
  </label>

  {#if store.keybindings && (store.keybindings.errors.length > 0 || duplicates.length > 0)}
    <SettingsSection class="problems" title={strings.keyboard.problems} testid="keybinding-problems">
      <p class="intro">{strings.keyboard.problemsHint}</p>
      <ul class="problem-list">
        {#each store.keybindings.errors as error (error)}
          <li class="mono" data-testid="keybinding-error">{error}</li>
        {/each}
        {#each duplicates as duplicate (duplicate.id)}
          <li data-testid="keybinding-error" data-command={duplicate.id}>{duplicate.text}</li>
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
          hint={cancelled === row.id ? strings.keyboard.cancelled : row.wheel ? strings.keyboard.wheelHint : undefined}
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
    margin: 8px 0 0;
    padding-left: 18px;
  }
  .problem-list li {
    font-size: var(--text-sm);
    margin-bottom: 4px;
  }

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
