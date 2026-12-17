/*
 * `boite desktop point` against a real Dexter-1 server (docs/internals/desktop.md#dexter-pointer).
 * Opt-in: BOITE_E2E_DEXTER=1 with BOITE_DEXTER_URL (ws:// or wss://) and
 * BOITE_DEXTER_KEY, on Linux with Xvfb, openbox and xmessage installed. It
 * starts a private desktop with an xmessage window, asks the server to click
 * its button and checks the window went away. The key is read from the
 * environment, saved in the test's own data folder and never printed.
 */
import { describe, expect, test } from 'bun:test';
import { echoThread, startTestCore } from './harness.ts';

const live = process.env['BOITE_E2E_DEXTER'] === '1' && process.platform === 'linux';
describe.skipIf(!live)('Dexter pointer, live', () => {
  test('clicks the button of an xmessage window on the private desktop', async () => {
    const url = process.env['BOITE_DEXTER_URL'];
    const key = process.env['BOITE_DEXTER_KEY'] ?? null;
    if (!url) throw new Error('BOITE_DEXTER_URL: expected the ws:// or wss:// address of the Dexter server');
    const harness = await startTestCore({ settings: { dexterPointer: true, dexterPointerUrl: url } });
    try {
      const owner = await harness.connect();
      const { threadId } = await echoThread(harness, owner);
      if (key) expect(await owner.call('desktop.pointerKey', { key })).toEqual({ keySaved: true });
      const { app } = await owner.call('desktop.run', { threadId, command: ['xmessage', '-center', '-buttons', 'Close', 'Dexter pointer test'], cwd: harness.dataDir });
      // Let the window map before the first frame.
      await Bun.sleep(1_500);
      const status = await owner.call('desktop.status', { threadId });
      expect(status.pointer).toMatchObject({ available: true, keySaved: key !== null });
      const result = await owner.call('desktop.point', { threadId, instruction: 'Click the Close button', timeoutSeconds: 60 });
      console.log(`dexter live: ${result.end} in ${result.seconds} s, ${result.steps} steps, ${result.frames} frames, model ${result.model ?? '?'}`);
      expect(['complete', 'released']).toContain(result.end);
      // xmessage exits when its button is clicked.
      let exited = false;
      for (let tries = 0; tries < 20 && !exited; tries++) {
        const apps = (await owner.call('desktop.status', { threadId })).session?.apps ?? [];
        exited = apps.some(item => item.pid === app.pid && item.exitCode !== null);
        if (!exited) await Bun.sleep(500);
      }
      expect(exited).toBe(true);
      await owner.call('desktop.stop', { threadId });
      owner.close();
    } finally {
      await harness.stop();
    }
  }, 180_000);
});
