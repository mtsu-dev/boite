<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import SettingSwitch from './SettingSwitch.svelte';
  import SearchField from './SearchField.svelte';
  import Notice from './Notice.svelte';
  import { errorText } from '../lib/errors';
  import { exactTime } from '../lib/format';
  import { ArrowUp, Brain, Check, ChevronRight, FileText, Folder, GitBranch, Link2, Puzzle, RefreshCw, Sparkles, TriangleAlert } from '@lucide/svelte';
  import { RpcErrorCode, type BrainConfig, type BrainSkillHarness, type BrainStatus, type RpcResult } from '@boite/contracts';
  import { RpcFailure, type Client } from '../lib/client';
  import HooksCard from './HooksCard.svelte';
  import BoiteInstructionsCard from './BoiteInstructionsCard.svelte';
  import SyncMark from './SyncMark.svelte';
  import type { Store } from '../lib/store.svelte';
  import { recall } from '../lib/page-memory';
  import { fill, strings } from '../lib/strings';
  import { tick, untrack } from 'svelte';

  let { store }: { store: Store } = $props();
  const uid = $props.id();
  const syncState = `${uid}-sync-state`;
  let status: BrainStatus | null = $state.raw(recall(() => store, 'brain', () => status));
  let path = $state(untrack(() => status?.config.path ?? ''));
  let busy = $state(false);
  let error = $state('');
  /** Why Connect folder refused the typed path, under the field: the next edit of the field clears it. */
  let pathError = $state('');
  let folders = $state.raw<RpcResult<'projects.browse'> | null>(null);
  let editing = $state(false);
  let selected = $state<'instructions' | 'skill' | 'plugin'>('instructions');
  let revision = 0;
  /** The page's own first question, while it is out: a change made over what was kept waits for what the core holds now. Null once it failed. */
  let reading: Promise<BrainStatus | null> | null = null;
  /** Folder reads started by changes made elsewhere: only the last one lands. */
  let folderRead = 0;
  const t = strings.brain;
  const kinds = ['instructions', 'skill', 'plugin'] as const;
  const icons = { instructions: FileText, skill: Sparkles, plugin: Puzzle };
  /** Contents filtered by words of a name, a path or a description: a brain can hold hundreds of skills. */
  let filter = $state('');
  let words = $derived(filter.trim().toLowerCase().split(/\s+/).filter(Boolean));
  let inKind = $derived(status?.entries.filter(entry => entry.kind === selected) ?? []);
  let entries = $derived(words.length ? inKind.filter(entry => {
    const text = `${entry.name} ${entry.path} ${entry.description}`.toLowerCase();
    return words.every(word => text.includes(word));
  }) : inKind);
  /** The folder's first answer is on its way: the cards under its own wait out of sight, asking theirs, or it would push them down as they are read. A link to one of them shows it at once. */
  let coming = $derived(!status && !error && !store.settingsSection && !!store.client && store.owner && store.connection === 'ready');
  let folderName = $derived(status?.config.path?.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? '');
  let autoPull = $derived(status?.config.autoPull ?? { onStartup: false, intervalMinutes: 0 });
  /** The brain has no AGENTS.md to share: said once, with what to do, since trying again cannot help. */
  let noAgentsMd = $derived(status?.links?.some(link => link.remedy === 'brain-agents-md') ?? false);
  let blockedLinks = $derived(!noAgentsMd && (status?.links?.some(link => link.state === 'blocked') ?? false));
  let pathInput = $state<HTMLInputElement>();
  /** The user guide's page on the brain. */
  const GUIDE = 'https://github.com/mtsu-dev/boite/blob/main/docs/brain.md';
  let windowsPermission = $derived(status?.links?.some(link => link.remedy === 'windows-developer-mode') ?? false);
  /** The machine's folder as last heard, which can be ahead of the status shown. */
  let followed = untrack(() => path);
  /** The field follows the machine's folder until something else is typed in it. */
  function follow(config: BrainConfig) {
    const typed = editing || path !== followed;
    followed = config.path ?? '';
    if (!typed) path = followed;
  }
  const failure = (cause: unknown) => cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound ? t.missing : errorText(cause);

  /** What a question brings. The core reads its settings before Git, which can be slow: what it said of them meanwhile is newer. */
  async function ask(client: Client, question = client.call('brain.status', {})): Promise<BrainStatus> {
    const heard: BrainConfig[] = [];
    const off = client.on('brain.configured', config => { heard.push(config); });
    try {
      const next = await question, config = heard.at(-1);
      if (!config) return next;
      // Another folder holds other entries, problems and history: read them, not only the switches.
      return config.path === next.config.path ? { ...next, config } : await ask(client);
    } finally { off(); }
  }

  $effect(() => {
    const client = store.client;
    if (!client || !store.owner || store.connection !== 'ready') return;
    const current = ++revision;
    const known = untrack(() => status !== null);
    error = ''; folders = null; editing = false; busy = !known;
    const asked = ask(client).then(next => {
      if (current === revision) { follow(next.config); status = next; }
      return next;
    }).catch(cause => { if (current === revision) error = failure(cause); return null; })
      .finally(() => {
        if (reading === asked) reading = null;
        if (current === revision && !known) busy = false;
      });
    reading = asked;
    return () => { ++revision; };
  });

  // A change made from elsewhere, the copy from the default machine included, shows here at once,
  // and the next switch spreads the configuration the core holds, not the one this page read.
  $effect(() => {
    const client = store.client;
    if (!client) return;
    return client.on('brain.configured', (config) => {
      if (!status) return;
      follow(config);
      if (config.path !== status.config.path) {
        const current = revision, read = ++folderRead;
        const latest = () => current === revision && read === folderRead;
        void ask(client).then((next) => { if (latest()) status = next; })
          .catch((cause) => { if (latest()) error = failure(cause); });
        return;
      }
      status = { ...status, config };
    });
  });

  async function run(action: 'save' | 'refresh' | 'sync' | 'disconnect' | 'toggle' | 'auto' | 'global' | 'guide' | 'retry-links', policy?: Partial<BrainConfig['autoPull']>) {
    const machine = store, client = machine.client;
    if (!client || busy) return;
    const current = revision;
    // What the press asks for, read before the answer it waits for can change what is shown.
    const typed = path.trim(), was = status?.config;
    busy = true; error = ''; pathError = '';
    try {
      // The page may go meanwhile: the press is sent all the same, on what the read brought.
      const asked = reading, held = asked ? await asked : status;
      if ((asked && !held) || client !== machine.client) return;
      const next = action === 'save' || action === 'disconnect' || action === 'toggle' || action === 'auto' || action === 'global' || action === 'guide' || action === 'retry-links'
        ? await client.call('brain.configure', {
          ...held?.config,
          path: action === 'disconnect' ? null : action === 'save' ? typed : held!.config.path,
          enabled: action === 'disconnect' ? false : action === 'toggle' ? !was!.enabled : action === 'retry-links' ? held!.config.enabled : held?.config.path ? held.config.enabled : true,
          ...(policy ? { autoPull: { onStartup: false, intervalMinutes: 0, ...held?.config.autoPull, ...policy } } : {}),
          ...(action === 'global' ? { globalInstructions: !was!.globalInstructions } : {}),
          ...(action === 'guide' ? { boiteGuide: was!.boiteGuide === false } : {}),
        })
        : await ask(client, action === 'sync' ? client.call('brain.sync', {}) : undefined);
      if (current === revision) {
        follow(next.config); status = next;
        if (action === 'save' || action === 'disconnect' || action === 'toggle') {
          path = followed; folders = null; editing = false;
        }
      }
      // A switch flipped on a machine that follows a home stays as it was flipped here.
      const kept = ({ toggle: 'brain:enabled', auto: 'brain:autoPull', global: 'brain:globalInstructions', guide: 'brain:boiteGuide' } as const)[action as 'toggle'];
      if (kept) void machine.keep([kept]);
    } catch (cause) {
      if (current !== revision) return;
      const refusal = action === 'save' ? pathRefusal(cause) : null;
      if (refusal) pathError = refusal;
      else error = failure(cause);
    }
    finally { if (current === revision) busy = false; }
  }

  /** Link the brain's skills missing from one agent's own skills folder; the core leaves what is already there. */
  async function linkSkills(harness: BrainSkillHarness) {
    const client = store.client;
    if (!client || busy) return;
    const current = revision;
    busy = true; error = '';
    try {
      if (reading) await reading;
      const next = await ask(client, client.call('brain.linkSkills', { harness }));
      if (current === revision) status = next;
    } catch (cause) { if (current === revision) error = failure(cause); }
    finally { if (current === revision) busy = false; }
  }

  /** The core's refusal of the folder field (`brain.path ...`, core/src/brain.ts), in the user's words. */
  function pathRefusal(cause: unknown): string | null {
    if (!(cause instanceof RpcFailure) || cause.code !== RpcErrorCode.InvalidParams || !cause.message.startsWith('brain.path')) return null;
    return cause.message.includes('absolute') ? t.pathNotAbsolute : t.pathMissing;
  }

  /**
   * The system's own folder dialog when this window sits on the machine that
   * holds the brain. A browser, a phone or a remote machine cannot reach that
   * disk through it, so they walk the folders the core lists instead.
   */
  async function choose() {
    if (!store.pickerAvailable) return browse(path || undefined);
    // The dialog stays open as long as the user likes: a folder picked for a
    // core this page no longer shows must not be saved to the one it shows now.
    const current = revision;
    const client = store.client;
    const stale = () => current !== revision || client !== store.client;
    try {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const picked = await open({ directory: true, multiple: false, defaultPath: path.trim() || undefined });
      if (stale()) return;
      if (typeof picked === 'string' && picked.length > 0) path = picked;
    } catch (cause) { if (!stale()) error = failure(cause); }
  }

  /** Change folder opens the field in the card, focused with the path selected, so typing replaces it. */
  function toggleEditing() {
    editing = !editing; path = followed; folders = null;
    if (editing) void tick().then(() => { pathInput?.focus(); pathInput?.select(); });
  }

  /** A folder path that breaks only after its separators, not inside a folder's name; a match, since Safari 15.4 has no lookbehind. */
  const pathParts = (value: string) => value.match(/[^\\/]*[\\/]|[^\\/]+/g) ?? [value];

  /** The core's known entry errors (core/src/brain.ts) in words that say what to change. */
  function entryError(error: string): string {
    if (error.endsWith('expected YAML frontmatter with name and description')) return t.entryNoHeader;
    if (/: (?:name|description) must be a nonempty string$/.test(error)) return t.entryNoHeader;
    if (/: expected a file of at most \d+ bytes$/.test(error)) return t.entryTooBig;
    if (error.endsWith(': link points outside the brain folder')) return t.entryOutside;
    return error;
  }

  /** The folder's known problems in the page's words; any other as the machine says it. */
  function problemText(problem: string): string {
    if (/^Brain instructions and skill catalog exceed \d+ bytes/.test(problem)) return t.tooLarge;
    const outside = /^(.+): link points outside the brain folder$/.exec(problem);
    if (outside) return fill(t.linkOutside, { path: outside[1]! });
    if (/^Brain inventory reached \d+ entries/.test(problem)) return t.tooMany;
    return problem;
  }

  function changeInterval(event: Event & { currentTarget: HTMLInputElement }) {
    const input = event.currentTarget;
    const minutes = input.valueAsNumber;
    input.value = String(autoPull.intervalMinutes);
    if (!Number.isInteger(minutes) || minutes < 1 || minutes > 1440) {
      error = t.intervalHint;
      return;
    }
    void run('auto', { intervalMinutes: minutes });
  }

  async function browse(target?: string) {
    const client = store.client;
    if (!client || busy) return;
    const current = revision;
    busy = true; error = '';
    try {
      const next = await client.call('projects.browse', target ? { path: target } : {});
      if (current === revision) folders = next;
    } catch (cause) { if (current === revision) error = failure(cause); }
    finally { if (current === revision) busy = false; }
  }
