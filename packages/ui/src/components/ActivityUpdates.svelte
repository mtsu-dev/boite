<script lang="ts">
  import { strings } from '../lib/strings';
</script>

<!-- Move to Done, which files these rows, stands in Activity's head, where it files the failures too (ActivityFile.svelte). -->
<div class="updates-head">
  <h2 class="section-label" data-testid="activity-updates">{strings.mobile.feed.updates}</h2>
</div>

<style>
  .updates-head { display: flex; align-items: center; min-width: 0; min-height: var(--control-sm); margin: var(--space-6) 0 var(--space-2); }
  .updates-head > h2 { margin: 0 0 0 10px; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .updates-head { flex-wrap: wrap; margin-block: 20px 4px; }
  }
</style>
