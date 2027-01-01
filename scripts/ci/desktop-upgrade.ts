/**
 * The app as it is installed today, updated to a new package with a life in it: what a release does on every machine
 * of its channel. Then the new package over itself while a turn is at work, and the old one over the new one, unless
 * the new one gave the journal a form that the old one refuses. release-candidate.yml runs it before every Release.
 *
 *     gh release download v2.2.0-nightly.20261223.1 --pattern '*_amd64.deb' --dir from
 *     gh run download <run> --name desktop-bundle-linux-x64 --dir to
 *     dbus-run-session -- xvfb-run -a bun scripts/ci/desktop-upgrade.ts --from from/*.deb --to to/deb/*.deb --captures seen
 *
 * The kind follows from the files: `.deb`, `.AppImage`, `.app.tar.gz` or the installer of Windows. It installs where
 * a person's own app is, so it runs on a machine of a workflow only. The shell's updater cannot be asked for its step:
 * a shell under test has none, and it takes no file that the key of the releases did not sign. So its step is done
 * here as `updater.rs` and its plugin do it, without the signature.
 */
import { Database } from 'bun:sqlite';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import type { ThreadId } from '../../packages/contracts/src/index.ts';
import { windowsProcessTree } from '../../tests/e2e/lib/process-tree.ts';
import type { CoreEndpoint } from './desktop-smoke-endpoint.ts';
import { processTree, startupEvidence, TREE_COLUMNS } from './desktop-smoke-evidence.ts';
import { Life } from './desktop-upgrade-life.ts';
import { installation, run } from './desktop-upgrade-packages.ts';
import { InstalledApp, isRunning, stopCore, type Shell } from './installed-app.ts';

const { values } = parseArgs({ options: { from: { type: 'string' }, to: { type: 'string' }, captures: { type: 'string' } } });
const windows = process.platform === 'win32', DEBUG_PORT = '9333';
/** On Linux the window is on the screen of this command, which is no person's. */
const shown = values.captures !== undefined && process.platform === 'linux';
const [from, to] = [resolve(values.from ?? ''), resolve(values.to ?? '')];
if (!values.from || !values.to || !existsSync(from) || !existsSync(to)) throw new Error('Expected --from and --to, two packages of one kind');
if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('It installs over the app of whoever uses this machine: it runs in a workflow only');

const app = new InstalledApp(windows ? join(process.env.LOCALAPPDATA!, 'boite2') : undefined);
// What the installer of Windows starts has the environment of the user, not this one.
const ownWindows = { BOITE_SHELL_HIDDEN: '1', BOITE_ECHO: '1', BOITE_HOST_AGENTS: '0', BOITE_TELEMETRY_URL: 'http://127.0.0.1:9', BOITE_SHELL_DEBUG_PORT: DEBUG_PORT };
const changes = windows ? ownWindows : { BOITE_CORE_RESIDENT: '1', BOITE_SHELL_HIDDEN: '1' };
const place = installation(to, app.directory, app.data, { ...app.environment(), ...changes });
if (existsSync(place.program) || existsSync(app.data)) throw new Error('This machine has the app already');

interface Running { shell: Shell | null; shellPid: number; core: CoreEndpoint; version: string }
let failed = 0;
/** Whether the app of today has this core too, whose agents go on under the next one: else theirs are cut. */
let isSame = false;
/** The journal of the TypeScript core each time that no core ran. */
const journals: string[] = [];
let step = '';
const seconds = (since: number): string => `${((performance.now() - since) / 1000).toFixed(1)} s`;
const say = (mark: string, what: string, detail: string): void => console.log(`${mark.padEnd(6)} ${step} | ${what}: ${detail}`);

/** What could not be known here, and says nothing of the app. */
class Unknown extends Error {}

async function check(what: string, work: () => Promise<string>): Promise<void> {
  await work().then(detail => say('ok', what, detail), (error: Error) => {
    if (error instanceof Unknown) return say('note', what, error.message);
    failed += 1;
    say('FAILS', what, error.message);
  });
}

