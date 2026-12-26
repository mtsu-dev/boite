import { afterEach, expect, test, vi } from 'vitest';
import { createRawSnippet, flushSync, mount, unmount } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import type { UsageHistory } from '@boite/contracts';
import { resetFeatures, setFeature } from '../lib/features';
import type { Store } from '../lib/store.svelte';
import UsagePage from './UsagePage.svelte';
import TitleBar from './TitleBar.svelte';
import { Store as RealStore } from '../lib/store.svelte';
import { phoneWidth } from '../test/phone-width';
import { titleSlot } from '../lib/title-slot.svelte';
import { workspace } from '../lib/workspace.svelte';
import { threadList } from '../test/thread-list';

let mounted: ReturnType<typeof mount> | undefined;
let band: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  if (band) await unmount(band);
  mounted = band = undefined;
  titleSlot.current = null;
  resetFeatures();
  document.body.innerHTML = '';
});

/** The page under the band that Settings draws above it on a desktop, the title set as SettingsShell sets it. */
function page(props: { store: Store }) {
  const bar = new RealStore();
  bar.page = 'settings';
  titleSlot.current = createRawSnippet(() => ({ render: () => '<span>Usage and limits</span>' }));
  band = mount(TitleBar, { target: document.body, props: { store: bar } });
  return mount(UsagePage, { target: document.body, props });
}

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const click = (selector: string) => document.querySelector<HTMLButtonElement>(selector)!.click();
const history = (edges: number[], providerId: string): UsageHistory => ({ edges, threads: [], rows: [{
  bucket: 0, providerId, model: null, turns: 2, reported: 0, priced: 0,
  usage: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null }
}] });
const store = (call: unknown) => ({ client: { call, on: () => () => {} }, providers: [], ...threadList([]) }) as unknown as Store;

test('a failed initial read stops loading, can be retried and distinguishes missing reports from zero', async () => {
  const call = vi.fn(async (_method: string, params: { edges: number[] }) => history(params.edges, 'removed-provider'));
  call.mockRejectedValueOnce(new Error('History unavailable'));
  mounted = page({ store: store(call) });
  await settle();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('History unavailable');
  expect(document.querySelector('[aria-busy]')?.getAttribute('aria-busy')).toBe('false');
  expect(document.body.textContent).not.toContain('Reading usage');
  click('[data-testid=usage-refresh]');
  await settle();
  expect(document.querySelector('[role=alert]')).toBeNull();
  expect(document.querySelector('[data-testid=usage-total]')?.textContent).toBe('Not reported');
  expect(document.querySelector('[data-provider=removed-provider]')?.textContent).toContain('Not reported');
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(document.querySelector('[data-testid=usage-total]')?.textContent).toBe('No price');
});

test('a provider line says in plain words what was counted over the range, then what the measure misses', async () => {
  const partial = (edges: number[]): UsageHistory => {
    const read = history(edges, 'claude');
    read.rows[0] = { ...read.rows[0]!, turns: 3, reported: 2, priced: 1, usage: { ...read.rows[0]!.usage, inputTokens: 10, costUsdEquivalent: 0.5 } };
    return read;
  };
  mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => partial(params.edges))) });
  await settle();
  // A line breaks only between its pieces, each count staying beside its words.
  const pieces = (selector: string) => [...document.querySelectorAll(`${selector} .pair`)].map((piece) => piece.textContent);
  expect(pieces('[data-provider=claude] .provider small')).toEqual(['3 turns in 30 days ·', '1 with no token count']);
  expect(document.querySelector('[data-testid=usage-coverage]')!.textContent).toBe('1 turn reported no token count and counts as a turn only');
  expect(document.querySelector('[data-testid=usage-partial-cost]')).toBeNull();
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(pieces('[data-provider=claude] .provider small')).toEqual(['3 turns in 30 days ·', '2 with no price']);
  expect(document.querySelector('[data-testid=usage-partial-cost]')!.textContent).toBe('2 turns have no price and are left out of the estimate');
  click('[data-testid=usage-metric-turns]');
  await settle();
  expect(pieces('[data-provider=claude] .provider small')).toEqual(['3 turns in 30 days']);
  expect(document.querySelector('[data-testid=usage-coverage]')).toBeNull();
  expect(document.body.textContent).not.toMatch(/\d+\/\d+/);
});

