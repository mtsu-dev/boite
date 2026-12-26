import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import BrainPage from './BrainPage.svelte';
import type { Store } from '../lib/store.svelte';
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../lib/client';

let mounted: Record<string, unknown> | null = null;

/** The Hooks card under the brain asks for its own status and listens for runs; these tests are about the brain. */
function client(call: (method: string, params?: never) => Promise<unknown>) {
  return { call: async (method: string, params?: never) => method === 'hooks.status' ? { since: 0, providers: [], recent: [] } : call(method, params), on: () => () => {} };
}
afterEach(() => {
  if (mounted) unmount(mounted, { outro: false });
  mounted = null;
  document.body.innerHTML = '';
});

test('Windows link failures explain Developer Mode and retry the saved configuration', async () => {
  const config = { path: 'C:/brain', enabled: true, globalInstructions: true, boiteGuide: false };
  const call = vi.fn(async (method: string) => ({ config, entries: [], problems: [], git: null, lastSync: null,
    links: [{ name: 'Codex', path: 'C:/Users/user/.codex/AGENTS.md', state: method === 'brain.configure' ? 'linked' : 'blocked',
      error: method === 'brain.configure' ? null : 'EPERM: symlink', ...(method === 'brain.configure' ? {} : { remedy: 'windows-developer-mode' }) }] }));
  const store = { client: client(call), owner: true, connection: 'ready', keep: vi.fn() } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-link-help"]')?.textContent).toContain('Developer Mode'); });
  expect(document.querySelector('[data-testid="brain-link-help"]')?.textContent).toContain('ms-settings:developers');
  expect(document.querySelector('[data-testid="brain-link-help"]')?.textContent).toContain('Win+R');
  document.querySelector<HTMLButtonElement>('[data-testid="brain-link-retry"]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-link-help"]')).toBeNull(); });
  expect(call).toHaveBeenCalledWith('brain.configure', config);
  expect(document.querySelector<HTMLInputElement>('[data-testid="brain-global"]')!.checked).toBe(true);
});

test('restoration problems remain visible after disconnecting the folder', async () => {
  const call = vi.fn(async (method: string) => ({ config: { path: null, enabled: false }, entries: [], problems: [], git: null, lastSync: null,
    links: method === 'brain.configure' ? [] : [{ name: 'Codex', path: '/home/user/.codex/AGENTS.md', state: 'blocked', error: 'Restore pending; original backup preserved' }] }));
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  await vi.waitFor(() => { flushSync(); expect([...document.querySelectorAll('[role="alert"]')].some(alert => alert.textContent?.includes('original backup preserved'))).toBe(true); });
  expect(document.querySelector('[data-testid="brain-link-help"]')?.textContent).not.toContain('Developer Mode');
  document.querySelector<HTMLButtonElement>('[data-testid="brain-link-retry"]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-link-help"]')).toBeNull(); });
  expect(call).toHaveBeenCalledWith('brain.configure', { path: null, enabled: false });
});

test.each(['enabled', 'global', 'guide'])('a refused %s change keeps the saved switch state and shows the error', async name => {
  const call = vi.fn(async (method: string) => {
    if (method === 'brain.configure') throw new Error('Could not save brain settings');
    return { config: { path: '/work/brain', enabled: true }, entries: [], problems: [], git: null, lastSync: null };
  });
  const store = { client: client(call), owner: true, connection: 'ready' } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-testid="brain-enabled"]')).not.toBeNull();
  });
  const control = document.querySelector<HTMLInputElement>(`[data-testid="brain-${name}"]`)!;
  expect(control).not.toBeNull();
  control.click();
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('Could not save brain settings');
  });
  // The guide is on until turned off, so its saved state is checked too.
  expect(control.checked).toBe(name !== 'global');
  expect(call).toHaveBeenCalledWith('brain.configure', {
    enabled: { path: '/work/brain', enabled: false },
    global: { path: '/work/brain', enabled: true, globalInstructions: true },
    guide: { path: '/work/brain', enabled: true, boiteGuide: false },
  }[name]);
});