/** What holds the agents of a core, and may be no child of the core that runs. */
const HOLDS = /boite-(core|host).* (--keeper|host|echo)\b/;
/** The hosts seen on Windows, where a tree of processes begins at a pid that is known. */
const hosts = new Set<number>();
/** What Windows starts for each session, and the app never does: a machine of GitHub had them in the tree of the app. */
const OF_WINDOWS = /^(winlogon|fontdrvhost|dwm|LogonUI)\.exe$/i;

/** The processes of the app, by pid. */
async function family({ shellPid, core }: Running): Promise<Map<number, string>> {
  if (windows) {
    const trees = await Promise.all([shellPid, core.pid, ...hosts].map(pid => windowsProcessTree(pid)));
    const found = trees.flat().filter(({ Name }) => !OF_WINDOWS.test(Name));
    for (const { Name, ProcessId } of found) if (Name.startsWith('boite-host')) hosts.add(ProcessId);
    return new Map(found.map(one => [one.ProcessId, one.CommandLine ?? one.Name]));
  }
  const { rows } = processTree(await run(['ps', '-A', '-o', TREE_COLUMNS]), ({ pid, command }) => pid === shellPid || pid === core.pid || HOLDS.test(command));
  const commands = new Map(rows.map(({ pid, command }) => [pid, command]));
  // Where systemd has a group for the agents, the host keeps it with a `cat` of its own, for as long as it lives.
  for (const { pid, ppid, command } of rows) {
    const host = commands.get(ppid) ?? '';
    if (HOLDS.test(host) && /^(\S*\/)?cat$/.test(command)) commands.set(pid, `${host}: ${command}`);
  }
  return commands;
}

/** What the shells wrote under these names, a line each. */
function lines(...events: string[]): { message: string; data: Record<string, unknown> }[] {
  const log = join(app.data, 'logs', 'shell.0.ndjson');
  const all = existsSync(log) ? readFileSync(log, 'utf8').split('\n').filter(line => events.some(event => line.includes(`"${event}"`)) && line.endsWith('}')) : [];
  return all.map(line => JSON.parse(line) as { message: string; data: Record<string, unknown> });
}
const logged = (event: string): Record<string, unknown>[] => lines(event).map(({ data }) => data);

/** The shells that started here so far, by pid. */
const shells = (): number[] => logged('shell.start').map(({ pid }) => Number(pid));

async function answers(shell: Shell | null, before?: number): Promise<Running> {
  const core = await app.endpoint(shell, before);
  for (const deadline = Date.now() + 30_000; ;) {
    const health = await fetch(`http://127.0.0.1:${core.port}/health`).then(answer => answer.json(), () => null) as { pid: number; version: string } | null;
    if (health?.pid === core.pid) return { shell, shellPid: shell?.pid ?? shells().at(-1)!, core, version: health.version };
    if (Date.now() > deadline) throw new Error('The core published its address and does not answer');
    await Bun.sleep(50);
  }
}

/** One picture of the app: of the whole screen on Linux, of the page of the hidden window on Windows. */
async function picture(): Promise<Uint8Array> {
  if (!windows) return new Uint8Array(await new Response(Bun.spawn(['import', '-window', 'root', '-strip', 'png:-'], { stderr: 'ignore' }).stdout).arrayBuffer());
  const pages = await (await fetch(`http://127.0.0.1:${DEBUG_PORT}/json`, { signal: AbortSignal.timeout(1000) })).json() as { type: string; webSocketDebuggerUrl: string }[];
  const page = new WebSocket(pages.find(({ type }) => type === 'page')!.webSocketDebuggerUrl);
  const drawn = await new Promise<string>((found, lost) => {
    setTimeout(() => lost(new Error('no picture')), 3000);
    page.onopen = () => page.send(JSON.stringify({ id: 1, method: 'Page.captureScreenshot', params: { format: 'png' } }));
    page.onmessage = ({ data }) => found((JSON.parse(String(data)) as { result: { data: string } }).result.data);
  }).finally(() => page.close());
  return Buffer.from(drawn, 'base64');
}

