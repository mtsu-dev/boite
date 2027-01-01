import { afterAll, expect, test } from 'bun:test';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// The two scripts of rust.yml, with a cargo that only says what the test wants.
const folder = mkdtempSync(join(tmpdir(), 'rust-jobs-'));
afterAll(() => rmSync(folder, { recursive: true, force: true }));
const inBash = process.platform === 'win32' ? test.skip : test;

const failure = (...names: string[]) => [
  'failures:', '', `---- ${names[0]} stdout ----`, "thread 'main' panicked at a line:", '    an_answer_of_one_word', '',
  'failures:', ...names.map((name) => `    ${name}`), '', 'test result: FAILED. 3 passed; 1 failed; 0 ignored', '',
].join('\n');
const target = '\u001b[1m\u001b[91merror\u001b[0m: test failed, to rerun pass `-p boite-it --test it`\n';

/** What the part does when its first run says this and fails, and the second one ends with this code. */
function part(name: string, says: string, { again = '1', second = 0 } = {}) {
  const at = join(folder, name);
  mkdirSync(at, { recursive: true });
  writeFileSync(join(at, 'says'), says);
  writeFileSync(join(at, 'cargo'), `#!/usr/bin/env bash
case "$*" in
  *--list*) printf 'chat::a: test\\nchat::b: test\\ngit::c: test\\n' ;;
  'it '*--exact*) echo "$*" >> "$AT/again"; exit ${second} ;;
  'it '*) cat "$AT/says"; exit 101 ;;
esac
`);
  chmodSync(join(at, 'cargo'), 0o755);
  writeFileSync(join(at, 'again'), '');
  const run = Bun.spawnSync(['bash', join(import.meta.dir, 'rust-part.sh'), '2/2'], {
    env: { PATH: `${at}:${process.env.PATH}`, AT: at, AGAIN: again }, stdout: 'pipe', stderr: 'pipe',
  });
  return { code: run.exitCode, again: readFileSync(join(at, 'again'), 'utf8').trim(), said: run.stdout.toString() };
}

inBash('a test that failed in the merge queue runs once more, by its name', () => {
  const says = failure('chat::a', 'git::c') + target;
  const run = part('once', says);
  expect(run.again).toBe('it --locked --quiet --no-fail-fast -- --exact chat::a git::c');
  expect(run.code).toBe(0);
  expect(run.said).toContain('Failed once, run again::chat::a git::c');
  expect(part('twice', says, { second: 101 }).code).toBe(1);
  // A test that starts its own program again says its failure twice, for one that failed.
  expect(part('itself', failure('chat::a') + failure('chat::a') + target).code).toBe(0);
  // As Windows ends its lines.
  expect(part('windows', says.replaceAll('\n', '\r\n')).code).toBe(0);
});

inBash('what failed stays failed on a pull request, and when a program died or did not compile', () => {
  const says = failure('chat::a') + target;
  for (const [name, run] of Object.entries({
    pull: part('pull', says, { again: '' }),
    died: part('died', `${says}${target}`),
    diedAndItself: part('diedAndItself', `${says}${says}${target}${target}`),
    // Its child told its failure, then it died itself.
    diedAfter: part('diedAfter', `${says}\nCaused by:\n  process didn't exit successfully: \`target/debug/deps/it\` (signal: 11, SIGSEGV)\n`),
    example: part('example', says + failure('src/lib.rs - foo (line 10)') + target),
    compiles: part('compiles', 'error: could not compile `boite-it` (test "it") due to 1 previous error\n'),
  })) expect([run.code, run.again], name).toEqual([1, '']);
});

test('the tests that play the program are built without the core, and `cargo it` builds the program', () => {
  const root = join(import.meta.dir, '../..');
  const manifest = Bun.TOML.parse(readFileSync(join(root, 'crates/it/Cargo.toml'), 'utf8')) as Record<string, object>;
  const names = ['dependencies', 'dev-dependencies', 'build-dependencies'].flatMap((kind) => Object.keys(manifest[kind] ?? {}));
  expect(names).toContain('api');
  // An edit in the core would build them again, a third of the wait (docs/internals/development.md#the-tests-of-the-core).
  expect(names.filter((name) => /^boite[-_](core|cli)$/.test(name))).toEqual([]);
  const { alias } = Bun.TOML.parse(readFileSync(join(root, '.cargo/config.toml'), 'utf8')) as { alias: { it: string } };
  expect(alias.it.split(' ')).toEqual(expect.arrayContaining(['boite-cli', 'program', 'boite-it', 'it']));
});

test('the tests that play the program look at the same sources as the key of the kept core', () => {
  const root = join(import.meta.dir, '../..');
  const guard = readFileSync(join(root, 'crates/cli/tests/it/core/built.rs'), 'utf8');
  const sources = [...guard.match(/^const SOURCES[^=]*= \[(.*?)^\];/ms)![1]!.matchAll(/"([^"]+)"/g)].map(([, path]) => path!);
  const key = readFileSync(join(root, '.github/actions/kept-core/action.yml'), 'utf8').match(/hashFiles\((.*)\)/)![1]!;
  // How the core is packed is not in the program that a test plays.
  const kept = [...key.matchAll(/'([^']+)'/g)].map(([, path]) => path!)
    .filter((path) => !path.startsWith('!') && path !== 'apps/shell/scripts/build-core.ts');
  const covers = (path: string, source: string) => path === `${source}/**` || new Bun.Glob(path).match(source);
  expect(sources.length).toBeGreaterThan(5);
  expect(sources.filter((source) => !kept.some((path) => covers(path, source)))).toEqual([]);
  expect(kept.filter((path) => !sources.some((source) => covers(path, source)))).toEqual([]);
});

