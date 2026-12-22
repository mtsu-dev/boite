import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { AgentProfile, Message, QuestionRequest } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import AssistantMessage from './AssistantMessage.svelte';
import AgentSettingCard from './AgentSettingCard.svelte';
import BotRequestCard from './BotRequestCard.svelte';
import ThreadDecision from './ThreadDecision.svelte';
import { strings } from '../lib/strings';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

function query<T extends Element>(selector: string): T {
  const node = document.querySelector<T>(selector);
  if (!node) throw new Error(`no ${selector}`);
  return node;
}

/** A store on the trace thread and an agent that holds no project yet. */
async function setup(coreId?: string): Promise<{ client: FakeClient; store: Store; agent: AgentProfile }> {
  const client = new FakeClient({ delayMs: 0, ...(coreId ? { coreId } : {}) });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const agent = await client.call('agents.profile.save', { value: { name: 'Mira', domain: '', instructions: '', avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'claude', accountId: 'a-claude-main', model: null, effort: null, permissionMode: 'default' } } });
  return { client, store, agent };
}

function card(store: Store, question: QuestionRequest): void {
  mounted = mount(AgentSettingCard, {
    target: document.body,
    props: {
      store,
      threadId: question.threadId,
      questionId: question.id,
      text: question.text,
      setting: question.agentSetting!,
      answer: null,
      pending: true,
      respond: (optionId: 'refuse') => store.answerQuestion(question.threadId, question.id, [optionId])
    }
  });
  flushSync();
}

async function asked(store: Store, id: string): Promise<QuestionRequest> {
  await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === id)).toBe(true));
  return store.pendingQuestions.find((question) => question.id === id)!;
}

async function verdictRow(store: Store, questionId: string): Promise<void> {
  if (mounted) await unmount(mounted);
  const host = store.openThread!.messages.find((message) => message.parts.some((part) => part.type === 'question' && part.questionId === questionId)) as Message;
  mounted = mount(AssistantMessage, { target: document.body, props: { store, threadId: host.threadId, message: host, signedOut: null, showModel: false } });
  // The timeline loads the card with the first one it draws.
  await vi.waitFor(() => expect(document.querySelector('[data-testid=agent-setting-card]')).not.toBeNull());
}

test('an old projects or eventWakes card grants nothing: no project to tick, no Apply, a line that says why, Refuse alone', async () => {
  const { client, store, agent } = await setup();
  try {
    for (const [key, value, previous] of [['projects', ['p-boite', 'p-notes'], []], ['eventWakes', true, false]] as const) {
      card(store, { id: `q-old-${key}`, threadId: 't-trace', text: 'Asked before the change', options: [{ id: 'refuse', label: 'Refuse' }],
        agentSetting: { agentId: agent.id, agentName: 'Mira', key, value, previous } } as unknown as QuestionRequest);
      expect(query('[data-testid=agent-setting-card]').getAttribute('data-key')).toBe(key);
      expect(document.querySelector('[data-testid=agent-setting-project]')).toBeNull();
      expect(document.querySelector('[data-testid=agent-setting-apply]')).toBeNull();
      expect(query('[data-testid=agent-setting-retired]').textContent).toBe(strings.agentSettingRequest.retired);
      expect(query('[data-testid=agent-setting-refuse]')).not.toBeNull();
      expect(document.body.textContent).not.toContain('Entrust');
      await unmount(mounted!);
      mounted = undefined;
    }
  } finally {
    store.detach();
    client.close();
  }
});

test('Apply as proposed reads applied; Refuse reads refused and leaves the agent alone', async () => {
  const { client, store, agent } = await setup();
  try {
    const first = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'subagents', value: false, reason: 'One task at a time' });
    card(store, await asked(store, first.questionId));
    expect(query('[data-testid=agent-setting-previous]').textContent).toBe('On');
    expect(query('[data-testid=agent-setting-proposed]').textContent).toBe('Off');
    query<HTMLButtonElement>('[data-testid=agent-setting-apply]').click();
    await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === first.questionId)).toBe(false));
    expect((await client.call('agents.runtime.get', { agentId: agent.id })).subagents.enabled).toBe(false);
    await verdictRow(store, first.questionId);
    expect(query('[data-testid=agent-setting-card]').getAttribute('data-outcome')).toBe('applied');
    expect(query('[data-testid=agent-setting-verdict]').textContent).toBe('Applied');
    expect(query('[data-testid=agent-setting-subject]').textContent).toBe('Mira · Subagents: Off');

    await unmount(mounted!);
    const second = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'autoMemory', value: false, reason: 'The notes are noise' });
    card(store, await asked(store, second.questionId));
    query<HTMLButtonElement>('[data-testid=agent-setting-refuse]').click();
    await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === second.questionId)).toBe(false));
    expect((await client.call('agents.runtime.get', { agentId: agent.id })).autoMemory).toBe(true);
    await verdictRow(store, second.questionId);
    expect(query('[data-testid=agent-setting-card]').getAttribute('data-outcome')).toBe('refuse');
    expect(query('[data-testid=agent-setting-verdict]').textContent).toBe('Refused');
    expect(query('[data-testid=agent-setting-subject]').textContent).toBe('Mira · Update memory after each task: On');
  } finally {
    store.detach();
    client.close();
  }
});

