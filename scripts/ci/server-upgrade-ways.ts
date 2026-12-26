/** The ways in which the server of a person comes to another version, each with a life in it. */
import { mkdirSync, writeFileSync } from 'node:fs';
import { homedir, userInfo } from 'node:os';
import { basename, dirname, join } from 'node:path';
import { connect } from '../../packages/core/src/client.ts';
import type { Life } from './desktop-upgrade-life.ts';
import { offer, type Offer } from './server-upgrade-feed.ts';
import { neighbours } from './server-upgrade-neighbours.ts';
import { ENVIRONMENT, listen, said, Server, told, unitOfPage, until, type Said } from './server-upgrade-owner.ts';
import { Story, tell } from './server-upgrade-story.ts';

export interface Archives { old: string; new: string; next: string }
type Way = (host: string, port: number, archives: Archives) => Promise<boolean>;

const versionOf = (archive: string): string => /^boite-server_(.+)_\w+\.zip$/.exec(basename(archive))![1]!;
const offers = join(homedir(), 'offers');

const way = (go: (story: Story, archives: Archives) => Promise<void>): Way => (host, port, archives) => {
  const story = new Story(new Server(host, port, archives));
  return tell(story, () => go(story, archives));
};

/** The page, from its first line, with the release of today. */
async function installs(story: Story, { old }: Archives, unit?: string): Promise<void> {
  story.step = 'the one of today';
  offer(offers, [old]);
  await story.server.unpack(old);
  await story.server.service(unit);
  const directory = join(homedir(), 'life');
  mkdirSync(directory);
  await story.lives(directory);
  story.note('boite server channel', await story.server.cli('server', 'channel'));
  await follows(story);
}

/** Who has a nightly and wants the next one says so, once. */
const follows = async (story: Story): Promise<void> => story.note('boite server channel nightly --yes', await story.server.cli('server', 'channel', 'nightly', '--yes'));

/** The button of the app, over its own door. */
async function presses(story: Story, archive: string): Promise<void> {
  const { client } = story.life, version = versionOf(archive);
  offer(offers, [archive]);
  const found = await client.call('core.updateStatus', { refresh: true });
  story.say(found.version === version && found.phase === 'available' ? 'ok' : 'FAILS', 'what the app shows', JSON.stringify(found));
  await client.call('core.updateInstall', { version });
}

/** The page of this program: this core is stopped, and the old version starts in the same folder. */
async function back(story: Story, { old }: Archives, today: Life['words']): Promise<void> {
  story.step = 'back to the one of today';
  const { server } = story;
  story.note('systemctl --user stop boite', await server.systemctl('stop', 'boite'));
  await story.rests();
  await server.unpack(old);
  const silence = listen(server.url);
  story.note('systemctl --user start boite', await server.systemctl('start', 'boite'));
  await story.comes(versionOf(old), silence, today);
  await story.state();
}

const button = way(async (story, archives) => {
  const { server } = story;
  await installs(story, archives);
  const today = story.life.words;
  let work = await story.atWork('first');
  story.step = 'the new one, by the button';
  let silence = listen(server.url);
  await presses(story, archives.new);
  await story.comes(versionOf(archives.new), silence);
  await story.cutIn(work);
  await story.state();
  for (const word of ['check', 'channel', 'update', 'cancel']) story.note(`boite server ${word}`, await server.cli('server', word));

  work = await story.atWork('second');
  story.step = 'the next one, by boite server update';
  offer(offers, [archives.next]);
  silence = listen(server.url);
  story.note('boite server check', await server.cli('server', 'check'));
  story.note('boite server update', await server.cli('server', 'update'));
  await story.comes(versionOf(archives.next), silence);
  await story.livedOn(work);
  await story.state();

  const newest = story.life.words;
  await back(story, archives, today);
  const older = story.life.words;
  story.step = 'the new one once more';
  silence = listen(server.url);
  await presses(story, archives.next);
  // What was said in the old one since comes behind what was said in the new one.
  const both = new Map([...newest].map(([id, words]): [string, string[]] => [id, [...words, ...(older.get(id) ?? []).slice(today.get(id)?.length ?? 0)]]));
  await story.comes(versionOf(archives.next), silence, both);
});

