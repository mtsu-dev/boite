import { afterEach, expect, test, vi } from 'vitest';
import { openComposerControl } from './composer-control';

afterEach(() => { document.body.innerHTML = ''; });

function box(hidden = false): { root: HTMLElement; chip: HTMLButtonElement } {
  const root = document.createElement('div');
  root.dataset.testid = 'composer';
  root.hidden = hidden;
  const chip = document.createElement('button');
  chip.dataset.testid = 'composer-effort';
  root.append(chip);
  document.body.append(root);
  return { root, chip };
}

test('a composer command presses the chip of the message box on screen, not a hidden one', () => {
  const hidden = box(true), shown = box();
  const press = vi.fn(), wrong = vi.fn();
  shown.chip.addEventListener('click', press);
  hidden.chip.addEventListener('click', wrong);
  expect(openComposerControl('composer-effort')).toBe(true);
  expect(press).toHaveBeenCalledOnce();
  expect(wrong).not.toHaveBeenCalled();
});

test('a composer command does nothing where the chip is missing or off', () => {
  expect(openComposerControl('composer-mode')).toBe(false);
  const { chip } = box();
  chip.disabled = true;
  const press = vi.fn();
  chip.addEventListener('click', press);
  expect(openComposerControl('composer-effort')).toBe(false);
  expect(press).not.toHaveBeenCalled();
});
