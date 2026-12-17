<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingSwitch from './SettingSwitch.svelte';
  import PrivateText from './PrivateText.svelte';
  import { accountLabel, accountName } from '../lib/account-name';
  import InfoTip from './InfoTip.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import HarnessUpdatesCard from './HarnessUpdatesCard.svelte';
  import SubscriptionProxySettings from './SubscriptionProxySettings.svelte';
  import ProviderMethods from './ProviderMethods.svelte';
  import Menu from './Menu.svelte';
  import LocalAcpCard from './LocalAcpCard.svelte';
  import SecretsCard from './SecretsCard.svelte';
  import CardScope from './CardScope.svelte';
  import { onMount, tick } from 'svelte';
  import { slide } from 'svelte/transition';
  import { Building2, Check, ChevronRight, Ellipsis, Plus, RefreshCw, SlidersHorizontal, Terminal, UserRound, Pencil, Trash2 } from '@lucide/svelte';
  import { providerEnabled, type Account, type ProviderSummary } from '@boite/contracts';
  import ProviderIcon from './ProviderLogo.svelte';
  import ModelPicker from './ModelPicker.svelte';
  import EffortSlider from './EffortSlider.svelte';
  import { confirm } from '../lib/confirm.svelte';
  import { bytes, percent } from '../lib/format';
  import { providerGroups, type ProviderRow } from '../lib/provider-family';
  import { connected, freeOnly, GATEWAY_SECTION, nextAccountLabel, preferCurrentProviders, SETUP_URLS, setupStep, signInTarget, type SetupStep } from '../lib/provider-setup';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  /**
   * Connected providers come first, followed by those to add, then those
   * turned off. Each row offers its next step. Antigravity also offers
   * the local CLI for work accounts. A family shares one row with its
   * switches inside. Versions live in HarnessUpdatesCard.
   */
  let { store }: { store: Store } = $props();
  let adding = $state<string | null>(null);

  /** One pending code per account, so two logins never share a field. */
  let codes = $state<Record<string, string>>({});
  let open = $state<Record<string, boolean>>({});
  /** Providers whose install was asked for from a row: sign-in follows the download. */
  let chained = $state<Record<string, boolean>>({});
  let busy = $state<string | null>(null);
  let verified = $state<Record<string, Account['status']>>({});
  let editing = $state<string | null>(null);
  let label = $state('');
  let saving = $state(false);
  let revealed = $state<Record<string, boolean>>({});
  let checking = $state<string | null>(null);
  let detecting = $state(false);
  /** The provider whose switch is waiting for the core's answer. */
  let switching = $state<string | null>(null);
  let lastDetect = 0;

  let groups = $derived(providerGroups(store.providers, store.shownAccounts()));

  /** The fold's duration, nothing when the system or the app asks for less motion. */
  const fold = (): number =>
    window.matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.dataset.motion === 'reduced' ? 0 : 180;

  const loggingIn = (accountId: string): boolean =>
    store.logins[accountId]?.state === 'running' || store.loginTerminals.includes(accountId);

  /** xterm and its shell, loaded the first time a sign-in needs a terminal. */
  const terminalView = () => import('./TerminalView.svelte');

  /** A CLI that signs in through its own menu gets a real terminal with the command typed in. */
  const inTerminal = (provider: ProviderSummary): boolean => provider.login !== false && provider.login.kind === 'terminal';

  /** The row's sign-in, or an account's own button. */
  async function startLogin(provider: ProviderSummary, account: Account): Promise<boolean> {
    if (inTerminal(provider) || (provider.id === 'antigravity' && account.isolationDir === null)) { store.showLoginTerminal(account.id); return true; }
    return store.loginAccount(account.id);
  }

  function stepOf(provider: ProviderSummary): SetupStep {
    return setupStep(provider, store.installOf(provider.id), store.accountsOf(provider.id), loggingIn);
  }

  /** The member a row speaks for, current versions before obsolete ones: one signed in, else one turned on with a step Boite can take, else the first turned on, else the first. */
  function leadOf(row: ProviderRow): ProviderSummary {
    const members = preferCurrentProviders(row.members);
    const on = members.filter((member) => providerEnabled(member));
    return on.find((member) => connected(member, store.accountsOf(member.id)))
      ?? on.find((member) => stepOf(member) !== 'manual')
      ?? on[0]
      ?? members[0]!;
  }

  /**
   * The switch saves when it flips, as every other switch in Settings does. A
   * refusal puts it back where the core still has it.
   */
  async function setEnabled(provider: ProviderSummary, input: HTMLInputElement) {
    if (switching !== null) { input.checked = providerEnabled(provider); return; }
    switching = provider.id;
    try {
      if (!providerEnabled(provider) === input.checked) await store.setProviderEnabled(provider.id, input.checked);
    } finally {
      switching = null;
      input.checked = store.providerOn(provider.id);
    }
  }

  async function toggle(row: ProviderRow, focus = false) {
    const expand = !open[row.id];
    open[row.id] = expand;
    adding = null;
    await tick();
    const section = document.getElementById('settings-provider-' + row.id);
    if (focus && document.activeElement === document.body) section?.querySelector<HTMLButtonElement>('[data-testid=provider-details-toggle]')?.focus({ preventScroll: true });
    if (expand) section?.scrollIntoView?.({ block: 'start' });
  }

  /** What the row says under the name: state, never advice. */
  function stateText(provider: ProviderSummary, step: SetupStep): string {
    if (provider.policy) return strings.policy.providerOff;
    if (!providerEnabled(provider)) return strings.providerSettings.off;
    const install = store.installOf(provider.id);
    if (step === 'installing' && install) {
      if (install.state === 'downloading') {
        const ratio = install.totalBytes > 0 ? Math.min(100, (install.receivedBytes / install.totalBytes) * 100) : 0;
        return strings.install.downloading.replace('{percent}', percent(ratio));
      }
      return install.state === 'verifying' ? strings.install.verifying : strings.install.extracting;
    }
    if (step === 'install' && install) {
      if (install.state === 'failed') return install.message;
      if (install.state === 'absent') return strings.install.absent.replace('{size}', bytes(install.archiveBytes));
    }
    if (step === 'ready') {
      const gateway = store.gatewayOf(provider.id);
      if (gateway) return `${strings.providerSettings.step.ready} · ${fill(strings.subscriptionProxy.via, { name: gateway.name })}`;
      const signedIn = store.accountsOf(provider.id).filter((account) => account.status === 'ok');
      if (freeOnly(provider, store.accountsOf(provider.id))) return `${strings.providerSettings.step.ready} · ${strings.providerSettings.freeModels}`;
      if (provider.id === 'antigravity' && signedIn.length === 1 && signedIn[0]?.isolationDir === null) return strings.providerSettings.linked;
      return signedIn.length > 1
        ? `${strings.providerSettings.step.ready} · ${strings.providerSettings.accountsCount.replace('{count}', String(signedIn.length))}`
        : strings.providerSettings.step.ready;
    }
    return strings.providerSettings.step[step];
  }

  function ratioOf(provider: ProviderSummary): number {
    const install = store.installOf(provider.id);
    if (install?.state !== 'downloading' || install.totalBytes <= 0) return 0;
    return Math.min(100, (install.receivedBytes / install.totalBytes) * 100);
  }

  /** The login a row shows: the running one first, else the last that failed. */
  function shownLogin(provider: ProviderSummary): Account | null {
    const accounts = store.accountsOf(provider.id);
    return accounts.find((account) => loggingIn(account.id)) ?? accounts.find((account) => store.logins[account.id]) ?? null;
  }

  /** The account a provider's default model is kept under: the first signed in. */
  function modelAccount(provider: ProviderSummary): Account | null {
    if (provider.id === 'echo') return null;
    const accounts = store.accountsOf(provider.id);
    if (!connected(provider, accounts)) return null;
    // An agent on its free models keeps its default model under the account it runs on.
    return accounts.find((account) => account.status === 'ok') ?? (freeOnly(provider, accounts) ? store.usableAccountOf(provider.id) : null);
  }

  async function signIn(provider: ProviderSummary, another = false) {
    if (busy !== null) return;
    busy = provider.id;
    try {
      const accounts = store.accountsOf(provider.id);
      // In a terminal the user's own CLI signs in, the way they would have typed it.
      const own = inTerminal(provider) ? accounts.find((account) => account.isolationDir === null && account.status !== 'ok') : undefined;
      const existing = another ? null : own ?? signInTarget(accounts);
      const account = existing ?? await store.addAccount({ providerId: provider.id, label: nextAccountLabel(provider, accounts), useDefaultLocation: false });
      // An account made for this sign-in leaves with it when the sign-in cannot start.
      if (account && !await startLogin(provider, account) && !existing) await store.removeAccount(account.id);
    } finally { busy = null; }
  }

  async function startInstall(provider: ProviderSummary) {
    if (!provider.signInOptional && !store.gatewayOf(provider.id)) chained = { ...chained, [provider.id]: true };
    if (!await store.installProvider(provider.id)) unchain(provider.id);
  }

  /** Recorded as installed, nothing resolves: the files go, then come back. */
  async function repair(provider: ProviderSummary) {
    await store.uninstallProvider(provider.id);
    if (store.installOf(provider.id)?.state === 'absent') await startInstall(provider);
  }

  function unchain(providerId: string) {
    const { [providerId]: _gone, ...rest } = chained;
    chained = rest;
  }

  async function cancelInstall(provider: ProviderSummary) {
    unchain(provider.id);
    await store.cancelInstall(provider.id);
  }

  async function uninstall(provider: ProviderSummary) {
    const ok = await confirm.ask({
      title: fill(strings.install.removeTitle, { provider: provider.name }),
      body: strings.install.removeBody,
      confirmLabel: strings.install.removeConfirm,
      cancelLabel: strings.install.removeCancel,
      danger: true
    });
    if (ok) await store.uninstallProvider(provider.id);
  }

  /** A provider added on this machine leaves with its file; its accounts and conversations stay. */
  async function removeLocal(provider: ProviderSummary) {
    const ok = await confirm.ask({
      title: fill(strings.localAcp.removeTitle, { provider: provider.name }),
      body: strings.localAcp.removeBody,
      confirmLabel: strings.localAcp.remove,
      cancelLabel: strings.install.removeCancel,
      danger: true
    });
    if (ok) await store.removeLocalProvider(provider.id);
  }

  /** Something the user installed or signed into outside Boite: look again. */
  async function detect() {
    if (!store.client || detecting) return;
    detecting = true;
    lastDetect = Date.now();
    try { await store.reloadProviders(); }
    finally { detecting = false; }
  }

  async function verify(account: Account) {
    if (!store.client || checking !== null) return;
    checking = account.id;
    delete verified[account.id];
    try {
      const checked = await store.checkAccount(account.id, true);
      if (checked) verified = { ...verified, [account.id]: checked.status };
    } finally { checking = null; }
  }

  async function rename(event: SubmitEvent, accountId: string) {
    event.preventDefault();
    if (saving || !label.trim()) return;
    saving = true;
    // The field shows the stored "Default" in the app's language: kept unchanged, it stays "Default".
    const next = label.trim() === strings.accounts.defaultLabel ? 'Default' : label;
    try { if (await store.renameAccount(accountId, next)) editing = null; }
    finally { saving = false; }
  }

  async function remove(account: Account) {
    // Asked before the dialog: archived conversations count too and are not in this client's lists.
    const count = await store.accountThreads(account.id);
    if (count === null) return;
    const body = account.isolationDir === null ? strings.accounts.removeDefaultBody : strings.accounts.removeBody;
    const warning = count === 0 ? '' : (count === 1 ? strings.accounts.removeThread : strings.accounts.removeThreads).replace('{count}', String(count));
    const accepted = await confirm.ask({
      title: fill(strings.accounts.removeTitle, { account: accountName(account) }),
      body: warning ? `${warning} ${body}` : body,
      confirmLabel: strings.accounts.remove,
      cancelLabel: strings.install.removeCancel,
      danger: true
    });
    if (accepted) await store.removeAccount(account.id);
  }

  async function sendCode(event: SubmitEvent, accountId: string) {
    event.preventDefault();
    const text = codes[accountId] ?? '';
    if (text.trim().length === 0) return;
    codes = { ...codes, [accountId]: '' };
    await store.sendLoginInput(accountId, text);
  }

  onMount(() => {
    // A personal install can finish while the CLI account is already ready.
    const offProviders = store.client?.on('providers.updated', ({ loaded }) => {
      for (const provider of loaded) {
        if (!chained[provider.id] || !provider.available || (provider.id === 'antigravity' && !provider.login)) continue;
        unchain(provider.id);
        if (store.gatewayOf(provider.id)) continue;
        if (stepOf(provider) === 'sign-in' || (provider.id === 'antigravity' && provider.login && !store.accountsOf(provider.id).some(a => a.isolationDir !== null && a.status === 'ok'))) void signIn(provider);
      }
    });
    const offInstall = store.client?.on('providers.installProgress', (event) => {
      if (event.state === 'failed' || event.state === 'absent') unchain(event.providerId);
    });
    // Coming back from an installer or a terminal is the moment to look again,
    // so nobody has to find a button for it.
    const onFocus = () => {
      if (Date.now() - lastDetect < 5000) return;
      // A provider turned off is never looked for: nothing of it is started.
      const steps = store.offeredProviders.map((provider) => stepOf(provider));
      if (steps.includes('manual')) void detect();
      else if (steps.includes('external')) {
        lastDetect = Date.now();
        for (const provider of store.offeredProviders) {
          if (stepOf(provider) !== 'external') continue;
          for (const account of store.accountsOf(provider.id)) void store.checkAccount(account.id);
        }
      }
    };
    window.addEventListener('focus', onFocus);
    return () => { offProviders?.(); offInstall?.(); window.removeEventListener('focus', onFocus); chained = {}; };
  });
