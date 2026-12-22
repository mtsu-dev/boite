import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const available = process.platform === 'linux' && Bun.which('apt-get') && Bun.which('gpg');
type Workflow = { jobs: Record<string, { steps: { name?: string; run?: string; env?: Record<string, string | number> }[] }> };
const workflow = (name: string) => Bun.YAML.parse(readFileSync(join(import.meta.dir, `../../.github/workflows/${name}`), 'utf8')) as Workflow;
const installer = 'bash scripts/ci/ubuntu-apt.sh ';
const step = workflow('desktop.yml').jobs['portable-linux-x64']!.steps.find(s => s.name === 'Install Linux shell dependencies')!.run!.trim();
const script = readFileSync(join(import.meta.dir, 'ubuntu-apt.sh'), 'utf8');

function desktopPackages(hasFuseT64: boolean): string[] {
  // Let the workflow choose the packages without installing them on the test host.
  const result = Bun.spawnSync(['bash', '-ec', `
apt-cache() { [ "$*" = 'show libfuse2t64' ] && ${hasFuseT64 ? 'true' : 'false'}; }
apt-get() { return 1; }
sudo() { return 1; }
bash() {
  test "$1" = scripts/ci/ubuntu-apt.sh
  shift
  printf '%s\\n' "$@"
}
${step}`], { stdout: 'pipe', stderr: 'pipe' });
  if (result.exitCode !== 0) throw new Error(result.stderr.toString());
  return result.stdout.toString().trim().split('\n');
}

test('both Linux apt steps install through the Ubuntu-only script', () => {
  expect(step.split('\n').some(line => line.trimStart().startsWith(installer))).toBe(true);
  expect(step).not.toContain('apt-get');
  if (process.platform === 'linux' && Bun.which('bash')) {
    expect(desktopPackages(false).filter(name => name.startsWith('libfuse2'))).toEqual(['libfuse2']);
    expect(desktopPackages(true).filter(name => name.startsWith('libfuse2'))).toEqual(['libfuse2t64']);
  }
  const x11 = workflow('ci.yml').jobs['core-linux-x64-1']!.steps.find(s => s.name === 'X11 window capture and virtual desktop under Xvfb')!.run!;
  expect(x11).toContain(installer);
  expect(x11).not.toContain('apt-get');
});

type Options = {
  /** An HTTP server for the image's mirror, or for every mirror, in place of the local directory. */
  server?: string;
  everyMirror?: boolean;
  /** Keep the script's own fallback mirrors for this machine: each has its indexes, none a package. */
  architecture?: 'amd64' | 'arm64';
  /** What is wrong with the first fallback mirror, instead of its name not resolving. */
  firstFallback?: 'no index' | 'bad signature' | 'no package';
  /** Shorter time limits for one attempt, by variable name in the script. */
  limits?: Record<string, number>;
  /** The caller's BOITE_APT_SECONDS. */
  seconds?: string | number;
  extraPackages?: string[];
};

