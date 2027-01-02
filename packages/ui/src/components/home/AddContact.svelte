<script lang="ts">
  import { markFeature } from '@boite/contracts';
  import { lockedBy } from '../../lib/policy';
  import { onDestroy, tick, untrack } from 'svelte';
  import { Check, ChevronLeft, ChevronRight, Copy, ExternalLink, Globe, Link2, Share2, TriangleAlert, UserPlus, Wifi } from '@lucide/svelte';
  import { inviteShare, readInvite } from '../../lib/contact-link';
  import { type ContactsView, type InviteReach } from '../../lib/contacts.svelte';
  import { copyText } from '../../lib/clipboard';
  import { clockTime } from '../../lib/format';
  import { fill, strings } from '../../lib/strings';
  import InfoTip from '../InfoTip.svelte';
  import PolicyLock from '../PolicyLock.svelte';
  import Spinner from '../Spinner.svelte';
  import FingerprintWords from './FingerprintWords.svelte';

  /**
   * The two ways a contact starts, as two Settings rows. Invite is one button
   * that opens a guide under the row: where the person is. Already on the
   * owner's Tailscale comes first and is recommended (the link alone, private);
   * on the same Wi-Fi or wired network makes a local network link (private,
   * no Tailscale, offered by a core that knows it); Elsewhere asks who has
   * Tailscale. Both: the link also shares this machine with their tailscale.com
   * tailnet. Only the owner: the link names this machine's contact routes on
   * Tailscale Funnel. Only them, or a tailnet outside tailscale.com
   * (Headscale): they invite. A share or Funnel waits for the owner's explicit
   * yes, never made by a choice alone. The link is copied once made; its
   * expiry and how the share went show under the row, and for Funnel whether
   * the internet reaches this machine yet. Join takes the link another owner
   * sent and then shows the eight words to compare with them. A link that
   * shares the inviter through Tailscale, pasted where no API key can accept
   * it, first offers the share to accept by hand.
   */
  let { view }: { view: ContactsView } = $props();
  /** The admin policy turns contacts off: no invitation and no joining from this machine. */
  const locked = $derived(lockedBy(view.store.policy, 'network.contacts') !== null);
  const labels = $derived(strings.contacts);
  const guided = $derived(strings.contactInvite);
  const ADMIN = 'https://login.tailscale.com/admin/machines';
  const TAILSCALE_DOWNLOAD = 'https://tailscale.com/download';

  let linkField = $state<HTMLInputElement>();
  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(timer));
  async function copy() {
    if (!view.invite || !(await copyText(view.invite.link, linkField))) return;
    copied = true;
    clearTimeout(timer);
    timer = setTimeout(() => { copied = false; }, 1500);
  }
  /** The guide under Invite: closed, where the person is, or who has Tailscale when they are elsewhere. */
  let guide = $state<'where' | 'elsewhere' | null>(null);
  $effect(() => {
    const current = view;
    current.inviting = guide !== null;
    return () => { current.inviting = false; };
  });
  /** Who has Tailscale, for someone elsewhere: the one who has it invites. */
  let who = $state<'both' | 'me' | 'them' | null>(null);
  /** The owner's explicit yes to a share of this machine or to Funnel: a choice alone never makes either. */
  let agreed = $state(false);
  function step(next: typeof guide) {
    guide = next;
    who = null;
    agreed = false;
  }
  /** The kind of invitation being made: its button turns while Tailscale answers, which takes seconds. */
  let making = $state<InviteReach | null>(null);
  async function invite(reach: InviteReach) {
    making = reach;
    // A failed call leaves the last link shown, made for another kind of invitee: never copied in its place.
    const made = await view.createInvite(reach).finally(() => { making = null; });
    if (!made) return;
    step(null);
    await tick();
    await copy();
  }
  const busy = $derived(view.isBusy('invite') || locked);
  // Off any tailnet, this machine can neither be reached on one nor share or publish itself through Tailscale.
  const onTailnet = $derived(typeof view.state?.tailscale.fqdn === 'string');
  // A core that knows local network invitations says where one would lead, or why none can be made.
  const lan = $derived(view.state?.lan);
  // A new invitation is not the one just copied.
  $effect(() => { void view.invite; untrack(() => { copied = false; }); });

  // Only tailscale.com shares a machine between tailnets or opens Funnel.
  const selfHosted = $derived.by(() => {
    const fqdn = view.state?.tailscale.fqdn;
    return typeof fqdn === 'string' && !fqdn.endsWith('.ts.net');
  });
  const funnel = $derived(view.state?.funnel ?? null);
  // Funnel moved to another port since the link was made: the guest would dial the old one.
  const moved = $derived.by(() => {
    const origin = view.invite ? readInvite(view.invite.link)?.u : null;
    return funnel !== null && typeof origin === 'string' && origin !== funnel.url;
  });

  let pasted = $state('');
  const shareStep = $derived(view.state?.tailscale.apiKey === true ? null : inviteShare(pasted));
  async function join() {
    const link = pasted.trim();
    if (!link) return;
    if (await view.join(link)) pasted = '';
  }
  markFeature('boite-feature:contacts');
