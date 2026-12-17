/**
 * `boite host`: a mochi asks the owner for administrator access to this
 * machine, sees where its request stands and closes its grant. The owner lists
 * every request and grant and closes one from a terminal. Answering is the
 * owner's on the card: no `boite host` verb grants.
 */
import { HOST_ACCESS_MINUTES, type HostAccessCard } from '@boite/contracts';
import type { CoreClient } from './client.ts';
import { Usage } from './cli-args.ts';

export const HOST_HELP = `boite host: ask the owner for administrator access to this machine, on a card.
  boite host request "<reason>" [--for 15|30|60]   returns at once with the request id; the answer arrives as a message
  boite host status                                this conversation's pending request or open grant
  boite host close                                 close this conversation's grant now, or withdraw its request
Only a mochi whose owner turned on "May ask for access to this machine" asks, from its own conversation.
--for is a suggestion; the owner picks the duration. Once granted, run each command with: os host run -- <cmd>.
Every command is shown to the owner. The owner, from a terminal:
  boite host list                                  every pending request and open grant
  boite host close <thread>                        close that conversation's grant or request`;

export interface HostCliResult { lines: string[]; value: unknown }

const pad = (n: number): string => String(n).padStart(2, '0');
const clock = (at: number): string => { const d = new Date(at); return `${pad(d.getHours())}:${pad(d.getMinutes())}`; };

function cardLine(card: HostAccessCard): string {
  if (card.status === 'pending') return `${card.hostId} pending until ${clock(card.expiresAt)} (${card.requestId}), ${card.suggestedMinutes} min suggested: ${card.reason}`;
  const grant = card.grant;
  if (card.status === 'open' && grant !== null) return `${card.hostId} open until ${clock(grant.untilUnix * 1000)} (${card.requestId}), ${grant.commands.length} commands shown: ${card.reason}`;
  return `${card.hostId} ${card.status} (${card.requestId})`;
}

export async function hostCommand(args: string[], client: CoreClient, threadId: string, agentCaller: boolean): Promise<HostCliResult> {
  const [action, ...rest] = args;
  if (action === undefined || action === 'help' || action === '--help') return { lines: [HOST_HELP], value: { help: HOST_HELP } };
  if (action === 'request') {
    let minutes: number | undefined;
    const words: string[] = [];
    for (let index = 0; index < rest.length; index += 1) {
      const word = rest[index]!;
      if (word === '--for') {
        minutes = Number(rest[index + 1]);
        if (!(HOST_ACCESS_MINUTES as readonly number[]).includes(minutes)) throw new Usage(`boite host request: --for takes ${HOST_ACCESS_MINUTES.join(', ')}`);
        index += 1;
      } else if (word.startsWith('--')) throw new Usage(`boite host: unknown flag ${word}`);
      else words.push(word);
    }
    const reason = words.join(' ').trim();
    if (reason === '') throw new Usage('boite host request needs a reason: what is wrong with the machine and what you would do');
    const result = await client.call('host.request', { threadId, reason, ...(minutes === undefined ? {} : { minutes: minutes as 15 | 30 | 60 }) });
    return { lines: [`requested: ${result.requestId} (${result.hostId})`, 'the answer arrives as a message; until then keep working on what does not need it'], value: result };
  }
  if (action === 'status') {
    if (rest.length > 0) throw new Usage('boite host status takes no arguments');
    const result = await client.call('host.status', { threadId });
    return { lines: [result.access === null ? 'no pending request or open grant in this conversation' : cardLine(result.access)], value: result };
  }
  if (action === 'list') {
    if (agentCaller) throw new Usage('boite host list is the owner\'s; a mochi reads its own with boite host status');
    if (rest.length > 0) throw new Usage('boite host list takes no arguments');
    const result = await client.call('host.list', {});
    return { lines: result.access.length === 0 ? ['no pending request or open grant'] : result.access.map(card => `${card.threadId} ${cardLine(card)}`), value: result };
  }
  if (action === 'close') {
    if (rest.length > (agentCaller ? 0 : 1)) throw new Usage(agentCaller ? 'boite host close takes no arguments: it closes this conversation\'s grant' : 'boite host close takes one thread id');
    const target = agentCaller ? threadId : rest[0] ?? threadId;
    if (target === '') throw new Usage('boite host close needs the thread id from a terminal: boite host close <thread>');
    const result = await client.call('host.close', { threadId: target });
    if (!result.closed && result.reason !== undefined) {
      const still = result.access?.status === 'pending'
        ? `not withdrawn: ${result.reason}; the request stays pending, and shown to the owner, until it is answered or expires`
        : `not closed: ${result.reason}; the grant stays open, and shown to the owner, until BoiteOS closes it`;
      return { lines: [still], value: result };
    }
    return { lines: [result.closed && result.access !== null ? `closed: ${cardLine(result.access)}` : 'nothing to close: no pending request or open grant'], value: result };
  }
  throw new Usage(`boite host: unknown action ${action}; boite host help lists them`);
}
