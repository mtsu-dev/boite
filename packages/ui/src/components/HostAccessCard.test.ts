import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { HostAccessCard, HostGrantState } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';
import AssistantMessage from './AssistantMessage.svelte';
import HostAccessCardView from './HostAccessCard.svelte';
import ThreadDecision from './ThreadDecision.svelte';

const mounted: ReturnType<typeof mount>[] = [];
const closers: (() => void)[] = [];

afterEach(async () => {
  for (const component of mounted.splice(0)) await unmount(component);
  for (const close of closers.splice(0)) close();
  document.body.innerHTML = '';
});

async function settle(): Promise<void> {
  for (let i = 0; i < 8; i++) { await tick(); await Promise.resolve(); }
  flushSync();
}

async function until(check: () => boolean, ms = 5000): Promise<void> {
  const end = Date.now() + ms;
  while (!check()) {
    if (Date.now() > end) throw new Error('timed out');
    await new Promise(resolve => setTimeout(resolve, 50));
    await settle();
  }
}

function query<T extends Element = HTMLElement>(selector: string, root: ParentNode = document): T {
  const node = root.querySelector<T>(selector);
  if (!node) throw new Error(`no ${selector}`);
  return node;
}

function click(selector: string, root: ParentNode = document): void {
  query(selector, root).click();
  flushSync();
}

/** Keeper's request, drawn in the timeline and over the composer as the chat draws them. */
async function asked() {
  const client = new FakeClient({ delayMs: 0, hostDemo: true });
  const store = new Store();
  store.attach(client);
  closers.push(() => { store.detach(); client.close(); });
  await store.connect();
  await until(() => store.hostCards.length === 1);
  const threadId = store.hostCards[0]!.threadId;
  await store.open(threadId);
  await settle();
  const message = store.openThread!.messages.find(entry => entry.parts[0]?.type === 'host-access');
  if (!message) throw new Error('the card was not drawn');
  const timeline = document.createElement('div');
  const deck = document.createElement('div');
  deck.dataset.testid = 'composer';
  document.body.append(timeline, deck);
  mounted.push(mount(AssistantMessage, { target: timeline, props: { store, threadId, message, signedOut: null, showModel: false } }));
  mounted.push(mount(ThreadDecision, { target: deck, props: { store, threadId } }));
  await settle();
  return { store, timeline, deck };
}

test('pending: the reason and the facts, the suggestion picked, Refuse before Allow and nothing focused', async () => {
  const { store, timeline, deck } = await asked();
  expect(query('[data-testid=host-access-docked]', timeline).dataset.state).toBe('pending');
  const card = query('[data-testid=host-access-card]', deck);
  expect(card.dataset.state).toBe('pending');
  expect(query('[data-testid=host-access-reason]', card).textContent).toContain('97% full');
  const facts = query('[data-testid=host-access-facts]', card).textContent ?? '';
  expect(facts).toContain('demo');
  expect(facts).toContain('97% used');
  expect(facts).toContain('Data partition 97% full');
  expect(query('[data-testid=host-access-alerts-more]', card).textContent).toBe('+2 more');
  expect(query('[data-testid=host-access-minutes-15]', card).getAttribute('aria-checked')).toBe('true');
  const buttons = [...card.querySelectorAll<HTMLElement>('[data-testid=host-access-refuse], [data-testid=host-access-allow]')].map(button => button.dataset.testid);
  expect(buttons).toEqual(['host-access-refuse', 'host-access-allow']);
  expect(document.activeElement).not.toBe(query('[data-testid=host-access-allow]', card));
  expect(query('[data-testid=host-access-allow]', card).autofocus).toBe(false);

  click('[data-testid=host-access-minutes-30]', card);
  expect(query('[data-testid=host-access-minutes-30]', card).getAttribute('aria-checked')).toBe('true');
  click('[data-testid=host-access-allow]', card);
  await until(() => store.hostCards[0]?.status === 'open');
  expect(store.hostCards[0]!.grant!.minutes).toBe(30);
});

test('refused, the request leaves the composer and the timeline keeps its receipt', async () => {
  const { store, timeline, deck } = await asked();
  click('[data-testid=host-access-refuse]', deck);
  await until(() => store.hostCards.length === 0 && timeline.querySelector('[data-testid=host-access-card]') !== null);
  expect(deck.querySelector('[data-testid=host-access-card]')).toBeNull();
  const receipt = query('[data-testid=host-access-card]', timeline);
  expect(receipt.dataset.state).toBe('denied');
  expect(query('[data-testid=host-access-outcome]', receipt).textContent).toBe('Refused by you');
});

