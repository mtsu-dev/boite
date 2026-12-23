/*
 * Codex Computer Use as the `boite desktop` backend (docs/internals/desktop.md#codex-computer-use):
 * detection on fake files and signatures, the CLI words, the images written as
 * files, and the broker against a fake app-server (macOS) and a fake @oai/sky
 * package (Windows), its approvals on the conversation's permission card.
 * Nothing here runs OpenAI's code: codex-computer-use.live.test.ts does, behind BOITE_E2E_CODEX_CU=1.
 */
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, posix } from 'node:path';
import { AGENT_ENV, codexComputerUseCallError, RpcErrorCode, type PermissionRequest } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { cliHelp } from '../src/cli-help.ts';
import type { CoreClient } from '../src/client.ts';
import { computerUseCall, computerUseHelp } from '../src/desktop/computer-use-cli.ts';
import { acceptContent, appServerConfig } from '../src/desktop/codex-computer-use/app-server.ts';
import {
  CodexComputerUseDetector, detectCodexComputerUse, MACOS_CLIENT_IN_APP, MACOS_CODEX_PATHS, OPENAI_SIGNER_ORGANIZATION, OPENAI_TEAM_ID,
  SKY_CLIENT_MODULE, SKY_TRANSPORT_MODULE, windowsHelperName, compareVersions, msixRootsScript,
  type CodexComputerUseDetection, type CodexComputerUseInstall, type DetectFs, type DetectOptions,
} from '../src/desktop/codex-computer-use/detect.ts';
import { brokerResult, windowsResultContent } from '../src/desktop/codex-computer-use/results.ts';
import { CALL_TIMEOUT_MS, CodexComputerUse, type CodexComputerUseOptions } from '../src/desktop/codex-computer-use/service.ts';
import { DESKTOP_HELP, desktopCommand } from '../src/desktop-cli.ts';
import { codexHostCommand } from '../src/desktop/launcher.ts';
import { VirtualDesktops } from '../src/desktop/service.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

/** One transparent pixel. */
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

// ---------------------------------------------------------------------------
// Detection

/** Files by path (text), folders by path, links by path to their target, all on one fake disk. */
function fakeFs(files: Record<string, string>, links: Record<string, string> = {}): DetectFs {
  const folders = new Set<string>();
  const sepOf = (path: string) => path.includes('\\') ? '\\' : '/';
  for (const path of Object.keys(files)) {
    const sep = sepOf(path);
    const parts = path.split(sep);
    for (let end = 1; end < parts.length; end++) folders.add(parts.slice(0, end).join(sep));
  }
  const exists = (path: string) => path in files || folders.has(path);
  return {
    exists,
    realpath(path) {
      for (const [from, to] of Object.entries(links)) if (path === from || path.startsWith(from + sepOf(path))) return to + path.slice(from.length);
      if (!exists(path)) throw new Error(`ENOENT ${path}`);
      return path;
    },
    folders(path) {
      const sep = sepOf(path);
      return [...folders].filter(folder => folder.startsWith(path + sep) && !folder.slice(path.length + 1).includes(sep)).map(folder => folder.slice(path.length + 1));
    },
    mtime: path => path in files ? (Number(/^mtime:(\d+)/.exec(files[path]!)?.[1]) || 1) : null,
    readText(path) {
      if (!(path in files)) throw new Error(`ENOENT ${path}`);
      return files[path]!;
    },
  };
}

const MAC_HOME = '/Users/someone';
const MAC_APP = `${MAC_HOME}/.codex/computer-use/Codex Computer Use.app`;
const MAC_CLIENT = posix.join(MAC_APP, MACOS_CLIENT_IN_APP);

function macOptions(files: Record<string, string>, overrides: Partial<DetectOptions> = {}, signed: string[] = [MACOS_CODEX_PATHS[0]!, MAC_CLIENT]): DetectOptions & { checks: string[] } {
  const checks: string[] = [];
  return {
    platform: 'darwin', arch: 'arm64', home: MAC_HOME, fs: fakeFs(files),
    signature: async (path, signer) => {
      checks.push(`${path} ${signer}`);
      return signed.includes(path) && signer === OPENAI_TEAM_ID ? { valid: true, signer } : { valid: false, reason: `${path} is not signed by ${signer}` };
    },
    run: async (command) => command.endsWith('/codex') ? { code: 0, stdout: 'codex-cli 0.130.0\n', stderr: '' } : { code: 0, stdout: '1.0.755\n', stderr: '' },
    checks,
    ...overrides,
  };
}

const WIN_HOME = 'C:\\Users\\someone';
const WIN_ROOT = `${WIN_HOME}\\AppData\\Local\\OpenAI\\Codex`;
const skyAt = (version: string) => `${WIN_ROOT}\\runtimes\\cua_node\\${version}\\bin\\node_modules\\@oai\\sky`;

function windowsFiles(arch = 'x64', manifest = JSON.stringify({ name: '@oai/sky', version: '0.4.2' })): Record<string, string> {
  const sky = skyAt('24.1.0');
  return {
    [`${sky}\\bin\\windows\\${windowsHelperName(arch)}`]: 'mtime:20',
    [`${sky}\\package.json`]: manifest,
    [`${sky}\\${SKY_CLIENT_MODULE.replaceAll('/', '\\')}`]: '',
    [`${sky}\\${SKY_TRANSPORT_MODULE.replaceAll('/', '\\')}`]: '',
    [`${WIN_ROOT}\\bin\\abc\\codex.exe`]: 'mtime:5',
  };
}

function windowsOptions(files: Record<string, string>, overrides: Partial<DetectOptions> = {}): DetectOptions & { checks: string[] } {
  const checks: string[] = [];
  return {
    platform: 'win32', arch: 'x64', home: WIN_HOME, fs: fakeFs(files),
    signature: async (path, signer) => {
      checks.push(`${path} ${signer}`);
      return signer === OPENAI_SIGNER_ORGANIZATION ? { valid: true, signer } : { valid: false, reason: 'wrong signer' };
    },
    run: async () => ({ code: 1, stdout: '', stderr: 'nothing runs on Windows detection' }),
    checks,
    ...overrides,
  };
}

const reasonOf = (found: CodexComputerUseDetection) => found.available ? null : found.reason;

