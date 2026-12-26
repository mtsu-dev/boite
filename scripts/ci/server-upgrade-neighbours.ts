/** Two servers of one person that drive each other, of which one is a version ahead for a while. */
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import type { AccountId, ProjectId, ThreadId } from '../../packages/contracts/src/index.ts';
import { offer } from './server-upgrade-feed.ts';
import { said, Server, told, unitOfPage, until } from './server-upgrade-owner.ts';
import type { Story } from './server-upgrade-story.ts';
import { looks } from './server-upgrade-window.ts';

const must = (truth: unknown, what: string): void => { if (!truth) throw new Error(what); };

/** One of the two. */
export class End {
  client!: CoreClient;
  coreId!: string;
  project!: ProjectId;
  account!: AccountId;
  thread!: ThreadId;

  constructor(readonly server: Server, readonly name: string) {}

  async starts(archive: string): Promise<void> {
    const { server } = this;
    await server.unpack(archive);
    const unit = unitOfPage(server.host, server.port).replaceAll('lib/boite/', `lib/${server.name}/`).replace('=build-server', `=${this.name}`)
      .replace(/^ExecStart=.*$/m, line => `${line} --data-dir ${server.data}`).replace('[Service]\n', `[Service]\nEnvironment=BOITE_SERVER_SERVICE=${server.name}.service\n`);
    await server.service(unit);
    await this.answers();
  }

  async answers(version?: string): Promise<string> {
    const { core, version: found } = await this.server.arrives(version, 120);
    this.client = await connect(this.server.url, core.token);
    return found;
  }

  async lives(repository: string): Promise<void> {
    await this.client.call('settings.set', { coordinationReach: 'group', groupThreads: true } as never);
    this.project = (await this.client.call('projects.add', { path: repository })).id;
    this.account = (await this.client.call('accounts.list', {})).find(({ providerId }) => providerId === 'echo')!.id;
    this.thread = await this.conversation('The shed');
    await talk(this.client, this.thread, 'I paint the shed');
  }

  async conversation(title: string, more: object = {}): Promise<ThreadId> {
    return (await this.client.call('threads.create', { projectId: this.project, providerId: 'echo', accountId: this.account, title, ...more })).id;
  }
}

const textOf = async (client: CoreClient, threadId: ThreadId): Promise<string> =>
  (await client.call('threads.get', { threadId })).messages.map(({ role, parts }) => `${role}: ${parts.map(part => part.type === 'text' ? part.text : `[${part.type}]`).join('')}`).join('\n');

async function talk(client: CoreClient, threadId: ThreadId, prompt: string): Promise<void> {
  await client.call('threads.subscribe', { threadId });
  const before = (await textOf(client, threadId)).split('\n').length;
  await client.call('turns.start', { threadId, prompt });
  await until(`an answer to "${prompt}"`, 30, async () => {
    const { status } = await client.call('threads.get', { threadId }), lines = (await textOf(client, threadId)).split('\n').slice(before);
    return status === 'idle' && lines.some(line => line.startsWith('assistant: ')) && lines.join('\n').includes(prompt);
  });
}

/** The app of one at the other, let in by a ticket. */
async function visits(from: End, to: End): Promise<CoreClient> {
  const { ticket, url } = await from.client.call('group.ticket', { coreId: to.coreId });
  return connect(url, '', { ticket, client: { name: 'desktop', version: '0' } });
}

async function writes(from: End, to: End, words: string): Promise<string> {
  const call = (client: CoreClient, method: string, params: object): Promise<any> => client.call(method as never, params as never);
  const { id } = await call(from.client, 'collaboration.send', { threadId: from.thread, to: { coreId: to.coreId, threadId: to.thread }, text: words, requestId: crypto.randomUUID() });
  await until('the letter there', 40, async () => (await textOf(to.client, to.thread)).includes(words));
  return until('word that it came', 40, async () => {
    const { messages } = await call(from.client, 'collaboration.get', { threadId: from.thread }), { status } = messages.find((one: { id: string }) => one.id === id);
    return status === 'delivered' ? 'read there, and known here' : undefined;
  });
}

