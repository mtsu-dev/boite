/**
 * What the Windows desktop app costs the PC when nobody can see it: processor time and wake-ups of the shell, of the
 * core and of each process of its WebView2, with the window in front, beside another, behind a program that takes the
 * whole screen as a game does, minimised, and on a locked session; first with nothing at work, then with an answer that
 * streams in the open conversation.
 *
 *   bun bench/shell-at-rest.ts <boite-shell.exe> [--seconds 10] [--runs 5] [--only covered,minimised] [--shots <folder>]
 *
 * It opens a window on the screen it runs on, so it belongs on a runner. The shell must take `BOITE_SHELL_DEBUG_PORT`
 * with a window that shows, which a released one does not.
 */
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { connect } from '../packages/core/src/client.ts';
import { BrowserPage, freePort } from '../tests/e2e/lib/cdp.ts';
import { costs, processes, woke, type Known } from './lib/at-rest.ts';

const { values: options, positionals: [exe] } = parseArgs({
  allowPositionals: true, options: { seconds: { type: 'string', default: '10' }, runs: { type: 'string', default: '5' }, only: { type: 'string' }, shots: { type: 'string' } },
});
if (!exe || process.platform !== 'win32') throw new Error('give the path of boite-shell.exe, on Windows');
const [SECONDS, RUNS] = [Number(options.seconds), Number(options.runs)];
const root = mkdtempSync(join(tmpdir(), 'boite-shell-rest-'));
const data = join(root, 'data');
mkdirSync(join(root, 'work'), { recursive: true });

/** Moves the window, as the person's hand and other programs would. */
const HAND = `
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Hand {
  public delegate bool Each(IntPtr w, IntPtr l);
  [DllImport("user32")] public static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr w, out uint p);
  [DllImport("user32")] public static extern int GetWindowTextLength(IntPtr w);
  [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32")] public static extern bool ShowWindow(IntPtr w, int how);
  [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  public static IntPtr Of(uint pid) {
    IntPtr found = IntPtr.Zero; long most = 0;
    EnumWindows((w, l) => { uint p; GetWindowThreadProcessId(w, out p); int n = GetWindowTextLength(w); if (p == pid && n > most && (IsWindowVisible(w))) { found = w; most = n; } return true; }, IntPtr.Zero);
    return found;
  }
  // Windows gives the front to who had the last key.
  // An Alt that is let go of alone opens the menu of the window in front, which then does nothing else: a key that means
  // nothing goes with it.
  public static bool Front(IntPtr w) {
    if (GetForegroundWindow() == w) return true;
    foreach (byte key in new byte[] { 0x12, 0xE8 }) keybd_event(key, 0, 0, UIntPtr.Zero);
    foreach (byte key in new byte[] { 0xE8, 0x12 }) keybd_event(key, 0, 2, UIntPtr.Zero);
    return SetForegroundWindow(w);
  }
}
'@
`;
/** Another program: a small window, or one over the whole screen that draws sixty times a second. */
const OTHER = (whole: boolean): string => `${HAND}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = 'other'; $form.StartPosition = 'Manual'; $form.ShowInTaskbar = $true
${whole ? `$form.FormBorderStyle = 'None'; $form.TopMost = $true; $form.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds` : `$form.SetBounds(0, 0, 220, 160)`}
$timer = New-Object System.Windows.Forms.Timer; $timer.Interval = 16; $hue = 0
$timer.add_Tick({ $script:hue = ($script:hue + 1) % 256; $form.BackColor = [System.Drawing.Color]::FromArgb($script:hue, 40, 90) }); $timer.Start()
$form.add_Shown({ $form.Activate(); [void][Hand]::Front($form.Handle); [Console]::Out.WriteLine('ready'); [Console]::Out.Flush() })
[System.Windows.Forms.Application]::Run($form)`;

function hand(script: string): string {
  const run = Bun.spawnSync(['powershell', '-NoProfile', '-NonInteractive', '-Command', HAND + script], { windowsHide: true });
  if (run.exitCode !== 0) throw new Error(run.stderr.toString());
  return run.stdout.toString().trim();
}