</script>

{#snippet folderForm(status: BrainStatus)}
  <form class="folder-form" class:inline={!!status.config.path} id={status.config.path ? undefined : 'settings-brain-folder'} onsubmit={event => { event.preventDefault(); void run('save'); }}>
    {#if !status.config.path}<Brain size={32} strokeWidth={1.5} /><h2>{t.empty}</h2><p>{t.emptyHint} <a href={GUIDE} target="_blank" rel="noreferrer" data-testid="brain-guide-link">{t.guide}</a></p>{/if}
    <SettingField title={t.folder} stacked error={pathError || undefined} errorTestid="brain-path-error">
      {#snippet control(attributes)}
        <div class="path-row">
          <input {...attributes} data-testid="brain-path" bind:this={pathInput} bind:value={path} placeholder={t.pathHint} disabled={busy} oninput={() => { pathError = ''; }} />
          <button type="button" disabled={busy} data-testid="brain-browse" onclick={() => void choose()}><Folder size={15} /><span class="ui-label">{t.browse}</span></button>
        </div>
      {/snippet}
    </SettingField>
    {#if folders}
      <div class="folders" data-testid="brain-folders">
        <code>{folders.path}</code>
        {#if folders.parent}<button type="button" class="ghost" disabled={busy} onclick={() => void browse(folders!.parent!)}><ArrowUp size={15} /><span class="ui-label">{strings.connection.parent}</span></button>{/if}
        {#each folders.directories as directory (directory.path)}<button type="button" class="ghost folder" disabled={busy} onclick={() => void browse(directory.path)}><Folder size={15} /><span class="ui-label">{directory.name}</span></button>{/each}
        <button type="button" disabled={busy} onclick={() => { path = folders!.path; folders = null; }}><span class="ui-label">{t.useFolder}</span></button>
      </div>
    {/if}
    <div class="form-actions"><button class="primary" type="submit" disabled={busy || !path.trim()} data-testid="brain-save"><span class="ui-label">{status.config.path ? strings.common.save : t.save}</span></button>{#if status.config.path}<button type="button" class="ghost" disabled={busy} onclick={() => void run('disconnect')} data-testid="brain-disconnect"><span class="ui-label">{t.disconnect}</span></button>{/if}</div>
  </form>
{/snippet}

{#snippet linkHelp()}
  {#if blockedLinks}
    <div class="link-help">
      <Notice icon={TriangleAlert} tone="caution" role="alert" testid="brain-link-help" detail={windowsPermission ? t.windowsPermission : t.linkFailure}>
        {#if windowsPermission}
          <ol>
            <li>{t.windowsOpen} <code>ms-settings:developers</code></li>
            <li>{t.windowsEnable}</li>
            <li>{t.windowsRetry}</li>
          </ol>
          <span>{t.windowsAdmin}</span>
        {/if}
        {#snippet actions()}
          <button type="button" class="small" disabled={busy} onclick={() => void run('retry-links')} data-testid="brain-link-retry"><RefreshCw /><span class="ui-label">{strings.common.retry}</span></button>
        {/snippet}
      </Notice>
    </div>
  {/if}
{/snippet}

<div class="page" class:coming data-testid="brain-page" aria-busy={busy}>
  {#if coming}<p class="loading-notice" role="status">{strings.parts.loading}</p>{/if}
  {#if error}<p class="error" role="alert" data-testid="brain-error">{error}</p>{/if}
  {#if status && !status.config.path}
    {@render linkHelp()}
    {#each status.links ?? [] as link (link.path)}
      {#if link.error}<p class="error" role="alert">{link.error}</p>{/if}
    {/each}
  {/if}
  {#if status?.config.path}
    {@const config = status.config}
    <SettingsSection title={folderName || status.config.path} id="settings-brain-folder" testid="brain-sync-card">
      <div class="connection-top">
        <div class="folder-mark"><Brain size={24} strokeWidth={1.5} /></div>
        <div class="folder-info"><code class="path">{#each pathParts(status.config.path) as part, index (index)}{part}<wbr />{/each}</code></div>
        <button class="ghost small" disabled={busy} aria-expanded={editing} onclick={toggleEditing} data-testid="brain-change"><span class="ui-label">{editing ? strings.common.cancel : t.change}</span></button>
        <!-- Off without a checkout, an upstream or a clean tree: the line under it says which, and the button points to it. -->
        <button class="primary sync-button" disabled={busy || !status.git?.upstream || status.git.dirty} aria-describedby={syncState} title={!busy && (!status.git?.upstream || status.git.dirty) ? (status.git?.dirty ? t.dirty : !status.git ? t.noGit : t.noUpstream) : undefined} onclick={() => void run('sync')} data-testid="brain-sync"><RefreshCw size={15} /><span class="ui-label">{busy ? t.working : t.sync}</span></button>
      </div>
      {#if editing}{@render folderForm(status)}{/if}
      <div class="sync-state" id={syncState} role="status" data-testid="brain-last-sync">
        {#if status.git?.dirty}<span class="warning ui-label">{t.dirty}</span>
        {:else if !status.git}<span class="ui-label">{t.noGit}</span>
        {:else if !status.git.upstream}<span class="ui-label">{t.noUpstream}</span>
        {:else if status.git.ahead || status.git.behind}<span class="ui-label">{t.counts.replace('{ahead}', String(status.git.ahead)).replace('{behind}', String(status.git.behind))}</span>
        {:else}<Check size={14} /><span class="ui-label">{status.lastSync ? `${t.lastSync} ${exactTime(status.lastSync)}` : t.never}</span>{/if}
      </div>
      <SettingField title={t.enabled} help={t.enabledHint} helpTestid="brain-enabled-help">
        {#snippet actions()}<SyncMark {store} key="brain:enabled" />{/snippet}
        {#snippet control(attributes)}
          <SettingSwitch {...attributes} checked={config.enabled} disabled={busy} data-testid="brain-enabled"
            onchange={event => { event.currentTarget.checked = status!.config.enabled; void run('toggle'); }} />
        {/snippet}
      </SettingField>
      <SettingField title={t.globalInstructions} help={t.globalHint} hint={config.enabled ? undefined : t.needsEnabled}>
        {#snippet actions()}<SyncMark {store} key="brain:globalInstructions" />{/snippet}
        {#snippet control(attributes)}
          <SettingSwitch {...attributes} checked={config.globalInstructions ?? false} disabled={busy || !config.enabled} data-testid="brain-global"
            onchange={event => { event.currentTarget.checked = status!.config.globalInstructions ?? false; void run('global'); }} />
        {/snippet}
      </SettingField>
      {@render linkHelp()}
      {#if noAgentsMd}<div class="link-help"><Notice icon={TriangleAlert} tone="caution" role="alert" testid="brain-no-agents" detail={t.noAgentsMd} /></div>{/if}
      {#if status.links?.length}
          <details class="global-links" data-testid="brain-links" open={blockedLinks}>
            <summary>{t.globalDetails}<span>{status.links.filter(link => link.state !== 'blocked').length}/{status.links.length}</span></summary>
            {#each status.links as link (link.path)}
              <div class="link-row"><span>{link.name}</span><span class:error={link.state === 'blocked'}>{t[link.state]}</span><code>{link.path}</code>
                {#if link.error && link.remedy !== 'brain-agents-md'}
                  {#if link.remedy === 'windows-developer-mode'}
                    <details class="link-error"><summary>{t.linkErrorDetails}</summary><p class="error">{link.error}</p></details>
                  {:else}<p class="error">{link.error}</p>{/if}
                {/if}
              </div>
            {/each}
          </details>
      {/if}
      <!-- An older core sends no skill rows: nothing shows. -->
      {#if status.skills?.length}
        {@const complete = status.skills.filter(row => !row.missing.length).length}
        <details class="global-links" data-testid="brain-skill-links" open={complete < status.skills.length}>
          <summary>{t.skillLinks}<span>{complete}/{status.skills.length}</span></summary>
          <p class="links-hint">{t.skillLinksHint}</p>
          {#each status.skills as row (row.harness)}
            <div class="link-row skill-row" data-testid="brain-skill-row">
              <span>{row.name}</span>
              <span class="skill-count" class:error={!!row.error} class:short={row.missing.length > 0}>{#if !row.missing.length}<Check size={14} />{/if}{row.present}/{row.total}</span>
              {#if row.missing.length}
                <button type="button" class="small" disabled={busy} aria-label={fill(t.linkSkillsLabel, { count: String(row.missing.length), agent: row.name })} onclick={() => void linkSkills(row.harness)} data-testid="brain-skill-link-{row.harness}"><Link2 /><span class="ui-label">{t.linkSkills}</span></button>
              {/if}
              <code>{row.path}</code>
              {#if row.missing.length}
                <details class="missing" data-testid="brain-skill-missing">
                  <summary><ChevronRight size={14} class="fold-caret" /><span class="ui-label">{fill(t.skillsMissing, { count: String(row.missing.length) })}</span></summary>
                  <ul>{#each row.missing as name (name)}<li>{name}</li>{/each}</ul>
                </details>
              {/if}
              {#if row.error}
                {#if row.remedy === 'windows-developer-mode'}<p class="error">{t.skillsWindows}</p>{/if}
                <details class="link-error"><summary>{t.linkErrorDetails}</summary><p class="error">{row.error}</p></details>
              {/if}
            </div>
          {/each}
        </details>
      {/if}
      <SettingField title={t.boiteGuide} help={t.boiteGuideHint} hint={config.enabled ? undefined : t.needsEnabled}>
        {#snippet actions()}<SyncMark {store} key="brain:boiteGuide" />{/snippet}
        {#snippet control(attributes)}
          <SettingSwitch {...attributes} checked={config.boiteGuide !== false} disabled={busy || !config.enabled} data-testid="brain-guide"
            onchange={event => { event.currentTarget.checked = status!.config.boiteGuide !== false; void run('guide'); }} />
        {/snippet}
      </SettingField>
    </SettingsSection>
    {#if status.git?.upstream || status.config.autoPull}
      <SettingsSection title={t.autoPull}>
        {#snippet actions()}<SyncMark {store} key="brain:autoPull" />{/snippet}
        <SettingField title={t.onStartup}>
          {#snippet control(attributes)}
            <SettingSwitch {...attributes} checked={autoPull.onStartup} disabled={busy} data-testid="brain-startup"
              onchange={event => { event.currentTarget.checked = autoPull.onStartup; void run('auto', { onStartup: !autoPull.onStartup }); }} />
          {/snippet}
        </SettingField>
        <SettingField title={t.periodic}>
          {#snippet control(attributes)}
            <SettingSwitch {...attributes} checked={autoPull.intervalMinutes > 0} disabled={busy} data-testid="brain-periodic"
              onchange={event => { event.currentTarget.checked = autoPull.intervalMinutes > 0; void run('auto', { intervalMinutes: autoPull.intervalMinutes ? 0 : 15 }); }} />
          {/snippet}
        </SettingField>
        {#if autoPull.intervalMinutes > 0}
          <SettingField title={t.interval}>
            {#snippet control(attributes)}
              <div class="interval-value">
                <input {...attributes} type="number" min="1" max="1440" step="1" value={autoPull.intervalMinutes} disabled={busy} data-testid="brain-interval" onchange={changeInterval} />
                <span class="ui-label">{t.minutes}</span>
              </div>
            {/snippet}
          </SettingField>
        {/if}
      </SettingsSection>
    {/if}
  {/if}
  {#if status && !status.config.path}{@render folderForm(status)}{/if}
  {#if status?.config.path}
    <SettingsSection title={t.detected} testid="brain-inventory">
      <div class="catalog-nav">
        <div class="categories" role="group" aria-label={t.detected}>
          {#each kinds as kind (kind)}
            <button class="ghost category" class:active={selected === kind} aria-pressed={selected === kind} onclick={() => selected = kind} data-testid="brain-category-{kind}"><span class="ui-label">{t[kind]}</span><span class="ui-label">{status.entries.filter(entry => entry.kind === kind).length}</span></button>
          {/each}
        </div>
        <button class="ghost icon" disabled={busy} onclick={() => void run('refresh')} aria-label={strings.common.refresh} title={strings.common.refresh} data-testid="brain-refresh"><RefreshCw size={15} /></button>
      </div>
      {#if status.entries.length}<div class="filter"><SearchField bind:value={filter} placeholder={t.filter} compact data-testid="brain-filter" /></div>{/if}
      {#each status.problems as problem, index (`${index}:${problem}`)}<p class="error">{problemText(problem)}</p>{/each}
      {#each entries as entry (entry.path)}
        {@const Icon = icons[entry.kind]}
        <details class="entry" data-testid="brain-entry">
          <summary><Icon size={17} strokeWidth={1.5} /><span class="ui-label" title={entry.name}>{entry.name}</span>{#if entry.error}<span class="error-indicator" role="img" aria-label={entryError(entry.error)} title={entryError(entry.error)}>!</span>{/if}<ChevronRight size={14} class="fold-caret" /></summary>
          <div class="entry-details">{#if entry.description}<p>{entry.description}</p>{/if}<code>{entry.path}</code>{#if entry.error}<p class="error" data-testid="brain-entry-error">{entryError(entry.error)}</p>{#if entryError(entry.error) === t.entryNoHeader}<pre class="example">{t.entryHeaderExample}</pre>{/if}{/if}</div>
        </details>
      {/each}
      {#if inKind.length && !entries.length}<p class="empty-category" data-testid="brain-empty-category">{t.noMatch}</p>
      {:else if !entries.length}<p class="empty-category" data-testid="brain-empty-category">{selected === 'instructions' ? t.noInstructions : selected === 'skill' ? t.noSkills : t.noEntries}</p>{/if}
      {#if selected === 'plugin'}<p class="catalog-hint">{t.pluginHint}</p>{/if}
    </SettingsSection>
    {#if status.git}<details class="git-details"><summary><GitBranch size={14} /><span class="ui-label">{t.details}</span></summary><div><code>{status.git.branch}{#if status.git.upstream} → {status.git.upstream}{/if}</code><p>{t.counts.replace('{ahead}', String(status.git.ahead)).replace('{behind}', String(status.git.behind))}</p></div></details>{/if}
  {/if}
  <!-- The agents' own hooks are theirs, not the brain folder's: the card shows with or without one. -->
  <HooksCard {store} />
  <!-- What Boite itself adds, edited block by block: with or without a brain folder. -->
  <!-- An older core has no settings.boiteInstruction: an editor there would fail every Save. -->
  {#if store.core?.features?.boiteInstructions === true}<BoiteInstructionsCard {store} />{/if}
</div>

<style>
  /* The padding is the settings page's own (app.css), so the title lines up with every other tab. */
  .page { width: 100%; }
  .page > :is(:global(section), form, details, .error) { max-width: var(--settings-width); }
  .page.coming > :global(section) { display: none; }
  h2 { margin: 0; font-size: var(--text-md); font-weight: 600; }
  p { color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.5; }
  .page :global(#settings-brain-folder) { scroll-margin-top: 24px; }
  .connection-top { display: flex; align-items: center; gap: 14px; padding-top: var(--space-4); }
  .folder-mark { width: 44px; height: 44px; display: grid; place-items: center; border-radius: var(--radius-md); background: var(--color-surface-2); flex: none; }
  .folder-info { flex: 1; min-width: 0; }
  .sync-button { flex: none; }
  code { display: block; font-size: var(--text-sm); color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  /* Breaks after a separator first; inside a name only when one name is wider than the card. */
  code.path { overflow-wrap: break-word; }
  .sync-state { display: flex; gap: 6px; align-items: center; padding: var(--space-3) 0; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .sync-state :global(svg) { flex: none; }
  .global-links { margin-top: 12px; font-size: var(--text-sm); }
  .link-help { margin-top: 12px; }
  .link-help ol { margin: 6px 0; padding-left: 20px; }
  .link-help li { margin: 4px 0; }
  .link-help code { display: inline; overflow-wrap: anywhere; }
  .global-links summary { display: flex; gap: 10px; align-items: center; cursor: pointer; color: var(--color-muted-foreground); }
  .global-links summary span { font-variant-numeric: tabular-nums; }
  .link-row { display: grid; grid-template-columns: 1fr auto; gap: 6px 12px; padding: 12px 0; border-top: 1px solid var(--color-border); }
  .link-row code, .link-row p, .link-row .link-error { grid-column: 1 / -1; margin: 0; }
  .link-row > span:nth-child(2):not(.error) { color: var(--color-muted-foreground); }
  .links-hint { margin: 8px 0 12px; }
  /* Name, count, then Link when skills are missing; the path and the missing names span the row. */
  .skill-row { grid-template-columns: 1fr auto auto; align-items: center; }
  .skill-row > span:first-child { font-weight: 500; }
  .skill-count { display: inline-flex; align-items: center; gap: 4px; font-variant-numeric: tabular-nums; }
  /* With no Link beside it, the count still ends at the row's edge. */
  .skill-count:not(.short) { grid-column: 2 / -1; justify-self: end; }
  .skill-row > span.skill-count.short:not(.error) { color: var(--color-foreground); font-weight: 600; }
  .skill-row .missing { grid-column: 1 / -1; }
  .skill-row .missing summary { display: flex; align-items: center; gap: 6px; width: fit-content; cursor: pointer; list-style: none; color: var(--color-muted-foreground); }
  .skill-row .missing ul { display: flex; flex-wrap: wrap; gap: 6px; margin: 8px 0 0; padding: 0; list-style: none; }
  .skill-row .missing li { padding: 2px 8px; font-size: var(--text-xs); background: var(--color-surface-2); border: 1px solid var(--color-border); border-radius: var(--radius-sm); overflow-wrap: anywhere; }
  .interval-value { display: flex; align-items: center; gap: 8px; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .interval-value input { width: 78px; }
  .folder-form { padding: 24px; margin-top: 16px; background: var(--color-surface); border-radius: var(--radius-lg); }
  .folder-form h2 { margin-top: 16px; }
  .folder-form p { margin: 6px 0 24px; }
  .folder-form.inline { padding: var(--space-4) 0 0; margin-top: 0; background: none; }
  .path-row { display: flex; gap: 8px; flex: 1; }
  .path-row input { flex: 1; min-width: 0; }
  .form-actions { display: flex; gap: 8px; }
  .catalog-nav { display: flex; align-items: center; justify-content: space-between; gap: 8px; border-bottom: 1px solid var(--color-border); padding-bottom: 10px; }
  .categories { display: flex; gap: 4px; min-width: 0; }
  .filter { padding-top: 10px; }
  .category { gap: 8px; font-size: var(--text-sm); }
  .category span { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .category.active { color: var(--color-foreground); background: var(--color-active); }
  .entry { border-bottom: 1px solid var(--color-border); }
  /* Rules separate entries; the card's own edge closes the list. */
  .entry:last-of-type { border-bottom: 0; }
  .entry summary { display: flex; gap: 12px; align-items: center; min-height: 52px; padding: 12px; cursor: pointer; list-style: none; font-size: var(--text-sm); border-radius: var(--radius-md); }
  summary::-webkit-details-marker { display: none; }
  .entry summary:hover { background: var(--color-hover); }
  /* One line, cut with an ellipsis; an opened entry shows its whole name. */
  .entry summary > span:first-of-type { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .entry[open] summary > span:first-of-type { white-space: normal; overflow-wrap: anywhere; }
  .example { margin: 0 0 8px; padding: var(--space-2); font-size: var(--text-xs); background: var(--color-surface-2); border-radius: var(--radius-sm); white-space: pre-wrap; }
  .entry summary :global(svg) { color: var(--color-muted-foreground); flex: none; }
  .entry-details { padding: 0 40px 16px; }
  .entry-details p { margin: 0 0 8px; }
  .empty-category { padding: 24px 12px; }
  .catalog-hint { margin: 12px 0; }
  .git-details { margin-top: 20px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .git-details summary { display: flex; align-items: center; gap: 8px; cursor: pointer; width: fit-content; list-style: none; }
  .git-details > div { padding: 12px 0; }
  .error-indicator { color: var(--color-danger); font-weight: 600; }
  .warning { color: var(--color-live-text); }
  .folders { display: flex; flex-direction: column; gap: 4px; max-height: 300px; overflow-x: hidden; overflow-y: auto; padding: 12px; margin-bottom: 16px; border: 1px solid var(--color-border); border-radius: var(--radius-md); }
  .folder { justify-content: flex-start; flex-shrink: 0; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .page { padding: 20px 16px; }
    .connection-top { flex-wrap: wrap; gap: 12px; }
    .sync-button { width: 100%; }
    .folder-form { padding: 20px 16px; }
    .path-row { flex-wrap: wrap; }
    .path-row input { flex-basis: 100%; }
    .category { padding-inline: 8px; gap: 5px; }
    .catalog-nav { gap: 4px; }
  }
</style>
