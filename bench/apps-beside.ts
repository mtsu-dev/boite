/**
 * Desktop apps beside each other, on the same life of 300 conversations: how long from the start to the picture that
 * stays, then what the app holds and spends while nothing happens. The core and what it starts are left out: all have it.
 *
 *   bun bench/apps-beside.ts today=<boite-shell> native=<boite-shell> [--runs 5] [--seconds 20] [--shots <folder>]
 *
 * It opens windows on the screen it runs on, so it belongs on a runner. On Linux, under `xvfb-run -s '-fbdir <folder>'`
 * with `BENCH_SCREEN=<folder>/Xvfb_screen0`.
 */
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { connect } from '../packages/core/src/client.ts';
import { InstalledApp, stopCore } from '../scripts/ci/installed-app.ts';
import { costs, processes, woke, type Known } from './lib/at-rest.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true, options: { runs: { type: 'string', default: '5' }, seconds: { type: 'string', default: '20' }, shots: { type: 'string' } },
});
const [RUNS, SECONDS] = [Number(options.runs), Number(options.seconds)];
const WINDOWS = process.platform === 'win32';
const SCREEN = process.env.BENCH_SCREEN;
if (positionals.length === 0 || process.platform === 'darwin' || (!WINDOWS && !SCREEN)) throw new Error('give name=<path of boite-shell>, on Windows or with BENCH_SCREEN on Linux');
if (options.shots) mkdirSync(options.shots, { recursive: true });

/** How alike a picture is to the last one, from 0 to 1, and when it was taken. */
interface Seen { at: number; alike: number }
interface Eye { stop(shot?: string): Promise<Seen[]> }

const LOOK = `
Add-Type -ReferencedAssemblies System.Drawing,System.Windows.Forms @'
using System; using System.Collections.Generic; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices; using System.Threading;
public static class Eye {
  public static void Run() {
    var all = System.Windows.Forms.Screen.PrimaryScreen.Bounds; var seen = new List<int[]>(); var when = new List<double>();
    string shot = null; var asked = new Thread(() => { shot = Console.In.ReadLine() ?? ""; }); asked.IsBackground = true; asked.Start();
    var bitmap = new Bitmap(all.Width, all.Height, PixelFormat.Format32bppRgb);
    Console.Out.WriteLine("ready"); Console.Out.Flush();
    while (true) {
      bool last = shot != null;
      using (var g = Graphics.FromImage(bitmap)) g.CopyFromScreen(0, 0, 0, 0, all.Size);
      when.Add((DateTime.UtcNow - new DateTime(1970, 1, 1)).TotalMilliseconds);
      var bits = bitmap.LockBits(all, ImageLockMode.ReadOnly, PixelFormat.Format32bppRgb);
      var whole = new int[all.Width * all.Height]; Marshal.Copy(bits.Scan0, whole, 0, whole.Length); bitmap.UnlockBits(bits);
      var some = new int[whole.Length / 7]; for (int i = 0; i < some.Length; i++) some[i] = whole[i * 7];
      seen.Add(some);
      if (last) break;
      Thread.Sleep(15);
    }
    if (shot != "") bitmap.Save(shot, ImageFormat.Png);
    var end = seen[seen.Count - 1];
    for (int n = 0; n < seen.Count; n++) {
      int same = 0; for (int i = 0; i < end.Length; i++) if (seen[n][i] == end[i]) same++;
      Console.Out.WriteLine(string.Format(System.Globalization.CultureInfo.InvariantCulture, "{0} {1}", when[n], (double)same / end.Length));
    }
  }
}
'@
[Eye]::Run()`;

async function eyeOfWindows(): Promise<Eye> {
  const run = Bun.spawn(['powershell', '-NoProfile', '-NonInteractive', '-Command', LOOK], { windowsHide: true, stdin: 'pipe', stdout: 'pipe', stderr: 'inherit' });
  const reader = run.stdout.getReader();
  const text = new TextDecoder();
  let said = '';
  while (!said.includes('ready')) {
    const { value, done } = await reader.read();
    if (done) throw new Error('the eye ended');
    said += text.decode(value, { stream: true });
  }
  return { async stop(shot) {
    run.stdin.write(`${shot ? resolve(shot) : ''}\n`);
    await run.stdin.end();
    for (;;) { const { value, done } = await reader.read(); if (done) break; said += text.decode(value, { stream: true }); }
    return said.split('\n').slice(1).filter((line) => line.trim() !== '').map((line) => { const [at, alike] = line.trim().split(' ').map(Number); return { at: at!, alike: alike! }; });
  } };
}

/** Xvfb leaves its screen in a file, as a dump of a window: a head, then the points. */
function eyeOfLinux(screen: string): Eye {
  const seen: { at: number; some: Uint32Array }[] = [];
  const look = (): void => {
    const whole = readFileSync(screen);
    const start = whole.readUInt32BE(0) + 12 * whole.readUInt32BE(76);
    const some = new Uint32Array(Math.floor((whole.length - start) / 28));
    for (let i = 0; i < some.length; i++) some[i] = whole.readUInt32LE(start + i * 28);
    seen.push({ at: Date.now(), some });
  };
  const timer = setInterval(look, 20);
  return { async stop(shot) {
    clearInterval(timer);
    look();
    if (shot) { copyFileSync(screen, `${shot}.xwd`); Bun.spawnSync(['convert', `xwd:${shot}.xwd`, shot]); Bun.spawnSync(['rm', `${shot}.xwd`]); }
    const end = seen.at(-1)!.some;
    return seen.map(({ at, some }) => { let same = 0; for (let i = 0; i < end.length; i++) if (some[i] === end[i]) same++; return { at, alike: same / end.length }; });
  } };
}

