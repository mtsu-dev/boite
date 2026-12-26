import { afterEach, describe, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import { strings } from '../lib/strings';
import { plainHttp } from '../test/plain-http';
import CommandProof from './CommandProof.svelte';
import MessageActions from './MessageActions.svelte';
import PlanCard from './PlanCard.svelte';
import Prose from './Prose.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

/** Each copy button of a conversation: how to reach it, and the text it owes the clipboard. */
const BUTTONS: Array<{ name: string; component: Component<any>; props: Record<string, unknown>; open?: string; button: string; text: string }> = [
  { name: 'a code block', component: Prose, props: { text: 'Run it:\n\n```sh\nbun run check\n```\n' }, button: '[data-testid=code-copy]', text: 'bun run check' },
  { name: 'a message', component: MessageActions, props: { text: () => 'The answer' }, button: '[data-testid=message-copy]', text: 'The answer' },
  { name: 'a plan', component: PlanCard, props: { plan: '# Trace tab\n\n1. Read.' }, button: '[data-testid=plan-copy]', text: '# Trace tab\n\n1. Read.' },
  { name: 'a proof\'s command', component: CommandProof, props: { proof: { command: 'cargo test', line: 'ok', note: 'All of it.' } }, open: '.result button', button: '.command button', text: 'cargo test' }
];

describe.each(BUTTONS)('the copy button of $name on a plain HTTP page', ({ component, props, open, button, text }) => {
  function click() {
    const store = { owner: false, connection: 'ready', threads: [], rowOf: () => undefined, reportError: vi.fn() };
    running = mount(component, { target: document.body, props: { store, threadId: 'thread', ...props } });
    flushSync();
    if (open) document.querySelector<HTMLButtonElement>(open)!.click();
    flushSync();
    const control = document.querySelector<HTMLButtonElement>(button)!;
    control.focus();
    control.click();
    return { control, store };
  }
  const label = (control: HTMLButtonElement) => `${control.textContent} ${control.getAttribute('aria-label') ?? ''}`;

  test('copies and says so', async () => {
    const copied = plainHttp();
    const { control, store } = click();
    await vi.waitFor(() => { flushSync(); expect(label(control)).toContain(strings.chat.copied); });
    expect(copied).toEqual([text]);
    expect(document.activeElement).toBe(control);
    expect(store.reportError).not.toHaveBeenCalled();
  });

  test('reports a refused copy, even right after one that worked', async () => {
    plainHttp();
    const { control, store } = click();
    await vi.waitFor(() => { flushSync(); expect(label(control)).toContain(strings.chat.copied); });
    vi.mocked(document.execCommand).mockReturnValue(false);
    control.click();
    await vi.waitFor(() => expect(store.reportError).toHaveBeenCalledWith(strings.errors.clipboard, 'minor'));
    flushSync();
    expect(label(control)).not.toContain(strings.chat.copied);
  });
});
