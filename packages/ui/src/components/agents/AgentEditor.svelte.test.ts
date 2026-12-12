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

test('an agent is entrusted projects of its machine from its main options, the drafts aside', async () => {
  const projects = [{ id: 'p-game', name: 'Game', kind: 'project' }, { id: 'p-drafts', name: 'Drafts', kind: 'drafts' }, { id: 'p-site', name: 'Site', kind: 'project' }];
  const { call, view } = viewOf(profile, { accounts: [], providerOf: () => undefined, projects, draftsProject: projects[1] });
  mounted = mount(AgentEditor, { target: document.body, props: { view, record: { ...profile, projectIds: ['p-site'] }, embedded: true, ondone() {}, oncancel() {} } });
  await settle();
  const field = document.querySelector('[data-testid="agent-projects"]')!;
  // Main options: not folded under More options.
  expect(field.closest('details')).toBeNull();
  const chips = () => Array.from(field.querySelectorAll('[data-testid^="agent-project-chip-"]')).map(c => c.textContent?.trim());
  // Folded, the list shows the checked project alone and the count.
  expect(chips()).toEqual(['Site']);
  expect(field.querySelector('.agent-chip-check')).toBeNull();
  expect(field.querySelector('[data-testid="agent-projects-checked"]')!.textContent).toBe('1 project checked');
  expect(field.textContent).toContain('follows their conversations');
  const toggle = field.querySelector<HTMLButtonElement>('[data-testid="agent-projects-toggle"]')!;
  expect([toggle.textContent, toggle.getAttribute('aria-expanded')]).toEqual([strings.agents.projectsAdd, 'false']);
  toggle.click();
  await settle();
  expect([toggle.textContent, toggle.getAttribute('aria-expanded')]).toEqual([strings.agents.projectsClose, 'true']);
  expect(Array.from(field.querySelectorAll('.agent-chip-check')).map(c => c.textContent?.trim())).toEqual(['Game', 'Site']);
  expect(call).not.toHaveBeenCalled();
  expect(document.querySelector<HTMLInputElement>('[data-testid="agent-project-p-site"]')!.checked).toBe(true);
  document.querySelector<HTMLInputElement>('[data-testid="agent-project-p-game"]')!.click();
  document.querySelector<HTMLInputElement>('[data-testid="agent-project-p-site"]')!.click();
  // Both ticks land in one save, sent once the second is in.
  await settle();
  expect(call).toHaveBeenCalledOnce();
  expect(call).toHaveBeenCalledWith('agents.profile.save', expect.objectContaining({ value: expect.objectContaining({ projectIds: ['p-game'] }) }));
  expect(chips()).toEqual(['Game']);
  // Folding saves nothing and keeps what was checked.
  toggle.click();
  await settle();
  expect(field.querySelector('.agent-chip-check')).toBeNull();
  expect(chips()).toEqual(['Game']);
  expect(call).toHaveBeenCalledOnce();
});