test('the total says how many turns it stands on, partial or whole, keeps the estimate apart from a bill, and never counts a missing report as zero', async () => {
  let reported = 2;
  let priced = 1;
  const read = (edges: number[]): UsageHistory => {
    const answer = history(edges, 'claude');
    answer.rows[0] = { ...answer.rows[0]!, turns: 3, reported, priced, usage: { ...answer.rows[0]!.usage, inputTokens: 1200, costUsdEquivalent: priced > 0 ? 0.5 : null } };
    return answer;
  };
  mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => read(params.edges))) });
  await settle();
  const text = (id: string) => document.querySelector(`[data-testid=${id}]`)?.textContent?.replace(/\s+/g, ' ').trim();
  const measured = () => document.querySelector<HTMLElement>('[data-testid=usage-measured]');
  // The big number and its turns sit on one line.
  expect(measured()?.parentElement).toBe(document.querySelector('[data-testid=usage-total]')!.parentElement);
  expect(text('usage-measured')).toBe('Partial 2 / 3 turns measured');
  expect(measured()?.dataset.partial).toBe('true');
  expect(document.querySelector('[data-testid=usage-not-invoice]')).toBeNull();
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(text('usage-measured')).toBe('Partial 1 / 3 turns priced');
  expect(text('usage-not-invoice')).toBe('Not an invoice');
  click('[data-testid=usage-metric-turns]');
  await settle();
  expect(measured()).toBeNull();

  // Every turn counted: the same line, without Partial.
  reported = 3;
  priced = 3;
  click('[data-testid=usage-metric-tokens]');
  click('[data-testid=usage-refresh]');
  await settle();
  expect(text('usage-measured')).toBe('3 / 3 turns measured');
  expect(measured()?.dataset.partial).toBeUndefined();

  // No turn reported: the total says so, and no line claims 0 of them were measured.
  reported = 0;
  priced = 0;
  click('[data-testid=usage-refresh]');
  await settle();
  expect(text('usage-total')).toBe('Not reported');
  expect(measured()).toBeNull();
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(text('usage-total')).toBe('No price');
  expect(measured()).toBeNull();
  expect(document.querySelector('[data-testid=usage-not-invoice]')).toBeNull();
});

test('the refresh stands in the band beside the title on a desktop, and on the title line on a phone', async () => {
  const read = () => store(vi.fn(async (_method: string, params: { edges: number[] }) => history(params.edges, 'claude')));
  mounted = page({ store: read() });
  await settle();
  expect(document.querySelectorAll('[data-testid=usage-refresh]')).toHaveLength(1);
  expect(document.querySelector('[data-testid=titlebar] [data-testid=usage-refresh]')).not.toBeNull();
  expect(document.querySelector('[data-testid=usage-page] [data-testid=usage-refresh]')).toBeNull();
  await unmount(mounted);
  mounted = undefined;
  flushSync();
  // The page that set the band's actions takes them back when it leaves.
  expect(titleSlot.actions).toBeNull();
  expect(document.querySelector('[data-testid=usage-refresh]')).toBeNull();

  const restore = phoneWidth();
  try {
    mounted = mount(UsagePage, { target: document.body, props: { store: read() } });
    await settle();
    expect(document.querySelector('[data-testid=usage-page] > header [data-testid=usage-refresh]')).not.toBeNull();
    expect(document.querySelector('.filters [data-testid=usage-refresh]')).toBeNull();
    expect(titleSlot.actions).toBeNull();
  } finally { restore(); }
});

test('changing the range invalidates an older read before it can overwrite the latest history', async () => {
  const pending: { edges: number[]; resolve: (result: UsageHistory) => void }[] = [];
  const call = vi.fn(async (_method: string, params: { edges: number[] }) => new Promise<UsageHistory>((resolve) => pending.push({ edges: params.edges, resolve })));
  mounted = page({ store: store(call) });
  await settle();
  click('[data-testid=usage-range-7]');
  await settle();
  expect(pending).toHaveLength(2);
  pending[1]!.resolve(history(pending[1]!.edges, 'fresh'));
  await settle();
  pending[0]!.resolve(history(pending[0]!.edges, 'stale'));
  await settle();
  expect(document.querySelector('[data-provider=fresh]')).not.toBeNull();
  expect(document.querySelector('[data-provider=stale]')).toBeNull();
  expect(document.querySelector('[aria-busy]')?.getAttribute('aria-busy')).toBe('false');
});