const hands = way(async (story, archives) => {
  const { server } = story;
  await installs(story, archives);
  const today = story.life.words;
  for (const [archive, name] of [[archives.new, 'first'], [archives.next, 'second']] as const) {
    const work = await story.atWork(name);
    story.step = `${name === 'first' ? 'the new one' : 'the next one'}, by hand`;
    await server.unpack(archive);
    await story.check('the page before the restart', async () => `${(await fetch(server.url)).status}`);
    const silence = listen(server.url);
    story.note('systemctl --user restart boite', await server.systemctl('restart', 'boite'));
    await story.comes(versionOf(archive), silence);
    await (name === 'first' ? story.cutIn(work) : story.livedOn(work));
    await story.state();
  }
  await back(story, archives, today);
});

/** The one of today starts again as itself: what is lost by that is lost without any update. */
const again = way(async (story, archives) => {
  const { server } = story;
  await installs(story, archives);
  let work = await story.atWork('first');
  story.step = 'it starts again';
  const silence = listen(server.url);
  story.note('systemctl --user restart boite', await server.systemctl('restart', 'boite'));
  await story.comes(versionOf(archives.old), silence);
  await story.cutIn(work);
  work = await story.atWork('second');
  story.step = 'systemctl --user stop, and start';
  story.note('systemctl --user stop boite', await server.systemctl('stop', 'boite'));
  await story.state();
  story.note('systemctl --user start boite', await server.systemctl('start', 'boite'));
  await story.comes(versionOf(archives.old), listen(server.url));
  await story.cutIn(work);
});

/** The machine goes down in good order, and comes back. */
async function reboots(story: Story): Promise<void> {
  const unit = `user@${process.getuid!()}.service`, since = performance.now();
  await told('sudo', 'systemctl', 'stop', unit);
  story.say('seen', 'the machine goes down', `${Math.round(performance.now() - since)} ms for what this account runs, and ${(await story.server.processes()).length} processes are left`);
  await told('sudo', 'systemctl', 'start', unit);
}

const reboot = way(async (story, archives) => {
  const { server } = story;
  await installs(story, archives);
  const today = story.life.words;
  let work = await story.atWork('first');
  story.step = 'the files are replaced, and the machine starts anew';
  await server.unpack(archives.new);
  let silence = listen(server.url);
  await reboots(story);
  await story.comes(versionOf(archives.new), silence);
  await story.cutIn(work);

  work = await story.atWork('second');
  story.step = 'it starts anew with the new one';
  silence = listen(server.url);
  await reboots(story);
  await story.comes(versionOf(archives.new), silence);
  await story.cutIn(work);
  await story.state();

  work = await story.atWork('third');
  story.step = 'systemctl --user stop, and start';
  story.note('systemctl --user stop boite', await server.systemctl('stop', 'boite'));
  await story.rests();
  story.note('systemctl --user start boite', await server.systemctl('start', 'boite'));
  await story.comes(versionOf(archives.new), listen(server.url));
  await story.cutIn(work);
  await back(story, archives, today);
});

/** The folder of the program and the data as they are now, to begin again from. */
async function keeps(story: Story): Promise<() => Promise<void>> {
  const { server } = story, kept = join(homedir(), 'kept');
  const parts = [[server.place, 'place'], [server.data, 'data']] as const;
  await server.systemctl('stop', 'boite');
  await told('rm', '-rf', kept);
  mkdirSync(kept);
  for (const [from, name] of parts) await told('cp', '-a', from, join(kept, name));
  return async () => {
    await server.systemctl('stop', 'boite', 'boite-host-*', 'boite-keeper-*');
    await told('sh', '-c', `rm -rf "${dirname(server.place)}"; mkdir -p "${dirname(server.place)}"`);
    for (const [to, name] of parts) await told('sh', '-c', `rm -rf "${to}"; cp -a "${join(kept, name)}" "${to}"`);
    await server.systemctl('reset-failed');
    await server.systemctl('start', 'boite');
    const { core } = await server.arrives(undefined);
    story.life.client = await connect(server.url, core.token);
  };
}

/** The power goes: nothing of this account runs a moment later. Then the machine starts. */
async function pulled(): Promise<void> {
  const unit = `user@${process.getuid!()}.service`;
  await said('sudo', 'systemctl', 'kill', '--kill-whom=all', '-s', 'KILL', unit);
  await until('the end of everything', 10, async () => (await said('systemctl', 'is-active', unit)).text !== 'active');
  // What was killed is not cleared away yet when the first start comes.
  await until('the machine', 20, async () => (await said('sudo', 'systemctl', 'start', unit)).code === 0);
}

