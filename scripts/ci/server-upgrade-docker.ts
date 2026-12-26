/**
 * The container of `docs/server.md` with a life in its three volumes, updated as the page says and brought back.
 *
 *     sudo bun scripts/ci/server-upgrade-docker.ts --from <image of today> --to <new image> --next <newer image> [--megabytes 3000]
 *
 * The images are ones that this machine has. They are pushed one after the other under one name to a registry that
 * runs here, and `compose.yaml` pulls them from it, as it does from the one of the releases. It takes port 7337 and
 * `/workspace`, so it runs on a machine of a workflow only.
 */
import { Database } from 'bun:sqlite';
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import type { ProviderId } from '../../packages/contracts/src/index.ts';
import { connect } from '../../packages/core/src/client.ts';
import type { CoreEndpoint } from './desktop-smoke-endpoint.ts';
import { listen, said, Server, told, until, type Said } from './server-upgrade-owner.ts';
import { Story, tell } from './server-upgrade-story.ts';

const { values } = parseArgs({ options: { from: { type: 'string' }, to: { type: 'string' }, next: { type: 'string' }, megabytes: { type: 'string' } } });
if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('It takes port 7337 and /workspace: it runs in a workflow only');
if (!values.from || !values.to || !values.next) throw new Error('Expected --from, --to and --next, three images');
const IMAGE = 'localhost:5000/boite-server:nightly', folder = '/srv/boite';

class Container extends Server {
  // By this name, since what comes from outside of a container is no link of its own machine.
  constructor() { super('localhost', 7337, { old: '' }); }

  compose = (...words: string[]): Promise<Said> => said('docker', 'compose', '--project-directory', folder, ...words);
  /** As the page has it. */
  override core = (...words: string[]): Promise<Said> => this.compose('exec', '-T', 'boite-server', 'boite-server', ...words);
  override cli = (...words: string[]): Promise<Said> => this.compose('exec', '-T', 'boite-server', '/opt/boite-cli/boite', ...words);
  override log = (): Promise<Said> => this.compose('logs', '--no-color', '--tail', '80');
  inside = (script: string): Promise<Said> => this.compose('exec', '-T', 'boite-server', 'sh', '-c', script);

  override async endpoint(): Promise<CoreEndpoint> {
    const { code, text } = await this.inside('cat /data/core.json');
    if (code !== 0) throw new Error(text);
    return { ...JSON.parse(text) as CoreEndpoint, host: this.host };
  }

  override async state(say: (what: string, seen: string | Said) => void): Promise<void> {
    say('docker compose ps', await this.compose('ps', '--format', '{{.Image}} {{.Status}}'));
    say('the processes', await this.compose('top'));
    say('files that are not of its account', await this.inside('find /data /home/node /workspace ! -user node -printf "%u %p\\n" | head -20; ls -ln /data; du -sh /data'));
  }
}

const server = new Container(), story = new Story(server);

async function publishes(image: string): Promise<void> {
  await told('docker', 'tag', image, IMAGE);
  await told('docker', 'push', '-q', IMAGE);
  // Only the registry has it, as where a person pulls it.
  await told('docker', 'rmi', IMAGE);
}

/** What Docker thinks of the container, from second to second, each time that it is something else. */
function watched(): () => string {
  const seen: string[] = [], since = performance.now();
  let over = false;
  void (async () => {
    while (!over) {
      const { text } = await said('docker', 'inspect', '-f', '{{.State.Status}} {{.State.Health.Status}} {{.RestartCount}}', 'boite-boite-server-1');
      if (!seen.at(-1)?.endsWith(` ${text}`)) seen.push(`${((performance.now() - since) / 1000).toFixed(1)} s ${text}`);
      await Bun.sleep(200);
    }
  })();
  return () => { over = true; return seen.join('\n'); };
}

async function comes(image: string, words = story.life.words, before?: () => Promise<Said>): Promise<void> {
  await publishes(image);
  const silence = listen(server.url), health = watched();
  if (before) story.note('before it', await before());
  story.note('docker compose pull', await server.compose('--progress', 'quiet', 'pull'));
  story.note('docker compose up -d', await server.compose('--progress', 'plain', 'up', '-d'));
  // The one before is gone once that is done.
  await story.comes(undefined, silence, words);
  story.say('seen', 'what Docker says', health());
}