test('switching machines drops the old provider list and ignores a late refresh from the previous client', async () => {
  let answer: ((result: UsageHistory) => void) | undefined;
  let oldEdges: number[] = [];
  const oldCall = vi.fn(async (_method: string, params: { edges: number[] }) => {
    oldEdges = params.edges;
    return history(params.edges, 'old-only');
  });
  const owners = new SvelteMap([['current', store(oldCall)]]);
  mounted = page({ get store() { return owners.get('current')!; } });
  await settle();
  expect(document.querySelector('[data-provider=old-only]')).not.toBeNull();
  oldCall.mockImplementationOnce(async () => new Promise<UsageHistory>((resolve) => { answer = resolve; }));
  click('[data-testid=usage-refresh]');
  await settle();
  owners.set('current', store(vi.fn(async (_method: string, params: { edges: number[] }) => history(params.edges, 'new-only'))));
  await settle();
  answer!(history(oldEdges, 'late-old'));
  await settle();
  expect(document.querySelector('[data-provider=new-only]')).not.toBeNull();
  expect(document.querySelector('[data-provider=old-only]')).toBeNull();
  expect(document.querySelector('[data-provider=late-old]')).toBeNull();
});

test('legacy turns without a provider keep their totals without duplicating the all-providers menu option', async () => {
  mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => history(params.edges, ''))) });
  await settle();
  expect(document.querySelector('[data-testid=usage-overview]')?.textContent).toContain('Unknown provider');
  click('[data-testid=usage-provider-filter]');
  await settle();
  expect(document.querySelectorAll('[data-testid=usage-provider-filter-menu] [data-row]')).toHaveLength(1);
});

test('an older core with unfiltered rows or thread identities is reported instead of displaying them as filtered', async () => {
  const call = vi.fn(async (_method: string, params: { edges: number[] }) => history(params.edges, 'selected-provider'));
  mounted = page({ store: store(call) });
  await settle();
  call.mockImplementationOnce(async (_method, params) => history(params.edges, 'another-provider'));
  click('[data-testid=usage-provider-filter]');
  await settle();
  click('[data-testid=usage-provider-filter-menu] [data-value=selected-provider]');
  await settle();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('did not filter usage');
  expect(document.querySelector('[data-testid=usage-total]')).toBeNull();

  // Even with one execution provider in the range, an old core labels a switched
  // conversation with its current provider instead of the selected execution.
  call.mockImplementationOnce(async (_method, params) => {
    const result = history(params.edges, 'selected-provider');
    result.threads = [{ threadId: 'switched-thread', projectId: 'test-project', title: 'Switched provider', providerId: 'another-provider', archived: false, turns: 2, usage: result.rows[0]!.usage }];
    return result;
  });
  click('[data-testid=usage-refresh]');
  await settle();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('did not filter usage');
  expect(document.querySelector('[data-testid=usage-total]')).toBeNull();
});

