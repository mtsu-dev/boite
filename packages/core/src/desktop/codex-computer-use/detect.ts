/*
 * Whether this machine has OpenAI's official Codex Computer Use, and where:
 * the ChatGPT desktop app's bundled `codex` and the signed
 * `SkyComputerUseClient` on macOS, the `@oai/sky` runtime, its signed helper
 * and the signed `codex.exe` on Windows, from the per-user install under
 * %LOCALAPPDATA% or the Microsoft Store (MSIX) package, the newer `@oai/sky`
 * of the two. Nothing is started or loaded here but the signature checks,
 * `codex --version` and the package query; every path is read through
 * `DetectFs` and every command through `run`, so the tests give fakes.
 *
 * Ported from codex-computer-use-mcp (https://github.com/jellyfish-p/codex-computer-use-mcp,
 * a fork of https://github.com/tmustier/codex-computer-use-mcp), `src/direct-broker.ts`
 * (`resolveOfficialComputerUseClient`, `resolveOfficialCodex`, `verifyOfficialDirectBroker`)
 * and `src/windows-sky-broker.ts` (`resolveOfficialWindowsClient`, `verifyOfficialWindowsBroker`).
 * MIT License, Copyright (c) 2026 Thomas Mustier; see THIRD_PARTY_NOTICES.md.
 * Boite drops the path configuration file: only the official locations count.
 */
import type { CodexComputerUsePlatform } from '@boite/contracts';
import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from 'node:fs';
import { posix, win32 } from 'node:path';
import { windowsPowerShell } from '../../platform/code-signature.ts';
import type { CodeSignatureCheck } from '../../platform/types.ts';

/** The Team ID OpenAI signs its macOS apps with. */
export const OPENAI_TEAM_ID = '2DC432GLL2';
/** The organization in the certificate OpenAI signs its Windows programs with. */
export const OPENAI_SIGNER_ORGANIZATION = 'OpenAI OpCo, LLC';

export const MACOS_CODEX_PATHS = [
  '/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex',
  '/Applications/ChatGPT.app/Contents/Resources/codex',
];
/** Where older ChatGPT builds kept the Computer Use app, inside their bundle. */
export const MACOS_LEGACY_PLUGIN_ROOT = '/Applications/ChatGPT.app/Contents/Resources/plugins/openai-bundled/plugins/computer-use';
export const MACOS_APP = 'Codex Computer Use.app';
export const MACOS_CLIENT_IN_APP = 'Contents/SharedSupport/SkyComputerUseClient.app/Contents/MacOS/SkyComputerUseClient';

const WINDOWS_CODEX_ROOT = ['AppData', 'Local', 'OpenAI', 'Codex'];
const SKY_PACKAGE = '@oai/sky';
const SKY_IN_RUNTIME = ['bin', 'node_modules', '@oai', 'sky'];
/** The Microsoft Store package of the ChatGPT desktop app, and where it keeps Codex and `@oai/sky` in its install folder. */
export const MSIX_PACKAGE = 'OpenAI.Codex';
const MSIX_RESOURCES = ['app', 'resources'];
export const SKY_CLIENT_MODULE = 'dist/project/cua/sky_js/src/targets/windows/internal/computer_use_client.js';
export const SKY_TRANSPORT_MODULE = 'dist/project/cua/sky_js/src/targets/windows/internal/helper_transport.js';

/** The helper `@oai/sky` drives, by processor. */
export function windowsHelperName(arch: string): string {
  return arch === 'arm64' ? 'codex-computer-use-arm64.exe' : 'codex-computer-use.exe';
}

/** Where a found broker lives, all paths canonical and signed. */
export type CodexComputerUseInstall =
  | {
    available: true; platform: 'macos'; version: string;
    codexPath: string; appPath: string; clientPath: string;
    /** The folder whose `computer-use/` holds the app, given as CODEX_HOME to the client's `turn-ended`. */
    componentHome: string | null;
  }
  | { available: true; platform: 'windows'; version: string; packagePath: string; helperPath: string; codexPath: string };

export type CodexComputerUseDetection = CodexComputerUseInstall | { available: false; reason: string };

/** The few reads detection needs. */
export interface DetectFs {
  exists(path: string): boolean;
  /** The canonical path, links resolved; throws when it is missing. */
  realpath(path: string): string;
  /** The folders directly inside `path`, by name; [] when it is missing. */
  folders(path: string): string[];
  /** When the file last changed, or null when it is missing. */
  mtime(path: string): number | null;
  readText(path: string): string;
}