/** What a person sees until the core answers and five seconds longer, for the first window takes three: a picture each time that it changed. */
function watch(): () => Promise<void> {
  const folder = values.captures, since = performance.now();
  if (folder === undefined || process.platform === 'darwin') return async () => undefined;
  mkdirSync(folder, { recursive: true });
  let until = Infinity;
  const watching = (async () => {
    let last = '';
    while (performance.now() < until) {
      const at = String(Math.round(performance.now() - since)).padStart(5, '0'), drawn = await picture().catch(() => new Uint8Array());
      const now = Bun.hash(drawn).toString();
      if (drawn.length > 0 && now !== last) await Bun.write(join(folder, `${step.replaceAll(' ', '-')}-${at}.png`), drawn);
      last = now;
      await Bun.sleep(200);
    }
  })();
  return () => { until = performance.now() + 5000; return watching; };
}

/** What `stop_for_update` asks: the turns are handed to the next core, and this one ends. */
async function handsOver({ core, shell, shellPid }: Running): Promise<void> {
  const ask = () => fetch(`http://127.0.0.1:${core.port}/shutdown-for-update?pid=${core.pid}`, { method: 'POST', headers: { authorization: `Bearer ${core.token}` } });
  let answer = await ask();
  while (answer.status === 409) { await Bun.sleep(250); answer = await ask(); }
  if (answer.status !== 202) throw new Error(`The core refuses the update: ${answer.status} ${await answer.text()}`);
  // Its shell would start another one, but for the lock that the updater holds.
  await closes({ shell, shellPid });
  for (const deadline = Date.now() + 60_000; isRunning(core.pid); await Bun.sleep(20)) {
    if (Date.now() > deadline) throw new Error('The core accepted the update and did not end');
  }
}

async function closes({ shell, shellPid }: Pick<Running, 'shell' | 'shellPid'>): Promise<void> {
  try { process.kill(shellPid, 'SIGKILL'); } catch { /* It has ended. */ }
  await shell?.exited;
}

/** No updater goes back to an older version: a person quits the app and installs that one. */
async function quits(before: Running): Promise<void> {
  await closes(before);
  await stopCore(before.core);
  if (isRunning(before.core.pid)) throw new Error('The core does not end');
}

async function update(before: Running, file: string): Promise<Running> {
  const asked = performance.now();
  await (file === from ? quits(before) : handsOver(before));
  journals.push(journal());
  const [ended, stopped] = [seconds(asked), performance.now()], known = shells().length;
  const seen = place.startsItself ? watch() : null;
  await place.update(file);
  const [replaced, started] = [seconds(stopped), performance.now()];
  const seenNow = seen ?? watch();
  const byItself = place.startsItself && await startedBy(known);
  const visible = shown && file === to ? { BOITE_SHELL_HIDDEN: undefined } : {};
  const shell = byItself ? null : app.launch(place.program, { ...changes, ...visible, BOITE_RESTARTED_AFTER_UPDATE: '1' });
  if (place.startsItself && !byItself) await check('the restart', async () => { throw new Error('The installer started no app: a person would have to, and it was started here for what follows'); });
  const now = await answers(shell, before.core.pid);
  say('ok', 'the time it took', `${seconds(asked)} without a core: it ended after ${ended}, the package was replaced in ${replaced}, ${now.version} answers ${seconds(started)} after that`);
  await seenNow();
  return now;
}

/** The installer said it is done: has it started the app? */
async function startedBy(known: number): Promise<boolean> {
  for (const deadline = Date.now() + app.seconds * 1000; Date.now() < deadline; await Bun.sleep(100)) {
    if (shells().length > known) return true;
  }
  return false;
}

/** The journal of the TypeScript core, to the byte. Whoever reads it may leave an empty file beside it. */
function journal(): string {
  const files = ['journal.db', 'journal.db-wal'].map(name => join(app.data, name)).filter(existsSync).map(file => readFileSync(file));
  return files.filter(({ length }) => length > 0).map(file => `${createHash('sha256').update(file).digest('hex').slice(0, 16)} (${file.length} bytes)`).join(' + ');
}

/** The form of the journal of the Rust core: a core refuses one that is above its own, and each release may raise it. */
function form(): number {
  const journal = new Database(join(app.data, 'boite.db'), { readonly: true });
  try { return journal.query<{ user_version: number }, []>('PRAGMA user_version').get()!.user_version; } finally { journal.close(); }
}

/** Whether it is still that process: Windows soon gives a number to another one. */
async function isStill([pid, command]: [number, string]): Promise<boolean> {
  return isRunning(pid) && (!windows || (await windowsProcessTree(pid)).some(one => one.ProcessId === pid && (one.CommandLine ?? one.Name) === command));
}