test('the machine menu reads one machine or adds every connected one, and names the machines it could not count', async () => {
  const spent = (edges: number[], providerId: string, threadId: string): UsageHistory => {
    const result = history(edges, providerId);
    result.threads = [{ threadId, projectId: 'project', title: `${threadId} title`, providerId, archived: false, turns: 2, usage: result.rows[0]!.usage }];
    return result;
  };
  const machine = (id: string, label: string, call: unknown, connection = 'ready') => {
    // A Store is a class instance, which `$state` keeps as it is rather than proxying.
    const owner = Object.assign(Object.create({}), store(call), { connection, threads: [] }) as Store;
    return { id, label, store: owner };
  };
  const here = machine('http://here', 'Here', vi.fn(async (_method: string, params: { edges: number[] }) => spent(params.edges, 'claude', 'same-id')));
  const builderCall = vi.fn(async (_method: string, params: { edges: number[] }) => spent(params.edges, 'codex', 'same-id'));
  const builder = machine('http://builder', 'Builder', builderCall);
  const asleep = machine('http://asleep', 'Asleep', vi.fn(), 'connecting');
  const gone = machine('http://gone', 'Gone', vi.fn(), 'closed');
  Object.assign(gone.store, { client: null });
  workspace.machines = [here, builder, asleep, gone];
  try {
    mounted = page({ store: here.store });
    await settle();
    // The page opens on every connected machine.
    expect(document.querySelector('[data-testid=usage-machine-filter]')?.textContent).toContain('All machines');
    expect(document.querySelector('[data-testid=usage-total]')?.textContent).toBe('Not reported');
    expect(builderCall).toHaveBeenCalled();
    expect(document.querySelector('[data-provider=claude]')).not.toBeNull();
    expect(document.querySelector('[data-provider=codex]')).not.toBeNull();

    click('[data-testid=usage-machine-filter]');
    await settle();
    click('[data-testid=usage-machine-filter-menu] [data-value="http://here"]');
    await settle();
    expect(document.querySelector('[data-testid=usage-machine-filter]')?.textContent).toContain('Here');
    expect(document.querySelector('[data-provider=claude]')).not.toBeNull();
    expect(document.querySelector('[data-provider=codex]')).toBeNull();

    click('[data-testid=usage-machine-filter]');
    await settle();
    click('[data-testid=usage-machine-filter-menu] [data-value="http://builder"]');
    await settle();
    expect(document.querySelector('[data-provider=codex]')).not.toBeNull();
    expect(document.querySelector('[data-provider=claude]')).toBeNull();

    click('[data-testid=usage-machine-filter]');
    await settle();
    document.querySelectorAll<HTMLElement>('[data-testid=usage-machine-filter-menu] [data-row]')[0]!.click();
    await settle();
    expect(document.querySelector('[data-testid=usage-machine-filter]')?.textContent).toContain('All machines');
    expect(document.querySelector('[data-provider=claude]')).not.toBeNull();
    expect(document.querySelector('[data-provider=codex]')).not.toBeNull();
    click('[data-testid=usage-metric-turns]');
    await settle();
    expect(document.querySelector('[data-testid=usage-total]')?.textContent).toBe('4');
    // The same thread id on two machines is two threads, each named with its machine.
    const rows = [...document.querySelectorAll('[data-testid=usage-threads] li')].map((row) => row.textContent);
    expect(rows).toHaveLength(2);
    expect(rows.some((row) => row?.includes('Here'))).toBe(true);
    expect(rows.some((row) => row?.includes('Builder'))).toBe(true);
    expect(document.querySelector('[data-testid=usage-offline]')?.textContent).toContain('Asleep');

    // A machine that fails is named; the others still count.
    builderCall.mockRejectedValueOnce(new Error('History unavailable'));
    click('[data-testid=usage-refresh]');
    await settle();
    expect(document.querySelector('[role=alert]')?.textContent).toContain('Builder: History unavailable');
    expect(document.querySelector('[data-testid=usage-total]')?.textContent).toBe('2');

    // When no machine answers, the earlier totals go rather than standing for machines nobody counted.
    builderCall.mockRejectedValueOnce(new Error('History unavailable'));
    (here.store.client!.call as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error('Core stopped'));
    click('[data-testid=usage-refresh]');
    await settle();
    const alerts = [...document.querySelectorAll('[role=alert]')].map((alert) => alert.textContent);
    expect(alerts.some((alert) => alert?.includes('Here: Core stopped'))).toBe(true);
    expect(alerts.some((alert) => alert?.includes('Builder: History unavailable'))).toBe(true);
    expect(document.querySelector('[data-testid=usage-total]')).toBeNull();

    // A machine with no client is named, not read forever, and shows none of the previous totals.
    click('[data-testid=usage-machine-filter]');
    await settle();
    click('[data-testid=usage-machine-filter-menu] [data-value="http://gone"]');
    await settle();
    expect(document.querySelector('[data-testid=usage-offline]')?.textContent).toContain('Gone');
    expect(document.querySelector('[data-testid=usage-total]')).toBeNull();
    expect(document.body.textContent).not.toContain('Reading usage');
  } finally {
    workspace.machines = [];
  }
});

