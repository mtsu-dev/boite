<script lang="ts">
  import { CircleAlert, Check, Copy, Files, FlaskConical, GitPullRequest, Mail, Pencil, PlugZap, RotateCw, Trash2, Webhook, X } from '@lucide/svelte';
  import type { AgentTrigger } from '@boite/contracts';
  import { mailboxLabel, triggerWebhookUrl } from '../../lib/agent-trigger';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { confirm } from '../../lib/confirm.svelte';
  import { copyText } from '../../lib/clipboard';
  import { errorText } from '../../lib/errors';
  import { openExternal } from '../../lib/links';
  import { lockedBy } from '../../lib/policy';
  import { RpcFailure } from '../../lib/rpc-error';
  import { dateTime } from '../../lib/schedule';
  import { secureId } from '../../lib/secure-id';
  import { fill, strings } from '../../lib/strings';
  import LinkNote from '../LinkNote.svelte';
  import PolicyLock from '../PolicyLock.svelte';
  import SettingSwitch from '../SettingSwitch.svelte';

  let { view, trigger, compact, canEdit, secret, onedit, onsecret, ondismiss }: {
    view: AgentsView;
    trigger: AgentTrigger;
    compact: boolean;
    canEdit: boolean;
    secret: string | null;
    onedit: () => void;
    onsecret: (secret: string) => void;
    ondismiss: () => void;
  } = $props();
  const t = $derived(strings.agents.triggers);
  const icons = { incidents: CircleAlert, webhook: Webhook, file: Files, pr: GitPullRequest, mail: Mail };
  const Icon = $derived(icons[trigger.source.kind]);
  const outcomeAt = $derived(trigger.lastOutcomeAt ?? trigger.lastFiredAt);
  const last = $derived(trigger.lastOutcome !== null
    ? outcomeAt !== null
      ? fill(t.last, { state: t.outcomes[trigger.lastOutcome], when: dateTime(outcomeAt) })
      : t.outcomes[trigger.lastOutcome]
    : null);
  const projectId = $derived(trigger.source.kind === 'file' || trigger.source.kind === 'pr' || trigger.source.kind === 'incidents' ? trigger.source.projectId : null);
  const project = $derived(view.store.projects.find(candidate => candidate.id === projectId));
  const agent = $derived(view.snapshot?.profiles.find(candidate => candidate.id === trigger.agentId));
  const projectUnavailable = $derived(projectId !== null && trigger.enabled && (!project || project.archived || project.kind === 'drafts' || agent?.builtin !== undefined));
  const endpoint = $derived(trigger.webhookPath
    ? triggerWebhookUrl(trigger.webhookPath, view.store.endpointUrl, view.store.settings?.publicUrl ?? null, view.store.group, location.origin)
    : null);
  const isLocalEndpoint = $derived(endpoint !== null && /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(?::|\/|$)/i.test(endpoint));
  const address = $derived(endpoint ?? trigger.webhookPath);
  const addressLabel = $derived(endpoint ? t.endpoint : t.endpointPath);
  let endpointField = $state<HTMLInputElement>();
  let secretField = $state<HTMLInputElement>();
  let copied = $state<'endpoint' | 'secret' | null>(null);

  async function copy(field: 'endpoint' | 'secret', value: string, input?: HTMLInputElement) {
    copied = await copyText(value, input) ? field : null;
  }

  const mailboxId = $derived(trigger.source.kind === 'mail' ? trigger.source.mailboxId : null);
  const mailbox = $derived(mailboxId === null ? undefined : view.snapshot?.mailboxes?.find(box => box.id === mailboxId));
  /** A Mail trigger whose mailbox Boite does not read: no mail wakes the mochi until it is connected. */
  const mailboxDown = $derived(mailboxId !== null && trigger.enabled && mailbox?.status !== 'connected');
  /** Its sort's model, and the mails the sort set aside, the newest first. */
  const sortedBy = $derived(trigger.source.kind === 'mail' ? trigger.source.triage?.model ?? null : null);
  const setAside = $derived((mailbox?.setAside ?? []).filter(entry => entry.triggerId === trigger.id).reverse());
  /** What Gmail kept out of its answers (spam aside): counted, never read. */
  const withheld = $derived(mailbox?.status === 'connected' ? mailbox.withheld : undefined);
  const withheldWhy = $derived(Object.entries(withheld?.reasons ?? {}).map(([reason, count]) => `${(t.withheldReasons as Record<string, string>)[reason] ?? reason} (${count})`).join(', '));
  let connecting = $state(false);

  async function connect() {
    const client = view.store.client;
    if (!client || !mailbox || connecting) return;
    connecting = true;
    view.error = '';
    try {
      // The Gmail connector signed in already: the mailbox is connected at once, no page opens.
      const { url } = await client.call('agents.mail.connect', { mailboxId: mailbox.id });
      if (url !== undefined) await openExternal(url);
    } catch (error) {
      // No client to sign in with: the form takes the one the owner pastes.
      if (error instanceof RpcFailure && (error.data as { field?: unknown } | undefined)?.field === 'client') onedit();
      else view.error = errorText(error);
    } finally {
      connecting = false;
    }
  }

  async function toggle() {
    await view.call('agents.trigger.save', { id: trigger.id, expectedRevision: trigger.revision, value: { ...trigger, enabled: !trigger.enabled } });
  }

  async function rotate() {
    const yes = await confirm.ask({ title: t.rotateTitle, body: t.rotateBody, confirmLabel: t.rotate, cancelLabel: strings.common.cancel, danger: true });
    if (!yes) return;
    const result = await view.call('agents.trigger.rotateSecret', { triggerId: trigger.id });
    if (result) { copied = null; onsecret(result.secret); }
  }

  async function remove() {
    const yes = await confirm.ask({ title: fill(t.deleteTitle, { name: trigger.name }), body: t.deleteBody, confirmLabel: strings.agents.remove, cancelLabel: strings.common.cancel, danger: true });
    if (!yes) return;
    if (await view.call('agents.trigger.remove', { triggerId: trigger.id }) && secret) ondismiss();
  }