async function gone(old: Map<number, string>, wait = 10): Promise<string> {
  let left = [...old];
  for (const deadline = Date.now() + wait * 1000; ; await Bun.sleep(100)) {
    const still = await Promise.all(left.map(isStill));
    left = left.filter((_, index) => still[index]);
    if (left.length === 0 || Date.now() >= deadline) break;
  }
  if (left.length > 0) throw new Error(`of ${old.size} these are left after ${wait} seconds: ${left.map(([pid, command]) => `${pid} ${command.slice(0, 200)}`).join('; ')}`);
  return `none of the ${old.size} runs`;
}

/** Those that end with their core, and those that outlive it for its agents. */
function parted(old: Map<number, string>): Map<number, string>[] {
  return [new Map([...old].filter(([, command]) => !HOLDS.test(command))), new Map([...old].filter(([, command]) => HOLDS.test(command)))];
}

/** What the installer starts finds this in the environment of the user. */
async function environmentOfUser(set: boolean): Promise<void> {
  if (!windows) return;
  for (const [name, value] of Object.entries(ownWindows)) {
    await run(['reg', ...(set ? ['add', 'HKCU\\Environment', '/v', name, '/d', value, '/f'] : ['delete', 'HKCU\\Environment', '/v', name, '/f'])]);
  }
}

/** What the updater reads, in this order (`updater/release.rs`). */
const FEED = 'https://raw.githubusercontent.com/mtsu-dev/boite/refs/heads/desktop-feed-stable/latest.json', RELEASES = 'https://api.github.com/repos/mtsu-dev/boite/releases/latest';
const answersHere = (address: string): Promise<boolean> => fetch(address, { signal: AbortSignal.timeout(10_000) }).then(({ ok }) => ok, () => false);
/** Each time that the updater gave up: GitHub's rate limit alone has a time to wait with it. */
const refusals = () => lines('shell.update.failed', 'shell.update.limited').filter(({ data }) => 'phase' in data || 'waitSeconds' in data);

/** What the updater of the app that runs found. No release of a core whose journal the new one has left may be offered: one of the same core may. */
async function offered(currentVersion: string, known: number): Promise<string> {
  const began = Date.now(), fine = ['blocked', 'current', ...(isSame ? ['available'] : [])];
  // It asks GitHub several things in a row, each of which may take 45 seconds before it gives up.
  for (const deadline = Date.now() + 240_000; Date.now() < deadline; await Bun.sleep(200)) {
    const found = logged('shell.update.phase').findLast(data => data.currentVersion === currentVersion && data.phase !== 'checking');
    if (found && fine.includes(String(found.phase))) return `${String(found.phase)} ${String(found.version)}, after ${Math.round((Date.now() - began) / 1000)} s`;
    if (found) throw new Error(`It is ${String(found.phase)}: ${String(found.version)}`);
    // It asks again after six hours only.
    const refused = refusals().slice(known).at(-1);
    if (!refused) continue;
    // An updater that reads no feed never updates again: it is the app's fault, unless GitHub answers nobody here. Only
    // one that did not find the feed meets a rate limit that stops it.
    const answers = await answersHere(FEED) && ('waitSeconds' in refused.data || await answersHere(RELEASES));
    throw answers ? new Error(`${refused.message}, and GitHub answers this machine`) : new Unknown(`GitHub did not answer it: ${refused.message}`);
  }
  throw new Error(`It found no answer in four minutes: ${JSON.stringify(logged('shell.update.phase'))}`);
}

interface First { running: Running; work: ThreadId; alone: ThreadId; keeper: Map<number, string> }

