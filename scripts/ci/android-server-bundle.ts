import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { androidServerBundle } from '../../packages/core/bin/server-bundle.ts';
import { androidCore } from '../../apps/shell/scripts/build-core.ts';
import pkg from '../../package.json';
import { RUST_CORE } from './core-kind.ts';

export { androidServerBundle };

// One runner builds the Android bundle (docs/internals/android-server.md): the scripts of the TypeScript core run on
// any Bun, and the Rust core is built for a phone with the Android NDK of the runner.
if (import.meta.main) {
  const directory = process.argv[2];
  if (!directory) throw new Error('usage: android-server-bundle.ts <artifact directory>');
  mkdirSync(directory, { recursive: true });
  const file = join(directory, `boite-server_${pkg.version}_android.zip`);
  writeFileSync(file, await androidServerBundle(RUST_CORE ? await androidCore() : 'packages/core/dist', 'packages/ui/dist', 'apps/android-server/termux', pkg.version));
  console.log(file);
}
