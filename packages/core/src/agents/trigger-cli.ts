import { AGENT_MAIL_FILTERS, type AgentMailFilter, type AgentMailTriage, type AgentTrigger, type AgentTriggerSource, type AgentsSnapshot, type RpcParams } from '@boite/contracts';
import type { CoreClient } from '../client.ts';

/** `boite mochi mail help`: the general help names the family in one line. */
export const MAIL_HELP = `boite mochi mail: a mochi's mailboxes and its Mail triggers, read-only through the Gmail connector.
  boite mochi mail [list]        its mailboxes: id, Gmail connector, status, mails
                                 set aside, mails Google withheld
  boite mochi mail models        the models it may sort its mail with, small first
  boite mochi mail plan <json>   the plan card for a Mail trigger: name, prompt,
                                 filter (${AGENT_MAIL_FILTERS.join(' or ')}), cooldownSeconds, triage
                                 ({providerId,accountId,model} from mail models)
  boite mochi mail client <mailbox-id> [<download-id>]
                                 after a Go that creates the client: without a
                                 file, the redirect URI to register on it; with
                                 one, hand Boite the client file the browser
                                 downloaded: Boite reads and deletes it
  boite mochi mail connect <mailbox-id>
                                 the access card: the user signs the Gmail
                                 connector in on Google's page; connected at once
                                 when the plan showed it signed in
  boite mochi mail disconnect <mailbox-id>
                                 stop reading the mailbox; the Gmail connector
                                 stays signed in (MCP Servers signs it out)
A Mail trigger is created only with boite mochi trigger, as the Go on its plan card names it ({"id":…,"enabled":false} turns one off).
boite mochi trigger-test wakes once with a sample mail and reads nothing from the mailbox.`;

/**
 * `boite mochi trigger|untrigger|trigger-test` and `boite mochi mail ...` from
 * a mochi's own thread: what its settings' Triggers section does, on its own
 * triggers and mailboxes only. Creating a Mail trigger and connecting a
 * mailbox go through the user's cards (agents/mail/mailboxes.ts).
 * Answers undefined for any other action.
 */
export async function triggerCommand(client: CoreClient, threadId: string, snapshot: AgentsSnapshot, action: string | undefined, rest: string[]): Promise<unknown> {
  const agent = snapshot.profiles[0]!;
  const json = <T>(): T => {
    try { return JSON.parse(rest.join(' ')) as T; }
    catch { throw new Error(`mochi ${action} needs a JSON object`); }
  };
  const need = (index: number, name: string): string => {
    const value = rest[index];
    if (!value) throw new Error(`mochi ${action} needs ${name}`);
    return value;
  };
  const own = (id: string): AgentTrigger => {
    const found = (snapshot.triggers ?? []).find(trigger => trigger.id === id);
    if (!found) throw new Error(`mochi ${action}: no trigger ${id}; boite mochi triggers lists yours`);
    return found;
  };
  switch (action) {
    case 'trigger': {
      const value = json<{ id?: string; expectedRevision?: number; name?: string; prompt?: string; source?: AgentTriggerSource; enabled?: boolean; cooldownSeconds?: number }>();
      const previous = value.id ? own(value.id) : undefined;
      if (!previous && (value.name === undefined || value.prompt === undefined || value.source === undefined)) {
        throw new Error('mochi trigger needs name, prompt and source to create one, or the id of one to edit');
      }
      // An edit keeps what it leaves out, so {"id":…,"enabled":false} only turns it off.
      const params: RpcParams<'agents.trigger.save'> = {
        threadId,
        ...(previous ? { id: previous.id, expectedRevision: value.expectedRevision ?? previous.revision } : {}),
        value: {
          agentId: agent.id,
          name: value.name ?? previous!.name,
          prompt: value.prompt ?? previous!.prompt,
          source: value.source ?? previous!.source,
          enabled: value.enabled ?? previous?.enabled ?? true,
          cooldownSeconds: value.cooldownSeconds ?? previous?.cooldownSeconds ?? 60,
        },
      };
      return (await client.call('agents.trigger.save', params)).trigger;
    }
    case 'untrigger': return client.call('agents.trigger.remove', { threadId, triggerId: own(need(0, 'a trigger id (boite mochi triggers lists them)')).id });
    case 'trigger-test': {
      const trigger = own(need(0, 'a trigger id (boite mochi triggers lists them)'));
      return client.call('agents.trigger.test', { threadId, triggerId: trigger.id, requestId: `cli-${crypto.randomUUID().replace(/-/g, '')}` });
    }
    case 'mail': return mailCommand(client, threadId, snapshot, rest);
    default: return undefined;
  }
}

async function mailCommand(client: CoreClient, threadId: string, snapshot: AgentsSnapshot, args: string[]): Promise<unknown> {
  const [sub, ...rest] = args;
  const mailbox = (word: string | undefined): string => {
    if (!word) throw new Error(`mochi mail ${sub} needs a mailbox id (boite mochi mail lists them)`);
    return word;
  };
  switch (sub) {
    case undefined:
    case 'list': return snapshot.mailboxes ?? [];
    case 'plan': {
      let value: { name?: string; prompt?: string; filter?: AgentMailFilter; cooldownSeconds?: number; triage?: AgentMailTriage };
      try { value = JSON.parse(rest.join(' ')) as typeof value; }
      catch { throw new Error(`mochi mail plan needs a JSON object: name, prompt, filter (${AGENT_MAIL_FILTERS.join(' or ')}), optional cooldownSeconds and triage (one of boite mochi mail models)`); }
      return client.call('agents.mail.plan', {
        threadId, name: value.name as string, prompt: value.prompt as string, filter: value.filter as AgentMailFilter,
        ...(value.cooldownSeconds === undefined ? {} : { cooldownSeconds: value.cooldownSeconds }),
        ...(value.triage === undefined ? {} : { triage: value.triage }),
      });
    }
    case 'models': return (await client.call('agents.mail.models', { threadId })).models;
    case 'client': {
      const downloadId = rest[1];
      return client.call('agents.mail.client', { threadId, mailboxId: mailbox(rest[0]), ...(downloadId ? { downloadId } : {}) });
    }
    case 'connect': return client.call('agents.mail.access', { threadId, mailboxId: mailbox(rest[0]) });
    case 'disconnect': return client.call('agents.mail.disconnect', { threadId, mailboxId: mailbox(rest[0]) });
    default: throw new Error('mochi mail expects list, models, plan, client, connect or disconnect; boite mochi mail help lists them');
  }
}
