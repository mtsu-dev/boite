/*
 * `boite desktop point` and its Dexter-1 client (docs/internals/desktop.md#dexter-pointer):
 * the msgpack codec, the protocol flow against a fake Dexter WebSocket server,
 * the actions played in order on a fake desktop, every button released on
 * stop and timeout, a bad address or key refused naming its field, the key
 * file, and the policy. No GPU and no real server: dexter-pointer.live.test.ts
 * plays on one, behind BOITE_E2E_DEXTER=1.
 */
import { afterEach, describe, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, statSync, writeFileSync, readFileSync, chmodSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkSettingsPatch, RpcErrorCode } from '@boite/contracts';
import { pack, unpack, type Packed } from '../src/desktop/pointer/msgpack.ts';
import { decode, encode } from '../src/desktop/pointer/protocol.ts';
import { playPointer, PointerError, type PointerDesktop } from '../src/desktop/pointer/client.ts';
import type { MouseCommand } from '../src/desktop/pointer/player.ts';
import { DexterPointer, KEY_FILE, LINUX_ONLY } from '../src/desktop/pointer/service.ts';
import { VirtualDesktops } from '../src/desktop/service.ts';
import { displayNumber, readCookie } from '../src/platform/x11-pointer.ts';
import { connect } from '../src/client.ts';
import { desktopCommand, DESKTOP_HELP } from '../src/desktop-cli.ts';
import { echoThread, startTestCore, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

const KEY = 'test-key-0123456789';

type Step = { rows: number[][]; status?: 'none' | 'complete' | 'impossible' };

interface FakeServer {
  url: string;
  received: Record<string, Packed>[];
  stop(): void;
}

/** A Dexter server that answers each requested observation with the next scripted step, and nothing once they run out. */
function fakeDexter(steps: Step[], options: { key?: string } = {}): FakeServer {
  const received: Record<string, Packed>[] = [];
  const queue = [...steps];
  const send = (ws: { send(data: Uint8Array): void }, message: Record<string, Packed>) => ws.send(pack(message));
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request, srv) {
      if (options.key && request.headers.get('authorization') !== `Bearer ${options.key}`) return new Response('bad key', { status: 401 });
      if (srv.upgrade(request)) return undefined;
      return new Response('upgrade required', { status: 426 });
    },
    websocket: {
      message(ws, data) {
        const message = unpack(new Uint8Array(data as Buffer)) as Record<string, Packed>;
        received.push(message);
        switch (message['type']) {
          case 'config': return send(ws, {
            type: 'server_config', protocol_version: 106, control_hz: 30,
            image_schedule: { request_stride: 4, images_per_request: 1, image_stride: 1, image_on_every_capture: true },
            play: { button_threshold: 0.5, cursor_deadzone: 0, scroll_threshold: 0.5, scroll_gain: 1 },
            combine: { name: 'play_steps', numbers: {} }, allowed_features: [], model: 'dexter-fake',
          });
          case 'view': return send(ws, { type: 'view_set', capture: message['wanted']! });
          case 'warmup': return send(ws, { type: 'warmup_done' });
          case 'session_begin': return send(ws, { type: 'session_ready', session_id: message['session_id']! });
          case 'session_end': return send(ws, { type: 'session_ended', session_id: message['session_id']! });
          case 'obs': {
            if (message['request'] !== true) return;
            const step = queue.shift();
            if (!step) return;
            const frame = message['frame_id'] as number;
            return send(ws, {
              type: 'actions', session_id: message['session_id']!, rows: step.rows, first_frame_id: frame + 1, read_frame_id: frame,
              inference_ms: 5, step_status: step.status ?? 'none',
            });
          }
        }
      },
    },
  });
  return { url: `ws://127.0.0.1:${server.port}/ws`, received, stop: () => server.stop(true) };
}

/** A 200x100 desktop that records the mouse; frames are a tiny fixed JPEG-like blob. */
function fakeDesktop() {
  const applied: MouseCommand[] = [];
  let releases = 0, closed = false, position = { x: 0, y: 0 };
  const desktop: PointerDesktop = {
    width: 200,
    height: 100,
    frame: async rect => new Uint8Array([0xff, 0xd8, rect.w & 0xff, rect.h & 0xff, 0xff, 0xd9]),
    position: async () => position,
    apply: async command => { applied.push(command); position = command.position; },
    releaseAll: async () => { releases++; },
    close: () => { closed = true; },
  };
  return { desktop, applied, releases: () => releases, closed: () => closed };
}

