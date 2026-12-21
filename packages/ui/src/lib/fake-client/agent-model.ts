import { AgentModelRequests } from '@boite/contracts';
import type { FakeContext } from './context';
import { fakeContextModeOn } from './context-mode';
import { canReachLocal } from './coordination';
import { modelsOf } from './provider-catalog';
import { drawAsync } from './requests';
import { refusal } from './shared';
import { stopTurn } from './turns';

export function fakeAgentModels(ctx: FakeContext): AgentModelRequests {
  const available = () => ctx.providers.filter(p => p.available && p.enabled !== false);
  return new AgentModelRequests({
    refused: refusal,
    read(id) {
      const thread = ctx.thread(id);
      if (thread.archived || thread.councilId) throw refusal('threadId: expected an open local conversation or delegate');
      const latest = thread.turns.at(-1);
      const pinging = latest?.execution?.operation === 'keepalive' && (latest.status === 'running' || latest.status === 'queued');
      const turn = thread.turns.findLast(t => t.execution?.operation !== 'keepalive') ?? null;
      const stopping = ctx.inFlight.get(id)?.cancelled === true;
      const user = thread.messages.findLast(m => m.turnId === turn?.id && m.role === 'user')?.id ?? null;
      return { thread, turn, pinging, user, stopping };
    },
    reachable: (source, target) => canReachLocal(ctx, source, target),
    providers: () => available().map(p => p.id),
    accounts(thread, providerId, model) {
      if (!available().some(p => p.id === providerId)) return [];
      return ctx.accounts.filter(a => a.providerId === providerId && a.status !== 'unauthenticated' && a.status !== 'error').filter(a => {
        try { ctx.agents.assertPick(thread.id, { providerId, accountId: a.id, model }); return true; } catch { return false; }
      }).map(({ id, label }) => ({ id, label }));
    },
    catalog({ providerId, accountId }) {
      const provider = ctx.providers.find(p => p.id === providerId);
      if (!provider) throw refusal('providerId: provider is unavailable');
      return { protocol: provider.protocol, models: modelsOf(ctx, providerId, accountId), perToken: ctx.apiKeyProviders.has(providerId) };
    },
    validate(thread, pick, route) {
      if (thread.providerId !== route.providerId) {
        const provider = available().find(p => p.id === route.providerId);
        if (!provider) throw refusal('providerId: provider is unavailable');
        fakeContextModeOn(ctx, ctx.thread(thread.id), provider);
      }
      const account = ctx.accounts.find(a => a.id === route.accountId && a.providerId === route.providerId);
      if (!account) throw refusal('accountId: the selected provider changed');
      if (route.accountId !== thread.accountId && (account.status === 'unauthenticated' || account.status === 'error')) throw refusal(`account: ${account.id} is no longer connected`);
      if (ctx.inFlight.get(thread.id)?.steered?.length || ctx.composer.records.get(JSON.stringify(['inputs', thread.id]))?.value?.input.queued.length) throw refusal('threadId: the user has input waiting');
      ctx.agents.assertPick(thread.id, { providerId: route.providerId, accountId: route.accountId, model: pick.model });
    },
    apply({ id }, pick, route) {
      const thread = ctx.thread(id);
      // As the core's account switch: another account starts a fresh session.
      if (route.accountId !== thread.accountId) Object.assign(thread, { ...route, contextMode: fakeContextModeOn(ctx, thread, ctx.providers.find(p => p.id === route.providerId)!), sessionId: null, context: null });
      else if (thread.model !== pick.model && thread.context) thread.context = { ...thread.context, window: null };
      Object.assign(thread, pick, { selectionVersion: (thread.selectionVersion ?? 0) + 1 });
      ctx.touch(thread);
    },
    ask(source, text, options) {
      const thread = ctx.thread(source);
      return drawAsync(ctx, thread, thread.turns.at(-1)!, null, { text, options, allowText: false, multiple: false, modelSwitch: true });
    },
    withdraw(_, id) {
      const pending = ctx.pendingQuestions.get(id);
      ctx.pendingQuestions.delete(id);
      pending?.resolve(null);
    },
    dropped: () => {},
    // The core's stop is no result for the parent and a note continues the child; the fake only stops it.
    interrupt: target => {
      void stopTurn(ctx, target);
      return true;
    },
    carryOn: () => {},
  });
}
