<script lang="ts">
  import { ExternalLink, RefreshCw, Terminal } from '@lucide/svelte';
  import { providerEnabled, type Account, type ProviderSummary } from '@boite/contracts';
  import { bytes } from '../lib/format';
  import { keptText } from '../lib/kept-words';
  import { fill, strings } from '../lib/strings';
  import { nextAccountLabel, type SetupStep } from '../lib/provider-setup';
  import type { Store } from '../lib/store.svelte';
  import ConnectionArt from './ConnectionArt.svelte';
  import ProviderLogo from './ProviderLogo.svelte';

  let { store, provider, step, busy, start, linked, dialog = false, allowLocal = true }: {
    store: Store; provider: ProviderSummary; step: SetupStep; busy: boolean;
    start: () => void; linked: (account: Account) => void; dialog?: boolean; allowLocal?: boolean;
  } = $props();

  let copy = $derived(strings.providerSettings);
  let agy = $derived(provider.id === 'antigravity');
  let terminal = $derived(!!provider.login && provider.login.kind === 'terminal');
  let install = $derived(store.installOf(provider.id));
  let gateway = $derived(store.gatewayOf(provider.id));
  let installOnly = $derived((step === 'install' || step === 'repair') && (provider.signInOptional || (!provider.login && !agy)));
  let local = $derived(allowLocal && store.owner && providerEnabled(provider) && !gateway
    && (agy || (provider.available && !provider.alwaysIsolated))
    && !store.accountsOf(provider.id).some(account => account.isolationDir === null));
  let adding = $state(false);
  let path = $state('');
  let error = $state('');
  let blocked = $derived(busy || adding || !providerEnabled(provider) || !store.owner);

  function actionLabel() {
    if (step === 'manual') return copy.refresh;
    if (step === 'repair') return strings.install.repair;
    if (step === 'install' && (gateway || installOnly)) return strings.install.action;
    if (agy) return copy.google;
    if (step === 'install') return copy.installLogin;
    return terminal ? copy.openTerminal : strings.accounts.login;
  }

  function guidance() {
    if (step === 'repair') return copy.step.repair;
    if (gateway) {
      if (step === 'manual') return fill(strings.connect.manual, { provider: provider.name });
      if (install?.state === 'absent') return fill(strings.install.absent, { size: bytes(install.archiveBytes) });
      return copy.step[step];
    }
    if (step === 'manual') return copy.personalManual;
    if (installOnly) return provider.signInOptional ? fill(copy.freeHint, { provider: provider.name }) : copy.step[step];
    if (agy) return copy.personalHint;
    if (provider.login && provider.login.kind === 'device') return copy.deviceGuide;
    if (terminal) return provider.protocol === 'pi' ? strings.accounts.piTerminalHint : copy.needs[provider.id] ?? strings.accounts.terminalHint;
    return copy.browserHint;
  }

  async function attach(open: boolean) {
    if (blocked || !local) return;
    adding = true;
    try {
      const account = await store.addAccount(agy
        ? { providerId: provider.id, label: copy.cliAccount, antigravityCli: path.trim() || 'agy' }
        : { providerId: provider.id, label: nextAccountLabel(provider, store.accountsOf(provider.id)), useDefaultLocation: true },
        message => { error = message; });
      if (!account) return;
      if (open) store.showLoginTerminal(account.id);
      linked(account);
    } finally { adding = false; }
  }
</script>

<div class="methods" data-testid="provider-methods">
  <div class="cards">
    <article>
      {#if gateway}
        <h3>{provider.name} {fill(strings.subscriptionProxy.via, { name: gateway.name })}</h3>
      {:else if installOnly}
        <h3>{fill(step === 'repair' ? strings.connect.repair : strings.connect.install, { provider: provider.name })}</h3>
      {:else}
        <ConnectionArt {terminal} />
        <h3>{agy ? copy.personal : terminal ? copy.terminal : fill(copy.browser, { provider: provider.name })}</h3>
      {/if}
      <p>{guidance()}
        {#if !gateway && step === 'install' && install?.state === 'absent'}
          {fill(installOnly ? strings.connect.installNote : copy.managedHint, { size: bytes(install.archiveBytes) })}
        {/if}
      </p>
      {#if install?.state === 'failed' && step === 'install'}<p role="alert">{keptText(install.message)}</p>{/if}
      <button class:primary={!agy || !local} disabled={blocked}
        data-testid={step === 'manual' ? (dialog ? 'connect-check' : 'providers-refresh')
          : step === 'install' ? (dialog ? 'connect-install' : 'install-start')
          : step === 'repair' ? 'install-repair' : (dialog ? 'connect-sign-in' : 'provider-sign-in')}
        onclick={start}>
        {#if step === 'manual'}<RefreshCw size={16} />
        {:else if !gateway && !installOnly && terminal}<Terminal size={17} />
        {:else if !gateway && agy}<ExternalLink size={16} />
        {:else}<ProviderLogo providerId={provider.id} />{/if}
        <span>{actionLabel()}</span>
      </button>
    </article>
    {#if local}
      <article>
        <ConnectionArt terminal work={agy} />
        <h3>{agy ? copy.enterprise : copy.local}</h3>
        <p>{agy ? copy.enterpriseHint : fill(copy.localHint, { provider: provider.name })}</p>
        {#if error}
          <p role="alert">{error}</p>
          {#if agy}
            <p>{copy.setupCli}</p>
            <input data-testid="antigravity-path" aria-label={copy.agyPath} placeholder={copy.agyPath}
              bind:value={path} spellcheck="false" autocapitalize="off" autocomplete="off" />
          {/if}
        {/if}
        <button class:primary={agy} disabled={blocked} data-testid={agy ? 'antigravity-cli' : 'account-use-cli'} onclick={() => void attach(agy)}>
          <Terminal size={17} /><span>{agy ? copy.workLogin : copy.useCli}</span>
        </button>
      </article>
    {/if}
  </div>
  {#if agy && local}
    <button class="quiet small reuse" disabled={blocked} data-testid="antigravity-reuse" onclick={() => void attach(false)}>{copy.linkOnly}</button>
  {/if}
</div>

<style>
  .methods { width: 100%; display: grid; gap: 8px; container-type: inline-size; }
  .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 268px), 1fr)); gap: 14px; }
  article {
    min-width: 0; display: flex; flex-direction: column; gap: 10px;
    padding: clamp(16px, 3.4cqi, 26px); background: var(--color-surface);
    border: 1px solid var(--color-border); border-radius: var(--radius-xl);
  }
  h3 { margin: 0; font-size: var(--text-lg); font-weight: 650; letter-spacing: -.035em; overflow-wrap: anywhere; }
  p { margin: 0; font-size: var(--text-sm); line-height: 1.5; color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  [role=alert] { color: var(--color-danger); }
  input { min-width: 0; width: 100%; }
  article button { margin-top: auto; min-height: 44px; }
  article p:last-of-type { margin-bottom: 10px; }
  button { height: auto; white-space: normal; gap: 8px; padding-block: 8px; }
  .reuse { justify-self: end; color: var(--color-muted-foreground); text-decoration: underline; }
  @container (max-width: 560px) { article p:last-of-type { margin-bottom: 2px; } }
</style>
