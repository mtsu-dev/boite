import { tick } from 'svelte';
import { glides } from './motion';

/** How long the rows of a group just opened may take to land and still be brought into sight. */
const LANDING_MS = 1000;

/**
 * A count at the head of a project opens a group under all its rows: in a long
 * project that is below the fold, and the press would seem to do nothing. The
 * group comes into sight, and again as its rows land.
 */
export async function revealGroup(id: string): Promise<void> {
  await tick();
  const node = document.getElementById(id);
  if (!node || node.hidden) return;
  const show = () => node.scrollIntoView?.({ block: 'nearest', behavior: glides() ? 'smooth' : 'auto' });
  show();
  if (typeof ResizeObserver === 'undefined') return;
  const landed = new ResizeObserver(show);
  landed.observe(node);
  setTimeout(() => landed.disconnect(), LANDING_MS);
}