function fixture(format: 'list' | 'sources', failure?: 'unavailable' | 'signature' | 'unresolvable', options: Options = {}) {
  const packages = [...desktopPackages(format === 'sources'), ...options.extraPackages ?? []];
  const root = mkdtempSync(join(tmpdir(), 'boite-linux-apt-'));
  const command = (args: string[]) => {
    const result = Bun.spawnSync(args, { stdout: 'pipe', stderr: 'pipe' });
    if (result.exitCode) throw new Error(result.stderr.toString());
    return result.stdout;
  };
  try {
    const sources = join(root, 'etc');
    const repo = join(root, 'ubuntu');
    const keyHome = join(root, 'keys');
    // The fallback reads every suite of the release: stable carries the packages.
    const suites = ['stable', 'stable-updates', 'stable-backports', 'stable-security'];
    for (const path of [sources, `${sources}/sources.list.d`, `${root}/config-parts`, `${root}/trusted.gpg.d`, keyHome, ...suites.map(suite => `${repo}/dists/${suite}/main/binary-amd64`), `${root}/lists/partial`, `${root}/archives/partial`]) mkdirSync(path, { recursive: true });
    const gpg = (...args: string[]) => command(['gpg', '--homedir', keyHome, '--batch', '--pinentry-mode', 'loopback', '--passphrase', '', ...args]);
    gpg('--quick-generate-key', 'APT fixture <fixture@example.invalid>', 'ed25519', 'sign', '0');
    const key = join(root, 'fixture.asc');
    writeFileSync(key, gpg('--armor', '--export'));
    // The fallback list names no key: it trusts the system keyring, here the fixture's.
    writeFileSync(`${root}/trusted.gpg.d/fixture.asc`, readFileSync(key));
    mkdirSync(`${repo}/pool`);
    const packaged = packages.filter(name => !options.extraPackages?.includes(name)).map(name => {
      // Long enough to still be arriving, a byte at a time, when the script cuts it.
      const content = name.padEnd(4096, '.');
      writeFileSync(`${repo}/pool/${name}.deb`, content);
      return `Package: ${name}\nVersion: 1.0\nArchitecture: amd64\nDescription: fixture\nFilename: pool/${name}.deb\nSize: ${content.length}\nSHA256: ${createHash('sha256').update(content).digest('hex')}\n`;
    }).join('\n');
    const release = `${repo}/dists/stable/Release`;
    for (const suite of suites) {
      const index = suite === 'stable' ? packaged : '';
      writeFileSync(`${repo}/dists/${suite}/main/binary-amd64/Packages`, index);
      const file = `${repo}/dists/${suite}/Release`;
      writeFileSync(file, `Origin: Ubuntu\nSuite: ${suite}\nCodename: ${suite}\nDate: ${new Date().toUTCString()}\nArchitectures: amd64\nComponents: main\nSHA256:\n ${createHash('sha256').update(index).digest('hex')} ${Buffer.byteLength(index)} main/binary-amd64/Packages\n`);
      gpg('--armor', '--output', `${file}.gpg`, '--detach-sign', file);
    }
    if (failure === 'signature') writeFileSync(release, readFileSync(release, 'utf8').replace('Origin: Ubuntu', 'Origin: changed'));
    const other = join(root, 'other-ubuntu');
    if (options.firstFallback === 'bad signature' || options.firstFallback === 'no package') cpSync(repo, other, { recursive: true });
    if (options.firstFallback === 'bad signature') writeFileSync(`${other}/dists/stable/Release`, readFileSync(release, 'utf8').replace('Origin: Ubuntu', 'Origin: changed'));
    if (options.firstFallback === 'no package') rmSync(`${other}/pool/${packages[0]}.deb`);
    // The image's mirror during an outage: the apt-get wrapper below answers for it.
    const uri = failure === 'unresolvable' ? 'http://boite-fixture.invalid/ubuntu'
      : options.server ? options.server + repo
      : `file:${failure === 'unavailable' ? `${root}/missing-ubuntu` : repo}`;
    writeFileSync(`${root}/os-release`, 'VERSION_CODENAME=stable\n');
    const ubuntu = format === 'list' ? `${sources}/sources.list` : `${sources}/sources.list.d/ubuntu.sources`;
    writeFileSync(ubuntu, format === 'list' ? `deb [signed-by=${key}] ${uri} stable main\n`
      : `Types: deb\nURIs: ${uri}\nSuites: stable\nComponents: main\nSigned-By: ${key}\n`);
    if (format === 'sources') writeFileSync(`${sources}/sources.list`, '# Ubuntu sources moved to ubuntu.sources\n');
    // A real APT failure from an unrelated runner feed, without network access.
    writeFileSync(`${sources}/sources.list.d/microsoft.list`, `deb [signed-by=${key}] file:${root}/missing-microsoft stable main\n`);
    writeFileSync(`${root}/status`, '');
    const config = `${root}/apt.conf`;
    writeFileSync(config, `Dir::Etc::sourcelist "${sources}/sources.list";\nDir::Etc::sourceparts "${sources}/sources.list.d";\nDir::Etc::parts "${root}/config-parts";\nDir::Etc::main "-";\nDir::State::lists "${root}/lists";\nDir::State::status "${root}/status";\nDir::Cache::archives "${root}/archives";\nDir::Cache::pkgcache "${root}/pkgcache.bin";\nDir::Cache::srcpkgcache "${root}/srcpkgcache.bin";\nDir::Log "${root}";\nDir::Etc::trusted "${root}/trusted.gpg";\nDir::Etc::trustedparts "${root}/trusted.gpg.d";\nAPT::Architecture "amd64";\nAcquire::Languages "none";\nAcquire::http::Pipeline-Depth "0";\n`);
    // Execute the desktop step's script and packages verbatim except its machine paths,
    // its fallback mirrors and components, its time limits when a test shortens them, and
    // its privilege boundary. Only installation and the unresolvable mirrors' DNS answer
    // are simulated; index and package acquisition and signatures use real APT. During the
    // outage the first fallback mirror does not resolve either, as archive.ubuntu.com did
    // not on 2026-11-11. No mirror is contacted when a test names the machine's architecture.
    // The commands are files: the script's `timeout` runs no function.
    let mirror = 0;
    mkdirSync(`${root}/bin`);
    writeFileSync(`${root}/bin/sudo`, '#!/bin/bash\nexec "$@"\n', { mode: 0o755 });
    if (options.architecture) writeFileSync(`${root}/bin/dpkg`, `#!/bin/bash\necho ${options.architecture}\n`, { mode: 0o755 });
    writeFileSync(`${root}/bin/apt-get`, `#!/bin/bash
list= install= download=
for arg in "$@"; do
  case "$arg" in
    install) install=1 ;;
    --download-only) download=1 ;;
    Dir::Etc::sourcelist=*) list=\${arg#*=} ;;
  esac
done
if [ -n "$install" ] && [ -z "$download" ]; then exec ${Bun.which('apt-get')} --simulate "$@"; fi
if ${options.architecture ? 'true' : 'false'} && ! grep -q boite-fixture.invalid "$list"; then
  if [ -z "$download" ]; then exit 0; fi
  echo "Err:1 http://boite-fixture.invalid/ubuntu stable/main package"
  echo "  404  Not Found"
  exit 100
fi
if [ -n "$list" ] && grep -q boite-fixture.invalid "$list"; then
  echo "Err:1 http://boite-fixture.invalid/ubuntu stable InRelease"
  echo "  Temporary failure resolving 'boite-fixture.invalid'"
  exit 100
fi
exec ${Bun.which('apt-get')} "$@"
`, { mode: 0o755 });
    const limited = Object.entries(options.limits ?? {}).reduce((text, [name, seconds]) => text.replace(new RegExp(`^${name}=\\d+`, 'm'), `${name}=${seconds}`), script);
    const run = `set -- ${packages.join(' ')}
${limited.replaceAll('/etc/apt', sources).replaceAll('/etc/os-release', `${root}/os-release`)
    .replace(/https?:\/\/[a-z.]+\/ubuntu(?:-ports)?/g, url => options.architecture ? url : failure === 'unresolvable' && mirror++ % 3 === 0 ? options.firstFallback ? `file:${other}` : 'http://boite-fixture.invalid/ubuntu' : options.everyMirror ? options.server + repo : `file:${repo}`)
    .replace("components='main restricted universe multiverse'", "components='main'")}`;
    // A script without limits of its own must fail the test, not hold the whole run.
    const result = Bun.spawnSync(['timeout', '-s', 'KILL', '60', 'bash', '-c', run], {
      env: { ...process.env, APT_CONFIG: config, PATH: `${root}/bin:${process.env.PATH}`, BOITE_APT_SECONDS: options.seconds?.toString() }, stdout: 'pipe', stderr: 'pipe',
    });
    // apt's download processes inherit APT_CONFIG: any still alive here outlived the script.
    const leftovers = readdirSync('/proc').filter(pid => {
      try { return /^\d+$/.test(pid) && readFileSync(`/proc/${pid}/environ`, 'utf8').includes(config); } catch { return false; }
    });
    return { code: result.exitCode, output: result.stdout.toString() + result.stderr.toString(), packages, leftovers };
  } finally {
    Bun.spawnSync(['gpgconf', '--homedir', join(root, 'keys'), '--kill', 'gpg-agent'], { stdout: 'ignore', stderr: 'ignore' });
    rmSync(root, { recursive: true, force: true });
  }
}

