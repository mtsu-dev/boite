import { existsSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { GRANT_QUERY_PARAM, PAIR_QUERY_PARAM } from '../../../packages/contracts/src/index.ts';
import corePackage from '../../../packages/core/package.json';
import { connect } from '../../../packages/core/src/client.ts';
import { RUST_CORE as PACKED_IN_RUST } from '../../../scripts/ci/core-kind.ts';
import { E2E_DIR_PREFIX, killProcessTreeAsync, removeDirectory } from './cleanup.ts';
import { SUITE_VERSION, suiteUiDir } from './suite-build.ts';

export { killProcessTree, removeDirectory } from './cleanup.ts';

const ROOT = join(import.meta.dir, '..', '..', '..');
const MAIN = join(ROOT, 'packages', 'core', 'src', 'main.ts');
/** The default: the end to end suite proves the sources, a bench may point elsewhere. */
export const CORE_SOURCE_COMMAND: readonly string[] = ['bun', 'run', MAIN];
const EXE = process.platform === 'win32' ? '.exe' : '';
/** Whether a bench runs, which measures the release build that packages hold and not the debug build that the suite proves. */
const IS_BENCH = !relative(join(ROOT, 'bench'), Bun.main).startsWith('..');
export const PACKED_CORE: string = join(ROOT, 'packages', 'core', 'dist', `boite-core${EXE}`);
const BUILT = IS_BENCH ? PACKED_CORE : join(ROOT, 'target', 'debug', `boite${EXE}`);
/**
 * The Rust core, when the suite proves that one: the core that builds pack, whichever it is. `BOITE_E2E_CORE` names
 * another program of it, or `ts` for the sources of the TypeScript one (`scripts/port/suite.ts`).
 */
export const RUST_CORE = process.env.BOITE_E2E_CORE === 'ts' ? undefined : process.env.BOITE_E2E_CORE ?? (PACKED_IN_RUST ? BUILT : undefined);
/** The sources find this one by themselves. A Rust core looks beside its program, where only a package has it. */
const BUILT_UI = RUST_CORE === undefined ? '' : join(ROOT, 'packages', 'ui', 'dist');
const SUITE_COMMAND = RUST_CORE === undefined ? CORE_SOURCE_COMMAND : [RUST_CORE, 'core'];
/** What a core says it is when no build is named: the number stamped on its sources. */
export const STAMPED_CORE_VERSION: string = RUST_CORE === undefined ? corePackage.version : cargoVersion();
/** What the suite's cores say they are. Only the TypeScript sources take the build that the suite names. */
export const CORE_VERSION: string = RUST_CORE === undefined ? SUITE_VERSION : STAMPED_CORE_VERSION;

function cargoVersion(): string {
  const { workspace } = Bun.TOML.parse(readFileSync(join(ROOT, 'Cargo.toml'), 'utf8')) as { workspace: { package: { version: string } } };
  return workspace.package.version;
}

const READY = /boite-core ready (\S+)/;
const READY_TIMEOUT_MS = 30_000;

export interface StartCoreOptions {
  /** 0 asks the OS for a free port, which the ready line then reports. */
  port?: number;
  /** Reused across a restart so the same journal comes back. */
  dataDir?: string;
  env?: Record<string, string>;
  /** Argv before `--port`: the sources, the bundle, or the compiled core. */
  command?: readonly string[];
  /** Flags appended after `--port`, `--channel dev` being the one that has a caller. */
  args?: readonly string[];
}

export interface RunningCore {
  url: string;
  /** The core token, read out of `core.json`: what the shell holds and a phone never sees. */
  token: string;
  port: number;
  dataDir: string;
  pid: number;
  exited: Promise<number>;
  output(): string;
  stop(options?: { keepDataDir?: boolean }): Promise<void>;
}

export function freshDataDir(): string {
  return mkdtempSync(join(tmpdir(), E2E_DIR_PREFIX));
}

export async function startCore(options: StartCoreOptions = {}): Promise<RunningCore> {
  if (RUST_CORE === BUILT && options.command === undefined && !existsSync(BUILT)) {
    throw new Error(`${BUILT} is missing: run ${IS_BENCH ? 'bun run stage:core' : 'cargo build --package boite-cli'}`);
  }
  const dataDir = options.dataDir ?? freshDataDir();
  const port = options.port ?? 0;
  const proc = Bun.spawn({
    windowsHide: true,
    cmd: [
      ...(options.command ?? SUITE_COMMAND),
      '--port',
      String(port),
      ...(options.args ?? []),
    ],
    // An inherited UI override would serve an installed app instead of this checkout. The sources serve
    // the suite's production UI once built (`prod-ui.ts`); a bundle or a compiled core serves its own.
    env: { ...process.env, BOITE_UI_DIR: options.command === undefined ? suiteUiDir() || BUILT_UI : '', BOITE_DATA_DIR: dataDir, BOITE_DRAFTS_DIR: join(dataDir, 'Documents', 'Boite'), BOITE_ECHO: '1', BOITE_HOST_AGENTS: '0', BOITE_TELEMETRY_URL: '', BOITE_MODEL_PRICES_URL: '', BOITE_TAILNET: '0', BOITE_HOST_ALONE: '10', ...options.env },
    stdout: 'pipe',
    stderr: 'pipe',
  });

  let text = '';
  const decoder = new TextDecoder();
  const reader = proc.stdout.getReader();

  const drainErrors = (async (): Promise<void> => {
    const errorReader = proc.stderr.getReader();
    const errorDecoder = new TextDecoder();
    for (;;) {
      const chunk = await errorReader.read();
      if (chunk.done) return;
      text += errorDecoder.decode(chunk.value, { stream: true });
    }
  })();
  void drainErrors.catch(() => undefined);

  let timedOut = false;
  const guard = setTimeout(() => {
    timedOut = true;
    void killProcessTreeAsync(proc.pid);
  }, READY_TIMEOUT_MS);

  let match: RegExpMatchArray | null = null;
  while (match === null) {
    const chunk = await reader.read();
    if (chunk.done) {
      clearTimeout(guard);
      await killProcessTreeAsync(proc.pid);
      await removeDirectory(dataDir);
      const why = timedOut ? 'never printed its ready line' : 'exited before it was ready';
      throw new Error(`the core ${why}. Output:\n${text}`);
    }
    text += decoder.decode(chunk.value, { stream: true });
    match = READY.exec(text);
  }
  clearTimeout(guard);

  void (async (): Promise<void> => {
    for (;;) {
      const chunk = await reader.read();
      if (chunk.done) return;
      text += decoder.decode(chunk.value, { stream: true });
    }
  })().catch(() => undefined);

  const url = match[1] ?? '';
  const coreFile = JSON.parse(readFileSync(join(dataDir, 'core.json'), 'utf8')) as { token?: unknown };
  const token = typeof coreFile.token === 'string' ? coreFile.token : '';
  if (token === '') throw new Error(`core.json under ${dataDir} carries no token`);

  return {
    url,
    token,
    port: Number(new URL(url).port),
    dataDir,
    pid: proc.pid,
    exited: proc.exited,
    output: () => text,
    async stop(stopOptions: { keepDataDir?: boolean } = {}): Promise<void> {
      // Its agents live in a process of their own, which a kill of the core would leave behind.
      if (RUST_CORE !== undefined && options.command === undefined && proc.exitCode === null) {
        const asked = fetch(`${url}/shutdown`, { method: 'POST', headers: { authorization: `Bearer ${token}` } });
        await asked.then(() => Promise.race([proc.exited, Bun.sleep(5000)]), () => undefined);
      }
      // Asynchronous: a synchronous taskkill held every server of the test process.
      await killProcessTreeAsync(proc.pid);
      await proc.exited;
      if (stopOptions.keepDataDir !== true) await removeDirectory(dataDir);
    },
  };
}

/** The core whose journal a test writes in itself: always the TypeScript one, which the Rust one takes over from. */
export function startJournalCore(options: StartCoreOptions = {}): Promise<RunningCore> {
  return startCore({ command: CORE_SOURCE_COMMAND, ...options });
}

/** The suite's core on what a stopped `startJournalCore` left in `dataDir`, once all of it is there. */
export async function reopenJournal(dataDir: string, options: StartCoreOptions = {}): Promise<RunningCore> {
  if (RUST_CORE === undefined || options.command !== undefined) return startCore({ ...options, dataDir });
  const core = await startCore({ ...options, dataDir, args: [...(options.args ?? []), '--import', dataDir] });
  while (!/import: \d+ conversations with/.test(core.output())) await Bun.sleep(50);
  return core;
}

/**
 * The owner's own link: the core token in the query, the way a UI is opened by
 * hand on a token. It is reusable, unlike a pairing grant, so a test that
 * reloads the page keeps using it.
 */
export function pairingUrlOf(core: Pick<RunningCore, 'url' | 'token'>): string {
  return `${core.url}/?${PAIR_QUERY_PARAM}=${core.token}`;
}

/**
 * A one-time pairing link, minted the only way there is one: the owner asks for
 * it. The ready line used to print one on every start, which handed a session
 * token to anything that could read a log.
 */
export async function mintPairing(core: Pick<RunningCore, 'url' | 'token'>): Promise<string> {
  const client = await connect(core.url, core.token);
  try {
    const { url } = await client.call('pairing.grant', {});
    if (new URL(url).searchParams.get(GRANT_QUERY_PARAM) === null) {
      throw new Error(`the pairing url carries no grant: ${url}`);
    }
    return url;
  } finally {
    client.close();
  }
}