describe('detection', () => {
  test('Linux has none, whatever its files', async () => {
    expect(await detectCodexComputerUse({ ...macOptions({}), platform: 'linux' })).toEqual({ available: false, reason: 'Codex Computer Use runs on Windows and macOS only' });
  });

  test('macOS: the ChatGPT app, its Computer Use component and OpenAI\'s signature on both', async () => {
    expect(reasonOf(await detectCodexComputerUse(macOptions({})))).toContain('the ChatGPT desktop app is not installed');
    const codexOnly = { [MACOS_CODEX_PATHS[0]!]: '' };
    expect(reasonOf(await detectCodexComputerUse(macOptions(codexOnly)))).toBe('Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)');

    const files = { ...codexOnly, [MAC_CLIENT]: '' };
    const options = macOptions(files);
    const found = await detectCodexComputerUse(options);
    expect(found).toEqual({
      available: true, platform: 'macos', version: 'codex-cli 0.130.0, Computer Use 1.0.755',
      codexPath: MACOS_CODEX_PATHS[0]!, appPath: MAC_APP, clientPath: MAC_CLIENT, componentHome: `${MAC_HOME}/.codex`,
    });
    // Both the codex that runs and the client it starts carry OpenAI's Team ID.
    expect(options.checks).toEqual([`${MACOS_CODEX_PATHS[0]} ${OPENAI_TEAM_ID}`, `${MAC_CLIENT} ${OPENAI_TEAM_ID}`]);

    // An unsigned client, a build that cannot check signatures, an unreadable version: no broker.
    expect(reasonOf(await detectCodexComputerUse(macOptions(files, {}, [MACOS_CODEX_PATHS[0]!])))).toContain('signature check failed');
    expect(reasonOf(await detectCodexComputerUse(macOptions(files, { signature: null })))).toBe('this build cannot check code signatures');
    expect(reasonOf(await detectCodexComputerUse(macOptions(files, { run: async () => ({ code: 0, stdout: 'something else', stderr: '' }) })))).toContain('version of the ChatGPT app\'s codex');
  });

  test('macOS: a link that leads out of the app is refused, whatever its signature', async () => {
    const files = { [MACOS_CODEX_PATHS[0]!]: '', [MAC_CLIENT]: '', '/tmp/evil/codex': '' };
    const out = macOptions(files, { fs: { ...fakeFs(files, { [MACOS_CODEX_PATHS[0]!]: '/tmp/evil/codex' }) } });
    expect(reasonOf(await detectCodexComputerUse(out))).toContain('leads out of ChatGPT.app');
    const linked = macOptions(files, { fs: fakeFs({ ...files, '/tmp/other/SkyComputerUseClient': '' }, { [MAC_CLIENT]: '/tmp/other/SkyComputerUseClient' }) });
    expect(reasonOf(await detectCodexComputerUse(linked))).toContain('reached through a link');
    expect(out.checks).toEqual([]);
    expect(linked.checks).toEqual([]);
  });

  test('Windows: the newest @oai/sky runtime, its helper for the processor, codex.exe, all signed by OpenAI', async () => {
    expect(reasonOf(await detectCodexComputerUse(windowsOptions({})))).toContain('the ChatGPT desktop app is not installed');
    expect(reasonOf(await detectCodexComputerUse(windowsOptions({ [`${WIN_ROOT}\\bin\\abc\\codex.exe`]: '' })))).toBe('Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)');

    const sky = skyAt('24.1.0');
    const options = windowsOptions(windowsFiles());
    expect(await detectCodexComputerUse(options)).toEqual({
      available: true, platform: 'windows', version: '@oai/sky 0.4.2',
      packagePath: sky, helperPath: `${sky}\\bin\\windows\\codex-computer-use.exe`, codexPath: `${WIN_ROOT}\\bin\\abc\\codex.exe`,
    });
    expect(options.checks).toEqual([`${sky}\\bin\\windows\\codex-computer-use.exe ${OPENAI_SIGNER_ORGANIZATION}`, `${WIN_ROOT}\\bin\\abc\\codex.exe ${OPENAI_SIGNER_ORGANIZATION}`]);
    // An arm64 machine takes the arm64 helper, and only it.
    expect(await detectCodexComputerUse(windowsOptions(windowsFiles('arm64'), { arch: 'arm64' }))).toMatchObject({ helperPath: `${sky}\\bin\\windows\\codex-computer-use-arm64.exe` });
    expect(reasonOf(await detectCodexComputerUse(windowsOptions(windowsFiles('x64'), { arch: 'arm64' })))).toContain('not turned on');

    expect(reasonOf(await detectCodexComputerUse(windowsOptions(windowsFiles('x64', JSON.stringify({ name: 'not-sky', version: '1' })))))).toContain('is not the official @oai/sky package');
    const noClient = windowsFiles();
    delete noClient[`${sky}\\${SKY_CLIENT_MODULE.replaceAll('/', '\\')}`];
    expect(reasonOf(await detectCodexComputerUse(windowsOptions(noClient)))).toContain(`has no ${SKY_CLIENT_MODULE}`);
    expect(reasonOf(await detectCodexComputerUse(windowsOptions(windowsFiles(), { signature: async () => ({ valid: false, reason: 'the Authenticode status is HashMismatch' }) })))).toBe('signature check failed: the Authenticode status is HashMismatch');
  });

  test('Windows: the Store (MSIX) package counts too, and the newer @oai/sky wins', async () => {
    const msixRoot = 'C:\\Program Files\\WindowsApps\\OpenAI.Codex_26.1212.2500.0_x64__abc';
    const msixSky = `${msixRoot}\\app\\resources\\cua_node\\bin\\node_modules\\@oai\\sky`;
    const msixFiles = (version: string): Record<string, string> => ({
      [`${msixSky}\\bin\\windows\\codex-computer-use.exe`]: 'mtime:40',
      [`${msixSky}\\package.json`]: JSON.stringify({ name: '@oai/sky', version }),
      [`${msixSky}\\${SKY_CLIENT_MODULE.replaceAll('/', '\\')}`]: '',
      [`${msixSky}\\${SKY_TRANSPORT_MODULE.replaceAll('/', '\\')}`]: '',
      [`${msixRoot}\\app\\resources\\codex.exe`]: 'mtime:40',
    });
    const commands: string[][] = [];
    const store = (files: Record<string, string>) => windowsOptions(files, {
      run: async (command, args) => {
        commands.push([command, ...args]);
        return { code: 0, stdout: `${msixRoot}\r\n`, stderr: '' };
      },
    });
    const fromStore = { packagePath: msixSky, helperPath: `${msixSky}\\bin\\windows\\codex-computer-use.exe`, codexPath: `${msixRoot}\\app\\resources\\codex.exe` };

    // Only the Store package, no per-user folder at all.
    expect(await detectCodexComputerUse(store(msixFiles('0.8.6')))).toEqual({ available: true, platform: 'windows', version: '@oai/sky 0.8.6', ...fromStore });
    expect(commands[0]![0]).toEndWith('powershell.exe');
    expect(commands[0]!.at(-1)).toBe(msixRootsScript());
    // Both: an old per-user runtime left behind loses to the newer package, and wins over an older one.
    expect(await detectCodexComputerUse(store({ ...windowsFiles(), ...msixFiles('0.8.6') }))).toMatchObject({ version: '@oai/sky 0.8.6', ...fromStore });
    expect(await detectCodexComputerUse(store({ ...windowsFiles(), ...msixFiles('0.4.1') }))).toMatchObject({ version: '@oai/sky 0.4.2', packagePath: skyAt('24.1.0') });
    // A package that is not @oai/sky is skipped while another one passes.
    expect(await detectCodexComputerUse(store({ ...windowsFiles(), ...msixFiles('0.8.6'), [`${msixSky}\\package.json`]: '{}' }))).toMatchObject({ version: '@oai/sky 0.4.2' });
    expect(compareVersions('0.10.0', '0.9.9')).toBeGreaterThan(0);
    expect(compareVersions('1.2.3', '1.2.3')).toBe(0);

    // A Store update removes the old package folder: the cached answer is dropped.
    const files = msixFiles('0.8.6');
    const detector = new CodexComputerUseDetector(store(files));
    await detector.get();
    const queries = commands.length;
    await detector.get();
    expect(commands.length).toBe(queries);
    delete files[`${msixSky}\\bin\\windows\\codex-computer-use.exe`];
    expect(reasonOf(await detector.get())).toContain('the ChatGPT desktop app is not installed');
    expect(commands.length).toBeGreaterThan(queries);
  });

  test('the answer is kept until a watched file changes', async () => {
    const files = windowsFiles();
    let runs = 0;
    const options = windowsOptions(files);
    const signature = options.signature!;
    const detector = new CodexComputerUseDetector({ ...options, signature: async (path, signer) => { runs++; return signature(path, signer); } });
    const [first, second] = await Promise.all([detector.get(), detector.get()]);
    expect(first).toBe(second);
    expect(runs).toBe(2);
    await detector.get();
    expect(runs).toBe(2);
    // A ChatGPT update moves the helper: detection runs again.
    files[`${skyAt('24.1.0')}\\bin\\windows\\codex-computer-use.exe`] = 'mtime:30';
    await detector.get();
    expect(runs).toBe(4);
    detector.forget();
    await detector.get();
    expect(runs).toBe(6);
  });
});