type Row = Record<string, string | number | null>;

/** Copies of one conversation with long answers in the journal of a core that is stopped, as one that was used for months has them. */
async function swells(megabytes: number): Promise<string> {
  const db = new Database(join(await told('docker', 'volume', 'inspect', '-f', '{{.Mountpoint}}', 'boite_boite-data'), 'journal.db'));
  const one = (table: string, id: string): Row => db.query(`SELECT * FROM ${table} WHERE ${table === 'threads' ? 'id' : 'thread_id'} = ? LIMIT 1`).get(id) as Row;
  const puts = (table: string, row: Row): void => void db.query(`INSERT INTO ${table} (${Object.keys(row).join()}) VALUES (${Object.keys(row).map(() => '?').join()})`).run(...Object.values(row));
  const id = (was: unknown, count: number): string => String(was).slice(0, -8) + String(count).padStart(8, '0');
  const talk = story.life.talk, thread = one('threads', talk), turn = one('turns', talk), message = one('messages', talk), words = 'the fence of the garden is green again and nobody painted it since march '.split(' ');
  const long = (from: number): string => Array.from({ length: 7000 }, (_, at) => words[(from * 31 + at * at) % words.length]! + ((from + at) % 97 === 0 ? from : '')).join(' ');
  const each = 40 * 40_000, threads = Math.ceil(megabytes * 1e6 / each);
  for (let at = 0; at < threads; at += 1) db.transaction(() => {
    const thread_id = id(thread.id, at);
    puts('threads', { ...thread, id: thread_id, title: `Long ago ${at}`, created_at: Number(thread.created_at) - at * 60_000, updated_at: Number(thread.updated_at) - at * 60_000 });
    for (let nth = 0; nth < 40; nth += 1) {
      const turn_id = id(turn.id, at * 40 + nth);
      if (nth % 2 === 0) puts('turns', { ...turn, id: turn_id, thread_id });
      puts('messages', { ...message, id: id(message.id, at * 40 + nth), thread_id, turn_id: nth % 2 === 0 ? turn_id : id(turn.id, at * 40 + nth - 1), role: nth % 2 === 0 ? 'user' : 'assistant', parts: JSON.stringify([{ type: 'text', text: long(at * 40 + nth) }]) });
    }
  })();
  db.exec('PRAGMA wal_checkpoint(TRUNCATE)');
  db.close();
  return `${threads} conversations of 40 messages more`;
}

const stays = async (name: string, away: () => Promise<Said>): Promise<void> => {
  const work = await story.atWork(name.replaceAll(' ', '-'));
  story.step = name;
  const silence = listen(server.url), words = story.life.words, { version } = await server.arrives(undefined);
  story.note(name, await away());
  await story.comes(version, silence, words);
  await story.cutIn(work, name.startsWith('docker kill') ? 'none' : 'time');
};

/** The agents of the page Providers: those that were brought there, by the name and the version that the page has. */
const brought = new Map<string, string>();
/** What an agent answered that does not update itself where the image has it: no fault of a core that hears the same as the other. */
const refused = new Map<string, string>();

