import { expect, test } from 'vitest';
import { DEFAULT_FILTER, countIncidents, incidentActions, incidentTags, insertMention, matchesFilter, mentionChoices, mentionQueryAt, parseTags, sortIncidents, splitMentions, type Incident } from './incidents';

const owner = { kind: 'owner' as const, label: 'Owner' };
const agent = { kind: 'agent' as const, label: 'Test agent', threadId: 't-1' };

function incident(id: number, patch: Partial<Incident> = {}): Incident {
  return {
    id, projectId: 'p-a' as Incident['projectId'], threadId: 't-1' as Incident['threadId'], title: `Incident ${id}`, body: '', status: 'open', priority: 'P2', tags: [],
    machine: 'test-machine', reporter: agent, assignee: null, resolution: null, reports: 1, createdAt: id, updatedAt: id, resolvedAt: null, history: [], ...patch
  };
}

test('the default list hides resolved incidents and counts both sides', () => {
  const list = [incident(1), incident(2, { status: 'in_progress', priority: 'P0' }), incident(3, { status: 'resolved', resolution: { text: 'fixed it', by: owner, at: 9 }, resolvedAt: 9 })];
  expect(list.filter((one) => matchesFilter(one, DEFAULT_FILTER)).map((one) => one.id)).toEqual([1, 2]);
  expect(countIncidents(list, DEFAULT_FILTER)).toEqual({ active: 2, resolved: 1, inProgress: 1, urgent: 1 });
});

test('search reads words, numbers and priorities', () => {
  const one = incident(42, { title: 'Disk full on build', tags: ['disk'], priority: 'P1' });
  expect(matchesFilter(one, { ...DEFAULT_FILTER, query: 'disk build' })).toBe(true);
  expect(matchesFilter(one, { ...DEFAULT_FILTER, query: '!42' })).toBe(true);
  expect(matchesFilter(one, { ...DEFAULT_FILTER, query: '#42' })).toBe(true);
  expect(matchesFilter(one, { ...DEFAULT_FILTER, query: 'p1' })).toBe(true);
  expect(matchesFilter(one, { ...DEFAULT_FILTER, query: 'p0' })).toBe(false);
  expect(matchesFilter(one, { ...DEFAULT_FILTER, reporter: 'owner' })).toBe(false);
});

test('the most urgent active incident comes first, resolved ones last', () => {
  const list = [incident(1, { priority: 'P3' }), incident(2, { status: 'resolved', priority: 'P0' }), incident(3, { priority: 'P0' }), incident(4, { priority: 'P0' })];
  expect(sortIncidents(list).map((one) => one.id)).toEqual([4, 3, 1, 2]);
});

test('tags are cleaned, deduplicated and ranked by use', () => {
  expect(parseTags('#Disk, build  disk ../etc v1.2')).toEqual(['disk', 'build', 'v1.2']);
  expect(incidentTags([incident(1, { tags: ['a', 'b'] }), incident(2, { tags: ['b'] })])).toEqual(['b', 'a']);
});

test('an incident offers claim and resolve while open, resolve in progress, reopen once resolved', () => {
  expect(incidentActions(incident(1))).toEqual(['claim', 'resolve']);
  expect(incidentActions(incident(1, { status: 'in_progress' }))).toEqual(['release', 'resolve']);
  expect(incidentActions(incident(1, { status: 'resolved' }))).toEqual(['reopen']);
});

test('the composer finds the ! word under the caret, never inside a word', () => {
  expect(mentionQueryAt('see !12', 7)).toEqual({ start: 4, query: '12' });
  expect(mentionQueryAt('!', 1)).toEqual({ start: 0, query: '' });
  expect(mentionQueryAt('wow!12', 6)).toBeNull();
  expect(mentionQueryAt('!0', 2)).toBeNull();
  expect(mentionQueryAt('!123456789', 10)).toEqual({ start: 0, query: '123456789' });
  expect(insertMention('see !1 now', 4, 6, 123)).toEqual({ text: 'see !123 now', caret: 9 });
});

test('mention choices and links never show another project', () => {
  const mine = incident(7);
  const theirs = incident(8, { projectId: 'p-b' as Incident['projectId'] });
  expect(mentionChoices([mine, theirs], 'p-a', '').map((one) => one.id)).toEqual([7]);
  expect(mentionChoices([mine, theirs], 'p-a', '8')).toEqual([]);
  expect(mentionChoices([mine, theirs], null, '')).toEqual([]);
  const parts = splitMentions('see !7 and !8, not a!7', [mine, theirs], 'p-a');
  expect(parts.filter((part) => 'incident' in part).map((part) => part.text)).toEqual(['!7']);
  expect(parts.map((part) => part.text).join('')).toBe('see !7 and !8, not a!7');
});
