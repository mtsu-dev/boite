<script lang="ts">
  import PrivateText from './PrivateText.svelte';
  import { accountName } from '../lib/account-name';
  import { tick } from 'svelte';
  import { ChevronDown, Plug, Sparkles } from '@lucide/svelte';
  import { isNamedModel } from '../lib/model-order';
  import ProviderLogo from './ProviderLogo.svelte';
  import ChipNote from './ChipNote.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/nested-parts';
  import type ModelPickerMenu from './ModelPickerMenu.svelte';
  import { AnchoredPopover } from '../lib/anchored-popover.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { strings } from '../lib/strings';
  import type { Choice, PickPatch, Store } from '../lib/store.svelte';

  /**
   * The model chip. Its popover (`ModelPickerMenu.svelte`) is a chunk of its
   * own that only a click draws: a rail of provider tiles beside the shown
   * provider's accounts and models. It picks a model: the effort, the
   * permission and the context are the composer's items beside it. Desktop
   * opens it over the composer; a phone as a bottom sheet.
   */
  let {
    store,
    choice,
    locked = false,
    single = false,
    disabled = false,
    readonly = false,
    hint = '',
    actionLabel,
    onpick
  }: {
    store: Store;
    choice: Choice | null;
    /** Optional restriction for callers that intentionally keep one account. */
    locked?: boolean;
    /** The choice's provider alone: no provider rail and no first level, its models straight away. */
    single?: boolean;
    disabled?: boolean;
    /** The model is set where this device cannot change it (a bot's settings on a paired device): the chip names it, and a click says why (`hint`). */
    readonly?: boolean;
    /** The chip's title in place of its own: whose setting it shows, or why it cannot change here. */
    hint?: string;
    /** Wording for callers that use a pick to perform an action. */
    actionLabel?: string;
    onpick: (patch: PickPatch) => void;
  } = $props();

  const popover = new AnchoredPopover(() => root, () => trigger);
  /** A read-only chip's reason, shown on its click. */
  const note = new Closing();
  let trigger = $state<HTMLButtonElement>();
  let readonlyTrigger = $state<HTMLButtonElement | undefined>(undefined);
  let root = $state<HTMLDivElement | undefined>(undefined);
  let body = $state<ModelPickerMenu | undefined>(undefined);

  let provider = $derived(choice ? store.providerOf(choice.providerId) : null);
  let selectedModel = $derived(store.modelOf(choice));
  // Drawn from the saved copy while the machine has not answered yet: the chip shows the model it kept, and a pick,
  // which the machine applies, waits for it.
  const waiting = $derived(store.startupListPainted && !store.booted && store.connection !== 'closed');
  const loading = $derived(!provider && waiting);
  // The model's name, or its agent's while the agent picks the model itself;
  // the login only when the agent has several to tell apart.
  let label = $derived.by(() => {
    if (!choice || !provider) return loading ? strings.composer.model : strings.composer.noProvider;
    return selectedModel && isNamedModel(selectedModel) ? selectedModel.name : provider.name;
  });
  /** The chip names the model; the account only when it is another seat than the provider's own login. */
  let accountLabel = $derived.by(() => {
    if (!choice || !provider || store.accountsOf(provider.id).length < 2) return null;
    const account = store.accountOf(choice.accountId);
    return account && account.isolationDir !== null ? accountName(account) : null;
  });

  /** Opens the popover once its chunk is there (a slash command, a removed account's chip); a read-only chip says why instead. */
  export async function reveal() {
    // The shortcut does what a click does on the faded chip: nothing until the machine answers, a moment after.
    if (waiting) return;
    if (readonly) { note.show(); return; }
    if (!popover.open) toggle();
    await parts.ModelPickerMenu.load().catch(() => undefined);
    await tick();
  }

  export function close() { popover.hide(); }

  function toggle(event?: MouseEvent) {
    event?.stopPropagation();
    popover.toggle();
    // A body still playing its exit is shown again: it starts over like a fresh one.
    if (popover.open) body?.reset();
  }

  /** The keys belong to the body; before its chunk lands, Escape still closes. */
  function onkeydown(event: KeyboardEvent) {
    if (body) body.keydown(event);
    else if (event.key === 'Escape' && popover.open) { event.stopPropagation(); popover.close(); }
  }