/** One that the image has is updated, and one that it has not is installed. Nobody signs in to any. */
async function brings(updated: ProviderId): Promise<string> {
  const { client } = story.life, stands = async () => (await client.call('providers.updates', {})).find(({ providerId }) => providerId === updated)!;
  await client.call('providers.updates', { refresh: true });
  const { current, latest, pending } = await stands();
  if (pending) {
    await client.call('providers.update', { providerId: updated });
    const { state, message } = await until(`${updated} ${latest}`, 240, async () => {
      const now = await stands();
      if (now.state !== 'failed' && (now.state !== 'idle' || now.current !== latest)) throw new Error(`${now.state} ${now.current}`);
      return now;
    });
    if (state === 'failed') {
      const said = message ?? '', before = refused.get(updated);
      if (before === undefined ? story.step !== 'the one of today' : before !== said) throw new Error(`${updated} stays at ${current}: ${said}`);
      refused.set(updated, said);
    }
  }
  brought.set(updated, (await stands()).current!);
  const absent = (await client.call('providers.list', {})).loaded.flatMap(({ id, install }) => install?.state === 'absent' ? [{ id, bytes: install.archiveBytes }] : []);
  const least = absent.toSorted((one, other) => one.bytes - other.bytes)[0];
  if (least) {
    await client.call('providers.install', { providerId: least.id });
    brought.set(least.id, await until(least.id, 240, async () => {
      const install = (await client.call('providers.list', {})).loaded.find(({ id }) => id === least.id)!.install!;
      if (install.state === 'failed') throw new Error(install.message);
      return install.state === 'installed' ? install.version : undefined;
    }));
  }
  return `${updated} from ${current} to ${brought.get(updated)}${refused.has(updated) ? ` of ${latest}: ${refused.get(updated)}` : ''}${least ? `, and ${least.id} ${brought.get(least.id)} was installed` : ''}`;
}

async function hasThem(): Promise<string> {
  const { client } = story.life;
  await client.call('providers.updates', { refresh: true });
  const updates = await client.call('providers.updates', {}), { loaded } = await client.call('providers.list', {});
  for (const [name, version] of brought) {
    const install = loaded.find(({ id }) => id === name)?.install;
    const is = install?.state === 'installed' ? install.version : updates.find(({ providerId }) => providerId === name)?.current;
    if (is !== version) throw new Error(`${name} is ${is}, not ${version}`);
  }
  const { text } = await server.inside('for one in claude codex pi opencode; do echo "$(command -v $one) $($one --version 2>&1 | head -1)"; done');
  return `${[...brought].map(one => one.join(' ')).join(', ')}\n${text}`;
}

/** Folders of the host in place of the volumes, each time with what else a person may ask of Docker: a turn is had there. */
async function apart(image: string, name: string, account: string, ...options: string[]): Promise<string> {
  const at = await told('mktemp', '-d', '/srv/apart.XXXX'), own = (part: string): string => join(at, part);
  for (const part of ['data', 'home', 'workspace', 'workspace/shed']) mkdirSync(own(part));
  await told('chown', '-R', account, at);
  await told('docker', 'run', '-d', '--name', name, '-p', '127.0.0.1:7444:7337', '-e', 'BOITE_ECHO=1', '-e', 'BOITE_TELEMETRY_URL=',
    '-v', `${own('data')}:/data`, '-v', `${own('home')}:/home/node`, '-v', `${own('workspace')}:/workspace`, ...options, image);
  try {
    const client = await until('its core', 30, async () => connect('http://localhost:7444', (JSON.parse(readFileSync(own('data/core.json'), 'utf8')) as CoreEndpoint).token));
    const projectId = (await client.call('projects.add', { path: '/workspace/shed' })).id, accountId = (await client.call('accounts.list', {})).find(({ providerId }) => providerId === 'echo')!.id;
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'echo', accountId, title: 'The shed' });
    await client.call('turns.start', { threadId, prompt: '[spawn:sh -c "id -u > /workspace/shed/who"] painted' });
    await until('its turn', 30, async () => (await client.call('threads.get', { threadId })).turns.some(({ status }) => status === 'done'));
    client.close();
    const health = await said('docker', 'exec', name, 'bun', '/app/healthcheck.ts'), pair = await said('docker', 'exec', name, 'boite-server', 'pair');
    if (health.code !== 0 || pair.code !== 0) throw new Error(`the health check: ${health.text}\nboite-server pair: ${pair.text}`);
    return `${client.core.version} had a turn as ${readFileSync(own('workspace/shed/who'), 'utf8').trim()}, is healthy and pairs`;
  } catch (error) {
    throw new Error(`${(error as Error).message}\n${(await said('docker', 'logs', '--tail', '20', name)).text}`);
  } finally { await said('docker', 'rm', '-f', name); }
}

