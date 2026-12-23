<script lang="ts">
  import { ArrowRight, Bot } from '@lucide/svelte';
  import { AGENT_SETTING_KEYS, type AgentSettingAsk, type QuestionAnswer } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { experimentOn } from '../lib/experiments.svelte';
  import { keepFocus } from '../lib/focus';
  import { agentSettingLabel, agentSettingValueText } from '../lib/agent-setting-requests';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import AgentAvatar from './agents/AgentAvatar.svelte';
  import { avatarLit } from '../lib/avatar-lit';
  import DecisionActions from './DecisionActions.svelte';

  /**
   * A card asking the user to change one setting of a persistent agent
   * (`agents.settings.request`). Apply goes through `agents.settings.apply`;
   * the core settles the card once the agent's setting moved, from here or
   * from its settings page. A paired device applies the card as it stands,
   * once that machine's core says so (`deviceAgentSettings`); an older core
   * leaves it Refuse alone. A card drawn before its key was retired
   * (`projects`, `eventWakes`) grants nothing: it offers Refuse alone.
   */
  let {
    store,
    threadId,
    questionId,
    text,
    setting,
    answer,
    pending,
    docked = false,
    respond
  }: {
    /** The store of the machine that owns the thread: its projects, providers and client. */
    store: Store;
    threadId: string;
    questionId: string;
    /** The reason the thread gave. */
    text: string;
    setting: AgentSettingAsk;
    answer: QuestionAnswer | null;
    /** False on a card that closed without an answer. */
    pending: boolean;
    /** Drawn inside the dock above the composer, whose own row names it: no frame, no heading. */
    docked?: boolean;
    /** Answers the card with `refuse`. False gives it back. */
    respond: (optionId: 'refuse') => Promise<unknown>;
  } = $props();

  let busy = $state(false);

  const words = $derived(strings.agentSettingRequest);
  // A retired `projects` card names another machine's project as the core read it, `<machine>/<name>`.
  // A probe names the models a provider's descriptor lists none of (Claude's).
  const probed = (providerId: string) => Object.entries(store.probedModels).flatMap(([key, models]) => (key.startsWith(`${providerId}::`) ? models : []));
  const names = $derived({ projects: [...store.projects, ...Object.entries(setting.labels ?? {}).map(([id, name]) => ({ id, name }))], providers: store.providers.map((provider) => ({ ...provider, models: [...probed(provider.id), ...provider.models] })) });
  const heading = $derived(fill(words.heading, { name: setting.agentName }));
  /** A key that is no setting any more: Apply would be refused, so the card offers none. */
  const retired = $derived(!(AGENT_SETTING_KEYS as readonly string[]).includes(setting.key));
  /** The machine that holds the thread takes this client's Apply: always the owner's, a paired device's once its core allows one. */
  const applies = $derived(store.owner || store.core?.features?.deviceAgentSettings === true);
  const canShow = $derived(store.owner && experimentOn('resident-agents'));

  /** An answer's value always names the provider; a card's own values only once it says so (`modelRefs`). */
  function value(raw: unknown, answered = false): string {
    return agentSettingValueText(setting.key, raw, names, !answered && setting.modelRefs !== true);
  }

  async function apply(): Promise<void> {
    const client = store.client;
    if (busy || !client || retired || !applies) return;
    busy = true;
    try {
      await client.call('agents.settings.apply', { threadId, questionId });
      // The core settles the card once the change lands; it stays busy until then.
    } catch (error) {
      store.error = errorText(error);
      busy = false;
    }
  }

  function show(): void {
    store.showAgents(setting.agentId, 'settings');
  }

  async function refuse(): Promise<void> {
    if (busy) return;
    busy = true;
    if ((await respond('refuse')) === false) busy = false;
  }

  function verdict(given: QuestionAnswer): string {
    const outcome = given.optionIds[0];
    if (outcome === 'applied') return words.applied;
    if (outcome === 'changed') return fill(words.changed, { value: value(given.value, true) });
    return words.refused;
  }

  function subject(given: QuestionAnswer | null): string {
    const outcome = given?.optionIds[0];
    const settled = outcome === 'applied' || outcome === 'changed';
    const answered = settled && given?.value != null;
    const shown = settled ? given?.value ?? setting.value : setting.previous;
    // A picture is a code no one reads: the row names the setting alone.
    if (setting.key === 'avatar') return `${setting.agentName} · ${agentSettingLabel(setting.key)}`;
    return `${setting.agentName} · ${agentSettingLabel(setting.key)}: ${value(shown, answered)}`;
  }
</script>