export const nodeDetectFs: DetectFs = {
  exists: existsSync,
  realpath: path => realpathSync.native(path),
  folders(path) {
    try { return readdirSync(path, { withFileTypes: true }).filter(entry => entry.isDirectory()).map(entry => entry.name); } catch { return []; }
  },
  mtime(path) {
    try { return statSync(path).mtimeMs; } catch { return null; }
  },
  readText: path => readFileSync(path, 'utf8'),
};

/** A command's result as text. */
export type DetectRun = (command: string, args: string[]) => Promise<{ code: number | null; stdout: string; stderr: string }>;

export interface DetectOptions {
  platform: NodeJS.Platform;
  arch: string;
  /** The account's home from the system (`os.userInfo()`), never HOME or USERPROFILE. */
  home: string;
  fs: DetectFs;
  /** Who signed a file (`ProcessPlatform.codeSignature`); missing, nothing passes. */
  signature: ((path: string, signer: string) => Promise<CodeSignatureCheck>) | null;
  run: DetectRun;
}

/** The installed broker, or why there is none, in words for the person who would install it. */
export async function detectCodexComputerUse(options: DetectOptions): Promise<CodexComputerUseDetection> {
  try {
    if (options.platform === 'darwin') return await detectMacos(options);
    if (options.platform === 'win32') return await detectWindows(options);
    return { available: false, reason: 'Codex Computer Use runs on Windows and macOS only' };
  } catch (error) {
    return { available: false, reason: error instanceof Error ? error.message : String(error) };
  }
}

/**
 * Paths whose change means detection runs again: a ChatGPT update, an install
 * or a removal moves one. Cheap: a few stats and two folder listings.
 */
export function detectionFingerprint(options: Pick<DetectOptions, 'platform' | 'arch' | 'home' | 'fs'>): string {
  const { fs } = options;
  const stamp = (path: string) => `${path}=${fs.mtime(path) ?? '-'}`;
  if (options.platform === 'darwin') {
    const app = posix.join(options.home, '.codex', 'computer-use', MACOS_APP);
    return [...MACOS_CODEX_PATHS, posix.join(app, MACOS_CLIENT_IN_APP), posix.join(MACOS_LEGACY_PLUGIN_ROOT, MACOS_APP, MACOS_CLIENT_IN_APP)].map(stamp).join('\n');
  }
  if (options.platform === 'win32') {
    const root = win32.join(options.home, ...WINDOWS_CODEX_ROOT);
    const runtimes = win32.join(root, 'runtimes', 'cua_node');
    const bin = win32.join(root, 'bin');
    return [
      ...fs.folders(runtimes).map(name => stamp(win32.join(runtimes, name, ...SKY_IN_RUNTIME, 'bin', 'windows', windowsHelperName(options.arch)))),
      ...fs.folders(bin).map(name => stamp(win32.join(bin, name, 'codex.exe'))),
    ].join('\n');
  }
  return options.platform;
}

async function signed(options: DetectOptions, path: string, signer: string): Promise<void> {
  if (!options.signature) throw new Error('this build cannot check code signatures');
  const check = await options.signature(path, signer);
  if (!check.valid) throw new Error(`signature check failed: ${check.reason}`);
}

/** A file inside `root`, both canonical: no link may point the check at one file and the start at another. */
function canonicalInside(fs: DetectFs, path: string, root: string, sep: string, same: (a: string, b: string) => boolean): { root: string; path: string } {
  let realRoot: string, realPath: string;
  try {
    realRoot = fs.realpath(root);
    realPath = fs.realpath(path);
  } catch {
    throw new Error(`${path} could not be resolved`);
  }
  if (!same(realRoot, root) || !same(realPath, path) || !same(realPath.slice(0, realRoot.length + 1), realRoot + sep)) {
    throw new Error(`${path} is reached through a link, which Boite does not follow for Codex Computer Use`);
  }
  return { root: realRoot, path: realPath };
}

