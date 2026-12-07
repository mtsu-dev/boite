import { afterEach, expect, test, vi } from 'vitest';
import { TauriBridge } from './browser-bridge-tauri';
import { ZOOM_STEPS } from './zoom';

const { invoke, listen, shell } = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  listen: vi.fn(async () => () => undefined),
  /** The Windows shell's window and interface, as each test sets them. */
  shell: { windows: false, zoom: 1, scale: 1, rescaled: null as ((event: { payload: { scaleFactor: number } }) => void) | null }
}));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({
  scaleFactor: async () => shell.scale,
  onScaleChanged: async (handler: NonNullable<typeof shell.rescaled>) => { shell.rescaled = handler; return () => undefined; }
}) }));
vi.mock('./shell-platform', async (original) => ({ ...await original<typeof import('./shell-platform')>(), windowsShell: () => shell.windows }));
vi.mock('./zoom', async (original) => ({ ...await original<typeof import('./zoom')>(), currentZoom: () => shell.zoom }));

const kept = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio');
/** What WebView2 draws the interface at: the screen's scale, the text size and the webview's zoom. */
function ratio(value: number): void { Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value }); }

afterEach(() => {
  invoke.mockReset();
  listen.mockClear();
  if (kept) Object.defineProperty(window, 'devicePixelRatio', kept); else delete (window as unknown as Record<string, unknown>).devicePixelRatio;
  Object.assign(shell, { windows: false, zoom: 1, scale: 1, rescaled: null });
});

/** The rectangle the shell was last asked to place `id` at. */
async function placed(id: string): Promise<unknown> {
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('browser_set_bounds', expect.objectContaining({ id })));
  return invoke.mock.calls.filter(([command]) => command === 'browser_set_bounds').at(-1)![1]!.rect;
}

const slot = { x: 300, y: 48, width: 900, height: 700 };

test('every interface zoom WebView2 agrees with places the page exactly where the zoom alone did', async () => {
  invoke.mockResolvedValue(null);
  for (const scale of [1, 1.25, 1.5, 1.75]) {
    for (const zoom of ZOOM_STEPS) {
      Object.assign(shell, { windows: true, zoom, scale });
      // Chromium hands the ratio over in single precision.
      ratio(Math.fround(scale * zoom));
      const bridge = new TauriBridge();
      bridge.create('page', 'https://example.test');
      bridge.setBounds('page', slot);
      expect(await placed('page')).toEqual(zoom === 1 ? slot : { x: slot.x * zoom, y: slot.y * zoom, width: slot.width * zoom, height: slot.height * zoom });
      invoke.mockClear();
    }
  }
});

test('on Windows a page is placed by the scale WebView2 draws the interface at, not the zoom the UI asked for', async () => {
  invoke.mockResolvedValue(null);
  const near = (rect: typeof slot, factor: number) => ({ x: expect.closeTo(rect.x * factor, 9), y: expect.closeTo(rect.y * factor, 9), width: expect.closeTo(rect.width * factor, 9), height: expect.closeTo(rect.height * factor, 9) });
  // A text size of 113 % on a screen at 125 %.
  Object.assign(shell, { windows: true, zoom: 1, scale: 1.25 });
  ratio(1.25 * 1.13);
  let bridge = new TauriBridge();
  bridge.create('page', 'https://example.test');
  bridge.setBounds('page', slot);
  expect(await placed('page')).toEqual(near(slot, 1.13));
  // The webview zoomed out a rung the UI never set.
  invoke.mockClear();
  Object.assign(shell, { zoom: 1, scale: 1 });
  ratio(0.9);
  bridge = new TauriBridge();
  bridge.create('page', 'https://example.test');
  bridge.setBounds('page', slot);
  expect(await placed('page')).toEqual(near(slot, 0.9));
  // On a screen at 150 %, WebView2 can draw at its scale before the window hears of it:
  // a new ratio alone, the slot unmoved, is a new placement, and so is the window's new scale.
  invoke.mockClear();
  ratio(1.5);
  bridge.setBounds('page', slot);
  expect(await placed('page')).toEqual(near(slot, 1.5));
  invoke.mockClear();
  shell.rescaled!({ payload: { scaleFactor: 1.5 } });
  expect(await placed('page')).toEqual(slot);
  // Outside Windows the zoom places the page, as it always did.
  invoke.mockClear();
  shell.windows = false;
  ratio(1.8);
  bridge = new TauriBridge();
  bridge.create('page', 'https://example.test');
  bridge.setBounds('page', slot);
  expect(await placed('page')).toEqual(slot);
});

