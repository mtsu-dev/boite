<script lang="ts">
  import { ChevronDown } from '@lucide/svelte';
  import { checkSettingsPatch, storageCleanupOf, type StorageCleanup, type WorktreeKeepWhen } from '@boite/contracts';
  import Menu from './Menu.svelte';
  import SettingField from './SettingField.svelte';
  import SaveStatus from './SaveStatus.svelte';
  import { Autosave } from '../lib/autosave.svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  /**
   * What Boite deletes by itself (`storageCleanup`): which worktree files keep
   * a finished worktree, how long an idle open conversation keeps its folder,
   * and the scratch folders whose old entries go. One object, saved whole
   * when a field is left or a choice picked; a refused value says why under
   * the section and is not sent.
   */
  let { store }: { store: Store } = $props();
  const s = strings.settings.worktrees;
  type Draft = { keepWhen: WorktreeKeepWhen; idleDays: string; folders: string; scratchDays: string; keep: string };
  let draft = $state<{ owner: Store; value: Draft } | null>(null);

  let saved = $derived<StorageCleanup>(storageCleanupOf(store.settings ?? {}));
  let current = $derived<Draft>(draft?.owner === store ? draft.value : {
    keepWhen: saved.worktreeKeepWhen,
    idleDays: String(saved.worktreeIdleDays),
    folders: saved.scratchFolders.join('\n'),
    scratchDays: String(saved.scratchAfterDays),
    keep: saved.scratchKeep.join('\n')
  });
  const lines = (text: string) => text.split('\n').map(line => line.trim()).filter(Boolean);
  const whole = (text: string) => /^\d+$/.test(text.trim()) ? Number(text.trim()) : Number.NaN;
  const patch = () => ({ storageCleanup: {
    worktreeKeepWhen: current.keepWhen,
    worktreeIdleDays: whole(current.idleDays),
    scratchFolders: lines(current.folders),
    scratchAfterDays: whole(current.scratchDays),
    scratchKeep: lines(current.keep)
  } satisfies StorageCleanup });
  const save = new Autosave(write, () => checkSettingsPatch(patch()).ok ? null : s.cleanupInvalid);
  $effect(() => () => void save.flush());
  let disabled = $derived(!store.settings || store.connection !== 'ready');
  let keepItems = $derived([
    { id: 'uncommitted-changes', label: s.keepUncommitted, active: current.keepWhen === 'uncommitted-changes' },
    { id: 'any-local-files', label: s.keepAnyFile, active: current.keepWhen === 'any-local-files' }
  ]);

  /** Typing only changes the draft; leaving the field or picking a choice saves it. */
  function edit(value: Partial<Draft>) {
    draft = { owner: store, value: { ...current, ...value } };
    save.discard();
  }
  function commit() { save.change(''); }

  async function write() {
    const owner = store;
    const submitted = current;
    const ok = await owner.saveSettings(patch());
    if (store !== owner) return;
    if (ok && current === submitted) draft = null;
    if (!ok) throw new Error(s.cleanupSaveFailed);
  }
</script>

<form class="cleanup" data-testid="storage-cleanup" onsubmit={event => { event.preventDefault(); commit(); }}>
  <fieldset {disabled}>
    <div class="head">
      <h3 class="ui-label">{s.cleanup}</h3>
      <SaveStatus {save} />
    </div>
    <p class="hint">{s.cleanupHint}</p>
    <SettingField title={s.keepWhen} help={s.keepWhenHint} field={false}>
      {#snippet control()}
        <Menu items={keepItems} label={s.keepWhen} placement="bottom" align="end" testid="storage-cleanup-keep"
          onpick={id => { edit({ keepWhen: id as WorktreeKeepWhen }); commit(); }}>
          <span class="ui-label">{current.keepWhen === 'any-local-files' ? s.keepAnyFile : s.keepUncommitted}</span><ChevronDown size={13} />
        </Menu>
      {/snippet}
    </SettingField>
    {#snippet days(value: string, testid: string, set: (text: string) => void, attributes: Record<string, unknown>)}
      <span class="field">
        <input {...attributes} type="number" inputmode="numeric" min="0" max="3650" step="1" {value} data-testid={testid}
          oninput={event => set(event.currentTarget.value)} onchange={commit} />
        <span class="unit ui-label">{s.days}</span>
      </span>
    {/snippet}
    <SettingField title={s.idleDays} help={s.idleDaysHint}>
      {#snippet control(attributes)}{@render days(current.idleDays, 'storage-cleanup-idle', text => edit({ idleDays: text }), attributes)}{/snippet}
    </SettingField>
    <SettingField title={s.scratchFolders} hint={s.scratchFoldersHint} stacked>
      {#snippet control(attributes)}
        <textarea {...attributes} rows="2" spellcheck="false" autocomplete="off" value={current.folders} data-testid="storage-cleanup-folders"
          oninput={event => edit({ folders: event.currentTarget.value })} onchange={commit}></textarea>
      {/snippet}
    </SettingField>
    <SettingField title={s.scratchDays}>
      {#snippet control(attributes)}{@render days(current.scratchDays, 'storage-cleanup-scratch-days', text => edit({ scratchDays: text }), attributes)}{/snippet}
    </SettingField>
    <SettingField title={s.scratchKeep} hint={s.scratchKeepHint} stacked>
      {#snippet control(attributes)}
        <textarea {...attributes} rows="2" spellcheck="false" autocomplete="off" value={current.keep} data-testid="storage-cleanup-keep-list"
          oninput={event => edit({ keep: event.currentTarget.value })} onchange={commit}></textarea>
      {/snippet}
    </SettingField>
    {#if save.state === 'invalid'}<p class="error" role="alert" data-testid="storage-cleanup-error">{save.error}</p>{/if}
  </fieldset>
</form>

<style>
  form { margin-bottom: 20px; padding-bottom: 20px; border-bottom: 1px solid var(--color-border); }
  fieldset { border: 0; margin: 0; padding: 0; min-width: 0; display: flex; flex-direction: column; gap: var(--space-2); }
  .head { display: flex; align-items: center; gap: 8px; }
  h3 { flex: 1; min-width: 0; font-size: var(--text-sm); font-weight: 600; }
  .hint { margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .field { display: inline-flex; flex: none; align-items: center; gap: var(--space-2); }
  input { width: 72px; text-align: right; }
  textarea { width: 100%; min-width: 0; font-family: var(--font-mono); font-size: var(--text-sm); resize: vertical; }
  .unit { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .error { white-space: normal; overflow-wrap: anywhere; }
</style>
