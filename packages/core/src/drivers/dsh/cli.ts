import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, sep } from 'node:path';
import { processPlatform } from '../../platform/index.ts';
import { removeDir } from '../../fs-retry.ts';
import type { SpawnedChild } from '../../procs.ts';
import { isRecord } from '../stdio.ts';
import { releaseChild } from '../session-close.ts';
import type { SessionContext } from '../types.ts';
import nodeClient from './cli.node.js' with { type: 'text' };

// Bun needs its own /proc/self/maps at startup. A Landlock file rule follows
// one inode, so an ordinary descendant cannot use its parent's rule. Launch
// only Boite's fixed CLI with a fresh copy of the same isolation policy.
export function isolatedCli(ctx: SessionContext, env: Record<string, string>, dir: string) {
  const cliDir = ctx.launchPaths?.cliDir;
  if (!cliDir || !processPlatform.isolateCli) return;
  const launch = processPlatform.isolateCli;
  const path = '/' + crypto.randomUUID();
  const root = realpathSync(ctx.thread.cwd);
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(req, server) {
      if (!req.headers.has('origin') && new URL(req.url).pathname === path &&
          server.upgrade(req, { data: { child: null } })) return;
      return new Response(null, { status: 404 });
    },
    websocket: {
      data: {} as { child: SpawnedChild | null },
      idleTimeout: 0,
      maxPayloadLength: 1024 * 1024,
      message(ws, frame) {
        const child = ws.data.child;
        if (child) {
          if (typeof frame === 'string') child.stdin.end();
          else child.stdin.write(frame);
          return;
        }
        let scratch: string | undefined;
        try {
          const start: unknown = JSON.parse(String(frame));
          if (!isRecord(start) || typeof start.cwd !== 'string' || !Array.isArray(start.argv)
              || !start.argv.every(arg => typeof arg === 'string')) throw Error('Expected CLI arguments');
          const cwd = realpathSync(start.cwd);
          const part = relative(root, cwd);
          if (part === '..' || part.startsWith('..' + sep)) throw Error('Expected a project folder');
          scratch = mkdtempSync(join(tmpdir(), 'boite-cli-'));
          const executable = join(cliDir, 'boite');
          const isolated = launch({ ...ctx.launchPaths, cliDir, program: executable, executable, args: start.argv,
            cwd: root, home: env.HOME!, scratch });
          const cli = ws.data.child = ctx.spawnChild(isolated.command, isolated.args, {
            cwd, agentRoot: false, env: { ...env, ...isolated.env, TMPDIR: scratch, TMP: scratch, TEMP: scratch },
          });
          cli.stdin.on('error', () => {});
          cli.stdout.on('data', data => ws.send(Buffer.concat([Buffer.from([1]), data])));
          cli.stderr.on('data', data => ws.send(Buffer.concat([Buffer.from([2]), data])));
          cli.once('error', () => ws.close(1011));
          cli.once('close', code => {
            void removeDir(scratch!);
            ws.data.child = null;
            ws.close(1000, String(code ?? 1));
          });
        } catch {
          if (scratch) void removeDir(scratch);
          ws.close(1011, 'Unable to start the isolated Boite CLI');
        }
      },
      close(ws) { if (ws.data.child) releaseChild(ws.data.child); },
    },
  });
  try {
    writeFileSync(join(dir, 'boite'), nodeClient.replace('BOITE_CLI_ENDPOINT', `ws://127.0.0.1:${server.port}${path}`), { flag: 'wx', mode: 0o700 });
    return { close: () => server.stop(true) };
  } catch (error) { void server.stop(true); throw error; }
}
