import { afterEach, expect, test, vi } from 'vitest';
import { pressLeaves, sendAfterKeys } from './send-after-keys';

afterEach(() => { vi.useRealTimers(); });

test('a click on Send long after the last key sends at once', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  vi.advanceTimersByTime(1000);
  keys.send(send);
  expect(send).toHaveBeenCalledOnce();
});

test('a click on Send while typed keys are still landing waits for them, then sends once', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  keys.send(send);
  // A second click while it waits adds no second send.
  keys.send(send);
  expect(send).not.toHaveBeenCalled();
  // The keys the webview held back keep landing after the click.
  for (let index = 0; index < 5; index++) { vi.advanceTimersByTime(100); keys.typed(); }
  expect(send).not.toHaveBeenCalled();
  vi.advanceTimersByTime(300);
  expect(send).toHaveBeenCalledOnce();
});

test('keys that never stop do not hold the message for more than a few seconds', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  keys.send(send);
  for (let index = 0; index < 60 && !send.mock.calls.length; index++) { vi.advanceTimersByTime(100); keys.typed(); }
  expect(send).toHaveBeenCalledOnce();
});

test('a page that runs behind the keyboard holds a click on Send until the keys pressed before it have landed', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  // Twenty keys pressed 20 ms apart, then the click; the page lands one key every 400 ms.
  const start = performance.now();
  const pressed = (index: number) => start + index * 20;
  keys.pressed(pressed(0));
  vi.advanceTimersByTime(400);
  keys.pressed(pressed(1));
  vi.advanceTimersByTime(50);
  keys.send(send, pressed(19) + 30);
  for (let index = 2; index < 20; index++) {
    vi.advanceTimersByTime(400);
    expect(send).not.toHaveBeenCalled();
    keys.pressed(pressed(index));
  }
  vi.advanceTimersByTime(400);
  expect(send).not.toHaveBeenCalled();
  vi.advanceTimersByTime(300);
  expect(send).toHaveBeenCalledOnce();
});

test('a click long after the last key sends at once even when that key landed late', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  const pressed = performance.now();
  vi.advanceTimersByTime(800);
  keys.pressed(pressed);
  vi.advanceTimersByTime(1100);
  keys.send(send);
  expect(send).toHaveBeenCalledOnce();
});

test('behind the keyboard, a click holds through a pause longer than the page took per key while keys pressed before it remain', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  // Eighty keys pressed 12 ms apart, then the click; the page lands one key every 100 ms.
  const start = performance.now();
  const pressed = (index: number) => start + index * 12;
  keys.pressed(pressed(0));
  for (let index = 1; index < 30; index++) { vi.advanceTimersByTime(100); keys.pressed(pressed(index)); }
  keys.send(send, pressed(79) + 20);
  // The click's own work stalls the page longer than any key did.
  vi.advanceTimersByTime(450);
  expect(send).not.toHaveBeenCalled();
  for (let index = 30; index < 80; index++) { keys.pressed(pressed(index)); vi.advanceTimersByTime(100); expect(send).not.toHaveBeenCalled(); }
  // The stall is now the slowest step: a pause past it sends.
  vi.advanceTimersByTime(600);
  expect(send).toHaveBeenCalledOnce();
});

test('a click on Send seconds after a page behind the keyboard caught up does not wait as long as its latest key took', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  // Forty keys pressed 10 ms apart; the page lands one every 130 ms, so the last lands about 4.7 s after it was pressed.
  const start = performance.now();
  for (let index = 0; index < 40; index++) { vi.advanceTimersByTime(130); keys.pressed(start + index * 10); }
  // The box has been still for four seconds when the click comes.
  vi.advanceTimersByTime(4000);
  keys.send(send, performance.now());
  // A key pressed just before the click would land within one step of the page.
  vi.advanceTimersByTime(130);
  expect(send).toHaveBeenCalledOnce();
});

test('a click still waiting sends nothing once cancelled, and the next click waits afresh', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  keys.send(send);
  // Enter sent the message meanwhile, or the box went away.
  keys.cancel();
  vi.advanceTimersByTime(5000);
  expect(send).not.toHaveBeenCalled();
  keys.typed();
  keys.send(send);
  vi.advanceTimersByTime(300);
  expect(send).toHaveBeenCalledOnce();
});

test('leaving the box sends a waiting click at once and once, and a press that opens nothing is no way out', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.hurry();
  keys.typed();
  keys.send(send);
  keys.hurry();
  expect(send).toHaveBeenCalledOnce();
  keys.hurry();
  vi.advanceTimersByTime(5000);
  expect(send).toHaveBeenCalledOnce();

  document.body.innerHTML = '<div id="card"><button id="send"></button></div><p id="words"></p><div data-thread-id="t"><span id="row"></span></div><button><i id="icon"></i></button>';
  const at = (id: string) => pressLeaves(document.getElementById(id), document.getElementById('card')!);
  expect(['send', 'words', 'row', 'icon'].map(at)).toEqual([false, false, true, true]);
  expect(pressLeaves(document, undefined)).toBe(false);
  document.body.innerHTML = '';
});
