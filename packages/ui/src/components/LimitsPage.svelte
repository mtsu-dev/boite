<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import SettingsPageHeader from './SettingsPageHeader.svelte';
  import SettingSwitch from './SettingSwitch.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import { untrack } from 'svelte';
  import { RefreshCw } from '@lucide/svelte';
  import { subscriptionProxyName, type AccountQuota, type QuotaAlertPeriod } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import PolicyLock from './PolicyLock.svelte';
  import { lockedBy } from '../lib/policy';
  import ProviderLogo from './ProviderLogo.svelte';
  import UsageLimits from './UsageLimits.svelte';
  import AccountRename from './AccountRename.svelte';
  import QuotaMachineScope from './QuotaMachineScope.svelte';
  import { gatewayReader, namedQuotas, quotaProviderOff, quotaReader, shownQuotas } from '../lib/quota-reader.svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { MediaQuery } from 'svelte/reactivity';
  import { desktopSettings } from '../lib/settings-tabs';
  import SubscriptionProxyDashboard from './SubscriptionProxyDashboard.svelte';
  import GatewayOpenButton from './GatewayOpenButton.svelte';
  import SubscriptionProxySettings from './SubscriptionProxySettings.svelte';
  import GatewaySwitch from './GatewaySwitch.svelte';
  import QuotaLoadState from './QuotaLoadState.svelte';
  import QuotaPin from './QuotaPin.svelte';
  import { pinnedQuotas } from '../lib/pinned-quotas.svelte';
  import { titleSlot } from '../lib/title-slot.svelte';

  /**
   * The subscription windows of every signed-in provider. The last reading
   * stays up while the next one loads, and a provider nobody connected is not
   * listed at all. Under them, the switch of every account that has limits to
   * read: the one place monitoring is turned on or off.
   */
  let { store, showTitle = true }: { store: Store; showTitle?: boolean } = $props();
  /** Providers is a desktop settings page and the owner's: a phone is offered no way to it. */
  const phoneWidth = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  let providersReachable = $derived(store.owner && desktopSettings(phoneWidth.current));
  let native = $state(false);
  const proxy = $derived(store.settings?.subscriptionProxy);
  const proxyEnabled = $derived(proxy?.enabled === true);
  const proxyName = $derived(proxy ? subscriptionProxyName(proxy.kind) : '');
  /** Who answers for the limits: the gateway's kind, or this machine's own logins. */
  const route = $derived(proxyEnabled ? proxy!.kind : 'native');

  let reader = $derived(quotaReader(store.endpointUrl ?? 'here', store.core));
  let gateway = $derived(gatewayReader(store.endpointUrl ?? 'here'));
  /**
   * Douane serving its quotas: its entries are native bars like any account's.
   * CLIProxyAPI, or a Douane without the route, keeps its dashboard. A paired
   * phone reads the same bars as the owner.
   */
  const gatewayNative = $derived(proxyEnabled && proxy?.kind === 'douane' && gateway.state?.status !== 'unsupported');
  const dashboard = $derived(proxyEnabled && !gatewayNative && !native);
  const gatewayError = $derived(gatewayNative && gateway.state?.status === 'unavailable' ? gateway.state.error : null);

  /** The accounts are on their way: the settings under them wait out of sight, or they would be pushed down as they are read. A link to one shows it at once. */
  let coming = $derived(reader.rows === null && !reader.error && !reader.outdated && !store.settingsSection);
  let shown = $derived(reader.rows === null ? null : shownQuotas(reader.rows, store.accounts, store.providers));
  /** The card above says why the gateway's bars are old; each bar only dims. */
  let gatewayRows = $derived(gatewayNative ? (shown ?? []).filter((row) => row.gateway).map((row) => gatewayError ? { ...row, error: null } : row) : []);
  let rows = $derived(shown === null ? null : shown.filter((row) => !row.gateway));
  /** One heading per provider the gateway reports, in its order. */
  let gatewayGroups = $derived(gatewayRows.reduce<{ providerId: string; name: string; rows: AccountQuota[] }[]>((groups, row) => {
    const group = groups.find((entry) => entry.providerId === row.providerId);
    if (group) group.rows.push(row);
    else groups.push({ providerId: row.providerId, name: row.providerName, rows: [row] });
    return groups;
  }, []));
  /** Every signed-in account with limits to read, switched on or not. The gateway's entries are always read. */
  let tracked = $derived(namedQuotas(reader.rows ?? [], store.accounts).filter((row) => !row.gateway && row.status !== 'unsupported' && !quotaProviderOff(row, store.providers)
    && store.accounts?.find((account) => account.id === row.accountId)?.status !== 'unauthenticated'));

  $effect(() => {
    const client = store.client;
    const current = reader;
    // A call before the socket is up is refused at once: read when it becomes
    // ready, and again after a reconnect. A failure shows on `reader.error`.
    // The switch above can hand the limits to the gateway or back: read again then too.
    void route;
    if (!client || store.connection !== 'ready' || dashboard) return;
    const off = client.on('quotas.updated', (value) => current.accept(value));
    untrack(() => void current.read(client).catch(() => {}));
    return off;
  });

  // Whether Douane serves its quotas, asked again for another gateway.
  $effect(() => {
    const client = store.client;
    const current = gateway;
    if (!client || store.connection !== 'ready' || !proxyEnabled || proxy?.kind !== 'douane' || !proxy.baseUrl) return;
    const off = client.on('subscriptionProxy.quotasUpdated', (value) => current.accept(value));
    untrack(() => void current.read(client));
    return off;
  });

  /** Nothing to read: no account has limits and no gateway answers for them, so a refresh would show nothing. */
  let nothingToRead = $derived(rows !== null && rows.length === 0 && tracked.length === 0 && !gatewayNative && !reader.error);

  /** Wider than a phone, the band carries the page's title, so the refresh stands in the band's actions, as on Usage. */
  const inBand = $derived(!phoneWidth.current && !showTitle && !dashboard);
  $effect(() => {
    if (!inBand || !store.owner) return;
    titleSlot.actions = refreshButton;
    return () => { if (titleSlot.actions === refreshButton) titleSlot.actions = null; };
  });

  /** A paired device reads again what the core holds; only the owner makes it ask the providers. */
  function refresh() {
    if (store.client) void reader.read(store.client, store.owner).catch(() => {});
  }

  /** A switch saves when it flips; a refusal puts it back. */
  async function toggleAutoResume(input: HTMLInputElement) {
    const ok = await store.saveSettings({ autoResumeLimitedThreads: input.checked });
    if (!ok) input.checked = store.settings?.autoResumeLimitedThreads !== false;
  }

  /** A device may set alerts too: they decide when a window it already reads notifies. Says whether it was saved. */
  async function alert(accountId: string, period: QuotaAlertPeriod, thresholds: number[]) {
    if (!store.client) return false;
    try { await reader.alert(store.client, accountId, period, thresholds); return true; }
    catch (error) { store.error = fill(strings.quotas.alertFailed, { error: errorText(error) }); return false; }
  }

  /** A refusal can land once the page was left, or shows another machine: it names its provider (the page blurs account names), on the machine asked. */
  async function monitor({ accountId, providerName }: AccountQuota, enabled: boolean) {
    const asked = store;
    if (!asked.client) return;
    try { await reader.configure(asked.client, accountId, enabled); }
    catch (error) { asked.error = fill(strings.quotas.trackedFailed, { provider: providerName, error: errorText(error) }); }
  }
