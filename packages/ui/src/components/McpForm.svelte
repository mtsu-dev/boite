<script lang="ts">
  import { ExternalLink, Folder, Plus, TriangleAlert, X } from '@lucide/svelte';
  import { tick, untrack } from 'svelte';
  import { MCP_PRESETS, mcpEnvKey, mcpHttpOriginChanged, type ClientLink, type McpOAuthConfig, type McpPreset, type McpPresetField, type McpScope, type McpServer, type McpServerInput, type McpTransport, type Os, type Project } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { projectName } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import LinkNote from './LinkNote.svelte';
  import McpOAuthOption from './McpOAuthOption.svelte';
  import Notice from './Notice.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingSwitch from './SettingSwitch.svelte';

  let { server, preset, defaultName, projects, os, link = 'encrypted', needs = null, checkFolder, pickFolder, onsave, oncancel }: {
    server?: McpServer;
    preset?: McpPreset;
    defaultName?: string;
    projects: Project[];
    os: Os;
    /** Who can read this connection: over a `plain` one no credential is saved. */
    link?: ClientLink;
    /** What the preset needs installed on the machine, said above its fields. */
    needs?: string | null;
    /** Whether a folder is there on the machine: a root directory that is not is refused before saving. */
    checkFolder?: (path: string) => Promise<boolean>;
    /** The system's folder dialog, given only when this window sits on the machine the server runs on. */
    pickFolder?: (current: string) => Promise<string | null>;
    onsave: (input: McpServerInput) => Promise<void>;
    oncancel: () => void;
  } = $props();

  interface Entry { id: number; key: string; value: string; secret: boolean; savedKey?: string; prefix?: string }
  const t = strings.mcp;
  /** The guide's MCP page, for a server that is not from the catalog. */
  const GUIDE = 'https://github.com/mtsu-dev/boite/blob/main/docs/mcp.md';
  const start = untrack(() => ({ server, preset, defaultName }));
  const matchedPreset = start.preset ?? (start.server
    ? MCP_PRESETS.find(item => item.id === start.server!.id || item.id === start.server!.id.replace(/-\d+$/, ''))
    : undefined);
  let sequence = 0;
  const fields = start.preset?.fields ?? [];
  const argumentsOf = start.server?.args ?? start.preset?.args ?? [];
  let name = $state(start.server?.name ?? start.defaultName ?? start.preset?.name ?? '');
  let transport = $state<McpTransport>(start.server?.transport ?? start.preset?.transport ?? 'stdio');
  let command = $state(start.server?.command ?? start.preset?.command ?? '');
  let url = $state(start.server?.url ?? start.preset?.url ?? '');
  let args = $state(argumentsOf.join('\n'));
  let presetArgs = $state<Record<string, string>>({});
  let scope = $state<McpScope>(start.server?.scope ?? 'global');
  let selection = $state(start.server?.projectIds.slice() ?? []);
  let customized = $state(start.preset === undefined);
  let oauth = $state<McpOAuthConfig | undefined>(start.server ? start.server.oauth : start.preset?.oauth);
  let pending = $state(false);
  let error = $state('');
  let env = $state(entries('env'));
  let headers = $state(entries('header'));
  let originChanged = $derived(transport === 'http' && !!start.server?.secretHeaderKeys.length && mcpHttpOriginChanged(start.server.url, url));
  const uid = $props.id();

  function entries(target: 'env' | 'header'): Entry[] {
    const display = target === 'env' ? start.server?.env : start.server?.headers;
    const secret = target === 'env' ? start.server?.secretEnvKeys : start.server?.secretHeaderKeys;
    return [
      ...Object.entries(display ?? {}).map(([key, value]) => ({ id: ++sequence, key, value, secret: false })),
      ...(secret ?? []).map(key => ({ id: ++sequence, key, value: '', secret: true, savedKey: key })),
      ...fields.filter(field => field.target === target).map(field => ({ id: ++sequence, key: field.key, value: '', secret: true, prefix: field.prefix })),
    ];
  }

  /** What a root directory looks like on the machine the server runs on. */
  const folderExample = $derived(os === 'windows' ? 'C:\\Users\\you\\Projects' : os === 'macos' ? '/Users/you/Projects' : '/home/you/projects');

  async function browseRoot(key: string) {
    const picked = await pickFolder?.(presetArgs[key]?.trim() ?? '');
    if (picked) { presetArgs[key] = picked; error = ''; }
  }

  function fieldLabel(field: McpPresetField): string {
    if (field.target === 'arg' && field.key === 'root') return t.directory;
    if (field.key === 'DATABASE_URI') return t.databaseUrl;
    if (field.key === 'CONTEXT7_API_KEY') return t.apiKey;
    if (field.key.toLowerCase() === 'authorization') {
      if (preset?.id === 'github') return t.githubToken;
      if (preset?.id === 'notion') return t.notionToken;
      if (preset?.id === 'sentry') return t.sentryToken;
      return t.authorization;
    }
    return field.label;
  }

  function authPrefix(entry: Entry, key: string): string | undefined {
    if (transport !== 'http' || key.toLowerCase() !== 'authorization') return undefined;
    return entry.prefix
      ?? matchedPreset?.fields.find(field => field.target === 'header' && field.key.toLowerCase() === 'authorization')?.prefix
      ?? 'Bearer ';
  }

  function valuePlaceholder(entry: Entry): string {
    if (entry.savedKey && entry.secret && !originChanged) return t.savedValue;
    const prefix = authPrefix(entry, entry.key.trim());
    return prefix ? fill(t.authValuePlaceholder, { scheme: prefix.trim() }) : t.value;
  }

  function formatValue(entry: Entry, key: string): string {
    const prefix = authPrefix(entry, key);
    if (!prefix) return entry.value;
    const trimmed = entry.value.trim();
    if (!trimmed) return '';
    return /^[A-Za-z][A-Za-z0-9+.-]*\s+\S/.test(trimmed) ? trimmed : prefix + trimmed;
  }

  function setTransport(next: McpTransport): void {
    transport = next;
    customized = true;
    error = '';
  }

  /** Escape leaves the form as Cancel does; a list or field that handles Escape itself keeps it. */
  function keydown(event: KeyboardEvent): void {
    if (event.key !== 'Escape' || event.defaultPrevented || pending) return;
    event.preventDefault();
    event.stopPropagation();
    oncancel();
  }

  function customize(): void {
    args = [...argumentsOf, ...fields.filter(field => field.target === 'arg').map(field => presetArgs[field.key] ?? '')].join('\n');
    customized = true;
    void keepKeyboard('input:not([type=radio]), textarea');
  }

  let form = $state<HTMLFormElement>();
  /** The button pressed is gone: the keyboard goes on in the form, where Escape cancels it, not on the page, which it would leave. */
  async function keepKeyboard(next: string): Promise<void> {
    await tick();
    if (!form?.contains(document.activeElement)) form?.querySelector<HTMLElement>(next)?.focus({ preventScroll: true });
  }

  function addEntry(): void {
    const rows = transport === 'stdio' ? env : headers;
    rows.push({ id: ++sequence, key: '', value: '', secret: false });
  }

  function removeEntry(id: number): void {
    if (transport === 'stdio') env = env.filter(entry => entry.id !== id);
    else headers = headers.filter(entry => entry.id !== id);
    void keepKeyboard('[data-add-entry]');
  }

  function values(rows: Entry[], savedKeys: string[], normalize: (key: string) => string) {
    const shown: [string, string][] = [];
    const secret: [string, string | null][] = [];
    const kept = new Set<string>();
    const names = new Set<string>();
    for (const entry of rows) {
      const key = entry.key.trim();
      if (!key && !entry.value) continue;
      if (names.has(normalize(key))) throw new Error(t.distinctKeys);
      names.add(normalize(key));
      const value = formatValue(entry, key);
      if (!entry.secret) shown.push([key, value]);
      else if (value !== '') {
        secret.push([key, value]);
        kept.add(normalize(key));
      } else if (entry.savedKey && normalize(entry.savedKey) === normalize(key)) {
        kept.add(normalize(key));
      } else if (entry.savedKey) throw new Error(t.renamedSecret);
    }
    for (const key of savedKeys) if (!kept.has(normalize(key))) secret.push([key, null]);
    return { shown: Object.fromEntries(shown), secret: Object.fromEntries(secret) };
  }

  function pick(projectId: string, checked: boolean): void {
    selection = checked ? [...selection, projectId] : selection.filter(id => id !== projectId);
  }

  /**
   * The form checks its own fields: the Linux webview refuses a bad field
   * without drawing any message, so Save looked dead. The first refused field
   * takes the focus and the line under the form says what it needs.
   */
  function refusal(form: HTMLFormElement): string | null {
    const control = form.querySelector<HTMLInputElement | HTMLTextAreaElement>('input:invalid, textarea:invalid');
    if (!control) return null;
    const field = control.labels?.[0]?.querySelector('span')?.textContent?.trim() || control.getAttribute('aria-label') || control.placeholder || t.name;
    control.focus();
    return control.validity.typeMismatch && control.type === 'url' ? fill(t.urlInvalid, { field }) : fill(t.fieldMissing, { field });
  }

  async function save(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (pending) return;
    const refused = refusal(event.currentTarget as HTMLFormElement);
    if (refused !== null) { error = refused; return; }
    pending = true;
    error = '';
    try {
      const root = !customized ? presetArgs['root']?.trim() : undefined;
      if (root && fields.some(item => item.target === 'arg' && item.key === 'root') && checkFolder && !(await checkFolder(root))) {
        error = fill(t.folderMissing, { path: root });
        return;
      }
      const vars = values(transport === 'stdio' ? env : [], server?.secretEnvKeys ?? [], key => mcpEnvKey(key, os));
      // A server that signs in gets its token from Boite: a saved Authorization header is dropped.
      const signsIn = transport === 'http' && oauth !== undefined;
      const httpRows = transport === 'http' ? headers.filter(entry => !signsIn || entry.key.trim().toLowerCase() !== 'authorization') : [];
      const auth = values(originChanged ? httpRows.filter(entry => !entry.savedKey || entry.value !== '' || !entry.secret) : httpRows,
        originChanged ? [] : server?.secretHeaderKeys ?? [], key => key.toLowerCase());
      const nextArgs = customized
        ? args === '' ? [] : args.split(/\r?\n/)
        : [...argumentsOf, ...fields.filter(field => field.target === 'arg').map(field => presetArgs[field.key] ?? '').filter(Boolean)];
      await onsave({
        ...(server ? { id: server.id } : { enabled: true }), name, transport, scope,
        projectIds: scope === 'global' ? [] : [...selection],
        ...(transport === 'stdio' ? { command, args: nextArgs } : { url, ...(oauth ? { oauth } : {}) }),
        env: vars.shown, secretEnv: vars.secret, headers: auth.shown, secretHeaders: auth.secret,
      });
    } catch (cause) { error = errorText(cause); }
    finally { pending = false; }
  }

  let activeRows = $derived(transport === 'stdio' ? env : headers);
  let hasSecretRows = $derived(activeRows.some(row => row.secret));
