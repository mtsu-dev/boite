import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import Prose from './Prose.svelte';
import { appendText, textRevision } from '../lib/text-revisions';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

test('streamed revisions retain prose nodes, hide split drawings and reset after longer snapshots', () => {
  const source = $state({ text: 'First\n\nLook:\n> > ```m' });
  mounted = mount(Prose, { target: document.body, props: {
    get text() { return source.text; }, get revision() { return textRevision(source); }, live: true, bubble: true,
  } });
  flushSync();
  const first = document.querySelector('[data-testid=paragraph]');
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toContain('```m');
  appendText(source, 'ermaid\n> > flowchart LR'); flushSync();
  expect(document.querySelector('[data-testid=paragraph]')).toBe(first);
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toBe('Look:');
  expect(document.querySelector('[data-testid=drawing-pending]')).not.toBeNull();
  expect(document.querySelector('.answer-bubble')).not.toBeNull();
  source.text = 'Different\n\n```ts\n' + source.text + '\ncode'; flushSync();
  expect(document.querySelector('[data-testid=drawing-pending]')).toBeNull();
  expect(document.querySelector('[data-testid=paragraph-pending]')?.textContent).toContain('```mermaid');
  source.text = 'Done\n[BOITE_GOAL_COM'; flushSync();
  expect(document.body.textContent?.trim()).toBe('Done');
  appendText(source, 'PLETE]\n'); flushSync();
  expect(document.body.textContent?.trim()).toBe('Done');
});

test('a numbered list keeps one sequence across blank lines while streaming and after completion', () => {
  const source = $state({ text: 'Checklist\n\n1. **Prepare the release**\n   - Review the notes\n\n', live: true });
  mounted = mount(Prose, { target: document.body, props: {
    get text() { return source.text; }, get revision() { return textRevision(source); }, get live() { return source.live; },
  } });
  flushSync();
  const intro = document.querySelector('[data-testid=paragraph] > p');
  const items = () => [...document.querySelectorAll('ol > li')].map(item => item.firstElementChild?.textContent);
  expect(items()).toEqual(['Prepare the release']);

  appendText(source, '1. **Run the checks**\n\n   - Use a test account\n\n'); flushSync();
  expect(document.querySelector('[data-testid=paragraph] > p')).toBe(intro);
  expect(document.querySelectorAll('ol')).toHaveLength(1);
  expect(items()).toEqual(['Prepare the release', 'Run the checks']);
  expect(document.querySelector('ol > li:nth-child(2) > ul > li')?.textContent).toBe('Use a test account');

  appendText(source, '1. **Publish the notes**');
  source.live = false;
  flushSync();
  expect(document.querySelectorAll('ol')).toHaveLength(1);
  expect(items()).toEqual(['Prepare the release', 'Run the checks', 'Publish the notes']);
});

test('a view immediately above a streamed numbered list stays mounted', () => {
  const source = $state({ text: '~~~view\n<p>Preview</p>\n~~~\n1. First\n\n' });
  mounted = mount(Prose, { target: document.body, props: {
    get text() { return source.text; }, get revision() { return textRevision(source); }, live: true,
  } });
  flushSync();
  const view = document.querySelector('.md-view');
  expect(view).not.toBeNull();
  appendText(source, '1. Second\n\n');
  flushSync();
  expect(document.querySelector('.md-view')).toBe(view);
  expect(document.querySelectorAll('ol > li')).toHaveLength(2);
});

test('prose and a table above a streamed numbered list stay mounted', () => {
  const source = $state({ text: '# Plan\nRead the notes.\nKey | Value\n--- | ---\nLeft | Right\n1. First\n\n' });
  mounted = mount(Prose, { target: document.body, props: {
    get text() { return source.text; }, get revision() { return textRevision(source); }, live: true,
  } });
  flushSync();
  const prefix = () => [...document.querySelectorAll('[data-testid=paragraph] > :is(h3, p, table)')];
  const before = prefix();
  expect(before.map(element => element.tagName)).toEqual(['H3', 'P', 'TABLE']);
  appendText(source, '1. Second\n\n');
  flushSync();
  prefix().forEach((element, index) => expect(element).toBe(before[index]));
  expect(document.querySelectorAll('ol > li')).toHaveLength(2);
});

test('a word of a long block touches its last lines alone, and code reads the same once it ends', () => {
  const line = (at: number) => `  const value${at} = compute(${at}); // \`${at}\`\n`;
  const lines = Array.from({ length: 2000 }, (_, at) => line(at)).join('');
  for (const [open, close] of [['```ts\n', '```\n\n'], ['| a | b |\n', '\n']] as const) {
    const source = $state({ text: open + lines, live: true });
    mounted = mount(Prose, { target: document.body, props: {
      get text() { return source.text; }, get revision() { return textRevision(source); }, get live() { return source.live; },
    } });
    flushSync();
    const watch = new MutationObserver(() => undefined);
    watch.observe(document.body, { subtree: true, childList: true, characterData: true });
    appendText(source, 'const last'); flushSync();
    appendText(source, ' = 1;'); flushSync();
    const touched = watch.takeRecords();
    expect(touched.length).toBeGreaterThan(0);
    for (const { target, type } of touched) expect(type === 'characterData' ? target.textContent!.length : target.childNodes.length).toBeLessThan(1000);
    watch.disconnect();
    const drawn = document.querySelector('[data-testid=paragraph-pending]')!;
    expect(drawn.textContent).toContain('const last = 1;');
    if (open.startsWith('`')) {
      const written = drawn.querySelector('pre > code')!.textContent;
      appendText(source, '\n' + close); flushSync();
      expect(document.querySelector('[data-testid=paragraph] pre > code')?.textContent).toBe(written);
    }
    void unmount(mounted); document.body.innerHTML = '';
  }
  mounted = undefined;
});

test('a finished block of code keeps its nodes when the answer ends', () => {
  const source = $state({ text: '```ts\nconst a = 1;\n```\n\nDone', live: true });
  mounted = mount(Prose, { target: document.body, props: {
    get text() { return source.text; }, get revision() { return textRevision(source); }, get live() { return source.live; },
  } });
  flushSync();
  const code = document.querySelector('pre > code')!;
  expect(document.querySelectorAll('[data-testid=code-copy]')).toHaveLength(1);
  source.live = false; flushSync();
  expect(document.querySelector('pre > code')).toBe(code);
});
