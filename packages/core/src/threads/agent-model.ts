import { AgentModelRequests, type Account, type RpcEvents, type ThreadSummary } from '@boite/contracts';
import { recordKey } from '../composer-storage.ts';
import { checkContextOn } from '../context-mode.ts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { requireAgent } from './agentless.ts';
import { checkSelection, modelsFor } from './selection.ts';

/** Signed in, or not known to be signed out: the accounts the picker offers (`loggedInAccount`). */
const connected = (status: Account['status']) => status !== 'unauthenticated' && status !== 'error';

/** The mochi routes and account grants a turn of `thread` would meet on `route` (`assertThreadRoute`). */
function allows(core: Core, thread: ThreadSummary, route: { providerId: string; accountId: string; model: string }): boolean {
  try {
    core.workforce.resident.assertThreadRoute(thread.id, { ...thread, ...route });
    return true;
  } catch { return false; }
}

/** Use only the target's current catalog. No account discovery or provider I/O on the settlement path. */
export function agentModelRequests(core: Core): AgentModelRequests {
  const requests = new AgentModelRequests({
    refused,
    read(id) {
      const thread = requireAgent(core.threads, id);
      core.threads.machineMoves.assertWritable(id);
      if (core.stopping || thread.archived || core.council.owns(id) || core.workforce.apart.owns(id)
        || core.sharedAccess.bound(id) || core.delegation.remote.parentOf(id)) {
        throw refused('threadId: expected an open local conversation or delegate');
      }
      const latest = core.journal.lastTurn(id);
      const ping = latest?.execution?.operation === 'keepalive';
      const pinging = ping && (latest.status === 'running' || latest.status === 'queued');
      const turn = ping ? core.journal.lastTurn(id, true) : latest;
      // A turn asked to stop ends stopped: a delegate's change then waits for its resume (`AgentModelRequests`).
      const stopping = turn?.status === 'running' && core.journal.stopRequested(turn.id);
      const user = turn && core.journal.db.query<{ id: string }, [string, string]>(
        "SELECT id FROM messages WHERE thread_id = ? AND turn_id = ? AND role = 'user' ORDER BY rowid DESC LIMIT 1",
      ).get(id, turn.id)?.id;
      return { thread, turn, pinging, user: user ?? null, stopping };
    },
    reachable: (source, target) => core.coordination.localReach(source).some(contact => contact.threadId === target),
    providers: () => core.providers.available().map(provider => provider.id),
    accounts(thread, providerId, model) {
      if (!core.providers.available().some(p => p.id === providerId)) return [];
      return core.accounts.list().filter(account => account.providerId === providerId && connected(account.status) && allows(core, thread, {
        providerId, accountId: account.id, model,
      })).map(({ id, label }) => ({ id, label }));
    },
    catalog({ providerId, accountId }) {
      const provider = core.providers.require(providerId);
      return { protocol: provider.protocol, models: modelsFor(provider, accountId), perToken: provider.auth.kind === 'api-key' };
    },
    validate(thread, pick, route) {
      const { id } = thread;
      if (route.providerId !== thread.providerId) {
        if (!core.providers.available().some(p => p.id === route.providerId)) throw refused('providerId: provider is unavailable');
        checkContextOn(core.providers.require(route.providerId), thread.contextMode, core.providers.get(thread.providerId)?.name ?? thread.providerId);
      }
      const account = core.accounts.require(route.accountId);
      if (account.providerId !== route.providerId) throw refused('accountId: the selected provider changed');
      if (route.accountId !== thread.accountId && !connected(account.status)) throw refused(`account: ${account.id} is no longer connected`);
      if (core.composer.storage.queued.has(recordKey('inputs', id)) || core.threads.runner.steering.has(id)) {
        throw refused('threadId: the user has input waiting');
      }
      checkSelection(core.providers.require(route.providerId), route.accountId, pick.model, pick.effort, pick.speed);
      core.workforce.resident.assertThreadRoute(id, { ...thread, ...route, ...pick });
    },
    // Another account goes through the owner's account switch: the session left is kept, a fresh one starts with context from the journal.
    apply: (thread, pick, { accountId }) => core.threads.update({
      threadId: thread.id, expectedSelectionVersion: thread.selectionVersion ?? 0, ...(accountId === thread.accountId ? {} : { accountId }), ...pick,
    }),
    ask: (source, text, options) => core.threads.cards.drawAsync(core.threads.require(source), {
      text, options, allowText: false, multiple: false, async: true, modelSwitch: true,
    }).questionId,
    withdraw: (source, id) => core.threads.cards.withdrawQuestion(source, id),
    dropped: (id, error) => core.log('info', `Model request dropped: ${messageOf(error)}`, { source: 'threads', threadId: id }),
    interrupt: target => core.delegation.modelSwitches.interrupt(target),
    carryOn(source, target, switched) {
      const next = core.delegation.modelSwitches.continuation(target, switched, core.delegation.childStopped(target));
      if (next) core.delegation.send({ threadId: source, toThreadId: target, ...next }, 'agent', { carriesOn: true });
    },
  });
  core.bus.onCommitted((name, payload) => {
    if (name === 'thread.updated') requests.updated(payload as RpcEvents['thread.updated']);
    if (name === 'turn.started' || name === 'turn.finished') requests.observeTurn(name, payload as RpcEvents[typeof name]);
    if (name === 'thread.removed') requests.forget((payload as RpcEvents['thread.removed']).threadId);
    if (name === 'question.answered') {
      const { questionId, answer } = payload as RpcEvents['question.answered'];
      requests.answer(questionId, answer?.optionIds[0]);
    }
  });
  return requests;
}