test('a project row narrows the page to that project, and a thread row opens its own page and comes back', async () => {
  const spent = { inputTokens: 10, outputTokens: 5, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: 0.25 };
  const call = vi.fn(async (method: string, params: { edges: number[]; projectId?: string | null; threadId?: string; providerId?: string }) => {
    if (method === 'usage.thread') {
      return {
        thread: { threadId: 'big', projectId: 'gone', title: 'Big thread', providerId: 'claude', archived: true, turns: 2001, usage: spent },
        turns: [{ turnId: 'turn-1', finishedAt: params.edges[0]! + 1, providerId: 'claude', model: 'opus', usage: null, price: null }],
        reported: 1,
        priced: 1,
        truncated: true,
        children: []
      };
    }
    const read = history(params.edges, 'claude');
    read.threads = [{ threadId: 'big', projectId: 'gone', title: 'Big thread', providerId: 'claude', archived: true, turns: 2, usage: spent }];
    read.projects = [
      { projectId: 'live', name: 'live', removed: false, turns: 1, usage: spent },
      { projectId: 'gone', name: 'gone', removed: true, turns: 2, usage: spent },
      { projectId: 'silent', name: 'silent', removed: true, turns: 1, usage: { ...spent, inputTokens: 0, outputTokens: 0, costUsdEquivalent: null } }
    ];
    return read;
  });
  mounted = page({ store: store(call) });
  await settle();
  click('[data-testid=usage-project-filter]');
  await settle();
  expect(document.querySelector('[data-testid=usage-project-filter-menu]')?.textContent).toContain('silent (Removed)');
  click('[data-testid=usage-project-filter]');
  await settle();
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=usage-projects] button')];
  // A removed project still counts, named as removed.
  expect(rows).toHaveLength(2);
  const gone = rows.find((row) => row.textContent?.includes('gone'))!;
  expect(gone.textContent).toContain('Removed');
  gone.click();
  await settle();
  expect(call).toHaveBeenLastCalledWith('usage.history', expect.objectContaining({ projectId: 'gone' }));
  expect(document.querySelector('[data-testid=usage-project-filter]')?.textContent).toContain('gone');
  expect(document.querySelector('[data-testid=usage-projects]')).toBeNull();

  click('[data-testid=usage-provider-filter]');
  await settle();
  click('[data-testid=usage-provider-filter-menu] [data-value=claude]');
  await settle();
  click('[data-testid=usage-threads] li button');
  await settle();
  expect(call).toHaveBeenLastCalledWith('usage.thread', expect.objectContaining({ threadId: 'big', providerId: 'claude' }));
  expect(document.querySelector('[data-testid=usage-thread-title]')?.textContent).toContain('Big thread');
  expect(document.querySelector('[data-testid=usage-thread-total]')?.textContent).toBe('15');
  expect(document.querySelector('[data-testid=usage-thread-chart-note]')?.textContent).toContain('latest');
  expect(document.querySelectorAll('[data-testid=usage-thread-turns] tbody tr')).toHaveLength(1);
  // Each row says when its turn finished, a clock time today: the column is not named a day.
  expect(document.querySelector('[data-testid=usage-thread-turns] thead th')?.textContent).toBe('Finished');
  // A thread whose conversation is not on this machine's list has nothing to open.
  expect(document.querySelector('[data-testid=usage-thread-open]')).toBeNull();
  click('[data-testid=usage-thread-back]');
  await settle();
  expect(document.querySelector('[data-testid=usage-thread-page]')).toBeNull();
  expect(document.querySelector('[data-testid=usage-project-filter]')?.textContent).toContain('gone');
});

const projectHistory = (edges: number[], projectId: string, name: string, removed = false): UsageHistory => {
  const result = history(edges, 'historical-provider');
  const usage = { ...result.rows[0]!.usage, inputTokens: 15 };
  result.rows[0] = { ...result.rows[0]!, reported: 2, usage };
  result.projects = [{ projectId, name, removed, turns: 2, usage }];
  return result;
};

test('a core that ignores the project parameter cannot supply the filtered totals', async () => {
  const call = vi.fn(async (_method: string, { edges, projectId }: { edges: number[]; projectId?: string }) =>
    projectId ? history(edges, 'historical-provider') : projectHistory(edges, 'active-project', 'Active project'));
  mounted = page({ store: store(call) });
  await settle();
  click('[data-testid=usage-projects] button');
  await settle();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('did not filter usage');
  expect(document.querySelector('[data-testid=usage-total]')).toBeNull();
});

test('a cached range restores its project menu and ranking while the fresh read is pending', async () => {
  const call = vi.fn(async (_method: string, { edges }: { edges: number[] }) => edges.length === 31
    ? projectHistory(edges, 'monthly', 'Monthly project') : projectHistory(edges, 'weekly', 'Weekly project'));
  const owner = store(call);
  mounted = page({ store: owner });
  await settle();
  click('[data-testid=usage-range-7]');
  await settle();
  expect(document.querySelector('[data-testid=usage-projects]')?.textContent).toContain('Weekly project');
  call.mockImplementationOnce(async () => new Promise(() => {}));
  click('[data-testid=usage-range-30]');
  await settle();
  expect(document.querySelector('[aria-busy=true] [data-testid=usage-total]')?.textContent).toBe('15');
  expect(document.querySelector('[data-testid=usage-projects]')?.textContent).toContain('Monthly project');
  await unmount(mounted);
  await unmount(band!);
  call.mockImplementationOnce(async () => new Promise(() => {}));
  mounted = page({ store: owner });
  await settle();
  expect(document.querySelector('[data-testid=usage-project-filter]')).not.toBeNull();
  expect(document.querySelector('[data-testid=usage-projects]')?.textContent).toContain('Monthly project');
  click('[data-testid=usage-provider-filter]');
  await settle();
  expect(document.querySelector('[data-testid=usage-provider-filter-menu]')?.textContent).toContain('historical-provider');
});

