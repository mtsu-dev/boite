<script lang="ts">
  import { holdingPaletteKeys, takePaletteKeys } from '../lib/palette-typeahead';
  import ModalScrim from './ModalScrim.svelte';
  import { errorText } from '../lib/errors';
  import { tick, untrack } from 'svelte';
  import { ArrowUp, ChevronDown, ChevronRight, Folder, FolderOpen, FolderPlus, Monitor, X } from '@lucide/svelte';
  import { Closing } from '../lib/closing.svelte';
  import { mobileOverlay } from '../lib/mobile-history';
  import { focusInitial, trapModalTab } from '../lib/focus';
  import { workspace } from '../lib/workspace.svelte';
  import { strings } from '../lib/strings';
  import { fill } from '../lib/i18n.svelte';
  import { confirm } from '../lib/confirm.svelte';
  import type { Store } from '../lib/store.svelte';
  import Menu from './Menu.svelte';
  let { store }: { store: Store } = $props();
  const overlay = new Closing();
  let card = $state<HTMLDivElement>();
  let input = $state<HTMLInputElement>();
  let path = $state('');
  let parent = $state<string | null>(null);
  let directories = $state<{ name: string; path: string }[]>([]);
  let busy = $state(false);
  let error = $state('');
  /** The machine's home folder, where a browse with no path starts. */
  let home: string | null = null;
  let revision = 0;
  let following: ReturnType<typeof setTimeout> | undefined;
  const FOLLOW_MS = 350;
  $effect(() => () => clearTimeout(following));
  let target = $state<Store>();
  const selected = $derived(target ?? store);
  const available = $derived(workspace.machinesOr(store));
  const machineName = $derived(available.find(m => m.store === selected)?.label ?? strings.connection.local);
  const machines = $derived([
    ...available.map(m => ({ id: m.id, label: m.label, active: m.store === selected })),
    { id: 'manage', label: strings.connection.manage }
  ]);
  $effect(() => {
    ++revision;
    if (!store.projectPickerOpen) { overlay.hide(); return; }
    target = store;
    overlay.show();
    void untrack(() => browse());
    // What was typed while its code loaded is held for the field (App.svelte), not left in the message box behind it.
    void tick().then(() => {
      const held = untrack(() => holdingPaletteKeys()) ? takePaletteKeys().text : '';
      if (held && store.projectPickerOpen) path = held;
      focusInitial(input, card);
    });
  });

  /** Lists the folder; `quiet` is the list following the field: no busy state, no refusal, the field left as typed. */
  async function browse(target?: string, quiet = false) {
    clearTimeout(following);
    // A machine too old to take a device's project would refuse its browse too: say why, without asking it.
    if (!selected.addsProjects) { busy = false; error = strings.firstRun.deviceOlderCore; return; }
    const request = ++revision;
    const owner = selected;
    const client = owner.client;
    const clientGeneration = owner.clientGeneration;
    const current = () => request === revision && selected === owner && client === owner.client && clientGeneration === owner.clientGeneration && store.projectPickerOpen;
    if (!quiet) { busy = true; error = ''; }
    const asked = path;
    try {
      const result = await owner.browseProjects(target);
      if (!current()) return;
      if (target === undefined) home = result.path;
      // A path typed while the folder loaded is the user's: the listing does not overwrite it.
      if (path !== asked) return;
      if (!quiet) path = result.path;
      parent = result.parent; directories = result.directories;
    } catch (failure) {
      // A path half typed is often no folder yet: the list stays where it was until Return asks for it.
      if (current() && !quiet) error = errorText(failure);
    } finally { if (current()) busy = false; }
  }
  $effect(() => { if (overlay.open) return mobileOverlay(close); });
  function close() {
    ++revision;
    clearTimeout(following);
    store.projectPickerOpen = false;
  }
  async function machine(id: string) {
    if (id === 'manage') { close(); store.showSettings('machines'); return; }
    const next = available.find(m => m.id === id)?.store;
    if (!next || next === selected) return;
    ++revision; clearTimeout(following); target = next; busy = true; error = ''; directories = []; path = ''; parent = null; home = null;
    if (next.connection !== 'ready') { busy = false; error = strings.connection.unavailable; return; }
    await browse();
  }
  async function open() {
    const folder = path.trim();
    if (busy || !folder) return;
    // The home folder or a whole disk holds every login and file of the machine: an agent there reaches all of it.
    const wide = whole(folder);
    if (wide && !await confirm.ask({ title: wide === 'home' ? strings.firstRun.homeTitle : strings.firstRun.rootTitle, body: fill(strings.firstRun.wideBody, { path: folder }), confirmLabel: strings.firstRun.wideConfirm, cancelLabel: strings.common.cancel, danger: true })) return;
    await choose(false);
  }
  /** Whether `folder` is the machine's home folder or a disk root (`/`, `C:\`), whatever separators end it. */
  function whole(folder: string): 'home' | 'root' | null {
    const bare = (value: string) => value.replace(/[\\/]+$/, '');
    const trimmed = bare(folder);
    if (trimmed === '' || /^[A-Za-z]:$/.test(trimmed)) return 'root';
    if (home === null) return null;
    const own = bare(home);
    // A Windows path names the same folder in any case.
    return (/^[A-Za-z]:/.test(own) ? own.toLowerCase() === trimmed.toLowerCase() : own === trimmed) ? 'home' : null;
  }
  async function native() {
    if (busy) return;
    await choose(true);
  }
  async function choose(native: boolean) {
    const owner = selected;
    const client = owner.client;
    const generation = owner.navigationGeneration;
    const currentRevision = ++revision;
    const current = () => currentRevision === revision && selected === owner && client === owner.client && generation === owner.navigationGeneration && store.projectPickerOpen;
    busy = true;
    try {
      const project = native ? await owner.pickProject({ navigate: false, current }) : await owner.addProject(path.trim(), { navigate: false, inline: true });
      if (!current()) return;
      if (project) { close(); await workspace.select(owner, undefined, project.id); }
      else if (!native) {
        // The refusal reads once, here beside the path: the machine's toast would say it twice and outlive the dialog.
        error = owner.error ?? strings.connection.unavailable;
        owner.error = null;
      }
    } catch (failure) {
      if (current()) error = errorText(failure);
    } finally { if (current()) busy = false; }
  }
  /** A refusal named the path that was there: a new path is not refused yet. Why the machine cannot add at all stays. */
  function edited() {
    if (selected.addsProjects && selected.connection === 'ready') error = '';
    // The list follows a typed folder once typing pauses, so what Add takes is what the list shows.
    clearTimeout(following);
    const typed = path.trim();
    if (typed && selected.addsProjects && selected.connection === 'ready') following = setTimeout(() => void browse(typed, true), FOLLOW_MS);
  }
  function keydown(event: KeyboardEvent) {
    // The confirm over this dialog answers its own keys.
    if (!store.projectPickerOpen || confirm.current) return;
    if (event.key === 'Escape' && !event.defaultPrevented) { event.preventDefault(); event.stopPropagation(); close(); }
  }
