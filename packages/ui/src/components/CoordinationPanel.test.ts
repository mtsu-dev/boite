import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import CoordinationPanel from './CoordinationPanel.svelte';

let component: ReturnType<typeof mount> | undefined;
let store: Store | undefined;
const settle = async () => { for (let index = 0; index < 20; index += 1) { await Promise.resolve(); flushSync(); } };

afterEach(async () => {
  if (component) await unmount(component);
  store?.client?.close();
  store?.detach();
  component = undefined;
  store = undefined;
  document.body.innerHTML = '';
});

async function show(principal: 'owner' | 'session' = 'owner'): Promise<Store> {
  store = new Store();
  store.attach(new FakeClient({ delayMs: 0, principal, coreId: `core-${principal}` }));
  await store.connect();
  await store.open('t-trace');
  component = mount(CoordinationPanel, { target: document.body, props: { store, threadId: 't-trace' } });
  await settle();
  return store;
}

test('an owner turns communication off and on, and sees what was sent without a budget', async () => {
  const active = await show();
  expect(active.coordination?.config.mode).toBe('brief');
  expect(active.coordinationDirectory).toBeNull();
  const panel = document.querySelector<HTMLDetailsElement>('[data-testid="coordination-panel"]')!;
  panel.open = true;
  panel.dispatchEvent(new Event('toggle'));
  await settle();
  expect(active.coordinationDirectory).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid="coordination-mode-off"]')!.click();
  await settle();
  expect(active.coordination?.config.mode).toBe('off');
  document.querySelector<HTMLButtonElement>('[data-testid="coordination-mode-on"]')!.click();
  await settle();
  expect(active.coordination?.config.mode).toBe('brief');
  const budget = document.querySelector('[data-testid="coordination-budget"]')?.textContent ?? '';
  expect(budget).toContain('0 messages sent this hour');
  expect(budget).toContain('Other agents woke this conversation 0 times this hour');
  expect(budget).not.toContain(' of ');

  const resources = document.querySelector<HTMLTextAreaElement>('[data-testid="coordination-resources"]')!;
  resources.value = 'Owns the UI';
  resources.dispatchEvent(new Event('input', { bubbles: true }));
  resources.dispatchEvent(new Event('blur'));
  await settle();
  expect(active.coordination?.config.resources).toBe('Owns the UI');
  expect(document.querySelector('[data-testid="coordination-pause-hint"]')?.textContent).toBe('Suspends the automatic delivery of messages until you resume coordination.');

  document.querySelector<HTMLButtonElement>('[data-testid="coordination-pause"]')!.click();
  await settle();
  expect(active.coordination?.config.paused).toBe(true);
});

test('the press that leaves the field is kept while the field is saved', async () => {
  const active = await show();
  const panel = document.querySelector<HTMLDetailsElement>('[data-testid="coordination-panel"]')!;
  panel.open = true;
  await settle();
  const client = active.client!;
  const call = client.call.bind(client);
  const answers: (() => void)[] = [];
  vi.spyOn(client, 'call').mockImplementation((async (name: string, params: never) => {
    if (name === 'collaboration.configure') await new Promise<void>(answer => { answers.push(answer); });
    return call(name as never, params);
  }) as typeof client.call);
  const resources = document.querySelector<HTMLTextAreaElement>('[data-testid="coordination-resources"]')!;
  resources.value = 'Owns the UI';
  resources.dispatchEvent(new Event('input', { bubbles: true }));
  resources.dispatchEvent(new Event('blur'));
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid="coordination-pause"]')!.click();
  await settle();
  answers.shift()!();
  await vi.waitFor(() => expect(answers).toHaveLength(1));
  answers.shift()!();
  await vi.waitFor(() => expect(active.coordination?.config).toMatchObject({ resources: 'Owns the UI', paused: true }));
});

test('a contact shows its status in the words the app speaks, not the raw value', async () => {
  const active = await show();
  const panel = document.querySelector<HTMLDetailsElement>('[data-testid="coordination-panel"]')!;
  panel.open = true;
  panel.dispatchEvent(new Event('toggle'));
  await settle();
  active.coordinationDirectory = {
    agents: [{ coreId: 'core-x', threadId: 't-x', title: 'Other', machine: 'box', resources: '', status: 'waiting', mode: 'team', project: 'Site', agent: 'codex gpt-6' }],
    unavailable: []
  };
  await settle();
  expect(document.querySelector('[data-testid="coordination-contact"] .contact-status')?.textContent).toBe('waiting for you');
  expect(document.querySelector('[data-testid="coordination-contact"] small')?.textContent).toBe('Site · box · codex gpt-6');
});

test('a paired device reads coordination but cannot change it', async () => {
  await show('session');
  expect(document.querySelector<HTMLButtonElement>('[data-testid="coordination-mode-on"]')?.disabled).toBe(true);
  expect(document.body.textContent).toContain('Only the owner can change coordination');
});

test('the summary follows Across projects and machines, and typed resources survive a refresh and a close', async () => {
  const active = await show();
  const summary = () => document.querySelector('.summary')?.textContent;
  await active.configureCoordination({ ...active.coordination!.config, remote: false });
  await settle();
  expect(summary()).toBe('Other agents of this project on this machine can find this conversation, read it and message it.');
  await active.configureCoordination({ ...active.coordination!.config, remote: true });
  await settle();
  expect(summary()).toBe('Other agents here and on linked machines can find this conversation, read it and message it.');

  document.querySelector<HTMLDetailsElement>('details.options')!.open = true;
  const resources = document.querySelector<HTMLTextAreaElement>('[data-testid="coordination-resources"]')!;
  resources.value = 'Owns the release notes and the changelog';
  resources.dispatchEvent(new Event('input', { bubbles: true }));
  // A refresh of the store while typing leaves the field alone.
  await active.loadCoordination('t-trace', false);
  await settle();
  expect(resources.value).toBe('Owns the release notes and the changelog');
  // Escape closes the dialog with no change event: what was typed is kept.
  await unmount(component!);
  component = undefined;
  await settle();
  expect(active.coordination?.config.resources).toBe('Owns the release notes and the changelog');
});

test('resources left before the settings arrive save nothing, so the saved mode and reach stay as they are', async () => {
  store = new Store();
  store.attach(new FakeClient({ delayMs: 0, principal: 'owner', coreId: 'core-owner' }));
  await store.connect();
  await store.open('t-trace');
  const configure = vi.spyOn(store, 'configureCoordination');
  component = mount(CoordinationPanel, { target: document.body, props: { store, threadId: 't-trace' } });
  flushSync();
  expect(store.coordination?.self.threadId).not.toBe('t-trace');
  document.querySelector<HTMLDetailsElement>('details.options')!.open = true;
  const resources = document.querySelector<HTMLTextAreaElement>('[data-testid="coordination-resources"]')!;
  resources.value = 'Owns the UI';
  resources.dispatchEvent(new Event('input', { bubbles: true }));
  resources.dispatchEvent(new Event('blur'));
  await settle();
  expect(configure).not.toHaveBeenCalled();
});