async function detectMacos(options: DetectOptions): Promise<CodexComputerUseDetection> {
  const { fs } = options;
  const same = (a: string, b: string) => a === b;
  const found = MACOS_CODEX_PATHS.find(path => fs.exists(path));
  if (!found) return { available: false, reason: `the ChatGPT desktop app is not installed (no ${MACOS_CODEX_PATHS[0]})` };
  let codexPath: string;
  try { codexPath = fs.realpath(found); } catch { throw new Error(`${found} could not be resolved`); }
  if (!codexPath.startsWith('/Applications/ChatGPT.app/')) throw new Error(`${found} leads out of ChatGPT.app, to ${codexPath}`);

  const home = (() => { try { return fs.realpath(options.home); } catch { return options.home; } })();
  const component = posix.join(home, '.codex', 'computer-use', MACOS_APP);
  const legacy = posix.join(MACOS_LEGACY_PLUGIN_ROOT, MACOS_APP);
  const appPath = [component, legacy].find(app => fs.exists(posix.join(app, MACOS_CLIENT_IN_APP)));
  if (!appPath) return { available: false, reason: 'Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)' };
  const client = canonicalInside(fs, posix.join(appPath, MACOS_CLIENT_IN_APP), appPath, '/', same);

  await signed(options, codexPath, OPENAI_TEAM_ID);
  await signed(options, client.path, OPENAI_TEAM_ID);
  const version = await options.run(codexPath, ['--version']);
  const codexVersion = version.stdout.trim();
  if (version.code !== 0 || !/^codex-cli\s+\d+\./.test(codexVersion)) throw new Error('the version of the ChatGPT app\'s codex could not be read');
  const build = await options.run('/usr/bin/plutil', ['-extract', 'CFBundleVersion', 'raw', posix.join(client.root, 'Contents', 'Info.plist')]);
  const clientBuild = build.stdout.trim();
  if (build.code !== 0 || !clientBuild) throw new Error('the build of Codex Computer Use could not be read');
  return {
    available: true, platform: 'macos', version: `${codexVersion}, Computer Use ${clientBuild}`,
    codexPath, appPath: client.root, clientPath: client.path,
    componentHome: client.root === component ? posix.join(home, '.codex') : null,
  };
}

/** Newest first, by the time of `file` inside each folder of `root`; folders without it are skipped. */
function newest(fs: DetectFs, root: string, file: (folder: string) => string): string[] {
  return fs.folders(root)
    .map(name => ({ path: file(win32.join(root, name)), at: fs.mtime(file(win32.join(root, name))) }))
    .filter((entry): entry is { path: string; at: number } => entry.at !== null)
    .sort((a, b) => b.at - a.at)
    .map(entry => entry.path);
}

/** A `@oai/sky` helper and the `codex.exe` installed beside it. */
interface WindowsCandidate { helperPath: string; codexPath: string }

/** The PowerShell script that prints the install folder of each `OpenAI.Codex` package, one per line. */
export function msixRootsScript(): string {
  // Like the signature check: Windows PowerShell's own Appx module, whatever PSModulePath a parent PowerShell 7 left.
  return `$ErrorActionPreference = 'Stop'; Import-Module "$PSHOME/Modules/Appx/Appx.psd1"; Get-AppxPackage -Name '${MSIX_PACKAGE}' | ForEach-Object { [Console]::Out.WriteLine($_.InstallLocation) }`;
}

