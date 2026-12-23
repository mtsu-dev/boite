/** Puts the program of `BOITE_TEST_CLI` in place of the TypeScript command line in a test: `tests.ts --cli`. */
import { mock } from 'bun:test';
import { join } from 'node:path';
import * as real from '../../packages/core/src/cli.ts';
import type { CliIo } from '../../packages/core/src/cli.ts';

const PROGRAM = process.env.BOITE_TEST_CLI as string;
/** What a program needs to find its folders, which a test does not repeat in the variables it gives. */
const SURROUNDINGS = ['PATH', 'HOME', 'TMPDIR', 'LANG', 'BOITE_DATA_DIR', 'BOITE_WEB'];

async function said(from: ReadableStream<Uint8Array>, tell: (text: string) => void): Promise<void> {
  const decoder = new TextDecoder();
  for await (const piece of from) tell(decoder.decode(piece, { stream: true }));
}

async function runCli(argv: string[], io: CliIo): Promise<number> {
  const env = { ...Object.fromEntries(SURROUNDINGS.map((name) => [name, process.env[name]])), ...io.env };
  const stdin = io.stdin === undefined ? 'ignore' as const : new Blob([await io.stdin()]);
  const program = Bun.spawn([PROGRAM, ...argv], { cwd: io.cwd, env, stdin, stdout: 'pipe', stderr: 'pipe' });
  await Promise.all([said(program.stdout, io.out), said(program.stderr, io.err)]);
  return program.exited;
}

const path = join(import.meta.dir, '../../packages/core/src/cli.ts');
await mock.module(path, () => ({ ...real, runCli }));