test('a selected removed project keeps its name and can be cleared in an empty range', async () => {
  const call = vi.fn(async (_method: string, { edges }: { edges: number[] }) => edges.length === 31
    ? projectHistory(edges, 'removed-project', 'Removed prototype', true) : { edges, projects: [], threads: [], rows: [] });
  mounted = page({ store: store(call) });
  await settle();
  click('[data-testid=usage-projects] button');
  await settle();
  click('[data-testid=usage-range-7]');
  await settle();
  expect(document.querySelector('[data-testid=usage-project-filter]')?.textContent).toContain('Removed prototype');
  expect(document.querySelector('.scope-name')?.textContent).toContain('Removed prototype');
  click('[data-testid=usage-project-clear]');
  await settle();
  expect(call.mock.lastCall?.[1]).not.toHaveProperty('projectId');
});

test('a period with no turn says there is none yet, not a missing price', async () => {
  const call = vi.fn(async (_method: string, params: { edges: number[] }) => ({ edges: params.edges, threads: [], rows: [] }) as UsageHistory);
  mounted = page({ store: store(call) });
  await settle();
  expect(document.querySelector('.hero small')?.textContent).toBe('No turn yet');
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(document.querySelector('.hero small')?.textContent).toBe('No turn yet');
});

/** One finished turn of Echo, counted but with no price. */
const echoTurn = (edges: number[]): UsageHistory => ({
  edges,
  threads: [{ threadId: 'echo-thread', projectId: 'drafts', title: 'Echo thread', providerId: 'echo', archived: false, turns: 1, usage: { inputTokens: 1200, outputTokens: 600, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } }],
  projects: [{ projectId: 'drafts', name: 'Drafts', removed: false, turns: 1, usage: { inputTokens: 1200, outputTokens: 600, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } }],
  rows: [{ bucket: edges.length - 2, providerId: 'echo', model: null, turns: 1, reported: 1, priced: 0, usage: { inputTokens: 1200, outputTokens: 600, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } }]
});
const providerStore = (call: unknown) => ({ ...(store(call) as object), providers: [
  { id: 'claude', name: 'Claude', models: [] },
  { id: 'codex', name: 'Codex', models: [] },
  { id: 'echo', name: 'Echo', models: [] }
] }) as unknown as Store;

test('the line under the total counts one turn in the singular and leaves the price out where the total is the price', async () => {
  mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => echoTurn(params.edges))) });
  await settle();
  const line = () => document.querySelector('[data-testid=usage-summary]')?.textContent?.replace(/\s+/g, ' ');
  expect(line()).toBe('1 turn · 1.8K tokens · No price');
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(document.querySelector('[data-testid=usage-total]')?.textContent).toBe('No price');
  expect(line()).toBe('1 turn · 1.8K tokens');
});

test('API estimate keeps Projects beside Biggest threads when nothing is priced, each saying it has nothing to rank', async () => {
  mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => echoTurn(params.edges))) });
  await settle();
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(document.querySelector('#settings-usage-threads')?.textContent).toContain('No conversations to rank for this measure.');
  expect(document.querySelector('#settings-usage-projects')?.textContent).toContain('No projects to rank for this measure.');
  expect(document.querySelector('[data-testid=usage-metric-cost]')?.getAttribute('title')).toContain('public API rates');
});

test('the provider menu leads with the providers that ran turns, and a picked provider shows in the scope line with its clear button', async () => {
  const call = vi.fn(async (_method: string, params: { edges: number[]; providerId?: string }) => echoTurn(params.edges));
  mounted = page({ store: providerStore(call) });
  await settle();
  click('[data-testid=usage-provider-filter]');
  await settle();
  const labels = [...document.querySelectorAll('[data-testid=usage-provider-filter-menu] [data-row]')].map((row) => row.textContent?.trim());
  expect(labels.slice(0, 2)).toEqual(['All providers', 'Echo']);
  click('[data-testid=usage-provider-filter-menu] [data-value=echo]');
  await settle();
  expect(document.querySelector('.scope-name > span:last-child')?.textContent).toBe('Echo');
  click('[data-testid=usage-provider-clear]');
  await settle();
  expect(call.mock.lastCall?.[1]).not.toHaveProperty('providerId');
  expect(document.querySelector('[data-testid=usage-provider-clear]')).toBeNull();
});

