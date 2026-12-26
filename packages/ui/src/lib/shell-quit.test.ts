import { afterEach, expect, test, vi } from 'vitest';
import type { ThreadSummary } from '@boite/contracts';
import { Store } from './store.svelte';
import { confirm } from './confirm.svelte';
import { closingStores, confirmedQuitHold, desktopQuit, QUIT_CHECK_TIMEOUT_MS, QUIT_RECOUNT_MS, shellQuit } from './shell-quit';
import type { Machine } from './workspace.svelte';
import { strings } from './strings';

const invoke = vi.hoisted(() => vi.fn(async (_command: string) => {}));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

afterEach(() => { confirm.answer(false); vi.restoreAllMocks(); vi.useRealTimers(); });

function machine(statuses: ThreadSummary['status'][], disconnected = false) {
  const at = (some: ThreadSummary['status'][]) => statuses.flatMap((status, i) => some.includes(status) ? [`t-${i}`] : []);
  return {
    connection: disconnected ? 'closed' : 'ready',
    threads: statuses.map((status, i) => ({ id: `t-${i}`, status })),
    client: { call: vi.fn(async () => ({
      running: at(['running', 'waiting']).map((threadId) => ({ turnId: `turn-${threadId}`, threadId, startedAt: 1 })),
      // What a person sends meanwhile waits behind the turn that runs, in the same conversation.
      queued: at(['queued', 'running']).map((threadId, position) => ({ turnId: `next-${threadId}`, threadId, position, queuedAt: 1 })),
    })) },
  } as unknown as Store;
}

test('idle machines close without asking; work on another machine requires confirmation', async () => {
  const idle = machine(['idle', 'error']);
  const quit = vi.fn(async () => {});
  const ask = vi.spyOn(confirm, 'ask').mockResolvedValue(false);
  await shellQuit(() => [idle], quit)();
  expect(quit).toHaveBeenCalledTimes(1);
  expect(ask).not.toHaveBeenCalled();
  const busy = machine(['queued', 'running', 'waiting']);
  const request = shellQuit(() => [idle, busy, busy], quit);
  await request();
  expect(ask).toHaveBeenCalledWith(expect.objectContaining({ body: expect.stringContaining('3'), danger: true }));
  expect(quit).toHaveBeenCalledTimes(1);
  ask.mockResolvedValue(true);
  await request();
  expect(quit).toHaveBeenCalledTimes(2);
  expect(busy.client!.call).toHaveBeenCalledWith('scheduler.get', {});
});

test('only work on this PC holds the app open: another machine keeps its agents running', async () => {
  const quit = vi.fn(async () => {});
  const ask = vi.spyOn(confirm, 'ask').mockResolvedValue(false);
  const here = Object.assign(machine(['idle']), { localCore: true, endpointUrl: 'http://127.0.0.1:3773' }) as Store;
  const remote = Object.assign(machine(['running', 'waiting']), { localCore: false, endpointUrl: 'https://m2.example.com' }) as Store;
  const unreachable = Object.assign(machine(['idle'], true), { localCore: false, endpointUrl: 'https://laptop.example.com' }) as Store;
  const machines = [here, remote, unreachable].map((store, i) => ({ id: store.endpointUrl ?? `m${i}`, label: `m${i}`, store })) as Machine[];
  expect(closingStores(machines, here)).toEqual([here]);
  await shellQuit(() => closingStores(machines, here), quit)();
  expect(ask).not.toHaveBeenCalled();
  expect(quit).toHaveBeenCalledTimes(1);
  expect(remote.client!.call).not.toHaveBeenCalled();
});

test('a close before the boot lists the machines counts the one the window opens on, or asks', async () => {
  const quit = vi.fn(async () => {});
  const ask = vi.spyOn(confirm, 'ask').mockResolvedValue(false);
  // The frame is drawn from the saved copy and the core answers, but the machines are not listed yet.
  const opening = Object.assign(machine(['running']), { localCore: true, endpointUrl: 'http://127.0.0.1:3773' }) as Store;
  await shellQuit(() => closingStores([], opening), quit)();
  expect(ask).toHaveBeenCalledWith(expect.objectContaining({ body: expect.stringContaining(strings.titlebar.quitWorkingOne) }));
  expect(opening.client!.call).toHaveBeenCalledWith('scheduler.get', {});
  // Not known as this PC yet: this PC's work could not be checked.
  const unnamed = Object.assign(machine(['idle']), { localCore: false, endpointUrl: null }) as Store;
  expect(closingStores([], unnamed)).toBeNull();
  await shellQuit(() => closingStores([], unnamed), quit)();
  expect(ask).toHaveBeenLastCalledWith(expect.objectContaining({ body: expect.stringContaining(strings.titlebar.quitUnknownBody) }));
  expect(quit).not.toHaveBeenCalled();
  // Once listed, the list decides: an idle machine closes without a question.
  const idle = Object.assign(machine(['idle']), { localCore: true, endpointUrl: 'http://127.0.0.1:3773' }) as Store;
  await shellQuit(() => closingStores([{ id: 'http://127.0.0.1:3773', label: 'here', store: idle }], unnamed), quit)();
  expect(ask).toHaveBeenCalledTimes(2);
  expect(quit).toHaveBeenCalledOnce();
});

