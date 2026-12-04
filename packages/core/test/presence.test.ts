import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer, type Server, type Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { PRESENCE_BRANDS, PRESENCE_LINK, RpcErrorCode, type PresenceStatus } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { encodeFrame, FrameReader, Op, socketCandidates, socketLabel } from '../src/presence/ipc.ts';
import { registerPresence } from '../src/presence/rpc.ts';
import { PresenceService, type PresenceOwner } from '../src/presence/service.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';

/** A chat app on a socket, as Discord and arRPC answer: READY after the handshake, an answer to each SET_ACTIVITY, every frame recorded. */
class FakeChatApp {
  readonly frames: { op: number; payload: any }[] = [];
  /** Answers SET_ACTIVITY with an ERROR, as Discord does for an unknown application. */
  refuse = false;
  readonly sockets = new Set<Socket>();
  readonly server: Server;
  constructor(readonly path: string, user: { username: string; global_name?: string } | null) {
    this.server = createServer((socket) => {
      this.sockets.add(socket);
      socket.on('close', () => this.sockets.delete(socket));
      const reader = new FrameReader();
      socket.on('data', (chunk: Buffer) => {
        for (const frame of reader.push(chunk)) {
          this.frames.push(frame);
          if (frame.op === Op.Handshake) socket.write(encodeFrame(Op.Frame, { cmd: 'DISPATCH', evt: 'READY', data: { v: 1, user } }));
          const command = frame.payload as { cmd?: string; nonce?: string; args?: { activity?: unknown } };
          if (frame.op === Op.Frame && command.cmd === 'SET_ACTIVITY') {
            socket.write(encodeFrame(Op.Frame, this.refuse
              ? { cmd: 'SET_ACTIVITY', evt: 'ERROR', data: { code: 4000, message: 'Unknown Application' }, nonce: command.nonce }
              : { cmd: 'SET_ACTIVITY', evt: null, data: command.args?.activity ?? null, nonce: command.nonce }));
          }
        }
      });
    });
  }
  listen(): Promise<void> { return new Promise(resolve => this.server.listen(this.path, resolve)); }
  activities(): any[] { return this.frames.filter(f => f.op === Op.Frame && f.payload.cmd === 'SET_ACTIVITY').map(f => f.payload.args.activity ?? null); }
  close(): Promise<void> {
    for (const socket of this.sockets) socket.destroy();
    return new Promise(resolve => this.server.close(() => resolve()));
  }
}

let dir = '';
const apps: FakeChatApp[] = [];
const services: PresenceService[] = [];
let harness: TestCore | null = null;
afterEach(async () => {
  for (const service of services.splice(0)) service.close();
  for (const app of apps.splice(0)) await app.close();
  await harness?.stop();
  harness = null;
  if (dir) rmSync(dir, { recursive: true, force: true });
  dir = '';
});

function chatPath(name: string): string {
  if (!dir) dir = mkdtempSync(join(tmpdir(), 'boite-presence-'));
  return process.platform === 'win32' ? `\\\\.\\pipe\\${basename(dir)}-${name}` : join(dir, name);
}

async function chatApp(name: string, user: { username: string; global_name?: string } | null): Promise<FakeChatApp> {
  const app = new FakeChatApp(chatPath(name), user);
  await app.listen();
  apps.push(app);
  return app;
}

function owner(): PresenceOwner & { statuses: PresenceStatus[]; closeSocket(): void } {
  const closers: (() => void)[] = [];
  const statuses: PresenceStatus[] = [];
  return {
    id: 'owner-1', statuses,
    sendEvent: (_name, payload) => statuses.push(payload),
    onClose: (callback) => { closers.push(callback); return () => closers.splice(closers.indexOf(callback), 1); },
    closeSocket: () => { for (const close of closers.splice(0)) close(); },
  };
}

function service(paths: () => string[], paceMs = 4_000): PresenceService {
  const made = new PresenceService({ applicationId: '1234', kind: 'nightly', log: () => {}, candidates: paths, paceMs, scanMs: 50 });
  services.push(made);
  return made;
}