test('fixed viewport fits after panel resize and clearing it restores the whole slot', async () => {
  invoke.mockResolvedValue({});
  const bridge = new TauriBridge();
  bridge.create('page', 'https://example.test');
  bridge.setBounds('page', { x: 10, y: 80, width: 480, height: 600 });
  await bridge.protocol('page', 'Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080 });
  expect(invoke).toHaveBeenLastCalledWith('browser_protocol', { id: 'page', method: 'Emulation.setDeviceMetricsOverride', params: { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false, scale: .25 } });
  bridge.setBounds('page', { x: 10, y: 80, width: 960, height: 600 });
  await bridge.protocol('page', 'Runtime.evaluate', { expression: 'innerWidth' });
  expect(invoke).toHaveBeenCalledWith('browser_set_bounds', { id: 'page', rect: { x: 10, y: 110, width: 960, height: 540 } });
  await bridge.protocol('page', 'Emulation.clearDeviceMetricsOverride', {});
  expect(invoke).toHaveBeenLastCalledWith('browser_set_bounds', { id: 'page', rect: { x: 10, y: 80, width: 960, height: 600 } });
  expect(bridge.viewport('page')).toBeNull();
});

test('a tab opens in its profile and deleting a profile asks the shell directly', async () => {
  invoke.mockResolvedValue(undefined);
  const bridge = new TauriBridge();
  bridge.create('work', 'https://example.test', 'p-0123456789ab');
  bridge.create('plain', 'https://example.test');
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  expect(invoke).toHaveBeenNthCalledWith(1, 'browser_create', { id: 'work', url: 'https://example.test', profile: 'p-0123456789ab' });
  expect(invoke).toHaveBeenNthCalledWith(2, 'browser_create', { id: 'plain', url: 'https://example.test' });
  await bridge.deleteProfile('p-0123456789ab');
  expect(invoke).toHaveBeenLastCalledWith('browser_profile_delete', { profile: 'p-0123456789ab' });
  invoke.mockRejectedValueOnce('the profile is busy');
  await expect(bridge.deleteProfile('p-0123456789ab')).rejects.toBe('the profile is busy');
});

test('destroy and recreate of the same id wait for the earlier native commands', async () => {
  let finishCreate!: () => void;
  let finishDestroy!: () => void;
  const createGate = new Promise<void>((resolve) => { finishCreate = resolve; });
  const destroyGate = new Promise<void>((resolve) => { finishDestroy = resolve; });
  const commands: string[] = [];
  invoke.mockImplementation(async (command) => {
    expect(listen).toHaveBeenCalledTimes(1);
    commands.push(command);
    if (command === 'browser_create' && commands.length === 1) await createGate;
    if (command === 'browser_destroy') await destroyGate;
  });
  const bridge = new TauriBridge();
  bridge.create('same', 'https://example.invalid/first');
  await vi.waitFor(() => expect(commands).toEqual(['browser_create']));
  bridge.destroy('same');
  bridge.create('same', 'https://example.invalid/second');
  bridge.setBounds('same', { x: 1, y: 2, width: 300, height: 200 });
  await Promise.resolve();
  expect(commands).toEqual(['browser_create']);
  finishCreate();
  await vi.waitFor(() => expect(commands).toEqual(['browser_create', 'browser_destroy']));
  finishDestroy();
  await vi.waitFor(() => expect(commands).toEqual([
    'browser_create', 'browser_destroy', 'browser_create', 'browser_set_bounds'
  ]));
  expect(invoke).toHaveBeenNthCalledWith(3, 'browser_create', {
    id: 'same', url: 'https://example.invalid/second'
  });
});

test('a failed destroy reports its error and lets the same id be created again', async () => {
  invoke.mockImplementation(async (command) => {
    if (command === 'browser_destroy') throw new Error('native destroy refused');
  });
  const bridge = new TauriBridge();
  const events: unknown[] = [];
  bridge.on((event) => events.push(event));
  bridge.create('same', '');
  bridge.destroy('same');
  bridge.create('same', 'https://example.invalid/second');
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(3));
  expect(events).toEqual([{ type: 'destroyed', id: 'same' }, { type: 'failed', id: 'same', reason: 'native destroy refused' }]);
  expect(invoke.mock.calls.map(([command]) => command)).toEqual([
    'browser_create', 'browser_destroy', 'browser_create'
  ]);
});