test('automatic pull controls save their policy and preserve it when sharing changes', async () => {
  let config = { path: '/work/brain', enabled: true, autoPull: { onStartup: false, intervalMinutes: 0 } };
  const call = vi.fn(async (method: string, params?: typeof config) => {
    if (method === 'brain.configure') config = params!;
    return { config, entries: [], problems: [], git: { upstream: 'origin/main' }, lastSync: null };
  });
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  const control = (name: string) => document.querySelector<HTMLInputElement>(`[data-testid="brain-${name}"]`)!;
  await vi.waitFor(() => { flushSync(); expect(control('startup')).not.toBeNull(); });
  config = { ...config, enabled: false };
  control('refresh').click();
  await vi.waitFor(() => { flushSync(); expect(control('enabled').checked).toBe(false); expect(control('startup').disabled).toBe(false); });
  control('startup').click();
  await vi.waitFor(() => { flushSync(); expect(config.autoPull.onStartup).toBe(true); expect(control('startup').disabled).toBe(false); });
  expect(config.enabled).toBe(false);
  control('periodic').click();
  await vi.waitFor(() => { flushSync(); expect(config.autoPull.intervalMinutes).toBe(15); expect(control('periodic').disabled).toBe(false); });
  control('interval').value = '30';
  control('interval').dispatchEvent(new Event('change', { bubbles: true }));
  await vi.waitFor(() => { flushSync(); expect(config.autoPull.intervalMinutes).toBe(30); expect(control('enabled').disabled).toBe(false); });
  control('enabled').click();
  await vi.waitFor(() => { flushSync(); expect(config.enabled).toBe(true); });
  expect(config.autoPull).toEqual({ onStartup: true, intervalMinutes: 30 });
});

test('a change made elsewhere shows at once, and the next switch writes the configuration the core holds', async () => {
  let configured: ((config: unknown) => void) | undefined;
  const call = vi.fn(async (method: string, params?: unknown) => method === 'brain.configure'
    ? { config: params, entries: [], problems: [], git: null, lastSync: null }
    : { config: { path: '/work/brain', enabled: true, globalInstructions: false, boiteGuide: true }, entries: [], problems: [], git: null, lastSync: null });
  const store = {
    client: { ...client(call as never), on: (event: string, handler: (config: unknown) => void) => { if (event === 'brain.configured') configured = handler; return () => {}; } },
    owner: true, connection: 'ready', keep: vi.fn(async () => undefined)
  } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector<HTMLInputElement>('[data-testid="brain-global"]')?.checked).toBe(false); });
  // The default machine's copy turned the instructions on.
  configured!({ path: '/work/brain', enabled: true, globalInstructions: true, boiteGuide: true });
  flushSync();
  expect(document.querySelector<HTMLInputElement>('[data-testid="brain-global"]')!.checked).toBe(true);
  document.querySelector<HTMLInputElement>('[data-testid="brain-guide"]')!.click();
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('brain.configure', expect.objectContaining({ globalInstructions: true, boiteGuide: false })));
});

test('another folder chosen elsewhere reads that folder again, not only its switches', async () => {
  let configured: ((config: unknown) => void) | undefined;
  const first = { config: { path: '/work/brain', enabled: true }, entries: [{ kind: 'instructions', name: 'OLD-AGENTS.md', path: 'OLD-AGENTS.md', description: '', error: null }], problems: [], git: null, lastSync: null };
  const second = { config: { path: '/other/brain', enabled: true }, entries: [], problems: [], git: null, lastSync: null };
  let current: unknown = first;
  const call = vi.fn(async () => current);
  const store = {
    client: { ...client(call as never), on: (event: string, handler: (config: unknown) => void) => { if (event === 'brain.configured') configured = handler; return () => {}; } },
    owner: true, connection: 'ready', keep: vi.fn(async () => undefined)
  } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.body.textContent).toContain('OLD-AGENTS.md'); });
  current = second;
  configured!(second.config);
  await vi.waitFor(() => { flushSync(); expect(document.body.textContent).not.toContain('OLD-AGENTS.md'); });
});

test('the Boite instructions card shows only on a core that announces it', async () => {
  const call = vi.fn(async () => ({ config: { path: null, enabled: false }, entries: [], problems: [], git: null, lastSync: null, links: [] }));
  const older = { client: client(call), owner: true, connection: 'ready', settings: {}, core: { features: { settingsHome: true } } } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store: older } });
  flushSync();
  // An older core has no settings.boiteInstruction: its editor would fail every Save.
  expect(document.querySelector('[data-testid="boite-instructions"]')).toBeNull();
  unmount(mounted, { outro: false });
  const current = { client: client(call), owner: true, connection: 'ready', settings: {}, core: { features: { boiteInstructions: true } } } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store: current } });
  flushSync();
  expect(document.querySelector('[data-testid="boite-instructions"]')).not.toBeNull();
});

