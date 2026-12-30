/** What a person did in the installed app before its update, and whether all of it is there and works after. */
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import type { AccountId, Attachment, ProjectId, ThreadId } from '../../packages/contracts/src/index.ts';
import type { CoreEndpoint } from './desktop-smoke-endpoint.ts';

export type Check = (what: string, work: () => Promise<string>) => Promise<void>;
/** What was said, in order, by conversation. */
type Words = Map<ThreadId, string[]>;

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const FILES: Attachment[] = [
  { kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'pixel.png' },
  { kind: 'file', mimeType: 'text/plain', data: Buffer.from('The list of the week\n').toString('base64'), name: 'list.txt' },
];
const NOTE = 'The printer is on the second floor.';
const TODO = 'Water the plants';
const QUEUED = 'And after that, the garden';
const LONG = 'Paint the fence';
const RETENTION = 77;
const DOOR = 'door-code-of-the-shed-4711';

const must = (truth: unknown, what: string): void => { if (!truth) throw new Error(what); };
const url = ({ host = '127.0.0.1', port }: CoreEndpoint): string => `http://${host}:${port}`;
/** Whether a secret goes to it: it is on this machine, or on its tailnet. */
export const isSealed = (host = '127.0.0.1'): boolean => /^(127|100)\./.test(host);
const digest = (value: string): string => createHash('sha256').update(value).digest('hex').slice(0, 12);

/** An MCP server whose version says which secret it was started with. */
const SERVER = `
const version = require('node:crypto').createHash('sha256').update(process.env.DOOR_CODE ?? '').digest('hex').slice(0, 12);
require('node:readline').createInterface({ input: process.stdin }).on('line', line => {
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) return;
  const result = method === 'initialize' ? { protocolVersion: params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: 'shed', version } }
    : method === 'tools/list' ? { tools: [{ name: 'open', description: 'Opens the shed', inputSchema: { type: 'object' } }] } : {};
  console.log(JSON.stringify({ jsonrpc: '2.0', id, result }));
});`;

export class Life {
  talk!: ThreadId;
  away!: ThreadId;
  mochi!: { id: string; thread: ThreadId };
  words!: Words;
  #project!: ProjectId;
  #account!: AccountId;
  #device!: string;
  #server!: string;
  #key = '';
  /** The secret of the MCP server. None travels to a server over a link that is not encrypted. */
  readonly #door: string;

