/** Each door between the shell, its core, its page and its agents, opened as a person or an agent does. */
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { isRunning } from './installed-app.ts';
import { Desk, must, shown, until, why, windows } from './desktop-doors-desk.ts';

const linux = process.platform === 'linux';
type Door = (desk: Desk) => Promise<void>;

async function freeze(pid: number, stops: boolean): Promise<void> {
  if (!windows) { process.kill(pid, stops ? 'SIGSTOP' : 'SIGCONT'); return; }
  const { dlopen, FFIType } = await import('bun:ffi');
  const kernel = dlopen('kernel32.dll', { OpenProcess: { args: [FFIType.u32, FFIType.bool, FFIType.u32], returns: FFIType.ptr }, CloseHandle: { args: [FFIType.ptr], returns: FFIType.bool } });
  const nt = dlopen('ntdll.dll', { NtSuspendProcess: { args: [FFIType.ptr], returns: FFIType.i32 }, NtResumeProcess: { args: [FFIType.ptr], returns: FFIType.i32 } });
  const handle = kernel.symbols.OpenProcess(0x0800, false, pid);
  must(handle, 'the process cannot be opened');
  must((stops ? nt.symbols.NtSuspendProcess(handle) : nt.symbols.NtResumeProcess(handle)) === 0, 'the process cannot be stopped');
  kernel.symbols.CloseHandle(handle);
}

const post = async (desk: Desk, path: string, token: string | null = desk.core.token, method = 'POST'): Promise<string> =>
  fetch(`http://127.0.0.1:${desk.core.port}${path}`, { method, headers: token === null ? {} : { authorization: `Bearer ${token}` }, signal: AbortSignal.timeout(10_000) })
    .then(async answer => `${answer.status} ${(await answer.text()).slice(0, 300)}`, error => `no answer: ${(error as Error).name}`);

