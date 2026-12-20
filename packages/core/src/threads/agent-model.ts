import { AgentModelRequests, type RpcEvents } from '@boite/contracts';
import { recordKey } from '../composer-storage.ts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { requireAgent } from './agentless.ts';
import { checkSelection, modelsFor } from './selection.ts';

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
    catalog(thread) {
      const provider = core.providers.require(thread.providerId);
      return { protocol: provider.protocol, models: modelsFor(provider, thread.accountId) };
    },
    validate(thread, pick) {
      const { id, accountId } = thread;
      if (core.accounts.require(accountId).providerId !== thread.providerId) throw refused('accountId: the selected provider changed');
      if (core.composer.storage.queued.has(recordKey('inputs', id)) || core.threads.runner.steering.has(id)) {
        throw refused('threadId: the user has input waiting');
      }
      checkSelection(core.providers.require(thread.providerId), accountId, pick.model, pick.effort, pick.speed);
      core.workforce.resident.assertThreadRoute(id, { ...thread, ...pick });
    },
    apply: (thread, pick) => core.threads.update({ threadId: thread.id, expectedSelectionVersion: thread.selectionVersion ?? 0, ...pick }),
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