</script>

<div class="switch-row invite-row">
  <span class="text">
    <span class="ui-label-box"><span class="ui-label">{labels.invite.title}</span><InfoTip topic={labels.invite.title} text={labels.invite.tip} /><PolicyLock store={view.store} keys={['network.contacts']} /></span>
    <span class="hint">{guided.startTip}</span>
    {#if (view.state?.invitations ?? 0) > 0}
      <span class="open hint" data-testid="contact-invites-open">
        {fill(labels.invite.open, { count: String(view.state?.invitations) })}
        <button type="button" class="ghost small danger" title={labels.invite.cancelTip} disabled={view.isBusy('cancel-invites')}
          onclick={() => void view.cancelInvites()} data-testid="contact-invites-cancel">{labels.invite.cancel}</button>
      </span>
    {/if}
  </span>
  <button type="button" class="primary start" aria-expanded={guide !== null} aria-controls="contact-invite-guide" disabled={busy}
    onclick={() => step(guide === null ? 'where' : null)} data-testid="contact-invite-start">
    <UserPlus size={14} /><span class="ui-label">{guided.start}</span>
  </button>
</div>
{#if guide !== null}
  <div class="under guide" id="contact-invite-guide" data-testid="contact-invite-guide" data-step={guide}>
    {#if guide === 'where'}
      <p class="question">{guided.where}</p>
      <div class="options" role="group" aria-label={guided.where}>
        <button type="button" class="option" disabled={busy || !onTailnet} onclick={() => void invite('tailnet')} aria-busy={making === 'tailnet'} data-testid="contact-invite-tailnet">
          {#if making === 'tailnet'}<Spinner size={16} />{:else}<Link2 size={16} />{/if}
          <span class="text"><span class="name">{guided.tailnet}<span class="tag">{guided.recommended}</span></span>
          <span class="hint">{onTailnet ? guided.tailnetDetail : guided.noTailnet}</span></span>
        </button>
        <!-- An older core would ignore `lan` and share this machine instead: offered only where the core says it knows it. -->
        {#if lan !== undefined}
          <button type="button" class="option" disabled={busy || lan.blocked !== null} onclick={() => void invite('lan')} aria-busy={making === 'lan'} data-testid="contact-invite-lan" data-blocked={lan.blocked ?? undefined}>
            {#if making === 'lan'}<Spinner size={16} />{:else}<Wifi size={16} />{/if}
            <span class="text"><span class="name">{guided.lan}</span>
            <span class="hint">{lan.blocked === null ? guided.lanDetail : guided.lanBlocked[lan.blocked]}</span></span>
          </button>
        {/if}
        <button type="button" class="option" disabled={busy} onclick={() => step('elsewhere')} data-testid="contact-invite-elsewhere">
          <Globe size={16} />
          <span class="text"><span class="name">{guided.other}</span><span class="hint">{guided.otherDetail}</span></span>
          <ChevronRight size={16} class="next" />
        </button>
      </div>
    {:else}
      <div class="head">
        <button type="button" class="ghost small" disabled={busy} onclick={() => step('where')} data-testid="contact-invite-back"><ChevronLeft size={14} /><span class="ui-label">{guided.back}</span></button>
        <p class="question">{guided.who}</p>
      </div>
      <div class="options" role="radiogroup" aria-label={guided.who}>
        {#each [['both', guided.both, guided.bothDetail], ['me', guided.me, guided.meDetail], ['them', guided.them, guided.themDetail]] as const as [id, name, detail] (id)}
          <button type="button" role="radio" class="option" aria-checked={who === id} disabled={busy || (id !== 'them' && !onTailnet)}
            onclick={() => { who = id; agreed = false; }} data-testid="contact-invite-who-{id}">
            <span class="radio" aria-hidden="true"></span>
            <span class="text"><span class="name">{name}</span><span class="hint">{id !== 'them' && !onTailnet ? guided.noTailnet : detail}</span></span>
          </button>
        {/each}
      </div>
      {#if who === 'them'}
        <p class="note" data-testid="contact-invite-they-invite">{guided.theyInvite}</p>
      {:else if who !== null && selfHosted}
        <p class="note" data-testid="contact-invite-self-hosted">{labels.invite.selfHosted}</p>
      {:else if who === 'me' && view.state?.internet !== true}
        <!-- An older core reads only `share` and would share the machine instead of opening Funnel. -->
        <p class="note" data-testid="contact-invite-old">{labels.invite.internetOld}</p>
      {:else if who !== null}
        <label class="consent">
          <input type="checkbox" bind:checked={agreed} disabled={busy} data-testid="contact-invite-consent" />
          <span>{who === 'both' ? guided.shareOptIn : guided.funnelOptIn}</span>
        </label>
        {#if who === 'both'}
          <button type="button" class="primary make" disabled={busy || !agreed} title={labels.invite.createTip} onclick={() => void invite('share')} aria-busy={making === 'share'} data-testid="contact-invite-create">
            {#if making === 'share'}<Spinner size={14} />{:else}<Share2 size={14} />{/if}<span class="ui-label">{guided.shareMake}</span>
          </button>
        {:else}
          <button type="button" class="primary make" disabled={busy || !agreed} title={labels.invite.internetTip} onclick={() => void invite('internet')} aria-busy={making === 'internet'} data-testid="contact-invite-internet">
            {#if making === 'internet'}<Spinner size={14} />{:else}<Globe size={14} />{/if}<span class="ui-label">{guided.funnelMake}</span>
          </button>
        {/if}
      {:else}
        <p class="hint neither" data-testid="contact-invite-neither">{guided.neither}
          <!-- Without Tailscale here, where to get it: never installed or started by Boite. -->
          {#if !onTailnet}<a href={TAILSCALE_DOWNLOAD} target="_blank" rel="noreferrer" data-testid="contact-invite-download">{guided.download}<ExternalLink size={12} /></a>{/if}
        </p>
      {/if}
    {/if}
  </div>
{/if}
{#if view.invite}
  {@const made = view.invite}
  <div class="under" data-testid="contact-invite">
    <div class="line">
      <input class="mono link" bind:this={linkField} readonly spellcheck="false" autocomplete="off" aria-label={labels.invite.link} value={made.link}
        onfocus={event => event.currentTarget.select()} data-testid="contact-invite-link" />
      <button type="button" onclick={() => void copy()} data-testid="contact-invite-copy">
        {#if copied}<Check size={14} /><span class="ui-label">{labels.invite.copied}</span>{:else}<Copy size={14} /><span class="ui-label">{labels.invite.copy}</span>{/if}
      </button>
    </div>
    <p class="hint">
      {fill(labels.invite.expires, { time: clockTime(made.expiresAt) })}
      {#if made.share.status === 'created'}
        · <a class="share ok" href={made.share.url} target="_blank" rel="noreferrer" data-testid="contact-invite-share" data-status="created"><Check size={12} strokeWidth={2.25} />{labels.invite.shared}</a>
      {:else if made.via === 'internet'}
        · <span data-testid="contact-invite-share" data-status="funnel">{labels.invite.funnel}</span>
      {:else if made.via === 'lan'}
        · <span data-testid="contact-invite-share" data-status="lan">{guided.lanMade}</span>
      {:else if made.share.status === 'none'}
        · <span data-testid="contact-invite-share" data-status="none">{labels.invite.noShare}</span>
      {/if}
    </p>
    {#if made.share.status === 'manual'}
      <p class="manual" data-testid="contact-invite-share" data-status="manual">
        <TriangleAlert size={14} strokeWidth={2} /><span><strong>{labels.invite.manual}</strong> {made.share.reason}
        <a href={ADMIN} target="_blank" rel="noreferrer">{labels.invite.openConsole}<ExternalLink size={12} /></a></span>
      </p>
    {/if}
    <!-- Whether a request from the internet reaches this machine yet, checked by the core while Funnel is up. -->
    {#if made.via === 'internet' && funnel}
      {#if moved}
        <p class="manual" data-testid="contact-invite-reach" data-status="moved">
          <TriangleAlert size={14} strokeWidth={2} /><span><strong>{labels.invite.reach.wait}</strong> {labels.invite.reach.moved}</span>
        </p>
      {:else if funnel.status === 'ready'}
        <p class="hint reach ok" data-testid="contact-invite-reach" data-status="ready"><Check size={12} strokeWidth={2.25} />{labels.invite.reach.ready}</p>
      {:else if funnel.status === 'checking' || funnel.status === 'unknown'}
        <p class="hint" data-testid="contact-invite-reach" data-status={funnel.status}>
          {funnel.status === 'unknown' ? labels.invite.reach.unknown : funnel.repaired ? labels.invite.reach.repaired : labels.invite.reach.checking}
        </p>
      {:else}
        <p class="manual" data-testid="contact-invite-reach" data-status={funnel.status}>
          <TriangleAlert size={14} strokeWidth={2} /><span><strong>{labels.invite.reach.wait}</strong>
          {funnel.status === 'unreachable' ? labels.invite.reach.unreachable : funnel.repaired ? labels.invite.reach.stillUnpublished : labels.invite.reach.unpublished}</span>
        </p>
      {/if}
    {/if}
  </div>
{/if}

<div class="switch-row join-row">
  <span class="text">
    <span class="ui-label-box"><span class="ui-label">{labels.join.title}</span><PolicyLock store={view.store} keys={['network.contacts']} /></span>
    <span class="hint">{labels.join.tip}</span>
  </span>
  {#if !view.joined}
    <form class="join" onsubmit={event => { event.preventDefault(); void join(); }}>
      <input class="mono" bind:value={pasted} placeholder={labels.join.placeholder} aria-label={labels.join.label} spellcheck="false" autocomplete="off" data-testid="contact-join-link" />
      <button type="submit" class="primary" disabled={!pasted.trim() || view.isBusy('join') || locked} data-testid="contact-join">
        <span class="ui-label">{view.isBusy('join') ? labels.join.joining : labels.join.submit}</span>
      </button>
    </form>
  {/if}
</div>
{#if view.joined}
  {@const joined = view.joined}
  <div class="under" data-testid="contact-joined">
    <p class="compare ui-label-box"><span class="ui-label">{fill(labels.join.compare, { name: joined.name })}</span><InfoTip topic={labels.words} text={labels.join.compareTip} /></p>
    <FingerprintWords fingerprint={joined.fingerprint} testid="contact-joined-words" />
    <button type="button" class="small done" onclick={() => { view.joined = null; }} data-testid="contact-joined-done">{labels.join.done}</button>
  </div>
{:else if view.joinWaiting}
  <p class="under step waiting" data-testid="contact-join-waiting">
    <span class="hint">{fill(labels.join.waiting, { time: clockTime(view.joinWaiting.until) })}</span>
    <button type="button" class="ghost small" onclick={() => view.stopJoin()} data-testid="contact-join-stop">{labels.join.stop}</button>
  </p>
{:else if shareStep}
  <!-- Stays while the link does, so it is still there after a join that could not reach the inviter. -->
  <p class="under step ui-label-box">
    <a class="manual-step" href={shareStep} target="_blank" rel="noreferrer" data-testid="contact-join-share">{labels.join.acceptShare}</a>
    <InfoTip topic={labels.join.acceptShare} text={labels.join.acceptShareTip} />
  </p>
{/if}

<style>
  /* What a row made sits under it, before the next row's rule. */
  .under { display: grid; gap: 8px; padding-bottom: 16px; min-width: 0; animation: rise var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  .join-row { border-top: 1px solid var(--color-border); }
  .start { flex: none; }
  /* The guide: one question at a time, each answer a row with what it means under its name. */
  .guide { gap: 10px; }
  .question { margin: 0; font-weight: 600; }
  .head { display: flex; align-items: center; gap: 8px; }
  .options { display: grid; gap: 6px; }
  .option { justify-content: flex-start; align-items: flex-start; gap: 10px; height: auto; min-height: var(--row); padding: 10px 12px; text-align: left; white-space: normal; }
  .option > :global(svg) { flex: none; margin-top: 2px; color: var(--color-muted-foreground); }
  .option > :global(svg.next) { margin-left: auto; align-self: center; }
  .option .text { display: grid; gap: 2px; min-width: 0; }
  .option .name { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
  .option[aria-checked='true'] { border-color: var(--color-foreground); }
  .tag { padding: 1px 6px; border-radius: var(--radius-full); background: var(--color-accent-soft); color: var(--color-accent-ink); font-size: var(--text-xs); }
  .radio { flex: none; width: 16px; height: 16px; margin-top: 2px; border-radius: 50%; border: 1.5px solid var(--color-edge); transition: border-color var(--dur-2) var(--ease-out-quint), border-width var(--dur-2) var(--ease-out-quint); }
  .option[aria-checked='true'] .radio { border: 5px solid var(--color-foreground); }
  .consent { display: flex; align-items: flex-start; gap: 8px; font-size: var(--text-sm); }
  .consent input { flex: none; margin-top: 2px; }
  .neither a { display: inline-flex; align-items: center; gap: 4px; color: var(--color-foreground); }
  .note { margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .make { justify-self: start; }
  .line { display: flex; gap: 8px; min-width: 0; }
  .link { flex: 1; min-width: 0; font-size: var(--text-xs); }
  .hint { margin: 0; }
  .open { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; }
  .share { display: inline-flex; align-items: center; gap: 4px; color: var(--color-success); text-decoration: none; }
  .reach.ok { display: flex; align-items: center; gap: 4px; color: var(--color-success); }
  .waiting { flex-wrap: wrap; gap: 4px 8px; }
  .manual { display: flex; gap: 8px; margin: 0; padding: 10px 12px; border: 1px solid color-mix(in oklch, var(--color-live) 35%, transparent); border-radius: var(--radius-md); background: color-mix(in oklch, var(--color-live) 10%, transparent); color: var(--color-muted-foreground); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .manual :global(svg) { flex: none; margin-top: 2px; color: var(--color-live); }
  .manual strong { color: var(--color-foreground); font-weight: 600; }
  .manual a { display: inline-flex; align-items: center; gap: 4px; color: var(--color-foreground); }
  /* A narrow page puts the field under its label rather than squeezing the label to a word a line. */
  :global(.settings .page) .join-row { flex-wrap: wrap; row-gap: 8px; }
  :global(.settings .page) .join-row .text { flex: 1 1 240px; }
  .join { display: flex; flex: 1 1 280px; max-width: 360px; gap: 8px; min-width: 0; }
  .join input { flex: 1; min-width: 0; font-size: var(--text-sm); }
  .step { display: flex; align-items: center; gap: 4px; margin: 0; }
  .manual-step { color: var(--color-live-text); font-size: var(--text-sm); font-weight: 500; }
  .compare { display: flex; align-items: center; gap: 4px; margin: 0; font-weight: 600; }
  .done { justify-self: start; }
  @media (prefers-reduced-motion: reduce) { .under { animation: none; } }
  :global(html[data-motion='reduced']) .under { animation: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    :global(.settings .page) .switch-row { flex-direction: column; align-items: stretch; gap: 12px; }
    :global(.settings .page) .join-row .text { flex: none; }
    .join { flex: none; max-width: none; flex-direction: column; }
    .make { justify-self: stretch; }
    .start, .option, .make, .head button, .join button, .join input, .line button, .waiting button, .open button, .done { min-height: var(--touch-target); }
  }
</style>