test('a folder the core cannot read is refused under the field in the user\'s words, and editing the field clears it', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'brain.configure') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'brain.path /does/not/exist: expected an existing, readable folder' });
    return { config: { path: null, enabled: false }, entries: [], problems: [], git: null, lastSync: null };
  });
  const store = { client: client(call), owner: true, connection: 'ready' } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-path"]')).not.toBeNull(); });
  const field = document.querySelector<HTMLInputElement>('[data-testid="brain-path"]')!;
  field.value = '/does/not/exist';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid="brain-save"]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-path-error"]')?.textContent).toBe('This folder does not exist or cannot be read on this machine.'); });
  // The page-wide line stays quiet: the field says it, without the setting's key.
  expect(document.querySelector('[data-testid="brain-error"]')).toBeNull();
  expect(document.body.textContent).not.toContain('brain.path');
  field.value = '';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(document.querySelector('[data-testid="brain-path-error"]')).toBeNull();
});

test('a plain folder says why Synchronize is off, and the button points to that line', async () => {
  const call = vi.fn(async () => ({ config: { path: '/tmp/brain2', enabled: true }, entries: [], problems: [], git: null, lastSync: null, links: [] }));
  const store = { client: client(call), owner: true, connection: 'ready', keep: vi.fn() } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-sync"]')).not.toBeNull(); });
  const sync = document.querySelector<HTMLButtonElement>('[data-testid="brain-sync"]')!;
  const reason = 'This folder is not a Git checkout, so Synchronize is off. Use a Git checkout with an upstream branch to sync between computers.';
  expect(sync.disabled).toBe(true);
  expect(sync.title).toBe(reason);
  expect(document.getElementById(sync.getAttribute('aria-describedby')!)?.textContent?.trim()).toBe(reason);
});

test('a brain without AGENTS.md says so once with what to do, and offers no Try again', async () => {
  const config = { path: '/work/brain', enabled: true, globalInstructions: true };
  const error = '/work/brain/AGENTS.md: expected a readable AGENTS.md for global instructions';
  const call = vi.fn(async () => ({ config, entries: [], problems: [], git: null, lastSync: null,
    links: ['Codex', 'Grok'].map(name => ({ name, path: `/home/user/.${name}/AGENTS.md`, state: 'blocked', error, remedy: 'brain-agents-md' })) }));
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-no-agents"]')?.textContent).toContain('Add one at the top of the folder'); });
  expect(document.querySelector('[data-testid="brain-link-retry"]')).toBeNull();
  expect(document.body.textContent).not.toContain(error);
  expect(document.querySelector('[data-testid="brain-empty-category"]')?.textContent).toContain('No AGENTS.md');
});

test('Change folder opens the field in the card with the path selected, entry errors read as advice, and greyed switches say why', async () => {
  const config = { path: '/work/my-brain', enabled: false };
  const call = vi.fn(async () => ({ config, git: null, lastSync: null,
    problems: ['Brain instructions and skill catalog exceed 131072 bytes; reduce the entry files or catalog', '/work/my-brain/skills/out: link points outside the brain folder'],
    entries: [{ kind: 'instructions', name: 'AGENTS.md', path: 'AGENTS.md', description: '', error: 'AGENTS.md: expected a file of at most 65536 bytes' }] }));
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-change"]')).not.toBeNull(); });
  expect(document.querySelector('[data-testid="brain-sync-card"] code.path')?.querySelectorAll('wbr').length).toBe(3);
  expect(document.querySelector('[data-testid="brain-entry-error"]')?.textContent).toContain('larger than 64 KB');
  expect(document.body.textContent).toContain('larger than 128 KB together');
  expect(document.body.textContent).toContain('/work/my-brain/skills/out links outside the brain folder');
  expect(document.body.textContent).toContain('Turn on Share instructions automatically to change this.');
  document.querySelector<HTMLButtonElement>('[data-testid="brain-change"]')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.activeElement).toBe(document.querySelector('[data-testid="brain-path"]')); });
  const input = document.querySelector<HTMLInputElement>('[data-testid="brain-path"]')!;
  expect(input.closest('[data-testid="brain-sync-card"]')).not.toBeNull();
  expect([input.selectionStart, input.selectionEnd]).toEqual([0, config.path.length]);
});

