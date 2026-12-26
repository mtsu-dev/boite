/**
 * The server of a phone (`docs/internals/android-server.md`) with a life in it, updated in every way there is and
 * brought back, in the Termux that its makers publish as a container: Android's own programs and libraries, none of
 * its limits.
 *
 *     sudo bun scripts/ci/server-upgrade-termux.ts --from <bundle of today> --to <new bundle> --next <newer bundle>
 *
 * It answers in the name of GitHub and makes `/data`, so it runs on an ARM64 machine of a workflow only. What a phone
 * alone can show: Android that ends processes or lets the processor sleep, its seccomp and SELinux, the app.
 */
import { copyFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import type { CoreEndpoint } from './desktop-smoke-endpoint.ts';
import { HOSTS, offer, rekey, serve } from './server-upgrade-feed.ts';
import { listen, said, Server, told, type Said } from './server-upgrade-owner.ts';
import { Story, tell } from './server-upgrade-story.ts';

const { values } = parseArgs({ options: { from: { type: 'string' }, to: { type: 'string' }, next: { type: 'string' } } });
if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('It takes the names of GitHub: it runs in a workflow only');
if (!values.from || !values.to || !values.next) throw new Error('Expected --from, --to and --next, three bundles');
const HOME = '/data/data/com.termux/files/home', PREFIX = '/data/data/com.termux/files/usr', ROOT = `${HOME}/.boite-server`;
const folder = '/srv/check', offers = join(folder, 'offers');
const versionOf = (bundle: string): string => /^boite-server_(.+)_android\.zip$/.exec(basename(bundle))![1]!;

// The program that runs this is the one a phone has at this place: `Life` starts its MCP server with it.
if (process.execPath !== `${ROOT}/bin/bun`) {
  mkdirSync(`${ROOT}/bin`, { recursive: true });
  copyFileSync(process.execPath, `${ROOT}/bin/bun`);
  process.exit(Bun.spawnSync([`${ROOT}/bin/bun`, ...process.argv.slice(1)], { stdio: ['ignore', 'inherit', 'inherit'] }).exitCode ?? 1);
}

class Phone extends Server {
  // By this name, since what comes from outside of a container is no link of its own machine.
  constructor() { super('localhost', 7337, { old: '' }); }

  /** As in the app of Termux, whose shells are told of themselves, or as Android starts it, where nothing is. */
  isTyped = true;

  /** In a shell of Termux. */
  shell = (script: string): Promise<Said> => said('docker', 'exec', 'phone', '/entrypoint.sh', 'env', ...this.isTyped ? [`SHELL=${PREFIX}/bin/bash`] : [],
    'TERMUX_VERSION=0.118.3', 'BOITE_ECHO=1', 'BOITE_TELEMETRY_URL=', `NODE_EXTRA_CA_CERTS=${HOME}/ca.crt`, 'bash', '-c', script);
  asRoot = (script: string): Promise<string> => told('docker', 'exec', 'phone', '/system/bin/sh', '-c', script);
  command = (...words: string[]): Promise<Said> => this.shell(['boite-server', ...words].join(' '));
  override core = (...words: string[]): Promise<Said> => this.command(...words);
  override cli = (...words: string[]): Promise<Said> => this.shell([`${ROOT}/cli/boite`, ...words].join(' '));
  override log = (): Promise<Said> => this.command('logs', '80');

  override async endpoint(): Promise<CoreEndpoint> {
    const { code, text } = await this.shell(`cat ${ROOT}/data/core.json`);
    if (code !== 0) throw new Error(text);
    return { ...JSON.parse(text) as CoreEndpoint, host: this.host };
  }

  override async state(say: (what: string, seen: string | Said) => void): Promise<void> {
    say('the processes', await this.shell('ps -eo pid,ppid,args | cut -c1-200'));
    say('its folder', await this.shell(`cd ${ROOT}; ls -l . releases cli bin; du -sh data core.log*`));
    say('boite-server status', await this.command('status', '--quick'));
  }

  override async processes(): Promise<string[]> {
    return (await this.shell('ps -eo pid,args')).text.split('\n').filter(row => /boite|\/life\//.test(row) && !/ps -eo/.test(row));
  }

  async copy(file: string, to = HOME): Promise<string> {
    await told('docker', 'cp', file, `phone:${to}/`);
    await this.asRoot(`chown system:system ${to}/${basename(file)}`);
    return `${to}/${basename(file)}`;
  }
}

const phone = new Phone(), story = new Story(phone);

/** That bundle as the check signs it. */
async function rekeyed(bundle: string): Promise<string> {
  const at = join(folder, 'today'), archive = join(at, basename(bundle));
  mkdirSync(join(at, 'in'), { recursive: true });
  await told('unzip', '-q', bundle, '-d', join(at, 'in'));
  if (rekey(join(at, 'in/boite-server.ts')) === 0) throw new Error('its controller has no key');
  await told('sh', '-c', `cd "${at}/in" && zip -q -r "${archive}" .`);
  return archive;
}

async function installs(bundle: string): Promise<void> {
  // What a person's phone runs is on the main branch.
  await told('curl', '-fsSL', '-o', join(folder, 'install.sh'), 'https://raw.githubusercontent.com/mtsu-dev/boite/main/apps/android-server/termux/install.sh');
  const script = await phone.copy(join(folder, 'install.sh')), file = await phone.copy(bundle);
  const { code, text } = await phone.shell(`bash ${script} --channel nightly --bundle ${file}`);
  story.note('install.sh', { code, text: text.split('\n').slice(-30).join('\n') });
}

const update = async (what: string, bundle: string, begin: () => Promise<Said | void>, first: boolean): Promise<void> => {
  const work = await story.atWork(what.replaceAll(/\W/g, '-'));
  story.step = what;
  offer(offers, [bundle]);
  const silence = listen(phone.url), answer = await begin();
  if (answer) story.note(what, answer);
  await story.comes(versionOf(bundle), silence);
  await (first ? story.cutIn(work) : story.livedOn(work));
  await story.state();
};

const button = async (bundle: string): Promise<void> => {
  const { client } = story.life, version = versionOf(bundle), found = await client.call('core.updateStatus', { refresh: true });
  story.say(found.version === version && found.phase === 'available' ? 'ok' : 'FAILS', 'what the app shows', JSON.stringify(found));
  await client.call('core.updateInstall', { version });
};

mkdirSync(offers, { recursive: true });
const [next, newest] = [resolve(values.to), resolve(values.next)];
const outside = await told('docker', 'network', 'inspect', '-f', '{{(index .IPAM.Config 0).Gateway}}', 'bridge'), feed = await serve(() => offers, folder, outside);
const passed = await tell(story, async () => {
  story.step = 'the one of today';
  const today = await rekeyed(resolve(values.from!));
  offer(offers, [today]);
  // What is written there from outside is at the same place inside, and Boite's own program too.
  process.umask(0);
  mkdirSync(join(HOME, 'life'), { recursive: true });
  await told('docker', 'run', '-d', '--name', 'phone', '--security-opt', 'seccomp=unconfined', '-p', '127.0.0.1:7337:7337',
    '-v', `${HOME}/life:${HOME}/life`, 'termux/termux-docker:aarch64', 'bash', '-c', 'while :; do sleep 1000; done');
  writeFileSync(join(folder, 'getprop'), '#!/system/bin/sh\ncase "$1" in\n  ro.build.version.sdk) echo 34;;\n  ro.product.manufacturer) echo Test;;\n  ro.product.model) echo Phone;;\nesac\n', { mode: 0o755 });
  await told('docker', 'cp', join(folder, 'getprop'), 'phone:/system/bin/getprop');
  // As on every phone since Android 9.
  await phone.asRoot('[ -e /bin ] || ln -s /system/bin /bin');
  await phone.asRoot(`chmod 755 /system/bin/getprop; chown system:system ${HOME}/life`);
  // Android shows a program no processes but its own, and little of the machine.
  await told('docker', 'exec', '--privileged', 'phone', '/system/bin/sh', '-c', `mount -o remount,hidepid=2 /proc && touch /closed && chmod 0 /closed &&
    for one in stat loadavg uptime version vmstat interrupts; do mount -o bind /closed /proc/$one || exit 1; done`);
  await phone.copy(join(folder, 'ca.crt'));
  const closed = await phone.shell('ls -d /proc/1; cat /proc/stat /proc/uptime /proc/loadavg');
  if (closed.code === 0) throw new Error(`/proc is open: ${closed.text.slice(0, 200)}`);
  story.note('what /proc shows', closed);
  await installs(today);
  await phone.shell(`cat ${HOME}/ca.crt >> ${PREFIX}/etc/tls/cert.pem`);
  // From here on GitHub is this machine.
  await phone.asRoot(`echo "${outside} ${HOSTS.join(' ')}" >> /system/etc/hosts`);
  story.note('boite-server restart', await phone.command('restart'));
  await story.lives(join(HOME, 'life'));
  await story.state();
  const words = story.life.words;

  await update('the new one, by the button', next, () => button(next), true);
  for (const word of ['check', 'channel', 'update', 'cancel']) story.note(`boite server ${word}`, await phone.cli('server', word));
  await update('the next one, by boite-server update', newest, () => phone.command('update'), false);

  let work = await story.atWork('killed');
  story.step = 'Android ends everything, and boite-server start';
  const silence = listen(phone.url);
  phone.isTyped = false;
  await phone.shell('kill -9 $(ps -eo pid,args | grep "[b]oite" | awk "{print \\$1}")');
  story.note('boite-server start', await phone.command('start'));
  await story.comes(versionOf(newest), silence);
  await story.cutIn(work, 'none');

  work = await story.atWork('stopped');
  story.step = 'boite-server stop';
  story.note('boite-server stop', await phone.command('stop'));
  await story.rests();
  story.note('boite-server start', await phone.command('start'));
  await story.comes(versionOf(newest), listen(phone.url));
  await story.cutIn(work);

  story.step = 'back to the one of today';
  const quiet = listen(phone.url), { code, text } = await phone.shell(`bash ${HOME}/install.sh --channel nightly --no-claude --bundle ${HOME}/${basename(today)}`);
  story.note('install.sh', { code, text: text.split('\n').slice(-12).join('\n') });
  if (code !== 0) story.note('boite-server update --bundle', await phone.command('update', '--force', '--bundle', `${HOME}/${basename(today)}`));
  await story.comes(versionOf(today), quiet, words);
  await story.state();
});
feed.stop();
process.exit(passed ? 0 : 1);
