/**
 * The server of `docs/server.md` as it is installed today, updated to a new release with a life in it, in every way a
 * person or a machine does that: what a release does on every server of its channel.
 *
 *     gh release download v2.2.0-nightly.20261223.1 --pattern 'boite-server_*_x64.zip' --dir from
 *     sudo bun scripts/ci/server-upgrade.ts --from from/*.zip --to 1/*.zip --next 2/*.zip [--only button,hands]
 *
 * `--to` and `--next` are two versions of the new one, built from sources that `server-upgrade-feed.ts key` was run on:
 * nothing else takes what this signs. Each way has an account of its own with its own systemd, so all of them go at
 * once. It makes accounts and answers in the name of GitHub, so it runs on a machine of a workflow only.
 */
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { HOSTS, serve } from './server-upgrade-feed.ts';
import { said, told } from './server-upgrade-owner.ts';
import { ways, type Archives } from './server-upgrade-ways.ts';

const { values } = parseArgs({ options: {
  from: { type: 'string' }, to: { type: 'string' }, next: { type: 'string' }, only: { type: 'string' }, way: { type: 'string' }, port: { type: 'string' },
} });
if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('It makes accounts and takes the names of GitHub: it runs in a workflow only');
const archives = { old: resolve(values.from ?? ''), new: resolve(values.to ?? ''), next: resolve(values.next ?? '') } satisfies Archives;
for (const file of Object.values(archives)) if (!/^boite-server_.+\.zip$/.test(basename(file)) || !existsSync(file)) throw new Error(`Expected an archive of a server, not ${file}`);

/** The private address that the page wants, on an interface with the name of the one of Tailscale. */
const address = '100.100.1.1';
const EVERYWHERE = '/etc/environment';

interface Account { way: string; name: string; uid: number; home: string; port: number }

async function account(way: string, port: number): Promise<Account> {
  const name = `check-${way}`, home = `/home/${name}`;
  await told('useradd', '-m', '-s', '/bin/bash', name);
  writeFileSync(`/etc/sudoers.d/${name}`, `${name} ALL=(ALL) NOPASSWD:ALL\n`, { mode: 0o440 });
  // As the page says.
  await told('loginctl', 'enable-linger', name);
  mkdirSync(join(home, 'offers'));
  await told('chown', `${name}:`, join(home, 'offers'));
  return { way, name, uid: Number(await told('id', '-u', name)), home, port };
}

async function go({ way, name, uid, home, port }: Account): Promise<boolean> {
  const env = {
    HOME: home, USER: name, LOGNAME: name, SHELL: '/bin/bash', PATH: '/usr/local/bin:/usr/bin:/bin', LANG: 'C.UTF-8', GITHUB_ACTIONS: 'true',
    XDG_RUNTIME_DIR: `/run/user/${uid}`, DBUS_SESSION_BUS_ADDRESS: `unix:path=/run/user/${uid}/bus`,
  };
  const child = Bun.spawn(['runuser', '-u', name, '--', 'env', '-i', ...Object.entries(env).map(([key, value]) => `${key}=${value}`),
    '/usr/local/bin/bun', import.meta.path, '--from', archives.old, '--to', archives.new, '--next', archives.next, '--way', way, '--port', String(port)],
  { stdin: 'ignore', stdout: 'pipe', stderr: 'inherit', cwd: home, timeout: 12 * 60_000 });
  const lines = new Response(child.stdout).text();
  await child.exited;
  console.log(`\n=== ${way}\n${await lines}`);
  return child.exitCode === 0;
}

async function all(): Promise<number> {
  const chosen = values.only?.split(',') ?? Object.keys(ways), folder = '/srv/check', nobody = join(folder, 'nobody');
  for (const way of chosen) if (!ways[way]) throw new Error(`There is no way ${way}, only ${Object.keys(ways).join(', ')}`);
  mkdirSync(nobody, { recursive: true });
  copyFileSync(process.execPath, '/usr/local/bin/bun');
  await told('chmod', '755', '/usr/local/bin/bun');
  // The accounts read the sources and the archives.
  for (const file of [import.meta.dir, ...Object.values(archives)]) for (let at = dirname(file); at !== '/'; at = dirname(at)) await told('chmod', 'o+rx', at);
  await told('ip', 'link', 'add', 'tailscale0', 'type', 'dummy');
  await told('ip', 'address', 'add', `${address}/32`, 'dev', 'tailscale0');
  await told('ip', 'link', 'set', 'tailscale0', 'up');
  // A runner tells every account of the folders of its own one: a service of the others then finds no systemd, and its Chrome does not start.
  const everywhere = readFileSync(EVERYWHERE, 'utf8');
  writeFileSync(EVERYWHERE, everywhere.replace(/^XDG_(RUNTIME_DIR|CONFIG_HOME)=.*$/gm, ''));
  const accounts = await Promise.all(chosen.map((way, index) => account(way, 7400 + index)));
  const names = readFileSync('/etc/hosts', 'utf8');
  const feed = await serve(uid => join(accounts.find(one => one.uid === uid)?.home ?? nobody, 'offers'), folder);
  try {
    copyFileSync(feed.authority, '/usr/local/share/ca-certificates/server-under-check.crt');
    await told('update-ca-certificates');
    writeFileSync('/etc/hosts', `${names}\n127.0.0.1 ${HOSTS.join(' ')}\n`);
    return (await Promise.all(accounts.map(go))).filter(is => !is).length;
  } finally {
    writeFileSync('/etc/hosts', names);
    writeFileSync(EVERYWHERE, everywhere);
    await said('ip', 'link', 'delete', 'tailscale0');
    feed.stop();
  }
}

if (values.way) {
  process.chdir(homedir());
  process.exit(await ways[values.way]!(address, Number(values.port), archives) ? 0 : 1);
}
const failed = await all();
console.log(failed === 0 ? '\nEvery way passed' : `\n${failed} ways failed`);
process.exit(failed === 0 ? 0 : 1);
