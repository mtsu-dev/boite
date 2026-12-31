/**
 * The Dexter pointer of `boite desktop point` (`dexter-pointer` experiment,
 * docs/internals/desktop.md#dexter-pointer): one plain instruction at a time
 * on the conversation's private Linux desktop, played by a Dexter-1 server the
 * owner runs. The core holds the server key and the connection; the agent
 * gives the instruction and reads what happened. The client, the protocol and
 * the X11 side load with the first `point`.
 *
 * The key lives in `<data dir>/dexter-pointer-key.json`, an owner-only file
 * (mode 0600 on Unix, the data folder's ACL on Windows) outside the settings
 * and the journal, like the MCP and speech credentials. It is read for each
 * play and never returned, logged or put in an error.
 */
import type { DesktopPointerStatus, DesktopPointResult, RpcParams, RpcResult, Settings, Turn, VirtualDesktopKind } from '@boite/contracts';
import { DESKTOP_POINT, dexterServerUrl, experimentStartRefusal } from '@boite/contracts';
import { lstatSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Connection } from '../../router.ts';
import type { Core } from '../../core.ts';
import { invalidParams, messageOf, refused } from '../../errors.ts';
import { processPlatform } from '../../platform/index.ts';
import type { PlayOptions, PointerDesktop } from './client.ts';

export const KEY_FILE = 'dexter-pointer-key.json';
export const SETTING_OFF = 'the Dexter pointer is off: the owner turns it on in Settings > Experiments (Dev builds), or an agent asks with `boite settings request dexterPointer true --why "..."`';
export const LINUX_ONLY = 'boite desktop point runs on the private Linux desktop only for now; on Windows and macOS use agent-desktop\'s @ref actions';
const NO_URL = 'no Dexter server address: the owner sets it in Settings > Experiments > Dexter pointer (setting dexterPointerUrl)';

export interface DexterPointerOptions {
  platform?: NodeJS.Platform;
  /** Opens the desktop a play moves (tests give a fake). */
  open?: (target: { display: string; xauthority: string }) => Promise<PointerDesktop>;
  /** Plays one instruction (tests may shorten its limits). */
  limits?: PlayOptions['limits'];
}

interface DesktopTarget { kind: VirtualDesktopKind; env: Record<string, string> }

export class DexterPointer {
  readonly #core: Core;
  readonly #platform: NodeJS.Platform;
  readonly #open: DexterPointerOptions['open'];
  readonly #limits: PlayOptions['limits'];
  /** One play per conversation, stopped by its turn's end, the desktop's stop, the setting or the core. */
  readonly #runs = new Map<string, AbortController>();
  #unsubscribe: (() => void) | null = null;

  constructor(core: Core, options: DexterPointerOptions = {}) {
    this.#core = core;
    this.#platform = options.platform ?? process.platform;
    this.#open = options.open;
    this.#limits = options.limits;
  }

  enabled(): boolean {
    return this.#core.settings.get().dexterPointer === true;
  }

  #keyPath(): string {
    return join(this.#core.dataDir, KEY_FILE);
  }

