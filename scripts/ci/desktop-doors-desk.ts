/** One installed app with a person's folder of its own: opened, looked at, asked and closed by the doors. */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import type { AccountId, ProjectId, ThreadId } from '../../packages/contracts/src/index.ts';
import type { CoreEndpoint } from './desktop-smoke-endpoint.ts';
import { InstalledApp, isRunning, type Shell } from './installed-app.ts';
import { launch, type Page } from './desktop-doors-page.ts';

export const windows = process.platform === 'win32';
const READY = `document.querySelector('[data-testid=status-connection][data-state=ready]') && document.querySelector('.app.ready')`;
/** What the page tells its person apart from the conversation. */
const TOLD = `[...document.querySelectorAll('[role=alert],[role=alertdialog],[data-testid=error-toast],[data-testid=core-recovery],[data-testid=confirm-dialog],[data-testid=error-part],[data-testid=startup],[data-testid=status-connection]')]
  .filter(one => one.checkVisibility?.() !== false && !one.parentElement?.closest('[role=alert],[role=alertdialog],[data-testid=error-toast],[data-testid=confirm-dialog]'))
  .map(one => (one.dataset.state ? '(' + one.dataset.state + ')' : one.innerText.replace(/\\s+/g, ' ').trim())).filter(Boolean)`;

/** Each app of Linux has a screen of its own here, and a machine of GitHub is nobody's, so there the window is shown.
 *  A window of Windows lends its page to a driver only while it is hidden. */
export const shown = process.platform === 'linux' || (process.platform === 'darwin' && process.env.CI) ? { BOITE_SHELL_HIDDEN: undefined } : {};

