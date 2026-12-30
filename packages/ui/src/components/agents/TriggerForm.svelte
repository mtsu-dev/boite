<script lang="ts">
  import { AGENT_MAIL_FILTERS, AGENT_TRIGGER_PR_EVENTS, type AgentMailFilter, type AgentMailTriage, type AgentMailTriageModel, type AgentTrigger, type AgentTriggerPrEvent, type AgentTriggerSource, type McpAuthStatus } from '@boite/contracts';
  import { CircleAlert, Check, Copy, Files, GitPullRequest, LogIn, Mail, Webhook } from '@lucide/svelte';
  import { tick, untrack } from 'svelte';
  import { accountName } from '../../lib/account-name';
  import { mailboxLabel, triggerPatterns } from '../../lib/agent-trigger';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { copyText } from '../../lib/clipboard';
  import { confirm } from '../../lib/confirm.svelte';
  import { errorText } from '../../lib/errors';
  import { besideCore } from '../../lib/gateway-dashboard';
  import { openExternal } from '../../lib/links';
  import { lockedBy } from '../../lib/policy';
  import { RpcFailure } from '../../lib/rpc-error';
  import { experimentOn } from '../../lib/experiments.svelte';
  import { strings } from '../../lib/strings';
  import LinkNote from '../LinkNote.svelte';
  import Menu from '../Menu.svelte';
  import PolicyLock from '../PolicyLock.svelte';

  let { view, agentId, trigger, ondone, oncancel }: {
    view: AgentsView;
    agentId: string;
    trigger?: AgentTrigger;
    ondone: (trigger: AgentTrigger, secret?: string) => void;
    oncancel: () => void;
  } = $props();
  const kinds = [{ id: 'webhook', icon: Webhook }, { id: 'file', icon: Files }, { id: 'pr', icon: GitPullRequest }, { id: 'mail', icon: Mail }, { id: 'incidents', icon: CircleAlert }] as const;
  const initial = untrack(() => trigger);
  const openedRevision = initial?.revision;
  const source = initial?.source;
  const t = $derived(strings.agents.triggers);
  const uid = $props.id();
  /** A personal mochi watches any active project of its machine, drafts aside; a builtin one none. */
  const personal = $derived(view.snapshot?.profiles.find(agent => agent.id === agentId)?.builtin === undefined);
  const projects = $derived(personal ? view.store.projects.filter(project => project.kind !== 'drafts' && !project.archived) : []);
  const mailboxes = $derived((view.snapshot?.mailboxes ?? []).filter(box => box.agentId === agentId));
  /** The machine's policy (`mailTriggers: false`) refuses the sign-in: Connect stays off, the lock says why. */
  const mailLocked = $derived(lockedBy(view.store.policy, 'mailTriggers', 'mcp') !== null);

  let kind = $state<AgentTriggerSource['kind']>(source?.kind ?? 'webhook');
  let name = $state(initial?.name ?? '');
  let prompt = $state(initial?.prompt ?? '');
  let cooldownSeconds = $state<number | undefined>(initial?.cooldownSeconds ?? 60);
  let projectId = $state(source?.kind === 'file' || source?.kind === 'pr' || source?.kind === 'incidents' ? source.projectId : '');
  let patterns = $state(source?.kind === 'file' ? source.patterns.join(', ') : '');
  let debounceMs = $state<number | undefined>(source?.kind === 'file' ? source.debounceMs : 500);
  let criticalOnly = $state(source?.kind === 'incidents' ? source.criticalOnly : true);
  let events = $state<AgentTriggerPrEvent[]>(source?.kind === 'pr' ? [...source.events] : [...AGENT_TRIGGER_PR_EVENTS]);
  let mailboxId = $state(source?.kind === 'mail' ? source.mailboxId : '');
  let filter = $state<AgentMailFilter>(source?.kind === 'mail' ? source.filter : 'no-bulk');
  const project = $derived(projects.find(candidate => candidate.id === projectId) ?? (!projectId ? projects[0] : undefined));
  const keepsRevokedProject = $derived(
    initial !== undefined && !initial.enabled && initial.source.kind === kind && (initial.source.kind === 'file' || initial.source.kind === 'pr' || initial.source.kind === 'incidents')
      && projectId === initial.source.projectId && !project,
  );
  const selectedProjectId = $derived(project?.id ?? (keepsRevokedProject ? projectId : null));
  const mailbox = $derived(mailboxes.find(box => box.id === mailboxId) ?? (!mailboxId ? mailboxes.find(box => box.status === 'connected') ?? mailboxes[0] : undefined));
  const watchesProject = $derived(kind === 'file' || kind === 'pr' || kind === 'incidents');
  /** Boite holds no client for the mailbox: the owner pastes the one they made in Google's console. */
  let askClient = $state(false);
  /** The address Google's client must list among its redirect URIs, as the core answered it. */
  let redirectUri = $state('');
  let clientId = $state('');
  let clientSecret = $state('');
  let connecting = $state(false);
  /** A refusal of the pasted client, said under its fields and gone once they change. */
  let clientError = $state('');
  let copied = $state(false);
  let formEl = $state<HTMLFormElement>();
  /**
   * The mailbox's Gmail server sign-in, as Connectors shows it (`mcp.oauth.status`): one pending state for both,
   * with its page and its Cancel, so a second Connect never starts a second sign-in.
   */
  let signIn = $state.raw<McpAuthStatus | null>(null);
  const signInServer = $derived(kind === 'mail' && mailbox?.status !== 'connected' ? mailbox?.serverId ?? null : null);
  const signingIn = $derived(signIn?.state === 'pending' && signIn.id === signInServer);
  const signInPage = $derived(signingIn && signIn?.url !== undefined && /^https?:\/\//i.test(signIn.url) ? signIn.url : undefined);
  $effect(() => {
    const client = view.store.client;
    const id = signInServer;
    signIn = null;
    if (!client || !id || !view.store.owner) return;
    let live = true;
    const refresh = () => void client.call('mcp.oauth.status', { id }).then(next => { if (live) signIn = next; }, () => undefined);
    const off = client.on('mcp.changed', refresh);
    refresh();
    return () => { live = false; off(); };
  });
  /** What was typed: Escape asks before it drops the form. */
  const typed = $derived(name !== (initial?.name ?? '') || prompt !== (initial?.prompt ?? '') || !!clientId.trim() || !!clientSecret.trim());
  /** The sort: a model the mochi may run reads each mail first (`agents.mail.models`, small families first). */
  let sorting = $state(source?.kind === 'mail' && source.triage !== undefined);
  let triage = $state<AgentMailTriage | null>(source?.kind === 'mail' ? source.triage ?? null : null);
  let models = $state<AgentMailTriageModel[] | null>(null);
  /** The list is asked for once; a failure waits for Try again, so a core that keeps failing is not asked in a loop. */
  let loadingModels = $state(false);
  let modelsFailed = $state(false);
  /** The banner text the last failed list wrote, so Try again clears that one only. */
  let modelsError = '';
  const modelKey = (entry: AgentMailTriage) => `${entry.providerId}\n${entry.accountId}\n${entry.model}`;
  const sortModel = $derived(triage ? models?.find(entry => modelKey(entry) === modelKey(triage!)) : undefined);
  /** Several accounts in the list: each row names its account. */
  const manyAccounts = $derived(new Set((models ?? []).map(entry => entry.accountId)).size > 1);
  const accountOf = (accountId: string) => { const account = view.store.accounts.find(entry => entry.id === accountId); return account ? accountName(account) : undefined; };

  $effect(() => {
    if (kind === 'mail' && sorting && models === null && !loadingModels && !modelsFailed) untrack(() => void loadModels());
  });

  async function loadModels() {
    const client = view.store.client;
    if (!client || loadingModels) return;
    loadingModels = true;
    modelsFailed = false;
    // Asked again, its own failure leaves the banner; an error from anything else stays.
    if (modelsError && view.error === modelsError) view.error = '';
    modelsError = '';
    try {
      models = (await client.call('agents.mail.models', { agentId })).models;
      if (!triage && models[0]) triage = { providerId: models[0].providerId, accountId: models[0].accountId, model: models[0].model };
    } catch (error) {
      modelsFailed = true;
      view.error = modelsError = errorText(error);
    } finally {
      loadingModels = false;
    }
  }

  function toggle(event: AgentTriggerPrEvent) {
    events = events.includes(event) ? events.filter(value => value !== event) : [...events, event];
  }


  /**
   * Links the mailbox to the Gmail connector of MCP Servers. Signed in already, it is connected at once;
   * otherwise Google's page opens in the user's browser, and the mailbox shows connected once the sign-in
   * comes back to the core. With no client yet, the form asks for one, with the redirect address it needs.
   */
  async function connect() {
    const client = view.store.client;
    if (!client || connecting) return;
    connecting = true;
    view.error = '';
    clientError = '';
    const pasted = askClient ? { client: { clientId: clientId.trim(), clientSecret: clientSecret.trim() } } : {};
    try {
      const result = await client.call('agents.mail.connect', mailbox ? { mailboxId: mailbox.id, ...pasted } : { agentId, ...pasted });
      mailboxId = result.mailbox.id;
      askClient = false;
      clientId = '';
      clientSecret = '';
      if (result.url !== undefined) await openExternal(result.url);
      await view.refresh();
      return true;
    } catch (error) {
      const data = error instanceof RpcFailure ? error.data as { field?: unknown; redirectUri?: unknown } | undefined : undefined;
      if (typeof data?.redirectUri === 'string') redirectUri = data.redirectUri;
      if (data?.field === 'client' && !askClient) askClient = true;
      else if (data?.field === 'client') clientError = clientRefusal(errorText(error));
      else view.error = errorText(error);
      return false;
    } finally {
      connecting = false;
      // The Gmail server it installs grows Connectors above: the form stays in view.
      await tick();
      formEl?.scrollIntoView?.({ block: 'nearest' });
    }
  }

  /** The core names the field for its logs (`client.clientId: ...`); the form says what to enter. */
  function clientRefusal(message: string): string {
    if (message.startsWith('client.clientId:')) return t.clientIdInvalid;
    if (message.startsWith('client.clientSecret:')) return t.clientSecretInvalid;
    return message.replace(/^client(\.\w+)?: /, '');
  }

  async function copyRedirect() {
    copied = await copyText(redirectUri);
  }

  /** Cancels the sign-in in progress, here as in Connectors; an earlier connection of the server stays. */
  async function cancelSignIn() {
    const client = view.store.client;
    if (!client || !signInServer) return;
    try { await client.call('mcp.oauth.disconnect', { id: signInServer }); }
    catch (error) { view.error = errorText(error); }
  }

  async function cancel() {
    if (typed && !await confirm.ask({ title: t.discardTitle, body: t.discardBody, confirmLabel: t.discard, cancelLabel: strings.common.cancel, danger: true })) return;
    oncancel();
  }

  function keydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
    // The form, not the sheet or the panel around it.
    event.preventDefault();
    event.stopPropagation();
    void cancel();
  }

  async function disconnect() {
    if (!mailbox) return;
    const yes = await confirm.ask({ title: t.disconnectTitle, body: t.disconnectBody, confirmLabel: t.disconnect, cancelLabel: strings.common.cancel, danger: true });
    if (!yes) return;
    await view.call('agents.mail.disconnect', { mailboxId: mailbox.id });
  }

  /** A whole number in the core's range (trigger-validation.ts): a field holding "60e" reads as empty, never as 60. */
  const whole = (value: number | null | undefined, min: number, max: number) => typeof value === 'number' && Number.isInteger(value) && value >= min && value <= max;
  /** Save waits, as Plan it does, until the fields the core requires hold what it accepts. */
  const filled = $derived(!!name.trim() && !!prompt.trim() && whole(cooldownSeconds, 1, 86_400) && (kind !== 'file' || whole(debounceMs, 50, 60_000)));

  /** Its save answers a secret, which a plain link does not carry. */
  const makesSecret = $derived(kind === 'webhook' && !initial?.hasSecret);
  /** A client pasted but not sent yet goes first: Save never drops it. */
  const sendsClient = $derived(kind === 'mail' && askClient && mailbox !== undefined && mailbox.status !== 'connected' && !!clientId.trim() && !!clientSecret.trim());

  async function save() {
    if (!filled || cooldownSeconds === undefined) return;
    let source: AgentTriggerSource = { kind: 'webhook' };
    if (kind === 'file' && selectedProjectId && debounceMs !== undefined) {
      source = { kind, projectId: selectedProjectId, patterns: triggerPatterns(patterns), debounceMs };
    } else if (kind === 'incidents' && selectedProjectId && experimentOn('incidents')) {
      source = { kind, projectId: selectedProjectId, criticalOnly };
    } else if (kind === 'pr' && selectedProjectId && events.length) {
      source = { kind, projectId: selectedProjectId, events };
    } else if (kind === 'mail' && mailbox) {
      if (sorting && !triage) return;
      if (sendsClient && !await connect()) return;
      source = { kind, mailboxId: mailbox.id, filter, ...(sorting && triage ? { triage } : {}) };
    } else if (kind !== 'webhook') return;
    if (initial?.hasSecret && kind !== 'webhook') {
      const yes = await confirm.ask({ title: t.dropSecretTitle, body: t.dropSecretBody, confirmLabel: strings.common.save, cancelLabel: strings.common.cancel, danger: true });
      if (!yes) return;
    }
    const value = { agentId, name, prompt, enabled: initial?.enabled ?? true, cooldownSeconds, source };
    const saved = await view.call('agents.trigger.save', initial ? { id: initial.id, expectedRevision: openedRevision, value } : { value });
    if (saved) ondone(saved.trigger, saved.secret);
  }
