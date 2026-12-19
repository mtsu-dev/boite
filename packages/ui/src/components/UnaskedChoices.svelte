<script lang="ts">
  import { ChevronDown, Split } from '@lucide/svelte';
  import { revealFold } from '../lib/find';
  import { inline } from '../lib/markdown-inline';
  import { fill, strings } from '../lib/strings';
  import { choicesLabel } from '../lib/choices-label';
  import type { UnaskedChoice } from '../lib/unasked-choices';

  /**
   * The note under an answer: the choices its agent made that the user did not
   * ask for (`lib/unasked-choices.ts`). Closed, it is one pill that counts them;
   * open, one row each, the choice made and, when the agent named one, the other
   * reading as a button that hands it to `onpick`, which writes it in the
   * composer for the user to send or change. Without `onpick` (a conversation
   * with no composer) the other reading is plain text.
   */
  let { choices, onpick }: { choices: readonly UnaskedChoice[]; onpick?: (other: string) => void } = $props();

  let open = $state(false);
  const id = $props.id();

  // Closed, the rows stay in the page for find and search to count; a match in them opens the note.
  function fold(node: HTMLElement) {
    revealFold.set(node, () => { open = true; });
    return { destroy() { revealFold.delete(node); } };
  }

  // The whole reading is the button: a link inside it would open a page on the same press. The
  // renderer escapes raw HTML, so every `<a>` here is one it made.
  const unlinked = (text: string) => inline(text, false).replace(/<a\b[^>]*>|<\/a>/g, '');
  // Named by the words shown, not their Markdown, and from an attribute: a text node, even hidden, is one find would count.
  const shown = (text: string) => new DOMParser().parseFromString(inline(text, false), 'text/html').body.textContent ?? text;
  const label = $derived(choicesLabel(choices.length));
</script>

<section class="choices" data-testid="unasked-choices" aria-label={strings.chat.choices.title}>
  <button type="button" class="pill" data-testid="unasked-choices-toggle" aria-expanded={open} aria-controls={id} onclick={() => (open = !open)}>
    <Split size={14} strokeWidth={1.75} aria-hidden="true" /><span>{label}</span><ChevronDown class="chevron" size={14} strokeWidth={1.75} aria-hidden="true" />
  </button>
  <div class="drawer" class:open {id} inert={!open} data-fold use:fold>
    <ul role="list">
      {#each choices as choice, at (at)}
        <li data-testid="unasked-choice">
          <span class="chosen">{@html inline(choice.chosen, false)}</span>
          {#if choice.other}
            {@const other = choice.other}
            <!-- Beside the button its label says it all; beside plain text the "or" is read, so the two do not run together. -->
            <span class="or" aria-hidden={onpick ? 'true' : undefined} data-find-skip>{strings.chat.choices.or}</span>
            {#if onpick}
              <button type="button" class="other" data-testid="unasked-choice-other"
                title={strings.chat.choices.takeOther} aria-label={fill(strings.chat.choices.prompt, { other: shown(other) })} onclick={() => onpick(other)}>
                <span class="other-text">{@html unlinked(other)}</span>
              </button>
            {:else}
              <span class="other-text unpicked" data-testid="unasked-choice-text">{@html inline(other, false)}</span>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
  </div>
</section>

<style>
  /* One quiet pill under the answer; the rows open under it. Neutral at rest, it
     takes the accent's soft fill under the pointer and while open, as a
     selection does, and so does the other reading it offers. */
  .choices { max-width: var(--prose); font-size: var(--text-sm); line-height: 1.45; }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: var(--control-sm);
    padding: 2px 10px 2px 9px;
    border: 0;
    border-radius: var(--radius-full);
    background: var(--color-surface-2);
    color: var(--color-muted-foreground);
    font: inherit;
    cursor: pointer;
    transition: background-color var(--dur-2) var(--ease-out-quint), color var(--dur-2) var(--ease-out-quint);
  }
  .pill[aria-expanded='true'] { background: var(--color-accent-soft); color: var(--color-foreground); }
  .pill :global(svg) { flex: none; }
  .pill :global(.chevron) { transition: transform var(--dur-2) var(--ease-out-quint); }
  .pill[aria-expanded='true'] :global(.chevron) { transform: rotate(180deg); }
  /* Rows to their own height, without measuring: the track goes from 0fr to 1fr. */
  .drawer { display: grid; grid-template-rows: 0fr; transition: grid-template-rows var(--dur-2) var(--ease-out-quint); }
  .drawer.open { grid-template-rows: 1fr; }
  ul { display: flex; flex-direction: column; gap: 2px; min-height: 0; overflow: hidden; margin: 0; padding: 0; list-style: none; }
  .drawer.open ul { padding-top: 6px; }
  li { display: flex; flex-wrap: wrap; align-items: baseline; gap: 2px 8px; min-width: 0; padding: 6px 10px; border-radius: var(--radius-md); }
  /* Under a pointer only: a tap on a phone leaves no fill behind. */
  @media (hover: hover) {
    li:hover { background: var(--color-hover); }
    .pill:hover, .other:hover { background: var(--color-accent-soft); color: var(--color-foreground); }
  }
  .chosen { color: var(--color-foreground); overflow-wrap: anywhere; }
  .chosen :global(code), .other-text :global(code) { font-size: 0.92em; }
  .or { color: var(--color-subtle); font-size: var(--text-xs); }
  .other {
    display: inline;
    height: auto;
    white-space: normal;
    max-width: 100%;
    margin: 0 -5px;
    padding: 1px 5px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--color-muted-foreground);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color var(--dur-1), color var(--dur-1);
  }
  .other:focus-visible { background: var(--color-accent-soft); color: var(--color-foreground); }
  .other-text { overflow-wrap: anywhere; }
  .unpicked { color: var(--color-muted-foreground); }
  /* A finger's target on a phone: the other reading grows to the touch height, as the app's other controls do. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    li { align-items: center; padding-block: 2px; }
    .other { display: inline-flex; align-items: center; min-height: var(--touch-target); }
  }
</style>