test('one activity reaches Discord and a second chat app side by side, paced, then is cleared when the app that set it leaves', async () => {
  const discord = await chatApp('discord-ipc-0', { username: 'ada', global_name: 'Ada' });
  const bridge = await chatApp('discord-ipc-1', null);
  const presence = service(() => [discord.path, bridge.path, chatPath('discord-ipc-2')], 300);
  const app = owner();

  const status = await presence.set({ details: 'Working on boite', state: '2 agents · Opus 5.5', startedAt: 1_700_000_000_000, button: 'Get Boite' }, app);
  expect(status.active).toBe(true);
  await waitFor(() => discord.activities().length === 1 && bridge.activities().length === 1);
  expect(discord.frames[0]).toEqual({ op: Op.Handshake, payload: { v: 1, client_id: '1234' } });
  expect(discord.activities()[0]).toEqual({
    // A Nightly core says so, with the night icon: the heading and the logo follow the build.
    type: 0, name: 'boite (de nuit)', details: 'Working on boite', state: '2 agents · Opus 5.5', timestamps: { start: 1_700_000_000_000 },
    assets: { large_image: PRESENCE_BRANDS.nightly.image, large_text: 'boite (de nuit)' }, buttons: [{ label: 'Get Boite', url: PRESENCE_LINK }],
  });
  await waitFor(() => presence.status().targets.length === 2);
  expect(presence.status().targets.sort((a, b) => a.socket.localeCompare(b.socket))).toEqual([{ socket: socketLabel(discord.path), user: 'Ada' }, { socket: socketLabel(bridge.path), user: null }]);

  // Three changes inside one pace: the chat app gets the last, once, after the pause.
  await presence.set({ details: 'Working on boite', state: '3 agents' }, app);
  await presence.set({ details: 'Working on boite', state: '4 agents' }, app);
  await presence.set({ details: 'Working on boite', state: '5 agents' }, app);
  expect(discord.activities().length).toBe(1);
  await waitFor(() => discord.activities().length === 2);
  await Bun.sleep(400);
  expect(discord.activities().map(each => each?.state)).toEqual(['2 agents · Opus 5.5', '5 agents']);

  app.closeSocket();
  await waitFor(() => discord.sockets.size === 0 && bridge.sockets.size === 0);
  expect(discord.activities().at(-1)).toBeNull();
  expect(presence.status()).toEqual({ active: false, targets: [] });
});

test('a chat app started later gets the activity at the next look, and one that leaves is dropped from the status', async () => {
  const path = chatPath('discord-ipc-0');
  const presence = service(() => [path]);
  const app = owner();
  expect((await presence.set({ details: 'Idle in Boite' }, app)).targets).toEqual([]);
  const discord = await chatApp('discord-ipc-0', { username: 'ada' });
  await waitFor(() => discord.activities().length === 1 && app.statuses.length > 0);
  expect(app.statuses.at(-1)).toEqual({ active: true, targets: [{ socket: socketLabel(discord.path), user: 'ada' }] });
  await discord.close();
  apps.splice(apps.indexOf(discord), 1);
  await waitFor(() => app.statuses.at(-1)?.targets.length === 0);
});

test('a chat app\'s close frame or a refusal leaves the others showing', async () => {
  const quitting = await chatApp('discord-ipc-0', { username: 'ada' });
  const staying = await chatApp('discord-ipc-1', { username: 'ada' });
  const refusing = await chatApp('discord-ipc-2', { username: 'ada' });
  refusing.refuse = true;
  const presence = service(() => [quitting.path, staying.path, refusing.path]);
  const app = owner();
  await presence.set({ details: 'Working' }, app);
  await waitFor(() => presence.status().targets.length === 2 && refusing.activities().length === 1);
  // The app that answered with an error is not listed as showing it.
  await Bun.sleep(50);
  expect(presence.status().targets.map(t => t.socket).sort()).toEqual([socketLabel(quitting.path), socketLabel(staying.path)]);
  for (const socket of quitting.sockets) socket.write(encodeFrame(Op.Close, { code: 4000, message: 'Invalid Client ID' }));
  await waitFor(() => presence.status().targets.length === 1);
  expect(presence.status().targets[0]!.socket).toBe(socketLabel(staying.path));
  expect(app.statuses.at(-1)).toEqual({ active: true, targets: [{ socket: socketLabel(staying.path), user: 'ada' }] });
});

