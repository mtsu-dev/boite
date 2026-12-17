import type { TurnContext, TurnRefusal } from '../types.ts';
import { antigravitySteps, type PromptStep } from './antigravity-steps.ts';

const EXECUTION = 'Agent execution error:';
const LOST = 'Agent connection was lost and could not be re-established:';
const NETWORK = 'There was a network issue connecting to the server, please try again.';
const LIMIT = 'Usage Limit Reached\n\nYou have reached your current quota for this period.';
const ACCOUNT = 'the Antigravity account that signed this conversation is temporarily unavailable; retry after Retry-After';
const MAX_FRAME = 16_384;
const PREFIXES = [EXECUTION, LOST, NETWORK, LIMIT, ACCOUNT];

function notice(text: string): boolean {
  return /^Note: browser automation (?:is unavailable this session|could not start this session).+chrome-devtools-mcp.+\n\n$/.test(text)
    || /^(?:gemini|claude|gpt)-[\w.-]+ is no longer available\. Using (?:gemini|claude|gpt)-[\w.-]+\.\n\n$/i.test(text);
}

function envelope(text: string): boolean {
  return PREFIXES.some(prefix => text.startsWith(prefix))
    || /^The MCP server '[\w-]+' failed to initialize[.:]/.test(text)
    || text.startsWith('Browser automation could not start (the chrome-devtools-mcp tool provider failed to launch), so this request could not be completed.');
}

const UNITS: Record<string, number> = { h: 3_600_000, m: 60_000, s: 1000, ms: 1, us: 0.001, 'µs': 0.001, 'μs': 0.001, ns: 0.000001 };

function noticeReset(wire: string): number | null {
  if (!wire.startsWith(LIMIT)) return null;
  const date = /Your limit will reset on (.+ UTC)\.$/.exec(wire)?.[1];
  if (date && Number.isFinite(Date.parse(date))) return Date.parse(date);
  const delay = /Your limit will reset in (.+)\.$/.exec(wire)?.[1];
  if (!delay) return null;
  const seconds: Record<string, number> = { day: 86400, hour: 3600, minute: 60, second: 1 };
  let total = 0;
  for (const part of delay.split(', ')) {
    const match = /^(\d+) (day|hour|minute|second)s?$/.exec(part);
    if (!match) return null;
    total += Number(match[1]) * seconds[match[2]!]!;
  }
  return total > 0 && Number.isSafeInteger(total * 1000) ? Date.now() + total * 1000 : null;
}

function resetTime(body: string): number | null {
  const timestamp = /\bquotaResetTimeStamp"?\s*:\s*"?([\dT:Z.+-]+)/.exec(body)?.[1];
  if (timestamp && Number.isFinite(Date.parse(timestamp))) return Date.parse(timestamp);
  const delay = /\bquotaResetDelay"?\s*:\s*"?([\d.a-zµμ]+)/.exec(body)?.[1]
    ?? /\bretryDelay"?\s*:\s*"?([\d.a-zµμ]+)/.exec(body)?.[1]
    ?? /\bResets in ([\d.a-zµμ]*[a-z])/.exec(body)?.[1];
  if (!delay || !/^(?:\d+(?:\.\d+)?(?:[numµμ]?s|h|m))+$/.test(delay)) return null;
  let ms = 0;
  for (const [, value, unit] of delay.matchAll(/([\d.]+)([numµμ]?s|h|m)/g)) ms += Number(value) * UNITS[unit!]!;
  return ms > 0 && Number.isSafeInteger(Math.ceil(ms)) ? Date.now() + Math.ceil(ms) : null;
}

type Failure = { message: string; refusal?: TurnRefusal; reconnect?: boolean };

/** Raw step data carries the status and reset even when ACP kept only a
 * sentence. Never surface the binary payload or its trailing stack trace. */
function apiError(body: string) {
  const api = /Error (\d{1,3}), Message: ([^\p{Cc}]*?), Status:/u.exec(body);
  const status = /([A-Z_]{1,64}) \(code (\d{3})\): ([^\p{Cc}]+)/u.exec(body);
  const code = Number(api?.[1] ?? status?.[2]);
  return { code, message: (api?.[2] ?? status?.[3])?.trim() };
}

