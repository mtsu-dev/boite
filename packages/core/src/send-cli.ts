/**
 * `boite send <to> <text>`: the one verb an agent writes to another thread
 * with, so its guides name a single command. The address picks the channel:
 * - a message id this thread received: the answer to it, on the channel it came by;
 * - its parent or a direct child, here or on another machine: a delegation
 *   letter, which also answers the question a child waits on (`delegate send`);
 * - for a mochi, a thread of its projects: its direction (`thread send`);
 * - any other thread: a coordination letter (`threads send`).
 * The core alone knows whether two threads are parent and child: for a bare
 * thread id the delegation letter is tried first, and its refusal naming
 * `toThreadId` means they are not. `<machine>/<thread-id>` takes it only for a
 * child running on that machine, so a wrong machine never reaches a child here.
 * `threads send|reply`, `delegate send` and `thread send` still work.
 */
import { RpcErrorCode, type AgentLetter } from '@boite/contracts';
import type { CoreClient } from './client.ts';
import { rpcErrorOf } from './client.ts';
import { AgentsUsage, threadArgument } from './agents-cli.ts';
import { targetOf } from './control-cli.ts';
import { delegateLetterLines } from './delegate-cli.ts';

type Printer = (lines: string[], value: unknown) => void;

/** The commands a route ends in, called with their words after the command name. */
export interface SendRoutes {
  threads(words: string[]): Promise<void>;
  thread(words: string[]): Promise<void>;
}

/** Thread ids start with `thr_`; anything else without a machine is a letter id (a UUID, a group bot's `gb-...`). */
const letterId = (bare: string) => !bare.includes('/') && !bare.startsWith('thr_');
const machineKey = (name: string) => name.replace(/\s+/g, '-').toLowerCase();

/** The core refused a delegation letter because the two threads are not parent and child. */
function unlinked(error: unknown, target: string): boolean {
  const rpc = rpcErrorOf(error);
  const data = rpc?.data as { field?: unknown; threadId?: unknown } | undefined;
  return (rpc?.code === RpcErrorCode.Refused && data?.field === 'toThreadId') || (rpc?.code === RpcErrorCode.NotFound && data?.threadId === target);
}

export async function sendCommand(client: CoreClient, threadId: string, rest: string[], requestId: string, print: Printer, routes: SendRoutes): Promise<void> {
  const to = rest[0];
  if (!to) throw new AgentsUsage('send needs an address: a thread id, <machine>/<thread-id>, a subagent, your parent or a message id');
  const text = rest.slice(1).join(' ');
  if (!text) throw new AgentsUsage('send needs message text after the address');
  const bare = threadArgument(to);
  const delegate = async (toThreadId: string) => {
    const letter = await client.call('delegation.send', { threadId, toThreadId, text, requestId });
    print(delegateLetterLines(letter), letter);
  };

  if (letterId(bare)) {
    const view = await client.call('collaboration.get', { threadId });
    const incoming = (letter: AgentLetter) => letter.id === bare && letter.to.threadId === threadId;
    if (view.messages.some(letter => incoming(letter) && letter.to.coreId === view.self.coreId)) return routes.threads(['reply', bare, text]);
    const mail = (await client.call('delegation.get', { threadId })).messages.find(incoming);
    if (mail) return delegate(mail.from.threadId);
    throw new AgentsUsage(`send ${bare}: no message with this id came to this thread; boite threads inbox lists them`);
  }

  const { target, machine: prefix } = targetOf(bare);
  // Match the local addresses accepted by resolveAgent. Keep the original address for a coordination letter.
  const machine = prefix === 'here' || (prefix && /^[0-9a-f]{6,}$/.test(prefix) && client.core.coreId?.startsWith(prefix)) ? undefined : prefix;
  if (machine === undefined || await childOn(client, threadId, target, machine)) {
    try {
      return await delegate(target);
    } catch (error) {
      if (!unlinked(error, target)) throw error;
    }
  }
  return await mochiThread(client, threadId, target, machine) ? routes.thread(['send', machine === undefined ? target : bare, text]) : routes.threads(['send', to, text]);
}

/** Whether `target` is a direct child of this thread running on `machine`. */
async function childOn(client: CoreClient, threadId: string, target: string, machine: string): Promise<boolean> {
  const { agents } = await client.call('delegation.get', { threadId });
  return agents.some(child => child.thread.id === target && child.machine !== undefined && machineKey(child.machine.name) === machineKey(machine));
}

/**
 * Whether a mochi steers this thread as one of its projects': any thread of
 * this machine (the core marks its own projects' letters), and on another
 * machine of the group one whose project the mochi holds there. A thread the
 * directory does not list counts when the mochi holds a project on that
 * machine, as `thread send` assumed; another mochi's conversation or a
 * contact's thread gets an ordinary letter.
 */
async function mochiThread(client: CoreClient, threadId: string, target: string, machine: string | undefined): Promise<boolean> {
  const view = await client.call('resident.view', { threadId });
  if (view.agentId === null) return false;
  if (machine === undefined) return true;
  const there = view.projects.filter(project => machineKey(project.machine ?? '') === machineKey(machine));
  if (there.length === 0) return false;
  const { agents } = await client.call('collaboration.directory', { threadId, address: `${machine}/${target}` });
  const found = agents.find(agent => agent.threadId === target && machineKey(agent.machine) === machineKey(machine));
  // A project of another machine is listed as `<machine>/<name>`; the directory names it bare.
  const bareName = (name: string) => name.slice(name.indexOf('/') + 1);
  return !found || there.some(project => bareName(project.name) === found.project);
}
