import { expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import TerminalFind from './TerminalFind.svelte';
import { FIND_LIMIT, type TerminalSession } from '../lib/terminal-session.svelte';

test('past the highlight limit the counter says its total is a floor', () => {
  const session = $state({ searchResults: { index: -1, count: 12 } as { index: number; count: number } | null, find() {}, closeSearch() {} });
  const host = document.body.appendChild(document.createElement('div'));
  const view = mount(TerminalFind, { target: host, props: { session: session as unknown as TerminalSession } });
  try {
    const input = host.querySelector<HTMLInputElement>('[data-testid=terminal-find-input]')!;
    input.value = '1';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    const count = () => host.querySelector('[data-testid=terminal-find-count]')!.textContent!.trim();
    expect(count()).toBe('12');
    session.searchResults = { index: -1, count: FIND_LIMIT };
    flushSync();
    expect(count()).toBe(`${FIND_LIMIT}+`);
    session.searchResults = { index: 4, count: FIND_LIMIT };
    flushSync();
    expect(count()).toBe(`5 of ${FIND_LIMIT}+`);
  } finally {
    unmount(view);
    host.remove();
  }
});
