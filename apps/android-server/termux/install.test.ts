import { expect, test } from 'bun:test';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const HERE = import.meta.dir;
const STEP = 'step "The boite-server command"';

/** Runs the step of `install.sh` that gets the controller, where the internet is `served` and Bun is the one of this test. */
function installed(served: string, root: string): string {
  const script = readFileSync(join(HERE, 'install.sh'), 'utf8');
  const lines = script.slice(script.indexOf(STEP), script.indexOf('cat >"$PREFIX/bin/boite-server"'));
  mkdirSync(join(root, 'bin'));
  mkdirSync(join(root, 'downloads'));
  writeFileSync(join(root, 'bin', 'bun'), `#!/bin/sh\nexec '${process.execPath}' "$@"\n`, { mode: 0o755 });
  // curl -fsSL --retry 3 -o <file> <address>
  const before = `set -euo pipefail
    step() { :; }
    fail() { echo "$*" >&2; exit 1; }
    curl() { [ -f "$SERVED/\${6##*/}" ] || return 22; cp "$SERVED/\${6##*/}" "$5"; }
    BUNDLE= REPOSITORY=here/boite REF=main`;
  const run = Bun.spawnSync(['bash', '-c', `${before}\n${lines}`], { env: { ...process.env, ROOT: root, SERVED: served }, stdout: 'pipe', stderr: 'pipe' });
  expect(run.exitCode, run.stderr.toString()).toBe(0);
  return join(root, 'boite-server.ts');
}

test.skipIf(process.platform === 'win32')('the installer fetches every file that the controller is made of', async () => {
  const folder = mkdtempSync(join(tmpdir(), 'boite-termux-install-'));
  try {
    const [today, old] = [join(folder, 'today'), join(folder, 'old')];
    cpSync(HERE, today, { recursive: true });
    mkdirSync(join(folder, 'one'));
    const controller = installed(today, join(folder, 'one'));
    // Alone where a phone has it: nothing it needs is still beside the sources.
    rmSync(today, { recursive: true });
    expect(readFileSync(controller, 'utf8')).not.toContain("from './");
    expect(Object.keys(await import(controller) as object)).toContain('coreReadiness');

    // An older ref has it in one file, which needs no build.
    mkdirSync(old);
    mkdirSync(join(folder, 'two'));
    writeFileSync(join(old, 'boite-server.ts'), "import { join } from 'node:path';\nconsole.log(join('a', 'b'));\n");
    expect(readFileSync(installed(old, join(folder, 'two')), 'utf8')).toBe(readFileSync(join(old, 'boite-server.ts'), 'utf8'));
    expect(existsSync(join(folder, 'two', 'boite-server.ts.tmp'))).toBe(false);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}, 30_000);
