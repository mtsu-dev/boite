<script lang="ts">
  import { LoaderCircle, Play, Plug, TriangleAlert } from '@lucide/svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { RpcErrorCode, type AgentProfile, type McpConnector, type McpServer } from '@boite/contracts';
  import { RpcFailure } from '../../lib/client';
  import { errorText } from '../../lib/errors';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { fill, strings } from '../../lib/strings';
  import { workspace } from '../../lib/workspace.svelte';
  import McpConnect from '../McpConnect.svelte';
  import Notice from '../Notice.svelte';
  import SettingSwitch from '../SettingSwitch.svelte';

  /**
   * A mochi's connectors: every MCP server installed on its machine, what each
   * one reads and writes by its tools' read-only hints, and the mochi's own
   * switch (`mcp.agent.*`). The server's switch in Settings > MCP Servers still
   * turns it off for everyone. The owner's alone, as the servers are.
   */
  let { view, agent }: { view: AgentsView; agent: AgentProfile } = $props();
  const t = $derived(strings.mcp);
  const labels = $derived(strings.mcp.connectors);
  const store = $derived(view.store);
  const blocked = $derived(store.policy?.values.mcp === false);
  let connectors = $state.raw<McpConnector[] | null>(null);
  let error = $state('');
  const busy = new SvelteMap<string, 'toggle' | 'test'>();
  const failures = new SvelteMap<string, string>();
  let revision = 0;

  $effect(() => {
    const client = store.client;
    const agentId = agent.id;
    if (!client || store.connection !== 'ready' || !store.owner) return;
    const current = ++revision;
    let latest = 0;
    const refresh = () => {
      const request = ++latest;
      void client.call('mcp.agent.list', { agentId }).then(next => {
        if (current !== revision || request !== latest) return;
        connectors = next.connectors;
        error = '';
      }, cause => {
        if (current !== revision || request !== latest) return;
        error = cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound ? labels.missing : errorText(cause);
      });
    };
    const off = client.on('mcp.changed', refresh);
    refresh();
    return () => { ++revision; off(); };
  });

  function replace(id: string, next: (entry: McpConnector) => McpConnector): void {
    connectors = connectors?.map(entry => entry.server.id === id ? next(entry) : entry) ?? null;
  }

  async function toggle(entry: McpConnector): Promise<void> {
    const client = store.client;
    const id = entry.server.id;
    if (!client || busy.has(id)) return;
    error = '';
    busy.set(id, 'toggle');
    try {
      const next = await client.call('mcp.agent.toggle', { id, agentId: agent.id, enabled: !entry.on });
      if (store.client === client) replace(id, () => next);
    } catch (cause) { error = errorText(cause); }
    finally { busy.delete(id); }
  }

  /** A server nobody has tested yet: its test keeps the tool list for every mochi. */
  async function test(server: McpServer): Promise<void> {
    const client = store.client;
    if (!client || busy.has(server.id)) return;
    failures.delete(server.id);
    busy.set(server.id, 'test');
    try {
      const result = await client.call('mcp.test', { id: server.id });
      if (!result.ok) failures.set(server.id, result.error ?? '');
      else if (store.client === client) replace(server.id, entry => ({ ...entry, tools: result.tools.map(({ name, readOnly }) => ({ name, readOnly })) }));
    } catch (cause) { failures.set(server.id, errorText(cause)); }
    finally { busy.delete(server.id); }
  }

  /** Settings > MCP Servers, on the mochi's machine. */
  async function openAll(): Promise<void> {
    if (workspace.active !== store) await workspace.select(store);
    store.showSettings('mcp', null, { here: true });
  }

  /** The catalog's line for a preset (`github`, `github-2`), else where it runs: never its arguments, which may carry a secret. */
  function describe(server: McpServer): string {
    const known: Readonly<Record<string, string>> = t.descriptions;
    const preset = known[server.id] ?? known[server.id.replace(/-\d+$/, '')];
    if (preset) return preset;
    if (server.transport === 'http') {
      try { return fill(labels.reaches, { host: new URL(server.url ?? '').host }); } catch { return t.http; }
    }
    const command = server.command?.split(/[\\/]/).pop();
    return command ? fill(labels.runs, { command }) : t.stdio;
  }

  /** A tool without the read-only hint may write: it counts as one that writes. */
  function abilities(tools: NonNullable<McpConnector['tools']>): { reads: string[]; writes: string[] } {
    return {
      reads: tools.filter(tool => tool.readOnly === true).map(tool => tool.name),
      writes: tools.filter(tool => tool.readOnly !== true).map(tool => tool.name),
    };
  }
</script>

