import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { AgentProfile } from '@boite/contracts';
import { askName, saveAgent } from '../../lib/agent-menu';
import { AgentsView } from '../../lib/agents.svelte';
import { confirm } from '../../lib/confirm.svelte';
import { FakeClient } from '../../lib/fake-client';
import { Store } from '../../lib/store.svelte';
import { TYPING_MS } from '../../lib/autosave.svelte';
import { workspace } from '../../lib/workspace.svelte';
import { strings } from '../../lib/strings';
import AgentEditor from './AgentEditor.svelte';
import AgentRuntimeSettings from './AgentRuntimeSettings.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  confirm.answer(false);
  if (mounted) await unmount(mounted);
  document.body.innerHTML = '';
});
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const profile: AgentProfile = {
  id: 'a-mira', name: 'Mira', domain: '', instructions: '', avatar: '', status: 'active',
  selection: { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' },
  revision: 1, createdAt: 1, updatedAt: 1,
};

/** A view whose saves go through `call`, each returning the record one revision on. */
function viewOf(record: AgentProfile, store: object) {
  const call = vi.fn(async (_method: string, params: { value: Partial<AgentProfile> }) => ({ ...record, ...params.value, revision: record.revision + call.mock.calls.length }));
  // A stub store is the owner's, as a desktop's.
  if (!('owner' in store)) Object.assign(store, { owner: true });
  const view = { snapshot: { profiles: [record], limits: {} }, store, call, save: (method: string, params: () => { value: Partial<AgentProfile> }) => call(method, params()), pending: false };
  return { call, view: view as unknown as AgentsView };
}
async function pickArchived() {
  // jsdom runs no animation: end the closing one a previous pick started.
  for (const closing of document.querySelectorAll('.closing')) closing.dispatchEvent(new Event('animationend'));
  await settle();
  document.querySelector<HTMLButtonElement>('.agent-field .trigger')?.click();
  await settle();
  // The menu's public value selects the removal state on touch and desktop.
  document.querySelector<HTMLElement>('[data-value="archived"]')!.click();
  await settle();
}

test('archiving still asks for the stored agent name, a cancelled archive saves nothing, and a confirmed one saves by itself', async () => {
  const { call, view } = viewOf(profile, { accounts: [], providerOf: () => undefined, projects: [] });
  mounted = mount(AgentEditor, { target: document.body, props: { view, record: profile, embedded: true, ondone() {}, oncancel() {} } });
  await settle();
  expect(document.querySelector('[data-testid="agent-save"]')).toBeNull();
  const name = document.querySelector<HTMLInputElement>('[data-testid="agent-name"]')!;
  name.value = 'Renamed Mira';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  name.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(call).toHaveBeenCalledOnce();
  expect(call.mock.calls[0]![1]).toMatchObject({ id: profile.id, expectedRevision: 1, value: { name: 'Renamed Mira', status: 'active' } });

  await pickArchived();
  expect(call).toHaveBeenCalledOnce();
  expect(confirm.current?.requiredText).toBe('Mira');
  confirm.typed = 'Renamed Mira'; confirm.answer(true); await settle();
  expect(call).toHaveBeenCalledOnce();
  confirm.answer(false); await settle();
  expect(call).toHaveBeenCalledOnce();
  await pickArchived();
  confirm.typed = 'Mira'; confirm.answer(true); await settle();
  expect(call).toHaveBeenCalledTimes(2);
  expect(call.mock.calls[1]![0]).toBe('agents.profile.save');
  expect(call.mock.calls[1]![1]).toMatchObject({ id: profile.id, expectedRevision: 2, value: { name: 'Renamed Mira', status: 'archived' } });
});

test('an edit sends back the projects an older Boite still holds for the mochi, and a mochi without any sends none', async () => {
  for (const projectIds of [['p-notes', 'core-b/p-ledger'], []]) {
    const record = { ...profile, projectIds };
    const { call, view } = viewOf(record, { accounts: [], providerOf: () => undefined, projects: [] });
    mounted = mount(AgentEditor, { target: document.body, props: { view, record, embedded: true, ondone() {}, oncancel() {} } });
    await settle();
    const name = document.querySelector<HTMLInputElement>('[data-testid="agent-name"]')!;
    name.value = 'Renamed Mira';
    name.dispatchEvent(new Event('input', { bubbles: true }));
    name.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
    expect(call).toHaveBeenCalledOnce();
    expect((call.mock.calls[0]![1] as { value: AgentProfile }).value.projectIds).toEqual(projectIds.length ? projectIds : undefined);
    await unmount(mounted);
    mounted = undefined;
  }
});

test('an imported picture is stored on the agent machine, worn and saved in place of the robot; the dice bring a robot back', async () => {
  const gif = 'data:image/gif;base64,R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==';
  // The owner's editor also lists the mochi's connectors: none here, and no change to follow.
  const put = vi.fn(async (method: string, _params: { dataUrl: string }) => method === 'mcp.agent.list' ? { connectors: [] } : { avatar: 'img:00112233aabbccdd' });
  const { call, view } = viewOf(profile, { accounts: [], providerOf: () => undefined, projects: [], client: { call: put, on: () => () => {} }, connection: 'ready' });
  mounted = mount(AgentEditor, { target: document.body, props: { view, record: profile, embedded: true, ondone() {}, oncancel() {} } });
  await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid="agent-picture-input"]')!;
  Object.defineProperty(input, 'files', { configurable: true, value: [new File([Uint8Array.from(atob(gif.split(',')[1]!), c => c.charCodeAt(0))], 'cat.gif', { type: 'image/gif' })] });
  input.dispatchEvent(new Event('change', { bubbles: true }));
  await vi.waitFor(() => expect(call).toHaveBeenCalledOnce());
  // A small GIF goes as it is, animation and all.
  expect(put).toHaveBeenCalledWith('agents.picture.put', { dataUrl: gif });
  expect(call.mock.calls[0]![1]).toMatchObject({ id: profile.id, value: { avatar: 'img:00112233aabbccdd' } });
  await settle();
  expect(document.querySelector<HTMLImageElement>('.agent-portrait img.agent-picture')?.src).toBe(gif);

  document.querySelector<HTMLButtonElement>('[data-testid="robot-shuffle"]')!.click();
  await settle();
  expect(call).toHaveBeenCalledTimes(2);
  expect((call.mock.calls[1]![1] as { value: AgentProfile }).value.avatar).toMatch(/^bot:/);
  expect(document.querySelector('.agent-portrait img.agent-picture')).toBeNull();
});

