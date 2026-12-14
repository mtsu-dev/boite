import { expect, test } from 'bun:test';
import { matchSpeed, tierOf } from '@boite/contracts';

const tiers = [{ id: 'priority', label: 'Fast' }, { id: 'ultrafast', label: 'Ultrafast' }];

test('a choice saved under the old id of a tier is on that tier, and no other id is guessed', () => {
  expect(tierOf(tiers, 'priority')).toBe('priority');
  expect(tierOf(tiers, 'fast')).toBe('priority');
  expect(tierOf(tiers, 'ultrafast')).toBe('ultrafast');
  // A model that still names the tier `fast` keeps it, and one without the tier offers nothing for it.
  expect(tierOf([{ id: 'fast', label: 'Fast' }, { id: 'priority', label: 'Priority' }], 'fast')).toBe('fast');
  expect(tierOf([{ id: 'ultrafast', label: 'Ultrafast' }], 'fast')).toBeNull();
  expect(tierOf(tiers, 'turbo')).toBeNull();
  expect(tierOf(tiers, null)).toBeNull();
  expect(tierOf(undefined, 'fast')).toBeNull();
});

test('a requested speed names its tier by the old id too, whatever the tier is labelled', () => {
  expect(matchSpeed([{ id: 'priority', label: 'Priority' }], 'fast')).toBe('priority');
  expect(matchSpeed([{ id: 'priority', label: 'Priority' }], ' FAST ')).toBe('priority');
  expect(matchSpeed([{ id: 'flex', label: 'Economy' }], 'fast')).toBeNull();
});
