/** An installed shell, run in folders of its own: what the checks of an installed desktop share. */
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { startupSeconds, waitForCoreEndpoint, type CoreEndpoint } from './desktop-smoke-endpoint.ts';
import { startupEvidence } from './desktop-smoke-evidence.ts';

export type Shell = Bun.Subprocess<'ignore', 'pipe', 'pipe'>;

export class InstalledApp {
  readonly directory = mkdtempSync(join(tmpdir(), 'boite-installed-'));
  readonly home = join(this.directory, 'home');
  readonly data: string;
  /** How long a core may take to answer after the shell started. */
  readonly seconds = startupSeconds(process.env.BOITE_SMOKE_STARTUP_SECONDS);
  readonly #xdgDataHome = join(this.directory, "Données d'application");
  readonly #ownData: boolean;
  readonly #started: { shell: Shell; said: Promise<[string, string]> }[] = [];

  /** `own` is the data folder a shell without `BOITE_DATA_DIR` takes on this machine. */
  constructor(own?: string) {
    this.data = own ?? (process.platform === 'linux' ? join(this.#xdgDataHome, 'boite2') : join(this.directory, 'data'));
    this.#ownData = own !== undefined;
    mkdirSync(this.home);
  }

  environment(): Record<string, string | undefined> {
    const windows = process.platform === 'win32', linux = process.platform === 'linux';
    return { ...process.env, PATH: windows ? process.env.SystemRoot + '\\System32' : '/usr/bin:/bin',
      BOITE_CORE_COMMAND: undefined, BOITE_UI_DIR: undefined, BOITE_CLI_DIR: undefined,
      BOITE_CORE_EXECUTABLE: undefined, BOITE_MACHINE_NAME: undefined, HOME: this.home,
      XDG_DATA_HOME: linux ? this.#xdgDataHome : process.env.XDG_DATA_HOME,
      BOITE_DATA_DIR: linux || this.#ownData ? undefined : this.data,
      APPIMAGE_EXTRACT_AND_RUN: undefined,
      // Outside Windows, HOME is a scratch directory, so discovery finds only the agents a check puts there.
      // Windows still reads the runner's own profile, so its agents stay out.
      BOITE_HOST_AGENTS: windows ? '0' : undefined,
      BOITE_SHELL_HIDDEN: '1', BOITE_ECHO: '1', BOITE_TELEMETRY_URL: '',
      BOITE_TERMINAL_SHELL: windows ? process.env.ComSpec : '/bin/sh' };
  }

  /** `command` is the shell, or what starts it for a check that drives its page. */
  launch(command: string | string[], changes: Record<string, string | undefined> = {}): Shell {
    const shell = Bun.spawn([command].flat(), {
      cwd: this.directory, env: { ...this.environment(), ...changes },
      stdin: 'ignore', stdout: 'pipe', stderr: 'pipe', windowsHide: true, detached: process.platform !== 'win32',
    });
    this.#started.push({ shell, said: Promise.all([new Response(shell.stdout).text(), new Response(shell.stderr).text()]) });
    return shell;
  }

  /** The core that `shell` started; not the one whose pid is `before`, which may have left its file. */
  async endpoint(shell: Shell | null, before?: number): Promise<CoreEndpoint> {
    const { seconds } = this;
    try {
      return await waitForCoreEndpoint(join(this.data, 'core.json'), {
        deadline: Date.now() + seconds * 1000, seconds, before, exitCode: () => shell?.exitCode ?? null,
      });
    } catch (error) {
      console.error(await startupEvidence(shell?.pid ?? 0, join(this.data, 'logs')));
      throw error;
    }
  }

  /** Ends the core and every shell launched here, says what they printed and removes the folder. */
  async end(core?: CoreEndpoint): Promise<unknown[]> {
    // The Rust core leaves agents and terminals to a process of its own, which outlives a core that is killed and on
    // Windows runs from the folder deleted below. It ends with a core that is asked to.
    if (core !== undefined) await stopCore(core);
    for (const { shell } of this.#started) {
      if (process.platform !== 'win32') {
        // The group belongs to this spawn, including a core that failed before
        // publishing core.json. Killing only the shell would leave it orphaned.
        try { process.kill(-shell.pid, 'SIGKILL'); } catch { /* Group already exited. */ }
      }
      shell.kill();
      await shell.exited;
    }
    if (core !== undefined) {
      try { process.kill(core.pid, 'SIGTERM'); } catch { /* Already stopped with its shell. */ }
    }
    for (const { said } of this.#started) {
      const [stdout, stderr] = await said;
      console.log(stdout);
      console.error(stderr);
    }
    // The core needs a moment to flush its journal and release its files.
    for (let attempt = 0; attempt < 50; attempt++) {
      try { rmSync(this.directory, { recursive: true, force: true }); return []; }
      catch (error) {
        if (attempt === 49) return [error];
        await Bun.sleep(100);
      }
    }
    return [];
  }
}

export function isRunning(pid: number): boolean {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

/** Asks a core to end and waits five seconds for it. */
export async function stopCore({ pid, port, token }: CoreEndpoint): Promise<void> {
  await fetch(`http://127.0.0.1:${port}/shutdown`, { method: 'POST', headers: { authorization: `Bearer ${token}` }, signal: AbortSignal.timeout(5000) }).catch(() => undefined);
  for (let attempt = 0; attempt < 50 && isRunning(pid); attempt++) await Bun.sleep(100);
}