const idle = async () => { await settle(); await new Promise(resolve => setTimeout(resolve, 10)); await settle(); };
let cleanup: (() => Promise<void>) | null = null;
afterEach(async () => { await cleanup?.(); cleanup = null; });

test('an agent\'s identity and model, edited side by side in its Settings tab, both save by themselves', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  // Claude's models are read when first asked for, as the picker would.
  await store.probeModels('claude', 'a-claude-main');
  await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', selection: { providerId: 'claude', accountId: 'a-claude-main', model: 'claude-opus-5-5', effort: null, permissionMode: 'default' }, status: 'active' } });
  const view = new AgentsView(store);
  await view.refresh();
  const profile = () => view.snapshot!.profiles[0]!;
  const editor = mount(AgentEditor, { target: document.body, props: { view, record: profile(), embedded: true, ondone: () => {}, oncancel: () => {} } });
  const runtime = mount(AgentRuntimeSettings, { target: document.body, props: { view, agent: profile() } });
  cleanup = async () => { await unmount(runtime); await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  expect(document.querySelector('[data-testid=agent-editor] [data-testid=agent-save]')).toBeNull();

  const name = document.querySelector<HTMLInputElement>('[data-testid=agent-name]')!;
  name.value = 'Ada Lovelace';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  // Typing waits for a pause before it saves.
  await idle();
  expect(profile().name).toBe('Ada');
  await new Promise(resolve => setTimeout(resolve, TYPING_MS + 50));
  await idle();
  expect(profile().name).toBe('Ada Lovelace');

  // The runtime card moves the revision; the next identity edit still saves on top of it.
  document.querySelector<HTMLButtonElement>('[data-testid=agent-runtime] [data-testid=composer-picker]')!.click();
  await settle();
  // The rail's Claude tile shows its column.
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] .tile[data-provider="claude"]')?.click();
  await settle();
  document.querySelector<HTMLButtonElement>('[data-model="claude-sonnet-5-5"]')!.click();
  await idle();
  const domain = document.querySelector<HTMLInputElement>('[data-testid=agent-editor] input[maxlength="500"]')!;
  domain.value = 'Review';
  domain.dispatchEvent(new Event('input', { bubbles: true }));
  domain.dispatchEvent(new Event('change', { bubbles: true }));
  await idle();
  expect([profile().name, profile().domain, profile().selection.model]).toEqual(['Ada Lovelace', 'Review', 'claude-sonnet-5-5']);
  expect(document.querySelector<HTMLElement>('[data-testid=agent-editor] [data-testid=save-status]')?.dataset.state).toBe('saved');

  // The list's menu renames and pauses it meanwhile: the form follows both, and its next edit saves on top rather than being refused as stale.
  expect(await saveAgent(view, profile().id, { name: 'Ada L.', status: 'paused' }, store)).toBe(true);
  await idle();
  expect(name.value).toBe('Ada L.');
  domain.value = 'Reviews';
  domain.dispatchEvent(new Event('input', { bubbles: true }));
  domain.dispatchEvent(new Event('change', { bubbles: true }));
  await idle();
  expect([profile().name, profile().domain, profile().status]).toEqual(['Ada L.', 'Reviews', 'paused']);
  expect(document.querySelector<HTMLElement>('[data-testid=agent-editor] [data-testid=save-status]')?.dataset.state).toBe('saved');

  // A name cleared while typing is never sent.
  name.value = '  ';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  name.dispatchEvent(new Event('change', { bubbles: true }));
  await idle();
  expect(document.querySelector<HTMLElement>('[data-testid=agent-editor] [data-testid=save-status]')?.dataset.state).toBe('invalid');
  expect(profile().name).toBe('Ada L.');
});