</script>

{#snippet refreshButton()}
  <button type="button" class="quiet icon refresh" aria-label={strings.quotas.refresh} title={strings.quotas.refresh} data-testid="limits-refresh" aria-busy={reader.busy} disabled={nothingToRead} onclick={refresh}>
    <RefreshCw size={15} strokeWidth={1.75} class={reader.busy ? 'spinning' : ''} />
  </button>
{/snippet}

<div class="page limits-page" class:coming data-testid="limits-page">
  {#if dashboard}
    <SubscriptionProxyDashboard {store} onNative={() => native = true} />
  {:else}
  <header class="top" class:quota-actions={!showTitle}>
    {#if showTitle}
      <SettingsPageHeader title={strings.usage.limits} page="limits" heading={quotaHeading} />
      {#snippet quotaHeading()}<QuotaMachineScope {store} fallback={strings.usage.limits} />{/snippet}
    {/if}
    <!-- Nothing read, nothing to pin; a pinned card can still be taken down. A phone draws it in its header's corner,
         beside the refresh, where words ran over the title: the glyph alone there, its name in its label. -->
    {#if pinnedQuotas.current.pinned || (shown?.length ?? 0) > 0}<QuotaPin labelled={!phoneWidth.current} />{/if}
    <PolicyLock {store} keys={['quotaReads']} />
    {#if store.owner && !inBand}{@render refreshButton()}{/if}
  </header>
  <GatewaySwitch {store} />
  {#if lockedBy(store.policy, 'quotaReads')}<p class="hint policy-note" data-testid="limits-policy">{strings.policy.quotasOff}</p>{/if}
  {#if proxyEnabled}<div class="actions proxy-switch">
    {#if !gatewayNative}<button type="button" class="ghost small" onclick={() => native = false} data-testid="subscription-proxy-show-dashboard"><span class="ui-label">{strings.subscriptionProxy.showDashboard}</span></button>{/if}
    <GatewayOpenButton {store} />
  </div>{/if}

  <QuotaLoadState error={reader.error} outdated={reader.outdated} pending={rows === null} busy={reader.loading} retry={refresh} testPrefix="limits" size="page">
    {#snippet beforeRows()}
      {#if gatewayError}
        <div class="card failed" role="alert" data-testid="gateway-quotas-error">
          <p>{fill(strings.subscriptionProxy.quotasFailed, { name: proxyName, error: errorText(gatewayError) })}</p>
          <button type="button" class="ghost small" disabled={reader.loading} onclick={refresh}><span class="ui-label">{strings.common.retry}</span></button>
        </div>
      {/if}
      {#if gatewayNative}
        {#each gatewayGroups as group (group.providerId)}
          <section class="gateway-group" data-testid="gateway-quotas" data-provider={group.providerId}>
            <h2 class="group-head"><ProviderLogo providerId={group.providerId} name={group.name} logo={group.rows[0]?.gateway?.logo} size={16} /><span class="ui-label">{group.name}</span><small class="ui-label">{fill(strings.subscriptionProxy.via, { name: proxyName })}</small></h2>
            <UsageLimits rows={group.rows} {store} loading={reader.busy} completed={reader.landed} onalert={alert} />
          </section>
        {/each}
        {#if gateway.state?.status === 'ready' && gatewayGroups.length === 0 && shown !== null}
          <p class="muted gateway-empty" data-testid="gateway-quotas-empty">{fill(strings.subscriptionProxy.quotasEmpty, { name: proxyName })}</p>
        {/if}
      {/if}
    {/snippet}
    {#if rows === null || (gatewayNative && rows.length === 0 && tracked.length === 0)}
      <!-- Everything this machine reads goes through the gateway. -->
    {:else if rows.length === 0 && tracked.length === 0}
      <!-- A failed read, of the accounts or of the gateway, never passes for "no provider connected". -->
      {#if !reader.error && !gatewayError}<div class="card empty" data-testid="limits-empty">
        <p>{providersReachable ? strings.quotas.empty : strings.quotas.emptyElsewhere}</p>
        {#if providersReachable}<button type="button" onclick={() => workspace.active.showSettings('accounts')}><span class="ui-label">{strings.settings.connectProvider}</span></button>{/if}
      </div>{/if}
    {:else}
      <!-- The priority the popup, the tray and the pinned card follow: the owner reorders it here too, on a phone as well. -->
      {#if rows.length > 0}<UsageLimits {rows} {store} loading={reader.busy} completed={reader.landed} onalert={alert}
        order={store.settings?.quotaOrder ?? []} onreorder={store.owner ? (quotaOrder) => store.saveSettings({ quotaOrder }) : undefined} />{/if}
      {#if store.owner}<SettingsSection class="tracked" testid="limits-tracked" title={strings.quotas.tracked} info={strings.quotas.trackedHint}>
        {#each tracked as row (row.accountId)}
          {@const account = row.label}
          {@const entry = store.accounts?.find((entry) => entry.id === row.accountId)}
          <div class="tracked-account" data-testid="tracked-account" data-account-id={row.accountId}>
            <label class="track-row">
              <ProviderLogo providerId={row.providerId} size={16} />
              <span class="who"><span class="provider">{row.providerName}</span><span class="account">{account}</span></span>
              <SettingSwitch data-testid="quota-monitor" data-account-id={row.accountId} aria-label="{row.providerName} · {account}" checked={row.enabled} onchange={(event) => void monitor(row, event.currentTarget.checked)} />
            </label>
            {#if entry}<AccountRename {store} account={entry} />{/if}
          </div>
        {/each}
      </SettingsSection>{/if}
    {/if}
  </QuotaLoadState>
  {#if store.owner && store.settings && !dashboard}
      <SettingsSection class="resume" id="settings-limit-resume">
        <SettingField title={strings.quotas.autoResume} help={strings.quotas.autoResumeHint} hint={strings.settings.effects.autoResume}>
          {#snippet control(attributes)}
            <SettingSwitch {...attributes} data-testid="setting-auto-resume" checked={store.settings?.autoResumeLimitedThreads !== false}
              onchange={(event) => void toggleAutoResume(event.currentTarget)} />
          {/snippet}
        </SettingField>
      </SettingsSection>
    {/if}
    {#if store.owner}<details class="disclosure"><summary><span class="ui-label">{strings.subscriptionProxy.configure}</span></summary><SubscriptionProxySettings {store} /></details>{/if}
  {/if}
</div>

<style>
  .top { display: flex; align-items: center; gap: 8px; max-width: var(--settings-width); }
  .top > :global(.policy-lock) { align-self: center; }
  .policy-note { max-width: var(--settings-width); margin: -8px 0 20px; }
  .proxy-switch { margin-bottom: 12px; }
  .gateway-group { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; max-width: var(--settings-width); margin-bottom: 16px; }
  .group-head { display: flex; align-items: center; gap: 8px; margin: 0; font-size: var(--text-base); font-weight: 600; }
  .group-head small { color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 400; }
  .gateway-empty { max-width: var(--settings-width); margin-bottom: 12px; }
  .refresh { flex: none; margin-left: auto; width: var(--control); height: var(--control); padding: 0; }
  .refresh :global(.spinning) { animation: spin 900ms linear infinite var(--loops); }
  .muted { margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .limits-page.coming > :global(.resume), .coming > .disclosure { display: none; }
  .limits-page :global(.resume) { max-width: var(--settings-width); margin-top: 12px; padding: 6px var(--settings-padding); }
  .limits-page :global(.tracked) { display: grid; gap: 2px; max-width: var(--settings-width); margin-top: 12px; padding: var(--settings-padding); }
  .track-row { display: flex; align-items: center; gap: 10px; min-height: var(--row); cursor: pointer; }
  .tracked-account { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; column-gap: 8px; }
  .tracked-account :global(form) { grid-column: 1 / -1; }
  .who { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 8px; font-size: var(--text-sm); }
  .provider { flex: none; font-weight: 400; }
  .account { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--color-muted-foreground); }
  @media (max-width: 480px) { .who { flex-direction: column; align-items: flex-start; gap: 2px; } .account { max-width: 100%; } }
  .failed { display: flex; align-items: center; justify-content: space-between; gap: 16px; max-width: var(--settings-width); margin-bottom: 12px; padding: var(--settings-padding); color: var(--color-danger); font-size: var(--text-sm); }
  .failed p { margin: 0; min-width: 0; overflow-wrap: anywhere; }
  .empty { display: flex; align-items: center; justify-content: space-between; gap: 16px; max-width: var(--settings-width); padding: var(--settings-padding); }
  .empty p { margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  @media (prefers-reduced-motion: reduce) {
    .refresh :global(.spinning) { animation: none; }
  }
</style>
