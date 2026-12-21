import { expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode, type AgentProfile } from '@boite/contracts';
import { test } from '../../test/fake-client';
import { AgentsView } from '../../lib/agents.svelte';
import { bytes, count } from '../../lib/format';
import { RpcFailure } from '../../lib/rpc-error';
import { fill, strings } from '../../lib/strings';
import { workspace } from '../../lib/workspace.svelte';
import AgentMergeDialog from './AgentMergeDialog.svelte';

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const find = <T extends HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`);
const all = <T extends HTMLElement>(id: string) => [...document.querySelectorAll<T>(`[data-testid="${id}"]`)];
const row = (agentId: string) => document.querySelector<HTMLElement>(`[data-testid="merge-row"][data-agent-id="${agentId}"]`)!;
const box = (agentId: string) => row(agentId).querySelector<HTMLInputElement>('input[type="checkbox"]')!;
const selection = { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' } as AgentProfile['selection'];
const words = strings.agents.merge;

test('the merge screen checks the menu mochi, greys a built-in one with its reason, counts the machine\'s mochis, merges two and undoes it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const mochi = (name: string, domain: string) => client.call('agents.profile.save', { value: { name, domain, instructions: `Look after ${name}.`, avatar: '', selection, status: 'active' } });
  const ada = await mochi('Ada', 'Site, quotes');
  const bea = await mochi('Bea', 'Games');
  const cy = await mochi('Cy', 'Bills');
  const contacts = await client.call('agents.builtin.ensure', { kind: 'contacts' });
  await client.settled();
  await AgentsView.of(store).refresh();
  const onclose = vi.fn();
  const component = mount(AgentMergeDialog, { target: document.body, props: { store, agentId: ada.id, onclose } });
  try {
    await vi.waitFor(() => { flushSync(); expect(all('merge-row').length).toBeGreaterThanOrEqual(4); });
    const before = all('merge-row').length;
    // The menu mochi comes checked; with one checked nothing merges yet.
    expect(box(ada.id).checked).toBe(true);
    expect(box(bea.id).checked).toBe(false);
    expect(row(ada.id).textContent).toContain(fill(words.row, { domain: 'Site, quotes', size: '0' }));
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(true);
    expect(find('merge-tally')!.textContent!.trim()).toBe(words.pickTwo);
    expect(find('merge-plan')).toBeNull();
    // A built-in mochi is greyed, its box off, its cause written under its name, and no action: nothing makes it mergeable.
    expect(row(contacts.id).dataset.blocked).toBe('builtin');
    expect(box(contacts.id).disabled).toBe(true);
    expect(row(contacts.id).title).toBe(words.blocked.builtin);
    expect(row(contacts.id).querySelector('[data-testid="merge-cause"]')!.textContent).toBe(words.cause.builtin);
    expect(row(contacts.id).closest('li')!.querySelector('[data-testid="merge-fix"]')).toBeNull();
    // The name starts as the menu mochi's.
    expect(find<HTMLInputElement>('merge-name')!.value).toBe('Ada');

    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).not.toBeNull(); });
    expect(find('merge-tally')!.textContent!.trim()).toBe(fill(words.tally, { before: count(before), after: count(before - 1) }));
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false);
    expect(find('merge-plan')!.textContent).toContain(words.old);
    expect(find('merge-connectors')!.textContent).toBe(words.none);
    // Unchecking takes the plan away again, and checking brings it back.
    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).toBeNull(); });
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(true);
    box(bea.id).click();
    // The selection matches the previous plan, but the new check still has to finish.
    await vi.waitFor(() => { flushSync(); expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false); });
    // No name, no merge.
    const name = find<HTMLInputElement>('merge-name')!;
    name.value = '  ';
    name.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(true);
    name.value = 'Atelier';
    name.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    find<HTMLButtonElement>('merge-submit')!.click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-done-name')?.textContent).toBe('Atelier'); });
    expect(find('merge-done-name')!.nextElementSibling!.textContent).toBe(fill(words.follows, { count: count(2), names: 'Ada, Bea' }));
    expect(find('merge-tally')!.textContent!.replace(/\s+/g, ' ').trim()).toBe(`${fill(words.afterCount, { count: count(before - 1) })} ${fill(words.insteadOf, { count: count(before) })}`);
    const after = all('merge-after-row');
    expect(after).toHaveLength(before - 1);
    const merged = after.find(entry => entry.classList.contains('in'))!;
    expect(merged.textContent).toContain('Atelier');
    expect(after.map(entry => entry.dataset.agentId)).toEqual(expect.arrayContaining([cy.id, contacts.id]));
    expect(after.map(entry => entry.dataset.agentId)).not.toContain(ada.id);
    const statuses = async () => Object.fromEntries((await client.call('agents.snapshot', {})).profiles.map(profile => [profile.id, profile.status]));
    expect(await statuses()).toMatchObject({ [ada.id]: 'archived', [bea.id]: 'archived', [merged.dataset.agentId!]: 'active' });

    // Undo: once the merged mochi's first turn ends, the old ones come back, the merged one is archived, and the screen is as before the click.
    await vi.waitFor(() => { flushSync(); expect(find<HTMLButtonElement>('merge-undo')!.disabled).toBe(false); });
    expect(find('merge-undo-why')).toBeNull();
    find<HTMLButtonElement>('merge-undo')!.click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).not.toBeNull(); });
    expect(box(ada.id).checked && box(bea.id).checked).toBe(true);
    expect(await statuses()).toMatchObject({ [ada.id]: 'active', [bea.id]: 'active', [merged.dataset.agentId!]: 'archived' });
    expect(onclose).not.toHaveBeenCalled();
  } finally {
    await unmount(component);
    document.body.innerHTML = '';
  }
});

test('rules past what a mochi reads are a line of the plan, not a problem: each one\'s go to its domain\'s notebook, shared blocks kept once', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const mochi = (name: string) => client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'paused' } });
  const rules = async (agentId: string, instructions: string) => {
    const brain = await client.call('agents.brain.get', { agentId });
    await client.call('agents.brain.save', { agentId, expectedRevision: brain.revision, instructions, memory: brain.memory });
  };
  const ada = await mochi('Ada'), bea = await mochi('Bea'), cy = await mochi('Cy');
  await rules(ada.id, `## Sources\n\nCite sources. ${'a'.repeat(20_000)}`);
  await rules(bea.id, `Keep it short. ${'b'.repeat(20_000)}`);
  // Cy holds Ada's section word for word: kept once, under both names.
  await rules(cy.id, `## Sources\n\nCite sources. ${'a'.repeat(20_000)}`);
  await client.settled();
  const component = mount(AgentMergeDialog, { target: document.body, props: { store, agentId: ada.id, onclose: () => {} } });
  try {
    await vi.waitFor(() => { flushSync(); expect(row(bea.id)).not.toBeNull(); });
    expect(find('merge-rules')).toBeNull();
    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).not.toBeNull(); });
    const two = (await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: ada.id })).plan!;
    expect(two.rules).toMatchObject({ max: 32_000, shared: 0, split: true });
    expect(two.rules!.characters).toBeGreaterThan(40_000);
    const line = find('merge-rules')!;
    expect(line.querySelector('dt')!.textContent).toBe(words.rulesLabel);
    expect(line.querySelector('dd')!.textContent!.trim()).toBe(fill(words.rulesSplit, { count: count(two.rules!.characters), max: count(32_000) }));
    // Nothing in red: the merge may go.
    expect(find('merge-problems')).toBeNull();
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false);

    box(cy.id).click();
    const three = (await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id, cy.id], into: ada.id })).plan!;
    // The same characters but for the heading: Ada's section is shared with Cy instead of kept by Ada alone.
    expect(three.rules).toMatchObject({ characters: two.rules!.characters - ' kept (domain ada)'.length + ' and Cy shared'.length, shared: 1, split: true });
    await vi.waitFor(() => { flushSync(); expect(find('merge-rules')!.textContent).toContain(words.rulesSharedOne); });
    expect(find('merge-problems')).toBeNull();
  } finally {
    await unmount(component);
    document.body.innerHTML = '';
  }
});

