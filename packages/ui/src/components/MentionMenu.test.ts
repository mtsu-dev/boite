import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import MentionMenu from './MentionMenu.svelte';
import { strings } from '../lib/strings';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => { if (view) unmount(view); view = undefined; document.body.replaceChildren(); });

const emptyLine = (query: string, folder: boolean) => {
  if (view) unmount(view);
  view = mount(MentionMenu, { target: document.body, props: { open: true, items: [], selected: 0, more: 0, query, folder, onpick: () => {}, onhover: () => {} } });
  flushSync();
  return document.querySelector('[data-testid=mention-empty]')?.textContent?.trim();
};

test('a bare @ that finds nothing says why, never that nothing matches', () => {
  expect(emptyLine('', true)).toBe(strings.mention.emptyFolder);
  expect(emptyLine('', false)).toBe(strings.mention.noFolder);
  expect(emptyLine('readme', false)).toBe(strings.mention.noFolder);
  expect(emptyLine('readme', true)).toBe(strings.mention.empty);
});