test('folded projects read by machine, each with a cross that takes it off; a machine out of reach keeps its own, removable; a row folds', async () => {
  const projects = [{ id: 'p-game', name: 'Game', kind: 'project' }, { id: 'p-site', name: 'Site', kind: 'project' }];
  const { call, view } = viewOf(profile, { accounts: [], providerOf: () => undefined, projects, group: null });
  mounted = mount(AgentEditor, { target: document.body, props: { view, record: { ...profile, projectIds: ['p-site', 'core-gone/p-old'] }, embedded: true, ondone() {}, oncancel() {} } });
  await settle();
  const field = document.querySelector('[data-testid="agent-projects"]')!;
  const group = (id: string) => Array.from(field.querySelectorAll(`[data-testid="agent-projects-picked-${id}"] [data-testid^="agent-project-chip-"]`)).map(c => c.textContent?.trim());
  // The machine left the group: its grant stays shown under its name and can be taken off.
  expect([group('local'), group('core-gone')]).toEqual([['Site'], ['p-old']]);
  expect(field.querySelector('[data-testid="agent-projects-picked-core-gone"]')!.textContent).toContain('core-gone');
  expect(field.querySelector('[data-testid="agent-projects-checked"]')!.textContent).toBe('2 projects checked');

  // Unfolded, each machine is a row that says how many of its projects are checked; those holding a checked project are open.
  const toggle = field.querySelector<HTMLButtonElement>('[data-testid="agent-projects-toggle"]')!;
  toggle.click();
  await settle();
  const row = field.querySelector<HTMLButtonElement>('[data-testid="agent-project-open-local"]')!;
  expect([row.getAttribute('aria-expanded'), field.querySelector('[data-testid="agent-project-open-core-gone"]')!.getAttribute('aria-expanded')]).toEqual(['true', 'true']);
  expect(field.querySelector('[data-testid="agent-project-count-local"]')!.textContent).toBe('1 / 2');
  expect(field.querySelector('[data-testid="agent-project-machine-core-gone"]')!.textContent).toContain(strings.agents.projectsOutsideGroup);
  expect(field.querySelector<HTMLInputElement>('[data-testid="agent-project-core-gone/p-old"]')!.disabled).toBe(false);
  row.click();
  await settle();
  expect(row.getAttribute('aria-expanded')).toBe('false');
  expect(field.querySelector('[data-testid="agent-project-p-game"]')).toBeNull();
  expect(field.querySelector('[data-testid="agent-project-all-local"]')).toBeNull();
  // A filter opens every row it finds a project in.
  const filter = field.querySelector<HTMLInputElement>('[data-testid="agent-projects-filter"]')!;
  filter.value = 'gam';
  filter.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(Array.from(field.querySelectorAll('.agent-chip-check')).map(c => c.textContent?.trim())).toEqual(['Game']);
  toggle.click();
  await settle();
  expect(call).not.toHaveBeenCalled();

  const cross = field.querySelector<HTMLButtonElement>('[data-testid="agent-project-remove-core-gone/p-old"]')!;
  expect(cross.getAttribute('aria-label')).toBe('Remove p-old');
  cross.click();
  await settle();
  expect(call).toHaveBeenCalledOnce();
  expect(call).toHaveBeenLastCalledWith('agents.profile.save', expect.objectContaining({ value: expect.objectContaining({ projectIds: ['p-site'] }) }));
  expect(field.querySelector('[data-testid="agent-projects-picked-core-gone"]')).toBeNull();
  expect(field.querySelector('[data-testid="agent-projects-checked"]')!.textContent).toBe('1 project checked');
});
test('a filter narrows the projects, Select all and None act only on the boxes it shows, and a project at a disk root reads its path', async () => {
  const projects = [
    { id: 'p-game', name: 'Game', path: '/home/u/game', kind: 'project' }, { id: 'p-site', name: 'Site', path: '/srv/site', kind: 'project' },
    { id: 'p-root', name: '', path: '/', kind: 'project' }, { id: 'p-book', name: 'Gamebook', path: '/home/u/gamebook', kind: 'project' },
  ];
  const { call, view } = viewOf(profile, { accounts: [], providerOf: () => undefined, projects });
  mounted = mount(AgentEditor, { target: document.body, props: { view, record: { ...profile, projectIds: ['p-site'] }, embedded: true, ondone() {}, oncancel() {} } });
  await settle();
  const field = document.querySelector('[data-testid="agent-projects"]')!;
  field.querySelector<HTMLButtonElement>('[data-testid="agent-projects-toggle"]')!.click();
  await settle();
  const names = () => Array.from(field.querySelectorAll('.agent-chip-check')).map(c => c.textContent?.trim());
  const saved = () => (call.mock.lastCall![1] as { value: AgentProfile }).value.projectIds;
  const filter = field.querySelector<HTMLInputElement>('[data-testid="agent-projects-filter"]')!;
  const type = async (text: string) => { filter.value = text; filter.dispatchEvent(new Event('input', { bubbles: true })); await settle(); };
  // The core names a project after its folder: at the disk's root it has none, and the box reads the path.
  expect(names()).toEqual(['Game', 'Site', '/', 'Gamebook']);
  expect(field.querySelector('[data-testid="agent-projects-checked"]')!.textContent).toBe('1 project checked');
  expect(field.querySelector('[data-testid="agent-project-count-local"]')!.textContent).toBe('1 / 4');

  await type('GAME');
  expect(names()).toEqual(['Game', 'Gamebook']);
  field.querySelector<HTMLButtonElement>('[data-testid="agent-project-all-local"]')!.click();
  await settle();
  // Site, checked and out of the filter's sight, stays; the root project, hidden, stays unchecked.
  expect(saved()).toEqual(['p-site', 'p-game', 'p-book']);
  expect(field.querySelector('[data-testid="agent-projects-checked"]')!.textContent).toBe('3 projects checked');
  expect(field.querySelector('[data-testid="agent-project-count-local"]')!.textContent).toBe('3 / 4');
  expect(field.querySelector<HTMLButtonElement>('[data-testid="agent-project-all-local"]')!.disabled).toBe(true);
  field.querySelector<HTMLButtonElement>('[data-testid="agent-project-none-local"]')!.click();
  await settle();
  expect(saved()).toEqual(['p-site']);

  // A filter that hides every project of a machine hides the machine and says nothing matches.
  await type('nothing like it');
  expect(field.querySelector('[data-testid="agent-project-machine-local"]')).toBeNull();
  expect(field.querySelector('[data-testid="agent-projects-none"]')!.textContent).toBe(strings.agents.projectsNoMatch);
});

