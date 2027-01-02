<script lang="ts">
  import { ChevronRight, KeyRound, LockKeyhole } from '@lucide/svelte';
  import { SECRET_DEFAULT_LIFETIME, SECRET_LIFETIMES, SECRET_MAX_BYTES, type ClientLink, type MessagePart, type SecretHeld, type SecretLifetime } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { dayClock } from '../lib/format';
  import { keepFocus, stepChoice } from '../lib/focus';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { showDecision } from '../lib/decision-tail.svelte';
  import { moreBelow } from '../lib/scroll-cue';

  /**
   * A key the agent asked for with `boite secret ask`. The value goes from this
   * field to the core's memory in one call and is dropped right after: it is
   * never drawn again, kept in a draft or handed to the composer. The agent
   * only ever gets a ref, for as long as the user picks on the card; the
   * receipt says until when and revokes it early.
   */
  let { store, threadId, part, docked = false }: {
    /** The store of the machine that owns the thread: the answer goes to its core. */
    store: Store;
    threadId: string;
    part: Extract<MessagePart, { type: 'secret_request' }>;
    docked?: boolean;
  } = $props();

  const fieldId = $props.id();
  const s = strings.secrets;

  /** What is typed, held only until Save sends it. */
  let value = $state('');
  let picked = $state<SecretLifetime>(SECRET_DEFAULT_LIFETIME);
  /** A core older than lifetimes spends a key on its first use whatever is sent: its card offers no choice and says so. */
  const lifetime = $derived<SecretLifetime>(store.secrets.secretLifetimes ? picked : 'once');
  let busy = $state(false);
  let error = $state<string | null>(null);
  /** The core takes at most 16 KiB: a longer value is marked before it leaves the card, never refused after. */
  const encoder = new TextEncoder();
  const bytes = $derived(value.length * 3 <= SECRET_MAX_BYTES ? value.length : encoder.encode(value).length);
  const tooLong = $derived(bytes > SECRET_MAX_BYTES);
  const nearLimit = $derived(bytes > SECRET_MAX_BYTES * 0.9);
  /** What a core too old to say its link in the hello answers to `secrets.list`. */
  let listed = $state<ClientLink | null>(null);
  /** Who could read a value sent from here. */
  const link = $derived(store.link ?? listed);
  let now = $state(Date.now());

  const expired = $derived(part.expiresAt !== undefined && part.expiresAt <= now);
  const open = $derived(part.status === 'pending' && !expired);
  /** No value may leave from here: the card says where to answer instead. */
  const blocked = $derived(link === 'plain');
  /** The key while this conversation still holds it; gone once used up, expired or revoked. */
  const held = $derived(part.status === 'saved' && part.ref !== null ? store.secrets.heldSecrets.find(row => row.ref === part.ref) : undefined);

  function keptText(row: SecretHeld): string {
    const name = part.name;
    if (row.lifetime === 'once') return fill(s.saved, { name });
    if (row.lifetime === 'turn') return fill(s.keptTurn, { name });
    if (row.lifetime === 'conversation' || row.expiresAt === null) return fill(s.keptConversation, { name });
    return fill(s.keptUntil, { name, time: dayClock(row.expiresAt) });
  }

  const outcome = $derived(
    part.status === 'saved' ? (held ? keptText(held) : part.lifetime === undefined || part.lifetime === 'once' ? fill(s.saved, { name: part.name }) : fill(s.erased, { name: part.name }))
      : part.status === 'declined' ? fill(s.declined, { name: part.name })
      : part.status === 'cancelled' ? fill(s.cancelled, { name: part.name })
      : fill(s.timedOut, { name: part.name })
  );

  $effect(() => {
    if (!open || blocked) value = '';
  });

  // The card stops taking an answer the moment its deadline passes, before the core says so.
  $effect(() => {
    if (part.status !== 'pending' || part.expiresAt === undefined) return;
    const left = part.expiresAt - Date.now();
    if (left <= 0) return;
    const timer = setTimeout(() => (now = Date.now()), Math.min(left + 50, 2 ** 31 - 1));
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const client = store.client;
    if (!docked || !open || store.link || !client || store.connection !== 'ready') return;
    let live = true;
    client.call('secrets.list', { threadId }).then(
      ({ encrypted }) => { if (live) listed = encrypted ? 'encrypted' : 'plain'; },
      () => { /* Older still: the answer itself says whether the link carries a value. */ }
    );
    return () => { live = false; };
  });

  async function save(): Promise<void> {
    const client = store.client;
    if (!open || blocked || busy || value.length === 0 || tooLong || !client) return;
    busy = true;
    error = null;
    const sending = client.call('secrets.answer', { threadId, requestId: part.requestId, value, ...(store.secrets.secretLifetimes ? { lifetime } : {}) });
    value = '';
    try {
      await sending;
    } catch (failure) {
      error = errorText(failure);
    } finally {
      busy = false;
    }
  }

  async function decline(): Promise<void> {
    const client = store.client;
    if (!open || busy || !client) return;
    busy = true;
    error = null;
    value = '';
    try {
      await client.call('secrets.answer', { threadId, requestId: part.requestId, declined: true });
    } catch (failure) {
      error = errorText(failure);
    } finally {
      busy = false;
    }
  }

  async function revoke(): Promise<void> {
    if (!held || busy) return;
    busy = true;
    try { await store.secrets.revokeSecret(threadId, held.ref); } finally { busy = false; }
  }

  const kib = (count: number): string => (count / 1024).toFixed(count % 1024 === 0 ? 0 : 1);

  /**
   * Keys still arriving after Send, on a slow machine, stay in the card: the field keeps the focus, read-only while
   * the value leaves, and when the card closes the focus goes to the message box's frame, which types nothing, never
   * to the terminal or the box where the rest of the value would land in clear.
   */
  let typing = false;
  function holdKeys(field: HTMLInputElement) {
    const frame = field.closest<HTMLElement>('[data-testid=composer]');
    const focus = () => { typing = true; };
    const blur = () => { typing = false; };
    field.addEventListener('focus', focus);
    field.addEventListener('blur', blur);
    return () => {
      field.removeEventListener('focus', focus);
      field.removeEventListener('blur', blur);
      // A removed field fires no blur: the focus it held fell to the page.
      if (typing && (document.activeElement === null || document.activeElement === document.body)) frame?.focus({ preventScroll: true });
    };
  }

  /** Keys and pastes in the field are the field's: no shortcut, composer or live view sees them. */
  function own(event: Event): void {
    event.stopPropagation();
  }

  function onkeydown(event: KeyboardEvent): void {
    event.stopPropagation();
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      void save();
    }
  }