function failure(body: string, wire: string, refused: boolean): Failure {
  const { code, message } = apiError(body);
  if (refused || wire.startsWith(LIMIT) || code === 429 || /\b(?:QUOTA_EXHAUSTED|RESOURCE_EXHAUSTED)\b/.test(body)) {
    return {
      message: 'Antigravity has reached its quota or request limit.',
      refusal: { kind: 'usage-limit', resetsAt: resetTime(body) ?? noticeReset(wire) },
    };
  }
  if (wire.startsWith(LOST)) return { message: 'The Antigravity connection was lost.', refusal: { kind: 'capacity' }, reconnect: true };
  if (body.includes(ACCOUNT) || wire.startsWith(ACCOUNT)) return { message: 'The Antigravity account for this conversation is temporarily unavailable.', refusal: { kind: 'capacity' } };
  if (code >= 500 && code < 600) return { message: message?.slice(0, 1000) || 'Antigravity is unavailable.', refusal: { kind: 'capacity' } };
  if (body.includes('request failed: stream idle timeout')) return { message: 'Antigravity timed out waiting for the server.', refusal: { kind: 'capacity' } };
  // A protobuf field tag can follow EOF immediately as the digit 2.
  if (body.includes(NETWORK) || /(?:stream reading error:|request failed: (?:Post|Get) "[^"\n]{1,512}":)[^\n]{0,256}\b(?:EOF|broken pipe|connection reset by peer|i\/o timeout|connection refused|context deadline exceeded|TLS handshake timeout|no such host|network is unreachable)(?![A-Za-z_])/.test(body)) {
    return { message: 'Antigravity lost its network connection.', refusal: { kind: 'capacity' } };
  }
  return { message: (wire || message)?.slice(0, 1000) || 'Antigravity stopped because of an error.' };
}

/** The server sends an execution failure as the final assistant chunk, then
 * end_turn. Keep one frame until the next chunk or the prompt outcome. */
export class AntigravityOutput {
  #pending = '';
  #initial = true;
  #check: (() => PromptStep | undefined) | undefined;

  constructor(private readonly ctx: TurnContext, private readonly write: (text: string) => void) {}

  begin(home: string, sessionId: string): void {
    this.#check = antigravitySteps(home, sessionId);
  }

  get suspect(): boolean {
    return envelope(this.#pending.trim());
  }

  /** After a failed wake the transcript can still end in a pending system message. */
  failedWake(): boolean {
    const step = this.#check?.();
    return step !== undefined && 'error' in step;
  }

  chunk(text: string): void {
    if (this.#initial && notice(text)) {
      const detail = text.trim().slice(0, 500);
      this.ctx.reportProgress?.('working', detail);
      this.ctx.log('warn', detail, { kind: 'provider-output', event: 'provider.output' });
      return;
    }
    this.#initial = false;
    const prefix = this.#pending.trimStart();
    // The status token itself can span deltas. A new line ends a quoted diagnostic.
    const partial = PREFIXES.some(p => p.startsWith(prefix))
      || (prefix.startsWith(EXECUTION) && !text.startsWith('\n')
        && (!prefix.includes(', Status:') || /, Status: *[A-Z_]*$/.test(prefix) && /^[ A-Z_]+$/.test(text)));
    if (prefix && partial && this.#pending.length + text.length <= MAX_FRAME) {
      text = this.take() + text;
    }
    this.flush();
    if (text.length <= MAX_FRAME && (this.#check || envelope(text.trim()) || PREFIXES.some(p => p.startsWith(text.trimStart())))) this.#pending = text;
    else this.write(text);
  }

  private take(): string {
    const text = this.#pending;
    this.#pending = '';
    return text;
  }

  flush(): void {
    if (this.#pending) this.write(this.take());
  }

  finish(refused: boolean): Failure | undefined {
    const step = this.#check?.();
    const text = this.#pending.trim();
    const native = step && 'error' in step ? step.error : undefined;
    const candidate = envelope(text) && !(step && 'answered' in step);
    if (!refused && native === undefined && !candidate) {
      this.flush();
      return undefined;
    }
    // A native error can also arrive without any corresponding ACP text.
    const message = native && apiError(native).message;
    // The server can append a separate account action to the API message.
    const echoed = text && (native === text || message === text || (message && text.startsWith(message + '\n\n') && text.includes('https://')));
    const wire = candidate || echoed ? this.take().trim() : '';
    this.flush();
    return failure(native ?? wire, wire, refused);
  }
}