test('the range, measure and filters stay as picked when the page is left and opened again', async () => {
  const owner = store(vi.fn(async (_method: string, params: { edges: number[] }) => echoTurn(params.edges)));
  mounted = page({ store: owner });
  await settle();
  click('[data-testid=usage-range-90]');
  click('[data-testid=usage-metric-turns]');
  await settle();
  click('[data-testid=usage-projects] button');
  await settle();
  await unmount(mounted);
  await unmount(band!);
  mounted = page({ store: owner });
  await settle();
  expect(document.querySelector('[data-testid=usage-range-90]')?.getAttribute('aria-pressed')).toBe('true');
  expect(document.querySelector('[data-testid=usage-metric-turns]')?.getAttribute('aria-pressed')).toBe('true');
  expect(document.querySelector('[data-testid=usage-project-filter]')?.textContent).toContain('Drafts');
  // Another machine's page starts from the defaults.
  await unmount(mounted);
  await unmount(band!);
  mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => echoTurn(params.edges))) });
  await settle();
  expect(document.querySelector('[data-testid=usage-range-30]')?.getAttribute('aria-pressed')).toBe('true');
});

test('a failed read offers Try again, and the page reads again once its connection is back', async () => {
  const call = vi.fn(async (_method: string, params: { edges: number[] }) => echoTurn(params.edges));
  call.mockRejectedValueOnce(new Error('Core away'));
  const owner = Object.assign(Object.create({}), store(call), { connection: 'ready' });
  const live = new RealStore();
  // The connection flips on a real store's state; the page watches it there.
  Object.defineProperty(owner, 'connection', { get: () => live.connection });
  live.connection = 'ready';
  mounted = page({ store: owner as Store });
  await settle();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('Core away');
  click('[data-testid=usage-retry]');
  await settle();
  expect(document.querySelector('[role=alert]')).toBeNull();
  expect(document.querySelector('[data-testid=usage-retry]')).toBeNull();

  call.mockRejectedValueOnce(new Error('Core away'));
  click('[data-testid=usage-refresh]');
  await settle();
  expect(document.querySelector('[role=alert]')).not.toBeNull();
  live.connection = 'connecting';
  await settle();
  live.connection = 'ready';
  await settle();
  expect(document.querySelector('[role=alert]')).toBeNull();
  expect(document.querySelector('[data-testid=usage-total]')).not.toBeNull();
});

test('a refresh asked by hand turns its icon at least once, however fast the read answers', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  try {
    mounted = page({ store: store(vi.fn(async (_method: string, params: { edges: number[] }) => echoTurn(params.edges))) });
    await settle();
    const button = () => document.querySelector('[data-testid=usage-refresh]')!;
    expect(button().getAttribute('aria-busy')).toBe('false');
    click('[data-testid=usage-refresh]');
    await settle();
    expect(button().getAttribute('aria-busy')).toBe('true');
    expect(button().querySelector('.spinning')).not.toBeNull();
    vi.advanceTimersByTime(1000);
    await settle();
    expect(button().getAttribute('aria-busy')).toBe('false');
  } finally { vi.useRealTimers(); }
});

test('Open the conversation on a thread page leaves the phone list for the conversation', async () => {
  const usage = { inputTokens: 1200, outputTokens: 600, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null };
  const call = vi.fn(async (method: string, params: { edges: number[] }) => method === 'usage.thread' ? {
    thread: { threadId: 'echo-thread', projectId: 'drafts', title: 'Echo thread', providerId: 'echo', archived: false, turns: 2, usage },
    turns: [
      { turnId: 'turn-1', finishedAt: params.edges[params.edges.length - 2]! + 1, providerId: 'echo', model: null, usage, price: null },
      { turnId: 'turn-2', finishedAt: params.edges[params.edges.length - 2]! + 2, providerId: 'echo', model: null, usage, price: null }
    ],
    reported: 2, priced: 0, truncated: false, children: []
  } : echoTurn(params.edges));
  const owner = Object.assign(store(call) as object, { ...threadList([{ id: 'echo-thread' as never }]), open: vi.fn(async () => {}) }) as unknown as Store;
  const onopenthread = vi.fn();
  mounted = mount(UsagePage, { target: document.body, props: { store: owner, onopenthread } });
  await settle();
  click('[data-testid=usage-threads] li button');
  await settle();
  // Tokens per turn carry their unit; an unpriced thread has no price per turn either.
  expect(document.querySelector('[data-testid=usage-thread-per-turn]')?.textContent).toBe('900 tokens');
  click('[data-testid=usage-metric-cost]');
  await settle();
  expect(document.querySelector('[data-testid=usage-thread-total]')?.textContent).toBe('No price');
  expect(document.querySelector('[data-testid=usage-thread-per-turn]')?.textContent).toBe('No price');
  expect(document.querySelector('[data-testid=usage-thread-chart-empty]')?.textContent).toBe('No price for echo: no public rate and no reported cost.');
  // A time today keeps its clock on one line.
  expect(document.querySelector('[data-testid=usage-thread-turns] tbody td .clock')).not.toBeNull();
  click('[data-testid=usage-thread-open]');
  expect(onopenthread).toHaveBeenCalledOnce();
  expect(owner.open).toHaveBeenCalledWith('echo-thread');
});

