<script lang="ts">
  import { dayDate, dayLabel } from '../lib/day-breaks';
  import { longDay } from '../lib/format';

  /**
   * Where the conversation changes day: the day on a small chip across the
   * column (`dayBreaks`). The rule across the column is the date's alone: an
   * event (a pull request update, a delegation) opens on a short line of its
   * own (`WakeMarker`), so a long history reads its days apart from its events.
   */
  let { at }: { at: number } = $props();
</script>

<div class="day" data-testid="day-divider">
  <span class="rule"></span>
  <time class="ui-label" datetime={dayDate(at)} title={longDay(at)}>{dayLabel(at)}</time>
  <span class="rule"></span>
</div>

<style>
  /* A chip, not a bare line: the thin dividers belong to turns, this one to the calendar.
     It stands apart from the turn line above and the row below, never squeezed between them. */
  .day { align-self: stretch; display: flex; align-items: center; gap: var(--space-3); margin: var(--space-3) 0 var(--space-6); }
  .rule { flex: 1; min-width: 12px; height: 1px; background: var(--color-border); }
  time {
    flex: none;
    padding: 3px var(--space-3);
    border: 1px solid var(--color-border);
    border-radius: 999px;
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: var(--text-xs);
    font-weight: 600;
  }
</style>