test('only the socket that set the presence clears it', async () => {
  const discord = await chatApp('discord-ipc-0', { username: 'ada' });
  const presence = service(() => [discord.path]);
  const shell = owner();
  await presence.set({ details: 'Working' }, shell);
  await waitFor(() => presence.status().targets.length === 1);
  expect(await presence.set(null, { ...owner(), id: 'tab-1' })).toMatchObject({ active: true });
  expect(discord.activities()).toHaveLength(1);
  await presence.set(null, shell);
  expect(presence.status()).toEqual({ active: false, targets: [] });
});

test('the sockets looked for: ten pipes on Windows, the runtime, temporary and sandbox folders elsewhere', () => {
  const windows = socketCandidates('win32', {});
  expect(windows).toHaveLength(10);
  expect(windows[0]).toBe('\\\\.\\pipe\\discord-ipc-0');
  expect(socketLabel(windows[3]!)).toBe('discord-ipc-3');
  const linux = socketCandidates('linux', { XDG_RUNTIME_DIR: '/run/user/1000', TMPDIR: '/tmp' });
  expect(linux[0]).toBe('/run/user/1000/discord-ipc-0');
  expect(linux).toContain('/run/user/1000/app/com.discordapp.Discord/discord-ipc-0');
  expect(linux).toContain('/run/user/1000/app/dev.vencord.Vesktop/discord-ipc-9');
  expect(linux).toContain('/tmp/snap.discord/discord-ipc-0');
  expect(new Set(linux).size).toBe(linux.length);
  expect(socketLabel('/run/user/1000/app/dev.vencord.Vesktop/discord-ipc-1')).toBe('app/dev.vencord.Vesktop/discord-ipc-1');
});

test('presence.set checks its activity, is the owner\'s alone, and clears from any build', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  expect(await client.call('presence.set', { activity: { details: 'x' } } as never).catch(error => error)).toMatchObject({ rpc: { code: RpcErrorCode.InvalidParams, data: { field: 'activity.details' } } });
  expect(await client.call('presence.set', { activity: { details: 'Working', color: 'red' } } as never).catch(error => error)).toMatchObject({ rpc: { code: RpcErrorCode.InvalidParams, data: { field: 'activity.color' } } });
  expect(await client.call('presence.set', { activity: null })).toEqual({ active: false, targets: [] });
  // A browser tab on this machine is loopback and the owner, but not the desktop app.
  const tab = await connect(harness.url, harness.token, { client: { name: 'pwa', version: 'test' } });
  try {
    expect(await tab.call('presence.set', { activity: { details: 'Working' } }).catch(error => error)).toMatchObject({ rpc: { code: RpcErrorCode.Refused, data: { field: 'connection' } } });
  } finally { tab.close(); }
  const { grant } = await client.call('pairing.grant', {});
  const session = harness.core.sessions.exchange(grant, { name: 'phone', version: 'test' });
  const device = await connect(harness.url, session.token);
  try {
    expect(await device.call('presence.set', { activity: { details: 'Working' } }).catch(error => error)).toMatchObject({ rpc: { code: RpcErrorCode.Refused } });
  } finally { device.close(); }
});

test('a Release core shows the desktop app\'s presence too, under the Release brand: it is no longer an experiment', async () => {
  harness = await startTestCore({ version: '2.0.0', agentDefaults: 'boot' });
  const app = await chatApp('discord-ipc-0', { username: 'tester' });
  expect(harness.core.router.has('presence.set')).toBe(true);
  // Use only the test socket. The real Windows pipe names cannot be redirected by a temporary directory.
  const presence = new PresenceService({ applicationId: '1234', kind: 'release', log: () => {}, candidates: () => [app.path] });
  services.push(presence);
  registerPresence(harness.core, presence);
  const shell = await connect(harness.url, harness.token, { client: { name: 'shell', version: 'test' } });
  try {
    const shown = await shell.call('presence.set', { activity: { details: 'Working', state: '4.2M tokens burned today' } });
    expect(shown.active).toBe(true);
    await waitFor(() => app.activities().length > 0);
    expect(app.activities()[0]).toMatchObject({ details: 'Working', name: PRESENCE_BRANDS.release.name, assets: { large_image: PRESENCE_BRANDS.release.image } });
  } finally {
    shell.close();
  }
});