for (const format of ['list', 'sources'] as const) {
  test.skipIf(!available)(`Linux shell dependencies use signed Ubuntu ${format === 'list' ? 'legacy' : 'deb822'} sources despite an unavailable Microsoft feed`, () => {
    const result = fixture(format);
    expect(result.output).not.toContain('missing-microsoft');
    expect(result.code, result.output).toBe(0);
    for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
  });
}

test.skipIf(!available)('Linux shell dependency setup still fails on unavailable or invalidly signed Ubuntu sources', () => {
  for (const failure of ['unavailable', 'signature'] as const) {
    const result = fixture('sources', failure);
    expect(result.code).not.toBe(0);
    expect(result.output).toContain(failure === 'unavailable' ? 'missing-ubuntu' : 'BADSIG');
    expect(result.output).not.toContain('Inst ');
  }
});

test.skipIf(!available)('Linux shell dependencies fall back to another mirror when neither the image mirror nor Ubuntu\'s archive resolves', () => {
  const result = fixture('sources', 'unresolvable');
  // The image's mirror, then the first fallback, then the second one serves.
  expect(result.output.split("Temporary failure resolving 'boite-fixture.invalid'").length - 1).toBe(2);
  expect(result.output).not.toContain('missing-microsoft');
  expect(result.code, result.output).toBe(0);
  for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
});

