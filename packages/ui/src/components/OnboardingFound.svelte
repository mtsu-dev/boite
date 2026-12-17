<script lang="ts">
  import { Check, ChevronRight } from '@lucide/svelte';
  import type { Account, ProviderSummary } from '@boite/contracts';
  import { freeOnly } from '../lib/provider-setup';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import PrivateText from './PrivateText.svelte';
  import ProviderLogo from './ProviderLogo.svelte';

  /**
   * What the core found here, under the tour's scenes, which stay made up: one
   * row per agent that is installed or has an account, signed in first. An
   * agent needing a login opens Settings, Providers. Free models need no login.
   */
  let { store }: { store: Store } = $props();

  const ROWS = 4;
  type Found = { provider: ProviderSummary; account: Account | null; state: 'signed-in' | 'ready' | 'signed-out' };
  /** The signed-in account to name: the agent's own login first, then any other. */
  function signedIn(accounts: Account[]): Account | null {
    const ok = accounts.filter(account => account.status === 'ok');
    return ok.find(account => account.isolationDir === null && account.identity) ?? ok.find(account => account.identity) ?? ok[0] ?? null;
  }
  const found = $derived.by(() => {
    const rows: Found[] = [];
    for (const provider of store.offeredProviders) {
      const accounts = store.accountsOf(provider.id);
      if (!provider.available && accounts.length === 0) continue;
      const account = signedIn(accounts);
      const state = account ? 'signed-in' : provider.available && freeOnly(provider, accounts) ? 'ready' : 'signed-out';
      rows.push({ provider, account, state });
    }
    return ['signed-in', 'ready', 'signed-out'].flatMap(state => rows.filter(row => row.state === state));
  });
  const shown = $derived(found.slice(0, ROWS));
  const more = $derived(found.length - shown.length);
  /** The Providers page asks the owner's rights; elsewhere the rows only say what they found. */
  const open = $derived(store.owner ? () => store.showSettings('accounts') : null);
</script>

{#if store.connection === 'ready'}
  <section class="found" aria-labelledby="onboarding-found-title" data-testid="onboarding-found">
    <div class="heading">
      <h2 id="onboarding-found-title" class="ui-label">{strings.onboarding.found.title}</h2>
      {#if more > 0}
        {#if open}<button type="button" class="ghost more" title={strings.onboarding.found.open} data-testid="onboarding-found-more" onclick={open}><span class="ui-label">{fill(strings.onboarding.found.more, { count: String(more) })}</span></button>
        {:else}<p class="more" data-testid="onboarding-found-more"><span class="ui-label">{fill(strings.onboarding.found.more, { count: String(more) })}</span></p>{/if}
      {/if}
    </div>
    {#if found.length === 0}
      {#if open}
        <button type="button" class="ghost row" title={strings.onboarding.found.open} data-testid="onboarding-found-none" onclick={open}>
          <span class="name ui-label">{strings.onboarding.found.none}</span><ChevronRight size={14} aria-hidden="true" />
        </button>
      {:else}<p class="row" data-testid="onboarding-found-none"><span class="name ui-label">{strings.onboarding.found.none}</span></p>{/if}
    {:else}
      <ul>
        {#each shown as row (row.provider.id)}
          <li data-testid="onboarding-found-row" data-provider={row.provider.id} data-state={row.state}>
            {#if row.state !== 'signed-out'}
              <div class="row">
                <ProviderLogo providerId={row.provider.id} size={16} />
                <span class="name ui-label">{row.provider.name}</span>
                <span class="state on">
                  <Check size={13} aria-hidden="true" />
                  {#if row.state === 'ready'}<span class="ui-label">{strings.providerSettings.step.ready}</span>
                  {:else if row.account?.identity}<span class="who" data-testid="onboarding-found-identity"><PrivateText text={row.account.identity} /></span>
                  {:else}<span class="ui-label">{strings.onboarding.found.signedIn}</span>{/if}
                </span>
              </div>
            {:else if open}
              <button type="button" class="ghost row" title={strings.onboarding.found.open} onclick={open}>
                <ProviderLogo providerId={row.provider.id} size={16} />
                <span class="name ui-label">{row.provider.name}</span>
                <span class="state ui-label">{strings.onboarding.found.signedOut}</span><ChevronRight size={14} aria-hidden="true" />
              </button>
            {:else}
              <div class="row"><ProviderLogo providerId={row.provider.id} size={16} /><span class="name ui-label">{row.provider.name}</span><span class="state ui-label">{strings.onboarding.found.signedOut}</span></div>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

<style>
  .found { margin-top: var(--space-2); }
  .heading { display: flex; align-items: center; justify-content: space-between; }
  h2 { margin: 0; font-size: var(--text-sm); font-weight: 500; color: var(--color-muted-foreground); }
  ul { list-style: none; margin: 0; padding: 0; }
  p { margin: 0; }
  .row { display: flex; align-items: center; gap: var(--space-2); width: 100%; min-height: var(--space-6); padding: 0 var(--space-1); border-radius: var(--radius-md); font-size: var(--text-sm); text-align: left; color: var(--color-foreground); }
  button.row { height: auto; justify-content: flex-start; font-weight: inherit; }
  .row :global(svg) { flex: none; }
  .name { flex: none; }
  .state { display: inline-flex; align-items: center; gap: 4px; min-width: 0; margin-left: auto; color: var(--color-muted-foreground); }
  .state.on :global(svg) { color: var(--color-success); }
  .who { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .more { height: auto; min-height: var(--space-6); padding: 0 var(--space-1); font-size: var(--text-sm); color: var(--color-muted-foreground); }
</style>
