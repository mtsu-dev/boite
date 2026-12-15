import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// scripts/install/install.sh and install.ps1 driven through their dry runs against a local copy of the GitHub API
// and downloads. The PowerShell cases need pwsh on PATH, which GitHub's Ubuntu runners have.
const SCRIPT = join(import.meta.dir, '..', 'install', 'install.sh');
const PS1 = join(import.meta.dir, '..', 'install', 'install.ps1');
const PWSH = Bun.which('pwsh');
const AWK = Bun.which('awk');
const STABLE = 'v2.0.0';
const NIGHTLY = 'v2.1.0-nightly.20261214.1';
const DRAFT = 'v2.1.0-nightly.20261215.1';
const OLDER = 'v2.1.0-nightly.20261213.1';
// A beta is a prerelease too, listed first: the nightly channel must skip it.
const BETA = 'v2.1.0-beta.1';
const KINDS = ['amd64.deb', 'arm64.deb', 'amd64.AppImage', 'aarch64.AppImage', 'x64-setup.exe', 'aarch64.dmg', 'x64.dmg', 'aarch64.app.tar.gz', 'x64.app.tar.gz'];

type Variant = 'ok' | 'badsum' | 'gaps' | 'nostable';

function assetNames(tag: string, variant: Variant): string[] {
  const version = tag.slice(1);
  let kinds = KINDS;
  if (variant === 'gaps' && tag === STABLE) kinds = kinds.filter(kind => !['aarch64.AppImage', 'arm64.deb', 'amd64.deb', 'x64-setup.exe'].includes(kind));
  if (variant === 'gaps' && tag !== STABLE) kinds = kinds.filter(kind => !['x64.dmg', 'amd64.deb'].includes(kind));
  const names = kinds.map(kind => `Boite_${version}_${kind}`);
  return [...names, ...names.map(name => `${name}.sig`), `boite-server_${version}_x64.zip`, 'latest.json', 'SHA256SUMS.txt'];
}

const content = (tag: string, name: string) => `fixture ${tag} ${name}\n`;
const sha = (text: string) => createHash('sha256').update(text).digest('hex');

function release(base: string, tag: string, variant: Variant, flags: { draft?: boolean; prerelease: boolean }) {
  return {
    url: `${base}/api/releases/1`,
    author: { login: 'github-actions[bot]', id: 41898282, type: 'Bot' },
    tag_name: tag,
    name: `boite ${tag}`,
    draft: flags.draft ?? false,
    prerelease: flags.prerelease,
    assets: assetNames(tag, variant).map((name, id) => ({
      id, name, uploader: { login: 'github-actions[bot]' },
      browser_download_url: `https://github.com/mtsu-dev/boite/releases/download/${tag}/${name}`,
    })),
    // Release notes may quote JSON; only unescaped keys count.
    body: 'Notes with "tag_name": "v9.9.9" and "prerelease": true inside them.',
  };
}

let server: ReturnType<typeof Bun.serve>;
let base = '';
let scratch = '';
let stubs = '';

beforeAll(() => {
  server = Bun.serve({
    port: 0,
    hostname: '127.0.0.1',
    fetch(request) {
      const url = new URL(request.url);
      const [, variant, area, ...rest] = url.pathname.split('/') as [string, Variant, string, ...string[]];
      const root = `${base}/${variant}`;
      if (area === 'api' && rest.join('/') === 'releases/latest') {
        if (variant === 'nostable') return new Response('{"message":"Not Found"}', { status: 404 });
        // GitHub answers pretty-printed JSON; the list below is compact, so both shapes are read.
        return new Response(JSON.stringify(release(root, STABLE, variant, { prerelease: false }), null, 2));
      }
      if (area === 'api' && rest.join('/') === 'releases') {
        const list = [
          release(root, BETA, variant, { prerelease: true }),
          release(root, DRAFT, variant, { draft: true, prerelease: true }),
          release(root, NIGHTLY, variant, { prerelease: true }),
          ...(variant === 'nostable' ? [] : [release(root, STABLE, variant, { prerelease: false })]),
          release(root, OLDER, variant, { prerelease: true }),
        ];
        return new Response(JSON.stringify(list));
      }
      if (area === 'dl' && rest.length === 2) {
        const [tag, name] = rest as [string, string];
        if (name === 'SHA256SUMS.txt') {
          const lines = assetNames(tag, variant).filter(file => !file.endsWith('.sig') && file !== 'SHA256SUMS.txt')
            .map(file => `${variant === 'badsum' ? sha(`tampered ${file}`) : sha(content(tag, file))}  ./${file}`);
          return new Response(`${lines.join('\n')}\n`);
        }
        if (assetNames(tag, variant).includes(name)) return new Response(content(tag, name));
      }
      return new Response('not found', { status: 404 });
    },
  });
  base = `http://127.0.0.1:${server.port}`;
  scratch = mkdtempSync(join(tmpdir(), 'boite-install-script-'));
  // dpkg, apt-get and sudo exist so the .deb path is chosen; a dry run must never call them.
  stubs = join(scratch, 'stubs');
  mkdirSync(stubs);
  for (const tool of ['dpkg', 'apt-get', 'sudo']) {
    writeFileSync(join(stubs, tool), '#!/bin/sh\necho "called $0" >&2\nexit 99\n');
    chmodSync(join(stubs, tool), 0o755);
  }
});