const move = (x: number, y: number, n: number) => Array.from({ length: n }, () => [x, y, 0, 0, 0]);
const press = (x: number, y: number, n: number) => Array.from({ length: n }, () => [x, y, 1, 0, 0]);

const servers: FakeServer[] = [];
const serve = (steps: Step[], options?: { key?: string }) => { const server = fakeDexter(steps, options); servers.push(server); return server; };
afterEach(() => { for (const server of servers.splice(0)) server.stop(); });

const play = (url: string, desktop: PointerDesktop, extra: Partial<Parameters<typeof playPointer>[0]> = {}) => playPointer({
  url, key: KEY, desktop, instruction: 'Click the Save button', timeoutMs: 5_000, until: 'done', signal: new AbortController().signal, packageVersion: '0.0.0-test',
  limits: { connectMs: 2_000, answerMs: 3_000 }, ...extra,
});

describe('msgpack and the protocol messages', () => {
  test('round-trips the shapes the protocol uses', () => {
    const value = { type: 'obs', n: -3, big: 70_000, f: 0.25, ok: true, none: null, bin: new Uint8Array([1, 2, 3]), list: [1, 'two', [3]], s: 'é'.repeat(40) };
    expect(unpack(pack(value))).toEqual(value);
    expect(() => unpack(new Uint8Array([0xc1]))).toThrow();
    expect(() => unpack(new Uint8Array([0x01, 0x02]))).toThrow();
  });

  test('encodes the client messages in the server\'s snake_case and refuses a bad server message naming the field', () => {
    const obs = unpack(encode({ type: 'obs', sessionId: 'abc123', jpeg: new Uint8Array([9]), state: [0.5, 0.5, 0, 0, 0], frameId: 3, t: 0.1, request: true })) as Record<string, Packed>;
    expect(obs).toMatchObject({ type: 'obs', session_id: 'abc123', frame_id: 3, request: true });
    expect(unpack(encode({ type: 'config', packageVersion: '1' }))).toMatchObject({ protocol_version: 106, platform: 'linux', features: [] });
    expect(() => decode(pack({ type: 'actions', session_id: 'abc', rows: [[0, 0, 0, 0, 'x']], first_frame_id: 2, read_frame_id: 1, inference_ms: 1 }))).toThrow('rows[0][4] must be a finite number');
    expect(() => decode(pack({ type: 'server_config', protocol_version: 105 }))).toThrow("missing field 'image_schedule'");
  });
});