/** The install folders of the Store package; [] when it is missing or the query fails. */
async function msixRoots(options: DetectOptions): Promise<string[]> {
  const result = await options.run(windowsPowerShell(), ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', msixRootsScript()]).catch(() => null);
  if (!result || result.code !== 0) return [];
  return result.stdout.split(/\r?\n/).map(line => line.trim()).filter(line => /^[a-z]:\\/i.test(line));
}

/** `1.10.0` after `1.9.3`; parts that are not numbers count as 0. */
export function compareVersions(a: string, b: string): number {
  const parts = (version: string) => version.split(/[.+-]/).slice(0, 3).map(part => Number.parseInt(part, 10) || 0);
  const [left, right] = [parts(a), parts(b)];
  for (let index = 0; index < 3; index++) {
    const diff = (left[index] ?? 0) - (right[index] ?? 0);
    if (diff !== 0) return diff;
  }
  return 0;
}

/** The `@oai/sky` folder that holds `helperPath` (`<sky>\bin\windows\<helper>`). */
const skyFolder = (helperPath: string) => win32.dirname(win32.dirname(win32.dirname(helperPath)));

/** The version of the official `@oai/sky` package at `folder`, or why it is not one. */
function skyVersion(fs: DetectFs, folder: string): { version: string } | { reason: string } {
  let manifest: unknown;
  try { manifest = JSON.parse(fs.readText(win32.join(folder, 'package.json'))); } catch { return { reason: `the ${SKY_PACKAGE} package manifest in ${folder} could not be read` }; }
  const { name, version } = (manifest ?? {}) as { name?: unknown; version?: unknown };
  if (name !== SKY_PACKAGE || typeof version !== 'string' || version.length === 0) return { reason: `${folder} is not the official ${SKY_PACKAGE} package` };
  return { version };
}

async function detectWindows(options: DetectOptions): Promise<CodexComputerUseDetection> {
  const { fs } = options;
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  const helperName = windowsHelperName(options.arch);
  const candidates: WindowsCandidate[] = [];
  // The Store package first: on a tie it is the install the ChatGPT app runs now.
  for (const root of await msixRoots(options)) {
    const helperPath = win32.join(root, ...MSIX_RESOURCES, 'cua_node', ...SKY_IN_RUNTIME, 'bin', 'windows', helperName);
    const codexPath = win32.join(root, ...MSIX_RESOURCES, 'codex.exe');
    if (fs.exists(helperPath) && fs.exists(codexPath)) candidates.push({ helperPath, codexPath });
  }
  const root = win32.join(options.home, ...WINDOWS_CODEX_ROOT);
  const helpers = newest(fs, win32.join(root, 'runtimes', 'cua_node'), folder => win32.join(folder, ...SKY_IN_RUNTIME, 'bin', 'windows', helperName));
  const codexes = newest(fs, win32.join(root, 'bin'), folder => win32.join(folder, 'codex.exe'));
  if (helpers.length > 0 && codexes.length > 0) candidates.push({ helperPath: helpers[0]!, codexPath: codexes[0]! });
  if (candidates.length === 0) {
    if (!fs.exists(root)) return { available: false, reason: `the ChatGPT desktop app is not installed (no ${root} and no ${MSIX_PACKAGE} package)` };
    if (helpers.length === 0) return { available: false, reason: 'Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)' };
    return { available: false, reason: `the ChatGPT app's codex.exe is missing under ${win32.join(root, 'bin')}` };
  }

  let chosen: (WindowsCandidate & { version: string }) | null = null;
  let firstReason: string | null = null;
  for (const candidate of candidates) {
    const found = skyVersion(fs, skyFolder(candidate.helperPath));
    if ('reason' in found) { firstReason ??= found.reason; continue; }
    if (!chosen || compareVersions(found.version, chosen.version) > 0) chosen = { ...candidate, version: found.version };
  }
  if (!chosen) throw new Error(firstReason!);

  const helper = canonicalInside(fs, chosen.helperPath, skyFolder(chosen.helperPath), '\\', same);
  for (const module of [SKY_CLIENT_MODULE, SKY_TRANSPORT_MODULE]) {
    if (!fs.exists(win32.join(helper.root, ...module.split('/')))) throw new Error(`the ${SKY_PACKAGE} package in ${helper.root} has no ${module}`);
  }
  let codexPath: string;
  try { codexPath = fs.realpath(chosen.codexPath); } catch { throw new Error(`${chosen.codexPath} could not be resolved`); }
  if (!same(codexPath, chosen.codexPath)) throw new Error(`${chosen.codexPath} is reached through a link, which Boite does not follow for Codex Computer Use`);

  await signed(options, helper.path, OPENAI_SIGNER_ORGANIZATION);
  await signed(options, codexPath, OPENAI_SIGNER_ORGANIZATION);
  return { available: true, platform: 'windows', version: `${SKY_PACKAGE} ${chosen.version}`, packagePath: helper.root, helperPath: helper.path, codexPath };
}

/** The platform names the contracts use. */
export function brokerPlatform(platform: NodeJS.Platform): CodexComputerUsePlatform | null {
  return platform === 'darwin' ? 'macos' : platform === 'win32' ? 'windows' : null;
}

/** The found broker's own files: a Store update removes the old package folder, which moves these. */
function foundStamp(fs: DetectFs, result: CodexComputerUseDetection): string {
  if (!result.available) return '';
  const paths = result.platform === 'windows' ? [result.helperPath, result.codexPath] : [result.codexPath, result.clientPath];
  return paths.map(path => `${path}=${fs.mtime(path) ?? '-'}`).join('\n');
}

/**
 * One detection per core, run again only when a fingerprint path or the
 * found broker's files moved, or after `maxAgeMs` (a first Store install);
 * calls meanwhile share the run in flight.
 */
export class CodexComputerUseDetector {
  #cached: { fingerprint: string; found: string; at: number; result: CodexComputerUseDetection } | null = null;
  #running: Promise<CodexComputerUseDetection> | null = null;

  constructor(private readonly options: DetectOptions, private readonly maxAgeMs = 10 * 60_000) {}

  async get(): Promise<CodexComputerUseDetection> {
    const fingerprint = detectionFingerprint(this.options);
    const cached = this.#cached;
    if (cached && cached.fingerprint === fingerprint && cached.found === foundStamp(this.options.fs, cached.result) && Date.now() - cached.at < this.maxAgeMs) return cached.result;
    this.#running ??= detectCodexComputerUse(this.options).then(result => {
      this.#cached = { fingerprint, found: foundStamp(this.options.fs, result), at: Date.now(), result };
      return result;
    }).finally(() => { this.#running = null; });
    return this.#running;
  }

  /** Forget the answer: the next call checks again. */
  forget(): void { this.#cached = null; }
}