export const must = (truth: unknown, what: string): void => { if (!truth) throw new Error(what); };
/** What the test agent was asked, without the instructions that the TypeScript core has it repeat. */
const asked = (text: string): string => (text.split('User request:').at(-1) ?? text).split('\nBoite coordination:')[0]!.trim();
/** A value as the script of a page has it, whatever its text holds. */
const js = (value: unknown): string => (JSON.stringify(value) ?? 'undefined').replace(/[<>/\u2028\u2029]/g, c => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`);
/** What went wrong, for a call that may be refused. */
export const why = (error: unknown): string => `refused: ${error instanceof Error ? error.message : String(error)}`;

export async function until<T>(what: string, seconds: number, ask: () => T | Promise<T>): Promise<NonNullable<T>> {
  for (const deadline = Date.now() + seconds * 1000; ; await Bun.sleep(50)) {
    const found = await ask();
    if (found) return found as NonNullable<T>;
    if (Date.now() > deadline) throw new Error(`${what}: not within ${seconds} s`);
  }
}

export class Desk {
  readonly app = new InstalledApp();
  readonly #facts: (what: string, value: string) => void;
  readonly #pictures: string | null;
  #pages: Page[] = [];
  #project?: ProjectId;
  #account?: AccountId;
  page: Page | null = null;
  shell!: Shell;
  core!: CoreEndpoint;
  client!: CoreClient;

  /** `older` is the app of the version before, when a door needs one. */
  constructor(readonly program: string, facts: (what: string, value: string) => void, pictures: string | null, readonly older?: string) {
    this.#facts = facts;
    this.#pictures = pictures;
  }

  /** What was seen, without what no two runs share: folders, ports, processes and numbers of things. */
  say(what: string, value: unknown): void {
    let text = typeof value === 'string' ? value : JSON.stringify(value) ?? 'undefined';
    const places: [string, string][] = [[this.app.data, '<data>'], [this.app.home, '<home>'], [this.app.directory, '<folder>'], [join(this.program, '..'), '<app>']];
    for (const [path, name] of places) for (const written of [path, path.replaceAll('\\', '\\\\'), path.replaceAll('\\', '/')]) text = text.replaceAll(written, name);
    text = text.replace(/browser:[0-9a-z-]{12,36}/g, 'browser:<id>').replace(/[^\s"':;=]*boite-doors-\w+[\\/]+(from|to)\b/g, '<package>').replace(/\b[a-z]{2,8}_[a-z0-9]{12,}\b/g, '<id>').replace(/\b[0-9a-f]{32,}\b/g, '<hex>')
      .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f-]{22}/g, '<uuid>').replace(/(127\.0\.0\.1|localhost):\d+/g, '$1:<port>').replace(/\bpid\b(["': ]*)\d+/g, 'pid$1<pid>')
      .replace(/\b(dl|pk)-[0-9a-f]{12}\b/g, '$1-<id>').replace(/passkey (b64\.)?[\w-]{43}/g, 'passkey <id>').replace(/"(at|durationMs)": ?\d+/g, '"$1": <time>');
    this.#facts(what, text);
  }

  /** Opens the app. `reads` false is for one whose core may never answer. */
  async open(changes: Record<string, string | undefined> = {}, reads = true, program = this.program): Promise<void> {
    const before = this.core?.pid;
    if (process.platform === 'darwin' && process.env.CI) await this.#keychain();
    const { shell, page } = await launch(this.app, program, { BOITE_CORE_RESIDENT: undefined, BOITE_DRAFTS_DIR: join(this.app.directory, 'Boite'), ...shown, ...changes });
    this.shell = shell;
    // The driver of a page waits for its app, and an app that fails would be said twice.
    page?.catch(() => undefined);
    if (reads) await this.reach(before !== undefined && !isRunning(before) ? before : undefined);
    this.page = await page;
    if (this.page) this.#pages.push(this.page);
    if (reads) await this.ready();
  }

  /** The page keeps the key of its device in the person's keychain, and a folder without one gets a dialog over the window. */
  async #keychain(): Promise<void> {
    const { home } = this.app, file = join(home, 'Library', 'Keychains', 'login.keychain-db');
    if (existsSync(file)) return;
    for (const folder of ['Keychains', 'Preferences']) mkdirSync(join(home, 'Library', folder), { recursive: true });
    for (const words of [['create-keychain', '-p', '', file], ['default-keychain', '-d', 'user', '-s', file], ['list-keychains', '-d', 'user', '-s', file], ['set-keychain-settings', file], ['unlock-keychain', '-p', '', file]]) {
      const code = await Bun.spawn(['/usr/bin/security', ...words], { env: { ...process.env, HOME: home }, stdout: 'ignore', stderr: 'inherit' }).exited;
      if (code !== 0) console.log(`      security ${words[0]} ended with ${code}`);
    }
  }

  /** The core that answers now, which `before` was not. */
  async reach(before?: number): Promise<void> {
    this.client?.close();
    this.core = await this.app.endpoint(null, before);
    this.client = await until('the core lets a client in', 30, () => connect(`http://127.0.0.1:${this.core.port}`, this.core.token).catch(() => null));
  }

  async ready(seconds = 60): Promise<void> {
    // Nothing tells of the page on macOS: it is given the time that it takes at most.
    if (this.page) await until('the page is ready', seconds, () => this.sees(READY).catch(() => false)); else await Bun.sleep(6000);
  }

  async sees<T>(expression: string): Promise<T> {
    if (!this.page) throw new Error('nothing drives the page here');
    return this.page.evaluate<T>(expression);
  }

  invoke<T>(command: string, args: unknown = {}, options?: unknown): Promise<T> {
    return this.sees<T>(`window.__TAURI_INTERNALS__.invoke(${js(command)}, ${js(args)}${options === undefined ? '' : `, ${js(options)}`})`);
  }

  async press(selector: string): Promise<void> {
    await until(`${selector} can be pressed`, 15, () => this.sees(`(() => { const one = document.querySelector(${js(selector)}); return !!one && !one.disabled; })()`));
    await this.sees(`void document.querySelector(${js(selector)}).click()`);
  }

  /** The person closes the window: by its button, which on Linux and macOS is the system's. */
  closes(): Promise<void> { return windows ? this.press('[data-testid=titlebar-close]') : this.invoke('plugin:window|close', { label: 'main' }); }

  /** What the page keeps drafts, folds and names under: another word here, and a person finds none of them. */
  known(): object { const { hostname, dataDir, channel } = this.client.core; return { hostname, dataDir, channel }; }

  async shows(threadId: ThreadId): Promise<void> {
    await this.press(`[data-testid=thread-row][data-thread-id="${threadId}"]`);
    await Bun.sleep(1000);
  }

  /** Types into the message box, and sends nothing. */
  async writes(text: string): Promise<void> {
    await this.sees(`(() => { const box = document.querySelector('[data-testid=composer-input]'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, ${js(text)}); box.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await Bun.sleep(2000);
  }

  /** Whether the page still shows a text that was not sent: in the message box, or as a row of its own. */
  keeps(text: string): Promise<boolean> {
    return this.sees<boolean>(`document.body.innerText.includes(${js(text)}) || document.querySelector('[data-testid=composer-input]')?.value === ${js(text)}`);
  }

  /** The app closes and its engine goes on. */
  async quits(): Promise<void> {
    if (this.page) await this.invoke('quit_shell').catch(() => undefined); else process.kill(this.shellPid(), 'SIGTERM');
    await this.closed();
  }

  told(): Promise<string[]> { return this.sees<string[]>(TOLD); }

  async picture(name: string): Promise<void> {
    if (this.#pictures === null) return;
    const file = join(this.#pictures, `${name}.png`);
    mkdirSync(this.#pictures, { recursive: true });
    // Without a graphics card the first window of a folder is drawn seconds after its page is ready.
    if (process.platform === 'linux') await until('the window is drawn', 15, async () => await this.colours() >= 300).catch(() => undefined);
    if (this.page) await this.page.picture().then(drawn => Bun.write(file, drawn), () => undefined);
    else if (process.env.CI) await Bun.spawn(['screencapture', '-x', file], { stdout: 'ignore', stderr: 'ignore' }).exited;
  }

  /** How many colours the window shows. A page that is not drawn yet has less than 200, and one that is has a thousand. */
  async colours(): Promise<number> {
    const child = Bun.spawn(['identify', '-format', '%k', 'png:-'], { stdin: await this.page!.picture(), stdout: 'pipe', stderr: 'ignore' });
    return Number(await new Response(child.stdout).text());
  }

  /** All that the page tells from here on, each time that it changed, until it is asked for. */
  listens(): () => Promise<{ words: string[]; timed: string }> {
    const since = performance.now(), found: [number, string][] = [];
    let goes = true;
    const listening = (async () => {
      while (goes) {
        const now = (await this.told().catch(() => ['(no page)'])).join(' | ');
        if (now !== found.at(-1)?.[1]) found.push([(performance.now() - since) / 1000, now]);
        await Bun.sleep(150);
      }
    })();
    return async () => {
      goes = false;
      await listening;
      return { words: found.map(([, words]) => words), timed: found.map(([at, words]) => `${at.toFixed(1)} s ${words}`).join('\n      ') };
    };
  }

  async conversation(title: string): Promise<ThreadId> {
    const folder = join(this.app.directory, "Projet d'équipe été");
    if (!existsSync(folder)) mkdirSync(folder);
    this.#project ??= (await this.client.call('projects.add', { path: folder })).id;
    this.#account ??= (await this.client.call('accounts.list', {})).find(({ providerId }) => providerId === 'echo')!.id;
    return (await this.client.call('threads.create', { projectId: this.#project, providerId: 'echo', accountId: this.#account, title })).id;
  }

  /** The answer to a prompt, once its turn has ended. */
  async asks(threadId: ThreadId, prompt: string, seconds = 60): Promise<string> {
    const { client } = this;
    await client.call('threads.subscribe', { threadId });
    const ended = client.next('turn.finished', turn => turn.threadId === threadId, seconds * 1000);
    await client.call('turns.start', { threadId, prompt });
    const { status } = await ended;
    const { messages } = await client.call('threads.get', { threadId });
    const said = messages.slice(messages.findLastIndex(({ role }) => role === 'user') + 1).filter(({ role }) => role === 'assistant').flatMap(({ parts }) => parts)
      .map(part => part.type === 'text' ? asked(part.text) : `[${part.type}]`).join('');
    return status === 'done' ? said : `(${status}) ${said}`;
  }

  /** A turn whose agent works until `opens` is called. */
  async works(title: string): Promise<{ threadId: ThreadId; opens: () => void }> {
    const threadId = await this.conversation(title), door = join(this.app.directory, `door ${title}`.replaceAll(' ', '-')), script = `${door}${windows ? '.cmd' : '.sh'}`;
    writeFileSync(script, windows
      ? `@echo off\r\necho began>> "${door}.began"\r\n:again\r\nif exist "${door}" exit /b 0\r\nping -n 2 127.0.0.1 >nul\r\ngoto again\r\n`
      : `echo began >> "${door}.began"\nwhile [ ! -e "${door}" ]; do sleep 0.2; done\n`);
    await this.client.call('turns.start', { threadId, prompt: `Paint the fence [spawn:${windows ? script : `sh ${script}`}] painted` });
    await until('its agent begins', 30, () => existsSync(`${door}.began`));
    return { threadId, opens: () => writeFileSync(door, '') };
  }

  /** How a conversation stands: what was said, and how each of its turns ended. */
  async stands(threadId: ThreadId): Promise<string> {
    const { status, turns, messages } = await this.client.call('threads.get', { threadId });
    const said = messages.map(({ role, parts }) => `${role}: ${parts.map(part => part.type === 'text' ? asked(part.text).replace(/\s+/g, ' ') : `[${part.type}]`).join(' ')}`);
    return `${status}; turns ${turns.map(turn => `${turn.execution?.operation ?? 'prompt'} ${turn.status}`).join(', ')}; ${said.join(' / ')}`;
  }

  async settles(threadId: ThreadId, seconds = 60): Promise<string> {
    await until('the conversation settles', seconds, async () => !['queued', 'running'].includes((await this.client.call('threads.get', { threadId })).status));
    return this.stands(threadId);
  }

  /** The process of the shell itself, which its driver starts on Linux. */
  shellPid(): number { return Number(this.logged('shell.start"').at(-1)?.pid ?? this.shell.pid); }

  logged(event: string): Record<string, unknown>[] {
    const log = join(this.app.data, 'logs', 'shell.0.ndjson');
    const lines = existsSync(log) ? readFileSync(log, 'utf8').split('\n').filter(line => line.includes(`"event":"${event}`) && line.endsWith('}')) : [];
    return lines.map(line => { const { data, message } = JSON.parse(line) as { data?: Record<string, unknown>; message?: string }; return { ...data, message }; });
  }

  /** The app has closed: its shell is gone. */
  async closed(seconds = 20): Promise<void> {
    const pid = this.shellPid();
    await until('the app closes', seconds, () => !isRunning(pid));
    // Windows frees the lock of a process a moment after its end, and a hidden app does not wait for it as a shown one does.
    if (windows) await Bun.sleep(1000);
  }

  async end(): Promise<void> {
    this.client?.close();
    for (const page of this.#pages) await Promise.race([page.close().catch(() => undefined), Bun.sleep(3000)]);
    // The app may have put another core in the place of the one this door knew, and nothing ends before that one does.
    let core: CoreEndpoint | undefined;
    try { core = JSON.parse(readFileSync(join(this.app.data, 'core.json'), 'utf8')) as CoreEndpoint; } catch { /* None is there. */ }
    await this.app.end([core, this.core].find(one => one !== undefined && isRunning(one.pid)));
  }
}