describe('a play against a fake Dexter server', () => {
  test('sends the handshake, a frame per tick with the key in the header, and plays the steps in order until done', async () => {
    const server = serve([{ rows: move(0.5, 0.5, 4) }, { rows: [...press(0.5, 0.5, 2), ...move(0.5, 0.5, 2)], status: 'complete' }]);
    const fake = fakeDesktop();
    const result = await play(server.url, fake.desktop);
    expect(result).toMatchObject({ end: 'complete', steps: 2, model: 'dexter-fake' });
    expect(result.frames).toBeGreaterThan(4);
    const types = server.received.map(message => message['type']);
    expect(types.slice(0, 5)).toEqual(['config', 'view', 'warmup', 'session_begin', 'instruction']);
    expect(types.at(-1)).toBe('session_end');
    expect(server.received.find(message => message['type'] === 'instruction')).toMatchObject({ text: 'Click the Save button', frame_id: 0 });
    const frames = server.received.filter(message => message['type'] === 'obs');
    expect(frames[0]).toMatchObject({ request: true, frame_id: 0 });
    expect(frames[0]!['frame']).toEqual(new Uint8Array([0xff, 0xd8, 200, 100, 0xff, 0xd9]));
    // Moves to the centre, presses, then releases there: in that order.
    expect(fake.applied[0]!.position).toEqual({ x: 100, y: 50 });
    const firstDown = fake.applied.findIndex(command => command.leftDown);
    const firstUp = fake.applied.findIndex((command, at) => at > firstDown && !command.leftDown);
    expect(firstDown).toBeGreaterThan(0);
    expect(firstUp).toBeGreaterThan(firstDown);
    expect(fake.applied.slice(0, firstDown).every(command => !command.leftDown)).toBe(true);
    expect(fake.releases()).toBe(1);
  });

  test('`release` ends at the first button release', async () => {
    const server = serve([{ rows: [...press(0.2, 0.2, 2), ...move(0.2, 0.2, 4)] }]);
    const fake = fakeDesktop();
    const result = await play(server.url, fake.desktop, { until: 'release' });
    expect(result.end).toBe('released');
    expect(fake.applied.at(-1)).toMatchObject({ leftDown: false, position: { x: 40, y: 20 } });
  });

  test('a timeout ends a held drag with every button released and the session ended', async () => {
    const server = serve([{ rows: press(0.3, 0.3, 600) }]);
    const fake = fakeDesktop();
    const result = await play(server.url, fake.desktop, { timeoutMs: 600 });
    expect(result.end).toBe('timed out');
    expect(fake.applied.at(-1)!.leftDown).toBe(true);
    expect(fake.releases()).toBe(1);
    expect(server.received.at(-1)!['type']).toBe('session_end');
  });

  test('a stop ends the play at once with every button released', async () => {
    const server = serve([{ rows: press(0.3, 0.3, 600) }]);
    const fake = fakeDesktop();
    const stop = new AbortController();
    const pending = play(server.url, fake.desktop, { signal: stop.signal, timeoutMs: 10_000 });
    const started = Date.now();
    while (!fake.applied.some(command => command.leftDown) && Date.now() - started < 4_000) await Bun.sleep(10);
    stop.abort();
    const result = await pending;
    expect(result.end).toBe('stopped');
    expect(fake.releases()).toBe(1);
  });

  test('a stop during a frame capture sends no frame: neither the warmup nor an observation', async () => {
    for (const at of [1, 2]) {
      const server = serve([{ rows: move(0.5, 0.5, 60) }]);
      const fake = fakeDesktop();
      const stop = new AbortController();
      const frame = fake.desktop.frame;
      let captures = 0;
      // The owner turns Dexter off while the desktop is being captured.
      fake.desktop.frame = async rect => { if (++captures === at) stop.abort(); return await frame(rect); };
      const ended = await play(server.url, fake.desktop, { signal: stop.signal }).then(result => result.end, (error: Error) => error.message);
      expect(ended).toBe(at === 1 ? 'stopped before the warmup frame was sent' : 'stopped');
      // What was sent reaches the server after the play returns.
      await Bun.sleep(150);
      expect(server.received.map(message => message['type'])).not.toContain(at === 1 ? 'warmup' : 'obs');
      expect(fake.releases()).toBe(1);
    }
  });

  test('a wrong key is refused naming `key`, no server naming `dexterPointerUrl`', async () => {
    const server = serve([], { key: 'the-right-key' });
    const fake = fakeDesktop();
    const wrong = await rejection(play(server.url, fake.desktop));
    expect(wrong.reason).toBeInstanceOf(PointerError);
    expect((wrong.reason as PointerError).field).toBe('key');
    expect((wrong.reason as Error).message).not.toContain(KEY);
    const gone = serve([]);
    const url = gone.url;
    gone.stop();
    const unreachable = await rejection(play(url, fake.desktop));
    expect((unreachable.reason as PointerError).field).toBe('dexterPointerUrl');
    expect(fake.applied).toEqual([]);
  });

  test('no answer within the limit fails the play, buttons released', async () => {
    const server = serve([]);
    const fake = fakeDesktop();
    expect((await rejection(play(server.url, fake.desktop, { limits: { connectMs: 2_000, answerMs: 300 } }))).reason).toBeInstanceOf(PointerError);
    expect(fake.releases()).toBe(1);
  });
});

