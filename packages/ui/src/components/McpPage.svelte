<script lang="ts">
  import { BookOpen, Bug, Check, Cloud, CreditCard, Database, ExternalLink, FileText, Folder, GitBranch, Layers, ListChecks, LoaderCircle, Mail, Pencil, Play, Plug, Plus, Telescope, Trash2, TriangleAlert, X } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { SvelteMap, SvelteSet } from 'svelte/reactivity';
  import { MCP_PRESETS, mcpServerSlug, RpcErrorCode, type McpPreset, type ProjectBrowseRefusedData, type McpProbeResult, type McpServer, type McpServerInput, type RpcResult } from '@boite/contracts';
  import { RpcFailure } from '../lib/client';
  import { confirm } from '../lib/confirm.svelte';
  import { errorText } from '../lib/errors';
  import { projectName } from '../lib/format';
  import type { Store } from '../lib/store.svelte';
  import { recall } from '../lib/page-memory';
  import { fill, strings } from '../lib/strings';
  import McpConnect from './McpConnect.svelte';
  import McpForm from './McpForm.svelte';
  import Notice from './Notice.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingSwitch from './SettingSwitch.svelte';

  let { store, phone = false }: { store: Store; phone?: boolean } = $props();
  let catalog: RpcResult<'mcp.list'> | null = $state.raw(recall(() => store, 'mcp', () => catalog));
  const tests = new SvelteMap<string, McpProbeResult>();
  /** Servers an older core saved switched off because this machine cannot start them; a newer one lists them in `missing`. */
  const savedOff = new SvelteSet<string>();
  const busy = new SvelteMap<string, 'toggle' | 'test' | 'remove'>();
  let error = $state('');
  let edit = $state.raw<{ server?: McpServer; preset?: McpPreset } | null>(null);
  let revision = 0;
  let editor = $state<HTMLDivElement>();
  let page = $state<HTMLDivElement>();
  const t = strings.mcp;
  let blocked = $derived(store.policy?.values.mcp === false);
  /** Who can read this connection. An older core only says whether it is encrypted, and takes a credential only then. */
  let link = $derived(store.link ?? (catalog?.encrypted === true ? 'encrypted' : 'plain'));
  const icons = new Map<string, typeof Plug>([
    ['filesystem', Folder], ['github', GitBranch], ['context7', BookOpen], ['postgresql', Database],
    ['playwright', Telescope], ['fetch', Cloud], ['linear', ListChecks], ['notion', FileText], ['sentry', Bug], ['gmail', Mail],
    ['stripe', CreditCard], ['supabase', Layers],
  ]);
  let projects = $derived(store.projects.filter(project => project.kind !== 'drafts' && !project.archived));

  $effect(() => {
    const client = store.client;
    if (!client || store.connection !== 'ready' || !store.owner) return;
    const current = ++revision;
    let latest = 0;
    const refresh = () => {
      const request = ++latest;
      void client.call('mcp.list', {}).then(next => {
        if (current === revision && request === latest) {
          catalog = next;
          error = '';
        }
      }, cause => {
        if (current === revision && request === latest) {
          error = cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound ? t.missing : errorText(cause);
        }
      });
    };
    const off = client.on('mcp.changed', refresh);
    refresh();
    return () => { ++revision; off(); };
  });

  function open(form: NonNullable<typeof edit>): void {
    edit = form;
    requestAnimationFrame(() => {
      editor?.scrollIntoView({ block: 'nearest' });
      // Typing goes to the form at once, not to the covered button that opened it.
      (editor?.querySelector<HTMLElement>('input:not([type=radio]), textarea') ?? editor?.querySelector<HTMLElement>('button, a[href]'))?.focus({ preventScroll: true });
    });
  }

  /** Whether this machine cannot find the stdio server's command: from the machine's list, else what an older one said on save. */
  function commandMissing(server: McpServer): boolean {
    return server.transport === 'stdio' && (catalog?.missing?.includes(server.id) ?? savedOff.has(server.id));
  }

  /**
   * Why a server cannot start, in words that say what to do: an address typed
   * as the command needs HTTP; npx and uvx name what installs them.
   */
  function missingText(server: McpServer): string {
    const command = server.command ?? '';
    if (/^https?:\/\//i.test(command.trim())) return fill(t.commandIsAddress, { name: server.name, command });
    const line = fill(server.enabled ? t.testCommandMissing : t.savedOff, { command, name: server.name });
    const program = command === 'npx' ? 'Node.js' : command === 'uvx' ? 'uv' : null;
    return program ? `${line} ${fill(t.commandFrom, { command, program })}` : line;
  }

  /** The catalog entry a server was added from, for its documentation link. */
  function presetOf(server: McpServer): McpPreset | undefined {
    return MCP_PRESETS.find(item => item.id === server.id || item.id === server.id.replace(/-\d+$/, ''));
  }

  /** What the server runs or reaches, so two of the same kind can be told apart. */
  function targetOf(server: McpServer): string {
    return server.transport === 'http' ? server.url ?? '' : [server.command ?? '', ...(server.args ?? [])].join(' ');
  }

  function scopeOf(server: McpServer): string {
    if (server.scope === 'global') return t.global;
    const names = server.projectIds.map(id => {
      const project = projects.find(item => item.id === id);
      return project ? projectName(project) : t.unavailableProject;
    });
    return fill(t.scopeFor, { names: names.join(', ') });
  }

  async function toggle(server: McpServer): Promise<void> {
    const client = store.client;
    if (!client || busy.has(server.id)) return;
    error = '';
    busy.set(server.id, 'toggle');
    try { await client.call('mcp.toggle', { id: server.id, enabled: !server.enabled }); }
    catch (cause) { error = errorText(cause); }
    finally { busy.delete(server.id); }
  }

  /** The test each row waits for: Cancel drops the wait, and the machine ends the test at its own deadline. */
  const waits = new Map<string, symbol>();
  async function test(server: McpServer): Promise<void> {
    const client = store.client;
    if (!client || busy.has(server.id)) return;
    const wait = Symbol(server.id);
    waits.set(server.id, wait);
    busy.set(server.id, 'test');
    try {
      const result = await client.call('mcp.test', { id: server.id }).catch((cause: unknown): McpProbeResult => ({ ok: false, latencyMs: 0, error: errorText(cause), tools: [] }));
      if (waits.get(server.id) === wait) tests.set(server.id, result);
    } finally {
      if (waits.get(server.id) === wait) { waits.delete(server.id); busy.delete(server.id); }
    }
  }

  function cancelTest(server: McpServer): void {
    waits.delete(server.id);
    if (busy.get(server.id) === 'test') busy.delete(server.id);
  }

  /** A failed test in this app's words when the machine said why, else the machine's own sentence. */
  function failureText(server: McpServer, result: McpProbeResult): string {
    if (result.failure === 'commandMissing' && server.transport === 'stdio' && server.command) return missingText({ ...server, enabled: true });
    if (result.failure === 'timeout') return fill(t.testTimeout, { name: server.name });
    if (result.failure === 'unreachable') return fill(t.testUnreachable, { name: server.name });
    if (result.failure === 'httpStatus') return fill(t.testHttpStatus, { name: server.name, status: String(result.status ?? '') });
    if (result.failure === 'exited') return fill(t.testExited, { name: server.name });
    if (result.failure === 'signIn') return fill(t.testSignIn, { name: server.name });
    return result.error ?? t.testFailed;
  }

  async function remove(server: McpServer): Promise<void> {
    const client = store.client;
    if (!client || busy.has(server.id)) return;
    const accepted = await confirm.ask({
      title: fill(t.removalTitle, { name: server.name }), body: t.removalBody,
      confirmLabel: t.remove, cancelLabel: strings.common.cancel, danger: true,
    });
    if (!accepted || store.client !== client || busy.has(server.id)) return;
    error = '';
    busy.set(server.id, 'remove');
    try {
      await client.call('mcp.remove', { id: server.id });
      tests.delete(server.id);
      if (edit?.server?.id === server.id) edit = null;
    } catch (cause) { error = errorText(cause); }
    finally { busy.delete(server.id); }
  }

  function defaultPresetName(preset: McpPreset): string {
    const servers = catalog?.servers ?? [];
    const taken = (candidate: string): boolean => {
      const slug = mcpServerSlug(candidate);
      return servers.some(server => server.id === slug || server.name.toLowerCase() === candidate.toLowerCase());
    };
    if (!taken(preset.name)) return preset.name;
    let index = 2;
    while (taken(`${preset.name} ${index}`)) index += 1;
    return `${preset.name} ${index}`;
  }

  async function save(input: McpServerInput): Promise<void> {
    const client = store.client;
    if (!client) throw new Error(t.missing);
    error = '';
    const sendsSecret = (map?: Record<string, string | null>) => Object.values(map ?? {}).some(value => value !== null && value !== undefined);
    if (link === 'plain' && (sendsSecret(input.secretEnv) || sendsSecret(input.secretHeaders))) {
      throw new Error(t.plainLinkSecrets);
    }
    const saved = await client.call('mcp.save', input);
    tests.delete(saved.id);
    savedOff.delete(saved.id);
    edit = null;
    // The saved row comes into view, with the line its test or a missing command adds under it.
    void tick().then(() => requestAnimationFrame(() => page?.querySelector(`[data-server="${CSS.escape(saved.id)}"]`)?.scrollIntoView({ block: 'nearest' })));
    if (input.id !== undefined || !input.enabled) return;
    // A new server: the machine kept one it cannot start switched off, and says so; one it can start is tested at once, so a server that cannot work shows it without a press on Test.
    if (!saved.enabled && saved.transport === 'stdio') savedOff.add(saved.id);
    else if (saved.enabled && saved.oauth === undefined && !blocked) void test(saved);
  }

  /** What a preset needs installed on the machine to start. */
  function needs(preset: McpPreset): string | null {
    if (preset.transport !== 'stdio') return null;
    return preset.command === 'npx' ? t.needsNode : preset.command === 'uvx' ? t.needsUv : null;
  }

  /** The system's folder dialog, opened on the folder typed so far. */
  async function pickFolder(current: string): Promise<string | null> {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const picked = await open({ directory: true, multiple: false, defaultPath: current || undefined });
      return typeof picked === 'string' && picked.length > 0 ? picked : null;
    } catch (cause) { error = errorText(cause); return null; }
  }

  /** Whether a folder is there on the machine the server runs on: a refusal to list it as missing, or not a folder, says no. */
  async function folderThere(path: string): Promise<boolean> {
    const client = store.client;
    if (!client) return true;
    try {
      await client.call('projects.browse', { path });
      return true;
    } catch (cause) {
      const reason = cause instanceof RpcFailure && cause.code === RpcErrorCode.Refused ? (cause.data as Partial<ProjectBrowseRefusedData> | undefined)?.reason : undefined;
      return reason !== 'missing' && reason !== 'not-a-folder';
    }
  }