</script>

<SettingsSection title={server ? fill(t.editServer, { name: server.name }) : preset ? fill(t.addPreset, { name: defaultName ?? preset.name }) : t.addCustom} testid="mcp-form">
  <!-- A field being fixed clears the line that asked for it. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions: Escape from any of its fields closes the form. -->
  <form bind:this={form} novalidate onsubmit={save} oninput={() => error = ''} onkeydown={keydown}>
    {#if needs}<p class="needs" data-testid="mcp-form-needs">{needs}</p>{/if}
    {#if preset && !customized}
      {#each fields as field (field.key)}
        <label class="input-field">
          <span>{fieldLabel(field)}{#if !field.required} <small>{t.optional}</small>{/if}</span>
          {#if field.target === 'arg' && field.key === 'root'}
            <div class="folder-field">
              <input required={field.required} placeholder={folderExample} spellcheck="false" bind:value={presetArgs[field.key]} />
              {#if pickFolder}<button type="button" data-testid="mcp-root-browse" disabled={pending} onclick={() => void browseRoot(field.key)}><Folder size={15} /><span class="ui-label">{strings.brain.browse}</span></button>{/if}
            </div>
          {:else if field.target === 'arg'}
            <input required={field.required} bind:value={presetArgs[field.key]} />
          {:else}
            {@const entry = (field.target === 'header' ? headers : env).find(item => item.key === field.key)}
            {#if entry}<input type="password" autocomplete="off" placeholder={field.prefix ? fill(t.prefixPlaceholder, { scheme: field.prefix.trim() }) : undefined} required={field.required} bind:value={entry.value} />{/if}
          {/if}
        </label>
      {/each}
      <div class="preset-options">
        <a href={preset.docsUrl} target="_blank" rel="noreferrer">{t.docs}<ExternalLink size={13} /></a>
        <button type="button" onclick={customize}>{t.customize}</button>
      </div>
    {:else}
      <a class="docs" href={matchedPreset?.docsUrl ?? GUIDE} target="_blank" rel="noreferrer" data-testid="mcp-form-docs">{t.docs}<ExternalLink size={13} /></a>
      <label class="input-field">
        <span>{t.name}</span>
        <input required maxlength={80} bind:value={name} />
      </label>
      <fieldset>
        <legend>{t.transport}</legend>
        <div class="choices">
          <label><input type="radio" name="{uid}-transport" checked={transport === 'stdio'} onchange={() => setTransport('stdio')} />{t.stdio}</label>
          <label><input type="radio" name="{uid}-transport" checked={transport === 'http'} onchange={() => setTransport('http')} />{t.http}</label>
        </div>
      </fieldset>
      {#if transport === 'stdio'}
        <div class="launch-fields">
          <label class="input-field"><span>{t.command}</span><input required bind:value={command} /></label>
          <label class="input-field"><span>{t.args}</span><textarea rows={Math.min(8, Math.max(2, args.split('\n').length))} placeholder={t.argsHint} bind:value={args}></textarea></label>
        </div>
      {:else}
        <label class="input-field"><span>{t.url}</span><input type="url" required bind:value={url} /></label>
        {#if originChanged}<Notice icon={TriangleAlert} tone="caution" detail={t.originChanged} />{/if}
      {/if}
      <fieldset>
        <legend>{transport === 'stdio' ? t.env : t.headers}</legend>
        {#each activeRows as entry (entry.id)}
          <div class="entry">
            <input aria-label={t.key} placeholder={t.key} required={entry.value !== ''} bind:value={entry.key} />
            <input aria-label={t.value} placeholder={valuePlaceholder(entry)}
              type={entry.secret ? 'password' : 'text'} autocomplete="off" bind:value={entry.value} />
            <label class="secret-toggle"><SettingSwitch checked={entry.secret} onchange={event => entry.secret = event.currentTarget.checked} />{t.secret}</label>
            {#if entry.savedKey && entry.secret && entry.value === '' && !originChanged}<span class="saved">{t.saved}</span>{/if}
            <button type="button" class="icon-button small" aria-label={fill(t.removeEntry, { key: entry.key || t.key })} title={fill(t.removeEntry, { key: entry.key || t.key })} onclick={() => removeEntry(entry.id)}><X size={15} /></button>
          </div>
        {/each}
        <button type="button" class="ghost" data-add-entry onclick={addEntry}><Plus size={15} />{transport === 'stdio' ? t.addVariable : t.addHeader}</button>
      </fieldset>
    {/if}
    {#if transport === 'http'}<McpOAuthOption bind:oauth locked={!!preset && !customized} />{/if}

    <fieldset>
      <legend>{t.scope}</legend>
      <div class="choices">
        <label><input type="radio" name="{uid}-scope" checked={scope === 'global'} onchange={() => scope = 'global'} />{t.global}</label>
        <label><input type="radio" name="{uid}-scope" checked={scope === 'projects'} onchange={() => scope = 'projects'} />{t.projects}</label>
      </div>
      {#if scope === 'projects'}
        <div class="project-picker">
          {#each projects as project (project.id)}
            <label><input type="checkbox" checked={selection.includes(project.id)} onchange={event => pick(project.id, event.currentTarget.checked)} />{projectName(project)}</label>
          {/each}
          {#each selection.filter(id => !projects.some(project => project.id === id)) as id (id)}
            <label><input type="checkbox" checked onchange={event => pick(id, event.currentTarget.checked)} />{t.unavailableProject}</label>
          {/each}
          {#if projects.length === 0}<small>{t.noProjects}</small>{/if}
        </div>
      {/if}
    </fieldset>

    {#if hasSecretRows}<LinkNote {link} />{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="actions">
      <button type="button" onclick={oncancel} disabled={pending}>{strings.common.cancel}</button>
      <button type="submit" class="primary" disabled={pending || (scope === 'projects' && !selection.some(id => projects.some(project => project.id === id)))}>{strings.common.save}</button>
    </div>
  </form>
</SettingsSection>

<style>
  form, fieldset, .input-field { display: grid; gap: var(--space-2); min-width: 0; }
  form { gap: var(--space-4); }
  .needs { margin: 0; color: var(--color-subtle); font-size: var(--text-sm); }
  fieldset { border: 0; margin: 0; padding: 0; }
  legend, .input-field span { color: var(--color-foreground); font-size: var(--text-sm); font-weight: 550; }
  legend { padding: 0; margin-bottom: var(--space-2); }
  .input-field input, textarea, .entry > input { width: 100%; min-width: 0; }
  .folder-field { display: flex; gap: var(--space-2); min-width: 0; }
  .folder-field button { flex: none; }
  textarea { resize: vertical; }
  small { color: var(--color-subtle); font-weight: normal; }
  .launch-fields { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 2fr); gap: var(--space-3); align-items: start; }
  .entry { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); }
  .entry > input { flex: 1 1 106px; }
  .entry > input:nth-child(2) { flex: 1.05 1 110px; }
  .secret-toggle, .choices label, .project-picker label { display: flex; align-items: center; gap: var(--space-2); font-size: var(--text-sm); }
  .saved { color: var(--color-subtle); font-size: var(--text-xs); }
  .choices, .preset-options, .actions { display: flex; gap: var(--space-3); align-items: center; flex-wrap: wrap; }
  .choices label { min-height: var(--control); }
  .choices input, .project-picker input { accent-color: var(--color-accent); }
  .project-picker { display: grid; gap: var(--space-1); max-height: 176px; overflow-x: hidden; overflow-y: auto; }
  .project-picker label { min-height: var(--control-sm); overflow-wrap: anywhere; }
  .preset-options a, .docs, button.ghost { display: inline-flex; gap: var(--space-1); align-items: center; justify-self: start; }
  .actions { justify-content: flex-end; }
  .error { margin: 0; color: var(--color-danger); overflow-wrap: anywhere; }
  @media (max-width: 560px) {
    .launch-fields { grid-template-columns: 1fr; }
    .entry > input { flex-basis: 40%; }
    .entry .icon-button { min-width: var(--touch-target); min-height: var(--touch-target); }
  }
</style>