/** Serves the fixture's files by absolute path. The first `times` requests for a path ending
 * in `suffix` get `chunk` bytes every 200 ms: apt's own timeout never ends such a download. */
async function slowMirror(suffix: string, times: number, chunk = 1) {
  const child = Bun.spawn([process.execPath, '-e', `
let left = ${times};
const server = Bun.serve({ hostname: '127.0.0.1', port: 0, idleTimeout: 0, async fetch(request) {
  const path = new URL(request.url).pathname;
  const file = Bun.file(path);
  if (!await file.exists()) return new Response('', { status: 404 });
  const bytes = await file.bytes();
  if (!path.endsWith('${suffix}') || left-- <= 0) return new Response(bytes);
  let sent = 0;
  return new Response(new ReadableStream({ async pull(out) {
    if (sent >= bytes.length) return out.close();
    out.enqueue(bytes.slice(sent, sent += ${chunk}));
    await Bun.sleep(200);
  } }));
} });
console.log(server.port);`], { stdout: 'pipe', stderr: 'inherit' });
  const { value } = await child.stdout.getReader().read();
  return { url: `http://127.0.0.1:${new TextDecoder().decode(value).trim()}`, [Symbol.dispose]: () => child.kill() };
}
const attempts = (output: string) => output.split('\n').filter(line => /^ubuntu-apt: .*, at most /.test(line)).map(line => line.replace(/^ubuntu-apt: |, at most .*/g, ''));

for (const [what, suffix, limit] of [['index', '/Packages', 'index_limit'], ['package', '.deb', 'package_limit']] as const) {
  test.skipIf(!available)(`Linux shell dependencies try the same mirror again when its ${what} download stalls`, async () => {
    using server = await slowMirror(suffix, 1);
    const result = fixture('sources', undefined, { server: server.url, limits: { [limit]: 4 } });
    expect(result.code, result.output).toBe(0);
    expect(attempts(result.output)).toEqual(what === 'index'
      ? ["index from the image's sources", "index from the image's sources", "packages from the image's sources", 'installing']
      : ["index from the image's sources", "packages from the image's sources", "packages from the image's sources", 'installing']);
    expect(result.output).toMatch(new RegExp(`: cut after \\d+s, last seen: Get:\\d+ ${server.url}`));
    for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
    expect(result.leftovers).toEqual([]);
  }, 90_000);
}

test.skipIf(!available)('Linux shell dependencies move to another mirror when the image mirror keeps stalling', async () => {
  using server = await slowMirror('.deb', Infinity);
  const result = fixture('sources', undefined, { server: server.url, limits: { package_limit: 4, retry_limit: 4 } });
  expect(result.code, result.output).toBe(0);
  expect(attempts(result.output).map(line => line.replace(/file:.*/, 'file'))).toEqual(["index from the image's sources", "packages from the image's sources", "packages from the image's sources", 'index from file', 'packages from file', 'installing']);
  for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
  expect(result.leftovers).toEqual([]);
}, 90_000);

test.skipIf(!available)('Linux shell dependency setup gives up in time when every mirror stalls, and names the last download', async () => {
  using server = await slowMirror('.deb', Infinity);
  const started = performance.now();
  const result = fixture('sources', undefined, { server: server.url, everyMirror: true, seconds: 59, limits: { package_limit: 3, retry_limit: 3 } });
  expect(result.code).toBe(1);
  expect(performance.now() - started).toBeLessThan(25_000);
  expect(result.output).toMatch(/ubuntu-apt: gave up after \d+s: (index|packages) from .*: cut after \d+s, last seen: \w+:\d+ http:\/\/127/);
  expect(result.output).not.toContain('Inst ');
  expect(result.leftovers).toEqual([]);
}, 90_000);

