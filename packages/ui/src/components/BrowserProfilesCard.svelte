<script lang="ts">
  import { errorText } from '../lib/errors';
  import { BROWSER_ENGINES, BROWSER_PROFILE_NAME_MAX, BROWSER_PROFILES_MAX, checkSettingsPatch, DEFAULT_BROWSER_PROFILE, type BrowserEngine, type BrowserProfile } from '@boite/contracts';
  import { tick } from 'svelte';
  import { ChevronDown } from '@lucide/svelte';
  import InfoTip from './InfoTip.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import CardScope from './CardScope.svelte';
  import BrowserUserAgent from './BrowserUserAgent.svelte';
  import Menu from './Menu.svelte';
  import { canCopySignIns, copySignIns } from '../lib/browser-cookies';
  import { workspace } from '../lib/workspace.svelte';
  import { browserBridge } from '../lib/browser-bridge';
  import { browserProfiles, newProfileId } from '../lib/browser-profiles.svelte';
  import { confirm } from '../lib/confirm.svelte';
  import { rightPanel } from '../lib/right-panel.svelte';
  import { fill, strings } from '../lib/strings';

  /**
   * The built-in browser on this computer and its profiles: add, rename,
   * delete, the one new tabs open in, and a copy of a profile's sign-ins to
   * the agent browser of a machine.
   * `default` is the session tabs had before there were profiles and cannot
   * go; a private tab is chosen per tab, never here.
   */
  const s = $derived(strings.browserProfiles);
  const uid = $props.id();

  let draft = $state('');
  let renaming = $state<string | null>(null);
  let renamed = $state('');
  let problem = $state('');
  let busy = $state(false);
  let field = $state<HTMLInputElement | undefined>(undefined);
  let notice = $state('');
  /** The profile whose User-Agent form is open: its engine waits until the form closes. */
  let editingAgent = $state<string | null>(null);

  /** The machines whose agent browser the owner may hand sign-ins to: connected, with full control. */
  let targets = $derived(canCopySignIns() ? workspace.machines.filter((machine) => machine.store.owner && machine.store.connection === 'ready') : []);

  /** The profile's cookies go to the agent browser of the machine picked, which makes the profile if it has none. */
  async function copy(profile: BrowserProfile, machineId: string): Promise<void> {
    const machine = targets.find((one) => one.id === machineId);
    if (!machine) return;
    busy = true;
    problem = '';
    notice = '';
    try {
      const count = await copySignIns({ id: profile.id, name: profile.name }, machine.store);
      notice = count ? fill(s.copied, { count: String(count), name: profile.name, machine: machine.label }) : fill(s.copiedNone, { name: profile.name });
    } catch (error) {
      problem = fill(s.copyFailed, { reason: errorText(error) });
    } finally { busy = false; }
  }

  let rows = $derived([{ id: DEFAULT_BROWSER_PROFILE, name: s.default }, ...browserProfiles.list]);
  /**
   * A name past the limit says so while it is typed: a field that stopped
   * taking keys cut a long name mid-word without a word.
   */
  /** Counted in characters as seen, so an emoji is one, as the machine counts it (contracts/src/browser.ts). */
  const tooLong = (name: string): string => {
    const count = [...name.trim()].length;
    return count > BROWSER_PROFILE_NAME_MAX ? fill(s.nameTooLong, { count: String(count), max: String(BROWSER_PROFILE_NAME_MAX) }) : '';
  };
  let draftTooLong = $derived(tooLong(draft));
  let renameTooLong = $derived(renaming === null ? '' : tooLong(renamed));
  let ready = $derived(browserProfiles.source?.settings != null);
  /** Only the Windows desktop app hosts `app` tabs: elsewhere every profile runs in Chrome, so no choice is offered. */
  let chromeOnly = $derived(!!browserProfiles.source?.core && browserProfiles.source.core.os !== 'windows');
  /** The built-in profiles show under their names in the app's language, which a profile cannot take either. */
  const reserved = (name: string): boolean => [s.default, s.private].some(shown => shown.toLocaleLowerCase() === name.trim().toLocaleLowerCase());

  /** The list as the core would store it, or why not. */
  function checked(profiles: BrowserProfile[], name: string): BrowserProfile[] | null {
    const result = checkSettingsPatch({ browserProfiles: profiles });
    if (!result.ok || reserved(name)) {
      problem = profiles.length > BROWSER_PROFILES_MAX ? fill(s.tooMany, { count: String(BROWSER_PROFILES_MAX) }) : fill(s.invalidName, { default: s.default, private: s.private });
      return null;
    }
    problem = '';
    return result.patch.browserProfiles ?? profiles;
  }

  async function save(change: (profiles: BrowserProfile[]) => BrowserProfile[] | null, defaultId?: string): Promise<boolean> {
    busy = true;
    try { return await browserProfiles.save(change, defaultId); } finally { busy = false; }
  }

  async function add(event: Event): Promise<void> {
    event.preventDefault();
    const profile = { id: newProfileId(), name: draft };
    if (await save(profiles => checked([...profiles, profile], profile.name))) draft = '';
  }

  const engineName = (engine: BrowserEngine): string => (engine === 'app' ? s.engineApp : s.engineChrome);

  /** Only the owner picks it, here: the core reads it when the profile's agent browser next starts. */
  async function pickEngine(id: string, engine: BrowserEngine): Promise<void> {
    if (browserProfiles.engine(id) === engine) return;
    busy = true;
    problem = '';
    try { await browserProfiles.saveEngine(id, engine); } finally { busy = false; }
  }

  async function startRename(profile: BrowserProfile): Promise<void> {
    renaming = profile.id;
    renamed = profile.name;
    problem = '';
    await tick();
    // `select()` is not bound to focus the field: the keys typed next could land on the page.
    field?.focus();
    field?.select();
  }

  async function rename(event: Event): Promise<void> {
    event.preventDefault();
    const id = renaming;
    const name = renamed;
    if (await save(profiles => checked(profiles.map(profile => profile.id === id ? { ...profile, name } : profile), name))) renaming = null;
  }

  function cancelRename(): void {
    renaming = null;
    problem = '';
  }

  function renameKey(event: KeyboardEvent): void {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    cancelRename();
  }

  /**
   * Its tabs close first, then the shell erases what the profile kept, then the
   * list forgets it. If erasure is unavailable or fails, the entry stays and
   * the reason is shown. A Linux core's profiles hold no tab a desktop app
   * hosts, only its agent browser's data, which the core erases once the list
   * forgets the profile (`pruneProfiles` in the core): any client deletes them.
   */
  async function remove(profile: BrowserProfile): Promise<void> {
    const erase = browserBridge.deleteProfile?.bind(browserBridge);
    if (!erase && browserProfiles.source?.core?.os !== 'linux') { problem = s.deleteUnavailable; return; }
    const sure = await confirm.ask({
      title: fill(s.deleteTitle, { name: profile.name }),
      body: s.deleteBody,
      confirmLabel: strings.common.delete,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (!sure) return;
    // A rename left open would stay on the row that takes the deleted one's place.
    renaming = null;
    busy = true;
    problem = '';
    rightPanel.closeProfile(profile.id);
    try {
      if (erase) await erase(profile.id);
      await save(profiles => profiles.filter(one => one.id !== profile.id));
    } catch (error) {
      problem = fill(s.deleteFailed, { reason: errorText(error) });
    } finally { busy = false; }
  }
</script>

<SettingsSection id="settings-browser-profiles" testid="browser-profiles-card" title={s.card}>
  {#snippet actions()}<CardScope />{/snippet}
  <h3 class="ui-label-box"><span class="ui-label">{s.heading}</span><InfoTip topic={s.heading} text={s.hint} /></h3>
  <ul>
    {#each rows as profile (profile.id)}
      {@const builtIn = profile.id === DEFAULT_BROWSER_PROFILE}
      {@const isDefault = profile.id === browserProfiles.defaultId}
      {@const engine = browserProfiles.engine(profile.id)}
      <li data-testid="browser-profile-row" data-profile={profile.id}>
        {#if renaming === profile.id}
          <form class="rename" onsubmit={rename}>
            <input bind:this={field} bind:value={renamed} aria-label={fill(s.renameLabel, { name: profile.name })} aria-invalid={renameTooLong !== ''} data-testid="browser-profile-rename-input" onkeydown={renameKey} />
            <button type="submit" class="small" disabled={busy || renameTooLong !== ''}>{strings.common.save}</button>
            <button type="button" class="small ghost" data-testid="browser-profile-rename-cancel" onclick={cancelRename}>{strings.common.cancel}</button>
          </form>
          {#if renameTooLong || problem}<p class="problem row-problem" role="alert" data-testid="browser-profile-rename-error">{renameTooLong || problem}</p>{/if}
        {:else}
          <span class="what">
            <span class="name" title={profile.name}>{profile.name}</span>
            {#if isDefault}<span class="flag" data-testid="browser-profile-default">{s.isDefault}</span>{/if}
          </span>
          {#if targets.length}
            <Menu items={targets.map((machine) => ({ id: machine.id, label: machine.label }))} onpick={(id) => void copy(profile, id)} label={fill(s.copySignInsHint, { name: profile.name })} variant="ghost" testid="browser-profile-copy"><span class="ui-label">{s.copySignIns}</span></Menu>
          {/if}
          {#if !isDefault}
            <button type="button" class="small ghost" data-testid="browser-profile-make-default" disabled={busy || !ready} onclick={() => void save(profiles => profiles, profile.id)}>{s.makeDefault}</button>
          {/if}
          {#if !builtIn}
            <button type="button" class="small ghost" data-testid="browser-profile-rename" disabled={busy || !ready} onclick={() => void startRename(profile)}>{strings.common.rename}</button>
            <button type="button" class="small ghost danger" data-testid="browser-profile-delete" disabled={busy || !ready} onclick={() => void remove(profile)}>{strings.common.delete}</button>
          {/if}
          {#if chromeOnly}
            <span class="engine ui-label" data-testid="browser-profile-engine-fixed">{fill(s.engine, { name: s.engineChrome })}</span>
          {:else}
            <!-- No tooltip: it would sit on the list's first option. -->
            <Menu items={BROWSER_ENGINES.map((id) => ({ id, label: engineName(id), checked: id === engine, radio: true }))} onpick={(id) => void pickEngine(profile.id, id as BrowserEngine)} label={fill(s.engineLabel, { name: profile.name })} titled={false} variant="ghost" placement="bottom" align="end" disabled={busy || !ready || editingAgent === profile.id} testid="browser-profile-engine"><span class="ui-label">{fill(s.engine, { name: engineName(engine) })}</span><ChevronDown size={13} aria-hidden="true" /></Menu>
          {/if}
          {#if !builtIn && (engine === 'chrome' || chromeOnly)}
            <BrowserUserAgent {profile} disabled={busy || !ready} bind:open={() => editingAgent === profile.id, (open) => { editingAgent = open ? profile.id : editingAgent === profile.id ? null : editingAgent; }} />
          {/if}
        {/if}
      </li>
    {/each}
  </ul>
  <form class="add" onsubmit={add}>
    <input id="{uid}-name" bind:value={draft} aria-label={s.addLabel} placeholder={s.addPlaceholder} aria-invalid={draftTooLong !== ''} data-testid="browser-profile-name" />
    <button type="submit" disabled={busy || !ready || draft.trim() === '' || draftTooLong !== ''} data-testid="browser-profile-add">{s.add}</button>
  </form>
  {#if draftTooLong}<p class="problem" role="status" data-testid="browser-profile-too-long">{draftTooLong}</p>{/if}
  {#if problem && renaming === null}<p class="problem" role="alert" data-testid="browser-profile-error">{problem}</p>{/if}
  {#if notice}<p class="notice" role="status" data-testid="browser-profile-notice">{notice}</p>{/if}
</SettingsSection>

<style>
  h3 { margin: 4px 0 10px; font-size: var(--text-sm); font-weight: 500; color: var(--color-muted-foreground); }
  ul { list-style: none; margin: 0 0 12px; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-height: var(--row);
    padding: 4px 4px 4px 10px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
  }
  /* On a narrow screen the buttons go under the name rather than over it. */
  .what { flex: 1 1 8em; min-width: 0; display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); }
  .flag { font-size: var(--text-xs); color: var(--color-subtle); }
  li button { flex: none; }
  /* The copy menu's ghost trigger is a square icon button by default; this one
     carries words, so it sizes like the row's other small ghost buttons. */
  li :global(.menu) { flex: none; max-width: 100%; }
  li :global(.menu .trigger.ghost) { width: auto; max-width: 100%; padding: 0 8px; font-size: var(--text-sm); }
  li :global(.menu .trigger .ui-label) { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .danger { color: var(--color-danger); }
  /* Inline padding only: the label's block padding pays back its negative margin, or alone on a wrapped line its words cross the row's edge. */
  .engine { padding-inline: 8px; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .row-problem { flex-basis: 100%; margin: 0 0 4px; }
  form { display: flex; gap: 8px; align-items: center; margin: 0; }
  .rename { flex: 1; min-width: 0; }
  form input { flex: 1; min-width: 0; }
  .problem { margin: 8px 0 0; color: var(--color-danger); font-size: var(--text-sm); }
  .notice { margin: 8px 0 0; color: var(--color-subtle); font-size: var(--text-sm); }
</style>
