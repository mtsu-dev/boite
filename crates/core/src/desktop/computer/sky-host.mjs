// Hosts the official Computer Use client of the ChatGPT app on Windows, `@oai/sky`, for Boite.
//
//   bun sky-host.mjs <package> <helper> <codex>
//
// It reads a message on each line of its input and writes one on each line of its output:
//   in   {type: "call", id, tool, arguments}, {type: "rest", id}, {type: "approval", id, allow, content}
//   out  {type: "ready"}, {type: "done", id, value | error, fatal}, {type: "approval", id, message, toolTitle, ...}
//
// Ported from codex-computer-use-mcp (https://github.com/jellyfish-p/codex-computer-use-mcp),
// `src/windows-sky-broker.ts`: how the client is loaded, the place of node_repl, the approvals, the end of a turn.
// MIT License, Copyright (c) 2026 Thomas Mustier; see THIRD_PARTY_NOTICES.md.
import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const [packagePath, helperPath, codexPath] = process.argv.slice(2);
const INTERNAL = 'dist/project/cua/sky_js/src/targets/windows/internal';
/** Tells the helper that a program was allowed before. */
const APPROVED = 'x-oai-cua-approved-app';
/** As long as a command may take, with its card. */
const HELPER_TIMEOUT_MS = 600_000;
const CLOSE_TIMEOUT_MS = 5_000;
/** These say that the helper is gone, and not that it refused. */
const GONE = /helper exited|helper .*timed out|client is closed|native pipe|transport/i;

const write = message => process.stdout.write(`${JSON.stringify(message)}\n`);
const textOf = error => error instanceof Error ? error.message : String(error);
const isObject = value => typeof value === 'object' && value !== null && !Array.isArray(value);
const wait = ms => new Promise(resolve => { setTimeout(resolve, ms).unref?.(); });

const session = randomUUID();
let turn = { session_id: session, turn_id: randomUUID() };
let used = false;
/** What was allowed, for as long as this runs: the name a command gave, to the one the helper knows. */
const approved = new Map();
/** The questions a person has not answered yet. */
const asked = new Map();
let target;

const host = {
  config: {},
  requestMeta: turn,
  createElicitation(request) {
    const params = isObject(request) ? request : {};
    const meta = isObject(params.meta) ? params.meta : {};
    const id = randomUUID();
    return new Promise((resolve) => {
      asked.set(id, (allow, content) => {
        asked.delete(id);
        if (!allow) return resolve({ action: 'decline' });
        const app = isObject(meta.tool_params) && typeof meta.tool_params.app === 'string' ? meta.tool_params.app : '';
        if (app) for (const name of [target, app]) if (name !== undefined) approved.set(name, app);
        resolve({ action: 'accept', ...(content?.persist === undefined ? {} : { content }) });
      });
      write({
        type: 'approval', id,
        message: typeof params.message === 'string' && params.message ? params.message : null,
        toolTitle: typeof meta.tool_title === 'string' ? meta.tool_title : null,
        toolParams: meta.tool_params ?? null,
        persist: Array.isArray(meta.persist) ? meta.persist : [],
      });
    });
  },
};

/** The program a command is for. */
function aim(args) {
  if (isObject(args.window) && typeof args.window.app === 'string' && args.window.app) return args.window.app;
  return typeof args.app === 'string' && args.app ? args.app : undefined;
}

async function load() {
  const from = file => import(pathToFileURL(join(packagePath, ...INTERNAL.split('/'), file)).href);
  const { WindowsHelperTransport: Transport } = await from('helper_transport.js');
  const { WindowsComputerUseClient: Client } = await from('computer_use_client.js');
  if (typeof Transport !== 'function' || typeof Client !== 'function') {
    throw new Error('the @oai/sky package does not export the Windows Computer Use client');
  }
  const transport = new Transport({
    helperCommand: helperPath, helperArgs: ['--parent-pid', String(process.pid)],
    helperEnv: { CODEX_CLI_PATH: codexPath }, timeoutMs: HELPER_TIMEOUT_MS,
  });
  return { transport, client: new Client({ transport }) };
}

async function rest() {
  if (!used) return;
  used = false;
  const over = turn;
  turn = { session_id: session, turn_id: randomUUID() };
  await transport.request('end_turn', {}, { codexTurnMetadata: over }).catch(() => {});
}

async function call({ id, tool, arguments: args }) {
  if (typeof client[tool] !== 'function') return write({ type: 'done', id, error: `the @oai/sky client has no ${tool}` });
  used = true;
  target = aim(args);
  const known = target === undefined ? undefined : approved.get(target);
  host.requestMeta = known === undefined ? turn : { ...turn, [APPROVED]: known };
  try {
    write({ type: 'done', id, value: (await client[tool](args)) ?? null });
  } catch (error) {
    write({ type: 'done', id, error: textOf(error), fatal: GONE.test(textOf(error)) });
  } finally {
    target = undefined;
  }
}

globalThis.nodeRepl = host;
let transport, client;
try {
  ({ transport, client } = await load());
} catch (error) {
  console.error(textOf(error));
  process.exit(1);
}
write({ type: 'ready' });

// One after the other, but an answer reaches the command that waits for it.
let last = Promise.resolve();
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue;
  const message = JSON.parse(line);
  if (message.type === 'approval') asked.get(message.id)?.(message.allow === true, message.content);
  if (message.type === 'call') last = last.then(() => call(message));
  if (message.type === 'rest') last = last.then(rest).then(() => write({ type: 'done', id: message.id, value: null }));
}

// Nobody talks to it any more.
for (const answer of [...asked.values()]) answer(false);
await Promise.race([last.catch(() => {}).then(rest), wait(CLOSE_TIMEOUT_MS)]);
await Promise.race([client.close().catch(() => {}), wait(CLOSE_TIMEOUT_MS)]);
process.exit(0);
