/*
 * The agent-desktop build `boite desktop` runs, which Boite fetches itself on
 * first use: one pinned npm release, checked against the digests below, so no
 * agent installs a tool, and every machine runs the version the CLI's help
 * describes. Only this machine's binary and its helper are kept, in
 * `<data dir>/tools/agent-desktop-<version>/<install id>/`. See docs/internals/desktop.md.
 */
import { createHash, randomBytes } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { ProcRegistry } from '../procs.ts';
import { messageOf } from '../errors.ts';
import { runCommand } from '../run-command.ts';

export interface AgentDesktopRelease {
  version: string;
  url: string;
  /** Of the whole archive. */
  sha256: string;
  /** Per `<platform>-<cpu>`: the archive entries kept, the executable first, each under the name agent-desktop looks for, with its digest. */
  builds: Partial<Record<string, { entry: string; name: string; sha256: string }[]>>;
}

const AGENT_DESKTOP_RELEASE: AgentDesktopRelease = {
  version: '1.4.1',
  url: 'https://registry.npmjs.org/agent-desktop/-/agent-desktop-1.4.1.tgz',
  sha256: '27ea031124b5f7eacb687644f122ffc1545dd967837e783085539f37465449c9',
  builds: {
    'linux-x64': [
      { entry: 'package/bin/agent-desktop-linux-x64', name: 'agent-desktop', sha256: '61f4dd15c39f6532d4ae3eba46b36d8d98b3c910f9d0343533283697691180fb' },
      // agent-desktop runs its helpers from its own folder, under these names.
      { entry: 'package/bin/agent-desktop-linux-clipboard-owner-linux-x64', name: 'agent-desktop-linux-clipboard-owner', sha256: '0c4fc0496ecd38701068edc269b4438e64611ca60316f006006b048aa4057da3' },
    ],
    'linux-arm64': [
      { entry: 'package/bin/agent-desktop-linux-arm64', name: 'agent-desktop', sha256: '95559a1c18bd18a6b7474e057c90182eef3bc69ab623f21b8642e324751a7f7a' },
      { entry: 'package/bin/agent-desktop-linux-clipboard-owner-linux-arm64', name: 'agent-desktop-linux-clipboard-owner', sha256: 'b21bcff8474dc74861ce8f66aecbc8c5b6b8b9b7639fa21a2e462fff6ed2df5e' },
    ],
    'win32-x64': [
      { entry: 'package/bin/agent-desktop-win32-x64.exe', name: 'agent-desktop.exe', sha256: '48a53a92809ea506985ae67d3961327474670964899307e0657ca65ae811192c' },
    ],
    'win32-arm64': [
      { entry: 'package/bin/agent-desktop-win32-arm64.exe', name: 'agent-desktop.exe', sha256: '20c929c511868b163767cc45fa8f7ba4a4bcf4ca5b30f0fcb985b304f1959c33' },
    ],
    'darwin-x64': [
      { entry: 'package/bin/agent-desktop-darwin-x64', name: 'agent-desktop', sha256: '76649153d05146e70ba6237b1ead598a94a8901b34b4ea5a140cd74d01a10ea8' },
      { entry: 'package/bin/agent-desktop-macos-helper-darwin-x64', name: 'agent-desktop-macos-helper', sha256: '44179e85d401e902031bc316e0d11711ab7bc7273f4f8e3b63235d73e799c140' },
    ],
    'darwin-arm64': [
      { entry: 'package/bin/agent-desktop-darwin-arm64', name: 'agent-desktop', sha256: 'be27bc095b059e6214b17eb81f0caac1547ff6a523a805dd6c98117b273696ca' },
      { entry: 'package/bin/agent-desktop-macos-helper-darwin-arm64', name: 'agent-desktop-macos-helper', sha256: 'e140f59473406a56dda02a81921171df4b8b7cd49bb1b983f38e95eeae32d30d' },
    ],
  },
};

const SCOPE = 'system:desktop';
const DOWNLOAD_TIMEOUT_MS = 120_000;
const EXTRACT_TIMEOUT_MS = 60_000;

const sha256 = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');

/** A file's SHA-256, or null when it cannot be read: missing, unreadable, or removed meanwhile by another core repairing it. */
function digestOf(path: string): string | null {
  try {
    return sha256(readFileSync(path));
  } catch {
    return null;
  }
}

export interface AgentDesktopToolOptions {
  release?: AgentDesktopRelease;
  platform?: NodeJS.Platform;
  arch?: string;
  fetch?: (url: string, init: RequestInit) => Promise<Response>;
}

/**
 * The installed agent-desktop: found, checked once per core, or fetched by the
 * first call that needs it. Each install is a folder of its own under
 * `agent-desktop-<version>/`, renamed there whole and never changed after, so
 * cores sharing a data dir need no lock: two installing at once both keep
 * theirs, and only a folder whose files no longer match is removed.
 */