const files = async (cwd: string): Promise<string> => told('sh', '-c', `cd "${cwd}" && git status --porcelain=v1 && git rev-parse HEAD && cat src.txt staged.txt new.bin | sha256sum`);

/** A conversation goes to the other machine with what it says and its files, and has a turn there. */
async function goes(from: End, to: End, thread: ThreadId, words: string): Promise<ThreadId> {
  const targets = await from.client.call('threads.moveMachines', { threadId: thread }), target = targets.find(({ coreId }) => coreId === to.coreId);
  must(target, `no machine has the project: ${JSON.stringify(targets)}`);
  const before = await files((await from.client.call('threads.get', { threadId: thread })).cwd!);
  await from.client.call('threads.moveToMachine', { threadId: thread, coreId: to.coreId, projectId: target!.projectId });
  const moved = await until('its move', 60, async () => {
    const { machineMove } = await from.client.call('threads.get', { threadId: thread });
    if (machineMove?.status === 'failed') throw new Error(`it failed: ${machineMove.reason}`);
    return machineMove?.status === 'moved' ? machineMove.thread.threadId as ThreadId : undefined;
  });
  const after = await files((await to.client.call('threads.get', { threadId: moved })).cwd!);
  must(before === after, `its files were\n${before}\nand are\n${after}`);
  must((await textOf(to.client, moved)).includes(words), `"${words}" is not there: ${await textOf(to.client, moved)}`);
  await talk(to.client, moved, 'What now?');
  return moved;
}

/** A mochi moves to the other machine with what it knows, and its conversation answers there. */
async function mochiGoes(from: End, to: End, agentId: string, note: string): Promise<string> {
  const preview = await from.client.call('agents.move.preview', { agentId, machine: to.coreId });
  // What it was given to do in its first turn may still be at work.
  const requestId = crypto.randomUUID();
  const there = await until('its move', 40, () => from.client.call('agents.move', { agentId, machine: to.coreId, requestId }));
  const { profiles } = await from.client.call('agents.snapshot', {});
  must(!profiles.some(({ id }) => id === agentId), 'it is still here too');
  must((await to.client.call('agents.brain.get', { agentId: there.agentId })).memory.includes(note), 'its note did not come');
  const { triggers, routines } = await to.client.call('agents.snapshot', {}) as unknown as { triggers: { agentId: string }[]; routines: { agentId: string }[] };
  await until('its conversation at rest', 30, async () => (await to.client.call('threads.get', { threadId: there.threadId as ThreadId })).status === 'idle');
  await talk(to.client, there.threadId as ThreadId, 'Are you there?');
  const own = (list: { agentId: string }[]): number => list.filter(one => one.agentId === there.agentId).length;
  return `${there.agentId}|${own(routines)} routines and ${own(triggers)} triggers with it, ${preview.brain.files} files of its brain`;
}

let scribes = 0;

