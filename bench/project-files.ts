/**
 * What Boite does to the folder of a person's project while agents work in it: how long it reads a repository of 50,000
 * files and for whom, whether it leaves anything there, and whether it ever stands in the way of a program that
 * replaces, renames or deletes files, which Windows refuses while somebody holds them. The same is counted beside
 * `git status` alone, which most editors run.
 *
 *   bun bench/project-files.ts <boite> [<another boite>] [--files 50000] [--turns 10]
 */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { startRustCore, type RustCore } from './lib/rust-core.ts';

const { values: options, positionals } = parseArgs({ allowPositionals: true, options: { files: { type: 'string', default: '50000' }, turns: { type: 'string', default: '10' } } });
const binaries = positionals.map((path) => resolve(path));
assert(binaries.length > 0, 'give the path of boite');
const [FILES, TURNS] = [Number(options.files), Number(options.turns)];
const root = mkdtempSync(join(tmpdir(), 'boite-project-'));
const project = join(root, 'project');
type Call = (method: string, params: unknown) => Promise<any>;

for (let folder = 0; folder < Math.ceil(FILES / 100); folder++) {
  const inside = join(project, 'src', `part-${folder % 50}`, `module-${folder}`);
  mkdirSync(inside, { recursive: true });
  for (let file = 0; file < 100; file++) writeFileSync(join(inside, `file-${file}.ts`), `export const value${file} = ${folder * file};\n`);
}
// What a build writes, which git is told to leave alone.
const built = join(project, 'build', 'out');
mkdirSync(built, { recursive: true });
for (let file = 0; file < 100; file++) writeFileSync(join(built, `file-${file}.ts`), `${file}`);
writeFileSync(join(project, '.gitignore'), 'build/\n');
const git = (...args: string[]): void => assert(Bun.spawnSync(['git', '-c', 'user.name=bench', '-c', 'user.email=bench@example.com', ...args], { cwd: project }).success, `git ${args[0]} failed`);
git('init', '-q'); git('add', '.'); git('commit', '-qm', 'first'); git('status');

/** Every file git keeps for itself there, with its size and time. */
function own(): Map<string, string> {
  const all = new Map<string, string>();
  const read = (at: string): void => {
    for (const one of readdirSync(at, { withFileTypes: true })) {
      const path = join(at, one.name);
      if (one.isDirectory()) read(path);
      else { const { size, mtimeMs } = statSync(path); all.set(path.slice(project.length), `${size} ${mtimeMs}`); }
    }
  };
  read(join(project, '.git'));
  return all;
}

interface Work { tries: number; refused: Map<string, number>; longest: number }

/** Works in a folder as an editor and a build do, until `over`, and counts what the system refused. */
async function person(folder: string, over: () => boolean): Promise<Work> {
  const [refused, away] = [new Map<string, number>(), `${folder}-away`];
  let [tries, longest] = [0, 0];
  const attempt = (name: string, act: () => void): boolean => {
    tries++;
    const began = performance.now();
    try { act(); return true; } catch (error) {
      const code = `${name}: ${(error as NodeJS.ErrnoException).code}`;
      refused.set(code, (refused.get(code) ?? 0) + 1);
      return false;
    } finally { longest = Math.max(longest, performance.now() - began); }
  };
  for (let round = 0; !over(); round++) {
    const file = join(folder, `file-${round % 100}.ts`);
    attempt('write', () => writeFileSync(file, `export const value = ${round};\n`));
    // An editor writes beside the file and puts that in its place.
    writeFileSync(`${file}.tmp`, `export const value = ${round + 1};\n`);
    if (!attempt('replace', () => renameSync(`${file}.tmp`, file))) unlinkSync(`${file}.tmp`);
    if (attempt('delete', () => unlinkSync(file))) writeFileSync(file, `export const value = ${round};\n`);
    if (attempt('rename a folder', () => renameSync(folder, away))) while (!attempt('rename it back', () => renameSync(away, folder))) await Bun.sleep(1);
    await Bun.sleep(2);
  }
  return { tries, refused, longest };
}

