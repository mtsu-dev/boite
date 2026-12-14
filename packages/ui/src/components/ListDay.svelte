<script lang="ts">
  import { dayDate, dayLabel } from '../lib/day-breaks';
  import { longDay } from '../lib/format';

  /** A day's head in a thread list: `at` is the time of its first row. */
  let { at, now }: { at: number; now: number } = $props();
</script>

<h3 class="section-label list-day" data-testid="list-day"><time datetime={dayDate(at)} title={longDay(at)}>{dayLabel(at, now)}</time></h3>

<style>
  /* Above its first row, as a project card's name is above its rows. */
  .list-day { margin: 0; padding: 12px 10px 4px; }
</style>