test('the Whip button shows the cracks per day, the most whipped conversation and model, and opens the conversation', async () => {
  setFeature('whip', true);
  const call = vi.fn(async (method: string, params: { edges: number[] }) => method === 'whips.stats' ? {
    edges: params.edges, buckets: params.edges.slice(1).map((_, index, all) => index === all.length - 1 ? 3 : index === 0 ? 5 : 0),
    total: 8, unattributed: 1, allTime: 21, lastAt: params.edges.at(-2)! + 5,
    threads: [
      { threadId: 'echo-thread', title: 'Lazy refactor', projectId: null, providerId: 'echo', model: 'echo-large', count: 6, lastAt: params.edges.at(-2)! + 5 },
      { threadId: 'gone-thread', title: 'Old chat', projectId: null, providerId: 'claude', model: null, count: 1, lastAt: params.edges[0]! + 5 }
    ],
    models: [{ providerId: 'echo', model: 'echo-large', count: 6 }, { providerId: 'claude', model: null, count: 1 }]
  } : history(params.edges, 'claude'));
  const owner = Object.assign(store(call) as object, { ...threadList([{ id: 'echo-thread' as never }]), open: vi.fn(async () => {}) }) as unknown as Store;
  mounted = mount(UsagePage, { target: document.body, props: { store: owner, onopenthread: vi.fn() } });
  await settle();
  click('[data-testid=usage-whips]');
  await settle();
  const text = (selector: string) => document.querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim();
  expect(call).toHaveBeenCalledWith('whips.stats', { edges: expect.any(Array) });
  expect(document.querySelector('[data-testid=usage-whips]')?.getAttribute('aria-pressed')).toBe('true');
  expect(document.querySelector('[data-testid=usage-metric-cost]')).toBeNull();
  expect([text('[data-testid=whip-total]'), text('[data-testid=whip-today]'), text('[data-testid=whip-streak]'), text('[data-testid=whip-all-time]')]).toEqual(['8', '3', '1 day', '21']);
  expect(text('[data-testid=whip-best]')).toMatch(/^5 /);
  expect(text('[data-testid=whip-threads] li.first .name')).toBe('Lazy refactor');
  expect(text('[data-testid=whip-models] li .name')).toBe('echo-large');
  expect(text('[data-testid=whip-unattributed]')).toBe('1 crack with no conversation open');
  // A conversation its machine no longer lists cannot be opened.
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=whip-threads] li button')];
  expect(rows.map(row => row.disabled)).toEqual([false, true]);
  rows[0]!.click();
  expect(owner.open).toHaveBeenCalledWith('echo-thread');
  click('[data-testid=usage-whips]');
  await settle();
  expect(document.querySelector('[data-testid=whip-stats]')).toBeNull();
  expect(document.querySelector('[data-testid=usage-total]')).not.toBeNull();
});

test('the Whip tally of one machine leaves out the machines the menu no longer reads', async () => {
  setFeature('whip', true);
  const machine = (id: string, count: number) => {
    const call = vi.fn(async (method: string, params: { edges: number[] }) => method === 'whips.stats'
      ? { edges: params.edges, buckets: params.edges.slice(1).map((_, index) => index === 0 ? count : 0), total: count, unattributed: count, threads: [], models: [], allTime: count, lastAt: null }
      : history(params.edges, 'echo'));
    return { id, label: id, store: Object.assign(Object.create({}), store(call), { connection: 'ready' }) as Store };
  };
  const here = machine('here', 3);
  const other = machine('other', 7);
  workspace.machines = [here, other];
  try {
    mounted = page({ store: here.store });
    await settle();
    click('[data-testid=usage-whips]');
    await settle();
    const total = () => document.querySelector('[data-testid=whip-total]')?.textContent;
    expect(total()).toBe('10');
    click('[data-testid=usage-machine-filter]');
    await settle();
    click('[data-testid=usage-machine-filter-menu] [data-value="here"]');
    await settle();
    expect(total()).toBe('3');
  } finally {
    workspace.machines = [];
  }
});
