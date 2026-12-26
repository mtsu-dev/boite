<script lang="ts">
  import { fade } from 'svelte/transition';
  import { glides } from '../lib/motion';
  import { strings } from '../lib/strings';

  // Under a dialog whose code is still on its way: the dialogs' own scrim, at every width as theirs, which leaves as it
  // arrives so the dimming never dips.
</script>

<div class="cold-overlay" out:fade={{ duration: glides() ? 150 : 0 }}>
  <p class="empty loading-notice" role="status" aria-busy="true">{strings.parts.loading}</p>
</div>

<style>
  .cold-overlay { position: fixed; inset: 0; display: grid; place-items: center; z-index: 50; background: var(--color-scrim); }
  .empty { padding: 8px 16px; color: var(--color-foreground); background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); }
</style>
