/**
 * What Boite puts on the screen of a Windows PC by itself: each window that shows and each change of the window in front
 * while the desktop app starts in the tray and its agents work, with the program that did it. There should be none: no
 * console that flashes, nothing that comes to the front. The last lines are the app and a console opened on purpose,
 * which prove that the watch sees them.
 *
 *   bun bench/shown-windows.ts <boite-shell.exe>
 */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { connect } from '../packages/core/src/client.ts';

const exe = process.argv[2];
if (!exe || process.platform !== 'win32') throw new Error('give the path of boite-shell.exe, on Windows');
const root = mkdtempSync(join(tmpdir(), 'boite-shown-'));
const [data, work] = [join(root, 'data'), join(root, 'work')];
mkdirSync(work, { recursive: true });

const WATCH = `
Add-Type -ReferencedAssemblies System.Windows.Forms @'
using System; using System.Diagnostics; using System.Runtime.InteropServices; using System.Text;
public static class Watch {
  delegate void Told(IntPtr hook, uint what, IntPtr w, int thing, int child, uint thread, uint time);
  [DllImport("user32")] static extern IntPtr SetWinEventHook(uint from, uint to, IntPtr mod, Told told, uint pid, uint tid, uint flags);
  [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr w, uint which);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint p);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder s, int n);
  static Told kept = Tell;
  static void Tell(IntPtr hook, uint what, IntPtr w, int thing, int child, uint thread, uint time) {
    if (thing != 0 || child != 0) return;
    IntPtr root = GetAncestor(w, 2);
    if (root != w && root != IntPtr.Zero) return;
    uint pid; GetWindowThreadProcessId(w, out pid);
    string name = "a program that is gone"; try { name = Process.GetProcessById((int)pid).ProcessName; } catch { }
    var kind = new StringBuilder(200); GetClassName(w, kind, 200);
    Console.Out.WriteLine((what == 3 ? "front" : "shown") + ": " + name + ", " + (kind.Length > 0 ? kind.ToString() : "already closed")); Console.Out.Flush();
  }
  public static void Run() {
    SetWinEventHook(3, 3, IntPtr.Zero, kept, 0, 0, 0); SetWinEventHook(0x8002, 0x8002, IntPtr.Zero, kept, 0, 0, 0);
    Console.Out.WriteLine("ready"); Console.Out.Flush(); System.Windows.Forms.Application.Run();
  }
}
'@
[Watch]::Run()`;
/** The window the keys go to, by its class: `Tauri Window` is the frame of Boite, `Chrome_...` the page in it. */
const KEYS = `
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Keys {
  [StructLayout(LayoutKind.Sequential)] struct Info { public int size, flags; public IntPtr active, focus, capture, menu, move, caret; public int l, t, r, b; }
  [DllImport("user32")] static extern bool GetGUIThreadInfo(uint thread, ref Info info);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder s, int n);
  public static string To() {
    var info = new Info(); info.size = Marshal.SizeOf(typeof(Info)); GetGUIThreadInfo(0, ref info);
    var kind = new StringBuilder(200); GetClassName(info.focus, kind, 200); return kind.Length > 0 ? kind.ToString() : "nobody";
  }
}
'@
[Keys]::To()`;
const script = join(root, 'watch.ps1');
writeFileSync(script, WATCH);
writeFileSync(join(root, 'keys.ps1'), KEYS);
const watch = Bun.spawn(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script], { stdout: 'pipe', stderr: 'inherit', windowsHide: true });
const seen: string[] = [];
const { promise: ready, resolve: begun } = Promise.withResolvers<void>();
void (async () => {
  let rest = '';
  for await (const piece of watch.stdout.pipeThrough(new TextDecoderStream())) {
    const lines = (rest + piece).split(/\r?\n/);
    rest = lines.pop()!;
    for (const line of lines) if (line === 'ready') begun(); else seen.push(line);
  }
})();

/** What showed since the last time, once it is quiet. */
async function tell(during: string): Promise<void> {
  await Bun.sleep(2_000);
  const lines = seen.splice(0);
  console.log(`| ${during} | ${lines.length === 0 ? 'nothing' : [...new Set(lines)].join('; ')} |`);
}

await ready;
seen.length = 0;
const git = (...args: string[]) => Bun.spawnSync(['git', '-c', 'user.name=a', '-c', 'user.email=a@b.c', ...args], { cwd: work, windowsHide: true });
git('init', '-q'); writeFileSync(join(work, 'a.txt'), 'a\n'); git('add', '.'); git('commit', '-qm', 'a');
console.log('| While | What showed |\n|---|---|');
await tell('nothing of Boite runs');
const env = { ...process.env, BOITE_DATA_DIR: data, BOITE_DRAFTS_DIR: join(root, 'drafts'), BOITE_ECHO: '1', BOITE_CORE_RESIDENT: '0' };
const shell = Bun.spawn([exe, '--autostart'], { env, stdout: 'ignore', stderr: 'ignore' });
try {
  const file = join(data, 'core.json');
  for (const end = Date.now() + 60_000; !existsSync(file);) {
    if (Date.now() > end) throw new Error('the app started no core');
    await Bun.sleep(100);
  }
  await Bun.sleep(5_000);
  await tell('the app starts in the tray');
  const { port, token } = JSON.parse(readFileSync(file, 'utf8')) as { port: number; token: string };
  const client = await connect(`http://127.0.0.1:${port}`, token);
  const call = client.call as unknown as (method: string, params: unknown) => Promise<any>;
  const project = await call('projects.add', { path: work });
  const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
  const thread = await call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
  await call('threads.subscribe', { threadId: thread.id });
  const answered = async (prompt: string): Promise<void> => {
    const { promise, resolve } = Promise.withResolvers<void>();
    const off = client.on('turn.finished', (event) => { if (event.threadId === thread.id) resolve(); });
    await call('turns.start', { threadId: thread.id, prompt });
    const ended = await Promise.race([promise.then(() => true), Bun.sleep(60_000)]);
    off();
    if (!ended) console.log(`| no end after a minute: ${prompt} | |`);
  };
  await answered('hello');
  await tell('an agent answers');
  await answered('/shell git status & cmd /c echo b> b.txt & powershell -NoProfile -Command "Get-Date"');
  await tell('an agent runs git, cmd and powershell');
  await answered('/shell powershell -NoProfile -Command "Start-Process notepad"');
  await tell('an agent opens a window of its own');
  for (let i = 0; i < 3; i++) await call('git.status', { threadId: thread.id });
  await tell('Boite reads the state of the project');
  await call('terminals.open', { threadId: thread.id, cols: 80, rows: 24 });
  await tell('a terminal opens in Boite');
  client.close();
  Bun.spawnSync([exe], { env });
  await tell('the person starts the app again, which shows it');
  const keys = Bun.spawnSync(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(root, 'keys.ps1')], { windowsHide: true });
  console.log(`| the person types there: the keys go to | ${keys.stdout.toString().trim()} |`);
  Bun.spawnSync(['powershell', '-NoProfile', '-Command', `Start-Process cmd '/c exit'`], { windowsHide: true });
  await tell('a console is opened on purpose');
} finally {
  Bun.spawnSync(['taskkill', '/T', '/F', '/PID', String(shell.pid)], { windowsHide: true });
  watch.kill();
  await Bun.sleep(1_000);
  try { rmSync(root, { recursive: true, force: true }); } catch { /* What is still leaving holds its files; the runner goes with it. */ }
}
