/*
 * The real Codex Computer Use of the ChatGPT app, through `boite desktop`
 * (docs/internals/desktop.md#codex-computer-use). Opt-in: BOITE_E2E_CODEX_CU=1
 * on a Windows or macOS machine with ChatGPT and its Computer Use turned on.
 * It acts on the user's real screen and answers its own approval cards.
 */
import { describe, expect, test } from 'bun:test';
import { AGENT_ENV, type PermissionRequest } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';

// Opt-in: drives the real ChatGPT app's Computer Use on this Windows or macOS machine.
const live = process.env['BOITE_E2E_CODEX_CU'] === '1' && (process.platform === 'darwin' || process.platform === 'win32');
describe.skipIf(!live)('Codex Computer Use, live', () => {
  test('lists apps, opens the calculator or Notepad, reads its state, clicks one button and stops', async () => {
    const harness = await startTestCore({ settings: { codexComputerUse: true } });
    try {
      const owner = await harness.connect();
      const { threadId } = await echoThread(harness, owner);
      await owner.call('threads.subscribe', { threadId });
      const run = async (...args: string[]) => {
        let out = '', error = '';
        const code = await runCli(['desktop', ...args], {
          cwd: harness.dataDir,
          env: { PATH: process.env['PATH'], [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) },
          out: text => { out += text; }, err: text => { error += text; },
        });
        return { code, out, error };
      };
      const status = await run('status');
      expect(status.out).toContain('backend: Codex Computer Use');
      // The approval card is answered here: the test stands in for the owner who started it.
      await owner.call('turns.start', { threadId, prompt: '[sleep:300000]' });
      await waitFor(() => harness.core.journal.runningTurn(threadId) !== null);
      const offAnswers = harness.core.bus.onAny((name, payload) => {
        if (name === 'permission.requested' && (payload as PermissionRequest).threadId === threadId) harness.core.threads.answerPermission({ requestId: (payload as PermissionRequest).id, decision: 'allow' });
      });
      expect((await run('list-apps')).code).toBe(0);
      if (process.platform === 'darwin') {
        expect((await run('run', 'Calculator')).code).toBe(0);
        const state = await run('app-state', '--app', 'Calculator');
        expect(state.code).toBe(0);
        const button = /^\s*(\d+)\s.*\b(?:7|Seven)\b/m.exec(state.out)?.[1];
        expect(button).toBeDefined();
        expect((await run('click', '--app', 'Calculator', `@${button}`)).code).toBe(0);
      } else {
        // The helper launches an executable name or a `list-apps` id, never a display name (those follow the system language).
        expect((await run('launch', 'notepad.exe')).code).toBe(0);
        const windows = await run('list-windows');
        // Store Notepad lists as `<id> - Microsoft.WindowsNotepad_8wekyb3d8bbwe!App - "<title>"`.
        const id = /^(\d+) - \S*notepad/im.exec(windows.out)?.[1];
        expect(id).toBeDefined();
        const state = await run('window-state', '--app', 'notepad.exe', '--window', id!);
        expect(state.code).toBe(0);
        expect((await run('click', '--app', 'notepad.exe', '--window', id!, '--x', '50', '--y', '50')).code).toBe(0);
      }
      expect((await run('stop')).out).toContain('stopped');
      offAnswers();
      await owner.call('turns.stop', { threadId });
      owner.close();
    } finally {
      await harness.stop();
    }
  }, 600_000);
});
