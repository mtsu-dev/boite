<script lang="ts">
  import type { PaletteItem } from '../lib/palette';
  import { strings } from '../lib/strings';
  import ComposerMenu from './ComposerMenu.svelte';

  /**
   * What `!` opens over the composer: the open and in-progress incidents of
   * the thread's project. A row is `!12` with its priority, the title under
   * it; the pick writes `!12 ` in, which the message shows as a link.
   */
  let {
    open,
    items,
    selected,
    query,
    read,
    onpick,
    onhover
  }: {
    open: boolean;
    items: PaletteItem[];
    /** The row the keyboard is on, an index into `items`. */
    selected: number;
    /** The digits after `!`; empty before any is typed. */
    query: string;
    /** The project's list came back: until then the box says nothing yet. */
    read: boolean;
    onpick: (item: PaletteItem) => void;
    onhover: (index: number) => void;
  } = $props();

  let empty = $derived(!read ? '' : query === '' ? strings.mention.incidentsNone : strings.mention.incidentsEmpty);
</script>

<ComposerMenu {open} {items} {selected} kind="incident" label={strings.mention.incidentsLabel} {empty} nameOf={(item) => item.id} {onpick} {onhover} />