async function theNewOne(life: Life, before: Running): Promise<First> {
  const door = join(app.directory, 'first'), alone = await life.busy(door, false), work = await life.busy(door), words = life.words;
  step = 'the new one over the one of today';
  const known = refusals().length;
  const [old, keeper] = parted(await family(before)), running = await update(before, to);
  await check('another core took over', async () => {
    if (!existsSync(join(app.data, 'boite.db'))) throw new Error('It has no journal of its own');
    if (running.version === before.version) throw new Error(`It is ${before.version} as before: the package replaced nothing, or the two have one version`);
    return `${(await family(running)).get(running.core.pid)}, version ${running.version} after ${before.version}`;
  });
  if (shown) await check(isSame ? 'its updater has an answer' : 'no release of the old core is offered to it', () => offered(running.version, known));
  else say('note', 'its updater', 'nobody asked it: a hidden window has none, and only Linux has a screen of its own here');
  await life.goesOn(check, running.core, words);
  writeFileSync(door, '');
  await check(`the turn that was ${isSame ? 'at work' : 'cut'}, and the prompt behind it`, () => life.settles(work));
  await check('a turn that had nothing behind it', () => life.takenUp(alone, !isSame));
  if (isSame) await check('the agents went on', async () => {
    if (life.began(door) !== 2) throw new Error(`The two began ${life.began(door)} times`);
    return 'each began once';
  });
  await check('the processes of before', () => gone(old!));
  return { running, work, alone, keeper: keeper! };
}

async function overItself(life: Life, { running: before, keeper }: First): Promise<Running> {
  const door = join(app.directory, 'second'), work = await life.busy(door), turn = await life.underWay(work);
  step = 'the new one over itself';
  const [old] = parted(await family(before)), running = await update(before, to);
  await life.goesOn(check, running.core, life.words);
  await check('the turn at work went on', async () => {
    const now = await life.underWay(work);
    if (now !== turn) throw new Error('It is another turn');
    if (life.began(door) !== 1) throw new Error(`Its agent did not live through it: it began ${life.began(door)} times`);
    return 'the same turn, and the same agent at work in it';
  });
  writeFileSync(door, '');
  await check('it ends, and the prompt behind it goes', () => life.settles(work));
  await check('the processes of before', () => gone(old!));
  // The host of a core of this kind is the next one's too. What it ran ends.
  const held = new Map([...keeper].filter(([, command]) => !isSame || !/boite-(core|host).* host\b/.test(command)));
  if (held.size > 0) await check('what held the agents of the old core, a minute after it', () => gone(held, 70));
  return running;
}

async function theOldOne(life: Life, before: Running, today: Life['words'], { work, alone }: First, version: string): Promise<Running> {
  step = 'the one of today again';
  const old = await family(before), running = await update(before, from);
  await check('the old core runs', async () => {
    if (running.version !== version) throw new Error(`It is ${running.version}`);
    if (isSame) return `${version}, on the journal of the new one`;
    if (new Set(journals).size !== 1) throw new Error(`Its journal was changed meanwhile: ${journals.join(', then ')}`);
    return `${version}, on the journal it left: ${journals[0]}`;
  });
  await life.goesOn(check, running.core, isSame ? life.words : today);
  await check(isSame ? 'the turns of before, each once' : 'the turn that was cut there, and the prompt behind it', () => life.settles(work));
  await check('a turn that had nothing behind it there', () => life.takenUp(alone, !isSame));
  await check('the processes of before', () => gone(old));
  return running;
}

let running: Running | undefined;
try {
  step = 'the one of today';
  await place.install(from);
  await environmentOfUser(true);
  const launched = performance.now();
  running = await answers(app.launch(place.program, changes));
  const { version } = running;
  isSame = existsSync(join(app.data, 'boite.db'));
  const reads = isSame ? form() : Infinity;
  say('ok', 'it is installed', `${version} answers after ${seconds(launched)}`);
  const life = await Life.begin(app.directory, running.core), today = life.words;
  const first = await theNewOne(life, running);
  running = await overItself(life, first);
  if (isSame && form() > reads) say('note', 'the way back', `there is none: the journal has form ${form()}, and ${version} reads up to ${reads}`);
  else running = await theOldOne(life, running, today, first, version);
} catch (error) {
  failed += 1;
  say('FAILS', 'the check itself', error instanceof Error ? error.stack ?? error.message : String(error));
} finally {
  if (failed > 0) console.log(await startupEvidence(running?.shellPid ?? 0, join(app.data, 'logs')));
  await environmentOfUser(false).catch(() => undefined);
  if (running?.shell === null) { try { process.kill(running.shellPid); } catch { /* It has ended. */ } }
  for (const error of await app.end(running?.core)) console.error(error);
}
console.log(failed === 0 ? 'Every check passed' : `${failed} checks failed`);
process.exit(failed === 0 ? 0 : 1);