test('a model card names the provider and the model, a probed model id that holds a slash included', async () => {
  const { client, store, agent } = await setup();
  try {
    await store.probeModels('opencode', 'a-opencode');
    const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'model', value: 'opencode/anthropic/claude-sonnet-5', reason: 'Cheaper for reviews' });
    const question = await asked(store, questionId);
    card(store, question);
    expect(query('[data-testid=agent-setting-proposed]').textContent).toBe('OpenCode · Claude Sonnet 5');
    // A card drawn before cards named the provider holds an id of the bot's own (Claude's): Apply reads it so, and so does the card.
    await unmount(mounted!);
    const { modelRefs: _, ...legacy } = question.agentSetting!;
    card(store, { ...question, agentSetting: legacy });
    expect(query('[data-testid=agent-setting-proposed]').textContent).toBe('opencode/anthropic/claude-sonnet-5');
  } finally {
    store.detach();
    client.close();
  }
});

test('an archived agent closes its card without an answer', async () => {
  const { client, store, agent } = await setup();
  try {
    const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'subagents', value: false, reason: 'Too many children' });
    await asked(store, questionId);
    await client.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } });
    await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === questionId)).toBe(false));
    await verdictRow(store, questionId);
    expect(query('[data-testid=agent-setting-card]').getAttribute('data-state')).toBe('closed');
    expect(query('[data-testid=agent-setting-verdict]').textContent).toBe('Closed without an answer');
  } finally {
    store.detach();
    client.close();
  }
});

test('an instructions card shows the proposed text; an archive card applied reads applied, not closed', async () => {
  const { client, store, agent } = await setup();
  try {
    const rules = 'Guard the release.\nCheck every gate.';
    const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'instructions', value: rules, reason: 'The user gave me rules' });
    card(store, await asked(store, questionId));
    expect(query('[data-testid=agent-setting-previous]').textContent).toBe('None');
    expect(query('[data-testid=agent-setting-proposed]').textContent).toBe(`${rules.length} characters`);
    expect(query('[data-testid=agent-setting-text]').textContent).toBe(rules);
    query<HTMLButtonElement>('[data-testid=agent-setting-apply]').click();
    await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === questionId)).toBe(false));

    await unmount(mounted!);
    const archive = await client.call('agents.settings.request', { threadId: 't-trace', agent: 'Mira', key: 'status', value: 'archived', reason: 'Mira is no longer needed' });
    card(store, await asked(store, archive.questionId));
    expect(query('[data-testid=agent-setting-proposed]').textContent).toBe('Archived');
    query<HTMLButtonElement>('[data-testid=agent-setting-apply]').click();
    await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === archive.questionId)).toBe(false));
    expect((await client.call('agents.snapshot', {})).profiles.find((profile) => profile.id === agent.id)?.status).toBe('archived');
    await verdictRow(store, archive.questionId);
    expect(query('[data-testid=agent-setting-card]').getAttribute('data-outcome')).toBe('applied');
    expect(query('[data-testid=agent-setting-subject]').textContent).toBe('Mira · Status: Archived');
  } finally {
    store.detach();
    client.close();
  }
});

/** The same store as a phone paired with that core: its hello and every later call answer as a device. */
async function asDevice(store: Store, client: FakeClient): Promise<void> {
  store.detach();
  client.becomes('session');
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  expect(store.owner).toBe(false);
}

/** A core from before devices could apply a card: its hello announces nothing. */
function olderCore(store: Store): void {
  const { deviceAgentSettings: _, ...features } = store.core!.features!;
  store.core = { ...store.core!, features };
}