export const DOORS: Record<string, Door> = {
  /** What the shell reads of its core, and what the core answers to it. */
  async http(desk) {
    await desk.open();
    const kinds = (value: Record<string, unknown>) => Object.entries(value).map(([name, one]) => `${name}: ${one === null ? 'null' : typeof one}`).sort();
    desk.say('core.json', kinds(JSON.parse(readFileSync(join(desk.app.data, 'core.json'), 'utf8')) as Record<string, unknown>));
    desk.say('what the page keeps its things under', desk.known());
    const health = await fetch(`http://127.0.0.1:${desk.core.port}/health`);
    desk.say('health', kinds(await health.json() as Record<string, unknown>));
    for (const path of ['/shutdown', '/shutdown-if-idle', '/shutdown-for-update']) {
      const { pid } = desk.core;
      desk.say(`${path} without a token`, await post(desk, path, null));
      desk.say(`${path} with a wrong token`, await post(desk, path, 'nope'));
      desk.say(`${path} read`, await post(desk, path, desk.core.token, 'GET'));
      if (path === '/shutdown') continue;
      desk.say(`${path} without a process`, await post(desk, path));
      desk.say(`${path} of another process`, await post(desk, `${path}?pid=${pid + 1}`));
    }
    const { threadId, opens } = await desk.works('At work');
    desk.say('/shutdown-if-idle at work', await post(desk, `/shutdown-if-idle?pid=${desk.core.pid}`));
    opens();
    desk.say('the turn', await desk.settles(threadId));
    await desk.conversation('A draft');
    const idle = await until('the core is idle', 60, async () => { const answer = await post(desk, `/shutdown-if-idle?pid=${desk.core.pid}`); return answer.startsWith('409') ? null : answer; });
    desk.say('/shutdown-if-idle when idle', idle);
    const before = desk.core.pid, since = performance.now();
    await until('the core ends', 30, () => !isRunning(before));
    console.log(`      its core ended after ${((performance.now() - since) / 1000).toFixed(1)} s`);
    if (!desk.page) return;
    // The page starts another one, which is asked twice, as by an installer while its app closes.
    await desk.reach(before);
    const next = desk.core.pid, asked = await Promise.all([1, 2].map(() => post(desk, '/shutdown').then(answer => answer.slice(0, 3), () => 'no answer')));
    desk.say('/shutdown asked twice at once', asked);
    await until('the next core ends', 30, () => !isRunning(next));
    await desk.reach(next);
    await desk.ready();
    desk.say('the page after both', await desk.told());
  },

  /** What an agent and a terminal find around them. */
  async environment(desk) {
    await desk.open();
    const read = (text: string) => new Map(text.split(/\r?\n/).flatMap(line => { const at = line.indexOf('='); return at > 0 && /^[\w().]+$/.test(line.slice(0, at)) ? [[line.slice(0, at), line.slice(at + 1)] as const] : []; }));
    const tell = (whose: string, found: Map<string, string>): void => {
      for (const [name, value] of found) if (!/DEBUG_PORT|WEBVIEW2|ECHO|INSPECTOR|DISPLAY|XAUTHORITY|DBUS/.test(name)) desk.say(`${whose} ${name}`, /TOKEN|KEY|SECRET|PASS/i.test(name) ? '(hidden)' : value);
    };
    // Into files, as a core adds lines to a prompt and a terminal draws among those of its programs.
    const script = join(desk.app.directory, windows ? 'around.cmd' : 'around.sh'), into = (name: string) => join(desk.app.directory, name), threadId = await desk.conversation('Around');
    writeFileSync(script, windows ? '@set > %1\r\n@boite where > %1.where 2>&1\r\n' : 'env > "$1"\nboite where > "$1.where" 2>&1\n');
    const starts = (name: string) => windows ? `${script} ${into(name)}` : `sh ${script} ${into(name)}`;
    const reads = (whose: string) => { tell(whose, read(readFileSync(into(whose), 'utf8'))); desk.say(`${whose} says boite where`, readFileSync(into(`${whose}.where`), 'utf8')); };
    await desk.asks(threadId, `[spawn:${starts('agent')}]`);
    reads('agent');
    const { client } = desk, id = `terminal:${threadId}`, ended = client.next('terminal.exited', event => event.id === id, 20_000);
    desk.say('terminal folder', (await client.call('terminals.open', { threadId, cols: 80, rows: 25 })).cwd);
    await client.call('terminals.write', { id, data: windows ? `${starts('terminal')} & exit\r` : `${starts('terminal')}; exit\n` });
    await ended;
    reads('terminal');
  },

  /** Close with agents at work: both answers of the question, and the agents go on. */
  async quit(desk) {
    await desk.open();
    const first = await desk.works('First'), second = await desk.works('Second'), asked = await desk.conversation('Third');
    await desk.client.call('turns.start', { threadId: asked, prompt: '[question]' });
    await until('it waits for an answer', 20, async () => (await desk.client.call('threads.get', { threadId: asked })).status === 'waiting');
    await desk.closes();
    const question = () => desk.sees<string>(`document.querySelector('[data-testid=confirm-dialog]')?.innerText`);
    desk.say('the question', await until('it asks', 10, question));
    await desk.picture('question');
    second.opens();
    await desk.settles(second.threadId);
    await Bun.sleep(1500);
    desk.say('the question once one has ended', await question());
    await desk.press('[data-testid=confirm-cancel]');
    await until('the question goes', 5, async () => !(await question()));
    desk.say('after no', isRunning(desk.shellPid()) ? 'it stays open' : 'it closed');
    await desk.closes();
    await until('it asks again', 10, question);
    await desk.press('[data-testid=confirm-ok]').catch(() => undefined);
    await desk.closed();
    const { pid } = desk.core;
    desk.say('the core after yes', isRunning(pid) ? 'it goes on' : 'it ended');
    first.opens();
    desk.say('the agent after yes', await desk.settles(first.threadId));
    await desk.open();
    desk.say('opened again', desk.core.pid === pid ? 'the same core' : 'another core');
    desk.say('the question of the agent', await desk.stands(asked));
    desk.say('the page', await desk.told());
  },

  /** Closed and opened again, also where an update left the script of the TypeScript core: the same core goes on. */
  async again(desk) {
    const script = join(desk.program, '..', 'core', 'main.js'), has = existsSync(script);
    for (const time of windows ? ['as it is', 'with a script that stayed'] : ['as it is']) {
      if (time !== 'as it is' && !has) {
        mkdirSync(join(script, '..'), { recursive: true });
        for (const file of ['core/main.js', 'jobs-worker.js', 'guard-worker.js', 'artifact-retention-worker.js']) writeFileSync(join(desk.program, '..', file), '');
      }
      await desk.open();
      // An app that takes the core at work for a foreign one ends it now.
      await Bun.sleep(3000);
      await desk.reach();
      const { threadId, opens } = await desk.works(`First ${time}`), { pid } = desk.core;
      await desk.quits();
      await desk.open();
      await Bun.sleep(3000);
      await desk.ready();
      const now = (JSON.parse(readFileSync(join(desk.app.data, 'core.json'), 'utf8')) as { pid: number }).pid;
      desk.say(`opened again ${time}`, now === pid ? 'the same core' : 'another core');
      if (now !== pid) await desk.reach(pid);
      opens();
      desk.say(`the agent ${time}`, await desk.settles(threadId));
      await desk.quits();
    }
    if (!has) for (const file of ['core', 'jobs-worker.js', 'guard-worker.js', 'artifact-retention-worker.js']) rmSync(join(desk.program, '..', file), { recursive: true, force: true });
  },

  /** A package was put in place by hand, and the engine of the version before is still at work. */
  async older(desk) {
    must(desk.older, 'it needs --older');
    await desk.open({}, true, desk.older);
    const first = await desk.works('First'), asked = await desk.conversation('Second'), { pid } = desk.core, known = JSON.stringify(desk.known());
    if (desk.page) await desk.writes('Un brouillon gardé');
    await desk.client.call('turns.start', { threadId: asked, prompt: '[question]' });
    await until('it waits for an answer', 20, async () => (await desk.client.call('threads.get', { threadId: asked })).status === 'waiting');
    await desk.quits();
    const since = performance.now();
    await desk.open({}, false);
    const listens = desk.listens();
    await desk.reach(pid);
    console.log(`      another core after ${((performance.now() - since) / 1000).toFixed(1)} s`);
    await desk.ready();
    first.opens();
    desk.say('what the page keeps its things under', JSON.stringify(desk.known()) === known ? 'the same' : `${known} became ${JSON.stringify(desk.known())}`);
    if (desk.page) desk.say('what was not sent yet', await until('the draft is there', 10, () => desk.keeps('Un brouillon gardé')).then(() => 'it is kept', () => 'it is lost'));
    desk.say('the core before', isRunning(pid) ? 'it is still there' : 'it is gone');
    await Bun.sleep(5000);
    desk.say('the turn that was under way', await desk.settles(first.threadId));
    desk.say('the question', await desk.stands(asked));
    await desk.picture('older');
    const { words, timed } = await listens();
    desk.say('the page', words.at(-1));
    console.log(`      ${timed}`);
  },

  /** The same with an engine that ends with its app. */
  async ends(desk) {
    const changes = { BOITE_CORE_RESIDENT: '0' };
    await desk.open(changes);
    const { threadId, opens } = await desk.works('First'), { pid } = desk.core;
    await desk.closes();
    await desk.press('[data-testid=confirm-ok]');
    await desk.closed();
    await until('the core ends', 30, () => !isRunning(pid));
    opens();
    const listens = desk.open(changes).then(() => desk.listens());
    const heard = await listens;
    desk.say('the conversation when it opens again', await desk.settles(threadId));
    await Bun.sleep(2000);
    const { words, timed } = await heard();
    desk.say('the page', words.at(-1));
    console.log(`      ${timed}`);
  },

  /** The core dies under the open window while an agent works. */
  async killed(desk) {
    await desk.open();
    const { threadId, opens } = await desk.works('First');
    for (const time of ['first', 'second', 'third']) {
      const { pid, port, token } = desk.core, listens = desk.listens(), since = performance.now();
      process.kill(pid, 'SIGKILL');
      if (time === 'first') { await Bun.sleep(1500); await desk.picture('killed'); }
      await desk.reach(pid);
      await desk.ready();
      console.log(`      the ${time} time the page was back after ${((performance.now() - since) / 1000).toFixed(1)} s`);
      const { words, timed } = await listens();
      desk.say(`what the page says the ${time} time`, words);
      console.log(`      ${timed}`);
      // The two apps run at once: a core of the other may have taken the port while nobody listened on it.
      const stays = port === desk.core.port || await fetch(`http://127.0.0.1:${port}/health`).then(() => true, () => false);
      desk.say(`the address the ${time} time`, stays && token === desk.core.token ? 'the same, if it is free' : 'another');
    }
    opens();
    await Bun.sleep(1000);
    desk.say('the turn that was under way', await desk.settles(threadId));
    desk.say('another turn', await desk.asks(threadId, 'Still there?'));
  },

  /** A core that dies before the page heard it: twice while the app starts, then twice in a row under a page that was ready,
   *  the second time as the page finds the new one or a moment later. */
  async early(desk) {
    let pid = 0;
    const falls = async (when: string): Promise<void> => {
      const listens = desk.listens();
      const back = await until('another core', 60, () => desk.reach(pid).then(() => true)).then(() => desk.ready(60)).then(() => 'it came back alone', () => 'it stayed away');
      await desk.picture(`early ${when}`);
      desk.say(`the page ${when}`, back);
      console.log(`      ${(await listens()).timed}`);
    };
    const kills = async (before?: number): Promise<void> => { await desk.reach(before); pid = desk.core.pid; process.kill(pid, 'SIGKILL'); };
    const opening = desk.open({}, false);
    await kills();
    await kills(pid);
    await opening;
    await falls('at the start');
    for (const wait of [0, 200, 600, 1500]) {
      ({ pid } = desk.core);
      process.kill(pid, 'SIGKILL');
      await desk.reach(pid);
      await Bun.sleep(wait);
      ({ pid } = desk.core);
      process.kill(pid, 'SIGKILL');
      await falls(`${wait} ms after it was back`);
    }
  },

  /** The person has the core start again while an agent works, as Settings does once it listens elsewhere. */
  async restart(desk) {
    await desk.open();
    const { threadId, opens } = await desk.works('First'), { pid } = desk.core, listens = desk.listens(), since = performance.now();
    await desk.client.call('core.restart', {});
    await desk.reach(pid);
    await desk.ready();
    console.log(`      the page was back after ${((performance.now() - since) / 1000).toFixed(1)} s`);
    opens();
    desk.say('the turn that was under way', await desk.settles(threadId));
    const { words, timed } = await listens();
    desk.say('what the page says', words.at(-1));
    console.log(`      ${timed}`);
  },

  /** What stays when the window is closed to the notification area, and what a second start then does. */
  async tray(desk) {
    await desk.open();
    desk.say('closes to the notification area at first', await desk.invoke('close_behavior'));
    await desk.invoke('close_behavior', { enabled: true });
    const { threadId, opens } = await desk.works('First');
    await desk.closes();
    await Bun.sleep(2000);
    desk.say('closing', desk.logged('shell.window.close-requested').at(-1));
    desk.say('the app', isRunning(desk.shellPid()) ? 'it goes on' : 'it ended');
    if (isRunning(desk.shellPid())) {
      desk.say('its page', await desk.sees('document.visibilityState'));
      const code = await desk.app.launch(desk.program, shown).exited;
      await Bun.sleep(2000);
      desk.say('a second start', `ends with ${code}, the page is ${await desk.sees('document.visibilityState')}`);
      await desk.picture('tray');
    }
    opens();
    desk.say('the turn', await desk.settles(threadId));
  },

  /** The app that the start of a session opens. */
  async login(desk) {
    must(process.env.CI, 'this one writes what starts with the session: only on a machine nobody sits at');
    await desk.open();
    const entry = () => windows
      ? Bun.spawnSync(['reg', 'query', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run']).stdout.toString().split('\n').filter(line => /boite/i.test(line)).map(line => line.trim()).join(' ')
      : [join(process.env.XDG_CONFIG_HOME ?? join(desk.app.home, '.config'), 'autostart')].flatMap(folder => existsSync(folder) ? readdirSync(folder).map(name => `${name}: ${readFileSync(join(folder, name), 'utf8')}`) : []).join(' ');
    desk.say('at first', await desk.invoke('launch_at_login').catch(why));
    desk.say('once asked for', await desk.invoke('launch_at_login', { enabled: true }).catch(why));
    desk.say('what the session starts', entry());
    desk.say('once taken back', await desk.invoke('launch_at_login', { enabled: false }).catch(why));
    desk.say('what the session starts then', entry());
  },

  /** The window of the limits, and the one that is shaken. */
  async panels(desk) {
    await desk.open();
    desk.say('the whip', await desk.invoke('whip_window').catch(why));
    if (!windows) return;
    await desk.invoke('quota_window', { action: 'show' });
    const limits = await desk.page!.other!('quota');
    const words = () => limits.evaluate<string>('document.body.innerText');
    desk.say('the limits', await until('it says something', 20, async () => (await words()).trim()));
    const { pid } = desk.core;
    process.kill(pid, 'SIGKILL');
    await desk.reach(pid);
    await desk.ready();
    await Bun.sleep(5000);
    desk.say('the limits of the next core', (await words()).trim());
    await limits.close();
  },

  /** No room is left on the disk of its folder. */
  async disk(desk) {
    must(linux && process.env.CI, 'not on this system');
    mkdirSync(desk.app.data, { recursive: true });
    must(Bun.spawnSync(['sudo', '-n', 'mount', '-t', 'tmpfs', '-o', `size=48m,mode=700,uid=${process.getuid!()}`, 'tmpfs', desk.app.data]).exitCode === 0, 'the small disk could not be made');
    try {
      await desk.open();
      const threadId = await desk.conversation('Before');
      await desk.asks(threadId, 'Good morning');
      Bun.spawnSync(['dd', 'if=/dev/zero', `of=${join(desk.app.data, 'full')}`, 'bs=64k']);
      const listens = desk.listens();
      desk.say('a turn on a full disk', await desk.asks(threadId, 'And now?', 20).catch(why));
      desk.say('the core', isRunning(desk.core.pid) ? 'it goes on' : 'it ended');
      await Bun.sleep(3000);
      const { words, timed } = await listens();
      desk.say('what the page says', words.at(-1));
      console.log(`      ${timed}`);
      rmSync(join(desk.app.data, 'full'));
      await desk.reach();
      desk.say('a turn once there is room', await desk.asks(threadId, 'And now?').catch(why));
    } finally {
      await desk.end().catch(() => undefined);
      Bun.spawnSync(['sudo', '-n', 'umount', '-l', desk.app.data]);
    }
  },

  /** A core that answers nothing any more: the person is offered to start it again. */
  async stuck(desk) {
    await desk.open();
    const { threadId, opens } = await desk.works('First'), { pid } = desk.core, listens = desk.listens(), since = performance.now();
    await freeze(pid, true);
    await until('it offers to start the core again', 120, () => desk.sees(`document.querySelector('[data-testid=core-recovery] button')`).catch(() => null));
    console.log(`      offered after ${((performance.now() - since) / 1000).toFixed(1)} s`);
    await desk.picture('stuck');
    await desk.press('[data-testid=core-recovery] button');
    desk.say('what it asks', await until('it asks', 10, () => desk.sees<string>(`document.querySelector('[data-testid=confirm-dialog]')?.innerText`)));
    await desk.press('[data-testid=confirm-ok]');
    const pressed = performance.now();
    await desk.reach(pid);
    await desk.ready();
    console.log(`      back ${((performance.now() - pressed) / 1000).toFixed(1)} s after`);
    desk.say('the old core', isRunning(pid) ? 'it is still there' : 'it is gone');
    opens();
    desk.say('the turn that was under way', await desk.settles(threadId));
    const { words, timed } = await listens();
    desk.say('what the page says', words);
    console.log(`      ${timed}`);
  },

  /** The core stands still as the machine sleeps, and all of it wakes. */
  async sleep(desk) {
    await desk.open();
    const { threadId, opens } = await desk.works('First'), { pid } = desk.core, listens = desk.listens();
    await freeze(pid, true);
    await Bun.sleep(20_000);
    await freeze(pid, false);
    await desk.ready();
    opens();
    desk.say('the turn', await desk.settles(threadId));
    desk.say('the core', isRunning(pid) ? 'the same' : 'another');
    await Bun.sleep(1000);
    const { words, timed } = await listens();
    desk.say('the page', words.at(-1));
    console.log(`      ${timed}`);
  },

  /** Opened a second time, and by the start of the session. */
  async twice(desk) {
    await desk.open();
    const { pid } = desk.core, first = desk.shellPid();
    for (const args of [[], ['--autostart']]) {
      const second = desk.app.launch([desk.program, ...args]);
      const code = await Promise.race([second.exited, Bun.sleep(20_000).then(() => 'it stays')]);
      desk.say(`a second start ${args.join(' ')}`, `ends with ${code}, the first ${isRunning(first) ? 'stays' : 'ended'}, its core ${isRunning(pid) ? 'stays' : 'ended'}`);
    }
    desk.say('the page', await desk.told());
  },

  /** How long a person looks at an empty window: a page may say that it is ready long before its window is drawn. */
  async drawn(desk) {
    const seen: [number, number][] = [];
    for (let time = 1; time <= 6; time += 1) {
      const since = performance.now(), took = () => (performance.now() - since) / 1000;
      await desk.open();
      const ready = took();
      await until('the window is drawn', 60, async () => await desk.colours() >= 300);
      seen.push([ready, took()]);
      if (time === 1) await desk.asks(await desk.conversation('Before'), 'Good morning');
      await Bun.sleep(3000);
      await desk.quits();
    }
    console.log(`      ready and drawn after: ${seen.map(both => both.map(one => one.toFixed(1)).join(' and ')).join(', ')} s`);
    desk.say('the window', 'it is drawn each time');
  },

  /** Files saved from the page, by their bytes and by an address of the core. */
  async files(desk) {
    await desk.open();
    const folder = join(desk.app.directory, "Projet d'équipe été"), threadId = await desk.conversation('Files');
    const long = `${'très-long-'.repeat(16)}nom.bin`;
    for (const name of ['Été à la plage 日本語.bin', 'Rapport 100% & co #1.pdf', long]) {
      writeFileSync(join(folder, name), new Uint8Array(3_000_000));
      const read = await desk.client.call('files.read', { threadId, path: name }).catch(why);
      if (typeof read === 'string' || read.kind === 'text') { desk.say(`the core gives ${name}`, typeof read === 'string' ? read : 'a text'); continue; }
      desk.say(`the core gives ${name}`, [read.kind, read.path, read.bytes, read.mime, read.url.replace(/\w{20,}/, '<token>')]);
      const url = new URL(read.url, `http://127.0.0.1:${desk.core.port}`).href;
      const saved = await desk.invoke<{ path: string; opened: boolean }>('save_attachment_url', { name, url, open: false }).catch(why);
      desk.say(`saved ${name}`, typeof saved === 'string' ? saved : `${saved.path} with ${statSync(saved.path).size} bytes`);
      if (typeof saved !== 'string') rmSync(saved.path);
      const again = await desk.invoke('save_attachment_url', { name, url: `${url.slice(0, -4)}0000`, open: false }).catch(why);
      desk.say(`saved ${name} by a wrong address`, again);
    }
    const nested = join(folder, ...Array.from({ length: 12 }, (_, at) => `un dossier au nom plutôt long ${at}`));
    try {
      mkdirSync(nested, { recursive: true });
      writeFileSync(join(nested, 'au fond.txt'), 'au fond\n');
      desk.say('a path of more than 260 letters', await desk.client.call('files.read', { threadId, path: join(nested, 'au fond.txt').slice(folder.length + 1).replaceAll('\\', '/') }).then(read => [read.path, read.kind === 'text' && read.text], why));
    } catch (error) { desk.say('a path of more than 260 letters', why(error)); }
  },

  /** A start that cannot go well: what the person reads. */
  garbage: broken(desk => {
    for (const name of readdirSync(desk.app.data).filter(name => /^(journal|boite)\.db/.test(name))) {
      if (name.endsWith('.db')) writeFileSync(join(desk.app.data, name), 'this is no journal\n'.repeat(400)); else rmSync(join(desk.app.data, name));
    }
  }),
  folder: broken(desk => {
    for (const name of readdirSync(desk.app.data).filter(name => /^(journal|boite)\.db/.test(name))) rmSync(join(desk.app.data, name));
    mkdirSync(join(desk.app.data, 'journal.db'));
    mkdirSync(join(desk.app.data, 'boite.db'));
  }),
  readonly: broken(desk => {
    if (windows) throw new Error('not on this system');
    for (const name of readdirSync(desk.app.data)) if (statSync(join(desk.app.data, name)).isFile() && !name.startsWith('shell')) chmodSync(join(desk.app.data, name), 0o444);
    chmodSync(desk.app.data, 0o555);
  }),

  /** The port that phones know is taken by somebody else when the app opens again. */
  async port(desk) {
    await desk.open();
    const { port, pid } = desk.core;
    await desk.quits();
    await desk.client.call('core.shutdown', {});
    await until('the core ends', 30, () => !isRunning(pid));
    const other = createServer(socket => socket.destroy());
    await new Promise<void>((is, not) => { other.once('error', not); other.listen(port, '127.0.0.1', () => is()); });
    try {
      await desk.open();
      desk.say('its port', desk.core.port === port ? 'the same' : 'another');
      desk.say('the page', await desk.told());
    } finally { other.close(); }
  },

  /** What the page asks the system to tell its person. */
  async notices(desk) {
    const tools = join(desk.app.directory, 'tools'), heard = join(desk.app.directory, 'heard');
    mkdirSync(tools);
    writeFileSync(join(tools, 'notify-send'), `#!/bin/sh\nprintf '%s | ' "$@" >> '${heard}'\necho >> '${heard}'\n`, { mode: 0o755 });
    await desk.open(linux ? { PATH: `${tools}:/usr/bin:/bin` } : {});
    await desk.sees(`(() => { window.__told = []; const inner = window.fetch;
      window.fetch = (address, options) => { if (String(address).endsWith('/notify')) { const { title, body } = JSON.parse(options.body); window.__told.push(title + ' | ' + body); } return inner(address, options); }; })()`);
    const done = await desk.conversation('A turn that ends'), asked = await desk.conversation('A question'), failed = await desk.conversation('A turn that fails'), permits = await desk.conversation('A permission');
    await desk.asks(done, 'Good morning');
    await desk.asks(failed, '[error]');
    for (const [threadId, prompt] of [[asked, '[question]'], [permits, '[permission]']] as const) {
      // Only a page that has the conversation open hears of it.
      await desk.shows(threadId);
      await desk.client.call('turns.start', { threadId, prompt });
      await until('it waits', 20, async () => (await desk.client.call('threads.get', { threadId })).status === 'waiting');
    }
    await Bun.sleep(3000);
    const told = await desk.sees<string[]>('window.__told'), given = existsSync(heard) ? readFileSync(heard, 'utf8').trim().split('\n') : [];
    for (const [at, words] of [...told, ...given].entries()) desk.say(`notice ${at + 1}`, words);
    desk.say('presence', Object.keys(await desk.invoke<object>('user_presence')));
  },

  /** Agents that a person installed with each of the usual tools, found by an app that no terminal started. */
  async path(desk) {
    const home = desk.app.home, roaming = join(home, 'AppData', 'Roaming'), local = join(home, 'AppData', 'Local');
    const places: Record<string, string> = windows
      ? { npm: join(roaming, 'npm'), scoop: join(home, 'scoop', 'shims'), winget: join(local, 'Microsoft', 'WinGet', 'Links'), volta: join(local, 'Volta', 'bin'), bun: join(home, '.bun', 'bin'), native: join(home, '.local', 'bin'), pnpm: join(local, 'pnpm'), nvm: join(roaming, 'nvm', 'v22.1.0'), fnm: join(roaming, 'fnm', 'node-versions', 'v22.1.0', 'installation') }
      : { native: join(home, '.local', 'bin'), 'npm-global': join(home, '.npm-global', 'bin'), bun: join(home, '.bun', 'bin'), cargo: join(home, '.cargo', 'bin'), volta: join(home, '.volta', 'bin'), nvm: join(home, '.nvm', 'versions', 'node', 'v22.1.0', 'bin'), fnm: join(home, ...(linux ? ['.local', 'share', 'fnm'] : ['Library', 'Application Support', 'fnm']), 'node-versions', 'v22.1.0', 'installation', 'bin'),
        pnpm: join(home, ...(linux ? ['.local', 'share', 'pnpm'] : ['Library', 'pnpm'])), asdf: join(home, '.asdf', 'shims'), mise: join(home, '.local', 'share', 'mise', 'shims'), ...(linux ? {} : { homebrew: '/opt/homebrew/bin' }) };
    // On Windows these tools write themselves into the person's own PATH, which the app has as every other.
    const around = windows ? { BOITE_HOST_AGENTS: undefined, USERPROFILE: home, APPDATA: roaming, LOCALAPPDATA: local, PATH: [`${process.env.SystemRoot}\\System32`, process.env.SystemRoot, ...Object.values(places)].join(';') } : {};
    if (windows) places['npm, not in PATH'] = join(roaming, 'npm', 'node_modules', '@openai', 'codex', 'node_modules', '@openai', 'codex-win32-x64', 'vendor', 'x86_64-pc-windows-msvc', 'bin');
    await desk.open(around);
    for (const [tool, place] of Object.entries(places)) {
      const program = join(place, windows ? (['native', 'winget', 'scoop', 'npm, not in PATH'].includes(tool) ? 'codex.exe' : 'codex.cmd') : 'codex');
      mkdirSync(place, { recursive: true });
      if (windows && program.endsWith('.exe')) writeFileSync(program, readFileSync(join(process.env.SystemRoot!, 'System32', 'where.exe')));
      else writeFileSync(program, windows ? '@echo codex-cli 0.150.0\r\n' : '#!/bin/sh\necho codex-cli 0.150.0\n', { mode: 0o755 });
      const found = await desk.client.call('providers.reload', {}).then(({ loaded }) => loaded.find(({ id }) => id === 'codex'), why);
      desk.say(`codex of ${tool}`, typeof found === 'object' ? { available: found.available, ...(found as { command?: string }).command && { command: (found as { command?: string }).command } } : String(found));
      rmSync(program);
    }
  },

  /** What an agent reaches through its core: the screen, the windows and the app. */
  async agent(desk) {
    await desk.open();
    const threadId = await desk.conversation('An agent');
    writeFileSync(join(desk.app.directory, "Projet d'équipe été", 'page.html'), '<title>Été</title><h1>Bonjour</h1>');
    const script = join(desk.app.directory, windows ? 'boites.cmd' : 'boites.sh');
    writeFileSync(script, windows ? '@call boite %* 2>&1\r\n@echo ends with %errorlevel%\r\n' : 'boite "$@" 2>&1\necho "ends with $?"\n');
    for (const words of ['window list', 'window', 'desktop status', 'show', 'show page.html', 'browser status', 'browse page.html', 'preview page.html', 'usage', 'where', 'state', 'device']) {
      desk.say(`boite ${words}`, (await desk.asks(threadId, `[spawn:${windows ? script : `sh ${script}`} ${words}]`).catch(why)).trim());
    }
  },

  /** The page of an agent in the window, from its first tab to another core. */
  async browser(desk) {
    await desk.open();
    const threadId = await desk.conversation('A page');
    const site = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: request => new Response(`<title>Site ${new URL(request.url).pathname}</title><h1>cookies: ${request.headers.get('cookie') ?? 'none'}</h1><input id=name>`, { headers: { 'content-type': 'text/html; charset=utf-8', 'set-cookie': 'kept=été; Max-Age=86400' } }) });
    try {
      const boite = async (words: string) => (await desk.asks(threadId, `[spawn:boite browser ${words}]`).catch(why)).trim();
      for (const words of [`open http://127.0.0.1:${site.port}/one`, 'status', `open http://127.0.0.1:${site.port}/two`, 'get text h1', 'tab list', 'type input bonjour', 'snapshot', 'eval document.title', 'profiles']) desk.say(`browser ${words.replace(String(site.port), '<port>')}`, await boite(words));
      await desk.picture('browser');
      const { pid } = desk.core;
      process.kill(pid, 'SIGKILL');
      await desk.reach(pid);
      await desk.ready();
      await Bun.sleep(3000);
      for (const words of ['status', `open http://127.0.0.1:${site.port}/three`, 'get text h1', 'tab list']) desk.say(`browser ${words.replace(String(site.port), '<port>')} of the next core`, await boite(words));
      desk.say('the page', await desk.told());
    } finally { site.stop(true); }
  },

  /** What a site asks of whoever looks at it, answered by an agent: its words, its files, its passkeys and its size. */
  async asked(desk) {
    await desk.open();
    const threadId = await desk.conversation('A page that asks');
    const site = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: request => new URL(request.url).pathname === '/file'
      ? new Response('Bonjour\n', { headers: { 'content-type': 'text/plain', 'content-disposition': "attachment; filename*=UTF-8''%C3%A9t%C3%A9.txt" } })
      : new Response(ASKS, { headers: { 'content-type': 'text/html; charset=utf-8', 'set-cookie': 'kept=1; Max-Age=86400' } }) });
    try {
      const at = `http://localhost:${site.port}`, ids = new Map<string, string>();
      const boite = async (words: string, as = words) => {
        let said = (await desk.asks(threadId, `[spawn:boite browser ${words}]`).catch(why)).trim();
        for (const [id, name] of ids) said = said.replaceAll(id, name);
        desk.say(as.replace(at, '<site>'), said);
      };
      const id = async (words: string, name: string): Promise<string> => {
        const said = await desk.asks(threadId, `[spawn:boite browser ${words} --json]`).catch(why), found = /"id": ?"([^"]+)"/.exec(said)?.[1];
        if (found !== undefined) ids.set(found, name);
        return found ?? 'none';
      };
      for (const words of [`open ${at}/one`, 'dialog accept Ada', 'click .ask', 'eval document.title', 'set viewport 500 600', 'eval innerWidth', 'reset-viewport', 'set media dark', 'eval dark', 'screenshot shot.png', 'click .file']) await boite(words);
      const file = await id('downloads', '<file>');
      await boite(`download wait ${file}`, 'download wait');
      await boite(`download save ${file}`, 'download save');
      await boite('click .make');
      await boite(`passkey create ${await id('passkey status', '<first>')} key.json`, 'passkey create');
      await boite('eval document.title', 'the page with its passkey');
      await boite('click .use');
      await boite(`passkey use ${await id('passkey status', '<second>')} key.json`, 'passkey use');
      await boite('eval document.title', 'the page signed in to');
      await boite('click .use', 'click .use again');
      await boite(`passkey cancel ${await id('passkey status', '<third>')}`, 'passkey cancel');
      await boite('eval document.title', 'the page refused');
      for (const words of [`open ${at}/two --profile private`, 'tab list', 'network', 'diagnostics', 'close']) await boite(words);
      await desk.picture('asked');
    } finally { site.stop(true); }
  },

  /** A window of another app, which an agent wants to see and the person allows or not. */
  async window(desk) {
    await desk.open();
    const threadId = await desk.conversation('A window'), { windows: all, support } = await desk.client.call('windows.list', { threadId });
    const one = all.find(({ minimized, excluded }) => !minimized && !excluded);
    desk.say('the windows', { support, one: one?.process ?? 'none' });
    if (!one) return;
    const boite = (words: string) => desk.asks(threadId, `[spawn:boite window ${words}]`).catch(why);
    for (const answer of ['refuse', 'once', 'always', null] as const) {
      const said = boite(`screenshot --id ${one.id}`);
      if (answer !== null) {
        const { requestId } = await until('the person is asked', 30, async () => (await desk.client.call('threads.get', { threadId })).messages.flatMap(({ parts }) => parts).flatMap(part => part.type === 'window_consent' && part.answer === null ? [part] : [])[0]);
        if (answer === 'refuse') await desk.picture('window');
        await desk.client.call('windows.consent', { threadId, requestId, answer });
      }
      desk.say(`a picture, ${answer ?? 'allowed before'}`, (await said).replaceAll(one.id, '<window>'));
    }
    desk.say('a sheet', (await boite(`clip --id ${one.id} --seconds 1`)).replaceAll(one.id, '<window>'));
    desk.say('watching', (await boite(`watch --id ${one.id}`)).replaceAll(one.id, '<window>'));
    desk.say('a frame', await desk.client.call('windows.frame', { threadId, windowId: one.id }).then(({ width, height, unchanged }) => ({ width, height, unchanged: unchanged ?? false }), why));
    desk.say('the end', await boite('close'));
  },
};

