// Holds OpenAI's `@oai/sky` client for one conversation: `node sky.mjs <package> <helper> <codex>`.
//
// Boite checked the signature of the three before it started this. The client asks its host, `nodeRepl`, whether it may
// use an app. This is that host, and asks Boite, which shows the card. Calls, the end of a turn and what a person
// answered come as lines of JSON, and go back as such.
//
// Ported from codex-computer-use-mcp, `src/windows-sky-broker.ts` (MIT, Copyright (c) 2026 Thomas Mustier, see
// THIRD_PARTY_NOTICES.md). What a person allowed is known until this ends, and never in a file.
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";

const CLIENT = "dist/project/cua/sky_js/src/targets/windows/internal/computer_use_client.js";
const TRANSPORT = "dist/project/cua/sky_js/src/targets/windows/internal/helper_transport.js";
/** Tells the helper that an app was allowed before. */
const ALLOWED = "x-oai-cua-approved-app";
/** As long as Boite waits for a call, the card included. */
const HELPER_MS = 10 * 60_000;
const CLOSE_MS = 5_000;
/** The helper itself is gone: it did not only refuse the call. */
const LOST = /helper exited|helper .*timed out|client is closed|native pipe|transport/i;

const [folder = "", helper = "", codex = ""] = process.argv.slice(2);
const say = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);
const text = (value) => (typeof value === "string" && value ? value : undefined);
const plain = (value) => (value === undefined ? null : JSON.parse(JSON.stringify(value)));
const within = (work) => Promise.race([Promise.resolve(work).catch(() => {}), new Promise((done) => setTimeout(done, CLOSE_MS))]);

const session = randomUUID();
const newTurn = () => ({ session_id: session, turn_id: randomUUID() });
let turn = newTurn();
let used = false;
/** What the call that runs aims at, and the app that the helper was allowed for it, by either name. */
let target;
const allowed = new Map();
/** What waits for a person, by the name of the question. */
const asked = new Map();

const host = {
  config: {},
  requestMeta: turn,
  createElicitation(request) {
    const meta = request?.meta ?? {};
    const app = text(meta.tool_params?.app);
    // The shortest yes that is offered, never one that outlives this.
    const offered = Array.isArray(meta.persist) ? meta.persist.filter((name) => typeof name === "string") : [];
    const persist = ["session", "once"].find((name) => offered.includes(name)) ?? offered[0];
    const id = randomUUID();
    return new Promise((resolve) => {
      asked.set(id, (yes) => {
        asked.delete(id);
        if (!yes) return resolve({ action: "decline" });
        if (app) for (const name of [target, app]) if (name) allowed.set(name, app);
        resolve({ action: "accept", ...(persist === undefined ? {} : { content: { persist } }) });
      });
      const message = text(request?.message) ?? "Allow Codex Computer Use to use this app?";
      say({ type: "approval", id, message, toolTitle: text(meta.tool_title) ?? null, toolParams: plain(meta.tool_params) });
    });
  },
};

async function open() {
  const load = (path) => import(pathToFileURL(join(folder, ...path.split("/"))).href);
  const { WindowsHelperTransport: Transport } = await load(TRANSPORT);
  const { WindowsComputerUseClient: Client } = await load(CLIENT);
  if (typeof Transport !== "function" || typeof Client !== "function") {
    throw new Error("the @oai/sky package does not export the Windows Computer Use client");
  }
  // The helper ends with this process, and only who owns its transport can end a turn.
  const transport = new Transport({
    helperCommand: helper, helperArgs: ["--parent-pid", String(process.pid)], helperEnv: { CODEX_CLI_PATH: codex }, timeoutMs: HELPER_MS,
  });
  return { transport, client: new Client({ transport }) };
}

globalThis.nodeRepl = host;
const { transport, client } = await open().catch((error) => {
  process.stderr.write(`boite codex computer use: ${error.message ?? error}\n`);
  process.exit(1);
});

async function rest() {
  if (!used) return;
  const ended = turn;
  [used, turn] = [false, newTurn()];
  await transport.request("end_turn", {}, { codexTurnMetadata: ended }).catch(() => {});
}

async function serve({ type, id, tool, arguments: given = {} }) {
  if (type === "end_turn") {
    await rest();
    return say({ type: "done", id, ok: true, value: null });
  }
  if (type !== "call") return;
  if (typeof client[tool] !== "function") {
    return say({ type: "done", id, ok: false, error: `the @oai/sky client has no ${tool}`, fatal: false });
  }
  used = true;
  target = text(given.window?.app) ?? text(given.app);
  const known = allowed.get(target);
  host.requestMeta = known === undefined ? turn : { ...turn, [ALLOWED]: known };
  try {
    say({ type: "done", id, ok: true, value: plain(await client[tool](given)) });
  } catch (error) {
    const why = String(error?.message ?? error);
    say({ type: "done", id, ok: false, error: why, fatal: LOST.test(why) });
  } finally {
    target = undefined;
  }
}

say({ type: "ready" });
let last = Promise.resolve();
for await (const line of createInterface({ input: process.stdin })) {
  let told;
  try {
    told = JSON.parse(line);
  } catch {
    continue;
  }
  // An answer comes while a call waits for it. The rest goes one after the other.
  if (told.type === "approval") asked.get(told.id)?.(told.allow === true);
  else last = last.then(() => serve(told));
}
// Boite closed the pipe: nobody answers any more.
for (const answer of [...asked.values()]) answer(false);
await last.catch(() => {});
await within(rest());
await within(client.close());
process.exit(0);
