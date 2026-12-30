/**
 * Holds what the Rust core says against the contract of its clients, which is
 * TypeScript: each answer and event becomes a typed literal, and the compiler
 * tells what is missing, misspelled or one too many.
 *
 *     bun scripts/port/wire.ts                 what the integration tests hear
 *     bun scripts/port/wire.ts <recording>...  recordings made with BOITE_WIRE=<file>
 */
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const ROOT = join(import.meta.dir, '..', '..');
/** Text this long says nothing more to a type, and a compiler reads all of it. */
const LONG = 200;
/** What the tests call a thing of a newer version, which passes through and which no contract knows yet. */
const NEWER = 'ofTomorrow';
/** What only the window in Rust asks for: `OURS` in `crates/api/tests/contract.rs`. */
const OURS = ['turns.steps', 'turn.step', 'messages.prompts'];

interface Said {
  kind: 'result' | 'event';
  name: string;
  json: string;
}

/** Runs the integration tests with a recording on, and gives where it is. */
function listen(folder: string): string {
  const recording = join(folder, 'tests.tsv');
  const command = ['cargo', 'test', '--quiet', '--package', 'boite-cli', '--test', 'it'];
  const tests = Bun.spawnSync(command, { cwd: ROOT, env: { ...process.env, BOITE_WIRE: recording }, stdout: 'inherit', stderr: 'inherit' });
  if (tests.exitCode !== 0) throw new Error(`the integration tests failed (${tests.exitCode})`);
  return recording;
}

/** What a recording holds, each thing once. */
function read(recordings: readonly string[]): Said[] {
  const said = new Map<string, Said>();
  for (const line of recordings.flatMap((file) => readFileSync(file, 'utf8').split('\n'))) {
    const [kind, name, ...rest] = line.split('\t');
    if (name === undefined || (kind !== 'result' && kind !== 'event') || OURS.includes(name)) continue;
    const known = (key: string, value: unknown): unknown => (key === NEWER ? undefined : typeof value === 'string' ? value.slice(0, LONG) : value);
    const json = JSON.stringify(JSON.parse(rest.join('\t'), known));
    said.set(`${kind} ${name} ${json}`, { kind, name, json });
  }
  return [...said.values()];
}

/** The compiler's complaints, by the line they are about. */
function compile(folder: string, said: readonly Said[]): Map<number, string> {
  const contract = JSON.stringify(join(ROOT, 'packages/contracts/src/index.ts'));
  const head = `import type { RpcEvents, RpcMethods } from ${contract};\n`;
  const literals = said.map(({ kind, name, json }, index) => {
    const type = kind === 'result' ? `RpcMethods['${name}']['result']` : `RpcEvents['${name}']`;
    return `export const said${index}: ${type} = ${json};\n`;
  });
  writeFileSync(join(folder, 'said.ts'), head + literals.join(''));
  const config = { extends: join(ROOT, 'tsconfig.base.json'), compilerOptions: { types: [] }, files: ['said.ts'] };
  writeFileSync(join(folder, 'tsconfig.json'), JSON.stringify(config));

  const tsc = join(ROOT, 'packages/contracts/node_modules/.bin/tsc');
  const checked = Bun.spawnSync([tsc, '--pretty', 'false', '--project', folder]);
  const complaints = new Map<number, string>();
  let about = -1;
  for (const line of checked.stdout.toString().split('\n')) {
    const found = /said\.ts\((\d+),\d+\): error TS\d+: (.*)/.exec(line);
    // The import is line 1, so the literal `n` is line `n + 2`.
    if (found?.[1] !== undefined) about = Number(found[1]) - 2;
    const text = found?.[2] ?? (line.startsWith('  ') ? line : '');
    if (text !== '') complaints.set(about, `${complaints.get(about) ?? ''}\n    ${text}`);
  }
  if (checked.exitCode !== 0 && complaints.size === 0) throw new Error(checked.stdout.toString() + checked.stderr.toString());
  return complaints;
}

const folder = mkdtempSync(join(tmpdir(), 'boite-wire-'));
try {
  const given = process.argv.slice(2);
  const said = read(given.length > 0 ? given : [listen(folder)]);
  const complaints = compile(folder, said);

  const kinds = new Map<string, { said: number; wrong: Map<string, string> }>();
  said.forEach(({ kind, name, json }, index) => {
    const known = kinds.get(`${kind} ${name}`) ?? { said: 0, wrong: new Map() };
    known.said += 1;
    const complaint = complaints.get(index);
    if (complaint !== undefined && !known.wrong.has(complaint)) known.wrong.set(complaint, json.slice(0, 400));
    kinds.set(`${kind} ${name}`, known);
  });
  for (const [name, { said: times, wrong }] of [...kinds].sort(([a], [b]) => a.localeCompare(b))) {
    console.log(`${wrong.size === 0 ? 'ok   ' : 'WRONG'} ${name} (${times})`);
    for (const [complaint, example] of wrong) console.log(`${complaint}\n    ${example}\n`);
  }
  console.log(`${said.length} things said, ${kinds.size} kinds, ${complaints.size} wrong`);
  process.exitCode = complaints.size === 0 ? 0 : 1;
} finally {
  rmSync(folder, { recursive: true, force: true });
}