afterAll(() => {
  server?.stop(true);
  if (scratch) rmSync(scratch, { recursive: true, force: true });
});

async function run(variant: Variant, os: string, arch: string, args: string[], options: { stubs?: boolean; script?: string; path?: string; env?: Record<string, string> } = {}) {
  const home = mkdtempSync(join(scratch, 'home-'));
  const env: Record<string, string | undefined> = { ...process.env };
  delete env.BOITE_CHANNEL;
  delete env.XDG_BIN_HOME;
  delete env.XDG_DATA_HOME;
  const child = Bun.spawn(['sh', options.script ?? SCRIPT, ...args], {
    env: {
      ...env,
      HOME: home,
      PATH: options.path ? `${options.path}:${process.env.PATH}` : options.stubs ? `${stubs}:${process.env.PATH}` : process.env.PATH,
      BOITE_INSTALL_API_BASE: `${base}/${variant}/api`,
      BOITE_INSTALL_DOWNLOAD_BASE: `${base}/${variant}/dl`,
      BOITE_INSTALL_OS: os,
      BOITE_INSTALL_ARCH: arch,
      ...options.env,
    },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const [stdout, stderr, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { stdout, stderr, code, home };
}

const POSIX = process.platform !== 'win32';
const LINUX = process.platform === 'linux';

const cases: { os: string; arch: string; args: string[]; kind: string; linux: boolean }[] = [
  { os: 'linux', arch: 'x64', args: [], kind: 'amd64.deb', linux: true },
  { os: 'linux', arch: 'arm64', args: [], kind: 'arm64.deb', linux: true },
  { os: 'linux', arch: 'x64', args: ['--appimage'], kind: 'amd64.AppImage', linux: true },
  { os: 'linux', arch: 'arm64', args: ['--appimage'], kind: 'aarch64.AppImage', linux: true },
  { os: 'macos', arch: 'x64', args: [], kind: 'x64.dmg', linux: false },
  { os: 'macos', arch: 'arm64', args: [], kind: 'aarch64.dmg', linux: false },
];

describe.skipIf(!POSIX || !AWK)(AWK ? 'install.sh' : 'install.sh (missing awk on PATH)', () => {
  for (const channel of ['stable', 'nightly'] as const) {
    for (const item of cases) {
      test.skipIf(item.linux && !LINUX)(`${channel} ${item.os} ${item.arch} ${item.args.join(' ')} picks ${item.kind}`, async () => {
        const args = [...item.args, '--dry-run', ...(channel === 'nightly' ? ['--nightly'] : [])];
        const result = await run('ok', item.os, item.arch, args, { stubs: true });
        expect(result.stderr).not.toContain('called');
        expect(result.code).toBe(0);
        const tag = channel === 'stable' ? STABLE : NIGHTLY;
        const file = `Boite_${tag.slice(1)}_${item.kind}`;
        expect(result.stdout).toContain(`boite-install: channel ${channel}, release ${tag}\n`);
        expect(result.stdout).toContain(`boite-install: file ${file} for ${item.os} ${item.arch}\n`);
        expect(result.stdout).toContain(`boite-install: url ${base}/ok/dl/${tag}/${file}\n`);
        expect(result.stdout).toContain(`boite-install: sha256 checked: ${sha(content(tag, file))}\n`);
        expect(result.stdout).toContain('boite-install: dry run done; nothing was installed\n');
        if (item.kind.endsWith('.deb')) expect(result.stdout).toMatch(/would run: (sudo )?apt-get install -y \/\S+\.deb\n/);
        if (item.kind.endsWith('.dmg')) expect(result.stdout).toContain('would run: hdiutil attach -nobrowse');
        if (item.kind.endsWith('.AppImage')) expect(result.stdout).toContain('/.local/bin/Boite.AppImage\n');
        expect(readdirSync(result.home)).toEqual([]);
      });
    }
  }

  test('BOITE_CHANNEL=nightly chooses the nightly like --nightly', async () => {
    process.env.BOITE_CHANNEL = 'nightly';
    try {
      const child = Bun.spawn(['sh', SCRIPT, '--dry-run'], {
        env: { ...process.env, BOITE_INSTALL_API_BASE: `${base}/ok/api`, BOITE_INSTALL_DOWNLOAD_BASE: `${base}/ok/dl`, BOITE_INSTALL_OS: 'macos', BOITE_INSTALL_ARCH: 'arm64' },
        stdout: 'pipe', stderr: 'pipe',
      });
      const stdout = await new Response(child.stdout).text();
      expect(await child.exited).toBe(0);
      expect(stdout).toContain(`release ${NIGHTLY}\n`);
    } finally {
      delete process.env.BOITE_CHANNEL;
    }
  });

  test('a checksum mismatch aborts before any step', async () => {
    const result = await run('badsum', 'macos', 'arm64', ['--dry-run']);
    expect(result.code).toBe(1);
    expect(result.stderr).toContain(`boite-install: checksum mismatch for Boite_2.0.0_aarch64.dmg: SHA256SUMS.txt says ${sha('tampered Boite_2.0.0_aarch64.dmg')}`);
    expect(result.stderr).toContain('nothing was installed');
    expect(result.stdout).not.toContain('would run');
  });

  test.skipIf(!LINUX)('a stable release without the AppImage names --nightly', async () => {
    const result = await run('gaps', 'linux', 'arm64', ['--appimage', '--dry-run']);
    expect(result.code).toBe(1);
    expect(result.stderr).toBe(`boite-install: the stable release ${STABLE} has no *_aarch64.AppImage for linux arm64; --nightly finds it in the newest nightly\n`);
  });

  test('a nightly without the DMG names the stable channel', async () => {
    const result = await run('gaps', 'macos', 'x64', ['--nightly', '--dry-run']);
    expect(result.code).toBe(1);
    expect(result.stderr).toBe(`boite-install: the nightly release ${NIGHTLY} has no *_x64.dmg for macos x64; running without --nightly finds it in the stable release\n`);
  });

  test.skipIf(!LINUX)('no .deb in either channel names --appimage', async () => {
    const result = await run('gaps', 'linux', 'x64', ['--dry-run'], { stubs: true });
    expect(result.code).toBe(1);
    expect(result.stderr).toBe(`boite-install: the stable release ${STABLE} has no *_amd64.deb for linux x64; --appimage looks for the AppImage instead\n`);
  });

  test('no stable release names --nightly', async () => {
    const result = await run('nostable', 'macos', 'arm64', ['--dry-run']);
    expect(result.code).toBe(1);
    expect(result.stderr).toContain('found no stable release at');
    expect(result.stderr).toContain('--nightly takes the newest nightly');
  });

  test('a missing downloader names curl and wget on both channels', async () => {
    const path = mkdtempSync(join(scratch, 'no-download-'));
    for (const name of ['sh', 'mktemp', 'rm', 'awk']) symlinkSync(Bun.which(name)!, join(path, name));
    for (const args of [[], ['--nightly']]) {
      const result = await run('ok', 'macos', 'arm64', args, { env: { PATH: path } });
      expect(result.code).toBe(1);
      expect(result.stderr).toBe('boite-install: needs curl or wget to download; found neither\n');
    }
  });

  // macOS with hdiutil and ditto mocked: the old app stays in place until the new one is complete.
  function macStubs() {
    const dir = mkdtempSync(join(scratch, 'mac-'));
    const tool = (name: string, body: string) => {
      writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`);
      chmodSync(join(dir, name), 0o755);
    };
    tool('hdiutil', 'if [ "$1" = attach ]; then while [ "$1" != -mountpoint ]; do shift; done; mkdir -p "$2/Boite.app/Contents"; echo new > "$2/Boite.app/Contents/version"; fi');
    // A failing copy leaves half an app behind, as an interrupted ditto does.
    tool('ditto', 'mkdir -p "$2/Contents"; [ -z "$FAIL_DITTO" ] || exit 1; cp -R "$1/." "$2"');
    tool('mv', `case "$1" in *.installing) [ -z "$FAIL_SWAP" ] || exit 1 ;; esac; exec ${Bun.which('mv')} "$@"`);
    tool('sudo', 'echo "called $0" >&2; exit 99');
    const apps = join(dir, 'Applications');
    mkdirSync(join(apps, 'Boite.app', 'Contents'), { recursive: true });
    writeFileSync(join(apps, 'Boite.app', 'Contents', 'version'), 'old\n');
    return { dir, apps };
  }

  for (const [name, env, code, version] of [
    ['replaces the old app once the copy is complete', {}, 0, 'new'],
    ['keeps the old app when the copy fails', { FAIL_DITTO: '1' }, 1, 'old'],
    ['puts the old app back when the swap fails', { FAIL_SWAP: '1' }, 1, 'old'],
  ] as const) {
    test(`macOS ${name}`, async () => {
      const mac = macStubs();
      const result = await run('ok', 'macos', 'arm64', [], { path: mac.dir, env: { ...env, BOITE_INSTALL_APPS_DIR: mac.apps } });
      expect(result.stderr).not.toContain('called');
      expect(result.code).toBe(code);
      expect(readFileSync(join(mac.apps, 'Boite.app', 'Contents', 'version'), 'utf8')).toBe(`${version}\n`);
      expect(readdirSync(mac.apps)).toEqual(['Boite.app']);
    });
  }
});

describe.skipIf(!POSIX)('install.sh', () => {
  test('missing awk stops before the glibc check', async () => {
    const path = mkdtempSync(join(scratch, 'no-awk-'));
    symlinkSync(Bun.which('sh')!, join(path, 'sh'));
    const result = await run('ok', 'linux', 'x64', ['--dry-run'], { env: { PATH: path } });
    expect(result.code).toBe(1);
    expect(result.stderr).toBe('boite-install: needs awk to read release information; found none\n');
  });

  test('an unknown option names the expected ones', async () => {
    const result = await run('ok', 'macos', 'arm64', ['--beta']);
    expect(result.code).toBe(1);
    expect(result.stderr).toBe('boite-install: unknown option --beta; expected --nightly, --appimage, --dry-run or --help\n');
  });

  // A cut in the last line once ran `main` without its arguments, so a piped --dry-run installed for real.
  test('a download cut short runs nothing', async () => {
    const source = readFileSync(SCRIPT, 'utf8');
    const lengths = [Math.floor(source.length / 3), Math.floor(source.length / 2)];
    for (let missing = 2; missing <= 40; missing++) lengths.push(source.length - missing);
    const [os, arch] = LINUX ? ['linux', 'x64'] : ['macos', 'arm64'];
    for (const length of lengths) {
      const cut = join(scratch, `cut-${length}.sh`);
      writeFileSync(cut, source.slice(0, length));
      const result = await run('ok', os, arch, ['--dry-run'], { script: cut, stubs: true });
      expect({ length, stdout: result.stdout, called: result.stderr.includes('called') }).toEqual({ length, stdout: '', called: false });
      expect(readdirSync(result.home)).toEqual([]);
    }
  });
});

async function runPs1(variant: Variant, args: string[]) {
  const env: Record<string, string | undefined> = { ...process.env };
  delete env.BOITE_CHANNEL;
  const child = Bun.spawn([PWSH!, '-NoProfile', '-NonInteractive', '-File', PS1, ...args], {
    env: { ...env, BOITE_INSTALL_API_BASE: `${base}/${variant}/api`, BOITE_INSTALL_DOWNLOAD_BASE: `${base}/${variant}/dl`, BOITE_INSTALL_ARCH: 'x64' },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const [stdout, stderr, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { stdout, stderr, code };
}

describe.skipIf(!PWSH)('install.ps1', () => {
  // A cold PowerShell start on a CI runner can exceed Bun's five-second test timeout.
  const timeoutMs = 30_000;
  for (const channel of ['stable', 'nightly'] as const) {
    test(`${channel} picks the x64 installer and checks it`, async () => {
      const result = await runPs1('ok', ['-DryRun', '-Silent', ...(channel === 'nightly' ? ['-Nightly'] : [])]);
      expect(result.code).toBe(0);
      const tag = channel === 'stable' ? STABLE : NIGHTLY;
      const file = `Boite_${tag.slice(1)}_x64-setup.exe`;
      expect(result.stdout).toContain(`boite-install: channel ${channel}, release ${tag}\n`);
      expect(result.stdout).toContain(`boite-install: file ${file} for windows x64\n`);
      expect(result.stdout).toContain(`boite-install: url ${base}/ok/dl/${tag}/${file}\n`);
      expect(result.stdout).toContain(`boite-install: sha256 checked: ${sha(content(tag, file))}\n`);
      expect(result.stdout).toMatch(new RegExp(`would run: "\\S+${file.replaceAll('.', '\\.')}" /S\\n`));
    }, timeoutMs);
  }

  test('a checksum mismatch aborts', async () => {
    const result = await runPs1('badsum', ['-DryRun']);
    expect(result.code).toBe(1);
    expect(result.stdout).toContain('boite-install: checksum mismatch for Boite_2.0.0_x64-setup.exe');
    expect(result.stdout).not.toContain('would run');
  }, timeoutMs);

  test('a stable release without the installer names -Nightly', async () => {
    const result = await runPs1('gaps', ['-DryRun']);
    expect(result.code).toBe(1);
    expect(result.stdout).toContain(`boite-install: the stable release ${STABLE} has no *_x64-setup.exe for windows x64; -Nightly finds it in the newest nightly`);
  }, timeoutMs);
});