</script>

<svelte:window onpointerdown={popover.outside} />

<div class="picker" bind:this={root}>
  {#if !choice && store.owner && !loading}
    <!-- Nothing to pick from yet: the chip is the way to get something. -->
    <button type="button" class="ui-chip trigger connect" data-testid="composer-connect" data-preload-view="connect" onclick={() => store.openConnect()}>
      <Plug size={14} strokeWidth={1.75} />
      <span class="label ui-label">{strings.connect.button}</span>
    </button>
  {:else if readonly && !loading}
  <button type="button" class="ui-chip trigger readonly" data-testid="composer-picker" title={note.open ? undefined : hint || label} aria-label={[label, hint].filter(Boolean).join(', ')} aria-expanded={note.open} bind:this={readonlyTrigger} onclick={() => note.toggle()}>
    {#if provider}<ProviderLogo providerId={provider.id} size={14} />{/if}
    <span class="label ui-label">{label}</span>
  </button>
  {#if note.shown && hint}<ChipNote {note} anchor={() => readonlyTrigger ?? null} text={hint} testid="composer-picker-note" />{/if}
  {:else}
  <button
    type="button"
    class="ui-chip trigger"
    aria-haspopup="menu"
    aria-expanded={popover.open}
    aria-label={actionLabel ?? [label, accountLabel].filter(Boolean).join(', ')}
    title={popover.open ? undefined : actionLabel ?? (hint || (locked ? strings.composer.lockedHint : strings.composer.picker))}
    data-testid={actionLabel ? 'recovery-model-picker' : 'composer-picker'}
    disabled={disabled || waiting}
    bind:this={trigger}
    data-preload-view="model"
    onclick={toggle}
    {onkeydown}
  >
    {#if provider}
      <ProviderLogo providerId={provider.id} size={14} />
    {:else}
      <Sparkles size={14} strokeWidth={1.75} />
    {/if}
    <span class="label ui-label">{actionLabel ?? label}</span>
    {#if accountLabel && !actionLabel}<span class="account ui-label" data-testid="composer-picker-account"><PrivateText text={accountLabel} /></span>{/if}
    <ChevronDown size={12} strokeWidth={2} />
  </button>
  {/if}

  {#if popover.shown}
    <Deferred part={parts.ModelPickerMenu} floating>
      {#snippet pending()}{/snippet}
      {#snippet children(Menu)}<Menu bind:this={body} {store} {choice} {popover} root={() => root} {locked} {single} {disabled} {onpick} />{/snippet}
    </Deferred>
  {/if}
</div>

<style>
  .picker {
    display: inline-flex;
    min-width: 0;
  }

  .trigger {
    cursor: pointer;
    height: var(--control-sm);
    max-width: 260px;
    padding-right: 6px;
    transition:
      background var(--dur-2) var(--ease-out-quint),
      color var(--dur-2) var(--ease-out-quint);
  }

  .trigger[aria-expanded='true'] {
    background: var(--control-glaze) var(--color-control-hover);
    color: var(--color-foreground);
  }

  /* Only under a pointer that hovers: a finger's tap left :hover on the chip, pressed after its sheet closed. */
  @media (hover: hover) {
    .trigger:hover {
      background: var(--control-glaze) var(--color-control-hover);
      color: var(--color-foreground);
    }
  }

  .trigger .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .trigger .account { flex: none; color: var(--color-subtle); font-weight: 400; }
  /* Apart from the model's name: an account named after its agent read as one word twice ("Echo Echo"). */
  .trigger .account::before { content: '\00b7'; margin-right: 4px; }
  /* A phone keeps the row for the model's whole name: the sheet's head names the login. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .trigger .account { display: none; } }
  .trigger.readonly { cursor: default; }
  @media (hover: hover) { .trigger.readonly:hover { background: transparent; color: inherit; } }
</style>