/** All that two machines of a person do with each other, both ways. */
async function together(story: Story, one: End, two: End): Promise<void> {
  const ways = [[one, two], [two, one]] as const;
  for (const [from, to] of ways) {
    await story.check(`${from.name} sees ${to.name}`, async () => {
      const { cores } = (await from.client.call('group.get', {}))!, other = cores.find(({ coreId }) => coreId === to.coreId);
      must(cores.length === 2 && other, `its group has ${cores.map(({ name }) => name).join(', ')}`);
      return `${other!.name} (${other!.os ?? 'no system'}) at ${other!.addresses.length} addresses`;
    });
    await story.check(`the app of ${from.name} opens ${to.name}`, async () => {
      const app = await visits(from, to);
      try {
        await talk(app, to.thread, `Said from ${from.name}`);
        const update = await app.call('core.updateStatus', {});
        return `it is ${app.principal}, had a turn there, and its card of updates says ${update.mode} ${update.phase} ${update.currentVersion} ${update.error ?? ''}`;
      } finally { app.close(); }
    });
    await looks(story, from, to);
    await story.check(`a letter of ${from.name}`, () => writes(from, to, `Is the shed blue, ${to.name}? ${crypto.randomUUID()}`));
  }
  await story.check('a conversation goes there and comes back', async () => {
    const thread = await one.conversation('The door', { worktree: {} });
    await talk(one.client, thread, 'I paint the door');
    const { cwd } = await one.client.call('threads.get', { threadId: thread });
    writeFileSync(join(cwd!, 'src.txt'), 'one\r\n2\nthree');
    writeFileSync(join(cwd!, 'staged.txt'), 'staged\n');
    await told('git', '-C', cwd!, 'add', 'staged.txt');
    writeFileSync(join(cwd!, 'new.bin'), Buffer.alloc(3 << 20, 7));
    const there = await goes(one, two, thread, 'I paint the door');
    await goes(two, one, there, 'I paint the door');
    return 'with its files, and a turn on each side';
  });
  await story.check('a mochi goes there and comes back', async () => {
    const asked = await one.client.call('agents.create', { threadId: one.thread, name: `Scribe ${scribes += 1}`, domain: 'Keeps the notes in order' });
    const { agent, threadId } = 'agent' in asked ? asked : await one.client.call('agents.create.approve', { threadId: one.thread, questionId: asked.questionId });
    await until('its first turn', 30, async () => {
      const { status, turns } = await one.client.call('threads.get', { threadId: threadId! });
      return status === 'idle' && turns.some(turn => turn.status === 'done');
    });
    await one.client.call('agents.memory.note', { agentId: agent.id, text: 'The printer is on the second floor.' });
    const [there, seen] = (await mochiGoes(one, two, agent.id, 'second floor')).split('|');
    const [, again] = (await mochiGoes(two, one, there!, 'second floor')).split('|');
    return `there ${seen}; here ${again}`;
  });
}

/** The card of one machine in the app of the other: its button updates it. */
async function updates(story: Story, from: End, to: End, archive: string, version: string): Promise<void> {
  const app = await visits(from, to);
  offer(join(homedir(), 'offers'), [archive]);
  const found = await app.call('core.updateStatus', { refresh: true });
  if (found.version !== version) story.failed += 1;
  story.say(found.version === version ? 'ok' : 'FAILS', `the card of ${to.name} in the app of ${from.name}`, `${found.mode} ${found.phase} ${found.version} ${found.error ?? ''}`);
  await app.call('core.updateInstall', { version }).finally(() => app.close());
  story.say('ok', 'it updates', await to.answers(version));
}

export async function neighbours(story: Story, one: Server, other: Server, archives: { old: string; new: string }, version: string, first: 'one' | 'two'): Promise<void> {
  const [here, there] = [new End(one, 'Attic'), new End(other, 'Cellar')];
  story.step = 'both of today';
  offer(join(homedir(), 'offers'), [archives.old]);
  const repository = join(homedir(), 'shed');
  mkdirSync(repository);
  await told('sh', '-c', `cd "${repository}" && git init -q -b main && git config --global user.name Ada && git config --global user.email ada@example.com && echo one > src.txt && git add . && git commit -qm "chore: begin" && git clone -q . ../shed-there`);
  await Promise.all([here.starts(archives.old), there.starts(archives.old)]);
  await Promise.all([here.lives(repository), there.lives(join(homedir(), 'shed-there'))]);
  // A nightly that is a server goes to Release unless its person says that it stays.
  for (const { client } of [here, there]) await client.call('core.updateChannel', { channel: 'nightly', consent: true });
  await here.client.call('group.create', { name: 'Home' });
  const { invite } = await here.client.call('group.invite', {}), file = join(homedir(), 'invite');
  writeFileSync(file, invite);
  // As the page says, with the invitation on standard input.
  const joined = await said('sh', '-c', `"${other.place}/boite-core" group join --data-dir "${other.data}" < "${file}"`);
  story.note('boite-core group join', { ...joined, text: joined.text.replaceAll(readFileSync(file, 'utf8'), 'the invitation') });
  there.coreId = (await there.client.call('group.get', {}))!.self;
  here.coreId = (await here.client.call('group.get', {}))!.self;
  await together(story, here, there);
  const [ahead, behind] = first === 'one' ? [here, there] : [there, here];
  story.step = `${ahead.name} is new, ${behind.name} is of today`;
  await updates(story, behind, ahead, archives.new, version);
  await together(story, here, there);
  await together(story, there, here);
  story.step = 'both are new';
  await updates(story, ahead, behind, archives.new, version);
  await together(story, here, there);
}
