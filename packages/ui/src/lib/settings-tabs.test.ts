import { describe, expect, test } from 'vitest';
import { SETTINGS_FAMILIES, SETTINGS_TABS, desktopPage, familyOf, movedTo, navOf, phonePage, settingsDestination } from './settings-tabs';

describe('the settings families', () => {
  test('four families hold every page once, each page a peer inside its family', () => {
    const listed = SETTINGS_FAMILIES.flatMap((family) => [...family.pages]);
    expect(new Set(listed).size).toBe(listed.length);
    expect([...listed].sort()).toEqual(SETTINGS_TABS.filter((tab) => tab !== 'home').sort());
    expect(SETTINGS_FAMILIES.map((family) => family.id)).toEqual(['app', 'agents', 'connections', 'advanced']);
    expect(familyOf('keyboard')).toBe('app');
    expect(familyOf('voice')).toBe('app');
    expect(familyOf('plugins')).toBe('agents');
    expect(familyOf('usage')).toBe('agents');
    expect(familyOf('browser')).toBe('connections');
    expect(familyOf('diagnostics')).toBe('advanced');
    expect(familyOf('home')).toBeNull();
  });

  test('round 20: Voice, Usage and Plugins open as pages of their own, not as sections of an unrelated parent', () => {
    for (const tab of ['voice', 'usage', 'plugins', 'keyboard', 'limits', 'machines'] as const) expect(desktopPage(tab, true)).toBe(tab);
    // This build is a Dev one and lists an experiment, so it has the Experiments page; a Release has none (ExperimentsPage.test.ts).
    expect(desktopPage('experiments', true)).toBe('experiments');
    expect(desktopPage('voice', false)).toBe('voice');
    expect(phonePage('voice', null, true)).toBe('voice');
    expect(phonePage('voice', null, false)).toBe('voice');
    expect(phonePage('usage', null, true)).toBe('usage');
    expect(phonePage('experiments', null, true)).toBe('experiments');
    expect(phonePage('resources', null, false)).toBe('home');
    // A phone turns plugins on and off and sets them as the desktop does; a paired device has no such page.
    expect(phonePage('plugins', null, true)).toBe('plugins');
    expect(phonePage('plugins', null, false)).toBe('home');
  });

  test('Memory and processes and the task manager are pages of their own again, and a link to their old Diagnostics sections lands on them', () => {
    expect(desktopPage('resources', true)).toBe('resources');
    expect(desktopPage('task-manager', true)).toBe('task-manager');
    expect(phonePage('resources', null, true)).toBe('resources');
    expect(phonePage('resources', 'limits', true)).toBe('resources');
    expect(phonePage('task-manager', null, true)).toBe('task-manager');
    expect(phonePage('task-manager', null, false)).toBe('task-manager');
    // Memory and processes is the owner's; a paired device keeps the task manager.
    expect(desktopPage('resources', false)).toBe('home');
    expect(phonePage('resources', null, false)).toBe('home');
    // Routes from the merged layout: a Diagnostics section named after the page or one of its cards.
    expect(movedTo('diagnostics', 'task-manager')).toBe('task-manager');
    expect(movedTo('diagnostics', 'resources')).toBe('resources');
    expect(movedTo('diagnostics', 'limits')).toBe('resources');
    expect(movedTo('diagnostics', 'tasks')).toBe('resources');
    expect(movedTo('diagnostics', 'diagnostics-log')).toBeUndefined();
    expect(phonePage('diagnostics', 'task-manager', true)).toBe('task-manager');
    expect(phonePage('diagnostics', 'limits', true)).toBe('resources');
    expect(settingsDestination('resources', 'limits', { owner: true, phone: false })).toBe(true);
    expect(settingsDestination('resources', 'tasks', { owner: true, phone: true })).toBe(true);
    expect(settingsDestination('task-manager', null, { owner: false, phone: true })).toBe(true);
  });

  test('a card that moved opens on its new page from a link to the old one; on a phone, quiet sits on the conversations page and the keys and windows on the page of their task', () => {
    expect(movedTo('appearance', 'workspace')).toBe('general');
    expect(movedTo('resources', 'quiet')).toBe('general');
    expect(movedTo('resources', 'limits')).toBeUndefined();
    expect(movedTo('resources', null)).toBeUndefined();
    expect(phonePage('general', 'quiet', true)).toBe('conversations');
    expect(phonePage('general', 'quiet', false)).toBe('home');
    // General's odd cards live with their task, a project menu's old link included.
    expect(movedTo('general', 'secrets')).toBe('accounts');
    expect(movedTo('general', 'windows')).toBe('machines');
    expect(movedTo('general', 'window-exclusions')).toBe('machines');
    expect(phonePage('general', 'secrets', true)).toBe('accounts');
    expect(phonePage('general', 'windows', true)).toBe('machines');
    // Providers is the owner's: a paired phone's old link lands on Home.
    expect(phonePage('general', 'secrets', false)).toBe('home');
    expect(phonePage('advanced', 'auto-compact', true)).toBe('advanced');
  });

  test('the browser has its own entry: a link to its card under General or Providers opens it, a paired device lands on Home', () => {
    expect(movedTo('general', 'browser-profiles')).toBe('browser');
    expect(movedTo('accounts', 'browser-profiles')).toBe('browser');
    expect(desktopPage('browser', true)).toBe('browser');
    expect(desktopPage('browser', false)).toBe('home');
    expect(phonePage('general', 'browser-profiles', true)).toBe('browser');
    expect(phonePage('accounts', 'browser-profiles', true)).toBe('browser');
    expect(phonePage('browser', null, false)).toBe('home');
  });

  test('a page that is not merged opens itself', () => {
    for (const tab of ['keyboard', 'limits', 'machines'] as const) expect(desktopPage(tab, true)).toBe(tab);
    // Settings opens on Home, a tile per page, and a page this window may not open lands there too.
    expect(desktopPage('home', true)).toBe('home');
    expect(desktopPage('resources', false)).toBe('home');
  });

  test('the nav lists each family\'s pages as peers, in the phone\'s order', () => {
    expect(navOf('app', true)).toEqual(['general', 'keyboard', 'voice', 'appearance']);
    expect(navOf('agents', true)).toEqual(['accounts', 'plugins', 'mcp', 'brain', 'limits', 'usage']);
    expect(navOf('connections', true)).toEqual(['browser', 'machines']);
    expect(navOf('advanced', true)).toEqual(['advanced', 'resources', 'task-manager', 'experiments', 'diagnostics']);
    // A paired device: no Memory and processes or Diagnostics; Providers, Plugins and Instructions are the owner's.
    expect(navOf('advanced', false)).toEqual(['advanced', 'task-manager', 'experiments']);
    expect(navOf('connections', false)).toEqual(['machines']);
    for (const family of SETTINGS_FAMILIES) expect(navOf(family.id, true)).toEqual([...family.pages]);
    expect(navOf('agents', false)).toEqual(['limits', 'usage']);
    // Shortcuts are written by the owner alone: a paired device in a wide window lists no Keyboard page.
    expect(navOf('app', false)).toEqual(['general', 'voice', 'appearance']);
    expect(desktopPage('keyboard', false)).toBe('home');
  });
});
