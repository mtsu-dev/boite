import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { startMovingPress } from './moving-press';

let stop: () => void;
let button: HTMLButtonElement;
let clicked: ReturnType<typeof vi.fn<(event: MouseEvent) => void>>;

/** Where the button stands: jsdom lays nothing out. */
function stand(left: number): void {
  button.getBoundingClientRect = () => new DOMRect(left, 100, 40, 40);
}
function pointer(type: string, target: Element, x: number, y = 120, rest: PointerEventInit = {}): void {
  target.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, pointerType: 'mouse', button: 0, clientX: x, clientY: y, ...rest }));
}

beforeEach(() => {
  document.body.innerHTML = '<div id="list"><button><span>Send</span></button></div>';
  button = document.querySelector('button')!;
  clicked = vi.fn<(event: MouseEvent) => void>();
  button.addEventListener('click', clicked);
  stand(100);
  stop = startMovingPress();
});
afterEach(() => stop());

test('a button that slid from under a still finger is clicked all the same, once', () => {
  pointer('pointerdown', button.querySelector('span')!, 120);
  stand(20);
  pointer('pointerup', document.body, 122, 120, { ctrlKey: true });
  expect(clicked).toHaveBeenCalledTimes(1);
  expect(clicked.mock.calls[0]![0]).toMatchObject({ detail: 1, ctrlKey: true, clientX: 122 });
});

test('a button still under the finger is left to the browser', () => {
  pointer('pointerdown', button, 120);
  stand(110);
  pointer('pointerup', document.body, 120);
  expect(clicked).not.toHaveBeenCalled();
});

test('a finger that went elsewhere, scrolled, or was taken by the browser presses nothing', () => {
  pointer('pointerdown', button, 120);
  stand(20);
  pointer('pointerup', document.body, 160);
  pointer('pointerdown', button, 120, 120, { pointerType: 'touch' });
  document.querySelector('#list')!.dispatchEvent(new Event('scroll'));
  pointer('pointerup', button, 120, 120, { pointerType: 'touch' });
  pointer('pointerdown', button, 120);
  pointer('pointercancel', button, 120);
  pointer('pointerup', document.body, 120);
  expect(clicked).not.toHaveBeenCalled();
});

test('a button that left the page during the press, or none at all, is no press', () => {
  pointer('pointerdown', document.body, 120);
  pointer('pointerup', document.body, 120);
  pointer('pointerdown', button, 120);
  stand(20);
  button.remove();
  pointer('pointerup', document.body, 120);
  expect(clicked).not.toHaveBeenCalled();
});

test('a button that switched itself off, or was left behind, during the press is not pressed again', () => {
  for (const leave of [() => { button.disabled = true; }, () => { button.disabled = false; button.parentElement!.setAttribute('inert', ''); }]) {
    pointer('pointerdown', button, 120);
    stand(20);
    leave();
    pointer('pointerup', document.body, 120);
    stand(100);
  }
  expect(clicked).not.toHaveBeenCalled();
});

/** A label on its way, its field in it. The field's click is trusted here, as in a browser. */
function slidLabel(): { label: HTMLLabelElement; field: HTMLInputElement } {
  document.body.innerHTML = '<label>Keep it <input type="checkbox"></label>';
  const label = document.querySelector('label')!, field = document.querySelector('input')!;
  label.getBoundingClientRect = () => new DOMRect(20, 100, 40, 40);
  return { label, field };
}

test('a label that slid away still presses its field', () => {
  const { label, field } = slidLabel();
  pointer('pointerdown', label, 120);
  pointer('pointerup', document.body, 120);
  expect(field.checked).toBe(true);
});

test('a key after it is a press of its own', () => {
  stop();
  const asKey = (event: MouseEvent) => { if (event.isTrusted) Object.defineProperty(event, 'detail', { value: 0 }); };
  window.addEventListener('click', asKey, true);
  stop = startMovingPress();
  pointer('pointerdown', button, 120);
  stand(20);
  pointer('pointerup', document.body, 120);
  const { label, field } = slidLabel();
  label.click();
  window.removeEventListener('click', asKey, true);
  expect(field.checked).toBe(true);
});
