<script lang="ts">
  let { overBlur = false }: { overBlur?: boolean } = $props();
</script>

<span class="skeleton" class:over-blur={overBlur} aria-hidden="true" data-testid="image-skeleton"></span>

<style>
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
