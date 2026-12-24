import { chmodSync, writeFileSync } from 'node:fs';

/**
 * A script of Bun as one program, which any core can start: only the TypeScript core knows how to run a `.ts` file.
 * Windows has no script that is a program, so there Bun packs this one in an executable.
 */
export async function programOf(script: string, path: string): Promise<string> {
  if (process.platform !== 'win32') return shellProgram(path, `exec '${process.execPath}' '${script}' "$@"`);
  const packed = Bun.spawn([process.execPath, 'build', '--compile', script, '--outfile', `${path}.exe`], { stdout: 'ignore', stderr: 'pipe', windowsHide: true });
  const said = await new Response(packed.stderr).text();
  if (await packed.exited !== 0) throw new Error(`${script} is no program: ${said}`);
  return `${path}.exe`;
}

export function shellProgram(path: string, lines: string): string {
  writeFileSync(path, `#!/bin/sh\n${lines}\n`);
  chmodSync(path, 0o755);
  return path;
}