export class AgentDesktopTool {
  readonly #root: string;
  readonly #procs: Pick<ProcRegistry, 'spawn'>;
  readonly #release: AgentDesktopRelease;
  readonly #platform: NodeJS.Platform;
  readonly #arch: string;
  readonly #fetch: (url: string, init: RequestInit) => Promise<Response>;
  #verified: string | null = null;
  #installing: Promise<string> | null = null;

  constructor(toolsDir: string, procs: Pick<ProcRegistry, 'spawn'>, options: AgentDesktopToolOptions = {}) {
    this.#procs = procs;
    this.#release = options.release ?? AGENT_DESKTOP_RELEASE;
    this.#root = join(toolsDir, `agent-desktop-${this.#release.version}`);
    this.#platform = options.platform ?? process.platform;
    this.#arch = options.arch ?? process.arch;
    this.#fetch = options.fetch ?? ((url, init) => fetch(url, init));
  }

  get version(): string { return this.#release.version; }

  /** The binary's path, installing it first when this machine has none; concurrent calls share one install. */
  async path(): Promise<string> {
    if (this.#verified) return this.#verified;
    const build = this.#release.builds[`${this.#platform}-${this.#arch}`];
    if (!build) throw new Error(`agent-desktop ${this.#release.version} has no build for ${this.#platform}-${this.#arch}`);
    const found = this.#find(build);
    if (found) return (this.#verified = found);
    this.#installing ??= this.#install(build).finally(() => { this.#installing = null; });
    return this.#installing;
  }

  /** An intact install's binary. A published folder is always complete, so one that does not match was damaged: it goes. */
  #find(build: { name: string; sha256: string }[]): string | null {
    if (!existsSync(this.#root)) return null;
    for (const name of readdirSync(this.#root).sort()) {
      if (name.startsWith('.')) continue;
      const folder = join(this.#root, name);
      const intact = build.every(file => digestOf(join(folder, file.name)) === file.sha256);
      if (intact) return join(folder, build[0]!.name);
      rmSync(folder, { recursive: true, force: true });
    }
    return null;
  }

  async #install(build:{ entry: string; name: string; sha256: string }[]): Promise<string> {
    const { url, version } = this.#release;
    let response: Response;
    try {
      response = await this.#fetch(url, { signal: AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS) });
    } catch (error) {
      throw new Error(`agent-desktop ${version} could not be downloaded from ${url}: ${messageOf(error)}`);
    }
    if (!response.ok) throw new Error(`agent-desktop ${version} could not be downloaded from ${url}: HTTP ${response.status}`);
    const archive = new Uint8Array(await response.arrayBuffer());
    if (sha256(archive) !== this.#release.sha256) throw new Error(`the agent-desktop ${version} archive from ${url} does not match its pinned SHA-256; nothing was installed`);

    // Staged beside the final folder, then renamed: a crash leaves a stray dot folder, never a half-written tool.
    mkdirSync(this.#root, { recursive: true, mode: 0o700 });
    const id = randomBytes(6).toString('hex');
    const staging = join(this.#root, `.staging-${id}`);
    const published = join(this.#root, id);
    mkdirSync(staging, { mode: 0o700 });
    try {
      const tgz = join(staging, 'release.tgz');
      writeFileSync(tgz, archive, { mode: 0o600 });
      const run = await runCommand(this.#procs, SCOPE, tarProgram(this.#platform), ['-xzf', tgz, '-C', staging, ...build.map(file => file.entry)], EXTRACT_TIMEOUT_MS);
      if (run.code !== 0) throw new Error(`tar could not unpack it: ${run.stderr.trim() || (run.timedOut ? 'it timed out' : `exit code ${run.code}`)}`);
      const folder = join(staging, 'tool');
      mkdirSync(folder, { mode: 0o755 });
      for (const file of build) {
        const bytes = readFileSync(join(staging, file.entry));
        if (sha256(bytes) !== file.sha256) throw new Error(`${file.entry} does not match its pinned SHA-256`);
        const target = join(folder, file.name);
        writeFileSync(target, bytes, { mode: 0o755 });
        chmodSync(target, 0o755);
      }
      renameSync(folder, published);
    } catch (error) {
      throw new Error(`agent-desktop ${version} could not be installed: ${messageOf(error)}`);
    } finally {
      rmSync(staging, { recursive: true, force: true });
    }
    return (this.#verified = join(published, build[0]!.name));
  }
}

/**
 * Windows' own bsdtar, never the first `tar` on PATH: Git's GNU tar reads the
 * `C:` of an archive path as a remote host.
 */
function tarProgram(platform: NodeJS.Platform): string {
  return platform === 'win32' ? join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32', 'tar.exe') : 'tar';
}