<!-- An answer this client just sent clears the pending list before the card's answer arrives: it stays busy until then. -->
{#if answer !== null || (!pending && !busy)}
  <div class="agent-setting-card resolved" data-testid="agent-setting-card" data-state={answer === null ? 'closed' : 'answered'} data-outcome={answer?.optionIds[0]} data-key={setting.key} title={text}>
    <span class="glyph"><Bot size={15} strokeWidth={1.75} /></span>
    <span class="verdict ui-label" data-testid="agent-setting-verdict">{answer === null ? words.closed : verdict(answer)}</span>
    <span class="given ui-label" data-testid="agent-setting-subject">{subject(answer)}</span>
  </div>
{:else}
  <div class="agent-setting-card" class:docked data-testid="agent-setting-card" data-state="pending" data-key={setting.key} role="group" aria-label={heading}>
    {#if !docked}
      <div class="head">
        <span class="glyph"><Bot size={15} strokeWidth={1.75} /></span>
        <span class="muted ui-label" data-testid="agent-setting-heading">{heading}</span>
      </div>
    {/if}
    <p class="reason" data-testid="agent-setting-reason">{text}</p>

    {#if retired}
      <p class="hint" data-testid="agent-setting-retired">{words.retired}</p>
    {:else}
      <div class="delta" data-testid="agent-setting-delta">
        <span class="name">{agentSettingLabel(setting.key)}</span>
        {#if setting.key === 'avatar'}
          <span class="values">
            <span class="picture old" data-testid="agent-setting-previous"><AgentAvatar kind="profile" id={setting.agentId} name={setting.agentName} avatar={String(setting.previous ?? '')} size={28} lit={avatarLit({ attention: pending })} /></span>
            <ArrowRight size={14} strokeWidth={1.75} aria-label={words.to} />
            <span class="picture" data-testid="agent-setting-proposed"><AgentAvatar kind="profile" id={setting.agentId} name={setting.agentName} avatar={String(setting.value ?? '')} size={28} lit={avatarLit({ attention: pending })} /></span>
          </span>
        {:else}
          <span class="values">
            <span class="old" data-testid="agent-setting-previous">{value(setting.previous)}</span>
            <ArrowRight size={14} strokeWidth={1.75} aria-label={words.to} />
            <span class="new" data-testid="agent-setting-proposed">{value(setting.value)}</span>
          </span>
        {/if}
      </div>
      {#if setting.key === 'instructions' && typeof setting.value === 'string' && setting.value !== ''}
        <div class="proposed-text">
          <span class="place ui-label">{words.proposedText}</span>
          <p class="text" data-testid="agent-setting-text">{setting.value}</p>
        </div>
      {/if}
    {/if}
    {#if !applies}
      <p class="hint" data-testid="agent-setting-guest-hint">{words.guestHint}</p>
    {/if}

    <!-- The app's one decision pair (DecisionActions.svelte): outlines first, the solid primary last. -->
    <DecisionActions>
      <button type="button" class="secondary" data-testid="agent-setting-refuse" disabled={busy} onmousedown={keepFocus} onclick={refuse}><span class="ui-label">{words.refuse}</span></button>
      {#if canShow}
        <button type="button" class="secondary" data-testid="agent-setting-show" onmousedown={keepFocus} onclick={show}><span class="ui-label">{words.show}</span></button>
      {/if}
      {#if applies && !retired}
        <button type="button" class="primary" data-testid="agent-setting-apply" disabled={busy} onmousedown={keepFocus} onclick={apply}><span class="ui-label">{words.apply}</span></button>
      {/if}
    </DecisionActions>
  </div>
{/if}

<style>
  .agent-setting-card {
    border-radius: var(--radius-lg);
    background: var(--color-surface);
    padding: 8px 12px 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  .agent-setting-card.docked {
    border: none;
    background: transparent;
    box-shadow: none;
    padding: 4px 10px 8px;
  }
  /* Docked, the card stands under the composer's cap (ThreadDecision): a long
     reason gives way and scrolls down to one line, so the pair under it stays
     whole even on a small phone. */
  .agent-setting-card.docked { min-height: 0; }
  .agent-setting-card.docked > :global(*) { flex: none; }
  .agent-setting-card.docked > .reason { flex: 0 1 auto; min-height: 1lh; overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; }
  /* Shorter still (a phone with its keyboard up), the card scrolls whole (ThreadDecision) and its pair sticks to the foot. */
  .agent-setting-card.docked > :global(.decision-actions) { position: sticky; bottom: 0; z-index: 1; background: var(--decision-fill, var(--color-composer-surface)); }

  .head { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .head .muted { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .glyph { display: inline-flex; flex: none; color: var(--color-muted-foreground); }

  .reason { margin: 0; font-weight: 500; white-space: pre-wrap; overflow-wrap: anywhere; }

  .delta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 6px 12px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--color-surface-2);
    font-size: var(--text-sm);
  }
  .name { min-width: 0; overflow-wrap: anywhere; }
  .values { display: inline-flex; align-items: center; gap: 8px; color: var(--color-subtle); min-width: 0; }
  .old { color: var(--color-muted-foreground); text-decoration: line-through; overflow-wrap: anywhere; }
  .new { color: var(--color-foreground); font-weight: 600; overflow-wrap: anywhere; }

  .picture { display: inline-flex; }
  .picture.old { opacity: 0.55; }
  .proposed-text { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .proposed-text .text {
    margin: 0;
    max-height: 12lh;
    overflow-x: hidden;
    overflow-y: auto;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--color-surface-2);
    font-size: var(--text-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .place { margin: 0; font-size: var(--text-xs); color: var(--color-subtle); }
  .hint { margin: 0; font-size: var(--text-sm); color: var(--color-muted-foreground); }


  /* Closed: one quiet row in the timeline, like an answered question. */
  .agent-setting-card.resolved {
    flex-direction: row;
    align-items: center;
    gap: var(--activity-gap);
    border: none;
    background: transparent;
    box-shadow: none;
    min-height: var(--control);
    padding: var(--activity-padding);
    color: var(--color-muted-foreground);
  }
  .resolved .glyph { width: var(--activity-glyph); justify-content: center; color: var(--color-subtle); }
  .verdict { flex: none; font-size: var(--text-sm); }
  .given { min-width: 0; font-size: var(--text-sm); color: var(--color-foreground); overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
