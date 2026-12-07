import { test, expect } from 'bun:test';
import { startBrowserSession } from './lib/browser-session.ts';

type Box = { x: number; y: number; width: number; height: number };

const executable = process.env.BOITE_E2E_SHELL_EXE;
/** What WebView2 draws the interface at beyond the window's scale, as a text size of 113 % does. */
const SCALE = 1.13;

/**
 * Where Windows put the pages of the shell `pid`: the visible WebView2 children
 * of its main window other than the interface's own, which fills the window,
 * and the agent pages waiting off screen. In the window's client pixels.
 */
async function nativePages(pid: number): Promise<Box[]> {
  const { dlopen, FFIType, ptr } = await import('bun:ffi');
  const user32 = dlopen('user32.dll', {
    FindWindowExW: { args: [FFIType.ptr, FFIType.ptr, FFIType.ptr, FFIType.ptr], returns: FFIType.ptr },
    GetWindowThreadProcessId: { args: [FFIType.ptr, FFIType.ptr], returns: FFIType.u32 },
    GetWindowTextW: { args: [FFIType.ptr, FFIType.ptr, FFIType.i32], returns: FFIType.i32 },
    GetWindowLongPtrW: { args: [FFIType.ptr, FFIType.i32], returns: FFIType.i64 },
    GetWindowRect: { args: [FFIType.ptr, FFIType.ptr], returns: FFIType.bool },
    GetClientRect: { args: [FFIType.ptr, FFIType.ptr], returns: FFIType.bool },
    MapWindowPoints: { args: [FFIType.ptr, FFIType.ptr, FFIType.ptr, FFIType.u32], returns: FFIType.i32 },
    SetThreadDpiAwarenessContext: { args: [FFIType.ptr], returns: FFIType.ptr },
  });
  // Physical pixels, whatever this process's own DPI awareness: per monitor v2.
  const previous = user32.symbols.SetThreadDpiAwarenessContext(-4 as unknown as never);
  try {
    const owner = new Uint32Array(1), text = new Uint16Array(256), rect = new Int32Array(4);
    let main = user32.symbols.FindWindowExW(null, null, null, null);
    while (main) {
      user32.symbols.GetWindowThreadProcessId(main, ptr(owner));
      const title = String.fromCharCode(...text.subarray(0, user32.symbols.GetWindowTextW(main, ptr(text), text.length)));
      if (owner[0] === pid && /^boite/i.test(title) && title !== 'Boite quotas') break;
      main = user32.symbols.FindWindowExW(null, main, null, null);
    }
    if (!main) throw new Error(`the shell (pid ${pid}) has no main window`);
    user32.symbols.GetClientRect(main, ptr(rect));
    const [width, height] = [rect[2]!, rect[3]!];
    const name = new Uint16Array(Array.from('WRY_WEBVIEW\0', c => c.charCodeAt(0)));
    const pages: Box[] = [];
    for (let child = user32.symbols.FindWindowExW(main, null, ptr(name), null); child; child = user32.symbols.FindWindowExW(main, child, ptr(name), null)) {
      // WS_VISIBLE
      if (!(Number(user32.symbols.GetWindowLongPtrW(child, -16)) & 0x10000000)) continue;
      user32.symbols.GetWindowRect(child, ptr(rect));
      user32.symbols.MapWindowPoints(null, main, ptr(rect), 2);
      const box = { x: rect[0]!, y: rect[1]!, width: rect[2]! - rect[0]!, height: rect[3]! - rect[1]! };
      if ((box.x === 0 && box.y === 0 && box.width === width && box.height === height) || box.x < -20_000) continue;
      pages.push(box);
    }
    return pages;
  } finally {
    user32.symbols.SetThreadDpiAwarenessContext(previous);
    user32.close();
  }
}