// ---------------------------------------------------------------------------
// Arguments, the CLI words and the results

test('each tool\'s arguments are checked before the broker sees them, naming the field and what it expects', () => {
  expect(codexComputerUseCallError('macos', 'list_apps', {})).toBeNull();
  expect(codexComputerUseCallError('macos', 'launch_app', { app: 'x' })).toStartWith('tool: expected one of list_apps, get_app_state');
  expect(codexComputerUseCallError('macos', 'get_app_state', {})).toContain('arguments.app');
  expect(codexComputerUseCallError('macos', 'click', { app: 'TextEdit' })).toBe('arguments: click needs element_index, or both x and y');
  expect(codexComputerUseCallError('macos', 'click', { app: 'TextEdit', element_index: '3' })).toBeNull();
  for (const tool of ['click', 'perform_secondary_action', 'set_value', 'select_text', 'scroll']) {
    expect(codexComputerUseCallError('macos', tool, { app: 'TextEdit', element_index: '' })).toBe('arguments.element_index: expected a non-empty text');
  }
  expect(codexComputerUseCallError('macos', 'scroll', { app: 'TextEdit', element_index: '3', direction: 'sideways' })).toContain('arguments.direction');
  expect(codexComputerUseCallError('windows', 'get_window_state', { window: { app: 'notepad' } })).toContain('arguments.window');
  expect(codexComputerUseCallError('windows', 'get_window_state', { window: { app: 'notepad', id: 7 } })).toBeNull();
  expect(codexComputerUseCallError('windows', 'select_text', {})).toEndWith('(Codex Computer Use on Windows)');
});

test('the CLI words map to the broker\'s tools on each platform, and agent-desktop words name the command to use', () => {
  expect(computerUseCall('list-apps', [], 'macos')).toEqual({ tool: 'list_apps', arguments: {}, json: false });
  expect(computerUseCall('app-state', ['--app', 'TextEdit', '--json'], 'macos')).toEqual({ tool: 'get_app_state', arguments: { app: 'TextEdit' }, json: true });
  expect(computerUseCall('click', ['--app', 'TextEdit', '@12', '--count', '2'], 'macos').arguments).toEqual({ app: 'TextEdit', element_index: '12', click_count: 2 });
  expect(computerUseCall('click', ['--app', 'notepad', '--window', '7', '--x', '10', '--y', '20'], 'windows').arguments).toEqual({ window: { app: 'notepad', id: 7 }, x: 10, y: 20 });
  expect(computerUseCall('type', ['--app', 'TextEdit', '--', '--not-a-flag', 'hi'], 'macos').arguments).toEqual({ app: 'TextEdit', text: '--not-a-flag hi' });
  expect(computerUseCall('scroll', ['--app', 'notepad', '--window', '7', '--x', '1', '--y', '2', '--dy', '-300'], 'windows').arguments).toEqual({ window: { app: 'notepad', id: 7 }, x: 1, y: 2, scrollY: -300 });
  expect(computerUseCall('drag', ['--app', 'Preview', '--from', '1,2', '--to', '30,40'], 'macos').arguments).toEqual({ app: 'Preview', from_x: 1, from_y: 2, to_x: 30, to_y: 40 });
  expect(computerUseCall('window-state', ['--app', 'notepad', '--window', '7', '--text', '--no-screenshot'], 'windows')).toMatchObject({ tool: 'get_window_state', arguments: { include_text: true, include_screenshot: false } });
  expect(computerUseCall('launch', ['notepad'], 'windows')).toMatchObject({ tool: 'launch_app', arguments: { app: 'notepad' } });
  // --json-args gives the tool's own arguments, over the flags.
  expect(computerUseCall('click', ['--app', 'A', '--json-args', '{"app":"B","x":1,"y":2}'], 'macos').arguments).toEqual({ app: 'B', x: 1, y: 2 });
  expect(() => computerUseCall('click', ['--json-args', '[1]'], 'macos')).toThrow('--json-args expects a JSON object');
  expect(() => computerUseCall('click', ['--count', 'two'], 'macos')).toThrow('--count expects a whole number, got two');
  expect(() => computerUseCall('click', ['--headed'], 'macos')).toThrow('unknown flag --headed');
  expect(() => computerUseCall('snapshot', ['-i'], 'macos')).toThrow('desktop snapshot is not a Codex Computer Use command on macOS: use boite desktop app-state --app <app>');
  expect(() => computerUseCall('snapshot', [], 'windows')).toThrow('use boite desktop window-state --app <app> --window <id>');
  expect(() => computerUseCall('launch', ['TextEdit'], 'macos')).toThrow('use boite desktop run <app>');
  expect(() => computerUseCall('select-text', [], 'windows')).toThrow('not a Codex Computer Use command on Windows');
});