test('old work folders that hold files are one line of the plan, with the routines whose command to check; nothing is copied and the map names each folder', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const mochi = (name: string) => client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'paused' } });
  const routine = (agentId: string, name: string, check: string | null) => client.call('agents.routine.save', {
    value: { agentId, name, prompt: `Do ${name}.`, schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, check, nextAt: null, lastTurnId: null, lastScheduledAt: null },
  });
  const ada = await mochi('Ada'), bea = await mochi('Bea'), cy = await mochi('Cy');
  await routine(bea.id, 'Watch', 'ls');
  await client.settled();
  const component = mount(AgentMergeDialog, { target: document.body, props: { store, agentId: ada.id, onclose: () => {} } });
  try {
    await vi.waitFor(() => { flushSync(); expect(row(bea.id)).not.toBeNull(); });
    // No folder holds a file: no line, even with a routine that runs a command.
    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).not.toBeNull(); });
    expect((await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: ada.id })).plan).toMatchObject({ checks: 1 });
    expect(find('merge-work')).toBeNull();
    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).toBeNull(); });

    // Ada's folder holds 1,851 files; Cy's 30,000, past what one look reads, so both counts are floors.
    client.seedWorkFolder(ada.id, { files: 1851, bytes: 470 * 1024 * 1024 });
    await routine(ada.id, 'Sunday', 'git status --short');
    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-work')).not.toBeNull(); });
    const two = (await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: ada.id })).plan!;
    expect(two).toMatchObject({ workFolders: { files: 1851, bytes: 470 * 1024 * 1024, more: false, mochis: 1 }, checks: 2 });
    const folder = strings.agents.workFolder;
    const line = find('merge-work')!;
    expect(line.querySelector('dt')!.textContent).toBe(words.workLabel);
    expect([...line.querySelectorAll('dd span')].map(span => span.textContent)).toEqual([
      fill(words.work, { files: fill(folder.filesMany, { count: '1,851' }), size: bytes(470 * 1024 * 1024), name: 'Ada' }), fill(words.checksMany, { count: '2' }),
    ]);
    client.seedWorkFolder(cy.id, { files: 30_000, bytes: 590 * 1024 * 1024 });
    box(cy.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-work')!.textContent).toContain(fill(folder.more, { count: '20,000' })); });
    const three = (await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id, cy.id], into: ada.id })).plan!;
    expect(three.workFolders).toMatchObject({ files: 20_000, more: true, mochis: 2 });
    expect(find('merge-work')!.textContent).toContain(fill(folder.atLeast, { size: bytes(three.workFolders!.bytes) }));
    box(cy.id).click();

    // The map names Ada's folder and the routines to check; Bea's folder held nothing, only her routine.
    const merged = await client.call('agents.merge', { agentIds: [ada.id, bea.id], into: ada.id, name: 'Duo' });
    const map = (await client.call('agents.brain.get', { agentId: merged.agentId })).memory;
    expect(map).toContain(`\n- Ada's work folder stays at ${client.core!.dataDir}/agent-workspaces/${ada.id}/agent-${ada.id}, and you work in a new one. Its routines that run a command: "Ada: Sunday"; check that each works from your work folder before its next run.\n`);
    expect(map).toContain('\n- Bea\'s routines that run a command: "Bea: Watch"; check that each works from your work folder before its next run.\n');
    // Nothing was copied: the merged mochi's folder holds nothing, and Ada's still holds hers.
    expect((await client.call('agents.move.preview', { agentId: merged.agentId })).left.workFolder).toBeUndefined();
    await client.call('agents.merge.undo', { agentId: merged.agentId });
    expect((await client.call('agents.move.preview', { agentId: ada.id })).left.workFolder).toMatchObject({ files: 1851, more: false });
  } finally {
    await unmount(component);
    document.body.innerHTML = '';
  }
});

