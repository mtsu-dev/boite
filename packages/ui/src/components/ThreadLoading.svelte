<script lang="ts">
  import { fill, strings } from '../lib/strings';
  import { transferBytes } from '../lib/format';

  /**
   * What the chat shows between the click on a thread and its first page: the
   * outline of a conversation in the transcript's own column, a prompt and two
   * replies in quiet shapes, repeated down to the composer so the page reads
   * whole rather than stopping mid-screen. Once the core
   * says what the page weighs, a bar and the numbers count it in;
   * before that (a page short enough to come whole, or a core that sends
   * answers whole) the shapes say it alone.
   */
  let { progress }: { progress: { received: number; total: number } | null } = $props();

  const fraction = $derived(progress && progress.total > 0 ? Math.min(1, progress.received / progress.total) : null);
  const label = $derived(progress ? fill(strings.chat.openingProgress, { received: transferBytes(progress.received), total: transferBytes(progress.total) }) : '');
</script>

<div class="loading" data-testid="thread-loading" role="status" aria-live="polite">
  <div class="top-bar" aria-hidden="true" data-testid="thread-opening-bar">
    {#if fraction !== null}
      <div class="top-fill" style:transform="scaleX({fraction})"></div>
    {:else}
      <div class="top-shimmer"></div>
    {/if}
  </div>
  <!-- Without a total the shapes alone say it is coming: the old sweep's id stays with them. -->
  <div class="column shapes" aria-hidden="true" data-testid={fraction === null ? 'thread-loading-sweep' : undefined}>
    {#each [0, 1, 2, 3] as group (group)}
      <div class="shape prompt"></div>
      <div class="reply"><div class="shape line"></div><div class="shape line"></div><div class="shape line short"></div></div>
      <div class="reply"><div class="shape line"></div><div class="shape line half"></div></div>
    {/each}
  </div>
  <div class="column count">
    {#if fraction !== null}
      <div class="track" role="progressbar" aria-label={strings.chat.opening}
        aria-valuemin={0} aria-valuemax={progress?.total} aria-valuenow={progress?.received} aria-valuetext={label || undefined}>
        <div class="bar" data-testid="thread-loading-bar" style:transform="scaleX({fraction})"></div>
      </div>
    {/if}
    <!-- Said in words, so the shapes read as a page on its way, not an empty thread. -->
    <p class="caption" class:alone={!label}>
      <span class="what">{strings.chat.opening}</span>
      {#if label}<span class="numbers" data-testid="thread-loading-progress">{label}</span>{/if}
    </p>
  </div>
</div>

<style>
  /* The timeline's own geometry, so nothing moves when the page lands. */
  .loading {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 28px;
    padding: 20px var(--outline-room);
    overflow: hidden;
  }

  .top-bar {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 2px;
    overflow: hidden;
    pointer-events: none;
  }

  .top-fill {
    height: 100%;
    width: 100%;
    background: var(--jelly-7);
    transform-origin: left;
    transition: transform var(--dur-2) var(--ease-out-quint);
  }

  .top-shimmer {
    height: 100%;
    width: 40%;
    background: linear-gradient(90deg, transparent, var(--jelly-7), transparent);
    animation: loading-sweep 1.1s var(--loop-ease-out-quint-66) infinite var(--loops);
  }

  @keyframes loading-sweep {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(350%); }
  }

  @keyframes loading-shapes-in {
    from { opacity: 0.45; }
    to { opacity: 1; }
  }

  .column {
    display: flex;
    flex-direction: column;
    gap: var(--chat-message-gap, 24px);
    width: 100%;
    max-width: var(--content);
    margin: 0 auto;
  }

  /* Shapes in the faintest fill, breathing slowly while the page comes. */
  .shape {
    border-radius: var(--radius-full);
    background: var(--color-active);
    animation: pulse 1.8s var(--loop-ease-in-out-54) infinite var(--loops);
  }
  .prompt { align-self: flex-end; width: min(46%, 340px); height: 44px; border-radius: var(--radius-xl); }
  .reply { display: flex; flex-direction: column; gap: 12px; }
  .line { height: 12px; width: 92%; }
  .line + .line { width: 84%; }
  .line.short { width: 58%; }
  .line.half { width: 40%; }

  /* The shapes take the room down to the caption over the composer and fade out there, whatever the window's height. */
  .shapes {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    mask-image: linear-gradient(to bottom, var(--color-foreground) calc(100% - 96px), transparent);
    animation: loading-shapes-in var(--dur-1) var(--ease-out-quint) both;
  }
  .shapes > * { flex: none; }

  .count { flex: none; gap: 8px; }

  .track {
    height: 3px;
    border-radius: var(--radius-full);
    background: var(--color-active);
    overflow: hidden;
  }

  .bar {
    height: 100%;
    width: 100%;
    /* The house bot's teal (lib/robots.ts' jelly 7): the mascot's colour marks the app waiting, not the accent. */
    background: var(--jelly-7);
    transform-origin: left;
    transition: transform var(--dur-2) var(--ease-out-quint);
  }

  .caption {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    margin: 0;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
  }

  .caption.alone { justify-content: center; }
  .what { display: inline-flex; align-items: center; gap: 8px; }

  .numbers {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  :global(html[data-motion='reduced']) .shape,
  :global(html[data-motion='reduced']) .shapes,
  :global(html[data-motion='reduced']) .top-shimmer { animation: none; }
  @media (prefers-reduced-motion: reduce) {
    .shape, .shapes, .top-shimmer { animation: none; }
  }
</style>
