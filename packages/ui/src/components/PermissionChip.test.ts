import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { Bot, ShieldCheck } from '@lucide/svelte';
import PermissionChip from './PermissionChip.svelte';
import composerBarSource from './ComposerBar.svelte?raw';
import { phoneWidth } from '../test/phone-width';

const ITEMS = [
  { id: 'yolo', label: 'No limits', hint: 'Runs everything and skips your hooks', title: 'Approves every tool request', icon: Bot as never },
  { id: 'default', label: 'Ask', hint: 'Asks before it edits a file or runs a command', title: 'Reads freely', icon: ShieldCheck as never }
];

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

function chip(): HTMLElement { return document.querySelector<HTMLElement>('[data-testid=composer-mode]')!; }
function menu(): HTMLElement | null { return document.querySelector<HTMLElement>('[data-testid=composer-mode-menu]'); }

test('each mode is a full row with its icon, its word, its plain line and a check on the live one; a pick saves and closes', async () => {
  const onpick = vi.fn();
  mounted = mount(PermissionChip, { target: document.body, props: { items: ITEMS, active: 'default', onpick } });
  flushSync();
  // At rest the chip reads the mode in a word, and its name says what it is.
  expect(document.querySelector('[data-testid=composer-mode-value]')?.textContent).toBe('Ask');
  expect(chip().getAttribute('aria-label')).toBe('Permission: Ask');
  // A narrow composer hides the word: the tooltip still starts with it.
  expect(chip().getAttribute('title')).toBe('Ask: Reads freely');
  chip().click();
  flushSync();
  await new Promise((resolve) => setTimeout(resolve, 0));
  const rows = [...menu()!.querySelectorAll<HTMLElement>('[data-row]')];
  expect(rows.map((row) => [row.querySelector('.label')?.textContent, row.querySelector('.hint')?.textContent, row.querySelector('.glyph svg') !== null]))
    .toEqual([['No limits', 'Runs everything and skips your hooks', true], ['Ask', 'Asks before it edits a file or runs a command', true]]);
  expect(rows.map((row) => row.getAttribute('aria-checked'))).toEqual(['false', 'true']);
  expect(rows[1]!.querySelector('.mark svg')).not.toBeNull();
  expect(rows[0]!.querySelector('.mark svg')).toBeNull();
  // The keyboard lands on the live mode; the arrows wrap.
  expect(document.activeElement).toBe(rows[1]);
  rows[1]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
  expect(document.activeElement).toBe(rows[0]);
  rows[0]!.click();
  flushSync();
  expect(onpick).toHaveBeenCalledWith('yolo');
  expect(chip().getAttribute('aria-expanded')).toBe('false');
});

test('on a phone the modes open as the shared bottom sheet with its title', async () => {
  const restore = phoneWidth();
  try {
    mounted = mount(PermissionChip, { target: document.body, props: { items: ITEMS, active: 'default', onpick() {} } });
    flushSync();
    chip().click();
    flushSync();
    expect(menu()!.dataset.mobileSheet).toBe('true');
    expect(menu()!.querySelector('.sheet-head')?.textContent).toBe('Permission');
  } finally { restore(); }
});

test("a mochi's chip on a device that cannot change it reads its mode, and a click says why instead of opening", () => {
  const onpick = vi.fn();
  const why = "Only the computer running Boite can change a mochi's settings.";
  mounted = mount(PermissionChip, { target: document.body, props: { items: ITEMS, active: 'yolo', onpick, readonly: true, hint: why } });
  flushSync();
  expect(chip().textContent?.trim()).toBe('No limits');
  expect(chip().getAttribute('title')).toBe(why);
  chip().click();
  flushSync();
  expect(menu()).toBeNull();
  expect(onpick).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid=composer-mode-note]')?.textContent).toBe(why);
  document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  flushSync();
  expect(chip().getAttribute('aria-expanded')).toBe('false');
});

test('every mode but Ask wears the colored warning on its chip at rest, so a new conversation that keeps it shows it', () => {
  for (const [active, caution] of [['yolo', true], ['bypassPermissions', true], ['acceptEdits', true], ['default', false]] as const) {
    mounted = mount(PermissionChip, { target: document.body, props: { items: [...ITEMS, { ...ITEMS[0]!, id: 'bypassPermissions', label: 'Auto' }, { ...ITEMS[0]!, id: 'acceptEdits', label: 'Edit freely' }], active, onpick() {} } });
    flushSync();
    expect(chip().classList.contains('caution')).toBe(caution);
    void unmount(mounted); mounted = undefined; document.body.innerHTML = '';
  }
  // jsdom draws no component CSS: the composer bar's muted chip rule is more specific than the chip's own
  // `.trigger.caution`, so the bar has to carry the warning itself, after its muted rule: a color, not the full ink.
  const muted = composerBarSource.indexOf('.bar .chips :global(.trigger) {');
  const caution = composerBarSource.search(/\.bar \.chips :global\(\.trigger\.caution\) \{ color: var\(--color-danger\); background: color-mix\(in oklch, var\(--color-danger\) 14%, transparent\); \}/);
  expect(muted).toBeGreaterThan(0);
  expect(caution).toBeGreaterThan(muted);
});

test('a letter typed at the open list closes it and goes to the message box, none lost', async () => {
  const box = document.body.appendChild(document.createElement('textarea'));
  box.dataset.testid = 'composer-input';
  const onpick = vi.fn();
  mounted = mount(PermissionChip, { target: document.body, props: { items: ITEMS, active: 'default', onpick } });
  flushSync();
  chip().click();
  flushSync();
  await new Promise((resolve) => setTimeout(resolve, 0));
  const live = document.activeElement as HTMLElement;
  expect(live.dataset.value).toBe('default');
  live.dispatchEvent(new KeyboardEvent('keydown', { key: 'h', bubbles: true, cancelable: true }));
  flushSync();
  // The focus moved during the keydown: the key itself lands in the box.
  expect(document.activeElement).toBe(box);
  expect(chip().getAttribute('aria-expanded')).toBe('false');
  expect(onpick).not.toHaveBeenCalled();
});

test('the chip keeps no tooltip while its menu is open, so none stays over the draft or the choice', async () => {
  mounted = mount(PermissionChip, { target: document.body, props: { items: ITEMS, active: 'default', onpick: vi.fn() } });
  flushSync();
  expect(chip().getAttribute('title')).toBe('Ask: Reads freely');
  chip().click();
  flushSync();
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(menu()).not.toBeNull();
  expect(chip().hasAttribute('title')).toBe(false);
  chip().click();
  flushSync();
  expect(chip().getAttribute('title')).toBe('Ask: Reads freely');
});