test('the fake counts their rules as the core does: Boite\'s start, shared blocks and sections once, each one\'s own; one character past the cap splits them, not one before', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const mochi = (name: string) => client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'paused' } });
  const save = async (agentId: string, instructions: string) => {
    const brain = await client.call('agents.brain.get', { agentId });
    await client.call('agents.brain.save', { agentId, expectedRevision: brain.revision, instructions, memory: brain.memory });
  };
  const ada = await mochi('Ada'), bea = await mochi('Bea');
  // The texts and counts of the core's twin test (`agents-merge.test.ts` in packages/core).
  const house = '<!-- house -->\n## House\n\nAsk before deleting anything.\n<!-- /house -->';
  const rules = (name: string, fill: string, length: number) => `${house}\n\n## Sources\n\nCite them.\n\n## ${name}\n\n${fill.repeat(length)}\n`;
  await save(bea.id, rules('Bea', 'b', 15_000));
  for (const [length, characters, split] of [[16_675, 32_001, true], [16_674, 32_000, false]] as const) {
    await save(ada.id, rules('Ada', 'a', length));
    const plan = (await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: ada.id })).plan!;
    expect(plan.rules).toEqual({ characters, max: 32_000, shared: 2, split });
  }
});

test('a refused merge says why under the button and merges nothing', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const ada = await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const bea = await client.call('agents.profile.save', { value: { name: 'Bea', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  await client.settled();
  const component = mount(AgentMergeDialog, { target: document.body, props: { store, agentId: ada.id, onclose: () => {} } });
  try {
    await vi.waitFor(() => { flushSync(); expect(row(bea.id)).not.toBeNull(); });
    box(bea.id).click();
    await vi.waitFor(() => { flushSync(); expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false); });
    // Bea starts working between the preview and the click: the core refuses.
    const call = client.call.bind(client);
    vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => method === 'agents.merge'
      ? Promise.reject(new RpcFailure({ code: RpcErrorCode.Refused, message: 'agentIds: Bea cannot be merged now: it is at work; wait until its turn and those below it end' }))
      : call(method as never, params as never)) as typeof client.call);
    find<HTMLButtonElement>('merge-submit')!.click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-failure')?.textContent).toContain('Bea cannot be merged now'); });
    expect(find('merge-done-name')).toBeNull();
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false);
    const statuses = (await call('agents.snapshot', {})).profiles.filter(entry => entry.id === ada.id || entry.id === bea.id).map(entry => entry.status);
    expect(statuses).toEqual(['active', 'active']);
    await settle();
  } finally {
    vi.restoreAllMocks();
    await unmount(component);
    document.body.innerHTML = '';
  }
});

