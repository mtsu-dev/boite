import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { defaultInstruction, type Settings } from '@boite/contracts';
import BoiteInstructionsCard from './BoiteInstructionsCard.svelte';
import ConfirmDialog from './ConfirmDialog.svelte';
import { confirm } from '../lib/confirm.svelte';
import type { Store } from '../lib/store.svelte';

let mounted: Record<string, unknown>[] = [];
afterEach(() => {
  confirm.answer(false);
  for (const component of mounted) unmount(component, { outro: false });
  mounted = [];
  document.body.innerHTML = '';
});

/** A store whose settings change as the core would answer a save. */
function setup(initial: Settings['boiteInstructions'] = undefined) {
  const state = $state<{ settings: Partial<Settings> }>({ settings: initial ? { boiteInstructions: initial } : {} });
  const saveSettings = vi.fn(async (patch: Partial<Settings>) => { state.settings = { ...state.settings, ...patch }; return true; });
  const store = { get settings() { return state.settings; }, saveSettings } as unknown as Store;
  mounted.push(mount(BoiteInstructionsCard, { target: document.body, props: { store } }), mount(ConfirmDialog, { target: document.body }));
  flushSync();
  return { saveSettings, state };
}

const block = (id: string) => document.querySelector<HTMLElement>(`[data-block="${id}"]`)!;
const click = (root: ParentNode, testid: string) => { root.querySelector<HTMLButtonElement>(`[data-testid="${testid}"]`)!.click(); flushSync(); };

test('every block shows its default, an edit saves the map and marks the block Edited, Reset puts the default back', async () => {
  const { saveSettings, state } = setup();
  const intro = block('agent.intro');
  expect(intro.querySelector('[data-testid="boite-instruction-current"]')!.textContent).toBe(defaultInstruction('agent.intro'));
  expect(intro.querySelector('[data-testid="boite-instruction-edited"]')).toBeNull();
  // A block built from live data is shown and never offers an edit.
  expect(block('delegation.role').textContent).toContain('Read-only');
  expect(block('delegation.role').querySelector('[data-testid="boite-instruction-edit"]')).toBeNull();

  click(intro, 'boite-instruction-edit');
  const area = intro.querySelector<HTMLTextAreaElement>('[data-testid="boite-instruction-text"]')!;
  expect(area.value).toBe(defaultInstruction('agent.intro'));
  area.value = 'You run in Boite, my way.';
  area.dispatchEvent(new Event('input'));
  click(intro, 'boite-instruction-save');
  await vi.waitFor(() => { flushSync(); expect(intro.querySelector('[data-testid="boite-instruction-current"]')?.textContent).toBe('You run in Boite, my way.'); });
  expect(intro.querySelector('[data-testid="boite-instruction-edited"]')).not.toBeNull();
  expect(saveSettings).toHaveBeenLastCalledWith({ boiteInstructions: { 'agent.intro': 'You run in Boite, my way.' } });

  // An emptied block is left out, and says so.
  const visuals = block('agent.visuals');
  click(visuals, 'boite-instruction-edit');
  const second = visuals.querySelector<HTMLTextAreaElement>('[data-testid="boite-instruction-text"]')!;
  second.value = '';
  second.dispatchEvent(new Event('input'));
  click(visuals, 'boite-instruction-save');
  await vi.waitFor(() => { flushSync(); expect(visuals.querySelector('[data-testid="boite-instruction-left-out"]')).not.toBeNull(); });
  expect(state.settings.boiteInstructions).toEqual({ 'agent.intro': 'You run in Boite, my way.', 'agent.visuals': '' });

  click(intro, 'boite-instruction-reset');
  await vi.waitFor(() => { flushSync(); expect(intro.querySelector('[data-testid="boite-instruction-edited"]')).toBeNull(); });
  expect(saveSettings).toHaveBeenLastCalledWith({ boiteInstructions: { 'agent.visuals': '' } });
  expect(intro.querySelector('[data-testid="boite-instruction-current"]')!.textContent).toBe(defaultInstruction('agent.intro'));
});

test('Reset all asks through the app confirm and clears every edit only once confirmed', async () => {
  const { saveSettings } = setup({ 'agent.intro': 'Mine.', 'mochi.who': '' });
  const all = document.querySelector<HTMLButtonElement>('[data-testid="boite-instructions-reset-all"]')!;
  expect(all.disabled).toBe(false);
  expect(document.querySelector('[data-testid="boite-instructions-group-mochi"]')!.hasAttribute('open')).toBe(true);

  all.click();
  await vi.waitFor(() => { flushSync(); expect(confirm.current?.title).toBe('Reset every Boite instruction?'); });
  expect(confirm.current?.body).toContain('2 edited blocks');
  confirm.answer(false);
  await Promise.resolve();
  flushSync();
  expect(saveSettings).not.toHaveBeenCalled();

  all.click();
  await vi.waitFor(() => { flushSync(); expect(confirm.current).not.toBeNull(); });
  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(saveSettings).toHaveBeenCalledWith({ boiteInstructions: {} }); });
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="boite-instruction-edited"]')).toHaveLength(0); });
  expect(all.disabled).toBe(true);
});
