<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import ChoiceSelect from './ChoiceSelect.svelte';
  import { errorText } from '../lib/errors';
  import { KEYBINDING_COMMANDS, KEYBINDING_CONTEXTS, isTerminalCommand, isWheelCommand, keybindingKeys, parseChord, parseChordFor, reservedChord, type KeyBinding, type KeybindingCommand, type KeybindingContext, type KeybindingEntry } from '@boite/contracts';
  import { Plus, RotateCcw, Search, X } from '@lucide/svelte';
  import SyncMark from './SyncMark.svelte';
  import { tick } from 'svelte';
  import { commandLabel } from '../lib/commands.svelte';
  import { openOwnFile } from '../lib/links';
  import { COMMAND_GROUPS, chordFromEvent, chordFromWheel, chordParts, isDefaultKeys, isMac, keyHolder, pressReaches } from '../lib/keybindings';
  import { recordingWheel } from '../lib/zoom';
  import { experimentOn } from '../lib/experiments.svelte';
  import { explainKeybindingError } from '../lib/keybinding-problems';
  import { fill, strings } from '../lib/strings';
  import { PageParts } from '../lib/page-parts.svelte';
  import type { Store } from '../lib/store.svelte';

  let { store }: { store: Store } = $props();

  type Where = 'everywhere' | KeybindingContext;
  const WHERE: Where[] = ['everywhere', ...KEYBINDING_CONTEXTS];

  const mac = isMac();
  let filter = $state('');
  /** The row listening for keys, which of its keys the press replaces (its count: a new one), and what is held so far. */
  let recording = $state<{ id: KeybindingCommand; index: number } | null>(null);
  /** Each group as a part, then the file: a row is 52 px at least (`SettingField`). A row that records can be in any of them. */
  const parts = new PageParts([...COMMAND_GROUPS.map(({ commands }) => commands.length * 52), 100], () => store.settingsSection !== null || recording !== null);
  let held = $state<string[]>([]);
  /**
   * Keys for a command, one of which another command already answers to where
   * it would apply, waiting for the user's word: `chord` is that key.
   */
  let conflict = $state<{ id: KeybindingCommand; keys: KeyBinding[]; chord: string; when?: KeybindingContext; other: KeybindingCommand } | null>(null);
  let problem = $state<{ id: KeybindingCommand; message: string } | null>(null);
  let busy = $state(false);
  /** The row whose recording Escape just cancelled: it says so until the next press. */
  let cancelled = $state<KeybindingCommand | null>(null);
  /** Reset all waits for a second word: it drops every change at once. */
  let confirmingReset = $state(false);

  /** The keys a command answers to now, in the file's words. */
  function keysOf(id: KeybindingCommand): KeyBinding[] {
    return store.bindings[id].keys.map((key) => (key.when === undefined ? { key: key.text } : { key: key.text, when: key.when }));
  }

  /** The shortest form of a list of keys, the one the core writes back. */
  function entryOf(keys: KeyBinding[]): KeybindingEntry {
    if (keys.length === 0) return null;
    const [only] = keys;
    if (keys.length === 1 && only !== undefined && only.when === undefined) return only.key;
    return keys.map((key) => (key.when === undefined ? key.key : key));
  }

  /** What a command's keys are written as: its defaults take it out of the file, so it is no longer a change. */
  function written(id: KeybindingCommand, keys: KeyBinding[]): KeybindingEntry | 'default' {
    return isDefaultKeys(id, keys, mac) ? 'default' : entryOf(keys);
  }

  /** A key's own place can be chosen unless its command already works in one place only. */
  function placed(id: KeybindingCommand): boolean {
    return !isTerminalCommand(id) && !isWheelCommand(id);
  }

  /** "reglages" finds "Réglages", as the Settings search does: case and accents never decide a match. */
  const fold = (text: string): string => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  /** Every row, built once per change of the keys: the filter below only reads them. */
  let allGroups = $derived(COMMAND_GROUPS.map((group) => ({
    id: group.id,
    rows: group.commands
      // Import a session is an experiment: off, it has nothing to run, as the palette offers it nothing.
      .filter((id) => id !== 'import-session' || experimentOn('session-import'))
      .map((id) => {
        const label = commandLabel(id);
        const keys = store.bindings[id].keys.map((key) => ({ parts: chordParts(key.chord, mac), when: key.when }));
        return {
          id,
          label,
          keys,
          custom: store.bindings[id].custom,
          wheel: isWheelCommand(id),
          placed: placed(id),
          words: [fold(label), id, ...keys.map((key) => fold(key.parts.join('+')))]
        };
      })
  })));
  let groups = $derived.by(() => {
    const needle = fold(filter.trim());
    if (needle === '') return allGroups;
    return allGroups
      .map((group) => ({ id: group.id, rows: group.rows.filter((row) => row.words.some((word) => word.includes(needle))) }))
      .filter((group) => group.rows.length > 0);
  });
  /** The lines the core left out, each told as a command, the keys it asked for and why, in the app's language. */
  let refused = $derived((store.keybindings?.errors ?? []).map((raw) => explainKeybindingError(raw, mac)));
  let page = $state<HTMLElement>();
  let customCount = $derived(Object.keys(store.keybindings?.bindings ?? {}).length);
  let anyCustom = $derived(customCount > 0);
  /** File keys on keys another command holds: refused here, since only one of the two could run. */
  let duplicates = $derived(KEYBINDING_COMMANDS.flatMap((id) => {
    const { refused: other, refusedKey } = store.bindings[id];
    if (other === undefined || refusedKey === undefined) return [];
    const chosen = parseChord(refusedKey);
    const keys = chosen.ok ? chordParts(chosen.chord, mac).join('+') : refusedKey;
    const several = keybindingKeys(store.keybindings?.bindings[id]).length > 1;
    return [{ id, text: fill(several ? strings.keyboard.duplicateKey : strings.keyboard.duplicate, { keys, command: commandLabel(id), other: commandLabel(other) }) }];
  }));

  function start(id: KeybindingCommand, index: number) {
    recording = { id, index };
    held = [];
    conflict = null;
    problem = null;
    cancelled = null;
    confirmingReset = false;
    // The recorder takes the place of the button pressed, and its keyboard. A row low on the page records out of sight otherwise.
    void tick().then(() => {
      const box = document.querySelector<HTMLElement>('[data-recording] [data-testid=keybinding-capture]');
      box?.focus({ preventScroll: true });
      if (box && typeof box.scrollIntoView === 'function') box.scrollIntoView({ block: 'nearest' });
    });
  }

  /** A press on plain words gives the keyboard to the page itself, which does nothing with it. */
  function nobodyHasKeyboard(): boolean {
    const held = document.activeElement;
    return held === null || held === document.body || held === page;
  }

  /**
   * What had the keyboard on a row is gone (the recorder, a removed key) or
   * was held during a save: its shortcut takes the keyboard back. One that is
   * anywhere else by now stays there.
   */
  async function keepKeyboard(id: KeybindingCommand, index = 0) {
    await tick();
    if (!nobodyHasKeyboard()) return;
    const chords = page?.querySelectorAll<HTMLButtonElement>(`[data-testid=keybinding-row][data-command="${id}"] [data-testid=keybinding-edit]`) ?? [];
    (chords[index] ?? chords[0])?.focus({ preventScroll: true });
  }

  /**
   * Enter or Space on a focused chord starts its recording here, at the press, so the browser's own click
   * (Space's comes at its release) never lands once the recorder listens.
   */
  function onchord(event: KeyboardEvent, id: KeybindingCommand, index: number) {
    if ((event.key !== 'Enter' && event.key !== ' ') || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    if (!event.repeat) start(id, index);
  }

  /**
   * From a refused line to its row, listening: the filter clears so the row is
   * there, and the focus moves into it with the recorder. The chord pressed then goes through `save`, conflicts included; the file only
   * changes once the user has pressed one.
   */
  async function recordFor(id: KeybindingCommand) {
    filter = '';
    start(id, 0);
    await tick();
    const row = page?.querySelector<HTMLElement>(`[data-testid=keybinding-row][data-command="${id}"]`);
    row?.scrollIntoView({ block: 'center' });
  }

  function stop() {
    recording = null;
    held = [];
  }

  /** Given up on the row itself: it keeps the keyboard and says that nothing changed. */
  function cancel() {
    const row = recording;
    stop();
    if (!row) return;
    problem = null;
    cancelled = row.id;
    void keepKeyboard(row.id, row.index);
  }

  /** "Reset all" and its question take each other's place, and the keyboard with them: to this button, else to the page. */
  async function keepBar(testid: string) {
    await tick();
    if (!nobodyHasKeyboard()) return;
    (page?.querySelector<HTMLElement>(`[data-testid=${testid}]`) ?? page)?.focus({ preventScroll: true });
  }

  function askReset(asked: boolean) {
    confirmingReset = asked;
    cancelled = null;
    void keepBar(asked ? 'keybindings-reset-cancel' : 'keybindings-reset-all');
  }

  /** Who else answers to this key where it would apply: the table's own rule decides, so `mod+k` and `ctrl+k` meet here. */
  function takenBy(id: KeybindingCommand, key: KeyBinding): KeybindingCommand | null {
    const parsed = parseChord(key.key);
    if (!parsed.ok) return null;
    return keyHolder(store.bindings, id, parsed.chord, key.when, mac) ?? null;
  }

  async function apply(id: KeybindingCommand, chord: KeybindingEntry | 'default', index = 0) {
    cancelled = null;
    busy = true;
    try {
      const failure = await store.setKeybinding(id, chord);
      problem = failure === null ? null : { id, message: failure };
    } finally {
      busy = false;
      void keepKeyboard(id, index);
    }
  }

  /** A command's keys after a change to one of them: written, unless the changed key is another command's where it applies. */
  function propose(id: KeybindingCommand, keys: KeyBinding[], changed: KeyBinding) {
    problem = null;
    const index = keys.indexOf(changed);
    // A key the command already has where it applies: said here, the core would refuse it in its own words.
    if (keys.filter((key) => key.key === changed.key && key.when === changed.when).length > 1) {
      const parsed = parseChord(changed.key);
      problem = { id, message: fill(strings.keyboard.alreadyHas, { keys: parsed.ok ? chordParts(parsed.chord, mac).join('+') : changed.key }) };
      void keepKeyboard(id, index);
      return;
    }
    const other = takenBy(id, changed);
    if (other !== null) {
      conflict = { id, keys, chord: changed.key, when: changed.when, other };
      void keepKeyboard(id, index);
      return;
    }
    void apply(id, written(id, keys), index);
  }

  /** The other command gives up only the key that meets this one; its other keys stay. */
  async function replace() {
    if (!conflict) return;
    const { id, keys, chord, when, other } = conflict;
    conflict = null;
    cancelled = null;
    const parsed = parseChord(chord);
    const left = parsed.ok
      ? store.bindings[other].keys.filter((key) => !pressReaches(id, parsed.chord, when, other, key, mac))
      : [];
    busy = true;
    try {
      const failure = (await store.setKeybinding(other, written(other, left.map((key) => (key.when === undefined ? { key: key.text } : { key: key.text, when: key.when }))))) ?? (await store.setKeybinding(id, written(id, keys)));
      problem = failure === null ? null : { id, message: failure };
    } finally {
      busy = false;
      void keepKeyboard(id);
    }
  }

  /** One key out of a command's list; the last one out leaves the command with no key. */
  function remove(id: KeybindingCommand, index: number) {
    conflict = null;
    void apply(id, written(id, keysOf(id).filter((_, at) => at !== index)));
  }

  /** Where one key works: everywhere, only in a terminal, or everywhere but there. */
  function place(id: KeybindingCommand, index: number, where: Where) {
    const keys = keysOf(id);
    const old = keys[index];
    if (old === undefined) return;
    const key: KeyBinding = where === 'everywhere' ? { key: old.key } : { key: old.key, when: where };
    if (key.when === old.when) return;
    keys[index] = key;
    propose(id, keys, key);
  }

  async function resetAll() {
    confirmingReset = false;
    busy = true;
    try {
      const failure = await store.resetKeybindings();
      problem = failure === null ? null : { id: 'new-thread', message: failure };
    } finally {
      busy = false;
      void keepBar('keybindings-reset-all');
    }
  }

  /** Ahead of the app's own shortcuts, so the chord being recorded runs nothing. */
  function onkeydown(event: KeyboardEvent) {
    if (recording === null) {
      // Escape answers a waiting question with Cancel: the old key stays, nothing is reset.
      if (event.key === 'Escape' && (conflict !== null || confirmingReset)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        const asked = conflict?.id;
        conflict = null;
        if (confirmingReset) askReset(false);
        if (asked) void keepKeyboard(asked);
      }
      return;
    }
    const { id, index } = recording;
    event.preventDefault();
    event.stopImmediatePropagation();
    // The key that started the recording, still held, is not the first press of the new chord.
    if (event.repeat) return;
    const bare = !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    if (event.key === 'Escape' && bare) {
      cancel();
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
    save(id, index, text);
  }

  /**
   * A chord heard on the row, in place of the key at `index` or after the
   * others: saved, unless another command answers to it where it applies and
   * the user has to say. A key re-recorded keeps where it works.
   */
  function save(id: KeybindingCommand, index: number, text: string) {
    stop();
    const keys = keysOf(id);
    const when = keys[index]?.when;
    const key: KeyBinding = when === undefined ? { key: text } : { key: text, when };
    keys[index] = key;
    propose(id, keys, key);
  }

  /**
   * The wheel's row records the first turn of the wheel with the modifiers
   * held. Listened to, and cancellable, only while that row records, so the
   * page does not scroll under it and the zoom's old chord zooms nothing.
   */
  function onwheel(event: WheelEvent) {
    if (recording === null || !isWheelCommand(recording.id)) return;
    const { id, index } = recording;
    event.preventDefault();
    event.stopImmediatePropagation();
    const text = chordFromWheel(event, mac);
    if (!parseChordFor(id, text).ok) {
      problem = { id, message: strings.keyboard.wheelNeedsModifier };
      held = [];
      return;
    }
    save(id, index, text);
  }

  $effect(() => {
    if (recording === null || !isWheelCommand(recording.id)) return;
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
    // A press on the row's own words, which the browser follows with a focus of what is around them.
    if (event.type === 'focusin' && event.target === page) return;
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

<svelte:window onkeydowncapture={onkeydown} onkeyupcapture={onkeyup} onpointerdowncapture={onoutside} onfocusincapture={onoutside} onblur={cancel} />

{#snippet capture(wheel: boolean)}
  <span class="capture" data-testid="keybinding-capture" role="status" tabindex="-1">
    {#if held.length > 0}
      {#each held as part, index (part)}{#if index > 0}<span class="plus ui-label">+</span>{/if}<kbd class="kbd">{part}</kbd>{/each}<span class="plus ui-label">+</span>{#if wheel}<span class="ui-label">{strings.keyboard.wheelKey}</span>{/if}
    {:else}
      <span class="ui-label">{wheel ? strings.keyboard.recordWheel : strings.keyboard.record}</span>
    {/if}
  </span>
  <button class="quiet small" onclick={cancel}><span class="ui-label">{strings.common.cancel}</span></button>
{/snippet}

<div class="page" data-testid="keyboard-page" tabindex="-1" bind:this={page}>
  <!-- Reset all shares the filter's line: coming or going, it never moves the rows under the pointer. -->
  <div class="bar">
    <!-- On the page before it speaks: the row's own line comes with its words, which a screen reader does not announce. -->
    <span class="visually-hidden" role="status" data-testid="keybinding-said">{cancelled ? strings.keyboard.cancelled : ''}</span>
    {#if anyCustom && confirmingReset}
      <div class="row-note reset-confirm" role="alert" data-testid="keybindings-reset-confirm">
        <span class="ui-label">{fill(customCount === 1 ? strings.keyboard.resetAllAskOne : strings.keyboard.resetAllAsk, { count: String(customCount) })}</span>
        <span class="note-actions">
          <button class="primary small" data-testid="keybindings-reset-all-confirm" disabled={busy} onclick={() => void resetAll()}><span class="ui-label">{strings.keyboard.resetAll}</span></button>
          <button class="quiet small" data-testid="keybindings-reset-cancel" onclick={() => askReset(false)}><span class="ui-label">{strings.common.cancel}</span></button>
        </span>
      </div>
    {:else}
      <label class="search">
        <Search size={15} />
        <input bind:value={filter} placeholder={strings.keyboard.search} aria-label={strings.keyboard.search} spellcheck="false" data-testid="keybindings-filter" />
      </label>
      {#if anyCustom}
        <button class="quiet small reset-all" data-testid="keybindings-reset-all" disabled={busy} onclick={() => askReset(true)}><RotateCcw size={14} /><span class="ui-label">{strings.keyboard.resetAll}</span></button>
      {/if}
    {/if}
  </div>

  {#if refused.length > 0 || duplicates.length > 0}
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
              <button class="small" data-testid="keybinding-error-record" disabled={busy || recording?.id === id} onclick={() => void recordFor(id)}><span class="ui-label">{strings.keyboard.recordOther}</span></button>
            {/if}
          </li>
        {/each}
        {#each duplicates as duplicate (duplicate.id)}
          <li data-testid="keybinding-error" data-command={duplicate.id}>{duplicate.text}</li>
        {/each}
      </ul>
    </SettingsSection>
  {/if}

  {#each groups.filter((_, index) => parts.has(index)) as group (group.id)}
    <SettingsSection id="settings-keys-{group.id}" title={strings.keyboard.groups[group.id]}>
      {#each group.rows as row (row.id)}
        {#snippet conflictNote()}
          {#if conflict?.id === row.id}
            {@const chosen = parseChord(conflict.chord)}
            <div class="row-note" data-testid="keybinding-conflict">
              <span class="ui-label">{fill(strings.keyboard.conflict, { chord: chosen.ok ? chordParts(chosen.chord, mac).join('+') : conflict.chord, command: commandLabel(conflict.other) })}</span>
              <span class="note-actions">
                <button class="primary small" data-testid="keybinding-replace" onclick={() => void replace()}><span class="ui-label">{strings.keyboard.replace}</span></button>
                <button class="quiet small" onclick={() => { conflict = null; void keepKeyboard(row.id); }}><span class="ui-label">{strings.common.cancel}</span></button>
              </span>
            </div>
          {/if}
        {/snippet}
        {#snippet tools(first: boolean)}
          <!-- One column on every line, so the lines' X buttons align; the row's own buttons sit on the first. -->
          <span class="tools">
            {#if first && row.custom}
              <button class="quiet icon-only" data-testid="keybinding-reset" aria-label={strings.keyboard.reset} title={strings.keyboard.reset} disabled={busy} onclick={() => void apply(row.id, 'default')}><RotateCcw size={14} /></button>
            {/if}
            <!-- The wheel's command takes one chord; any other takes as many keys as the user gives it. -->
            {#if first && !row.wheel && row.keys.length > 0 && recording?.id !== row.id}
              <button class="quiet icon-only" data-testid="keybinding-add" aria-label={strings.keyboard.add} title={strings.keyboard.add} disabled={busy} onclick={() => start(row.id, row.keys.length)}><Plus size={14} /></button>
            {/if}
          </span>
        {/snippet}
        <SettingField title={row.label} field={false}
          class={[row.custom && 'custom', recording?.id === row.id && 'recording'].filter(Boolean).join(' ')}
          data-testid="keybinding-row" data-command={row.id} data-recording={recording?.id === row.id || undefined}
          children={conflict?.id === row.id ? conflictNote : undefined}
          hint={cancelled === row.id ? strings.keyboard.cancelled : row.wheel ? strings.keyboard.wheelHint : undefined}
          error={problem?.id === row.id ? problem.message : undefined}>
          {#snippet actions()}
            {#if row.custom}<span class="tag">{strings.keyboard.custom}</span>{/if}
            <SyncMark {store} key={`keybinding:${row.id}`} />
          {/snippet}
          {#snippet control(attributes)}
            <div class="keys">
              <div class="list">
              {#each row.keys as key, index (index)}
                <div class="key" data-testid="keybinding-slot">
                  {#if recording?.id === row.id && recording.index === index}
                    {@render capture(row.wheel)}
                  {:else}
                    <button class="chord" aria-describedby={attributes['aria-describedby']} data-testid="keybinding-edit" title={strings.keyboard.change} disabled={busy} onclick={() => start(row.id, index)} onkeydown={(event) => onchord(event, row.id, index)}>
                      <span class="caps" data-testid="keybinding-key">
                        {#each key.parts as part, at (at)}{#if at > 0}<span class="plus ui-label">+</span>{/if}<kbd class="kbd">{part}</kbd>{/each}
                      </span>
                    </button>
                    {#if row.placed}
                      <ChoiceSelect label={strings.keyboard.when} value={key.when ?? 'everywhere'} testid="keybinding-when" optionTestid={(id) => `keybinding-when-${id}`}
                        options={WHERE.map((id) => ({ id, name: strings.keyboard.whenValues[id], disabled: busy }))} onpick={(where) => place(row.id, index, where)} />
                    {/if}
                    <button class="quiet icon-only" data-testid="keybinding-clear" aria-label={strings.keyboard.clear} title={strings.keyboard.clear} disabled={busy} onclick={() => remove(row.id, index)}><X size={14} /></button>
                  {/if}
                  {@render tools(index === 0)}
                </div>
              {/each}
              {#if recording?.id === row.id && recording.index === row.keys.length}
                <div class="key">{@render capture(row.wheel)}{@render tools(row.keys.length === 0)}</div>
              {:else if row.keys.length === 0}
                <div class="key">
                  <button class="chord unset" aria-describedby={attributes['aria-describedby']} data-testid="keybinding-edit" title={strings.keyboard.change} disabled={busy} onclick={() => start(row.id, 0)} onkeydown={(event) => onchord(event, row.id, 0)}>
                    <span class="caps" data-testid="keybinding-key"><span class="none ui-label">{strings.keyboard.none}</span></span>
                  </button>
                  {@render tools(true)}
                </div>
              {/if}
              </div>
            </div>
          {/snippet}
        </SettingField>
      {/each}
    </SettingsSection>
  {:else}
    <p class="intro">{strings.keyboard.noMatch}</p>
  {/each}

  {#if parts.has(groups.length)}
    <SettingsSection id="settings-keybinding-file" title={strings.keyboard.file} info={strings.keyboard.fileHint}>
      <div class="file">
        <span class="mono path" data-testid="keybindings-path" title={store.keybindings?.path ?? ''}>{store.keybindings?.path ?? ''}</span>
        {#if store.pickerAvailable}
          <button type="button" data-testid="keybindings-open" disabled={!store.keybindings} onclick={() => void openFile()}><span class="ui-label">{strings.keyboard.openFile}</span></button>
        {:else}
          <button type="button" data-testid="keybindings-copy" disabled={!store.keybindings} onclick={() => void store.copy(store.keybindings?.path ?? '')}><span class="ui-label">{strings.keyboard.copyPath}</span></button>
        {/if}
      </div>
    </SettingsSection>
  {/if}
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: 16px;
    /* It takes the keyboard only when the button that had it is gone. */
    outline: none;
  }
  /* One measure for every block, the settings cards' own. */
  .page > :global(*) {
    width: 100%;
    max-width: var(--settings-width);
  }
  .bar {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--input);
  }
  .bar .reset-all { flex: none; }
  .bar .reset-confirm { flex: 1; }
  .intro {
    margin: 0;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    line-height: 1.6;
  }

  .search {
    flex: 1;
    min-width: 0;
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
    border-color: var(--color-accent);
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
  /* A command's name keeps a column of its own: past that, its keys wrap under it rather than squeeze it to a word a line. */
  .page :global(.setting-field > .text) { flex-basis: 12rem; }
  .keys { margin-inline-start: auto; }
  .tag {
    flex: none;
    margin-inline-start: var(--space-2);
    font-size: var(--text-xs);
    color: var(--color-subtle);
  }
  .keys {
    display: flex;
    align-items: flex-start;
    justify-content: flex-end;
    gap: 4px;
  }
  /* One line per key, so a second key or a place chosen never squeezes the first. */
  .list {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 2px;
  }
  .key {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
  }
  /* Where a key works, as quiet as its caps: the height of the chord beside it, its edge drawn only on hover or open. */
  .key :global(.choice-select .trigger) {
    min-height: var(--control-sm);
    padding: 0 var(--space-2);
    gap: var(--space-1);
    border-color: transparent;
    background: transparent;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }
  .key :global(.choice-select .trigger:hover:not(:disabled)), .key :global(.choice-select .trigger[aria-expanded='true']) {
    border-color: var(--color-border);
    background: var(--color-hover);
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .keys .key :global(.choice-select), .keys .key :global(.choice-select .trigger) { width: auto; }
    .keys .key :global(.choice-select .trigger) { min-height: var(--control-sm); }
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
  /* No key yet: an empty cap, dashed, so it reads as a place to click like the caps do. */
  .chord.unset {
    border: 1px dashed var(--color-border);
  }
  .chord.unset:hover:not(:disabled) {
    border-color: var(--color-edge);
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
  /* One line: a narrow window ends it with an ellipsis, the whole path in its title. */
  .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