test('a greyed mochi says why under its name with the way out at its right; replies not read come first, and going to read one steps aside, reads and merges nothing, then checks again on return', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const byName = (name: string) => view.snapshot!.profiles.find(profile => profile.name === name)!;
  const [iris, nova, mira] = [byName('Iris'), byName('Nova'), byName('Mira')];
  const show = vi.spyOn(workspace, 'showAgents').mockImplementation(() => {});
  const call = client.call.bind(client);
  const methods: string[] = [];
  let holdSnapshot: (() => Promise<void>) | null = null;
  let previews = 0;
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    methods.push(method);
    if (method === 'agents.snapshot' && holdSnapshot) await holdSnapshot();
    const result = await call(method as never, params as never);
    if (method === 'agents.merge.preview') previews++;
    return result;
  }) as typeof client.call);
  const component = mount(AgentMergeDialog, { target: document.body, props: { store, agentId: mira.id, onclose: vi.fn() } });
  try {
    await vi.waitFor(() => { flushSync(); expect(row(iris.id)?.dataset.blocked).toBe('waiting'); });
    // Under each greyed name its cause, at its right what to do: answer the one that waits, open the one at work.
    expect(row(iris.id).querySelector('[data-testid="merge-cause"]')!.textContent).toBe(words.cause.waiting);
    const fixOf = (id: string) => row(id).closest('li')!.querySelector<HTMLButtonElement>('[data-testid="merge-fix"]')!;
    expect(fixOf(iris.id).textContent).toBe(words.fix.waiting);
    expect(row(nova.id).dataset.blocked).toBe('busy');
    expect(fixOf(nova.id).textContent).toBe(words.fix.busy);

    // Mira, checked, holds a reply not read: it is listed before the plan, a way to her conversation.
    const other = { id: all('merge-row').find(item => !item.dataset.blocked && item.dataset.agentId !== mira.id)!.dataset.agentId! };
    box(other.id).click();
    await vi.waitFor(() => { flushSync(); expect(find('merge-plan')).not.toBeNull(); });
    const unread = view.snapshot!.status.find(status => status.agentId === mira.id)!.unread;
    expect(unread).toBeGreaterThan(0);
    const link = () => document.querySelector<HTMLButtonElement>(`[data-testid="merge-unread-open"][data-agent-id="${mira.id}"]`);
    expect(find('merge-unread')!.textContent).toContain(words.unreadTitle);
    expect(link()!.textContent).toBe(fill(unread === 1 ? words.unreadOne : words.unreadMany, { name: 'Mira', count: count(unread) }));
    expect(find('merge-unread')!.compareDocumentPosition(find('merge-plan')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    // Reading steps the screen aside behind one Back button; nothing is read or merged meanwhile.
    const sent = methods.length;
    link()!.click();
    await settle();
    expect(show).toHaveBeenCalledWith(store, mira.id);
    expect(find('merge-dialog')).toBeNull();
    expect(find('merge-back')).not.toBeNull();
    expect(methods.slice(sent).filter(method => /read|merge(?!\.preview)/i.test(method))).toEqual([]);

    // The reply read meanwhile in that conversation: back, the screen asks again and the list follows.
    const thread = view.snapshot!.status.find(status => status.agentId === mira.id)!.threadId!;
    await call('threads.markRead', { threadId: thread });
    const asked = methods.filter(method => method === 'agents.merge.preview').length;
    find<HTMLButtonElement>('merge-back')!.click();
    flushSync();
    // The old plan cannot authorize a merge while the machine checks the selection again.
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(true);
    await vi.waitFor(() => { flushSync(); expect(find('merge-dialog')).not.toBeNull(); expect(link()).toBeNull(); });
    expect(methods.filter(method => method === 'agents.merge.preview').length).toBeGreaterThan(asked);
    await vi.waitFor(() => { flushSync(); expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false); });
    expect(box(other.id).checked).toBe(true);

    // Answer steps aside to the waiting mochi the same way.
    fixOf(iris.id).click();
    await settle();
    expect(show).toHaveBeenLastCalledWith(store, iris.id);
    // The preview can beat the unread counts back to the dialog.
    let release!: () => void;
    const pending = new Promise<void>(resolve => { release = resolve; });
    holdSnapshot = () => pending;
    const completed = previews;
    find<HTMLButtonElement>('merge-back')!.click();
    await vi.waitFor(() => expect(previews).toBeGreaterThan(completed));
    await settle();
    expect(find('merge-dialog')).not.toBeNull();
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(true);
    release();
    await vi.waitFor(() => { flushSync(); expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false); });
    // An unsuccessful refresh on window focus cannot authorize the merge either.
    const before = previews;
    holdSnapshot = () => Promise.reject(new Error('Cannot fetch unread replies'));
    window.dispatchEvent(new FocusEvent('focus'));
    await vi.waitFor(() => { flushSync(); expect(find('merge-failure')?.textContent).toContain('Cannot fetch unread replies'); });
    await vi.waitFor(() => expect(previews).toBeGreaterThan(before));
    expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(true);
    holdSnapshot = null;
    find<HTMLButtonElement>('merge-retry')!.click();
    await vi.waitFor(() => { flushSync(); expect(find<HTMLButtonElement>('merge-submit')!.disabled).toBe(false); });
    expect(find('merge-failure')).toBeNull();
    expect(methods.some(method => method === 'agents.merge')).toBe(false);
  } finally {
    vi.restoreAllMocks();
    await unmount(component);
  }
});

