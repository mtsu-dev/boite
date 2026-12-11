import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import DraftRow from './DraftRow.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import type { Store } from '../lib/store.svelte';

let mounted: Record<string, unknown> | null = null;
afterEach(() => { if (mounted) unmount(mounted); mounted = null; contextMenu.current = null; document.body.innerHTML = ''; });

function row(text: string): HTMLButtonElement {
  const entry = { id: 'd-1', projectId: 'p-drafts', text, active: false, queued: null };
  mounted = mount(DraftRow, { target: document.body, props: { owner: {} as Store, entry } });
  flushSync();
  return document.querySelector<HTMLButtonElement>('[data-testid=draft-row]')!;
}

test('a long draft\'s tooltip is its first line cut short, never the whole text', () => {
  const button = row(`${'word '.repeat(800)}\nsecond line`);
  const title = button.getAttribute('title')!;
  expect(title.length).toBeLessThanOrEqual(120);
  expect(title.endsWith('…')).toBe(true);
  expect(title).not.toContain('second line');
});

test('the row\'s tooltip goes while its own menu is open, so it never covers the menu', () => {
  const button = row('Test draft');
  expect(button.getAttribute('title')).toBe('Test draft');
  button.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 10, clientY: 10 }));
  flushSync();
  expect(contextMenu.current).not.toBeNull();
  expect(button.hasAttribute('title')).toBe(false);
  contextMenu.current = null;
  flushSync();
  expect(button.getAttribute('title')).toBe('Test draft');
});
