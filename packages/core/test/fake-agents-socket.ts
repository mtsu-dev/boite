import { createServer, type Server, type Socket } from 'node:net';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

/**
 * A BoiteOS agents socket for tests: a unix socket server that speaks the
 * `{"op":"host"}` contract. Each request line is kept; `follow` keeps its
 * connection open and `line` writes a stream line to it.
 */
export interface FakeAgentsSocket {
  path: string;
  /** Every `host` object received, in order. */
  received: Record<string, unknown>[];
  /** A refusal for the next request with this `do`, as osd words it. */
  refuse(op: string, why: string): void;
  /** Writes one line to the follower of `id`; false when none is attached. */
  line(id: string, value: unknown): boolean;
  /** Ends the follower of `id` without a close line. */
  drop(id: string): void;
  followers(): string[];
  close(): Promise<void>;
}

export async function fakeAgentsSocket(): Promise<FakeAgentsSocket> {
  const dir = mkdtempSync(join(tmpdir(), 'boite-agents-sock-'));
  const path = join(dir, 'agents.sock');
  const received: Record<string, unknown>[] = [];
  const refusals = new Map<string, string>();
  const follows = new Map<string, Socket>();
  const sockets = new Set<Socket>();
  let next = 0;
  const write = (socket: Socket, value: unknown) => { if (!socket.destroyed) socket.write(`${JSON.stringify(value)}\n`); };
  const server: Server = createServer(socket => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    socket.on('error', () => undefined);
    let buffer = '';
    socket.on('data', chunk => {
      buffer += chunk.toString('utf8');
      const end = buffer.indexOf('\n');
      if (end < 0) return;
      const line = JSON.parse(buffer.slice(0, end)) as { op: string; host: Record<string, unknown>; accept: string };
      buffer = '';
      if (line.op !== 'host') { write(socket, { error: 'agent exec', why: `unknown op ${line.op}` }); socket.end(); return; }
      const host = line.host;
      received.push(host);
      const op = String(host.do);
      const refusal = refusals.get(op);
      if (refusal !== undefined) {
        refusals.delete(op);
        write(socket, { error: `host ${op}`, why: refusal, next: 'os host --help' });
        socket.end();
        return;
      }
      if (op === 'open-request') {
        next += 1;
        write(socket, { host: {
          id: `h${next}`, thread: 'osd-thread-1', project: 'ops', minutes: host.minutes, reason: host.reason,
          facts: { thread: 'osd-thread-1', project: 'ops', uid: 1000, disk_used_pct: 97, disk_free_bytes: 1_048_576, alerts: ['disk almost full'], alerts_more: 0, agent: 'a12' },
        } });
        socket.end();
      } else if (op === 'grant') {
        write(socket, { host: { id: host.id, until_unix: Math.floor(Date.now() / 1000) + Number(host.minutes) * 60 } });
        socket.end();
      } else if (op === 'follow') {
        follows.set(String(host.id), socket);
        socket.on('close', () => { if (follows.get(String(host.id)) === socket) follows.delete(String(host.id)); });
        write(socket, { ev: 'open', id: host.id, until_unix: Math.floor(Date.now() / 1000) + 900 });
      } else if (op === 'revoke') {
        write(socket, { host: { ok: true } });
        socket.end();
        const follower = follows.get(String(host.id));
        if (follower !== undefined) {
          write(follower, { ev: 'close', reason: 'revoked', report: { changed: [{ path: '/root/.ssh/authorized_keys', change: 'modified', before: { sha256: 'aa' }, after: { sha256: 'bb' } }], changed_more: 0, commands: 1, failed: 0 } });
          follower.end();
        }
      } else {
        write(socket, { host: { ok: true } });
        socket.end();
      }
    });
  });
  await new Promise<void>(resolve => server.listen(path, resolve));
  return {
    path, received,
    refuse: (op, why) => { refusals.set(op, why); },
    line: (id, value) => {
      const follower = follows.get(id);
      if (follower === undefined) return false;
      write(follower, value);
      return true;
    },
    drop: id => { follows.get(id)?.destroy(); follows.delete(id); },
    followers: () => [...follows.keys()],
    close: async () => {
      for (const socket of sockets) socket.destroy();
      await new Promise<void>(resolve => server.close(() => resolve()));
      rmSync(dir, { recursive: true, force: true });
    },
  };
}
