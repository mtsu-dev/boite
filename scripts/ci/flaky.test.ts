import { expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { failedIn, failedTests, namePattern, QUARANTINE, quarantined, ranAgain, retries, RETRY_LIMIT } from './flaky.ts';

const ROOT = resolve(import.meta.dir, '../..');
const entry = (file: string, name: string) => ({ file, test: name, reason: 'seen' });

test('failed tests are named only when every counted failure has a name', () => {
  const two = '(pass) fine [1.00ms]\n(fail) group > a, b [12.31ms]\n(fail) top (x) [5ms]\n\n 1 pass\n 2 fail\n';
  expect(failedTests(two)).toEqual(['group > a, b', 'top (x)']);
  expect(failedTests('\x1b[31m(fail)\x1b[0m one [3.00ms]\r\n 1 fail\r\n')).toEqual(['one']);
  // An error between tests is counted without a test name of its own.
  expect(failedTests('(fail) one [3.00ms]\n 2 fail\n')).toBeUndefined();
  // A crash or a killed process prints no failure at all.
  expect(failedTests('Segmentation fault\n')).toBeUndefined();
  // The core runner's summary repeats no count bun did not print.
  expect(failedTests('(fail) a\n 1 fail\n(fail) b\n 1 fail\n')).toEqual(['a', 'b']);
});

test('a run of several files names each failure once, not again in its closing recap', () => {
  // bun test over several files lists every skip and failure again before the counts.
  const several = [
    '(fail) relays reads [4246.43ms]', '(pass) other [1.00ms]', '',
    '1 tests skipped:', '(skip) killed outright', '', '',
    '1 tests failed:', '(fail) relays reads [4246.43ms]', '',
    ' 111 pass', ' 1 skip', ' 1 fail', 'Ran 113 tests across 39 files. [447.52s]', ''
  ].join('\r\n');
  expect(failedTests(several)).toEqual(['relays reads']);
  const two = '(fail) a [1ms]\n(fail) b [1ms]\n\n2 tests failed:\n(fail) a [1ms]\n(fail) b [1ms]\n\n 2 fail\n';
  expect(failedTests(two)).toEqual(['a', 'b']);
});

test('a retry needs every failure quarantined in a file that ran', () => {
  const list = [entry('tests/e2e/a.test.ts', 'one'), entry('tests/e2e/b.test.ts', 'two')];
  const absolute = join(ROOT, 'tests', 'e2e', 'a.test.ts');
  expect(quarantined(['one'], [absolute], list)).toEqual([list[0]!]);
  expect(quarantined(['one', 'two'], ['tests/e2e/a.test.ts', './tests/e2e/b.test.ts'], list)).toEqual(list);
  expect(quarantined(['one', 'other'], [absolute], list)).toBeUndefined();
  expect(quarantined(['two'], [absolute], list)).toBeUndefined();
  expect(quarantined(['(unnamed)'], [absolute], list)).toBeUndefined();
  expect(quarantined(undefined, [absolute], list)).toBeUndefined();
  expect(quarantined([], [absolute], list)).toBeUndefined();
});

test('each failure of a run of several files is found in the file bun printed before it', () => {
  const output = [
    'tests/e2e/a.test.ts:', '(pass) fine [1.00ms]', '(fail) group > one [2.00ms]', '',
    'tests/e2e/b.test.ts:', '(fail) two [3.00ms]', '',
    '2 tests failed:', '(fail) group > one [2.00ms]', '(fail) two [3.00ms]', '', ' 1 pass', ' 2 fail', '',
  ].join('\n');
  const files = [join(ROOT, 'tests', 'e2e', 'a.test.ts'), 'tests/e2e/b.test.ts'];
  expect(failedIn(output, files, ROOT)).toEqual([
    { file: 'tests/e2e/a.test.ts', test: 'group > one' }, { file: 'tests/e2e/b.test.ts', test: 'two' },
  ]);
  // One file: bun prints its path relative to the runner's directory, and it needs no header.
  expect(failedIn('(fail) one [1ms]\n 1 fail\n', [files[0]!])).toEqual([{ file: 'tests/e2e/a.test.ts', test: 'one' }]);
  // A failure under a file that did not run, or under no file, has no place to run again.
  expect(failedIn(output.replace('tests/e2e/b', 'tests/e2e/other'), files, ROOT)).toBeUndefined();
  expect(failedIn('(fail) one [1ms]\n 1 fail\n', files, ROOT)).toBeUndefined();
  expect(failedIn('Segmentation fault\n', files, ROOT)).toBeUndefined();
});

test('a failure is found under the header bun prints on GitHub Actions and off it', () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-flaky-'));
  try {
    const files = ['a.test.ts', 'b.test.ts'].map(name => join(dir, name));
    writeFileSync(files[0]!, "import { test } from 'bun:test';\ntest('one', () => {});\n");
    writeFileSync(files[1]!, "import { test } from 'bun:test';\ntest('two', () => { throw new Error('fixture'); });\n");
    // bun prints no header at all to an agent, and wraps it in a group on Actions.
    const { AI_AGENT: _agent, CLAUDECODE: _claude, GITHUB_ACTIONS: _actions, ...plain } = process.env;
    for (const env of [plain, { ...plain, GITHUB_ACTIONS: 'true' }]) {
      const run = Bun.spawnSync([process.execPath, 'test', ...files], { cwd: dir, env, stdout: 'pipe', stderr: 'pipe' });
      const output = run.stdout.toString() + run.stderr.toString();
      expect(run.exitCode).toBe(1);
      expect(failedIn(output, files, dir)).toEqual([{ file: relative(ROOT, files[1]!).replaceAll('\\', '/'), test: 'two' }]);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the merge queue retries any named failure, other runs only the quarantined ones', () => {
  const file = 'packages/core/test/a.test.ts';
  const list = [entry(file, 'known')];
  const output = (names: string[]) => `${names.map(name => `(fail) ${name} [1ms]`).join('\n')}\n ${names.length} fail\n`;
  expect(retries(output(['known']), [file], false, list)).toEqual(list);
  expect(retries(output(['known', 'new']), [file], false, list)).toBeUndefined();
  // Listed or not, each runs again once; the listed one keeps its reason.
  expect(retries(output(['known', 'new', 'new']), [file], true, list)).toEqual([list[0]!, { file, test: 'new' }]);
  const many = Array.from({ length: RETRY_LIMIT + 1 }, (_, index) => `broken ${index}`);
  expect(retries(output(many.slice(1)), [file], true, list)).toHaveLength(RETRY_LIMIT);
  expect(retries(output(many), [file], true, list)).toBeUndefined();
  // A crash, or an error no test owns, still fails at once.
  expect(retries('Segmentation fault\n', [file], true, list)).toBeUndefined();
  expect(retries('(fail) new [1ms]\n 2 fail\n', [file], true, list)).toBeUndefined();
  // The same name in another file of the run is not the quarantined test.
  const other = 'packages/core/test/b.test.ts';
  const elsewhere = `${file}:\n(pass) known [1ms]\n\n${other}:\n(fail) known [1ms]\n\n 1 pass\n 1 fail\n`;
  expect(retries(elsewhere, [file, other], false, list, ROOT)).toBeUndefined();
  expect(retries(elsewhere, [file, other], true, list, ROOT)).toEqual([{ file: other, test: 'known' }]);
  expect(retries(elsewhere.replace('(pass) known', '(fail) known').replace(`${other}:\n(fail)`, `${other}:\n(pass)`), [file, other], false, list, ROOT)).toEqual(list);
});

test('a retry counts only when every failed test ran again and passed', () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-flaky-'));
  try {
    const file = join(dir, 'fixture.test.ts');
    writeFileSync(file, [
      "import { describe, test } from 'bun:test';",
      "test('in Settings > Experiments', () => {});",
      "describe('group', () => { test('nested', () => {}); });",
      "test('other', () => { throw new Error('must not run'); });",
    ].join('\n'));
    const at = relative(ROOT, file).replaceAll('\\', '/');
    const real = [{ file: at, test: 'in Settings > Experiments' }, { file: at, test: 'group > nested' }];
    const gone = { file: at, test: 'gone' };
    // bun names its passing tests to a person and to CI, and only counts them to an agent.
    const { AI_AGENT: _agent, CLAUDECODE: _claude, ...plain } = process.env;
    for (const env of [plain, { ...plain, CLAUDECODE: '1' }]) {
      const run = (entries: { test: string }[]) => {
        const child = Bun.spawnSync([process.execPath, 'test', file, '-t', namePattern(entries)], { cwd: dir, env, stdout: 'pipe', stderr: 'pipe' });
        return { code: child.exitCode, output: child.stdout.toString() + child.stderr.toString() };
      };
      // A test whose own name holds the separator is selected like a nested one.
      const both = run(real);
      expect(both.code).toBe(0);
      expect(ranAgain(both.output, real, [file], dir)).toBe(true);
      // bun exits 0 although the pattern found only two of the three.
      const partial = run([...real, gone]);
      expect(partial.code).toBe(0);
      expect(ranAgain(partial.output, [...real, gone], [file], dir)).toBe(false);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a failed beforeAll or afterAll, which bun leaves unnamed, runs its whole file again', () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-flaky-'));
  try {
    const hook = join(dir, 'hook.test.ts');
    const fine = join(dir, 'fine.test.ts');
    writeFileSync(fine, "import { test } from 'bun:test';\ntest('fine', () => {});\n");
    const tests = "test('one', () => {}); test('two', () => {});";
    const { AI_AGENT: _agent, CLAUDECODE: _claude, GITHUB_ACTIONS: _actions, ...plain } = process.env;
    const run = (body: string, failures: number, env: Record<string, string>) => {
      rmSync(join(dir, 'runs'), { force: true });
      writeFileSync(hook, [
        "import { afterAll, beforeAll, describe, test } from 'bun:test';",
        "import { appendFileSync, readFileSync } from 'node:fs';",
        "const hook = () => {",
        "  appendFileSync(import.meta.dir + '/runs', '.');",
        `  if (readFileSync(import.meta.dir + '/runs', 'utf8').length <= ${failures}) throw new Error('setup');`,
        "};",
        body,
      ].join('\n'));
      const child = Bun.spawnSync([process.execPath, join(import.meta.dir, 'flaky.ts'), hook, fine], { cwd: dir, env: { ...plain, ...env }, stdout: 'pipe', stderr: 'pipe' });
      return { code: child.exitCode, output: child.stdout.toString() + child.stderr.toString(), runs: readFileSync(join(dir, 'runs'), 'utf8').length };
    };
    const top = `beforeAll(hook); ${tests}`;
    const queue = { BOITE_TEST_RETRY: 'failed' };
    for (const body of [top, `describe('group', () => { beforeAll(hook); ${tests} });`, `afterAll(hook); ${tests}`]) {
      const once = run(body, 1, queue);
      expect(once.output).toContain('Failed tests passed on retry');
      expect(once.output).toMatch(/^\s*2 pass$/m);
      expect(once).toMatchObject({ code: 0, runs: 2 });
    }
    // The headers of GitHub Actions, and an agent's output, which names no passing test.
    expect(run(top, 1, { ...queue, GITHUB_ACTIONS: 'true' })).toMatchObject({ code: 0, runs: 2 });
    expect(run(top, 1, { ...queue, CLAUDECODE: '1' })).toMatchObject({ code: 0, runs: 2 });
    // It gets one more run, not two, and none outside the merge queue.
    const broken = run(top, 2, queue);
    expect(broken.output).toContain('Failed tests failed again');
    expect(broken).toMatchObject({ code: 1, runs: 2 });
    expect(run(top, 1, { BOITE_TEST_RETRY: '' })).toMatchObject({ code: 1, runs: 1 });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a failed hook ran again only when a test of its own group passed', () => {
  const file = 'packages/core/test/a.test.ts';
  const output = '(pass) other > one [1ms]\n\n 1 pass\n 0 fail\n';
  expect(ranAgain(output, [{ file, test: 'group > (unnamed)' }], [file])).toBe(false);
  expect(ranAgain(output, [{ file, test: 'other > (unnamed)' }], [file])).toBe(true);
  expect(ranAgain(output, [{ file, test: '(unnamed)' }], [file])).toBe(true);
  expect(ranAgain('\n 0 pass\n 0 fail\n', [{ file, test: '(unnamed)' }], [file])).toBe(false);
});

test('the retry pattern selects exactly the quarantined tests in bun', () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-flaky-'));
  try {
    const file = join(dir, 'fixture.test.ts');
    writeFileSync(file, [
      "import { describe, test } from 'bun:test';",
      "describe('group (one)', () => { test('a, b: c [d]?', () => {}); test('a, b: c [d]? too', () => {}); });",
      "test('top level', () => {});",
      "test('other', () => { throw new Error('must not run'); });",
    ].join('\n'));
    const pattern = namePattern([entry('x', 'group (one) > a, b: c [d]?'), entry('x', 'top level')]);
    const run = Bun.spawnSync([process.execPath, 'test', file, '-t', pattern], { cwd: dir, stdout: 'pipe', stderr: 'pipe' });
    const output = run.stdout.toString() + run.stderr.toString();
    expect(run.exitCode).toBe(0);
    expect(output).toMatch(/^\s*2 pass$/m);
    expect(output).toMatch(/^\s*2 filtered out$/m);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('every quarantined test still exists and says why it is there', () => {
  for (const { file, test: name, reason } of QUARANTINE) {
    expect(reason.length).toBeGreaterThan(10);
    const source = readFileSync(join(ROOT, file), 'utf8');
    for (const part of name.split(' > ')) expect(source, `${file}: ${part}`).toContain(part);
  }
  expect(new Set(QUARANTINE.map(item => `${item.file}\0${item.test}`)).size).toBe(QUARANTINE.length);
});
