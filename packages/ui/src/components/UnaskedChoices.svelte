<script lang="ts">
  import { CornerDownRight, Split } from '@lucide/svelte';
  import { inline } from '../lib/markdown-inline';
  import { fill, strings } from '../lib/strings';
  import type { UnaskedChoice } from '../lib/unasked-choices';

  /**
   * The note under an answer: the choices its agent made that the user did not
   * ask for (`lib/unasked-choices.ts`), one row each. A row with another
   * reading carries it as a button that hands it to `onpick`, which writes it
   * in the composer for the user to send or change.
   */
  let { choices, onpick }: { choices: readonly UnaskedChoice[]; onpick: (other: string) => void } = $props();

  // The whole reading is the button: a link inside it would open a page on the same press. The
  // renderer escapes raw HTML, so every `<a>` here is one it made.
  const unlinked = (text: string) => inline(text, false).replace(/<a\b[^>]*>|<\/a>/g, '');
  // Named by the words shown, not their Markdown, and from an attribute: a text node, even hidden, is one find would count.
  const shown = (text: string) => new DOMParser().parseFromString(inline(text, false), 'text/html').body.textContent ?? text;
</script>

<section class="choices" data-testid="unasked-choices" aria-label={strings.chat.choices.title}>
  <p class="title"><Split size={13} strokeWidth={1.75} aria-hidden="true" /><span>{strings.chat.choices.title}</span></p>
  <ul role="list">
    {#each choices as choice, at (at)}
      <li data-testid="unasked-choice">
        <span class="chosen">{@html inline(choice.chosen, false)}</span>
        {#if choice.other}
          {@const other = choice.other}
          <button type="button" class="other" data-testid="unasked-choice-other"
            title={strings.chat.choices.takeOther} aria-label={fill(strings.chat.choices.prompt, { other: shown(other) })} onclick={() => onpick(other)}>
            <CornerDownRight size={13} strokeWidth={1.75} aria-hidden="true" /><span class="other-text">{@html unlinked(other)}</span>
          </button>
        {/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  /* Under the answer and quieter than it: no frame, no colour of its own. The
     choice reads in the answer's ink, the other reading sits under it in muted
     ink and is the one thing to press; a press fills it, as a selection does. */
  .choices { max-width: var(--prose); padding: 0 2px; font-size: var(--text-sm); line-height: 1.45; }
  .title { display: flex; align-items: center; gap: 6px; margin: 0 0 8px; color: var(--color-subtle); font-size: var(--text-xs); letter-spacing: 0.01em; }
  .title :global(svg) { flex: none; }
  ul { display: flex; flex-direction: column; gap: 8px; margin: 0; padding: 0; list-style: none; }
  /* Stacked at every width: the two sides never wrap into ragged columns. */
  li { display: flex; flex-direction: column; align-items: flex-start; gap: 0; min-width: 0; }
  .chosen { color: var(--color-foreground); overflow-wrap: anywhere; }
  .chosen :global(code), .other-text :global(code) { font-size: 0.92em; }
  .other {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: auto;
    min-height: var(--control-sm);
    max-width: 100%;
    margin: 0 0 0 -6px;
    padding: 2px 6px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--color-muted-foreground);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color var(--dur-1), color var(--dur-1);
  }
  .other:hover { background: var(--color-hover); color: var(--color-foreground); }
  .other:focus-visible { color: var(--color-foreground); }
  .other :global(svg) { flex: none; color: var(--color-subtle); }
  .other:hover :global(svg) { color: currentColor; }
  .other-text { min-width: 0; overflow-wrap: anywhere; }
</style>