test('native selection arms only a live surface and reports failure to its matching request', async () => {
  invoke.mockImplementation(async (command) => {
    if (command === 'browser_annotate') throw new Error('injection refused');
  });
  const bridge = new TauriBridge();
  const events: unknown[] = [];
  bridge.on(event => events.push(event));
  bridge.annotate('closed', 'ignored');
  bridge.create('active', 'https://example.test');
  bridge.annotate('active', 'request-a');
  await vi.waitFor(() => expect(events).toHaveLength(1));
  expect(invoke).toHaveBeenNthCalledWith(2, 'browser_annotate', { id: 'active', requestId: 'request-a' });
  expect(events).toEqual([{ type: 'selection-failed', id: 'active', requestId: 'request-a', reason: 'injection refused' }]);
});

test('a profile\'s cookies are read through a blank view of that profile, made for it and destroyed after', async () => {
  invoke.mockImplementation(async (command) => command === 'browser_cookies' ? { cookies: [{ name: 'sid' }] } : null);
  const bridge = new TauriBridge();
  expect(await bridge.cookies('p-work')).toEqual([{ name: 'sid' }]);
  const calls = invoke.mock.calls.map(([command, args]) => [command, args?.profile, args?.url]);
  expect(calls[0]).toEqual(['browser_create', 'p-work', '']);
  expect(calls[1]![0]).toBe('browser_cookies');
  await vi.waitFor(() => expect(invoke.mock.calls.at(-1)![0]).toBe('browser_destroy'));
  // The same throwaway view for all three, and the default profile is named by leaving it out.
  expect(new Set(invoke.mock.calls.map(([, args]) => args?.id)).size).toBe(1);
  invoke.mockClear();
  await bridge.cookies('default');
  expect(invoke.mock.calls[0]![1]).not.toHaveProperty('profile');
  // A read the shell refuses still destroys its view.
  invoke.mockImplementation(async (command) => { if (command === 'browser_cookies') throw new Error('requires Windows WebView2'); return null; });
  await expect(bridge.cookies('p-work')).rejects.toThrow('Windows WebView2');
  await vi.waitFor(() => expect(invoke.mock.calls.at(-1)![0]).toBe('browser_destroy'));
});

test('the agent browser relay does not queue a call behind one still waiting, as a recorder needs', async () => {
  let release: ((value: unknown) => void) | undefined;
  invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === 'browser_protocol' && (args?.params as { expression?: string })?.expression === 'ended()') return new Promise(resolve => { release = resolve; });
    return { ok: command };
  });
  const bridge = new TauriBridge();
  bridge.create('agent-1', 'about:blank');
  // The recorder's helper waits on its whole recording...
  const ended = bridge.relay('agent-1', 'Runtime.evaluate', { expression: 'ended()' });
  // ...while each frame still reaches it, and stop with them.
  await expect(bridge.relay('agent-1', 'Runtime.evaluate', { expression: 'frame()' })).resolves.toEqual({ ok: 'browser_protocol' });
  await expect(bridge.relay('agent-1', 'Runtime.evaluate', { expression: 'stop()' })).resolves.toEqual({ ok: 'browser_protocol' });
  expect(invoke.mock.calls[0]).toEqual(['browser_create', { id: 'agent-1', url: 'about:blank' }]);
  release!({ done: true });
  await expect(ended).resolves.toEqual({ done: true });
});

test('a popup the shell made is live without a create, and its page closing it destroys the surface', async () => {
  invoke.mockImplementation(async (command: string) => ({ ok: command }));
  const bridge = new TauriBridge();
  const events: unknown[] = [];
  bridge.on(event => events.push(event));
  bridge.create('agent-1', 'about:blank');
  await vi.waitFor(() => expect(listen).toHaveBeenCalledTimes(1));
  const shell = (listen.mock.calls[0] as unknown as [string, (message: { payload: unknown }) => void])[1];
  shell({ payload: { type: 'popup', id: 'agent-1', popup: 'agent-popup-1-0', url: 'https://example.test/send-as' } });
  expect(events).toContainEqual({ type: 'popup', id: 'agent-1', popup: 'agent-popup-1-0', url: 'https://example.test/send-as' });
  await expect(bridge.relay('agent-popup-1-0', 'Runtime.evaluate', { expression: 'opener !== null' })).resolves.toEqual({ ok: 'browser_protocol' });
  expect(invoke.mock.calls.filter(([command]) => command === 'browser_create')).toHaveLength(1);
  shell({ payload: { type: 'closed', id: 'agent-popup-1-0' } });
  expect(events).toContainEqual({ type: 'destroyed', id: 'agent-popup-1-0' });
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('browser_destroy', { id: 'agent-popup-1-0' }));
  await expect(bridge.relay('agent-popup-1-0', 'Runtime.evaluate', {})).rejects.toThrow('closed');
});