test('Contents filters the open tab by name, path or description, and says when nothing matches', async () => {
  const skill = (name: string, description: string) => ({ kind: 'skill', name, path: `skills/${name}/SKILL.md`, description, error: null });
  const call = vi.fn(async () => ({ config: { path: '/work/brain', enabled: true }, git: null, lastSync: null, problems: [], links: [],
    entries: [{ kind: 'instructions', name: 'AGENTS.md', path: 'AGENTS.md', description: '', error: null },
      ...Array.from({ length: 40 }, (_, index) => skill(`skill-${index}`, 'Plain helper')), skill('release-notes', 'Writes the changelog')] }));
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-filter"]')).not.toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid="brain-category-skill"]')!.click();
  flushSync();
  const names = () => [...document.querySelectorAll('[data-testid="brain-entry"] summary')].map(row => row.textContent?.trim());
  expect(names()).toHaveLength(41);
  const field = document.querySelector<HTMLInputElement>('[data-testid="brain-filter"]')!;
  const type = (text: string) => { field.value = text; field.dispatchEvent(new Event('input', { bubbles: true })); flushSync(); };
  type('CHANGELOG');
  expect(names()).toEqual(['release-notes']);
  type('skill-1 helper');
  expect(names()).toHaveLength(11);
  type('nothing like this');
  expect(names()).toEqual([]);
  expect(document.querySelector('[data-testid="brain-empty-category"]')?.textContent).toBe('Nothing here matches the filter.');
  // The counts stay the folder's, whatever the filter hides.
  expect(document.querySelector('[data-testid="brain-category-skill"]')?.textContent).toContain('41');
});

test('each agent shows its brain skills, the missing names, and Link calls the core for that agent', async () => {
  const row = (harness: string, name: string, present: number, missing: string[]) => ({ harness, name, path: `/home/user/.${harness}/skills`, total: 3, present, missing, error: null });
  let skills = [row('claude', 'Claude Code', 3, []), row('pi', 'pi', 0, ['focus', 'review', 'tests'])];
  const call = vi.fn(async (method: string) => {
    if (method === 'brain.linkSkills') skills = skills.map(entry => entry.harness === 'pi' ? { ...entry, present: 3, missing: [] } : entry);
    return { config: { path: '/work/brain', enabled: true }, entries: [], problems: [], git: null, lastSync: null, skills };
  });
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="brain-skill-row"]')).toHaveLength(2); });
  const block = document.querySelector<HTMLDetailsElement>('[data-testid="brain-skill-links"]')!;
  expect(block.open).toBe(true);
  expect(block.querySelector('summary')?.textContent).toContain('1/2');
  const [claude, pi] = [...document.querySelectorAll('[data-testid="brain-skill-row"]')];
  expect(claude!.textContent).toContain('3/3');
  expect(claude!.querySelector('button')).toBeNull();
  expect(pi!.textContent).toContain('0/3');
  expect(pi!.querySelector('[data-testid="brain-skill-missing"]')?.textContent).toContain('3 missing');
  expect([...pi!.querySelectorAll('li')].map(item => item.textContent)).toEqual(['focus', 'review', 'tests']);
  const link = document.querySelector<HTMLButtonElement>('[data-testid="brain-skill-link-pi"]')!;
  expect(link.getAttribute('aria-label')).toBe('Link the 3 missing skills into pi');
  link.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-skill-link-pi"]')).toBeNull(); });
  expect(call).toHaveBeenCalledWith('brain.linkSkills', { harness: 'pi' });
  expect(document.querySelector('[data-testid="brain-skill-links"] summary')?.textContent).toContain('2/2');
});

test('an older core without skill rows shows none', async () => {
  const call = vi.fn(async () => ({ config: { path: '/work/brain', enabled: true }, entries: [], problems: [], git: null, lastSync: null }));
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: client(call), owner: true, connection: 'ready' } as unknown as Store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-enabled"]')).not.toBeNull(); });
  expect(document.querySelector('[data-testid="brain-skill-links"]')).toBeNull();
});