/** The power goes that many milliseconds after `begins`. Whatever version answers then has all there was. */
async function cuts(story: Story, moments: number[], begins: () => Promise<void>): Promise<void> {
  const { server } = story, begun = story.step, { words } = story.life, again = await keeps(story);
  for (const moment of moments) {
    story.step = `${begun}, cut after ${moment} ms`;
    await again();
    await begins();
    await Bun.sleep(moment);
    await pulled();
    const silence = listen(server.url);
    await story.check('it comes back', async () => {
      const { core, version } = await server.arrives(undefined, 150), quiet = silence();
      const wrong: string[] = [], quietly = async (what: string, work: () => Promise<string>): Promise<void> => { await work().catch((error: Error) => { wrong.push(`${what}: ${error.message}`); }); };
      await story.life.goesOn(quietly, core, words);
      await story.more.goesOn(quietly);
      if (wrong.length > 0) throw new Error(`${version} with ${wrong.join('; ')}`);
      return `${version}, ${quiet}, with all there was; beside the folder: ${server.beside()}`;
    });
  }
  story.step = begun;
  await again();
  story.life.words = words;
}

/** Until the core says that it is about to end for the next one. */
async function installing(story: Story, archive: string): Promise<void> {
  const begun = story.life.client.next('core.updateChanged', ({ phase }) => phase === 'installing', 60_000);
  await presses(story, archive);
  await begun;
}

const power = way(async (story, archives) => {
  await installs(story, archives);
  story.step = 'the update of today to the new one';
  await cuts(story, [0, 300, 700, 1200, 2000, 3000, 4500, 7000], () => installing(story, archives.new));
});

const outage = way(async (story, archives) => {
  const { server } = story;
  await installs(story, archives);
  story.step = 'the first start of the new one';
  await cuts(story, [20, 60, 100, 150, 250, 400, 700], async () => {
    await server.systemctl('stop', 'boite');
    await server.unpack(archives.new);
    await server.systemctl('start', '--no-block', 'boite');
  });
  await server.systemctl('stop', 'boite');
  await server.unpack(archives.new);
  await server.systemctl('start', 'boite');
  await story.comes(versionOf(archives.new), listen(server.url));
  story.step = 'the new one to the next one';
  await cuts(story, [0, 30, 60, 100, 150, 250, 400, 700], () => installing(story, archives.next));
});

/** The new release with another program in it, which can start its own one, `$own`: beside the archive, since neither core takes one with a file that it does not know. */
async function broken(archives: Archives, script: string): Promise<string> {
  const folder = await told('mktemp', '-d', join(homedir(), 'broken.XXXX')), archive = join(folder, basename(archives.next));
  await told('unzip', '-q', archives.next, '-d', join(folder, 'in'));
  // By another name it is the command line.
  mkdirSync(join(folder, 'own'));
  await told('mv', join(folder, 'in/boite-core'), join(folder, 'own'));
  writeFileSync(join(folder, 'in/boite-core'), `#!/bin/sh\nown="${folder}/own/boite-core"\n${script}\n`, { mode: 0o755 });
  await told('sh', '-c', `cd "${folder}/in" && zip -q -r "${archive}" .`);
  return archive;
}

interface Failure { name: string; archive: string; spoils?: Offer['spoils']; before?: () => Promise<void>; after?: () => Promise<void> }

/** An update that cannot be: the version of before goes on, says why, and nobody notices anything else. */
async function fails(story: Story, { name, archive, spoils, before, after }: Failure): Promise<void> {
  const { server, life } = story, words = life.words, { core, version } = await server.arrives(undefined);
  story.step = `${version}: ${name}`;
  const work = await story.atWork(name.replaceAll(/\W/g, '-')), silence = listen(server.url);
  await before?.();
  offer(offers, [archive], spoils);
  story.note('boite server check', await server.cli('server', 'check'));
  story.note('boite server update', await server.cli('server', 'update'));
  await Bun.sleep(1000);
  // It may be another core by now.
  await until('the end of it', 150, async () => {
    const client = await connect(server.url, (await server.endpoint()).token);
    const { phase } = await client.call('core.updateStatus', {}).finally(() => client.close());
    return !['downloading', 'waiting', 'installing', 'checking'].includes(phase);
  });
  story.note('boite server check, later', await server.cli('server', 'check'));
  story.say('seen', 'beside the folder', server.beside());
  await after?.();
  await story.comes(version, silence, words);
  // The agents of the core of today end with it, if it had come so far as to end.
  const isCut = isOfToday(version) && (await server.endpoint()).pid !== core.pid;
  await (isCut ? story.cutIn(work) : story.livedOn(work));
}