test('open: the time left, each command with its exit and output, and Close now; closed: the reason, the counts and what changed', async () => {
  const { store, timeline, deck } = await asked();
  click('[data-testid=host-access-allow]', deck);
  await until(() => store.hostCards[0]?.grant?.commands.filter(command => command.code !== undefined).length === 3);

  expect(query('[data-testid=host-access-docked]', timeline).dataset.state).toBe('open');
  const card = query('[data-testid=host-access-card]', deck);
  expect(card.dataset.state).toBe('open');
  expect(query('[data-testid=host-access-left]', card).textContent).toMatch(/left$/);
  const commands = [...card.querySelectorAll<HTMLElement>('[data-testid=host-access-command]')];
  expect(commands.map(row => row.querySelector('.argv')?.textContent)).toEqual(['df -h /', 'du -sh /var/log/journal', 'journalctl --vacuum-size=200M']);
  expect(commands.map(row => query('[data-testid=host-access-exit]', row).textContent)).toEqual(['Exit 0', 'Exit 0', 'Exit 1']);
  // The command and its exit name the button that unfolds its output: no label hides them.
  const unfold = query('button', commands[2]!);
  expect(unfold.hasAttribute('aria-label')).toBe(false);
  expect(unfold.textContent).toContain('journalctl --vacuum-size=200M');
  expect(unfold.textContent).toContain('Exit 1');
  expect(query('[data-testid=host-access-exit]', commands[2]!).classList.contains('failed')).toBe(true);
  expect(card.querySelector('[data-testid=host-access-tail]')).toBeNull();
  click('button', commands[2]!);
  expect(query('[data-testid=host-access-tail]', card).textContent).toContain('Device or resource busy');
  expect(query('[data-testid=host-access-close]', card).classList.contains('danger')).toBe(true);

  click('[data-testid=host-access-close]', card);
  await until(() => store.hostCards.length === 0 && timeline.querySelector('[data-testid=host-access-card]') !== null);
  expect(deck.querySelector('[data-testid=host-access-card]')).toBeNull();
  const receipt = query('[data-testid=host-access-card]', timeline);
  expect(receipt.dataset.state).toBe('closed');
  expect(receipt.dataset.reason).toBe('revoked');
  expect(query('[data-testid=host-access-outcome]', receipt).textContent).toBe('Closed by you');
  expect(query('[data-testid=host-access-counts]', receipt).textContent).toBe('3 commands, 1 failed');
  expect(query('[data-testid=host-access-changed]', receipt).textContent).toContain('/etc/systemd/journald.conf');
  expect(receipt.querySelector('button')).toBeNull();
});

test('a close BoiteOS does not confirm keeps the card open with the error and Close now, until the grant closes', async () => {
  const { store, timeline, deck } = await asked();
  click('[data-testid=host-access-allow]', deck);
  await until(() => store.hostCards[0]?.grant?.commands.filter(command => command.code !== undefined).length === 3);
  const client = store.client as FakeClient;
  const call = client.call.bind(client);
  const reason = 'host access: the machine refused: the grant table is locked';
  // The core's answer to a revoke BoiteOS refused: not closed, the card still open with the reason.
  client.call = (async (method: string, params: unknown) => {
    if (method !== 'host.close') return call(method as never, params as never);
    const card = store.hostCards[0]!;
    return { closed: false, reason, access: { ...card, grant: { ...card.grant!, closeError: reason } } };
  }) as typeof client.call;
  click('[data-testid=host-access-close]', deck);
  await until(() => deck.querySelector('[data-testid=host-access-close-error]') !== null);
  const card = query('[data-testid=host-access-card]', deck);
  expect(card.dataset.state).toBe('open');
  const error = query('[data-testid=host-access-close-error]', card);
  expect(error.getAttribute('role')).toBe('alert');
  expect(error.textContent).toContain('Could not confirm the close');
  expect(error.title).toBe(reason);
  expect(query('[data-testid=host-access-close]', card).hasAttribute('disabled')).toBe(false);
  expect(timeline.querySelector('[data-testid=host-access-card][data-state=closed]')).toBeNull();

  // Asked again and confirmed, the card closes and the error goes with it.
  client.call = call;
  click('[data-testid=host-access-close]', deck);
  await until(() => store.hostCards.length === 0 && timeline.querySelector('[data-testid=host-access-card]') !== null);
  const receipt = query('[data-testid=host-access-card]', timeline);
  expect(receipt.dataset.state).toBe('closed');
  expect(receipt.querySelector('[data-testid=host-access-close-error]')).toBeNull();
});