const shown = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid=${id}]`);

test('a paired device applies the card as it stands, with no hint and no way into the owner\'s settings page', async () => {
  const { client, store, agent } = await setup();
  try {
    const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'subagents', value: false, reason: 'One task at a time' });
    await asDevice(store, client);
    card(store, await asked(store, questionId));
    expect(shown('agent-setting-guest-hint')).toBeNull();
    expect(shown('agent-setting-show')).toBeNull();
    expect(shown('agent-setting-refuse')).not.toBeNull();
    const call = vi.spyOn(client, 'call');
    shown('agent-setting-apply')!.click();
    await vi.waitFor(() => expect(store.pendingQuestions.some((question) => question.id === questionId)).toBe(false));
    // The card's own params, no value: a device edits nothing.
    expect(call.mock.calls.filter(([method]) => method === 'agents.settings.apply')).toEqual([['agents.settings.apply', { threadId: 't-trace', questionId }]]);
    expect((await client.call('agents.runtime.get', { agentId: agent.id })).subagents.enabled).toBe(false);
    await verdictRow(store, questionId);
    expect(query('[data-testid=agent-setting-card]').getAttribute('data-outcome')).toBe('applied');
  } finally {
    store.detach();
    client.close();
  }
});

test('on a core that does not announce it, a paired device keeps Refuse and the line that says why; the owner keeps Apply', async () => {
  const { client, store, agent } = await setup();
  try {
    const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'subagents', value: false, reason: 'One task at a time' });
    olderCore(store);
    card(store, await asked(store, questionId));
    expect(shown('agent-setting-apply')).not.toBeNull();
    expect(shown('agent-setting-guest-hint')).toBeNull();
    await unmount(mounted!);
    await asDevice(store, client);
    olderCore(store);
    card(store, await asked(store, questionId));
    expect(shown('agent-setting-apply')).toBeNull();
    expect(shown('agent-setting-show')).toBeNull();
    expect(shown('agent-setting-refuse')).not.toBeNull();
    expect(shown('agent-setting-guest-hint')!.textContent).toBe(strings.agentSettingRequest.guestHint);
  } finally {
    store.detach();
    client.close();
  }
});

test('a refusal of the core gives a paired device its button back and says why', async () => {
  const { client, store, agent } = await setup();
  try {
    const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'name', value: 'Sentinel', reason: 'A watch name' });
    await client.call('agents.profile.save', { value: { name: 'Sentinel', domain: '', instructions: '', avatar: '', status: 'active', projectIds: [], selection: agent.selection } });
    await asDevice(store, client);
    const question = await asked(store, questionId);
    // The name went to another mochi since; then a card settled elsewhere, still drawn here.
    for (const [id, message] of [[questionId, 'another mochi is named "Sentinel"'], ['q-settled', 'q-settled is no open agent setting card']] as const) {
      store.error = null;
      card(store, { ...question, id });
      shown('agent-setting-apply')!.click();
      flushSync();
      expect(shown('agent-setting-apply')!.disabled).toBe(true);
      await vi.waitFor(() => expect(store.error).toContain(message));
      flushSync();
      expect(shown('agent-setting-apply')!.disabled).toBe(false);
      await unmount(mounted!);
      mounted = undefined;
    }
    expect(store.pendingQuestions.some((entry) => entry.id === questionId)).toBe(true);
  } finally {
    store.detach();
    client.close();
  }
});

test('above the composer, the machine that holds the thread decides: a paired device applies there and only there', async () => {
  const here = await setup();
  const there = await setup('machine-b');
  try {
    const ids: string[] = [];
    for (const { client, store, agent } of [here, there]) {
      const { questionId } = await client.call('agents.settings.request', { threadId: 't-trace', agent: agent.id, key: 'autoMemory', value: false, reason: 'The notes are noise' });
      await asDevice(store, client);
      await asked(store, questionId);
      ids.push(questionId);
    }
    olderCore(here.store);
    const dock = async (store: Store, questionId: string) => {
      if (mounted) await unmount(mounted);
      mounted = mount(ThreadDecision, { target: document.body, props: { store, threadId: 't-trace' } });
      await vi.waitFor(() => expect(document.querySelector(`[data-question="${questionId}"] [data-testid=agent-setting-card]`)).not.toBeNull());
      const inside = (id: string) => document.querySelector<HTMLButtonElement>(`[data-question="${questionId}"] [data-testid=${id}]`);
      return { apply: inside('agent-setting-apply'), hint: inside('agent-setting-guest-hint'), refuse: inside('agent-setting-refuse') };
    };
    const old = await dock(here.store, ids[0]!);
    expect([old.apply, old.hint?.textContent, old.refuse === null]).toEqual([null, strings.agentSettingRequest.guestHint, false]);
    const spy = vi.spyOn(here.client, 'call');
    const recent = await dock(there.store, ids[1]!);
    expect([recent.apply === null, recent.hint, recent.refuse === null]).toEqual([false, null, false]);
    recent.apply!.click();
    await vi.waitFor(() => expect(there.store.pendingQuestions.some((question) => question.id === ids[1])).toBe(false));
    expect((await there.client.call('agents.runtime.get', { agentId: there.agent.id })).autoMemory).toBe(false);
    expect(spy.mock.calls.filter(([method]) => method === 'agents.settings.apply')).toEqual([]);
    expect((await here.client.call('agents.runtime.get', { agentId: here.agent.id })).autoMemory).toBe(true);
  } finally {
    for (const { store, client } of [here, there]) { store.detach(); client.close(); }
  }
});

test('the card that creates a mochi stays the owner\'s on a paired device', async () => {
  const { client, store, agent } = await setup();
  try {
    await asDevice(store, client);
    mounted = mount(BotRequestCard, { target: document.body, props: { store, threadId: 't-trace', questionId: 'q-bot', answer: null, pending: true, respond: async () => true,
      setting: { kind: 'bot', bot: { name: 'Herald', domain: '', instructions: '', selection: agent.selection }, projects: [], model: 'Echo' } } });
    flushSync();
    expect(shown('bot-request-approve')).toBeNull();
    expect(shown('bot-request-decline')).not.toBeNull();
    expect(shown('bot-request-guest-hint')).not.toBeNull();
  } finally {
    store.detach();
    client.close();
  }
});