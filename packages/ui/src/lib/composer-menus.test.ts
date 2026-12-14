import { expect, test } from 'vitest';
import { agentSlashItems, boiteSlashItems, ownSlashCommand, skillSlashItems, slashCompletion } from './composer-menus';

test('manual skill rows keep their descriptions and defer name collisions to driver commands', () => {
  const focus = { name: 'focus', description: 'Focus on one task.', hint: null };
  const native = { name: 'native', description: 'Native command.', hint: '<text>' };
  const rows = skillSlashItems([focus, focus, native], [native]);
  expect(rows).toEqual([{ id: 'skill:focus', kind: 'command', label: '/focus', description: 'Focus on one task.' }]);
  expect(slashCompletion(rows[0]!)).toBe('/focus ');
});

test('manual skill rows omit Boite prompt commands and names that cannot form a token', () => {
  const skills = ['goal', 'goal2', 'goal-reviewed', 'loop', 'btw', '', 'my skill', 'focus'].map(name => ({ name, description: null, hint: null }));
  expect(skillSlashItems(skills, []).map(row => row.label)).toEqual(['/focus']);
});

test('the reviewed goal row is named after what it does and writes /goal-reviewed', () => {
  const row = boiteSlashItems({}).find(item => item.label === '/goal-reviewed');
  expect(row && slashCompletion(row)).toBe('/goal-reviewed ');
  expect(boiteSlashItems({}).some(item => item.label === '/goal2')).toBe(false);
});

test('manual skill rows omit the chip commands the composer runs itself', () => {
  const skills = ['model', 'effort', 'mode', 'focus'].map(name => ({ name, description: null, hint: null }));
  expect(skillSlashItems(skills, [], ['model', 'effort', 'mode']).map(row => row.label)).toEqual(['/focus']);
});

test('/undo and /redo typed alone stay the composer\'s unless the agent has a command of that name', () => {
  expect(ownSlashCommand(' /redo ', 0, [])).toBe('redo');
  expect(ownSlashCommand('/undo', 0, [])).toBe('undo');
  expect(ownSlashCommand('/undo that', 0, [])).toBeNull();
  expect(ownSlashCommand('/redo', 1, [])).toBeNull();
  expect(ownSlashCommand('/undo', 0, agentSlashItems([{ name: 'undo', description: null }] as never))).toBeNull();
});