const isOfToday = (version: string): boolean => version === '2.2.0-nightly.20261223.1';

/** What can go wrong with an update, on the version that runs. */
async function troubles(story: Story, archives: Archives): Promise<void> {
  const { server } = story, disk = server.place, { version } = await server.arrives(undefined);
  const all: Failure[] = [
    { name: 'a program that ends at once', archive: await broken(archives, 'echo it is broken >&2; exit 3') },
    { name: 'a program that hangs', archive: await broken(archives, 'exec sleep 600') },
    // The core of today looks at the health of the next one from outside. The one after it has the next one do so itself.
    ...isOfToday(version) ? [
      { name: 'a program that passes the trial and ends', archive: await broken(archives, '[ "$1" != try ] || exit 0; echo it is broken >&2; exit 3') },
      { name: 'a program that passes the trial and hangs', archive: await broken(archives, '[ "$1" != try ] || exit 0; exec sleep 600') },
    ] : [
      { name: 'a program that is killed as it starts', archive: await broken(archives, `[ "$1" != try ] && [ ! -e "$own.cut" ] || exec "$own" "$@"
touch "$own.cut"
"$own" "$@" &
until grep -q '"is_tried":true' "${join(server.data, 'update.json')}"; do kill -0 $! || exit 1; done
kill -9 $!
exit 1`) },
    ],
    { name: 'another signature', archive: archives.next, spoils: 'signature' },
    { name: 'a file cut short', archive: archives.next, spoils: 'short' },
    { name: 'a folder that cannot be written', archive: archives.next, before: async () => { await told('chmod', 'a-w', dirname(disk)); }, after: async () => { await told('chmod', 'u+w', dirname(disk)); } },
  ];
  for (const one of all) await story.check(`all of "${one.name}"`, async () => { await fails(story, one); return 'told to its end'; });
  story.step = 'boite server cancel';
  offer(offers, [archives.next], 'slow');
  story.note('boite server update', await server.cli('server', 'update'));
  await Bun.sleep(1500);
  story.note('boite server check', await server.cli('server', 'check'));
  story.note('boite server cancel', await server.cli('server', 'cancel'));
  story.note('boite server check', await server.cli('server', 'check'));
}

const troubleToday = way(async (story, archives) => { await installs(story, archives); await troubles(story, archives); });
const trouble = way(async (story, archives) => {
  await installs(story, archives);
  story.step = 'the new one, by hand';
  await story.server.unpack(archives.new);
  await story.server.systemctl('restart', 'boite');
  await story.comes(versionOf(archives.new), listen(story.server.url));
  await troubles(story, archives);
});

/** A disk of its own for the program and the data, with less and less room on it. */
const full = way(async (story, archives) => {
  const { server } = story, disk = join(homedir(), '.local'), filler = join(disk, 'filler');
  await told('sh', '-c', `truncate -s 2G "${homedir()}/disk" && sudo mkfs.ext4 -q -m 0 "${homedir()}/disk" && mkdir -p "${disk}" && sudo mount -o loop "${homedir()}/disk" "${disk}" && sudo chown $(id -u):$(id -g) "${disk}"`);
  const leaves = async (megabytes: number): Promise<void> => {
    await told('rm', '-f', filler);
    const free = Number((await told('df', '--output=avail', '-B1', disk)).split('\n').at(-1)), rest = free - megabytes * 1e6;
    if (rest > 0) await told('fallocate', '-l', String(Math.floor(rest)), filler);
    story.say('seen', 'the disk', `${megabytes} MB are free: ${(await told('df', '-h', disk)).split('\n').at(-1)}`);
  };
  const lacks = (megabytes: number, archive: string): Promise<void> => story.check(`all of "${megabytes} MB are free"`, async () => {
    await fails(story, { name: `${megabytes} MB are free`, archive, before: () => leaves(megabytes), after: () => leaves(1500) });
    return 'told to its end';
  });
  await installs(story, archives);
  await lacks(300, archives.new);
  await server.unpack(archives.new);
  const work = await story.atWork('first');
  story.step = 'the new one, by hand';
  await leaves(3);
  const silence = listen(server.url);
  await server.systemctl('restart', 'boite');
  await story.check('it says what it lacks', () => until('its words', 30, async () => /.*The disk is full.*/.exec((await server.log()).text)?.[0]));
  await leaves(1500);
  await story.comes(versionOf(archives.new), silence);
  await story.cutIn(work);
  await lacks(100, archives.next);
  await lacks(3, archives.next);
});