/** A site that asks for a name, gives a file, and makes and uses a passkey. */
const ASKS = `<!doctype html><title>Asks</title>
<button class=ask onclick="document.title = prompt('Your name?')">Ask</button> <a class=file href=/file>A file</a>
<button class=make onclick="make()">Make a passkey</button> <button class=use onclick="use()">Sign in</button>
<script>
const some = length => crypto.getRandomValues(new Uint8Array(length));
const told = asked => asked.then(key => document.title = 'a passkey: ' + key.type, error => document.title = 'none: ' + error.name);
Object.defineProperty(window, 'dark', { get: () => matchMedia('(prefers-color-scheme: dark)').matches });
const make = () => told(navigator.credentials.create({ publicKey: { challenge: some(32), rp: { id: 'localhost', name: 'A site' }, user: { id: some(8), name: 'ada', displayName: 'Ada' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }], authenticatorSelection: { residentKey: 'required' } } }));
const use = () => told(navigator.credentials.get({ publicKey: { challenge: some(32), rpId: 'localhost' } }));
</script>`;

/** The app is used once, closed whole, spoiled, and opened again. */
function broken(spoil: (desk: Desk) => void): Door {
  return async desk => {
    await desk.open();
    const threadId = await desk.conversation('Before');
    await desk.asks(threadId, 'Good morning');
    // The page keeps its lists for the next start a moment after they changed.
    await Bun.sleep(3000);
    const { pid } = desk.core;
    // The app first, as its page starts another core at once.
    await desk.quits();
    await desk.client.call('core.shutdown', {}).catch(() => undefined);
    await until('the core ends', 30, () => !isRunning(pid));
    const last = desk.logged('shell.core.').length;
    try {
      spoil(desk);
      const kept = existsSync(join(desk.app.data, 'core.json')) ? statSync(join(desk.app.data, 'core.json')).mtimeMs : 0;
      await desk.open({}, false);
      const listens = desk.listens();
      await Bun.sleep(25_000);
      await desk.picture('broken');
      const { words, timed } = await listens();
      desk.say('what the page says', words);
      console.log(`      ${timed}`);
      const now = existsSync(join(desk.app.data, 'core.json')) ? statSync(join(desk.app.data, 'core.json')).mtimeMs : 0;
      desk.say('a core', now > kept ? 'it answers' : 'none');
      desk.say('the app', isRunning(desk.shellPid()) ? 'it is open' : 'it ended');
      console.log(`      ${desk.logged('shell.core.').slice(last).map(line => JSON.stringify(line)).slice(0, 12).join('\n      ')}`);
      desk.say('the folder', readdirSync(desk.app.data).filter(name => !/^(logs|EBWebView|shell)/.test(name)).sort().join(', '));
      if (now > kept) {
        await desk.reach();
        desk.say('its conversations', (await desk.client.call('threads.list', { includeArchived: true })).map(({ title }) => title));
      }
    } finally {
      if (!windows) { chmodSync(desk.app.data, 0o755); for (const name of readdirSync(desk.app.data)) if (statSync(join(desk.app.data, name)).isFile()) chmodSync(join(desk.app.data, name), 0o644); }
    }
  };
}


