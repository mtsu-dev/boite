import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import type { NativeWindow, WindowCapture, WindowPixels } from '../src/platform/types.ts';
import { WindowCaptureError } from '../src/platform/window-pixels.ts';

/**
 * One PowerShell process compiles the fixture once and runs all three forms
 * on the same message loop. None takes focus (ShowWithoutActivation,
 * WS_EX_NOACTIVATE). The minimized form uses SW_SHOWMINNOACTIVE.
 */
const FORM = `
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public class BoiteTestWindow : Form {
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window, int command);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
  bool topMost;
  BoiteTestWindow(string title, Color color, int offset, bool topMost, bool minimized) {
    this.topMost = topMost;
    Text = title;
    BackColor = color;
    StartPosition = FormStartPosition.Manual;
    Location = new Point(offset, offset);
    Size = new Size(360, 260);
    Shown += delegate {
      if (minimized) ShowWindow(Handle, 7);
      Console.WriteLine("Shown: " + Text + ", hwnd=" + Handle + ", visible=" + IsWindowVisible(Handle) + ", minimized=" + IsIconic(Handle));
    };
  }
  public static void Run(string tag) {
    var red = new BoiteTestWindow(tag + "-red", Color.Red, 40, false, false);
    red.Shown += delegate {
      new BoiteTestWindow(tag + "-blue", Color.Blue, 60, true, false).Show();
      new BoiteTestWindow(tag + "-minimized", Color.Red, 80, false, true).Show();
    };
    Application.Run(red);
  }
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override CreateParams CreateParams {
    get {
      CreateParams parameters = base.CreateParams;
      parameters.ExStyle |= 0x08000000;
      if (topMost) parameters.ExStyle |= 0x8;
      return parameters;
    }
  }
}
`;

const STARTUP_MS = 60_000;
const DISCOVERY_MS = 30_000;

function openWindows(tag: string) {
  const script = [
    "$ErrorActionPreference = 'Stop'",
    '[Console]::WriteLine("Compiling the WinForms fixture (session " + [Diagnostics.Process]::GetCurrentProcess().SessionId + ")")',
    `Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'\n${FORM}\n'@`,
    '[Console]::WriteLine("Starting the WinForms message loop")',
    `[BoiteTestWindow]::Run('${tag}')`,
  ].join('\n');
  const encoded = Buffer.from(script, 'utf16le').toString('base64');
  const proc = Bun.spawn(['powershell.exe', '-NoProfile', '-NonInteractive', '-EncodedCommand', encoded], {
    stdout: 'pipe',
    stderr: 'pipe',
    windowsHide: true,
  });
  // Keep diagnostics available even if a compiler still holds a pipe open at teardown.
  const host = { proc, stdout: '', stderr: '' };
  async function collect(key: 'stdout' | 'stderr') {
    try {
      for await (const chunk of proc[key]) host[key] += Buffer.from(chunk).toString();
    } catch (error) {
      host[key] += String(error);
    }
  }
  void collect('stdout');
  void collect('stderr');
  return host;
}

/** Share of the sampled pixels close to the colour `[r, g, b]`. */
function share(pixels: WindowPixels, [r, g, b]: [number, number, number]): number {
  const count = pixels.width * pixels.height;
  const step = Math.max(1, Math.floor(count / 20_000));
  let matching = 0;
  let sampled = 0;
  for (let index = 0; index < count; index += step) {
    const at = index * 4;
    sampled += 1;
    if (Math.abs(pixels.bgra[at + 2]! - r) < 40 && Math.abs(pixels.bgra[at + 1]! - g) < 40 && Math.abs(pixels.bgra[at]! - b) < 40) matching += 1;
  }
  return matching / sampled;
}

async function failure(run: () => Promise<unknown>): Promise<WindowCaptureError> {
  try {
    await run();
  } catch (error) {
    if (error instanceof WindowCaptureError) return error;
    throw error;
  }
  throw new Error('expected a WindowCaptureError');
}