/** The same in a folder of the project and in one that git ignores. */
const both = (over: () => boolean): Promise<Work[]> => Promise.all([join(project, 'src', 'part-7', 'module-7'), built].map((folder) => person(folder, over)));
const told = ({ tries, refused }: Work): string => {
  const sum = [...refused.values()].reduce((all, count) => all + count, 0);
  return `${sum} of ${tries}${sum ? ` (${[...refused].map(([name, count]) => `${name} ${count}`).join(', ')})` : ''}`;
};

const median = (values: number[]): string => { const sorted = values.toSorted((one, other) => one - other); return `${sorted[sorted.length >> 1]!.toFixed(0)} [${sorted.at(-1)!.toFixed(0)}]`; };
const [rows, refusals]: [string[], string[]] = [[], []];
const cores: RustCore[] = [];
try {
  console.log(`${process.platform}, ${FILES} files\n`);
  const alone = async (name: string, beside: () => Promise<unknown>): Promise<void> => {
    let over = false;
    const works = both(() => over);
    const until = Date.now() + 6_000;
    while (Date.now() < until) await beside();
    over = true;
    const done = await works;
    refusals.push(`| ${name} | ${done.map(told).join(' | ')} | ${Math.max(...done.map(({ longest }) => longest)).toFixed(0)} |`);
  };
  await alone('nothing else', () => Bun.sleep(100));
  await alone('git status, again and again, with no Boite', () => Bun.spawn(['git', 'status', '--porcelain'], { cwd: project, stdout: 'ignore', stderr: 'ignore', windowsHide: true }).exited);
  for (const [index, binary] of binaries.entries()) {
    const home = join(root, String(index));
    mkdirSync(join(home, 'data'), { recursive: true });
    const core = await startRustCore(binary, join(home, 'data'), { HOME: home, USERPROFILE: home });
    cores.push(core);
    const client = await core.connect();
    const call = client.call as unknown as Call;
    const { id: projectId } = await call('projects.add', { path: project });
    const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
    const { id: threadId } = await call('threads.create', { projectId, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
    await call('threads.subscribe', { threadId });
    const turn = async (prompt: string): Promise<number> => {
      const { promise, resolve: done } = Promise.withResolvers<void>();
      const off = client.on('turn.finished', (event) => { if (event.threadId === threadId) done(); });
      const began = performance.now();
      await call('turns.start', { threadId, prompt });
      await promise;
      off();
      return performance.now() - began;
    };
    const first = await turn('/slow 0\nhello');
    const before = own();
    const [turns, statuses]: [number[], number[]] = [[], []];
    for (let run = 0; run < TURNS; run++) {
      turns.push(await turn('/slow 0\nhello'));
      const began = performance.now();
      await call('git.status', { threadId });
      statuses.push(performance.now() - began);
    }
    const after = own();
    const touched = [...new Set([...before.keys(), ...after.keys()])].filter((path) => before.get(path) !== after.get(path));
    const name = String.fromCharCode(65 + index);
    await alone(`${name}, turns of an agent, again and again`, () => turn('/slow 0\nhello'));
    await alone(`${name}, git.status, again and again`, () => call('git.status', { threadId }));
    rows.push(`| ${name} | ${first.toFixed(0)} | ${median(turns)} | ${median(statuses)} | ${touched.length ? touched.slice(0, 5).join(' ') : 'nothing'} |`);
    client.close();
    await core.stop();
  }
  console.log(`| Of | First turn ms | A turn ms, median [worst] | git.status ms | Changed in .git |\n|---|---:|---:|---:|---|\n${rows.join('\n')}\n`);
  console.log(`| Beside | Refused in a folder of the project | In one that git ignores | Longest wait ms |\n|---|---|---|---:|\n${refusals.join('\n')}`);
} finally {
  for (const core of cores) await core.stop();
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
process.exit(0);