/**
 * The shell places a page in the window's logical pixels, from a slot the
 * interface measures in CSS pixels. WebView2 draws the interface at the
 * screen's scale times the text size times its zoom, while the window only has
 * the screen's: any other text size parts them. A zoom set on the interface's
 * webview behind the interface's back parts them the same way, through the
 * API, where a scale switch in WebView2's environment variables would be
 * ignored by an elevated host such as a CI runner.
 */
test.skipIf(process.platform !== 'win32' || !executable)('a page in the panel covers its slot exactly when WebView2 draws the interface at another scale than the window', async () => {
  const site = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('<!doctype html><title>Placement</title><body style="margin:0;background:#3c3">', { headers: { 'content-type': 'text/html;charset=utf-8' } }) });
  const session = await startBrowserSession(executable!);
  const { page, command } = session;
  try {
    for (let i = 0; i < 200 && !((await command({ kind: 'status' })).value as { hosted?: boolean }).hosted; i++) await Bun.sleep(100);
    const opened = await command({ kind: 'open', url: site.url.href });
    await command({ kind: 'show' }, opened.tabId);
    await page.waitFor(`document.querySelector('[data-testid=agent-browser-slot]')`, 20_000);
    const windowScale = await page.evaluate<number>(`window.__TAURI_INTERNALS__.invoke('plugin:window|scale_factor', { label: 'main' })`);
    // What the interface draws at with no zoom: the window's scale, times the text size.
    const base = await page.evaluate<number>('devicePixelRatio');
    await page.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:webview|set_webview_zoom', { label: window.__TAURI_INTERNALS__.metadata.currentWebview.label, value: ${SCALE} })`);
    await page.waitFor(`Math.abs(devicePixelRatio - ${base * SCALE}) < 0.001`);
    const ratio = await page.evaluate<number>('devicePixelRatio');
    // The premise: the interface and the window do not share a scale, and the
    // interface's own zoom never moved from 100 %.
    expect(ratio).toBeCloseTo(base * SCALE, 3);
    expect(Math.abs(ratio / windowScale - 1)).toBeGreaterThan(0.05);
    expect(await page.evaluate<string | null>(`localStorage.getItem('boite.zoom')`)).toBeNull();
    const placed = async (label: string) => {
      let seen = '';
      for (const deadline = Date.now() + 10_000; Date.now() < deadline; await Bun.sleep(100)) {
        const slot = await page.evaluate<Box>(`(() => { const r = document.querySelector('[data-testid=agent-browser-slot]').getBoundingClientRect(), k = devicePixelRatio; return { x: Math.round(r.x * k), y: Math.round(r.y * k), width: Math.round(r.width * k), height: Math.round(r.height * k) }; })()`);
        const pages = await nativePages(session.shellPid);
        seen = `slot ${JSON.stringify(slot)}, pages ${JSON.stringify(pages)}`;
        if (pages.length === 1 && (['x', 'y', 'width', 'height'] as const).every(side => Math.abs(pages[0]![side] - slot[side]) <= 2)) return;
      }
      throw new Error(`${label}, the page is not over its slot, in the window's pixels: ${seen}`);
    };
    await placed(`With the interface drawn at ${SCALE} times the window's scale`);
    console.log('The page covers its slot when the interface draws at another scale than the window');
    // The interface's own zoom takes the webview back, a rung up, then to 100 %.
    const key = async (type: 'rawKeyDown' | 'keyUp', key: string, code: string, vk: number) => page.send('Input.dispatchKeyEvent', { type, modifiers: 2, key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
    await key('rawKeyDown', '=', 'Equal', 187); await key('keyUp', '=', 'Equal', 187);
    await page.waitFor(`Math.abs(devicePixelRatio - ${base * 1.1}) < 0.001`);
    await placed('At the interface zoom of 110 %');
    await key('rawKeyDown', '0', 'Digit0', 48); await key('keyUp', '0', 'Digit0', 48);
    await page.waitFor(`Math.abs(devicePixelRatio - ${base}) < 0.001`);
    await placed('Back at the interface zoom of 100 %');
    console.log('and at the rungs of the interface zoom');
  } finally { await session.close(); site.stop(true); }
}, 120_000);