test('cancelling a keyboard close permits a second hold, while disposal during confirmation remains final', async () => {
  vi.useFakeTimers();
  const quit = vi.fn(async () => {});
  const request = shellQuit(() => [machine(['running'])], quit);
  const hold = confirmedQuitHold(request, { onHolding: () => {}, hasQuit: () => false, failed: error => { throw error; } });
  hold.press();
  await vi.advanceTimersByTimeAsync(1200);
  expect(confirm.current).not.toBeNull();
  confirm.answer(false);
  await vi.advanceTimersByTimeAsync(0);
  hold.press();
  await vi.advanceTimersByTimeAsync(1200);
  expect(confirm.current).not.toBeNull();
  hold.dispose();
  confirm.answer(false);
  await vi.advanceTimersByTimeAsync(0);
  hold.press();
  await vi.advanceTimersByTimeAsync(1200);
  expect(confirm.current).toBeNull();
  expect(quit).not.toHaveBeenCalled();
});

test('disconnected or failed reads ask before closing and repeated exit gestures share the same dialog', async () => {
  const offline = machine(['idle'], true);
  const failing = machine(['idle']);
  vi.mocked(failing.client!.call).mockRejectedValue(new Error('Unavailable'));
  const quit = vi.fn(async () => {});
  const request = shellQuit(() => [offline, failing], quit);
  const first = request();
  expect(request()).toBe(first);
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  expect(confirm.current!.body).toContain(strings.titlebar.quitUnknownBody);
  confirm.answer(false);
  await first;
  expect(quit).not.toHaveBeenCalled();
  expect(failing.client!.call).toHaveBeenCalledTimes(1);
});

test('fresh thread state includes work absent from the visible list', async () => {
  const owner = machine(['idle']);
  vi.mocked(owner.client!.call).mockResolvedValue({ running: [{ turnId: 'turn', threadId: 'child', startedAt: 1 }], queued: [] } as never);
  const quit = vi.fn(async () => {});
  const ask = vi.spyOn(confirm, 'ask').mockResolvedValue(true);
  await shellQuit(() => [owner], quit)();
  expect(ask).toHaveBeenCalledWith(expect.objectContaining({ body: expect.stringContaining(strings.titlebar.quitWorkingOne) }));
  expect(quit).toHaveBeenCalledOnce();
});

test('a stalled machine cannot hold the close request until the RPC timeout', async () => {
  vi.useFakeTimers();
  const owner = machine(['running']);
  vi.mocked(owner.client!.call).mockReturnValue(new Promise(() => {}));
  const quit = vi.fn(async () => {});
  const closing = shellQuit(() => [owner], quit)();
  await vi.advanceTimersByTimeAsync(QUIT_CHECK_TIMEOUT_MS);
  expect(confirm.current?.body).toContain(strings.titlebar.quitUnknownBody);
  confirm.answer(true);
  await closing;
  expect(quit).toHaveBeenCalledOnce();
});

test('idle quit never reveals a hidden window; confirmation reveals it and repeated quit brings it forward again', async () => {
  const quit = vi.fn(async () => {});
  const reveal = vi.fn(async () => {});
  await shellQuit(() => [machine(['idle'])], quit, reveal)();
  expect(reveal).not.toHaveBeenCalled();
  expect(quit).toHaveBeenCalledTimes(1);

  // Even if the first reveal IPC stalls, the confirmation dialog still opens immediately.
  const stalledReveal = vi.fn(() => new Promise<void>(() => {}));
  const busy = shellQuit(() => [machine(['running'])], quit, stalledReveal);
  const first = busy({ reveal: true });
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  expect(stalledReveal).toHaveBeenCalledTimes(1);
  // A second Quit click while the confirmation is open brings the window back without a second dialog.
  expect(busy({ reveal: true })).toBe(first);
  expect(stalledReveal).toHaveBeenCalledTimes(2);
  confirm.answer(false);
  await first;
  expect(quit).toHaveBeenCalledTimes(1);

  // Keyboard Ctrl+Q does not steal focus when reveal is false, unless a tray quit joins while asking.
  const quiet = shellQuit(() => [machine(['running'])], quit, reveal);
  const keyboard = quiet({ reveal: false });
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  expect(reveal).not.toHaveBeenCalled();
  expect(quiet({ reveal: true })).toBe(keyboard);
  expect(reveal).toHaveBeenCalledTimes(1);
  confirm.answer(false);
  await keyboard;
});

test('the close question stops saying an agent works once its turn ends while it waits', async () => {
  vi.useFakeTimers();
  const quit = vi.fn(async () => {});
  const busy = machine(['running']);
  const request = shellQuit(() => [busy], quit)();
  await vi.waitFor(() => expect(confirm.current?.body).toContain(strings.titlebar.quitWorkingOne));
  (busy.threads as ThreadSummary[])[0]!.status = 'idle';
  await vi.advanceTimersByTimeAsync(QUIT_RECOUNT_MS);
  expect(confirm.current?.body).not.toContain(strings.titlebar.quitWorkingOne);
  expect(confirm.current?.body).toContain(strings.titlebar.quitResidentBody);
  confirm.answer(true);
  await request;
  expect(quit).toHaveBeenCalledTimes(1);
});

test('the copy of the choices is written before the app closes', async () => {
  window.localStorage.setItem('boite.zoom', '1.1');
  const closed = vi.fn();
  await desktopQuit(() => [], closed)();
  expect(invoke.mock.calls.map(([command]) => command)).toEqual(['remember_choices', 'quit_shell']);
  expect(closed).toHaveBeenCalledTimes(1);
  window.localStorage.removeItem('boite.zoom');
});