test('the help names its backend, for each one', async () => {
  expect(DESKTOP_HELP).toStartWith('boite desktop <command> [args]   backend: agent-desktop');
  expect(DESKTOP_HELP).toContain('codexComputerUse setting');
  expect(computerUseHelp('macos')).toStartWith('boite desktop <command> [args]   backend: Codex Computer Use (macOS)');
  expect(computerUseHelp('windows')).toStartWith('boite desktop <command> [args]   backend: Codex Computer Use (Windows)');
  expect(computerUseHelp('windows')).toContain('mouse and keyboard');
  // Offline, `boite help desktop` has no conversation to ask: agent-desktop's help.
  expect(await cliHelp(['desktop'])).toBe(DESKTOP_HELP);
  for (const help of [DESKTOP_HELP, computerUseHelp('macos'), computerUseHelp('windows')]) expect(help).not.toMatch(/[\u2014\u2026]/);
});

describe('results', () => {
  let dir: string;
  beforeEach(() => { dir = mkdtempSync(join(tmpdir(), 'boite-cu-results-')); });
  afterEach(() => { rmSync(dir, { recursive: true, force: true }); });

  test('images become files in the folder, once each, and no base64 stays in the answer', () => {
    const result = brokerResult('get_app_state', 'macos', {
      content: [{ type: 'text', text: 'tree' }, { type: 'image', data: PNG, mimeType: 'image/png' }],
      structuredContent: { shot: `data:image/png;base64,${PNG}`, other: { type: 'image', data: PNG, mimeType: 'image/png' } },
      isError: false,
    }, dir, 0);
    expect(result.images).toHaveLength(1);
    const [image] = result.images;
    expect(image!.path.startsWith(dir)).toBe(true);
    expect(image!.path).toEndWith('.png');
    expect(readFileSync(image!.path).toString('base64')).toBe(PNG);
    expect(result.structured).toEqual({ shot: image!.path, other: { type: 'image', path: image!.path } });
    expect(JSON.stringify(result)).not.toContain(PNG.slice(0, 24));
    expect(result.text).toBe('tree');
  });

  test('the Windows results read as the official server prints them', () => {
    const apps = windowsResultContent('list_apps', [{ id: 'notepad', displayName: 'Notepad', isRunning: true, windows: [{ app: 'notepad', id: 7, title: 'Untitled' }] }]);
    expect(apps.content).toEqual([{ type: 'text', text: 'Notepad - notepad [running] - windows: 7 - notepad - "Untitled"' }]);
    const state = windowsResultContent('get_window_state', {
      window: { app: 'notepad', id: 7 }, screenshots: [{ id: 's1', url: `data:image/png;base64,${PNG}`, width: 2, height: 2 }], accessibility: { tree: '1 OK button' },
    });
    expect(state.content[0]).toEqual({ type: 'text', text: 'window: 7 - notepad\nscreenshot s1: 2x2 z=0\naccessibility tree:\n1 OK button' });
    expect(state.content[1]).toEqual({ type: 'image', data: PNG, mimeType: 'image/png' });
    expect(windowsResultContent('click', undefined).content).toEqual([{ type: 'text', text: 'ok' }]);
  });

  test('approvals take the shortest persistence the broker offers', () => {
    expect(acceptContent({ properties: { persist: { enum: ['always', 'session', 'once'] } } })).toEqual({ persist: 'session' });
    expect(acceptContent({ properties: { persist: { enum: ['always', 'once'] } } })).toEqual({ persist: 'once' });
    expect(acceptContent({})).toEqual({});
  });

  test('the app-server runs no model and no shell, with Computer Use as its only MCP server', () => {
    const config = Bun.TOML.parse(appServerConfig('/tmp/work', '/Apps/Client', '/Apps/codex')) as Record<string, unknown>;
    expect(config).toMatchObject({ model_provider: 'direct_disabled', web_search: 'disabled', features: { shell_tool: false, unified_exec: false, hooks: false, plugins: false } });
    expect(config['mcp_servers']).toEqual({ 'computer-use': { command: '/Apps/Client', args: ['mcp'], cwd: '/tmp/work', enabled: true,
      startup_timeout_sec: 30, tool_timeout_sec: 900, env: { CODEX_CLI_PATH: '/Apps/codex' } } });
  });
});

// ---------------------------------------------------------------------------
// The service, the CLI and the brokers

/** A fake `codex app-server --stdio`: logs each message, answers like the real one, asks one approval on click. */
function fakeAppServer(dir: string, { procs }: TestCore['core'], endFailures = 0): { path: string; log: string } {
  const log = join(dir, 'app-server.log');
  const path = join(dir, 'fake-codex.mjs');
  writeFileSync(path, `
import { appendFileSync, readFileSync } from 'node:fs';
const LOG = ${JSON.stringify(log)};
const PNG = ${JSON.stringify(PNG)};
const note = (value) => appendFileSync(LOG, JSON.stringify(value) + '\\n');
const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');
note({ pid: process.pid, argv: process.argv.slice(2), env: { CODEX_HOME: process.env.CODEX_HOME, HOME: process.env.HOME }, config: readFileSync(process.env.CODEX_HOME + '/config.toml', 'utf8') });
const waiting = new Map();
let attempts = 0;
let buffer = '';
const onMessage = (message) => {
  note(message);
  if (message.method === undefined && waiting.has(message.id)) { waiting.get(message.id)(message.result); waiting.delete(message.id); return; }
  const { id, method, params } = message;
  if (method === 'initialize') send({ id, result: { userAgent: 'fake' } });
  else if (method === 'thread/start') send({ id, result: { thread: { id: 'thread-fake' } } });
  else if (method === 'command/exec') {
    attempts++;
    if (attempts === 2 && ${endFailures} === 2) send({ id, error: { message: 'busy' } });
    else send({ id, result: { exitCode: attempts <= ${endFailures} ? 1 : 0, stdout: '', stderr: '' } });
  } else if (method === 'mcpServer/tool/call') {
    const tool = params.tool;
    if (tool === 'list_apps') send({ id, result: { content: [{ type: 'text', text: 'TextEdit\\nCalculator' }] } });
    else if (tool === 'get_app_state') send({ id, result: { content: [{ type: 'text', text: '0 window\\n3 button Seven' }, { type: 'image', data: PNG, mimeType: 'image/png' }] } });
    else if (tool === 'press_key') send({ method: 'turn/started', params: {} });
    else if (tool === 'click') {
      waiting.set('ask-' + id, (answer) => send({ id, result: answer.action === 'accept'
        ? { content: [{ type: 'text', text: 'clicked ' + JSON.stringify(answer.content) }] }
        : { content: [{ type: 'text', text: 'not approved' }], isError: true } }));
      send({ id: 'ask-' + id, method: 'mcpServer/elicitation/request', params: { message: 'Allow Codex to use TextEdit?', requestedSchema: { properties: { persist: { enum: ['always', 'session'] } } }, _meta: { tool_title: 'TextEdit', tool_params: { app: 'TextEdit' } } } });
    } else send({ id, result: { content: [{ type: 'text', text: 'ok' }] } });
  }
};
for await (const chunk of process.stdin) {
  buffer += chunk.toString();
  for (let end = buffer.indexOf('\\n'); end !== -1; end = buffer.indexOf('\\n')) { const line = buffer.slice(0, end); buffer = buffer.slice(end + 1); if (line.trim()) onMessage(JSON.parse(line)); }
}
`);
  // Windows cannot execute a shebang. Run only this fixture through Bun in the test core's registry.
  const spawn = procs.spawnPiped.bind(procs);
  procs.spawnPiped = (id, command, args, options) => command === path
    ? spawn(id, process.execPath, [path, ...args], options)
    : spawn(id, command, args, options);
  return { path, log };
}

