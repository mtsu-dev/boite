import { flushSync, mount, unmount } from 'svelte';
import { fromStore, writable } from 'svelte/store';
import { expect, vi } from 'vitest';
import { mailPlanLines, type AgentMailAccessAsk, type AgentMailPlan, type DecisionAsk, type QuestionAnswer } from '@boite/contracts';
import { test } from '../test/fake-client';
import DecisionCard from './DecisionCard.svelte';
import MailAccessCard from './MailAccessCard.svelte';

const settle = async () => { for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); } };
const byId = <T extends HTMLElement = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`);
const CLIENT = { clientId: '123456789012-uitestclient0003.apps.googleusercontent.com', clientSecret: 'GOCSPX-ui-test-only-0003' };

const plan = (change: Partial<AgentMailPlan> = {}): AgentMailPlan => ({
  provider: 'google', client: 'create', mailboxId: 'mbx_1', scope: 'https://www.googleapis.com/auth/gmail.readonly',
  trigger: { name: 'Mail that matters', prompt: 'Tell me when a mail is important or a good opportunity. '.repeat(4), filter: 'no-bulk', cooldownSeconds: 120 },
  ...change,
});

test('a Mail trigger plan card draws the plan in the app\'s language, line for line what the core wrote', async ({ store }) => {
  for (const mail of [plan(), plan({ client: 'existing', connector: { name: 'Gmail', connected: true }, trigger: { name: 'Inbox', prompt: 'Read it.', filter: 'all', cooldownSeconds: 3600 } })]) {
    const decision: DecisionAsk = { ...mailPlanLines(mail), mail };
    const mounted = mount(DecisionCard, { target: document.body, props: { store, threadId: 't-mochi', questionId: 'qst_1', text: 'Set up a Mail trigger', decision, answer: null, pending: true, respond: async () => true } });
    try {
      flushSync();
      expect(byId('decision-title')!.textContent).toBe('Set up a Mail trigger');
      expect([...document.querySelectorAll('[data-testid="decision-lines"] li')].map(li => li.textContent)).toEqual(decision.lines);
      expect(byId('decision-not-done')!.textContent).toBe(`Not done: ${decision.notDone}`);
    } finally { await unmount(mounted); }
  }
});

test('the owner\'s access card opens the provider\'s page on Connect and answers Not now; the card closes with the connector\'s name', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const opened = vi.spyOn(window, 'open').mockReturnValue(null);
  const agents = await client.call('agents.snapshot', {});
  const nova = agents.profiles.find(profile => profile.name === 'Nova')!;
  const { mailbox } = await client.call('agents.mail.connect', { agentId: nova.id, client: CLIENT });
  await client.call('agents.mail.disconnect', { mailboxId: mailbox.id });
  const ask: AgentMailAccessAsk = { agentId: nova.id, mailboxId: mailbox.id, provider: 'google' };
  const respond = vi.fn(async () => true);
  const question = writable<{ answer: QuestionAnswer | null; pending: boolean }>({ answer: null, pending: true });
  const currentQuestion = fromStore(question);
  let mounted = mount(MailAccessCard, { target: document.body, props: {
    store, ask, respond,
    get answer() { return currentQuestion.current.answer; },
    get pending() { return currentQuestion.current.pending; },
  } });
  try {
    flushSync();
    expect(document.body.textContent).toContain('You sign in on Google\'s page; the mochi never sees your password.');
    byId<HTMLButtonElement>('mail-access-connect')!.click();
    await vi.waitFor(() => expect(opened).toHaveBeenCalledOnce());
    await settle();
    expect(document.body.textContent).toContain('Finish on Google\'s page, in your browser');
    byId<HTMLButtonElement>('mail-access-later')!.click();
    await settle();
    expect(respond).toHaveBeenCalledExactlyOnceWith('later');
    question.set({ answer: null, pending: false });
    flushSync();
    expect(byId('mail-access-card')!.dataset.state).toBe('pending');
    expect(byId<HTMLButtonElement>('mail-access-later')!.disabled).toBe(true);
    question.set({ answer: { optionIds: ['later'] }, pending: false });
    flushSync();
    expect(byId('mail-access-card')!.dataset.state).toBe('answered');
    expect(byId('mail-access-card')!.dataset.outcome).toBe('later');
    await unmount(mounted);
    mounted = mount(MailAccessCard, { target: document.body, props: { store, ask, answer: { optionIds: ['connected'], value: 'Gmail' }, pending: false, respond } });
    flushSync();
    expect(byId('mail-access-card')!.dataset.outcome).toBe('connected');
    expect(byId('mail-access-card')!.textContent!.replace(/\s+/g, ' ').trim()).toBe('Connected Gmail');
  } finally {
    opened.mockRestore();
    await unmount(mounted);
  }
});

test('a paired device sees the access card without Connect: the sign-in comes back to the computer that runs Boite', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0, principal: 'session' });
  const mounted = mount(MailAccessCard, { target: document.body, props: { store, ask: { agentId: 'agent', mailboxId: 'mbx_1', provider: 'google' }, answer: null, pending: true, respond: async () => true } });
  try {
    flushSync();
    expect(byId('mail-access-connect')).toBeNull();
    expect(byId('mail-access-later')).not.toBeNull();
    expect(document.body.textContent).toContain('Connect from the computer that runs Boite');
  } finally { await unmount(mounted); }
});
