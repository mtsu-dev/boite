<script lang="ts">
  /** A sound or a video of the panel, in the browser's own player. */
  let { kind, url }: { kind: 'video' | 'audio'; url: string } = $props();
</script>

<div class="player">
  {#if kind === 'video'}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video class="media" controls preload="metadata" src={url} data-testid="file-video"></video>
  {:else}
    <audio class="media sound" controls preload="metadata" src={url} data-testid="file-audio"></audio>
  {/if}
</div>

<style>
  .player {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 12px;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface-2);
  }

  .media {
    max-width: 100%;
    max-height: 100%;
  }

  .sound {
    width: 100%;
  }
</style>