test('projects of other group machines can be selected independently and revoked while unavailable', async () => {
  const opened: { store: Store; client: FakeClient }[] = [];
  for (const id of ['host', 'remote', 'unrelated']) {
    const client = new FakeClient({ delayMs: 0, coreId: `core-${id}`, coreName: id, publicUrl: `https://${id}.test` });
    const store = new Store();
    store.attach(client);
    await store.connect();
    opened.push({ store, client });
  }
  cleanup = async () => {
    workspace.machines = [];
    for (const { store, client } of opened) { store.detach(); client.close(); }
  };
  const [host, remote] = opened;
  await host!.store.createGroup('Home');
  const { invite } = await host!.client.call('group.invite', {});
  await remote!.store.joinGroup(invite);
  await vi.waitFor(() => expect(host!.store.group?.cores).toHaveLength(2));
  await remote!.store.saveSettings({ groupBots: true });
  workspace.machines = opened.map(({ store }, i) => ({ id: String(i), label: ['Host', 'Remote', 'Unrelated'][i]!, store }));
  const local = host!.store.projects.find(p => p.kind !== 'drafts')!;
  const remoteId = `core-remote/${local.id}`;
  expect(remote!.store.projects.some(p => p.id === local.id)).toBe(true);
  const { call, view } = viewOf(profile, host!.store);
  mounted = mount(AgentEditor, { target: document.body, props: { view, record: profile, embedded: true, ondone() {}, oncancel() {} } });
  await settle();
  const field = document.querySelector('[data-testid="agent-projects"]')!;
  const check = (id: string) => field.querySelector<HTMLInputElement>(`[data-testid="agent-project-${id}"]`);
  // Equal project ids on two cores remain separate grants.
  expect(check(remoteId)).not.toBeNull();
  expect(field.textContent).toContain('Remote');
  expect(field.textContent).not.toContain('Unrelated');
  expect(field.querySelector('input[data-testid*="drafts"]')).toBeNull();
  check(local.id)!.click(); check(remoteId)!.click();
  await settle();
  expect(call).toHaveBeenLastCalledWith('agents.profile.save', expect.objectContaining({ value: expect.objectContaining({ projectIds: [local.id, remoteId] }) }));
  // Permission belongs to the target. Its checked grants can still be taken back.
  await remote!.store.saveSettings({ groupBots: false });
  await settle();
  expect(field.textContent).toContain(strings.machines.groupBots);
  expect(check(remoteId)!.disabled).toBe(false);
  check(remoteId)!.click(); await settle();
  expect(check(remoteId)!.disabled).toBe(true);
  expect(call).toHaveBeenLastCalledWith('agents.profile.save', expect.objectContaining({ value: expect.objectContaining({ projectIds: [local.id] }) }));
  await remote!.store.saveSettings({ groupBots: true });
  await settle();
  check(remoteId)!.click(); await settle();
  remote!.store.connection = 'closed';
  await settle();
  expect(field.textContent).toContain(strings.agents.machineOffline);
  expect(check(remoteId)!.checked).toBe(true);
  check(remoteId)!.click(); await settle();
  expect(check(remoteId)!.disabled).toBe(true);

  // A stale second connection must not mask the live one to the same core.
  remote!.store.connection = 'ready';
  const stale = new Store();
  stale.group = remote!.store.group;
  stale.projects = remote!.store.projects;
  workspace.machines = [{ id: 'stale', label: 'Remote offline', store: stale }, ...workspace.machines];
  await settle();
  expect.soft(check(remoteId)!.disabled).toBe(false);
  workspace.machines = workspace.machines.filter(m => m.store !== stale);
  // The owner of the bot may entrust projects visible through a paired connection.
  remote!.store.principal = 'session';
  await settle();
  expect.soft(check(remoteId)!.disabled).toBe(false);
  remote!.store.principal = 'owner';
  await settle();
  check(remoteId)!.click(); await settle();
  // Leaving the group revokes access, but the saved grant can still be removed.
  host!.store.group = null;
  await settle();
  expect.soft(check(remoteId)).not.toBeNull();
  expect(field.textContent).toContain(strings.agents.projectsOutsideGroup);
  expect(field.querySelectorAll('[data-testid="agent-project-machine-core-remote"] input')).toHaveLength(1);
  check(remoteId)?.click(); await settle();
  expect(call).toHaveBeenLastCalledWith('agents.profile.save', expect.objectContaining({ value: expect.objectContaining({ projectIds: [local.id] }) }));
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
  // Nothing checked yet: the projects start unfolded, every box at hand.
  expect(document.querySelector('[data-testid=agent-projects-toggle]')?.getAttribute('aria-expanded')).toBe('true');
  const first = store.projects.find(p => p.kind !== 'drafts')!;
  expect(document.querySelector<HTMLInputElement>(`[data-testid="agent-project-${first.id}"]`)?.checked).toBe(false);
  expect(document.querySelector('[data-testid=agent-projects-picked]')).toBeNull();
  const name = document.querySelector<HTMLInputElement>('[data-testid=agent-name]')!;
  name.value = 'Nova';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  await idle();
  document.querySelector<HTMLButtonElement>('[data-testid=agent-save]')!.click();
  await idle();
  await vi.waitFor(() => expect(created).not.toBeNull());
  expect(created!.selection.permissionMode).toBe('bypassPermissions');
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