test('a paired device reads a mochi\'s identity without editing it, and the name stops at the core\'s limit', async () => {
  const client = new FakeClient({ delayMs: 0, principal: 'session' });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const view = new AgentsView(store);
  await view.refresh();
  const record: AgentProfile = { id: 'agent-phone', revision: 1, createdAt: 1, updatedAt: 1, name: 'Phone Test', domain: '', instructions: 'Sum up the issues.', avatar: '', selection: { providerId: 'echo', accountId: 'a-echo', model: null, effort: null, permissionMode: 'default' }, status: 'active' } as AgentProfile;
  const editor = mount(AgentEditor, { target: document.body, props: { view, record, embedded: true, ondone: () => {}, oncancel: () => {} } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  const name = document.querySelector<HTMLInputElement>('[data-testid=agent-name]')!;
  expect(name.readOnly).toBe(true);
  expect(name.maxLength).toBe(100);
  expect(document.querySelector<HTMLTextAreaElement>('[data-testid=agent-instructions]')!.readOnly).toBe(true);
  expect(document.querySelector<HTMLInputElement>('[data-testid=agent-domain]')!.readOnly).toBe(true);
  expect(document.querySelector<HTMLButtonElement>('[data-testid=robot-shuffle]')!.disabled).toBe(true);
});

test('a new mochi is free to act: it is created with full access unless the owner picks another mode', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const view = new AgentsView(store);
  await view.refresh();
  let created: AgentProfile | null = null;
  const editor = mount(AgentEditor, { target: document.body, props: { view, ondone: (agent: AgentProfile) => { created = agent; }, oncancel: () => {} } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  expect(document.querySelector('[data-testid=agent-runtime]')?.textContent).toContain('Auto');
  // The row says what Auto lets it do, not only its word.
  expect(document.querySelector('[data-testid=agent-permission-hint]')?.textContent).toBe('Runs all but what the agent flags as risky, anywhere on this computer');
  // No project to pick: a personal mochi reaches every active project of its machine.
  expect(document.querySelector('[data-testid^=agent-project]')).toBeNull();
  const name = document.querySelector<HTMLInputElement>('[data-testid=agent-name]')!;
  name.value = 'Nova';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  await idle();
  document.querySelector<HTMLButtonElement>('[data-testid=agent-save]')!.click();
  await idle();
  await vi.waitFor(() => expect(created).not.toBeNull());
  expect(created!.selection.permissionMode).toBe('bypassPermissions');
  expect(created!.projectIds ?? []).toEqual([]);
});

test('Escape leaves the New mochi form as Cancel does, unless something inside took it first', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const view = new AgentsView(store);
  await view.refresh();
  let cancelled = 0;
  const editor = mount(AgentEditor, { target: document.body, props: { view, ondone: () => {}, oncancel: () => { cancelled += 1; } } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  const name = document.querySelector<HTMLInputElement>('[data-testid=agent-name]')!;
  const taken = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  taken.preventDefault();
  name.dispatchEvent(taken);
  expect(cancelled).toBe(0);
  name.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  expect(cancelled).toBe(1);
});

test('Rename opens a mochi\'s settings with its name selected, ready to type over; Edit leaves the keyboard alone', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', selection: { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' }, status: 'active' } });
  const view = new AgentsView(store);
  await view.refresh();
  const profile = view.snapshot!.profiles[0]!;
  let editor = mount(AgentEditor, { target: document.body, props: { view, record: profile, embedded: true, ondone: () => {}, oncancel: () => {} } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  expect(document.activeElement?.getAttribute('data-testid')).not.toBe('agent-name');
  await unmount(editor);
  askName(profile.id);
  editor = mount(AgentEditor, { target: document.body, props: { view, record: profile, embedded: true, ondone: () => {}, oncancel: () => {} } });
  await idle();
  const name = document.querySelector<HTMLInputElement>('[data-testid=agent-name]')!;
  expect(document.activeElement).toBe(name);
  expect([name.selectionStart, name.selectionEnd]).toEqual([0, 3]);
});

test('the New mochi form names this computer as the rest of the app does, not by its default label', async () => {
  // An instance, as a real store: the form's state keeps it as it is, unproxied.
  const store = Object.assign(new (class {})(), { accounts: [], providerOf: () => undefined, projects: [], connection: 'ready', localCore: true, core: { hostname: 'desk-pc' } });
  const { view } = viewOf(profile, store);
  workspace.machines = [{ id: 'local', label: strings.machines.local, store: store as unknown as Store }];
  try {
    mounted = mount(AgentEditor, { target: document.body, props: { view, record: null, embedded: true, ondone() {}, oncancel() {} } });
    await settle();
    const field = document.querySelector('[data-testid="agent-machine"]')!.textContent!;
    expect(field).toContain('desk-pc');
    expect(field).not.toContain(strings.machines.local);
  } finally { workspace.machines = []; }
});
