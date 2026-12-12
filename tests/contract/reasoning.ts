import { RpcErrorCode, type Message, type MessagePart } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

function check(condition: boolean, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function until(what: string, test: () => Promise<boolean>, timeoutMs = 5000): Promise<void> {
  const started = Date.now();
  while (!(await test())) {
    if (Date.now() - started > timeoutMs) throw new Error(`timed out waiting for ${what}`);
    await new Promise(resolve => setTimeout(resolve, 10));
  }
}

async function refused(call: Promise<unknown>, code: number, field?: string): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const raw = error as { code?: number; data?: { field?: unknown }; rpc?: { code?: number; data?: { field?: unknown } } };
  const got = raw.rpc ?? raw;
  check(got.code === code, `expected code ${code}, got ${String(got.code)}`);
  if (field !== undefined) check(got.data?.field === field, `expected field ${field}, got ${String(got.data?.field)}`);
}

type Thinking = Extract<MessagePart, { type: 'thinking' }>;

/** The assistant message and the index of its first reasoning step. */
function reasoningOf(messages: Message[]): { message: Message; at: number } {
  for (const message of messages) {
    const at = message.parts.findIndex(part => part.type === 'thinking');
    if (message.role === 'assistant' && at >= 0) return { message, at };
  }
  throw new Error('expected an assistant message with reasoning');
}

export const REASONING_SCENARIOS: Record<string, Scenario> = {
  'a light page sends finished reasoning as a preview with its title, messages.thinking reads it whole and refuses other parts': async (env: ContractEnv) => {
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'Reasoning contract' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Long reasoning' });
    await env.call('turns.start', { threadId: thread.id, prompt: `[think] ${'Weigh each option against the tests before writing. '.repeat(12)}` });
    await until('the echo turn to finish', async () => {
      const listed = (await env.call('threads.list', { includeArchived: true })).find(item => item.id === thread.id);
      return listed !== undefined && !['queued', 'running', 'waiting'].includes(listed.status);
    });

    const light = reasoningOf((await env.call('threads.get', { threadId: thread.id, compactThinking: true })).messages);
    const preview = light.message.parts[light.at] as Thinking;
    check(preview.textDeferred === true, 'expected the finished reasoning to come as a preview');
    check(typeof preview.title === 'string' || preview.title === null, 'expected the preview to carry its title');
    const whole = reasoningOf((await env.call('threads.get', { threadId: thread.id })).messages);
    const stored = whole.message.parts[whole.at] as Thinking;
    check(stored.textDeferred === undefined && stored.title === undefined, 'a page without compactThinking must send reasoning as stored');
    const read = await env.call('messages.thinking', { threadId: thread.id, messageId: light.message.id, partIndex: light.at });
    check(read.text === stored.text && read.text.length > preview.text.length && read.text.startsWith(preview.text), 'messages.thinking must give the whole stored text the preview starts');

    const notReasoning = light.message.parts.findIndex(part => part.type !== 'thinking');
    check(notReasoning >= 0, 'expected a part that is not reasoning');
    await refused(env.call('messages.thinking', { threadId: thread.id, messageId: light.message.id, partIndex: notReasoning }), RpcErrorCode.NotFound);
    await refused(env.call('messages.thinking', { threadId: thread.id, messageId: light.message.id, partIndex: -1 }), RpcErrorCode.InvalidParams, 'partIndex');
    await refused(env.call('threads.get', { threadId: thread.id, compactThinking: 'yes' as never }), RpcErrorCode.InvalidParams, 'compactThinking');

    const agent = await env.peer({ agentThreadId: thread.id });
    await refused(agent.call('messages.thinking', { threadId: thread.id, messageId: light.message.id, partIndex: light.at }), RpcErrorCode.Refused);
  },
};
