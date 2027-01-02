import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type Scenario } from './scenarios.ts';

async function refused(call: Promise<unknown>): Promise<void> {
  const said = await call.then(() => null, failure);
  if (said?.code !== RpcErrorCode.Refused) throw new Error(`expected a refusal, got ${JSON.stringify(said)}`);
}

export const SCREEN_SCENARIOS: Record<string, Scenario> = {
  'screens are those of a conversation: one that is not there has ended, nobody controls it, and an agent sees none': async env => {
    const { id: providerAccount } = (await env.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    const { id: projectId } = await env.call('projects.add', { path: await env.newFolder() });
    const { id: threadId } = await env.call('threads.create', { projectId, providerId: 'echo', accountId: providerAccount });
    await env.call('threads.subscribe', { threadId });
    const { screens } = await env.call('screens.list', { threadId });
    if (screens.length) throw new Error('a conversation starts without a screen');
    const on = { threadId, screenId: 'thread.play.1' };
    const film = await env.call('screens.stream', on);
    if (film.state !== 'ended' || film.screenId !== on.screenId || film.chunks.length) throw new Error(`a screen that is gone should have ended: ${JSON.stringify(film)}`);
    await refused(env.call('screens.take', on));
    await refused(env.call('screens.input', { ...on, hand: 'nobody', inputs: [{ kind: 'move', x: 1, y: 2 }] }));
    await refused(env.call('screens.input', { ...on, hand: 'nobody', inputs: [] }));
    // Letting go of what is over is no mistake.
    await env.call('screens.release', { ...on, hand: 'nobody' });
    const agent = await env.peer({ agentThreadId: threadId });
    try {
      await refused(agent.call('screens.list', { threadId }));
      await refused(agent.call('screens.stream', on));
    } finally { agent.disconnect(); }
  },
};