  /** The saved key, or null. A file another account could read is refused, never used. */
  #readKey(): string | null {
    const path = this.#keyPath();
    try {
      const stat = lstatSync(path);
      if (!stat.isFile() || (process.platform !== 'win32' && (stat.mode & 0o077) !== 0)) throw new Error('not owner-only');
      const data: unknown = JSON.parse(readFileSync(path, 'utf8'));
      const key = (data as { key?: unknown } | null)?.key;
      if (typeof key !== 'string' || !validKey(key)) throw new Error('bad shape');
      return key;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
      // Never the parse error: it could quote the key.
      throw refused(`${KEY_FILE} in the data folder is not an owner-only file holding {"key": "<text>"}: save the key again in Settings > Experiments > Dexter pointer`, { field: 'key' });
    }
  }

  #keySaved(): boolean {
    try { return this.#readKey() !== null; } catch { return false; }
  }

  /** `desktop.pointerKey`: the owner's, never in plain outside a private network for a key. */
  saveKey({ key }: RpcParams<'desktop.pointerKey'>, connection?: Connection): RpcResult<'desktop.pointerKey'> {
    const path = this.#keyPath();
    if (key === undefined) return { keySaved: this.#keySaved() };
    if (key === null) {
      rmSync(path, { force: true });
      return { keySaved: false };
    }
    // A build where the experiment does not run keeps no new key; one saved before can still be answered and removed.
    const notHere = experimentStartRefusal('dexter-pointer', this.#core.version);
    if (notHere) throw refused(notHere, { field: 'key' });
    if (typeof key !== 'string' || !validKey(key)) throw invalidParams('key: expected the server key, 1 to 4096 printable characters without spaces', { field: 'key' });
    if (connection && connection.carries !== true) throw refused('desktop.pointerKey: a key does not travel in plain outside a private network', { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' });
    const temp = `${path}.${process.pid}.tmp`;
    writeFileSync(temp, JSON.stringify({ key }), { mode: 0o600 });
    renameSync(temp, path);
    return { keySaved: true };
  }

  /** What `desktop.status` reports while the setting is on. */
  status(kind: VirtualDesktopKind | null, desktopProblem: string | null = null): DesktopPointerStatus {
    const url = this.#url();
    const reason = this.#problem(kind, url, desktopProblem);
    return { available: reason === null, ...(reason ? { reason } : {}), url, keySaved: this.#keySaved() };
  }

  #url(): string | null {
    const raw = (this.#core.settings.get() as Settings).dexterPointerUrl;
    return typeof raw === 'string' ? dexterServerUrl(raw) : null;
  }

  #problem(kind: VirtualDesktopKind | null, url: string | null, desktopProblem: string | null = null): string | null {
    if (!this.enabled()) return SETTING_OFF;
    if (this.#platform !== 'linux' || (kind !== null && kind !== 'x11')) return LINUX_ONLY;
    if (desktopProblem) return desktopProblem;
    if (url === null) return NO_URL;
    return null;
  }

  /** The instruction, timeout and end rule, or the refusal naming the field: before anything else is looked at. */
  check(params: RpcParams<'desktop.point'>): { instruction: string; timeout: number; until: 'done' | 'release' } {
    const instruction = typeof params.instruction === 'string' ? params.instruction.trim() : '';
    if (!instruction || instruction.length > DESKTOP_POINT.maxInstructionChars || /\p{Cc}/u.test(instruction)) {
      throw invalidParams(`instruction: expected one line of 1 to ${DESKTOP_POINT.maxInstructionChars} characters, such as "Click the Save button"`, { field: 'instruction' });
    }
    const timeout = params.timeoutSeconds ?? DESKTOP_POINT.defaultTimeoutSeconds;
    if (typeof timeout !== 'number' || !Number.isFinite(timeout) || timeout < 1 || timeout > DESKTOP_POINT.maxTimeoutSeconds) {
      throw invalidParams(`timeoutSeconds: expected 1 to ${DESKTOP_POINT.maxTimeoutSeconds} seconds`, { field: 'timeoutSeconds' });
    }
    const until = params.until ?? 'done';
    if (until !== 'done' && until !== 'release') throw invalidParams('until: expected done or release', { field: 'until' });
    return { instruction, timeout, until };
  }

  /** Plays one instruction on the conversation's running Linux desktop. */
  async point(threadId: string, desktop: DesktopTarget | null, params: RpcParams<'desktop.point'>): Promise<DesktopPointResult> {
    const { instruction, timeout, until } = this.check(params);
    const url = this.#url();
    const problem = this.#problem(desktop?.kind ?? null, url);
    if (problem) throw refused(problem, { threadId });
    if (!desktop) throw refused('no desktop yet: boite desktop run <app> starts one with the app', { threadId });
    const display = desktop.env['DISPLAY'], xauthority = desktop.env['XAUTHORITY'];
    if (!display || !xauthority) throw refused('the desktop has no DISPLAY or XAUTHORITY', { threadId });
    if (this.#runs.has(threadId)) throw refused('another point plays on this desktop; wait for it to end', { threadId });
    const key = this.#readKey();
    const run = new AbortController();
    this.#runs.set(threadId, run);
    this.#subscribe();
    let screen: PointerDesktop | null = null;
    try {
      const open = this.#open ?? processPlatform.x11Pointer;
      if (!open) throw refused(LINUX_ONLY, { threadId });
      try {
        screen = await open({ display, xauthority });
      } catch (error) {
        throw refused(`could not reach the desktop's display ${display}: ${messageOf(error)}`, { threadId });
      }
      const { playPointer, PointerError } = await import('./client.ts');
      try {
        return await playPointer({
          url: url!, key, desktop: screen, instruction, timeoutMs: timeout * 1000, until, signal: run.signal,
          packageVersion: this.#core.version, ...(this.#limits ? { limits: this.#limits } : {}),
        });
      } catch (error) {
        const field = error instanceof PointerError ? error.field : undefined;
        throw refused(`boite desktop point failed: ${scrub(messageOf(error), key)}`, { threadId, ...(field ? { field } : {}) });
      }
    } finally {
      screen?.close();
      if (this.#runs.get(threadId) === run) this.#runs.delete(threadId);
    }
  }

  /** Requests a stop. The play releases its buttons in its finally block. */
  stop(threadId: string): void {
    this.#runs.get(threadId)?.abort();
  }

  stopAll(): void {
    for (const run of this.#runs.values()) run.abort();
    this.#unsubscribe?.();
    this.#unsubscribe = null;
  }

  #subscribe(): void {
    if (this.#unsubscribe) return;
    const offPolicy = this.#core.policy.onChange(() => {
      if (this.#core.policy.agentDesktopOff()) for (const run of this.#runs.values()) run.abort();
    });
    const offBus = this.#core.bus.onAny((name, payload) => {
      if (name === 'settings.updated' && (payload as Settings).dexterPointer !== true) for (const run of this.#runs.values()) run.abort();
      // The agent's turn is over: nothing moves the mouse past it.
      if (name === 'turn.finished') this.stop((payload as Turn).threadId);
    });
    this.#unsubscribe = () => { offPolicy(); offBus(); };
  }
}

function validKey(key: string): boolean {
  return key.length >= 1 && key.length <= 4096 && /^[\x21-\x7e]+$/.test(key);
}

/** A server's reason could echo the header: the key never reaches the agent. */
function scrub(text: string, key: string | null): string {
  return key && key.length >= 4 ? text.replaceAll(key, '[key]') : text;
}