let other: ReturnType<typeof Bun.spawn> | undefined;
async function open(whole: boolean): Promise<void> {
  const file = join(root, `other-${whole}.ps1`);
  writeFileSync(file, OTHER(whole));
  other = Bun.spawn(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', file], { stdout: 'pipe', stderr: 'inherit' });
  const reader = (other.stdout as ReadableStream<Uint8Array>).getReader();
  for (let said = ''; !said.includes('ready');) {
    const { value, done } = await reader.read();
    if (done) throw new Error('the other window did not open');
    said += new TextDecoder().decode(value);
  }
}

const port = await freePort();
const env = { ...process.env, BOITE_DATA_DIR: data, BOITE_DRAFTS_DIR: join(root, 'drafts'), BOITE_ECHO: '1', BOITE_CORE_RESIDENT: '0', BOITE_SHELL_DEBUG_PORT: String(port) };
const shell = Bun.spawn([exe], { env, stdout: 'ignore', stderr: 'ignore' });
let page: BrowserPage | undefined;

const back = (): string => hand(`$w = [Hand]::Of(${shell.pid}); [void][Hand]::ShowWindow($w, 9); [Hand]::Front($w)`);
const STATES: Record<string, { enter: () => Promise<unknown>; leave: () => unknown }> = {
  front: { enter: async () => back(), leave: () => {} },
  beside: { enter: () => open(false), leave: () => other?.kill() },
  covered: { enter: () => open(true), leave: () => other?.kill() },
  minimised: { enter: async () => hand(`[Hand]::ShowWindow([Hand]::Of(${shell.pid}), 6)`), leave: () => {} },
  locked: { enter: async () => hand(`rundll32.exe user32.dll,LockWorkStation; Start-Sleep 2; Write-Output ([Hand]::GetForegroundWindow())`), leave: () => {} },
};
const wanted = options.only?.split(',') ?? ['front', 'beside', 'covered', 'minimised'];

const kind = ({ pid, command }: Known): string => pid === shell.pid ? 'shell'
  : /msedgewebview2/i.test(command) ? `page ${/--type=([\w-]+)/.exec(command)?.[1] ?? 'browser'}`
  : / host /.test(command) ? 'host' : / echo/.test(command) ? 'agent' : / core/.test(command) ? 'core' : 'other';

const median = (values: number[]): number => values.toSorted((a, b) => a - b)[values.length >> 1]!;
const both = (values: number[]): string => `${median(values).toFixed(0)} [${Math.max(...values).toFixed(0)}]`;

/** What the page says of itself, and how many frames it draws in a second. */
const FACTS = `new Promise((done) => { let frames = 0, on = true; const next = () => { frames++; if (on) requestAnimationFrame(next); }; requestAnimationFrame(next); setTimeout(() => { on = false; done((document.hidden ? 'hidden' : 'shown') + ', ' + (document.documentElement.hasAttribute('data-at-rest') ? 'at rest' : 'awake') + ', ' + frames + ' frames in a second'); }, 1000); })`;
const SHOT = (file: string): string => `Add-Type -AssemblyName System.Drawing, System.Windows.Forms; $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height; $g = [System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save('${file}')`;

async function measure(work: string): Promise<void> {
  for (const name of wanted) {
    await STATES[name]!.enter();
    await Bun.sleep(3_000);
    const all = await processes();
    const family = new Map<number, string>();
    for (let next = all.filter((one) => one.pid === shell.pid); next.length > 0; next = all.filter((one) => next.some((above) => above.pid === one.parent) && !family.has(one.pid))) next.forEach((one) => family.set(one.pid, kind(one)));
    const runs = new Map<string, { cpu: number[]; wakes: number[] }>();
    let [before, at] = [await costs([...family.keys()]), performance.now()];
    for (let run = 0; run < RUNS; run++) {
      await Bun.sleep(SECONDS * 1000);
      const [after, now] = [await costs([...family.keys()]), performance.now()];
      const sums = new Map<string, [number, number]>();
      for (const [pid, role] of family) {
        const [a, b] = [before.get(pid), after.get(pid)];
        if (!a || !b) continue;
        const sum = sums.get(role) ?? [0, 0];
        sums.set(role, [sum[0] + b.cpuMs - a.cpuMs, sum[1] + woke(a, b)]);
      }
      let [cpu, wakes] = [0, 0];
      const seconds = (now - at) / 1000;
      for (const [role, sum] of [...sums, ['all', [...sums.values()].reduce((all, one) => [all[0] + one[0], all[1] + one[1]], [0, 0])] as const]) {
        const kept = runs.get(role) ?? { cpu: [], wakes: [] };
        [cpu, wakes] = sum;
        kept.cpu.push(cpu / seconds); kept.wakes.push(wakes / seconds);
        runs.set(role, kept);
      }
      [before, at] = [after, now];
    }
    if (options.shots && name !== 'locked') hand(SHOT(join(options.shots, `${work}-${name}.png`)));
    const facts = await page!.evaluate<string>(FACTS, 15_000).catch((error: Error) => `no answer: ${error.message.slice(0, 40)}`);
    for (const [role, { cpu, wakes }] of [...runs].toSorted(([a], [b]) => a.localeCompare(b))) console.log(`| ${work} | ${name} | ${role} | ${both(cpu)} | ${both(wakes)} | ${role === 'all' ? facts : ''} |`);
    STATES[name]!.leave();
    await Bun.sleep(500);
    back();
    await Bun.sleep(1_500);
  }
}

try {
  page = await BrowserPage.attach(port);
  await page.waitFor(`document.querySelector('.app.ready') && document.querySelector('[data-testid=status-connection][data-state=ready]')`, 60_000);
  const { port: at, token } = JSON.parse(readFileSync(join(data, 'core.json'), 'utf8')) as { port: number; token: string };
  const client = await connect(`http://127.0.0.1:${at}`, token);
  const call = client.call as unknown as (method: string, params: unknown) => Promise<any>;
  const project = await call('projects.add', { path: join(root, 'work') });
  const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
  const thread = await call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
  await call('turns.start', { threadId: thread.id, prompt: 'hello' });
  await page.waitFor(`document.querySelector('[data-testid=thread-row]')`);
  await page.evaluate(`document.querySelector('[data-testid=thread-row]').click()`);
  await page.waitFor(`document.querySelector('[data-testid=message]')`);
  console.log(`windows, ${RUNS} windows of ${SECONDS} s, median [worst], a second`);
  console.log('| Work | Window | Process | CPU ms | Wakes | The page |\n|---|---|---|---:|---:|---|');
  await measure('nothing');
  await call('turns.start', { threadId: thread.id, prompt: `/slow 25\n${'Streaming bench paragraph with enough words to wrap across the column.\n\n'.repeat(4000)}` });
  await Bun.sleep(1_000);
  await measure('streaming');
  client.close();
} finally {
  if (options.shots && existsSync(join(data, 'logs'))) cpSync(join(data, 'logs'), join(options.shots, 'logs'), { recursive: true });
  other?.kill();
  await page?.close().catch(() => undefined);
  Bun.spawnSync(['taskkill', '/T', '/F', '/PID', String(shell.pid)], { windowsHide: true });
  await Bun.sleep(1_000);
  try { rmSync(root, { recursive: true, force: true }); } catch { /* A browser that is still leaving holds its profile; the runner goes with it. */ }
}