test('the plan knows every file outside crates that the Rust sources read, and what its jobs run', () => {
  const root = join(import.meta.dir, '../..');
  const plan = readFileSync(join(import.meta.dir, 'rust-plan.sh'), 'utf8');
  const reads = new RegExp(plan.match(/^readonly READS='(.*)'$/m)![1]!);
  const named = new Set(['Cargo.toml', 'Cargo.lock', '.cargo/config.toml', 'vendor/epaint/Cargo.toml', 'crates/core/src/lib.rs']);
  for (const file of new Bun.Glob('crates/**/*.rs').scanSync(root)) {
    // As `"../../../../packages/a.json"`, or after the folder of the crate: `"/../../package.json"`.
    for (const [, path] of readFileSync(join(root, file), 'utf8').matchAll(/"\/?(?:\.\.\/){2,}([\w.@/-]+)"/g)) {
      const at = join(root, path!);
      if (!path!.startsWith('crates/') && existsSync(at)) named.add(statSync(at).isDirectory() ? `${path}/a` : path!);
    }
  }
  const jobs = ['.github/workflows/rust.yml', 'scripts/ci/rust-part.sh'].map((file) => readFileSync(join(root, file), 'utf8')).join('\n');
  const run = [...jobs.matchAll(/\b(?:bash|bun) ([\w./-]+\.(?:sh|ts))\b/g)].map(([, path]) => path!);
  expect(run).toContain('packages/core/bin/install-linux-sandbox.ts');
  for (const path of [...run, 'packages/core/package.json']) named.add(path);
  expect(named.size).toBeGreaterThan(20);
  expect([...named].filter((path) => !reads.test(path))).toEqual([]);
  for (const path of ['README.md', 'docs/README.md', 'packages/ui/src/App.svelte', 'apps/mobile/package.json']) expect(reads.test(path), path).toBe(false);
});

inBash('the plan runs the Rust core when a change reaches it, and Linux alone in the queue', () => {
  const repo = join(folder, 'repo');
  for (const path of ['crates/core', 'packages/core/src']) mkdirSync(join(repo, path), { recursive: true });
  const git = (...args: string[]) => {
    const run = Bun.spawnSync(['git', '-c', 'user.name=test', '-c', 'user.email=test@localhost', ...args], { cwd: repo });
    expect(run.exitCode, args.join(' ')).toBe(0);
    return run.stdout.toString().trim();
  };
  const commit = (file: string) => {
    writeFileSync(join(repo, file), String(Math.random()));
    git('add', '.');
    git('commit', '--quiet', '--message', file);
    return git('rev-parse', 'HEAD');
  };
  const plan = (event: string, base = '', onto = 'main') => Bun.spawnSync(['bash', join(import.meta.dir, 'rust-plan.sh')], {
    cwd: repo, env: { PATH: process.env.PATH, BASE_SHA: base, GITHUB_EVENT_NAME: event, GITHUB_BASE_REF: onto },
  }).stdout.toString();
  git('init', '--quiet', '--initial-branch', 'main');
  commit('README.md');
  // Each pull request is a merge onto main, which went on since it was made: what others changed there is not its own.
  const pull = (name: string, file: string, onMain: string) => {
    git('checkout', '--quiet', '-b', name);
    commit(file);
    git('checkout', '--quiet', 'main');
    const main = commit(onMain);
    git('checkout', '--quiet', '--detach');
    git('merge', '--quiet', '--no-ff', '--message', name, name);
    const said = { pull: plan('pull_request'), queue: plan('merge_group', main) };
    git('checkout', '--quiet', 'main');
    return said;
  };
  expect(pull('docs', 'GUIDE.md', 'crates/core/other.rs')).toEqual({ pull: 'core=false\nsystems=false\n', queue: 'core=false\nsystems=false\n' });
  expect(pull('core', 'crates/core/lib.rs', 'NEWS.md')).toEqual({ pull: 'core=true\nsystems=true\n', queue: 'core=true\nsystems=false\n' });
  expect(pull('accent', 'crates/core/caf\u00e9.rs', 'NEWS.md').pull).toBe('core=true\nsystems=true\n');
  expect(pull('takeover', 'packages/core/src/journal.ts', 'NEWS.md').pull).toBe('core=true\nsystems=false\n');
  // One on top of another that changes the core: it can be moved to main, and no run starts then.
  git('update-ref', 'refs/remotes/origin/main', 'main');
  git('checkout', '--quiet', '-b', 'below');
  commit('crates/core/below.rs');
  git('checkout', '--quiet', '-b', 'above');
  commit('ABOVE.md');
  git('checkout', '--quiet', '--detach', 'below');
  git('merge', '--quiet', '--no-ff', '--message', 'above', 'above');
  expect(plan('pull_request', '', 'below')).toBe('core=true\nsystems=true\n');
  // A run by hand, and the workflows that call it.
  for (const event of ['workflow_dispatch', 'schedule', 'push']) expect(plan(event)).toBe('core=true\nsystems=true\n');
});
