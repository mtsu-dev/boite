import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { MCP_PRESETS } from '@boite/contracts';
import McpForm from './McpForm.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});
const settle = async () => { for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); } };
const filesystem = MCP_PRESETS.find(preset => preset.id === 'filesystem')!;
const root = () => [...document.querySelectorAll<HTMLInputElement>('input')].find(input => input.closest('label')?.textContent?.includes('Root directory'))!;

test('the Filesystem root shows an example path for the machine, and Browse fills it from the folder dialog', async () => {
  const pickFolder = vi.fn(async () => '/home/me/notes');
  mounted = mount(McpForm, { target: document.body, props: { preset: filesystem, projects: [], os: 'linux', pickFolder, onsave: vi.fn(async () => {}), oncancel: vi.fn() } });
  await settle();
  expect(root().placeholder).toBe('/home/you/projects');
  document.querySelector<HTMLButtonElement>('[data-testid=mcp-root-browse]')!.click();
  await settle();
  expect(pickFolder).toHaveBeenCalledWith('');
  expect(root().value).toBe('/home/me/notes');
});

test('with no folder dialog here, the root field has its example and no Browse', async () => {
  mounted = mount(McpForm, { target: document.body, props: { preset: filesystem, projects: [], os: 'windows', onsave: vi.fn(async () => {}), oncancel: vi.fn() } });
  await settle();
  expect(root().placeholder).toBe('C:\\Users\\you\\Projects');
  expect(document.querySelector('[data-testid=mcp-root-browse]')).toBeNull();
});

test('Connection settings and a removed line leave the keyboard in the form, so Escape still cancels it', async () => {
  const oncancel = vi.fn();
  mounted = mount(McpForm, { target: document.body, props: { preset: filesystem, projects: [], os: 'linux', onsave: vi.fn(async () => {}), oncancel } });
  await settle();
  const press = (words: string) => {
    const button = [...document.querySelectorAll<HTMLButtonElement>('form button')].find(one => `${one.textContent} ${one.ariaLabel ?? one.getAttribute('aria-label') ?? ''}`.includes(words))!;
    button.focus();
    button.click();
  };
  const form = document.querySelector('form')!;
  press('Connection settings');
  await settle();
  expect(form.contains(document.activeElement)).toBe(true);
  press('Add variable');
  await settle();
  press('Remove');
  await settle();
  expect(form.contains(document.activeElement)).toBe(true);
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  expect(oncancel).toHaveBeenCalledTimes(1);
});
