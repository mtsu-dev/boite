import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { DEFAULT_BROWSER_PROFILE, PRIVATE_BROWSER_PROFILE, type Settings } from '@boite/contracts';
import { phoneWidth } from '../test/phone-width';
import { offerSurface } from './panel-offer';
import { browserBridge } from './browser-bridge';
import { browserProfiles } from './browser-profiles.svelte';
import { work } from './work-prefs.svelte';
import { PANEL_DEFAULT, PANEL_MIN, PANEL_STORAGE_KEY, PANEL_VERSION, PANEL_WIDTH_KEY, RightPanelStore, clampPanel, panelOverChat, panelSibling } from './right-panel.svelte';
import { tourDrawn } from './onboarding.svelte';
import { ZOOM_DEFAULT } from './zoom';
import { label, tooltip } from './surface-labels';

function panel(threadId = 't-1') {
  const root = new RightPanelStore();
  return { root, bound: root.for(threadId) };
}

describe('the right panel', () => {
  afterEach(() => vi.unstubAllGlobals());
  beforeEach(() => {
    window.localStorage.clear();
  });

  test('forgetting a thread releases its facade even without a saved layout', () => {
    const { root, bound } = panel();
    root.forget('t-1');
    expect(root.for('t-1')).not.toBe(bound);
  });

  test('releasing a machine forgets its facades and keeps its saved layouts', () => {
    const key = JSON.stringify(['remote', 't-1']);
    const { root, bound } = panel(key);
    const local = root.for('t-1');
    bound.showSurface({ kind: 'tasks' });
    root.releaseMachine('remote');
    expect(root.for(key)).not.toBe(bound);
    expect(root.for(key).active?.kind).toBe('tasks');
    expect(root.for('t-1')).toBe(local);
  });

  test('a workflow run opens in the subagents tab, which follows the run it was last pointed at across a reload', () => {
    const { bound } = panel();

    bound.showSurface({ kind: 'workflow', runId: 'wfr_1' });
    bound.openWorkflow('wfr_2');
    bound.openWorkflow();

    expect(bound.surfaces).toHaveLength(1);
    expect(bound.active).toMatchObject({ kind: 'agents', runId: 'wfr_2' });
    expect(new RightPanelStore().for('t-1').active).toMatchObject({ kind: 'agents', runId: 'wfr_2' });
  });

  test('a messages tab stored before discussions comes back on the list, without its letter', () => {
    window.localStorage.setItem(PANEL_STORAGE_KEY, JSON.stringify({ version: PANEL_VERSION, threads: { 't-1': { isOpen: true, activeSurfaceId: 'messages', surfaces: [{ id: 'messages', kind: 'messages', mailDirection: 'incoming', letterId: 'old-letter' }] } } }));

    const active = new RightPanelStore().for('t-1').active!;

    expect([active.kind, active.peer, active.letterId]).toEqual(['messages', undefined, undefined]);
  });

  test('a layout stored with a workflow tab of its own comes back as the subagents tab', () => {
    window.localStorage.setItem(PANEL_STORAGE_KEY, JSON.stringify({ version: PANEL_VERSION, threads: { 't-1': { isOpen: true, activeSurfaceId: 'workflow', surfaces: [{ id: 'agents', kind: 'agents' }, { id: 'workflow', kind: 'workflow', runId: 'wfr_1' }, { id: 'trace', kind: 'trace' }] } } }));

    const bound = new RightPanelStore().for('t-1');

    expect(bound.surfaces.map((surface) => surface.kind)).toEqual(['agents', 'trace']);
    expect(bound.active?.kind).toBe('agents');
  });

  test('a salon tab stored while it was a debate\'s comes back on that debate, as the one council tab', () => {
    window.localStorage.setItem(PANEL_STORAGE_KEY, JSON.stringify({ version: PANEL_VERSION, threads: { 't-1': { isOpen: true, activeSurfaceId: 'debate', surfaces: [{ id: 'trace', kind: 'trace' }, { id: 'debate', kind: 'debate', debateId: 'dbt_1' }] } } }));

    const bound = new RightPanelStore().for('t-1');

    expect(bound.active).toMatchObject({ id: 'council', kind: 'council', councilId: 'dbt_1' });
    bound.openCouncil('cnl_2', 'Review the cache plan');
    expect(bound.surfaces.filter((surface) => surface.kind === 'council')).toHaveLength(1);
    expect(bound.active).toMatchObject({ kind: 'council', councilId: 'cnl_2' });
    // The one tab names the council it now shows, so a second council's salon does not pass for the first.
    expect(label(bound.active!)).toBe('Review the cache plan');
    expect(tooltip(bound.active!)).toBe('Council · Review the cache plan');
    bound.openCouncil('cnl_3', 'Pick the queue');
    expect(tooltip(bound.active!)).toBe('Council · Pick the queue');
  });

  test('a plugin tab is one tab per plugin tab, keeps its title across a reload, and a stored one that names no tab is dropped', () => {
    const { bound } = panel();

    bound.openPluginTab('hello/recent', 'Recent');
    bound.open('trace');
    bound.openPluginTab('hello/recent', 'Recent threads');
    bound.openPluginTab('other/main', 'Other');

    expect(bound.surfaces.map((surface) => surface.id)).toEqual(['plugin:hello/recent', 'trace', 'plugin:other/main']);
    expect(new RightPanelStore().for('t-1').surfaces[0]).toEqual({ id: 'plugin:hello/recent', kind: 'plugin', tab: 'hello/recent', title: 'Recent threads' });

    window.localStorage.setItem(PANEL_STORAGE_KEY, JSON.stringify({ version: PANEL_VERSION, threads: { 't-1': { isOpen: true, activeSurfaceId: 'plugin:x/y', surfaces: [{ id: 'plugin:x/y', kind: 'plugin' }, { id: 'plugin:a/b', kind: 'plugin', tab: 'c/d' }, { id: 'plugin:e/f', kind: 'plugin', tab: 'e/f' }] } } }));
    expect(new RightPanelStore().for('t-1').surfaces.map((surface) => surface.id)).toEqual(['plugin:e/f']);
  });

  test('opens the panel on the surface it just made', () => {
    const { bound } = panel();

    expect(bound.isOpen).toBe(false);
    const trace = bound.open('trace');

    expect(trace.id).toBe('trace');
    expect(bound.isOpen).toBe(true);
    expect(bound.activeSurfaceId).toBe('trace');
    expect(bound.surfaces).toHaveLength(1);
  });

  test('an empty panel set to open on Changes opens Files outside a repository', () => {
    work.setPanel('changes');
    try {
      const { bound } = panel();
      bound.toggle(false);
      expect(bound.surfaces.map((surface) => surface.kind)).toEqual(['files']);
      const other = panel('t-2').bound;
      other.toggle();
      expect(other.surfaces.map((surface) => surface.kind)).toEqual(['changes']);
    } finally { work.load(); }
  });

  test('trace is a singleton, HTTP browser tabs get distinct native-compatible ids', () => {
    vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) });
    const { bound } = panel();

    bound.open('trace');
    bound.open('trace');
    const first = bound.open('browser');
    const second = bound.open('browser');

    expect(bound.surfaces.map((surface) => surface.kind)).toEqual(['trace', 'browser', 'browser']);
    expect(first.id).not.toBe(second.id);
    expect(first.id).toMatch(/^browser:[a-f0-9]{32}$/);
    expect(second.id).toMatch(/^browser:[a-f0-9]{32}$/);
  });

  test('discussion rows reuse one messages tab and retain the open discussion and letter after reload', () => {
    const { bound } = panel();
    bound.openMessages('here/t-deploy', 'incoming-first');
    bound.open('files');
    bound.openMessages('core-build/t-bench', 'outgoing-next');
    expect(bound.surfaces.map(surface => surface.kind)).toEqual(['messages', 'files']);
    expect(bound.active).toMatchObject({ kind: 'messages', peer: 'core-build/t-bench', letterId: 'outgoing-next' });
    expect(new RightPanelStore().for('t-1').active).toMatchObject({ kind: 'messages', peer: 'core-build/t-bench', letterId: 'outgoing-next' });
    // The list of discussions: no discussion, no letter.
    bound.openMessages();
    expect(bound.active).toMatchObject({ kind: 'messages', peer: undefined, letterId: undefined });
    const reloaded = new RightPanelStore().for('t-1').active!;
    expect([reloaded.kind, reloaded.peer, reloaded.letterId]).toEqual(['messages', undefined, undefined]);
    bound.close('messages');
    expect(bound.active?.kind).toBe('files');
    expect(bound.surfaces.some(surface => surface.kind === 'messages')).toBe(false);
  });

  test('closing the active surface activates the one on its left', () => {
    const { bound } = panel();

    const trace = bound.open('trace');
    const left = bound.open('browser');
    const right = bound.open('browser');
    expect(bound.activeSurfaceId).toBe(right.id);

    bound.close(right.id);
    expect(bound.activeSurfaceId).toBe(left.id);

    bound.close(left.id);
    expect(bound.activeSurfaceId).toBe(trace.id);
    expect(bound.isOpen).toBe(true);
  });

  test('closing the last surface closes the panel', () => {
    const { bound } = panel();

    const trace = bound.open('trace');
    bound.close(trace.id);

    expect(bound.surfaces).toHaveLength(0);
    expect(bound.activeSurfaceId).toBe(null);
    expect(bound.isOpen).toBe(false);
  });

  test('close to the right keeps the tab it was asked on and what came before', () => {
    const { bound } = panel();

    const trace = bound.open('trace');
    const middle = bound.open('browser');
    const last = bound.open('browser');

    bound.closeToRight(middle.id);

    expect(bound.surfaces.map((surface) => surface.id)).toEqual([trace.id, middle.id]);
    // The active one was cut, so the tab the menu opened on takes over.
    expect(bound.activeSurfaceId).toBe(middle.id);
    expect(bound.surfaces.some((surface) => surface.id === last.id)).toBe(false);

    bound.closeOthers(trace.id);
    expect(bound.surfaces.map((surface) => surface.id)).toEqual([trace.id]);
    expect(bound.activeSurfaceId).toBe(trace.id);

    bound.closeAll();
    expect(bound.surfaces).toHaveLength(0);
    expect(bound.isOpen).toBe(false);
  });

  test('the trace button opens the panel, then shuts it', () => {
    const { bound } = panel();

    bound.toggleTrace();
    expect(bound.isOpen).toBe(true);
    expect(bound.active?.kind).toBe('trace');

    bound.toggleTrace();
    expect(bound.isOpen).toBe(false);
    // The surfaces stay: reopening comes back to the same strip.
    expect(bound.surfaces).toHaveLength(1);

    bound.toggleTrace();
    expect(bound.isOpen).toBe(true);

    const browser = bound.open('browser');
    bound.toggleTrace();
    expect(bound.isOpen).toBe(true);
    expect(bound.active?.kind).toBe('trace');
    expect(bound.surfaces.some((surface) => surface.id === browser.id)).toBe(true);
  });

  test('changes, files and tasks each get one tab, a file one per path', () => {
    const { bound } = panel();

    bound.openChanges();
    bound.openChanges('src/app.ts');
    bound.openFiles();
    bound.openTasks();
    bound.openTasks();

    expect(bound.surfaces.map((surface) => surface.id)).toEqual(['changes', 'files', 'tasks']);
    // The row a second call named rides the tab that was already there.
    expect(bound.surfaces[0]?.path).toBe('src/app.ts');

    const first = bound.openFile('src/main.ts', 12);
    const other = bound.openFile('docs/panel.md');
    expect(first.id).toBe('file:src/main.ts');
    expect(bound.surfaces).toHaveLength(5);

    // The same path again is the same tab, moved to the line that was asked for.
    const again = bound.openFile('src/main.ts', 40);
    expect(again.id).toBe(first.id);
    expect(bound.surfaces).toHaveLength(5);
    expect(bound.activeSurfaceId).toBe(first.id);
    expect(bound.surfaces.find((surface) => surface.id === first.id)?.line).toBe(40);
    expect(other.line).toBe(undefined);
  });

  test('a kind key opens its surface, and shuts the panel when it is the one showing', () => {
    const { bound } = panel();

    bound.toggleKind('changes');
    expect(bound.isOpen).toBe(true);
    expect(bound.active?.kind).toBe('changes');

    bound.toggleKind('changes');
    expect(bound.isOpen).toBe(false);
    expect(bound.surfaces).toHaveLength(1);

    bound.toggleKind('tasks');
    expect(bound.active?.kind).toBe('tasks');
    // The changes tab is still there, so the key brings it forward rather than shutting.
    bound.toggleKind('changes');
    expect(bound.isOpen).toBe(true);
    expect(bound.active?.kind).toBe('changes');
    expect(bound.surfaces).toHaveLength(2);
  });

  test('on a phone what an agent shows stays under a message being written, and opens with the panel', () => {
    const { root, bound } = panel();
    const box = document.createElement('textarea');
    document.body.append(box);
    const restore = phoneWidth();
    try {
      box.focus();
      box.value = 'half a message';
      offerSurface(bound, () => bound.showSurface({ kind: 'trace' }));
      expect(bound.isOpen).toBe(false);
      expect(bound.asked.map((surface) => surface.kind)).toEqual(['trace']);
      bound.toggle();
      expect(bound.active?.kind).toBe('trace');
      bound.hide();
      // Nothing is being written in an empty box.
      box.value = '';
      offerSurface(bound, () => bound.showSurface({ kind: 'tasks' }));
      expect(bound.isOpen).toBe(true);
      expect(root.for('t-1').active?.kind).toBe('tasks');
    } finally { restore(); box.remove(); }
  });

  test('a tab that waits shows the last thing asked of it, by the agent or by the person', () => {
    const { root, bound } = panel();
    const later = (show: () => void) => bound.offer(show, true);
    const shown = () => { bound.look(bound.activeSurfaceId!); return [bound.active?.path, bound.active?.line, bound.asked.length]; };
    bound.openFile('src/app.ts', 7);
    later(() => bound.openFile('README.md', 10));
    bound.openFile('README.md', 42);
    expect(shown()).toEqual(['README.md', 42, 0]);
    // The open file itself, asked for at another line, then at a third by the person.
    later(() => bound.openFile('README.md', 10));
    bound.openFile('README.md', 5);
    expect(shown()).toEqual(['README.md', 5, 0]);
    // A link that names no line shows the one that waited.
    later(() => bound.openFile('README.md', 10));
    bound.openFile('README.md');
    expect(shown()).toEqual(['README.md', 10, 0]);
    bound.openChanges('c.ts');
    later(() => bound.openChanges('a.ts'));
    bound.openChanges('b.ts');
    expect(shown()).toEqual(['b.ts', undefined, 0]);
    // A conversation that leaves takes what waited with it.
    later(() => bound.openChanges('a.ts'));
    root.forget('t-1');
    root.for('t-1').openChanges('d.ts');
    expect(root.for('t-1').asked).toEqual([]);
  });

  test('a window made wider than a phone, its list still marked over the chat, covers no message', () => {
    const { bound } = panel();
    const box = document.createElement('textarea'), body = document.createElement('div');
    body.className = 'mobile-covered';
    document.body.append(box, body);
    try {
      box.focus();
      box.value = 'half a message';
      offerSurface(bound, () => bound.showSurface({ kind: 'trace' }));
      expect(bound.active?.kind).toBe('trace');
      expect(bound.asked).toEqual([]);
      expect(bound.isOpen).toBe(true);
    } finally { box.remove(); body.remove(); }
  });

  test('what the core asks for lands on the surface that answers it', () => {
    const { bound } = panel();

    bound.showSurface({ kind: 'trace' });
    expect(bound.active?.kind).toBe('trace');

    bound.showSurface({ kind: 'tasks' });
    expect(bound.active?.kind).toBe('tasks');

    bound.showSurface({ kind: 'diff', path: 'src/app.ts' });
    expect(bound.active?.kind).toBe('changes');
    expect(bound.active?.path).toBe('src/app.ts');

    bound.showSurface({ kind: 'files', path: 'src' });
    expect(bound.active?.kind).toBe('files');
    expect(bound.active?.path).toBe('src');

    bound.showSurface({ kind: 'file', path: 'src/main.ts', line: 3 });
    expect(bound.active?.kind).toBe('file');
    expect(bound.active?.line).toBe(3);

    bound.showSurface({ kind: 'browser', url: 'https://example.test/' });
    expect(bound.active?.kind).toBe('browser');
    expect(bound.active?.url).toBe('https://example.test/');

    expect(bound.isOpen).toBe(true);
  });

  test('a layout stored before the other kinds existed still reads, and a new one too', () => {
    // Exactly what version 1 wrote when trace and browser were the only kinds.
    window.localStorage.setItem(
      PANEL_STORAGE_KEY,
      JSON.stringify({
        version: 1,
        threads: {
          't-1': {
            isOpen: true,
            activeSurfaceId: 'trace',
            surfaces: [
              { id: 'trace', kind: 'trace' },
              { id: 'browser:one', kind: 'browser', title: 'Boite', url: 'https://example.test/' }
            ]
          },
          't-2': {
            isOpen: true,
            activeSurfaceId: 'file:src/main.ts',
            surfaces: [
              { id: 'changes', kind: 'changes', path: 'src/app.ts' },
              { id: 'files', kind: 'files' },
              { id: 'tasks', kind: 'tasks' },
              { id: 'file:src/main.ts', kind: 'file', path: 'src/main.ts', line: 12 },
              { id: 'file:nothing', kind: 'file' },
              { id: 'ghost', kind: 'terminal' }
            ]
          }
        }
      })
    );

    const root = new RightPanelStore();
    const old = root.for('t-1');
    expect(old.surfaces.map((surface) => surface.kind)).toEqual(['trace', 'browser']);
    expect(old.activeSurfaceId).toBe('trace');
    expect(old.surfaces[1]?.url).toBe('https://example.test/');

    const fresh = root.for('t-2');
    // The kind nobody knows and the file tab with no path are both dropped.
    expect(fresh.surfaces.map((surface) => surface.id)).toEqual([
      'changes',
      'files',
      'tasks',
      'file:src/main.ts'
    ]);
    expect(fresh.surfaces[0]?.path).toBe('src/app.ts');
    expect(fresh.surfaces[3]?.line).toBe(12);
    expect(fresh.activeSurfaceId).toBe('file:src/main.ts');
  });

  test('a panel comes back from localStorage, thread by thread', () => {
    const first = panel('t-1');
    first.bound.open('trace');
    const browser = first.bound.open('browser');
    first.bound.update(browser.id, { title: 'Boite', url: 'https://example.test/' });
    first.root.for('t-2').open('browser');

    const again = new RightPanelStore();
    const back = again.for('t-1');

    expect(back.isOpen).toBe(true);
    expect(back.activeSurfaceId).toBe(browser.id);
    expect(back.surfaces.map((surface) => surface.kind)).toEqual(['trace', 'browser']);
    expect(back.surfaces[1]?.title).toBe('Boite');
    expect(back.surfaces[1]?.url).toBe('https://example.test/');
    expect(again.for('t-2').surfaces).toHaveLength(1);
    expect(again.for('t-3').surfaces).toHaveLength(0);
  });

  test('opening a conversation never opens its panel, on any width, until it is asked for', () => {
    vi.stubGlobal('matchMedia', (media: string) => ({ media, matches: true }));
    const root = new RightPanelStore();

    expect([root.for('t-1').isOpen, root.for('t-1').active]).toEqual([false, null]);
    root.for('t-1').toggle();
    expect(root.for('t-1').isOpen).toBe(true);
    root.for('t-2').open('agent-browser');

    const again = new RightPanelStore();
    expect(again.for('t-2').active?.kind).toBe('agent-browser');
    expect(again.for('t-3').isOpen).toBe(false);
  });

  test('a phone comes back to the chat: the stored panel is shut, its tabs kept for the next open', () => {
    const first = panel('t-1');
    first.bound.open('trace');
    const matchMedia = window.matchMedia;
    window.matchMedia = ((media: string) => ({ media, matches: media.includes('max-width: 720px') })) as unknown as typeof window.matchMedia;
    try {
      const again = new RightPanelStore().for('t-1');
      expect(again.isOpen).toBe(false);
      expect(again.activeSurfaceId).toBe('trace');
      expect(JSON.parse(window.localStorage.getItem(PANEL_STORAGE_KEY) ?? '{}').threads['t-1'].isOpen).toBe(true);
    } finally {
      window.matchMedia = matchMedia;
    }
  });

  test('the desktop shell, read before its window is laid out, keeps an open panel open', () => {
    panel('t-1').bound.open('trace');
    const matchMedia = window.matchMedia;
    window.matchMedia = ((media: string) => ({ media, matches: media.includes('max-width: 720px') })) as unknown as typeof window.matchMedia;
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    try {
      expect(new RightPanelStore().for('t-1').isOpen).toBe(true);
    } finally {
      window.matchMedia = matchMedia;
    }
  });

  test('a panel write after a phone load keeps every desktop panel stored open', () => {
    const first = panel('t-1');
    first.bound.open('trace');
    first.root.for('t-2').open('changes');
    const matchMedia = window.matchMedia;
    window.matchMedia = ((media: string) => ({ media, matches: media.includes('max-width: 720px') })) as unknown as typeof window.matchMedia;
    try {
      const phone = new RightPanelStore();
      const stored = () => JSON.parse(window.localStorage.getItem(PANEL_STORAGE_KEY) ?? '{}').threads as Record<string, { isOpen: boolean }>;
      // A write on another thread, and one on a shut panel that leaves it shut.
      phone.for('t-3').open('files');
      phone.for('t-2').update('changes', { path: 'src/app.ts' });
      expect(phone.for('t-2').isOpen).toBe(false);
      expect(stored()['t-1']?.isOpen).toBe(true);
      expect(stored()['t-2']?.isOpen).toBe(true);
      // Opened on the phone, then shut by hand: that is the phone user's choice, and it is saved.
      phone.for('t-1').toggle();
      expect(phone.for('t-1').isOpen).toBe(true);
      phone.for('t-1').hide();
      expect(phone.for('t-1').isOpen).toBe(false);
      expect(stored()['t-1']?.isOpen).toBe(false);
      expect(stored()['t-2']?.isOpen).toBe(true);
    } finally {
      window.matchMedia = matchMedia;
    }
  });

  test('a stored blob of another version is dropped whole', () => {
    window.localStorage.setItem(
      PANEL_STORAGE_KEY,
      JSON.stringify({
        version: 2,
        threads: { 't-1': { isOpen: true, activeSurfaceId: 'trace', surfaces: [{ id: 'trace', kind: 'trace' }] } }
      })
    );

    expect(new RightPanelStore().for('t-1').surfaces).toHaveLength(0);

    window.localStorage.setItem(PANEL_STORAGE_KEY, 'not json at all');
    expect(new RightPanelStore().for('t-1').surfaces).toHaveLength(0);
  });

  test('a wider window gives the chat the room: the panel keeps the width it showed until a double click asks for more', () => {
    const { root } = panel();
    root.width = 740;
    root.saveWidth();
    const at = (viewport: number) => ({ viewport, sibling: 312 });
    // 1 160 px leave the panel 372 of its 740.
    expect(root.docked(1160, 312)).toBe(372);
    // The window grows to 1 360: the panel stays at 372, the chat takes the 200 px.
    root.resized(at(1160), at(1360));
    expect(root.docked(1360, 312)).toBe(372);
    root.resized(at(1360), at(1600));
    expect(root.docked(1600, 312)).toBe(372);
    // The 740 asked for stays stored.
    expect(root.width).toBe(740);
    expect(window.localStorage.getItem(PANEL_WIDTH_KEY)).toBe('740');
    // A narrower window still narrows the panel, and growing again keeps that narrower width.
    root.resized(at(1600), at(1100));
    expect(root.docked(1100, 312)).toBe(312);
    root.resized(at(1100), at(1600));
    expect(root.docked(1600, 312)).toBe(312);
    // The handle's double click: the default width first, then the stored one, as far as the room allows.
    root.toggleDefault();
    expect(root.docked(1600, 312)).toBe(PANEL_DEFAULT);
    expect(window.localStorage.getItem(PANEL_WIDTH_KEY)).toBe(String(PANEL_DEFAULT));
    root.toggleDefault();
    expect(root.width).toBe(740);
    expect(root.docked(1600, 312)).toBe(740);
    expect(root.docked(1360, 312)).toBe(572);
    expect(window.localStorage.getItem(PANEL_WIDTH_KEY)).toBe('740');
    // A width set by hand drops the hold at once.
    root.resized(at(1160), at(1360));
    expect(root.docked(1360, 312)).toBe(372);
    root.setWidth(500);
    expect(root.docked(1360, 312)).toBe(500);
  });

  test('a second double click restores the previous width even after reloading the page', () => {
    const { root } = panel();
    root.setWidth(640);
    root.toggleDefault();
    const reloaded = new RightPanelStore();
    expect(reloaded.width).toBe(PANEL_DEFAULT);
    reloaded.toggleDefault();
    expect(reloaded.width).toBe(640);
    expect(new RightPanelStore().width).toBe(640);
  });

  test('the width is remembered, and clamped to what the layout leaves', () => {
    const { root } = panel();
    expect(root.width).toBe(PANEL_DEFAULT);

    root.width = 520;
    root.saveWidth();
    expect(window.localStorage.getItem(PANEL_WIDTH_KEY)).toBe('520');
    expect(new RightPanelStore().width).toBe(520);

    // 70 percent of the viewport is the ceiling, the chat column's 360 px beside the rail and gaps the other.
    expect(clampPanel(2000, 1400, 280)).toBe(644);
    // A docked panel at the default width shrinks before the chat drops under 360 px.
    expect(clampPanel(360, 1100, 300)).toBe(324);
    // A 900 px window with a 280 px sidebar leaves the chat nothing: the floor wins.
    expect(clampPanel(2000, 900, 280)).toBe(PANEL_MIN);
    expect(clampPanel(10, 1400, 280)).toBe(PANEL_MIN);
    expect(clampPanel(400, 1400, 280)).toBe(400);
    // Where the floor would crush the chat, the panel lies over it and the thread list stays.
    expect(panelOverChat(1440, 300)).toBe(false);
    expect(panelOverChat(1100, 300)).toBe(false);
    expect(panelOverChat(1024, 440)).toBe(true);
    expect(panelOverChat(1024, 312 + 240)).toBe(true);
    expect(panelOverChat(1600, 0)).toBe(false);
    expect(panelOverChat(980, 0)).toBe(true);
  });

  test('the guide on screen counts as a column: the panel never crushes the chat between them', () => {
    const layout = { sidebarCollapsed: false, sidebarWidth: 312, isNamedAgents: false };
    const alone = panelSibling(layout as never, 1440);
    const gone = tourDrawn();
    expect(panelSibling(layout as never, 1440)).toBe(alone + 456);
    expect(panelOverChat(1440, panelSibling(layout as never, 1440))).toBe(true);
    expect(panelSibling(layout as never, 720)).toBe(0);
    gone();
    expect(panelSibling(layout as never, 1440)).toBe(alone);
  });

  test('a browser tab remembers its zoom, and only a real rung of the ladder', () => {
    const { bound } = panel('t-1');
    const tab = bound.open('browser');

    bound.update(tab.id, { zoom: 1.25 });
    expect(new RightPanelStore().for('t-1').surfaces[0]?.zoom).toBe(1.25);

    bound.update(tab.id, { zoom: 3.3 });
    expect(bound.surfaces[0]?.zoom).toBe(3.3);
    // What is written back is trusted only when it is one of the rungs.
    expect(new RightPanelStore().for('t-1').surfaces[0]?.zoom).toBe(undefined);
    expect(ZOOM_DEFAULT).toBe(1);
  });

  test('a thread that leaves takes its panel with it', () => {
    const { root, bound } = panel('t-1');
    bound.open('trace');

    root.forget('t-1');

    expect(root.for('t-1').surfaces).toHaveLength(0);
    expect(new RightPanelStore().for('t-1').surfaces).toHaveLength(0);
  });

  test('and its browser views, which nothing else would ever list again', () => {
    const { root, bound } = panel('t-1');
    bound.open('trace');
    const first = bound.open('browser');
    const second = bound.open('browser');
    const destroy = vi.spyOn(browserBridge, 'destroy');

    root.forget('t-1');

    expect(destroy.mock.calls.map(([id]) => id)).toEqual([first.id, second.id]);
    destroy.mockRestore();
  });

  test('background pages update their owning tabs and open new windows in the same profile', () => {
    const root = new RightPanelStore();
    const background = root.for('machine-one/thread'), foreground = root.for('machine-two/thread');
    const opener = background.open('browser', 'https://example.test', PRIVATE_BROWSER_PROFILE);
    foreground.open('trace');
    const create = vi.spyOn(browserBridge, 'create').mockImplementation(() => {});
    const destroy = vi.spyOn(browserBridge, 'destroy').mockImplementation(() => {});
    try {
      root.browserEvent({ type: 'url', id: opener.id, url: 'https://example.test/next' });
      root.browserEvent({ type: 'title', id: opener.id, title: 'Background title' });
      root.browserEvent({ type: 'new-window', id: opener.id, url: 'https://example.test/popup' });
      expect(background.surfaces[0]).toMatchObject({ title: 'Background title', url: 'https://example.test/next' });
      const popup = background.active!;
      expect(popup.profile).toBe(PRIVATE_BROWSER_PROFILE);
      expect(create).toHaveBeenCalledWith(popup.id, popup.url, PRIVATE_BROWSER_PROFILE);
      expect(foreground.surfaces.map(s => s.kind)).toEqual(['trace']);
      background.hide();
      expect(destroy).not.toHaveBeenCalled();
      background.closeOthers(opener.id);
      expect(destroy).toHaveBeenCalledExactlyOnceWith(popup.id);
      destroy.mockClear();
      background.closeAll();
      expect(destroy).toHaveBeenCalledExactlyOnceWith(opener.id);
    } finally { create.mockRestore(); destroy.mockRestore(); }
  });

  test('a prune drops the layouts it names, with their browser views, and writes once', () => {
    const root = new RightPanelStore();
    const gone = root.for('t-gone').open('browser');
    root.for('t-kept').open('trace');
    root.for(null).open('trace');
    const destroy = vi.spyOn(browserBridge, 'destroy');
    const write = vi.spyOn(Storage.prototype, 'setItem');

    root.prune((key) => key !== 't-kept');

    expect(Object.keys(root.threads).sort()).toEqual(['', 't-kept']);
    expect(destroy.mock.calls.map(([id]) => id)).toEqual([gone.id]);
    expect(write.mock.calls.filter(([key]) => key === PANEL_STORAGE_KEY)).toHaveLength(1);
    expect(Object.keys(new RightPanelStore().threads).sort()).toEqual(['', 't-kept']);
    destroy.mockRestore();
    write.mockRestore();
  });

  test('a browser tab keeps the profile it opened in, and a deleted profile takes its tabs in every thread', () => {
    const pro = { id: 'p-0123456789ab', name: 'Pro' };
    browserProfiles.source = { settings: { browserProfiles: [pro], browserDefaultProfile: pro.id } as Settings, saveSettings: async () => true };
    try {
      const root = new RightPanelStore();
      const one = root.for('t-1'), two = root.for('t-2');
      const chosen = one.open('browser');
      const plain = one.open('browser', undefined, DEFAULT_BROWSER_PROFILE);
      const hidden = one.open('browser', undefined, PRIVATE_BROWSER_PROFILE);
      const elsewhere = two.open('browser');
      expect([chosen.profile, plain.profile, hidden.profile]).toEqual([pro.id, undefined, PRIVATE_BROWSER_PROFILE]);
      expect(new RightPanelStore().for('t-1').surfaces.map((surface) => surface.profile)).toEqual([pro.id, undefined, PRIVATE_BROWSER_PROFILE]);
      const destroy = vi.spyOn(browserBridge, 'destroy');

      root.closeProfile(pro.id);

      expect(destroy.mock.calls.map(([id]) => id).sort()).toEqual([chosen.id, elsewhere.id].sort());
      expect(one.surfaces.map((surface) => surface.id)).toEqual([plain.id, hidden.id]);
      expect(one.active?.id).toBe(hidden.id);
      expect(two.surfaces).toHaveLength(0);
      expect(new RightPanelStore().for('t-2').surfaces).toHaveLength(0);
      destroy.mockRestore();
    } finally { browserProfiles.source = null; }
  });

  test('closing the changes tab on a file\'s row leaves that open file\'s disk text', async () => {
    const { bound } = panel();
    bound.openFile('notes.md');
    await bound.read('notes.md', async () => 'on disk', (text) => text);
    const changes = bound.openChanges('notes.md');
    bound.close(changes.id);
    expect(bound.disk('notes.md')).toBe('on disk');
  });

  test('a file tab\'s unsaved text survives a restart, and goes once saved or its tab closed', async () => {
    const { bound } = panel();
    const readme = bound.openFile('README.md');
    const main = bound.openFile('src/main.ts');
    bound.keepDraft(readme.id, 'edited readme');
    bound.keepDraft(main.id, 'edited main');
    // The app starts again: a new panel store reads the device's storage.
    const restarted = new RightPanelStore().for('t-1');
    expect(restarted.draft(readme.id)).toBe('edited readme');
    expect(restarted.draft(main.id)).toBe('edited main');
    expect(restarted.unsaved([readme.id, main.id])).toHaveLength(2);
    // Saved, the disk holds it: nothing waits for the next start.
    await restarted.save('README.md', 'edited readme', async () => ({ ok: true, value: { bytes: 13, modifiedAt: 1 } }), async () => null);
    expect(restarted.draft(readme.id)).toBeUndefined();
    restarted.close(main.id);
    const again = new RightPanelStore().for('t-1');
    expect(again.draft(readme.id)).toBeUndefined();
    expect(again.draft(main.id)).toBeUndefined();
    expect(Object.keys(window.localStorage).filter((line) => line.startsWith('boite:file-draft:'))).toEqual([]);
  });

  test('a file tab keeps its unsaved text until it is closed, and each close names what it takes', () => {
    const { root, bound } = panel();
    const readme = bound.openFile('README.md');
    const main = bound.openFile('src/main.ts');
    const tasks = bound.openTasks();
    bound.keepDraft(readme.id, 'edited readme');
    bound.keepDraft(main.id, 'edited main');

    expect(bound.draft(readme.id)).toBe('edited readme');
    expect(bound.closing('close', readme.id)).toEqual([readme.id]);
    expect(bound.closing('others', main.id)).toEqual([readme.id, tasks.id]);
    expect(bound.closing('right', readme.id)).toEqual([main.id, tasks.id]);
    expect(bound.closing('all', null)).toEqual([readme.id, main.id, tasks.id]);
    expect(bound.unsaved(bound.closing('right', readme.id)).map((surface) => surface.id)).toEqual([main.id]);
    // Another thread's panel holds its own drafts.
    expect(root.for('t-2').draft(readme.id)).toBeUndefined();

    bound.closeToRight(readme.id);
    expect(bound.draft(main.id)).toBeUndefined();
    expect(bound.draft(readme.id)).toBe('edited readme');
    bound.keepDraft(readme.id, null);
    expect(bound.unsaved([readme.id])).toEqual([]);

    bound.keepDraft(readme.id, 'again');
    root.forget('t-1');
    expect(root.for('t-1').draft(readme.id)).toBeUndefined();
  });
});