</script>

<!-- Escape cancels the form as Cancel does; an open menu inside keeps its own Escape. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form bind:this={formEl} class="card agents-form agent-schedule" onsubmit={event => { event.preventDefault(); void save(); }} onkeydown={keydown} data-testid="trigger-form">
  <fieldset class="agent-field">
    <legend>{t.source}</legend>
    <div class="segmented" role="group" aria-label={t.source}>
      {#each kinds.filter(option => option.id !== 'incidents' || experimentOn('incidents')) as { id, icon: Icon } (id)}
        <button type="button" class:on={kind === id} aria-pressed={kind === id} title={t.kinds[id]} onclick={() => { kind = id; }} data-testid="trigger-kind-{id}">
          <Icon size={14} strokeWidth={1.75} /><span class="seg-label">{t.kinds[id]}</span>
        </button>
      {/each}
    </div>
    <p class="hint" data-testid="trigger-kind-hint">{t.kindHints[kind]}</p>
  </fieldset>
  <label class="agent-field">{t.name}
    <input type="text" bind:value={name} required maxlength={80} data-testid="trigger-name" />
  </label>
  {#if watchesProject}
    <div class="agent-field"><span>{t.project}</span>
      {#if projects.length}
        <Menu placement="bottom" label={t.project} testid="trigger-project"
          items={projects.map(item => ({ id: item.id, label: item.name, checked: project?.id === item.id, radio: true }))}
          onpick={id => { projectId = id; }}>
          {project?.name ?? t.project}
        </Menu>
      {:else}<p class="hint">{t.noProjects}</p>{/if}
    </div>
  {/if}
  {#if kind === 'file'}
    <label class="agent-field">{t.patterns}
      <input type="text" bind:value={patterns} placeholder={t.patternsHint} data-testid="trigger-patterns" />
    </label>
    <label class="agent-field">{t.debounce}
      <input type="number" bind:value={debounceMs} min={50} max={60000} required />
    </label>
  {:else if kind === 'incidents'}
    <label class="agent-field"><input type="checkbox" bind:checked={criticalOnly} data-testid="trigger-critical-only" />{t.criticalOnly}</label>
  {:else if kind === 'pr'}
    <div class="event-filters">
      {#each AGENT_TRIGGER_PR_EVENTS as event (event)}
        <label><input type="checkbox" checked={events.includes(event)} onchange={() => toggle(event)} />{t.events[event]}</label>
      {/each}
    </div>
  {:else if kind === 'mail'}
    <div class="agent-field mailbox-field"><span>{t.mailbox}</span>
      <div class="mailbox-line">
        {#if mailboxes.length > 1}
          <Menu placement="bottom" label={t.pickMailbox} testid="trigger-mailbox"
            items={mailboxes.map(box => ({ id: box.id, label: mailboxLabel(box), checked: mailbox?.id === box.id, radio: true }))}
            onpick={id => { mailboxId = id; }}>
            {mailbox ? mailboxLabel(mailbox) : t.pickMailbox}
          </Menu>
        {:else}
          <span class="mailbox-name" data-testid="trigger-mailbox" data-status={mailbox?.status ?? 'none'}>{mailbox ? mailboxLabel(mailbox) : t.mailboxNone}</span>
        {/if}
        {#if mailbox?.status === 'connected'}
          <button type="button" class="small ghost" disabled={view.pending} onclick={() => void disconnect()} data-testid="trigger-mail-disconnect">{t.disconnect}</button>
        {:else if signingIn}
          {#if signInPage}<a class="button small" href={signInPage} target="_blank" rel="noreferrer" data-testid="trigger-mail-open"><LogIn size={14} />{strings.mcp.signIn.open}</a>{/if}
          <button type="button" class="small ghost" onclick={() => void cancelSignIn()} data-testid="trigger-mail-cancel">{strings.common.cancel}</button>
        {:else}
          <button type="button" class="small" disabled={connecting || mailLocked || (askClient && (!clientId.trim() || !clientSecret.trim() || view.store.link === 'plain'))}
            onclick={() => void connect()} data-testid="trigger-mail-connect">{mailbox?.status === 'lost' ? t.reconnect : t.connect}</button>
          <PolicyLock store={view.store} keys={['mailTriggers', 'mcp']} />
        {/if}
      </div>
      {#if mailbox?.status === 'lost'}<p class="hint failed">{t.mailboxLost}</p>{/if}
      {#if askClient && mailbox?.status !== 'connected' && !signingIn}
        <p class="hint" data-testid="trigger-mail-client-hint">{t.clientHint}</p>
        {#if redirectUri}
          <div class="agent-field"><span>{t.clientRedirect}</span>
            <div class="redirect-line">
              <code class="redirect-uri" data-testid="trigger-mail-redirect">{redirectUri}</code>
              <button type="button" class="small ghost icon" title={copied ? t.copied : t.copyRedirect} aria-label={copied ? t.copied : t.copyRedirect} onclick={() => void copyRedirect()} data-testid="trigger-mail-redirect-copy">
                {#if copied}<Check size={14} strokeWidth={1.75} />{:else}<Copy size={14} strokeWidth={1.75} />{/if}
              </button>
            </div>
          </div>
        {/if}
        <label class="agent-field">{t.clientId}
          <input type="text" bind:value={clientId} oninput={() => { clientError = ''; }} autocomplete="off" spellcheck="false" data-testid="trigger-mail-client-id" />
        </label>
        <label class="agent-field">{t.clientSecret}
          <input type="password" bind:value={clientSecret} oninput={() => { clientError = ''; }} autocomplete="off" data-testid="trigger-mail-client-secret" />
        </label>
        <LinkNote link={view.store.link} />
        {#if clientError}<p class="hint failed" role="alert" data-testid="trigger-mail-client-error">{clientError}</p>{/if}
      {/if}
      <p class="hint" data-testid="trigger-mail-sign-in-hint">{signingIn ? (besideCore(view.store) ? t.signInOpened : strings.mailAccess.elsewhere) : t.signInHint}</p>
    </div>
    <div class="agent-field"><span>{t.filter}</span>
      <Menu placement="bottom" label={t.filter} testid="trigger-mail-filter"
        items={AGENT_MAIL_FILTERS.map(id => ({ id, label: t.filters[id], checked: filter === id, radio: true }))}
        onpick={id => { filter = id as AgentMailFilter; }}>
        {t.filters[filter]}
      </Menu>
      {#if filter === 'no-bulk'}<p class="hint">{t.filterHint}</p>{/if}
    </div>
    <div class="agent-field"><span>{t.sort}</span>
      <Menu placement="bottom" label={t.sort} testid="trigger-mail-sort"
        items={(['wake', 'sort'] as const).map(id => ({ id, label: t.sorts[id], checked: (id === 'sort') === sorting, radio: true }))}
        onpick={id => { sorting = id === 'sort'; }}>
        {t.sorts[sorting ? 'sort' : 'wake']}
      </Menu>
    </div>
    {#if sorting}
      <div class="agent-field"><span>{t.sortModel}</span>
        {#if models !== null && models.length === 0}
          <p class="hint failed" data-testid="trigger-mail-no-models">{t.noModels}</p>
        {:else if models === null && modelsFailed}
          <p class="hint failed models-failed">{t.modelsFailed}
            <button type="button" class="small" onclick={() => void loadModels()} data-testid="trigger-mail-models-retry">{strings.common.retry}</button>
          </p>
        {:else if models === null}
          <p class="hint loading-notice" data-testid="trigger-mail-models-loading">{t.loadingModels}</p>
        {:else}
          <Menu placement="bottom" label={t.sortModel} testid="trigger-mail-sort-model"
            items={(models ?? []).map(entry => ({ id: modelKey(entry), label: entry.name, ...(manyAccounts ? { hint: accountOf(entry.accountId) } : {}), checked: triage !== null && modelKey(entry) === modelKey(triage), radio: true }))}
            onpick={id => { const entry = models?.find(candidate => modelKey(candidate) === id); if (entry) triage = { providerId: entry.providerId, accountId: entry.accountId, model: entry.model }; }}>
            {sortModel?.name ?? triage?.model ?? t.pickModel}
          </Menu>
        {/if}
        <p class="hint">{t.sortHint}</p>
      </div>
    {/if}
  {/if}
  <label class="agent-field">{t.task}
    <textarea rows="2" bind:value={prompt} required maxlength={4000} placeholder={t.taskExamples[kind]} data-testid="trigger-prompt"></textarea>
  </label>
  <label class="agent-field">{t.cooldown}
    <input type="number" bind:value={cooldownSeconds} min={1} max={86400} required aria-describedby="{uid}-cooldown" data-testid="trigger-cooldown" />
    <span class="hint" id="{uid}-cooldown">{t.cooldownHint}</span>
  </label>
  {#if makesSecret}<LinkNote link={view.store.link} typed={false} />{/if}
  <div class="agent-actions">
    <button type="submit" class="primary small" disabled={view.pending || !filled || ((makesSecret || sendsClient) && view.store.link === 'plain') || (kind === 'incidents' && !experimentOn('incidents')) || (watchesProject && (!selectedProjectId || kind === 'pr' && !events.length)) || (kind === 'mail' && (!mailbox || sorting && !triage))} data-testid="trigger-save">{strings.common.save}</button>
    <button type="button" class="ghost small" onclick={() => void cancel()}>{strings.common.cancel}</button>
  </div>
  {#if kind === 'mail' && !mailbox}<p class="hint" data-testid="trigger-save-hint">{t.saveNeedsMailbox}</p>{/if}
</form>

<style>
  .agents-form.card { gap: 12px; }
  fieldset { border: 0; padding: 0; margin: 0; }
  .segmented { width: fit-content; max-width: 100%; flex-wrap: wrap; }
  .segmented button { display: inline-flex; align-items: center; gap: 5px; }
  .segmented button :global(svg) { flex: none; }
  .seg-label { min-width: 0; }
  .agent-field input[type='number'] { width: 8ch; }
  .agent-field textarea { min-height: 64px; }
  .event-filters { display: flex; flex-wrap: wrap; gap: 8px 16px; }
  .event-filters label { display: flex; align-items: center; gap: 6px; font-size: var(--text-sm); }
  .mailbox-line { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; min-width: 0; }
  .mailbox-name { min-width: 0; font-size: var(--text-sm); overflow-wrap: anywhere; }
  .mailbox-field .hint { margin: 0; }
  .hint.failed { color: var(--color-danger); }
  .redirect-line { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .redirect-uri { min-width: 0; font-family: var(--font-mono); font-size: var(--text-sm); overflow-wrap: anywhere; user-select: all; padding: 2px 6px; border: 1px solid var(--color-border); border-radius: var(--radius-sm); background: var(--color-surface-2); }
  .hint.models-failed { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; }
  .hint.models-failed button { min-height: var(--control-touch); }
  @media (max-width: 480px) {
    .agent-schedule .segmented { display: flex; width: 100%; flex-wrap: nowrap; }
    .agent-schedule .segmented button { flex: 1 1 auto; min-width: 0; justify-content: center; padding: 0 6px; gap: 4px; font-size: var(--text-xs); }
    .agent-schedule .segmented button :global(svg) { display: none; }
    .seg-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .mailbox-line button { min-height: var(--control-touch); }
  }
</style>
