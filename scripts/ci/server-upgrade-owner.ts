/** The server of one account of a machine, as its owner has it from `docs/server.md`, and what is done on it. */
import { chmodSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import type { ProjectId, ThreadId } from '../../packages/contracts/src/index.ts';
import type { CoreEndpoint } from './desktop-smoke-endpoint.ts';
import { isSealed, type Check, type Life } from './desktop-upgrade-life.ts';
import { rekey } from './server-upgrade-feed.ts';

export interface Said { code: number; text: string }

/** What a command said, however it ended. */
export async function said(...command: string[]): Promise<Said> {
  const child = Bun.spawn(command, { stdin: 'ignore', stdout: 'pipe', stderr: 'pipe' });
  const [out, err] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { code: child.exitCode ?? -1, text: (out + err).trim() };
}

/** What a command said, which has to end well. */
export async function told(...command: string[]): Promise<string> {
  const { code, text } = await said(...command);
  if (code !== 0) throw new Error(`${command.join(' ')} ended with ${code}: ${text.slice(-2000)}`);
  return text;
}

export async function until<T>(what: string, seconds: number, look: () => Promise<T | undefined> | T | undefined): Promise<T> {
  let last = '';
  for (const deadline = Date.now() + seconds * 1000; ; await Bun.sleep(100)) {
    const found = await Promise.resolve().then(look).catch((error: Error) => { last = `: ${error.message}`; return undefined; });
    if (found !== undefined && found !== false) return found;
    if (Date.now() > deadline) throw new Error(`${what} did not come in ${seconds} seconds${last}`);
  }
}

/** The unit of the page, word for word. */
export function unitOfPage(host: string, port: number): string {
  const page = readFileSync(join(import.meta.dir, '../../docs/server.md'), 'utf8');
  const unit = /```ini\n# ~\/\.config\/systemd\/user\/boite\.service\n([\s\S]*?)```/.exec(page)?.[1];
  if (!unit) throw new Error('docs/server.md has no unit');
  return unit.replace('<private address>', host).replace('<port>', String(port));
}

/** The agent of the tests, nobody told of it, and the authority of `serve`, which the system knows. */
export const ENVIRONMENT = 'BOITE_ECHO=1 BOITE_TELEMETRY_URL= NODE_EXTRA_CA_CERTS=/etc/ssl/certs/ca-certificates.crt';

export class Server {
  readonly place: string;
  readonly data: string;
  readonly units = join(homedir(), '.config/systemd/user');

  constructor(readonly host: string, readonly port: number, readonly archive: { old: string }, readonly name = 'boite') {
    this.place = join(homedir(), '.local/lib', name);
    this.data = join(homedir(), '.local/share', `${name}2`);
  }

  /** Puts the files of a release in the folder, as a person does. */
  async unpack(archive: string, place = this.place): Promise<void> {
    mkdirSync(place, { recursive: true });
    await told('unzip', '-q', '-o', archive, '-d', place);
    for (const program of ['boite-core', 'boite']) chmodSync(join(place, program), 0o755);
    if (archive === this.archive.old) rekey(join(place, 'boite-core'));
  }

  async service(unit = unitOfPage(this.host, this.port)): Promise<void> {
    mkdirSync(join(this.units, `${this.name}.service.d`), { recursive: true });
    writeFileSync(join(this.units, `${this.name}.service`), unit);
    writeFileSync(join(this.units, `${this.name}.service.d/check.conf`),
      `[Service]\nEnvironment=${ENVIRONMENT}\n`);
    await told('systemctl', '--user', 'daemon-reload');
    await told('systemctl', '--user', 'enable', '--now', this.name);
  }

  systemctl = (...words: string[]): Promise<Said> => said('systemctl', '--user', ...words);
  cli = (...words: string[]): Promise<Said> => said(join(this.place, 'boite'), ...words);
  core = (...words: string[]): Promise<Said> => said(join(this.place, 'boite-core'), ...words);
  log = (): Promise<Said> => said('journalctl', '--user', '-u', this.name, '--no-pager', '-n', '60', '-o', 'cat');

  get url(): string { return `http://${this.host}:${this.port}`; }

  async endpoint(): Promise<CoreEndpoint> {
    return { ...JSON.parse(readFileSync(join(this.data, 'core.json'), 'utf8')) as CoreEndpoint, host: this.host };
  }

  /** The core once it answers, as the version that is waited for. */
  arrives(version: string | undefined, seconds = 60): Promise<{ core: CoreEndpoint; version: string }> {
    return until(`Boite ${version ?? ''}`, seconds, async () => {
      const core = await this.endpoint(), client = await connect(this.url, core.token, { timeoutMs: 2000 });
      const found = client.core.version;
      client.close();
      if (version !== undefined && found !== version) throw new Error(`${found} answers`);
      return { core, version: found };
    });
  }

  /** What there is to see of it from outside. */
  async state(say: (what: string, seen: string | Said) => void): Promise<void> {
    say('beside the folder', this.beside());
    say('the processes', (await this.processes()).map(row => row.slice(0, 220)).join('\n'));
    say('systemctl --user show', await this.systemctl('show', 'boite', '-p', 'ActiveState,SubState,MainPID,NRestarts,Result'));
  }

  /** What lies beside the folder. */
  beside(): string { return readdirSync(join(this.place, '..')).join(' '); }

  /** The processes of this account, but those of this check. */
  async processes(): Promise<string[]> {
    const rows = (await said('ps', '-u', String(process.getuid!()), '-o', 'pid=,ppid=,cgroup=,args=', '-ww')).text.split('\n').map(row => row.trim());
    return rows.filter(row => /user@/.test(row) && !/systemd --user|\(sd-pam\)|dbus-daemon/.test(row)).map(row => row.replace(/0::\/user\.slice\/user-\d+\.slice\/user@\d+\.service\//, ''));
  }
}

/** Looks twenty times a second whether the server answers. The end tells its longest silence. */
export function listen(url: string): () => string {
  let last = performance.now(), longest = 0, over = false;
  void (async () => {
    while (!over) {
      const is = await fetch(`${url}/health`, { signal: AbortSignal.timeout(1000) }).then(answer => answer.ok, () => false);
      const now = performance.now();
      if (is) { longest = Math.max(longest, now - last); last = now; }
      await Bun.sleep(50);
    }
  })();
  return () => { over = true; return `${(Math.max(longest, performance.now() - last) / 1000).toFixed(1)} s without an answer`; };
}

const must = (truth: unknown, what: string): void => { if (!truth) throw new Error(what); };

/** What a server has beside what [`Life`] has. */
export class More {
  #second!: ProjectId;
  #there!: ThreadId;
  #account!: string;
  /** The address and the secret of its trigger, or else the folder whose files it watches. */
  #hook?: { path: string; secret: string };
  #owner!: string;
  terminal!: string;
  asking!: ThreadId;

  private constructor(readonly server: Server, readonly life: Life) {}

  static async begin(server: Server, life: Life): Promise<More> {
    const more = new More(server, life), { client } = life;
    const folder = join(life.directory, 'Deux');
    mkdirSync(folder);
    more.#second = (await client.call('projects.add', { path: folder })).id;
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Second' });
    more.#account = account.id;
    more.#there = (await client.call('threads.create', { projectId: more.#second, providerId: 'echo', accountId: account.id, title: 'There' })).id;
    await life.turn(more.#there, 'In the second project');
    const isHook = isSealed(server.host);
    const { trigger, secret } = await client.call('agents.trigger.save', {
      value: {
        agentId: life.mochi.id, name: 'Deploys', prompt: 'A deploy came', enabled: true, cooldownSeconds: 1,
        source: isHook ? { kind: 'webhook' } : { kind: 'file', projectId: more.#second, patterns: ['*.deploy'], debounceMs: 500 },
      },
    });
    if (isHook) {
      must(trigger.webhookPath && secret, 'the trigger has no address or no secret');
      more.#hook = { path: trigger.webhookPath!, secret: secret! };
    }
    await more.#link();
    return more;
  }

  /** The link of the page, which makes a browser an owner. */
  async #link(): Promise<void> {
    const { code, text } = await this.server.core('pair', '--owner'), link = /https?:\/\/\S+/.exec(text)?.[0];
    must(code === 0 && link, `boite-core pair --owner ended with ${code}: ${text}`);
    const grant = new URL(link!).searchParams.get('grant') ?? '';
    const browser = await connect(this.server.url, '', { grant, client: { name: 'pwa', version: '0' } });
    browser.close();
    must(browser.session, 'the browser got no token');
    this.#owner = browser.session!.token;
  }

  /** A terminal with something in it, and a question that nobody answered yet. */
  async open(): Promise<void> {
    const { client, talk: threadId } = this.life;
    this.terminal = (await client.call('terminals.open', { threadId, cols: 80, rows: 24 })).id;
    await client.call('terminals.write', { id: this.terminal, data: 'MARK=41\r' });
    this.asking = await this.life.conversation('It asks');
    await client.call('turns.start', { threadId: this.asking, prompt: 'Which one? [question] so be it' });
    await until('the question', 20, async () => (await this.#questions(client)).length === 1);
  }

  #questions(client: CoreClient): Promise<{ id: string; options: { id: string }[] }[]> {
    return client.call('questions.list', { threadId: this.asking }) as never;
  }

  async goesOn(check: Check): Promise<void> {
    const { client } = this.life;
    await check('the second project, its account and its conversation', async () => {
      must((await client.call('projects.list', {})).some(({ id }) => id === this.#second), 'the project is not there');
      must((await client.call('accounts.list', {})).some(({ id, label }) => id === this.#account && label === 'Second'), 'the account is not there');
      await this.life.turn(this.#there, 'Still there?');
      return 'a turn in it, on the account that was added';
    });
    await check('the trigger of the mochi', async () => {
      const before = (await client.call('threads.get', { threadId: this.life.mochi.thread })).turns.length;
      const how = await this.#deploys();
      await until('its turn', 30, async () => (await client.call('threads.get', { threadId: this.life.mochi.thread })).turns.filter(turn => turn.status === 'done').length > before);
      return `${how}, and the mochi had a turn`;
    });
    await check('the browser that is its owner', async () => {
      const browser = await connect(this.server.url, this.#owner);
      const is = await browser.call('core.updateStatus', {}).finally(() => browser.close());
      return `its token opens, and it reads the updates: ${is.mode} ${is.phase}`;
    });
  }

  async #deploys(): Promise<string> {
    if (!this.#hook) {
      writeFileSync(join(this.life.directory, 'Deux', `${Date.now()}.deploy`), 'it is out');
      return 'a file came in its folder';
    }
    const { path, secret } = this.#hook, asks = (): Promise<Response> => fetch(this.server.url + path, {
      method: 'POST', headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' }, body: '{"it":"is out"}',
    });
    let answer = await asks();
    if (answer.status === 429) {
      // The last deploy was less than its second ago.
      await Bun.sleep(1000 * Number(answer.headers.get('retry-after') ?? 1));
      answer = await asks();
    }
    must(answer.ok, `it answers ${answer.status} ${await answer.text()}`);
    return `its secret opens it (${answer.status})`;
  }

  /** Whether that terminal is the one it was. */
  async sameTerminal(): Promise<string> {
    const { client, talk: threadId } = this.life;
    const running = await client.call('terminals.list', { threadId });
    must(running.length === 1, `${running.length} terminals run there`);
    await client.call('terminals.write', { id: this.terminal, data: 'echo it-is-$((MARK+1))\r' });
    await until('its answer', 10, async () => (await client.call('terminals.open', { threadId, cols: 80, rows: 24 })).output.includes('it-is-42'));
    return 'the same shell answers, with what was typed before';
  }

  async newTerminal(): Promise<string> {
    const { client, talk: threadId } = this.life;
    const running = await client.call('terminals.list', { threadId });
    const { id, output } = await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
    await client.call('terminals.write', { id, data: 'echo now-$((40+2))\r' });
    await until('its answer', 10, async () => (await client.call('terminals.open', { threadId, cols: 80, rows: 24 })).output.includes('now-42'));
    return `${running.length} ran, one that is opened answers, and shows ${JSON.stringify(output.slice(0, 200))}`;
  }

  /** Its agent ended, and the question with it, as when the core of today starts again. */
  async unasked(): Promise<string> {
    const { client } = this.life, threadId = this.asking;
    return until('the end of the turn that asked', 30, async () => {
      const { status, turns } = await client.call('threads.get', { threadId });
      if (status === 'running' || (await this.#questions(client)).length > 0) throw new Error(status);
      return `it is gone with its agent, and its turns are ${turns.map(turn => `${turn.execution?.operation ?? 'a prompt'} ${turn.status}`).join(', ')}`;
    });
  }

  /** The question is there still, or again, and its answer ends the turn. */
  async answered(): Promise<string> {
    const { client } = this.life, threadId = this.asking;
    const [question] = await until('the question', 30, async () => { const list = await this.#questions(client); return list.length > 0 ? list : undefined; });
    await client.call('questions.answer', { threadId, questionId: question!.id as never, optionIds: [question!.options[0]!.id] });
    return until('the end of its turn', 30, async () => {
      const { status, turns } = await client.call('threads.get', { threadId });
      return status === 'idle' ? `it was answered, and its turns are ${turns.map(turn => `${turn.execution?.operation ?? 'a prompt'} ${turn.status}`).join(', ')}` : undefined;
    });
  }
}