describe('settings, key and service', () => {
  let dir = '';
  let harness: TestCore | null = null;
  afterEach(async () => {
    await harness?.stop();
    harness = null;
    if (dir) rmSync(dir, { recursive: true, force: true });
    dir = '';
  });

  test('the server address must be ws or wss, refused naming dexterPointerUrl', () => {
    for (const url of ['http://192.0.2.10:8765/ws', 'ws://user:pw@192.0.2.10/ws', 'not a url', 'ws://192.0.2.10/ws#x']) {
      expect(checkSettingsPatch({ dexterPointerUrl: url })).toMatchObject({ ok: false, field: 'dexterPointerUrl' });
    }
    expect(checkSettingsPatch({ dexterPointerUrl: 'wss://dexter.example:8765/ws' }).ok).toBe(true);
    expect(checkSettingsPatch({ dexterPointerUrl: null }).ok).toBe(true);
  });

  function fakeCore(settings: Record<string, unknown>) {
    dir = mkdtempSync(join(tmpdir(), 'boite-dexter-'));
    return {
      dataDir: dir, version: '0.0.0-test',
      settings: { get: () => settings },
      policy: { onChange: () => () => {}, agentDesktopOff: () => false },
      bus: { onAny: () => () => {} },
    } as unknown as ConstructorParameters<typeof DexterPointer>[0];
  }
  const x11 = { kind: 'x11' as const, env: { DISPLAY: ':42', XAUTHORITY: '/nowhere/Xauthority' } };

  test('the key goes to an owner-only file, never in status, and a bad key is refused naming `key`', () => {
    const pointer = new DexterPointer(fakeCore({ dexterPointer: true, dexterPointerUrl: 'ws://192.0.2.10:8765/ws' }), { platform: 'linux' });
    expect(() => pointer.saveKey({ key: 'has space' })).toThrow(expect.objectContaining({ code: RpcErrorCode.InvalidParams, data: { field: 'key' } }));
    expect(() => pointer.saveKey({ key: KEY }, { encrypted: false } as never)).toThrow(expect.objectContaining({ data: expect.objectContaining({ field: 'connection' }) }));
    expect(pointer.saveKey({ key: KEY })).toEqual({ keySaved: true });
    const file = join(dir, KEY_FILE);
    if (process.platform !== 'win32') expect(statSync(file).mode & 0o777).toBe(0o600);
    const status = pointer.status('x11');
    expect(status).toEqual({ available: true, url: 'ws://192.0.2.10:8765/ws', keySaved: true });
    expect(JSON.stringify(status)).not.toContain(KEY);
    // A key file others could read is not used.
    if (process.platform !== 'win32') {
      chmodSync(file, 0o644);
      expect(pointer.status('x11').keySaved).toBe(false);
      chmodSync(file, 0o600);
    }
    expect(JSON.parse(readFileSync(file, 'utf8'))).toEqual({ key: KEY });
    expect(pointer.saveKey({ key: null })).toEqual({ keySaved: false });
  });

  test('refuses with the setting off, off Linux, and plays through the service with the saved key', async () => {
    const off = new DexterPointer(fakeCore({}), { platform: 'linux' });
    expect((await rejection(off.point('thr', x11, { threadId: 'thr', instruction: 'Click OK' }))).reason).toMatchObject({ message: expect.stringContaining('the Dexter pointer is off') });
    rmSync(dir, { recursive: true, force: true });
    const settings = { dexterPointer: true, dexterPointerUrl: '' };
    const fake = fakeDesktop();
    const core = fakeCore(settings);
    const mac = new DexterPointer(core, { platform: 'darwin', open: async () => fake.desktop });
    expect((await rejection(mac.point('thr', x11, { threadId: 'thr', instruction: 'Click OK' }))).reason).toMatchObject({ message: LINUX_ONLY });
    const pointer = new DexterPointer(core, { platform: 'linux', open: async () => fake.desktop, limits: { connectMs: 2_000, answerMs: 3_000 } });
    expect((await rejection(pointer.point('thr', x11, { threadId: 'thr', instruction: 'Click OK', timeoutSeconds: 0 }))).reason).toMatchObject({ data: { field: 'timeoutSeconds' } });
    const server = serve([{ rows: [...press(0.5, 0.5, 2), ...move(0.5, 0.5, 2)], status: 'complete' }], { key: KEY });
    settings.dexterPointerUrl = server.url;
    pointer.saveKey({ key: KEY });
    const result = await pointer.point('thr', x11, { threadId: 'thr', instruction: 'Click OK', timeoutSeconds: 5 });
    expect(result.end).toBe('complete');
    expect(fake.closed()).toBe(true);
  });

  test('a Release or Nightly build saves no key for this Dev experiment, but still answers and removes', () => {
    for (const version of ['2.0.0', '2.0.0-nightly.20261215.1']) {
      const core = fakeCore({});
      (core as { version: string }).version = version;
      const pointer = new DexterPointer(core, { platform: 'linux' });
      expect(() => pointer.saveKey({ key: KEY })).toThrow(expect.objectContaining({ code: RpcErrorCode.Refused, data: expect.objectContaining({ field: 'key' }) }));
      expect(existsSync(join(dir, KEY_FILE))).toBe(false);
      expect(pointer.saveKey({})).toEqual({ keySaved: false });
      expect(pointer.saveKey({ key: null })).toEqual({ keySaved: false });
      rmSync(dir, { recursive: true, force: true });
      dir = '';
    }
  });

  test('status says the pointer is unavailable when the machine has no virtual desktop, with the desktop\'s reason', async () => {
    harness = await startTestCore({ settings: { dexterPointer: true, dexterPointerUrl: 'ws://192.0.2.10:8765/ws' } });
    (harness.core as { desktops: VirtualDesktops }).desktops = new VirtualDesktops(harness.core, { tempRoot: harness.dataDir, platform: 'linux', tools: () => ({ available: false, reason: 'missing xvfb' }), pointer: { platform: 'linux' } });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const status = await owner.call('desktop.status', { threadId });
    expect(status.pointer).toMatchObject({ available: false, reason: 'no virtual desktop on this machine: missing xvfb' });
    owner.close();
  });

  test('agent status hides the Dexter address and a pending point cannot start during shutdown', async () => {
    const url = 'ws://192.0.2.10:8765/ws';
    harness = await startTestCore({ settings: { dexterPointer: true, dexterPointerUrl: url } });
    const desktops = new VirtualDesktops(harness.core, { platform: 'linux', tools: () => ({ available: true }) });
    (harness.core as { desktops: VirtualDesktops }).desktops = desktops;
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
    const io = { cwd: harness.dataDir, env: {}, out: () => {}, err: () => {} };
    try {
      expect((await owner.call('desktop.status', { threadId })).pointer?.url).toBe(url);
      const status = await desktopCommand(['status'], io, agent, threadId);
      expect(status.value).toMatchObject({ pointer: { available: true, url: null } });
      expect(status.lines).toContain('point: Dexter server, no key saved');
      expect(JSON.stringify(status)).not.toContain(url);
      const point = rejection(desktops.point({ threadId, instruction: 'Click OK' }));
      await desktops.stopAll();
      expect((await point).reason).toMatchObject({ message: 'Boite is stopping' });
    } finally { agent.close(); owner.close(); }
  });

  test('point keeps all words after -- as instruction text', async () => {
    const io = { cwd: tmpdir(), env: {}, out: () => {}, err: () => {} };
    const client = { call: async (_method: string, params: unknown) => {
      expect(params).toEqual({ threadId: 'thr', instruction: 'Click --until --timeout', timeoutSeconds: 5 });
      return { end: 'complete', frames: 1, seconds: 1, steps: 1 };
    } } as unknown as Parameters<typeof desktopCommand>[2];
    await desktopCommand(['point', '--timeout', '5', '--', 'Click', '--until', '--timeout'], io, client, 'thr');
  });

  test('agentDesktop: false in the machine policy refuses point', async () => {
    dir = mkdtempSync(join(tmpdir(), 'boite-dexter-policy-'));
    const file = join(dir, 'policy.json');
    writeFileSync(file, JSON.stringify({ agentDesktop: false }));
    harness = await startTestCore({ policyFile: file, settings: { dexterPointer: true } });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const refused = await rejection(owner.call('desktop.point', { threadId, instruction: 'Click OK' }));
    expect(refused.reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused, data: { policy: 'agentDesktop' } } });
    owner.close();
  });
});

describe('the X11 side and the CLI words', () => {
  test('reads the display number and the cookie of that display', () => {
    expect(displayNumber(':7')).toBe(7);
    expect(displayNumber('unix:12.0')).toBe(12);
    expect(displayNumber('host:0')).toBeNull();
    const entry = (display: string, cookie: number[]) => {
      const text = (value: string) => [value.length >> 8, value.length & 0xff, ...new TextEncoder().encode(value)];
      return [1, 0, ...text('box'), ...text(display), ...text('MIT-MAGIC-COOKIE-1'), 0, cookie.length, ...cookie];
    };
    const file = new Uint8Array([...entry('3', [1, 2]), ...entry('7', [7, 7, 7])]);
    expect(readCookie(file, 7)).toEqual(new Uint8Array([7, 7, 7]));
    expect(readCookie(file, 9)).toBeNull();
  });

  test('help says Linux only and that scrolling stays with agent-desktop', () => {
    expect(DESKTOP_HELP).toContain('point "<instruction>"');
    expect(DESKTOP_HELP).toContain('Linux');
    expect(DESKTOP_HELP).toContain('agent-desktop scroll');
  });
});