</script>

{#if open && !docked}
  <button type="button" class="ghost pending-row" data-testid="secret-docked" title={s.cardLabel} onclick={() => showDecision(part.requestId)}>
    <KeyRound size={15} strokeWidth={1.75} />
    <span class="name ui-label" data-testid="secret-name">{part.name}</span>
    <span class="open-glyph" aria-hidden="true"><ChevronRight size={13} /></span>
  </button>
{:else if open}
  <!-- Docked over a short chat (a terminal drawer open), the card scrolls inside its cap: the fold fades so the steps and Decline under it read as there. -->
  <div class="secret" data-testid="secret-card" data-state="pending" role="group" aria-label={s.cardLabel} {@attach docked && moreBelow}>
    <p class="reason" data-testid="secret-reason">{part.reason}</p>
    {#if blocked}
      <p class="warn note" data-testid="secret-plain">{s.plainLink}</p>
    {:else}
    <div class="field-row">
    <span class="field-glyph" aria-hidden="true"><LockKeyhole size={16} /></span>
    <input
      id={fieldId}
      class="field"
      data-testid="secret-field"
      type="password"
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off"
      spellcheck="false"
      data-1p-ignore
      data-lpignore="true"
      data-bwignore
      data-form-type="other"
      aria-label={fill(s.fieldLabel, { name: part.name })}
      aria-invalid={tooLong || undefined}
      aria-describedby={nearLimit ? `${fieldId}-size` : undefined}
      placeholder={part.placeholder ?? s.fieldPlaceholder}
      readonly={busy}
      {@attach holdKeys}
      bind:value
      {onkeydown}
      onkeyup={own}
      onkeypress={own}
      onpaste={own}
      oninput={own}
    />
    <button
      type="button"
      class="primary"
      data-testid="secret-save"
      disabled={busy || value.length === 0 || tooLong}
      onmousedown={keepFocus}
      onclick={save}><span class="ui-label">{s.save}{#if store.secrets.secretLifetimes}<span class="for">{` ${s.saveFor[lifetime]}`}</span>{/if}</span></button
    >
    </div>
    {#if nearLimit}
      <p class="note size" class:error={tooLong} class:muted={!tooLong} id="{fieldId}-size" role={tooLong ? 'alert' : undefined} data-testid="secret-size">{fill(tooLong ? s.tooLong : s.size, { size: kib(bytes), max: kib(SECRET_MAX_BYTES), over: String(bytes - SECRET_MAX_BYTES) })}</p>
    {/if}
    {#if link === 'private'}
      <p class="warn note" data-testid="secret-plain">{s.privateLink}</p>
    {/if}
    {/if}
    {#if error}
      <p class="error note" role="alert" data-testid="secret-error">{error}</p>
    {/if}
    {#if store.secrets.secretLifetimes && !blocked}
      <div class="segmented lifetime" role="radiogroup" aria-label={s.lifetimeLabel} data-testid="secret-lifetime">
        {#each SECRET_LIFETIMES as step (step)}
          <button type="button" role="radio" class:on={lifetime === step} aria-checked={lifetime === step} tabindex={lifetime === step ? 0 : -1} data-testid="secret-lifetime-{step}" disabled={busy}
            onmousedown={keepFocus} onkeydown={stepChoice} onclick={() => (picked = step)}><span class="ui-label">{s.lifetimes[step]}</span></button>
        {/each}
      </div>
    {/if}
    <div class="actions">
      {#if !blocked}<p class="muted note" data-testid="secret-transit">{s.lifetimeNotes[lifetime]}</p>{/if}
      <button type="button" class="small" data-testid="secret-decline" disabled={busy} onmousedown={keepFocus} onclick={decline}
        ><span class="ui-label">{s.decline}</span></button
      >
    </div>
  </div>
{:else}
  <div class="secret closed" data-testid="secret-card" data-state={part.status === 'pending' ? 'timed_out' : part.status}>
    <span class="glyph"><KeyRound size={15} strokeWidth={1.75} /></span>
    <span class="outcome ui-label" data-testid="secret-outcome" title={outcome}>{outcome}</span>
    {#if held}
      <button type="button" class="small revoke" data-testid="secret-revoke" aria-label={fill(s.revokeLabel, { name: part.name })} disabled={busy} onclick={revoke}
        ><span class="ui-label">{s.revoke}</span></button
      >
    {/if}
  </div>
{/if}

<style>
  .secret {
    padding: 4px 8px 6px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }

  /* Closed, it is one line of the timeline, like a tool row. */
  .secret.closed {
    flex-direction: row;
    align-items: center;
    gap: var(--activity-gap);
    min-height: var(--control);
    padding: var(--activity-padding);
    border: none;
    background: transparent;
    box-shadow: none;
    color: var(--color-muted-foreground);
  }

  .glyph {
    display: inline-flex;
    flex: none;
    color: var(--color-live);
  }

  .closed .glyph {
    width: var(--activity-glyph);
    justify-content: center;
    color: var(--color-subtle);
  }

  .name {
    min-width: 0;
    font-family: var(--font-mono);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .reason {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .note {
    margin: 0;
    font-size: var(--text-sm);
  }

  .warn {
    color: var(--color-live-text);
  }

  .error {
    color: var(--color-danger);
    overflow-wrap: anywhere;
  }

  /* A password field: the value is masked for screen readers and braille displays too, not only on screen. */
  .field {
    width: 100%;
    min-width: 0;
    font-family: var(--font-mono);
    padding-inline-start: 34px;
  }

  .actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 10px;
    justify-content: space-between;
  }

  .size { font-variant-numeric: tabular-nums; }
  /* A narrow card gives the field its width: the note under the steps still says how long. */
  @media (max-width: 480px) { .for { display: none; } }

  .actions > button { margin-inline-start: auto; }
  /* Four steps share the card's width, so none runs past it on a phone; a longer label takes the room it needs first. */
  .lifetime { display: flex; align-self: stretch; min-width: 0; }
  .lifetime button { flex: 1 1 auto; min-width: 0; padding: 0 8px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .revoke { flex: none; margin-inline-start: auto; }
  /* A finger's target on a phone. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .actions > button, .revoke { min-height: var(--touch-target); }
  }
  .field-row { display: flex; align-items: center; gap: 8px; position: relative; }
  .field-row > button { flex: none; }
  .field-glyph { display: flex; position: absolute; inset-inline-start: 11px; color: var(--color-muted-foreground); pointer-events: none; }
  .pending-row { display: flex; align-items: center; gap: var(--activity-gap); width: 100%; min-width: 0; min-height: var(--control); padding: var(--activity-padding); color: var(--color-muted-foreground); font-size: var(--text-sm); text-align: left; }
  .pending-row > :global(svg) { flex: none; color: var(--color-live); }
  .open-glyph { display: flex; margin-inline-start: auto; flex: none; }

  .outcome {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--text-sm);
  }
  /* A phone wraps the receipt rather than cut the time it is kept until. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .outcome { white-space: normal; overflow-wrap: anywhere; }
  }
</style>