describe.skipIf(process.platform !== 'win32')('window capture on Windows', () => {
  const tag = `boite-capture-${process.pid}-${Date.now()}`;
  let host: ReturnType<typeof openWindows> | undefined;
  let capture: WindowCapture;
  let red: NativeWindow;
  let minimized: NativeWindow;

  async function closeWindows() {
    if (!host) return;
    if (host.proc.exitCode === null) host.proc.kill();
    await host.proc.exited;
  }

  async function findWindows(fixture: ReturnType<typeof openWindows>) {
    const { proc } = fixture;
    // Cold PowerShell and Add-Type can take longer than the window discovery budget.
    const startup = Date.now() + STARTUP_MS;
    while (!fixture.stdout.includes('Shown:') && proc.exitCode === null && Date.now() < startup) await Bun.sleep(100);
    const deadline = Date.now() + DISCOVERY_MS;
    const titles = [`${tag}-red`, `${tag}-blue`, `${tag}-minimized`];
    let missing = titles;
    while (fixture.stdout.includes('Shown:') && proc.exitCode === null && Date.now() < deadline) {
      const listed = await capture.list();
      const matches = titles.map(title => listed.find(
        window => window.pid === proc.pid && window.title === title && window.minimized === (title === `${tag}-minimized`),
      ));
      const [redWindow, blueWindow, minimizedWindow] = matches;
      if (redWindow && blueWindow && minimizedWindow) {
        red = redWindow;
        minimized = minimizedWindow;
        return;
      }
      missing = titles.filter((_, index) => matches[index] === undefined);
      await Bun.sleep(100);
    }
    const reason = proc.exitCode === null ? 'timed out' : `exited with code ${proc.exitCode}`;
    await closeWindows();
    throw new Error(`WinForms (pid ${proc.pid}) ${reason}, missing ${missing.join(', ')}; stdout: ${fixture.stdout.trim() || '(empty)'}; stderr: ${fixture.stderr.trim() || '(empty)'}`);
  }

  beforeAll(async () => {
    const { loadWindowCapture } = await import('../src/platform/windows/window-capture.ts');
    const loaded = await loadWindowCapture();
    if ('unavailable' in loaded) throw new Error(loaded.unavailable);
    capture = loaded;
    host = openWindows(tag);
    await findWindows(host);
  }, STARTUP_MS + DISCOVERY_MS + 15_000);

  afterAll(closeWindows);

  test('lists the window with its process and physical size', () => {
    expect(red.process.toLowerCase()).toBe('powershell.exe');
    expect(red.path.toLowerCase()).toEndWith('\\powershell.exe');
    expect(red.className).toStartWith('WindowsForms10.');
    expect(red.minimized).toBe(false);
    expect(red.width).toBeGreaterThan(200);
    expect(red.height).toBeGreaterThan(150);
  });

  test('captures a window hidden behind a topmost one, at the size list gave', async () => {
    const picture = await capture.capture(red.id);
    expect({ width: picture.width, height: picture.height }).toEqual({ width: red.width, height: red.height });
    expect(share(picture, [255, 0, 0])).toBeGreaterThan(0.6);
    expect(share(picture, [0, 0, 255])).toBeLessThan(0.05);
  });

  test('PrintWindow alone gives the same window at the same size', async () => {
    const { printWindow } = await import('../src/platform/windows/window-capture.ts');
    const picture = printWindow(red.id);
    expect(picture.via).toBe('printwindow');
    expect({ width: picture.width, height: picture.height }).toEqual({ width: red.width, height: red.height });
    expect(share(picture, [255, 0, 0])).toBeGreaterThan(0.6);
  });

  test('frames keep answering pictures of the window until closed', async () => {
    const frames = capture.frames(red.id);
    try {
      const first = await frames.next();
      const second = await frames.next();
      expect(share(first, [255, 0, 0])).toBeGreaterThan(0.6);
      expect({ width: second.width, height: second.height }).toEqual({ width: red.width, height: red.height });
    } finally {
      frames.close();
      frames.close();
    }
    expect((await failure(() => frames.next())).code).toBe('failed');
  });

  test('refuses a minimized window and a window that does not exist', async () => {
    expect((await failure(() => capture.capture(minimized.id))).code).toBe('minimized');
    expect((await failure(() => capture.frames(minimized.id).next())).code).toBe('minimized');
    expect((await failure(() => capture.capture('1'))).code).toBe('gone');
    expect((await failure(() => capture.capture('not-a-window'))).code).toBe('gone');
  });
});
