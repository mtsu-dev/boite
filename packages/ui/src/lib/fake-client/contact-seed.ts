import type { Contact, ContactFlag, ContactRelation, ContactRequest, ContactsState, ContactTailscale } from '@boite/contracts';
import type { FakeContext } from './context';
import { T0 } from './shared';

const DAY = 24 * 60 * 60_000;
/** The core's fix (`contacts/tailscale.ts`): an `acls` rule naming this machine's address and Boite's port. */
const POLICY_FIX = [
  '// Add to "acls": shared users reach Boite on this machine only.',
  JSON.stringify({ action: 'accept', src: ['autogroup:shared'], dst: ['100.101.102.103:8777'] }),
  '// Then remove "*" and "autogroup:shared" from the "src" of every other rule that reaches this machine.'
].join('\n');

export function tailscale(apiKey: boolean): ContactTailscale {
  return apiKey
    ? { fqdn: 'boite-pc.tail4f2a.ts.net', apiKey: true, policy: 'open', policyFix: POLICY_FIX }
    : { fqdn: 'boite-pc.tail4f2a.ts.net', apiKey: false, policy: 'unknown' };
}

/**
 * `?asks=1`: the boot thread asked the Contacts bot four times, so its
 * timeline shows a request in each state: with the bot, sent to Chris,
 * answered with the thread to write to, refused.
 */
function askedSeed(ctx: FakeContext, chris: Contact, from: Omit<ContactRequest['from'], 'threadId' | 'title'>): ContactRequest[] {
  const thread = ctx.threads.get('t-descriptors');
  if (!thread) return [];
  const asker = { ...from, coreId: ctx.identity.coreId, machine: ctx.identity.name, threadId: thread.id, title: thread.title, project: 'notes', agent: 'echo echo-1' };
  const base = { direction: 'out' as const, from: asker, want: 'talk' as const };
  const at = T0 + 330_000;
  return [
    { ...base, id: 'creq-ask-touch', coreId: chris.coreId, contact: chris.name, text: 'Someone who knows how the website loads its descriptors: ours refuse a roots entry outside the directory, does theirs?', createdAt: at, status: 'accepted', decidedBy: 'bot', decidedAt: at + 40_000,
      relation: { id: 'crel-ask-touch', coreId: chris.coreId, contact: chris.name, local: { threadId: thread.id, title: thread.title }, remote: { ...from, threadId: 'chris-thread-loader', title: 'Harden the descriptor loader', project: 'website', agent: 'claude claude-opus-5-5' }, requestId: 'creq-ask-touch', createdAt: at + 40_000 } },
    { ...base, id: 'creq-ask-refused', coreId: chris.coreId, contact: chris.name, text: 'Read access to the website repository to compare both loaders line by line.', want: 'share', createdAt: at + 60_000, status: 'refused', reason: 'Chris shares no repository with read access; ask its agent instead', decidedBy: 'bot', decidedAt: at + 75_000 },
    { ...base, id: 'creq-ask-sent', coreId: chris.coreId, contact: chris.name, text: 'An agent that ran the descriptor fuzzer on Windows paths, to compare the cases it found.', createdAt: at + 90_000, forwardedAt: at + 95_000, status: 'pending' },
    { ...base, id: 'creq-ask-bot', coreId: '', contact: '', text: 'Anyone who has a loader test for symlinked roots.', want: 'thread', createdAt: at + 120_000, status: 'pending', stage: 'bot' }
  ];
}