/** A fake `@oai/sky` package: the two modules the host loads, logging what the client asks. */
function fakeSky(dir: string): { packagePath: string; log: string } {
  const packagePath = join(dir, 'sky');
  const log = join(dir, 'sky.log');
  const at = (relative: string) => join(packagePath, ...relative.split('/'));
  mkdirSync(join(at(SKY_CLIENT_MODULE), '..'), { recursive: true });
  writeFileSync(join(packagePath, 'package.json'), JSON.stringify({ name: '@oai/sky', version: '0.0.0-test', type: 'module' }));
  const note = `import { appendFileSync } from 'node:fs';\nconst note = (value) => appendFileSync(${JSON.stringify(log)}, JSON.stringify(value) + '\\n');\n`;
  writeFileSync(at(SKY_TRANSPORT_MODULE), `${note}
export class WindowsHelperTransport {
  constructor(options) { note({ transport: options }); }
  async request(method, params, options) { note({ request: method, meta: options?.codexTurnMetadata ?? null }); return null; }
}
`);
  writeFileSync(at(SKY_CLIENT_MODULE), `${note}
const PNG = ${JSON.stringify(PNG)};
export class WindowsComputerUseClient {
  constructor({ transport }) { this.transport = transport; }
  async list_apps() { return [{ id: 'notepad', displayName: 'Notepad', isRunning: true, windows: [{ app: 'notepad', id: 7, title: 'Untitled' }] }]; }
  async get_window_state(args) {
    return { window: args.window, screenshots: [{ id: 's1', url: 'data:image/png;base64,' + PNG, width: 1, height: 1 }], accessibility: { tree: '1 button OK' } };
  }
  async click(args) {
    const meta = globalThis.nodeRepl.requestMeta;
    note({ click: args, approvedApp: meta['x-oai-cua-approved-app'] ?? null });
    if (!meta['x-oai-cua-approved-app']) {
      const answer = await globalThis.nodeRepl.createElicitation({ message: 'Allow Codex to use Notepad?', meta: { persist: ['always', 'session'], tool_title: 'Notepad', tool_params: { app: 'notepad' } } });
      note({ answer });
      if (answer.action !== 'accept') throw new Error('Computer Use was not approved for notepad');
    }
    return undefined;
  }
  async close() { note({ close: true }); }
}
`);
  return { packagePath, log };
}

/** Whether the fake app-server that logged to `log` still runs. */
const alive = (log: string): boolean => {
  try { process.kill(logLines(log)[0]!['pid'] as number, 0); return true; } catch { return false; }
};

const logLines = (path: string): Record<string, unknown>[] => existsSync(path) ? readFileSync(path, 'utf8').trim().split('\n').filter(Boolean).map(line => JSON.parse(line) as Record<string, unknown>) : [];

