import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { mergedInstructionsParts } from '@boite/contracts';
import { AgentsView } from '../../lib/agents.svelte';
import { FakeClient } from '../../lib/fake-client';
import { Store } from '../../lib/store.svelte';
import { fill, strings } from '../../lib/strings';
import AgentBrainEditor from './AgentBrainEditor.svelte';
import AgentEditor from './AgentEditor.svelte';

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const idle = async () => { await settle(); await new Promise(resolve => setTimeout(resolve, 10)); await settle(); };
let cleanup: (() => Promise<void>) | null = null;
afterEach(async () => { await cleanup?.(); cleanup = null; document.body.innerHTML = ''; });

const words = strings.agents.domains;
const one = <T extends Element = HTMLElement>(selector: string, root: ParentNode = document) => root.querySelector<T>(selector);
const all = (selector: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(selector)];
function type(field: HTMLInputElement | HTMLTextAreaElement, value: string) {
  field.value = value;
  field.dispatchEvent(new Event('input', { bubbles: true }));
}

/** A fake core with Ada and Bea, paused, and optionally merged into Duo; the editor opened on `open`'s settings. */
async function settings(options: { merge: boolean; notebook?: (names: string[]) => void }) {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' as const };
  const mochi = (name: string, instructions: string) => client.call('agents.profile.save', { value: { name, domain: `${name} work`, instructions, avatar: '', selection, status: 'paused' } });
  const ada = await mochi('Ada', 'Ship on Fridays.'), bea = await mochi('Bea', 'Keep the garden.');
  await client.call('agents.routine.save', { value: { agentId: ada.id, name: 'Weekly ship', prompt: 'Ship what is ready.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  let agentId = ada.id;
  if (options.merge) agentId = (await client.call('agents.merge', { agentIds: [ada.id, bea.id], into: bea.id, name: 'Duo' })).agentId;
  const view = new AgentsView(store);
  await view.refresh();
  const profile = () => view.snapshot!.profiles.find(entry => entry.id === agentId)!;
  const editor = mount(AgentEditor, { target: document.body, props: { view, record: profile(), embedded: true, ondone: () => {}, oncancel: () => {}, onnotebook: options.notebook } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  return { client, view, profile, agentId };
}

const card = (notebook: string) => one(`[data-testid="agent-domain-${notebook}"]`)!;
async function edit(notebook: string) {
  one<HTMLButtonElement>('[data-testid="agent-domain-edit"]', card(notebook))!.click();
  await idle();
}

test('a merged mochi shows a closed card per domain; Edit opens one at a time, Cancel closes it untouched', async () => {
  const opened: string[][] = [];
  const { profile } = await settings({ merge: true, notebook: names => opened.push(names) });
  const section = one('[data-testid="agent-domains"]')!;
  expect(section.textContent).toContain(words.heading);
  expect(section.textContent).toMatch(/2 domains, from the merge of /);
  const cards = all('.agent-domain', section);
  expect(cards.map(item => item.dataset.testid)).toEqual(['agent-domain-bea', 'agent-domain-ada']);
  expect(cards.map(item => item.dataset.open)).toEqual(['false', 'false']);
  // Closed: the face, the name, the mochi it was, its role and two chips.
  expect(one('.agent-domain-name', card('ada'))!.textContent).toBe('Ada');
  expect(one('.agent-domain-from', card('ada'))!.textContent).toBe(fill(words.formerly, { name: 'Ada' }));
  expect(one('.agent-domain-role', card('ada'))!.textContent).toBe('Ada work');
  expect(all('.agent-domain-chip', card('ada')).map(chip => chip.textContent)).toEqual([expect.stringMatching(/^memory \d/), '2 routines']);
  expect(all('.agent-domain-chip', card('bea')).map(chip => chip.textContent)).toEqual([expect.stringMatching(/^memory \d/), '1 routine']);
  expect(one('[data-testid="agent-domain-edit"]', card('ada'))!.getAttribute('aria-label')).toBe(fill(words.editLabel, { name: 'Ada' }));

  // Its role is a sentence for the whole mochi, and its instructions are the rules common to every domain.
  expect(profile().domain).toBe('Bea, Ada');
  expect(one('[data-testid="agent-editor"]')!.textContent).toContain(strings.agents.roleHint);
  const common = one<HTMLTextAreaElement>('[data-testid="agent-instructions"]')!;
  expect(common.closest('label')!.textContent).toContain(strings.agents.commonRules);
  expect(common.value).toBe('');
  const fold = one<HTMLDetailsElement>('[data-testid="agent-merge-text"]')!;
  expect(fold.open).toBe(false);
  expect(fold.querySelector('summary')!.textContent).toBe(strings.agents.mergeText);
  expect(fold.querySelector('pre')!.textContent).toBe(profile().instructions);

  await edit('ada');
  expect(card('ada').dataset.open).toBe('true');
  expect(document.activeElement).toBe(one('[data-testid="agent-domain-name"]', card('ada')));
  expect(one<HTMLInputElement>('[data-testid="agent-domain-name"]', card('ada'))!.value).toBe('Ada');
  expect(one<HTMLInputElement>('[data-testid="agent-domain-role"]', card('ada'))!.value).toBe('Ada work');
  expect(one<HTMLTextAreaElement>('[data-testid="agent-domain-instructions"]', card('ada'))!.value).toBe('Ship on Fridays.');
  expect(one('[data-testid="agent-domain-rules"]', card('ada'))).toBeNull();
  expect(card('ada').textContent).toContain(fill(words.notebook, { name: 'ada', size: '' }).trim());
  one<HTMLButtonElement>('[data-testid="agent-domain-notebook"]', card('ada'))!.click();
  expect(opened).toEqual([['ada']]);
  // Its routines, as the merge filed them (every new mochi has a morning brief), lead to their cards in the settings.
  const routine = all('[data-testid="agent-domain-routine"]', card('ada'));
  expect(routine.map(item => item.textContent)).toEqual(['Ada: Morning brief', 'Ada: Weekly ship']);
  expect(routine[1]!.getAttribute('aria-label')).toBe(fill(words.showRoutine, { name: 'Ada: Weekly ship' }));

  // Another Edit closes the first: one card open at a time.
  await edit('bea');
  expect(all('.agent-domain').map(item => item.dataset.open)).toEqual(['true', 'false']);
  type(one<HTMLInputElement>('[data-testid="agent-domain-name"]', card('bea'))!, 'Garden');
  one<HTMLButtonElement>('[data-testid="agent-domain-cancel"]', card('bea'))!.click();
  await idle();
  expect(all('.agent-domain').map(item => item.dataset.open)).toEqual(['false', 'false']);
  expect(one('.agent-domain-name', card('bea'))!.textContent).toBe('Bea');
});

test('a card saves its name, role and rules to the notebook alone; a stale card is refused with Reload, and a long one with its count', async () => {
  const { client, profile, agentId } = await settings({ merge: true });
  const revision = profile().revision;
  await edit('ada');
  type(one<HTMLInputElement>('[data-testid="agent-domain-name"]', card('ada'))!, 'Releases');
  type(one<HTMLInputElement>('[data-testid="agent-domain-role"]', card('ada'))!, 'Ships the app');
  type(one<HTMLTextAreaElement>('[data-testid="agent-domain-instructions"]', card('ada'))!, 'Ship on Fridays.\nNever on a holiday.');
  await idle();
  one<HTMLButtonElement>('[data-testid="agent-domain-save"]', card('ada'))!.click();
  await idle();
  expect(card('ada').dataset.open).toBe('false');
  expect(one('.agent-domain-name', card('ada'))!.textContent).toBe('Releases');
  expect(one('.agent-domain-from', card('ada'))!.textContent).toBe(fill(words.formerly, { name: 'Ada' }));
  const book = (await client.call('agents.notebook.get', { agentId, name: 'ada' })).text;
  expect(book).toContain('## Role\n\nShips the app\n\n## Instructions\n\nShip on Fridays.\nNever on a holiday.\n\n## Memory\n');
  // The cards' fields are no edit of the profile: nothing of it was saved.
  expect(profile().revision).toBe(revision);

  // The mochi notes in the notebook meanwhile: the card's save is refused, and Reload reads it again.
  await edit('bea');
  await client.call('agents.notebook.note', { agentId, name: 'bea', text: 'The gate code changed' });
  type(one<HTMLInputElement>('[data-testid="agent-domain-role"]', card('bea'))!, 'Grows things');
  one<HTMLButtonElement>('[data-testid="agent-domain-save"]', card('bea'))!.click();
  await idle();
  expect(one('[data-testid="agent-domain-refusal"]', card('bea'))!.textContent).toContain(words.refused.changed);
  expect((await client.call('agents.notebook.get', { agentId, name: 'bea' })).text).not.toContain('Grows things');
  one<HTMLButtonElement>('[data-testid="agent-domain-reload"]', card('bea'))!.click();
  await idle();
  expect(card('bea').dataset.open).toBe('true');
  expect(one('[data-testid="agent-domain-refusal"]', card('bea'))).toBeNull();
  expect(one<HTMLInputElement>('[data-testid="agent-domain-role"]', card('bea'))!.value).toBe('Bea work');

  // Past what its notebook holds: refused with the count.
  type(one<HTMLTextAreaElement>('[data-testid="agent-domain-instructions"]', card('bea'))!, 'x'.repeat(40_000));
  one<HTMLButtonElement>('[data-testid="agent-domain-save"]', card('bea'))!.click();
  await idle();
  const refusal = one('[data-testid="agent-domain-refusal"]', card('bea'))!.textContent!;
  // Its one part holds 32,000 characters less its heading line and the blank line under it.
  expect(refusal).toMatch(/^Too long: 40,\d{3} characters for the 31,977 its notebook holds\. Shorten a field\./);
  expect(32_000 - '# bea: domain of Bea'.length - 3).toBe(31_977);
  expect(one('[data-testid="agent-domain-reload"]', card('bea'))).toBeNull();

  // A line its notebook reads as a heading is caught before anything is sent.
  type(one<HTMLTextAreaElement>('[data-testid="agent-domain-instructions"]', card('bea'))!, 'Keep this\n## Memory\nand that');
  one<HTMLButtonElement>('[data-testid="agent-domain-save"]', card('bea'))!.click();
  await idle();
  expect(one('[data-testid="agent-domain-refusal"]', card('bea'))!.textContent!.trim()).toBe(fill(words.refused.clash, { heading: '## Memory' }));
  type(one<HTMLTextAreaElement>('[data-testid="agent-domain-instructions"]', card('bea'))!, 'Keep the garden, weekly.');
  one<HTMLButtonElement>('[data-testid="agent-domain-save"]', card('bea'))!.click();
  await idle();
  expect(card('bea').dataset.open).toBe('false');
});

test('the common rules save after Boite\'s start, which the mochi still reads whole', async () => {
  const { profile } = await settings({ merge: true });
  const start = profile().instructions;
  const common = one<HTMLTextAreaElement>('[data-testid="agent-instructions"]')!;
  type(common, 'Answer in French.');
  common.dispatchEvent(new Event('change', { bubbles: true }));
  await idle();
  expect(profile().instructions).toBe(`${start}\n\nAnswer in French.`);
  expect(mergedInstructionsParts(profile().instructions)?.own).toBe('Answer in French.');
  type(common, '');
  common.dispatchEvent(new Event('change', { bubbles: true }));
  await idle();
  expect(profile().instructions).toBe(start);
});

test('a mochi that is not merged has no domains, and its instructions keep the name they had in the New mochi form', async () => {
  const { profile } = await settings({ merge: false });
  expect(one('[data-testid="agent-domains"]')).toBeNull();
  expect(one('[data-testid="agent-merge-text"]')).toBeNull();
  const field = one<HTMLTextAreaElement>('[data-testid="agent-instructions"]')!;
  expect(field.closest('label')!.firstElementChild!.textContent).toBe(strings.agents.whatItDoes);
  expect(field.value).toBe(profile().instructions);
  expect(one('[data-testid="agent-editor"]')!.textContent).not.toContain(strings.agents.roleHint);
});


test('the brain lists the notebooks; one a card asked for opens with its text, the others stay closed', async () => {
  const { view, agentId } = await settings({ merge: true });
  // jsdom lays nothing out: the scroll that brings the notebook into view is recorded instead.
  const scrolled: Element[] = [];
  const scroll = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = function (this: Element) { scrolled.push(this); };
  const target = document.body.appendChild(document.createElement('div'));
  const brain = mount(AgentBrainEditor, { target, props: { view, agentId, notebooks: true, focus: ['ada'] } });
  const settingsGone = cleanup;
  cleanup = async () => { Element.prototype.scrollIntoView = scroll; await unmount(brain); await settingsGone?.(); };
  await idle();
  const shelf = one('[data-testid="agent-notebooks"]')!;
  expect(shelf.querySelector('h2')!.textContent).toBe(strings.agents.notebooks);
  const books = all('details[data-notebook]', shelf) as HTMLDetailsElement[];
  expect(books.map(book => [book.dataset.notebook, book.open])).toEqual([['ada', true], ['bea', false]]);
  expect(one('[data-testid="agent-notebook-text"]', books[0])!.textContent).toMatch(/^# ada: domain of Ada\n\nAda was merged into Duo[^\n]*\n[\s\S]*\n## Role\n\nAda work\n/);
  expect(one('[data-testid="agent-notebook-text"]', books[1])).toBeNull();
  expect(scrolled).toEqual([books[0]]);
  expect(books[0]!.classList.contains('settings-flash')).toBe(true);
});