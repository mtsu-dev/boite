import { existsSync } from 'node:fs';
import { connect, type Socket } from 'node:net';
import { StringDecoder } from 'node:string_decoder';

/**
 * A client of the BoiteOS agents socket, for its `host` op: one JSON line per
 * request, replies as LF-terminated JSON lines; `follow` keeps the connection
 * open and streams the grant's lines. No shelling out.
 *
 * The request line is `{"op":"host","host":{"do":...},"accept":"application/json"}`.
 * A refusal is an object with a string `error` (and `why`), at the top level or
 * under `host`; a success is the object under `host`, or the bare object.
 */
const DEFAULT_PATH = '/run/boiteos/agents.sock';
/** A reply line longer than this is no answer of the agents socket's: the connection is dropped. */
const LINE_MAX = 256 * 1024;
const CALL_MS = 10_000;

/** The socket path, read at each call so a test points the core at its own server. */
export function agentsSocketPath(): string { return process.env.BOITEOS_AGENTS_SOCKET || DEFAULT_PATH; }

export function agentsSocketPresent(): boolean { return existsSync(agentsSocketPath()); }

/** The agents socket refused, or could not be reached; the message is what to tell the caller. */
export class HostRefusal extends Error {}

type Line = Record<string, unknown>;

function record(value: unknown): Line | null {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Line : null;
}

/** The answer under the envelope, or a `HostRefusal` carrying osd's reason. */
export function unwrapHost(value: unknown): Line {
  const outer = record(value);
  if (outer === null) throw new HostRefusal('the agents socket answered something that is not an object');
  const inner = record(outer.host);
  for (const level of inner === null ? [outer] : [outer, inner]) {
    if (typeof level.error === 'string') throw new HostRefusal(typeof level.why === 'string' && level.why.trim() !== '' ? level.why : level.error);
  }
  return inner ?? outer;
}

function request(host: Line): string { return `${JSON.stringify({ op: 'host', host, accept: 'application/json' })}\n`; }

/** Calls `onLine` with each complete line; false once a line runs past `LINE_MAX`. Exported for its test. */
export function lineReader(onLine: (line: string) => void): (chunk: Buffer | string) => boolean {
  let buffer = '';
  // A character split across two chunks is held until its last byte comes.
  const decoder = new StringDecoder('utf8');
  return chunk => {
    buffer += typeof chunk === 'string' ? chunk : decoder.write(chunk);
    for (let end = buffer.indexOf('\n'); end >= 0; end = buffer.indexOf('\n')) {
      const line = buffer.slice(0, end).trim();
      buffer = buffer.slice(end + 1);
      if (line !== '') onLine(line);
    }
    return buffer.length <= LINE_MAX;
  };
}

/** One request, its first reply line. */
export function hostCall(host: Line, timeoutMs = CALL_MS): Promise<Line> {
  const what = String(host.do);
  return new Promise((resolve, reject) => {
    let socket: Socket;
    let done = false;
    const finish = (error: Error | null, value?: Line) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      socket.destroy();
      if (error === null) resolve(value!);
      else reject(error);
    };
    const timer = setTimeout(() => finish(new HostRefusal(`the agents socket did not answer ${what} within ${Math.round(timeoutMs / 1000)} s`)), timeoutMs);
    try { socket = connect(agentsSocketPath()); } catch (error) {
      clearTimeout(timer);
      reject(new HostRefusal(`the agents socket is unreachable: ${error instanceof Error ? error.message : String(error)}`));
      return;
    }
    const read = lineReader(line => {
      let parsed: unknown;
      try { parsed = JSON.parse(line); } catch { finish(new HostRefusal(`the agents socket answered ${what} with a line that is not JSON`)); return; }
      try { finish(null, unwrapHost(parsed)); } catch (error) { finish(error as Error); }
    });
    socket.on('connect', () => socket.write(request(host)));
    socket.on('data', chunk => { if (!read(chunk)) finish(new HostRefusal(`the agents socket answered ${what} with a line too long`)); });
    socket.on('error', error => finish(new HostRefusal(`the agents socket is unreachable: ${error.message}`)));
    socket.on('close', () => finish(new HostRefusal(`the agents socket closed before answering ${what}`)));
  });
}

export interface HostFollower {
  /** True once the stream's first line came, false when it ended or `ATTACH_MS` passed first. */
  attached: Promise<boolean>;
  /**
   * Answers a `run` line with `{"ack":n}`: osd starts command `n` only after
   * it. Call it once the command is stored in the journal, never before and
   * never for a line that failed to store.
   */
  ack(n: number): void;
  /** Ends the stream from this side; `onEnd` is not called. */
  close(): void;
}

const ATTACH_MS = 5_000;

/**
 * `follow`: every stream line goes to `onLine`, unwrapped. `onEnd` is called
 * once when the stream ends from the other side, with osd's refusal when the
 * stream was refused, or null. The only lines this side sends back are acks.
 */
export function hostFollow(id: string, onLine: (line: Line) => void, onEnd: (refusal: string | null) => void): HostFollower {
  let ended = false;
  let attach: (value: boolean) => void = () => undefined;
  const attached = new Promise<boolean>(resolve => { attach = resolve; });
  const timer = setTimeout(() => attach(false), ATTACH_MS);
  const end = (refusal: string | null) => {
    if (ended) return;
    ended = true;
    clearTimeout(timer);
    attach(false);
    socket.destroy();
    onEnd(refusal);
  };
  const socket = connect(agentsSocketPath());
  const read = lineReader(line => {
    if (ended) return;
    let value: Line;
    try { value = unwrapHost(JSON.parse(line)); } catch (error) {
      end(error instanceof HostRefusal ? error.message : 'the follow stream sent a line that is not JSON');
      return;
    }
    clearTimeout(timer);
    attach(true);
    onLine(value);
  });
  socket.on('connect', () => socket.write(request({ do: 'follow', id })));
  socket.on('data', chunk => { if (!read(chunk)) end('the follow stream sent a line too long'); });
  socket.on('error', error => end(`the agents socket is unreachable: ${error.message}`));
  socket.on('close', () => end(null));
  return {
    attached,
    ack: n => { if (!ended && !socket.destroyed) socket.write(`${JSON.stringify({ ack: n })}\n`); },
    close: () => { ended = true; clearTimeout(timer); attach(false); socket.destroy(); },
  };
}
