<script lang="ts">
  import { markFeature } from '@boite/contracts';
  import { CircleAlert, WifiOff } from '@lucide/svelte';
  import Notice from '../Notice.svelte';
  import { onMount } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { minuteClock } from '../../lib/clock.svelte';
  import { contactsOf, splitRequests } from '../../lib/contacts.svelte';
  import { count } from '../../lib/format';
  import { fill, strings } from '../../lib/strings';
  import { desktopShell } from '../../lib/shell-platform';
  import type { Store } from '../../lib/store.svelte';
  import InfoTip from '../InfoTip.svelte';
  import AddContact from './AddContact.svelte';
  import ContactRows from './ContactRows.svelte';
  import ContactPage from './ContactPage.svelte';
  import ContactSettings from './ContactSettings.svelte';
  import MailCard from './MailCard.svelte';
  import OperatorCard from './OperatorCard.svelte';
  import RequestCard from './RequestCard.svelte';

  /**
   * The Contacts page, in the main card beside the thread list, laid out like
   * a Settings page. A contact picked in the list shows its own page; with
   * none, the page shows the contacts themselves on a phone, which has no
   * column for them, then what waits, the two ways to add a contact, and the
   * Tailscale and model settings.
   */
  let { store }: { store: Store } = $props();
  const TAILSCALE_DOWNLOAD = 'https://tailscale.com/download';
  const labels = $derived(strings.contacts);
  const view = $derived(contactsOf(store));
  const now = $derived(minuteClock.now);
  /** The phone's header already names the page; a desktop window as narrow has no such header. */
  const headed = !desktopShell();
  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');

  const data = $derived(view.state);
  const contact = $derived(store.contact ? data?.contacts.find(entry => entry.coreId === store.contact) ?? null : null);
  const requests = $derived(data ? splitRequests(data.requests) : { pending: [], decided: [] });

  onMount(() => view.watch());
  // A reconnection is a new client: follow it and read again.
  $effect(() => { void store.client; void store.connection; view.follow(); });
  markFeature('boite-feature:contacts');
</script>

<div class="settings contacts" data-testid="home-page">
  <div class="page" class:contact-view={!!contact}>
    {#if view.error}
      <div class="banner">
        <Notice icon={CircleAlert} tone="danger" role="alert" testid="home-error" detail={view.error} ondismiss={() => { view.error = ''; }}>
          <!-- An invitation that needs Tailscale where there is none: where to get it, as Settings, System offers. -->
          {#snippet actions()}{#if view.needsTailscale}<a class="button" href={TAILSCALE_DOWNLOAD} target="_blank" rel="noreferrer" data-testid="home-get-tailscale">{strings.phone.tailscale.download}</a>{/if}{/snippet}
        </Notice>
      </div>
    {/if}
    {#if data && store.connectionShown !== 'ready'}<div class="banner"><Notice icon={WifiOff} detail={labels.stale} /></div>{/if}

    {#if !data}
      <p class="hint">{view.loadError ? labels.loadFailed : strings.app.loading}</p>
      {#if view.loadError}<p class="hint">{view.loadError}</p><button type="button" onclick={() => void view.refresh()}>{labels.retry}</button>{/if}
    {:else if contact}
      {#key view}{#key contact.coreId}<ContactPage {view} {contact} {now} />{/key}{/key}
    {:else}
      <header>
        <div class="lead" class:headed>
          <h1 class="ui-label-box"><span class="ui-label">{labels.heading}</span><InfoTip topic={labels.heading} text={labels.tip} /></h1>
          <p>{labels.intro}</p>
        </div>
      </header>

      {#if phone.current}<div class="people" data-testid="home-contacts"><ContactRows {store} adds={false} /></div>{/if}

      <section class="card" data-testid="home-add">
        <h2>{labels.add}</h2>
        <AddContact {view} />
      </section>

      <OperatorCard {view} {now} />

      {#if data.mail?.length}
        <section class="card" data-testid="home-mail">
          <h2 class="ui-label-box"><span class="ui-label">{labels.mail.title}</span><InfoTip topic={labels.mail.title} text={labels.mail.tip} /><span class="count">{fill(labels.waiting, { count: count(data.mail.length) })}</span></h2>
          {#each data.mail as letter (letter.id)}<MailCard {view} {letter} {now} />{/each}
        </section>
      {/if}

      {#if requests.pending.length || requests.decided.length}
        <section class="card" data-testid="home-requests">
          <h2 class="ui-label-box"><span class="ui-label">{labels.requests.title}</span>{#if requests.pending.length}<span class="count" data-testid="home-waiting">{fill(labels.waiting, { count: count(requests.pending.length) })}</span>{/if}</h2>
          {#each requests.pending as request (request.id)}<RequestCard {view} {request} {now} />{/each}
          {#if requests.decided.length}
            <details class="disclosure decided" data-testid="home-decided">
              <summary>{fill(labels.requests.decided, { count: count(requests.decided.length) })}</summary>
              {#each requests.decided as request (request.id)}<RequestCard {view} {request} {now} />{/each}
            </details>
          {/if}
        </section>
      {/if}

      <section class="card" data-testid="home-settings">
        <h2>{labels.settings.title}</h2>
        <ContactSettings {view} />
      </section>
    {/if}
  </div>
</div>

<style>
  .contacts { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .contacts .page { flex: 1; min-height: 0; animation: fade var(--dur-2) var(--ease-out-quint) var(--motion-lead); }
  /* A contact's page is its chat, edge to edge: it scrolls inside, never the page. */
  .contacts > .page.contact-view { display: flex; flex-direction: column; padding: 0; overflow: hidden; scrollbar-gutter: auto; }
  .contact-view > .banner { flex: none; max-width: none; margin: 12px 16px 0; }
  .contact-view > :global(.frame) { flex: 1; min-height: 0; height: auto; }
  .count { margin-left: 8px; padding: 1px 8px; border-radius: var(--radius-full); background: var(--color-surface-3); color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 600; }
  .banner { max-width: var(--settings-width); margin: 0 0 16px; }
  .decided { margin-top: 4px; }
  .people { display: flex; flex-direction: column; margin-bottom: 20px; }
  .people:empty { display: none; }
  .decided > summary { width: max-content; }
  @media (prefers-reduced-motion: reduce) { .contacts .page { animation: none; } }
  :global(html[data-motion='reduced']) .contacts .page { animation: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .contacts > .page:not(.contact-view) { padding: 20px 14px 40px; }
    .lead.headed { display: flex; flex-direction: row-reverse; justify-content: flex-end; align-items: center; }
    /* Out of sight, still the heading's name to a screen reader: what .visually-hidden does (styles/controls.css). */
    .lead.headed h1 { position: relative; margin: 0; }
    .lead.headed h1 .ui-label { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  }
</style>
