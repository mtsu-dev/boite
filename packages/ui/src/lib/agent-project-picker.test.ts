import { expect, test } from 'vitest';
import { checkShown, clearShown, filterMachines, projectLabel, type PickerMachine } from './agent-project-picker';

test('a project without a name reads the last part of its path, else the path, else its id', () => {
  expect(projectLabel({ id: 'p', name: 'Site', path: '/srv/site' })).toBe('Site');
  expect(projectLabel({ id: 'p', name: '  ', path: '/srv/data/' })).toBe('data');
  expect(projectLabel({ id: 'p', name: '', path: '/' })).toBe('/');
  expect(projectLabel({ id: 'p', name: '', path: 'D:\\' })).toBe('D:');
  expect(projectLabel({ id: 'core-b/p-1', name: '' })).toBe('core-b/p-1');
});

test("the filter keeps the machines with a match, by name or path, case and accents aside; an offline machine keeps its line", () => {
  const machines: PickerMachine[] = [
    { id: 'local', name: 'Desk', reason: null, projects: [{ id: 'a', name: 'Éditions', path: '/home/u/editions' }, { id: 'b', name: 'Site', path: '/srv/web' }] },
    { id: 'core-b', name: 'Server', reason: null, projects: [{ id: 'core-b/c', name: 'Backups', path: '/data/backups' }] },
    { id: 'core-c', name: 'Laptop', reason: 'Offline', projects: [{ id: 'core-c/d', name: 'Notes' }] },
  ];
  expect(filterMachines(machines, '').map(machine => machine.shown.length)).toEqual([2, 1, 1]);
  const edit = filterMachines(machines, 'edit');
  expect(edit.map(machine => [machine.id, machine.shown.map(project => project.id)])).toEqual([['local', ['a']], ['core-c', []]]);
  expect(filterMachines(machines, 'srv WEB').map(machine => machine.id)).toEqual(['local', 'core-c']);
});

test('Select all checks the boxes shown that may change, None clears the ones shown, the hidden ones stay as they were', () => {
  const shown = [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }];
  expect(checkShown(['z'], { reason: null }, shown)).toEqual(['z', 'a', 'b']);
  // A machine that cannot take projects now adds none; it may still clear what is checked.
  expect(checkShown(['a'], { reason: 'Offline' }, shown)).toEqual(['a']);
  expect(clearShown(['z', 'a', 'b'], shown)).toEqual(['z']);
});
