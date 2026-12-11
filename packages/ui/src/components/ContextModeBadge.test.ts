import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { resolveContextFor } from '@boite/contracts';
import ContextModeBadge from './ContextModeBadge.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

const codexLight = resolveContextFor({ protocol: 'codex-appserver', name: 'Codex' }, 'light')!;

test('the header badge opens what the agent kept on a tap or a click, without a hover', () => {
  running = mount(ContextModeBadge, { target: document.body, props: { mode: codexLight, testid: 'thread-context-mode' } });
  flushSync();
  const mark = document.querySelector<HTMLButtonElement>('[data-testid=thread-context-mode-detail]')!;
  expect(mark.tagName).toBe('BUTTON');
  expect(mark.getAttribute('aria-label')).toBe('About Light');
  mark.click();
  flushSync();
  const text = document.querySelector('[data-testid=thread-context-mode-detail-text]')!.textContent!;
  expect(text).toContain('Started with part of its instruction files');
  expect(text).toContain('Tools: all but the optional ones.');
});

test('the header badge opens from its words too, not its mark alone', () => {
  running = mount(ContextModeBadge, { target: document.body, props: { mode: codexLight, testid: 'thread-context-mode' } });
  flushSync();
  const words = document.querySelector<HTMLElement>('[data-testid=thread-context-mode] .label')!;
  expect(words.textContent).toBe('Light');
  words.click();
  flushSync();
  expect(document.querySelector('[data-testid=thread-context-mode-detail-text]')!.textContent).toContain('Started with part of its instruction files');
});

test('a list row, itself a button, keeps the detail as its tooltip', () => {
  running = mount(ContextModeBadge, { target: document.body, props: { mode: codexLight, compact: true } });
  flushSync();
  expect(document.querySelector('button')).toBeNull();
  expect(document.querySelector('[data-testid=context-mode]')!.getAttribute('title')).toContain('Started with part of');
});