test('a withdrawal BoiteOS did not confirm shows on the waiting card; a command never started or left without a result never shows as running; a shortened one says so', async () => {
  const { store, deck } = await asked();
  const client = store.client as FakeClient;
  const pending = store.hostCards[0]!;
  const reason = 'host access: the machine refused: the request table is locked';
  client.emitHostUpdate({ threadId: pending.threadId, requestId: pending.requestId, status: 'pending', grant: null, withdrawError: reason });
  await until(() => deck.querySelector('[data-testid=host-access-withdraw-error]') !== null);
  const waiting = query('[data-testid=host-access-card]', deck);
  expect(waiting.dataset.state).toBe('pending');
  const error = query('[data-testid=host-access-withdraw-error]', waiting);
  expect(error.getAttribute('role')).toBe('alert');
  expect(error.textContent).toContain('Could not confirm taking this request back');
  expect(error.title).toBe(reason);
  expect(query('[data-testid=host-access-allow]', waiting).hasAttribute('disabled')).toBe(false);

  click('[data-testid=host-access-allow]', deck);
  await until(() => store.hostCards[0]?.grant?.commands.filter(command => command.code !== undefined).length === 3);
  expect(deck.querySelector('[data-testid=host-access-withdraw-error]')).toBeNull();
  const grant = JSON.parse(JSON.stringify(store.hostCards[0]!.grant!)) as HostGrantState;
  const long = ['sh', '-c', `echo ${'x'.repeat(3990)}`];
  client.emitHostUpdate({ threadId: pending.threadId, requestId: pending.requestId, status: 'open', grant: { ...grant, commands: [
    ...grant.commands,
    { n: 4, argv: long, argvCut: true, cwd: '/', atUnixMs: Date.now(), noExit: 'not_started' },
    { n: 6, argv: ['du', '-sh', '/var'], cwd: '/', atUnixMs: Date.now(), noExit: 'unknown' },
    { n: 7, argv: ['df', '-h'], cwd: '/', atUnixMs: Date.now() },
  ] } });
  await until(() => deck.querySelectorAll('[data-testid=host-access-command]').length === 6);
  const rows = [...deck.querySelectorAll<HTMLElement>('[data-testid=host-access-command]')].slice(3);
  expect(rows.map(row => query('[data-testid=host-access-exit]', row).textContent)).toEqual(['Not started', 'No result', 'Running']);
  expect(rows.map(row => row.querySelector('[data-testid=host-access-argv-cut]')?.textContent ?? null)).toEqual(['Shortened', null, null]);
  expect(query('[data-testid=host-access-argv-cut]', rows[0]!).title).toContain('keeps the whole command');
});

test('a waiting card whose time ran out reads expired, though the composer let it go first and its part still says pending', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  closers.push(() => { store.detach(); client.close(); });
  await store.connect();
  const at = Date.now();
  const card: HostAccessCard = {
    requestId: 'hreq_soon', threadId: 'thr_soon', hostId: 'h_soon', reason: 'The disk is full.', suggestedMinutes: 15,
    facts: { thread: 'soon', project: 'demo', uid: 1000, diskUsedPercent: null, diskFreeBytes: 0, alerts: [], session: null },
    status: 'pending', createdAt: at, expiresAt: at + 600, grant: null,
  };
  const call = client.call.bind(client);
  client.call = (async (method: string, params: unknown) => method === 'host.status' ? { access: structuredClone(card) } : call(method as never, params as never)) as typeof client.call;
  client.emitHostUpdate({ threadId: card.threadId, requestId: card.requestId, status: 'pending', grant: null });
  await until(() => store.hostCards.length === 1);
  const { threadId, ...part } = card;
  const timeline = document.createElement('div');
  document.body.append(timeline);
  mounted.push(mount(HostAccessCardView, { target: timeline, props: { store, threadId, card: part } }));
  await settle();
  expect(query('[data-testid=host-access-docked]', timeline).dataset.state).toBe('pending');
  // The store drops it at its deadline, before the card's own timer: the part alone must still turn.
  await until(() => store.hostCards.length === 0);
  await until(() => timeline.querySelector<HTMLElement>('[data-testid=host-access-card]')?.dataset.state === 'expired', 2000);
  expect(timeline.querySelector('[data-testid=host-access-docked]')).toBeNull();
  expect(query('[data-testid=host-access-outcome]', timeline).textContent).toBe(strings.hostAccess.expired);
});
