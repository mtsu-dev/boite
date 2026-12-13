import { beforeEach, describe, expect, test } from 'vitest';
import { THREAD_TABS_KEY, THREAD_TABS_MAX, ThreadTabs, type ThreadTab } from './thread-tabs.svelte';

const at = (thread: string, machine = 'local'): ThreadTab => ({ machine, thread });
const ids = (tabs: ThreadTabs) => tabs.tabs.map(tab => `${tab.machine}/${tab.thread}`);

describe('thread tabs', () => {
  beforeEach(() => window.localStorage.clear());

  test('a thread opened in a new tab joins the one on screen, which stays', () => {
    const tabs = new ThreadTabs();
    tabs.follow(at('a'));

    expect(tabs.openBeside(at('a'), at('b'))).toBe(true);

    expect(ids(tabs)).toEqual(['local/a', 'local/b']);
    expect(tabs.shown).toBe(true);
    tabs.follow(at('a'));
    expect(ids(tabs)).toEqual(['local/a', 'local/b']);
  });

  test('a new tab lands right of the one on screen, and never twice', () => {
    const tabs = new ThreadTabs();
    tabs.openBeside(at('a'), at('b'));
    tabs.openBeside(at('a'), at('c'));

    expect(tabs.openBeside(at('a'), at('b'))).toBe(false);
    expect(ids(tabs)).toEqual(['local/a', 'local/c', 'local/b']);
  });

  test('the same id on two machines makes two tabs', () => {
    const tabs = new ThreadTabs();
    tabs.openBeside(at('a'), at('a', 'builder'));

    expect(ids(tabs)).toEqual(['local/a', 'builder/a']);
  });

  test('a thread opened the usual way takes the place of the tab on screen', () => {
    const tabs = new ThreadTabs();
    tabs.follow(at('a'));
    tabs.openBeside(at('a'), at('b'));

    tabs.follow(at('c'));

    expect(ids(tabs)).toEqual(['local/c', 'local/b']);
  });

  test('switching to a tab keeps the others', () => {
    const tabs = new ThreadTabs();
    tabs.follow(at('a'));
    tabs.openBeside(at('a'), at('b'));

    tabs.follow(at('b'));
    tabs.follow(at('a'));

    expect(ids(tabs)).toEqual(['local/a', 'local/b']);
  });

  test('a thread started from a new draft joins beside the tab it was left from', () => {
    const tabs = new ThreadTabs();
    tabs.follow(at('a'));
    tabs.openBeside(at('a'), at('b'));

    tabs.follow(null);
    tabs.follow(at('new'));

    expect(ids(tabs)).toEqual(['local/a', 'local/new', 'local/b']);
  });

  test('closing the tab on screen shows the next one, or the one before at the end', () => {
    const tabs = new ThreadTabs();
    tabs.openBeside(at('a'), at('b'));
    tabs.openBeside(at('b'), at('c'));

    expect(tabs.close(at('b'), at('b'))).toEqual(at('c'));
    expect(ids(tabs)).toEqual(['local/a', 'local/c']);
    tabs.openBeside(at('c'), at('d'));
    expect(tabs.close(at('d'), at('d'))).toEqual(at('c'));
  });

  test('closing a tab in the background shows nothing else, and down to one tab the strip goes', () => {
    const tabs = new ThreadTabs();
    tabs.openBeside(at('a'), at('b'));

    expect(tabs.close(at('b'), at('a'))).toBeNull();

    expect(tabs.tabs).toEqual([]);
    expect(tabs.shown).toBe(false);
    tabs.follow(at('c'));
    expect(tabs.tabs).toEqual([]);
  });

  test('the tabs come back after a reload, and a broken blob starts empty', () => {
    const first = new ThreadTabs();
    first.follow(at('a'));
    first.openBeside(at('a'), at('b'));

    const again = new ThreadTabs();
    expect(ids(again)).toEqual(['local/a', 'local/b']);
    again.follow(at('c'));
    expect(ids(again)).toEqual(['local/c', 'local/b']);

    window.localStorage.setItem(THREAD_TABS_KEY, '{"tabs":[{"machine":1}');
    expect(new ThreadTabs().tabs).toEqual([]);
  });

  test('a gone thread leaves its tab', () => {
    const tabs = new ThreadTabs();
    tabs.openBeside(at('a'), at('b'));
    tabs.openBeside(at('b'), at('c'));

    tabs.prune(tab => tab.thread === 'b');

    expect(ids(tabs)).toEqual(['local/a', 'local/c']);
  });

  test('past the cap the oldest tab goes, never the one on screen or the new one', () => {
    const tabs = new ThreadTabs();
    for (let index = 1; index < THREAD_TABS_MAX; index++) tabs.openBeside(at('t0'), at(`t${index}`));
    tabs.openBeside(at('t0'), at('extra'));

    expect(tabs.tabs).toHaveLength(THREAD_TABS_MAX);
    expect(ids(tabs)).toContain('local/t0');
    expect(ids(tabs)).toContain('local/extra');
  });

  test('threads started from new drafts never grow the strip past its cap', () => {
    const tabs = new ThreadTabs();
    tabs.follow(at('t0'));
    for (let index = 1; index < THREAD_TABS_MAX; index++) tabs.openBeside(at('t0'), at(`t${index}`));
    for (const id of ['n1', 'n2']) { tabs.follow(null); tabs.follow(at(id)); }

    expect(tabs.tabs).toHaveLength(THREAD_TABS_MAX);
    expect(ids(tabs)).toContain('local/n2');
  });
});