test.skipIf(!available)('Linux shell dependency setup fails on an unknown package without trying another mirror', () => {
  const result = fixture('sources', undefined, { extraPackages: ['boite-no-such-package'] });
  expect(result.code).toBe(1);
  expect(attempts(result.output)).toEqual(["index from the image's sources", "packages from the image's sources"]);
  expect(result.output).toContain('gave up after');
  expect(result.output).toContain('Unable to locate package boite-no-such-package');
  expect(result.output).not.toContain('Inst ');
});

test.skipIf(!available)('Linux shell dependencies move past a fallback mirror that lacks an index, a valid signature or a package', () => {
  for (const firstFallback of ['no index', 'bad signature', 'no package'] as const) {
    const result = fixture('sources', 'unresolvable', { firstFallback });
    expect(result.code, result.output).toBe(0);
    expect(attempts(result.output).map(line => line.replace(/file:.*\//, ''))).toEqual(["index from the image's sources", 'index from other-ubuntu',
      ...firstFallback === 'no package' ? ['packages from other-ubuntu'] : [], 'index from ubuntu', 'packages from ubuntu', 'installing']);
    for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
  }
}, 60_000);

// The arm64 image reads ports.ubuntu.com, so that server comes last there. A mirror outside
// ubuntu.com gets more seconds for each attempt, wherever it stands.
for (const [architecture, mirrors] of [
  ['amd64', [['http://archive.ubuntu.com/ubuntu', 30, 60], ['https://mirrors.edge.kernel.org/ubuntu', 150, 150], ['https://mirrors.mit.edu/ubuntu', 150, 150]]],
  ['arm64', [['https://mirrors.mit.edu/ubuntu-ports', 150, 150], ['https://mirrors.dotsrc.org/ubuntu-ports', 150, 150], ['http://ports.ubuntu.com/ubuntu-ports', 30, 60]]],
] as const) {
  test.skipIf(!available)(`Linux shell dependencies try the fallback mirrors of ${architecture} in order, the slower ones for longer`, () => {
    const result = fixture('sources', 'unresolvable', { architecture, seconds: 540 });
    expect(result.code).toBe(1);
    expect(attempts(result.output)).toEqual(["index from the image's sources", ...mirrors.flatMap(([mirror]) => [`index from ${mirror}`, `packages from ${mirror}`])]);
    expect([...result.output.matchAll(/^ubuntu-apt: .*, at most (\d+)s$/gm)].map(match => Number(match[1]))).toEqual([30, ...mirrors.flatMap(([, index, packages]) => [index, packages])]);
    expect(result.output).toContain('gave up after');
  });
}

test.skipIf(!available)('Linux shell dependencies give a mirror outside ubuntu.com the time to finish', async () => {
  // One package takes more than 3 seconds, longer than Ubuntu's archive would get here.
  using server = await slowMirror('.deb', 1, 256);
  const result = fixture('sources', 'unresolvable', { server: server.url, everyMirror: true, limits: { package_limit: 2 } });
  expect(result.code, result.output).toBe(0);
  expect(attempts(result.output).map(line => line.replace(/(http:\/\/127|file:).*/, '$1'))).toEqual(["index from the image's sources", 'index from http://boite-fixture.invalid/ubuntu', 'index from http://127', 'packages from http://127', 'installing']);
  for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
}, 90_000);

test.skipIf(!available)('each caller sets how long the Linux package script may take', () => {
  const env = (file: string, job: string, name: string) => workflow(file).jobs[job]!.steps.find(s => s.name === name)!.env;
  for (const [seconds, limit] of [
    [env('ci.yml', 'core-linux-x64-1', 'X11 window capture and virtual desktop under Xvfb')?.BOITE_APT_SECONDS, 190],
    [env('desktop.yml', 'portable-linux-x64', 'Install Linux shell dependencies')?.BOITE_APT_SECONDS, 540],
  ] as const) {
    const result = fixture('sources', undefined, { seconds });
    expect(result.code, result.output).toBe(0);
    // What the index and the packages took is gone: a few seconds here, never the 45 kept back.
    const left = Number(/^ubuntu-apt: installing, at most (\d+)s$/m.exec(result.output)?.[1]);
    expect(left).toBeLessThanOrEqual(limit);
    expect(left).toBeGreaterThan(limit - 45);
  }
}, 60_000);
