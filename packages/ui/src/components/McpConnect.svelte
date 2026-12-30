<script lang="ts">
  import { Check, ExternalLink, LoaderCircle, LogIn, LogOut, RotateCw } from '@lucide/svelte';
  import { GMAIL_MCP_URL, RpcErrorCode, type ClientLink, type McpAuthStatus, type McpServer } from '@boite/contracts';
  import { RpcFailure } from '../lib/client';
  import { errorText } from '../lib/errors';
  import { besideCore } from '../lib/gateway-dashboard';
  import { openExternal } from '../lib/links';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import LinkNote from './LinkNote.svelte';

  /**
   * The OAuth sign-in of one MCP server (`mcp.oauth.*`): Connect opens the
   * server's sign-in page, the core's loopback address takes the browser's
   * return, and a pasted address finishes a sign-in made on another device.
   * Tokens never reach this view. Nothing shows for a server that does not sign
   * in, or a core without these methods. The owner's alone, as the servers are.
   */
  let { store, server, compact = false, link: listed }: {
    store: Store; server: McpServer; compact?: boolean;
    /** Who can read this connection as the servers' list tells it, for an older core whose hello does not. */
    link?: ClientLink;
  } = $props();
  const link = $derived(store.link ?? listed ?? null);
  const t = $derived(strings.mcp.signIn);
  const id = $derived(server.id);
  const signsIn = $derived(server.transport === 'http' && server.oauth !== undefined);
  const url = $derived(server.url);
  let status = $state.raw<McpAuthStatus | null>(null);
  let missing = $state(false);
  let busy = $state<'' | 'start' | 'complete' | 'disconnect'>('');
  let error = $state<unknown>(null);
  let statusError = $state<unknown>(null);
  let pasted = $state('');
  let clientId = $state('');
  let clientSecret = $state('');
  const uid = $props.id();
  const GMAIL_CLIENT_GUIDE = 'https://github.com/mtsu-dev/boite/blob/main/docs/mail-trigger.md#create-your-own-google-client';
  const MCP_GUIDE = 'https://github.com/mtsu-dev/boite/blob/main/docs/mcp.md';
  /** Only a web page: the address comes from the server's metadata. */
  const page = $derived(status?.url !== undefined && /^https?:\/\//i.test(status.url) ? status.url : undefined);
  const failure = $derived(signInFailure(error ?? statusError ?? status?.error ?? ''));
  /** How to make the client the server asks for: Gmail's has its own walkthrough. */
  const clientGuide = $derived(server.url === GMAIL_MCP_URL ? GMAIL_CLIENT_GUIDE : MCP_GUIDE);

  /** The core words a sign-in failure in English for its logs; the two the owner can act on read in the app's language. */
  function signInFailure(cause: unknown): string {
    const text = cause instanceof Error ? cause.message : String(cause);
    const reason = /^Could not start the sign-in to .+?: (.+)$/s.exec(text)?.[1] ?? text;
    if (reason === 'The authorization server needs a client secret') return fill(t.needsSecret, { name: server.name });
    if (reason === 'The sign-in page was not completed within 10 minutes') return t.lapsed;
    return errorText(cause);
  }

  $effect(() => {
    const client = store.client;
    const server = id;
    void url;
    status = null;
    error = null;
    statusError = null;
    missing = false;
    if (!client || store.connection !== 'ready' || !store.owner || !signsIn) return;
    let live = true;
    let latest = 0;
    const refresh = () => {
      const request = ++latest;
      void client.call('mcp.oauth.status', { id: server }).then(next => {
        if (live && request === latest) {
          // A sign-in that moved on (started elsewhere, connected, cancelled) leaves the last failure behind.
          if (status !== null && next.state !== status.state) error = null;
          status = next;
          statusError = null;
        }
      }, cause => {
        if (!live || request !== latest) return;
        if (cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound) missing = true;
        else statusError = cause;
      });
    };
    const off = client.on('mcp.changed', refresh);
    refresh();
    return () => { live = false; off(); };
  });

  async function act(kind: NonNullable<typeof busy>, call: (client: NonNullable<Store['client']>) => Promise<McpAuthStatus>): Promise<McpAuthStatus | null> {
    const client = store.client;
    if (!client || busy) return null;
    error = null;
    busy = kind;
    try {
      const next = await call(client);
      if (store.client === client && next.id === id) status = next;
      return next;
    } catch (cause) {
      error = cause;
      return null;
    } finally { busy = ''; }
  }

  /** The client the owner registered, when the server lets nobody register: its secret is sent once and kept by the core. */
  async function connect(): Promise<void> {
    const given = status?.needsClient && clientId.trim() ? { id: clientId.trim(), ...(clientSecret ? { secret: clientSecret } : {}) } : undefined;
    const next = await act('start', client => client.call('mcp.oauth.start', { id, ...(given ? { client: given } : {}) }));
    if (next?.state !== 'pending' || next.url === undefined) return;
    clientSecret = '';
    pasted = '';
    if (/^https?:\/\//i.test(next.url)) void openExternal(next.url).catch(() => undefined);
  }

  async function finish(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const callback = pasted.trim();
    if (!callback) return;
    if (await act('complete', client => client.call('mcp.oauth.complete', { id, callback }))) pasted = '';
  }

  function disconnect(): void {
    void act('disconnect', client => client.call('mcp.oauth.disconnect', { id }));
  }
</script>

{#if signsIn && !missing && status}
  <div class="sign-in" class:compact data-testid="mcp-sign-in" data-state={status.state}>
    {#if status.state === 'connected'}
      <div class="row">
        <span class="connected"><Check size={14} />{t.connected}</span>
        <button type="button" class="ghost small" disabled={busy !== ''} aria-label={fill(t.disconnectServer, { name: server.name })} onclick={disconnect} data-testid="mcp-sign-in-disconnect">
          {#if busy === 'disconnect'}<LoaderCircle class="mcp-sign-in-spinner" size={14} />{:else}<LogOut size={14} />{/if}{t.disconnect}
        </button>
      </div>
      {#if status.insufficientScope}
        <div class="row">
          <p class="line">{t.scope}</p>
          <button type="button" class="small" disabled={busy !== ''} aria-label={fill(t.reconnectServer, { name: server.name })} onclick={() => void connect()} data-testid="mcp-sign-in-connect"><RotateCw size={14} />{t.reconnect}</button>
        </div>
      {/if}
    {:else if status.state === 'pending'}
      <p class="line" role="status">{page ? t.pending : t.starting}</p>
      {#if !besideCore(store)}<p class="line" data-testid="mcp-sign-in-elsewhere">{t.elsewhere}</p>{/if}
      <div class="row">
        {#if page}<a class="button" href={page} target="_blank" rel="noreferrer" data-testid="mcp-sign-in-open"><LogIn size={14} />{t.open}</a>{/if}
        <button type="button" class="ghost small" disabled={busy !== ''} onclick={disconnect} data-testid="mcp-sign-in-cancel">{strings.common.cancel}</button>
      </div>
      {#if status.redirectUri}
        <form class="paste" onsubmit={finish}>
          <label class="field" for="{uid}-paste">{t.paste}</label>
          <div class="row">
            <input id="{uid}-paste" bind:value={pasted} autocomplete="off" spellcheck="false" data-testid="mcp-sign-in-paste" />
            <button type="submit" class="small" disabled={busy !== '' || !pasted.trim()} data-testid="mcp-sign-in-finish">{t.finish}</button>
          </div>
        </form>
      {/if}
    {:else}
      {#if status.state === 'reconnect'}<p class="line caution">{t.expired}</p>
      {:else}<p class="line"><strong>{t.notConnected}</strong> · {t.hint}</p>{/if}
      {#if status.needsClient && status.redirectUri}
        <form class="client" onsubmit={event => { event.preventDefault(); void connect(); }}>
          <p class="line">{fill(t.needsClient, { name: server.name })}
            <a class="guide" href={clientGuide} target="_blank" rel="noreferrer" data-testid="mcp-sign-in-guide">{t.clientGuide}<ExternalLink size={12} /></a></p>
          <span class="field"><span class="label">{t.redirect}</span><code class="redirect" data-testid="mcp-sign-in-redirect">{status.redirectUri}</code></span>
          <label class="field" for="{uid}-client">{t.clientId}</label>
          <input id="{uid}-client" bind:value={clientId} autocomplete="off" spellcheck="false" data-testid="mcp-sign-in-client-id" />
          <label class="field" for="{uid}-secret">{t.clientSecret}{#if !status.needsSecret} <span class="optional">({strings.mcp.optional})</span>{/if}</label>
          <input id="{uid}-secret" type="password" bind:value={clientSecret} autocomplete="off" data-testid="mcp-sign-in-client-secret" />
          <LinkNote {link} />
          <div class="row">
            <button type="submit" class={compact ? 'primary small' : 'primary'} disabled={busy !== '' || !clientId.trim() || (link === 'plain' && !!clientSecret) || (status.needsSecret && !clientSecret)} aria-label={fill(t.connectServer, { name: server.name })} data-testid="mcp-sign-in-connect">
              {#if busy === 'start'}<LoaderCircle class="mcp-sign-in-spinner" size={14} />{t.starting}{:else}<LogIn size={14} />{t.connect}{/if}
            </button>
          </div>
        </form>
      {:else}
        <div class="row">
          <button type="button" class={compact ? 'primary small' : 'primary'} disabled={busy !== ''} aria-label={fill(status.state === 'reconnect' ? t.reconnectServer : t.connectServer, { name: server.name })} onclick={() => void connect()} data-testid="mcp-sign-in-connect">
            {#if busy === 'start'}<LoaderCircle class="mcp-sign-in-spinner" size={14} />{t.starting}
            {:else if status.state === 'reconnect'}<RotateCw size={14} />{t.reconnect}
            {:else}<LogIn size={14} />{t.connect}{/if}
          </button>
        </div>
      {/if}
    {/if}
    {#if failure}<p class="line failure" role="alert" data-testid="mcp-sign-in-error">{failure}</p>{/if}
  </div>
{/if}

<style>
  .sign-in { display: grid; gap: var(--space-2); min-width: 0; }
  .sign-in.compact { gap: var(--space-1); margin-top: var(--space-1); }
  .row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); min-width: 0; }
  .line { margin: 0; font-size: var(--text-sm); color: var(--color-subtle); overflow-wrap: anywhere; }
  .line strong { color: var(--color-foreground); font-weight: 500; }
  .row .line { flex: 1 1 12rem; }
  .caution { color: var(--color-caution); }
  .failure { color: var(--color-danger); }
  .connected { display: inline-flex; align-items: center; gap: var(--space-1); color: var(--color-success); font-size: var(--text-sm); }
  .paste { display: grid; gap: var(--space-1); min-width: 0; }
  .paste input { flex: 1 1 14rem; min-width: 0; }
  .guide { display: inline-flex; align-items: center; gap: 2px; white-space: nowrap; }
  .client { display: grid; gap: var(--space-1); min-width: 0; }
  .field { display: grid; gap: var(--space-1); font-size: var(--text-sm); color: var(--color-subtle); }
  .optional { color: var(--color-subtle); }
  .redirect { font-family: var(--font-mono); font-size: var(--text-sm); color: var(--color-foreground); user-select: all; overflow-wrap: anywhere; padding: var(--space-1) var(--space-2); border: 1px solid var(--color-border); border-radius: var(--radius-sm); background: var(--color-surface-2); }
  .row button, a.button { display: inline-flex; align-items: center; gap: var(--space-1); }
  .sign-in :global(.mcp-sign-in-spinner) { animation: mcp-sign-in-spin 800ms linear infinite var(--loops); }
  @keyframes mcp-sign-in-spin { to { transform: rotate(1turn); } }
  @media (prefers-reduced-motion: reduce) { .sign-in :global(.mcp-sign-in-spinner) { animation: none; } }
</style>