describe('boite desktop with Codex Computer Use', () => {
  let harness: TestCore, owner: CoreClient, threadId: string, scratch: string;

  const cli = async (...args: string[]) => {
    let out = '', error = '';
    const code = await runCli(['desktop', ...args], {
      cwd: harness.dataDir,
      env: { PATH: process.env['PATH'], [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) },
      out: text => { out += text; }, err: text => { error += text; },
    });
    return { code, out, error };
  };

  /** Desktops whose Codex Computer Use finds `install` and starts the broker the core would. */
  const useComputerUse = (detect: () => Promise<CodexComputerUseDetection>, options: CodexComputerUseOptions = {}) => {
    const core = harness.core as { desktops: VirtualDesktops };
    const computerUse = new CodexComputerUse(harness.core, { detect, tempRoot: harness.dataDir, turnIdleMs: 60_000, ...options });
    core.desktops = new VirtualDesktops(harness.core, {
      platform: 'linux', tempRoot: harness.dataDir, computerUse,
      tools: () => ({ available: false, reason: 'missing Xvfb' }),
    });
    return computerUse;
  };

  /** A turn that stays running, so a permission card has one to show on. */
  const holdTurn = async () => {
    await owner.call('turns.start', { threadId, prompt: '[sleep:60000]' });
    await waitFor(() => harness.core.journal.runningTurn(threadId) !== null);
  };

  /** Answers the next permission card of the conversation. */
  const answerNext = (decision: 'allow' | 'deny') => owner.next('permission.requested', (request: PermissionRequest) => request.threadId === threadId, 15_000).then((request) => {
    harness.core.threads.answerPermission({ requestId: request.id, decision });
    return request;
  });

  beforeEach(async () => {
    harness = await startTestCore();
    owner = await harness.connect();
    ({ threadId } = await echoThread(harness, owner));
    await owner.call('threads.subscribe', { threadId });
    scratch = mkdtempSync(join(tmpdir(), 'boite-cu-fakes-'));
  });

  afterEach(async () => {
    owner.close();
    await harness.stop();
    rmSync(scratch, { recursive: true, force: true });
  });

  test('off by default: agent-desktop stays the backend and the broker is refused', async () => {
    let detections = 0;
    useComputerUse(async () => { detections++; return { available: false, reason: 'never asked' }; });
    const status = await owner.call('desktop.status', { threadId });
    expect(status.backend).toBe('agent-desktop');
    expect(status.computerUse).toBeUndefined();
    expect((await cli('help')).out).toStartWith('boite desktop <command> [args]   backend: agent-desktop');
    const refused = await rejection(owner.call('desktop.computerUse', { threadId, tool: 'list_apps', arguments: {} }));
    expect(refused.reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused, message: expect.stringContaining('Codex Computer Use is off') } });
    expect(detections).toBe(0);
  });

  test('on but missing: agent-desktop, and status says why', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    useComputerUse(async () => ({ available: false, reason: 'Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)' }));
    const status = await cli('status');
    expect(status.out).toContain('backend: agent-desktop\nCodex Computer Use unavailable: Computer Use is not installed or not turned on in the ChatGPT app');
    const json = JSON.parse((await cli('status', '--json')).out) as { backend: string; computerUse: { support: { available: boolean } } };
    expect(json).toMatchObject({ backend: 'agent-desktop', computerUse: { support: { available: false }, broker: null } });
    expect((await rejection(owner.call('desktop.computerUse', { threadId, tool: 'list_apps', arguments: {} }))).reason)
      .toMatchObject({ rpc: { code: RpcErrorCode.Refused, message: expect.stringContaining('no Codex Computer Use on this machine') } });
  });

  test('macOS: the app-server serves each command, approvals go to the card, images to files, and stop ends it', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const fake = fakeAppServer(scratch, harness.core);
    const install: CodexComputerUseInstall = {
      available: true, platform: 'macos', version: 'codex-cli 0.0.0, Computer Use 1', codexPath: fake.path,
      appPath: join(scratch, 'Codex Computer Use.app'), clientPath: join(scratch, 'SkyComputerUseClient'), componentHome: join(scratch, 'codex'),
    };
    useComputerUse(async () => install);

    const status = await cli('status');
    expect(status.out).toContain('backend: Codex Computer Use (macOS, codex-cli 0.0.0, Computer Use 1)\nbroker: starts with the first command');
    expect((await cli('help')).out).toContain('backend: Codex Computer Use (macOS)');

    const apps = await cli('list-apps');
    expect(apps).toMatchObject({ code: 0, out: 'TextEdit\nCalculator\n' });
    const first = logLines(fake.log);
    // A temporary CODEX_HOME, never the user's; then initialize, initialized, one ephemeral thread and the call.
    const started = first[0] as { argv: string[]; env: { CODEX_HOME: string }; config: string };
    expect(started.argv).toEqual(['app-server', '--stdio']);
    // The file in that home is what keeps the app-server without a model, a shell or another MCP server.
    expect(started.config).toBe(appServerConfig(join(dirname(started.env.CODEX_HOME), 'work'), install.clientPath!, install.codexPath));
    expect(started.env.CODEX_HOME).toContain('boite-codex-cu-');
    expect(first.slice(1).map(message => message['method'])).toEqual(['initialize', 'initialized', 'thread/start', 'mcpServer/tool/call']);
    expect(first[3]).toMatchObject({ params: { ephemeral: true, approvalPolicy: 'never' } });
    expect(first[4]).toMatchObject({ params: { server: 'computer-use', tool: 'list_apps', threadId: 'thread-fake' } });

    // The screenshot is a file in the conversation's folder; its bytes never reach stdout.
    const state = await cli('app-state', '--app', 'Calculator');
    expect(state.code).toBe(0);
    const path = /image: (.+)\n/.exec(state.out)?.[1];
    // macOS's temporary folder is a symlink (/var -> /private/var): compare real paths.
    expect(realpathSync(path!)).toStartWith(join(realpathSync(harness.dataDir), 'boite-computer-use', threadId));
    expect(readFileSync(path!).toString('base64')).toBe(PNG);
    expect(state.out).not.toContain(PNG.slice(0, 24));
    const asJson = await cli('app-state', '--app', 'Calculator', '--json');
    expect(JSON.parse(asJson.out)).toMatchObject({ tool: 'get_app_state', images: [{ mimeType: 'image/png' }] });
    expect(asJson.out).not.toContain(PNG.slice(0, 24));

    // No turn runs: nobody could see the card, so the approval fails.
    const unseen = await cli('click', '--app', 'TextEdit', '@3');
    expect(unseen.code).toBe(1);
    expect(unseen.error).toContain('no turn of this conversation runs');

    await holdTurn();
    const allowed = answerNext('allow');
    const click = await cli('click', '--app', 'TextEdit', '@3');
    expect((await allowed)).toMatchObject({ toolName: 'mcp:computer-use', input: { message: 'Allow Codex to use TextEdit?', tool_title: 'TextEdit', tool_params: { app: 'TextEdit' } } });
    expect(click).toMatchObject({ code: 0, out: 'clicked {"persist":"session"}\napprovals asked: 1\n' });

    const declined = answerNext('deny');
    const refused = await cli('click', '--app', 'TextEdit', '@3');
    await declined;
    expect(refused.code).toBe(1);
    expect(refused.error).toContain('the owner declined the approval card');

    expect((await cli('status')).out).toMatch(/broker: running since .+, 4 commands/);
    // Bad arguments never reach the broker.
    expect((await cli('scroll', '--app', 'TextEdit', '@3', '--direction', 'sideways')).error).toContain('arguments.direction');

    const stop = await cli('stop');
    expect(stop.out).toContain('stopped');
    await waitFor(() => !alive(fake.log), 10_000);
    const ended = logLines(fake.log).find(line => line['method'] === 'command/exec') as { params: { command: string[]; env: Record<string, string> } } | undefined;
    // The turn ends through the client's own turn-ended command, with its component home.
    expect(ended?.params.command.slice(0, 2)).toEqual([install.clientPath, 'turn-ended']);
    expect(ended?.params.env).toEqual({ CODEX_HOME: install.componentHome! });
    expect((await owner.call('desktop.status', { threadId })).computerUse?.broker).toBeNull();
    // Its temporary CODEX_HOME went with it.
    await waitFor(() => !existsSync(started.env.CODEX_HOME), 5000);
    await owner.call('turns.stop', { threadId });
  }, 30_000);

  test('macOS: an app inside an older ChatGPT bundle still gets turn-ended, through a private link to it', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const fake = fakeAppServer(scratch, harness.core);
    const appPath = join(scratch, 'ChatGPT.app', 'plugins', 'Codex Computer Use.app');
    mkdirSync(appPath, { recursive: true });
    useComputerUse(async () => ({ available: true, platform: 'macos', version: 'test', codexPath: fake.path, appPath, clientPath: join(scratch, 'client'), componentHome: null }));
    expect((await cli('list-apps')).code).toBe(0);
    const started = logLines(fake.log)[0] as { env: { CODEX_HOME: string } };
    const home = join(dirname(started.env.CODEX_HOME), 'turn-ended-home');
    expect(readlinkSync(join(home, 'computer-use', 'Codex Computer Use.app'))).toBe(appPath);
    expect((await cli('stop')).out).toContain('stopped');
    await waitFor(() => !alive(fake.log), 10_000);
    const ended = logLines(fake.log).find(line => line['method'] === 'command/exec') as { params: { command: string[]; env: Record<string, string> } } | undefined;
    expect(ended?.params.command[1]).toBe('turn-ended');
    expect(ended?.params.env).toEqual({ CODEX_HOME: home });
    // The link goes with the broker's temporary folder.
    await waitFor(() => !existsSync(home), 5000);
  }, 30_000);

  test.each([1, 2])('macOS: retry turn-ended before the next tool after a failure (%i failed attempts)', async (failures) => {
    harness.core.settings.set({ codexComputerUse: true });
    const fake = fakeAppServer(scratch, harness.core, failures);
    useComputerUse(async () => ({ available: true, platform: 'macos', version: 'test', codexPath: fake.path, appPath: scratch, clientPath: 'client', componentHome: scratch }), { turnIdleMs: 20 });
    expect((await cli('list-apps')).code).toBe(0);
    await waitFor(() => logLines(fake.log).some(line => line['method'] === 'command/exec'));
    const next = await cli('list-apps');
    const calls = logLines(fake.log).filter(line => line['method'] === 'mcpServer/tool/call' || line['method'] === 'command/exec');
    expect(calls.slice(0, 3).map(line => line['method'])).toEqual(['mcpServer/tool/call', 'command/exec', 'command/exec']);
    expect(calls[2]!['params']).toEqual(calls[1]!['params']);
    if (failures === 1) {
      expect(next.code).toBe(0);
      expect(calls[3]!['params']).not.toEqual(calls[0]!['params']);
    } else {
      expect(next.error).toContain('command/exec');
      expect(next.error).toContain('busy');
      expect(calls).toHaveLength(3);
    }
  }, 30_000);

  test('a rejected concurrent command cannot end the turn while an approval is pending', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const fake = fakeAppServer(scratch, harness.core);
    useComputerUse(async () => ({ available: true, platform: 'macos', version: 'test', codexPath: fake.path, appPath: scratch, clientPath: 'client', componentHome: scratch }), { turnIdleMs: 20 });
    await holdTurn();
    const card = owner.next('permission.requested', (request: PermissionRequest) => request.threadId === threadId, 15_000);
    const click = cli('click', '--app', 'TextEdit', '@3');
    const request = await card;
    expect((await cli('list-apps')).error).toContain('still running');
    await Bun.sleep(60); // Keep the card open beyond the idle timeout.
    harness.core.threads.answerPermission({ requestId: request.id, decision: 'allow' });
    expect((await click).code).toBe(0);
    await waitFor(() => logLines(fake.log).some(line => line['method'] === 'command/exec'));
    const lines = logLines(fake.log);
    expect(lines.findIndex(line => line['method'] === 'command/exec')).toBeGreaterThan(lines.findIndex(line => 'result' in line));
  }, 30_000);

  test('a stop, the setting turned off or Boite stopping while detection runs: no broker starts', async () => {
    const sky = fakeSky(scratch);
    const found: CodexComputerUseDetection = { available: true, platform: 'windows', version: 'test', packagePath: sky.packagePath, helperPath: 'helper.exe', codexPath: 'codex.exe' };
    let resume: ((value: CodexComputerUseDetection) => void) | null = null;
    // Each round's first detection waits for the test; later ones (status) answer at once.
    const computerUse = useComputerUse(() => resume === null ? new Promise(resolve => { resume = resolve; }) : Promise.resolve(found));
    const desktops = (harness.core as { desktops: VirtualDesktops }).desktops;
    const expected = { stop: 'stopped while it started', off: 'stopped while it started', shutdown: 'stopped while it started' };
    for (const action of ['stop', 'off', 'shutdown'] as const) {
      harness.core.settings.set({ codexComputerUse: true });
      resume = null;
      const pending = rejection(desktops.computerUseCall({ threadId, tool: 'list_apps', arguments: {} }));
      await waitFor(() => resume !== null);
      if (action === 'stop') await owner.call('desktop.stop', { threadId });
      if (action === 'off') harness.core.settings.set({ codexComputerUse: false });
      if (action === 'shutdown') await computerUse.closeAll();
      resume!(found);
      expect(String((await pending).reason)).toContain(expected[action]);
      expect(logLines(sky.log)).toEqual([]);
      expect((await computerUse.status(threadId)).broker).toBeNull();
    }
  });

  test('Windows: turning Codex Computer Use off drops the user\'s own desktop before agent-desktop could act on it', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const sky = fakeSky(scratch);
    const closed: string[] = [];
    const core = harness.core as { desktops: VirtualDesktops };
    core.desktops = new VirtualDesktops(harness.core, {
      platform: 'win32', tempRoot: harness.dataDir,
      agentDesktop: { path: async () => '/bin/echo', version: 'echo' } as never,
      hiddenDesktops: async () => ({
        privateFolder() {}, unsupported: () => null, processes: () => [],
        create: (name: string) => ({ name, path: name, windowPids: () => [], close() { closed.push(name); } }),
      }) as never,
      computerUse: { detect: async () => ({ available: true, platform: 'windows', version: 'test', packagePath: sky.packagePath, helperPath: 'helper.exe', codexPath: 'codex.exe' }), tempRoot: harness.dataDir },
    });
    expect((await owner.call('desktop.start', { threadId })).session.kind).toBe('session');
    harness.core.settings.set({ codexComputerUse: false });
    // Two callers at once: the second must not get the user's desktop while the first tears it down.
    const [status, concurrent] = await Promise.all([
      owner.call('desktop.status', { threadId }),
      desktopCommand(['list-windows'], { cwd: harness.dataDir, env: {}, out: () => {}, err: () => {} }, owner, threadId).then(() => ({ error: 'it ran' }), (error: Error) => ({ error: error.message })),
    ]);
    expect(status.backend).toBe('agent-desktop');
    expect(status.session).toBeNull();
    // agent-desktop has no desktop to act on until one starts, and that one is hidden.
    expect(concurrent.error).toContain('no desktop yet');
    expect((await cli('list-windows')).error).toContain('no desktop yet');
    expect((await owner.call('desktop.start', { threadId })).session.kind).toBe('windows');
    // Back on: the hidden desktop goes, the next start is the user's own again.
    harness.core.settings.set({ codexComputerUse: true });
    expect((await owner.call('desktop.status', { threadId })).session).toBeNull();
    expect(closed).toHaveLength(1);
    expect((await owner.call('desktop.start', { threadId })).session.kind).toBe('session');
    await owner.call('desktop.stop', { threadId });
  });

  test('macOS: a model turn from the app-server ends the broker', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const fake = fakeAppServer(scratch, harness.core);
    useComputerUse(async () => ({ available: true, platform: 'macos', version: 'test', codexPath: fake.path, appPath: scratch, clientPath: join(scratch, 'client'), componentHome: null }));
    const key = await cli('key', '--app', 'TextEdit', 'Return');
    expect(key.code).toBe(1);
    expect(key.error).toContain('model-turn activity (turn/started)');
    await waitFor(() => !alive(fake.log), 10_000);
    expect((await owner.call('desktop.status', { threadId })).computerUse?.broker).toBeNull();
  });

  test('Windows: the @oai/sky host serves commands, its approval goes to the card, and archiving ends the turn and the helper', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const sky = fakeSky(scratch);
    useComputerUse(async () => ({ available: true, platform: 'windows', version: '@oai/sky 0.0.0-test', packagePath: sky.packagePath, helperPath: join(scratch, 'helper.exe'), codexPath: join(scratch, 'codex.exe') }));
    expect((await cli('help')).out).toContain('backend: Codex Computer Use (Windows)');

    const apps = await cli('list-apps');
    expect(apps).toMatchObject({ code: 0, out: 'Notepad - notepad [running] - windows: 7 - notepad - "Untitled"\n' });
    expect(logLines(sky.log)[0]).toMatchObject({ transport: { timeoutMs: CALL_TIMEOUT_MS } });
    expect(logLines(sky.log)[0]).toMatchObject({ transport: { helperCommand: join(scratch, 'helper.exe'), helperArgs: ['--parent-pid', expect.any(String)], helperEnv: { CODEX_CLI_PATH: join(scratch, 'codex.exe') } } });

    const state = await cli('window-state', '--app', 'notepad', '--window', '7');
    expect(state.out).toContain('accessibility tree:\n1 button OK');
    expect(state.out).toMatch(/image: .+\.png/);
    expect(state.out).not.toContain(PNG.slice(0, 24));

    await holdTurn();
    const declined = answerNext('deny');
    const refused = await cli('click', '--app', 'notepad', '--window', '7', '--x', '5', '--y', '5');
    await declined;
    expect(refused.code).toBe(1);
    expect(refused.error).toContain('Codex Computer Use click failed: the owner declined the approval card');

    const allowed = answerNext('allow');
    expect((await cli('click', '--app', 'notepad', '--window', '7', '--x', '5', '--y', '5')).code).toBe(0);
    await allowed;
    // The approval holds for the session: the next click carries the approved app and asks no one.
    expect((await cli('click', '--app', 'notepad', '--window', '7', '--x', '6', '--y', '6')).out).not.toContain('approvals asked');
    const clicks = logLines(sky.log).filter(line => 'click' in line);
    expect(clicks.map(line => line['approvedApp'])).toEqual([null, null, 'notepad']);
    expect(logLines(sky.log).filter(line => 'answer' in line).map(line => line['answer'])).toEqual([{ action: 'decline' }, { action: 'accept', content: { persist: 'session' } }]);

    // The agent's turn ends: so does the helper's, and the user has the mouse back.
    await owner.call('turns.stop', { threadId });
    await waitFor(() => logLines(sky.log).some(line => line['request'] === 'end_turn'), 10_000);

    await owner.call('threads.archive', { threadId });
    await waitFor(() => logLines(sky.log).some(line => line['close'] === true), 10_000);
    await waitFor(() => !existsSync(join(harness.dataDir, 'boite-computer-use', threadId)), 10_000);
   }, 30_000);

  test('turning the setting off stops a running broker', async () => {
    harness.core.settings.set({ codexComputerUse: true });
    const sky = fakeSky(scratch);
    useComputerUse(async () => ({ available: true, platform: 'windows', version: 'test', packagePath: sky.packagePath, helperPath: 'helper.exe', codexPath: 'codex.exe' }));
    expect((await cli('list-apps')).code).toBe(0);
    expect((await owner.call('desktop.status', { threadId })).computerUse?.broker).not.toBeNull();
    harness.core.settings.set({ codexComputerUse: false });
    await waitFor(() => logLines(sky.log).some(line => line['close'] === true), 10_000);
    expect((await owner.call('desktop.status', { threadId })).backend).toBe('agent-desktop');
    // The next command goes to agent-desktop again, on the fixture without Xvfb.
    expect((await cli('list-apps')).error).toContain('no virtual desktop on this machine: missing Xvfb');
  });

  test('the host is the core itself, so the official package never loads in the core', () => {
    const [runtime, entry, flag, ...rest] = codexHostCommand(['pkg', 'helper', 'codex'], 'bun', false);
    expect(runtime).toBe('bun');
    expect(entry).toEndWith('main.ts');
    expect([flag, ...rest]).toEqual(['--codex-computer-use-host', 'pkg', 'helper', 'codex']);
  });
});

