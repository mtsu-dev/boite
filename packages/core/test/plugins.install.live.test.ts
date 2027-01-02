import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { existsSync } from 'node:fs';
import { recommendedPlugins } from '../src/plugins/record.ts';
import { startTestCore, waitFor } from './harness.ts';

const live = process.env.BOITE_E2E_PLUGIN_INSTALL === '1' ? test : test.skip;
live('the published Douane binary installs with its pinned digest, records its version and uninstalls', async () => {
  const pinned = recommendedPlugins().find((manifest) => manifest.id === 'douane')!;
  const harness = await startTestCore();
  // A finished install starts the gateway: keep it off the port a real one may hold.
  const spare = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: () => new Response() });
  harness.core.journal.setSetting('gateway-port:douane', spare.port!);
  await spare.stop(true);
  try {
    harness.core.plugins.install('douane');
    await waitFor(() => harness.core.plugins.state('douane').status !== 'installing', 120_000);
    expect(harness.core.plugins.state('douane').error).toBeNull();
    expect(harness.core.plugins.state('douane').version).toBe(pinned.version);
    const binary = join(harness.dataDir, 'plugins', 'douane', process.platform === 'win32' ? 'douane.exe' : 'douane');
    expect(existsSync(binary)).toBe(true);
    await harness.core.plugins.uninstall('douane'); expect(existsSync(binary)).toBe(false);
  } finally { await harness.stop(); }
}, 150_000);