/** The app and all it started, without the core, which may have a program of its own above it. */
async function own(shell: number, core: number): Promise<Known[]> {
  const all = await processes();
  const isCore = (one: Known): boolean => one.pid === core || /[\\/]boite(-core)?(\.exe)?"?( |$)/.test(one.command);
  const found = all.filter((one) => one.pid === shell);
  for (const { pid } of found) found.push(...all.filter((one) => one.parent === pid && !isCore(one) && !found.includes(one)));
  return found;
}

interface Taken { shows: number; stays: number; memory: number; mapped: number; processes: number; cpu: number; wakes: number }

class Beside {
  readonly #app = new InstalledApp();
  readonly taken: Taken[] = [];

  constructor(readonly name: string, readonly exe: string) {}

  async lives(): Promise<void> {
    const shell = this.#app.launch(this.exe);
    const core = await this.#app.endpoint(shell);
    const client = await connect(`ws://127.0.0.1:${core.port}/rpc`, core.token);
    const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo');
    if (!account) throw new Error('this app has no test agent');
    for (const place of ['bikes', 'kitchen', 'garden']) {
      const path = join(this.#app.directory, place);
      mkdirSync(path);
      const project = await client.call('projects.add', { path });
      for (let nth = 0; nth < 100; nth++) await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: `What to do about ${place}, ${nth}` });
    }
    client.close();
    await this.#ends(shell, core);
  }

  async #ends(shell: ReturnType<InstalledApp['launch']>, core: Awaited<ReturnType<InstalledApp['endpoint']>>): Promise<void> {
    await stopCore(core);
    if (WINDOWS) Bun.spawnSync(['taskkill', '/T', '/F', '/PID', String(shell.pid)], { windowsHide: true });
    else try { process.kill(-shell.pid, 'SIGKILL'); } catch { /* It ended with its core. */ }
    await shell.exited;
    await Bun.sleep(1500);
  }

  async run(nth: number): Promise<void> {
    const eye = WINDOWS ? await eyeOfWindows() : eyeOfLinux(SCREEN!);
    await Bun.sleep(300);
    const start = Date.now();
    const shell = this.#app.launch(this.exe, { BOITE_SHELL_HIDDEN: undefined });
    const core = await this.#app.endpoint(shell);
    await Bun.sleep(Math.max(0, start + 12_000 - Date.now()));
    const seen = await eye.stop(options.shots && nth === RUNS ? join(options.shots, `${this.name}.png`) : undefined);
    // What the screen had before the app, and the picture that stays but for a caret or a clock.
    const before = seen.findLast((one) => one.at <= start) ?? seen[0]!;
    const shows = seen.find((one) => one.at > start && Math.abs(one.alike - before.alike) > 0.02);
    const last = seen.findLastIndex((one) => one.alike < 0.995);
    const stays = seen[last + 1];
    if (!shows || !stays || last < 0) throw new Error(`${this.name} showed nothing`);

    const all = await own(shell.pid, core.pid);
    if (nth === 0) console.log(`${this.name} is ${all.map((one) => one.command.slice(0, 120)).join('\n  and ')}`);
    const pids = all.map((one) => one.pid);
    const [first, from] = [await costs(pids), performance.now()];
    await Bun.sleep(SECONDS * 1000);
    const [then, to] = [await costs(pids), performance.now()];
    const sum = (of: (pid: number) => number): number => [...then.keys()].filter((pid) => first.has(pid)).reduce((all, pid) => all + of(pid), 0);
    const each = 1000 / (to - from);
    const taken: Taken = {
      shows: shows.at - start, stays: stays.at - start,
      memory: sum((pid) => then.get(pid)!.own) / 1e6, mapped: sum((pid) => then.get(pid)!.mapped) / 1e6, processes: then.size,
      cpu: sum((pid) => then.get(pid)!.cpuMs - first.get(pid)!.cpuMs) * each, wakes: sum((pid) => woke(first.get(pid)!, then.get(pid)!)) * each,
    };
    console.log(`${this.name} ${nth}: ${JSON.stringify(taken, (_, value: unknown) => (typeof value === 'number' ? Math.round(value * 10) / 10 : value))}`);
    if (nth > 0) this.taken.push(taken);
    await this.#ends(shell, core);
  }

  async ends(): Promise<void> { await this.#app.end(); }
}

const apps = positionals.map((one) => { const at = one.indexOf('='); return new Beside(one.slice(0, at), resolve(one.slice(at + 1))); });
const middle = (all: number[]): number => all.toSorted((a, b) => a - b)[Math.floor(all.length / 2)]!;
try {
  for (const app of apps) await app.lives();
  // The first start of each is not counted: it makes the folders of the app.
  for (let nth = 0; nth <= RUNS; nth++) for (const app of apps) await app.run(nth);
  const lines = [`| Median of ${RUNS} | ${apps.map((app) => app.name).join(' | ')} |`, `|---|${apps.map(() => '--:|').join('')}`];
  const line = (what: string, of: (one: Taken) => number, unit: string): void => { lines.push(`| ${what} | ${apps.map((app) => `${middle(app.taken.map(of)).toFixed(0)}${unit}`).join(' | ')} |`); };
  line('First change on the screen', (one) => one.shows, ' ms');
  line('The picture that stays', (one) => one.stays, ' ms');
  line('Memory of its own at rest', (one) => one.memory, ' MB');
  line('Memory with what it shares', (one) => one.mapped, ' MB');
  line('Processes', (one) => one.processes, '');
  line('Processor at rest, a second', (one) => one.cpu, ' ms');
  line('Wake-ups at rest, a second', (one) => one.wakes, '');
  console.log(lines.join('\n'));
  if (options.shots) writeFileSync(join(options.shots, 'apps-beside.md'), `${lines.join('\n')}\n`);
} finally {
  for (const app of apps) await app.ends();
}
