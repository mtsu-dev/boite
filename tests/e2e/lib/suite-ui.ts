import { afterAll, beforeAll } from 'bun:test';
import { freePort } from './cdp.ts';
import { startUi } from './ui.ts';

/** Transform the app once per file. Each case still launches a fresh browser profile. */
export function suiteUi() {
  const ui = { origin: '' };
  let server: Awaited<ReturnType<typeof startUi>>;
  beforeAll(async () => {
    const port = await freePort();
    server = await startUi(port);
    ui.origin = `http://127.0.0.1:${port}`;
  }, 60_000);
  afterAll(async () => { await server?.close(); }, 30_000);
  return ui;
}