test('the fake core merges remote accesses as the core does: a shared name takes its old mochi\'s, more than four refuse, the undo gives them back', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  await client.call('settings.set', { remoteAccess: true });
  const mochi = (name: string) => client.call('agents.profile.save', { value: { name, domain: name, instructions: `Look after ${name}.`, avatar: '', selection, status: 'active' } });
  const ada = await mochi('Ada');
  const bea = await mochi('Bea');
  const add = (agentId: string, name: string) => client.call('agents.remote.save', { value: { agentId, name, enabled: true, notifyUrl: null, onReply: false } });
  const adaBot = (await add(ada.id, 'Bot')).access;
  const beaBot = (await add(bea.id, 'Bot')).access;
  const extra = [];
  for (const name of ['Two', 'Three', 'Four']) extra.push((await add(ada.id, name)).access);
  expect((await client.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: ada.id })).plan!.problems).toEqual([{ kind: 'remote', count: 5, max: 4 }]);
  await client.call('agents.remote.remove', { accessId: extra[2]!.id });
  const merged = await client.call('agents.merge', { agentIds: [ada.id, bea.id], into: ada.id, name: 'Duo' });
  const owned = async () => Object.fromEntries((await client.call('agents.snapshot', {})).remoteAccesses!.map(access => [access.id, [access.agentId, access.name]]));
  expect((await owned())[adaBot.id]).toEqual([merged.agentId, 'Bot']);
  expect((await owned())[beaBot.id]).toEqual([merged.agentId, 'Bot (Bea)']);
  await client.call('agents.merge.undo', { agentId: merged.agentId });
  expect((await owned())[beaBot.id]).toEqual([bea.id, 'Bot']);
});
