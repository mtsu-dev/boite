<script lang="ts">
  import { on } from 'svelte/events';
  import { glides } from '../lib/motion';

  let { preview, previewId, shown = false, failed = false }: {
    preview?: string;
    previewId?: string;
    shown?: boolean;
    failed?: boolean;
  } = $props();

  // Only fade a blur that loaded first. A late placeholder must never cover a sharp copy.
  let visible = $state(false);
  function clearBlur() { visible = false; }
</script>

{#if preview && (!shown || (visible && glides()))}
  <img class="blur" class:leaving={shown} src={preview} alt="" aria-hidden="true" decoding="sync"
    data-testid={previewId} onload={() => (visible = !shown)} onanimationend={clearBlur}
    {@attach node => on(node, 'animationcancel', clearBlur)} />
{/if}
{#if !shown && !failed}
  <span class="skeleton" class:over-blur={!!preview} aria-hidden="true" data-testid="image-skeleton"></span>
{/if}

<style>
  .blur {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    pointer-events: none;
  }

  /* The decoded copy is already opaque underneath, so the background never flashes through. */
  .leaving {
    opacity: 0;
    animation: clear-blur var(--dur-2) var(--ease-out-quint) var(--motion-lead) both;
  }

  @keyframes clear-blur {
    from { opacity: 1; }
    to { opacity: 0; }
  }

  .skeleton {
    position: absolute;
    inset: 0;
    overflow: hidden;
    pointer-events: none;
  }

  .skeleton::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(90deg, transparent 0%, var(--color-surface-3) 50%, transparent 100%);
    transform: translateX(-100%);
    animation: image-shimmer var(--dur-flash) var(--loop-ease-in-out-48) infinite var(--loops);
  }

  .skeleton.over-blur::after {
    opacity: 0.45;
  }

  @keyframes image-shimmer {
    from { transform: translateX(-100%); }
    to { transform: translateX(100%); }
  }

  @media (prefers-reduced-motion: reduce) {
    .skeleton::after { animation: none; }
  }
</style>