process.exit(await tell(story, async () => {
  for (const [what, image] of [['the one of today', values.from!], ['the new one', values.to!]] as const) {
    story.step = `${what}, folders of the host`;
    await story.check('as the page says', () => apart(image, 'as-it-says', '1000:1000'));
    await story.check('--read-only', () => apart(image, 'read-only', '1000:1000', '--read-only', '--tmpfs', '/tmp'));
    await story.check('--user', () => apart(image, 'another-account', '1234:1234', '--user', '1234:1234'));
    await story.check('--cap-drop ALL, no new privileges', () => apart(image, 'held', '1000:1000', '--cap-drop', 'ALL', '--security-opt', 'no-new-privileges'));
  }
  story.step = 'the one of today';
  await told('docker', 'run', '-d', '-p', '5000:5000', '--name', 'registry', 'registry:2');
  await until('the registry', 20, async () => (await fetch('http://localhost:5000/v2/')).ok);
  await publishes(values.from!);
  mkdirSync(folder, { recursive: true });
  copyFileSync(join(import.meta.dir, '../../compose.yaml'), join(folder, 'compose.yaml'));
  writeFileSync(join(folder, '.env'), `BOITE_IMAGE=${IMAGE}\n`);
  // The agent of the tests, and nobody told of it.
  writeFileSync(join(folder, 'compose.override.yaml'), 'services:\n  boite-server:\n    environment:\n      BOITE_ECHO: "1"\n      BOITE_TELEMETRY_URL: ""\n');
  story.note('docker compose up -d', await server.compose('--progress', 'plain', 'up', '-d'));
  // The repositories are at the same place here, for what is written there from outside.
  process.umask(0);
  mkdirSync('/workspace');
  await told('mount', '--bind', (await told('docker', 'volume', 'inspect', '-f', '{{.Mountpoint}}', 'boite_boite-workspace')), '/workspace');
  mkdirSync('/workspace/life');
  await story.lives('/workspace/life');
  await story.state();
  const today = story.life.words;
  await story.check('agents of the page Providers', () => brings('codex'));
  await story.check('an agent that updates itself', () => brings('pi'));

  let work = await story.atWork('first');
  story.step = 'the new one';
  if (values.megabytes) {
    story.note('docker compose stop', await server.compose('stop'));
    story.say('seen', 'the journal', await swells(Number(values.megabytes)));
  }
  const since = performance.now();
  await comes(values.to!);
  await story.cutIn(work);
  await story.check('the agents that were brought', hasThem);
  await story.check('an agent that updates itself', () => brings('pi'));
  if (values.megabytes) await story.check('all of it came', async () => {
    await until('the last of it', 900, async () => /import: \d+ conversations with/.test((await server.compose('logs', '--no-color')).text));
    return `${Math.round((performance.now() - since) / 1000)} s after its start; ${(await server.compose('logs', '--no-color')).text.split('\n').filter(line => line.includes('import: ')).join('\n')}\n${(await server.inside('cat /sys/fs/cgroup/memory.peak /sys/fs/cgroup/memory.events; ls -l /data; df -h /data')).text}`;
  });
  await story.state();
  for (const word of ['check', 'channel', 'update', 'cancel']) story.note(`boite server ${word}`, await server.cli('server', word));

  await stays('docker stop, docker start', async () => { await told('docker', 'stop', 'boite-boite-server-1'); return said('docker', 'start', 'boite-boite-server-1'); });
  await stays('docker kill, docker start', async () => { await told('docker', 'kill', 'boite-boite-server-1'); return said('docker', 'start', 'boite-boite-server-1'); });
  await stays('docker compose restart', () => server.compose('restart'));

  work = await story.atWork('second');
  story.step = 'the next one';
  await comes(values.next!);
  await story.cutIn(work);
  await story.check('the agents that were brought', hasThem);
  await story.state();

  story.step = 'back to the one of today';
  await comes(values.from!, today, () => server.compose('stop'));
  await story.check('the agents that were brought', hasThem);
  await story.state();
}) ? 0 : 1);
