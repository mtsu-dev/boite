import { processPlatform } from '../../platform/index.ts';
import { messageOf } from '../../errors.ts';
import { profileFor, resolveLaunch } from '../../providers/resolve.ts';
import { dispatchJsonRpc, isRecord, StdioTransport, type StdioRequestOptions } from '../stdio.ts';
import { releaseChild } from '../session-close.ts';
import { profile, selection, type LaunchContext } from './profile.ts';
import type { DshTurn } from './turn.ts';

export class DshPeer {
  readonly #transport: StdioTransport<number>;
  readonly #child;
  readonly #ended = Promise.withResolvers<void>();
  readonly gone = this.#ended.promise;
  #id = 0;
  #closed = false;
  turn: DshTurn | null = null;

  constructor(private readonly ctx: LaunchContext, closed: () => void) {
    const os = profileFor(ctx.provider);
    const launch = resolveLaunch(os);
    if (!launch) throw Error('dsh is not installed');
    if (!processPlatform.isolateAgent) throw Error('dsh requires an OS boundary for credential isolation on this machine');
    const program = launch.prefix[0] ?? os?.launch?.args?.[0] ?? launch.executable;
    const config = profile(ctx, program, message => {
      this.#transport.fail(message);
      this.close();
    });
    const cwd = 'thread' in ctx ? ctx.thread.cwd : ctx.cwd;
    try {
      const isolated = processPlatform.isolateAgent({
        ...('thread' in ctx ? ctx.launchPaths : {}),
        executable: launch.executable, program, cwd, home: config.home, scratch: config.dir,
        args: [...launch.prefix, ...os?.launch?.args ?? [], '--profile', 'sdk', '--patch', config.patch],
      });
      this.#child = ctx.spawnChild(isolated.command, isolated.args, { env: { ...config.env, ...isolated.env }, cwd, cliDir: config.cliDir });
    } catch (error) { config.dispose(); throw error; }
    const child = this.#child;
    const exit = () => {
      this.#transport.fail(launchFailure || 'dsh exited');
      this.#closed = true;
      this.#ended.resolve();
      config.dispose();
      closed();
    };
    this.#transport = new StdioTransport(child, 'dsh', {
      log: ctx.log, fault: () => this.close(),
      message: frame => dispatchJsonRpc(this.#transport, frame, {
        notification: (method, params) => this.turn?.event(method, params),
        request: (id, method, params) => {
          const cancelled = method === 'approval/request' ? { outcome: 'cancelled' } : { cancelled: true };
          void this.turn?.answer(method, params).then(
            result => this.#transport.write({ jsonrpc: '2.0', id, result }),
            () => this.#transport.write({ jsonrpc: '2.0', id, result: cancelled }),
          );
          if (!this.turn) this.#transport.write({ jsonrpc: '2.0', id, result: cancelled });
        },
        error: (method, raw) => Error('dsh ' + method + ': ' + (isRecord(raw) ? String(raw.message) : messageOf(raw))),
      }),
    });
    let launchFailure = '';
    child.stderr.on('data', chunk => {
      if (String(chunk).startsWith("setpriv:")) launchFailure = 'dsh needs a kernel and setpriv with Landlock support';
    });
    child.once('error', () => this.#transport.fail('dsh failed to start'));
    child.once('close', exit);
  }

  async initialize(effort: string | null = null): Promise<void> {
    const cwd = 'thread' in this.ctx ? this.ctx.thread.cwd : this.ctx.cwd;
    const hello = await this.call('initialize', { ...selection(effort), cwd, approvalRequests: true, capabilities: { userQuestions: true } });
    if (!isRecord(hello.serverInfo) || hello.serverInfo.name !== 'deepseek-harness-sdk-runtime') throw Error('Expected the dsh SDK runtime');
  }

  call(method: string, params: unknown, options: StdioRequestOptions = {}) {
    const id = ++this.#id;
    const long = method === 'session/wait' || method === 'session/query';
    return this.#transport.request<Record<string, unknown>>(id, method, { jsonrpc: '2.0', id, method, params },
      { timeoutMs: long ? undefined : 30000, ...options });
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#transport.fail('dsh session closed');
    const child = this.#child;
    try { child.stdin.end(); } catch { /* Already closed. */ }
    const timer = setTimeout(() => {
      if ('stopChild' in this.ctx && this.ctx.stopChild) void this.ctx.stopChild(child).catch(() => releaseChild(child));
      else releaseChild(child);
    }, 3000);
    timer.unref();
    void this.gone.then(() => clearTimeout(timer));
  }
}
