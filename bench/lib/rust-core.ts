import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';

export interface RustCore {
  pid: number;
  url: string;
  token: string;
  /** One more connection, as its owner. */
  connect(onFrame?: (raw: string) => void): Promise<CoreClient>;
  /** Asks it to end, and waits until it did. */
  stop(): Promise<void>;
}

/** The core of `binary` on a folder of its own, with the echo agent: no account and no network. */
export async function startRustCore(binary: string, dir: string, more: Record<string, string> = {}): Promise<RustCore> {
  // Not those of the conversation that may run this: a command would speak for it.
  const outside = Object.entries(process.env).filter(([name]) => !name.startsWith('BOITE'));
  const env = {
    ...Object.fromEntries(outside), BOITE_DATA_DIR: dir, BOITE_DRAFTS_DIR: join(dir, 'drafts'), BOITE_ECHO: '1', BOITE_UI_DIR: '',
    BOITE_TELEMETRY_URL: '', BOITE_TAILNET: '0', ...more,
  };
  const log = Bun.file(join(dir, 'said.log'));
  const core = Bun.spawn([binary, 'core', '--port', '0'], { env, stdout: 'pipe', stderr: log });
  // Whatever ends this program ends it too.
  const end = (): void => core.kill();
  process.on('exit', end);
  let said = '';
  for await (const chunk of core.stdout) {
    said += new TextDecoder().decode(chunk);
    if (/ready \S+\s/.test(said)) break;
  }
  const url = /ready (\S+)/.exec(said)?.[1];
  if (!url) throw new Error(`${binary} did not start: ${await log.text()}`);
  const { token } = JSON.parse(readFileSync(join(dir, 'core.json'), 'utf8')) as { token: string };
  return {
    pid: core.pid, url, token,
    connect: (onFrame) => connect(url, token, { requestTimeoutMs: 120_000, ...(onFrame ? { onFrame } : {}) }),
    async stop() {
      await fetch(new URL('/shutdown', url), { method: 'POST', headers: { authorization: `Bearer ${token}` } }).catch(() => null);
      await Promise.race([core.exited, Bun.sleep(20_000)]);
      core.kill('SIGKILL');
      await core.exited;
      process.off('exit', end);
    },
  };
}