{#if store.owner}
  <!-- Its switches save at once: the editor around it must not autosave them as the mochi's profile. -->
  <section class="card" data-testid="agent-connectors" oninput={event => event.stopPropagation()} onchange={event => event.stopPropagation()}>
    <h2>{labels.heading}</h2>
    <p class="hint">{fill(labels.hint, { name: agent.name })}</p>
    {#if error}<Notice icon={TriangleAlert} tone="danger" detail={error} role="alert" />{/if}
    {#if blocked}<Notice icon={TriangleAlert} tone="caution" detail={t.blocked} />{/if}
    {#if connectors}
      {#if connectors.length === 0}<p class="hint" data-testid="agent-connectors-empty">{labels.empty}</p>{/if}
      <div class="connectors">
        {#each connectors as entry (entry.server.id)}
          {@const server = entry.server}
          {@const can = entry.tools ? abilities(entry.tools) : null}
          {@const failure = failures.get(server.id)}
          <div class="connector" data-testid="agent-connector" data-server-id={server.id} data-on={entry.on}>
            <div class="text">
              <span class="name">{server.name}</span>
              <span class="line">{describe(server)}</span>
              <McpConnect {store} {server} compact />
              {#if can && can.reads.length + can.writes.length > 0}
                <dl class="abilities">
                  {#if can.reads.length}<div data-testid="agent-connector-reads"><dt>{labels.reads} <span class="count">{can.reads.length}</span></dt><dd title={can.reads.join(', ')}>{can.reads.join(', ')}</dd></div>{/if}
                  {#if can.writes.length}<div data-testid="agent-connector-writes"><dt>{labels.writes} <span class="count">{can.writes.length}</span></dt><dd title={can.writes.join(', ')}>{can.writes.join(', ')}</dd></div>{/if}
                </dl>
              {:else if can}<span class="line">{labels.noTools}</span>
              {:else}
                <span class="untested">
                  <span class="line">{labels.untested}</span>
                  <button type="button" class="ghost small" disabled={blocked || busy.has(server.id)} aria-label={fill(t.testServer, { name: server.name })} onclick={() => void test(server)} data-testid="agent-connector-test">
                    {#if busy.get(server.id) === 'test'}<LoaderCircle class="spinner" size={13} /><span class="ui-label">{t.testing}</span>
                    {:else}<Play size={13} /><span class="ui-label">{t.test}</span>{/if}
                  </button>
                </span>
              {/if}
              {#if failure}<span class="line failure" role="alert">{failure}</span>{/if}
              {#if !server.enabled}<span class="line">{labels.off}</span>{/if}
            </div>
            <SettingSwitch aria-label={fill(labels.toggle, { agent: agent.name, name: server.name })} checked={entry.on} disabled={blocked || !server.enabled || busy.has(server.id)} onclick={event => { event.preventDefault(); void toggle(entry); }} data-testid="agent-connector-switch" />
          </div>
        {/each}
      </div>
    {:else if !error}
      <p class="hint" role="status">{t.loading}</p>
    {/if}
    <div class="foot">
      <button type="button" class="ghost small" onclick={() => void openAll()} data-testid="agent-connectors-all"><Plug size={14} /><span class="ui-label">{labels.all}</span></button>
    </div>
  </section>
{/if}

<style>
  .connectors { display: flex; flex-direction: column; }
  .connector { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-3); padding: var(--space-3) 0; }
  .connector + .connector { border-top: 1px solid var(--color-border); }
  .connector:first-child { padding-top: 0; }
  .connector :global(input[role='switch']) { flex: none; margin-top: 2px; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .name { font-weight: 500; overflow-wrap: anywhere; }
  .line { font-size: var(--text-sm); color: var(--color-subtle); overflow-wrap: anywhere; }
  .failure { color: var(--color-danger); }
  .abilities { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 2px var(--space-2); margin: 3px 0 0; font-size: var(--text-sm); }
  .abilities div { display: contents; }
  .abilities dt { color: var(--color-subtle); white-space: nowrap; }
  .count { font-variant-numeric: tabular-nums; }
  /* Two lines of names at most: a server with fifty tools keeps its row short; the title lists them all. */
  .abilities dd { margin: 0; font-family: var(--font-mono); overflow-wrap: anywhere; overflow: hidden; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; }
  .untested { display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-2); }
  .foot { display: flex; justify-content: flex-start; }
  .untested button, .foot button { display: inline-flex; align-items: center; gap: var(--space-1); }
  .untested :global(.spinner) { animation: spin 800ms linear infinite var(--loops); }
  @media (prefers-reduced-motion: reduce) { .untested :global(.spinner) { animation: none; } }
</style>
