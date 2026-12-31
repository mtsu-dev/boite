<script lang="ts">
  import { Cable, Check, Copy, FlaskConical, RotateCw, Trash2, X } from '@lucide/svelte';
  import { untrack } from 'svelte';
  import { AGENT_REMOTE_NAME_MAX, type AgentRemoteAccess, type AgentRemoteOutcome } from '@boite/contracts';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { copyText } from '../../lib/clipboard';
  import { confirm } from '../../lib/confirm.svelte';
  import { errorText } from '../../lib/errors';
  import { parseUrl } from '../../lib/parse-url';
  import { RpcFailure } from '../../lib/rpc-error';
  import { dateTime } from '../../lib/schedule';
  import { fill, strings } from '../../lib/strings';
  import LinkNote from '../LinkNote.svelte';
  import SettingSwitch from '../SettingSwitch.svelte';

  /**
   * One remote access: its address and token for the outside agent's MCP
   * connector, then where and how Boite calls that agent back. A save sends
   * the revision the fields were read at, so an edit made elsewhere is never
   * overwritten; a call or notice stamped since still lets it through.
   */
  let { view, access, canEdit, token, ontoken, ondismiss }: {
    view: AgentsView;
    access: AgentRemoteAccess;
    canEdit: boolean;
    token: string | null;
    ontoken: (token: string) => void;
    ondismiss: () => void;
  } = $props();
  const t = $derived(strings.agentRemote);
  const uid = $props.id();
  const publicUrl = $derived(view.store.settings?.publicUrl ?? null);
  const address = $derived(publicUrl && parseUrl(publicUrl) ? new URL(access.endpointPath, publicUrl).href : null);
  const shown = $derived(address ?? access.endpointPath);
  const addressLabel = $derived(address ? t.address : t.addressPath);

  /** What the fields were read from: the stored values and the revision to send back. */
  let base = $state(untrack(() => read(access)));
  let name = $state(untrack(() => access.name));
  let url = $state(untrack(() => access.notify.url ?? ''));
  let onReply = $state(untrack(() => access.notify.onReply));
  let header = $state('');
  let clearHeader = $state(false);
  let error = $state('');
  let saving = $state(false);
  let copied = $state<'address' | 'token' | null>(null);
  let addressField = $state<HTMLInputElement>();
  let tokenField = $state<HTMLInputElement>();

  function read(from: AgentRemoteAccess) {
    return { name: from.name, url: from.notify.url ?? '', onReply: from.notify.onReply, revision: from.revision, config: from.configRevision ?? from.revision };
  }
  const dirty = $derived(name.trim() !== base.name || url.trim() !== base.url || onReply !== base.onReply || header.trim() !== '' || clearHeader);
  // A save elsewhere moves the fields along, unless the owner is typing in them.
  $effect(() => {
    const next = read(access);
    untrack(() => {
      if (dirty || next.config === base.config) return;
      base = next; name = next.name; url = next.url; onReply = next.onReply;
    });
  });

  function outcome(result: AgentRemoteOutcome | null, labels: Record<AgentRemoteOutcome['outcome'], string>, line: string): string | null {
    if (!result) return null;
    const state = result.status !== undefined && result.outcome !== 'ok' ? fill(t.withStatus, { state: labels[result.outcome], status: String(result.status) }) : labels[result.outcome];
    return fill(line, { state, when: dateTime(result.at) });
  }
  const lastCall = $derived(outcome(access.lastCall, t.callOutcomes, t.lastCall) ?? t.noCall);
  const lastNotice = $derived(outcome(access.lastNotice, t.noticeOutcomes, t.lastNotice));

  function failure(cause: unknown): string {
    const data = cause instanceof RpcFailure && cause.data && typeof cause.data === 'object' ? cause.data as Record<string, unknown> : null;
    return data?.kind === 'remote' && typeof data.expectedRevision === 'number' ? t.conflict : errorText(cause);
  }

  async function save() {
    if (!dirty || saving) return;
    saving = true;
    error = '';
    const typed = header.trim();
    const value = {
      agentId: access.agentId, name: name.trim(), enabled: access.enabled, notifyUrl: url.trim() || null, onReply,
      ...(typed ? { notifyHeader: typed } : clearHeader ? { notifyHeader: null } : {}),
    };
    try {
      const result = await view.save('agents.remote.save', () => ({ id: access.id, expectedRevision: base.revision, value }));
      base = read(result.access);
      name = base.name; url = base.url; onReply = base.onReply; header = ''; clearHeader = false;
    } catch (cause) { error = failure(cause); }
    finally { saving = false; }
  }

  function revert() {
    base = read(access);
    name = base.name; url = base.url; onReply = base.onReply; header = ''; clearHeader = false; error = '';
  }

  async function toggle() {
    error = '';
    const stored = access;
    try {
      // The stored values, not what is typed: the switch saves only itself.
      const result = await view.save('agents.remote.save', () => ({ id: access.id, expectedRevision: access.revision, value: {
        agentId: access.agentId, name: access.name, enabled: !access.enabled, notifyUrl: access.notify.url, onReply: access.notify.onReply,
      } }));
      // A save elsewhere since the form opened, the header included, keeps its conflict on the next Save.
      if ((stored.configRevision ?? stored.revision) === base.config) base = { ...base, revision: result.access.revision, config: result.access.configRevision ?? result.access.revision };
    } catch (cause) { error = failure(cause); }
  }

  async function copy(field: 'address' | 'token', value: string, input?: HTMLInputElement) {
    copied = await copyText(value, input) ? field : null;
  }

  async function rotate() {
    const yes = await confirm.ask({ title: fill(t.rotateTitle, { name: access.name }), body: t.rotateBody, confirmLabel: t.rotate, cancelLabel: strings.common.cancel, danger: true });
    if (!yes) return;
    const result = await view.call('agents.remote.rotateToken', { accessId: access.id });
    if (result) { copied = null; ontoken(result.token); }
  }

  async function remove() {
    const yes = await confirm.ask({ title: fill(t.removeTitle, { name: access.name }), body: t.removeBody, confirmLabel: strings.agents.remove, cancelLabel: strings.common.cancel, danger: true });
    if (!yes) return;
    if (await view.call('agents.remote.remove', { accessId: access.id }) && token) ondismiss();
  }
