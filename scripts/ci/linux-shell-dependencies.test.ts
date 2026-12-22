import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const available = process.platform === 'linux' && Bun.which('apt-get') && Bun.which('gpg');
type Workflow = { jobs: Record<string, { steps: { name?: string; run?: string }[] }> };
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

function fixture(format: 'list' | 'sources', failure?: 'unavailable' | 'signature' | 'unresolvable' | 'stalled' | 'stalled packages') {
  const packages = desktopPackages(format === 'sources');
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
    const packaged = packages.map(name => `Package: ${name}\nVersion: 1.0\nArchitecture: amd64\nDescription: fixture\nFilename: pool/${name}.deb\nSize: 1\nSHA256: ${'0'.repeat(64)}\n`).join('\n');
    const release = `${repo}/dists/stable/Release`;
    for (const suite of suites) {
      const index = suite === 'stable' ? packaged : '';
      writeFileSync(`${repo}/dists/${suite}/main/binary-amd64/Packages`, index);
      const file = `${repo}/dists/${suite}/Release`;
      writeFileSync(file, `Origin: Ubuntu\nSuite: ${suite}\nCodename: ${suite}\nDate: ${new Date().toUTCString()}\nArchitectures: amd64\nComponents: main\nSHA256:\n ${createHash('sha256').update(index).digest('hex')} ${Buffer.byteLength(index)} main/binary-amd64/Packages\n`);
      gpg('--armor', '--output', `${file}.gpg`, '--detach-sign', file);
    }
    if (failure === 'signature') writeFileSync(release, readFileSync(release, 'utf8').replace('Origin: Ubuntu', 'Origin: changed'));
    // The image's mirror during an outage: the apt-get wrapper below answers for it.
    const stalled = failure?.startsWith('stalled');
    const uri = failure === 'unresolvable' || stalled ? 'http://boite-fixture.invalid/ubuntu'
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
    writeFileSync(config, `Dir::Etc::sourcelist "${sources}/sources.list";\nDir::Etc::sourceparts "${sources}/sources.list.d";\nDir::Etc::parts "${root}/config-parts";\nDir::Etc::main "-";\nDir::State::lists "${root}/lists";\nDir::State::status "${root}/status";\nDir::Cache::archives "${root}/archives";\nDir::Cache::pkgcache "${root}/pkgcache.bin";\nDir::Cache::srcpkgcache "${root}/srcpkgcache.bin";\nDir::Log "${root}";\nDir::Etc::trusted "${root}/trusted.gpg";\nDir::Etc::trustedparts "${root}/trusted.gpg.d";\nAPT::Architecture "amd64";\nAcquire::Languages "none";\n`);
    // Execute the desktop step's script and packages verbatim except its machine paths,
    // its fallback mirrors and components, its time limit and its privilege boundary. Only
    // installation, the unresolvable mirrors' DNS answer and the stalled mirror's silence
    // are simulated; index acquisition and signatures use real APT. During the outage the
    // first fallback mirror does not resolve either, as archive.ubuntu.com did not on 2026-11-11.
    const bin = `${root}/bin`;
    mkdirSync(bin);
    const executable = (name: string, body: string) => { writeFileSync(`${bin}/${name}`, `#!/usr/bin/env bash\n${body}`); chmodSync(`${bin}/${name}`, 0o755); };
    executable('sudo', 'exec "$@"\n');
    executable('apt-get', `real=${Bun.which('apt-get')}
command= list= download=
for arg in "$@"; do
  case "$arg" in
    update|install) command=$arg ;;
    --download-only) download=1 ;;
    Dir::Etc::sourcelist=*) list=\${arg#*=} ;;
  esac
done
if [ -n "$list" ] && grep -q boite-fixture.invalid "$list"; then
  case "${failure}" in
    stalled) echo "stalled on $command"; exec sleep 60 ;;
    'stalled packages') [ "$command" = update ] && exit; echo "stalled on $command"; exec sleep 60 ;;
  esac
  echo "Err:1 http://boite-fixture.invalid/ubuntu stable InRelease"
  echo "  Temporary failure resolving 'boite-fixture.invalid'"
  exit 100
fi
if [ "$command" = install ]; then
  if [ -n "$download" ]; then echo "downloaded from $list"; exit; fi
  exec "$real" --simulate "$@"
fi
exec "$real" "$@"
`);
    let mirror = 0;
    const run = `set -- ${packages.join(' ')}
${script.replaceAll('/etc/apt', sources).replaceAll('/etc/os-release', `${root}/os-release`)
    .replace(/^limit=\d+$/m, line => stalled ? 'limit=2' : line)
    .replace(/https?:\/\/[a-z.]+\/ubuntu(?:-ports)?/g, () => failure === 'unresolvable' && mirror++ % 3 === 0 ? 'http://boite-fixture.invalid/ubuntu' : `file:${repo}`)
    .replace("components='main restricted universe multiverse'", "components='main'")}`;
    const result = Bun.spawnSync(['bash', '-c', run], {
      env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, APT_CONFIG: config }, stdout: 'pipe', stderr: 'pipe', timeout: 30_000,
    });
    return { code: result.exitCode, output: result.stdout.toString() + result.stderr.toString(), packages };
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
    // Only the fallback mirrors' list reads this suite: the script stopped at the image's mirror.
    expect(result.output).not.toContain('stable-updates');
  }
});

test.skipIf(!available)('Linux shell dependencies fall back to Ubuntu\'s archive when the image mirror does not resolve', () => {
  const result = fixture('sources', 'unresolvable');
  // The image's mirror, then the first fallback, then the second one serves.
  expect(result.output.split("Temporary failure resolving 'boite-fixture.invalid'").length - 1).toBe(2);
  expect(result.output).not.toContain('missing-microsoft');
  expect(result.code, result.output).toBe(0);
  for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
});

// The runner's mirror kept the X11 step waiting 262 and 311 s for packages that take 2 s, until
// the job's limit cut it (runs 51105239306 and 51127320446, 2026-12-22).
for (const failure of ['stalled', 'stalled packages'] as const) {
  test.skipIf(!available)(`Linux shell dependencies move to another mirror when the image's mirror stalls on its ${failure === 'stalled' ? 'indexes' : 'packages'}`, () => {
    const result = fixture('sources', failure);
    expect(result.code, result.output).toBe(0);
    expect(result.output).toContain(`stalled on ${failure === 'stalled' ? 'update' : 'install'}`);
    for (const name of result.packages) expect(result.output).toContain(`Inst ${name} `);
  }, 40_000);
}