test('a page opened again shows the brain at once, and a switch waits for what the core holds now', async () => {
  let config = { path: '/work/brain', enabled: true, globalInstructions: false };
  let hold: (() => void) | undefined;
  const call = vi.fn(async (method: string) => {
    if (method === 'brain.status' && hold !== undefined) await new Promise<void>(resolve => { hold = resolve; });
    return { config, entries: [], problems: [], git: null, lastSync: null };
  });
  const store = { client: client(call), owner: true, connection: 'ready', keep: vi.fn() } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-enabled"]')).not.toBeNull(); });
  unmount(mounted, { outro: false });
  // Changed from another window while this page was away.
  config = { ...config, globalInstructions: true };
  hold = () => undefined;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  flushSync();
  const control = document.querySelector<HTMLInputElement>('[data-testid="brain-enabled"]')!;
  expect(control.disabled).toBe(false);
  control.click();
  await Promise.resolve();
  expect(call).not.toHaveBeenCalledWith('brain.configure', expect.anything());
  hold();
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('brain.configure', { ...config, enabled: false }));
});

test.each([
  ['a folder typed', { path: '/work/other' }],
  ['a switch pressed', { enabled: false }],
])('%s while the page reads the brain again is what gets saved', async (_what, change) => {
  // Without a folder yet, the field to type one shows at once.
  let config = 'path' in change ? { path: null, enabled: false } : { path: '/work/brain', enabled: true };
  let hold: (() => void) | undefined;
  const call = vi.fn(async (method: string) => {
    if (method === 'brain.status' && hold !== undefined) await new Promise<void>(resolve => { hold = resolve; });
    return { config, entries: [], problems: [], git: null, lastSync: null };
  });
  const store = { client: client(call), owner: true, connection: 'ready', keep: vi.fn() } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-enabled"], [data-testid="brain-path"]')).not.toBeNull(); });
  unmount(mounted, { outro: false });
  // Another window asked for the same switch while this page was away: the press still means off.
  if ('enabled' in change) config = { ...config, ...change };
  hold = () => undefined;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  flushSync();
  if ('path' in change) {
    const field = document.querySelector<HTMLInputElement>('[data-testid="brain-path"]')!;
    field.value = change.path;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    hold();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector<HTMLButtonElement>('[data-testid="brain-save"]')!.disabled).toBe(false); });
    for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); }
    expect(field.value).toBe(change.path);
    document.querySelector<HTMLButtonElement>('[data-testid="brain-save"]')!.click();
  } else {
    document.querySelector<HTMLInputElement>('[data-testid="brain-enabled"]')!.click();
    await Promise.resolve();
    hold();
  }
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('brain.configure', { path: '/work/brain', enabled: true, ...change }));
});

/** The page opened a second time: what was kept shows at once, and its own read stays out until `answer`. */
async function reopened(kept: object) {
  let answer!: (config: object) => void, fail!: () => void;
  const heard = new Set<(config: unknown) => void>();
  const status = (config: unknown) => ({ config, entries: [], problems: [], git: { upstream: 'origin/main' }, lastSync: null });
  let held = false;
  const call = vi.fn((method: string, params?: unknown) => method === 'brain.status' && held
    ? new Promise((resolve, reject) => { answer = config => resolve(status(config)); fail = () => reject(new Error('gone')); })
    : Promise.resolve(status(method === 'brain.configure' ? params : kept)));
  const on = (event: string, handler: (config: unknown) => void) => { if (event !== 'brain.configured') return () => {}; heard.add(handler); return () => { heard.delete(handler); }; };
  const store = { client: { ...client(call as never), on }, owner: true, connection: 'ready', keep: vi.fn() } as unknown as Store;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid="brain-enabled"]')).not.toBeNull(); });
  unmount(mounted, { outro: false });
  held = true;
  mounted = mount(BrainPage, { target: document.body, props: { store } });
  flushSync();
  const settle = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); flushSync(); };
  return { store, call, settle, answer: async (config: object) => { answer(config); await settle(); }, fail: async () => { fail(); await settle(); },
    changedElsewhere: (config: object) => { for (const handler of [...heard]) handler(config); flushSync(); },
    leave: () => { unmount(mounted!, { outro: false }); mounted = null; },
    control: (name: string) => document.querySelector<HTMLInputElement>(`[data-testid="brain-${name}"]`)! };
}