  private constructor(readonly directory: string, public core: CoreEndpoint, public client: CoreClient) { this.#door = isSealed(core.host) ? DOOR : ''; }

  static async begin(directory: string, core: CoreEndpoint): Promise<Life> {
    const life = new Life(directory, core, await connect(url(core), core.token));
    await life.#live();
    return life;
  }

  async #live(): Promise<void> {
    const { client } = this, folder = join(this.directory, "Projet d'équipe été");
    mkdirSync(folder);
    this.#project = (await client.call('projects.add', { path: folder })).id;
    const account = (await client.call('accounts.list', {})).find(({ providerId }) => providerId === 'echo');
    must(account, 'there is no echo account');
    this.#account = account!.id;
    await client.call('settings.set', { threadDeletionRetentionDays: RETENTION });
    this.talk = await this.conversation('Talk');
    this.away = await this.conversation('Put away');
    await this.turn(this.talk, 'Good morning', FILES);
    await this.turn(this.away, 'Good evening');
    await client.call('threads.archive', { threadId: this.away });
    await client.call('todos.add', { threadId: this.talk, text: TODO });
    this.#device = await this.#pair();
    this.mochi = await this.#mochi();
    await client.call('agents.memory.note', { agentId: this.mochi.id, text: NOTE });
    const script = join(this.directory, 'shed.cjs');
    writeFileSync(script, SERVER);
    this.#server = (await client.call('mcp.save', {
      name: 'shed', transport: 'stdio', enabled: true, scope: 'global', projectIds: [], command: process.execPath, args: [script], secretEnv: this.#door ? { DOOR_CODE: DOOR } : {},
    })).id;
    await this.#shed();
    if (this.#door) [this.#key = ''] = (await client.call('secrets.protect', { threadId: this.talk, values: ['a-key-that-was-pasted-1234'], lifetime: 'conversation' })).refs;
    this.words = await this.#said();
  }

  async conversation(title: string): Promise<ThreadId> {
    const { id } = await this.client.call('threads.create', { projectId: this.#project, providerId: 'echo', accountId: this.#account, title });
    await this.client.call('threads.subscribe', { threadId: id });
    return id;
  }

  /** A turn from its prompt to its end. */
  async turn(threadId: ThreadId, prompt: string, attachments?: Attachment[]): Promise<void> {
    await this.client.call('threads.subscribe', { threadId });
    const finished = this.client.next('turn.finished', turn => turn.threadId === threadId, 30_000);
    await this.client.call('turns.start', { threadId, prompt, attachments });
    const { status } = await finished;
    must(status === 'done', `the turn "${prompt}" ended with ${status}`);
    must((await this.#read(threadId)).at(-1)?.includes(prompt), `"${prompt}" had no answer`);
  }

  async #pair(): Promise<string> {
    const { grant } = await this.client.call('pairing.grant', {});
    const phone = await connect(url(this.core), '', { grant, client: { name: 'pwa', version: '0' } });
    phone.close();
    must(phone.session, 'the device got no token');
    return phone.session!.token;
  }

  async #mochi(): Promise<Life['mochi']> {
    const { client, talk: threadId } = this;
    const asked = await client.call('agents.create', { threadId, name: 'Scribe', domain: 'Keeps the notes in order' });
    const { agent, threadId: thread } = 'agent' in asked ? asked : await client.call('agents.create.approve', { threadId, questionId: asked.questionId });
    must(thread, 'the mochi has no conversation');
    // It introduces itself in a first turn, and the agent that asked for it hears of the approval in another.
    const heard = async (): Promise<boolean> => 'agent' in asked || (await client.call('threads.get', { threadId })).status === 'idle'
      && (await this.#read(threadId)).some(line => /^assistant: [^]*approved: /.test(line));
    for (const deadline = Date.now() + 30_000; ; await Bun.sleep(100)) {
      const { status, turns } = await client.call('threads.get', { threadId: thread! });
      if (status === 'idle' && turns.some(turn => turn.status === 'done') && await heard()) return { id: agent.id, thread: thread! };
      must(Date.now() < deadline, 'the mochi did not introduce itself, or who asked for it did not hear of it');
    }
  }

  async #shed(): Promise<string> {
    const { ok, serverVersion, error } = await this.client.call('mcp.test', { id: this.#server });
    must(ok && serverVersion === digest(this.#door), `the MCP server was not started with its secret: ${error ?? serverVersion}`);
    return `an MCP server starts with ${this.#door ? 'its' : 'no'} secret`;
  }

  async #read(threadId: ThreadId): Promise<string[]> {
    const { messages } = await this.client.call('threads.get', { threadId });
    return messages.map(({ role, parts }) => `${role}: ${parts.map(part => part.type === 'text' ? part.text : `[${part.type}]`).join('')}`);
  }

  /** The turn that is under way there. */
  async underWay(threadId: ThreadId): Promise<string> {
    const { turns, status } = await this.client.call('threads.get', { threadId });
    const last = turns.find(turn => turn.status === 'running');
    must(last && status === 'running', `nothing runs there: it is ${status}, its turns ${turns.map(turn => turn.status).join(', ')}`);
    return last!.id;
  }

  async #said(): Promise<Words> {
    return new Map(await Promise.all([this.talk, this.away].map(async id => [id, await this.#read(id)] as const)));
  }

  /** How many agents began to work before that door. */
  began(door: string): number {
    return existsSync(`${door}.began`) ? readFileSync(`${door}.began`, 'utf8').trim().split('\n').length : 0;
  }

  /**
   * A turn whose agent works until `door` is opened, and unless nothing is to follow a prompt that waits behind it.
   * It is back once the agent is at work: one that has not begun is started again by the next core.
   */
  async busy(door: string, followed = true): Promise<ThreadId> {
    const windows = process.platform === 'win32', script = `${door}${windows ? '.cmd' : '.sh'}`;
    writeFileSync(script, windows
      ? `@echo off\r\necho began>> "${door}.began"\r\n:again\r\nif exist "${door}" exit /b 0\r\nping -n 2 127.0.0.1 >nul\r\ngoto again\r\n`
      : `echo began >> "${door}.began"\nwhile [ ! -e "${door}" ]; do sleep 0.2; done\n`);
    const threadId = await this.conversation('At work'), before = this.began(door);
    await this.client.call('turns.start', { threadId, prompt: `${LONG} [spawn:${windows ? script : `sh ${script}`}] painted` });
    for (const deadline = Date.now() + 30_000; this.began(door) === before; await Bun.sleep(50)) must(Date.now() < deadline, 'its agent does not begin');
    if (!followed) return threadId;
    const { status } = await this.client.call('composer.enqueue', { threadId, prompt: QUEUED, clientRequestId: crypto.randomUUID() });
    must(status === 'queued', `the prompt behind a running turn is ${status}`);
    return threadId;
  }

  /** What another core gives for all this. `words` are those to find again. */
  async goesOn(check: Check, core: CoreEndpoint, words: Words): Promise<void> {
    const before = this.core;
    this.core = core;
    this.client = await connect(url(core), core.token);
    const { client } = this;
    await check('its clients keep their address and token', async () => {
      must(core.port === before.port && core.token === before.token, 'the port or the token changed');
      return `port ${core.port}`;
    });
    await check('the conversations are as they were', async () => {
      const listed = new Map((await client.call('threads.list', { includeArchived: true })).map(({ id, archived }) => [id, archived]));
      must(listed.get(this.talk) === false && listed.get(this.away) === true, 'one is missing, or is not where it was');
      const now = await this.#said();
      for (const [id, said] of words) must(JSON.stringify(now.get(id)) === JSON.stringify(said), `it said ${JSON.stringify(said)}, now ${JSON.stringify(now.get(id))}`);
      return `${[...words.values()].flat().length} messages in ${words.size}, one of them archived`;
    });
    await check('its attachments open', () => this.#attachments());
    await check('what was deleted stays as long', async () => {
      // A core that has one choice in the place of these days keeps it for good, which it says with 0.
      const { threadDeletionRetentionDays: days } = await client.call('settings.get', {});
      must(days === RETENTION || days === 0, `it is ${days} days`);
      return days === 0 ? 'for good' : `${days} days`;
    });
    await check('the todo', async () => {
      const todos = await client.call('todos.list', { threadId: this.talk });
      must(todos.length === 1 && todos[0]!.text === TODO && todos[0]!.status === 'open', JSON.stringify(todos));
      return TODO;
    });
    await check('the mochi and its note', async () => {
      const { profiles } = await client.call('agents.snapshot', {});
      must(profiles.some(({ id, name }) => id === this.mochi.id && name === 'Scribe'), 'it is not there');
      must((await client.call('agents.brain.get', { agentId: this.mochi.id })).memory.includes(NOTE), 'its note is gone');
      return NOTE;
    });
    await check('the secret', () => this.#shed());
    await check('a pasted key ends with its core', async () => {
      const { held } = await client.call('secrets.held', {});
      const used = await client.call('secrets.use', { threadId: this.talk, ref: this.#key, use: { action: 'write', path: 'key.env', key: 'KEY' } })
        .then(() => 'it was used', (error: Error) => error.message);
      must(held.length === 0 && used !== 'it was used', `${held.length} held, ${used}`);
      return used;
    });
    await check('another turn in each conversation', async () => {
      await client.call('threads.archive', { threadId: this.away, archived: false });
      for (const id of [this.talk, this.away, this.mochi.thread]) await this.turn(id, 'Still there?');
      await client.call('threads.archive', { threadId: this.away });
      return 'three turns';
    });
    await check('the paired device', () => this.#phone());
    this.words = await this.#said();
  }

  async #attachments(): Promise<string> {
    const { messages } = await this.client.call('threads.get', { threadId: this.talk });
    const message = messages.find(({ role }) => role === 'user')!;
    for (const file of FILES) {
      const partIndex = message.parts.findIndex(({ type }) => type === file.kind);
      must(partIndex >= 0, `the message has no ${file.kind}`);
      const { data } = await this.client.call('messages.attachment', { threadId: this.talk, messageId: message.id, partIndex });
      must(data === file.data, `the ${file.kind} is not the one that was sent: ${data.slice(0, 80)}`);
    }
    return 'an image and a file';
  }

  async #phone(): Promise<string> {
    const phone = await connect(url(this.core), this.#device);
    try {
      must(phone.principal === 'session', `it is taken for ${phone.principal}`);
      await phone.call('threads.subscribe', { threadId: this.talk });
      const finished = phone.next('turn.finished', turn => turn.threadId === this.talk, 30_000);
      await phone.call('turns.start', { threadId: this.talk, prompt: 'From the phone' });
      must((await finished).status === 'done', 'its turn did not end well');
      return 'its token opens, and it had a turn';
    } finally { phone.close(); }
  }

  /** The conversation that was at work: its turn ends once, and what waited behind it goes once. */
  async settles(threadId: ThreadId): Promise<string> {
    const deadline = Date.now() + 60_000;
    for (;;) {
      const { status, messages } = await this.client.call('threads.get', { threadId });
      const said = messages.map(({ role, parts }) => `${role}: ${parts.map(part => part.type === 'text' ? part.text : `[${part.type}]`).join('')}`);
      const asked = (words: string): number => said.filter(line => line.startsWith('user: ') && line.includes(words)).length;
      const answered = said.at(-1)?.startsWith('assistant: ') === true && said.at(-1)!.includes(QUEUED);
      if (status === 'idle' && asked(LONG) === 1 && asked(QUEUED) === 1 && answered) return said.map(line => line.replaceAll('\n', ' ').slice(0, 160)).join(' | ');
      if (Date.now() > deadline) throw new Error(`after a minute it is ${status} and says ${JSON.stringify(said)}`);
      await Bun.sleep(200);
    }
  }

  /**
   * The conversation at work with nothing behind it. A core that takes the agents of the one before goes on with its
   * turn; one that cannot has it cut, and one more turn takes it up, by itself.
   */
  async takenUp(threadId: ThreadId, isCut: boolean): Promise<string> {
    const wanted = isCut ? ['a prompt stopped', 'resume done'] : ['a prompt done'];
    for (const deadline = Date.now() + 60_000; ; await Bun.sleep(200)) {
      const { status, turns } = await this.client.call('threads.get', { threadId });
      const found = turns.map(turn => `${turn.execution?.operation ?? 'a prompt'} ${turn.status}`);
      if (status === 'idle' && found.toSorted().join() === wanted.join()) return found.join(', ');
      must(Date.now() < deadline, `after a minute it is ${status}, its turns: ${found.join(', ')}`);
    }
  }
}
