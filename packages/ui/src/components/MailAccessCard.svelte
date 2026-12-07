<script lang="ts">
  import { Mail } from '@lucide/svelte';
  import type { AgentMailAccessAsk, QuestionAnswer } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { keepFocus } from '../lib/focus';
  import { openExternal } from '../lib/links';
  import { lockedBy } from '../lib/policy';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import DecisionActions from './DecisionActions.svelte';
  import PolicyLock from './PolicyLock.svelte';

  /**
   * A mochi's mailbox access card (`boite mochi mail connect`): Connect signs in
   * the Gmail connector of MCP Servers on Google's page in the user's browser,
   * where the user picks the account and allows read-only access, or links the
   * mailbox at once when the connector is signed in already; the core closes
   * the card with the connector's name (agents/mail/mailboxes.ts). The sign-in
   * comes back to the computer that runs Boite, so only its owner starts it.
   */
  let {
    store,
    ask,
    answer,
    pending,
    docked = false,
    respond
  }: {
    /** The store of the machine that owns the thread. */
    store: Store;
    ask: AgentMailAccessAsk;
    answer: QuestionAnswer | null;
    /** False on a card that closed without an answer. */
    pending: boolean;
    /** Drawn inside the dock above the composer, whose own row names it. */
    docked?: boolean;
    /** Answers Not now. False gives it back. */
    respond: (optionId: 'later') => Promise<unknown>;
  } = $props();

  const words = $derived(strings.mailAccess);
  let busy = $state(false);
  let opened = $state(false);
  let error = $state('');

  async function connect(): Promise<void> {
    if (busy || !store.client) return;
    busy = true;
    error = '';
    try {
      const { url } = await store.client.call('agents.mail.connect', { mailboxId: ask.mailboxId });
      if (url !== undefined) {
        await openExternal(url);
        opened = true;
      }
    } catch (failure) {
      error = errorText(failure);
    } finally {
      busy = false;
    }
  }

  async function later(): Promise<void> {
    if (busy) return;
    busy = true;
    if ((await respond('later')) === false) busy = false;
  }

  function verdict(given: QuestionAnswer | null): string {
    if (given === null) return words.closed;
    return given.optionIds[0] === 'connected' ? words.connected : words.heldBack;
  }
</script>

{#if answer !== null || (!pending && !busy)}
  <div class="mail-access resolved" data-testid="mail-access-card" data-state={answer === null ? 'closed' : 'answered'} data-outcome={answer?.optionIds[0]}>
    <span class="glyph"><Mail size={15} strokeWidth={1.75} /></span>
    <span class="verdict ui-label">{verdict(answer)}</span>
    {#if answer?.optionIds[0] === 'connected' && typeof answer.value === 'string'}<span class="given ui-label">{answer.value}</span>{:else}<span class="given ui-label">{words.title}</span>{/if}
  </div>
{:else}
  <div class="mail-access" class:docked data-testid="mail-access-card" data-state="pending" role="group" aria-label={words.heading}>
    {#if !docked}
      <div class="head">
        <span class="glyph"><Mail size={15} strokeWidth={1.75} /></span>
        <span class="muted ui-label">{words.heading}</span>
      </div>
    {/if}
    <p class="title">{words.title}</p>
    <p class="body">{words.body}</p>
    <p class="hint">{store.owner ? (opened ? words.opened : words.hint) : words.elsewhere}</p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <DecisionActions>
      <button type="button" class="secondary" data-testid="mail-access-later" disabled={busy} onmousedown={keepFocus} onclick={() => void later()}><span class="ui-label">{words.later}</span></button>
      {#if store.owner}
        <PolicyLock {store} keys={['mailTriggers', 'mcp']} />
        <button type="button" class="primary" data-testid="mail-access-connect" disabled={busy || lockedBy(store.policy, 'mailTriggers', 'mcp') !== null} onmousedown={keepFocus} onclick={() => void connect()}><span class="ui-label">{words.connect}</span></button>
      {/if}
    </DecisionActions>
  </div>
{/if}

<style>
  .mail-access {
    border: 1px solid var(--color-accent);
    border-radius: var(--radius-md);
    background: var(--color-surface);
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .mail-access.docked { border: none; background: transparent; padding: 4px 10px 8px; }
  .head { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .head .muted { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--color-muted-foreground); }
  .glyph { display: inline-flex; flex: none; color: var(--color-muted-foreground); }
  .title { margin: 0; font-size: var(--text-sm); font-weight: 600; overflow-wrap: anywhere; }
  .body, .hint { margin: 0; font-size: var(--text-xs); color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  .error { margin: 0; font-size: var(--text-xs); color: var(--color-danger); overflow-wrap: anywhere; }

  /* Closed: one quiet row in the timeline, as a decision card's. */
  .mail-access.resolved {
    flex-direction: row;
    align-items: center;
    gap: var(--activity-gap);
    border: none;
    background: transparent;
    min-height: var(--control);
    padding: var(--activity-padding);
    color: var(--color-muted-foreground);
  }
  .resolved .glyph { width: var(--activity-glyph); justify-content: center; color: var(--color-subtle); }
  .verdict { flex: none; font-size: var(--text-sm); }
  .given { min-width: 0; font-size: var(--text-sm); color: var(--color-foreground); overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
