/** The page of an installed shell, driven from outside: WebView2 by its debugging port, WebKitGTK by its WebDriver. */
import { BrowserPage, freePort } from '../../tests/e2e/lib/cdp.ts';
import type { InstalledApp, Shell } from './installed-app.ts';

export interface Page {
  /** Another window of the same app, by a part of its address. */
  other?(address: string): Promise<Page>;
  evaluate<T>(expression: string): Promise<T>;
  picture(): Promise<Uint8Array>;
  close(): Promise<void>;
}

/** Starts the shell so that its page can be driven. On macOS nothing drives the page of a release. */
export async function launch(app: InstalledApp, program: string, changes: Record<string, string | undefined>): Promise<{ shell: Shell; page: Promise<Page> | null }> {
  const port = await freePort();
  if (process.platform === 'win32') {
    const shell = app.launch(program, { BOITE_SHELL_DEBUG_PORT: String(port),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-allow-origins=* --mute-audio --use-angle=d3d11 --lang=en-US --accept-lang=en-US --disable-background-timer-throttling --disable-backgrounding-occluded-windows --disable-renderer-backgrounding`, ...changes });
    return { shell, page: windowsPage(port) };
  }
  if (process.platform === 'darwin') return { shell: app.launch(program, changes), page: null };
  const driver = app.launch(['WebKitWebDriver', '--host=127.0.0.1', `--port=${port}`], { TAURI_AUTOMATION: 'true', TAURI_WEBVIEW_AUTOMATION: 'true', ...changes });
  return { shell: driver, page: linuxPage(port, program) };
}

async function windowsPage(port: number, address = ''): Promise<Page> {
  const page = await BrowserPage.attach(port, address);
  return {
    other: address => windowsPage(port, address),
    evaluate: expression => page.evaluate(expression),
    async picture() { return Buffer.from((await page.send('Page.captureScreenshot', { format: 'png' }) as { data: string }).data, 'base64'); },
    close: () => page.close(),
  };
}

async function linuxPage(port: number, program: string): Promise<Page> {
  const ask = async (method: string, path: string, body?: unknown): Promise<unknown> => {
    const answer = await fetch(`http://127.0.0.1:${port}${path}`, { method, body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(90_000) });
    const { value } = await answer.json() as { value: { message?: string } | null };
    if (!answer.ok) throw new Error(value?.message || `The driver answers ${answer.status} to ${method} ${path}`);
    return value;
  };
  for (const deadline = Date.now() + 10_000; ; await Bun.sleep(50)) {
    if (await ask('GET', '/status').then(() => true, () => false)) break;
    if (Date.now() > deadline) throw new Error('The driver of WebKitGTK does not answer');
  }
  const { sessionId } = await ask('POST', '/session', { capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: program, args: [] } } } }) as { sessionId: string };
  const session = `/session/${sessionId}`;
  await ask('POST', `${session}/timeouts`, { script: 60_000 });
  return {
    async evaluate<T>(expression: string): Promise<T> {
      const script = `const done = arguments[arguments.length - 1];
        (async () => (${expression}))().then(value => done({ value: value ?? null }), error => done({ error: String(error?.message ?? (typeof error === 'object' ? JSON.stringify(error) : error)) }));`;
      const { value, error } = await ask('POST', `${session}/execute/async`, { script, args: [] }) as { value: T; error?: string };
      if (error !== undefined) throw new Error(error);
      return value;
    },
    // The driver takes a minute and more for a page of which nothing changes.
    async picture() { return new Uint8Array(await new Response(Bun.spawn(['import', '-window', 'root', 'png:-'], { stdout: 'pipe', stderr: 'ignore' }).stdout).arrayBuffer()); },
    async close() { await ask('DELETE', session).catch(() => undefined); },
  };
}