test('a switch pressed while the page reads the brain again is saved though the page goes', async () => {
  const page = await reopened({ path: '/work/brain', enabled: true, globalInstructions: false });
  page.control('enabled').click();
  page.leave();
  await page.answer({ path: '/work/brain', enabled: true, globalInstructions: true });
  // On what the read brought, and kept on a machine that follows a home.
  expect(page.call).toHaveBeenCalledWith('brain.configure', { path: '/work/brain', enabled: false, globalInstructions: true });
  expect(page.store.keep).toHaveBeenCalledWith(['brain:enabled']);
});

test('a switch pressed while the page reads the brain again is not sent when the read fails or the machine\'s client changed', async () => {
  const failed = await reopened({ path: '/work/brain', enabled: true });
  failed.control('enabled').click();
  await failed.fail();
  expect(failed.call).not.toHaveBeenCalledWith('brain.configure', expect.anything());
  failed.leave();
  const moved = await reopened({ path: '/work/brain', enabled: true });
  moved.control('enabled').click();
  moved.leave();
  (moved.store as { client: unknown }).client = null;
  await moved.answer({ path: '/work/brain', enabled: true });
  expect(moved.call).not.toHaveBeenCalledWith('brain.configure', expect.anything());
});

test('automatic pull sends only what the press changed, on the policy the core holds now', async () => {
  const page = await reopened({ path: '/work/brain', enabled: true, autoPull: { onStartup: false, intervalMinutes: 15 } });
  page.control('startup').click();
  // Another device had moved the interval while this page was away.
  await page.answer({ path: '/work/brain', enabled: true, autoPull: { onStartup: false, intervalMinutes: 60 } });
  expect(page.call).toHaveBeenCalledWith('brain.configure', { path: '/work/brain', enabled: true, autoPull: { onStartup: true, intervalMinutes: 60 } });
});

test('a read asked before a switch was saved does not undo it, on screen or for the next press', async () => {
  const before = { path: '/work/brain', enabled: true, globalInstructions: false };
  const shown = await reopened(before);
  // The press of the page just left, saved while this one's read is still at Git.
  shown.changedElsewhere({ ...before, enabled: false });
  await shown.answer(before);
  expect(shown.control('enabled').checked).toBe(false);
  shown.leave();
  const pressed = await reopened(before);
  pressed.changedElsewhere({ ...before, enabled: false });
  pressed.control('startup').click();
  await pressed.answer(before);
  expect(pressed.call).toHaveBeenCalledWith('brain.configure', { ...before, enabled: false, autoPull: { onStartup: true, intervalMinutes: 0 } });
});

test('another folder chosen while the page first reads the brain is the one it shows', async () => {
  const answers: ((status: object) => void)[] = [];
  const heard: ((config: object) => void)[] = [];
  const call = vi.fn(() => new Promise(resolve => { answers.push(resolve); }));
  const on = (event: string, handler: (config: object) => void) => { if (event === 'brain.configured') heard.push(handler); return () => {}; };
  mounted = mount(BrainPage, { target: document.body, props: { store: { client: { ...client(call), on }, owner: true, connection: 'ready' } as unknown as Store } });
  flushSync();
  const status = (path: string) => ({ config: { path, enabled: true }, entries: [{ kind: 'instructions', name: `${path}/AGENTS.md`, path: 'AGENTS.md', description: '', error: null }], problems: [], git: null, lastSync: null });
  for (const handler of heard) handler(status('/other').config);
  answers[0]!(status('/work'));
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  answers[1]!(status('/other'));
  await vi.waitFor(() => { flushSync(); expect(document.body.textContent).toContain('/other/AGENTS.md'); });
  expect(document.body.textContent).not.toContain('/work/AGENTS.md');
});

test('the folder field follows two changes made elsewhere before the page has read either', async () => {
  const page = await reopened({ path: '/work/brain', enabled: true });
  page.changedElsewhere({ path: '/work/first', enabled: true });
  page.changedElsewhere({ path: '/work/second', enabled: true });
  await page.answer({ path: '/work/second', enabled: true });
  // Disconnected elsewhere, the folder's field shows, with nothing typed in it.
  page.changedElsewhere({ path: null, enabled: false });
  await page.answer({ path: null, enabled: false });
  expect(page.control('path').value).toBe('');
});