</script>

<article class="trigger-card" class:compact class:card={!compact} class:routine-card={!compact} data-testid="trigger-{trigger.id}">
  <header>
    <span class="routine-icon" title={t.kinds[trigger.source.kind]}><Icon size={compact ? 14 : 16} strokeWidth={1.75} /></span>
    <div class="routine-text">
      <strong title={trigger.name}>{trigger.name}</strong>
      <span class="routine-when">{t.kinds[trigger.source.kind]}{#if project}{' · '}{project.name}{/if}{#if mailbox?.connector}{' · '}{mailboxLabel(mailbox)}{/if}{#if sortedBy}{' · '}{fill(t.sortedBy, { model: sortedBy })}{/if}</span>
      {#if trigger.watchUnavailable}<span class="trigger-last failed">{trigger.watchUnavailableReason === 'limit' ? t.watchLimit : t.watchUnavailable}</span>{/if}
      {#if projectUnavailable}<span class="trigger-last failed">{t.projectUnavailable}</span>{/if}
      {#if mailboxDown}<span class="trigger-last failed" data-testid="trigger-mailbox-state">{mailbox?.status === 'lost' ? t.mailboxLost : t.mailboxWaiting}</span>{/if}
      {#if last}<span class="trigger-last" class:failed={trigger.lastOutcome === 'error'}>{last}</span>{/if}
      {#if withheld}<span class="trigger-last" title={withheldWhy} data-testid="trigger-mail-withheld">{fill(t.withheld, { count: String(withheld.count) })}{#if !compact}{' · '}{withheldWhy}{/if}</span>{/if}
    </div>
    {#if canEdit}
      <SettingSwitch checked={trigger.enabled} aria-label={fill(t.toggleLabel, { name: trigger.name })} disabled={view.pending} onchange={() => void toggle()} />
    {:else}<span class="routine-state">{trigger.enabled ? t.active : t.inactive}</span>{/if}
  </header>
  {#if address}
    <div class="webhook-fields">
      {#if !endpoint}<p class="hint">{t.endpointPath}</p>{/if}
      <div class="copy-line">
        <input type="text" readonly value={address} bind:this={endpointField} aria-label={addressLabel} title={addressLabel} />
        <button type="button" class="small ghost icon" title={copied === 'endpoint' ? t.copied : fill(t.copyEndpoint, { name: trigger.name })} aria-label={copied === 'endpoint' ? t.copied : fill(t.copyEndpoint, { name: trigger.name })} onclick={() => void copy('endpoint', address, endpointField)}>
          {#if copied === 'endpoint'}<Check size={14} strokeWidth={1.75} />{:else}<Copy size={14} strokeWidth={1.75} />{/if}
        </button>
      </div>
      {#if isLocalEndpoint}<p class="hint">{t.localOnly}</p>{/if}
      {#if !compact}<p class="hint">{t.auth}</p>{/if}
      {#if secret && canEdit}
        <div class="secret-display" data-testid="trigger-secret">
          <div class="secret-head"><strong>{t.secret}</strong>
            <button type="button" class="small ghost icon" title={t.dismissSecret} aria-label={t.dismissSecret} onclick={ondismiss}><X size={14} strokeWidth={1.75} /></button>
          </div>
          <div class="copy-line">
            <input type="text" readonly value={secret} bind:this={secretField} aria-label={t.secret} autocomplete="off" spellcheck="false" />
            <button type="button" class="small ghost" aria-label={copied === 'secret' ? t.copied : t.copy} onclick={() => void copy('secret', secret, secretField)}>
              {#if copied === 'secret'}<Check size={14} strokeWidth={1.75} />{:else}<Copy size={14} strokeWidth={1.75} />{/if}{copied === 'secret' ? t.copied : t.copy}
            </button>
          </div>
          <LinkNote link={view.store.link} />
          <p class="hint">{t.secretHint}</p>
        </div>
      {/if}
    </div>
  {/if}
  {#if setAside.length}
    <details class="set-aside" data-testid="trigger-set-aside">
      <summary>{fill(t.setAside, { count: String(setAside.length) })}</summary>
      <ul>
        {#each setAside as mail (mail.id)}
          <li>
            <strong>{mail.subject || t.noSubject}</strong>
            <span class="trigger-last">{mail.from} · {dateTime(Date.parse(mail.date))}</span>
            <span class="trigger-last">{mail.reason}</span>
          </li>
        {/each}
      </ul>
    </details>
  {/if}
  {#if canEdit}
    <div class="agent-actions">
      {#if mailboxDown && mailbox}
        <button type="button" class="small primary" disabled={view.pending || connecting || lockedBy(view.store.policy, 'mailTriggers', 'mcp') !== null} title={mailbox.status === 'lost' ? t.reconnect : t.connect} aria-label={fill(t.connectLabel, { name: trigger.name })} onclick={() => void connect()} data-testid="trigger-mail-connect">
          <PlugZap size={13} strokeWidth={1.75} />{#if !compact}{mailbox.status === 'lost' ? t.reconnect : t.connect}{/if}
        </button>
        <PolicyLock store={view.store} keys={['mailTriggers', 'mcp']} />
      {/if}
      <button type="button" class="small" class:ghost={compact} disabled={view.pending || !trigger.enabled} title={t.test} aria-label={fill(t.testLabel, { name: trigger.name })}
        onclick={() => void view.call('agents.trigger.test', { triggerId: trigger.id, requestId: secureId() })} data-testid="trigger-test">
        <FlaskConical size={13} strokeWidth={1.75} />{#if !compact}{t.test}{/if}
      </button>
      <button type="button" class="small ghost" disabled={view.pending} title={strings.agents.edit} aria-label={fill(t.editLabel, { name: trigger.name })} onclick={onedit} data-testid="trigger-edit"><Pencil size={13} strokeWidth={1.75} />{#if !compact}{strings.agents.edit}{/if}</button>
      {#if trigger.hasSecret}
        <button type="button" class="small ghost" disabled={view.pending || view.store.link === 'plain'} title={view.store.link === 'plain' ? strings.mcp.plainLinkSecrets : t.rotate} aria-label={fill(t.rotateLabel, { name: trigger.name })} onclick={() => void rotate()}><RotateCw size={13} strokeWidth={1.75} />{#if !compact}{t.rotate}{/if}</button>
      {/if}
      <button type="button" class="small ghost" disabled={view.pending} title={strings.agents.remove} aria-label={fill(t.removeLabel, { name: trigger.name })} onclick={() => void remove()}><Trash2 size={13} strokeWidth={1.75} />{#if !compact}{strings.agents.remove}{/if}</button>
    </div>
  {/if}
</article>

<style>
  .trigger-card { min-width: 0; }
  .trigger-card.card { margin: 0; padding: 16px; }
  .trigger-card.routine-card .agent-actions { gap: 4px; padding-left: 44px; }
  .trigger-card.routine-card .agent-actions button { padding-inline: 6px; gap: 4px; font-size: var(--text-xs); }
  .trigger-card.compact { display: grid; gap: 5px; padding: 7px 0; border-bottom: 1px solid var(--color-border); }
  .compact > header { display: flex; align-items: center; gap: 7px; min-width: 0; }
  .compact .routine-icon { width: 24px; height: 24px; }
  .compact .agent-actions { gap: 3px; }
  .compact .agent-actions button { min-width: var(--control-sm); justify-content: center; }
  .trigger-last { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .trigger-last.failed { color: var(--color-danger); }
  .webhook-fields { display: grid; gap: 5px; margin-left: 44px; }
  .compact .webhook-fields { margin-left: 0; }
  .copy-line { display: flex; gap: 4px; align-items: center; }
  .copy-line input { flex: 1; min-width: 0; text-overflow: ellipsis; }
  .compact .copy-line input { height: var(--control-sm); }
  .hint { margin: 0; }
  .secret-display { display: grid; gap: 4px; padding: 8px; border: 1px solid var(--color-edge); border-radius: var(--radius-md); background: var(--color-surface-2); }
  .secret-head { display: flex; align-items: center; justify-content: space-between; }
  .set-aside { margin-left: 44px; font-size: var(--text-sm); }
  .compact .set-aside { margin-left: 0; }
  .set-aside summary { cursor: pointer; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .set-aside ul { display: grid; gap: 6px; margin: 6px 0 0; padding: 0; list-style: none; }
  .set-aside li { display: grid; gap: 1px; min-width: 0; overflow-wrap: anywhere; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .set-aside { margin-left: 0; }
    .set-aside summary { min-height: var(--control-touch); display: flex; align-items: center; }
    .webhook-fields { margin-left: 0; }
    .trigger-card.routine-card .agent-actions { padding-left: 0; }
    .compact .agent-actions button,
    .copy-line button { min-width: var(--control-touch); min-height: var(--control-touch); }
  }
</style>
