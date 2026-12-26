/**
 * The doors between an installed app, its core, its page and its agents, opened side by side in two packages of one
 * kind: the app of today and the one that is to follow it. It says each thing that differs.
 *
 *     gh release download v2.2.0-nightly.20261223.1 --pattern '*_amd64.deb' --dir from
 *     gh run download <run> --name desktop-bundle-linux-x64 --dir to
 *     bun scripts/ci/desktop-doors.ts --from from/*.deb --to to/deb/*.deb [--older older/*.deb] [--only quit,killed] [--pictures seen]
 *
 * Nothing is installed: a `.deb`, an installer of Windows or an `.app.tar.gz` is unpacked beside the other, and every
 * door has a new folder. On Linux it needs `webkit2gtk-driver`, `xvfb`, `dbus-x11` and what the app itself needs.
 */
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { Desk } from './desktop-doors-desk.ts';
import { DOORS } from './desktop-doors-list.ts';
import { run } from './desktop-upgrade-packages.ts';

const { values } = parseArgs({ options: { from: { type: 'string' }, to: { type: 'string' }, older: { type: 'string' }, only: { type: 'string' }, pictures: { type: 'string' }, app: { type: 'string' }, side: { type: 'string' } } });
const chosen = values.only?.split(',') ?? Object.keys(DOORS);
for (const name of chosen) if (!DOORS[name]) throw new Error(`There is no door ${name}, only ${Object.keys(DOORS).join(', ')}`);
const FACT = '\u0001';

if (values.app !== undefined) await opens(values.app);
else await compares();

/** One app, all its doors: what it says goes to whoever compares. */
async function opens(program: string): Promise<void> {
  for (const door of chosen) {
    const desk = new Desk(program, (what, value) => console.log(FACT + JSON.stringify([door, what, value])), values.pictures === undefined ? null : join(values.pictures, `${door}-${values.side}`), values.older);
    const since = performance.now();
    console.log(`== ${door}`);
    await DOORS[door]!(desk).catch(async (error: Error) => {
      desk.say('it stops', error.message);
      console.log(error.stack);
      await desk.picture('stopped');
      console.log(desk.logged('').slice(-40).map(line => `      ${JSON.stringify(line)}`).join('\n'));
    });
    await desk.end().catch((error: Error) => console.log(`      the end: ${error.message}`));
    console.log(`   ${door} took ${((performance.now() - since) / 1000).toFixed(1)} s`);
  }
  process.exit(0);
}

async function unpacked(file: string, into: string): Promise<string> {
  mkdirSync(into);
  if (file.endsWith('.deb')) { await run(['dpkg-deb', '-x', file, into]); return join(into, 'usr', 'bin', 'boite-shell'); }
  if (file.endsWith('.exe')) { await run(['7z', 'x', '-y', `-o${into}`, file]); return join(into, 'boite-shell.exe'); }
  await run(['/usr/bin/tar', '-xzf', file, '-C', into]);
  return join(into, readdirSync(into).find(name => name.endsWith('.app'))!, 'Contents', 'MacOS', 'boite-shell');
}

async function compares(): Promise<void> {
  const files = [resolve(values.from ?? ''), resolve(values.to ?? '')] as const;
  if (!values.from || !values.to || !files.every(file => existsSync(file))) throw new Error('Expected --from and --to, two packages of one kind');
  // An app of macOS that was started through a link, as its /var is one, does not find what it ships.
  const folder = realpathSync(mkdtempSync(join(tmpdir(), 'boite-doors-')));
  const older = values.older === undefined ? [] : ['--older', await unpacked(resolve(values.older), join(folder, 'older'))];
  const compared = async (side: 'from' | 'to', at: number) => {
    const program = await unpacked(files[at]!, join(folder, side));
    const command = [process.execPath, import.meta.path, '--app', program, '--side', side, '--only', chosen.join(','), ...older, ...(values.pictures === undefined ? [] : ['--pictures', resolve(values.pictures)])];
    // A screen and a session bus for each, so that neither takes the focus or the notices of the other.
    const child = Bun.spawn(process.platform === 'linux' ? ['dbus-run-session', '--', 'xvfb-run', '-a', '-s', '-screen 0 1280x800x24', ...command] : command, { stdin: 'ignore', stdout: 'pipe', stderr: 'inherit', windowsHide: true });
    const facts = new Map<string, string>(), said = await new Response(child.stdout).text();
    for (const line of said.split('\n')) {
      if (!line.startsWith(FACT)) continue;
      const [door, what, value] = JSON.parse(line.slice(1)) as [string, string, string];
      facts.set(`${door} | ${what}`, value);
    }
    return { facts, said: said.split('\n').filter(line => !line.startsWith(FACT)).join('\n') };
  };
  // macOS has one screen for both, so there one follows the other.
  const first = compared('from', 0);
  if (process.platform === 'darwin') await first;
  const [before, after] = await Promise.all([first, compared('to', 1)]);
  for (const [side, { said }] of [['from', before], ['to', after]] as const) console.log(`\n######## ${side}\n${said}`);
  let differ = 0;
  console.log('\n######## both');
  for (const what of new Set([...before.facts.keys(), ...after.facts.keys()])) {
    const [was, is] = [before.facts.get(what), after.facts.get(what)];
    if (was === is) { console.log(`same    ${what}: ${is!.slice(0, 400)}`); continue; }
    differ += 1;
    console.log(`DIFFERS ${what}\n   from ${was ?? '(nothing)'}\n   to   ${is ?? '(nothing)'}`);
  }
  console.log(`\n${before.facts.size} things seen, ${differ} differ`);
  rmSync(folder, { recursive: true, force: true });
}