/** Chris, connected, with one project each way, one request waiting and one this core made earlier. */
export function seed(ctx: FakeContext): ContactsState {
  const at = ctx.now();
  const mine = ctx.projects.find(project => !project.archived) ?? ctx.projects[0];
  const chris: Contact = {
    coreId: 'core-chris',
    name: 'Chris',
    machine: 'chris-desktop',
    fingerprint: 'amber orbit lantern meadow falcon cobalt harbor velvet',
    role: 'host',
    trusted: false,
    grants: mine ? [{ projectId: mine.id, readThreads: false, grantedAt: at - 3 * DAY }] : [],
    offers: [{ projectId: 'chris-website', name: 'website' }],
    capabilities: { sharedProjects: 1, humanLetters: 1, directMessages: 1, operatorChat: 1, contactsBot: 1 },
    bot: { threadId: 'chris-operator', title: 'Operator' },
    link: 'connected',
    lastSeenAt: at,
    addedAt: at - 5 * DAY
  };
  const from = { coreId: chris.coreId, machine: chris.machine, resources: '', status: 'running' as const, mode: 'team' as const };
  const requests: ContactRequest[] = [
    {
      id: 'creq-pending',
      direction: 'in',
      coreId: chris.coreId,
      contact: chris.name,
      from: { ...from, threadId: 'chris-thread-login', title: 'Fix the login redirect', project: 'website', agent: 'claude claude-opus-5-5', branch: 'fix/login-redirect' },
      text: 'An agent on a project like the Boite pairing flow: our site embeds it and the redirect loops after login.',
      gitRemote: 'https://github.com/chris/website.git',
      createdAt: at - 12 * 60_000,
      // `?contactNotice=0`: already refused, so a page measured for something else shows no contact notice.
      ...(typeof location !== 'undefined' && new URLSearchParams(location.search).get('contactNotice') === '0'
        ? { status: 'refused' as const, reason: 'Not now', decidedBy: 'owner' as const, decidedAt: at - 11 * 60_000 }
        : { status: 'pending' as const })
    },
    {
      id: 'creq-done',
      direction: 'out',
      coreId: chris.coreId,
      contact: chris.name,
      from: { ...from, coreId: ctx.identity.coreId, machine: ctx.identity.name, threadId: 'thread-docs', title: 'Document the website embed', project: mine?.name ?? 'boite', agent: 'claude claude-opus-5-5' },
      text: 'An agent on the website that embeds Boite, to check the docs against its code.',
      createdAt: at - 2 * DAY,
      status: 'accepted',
      project: { id: 'chris-website', name: 'website' },
      decidedBy: 'match',
      decidedAt: at - 2 * DAY + 4_000
    }
  ];
  if (typeof location !== 'undefined' && new URLSearchParams(location.search).get('asks') === '1') requests.push(...askedSeed(ctx, chris, from));
  // `?plan=1`: the Operator shows what it will do with a request of Chris, not trusted here; Accept runs it.
  // Like every staged request, it reads so once the Operator exists (`agents.builtin.ensure`).
  const planned = [...ctx.threads.values()].find(thread => !thread.archived && !thread.agentSessionId && !thread.parentThreadId && thread.projectId !== null);
  if (planned && typeof location !== 'undefined' && new URLSearchParams(location.search).get('plan') === '1') requests.unshift({
    id: 'creq-plan', direction: 'in', coreId: chris.coreId, contact: chris.name, want: 'talk', stage: 'owner', approved: false,
    from: { ...from, threadId: 'chris-thread-trace', title: 'Embed the trace viewer', project: 'website', agent: 'claude claude-opus-5-5' },
    text: 'The agent that builds the trace tab: we embed it and need to know which events it expects.',
    plan: { kind: 'connect', thread: { threadId: planned.id, title: planned.title }, ...(ctx.projects.find(project => project.id === planned.projectId) ? { project: ctx.projects.find(project => project.id === planned.projectId)!.name } : {}) },
    createdAt: at - 4 * 60_000, status: 'pending'
  });
  // One thread here already works with one of Chris's, and one of Chris's letters there waits for the bot.
  const local = [...ctx.threads.values()].find(thread => !thread.archived && !thread.agentSessionId && !thread.parentThreadId && thread.projectId !== null);
  const relations: ContactRelation[] = local ? [{
    id: 'crel-seed', coreId: chris.coreId, contact: chris.name, local: { threadId: local.id, title: local.title },
    remote: { ...from, threadId: 'chris-thread-embed', title: 'Embed Boite in the website', project: 'website', agent: 'claude claude-opus-5-5' },
    requestId: 'creq-done', createdAt: at - 2 * DAY + 4_000
  }] : [];
  const flags: ContactFlag[] = local ? [{
    id: 'cflag-seed', coreId: chris.coreId, contact: chris.name, kind: 'secret', reason: 'The letter asks for the .env file of this thread\'s project.',
    threadId: local.id, relationId: 'crel-seed', at: at - 40 * 60_000, status: 'open'
  }] : [];
  return {
    self: { coreId: ctx.identity.coreId, machine: ctx.identity.name },
    contacts: [chris],
    relations,
    flags,
    requests,
    settings: { minTier: 1 },
    tailscale: tailscale(true),
    invitations: 0,
    internet: true,
    funnel: null,
    // A desktop on a home network: a local network invitation names its private address.
    lan: { url: 'http://192.168.1.42:8777', blocked: null }
  };
}