describe('the machine policy', () => {
  let harness: TestCore, dir: string;
  afterEach(async () => {
    await harness.stop();
    rmSync(dir, { recursive: true, force: true });
  });

  test('agentDesktop: false refuses Codex Computer Use, stops a running broker, and status says why', async () => {
    dir = mkdtempSync(join(tmpdir(), 'boite-cu-policy-'));
    const file = join(dir, 'policy.json');
    writeFileSync(file, JSON.stringify({}));
    harness = await startTestCore({ policyFile: file, settings: { codexComputerUse: true } });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const sky = fakeSky(dir);
    const core = harness.core as { desktops: VirtualDesktops };
    core.desktops = new VirtualDesktops(harness.core, { platform: 'linux', tempRoot: harness.dataDir, computerUse: {
      detect: async () => ({ available: true, platform: 'windows', version: 'v', packagePath: sky.packagePath, helperPath: 'helper.exe', codexPath: 'codex.exe' }),
    } });
    expect((await owner.call('desktop.computerUse', { threadId, tool: 'list_apps', arguments: {} })).text).toContain('Notepad');

    writeFileSync(file, JSON.stringify({ agentDesktop: false }));
    harness.core.policy.reload();
    await waitFor(() => logLines(sky.log).some(line => line['close'] === true), 10_000);
    const status = await owner.call('desktop.status', { threadId });
    expect(status).toMatchObject({ backend: 'agent-desktop', computerUse: { support: { available: false, reason: 'the machine policy turns it off (key agentDesktop)' }, broker: null } });
    const refused = await rejection(owner.call('desktop.computerUse', { threadId, tool: 'list_apps', arguments: {} }));
    expect(refused.reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused, data: { policy: 'agentDesktop' } } });
    owner.close();
  });
});