/** The unit of a machine, with `User=`. */
class OfMachine extends Server {
  override systemctl = (...words: string[]): Promise<Said> => said('sudo', 'systemctl', ...words.map(word => word === 'boite' ? 'boite-machine' : word));
  override log = (): Promise<Said> => said('sudo', 'journalctl', '-u', 'boite-machine', '--no-pager', '-n', '60', '-o', 'cat');
  override async service(): Promise<void> {
    const unit = unitOfPage(this.host, this.port).replaceAll('%h', homedir()).replace('[Service]\n', `[Service]\nUser=${userInfo().username}\nEnvironment=${ENVIRONMENT}\n`);
    writeFileSync(join(homedir(), 'unit'), unit.replace('default.target', 'multi-user.target'));
    await told('sudo', 'cp', join(homedir(), 'unit'), '/etc/systemd/system/boite-machine.service');
    await told('sudo', 'systemctl', 'daemon-reload');
    await told('sudo', 'systemctl', 'enable', '--now', 'boite-machine');
  }
}

/** A unit that is another than the page's: first by hand, since that is what the core of today leaves, then by the button. */
const other = (change: (unit: string) => string, kind = Server): Way => (host, port, archives) => {
  const story = new Story(new kind(host, port, archives)), { server } = story;
  return tell(story, async () => {
    await installs(story, archives, change(unitOfPage(host, port)));
    const today = story.life.words;
    let work = await story.atWork('first');
    offer(offers, [archives.new]);
    story.note('boite server check', await server.cli('server', 'check'));
    const update = await server.cli('server', 'update');
    story.note('boite server update', update);
    if (update.code !== 0) {
      story.step = 'the new one, by hand';
      await server.unpack(archives.new);
      story.note('systemctl restart boite', await server.systemctl('restart', 'boite'));
    }
    await story.comes(versionOf(archives.new), listen(server.url));
    await story.cutIn(work);
    await story.state();
    await follows(story);
    work = await story.atWork('second');
    story.step = 'the next one, by the button';
    const silence = listen(server.url);
    await presses(story, archives.next);
    await story.comes(versionOf(archives.next), silence);
    await story.livedOn(work);
    await story.state();
    work = await story.atWork('third');
    story.step = 'it starts again';
    const quiet = listen(server.url);
    story.note('systemctl restart boite', await server.systemctl('restart', 'boite'));
    await story.comes(versionOf(archives.next), quiet);
    // A service of the system has its agents in it.
    await (kind === Server ? story.livedOn(work) : story.cutIn(work));
    story.note('its hosts', await said('systemctl', '--user', 'show', 'boite-host-*', '-p', 'Id,MemoryMax,MemoryHigh,CPUQuotaPerSecUSec,CPUWeight'));
    await back(story, archives, today);
  });
};
const capped = other(unit => unit.replace('[Service]\n', '[Service]\nMemoryMax=1500M\nCPUQuota=150%\n'));
const always = other(unit => unit.replace('Restart=on-failure', 'Restart=always'));
const machine = other(unit => unit, OfMachine);

/** Two machines of one person, of which the first or the second is ahead. */
const pair = (first: 'one' | 'two'): Way => (_, port, archives) => {
  // Between machines a conversation travels over HTTPS alone, but for this address.
  const host = '127.0.0.1', one = new Server(host, port, archives), other = new Server(host, port + 100, archives, 'cellar'), story = new Story(one);
  return tell(story, () => neighbours(story, one, other, archives, versionOf(archives.new), first));
};

export const ways: Record<string, Way> = {
  'attic-first': pair('one'), 'cellar-first': pair('two'), again, button, hands, reboot, power, outage, 'trouble-today': troubleToday, trouble, capped, always, machine, full };