</script>

<article class="card routine-card remote-card" data-testid="remote-{access.id}">
  <header>
    <span class="routine-icon"><Cable size={16} strokeWidth={1.75} /></span>
    <div class="routine-text">
      <strong title={access.name}>{access.name}</strong>
      <span class="remote-last" class:failed={access.lastCall !== null && access.lastCall.outcome !== 'ok'} data-testid="remote-last-call">{lastCall}</span>
      {#if lastNotice}<span class="remote-last" class:failed={access.lastNotice?.outcome !== 'ok'} data-testid="remote-last-notice">{lastNotice}</span>{/if}
    </div>
    {#if canEdit}
      <SettingSwitch checked={access.enabled} aria-label={fill(t.toggleLabel, { name: access.name })} disabled={view.pending || saving} onchange={() => void toggle()} data-testid="remote-enabled" />
    {:else}<span class="routine-state">{access.enabled ? t.active : t.inactive}</span>{/if}
  </header>
  <div class="remote-body">
    <div class="remote-fields">
      <span class="remote-label">{addressLabel}</span>
      <div class="copy-line">
        <input type="text" readonly value={shown} bind:this={addressField} aria-label={addressLabel} title={shown} data-testid="remote-address" />
        <button type="button" class="small ghost icon" title={copied === 'address' ? t.copied : fill(t.copyAddress, { name: access.name })} aria-label={copied === 'address' ? t.copied : fill(t.copyAddress, { name: access.name })} onclick={() => void copy('address', shown, addressField)}>
          {#if copied === 'address'}<Check size={14} strokeWidth={1.75} />{:else}<Copy size={14} strokeWidth={1.75} />{/if}
        </button>
      </div>
      {#if !address}<p class="hint" data-testid="remote-path-hint">{t.pathHint}</p>{/if}
    </div>
    {#if token && canEdit}
      <div class="secret-display" data-testid="remote-token">
        <div class="secret-head"><strong>{t.token}</strong>
          <button type="button" class="small ghost icon" title={t.hideToken} aria-label={t.hideToken} onclick={ondismiss}><X size={14} strokeWidth={1.75} /></button>
        </div>
        <div class="copy-line">
          <input type="text" readonly value={token} bind:this={tokenField} aria-label={t.token} autocomplete="off" spellcheck="false" />
          <button type="button" class="small ghost" aria-label={copied === 'token' ? t.copied : t.copy} onclick={() => void copy('token', token, tokenField)} data-testid="remote-token-copy">
            {#if copied === 'token'}<Check size={14} strokeWidth={1.75} />{:else}<Copy size={14} strokeWidth={1.75} />{/if}{copied === 'token' ? t.copied : t.copy}
          </button>
        </div>
        <p class="hint">{t.tokenHint}</p>
        <LinkNote link={view.store.link} />
      </div>
    {/if}
    {#if canEdit}
      <form class="remote-form" onsubmit={event => { event.preventDefault(); void save(); }} data-testid="remote-settings">
        <label class="agent-field">{t.name}
          <input type="text" bind:value={name} required maxlength={AGENT_REMOTE_NAME_MAX} autocomplete="off" oninput={() => { error = ''; }} data-testid="remote-name-edit" />
        </label>
        <label class="agent-field">{t.notifyUrl}
          <input type="url" bind:value={url} placeholder="https://" autocomplete="off" spellcheck="false" aria-describedby="{uid}-url" oninput={() => { error = ''; }} data-testid="remote-notify-url" />
          <span class="hint" id="{uid}-url">{t.notifyUrlHint}</span>
        </label>
        <div class="agent-field">
          <label for="{uid}-header">{t.notifyHeader}</label>
          <div class="copy-line">
            <input id="{uid}-header" type="password" bind:value={header} placeholder={access.notify.hasHeader && !clearHeader ? t.headerSet : ''} autocomplete="off" spellcheck="false" aria-describedby="{uid}-header-hint" oninput={() => { error = ''; }} data-testid="remote-notify-header" />
            {#if access.notify.hasHeader && !clearHeader}
              <button type="button" class="small ghost" onclick={() => { clearHeader = true; header = ''; }} data-testid="remote-header-clear">{t.clearHeader}</button>
            {/if}
          </div>
          <span class="hint" id="{uid}-header-hint">{clearHeader ? t.headerCleared : t.notifyHeaderHint}</span>
          <LinkNote link={header ? view.store.link : null} />
        </div>
        <label class="remote-switch">
          <SettingSwitch checked={onReply} onchange={event => { onReply = event.currentTarget.checked; error = ''; }} data-testid="remote-on-reply" />
          <span>{t.onReply}</span>
        </label>
        {#if error}<p class="hint failed" role="alert" data-testid="remote-error">{error}</p>{/if}
        {#if dirty}
          <div class="agent-actions">
            <button type="submit" class="primary small" disabled={saving || !name.trim() || (view.store.link === 'plain' && !!header.trim())} data-testid="remote-save">{strings.common.save}</button>
            <button type="button" class="ghost small" disabled={saving} onclick={revert} data-testid="remote-cancel">{strings.common.cancel}</button>
          </div>
        {/if}
      </form>
    {/if}
  </div>
  {#if canEdit}
    <div class="agent-actions">
      <button type="button" class="small" disabled={view.pending || access.notify.url === null} title={access.notify.url === null ? t.testNeedsUrl : t.test} aria-label={fill(t.testLabel, { name: access.name })}
        onclick={() => void view.call('agents.remote.testNotice', { accessId: access.id })} data-testid="remote-test">
        <FlaskConical size={13} strokeWidth={1.75} />{t.test}
      </button>
      <button type="button" class="small ghost" disabled={view.pending || view.store.link === 'plain'} title={view.store.link === 'plain' ? strings.mcp.plainLinkSecrets : t.rotate} aria-label={fill(t.rotateLabel, { name: access.name })} onclick={() => void rotate()} data-testid="remote-rotate">
        <RotateCw size={13} strokeWidth={1.75} />{t.rotate}
      </button>
      <button type="button" class="small ghost" disabled={view.pending} title={strings.agents.remove} aria-label={fill(t.removeLabel, { name: access.name })} onclick={() => void remove()} data-testid="remote-remove">
        <Trash2 size={13} strokeWidth={1.75} />{strings.agents.remove}
      </button>
    </div>
  {/if}
</article>

<style>
  .remote-card.card { margin: 0; padding: 16px; min-width: 0; }
  .remote-card .agent-actions { gap: 4px; padding-left: 44px; }
  .remote-card .agent-actions button { padding-inline: 6px; gap: 4px; font-size: var(--text-xs); }
  .remote-form .agent-actions { padding-left: 0; }
  .remote-last { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .remote-last.failed { color: var(--color-danger); }
  .remote-body { display: grid; gap: 12px; margin-left: 44px; min-width: 0; }
  .remote-fields { display: grid; gap: 5px; min-width: 0; }
  .remote-label { font-size: var(--text-sm); font-weight: 500; }
  .remote-form { display: grid; gap: 12px; min-width: 0; }
  .remote-form .agent-field > label { font-weight: 500; }
  .remote-switch { display: flex; align-items: center; gap: 8px; font-size: var(--text-sm); }
  .copy-line { display: flex; gap: 4px; align-items: center; min-width: 0; }
  .copy-line input { flex: 1; min-width: 0; text-overflow: ellipsis; }
  .hint { margin: 0; }
  .hint.failed { color: var(--color-danger); }
  .secret-display { display: grid; gap: 4px; padding: 8px; border: 1px solid var(--color-edge); border-radius: var(--radius-md); background: var(--color-surface-2); }
  .secret-head { display: flex; align-items: center; justify-content: space-between; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .remote-body { margin-left: 0; }
    .remote-card .agent-actions { padding-left: 0; }
    .remote-card .agent-actions button,
    .copy-line button { min-width: var(--control-touch); min-height: var(--control-touch); }
  }
</style>