</script>

<!-- The documentation of a catalog server whose missing command comes with Node.js or uv: it says how to get them. -->
{#snippet install(server: McpServer, docs: string | undefined)}
  {#if docs && (server.command === 'npx' || server.command === 'uvx')}{' '}<a href={docs} target="_blank" rel="noreferrer">{t.docs}</a>{/if}
{/snippet}

<div class="mcp-page" class:phone data-testid="mcp-page" bind:this={page}>
  <p class="intro">{t.intro}</p>
  {#if error}<Notice icon={TriangleAlert} tone="danger" detail={error} role="alert" />{/if}
  {#if blocked}<Notice icon={TriangleAlert} tone="caution" detail={t.blocked} />{/if}
  {#if catalog}
    <div class="layout">
      <SettingsSection title={t.installed} testid="mcp-installed">
        {#snippet actions()}
          <button class="ghost add-custom" onclick={() => open({})}><Plus size={15} />{t.addCustom}</button>
        {/snippet}
        {#if catalog.servers.length === 0}
          <p class="empty">{t.empty}</p>
        {/if}
        {#each catalog.servers as server (server.id)}
          {@const result = tests.get(server.id)}
          {@const ServerIcon = icons.get(server.id) ?? icons.get(server.id.replace(/-\d+$/, '')) ?? Plug}
          {@const docs = presetOf(server)?.docsUrl}
          <div class="server" data-server={server.id}>
            <div class="server-head">
              <div class="server-icon"><ServerIcon size={17} strokeWidth={1.75} /></div>
              <div class="server-title">
                <strong title={server.name}>{server.name}</strong>
                <div class="metadata"><span class="transport">{t[server.transport]}</span><span title={scopeOf(server)}>{scopeOf(server)}</span></div>
                <code class="target" title={targetOf(server)} data-testid="mcp-target">{targetOf(server)}</code>
              </div>
              <!-- A test leaves the switch as it is: it only changes with its own click. -->
              <SettingSwitch aria-label={fill(t.toggle, { name: server.name })} checked={server.enabled} disabled={busy.has(server.id) && busy.get(server.id) !== 'test'} onclick={event => { event.preventDefault(); void toggle(server); }} />
            </div>
            <McpConnect {store} {server} {link} />
            <div class="server-actions">
              <button type="button" class="ghost" disabled={blocked || busy.has(server.id)} aria-label={fill(t.testServer, { name: server.name })} onclick={() => test(server)}>
                {#if busy.get(server.id) === 'test'}<LoaderCircle class="mcp-spinner" size={14} />{t.testing}
                {:else}<Play size={14} />{t.test}{/if}
              </button>
              {#if busy.get(server.id) === 'test'}<button type="button" class="ghost" data-testid="mcp-test-cancel" onclick={() => cancelTest(server)}><X size={14} />{strings.common.cancel}</button>{/if}
              <button type="button" class="ghost" disabled={busy.has(server.id) && busy.get(server.id) !== 'test'} onclick={() => open({ server })}><Pencil size={14} />{t.edit}</button>
              <button type="button" class="ghost remove" disabled={busy.has(server.id)} onclick={() => remove(server)}><Trash2 size={14} />{t.remove}</button>
            </div>
            {#if !result && busy.get(server.id) !== 'test' && commandMissing(server)}
              <p class="failure" role="alert" data-testid="mcp-saved-off">{missingText(server)}{@render install(server, docs)}</p>
            {/if}
            {#if result && busy.get(server.id) !== 'test'}
              {#if result.ok}
                <details class="probe" data-testid="mcp-probe">
                  <summary><span class="success"><Check size={15} />{result.tools.length === 1 ? t.oneTool : fill(t.toolCount, { count: String(result.tools.length) })}</span><span class="time">{result.latencyMs} ms</span></summary>
                  {#if result.tools.length > 0}
                    <ul>
                      {#each result.tools as tool}
                        <li><code>{tool.name}</code>{#if tool.description}<span>{tool.description}</span>{/if}</li>
                      {/each}
                    </ul>
                  {/if}
                </details>
              {:else}<p class="failure" role="alert" data-testid="mcp-probe-failure">{failureText(server, result)}{#if result.failure === 'commandMissing'}{@render install(server, docs)}{/if}</p>{/if}
            {/if}
          </div>
        {/each}
      </SettingsSection>

      {#if edit}
        <div class="editor" bind:this={editor}>
          {#key edit}
            <McpForm server={edit.server} preset={edit.preset} defaultName={edit.preset ? defaultPresetName(edit.preset) : undefined} {projects} os={store.core?.os ?? 'windows'} {link} needs={edit.preset ? needs(edit.preset) : null} checkFolder={folderThere} pickFolder={store.pickerAvailable ? pickFolder : undefined} onsave={save} oncancel={() => edit = null} />
          {/key}
        </div>
      {/if}
    </div>

    <SettingsSection title={t.catalog} testid="mcp-catalog">
      <div class="catalog">
        {#each catalog.presets as preset (preset.id)}
          {@const Icon = icons.get(preset.id) ?? Plug}
          {@const description = t.descriptions[preset.id as keyof typeof t.descriptions] ?? preset.description}
          {@const need = needs(preset)}
          <div class="preset">
            <Icon size={18} strokeWidth={1.75} />
            <div class="preset-copy"><strong>{preset.name}</strong><p>{description}</p>{#if need}<p class="needs" data-testid="mcp-preset-needs">{need}</p>{/if}</div>
            <div class="preset-actions">
              <a href={preset.docsUrl} title={t.docs} aria-label={t.docs + ' ' + preset.name} target="_blank" rel="noreferrer"><ExternalLink size={14} /></a>
              <button class="ghost" aria-label={fill(t.addPreset, { name: preset.name })} onclick={() => open({ preset })}><Plus size={14} />{t.add}</button>
            </div>
          </div>
        {/each}
      </div>
    </SettingsSection>
  {:else if !error}
    <p class="empty" role="status">{t.loading}</p>
  {/if}
</div>

<style>
  .mcp-page { flex: 1 1 auto; overflow-x: hidden; overflow-y: auto; align-content: start; padding: var(--space-4); }
  .mcp-page.phone { overflow: visible; padding-top: var(--space-2); }
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    .mcp-page:not(.phone) { padding: var(--space-5) max(var(--settings-gutter), calc((100% - var(--settings-width)) / 2)) var(--space-8); }
  }
  .mcp-page, .layout { display: grid; gap: var(--space-4); min-width: 0; }
  .mcp-page { container-type: inline-size; }
  .intro { margin: 0; color: var(--color-subtle); font-size: var(--text-sm); }
  .layout:has(.editor) { grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); align-items: start; }
  .editor { min-width: 0; }
  .mcp-page :global(.card) { display: grid; gap: var(--space-2); padding: var(--space-3); margin: 0; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--card-fill); }
  .mcp-page :global(.card > h2) { margin: 0 0 var(--space-1); display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-2); }
  .mcp-page :global(.mcp-spinner) { animation: mcp-spin 800ms linear infinite var(--loops); }
  @keyframes mcp-spin { to { transform: rotate(1turn); } }
  @media (prefers-reduced-motion: reduce) { .mcp-page :global(.mcp-spinner) { animation: none; } }
  .empty { margin: 0; color: var(--color-subtle); padding: var(--space-3) 0; }
  /* The phone's 44 px add button already pads the heading row; with the card padding the empty line needs no more, or a wrapped label leaves a tall empty card. */
  .mcp-page.phone .empty { padding-block: 0; }
  .add-custom, .server-actions button, .preset-actions button { display: inline-flex; align-items: center; gap: var(--space-1); }
  .add-custom { margin-inline-start: auto; }
  .server { display: grid; gap: var(--space-2); padding: var(--space-3) 0; }
  .server + .server { border-top: 1px solid var(--color-border); }
  .server-head { display: flex; align-items: center; gap: var(--space-2); min-width: 0; }
  .server-icon { display: grid; place-items: center; width: var(--control); height: var(--control); flex: none; background: var(--color-surface-2); border-radius: var(--radius-sm); color: var(--color-subtle); }
  .server-title { flex: 1; min-width: 0; }
  .server-title strong, .target { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .target { color: var(--color-subtle); font-size: var(--text-xs); }
  .metadata { display: flex; gap: var(--space-2); align-items: center; color: var(--color-subtle); font-size: var(--text-xs); }
  .metadata > span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .transport { padding: 0 var(--space-2); line-height: 1.5; border: 1px solid var(--color-border); border-radius: var(--radius-sm); background: var(--color-surface-2); }
  .server-actions { display: flex; gap: var(--space-1); flex-wrap: wrap; }
  .remove { color: var(--color-subtle); }
  .remove:hover, .failure { color: var(--color-danger); }
  .failure { margin: 0; overflow-wrap: anywhere; }
  .probe { padding: var(--space-2); border: 1px solid var(--color-border); border-radius: var(--radius-sm); font-size: var(--text-sm); }
  .probe summary { cursor: pointer; }
  .success { display: inline-flex; align-items: center; gap: var(--space-1); color: var(--color-success); vertical-align: middle; }
  .time { float: inline-end; color: var(--color-subtle); }
  .probe ul { list-style: none; padding: 0; margin: var(--space-2) 0 0; color: var(--color-subtle); }
  .probe li { display: grid; padding: var(--space-1); gap: var(--space-1); overflow-wrap: anywhere; }
  .probe li + li { border-top: 1px solid var(--color-border); }
  .probe code { color: var(--color-foreground); }
  .catalog { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(260px, 100%), 1fr)); gap: var(--space-2); }
  .preset { display: flex; gap: var(--space-2); align-items: flex-start; padding: var(--space-2); min-width: 0; border: 1px solid var(--color-border); border-radius: var(--radius-sm); }
  .preset > :global(svg) { color: var(--color-subtle); flex: none; margin-top: var(--space-1); }
  .preset-copy { flex: 1; min-width: 0; }
  .preset p { margin: 0; color: var(--color-subtle); font-size: var(--text-xs); line-height: 1.4; }
  .preset p.needs { margin-top: var(--space-1); }
  .preset-actions { display: flex; flex-direction: column-reverse; align-items: flex-end; gap: var(--space-1); }
  .preset-actions a { padding-inline: var(--space-2); color: var(--color-subtle); }
  /* Side by side only where the form keeps room for its fields; below, it stacks under the list with its buttons in reach. */
  @container (max-width: 760px) {
    .layout:has(.editor) { grid-template-columns: minmax(0, 1fr); }
  }
</style>