</script>

<!-- On or off. Owner only in the core, and only the owner reaches this page. -->
{#snippet enabledSwitch(provider: ProviderSummary)}
  <!-- A provider the admin policy keeps off: the lock says which key, and no switch turns it back on. -->
  {#if provider.policy}<PolicyLock {store} keys={[provider.policy.policy]} />{/if}
  <SettingSwitch
    class="enabled-switch"
    aria-label={fill(strings.providerSettings.enable, { provider: provider.name })}
    title={fill(strings.providerSettings.enable, { provider: provider.name })}
    data-testid="provider-enabled"
    data-provider-id={provider.id}
    checked={providerEnabled(provider)}
    disabled={!store.owner || switching !== null || provider.policy !== undefined}
    onchange={(event) => void setEnabled(provider, event.currentTarget)}
  />
{/snippet}

{#snippet providerBadges(provider: ProviderSummary)}
  {#if provider.experimental}
    <span class="badge ui-label-box" data-testid="provider-experimental"><span class="ui-label">{strings.providerSettings.experimental}</span></span>
  {/if}
  {#if provider.deprecated}
    <span class="badge ui-label-box" data-testid="provider-obsolete"><span class="ui-label">{strings.providerSettings.obsolete}</span></span>
  {/if}
{/snippet}

{#snippet replacementTip(provider: ProviderSummary)}
  {@const replacement = provider.deprecated?.replacedBy}
  {#if replacement}
    <InfoTip
      topic={provider.name}
      text={fill(strings.providerSettings.replacedBy, { name: store.providerOf(replacement)?.name ?? replacement })}
      testid="provider-replacement"
    />
  {/if}
{/snippet}

{#snippet setup(provider: ProviderSummary, step: SetupStep)}
  {@const copy = strings.providerSettings}
  {#if (step === 'manual' && provider.id !== 'antigravity') || step === 'external'}
    <div class="guide">
      <p class="hint">{fill(step === 'manual' ? strings.connect.manual : strings.connect.external, { provider: provider.name })}</p>
      {#if step === 'manual' && SETUP_URLS[provider.id]}
        <a class="button primary" href={SETUP_URLS[provider.id]} target="_blank" rel="noreferrer" data-testid="provider-setup">{copy.setup}</a>
      {/if}
      <button class="quiet small" data-testid="providers-refresh" disabled={detecting} onclick={() => void detect()}>{copy.refresh}</button>
    </div>
  {:else}
    <ProviderMethods {store} {provider} {step} busy={busy !== null || (step === 'manual' && detecting)}
      linked={() => { adding = null; }}
      start={() => {
        const another = adding === provider.id;
        adding = null;
        if (step === 'manual') void detect();
        else if (step === 'install') void startInstall(provider);
        else if (step === 'repair') void repair(provider);
        else void signIn(provider, another);
      }} />
  {/if}
{/snippet}

{#snippet progress(provider: ProviderSummary, step: SetupStep)}
  {#if step === 'installing'}
    {@const install = store.installOf(provider.id)}
    <div
      class="track"
      data-testid="install-progress"
      role="progressbar"
      aria-label={strings.install.progress}
      aria-valuenow={Math.round(ratioOf(provider))}
      aria-valuemin={0}
      aria-valuemax={100}
    >
      <span class="bar" class:indeterminate={install?.state !== 'downloading'} style="width: {ratioOf(provider)}%"></span>
    </div>
  {/if}
{/snippet}

<!-- A sign-in in progress stays on the row whether its details are open or not. -->
{#snippet logins(provider: ProviderSummary)}
  {@const accounts = store.accountsOf(provider.id)}
  {@const loginAccount = shownLogin(provider)}
  {@const login = loginAccount ? store.logins[loginAccount.id] : undefined}
  {#each accounts.filter((account) => store.loginTerminals.includes(account.id)) as account (account.id)}
    <div class="login" data-testid="account-login-terminal" data-account-id={account.id}>
      <p class="hint">{provider.id === 'antigravity' ? strings.providerSettings.enterpriseGuide
        : provider.protocol === 'pi' ? strings.accounts.piTerminalHint : strings.accounts.terminalHint}</p>
      <div class="screen">
        {#await terminalView() then { default: TerminalView }}
          <TerminalView
            {store}
            id="login:{account.id}"
            start={(cols, rows) => store.loginTerminal(account.id, cols, rows)}
            onexit={() => store.hideLoginTerminal(account.id)}
            autofocus
          />
        {/await}
      </div>
      <div class="code">
        <button type="button" class="quiet small" data-testid="account-login-terminal-close" onclick={() => void store.closeTerminal(`login:${account.id}`)}>
          <span class="ui-label">{strings.accounts.terminalDone}</span>
        </button>
        <InfoTip topic={strings.accounts.terminalDone} text={strings.accounts.terminalHint} />
      </div>
    </div>
  {/each}

  {#if loginAccount && login}
    <div class="login" data-testid="account-login-row" data-account-id={loginAccount.id}>
      {#if login.state === 'running'}
        {#if login.url}
          <div class="code">
            <a class="button primary" href={login.url} target="_blank" rel="noreferrer" data-testid="account-login-url">
              <span class="ui-label">{strings.accounts.loginOpen}</span>
            </a>
            <InfoTip topic={strings.accounts.loginOpen} text={strings.accounts.loginHint} />
          </div>
        {/if}
        <p class="output" data-testid="account-login-output">
          {login.output.length > 0 ? login.output : strings.accounts.loginStarting}
        </p>
        <form class="code" onsubmit={(event) => void sendCode(event, loginAccount.id)}>
          {#if provider.login && provider.login.kind !== 'device'}
          <input
            data-testid="account-login-input"
            placeholder={provider.login && provider.login.kind === 'acp'
              ? strings.accounts.loginRedirectPlaceholder
              : strings.accounts.loginInputPlaceholder}
            value={codes[loginAccount.id] ?? ''}
            oninput={(event) => (codes = { ...codes, [loginAccount.id]: event.currentTarget.value })}
          />
          <button type="submit" class="quiet small" data-testid="account-login-send"><span class="ui-label">{strings.accounts.loginSend}</span></button>
          {/if}
          {#if provider.login && provider.login.kind === 'device'}<span class="hint"><span class="ui-label">{strings.providerSettings.deviceHint}</span></span>{/if}
          <button type="button" class="quiet small" data-testid="account-login-cancel" data-account-id={loginAccount.id} onclick={() => void store.cancelLogin(loginAccount.id)}>
            <span class="ui-label">{strings.common.cancel}</span>
          </button>
        </form>
      {:else}
        <p class="output bad" data-testid="account-login-output">{login.output}</p>
        <button type="button" class="quiet small" data-testid="account-login-dismiss" onclick={() => store.dismissLogin(loginAccount.id)}><span class="ui-label">{strings.common.close}</span></button>
      {/if}
    </div>
  {/if}
{/snippet}

<!-- Everything behind the chevron for one descriptor: its accounts, the model
     new threads start on, and where the agent runs from. Limits live on the
     Limits page, not here. -->
{#snippet memberBody(provider: ProviderSummary)}
  {@const accounts = store.accountsOf(provider.id)}
  {@const gateway = store.gatewayOf(provider.id)}
  {@const install = store.installOf(provider.id)}
  {@const account = modelAccount(provider)}
  {@const on = providerEnabled(provider)}
  {@const step = stepOf(provider)}
  {@const copy = strings.providerSettings}
  {@const agy = provider.id === 'antigravity'}
  {@const cli = accounts.some(a => a.isolationDir === null)}
  {@const canLink = store.owner && !cli && (agy || (provider.available && !provider.alwaysIsolated))}
  {@const showCli = on && !gateway && canLink && !provider.login && !agy}
  {@const canAdd = on && !gateway && step === 'ready' && (provider.login || canLink || (agy && install))}
  {@const newAccount = canAdd && adding === provider.id}
  {#if on && step === 'installing'}
    <div class="section-head">
      <span>{stateText(provider, step)}</span>
      <button class="quiet small" data-testid="install-cancel" onclick={() => void cancelInstall(provider)}>{strings.common.cancel}</button>
    </div>
    {@render progress(provider, step)}
  {:else if on && step !== 'gateway' && step !== 'signing-in' && (!gateway || step === 'install' || step === 'repair' || step === 'manual')}
    {#if newAccount}
      <div class="section-head">
        <strong>{copy.addAccount}</strong>
        <button class="quiet small" onclick={() => adding = null}>{strings.common.cancel}</button>
      </div>
      {#if agy && !provider.login}
        {@render setup(provider, install?.state === 'installed' ? 'repair' : 'install')}
      {:else if provider.login}
        {@render setup(provider, 'sign-in')}
      {/if}
    {:else if step !== 'ready'}
      {@render setup(provider, step)}
    {/if}
  {/if}
  {#snippet accountRows(showHeading: boolean)}
    {#if showHeading}
      <div class="section-head">
        <strong>{copy.myAccounts}</strong>
        {#if on && step === 'ready' && freeOnly(provider, accounts) && provider.login && !gateway}
          <button class="small primary" data-testid="provider-sign-in" disabled={busy !== null} onclick={() => void signIn(provider)}>{strings.connect.signInMore}</button>
        {/if}
        {#if canAdd && !newAccount && (provider.login || agy)}
          <button class="small" data-testid="account-add" disabled={busy !== null}
            onclick={() => { if (canLink || !provider.login) adding = provider.id; else void signIn(provider, true); }}>
            <Plus size={15} />{copy.addAccount}
          </button>
        {/if}
        {#if showCli}
          <button class="small" data-testid="account-use-cli" onclick={() => void store.addAccount({ providerId: provider.id, label: nextAccountLabel(provider, accounts), useDefaultLocation: true })}>
            <Terminal size={14} />{copy.useCli}
          </button>
        {/if}
      </div>
    {/if}
    {#if gateway}
      <!-- The gateway's sign-ins live on its own machine: nothing here to rename, check or remove. -->
      <div class="account" data-testid="account-gateway" data-provider={provider.id}>
        <div class="account-line">
          <div class="who">
            <h3>{gateway.name}</h3>
            <p class="state"><span class="ui-label">{fill(strings.subscriptionProxy.account, { name: gateway.name, origin: gateway.origin })}</span></p>
          </div>
        </div>
      </div>
    {/if}
    {#each gateway ? [] : accounts as entry (entry.id)}
      {@const work = agy && entry.isolationDir === null}
      {@const personal = agy && !work && entry.label === provider.name}
      {@const display = personal ? copy.personal : accountLabel(entry)}
      {@const canLogin = on && provider.available && (work || (provider.login && (entry.isolationDir !== null || inTerminal(provider)))) && !loggingIn(entry.id)}
      <div class="account" data-testid="account-row" data-account-id={entry.id}>
        {#if editing === entry.id}
          <form class="code rename" onsubmit={event => void rename(event, entry.id)}>
            <input aria-label={strings.providerSettings.accountName} data-testid="account-name" maxlength="100" bind:value={label} />
            <button class="small" type="submit" disabled={saving || !label.trim()}><span class="ui-label">{strings.common.save}</span></button>
            <button class="quiet small" type="button" disabled={saving} onclick={() => editing = null}><span class="ui-label">{strings.install.removeCancel}</span></button>
          </form>
        {:else}
          <div class="account-line">
            <span class="avatar" class:work>
              {#if work}<Building2 size={20} />{:else if entry.isolationDir === null}<Terminal size={20} />{:else}<UserRound size={20} />{/if}
            </span>
            <div class="who">
              <h3><PrivateText text={display} /></h3>
              {#if entry.identity}
                <button type="button" class="private-email" class:revealed={revealed[entry.id]} aria-label={copy.revealEmail} aria-pressed={revealed[entry.id] === true} data-testid="account-email" onclick={() => revealed[entry.id] = !revealed[entry.id]}>{entry.identity}</button>
              {:else}
                <span class="hint">{entry.isolationDir === null ? copy.default : agy && !personal ? copy.personal : copy.isolated}</span>
              {/if}
            </div>
            {#if entry.status === 'ok'}
              <span class="connected"><Check size={15} />{work ? copy.linked : copy.connectionOk}</span>
            {:else if canLogin}
              <button class="small sign" data-testid="account-login" data-account-id={entry.id} onclick={() => void startLogin(provider, entry)}>{strings.accounts.login}</button>
            {:else}
              <span class="hint">{strings.accounts.status[entry.status]}</span>
            {/if}
            <Menu variant="icon" align="end" placement="bottom" testid="account-options"
              label={fill(copy.menu, { account: display })}
              items={[
                ...(canLogin && entry.status === 'ok' ? [{ id: 'login', testid: 'account-login', label: work ? copy.openTerminal : copy.reconnect, glyph: work ? Terminal : RefreshCw }] : []),
                { id: 'rename', testid: 'account-rename', label: strings.common.rename, glyph: Pencil },
                { id: 'verify', testid: 'account-verify', label: checking === entry.id ? copy.checking : copy.check, glyph: RefreshCw, disabled: !on || checking !== null || loggingIn(entry.id) },
                { id: 'remove', testid: 'account-remove', label: strings.accounts.remove, glyph: Trash2, danger: true }
              ]}
              onpick={action => {
                if (action === 'rename') { editing = entry.id; label = accountLabel(entry); }
                else if (action === 'verify') void verify(entry);
                else if (action === 'login') void startLogin(provider, entry);
                else if (action === 'remove') void remove(entry);
              }}>
              <Ellipsis size={19} />
            </Menu>
          </div>
        {/if}
        {#if verified[entry.id] !== undefined}<p class="hint" role="status">{entry.status === 'ok' ? work ? copy.linkedHint : copy.connectionOk : strings.accounts.status[entry.status]}</p>{/if}
      </div>
    {/each}

  {/snippet}
  {#if accounts.length > 0 && !gateway && on && (newAccount || step !== 'ready') && step !== 'external'}
    <details class="advanced">
      <summary data-testid="saved-accounts"><ChevronRight size={15} />{copy.myAccounts} ({accounts.length})</summary>
      {@render accountRows(false)}
    </details>
  {:else if accounts.length > 0 || gateway || canAdd || showCli}
    {@render accountRows(true)}
  {/if}

  <details class="advanced">
    <summary data-testid="provider-advanced"><SlidersHorizontal size={15} />{copy.advanced}</summary>
    {#if on}
      <div class="section-head"><span>{fill(copy.enable, { provider: provider.name })}</span>{@render enabledSwitch(provider)}</div>
    {/if}
    {#if account}
      {@const model = store.defaultModelOf(provider, account.id)}
      {@const info = store.modelsOf(provider.id, account.id).find((entry) => entry.id === model)}
      {@const effort = store.defaultEffortOf(provider.id, account.id, model)}
      <div class="section-head">
        <span class="section-label"><span class="ui-label">{strings.providerSettings.defaultModel}</span><InfoTip topic={strings.providerSettings.defaultModel} text={strings.settings.modelDefaultsHint} /></span>
        <!-- A default is the account's: the row says whose, where it is changed. -->
        <CardScope account={accountName(account)} />
      </div>
      <div class="default-model" data-testid="model-default" data-default-provider={provider.id}>
        <ModelPicker
          {store}
          choice={{ providerId: provider.id, accountId: account.id, model, effort, permissionMode: 'default' }}
          locked
          single
          onpick={(patch) => {
            // A model belongs to its provider: a default is only ever one of this row's own.
            // A level chip sends only its effort, for the model already chosen.
            const next = patch.model ?? model;
            if (!next || (patch.providerId !== undefined && patch.providerId !== provider.id)) return;
            store.setModelDefault(provider.id, account.id, next, patch.effort ?? store.defaultEffortOf(provider.id, account.id, next));
          }}
        />
        {#if info?.effort?.levels.length}
          <EffortSlider levels={info.effort.levels} active={effort} onpick={(level) => model && store.setModelDefault(provider.id, account.id, model, level)} />
        {:else if effort}
          <span class="pending-effort ui-label-box"><span class="ui-label">{effort}</span></span>
        {/if}
      </div>
    {/if}

    {#if install?.state === 'installed' || provider.executable || (provider.source === 'user' && store.owner)}
      <div class="section-head"><span class="section-label"><span class="ui-label">{strings.providerSettings.installation}</span></span></div>
      <dl class="facts">
        {#if install?.state === 'installed'}
          <div class="fact">
            <dt>{strings.providerSettings.managedCopy}</dt>
            <dd class="managed">
              <span class="ui-label" data-testid="install-status">{strings.install.installed}</span>
              <button class="quiet small" data-testid="install-remove" onclick={() => void uninstall(provider)}><span class="ui-label">{strings.install.remove}</span></button>
            </dd>
          </div>
        {/if}
        {#if provider.executable}
          <div class="fact">
            <dt>{strings.providerSettings.executable}</dt>
            <dd><code>{provider.executable}</code></dd>
          </div>
        {/if}
        {#if provider.source === 'user' && store.owner}
          <div class="fact">
            <dt>{strings.localAcp.source}</dt>
            <dd class="managed">
              <button class="quiet small" data-testid="local-acp-remove" onclick={() => void removeLocal(provider)}><span class="ui-label">{strings.localAcp.remove}</span></button>
            </dd>
          </div>
        {/if}
      </dl>
    {/if}
  </details>
  {#if step === 'ready' && !newAccount && accounts.length > 1 && !gateway}<p class="hint">{copy.pickAccount}</p>{/if}
{/snippet}

{#snippet providerRow(row: ProviderRow)}
  {@const lead = leadOf(row)}
  {@const step = stepOf(lead)}
  {@const gateway = store.gatewayOf(lead.id)}
  {@const install = store.installOf(lead.id)}
  {@const off = !providerEnabled(lead)}
  {@const alone = row.members.length === 1}
  {@const free = freeOnly(lead, store.accountsOf(lead.id))}
  {@const setupOnly = gateway || step === 'manual' || step === 'repair' || step === 'installing'
    || (step === 'install' && (lead.signInOptional || !lead.login))}
  {@const copy = strings.providerSettings}
  {@const expanded = open[row.id] === true}
  <section
    class="provider"
    class:expanded
    class:off
    data-enabled={off ? 'false' : 'true'}
    id="settings-provider-{row.id}"
    data-testid="provider-settings"
    data-provider-id={row.id}
    data-step={step}
    data-install={install?.state ?? 'none'}
  >
    <div class="line">
      <button class="summary" aria-expanded={expanded} aria-label="{copy.details}: {row.name}"
        data-testid="provider-details-toggle" onclick={() => void toggle(row)}>
        <ProviderIcon providerId={row.id} size={27} />
        <span class="who">
          <span class="name">{row.name}{#if alone}{@render providerBadges(lead)}{/if}</span>
          {#if !off && !expanded && step !== 'ready' && step !== 'signing-in' && step !== 'installing'}
            <span class="needs" data-testid="provider-needs">{gateway ? fill(strings.subscriptionProxy.via, { name: gateway.name }) : lead.id === 'antigravity' ? copy.workChoice : copy.needs[lead.id]}</span>
          {/if}
        </span>
        {#if off || step === 'ready' || (step === 'gateway' && expanded) || step === 'installing' || step === 'signing-in'}
          <span class="state" class:connected={!off && step === 'ready'} data-testid="provider-state">
            {#if !off && step === 'ready'}<Check size={15} />{/if}{stateText(lead, step)}
          </span>
        {/if}
        {#if expanded || off || step === 'ready'}<ChevronRight size={17} class={expanded ? 'fold-caret open' : 'fold-caret'} />{/if}
      </button>
      {#if alone}{@render replacementTip(lead)}{/if}
      {#if off && alone}
        {@render enabledSwitch(lead)}
      {:else if !off && step === 'gateway'}
        {#if store.owner}
          <button class="primary" data-testid="provider-gateway" onclick={() => store.showSettings('accounts', GATEWAY_SECTION, { flash: true })}>{copy.gatewayAction}</button>
        {/if}
        {#if expanded || !store.owner}
          <InfoTip topic={lead.name} text={fill(copy.gatewayHint, { provider: lead.name })} testid="provider-gateway-hint" />
        {/if}
      {:else if !off && !expanded && step !== 'signing-in' && (step !== 'ready' || free && lead.login)}
        <button class:primary={!free} data-testid={free ? 'provider-sign-in-more' : 'provider-connect'} onclick={(event) => void toggle(row, event.detail === 0)}>
          {setupOnly ? copy.configure : strings.accounts.login}
        </button>
      {/if}
    </div>
    {#each row.members as member (member.id)}{@render logins(member)}{/each}
    {#if expanded}
      <div class="details" data-testid="provider-details" transition:slide={{ duration: fold() }}>
        {#if row.members.length > 1}
          <!-- The way in that works first, then the others. -->
          {#each [lead, ...row.members.filter((entry) => entry.id !== lead.id)] as member (member.id)}
            {@const memberStep = stepOf(member)}
            {@const memberOff = !providerEnabled(member)}
            <div class="member" class:off={memberOff} data-testid="provider-member" data-provider-id={member.id} data-step={memberStep} data-enabled={memberOff ? 'false' : 'true'}>
              <div class="member-line">
                <ProviderIcon providerId={member.id} size={16} />
                <span class="who">
                  <span class="member-name">{member.name}{@render providerBadges(member)}{@render replacementTip(member)}</span>
                  <span class="state" data-testid="provider-state">
                    <span class="dot" class:ok={!memberOff && memberStep === 'ready'} class:live={!memberOff && (memberStep === 'installing' || memberStep === 'signing-in')}></span>
                    <span class="ui-label">{stateText(member, memberStep)}</span>
                  </span>
                </span>
                {#if memberOff}{@render enabledSwitch(member)}{/if}
              </div>
              {@render memberBody(member)}
            </div>
          {/each}
        {:else}
          {@render memberBody(lead)}
        {/if}
      </div>
    {/if}
  </section>
{/snippet}

<div class="page" data-testid="accounts-page">

  {#if groups.connected.length > 0}
    <SettingsSection class="flush list" testid="providers-connected">
      {#each groups.connected as row (row.id)}{@render providerRow(row)}{/each}
    </SettingsSection>
  {/if}

  {#if groups.rest.length > 0}
    <SettingsSection class="list" testid="providers-add"
      title={groups.connected.length > 0 ? strings.providerSettings.addHeading : undefined}>
      {#each groups.rest as row (row.id)}{@render providerRow(row)}{/each}
    </SettingsSection>
  {/if}

  {#if groups.off.length > 0}
    <SettingsSection class="list" testid="providers-off" title={strings.providerSettings.offHeading} info={strings.providerSettings.enableHint}>
      {#each groups.off as row (row.id)}{@render providerRow(row)}{/each}
    </SettingsSection>
  {/if}
  {#if store.owner}<LocalAcpCard {store} />{/if}
  {#if store.owner}<HarnessUpdatesCard {store} />{/if}
  {#if store.owner}<SubscriptionProxySettings {store} id="settings-{GATEWAY_SECTION}" />{/if}
  <!-- What agents sign in with beyond a provider: the keys they ask for in a card.
       The browser's logins have their own entry (BrowserPage.svelte). -->
  <SecretsCard {store} />
</div>

<style>
  /* The blur is the shared `.private-email` (controls.css); here it is a button that keeps the address shown. */
  .private-email { position: relative; display: inline-block; height: auto; padding: 0; border: 0; background: transparent; color: inherit; font: inherit; text-align: left; cursor: pointer; overflow-wrap: anywhere; }
  .rename { flex-wrap: wrap; }
  .page > :global(.card.list:not(.flush)) { padding: 0; }
  .provider { padding: 14px var(--settings-padding); display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; container-type: inline-size; scroll-margin-top: 68px; }
  .provider:first-of-type { border-top-left-radius: inherit; border-top-right-radius: inherit; }
  .provider:last-child { border-bottom-left-radius: inherit; border-bottom-right-radius: inherit; }
  .provider.expanded { background: var(--color-surface-2); }
  .provider.expanded .name { font-size: var(--text-lg); letter-spacing: -.03em; }
  .provider .line { min-height: 42px; }
  .provider.off .summary, .provider.off .summary :global(*), .member.off .member-line .who, .member.off .member-line .who :global(*), .member.off .account, .member.off .account :global(*) { color: var(--color-subtle); }
  .name, .member-name { display: inline-flex; align-items: center; gap: 8px; min-width: 0; }
  .badge { padding: 1px 7px; border-radius: var(--radius-sm); background: var(--color-surface-3); color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 600; white-space: nowrap; }

  .line, .account-line, .member-line { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .who { flex: 1; min-width: 0; display: grid; gap: 2px; text-align: left; }
  .name { font-size: var(--text-md); font-weight: 600; color: var(--color-foreground); }
  h3 { margin: 0; font-size: var(--text-md); font-weight: 600; color: var(--color-foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }


  .summary {
    flex: 1;
    min-width: 0;
    height: auto;
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 10px;
    margin: -6px 0 -6px -8px;
    padding: 6px 8px;
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    box-shadow: none;
    font-weight: normal;
    /* A button keeps its words on one line; this one's need line wraps like the rows without a fold. */
    white-space: normal;
  }
  button.summary:hover { background: var(--color-hover); }
  .summary:active:not(:disabled) { transform: none; }
  .needs { font-size: var(--text-xs); color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  .state { margin: 0; display: flex; align-items: center; gap: 6px; font-size: var(--text-sm); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
  .bad { color: var(--color-danger); }
  .hint { margin: 0; font-size: var(--text-sm); color: var(--color-muted-foreground); }

  /* Hue is for status only: green once an account is signed in, the accent while Boite works. */
  .dot { width: 6px; height: 6px; flex: none; border-radius: 50%; background: var(--color-subtle); }
  .dot.ok { background: var(--color-success); }
  .dot.live { background: var(--color-accent); }

  .guide { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .guide p { flex-basis: 100%; }
  .track { height: 2px; border-radius: 999px; background: var(--color-surface-3); overflow: hidden; }
  .bar { display: block; height: 100%; background: var(--color-foreground); transition: width var(--dur-2) var(--ease-out-quint); }
  /* Checking and unpacking give no byte count, so the bar sits full and pale. */
  .bar.indeterminate { width: 100% !important; opacity: 0.4; }

  .login { display: grid; gap: 8px; padding: 12px; border-radius: var(--radius-md); background: var(--color-surface-2); animation: rise var(--dur-3) var(--ease-out-quint); }
  /* The terminal's own height: a menu of a dozen lines fits without a scroll. */
  .screen { height: 280px; min-width: 0; border-radius: var(--radius-sm); overflow: hidden; }
  .output { margin: 0; font-family: var(--font-mono); font-size: var(--text-sm); color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  .code { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .code input { flex: 1; min-width: 0; max-width: 360px; }

  .details { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding: 4px 0 6px; }
  .section-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px; min-height: var(--control-sm); margin-top: 8px; }
  .section-head strong { font-size: var(--text-md); }
  .section-label, .connected { display: inline-flex; align-items: center; gap: 5px; }
  .connected { color: var(--color-success); font-size: var(--text-sm); }
  .account { display: grid; gap: 6px; padding-block: 10px; }
  .account + .account { border-top: 1px solid var(--color-border); }
  .account .who { justify-items: start; grid-template-columns: minmax(0, 1fr); }
  .account h3, .private-email { max-width: 100%; }
  .account .private-email { color: var(--color-muted-foreground); font-size: var(--text-sm); white-space: normal; }
  .avatar { display: grid; place-items: center; width: 40px; height: 40px; border-radius: var(--radius-lg); background: var(--color-surface-3); }
  .work { background: var(--color-accent-soft); }
  .advanced summary { display: flex; align-items: center; gap: 7px; cursor: pointer; min-height: var(--control); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .advanced[open] > summary[data-testid=saved-accounts] :global(svg) { transform: rotate(90deg); }
  .advanced summary:hover { color: var(--color-foreground); }
  .advanced summary::-webkit-details-marker { display: none; }
  .advanced[open] { display: grid; gap: 10px; }
  .facts { display: grid; gap: 6px; margin: 0; }
  .fact { display: grid; grid-template-columns: 96px 1fr; gap: 12px; align-items: baseline; font-size: var(--text-sm); }
  dt { color: var(--color-subtle); }
  dd { margin: 0; min-width: 0; color: var(--color-muted-foreground); }
  dd code { font-size: var(--text-xs); overflow-wrap: anywhere; }
  .managed { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }

  /* One block per way in to a family: its name and state, then what it holds. */
  .member { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding-bottom: 12px; }
  .member + .member { padding-top: 14px; border-top: 1px solid var(--color-border); }
  .member-line { gap: 10px; }
  .member-name { font-size: var(--text-sm); font-weight: 600; color: var(--color-foreground); }

  /* The composer's own picker and effort chip, locked to the provider of this row. */
  .default-model { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .pending-effort { color: var(--color-muted-foreground); font-size: var(--text-sm); text-transform: capitalize; padding: 2px 8px; border: 1px solid var(--color-border); border-radius: var(--radius-sm); }


  @container (max-width: 540px) {
    .line, .member-line { flex-wrap: wrap; gap: 8px; }
    .line .summary { flex: 1 1 150px; flex-wrap: wrap; }
    .line .summary .who { flex-basis: 90px; }
    .account-line { gap: 6px; }
    .account-line .avatar { width: 30px; height: 30px; }
    .fact { grid-template-columns: 1fr; gap: 2px; }
  }
  @container (max-width: 400px) {
    .provider[data-step="gateway"].expanded .line .summary { flex-basis: 100%; }
  }
  @container (max-width: 340px) {
    .account-line .avatar { display: none; }
    .line .summary:has(.state) { display: grid; grid-template-columns: auto 1fr auto; gap: 4px 10px; }
    .line .summary .state { grid-area: 2 / 2; }
    .line .summary :global(.fold-caret) { grid-area: 1 / 3 / 3; }
  }
</style>
