/**
 * Makes a release of the Rust core for the machine it runs on: the archive,
 * and the signed file that offers it to the cores that are installed. It
 * uploads nothing, and says what goes where.
 *
 *     bun scripts/port/ship.ts --key <file.pem> --version <version> --out <folder>
 *       --channel boite3|boite3-nightly   boite3 when absent
 *       --address <url>                   the folder it will be in, a release of GitHub when absent
 *       --program <file>                  one that is built already, whose version it takes
 *       --ui <folder>                     packages/ui/dist when absent
 *
 * The key is an Ed25519 one: `openssl genpkey -algorithm ed25519`. Its public
 * half goes into the program, which takes no update signed by another.
 */
import { createHash, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, join, relative, sep } from 'node:path';
import { parseArgs } from 'node:util';

const ROOT = join(import.meta.dir, '..', '..');
const PROGRAM = process.platform === 'win32' ? 'boite.exe' : 'boite';

/** What a program says of itself, for its manifest. */
interface Facts {
  version: string;
  target: string;
  host: number;
  journal: [number, number];
}

function run(command: string[], env: Record<string, string> = {}): string {
  const done = Bun.spawnSync(command, { cwd: ROOT, env: { ...process.env, ...env }, stdout: 'pipe', stderr: 'inherit' });
  if (done.exitCode !== 0) throw new Error(`${command.slice(0, 3).join(' ')} failed (${done.exitCode})`);
  return done.stdout.toString();
}

function build(version: string, key: string): string {
  run(['cargo', 'build', '--release', '--locked', '--package', 'boite-cli'], { BOITE_VERSION: version, BOITE_UPDATE_KEY: key });
  return join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'release', PROGRAM);
}

/** The licence of every crate that a build on this machine took, each text once. */
function notices(): string {
  const { package: crates } = Bun.TOML.parse(readFileSync(join(ROOT, 'Cargo.lock'), 'utf8')) as { package: { name: string; version: string; source?: string }[] };
  const sources = join(process.env.CARGO_HOME ?? join(homedir(), '.cargo'), 'registry', 'src');
  const registries = readdirSync(sources).map((registry) => join(sources, registry));
  const texts = new Map<string, string[]>();
  for (const { name, version } of crates.filter((crate) => crate.source !== undefined)) {
    const folder = registries.map((registry) => join(registry, `${name}-${version}`)).find((known) => existsSync(known));
    // Cargo unpacks what it builds: the others are for another system.
    if (folder === undefined) continue;
    const { license } = (Bun.TOML.parse(readFileSync(join(folder, 'Cargo.toml'), 'utf8')) as { package: { license?: string } }).package;
    const files = readdirSync(folder).filter((file) => /^(licen[cs]e|copying|notice)/i.test(file) && statSync(join(folder, file)).isFile());
    const text = files.map((file) => readFileSync(join(folder, file), 'utf8').trim()).join('\n\n');
    texts.set(text, [...(texts.get(text) ?? []), `${name} ${version} (${license ?? 'see below'})`]);
  }
  return [...texts].map(([text, names]) => `${names.join('\n')}\n\n${text}\n`).join(`\n${'-'.repeat(80)}\n\n`);
}

/** Every file in a folder, by its path with `/`. */
function files(folder: string): { path: string; bytes: number }[] {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name))
    .map((file) => ({ path: relative(folder, file).split(sep).join('/'), bytes: statSync(file).size }));
}

const { values } = parseArgs({
  options: {
    key: { type: 'string' },
    version: { type: 'string' },
    out: { type: 'string' },
    channel: { type: 'string', default: 'boite3' },
    address: { type: 'string' },
    program: { type: 'string' },
    ui: { type: 'string', default: join(ROOT, 'packages/ui/dist') },
  },
});
const { key: pem, out, channel, ui } = values;
if (pem === undefined || out === undefined) throw new Error('--key and --out are needed');
if (channel !== 'boite3' && channel !== 'boite3-nightly') throw new Error('--channel is boite3 or boite3-nightly');
if (!existsSync(join(ui, 'index.html'))) throw new Error(`${ui} holds no interface: build it first, with bun run --cwd packages/ui build`);
const key = createPrivateKey(readFileSync(pem));
if (key.asymmetricKeyType !== 'ed25519') throw new Error(`${pem} is not an Ed25519 key`);
const known = Buffer.from(createPublicKey(key).export({ format: 'jwk' }).x ?? '', 'base64url').toString('base64');
if (values.program === undefined && values.version === undefined) throw new Error('--version is needed');

const program = values.program ?? build(values.version ?? '', known);
const { version, target, host, journal } = JSON.parse(run([program, 'facts'])) as Facts;
if (values.version !== undefined && values.version !== version) throw new Error(`the program is ${version}, not ${values.version}`);
const address = values.address ?? `https://github.com/mtsu-dev/boite/releases/download/boite3-${version}`;

const folder = mkdtempSync(join(tmpdir(), 'boite-ship-'));
try {
  cpSync(program, join(folder, PROGRAM));
  cpSync(ui, join(folder, 'ui'), { recursive: true });
  cpSync(join(ROOT, 'LICENSE'), join(folder, 'LICENSE'));
  writeFileSync(join(folder, 'NOTICES'), `${readFileSync(join(ROOT, 'THIRD_PARTY_NOTICES.md'), 'utf8')}\n${notices()}`);
  mkdirSync(out, { recursive: true });
  const archive = join(out, `boite3-${version}-${target}.tgz`);
  run(['tar', '--format=ustar', '-czf', archive, '-C', folder, ...readdirSync(folder)]);

  const packed = readFileSync(archive);
  const said = JSON.stringify({
    channel,
    target,
    version,
    publishedAt: new Date().toISOString(),
    journal,
    host,
    url: `${address}/${basename(archive)}`,
    sha256: createHash('sha256').update(packed).digest('hex'),
    archiveBytes: packed.length,
    format: 'tgz',
    files: files(folder),
  });
  const offer = join(out, `${channel}-${target}`);
  writeFileSync(offer, `${sign(null, Buffer.from(said), key).toString('base64')}\n${said}`);
  console.log(`${archive} (${(packed.length / 1e6).toFixed(1)} MB) goes to ${address}/, then ${offer} to the branch boite3-feed.`);
} finally {
  rmSync(folder, { recursive: true, force: true });
}