</script>

<svelte:window onkeydown={keydown} onkeydowncapture={event => { if (store.projectPickerOpen && !confirm.current) trapModalTab(event, card); }} />
{#if overlay.shown}
  <ModalScrim {overlay} onclose={close} --modal-inset="16px">
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="project-picker-title" tabindex="-1" bind:this={card} data-testid="project-picker">
      <header><h2 id="project-picker-title">{strings.firstRun.heading}</h2><button type="button" class="ghost icon" aria-label={strings.common.cancel} onclick={close}><X size={16} /></button></header>
      <div class="body">
        <!-- One machine names no machine: the folder is the only choice left. -->
        {#if available.length > 1}
          <div class="field-label">{strings.connection.machine}</div>
          <Menu items={machines} onpick={id => void machine(id)} label={strings.connection.machine} placement="bottom" testid="project-machine"><Monitor size={15} /><span class="ui-label">{machineName}</span><ChevronDown size={13} /></Menu>
        {/if}
        <label for="project-folder">{strings.connection.folder}</label>
        <form onsubmit={e => { e.preventDefault(); void browse(path); }} data-testid="add-project-form">
          <input id="project-folder" data-testid="project-path" bind:this={input} bind:value={path} oninput={edited} spellcheck="false" autocomplete="off" placeholder={strings.firstRun.pathPlaceholder} />
          <button type="submit" class="ghost icon" disabled={busy || !path.trim()} aria-label={strings.connection.browse} title={strings.connection.browse}><ChevronRight size={16} /></button>
          {#if selected.pickerAvailable}<button type="button" class="ghost icon" data-testid="pick-project" disabled={busy} aria-label={strings.connection.nativeBrowse} title={strings.connection.nativeBrowse} onclick={() => void native()}><FolderOpen size={17} /></button>{/if}
        </form>
        <div class="folders" aria-busy={busy}>
          {#if parent}<button type="button" class="ghost folder" disabled={busy} onclick={() => void browse(parent!)}><ArrowUp size={15} /><span class="ui-label">{strings.connection.parent}</span></button>{/if}
          {#each directories as directory (directory.path)}<button type="button" class="ghost folder" disabled={busy} onclick={() => void browse(directory.path)}><Folder size={15} /><span class="ui-label">{directory.name}</span><ChevronRight size={13} /></button>{/each}
          {#if !busy && directories.length === 0 && !error}<p class="muted">{strings.connection.emptyFolder}</p>{/if}
        </div>
        {#if error}<p class="error" role="alert">{error}</p>{/if}
      </div>
      <footer><button type="button" class="ghost" data-testid="project-cancel" onclick={close}><span class="ui-label">{strings.common.cancel}</span></button><button type="button" class="primary" data-testid="project-add" disabled={busy || !path.trim() || !selected.addsProjects || selected.connection !== 'ready'} onclick={() => void open()}><FolderPlus size={15} /><span class="ui-label">{strings.firstRun.add}</span></button></footer>
    </div>
  </ModalScrim>
{/if}

<style>
  .dialog { width: min(480px, 100%); max-height: calc(100dvh - 32px); overflow-x: hidden; overflow-y: auto; background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); }
  header, footer { display: flex; align-items: center; gap: 8px; padding: 12px 16px; }
  header { justify-content: space-between; border-bottom: 1px solid var(--color-border); }
  h2 { font-size: var(--text-md); font-weight: 600; }
  .body { padding: 16px; }
  .field-label, label { display: block; margin-bottom: 8px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  label:not(:first-child) { margin-top: 20px; }
  form { display: flex; gap: 6px; }
  input { width: 100%; min-width: 0; font-family: var(--font-mono); font-size: var(--text-sm); }
  form button { height: var(--input); flex: none; }
  .folders { margin-top: 12px; height: 220px; overflow-x: hidden; overflow-y: auto; border: 1px solid var(--color-border); border-radius: var(--radius-md); padding: 4px; }
  .folder { width: 100%; justify-content: flex-start; gap: 10px; height: var(--row); font-weight: 400; }
  .folder span { flex: 1; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .folders p { padding: 12px; font-size: var(--text-sm); }
  .error { margin-top: 12px; }
  footer { justify-content: flex-end; border-top: 1px solid var(--color-border); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .folders { height: 180px; } }
</style>
