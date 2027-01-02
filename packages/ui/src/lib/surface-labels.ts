/**
 * What the right panel calls each kind of surface: the launcher's cards, the
 * tabs and the new-surface menu all read their names and availability here.
 */
import { baseName, type Surface, type SurfaceKind } from './right-panel.svelte';
import { browserProfiles } from './browser-profiles.svelte';
import { experimentOn } from './experiments.svelte';
import { hasScreen } from './screen-watch';
import { fill, strings } from './strings';
import { work, type ControlId } from './work-prefs.svelte';

/**
 * The launcher's cards, in the order they are drawn. Each carries the
 * letter its card shows, which is also the key the launcher answers to.
 */
export const CARDS: { kind: SurfaceKind; key: string }[] = [
  { kind: 'agents', key: 'A' },
  { kind: 'messages', key: 'M' },
  // One browser: the conversation's, which the agent drives too. On the app's
  // own core it is the app's webview, elsewhere frames from the thread's machine.
  { kind: 'agent-browser', key: 'B' },
  { kind: 'design', key: 'G' },
  { kind: 'device', key: 'D' },
  { kind: 'changes', key: 'C' },
  { kind: 'files', key: 'F' },
  { kind: 'tasks', key: 'K' },
  { kind: 'incidents', key: 'I' },
  { kind: 'trace', key: 'T' }
];

/**
 * Whether this device put a kind's card away (Settings, Appearance). Only the
 * launcher and the new-surface menu read it: the palette, the chords and an
 * agent still open the surface, and an open tab stays.
 */
function hiddenKind(kind: SurfaceKind): boolean {
  return CARDS.some((card) => card.kind === kind) && !work.shows(`panel.${kind}` as ControlId);
}

/** Only where the agent of the conversation has, or had, a screen: nothing anybody could open elsewhere. */
const SCREEN: { kind: SurfaceKind; key: string } = { kind: 'screen', key: 'S' };

/** The cards this device offers: CARDS minus the ones it put away, and Screen first in a conversation that has one. */
export function offeredCards(threadKey?: string): { kind: SurfaceKind; key: string }[] {
  const screen = threadKey !== undefined && hasScreen(threadKey) ? [SCREEN] : [];
  return [...screen, ...CARDS.filter((card) => (card.kind !== 'design' || experimentOn('design')) && (card.kind !== 'incidents' || experimentOn('incidents')) && !hiddenKind(card.kind))];
}

/** The name of a kind, which a card, a tab and the new-surface menu all read. */
export function kindName(kind: SurfaceKind): string {
  if (kind === 'desk') return strings.agents.desk;
  if (kind === 'agents') return strings.delegation.heading;
  if (kind === 'messages') return strings.agentMessages.heading;
  if (kind === 'browser' || kind === 'agent-browser') return strings.rightPanel.browser;
  if (kind === 'changes') return strings.rightPanel.changes;
  if (kind === 'files') return strings.rightPanel.files;
  if (kind === 'design') return strings.rightPanel.design;
  if (kind === 'device') return strings.rightPanel.device;
  if (kind === 'screen') return strings.rightPanel.screen;
  if (kind === 'window') return strings.rightPanel.window;
  if (kind === 'file') return strings.rightPanel.file;
  if (kind === 'tasks') return strings.rightPanel.tasks;
  if (kind === 'incidents') return strings.rightPanel.incidents;
  if (kind === 'council') return strings.council.salon;
  if (kind === 'plugin') return strings.pluginUi.tab;
  if (kind === 'app') return strings.rightPanel.apps.tab;
  return strings.rightPanel.trace;
}

/**
 * A page needs a webview. Paired devices follow subagents and mail, read
 * changes and files read-only and watch the agent's browser, the Device, the
 * Screen and the Window panels (`DEVICE_METHODS`), and follow a debate's salon; tasks and
 * the trace read what only the owner may ask for.
 */
export function available(kind: SurfaceKind, inShell: boolean, owner: boolean): boolean {
  if (kind === 'design') return experimentOn('design');
  // Owner and paired devices alike (`DEVICE_METHODS` lists the incidents methods).
  if (kind === 'incidents') return experimentOn('incidents');
  if (kind === 'desk' || kind === 'agents' || kind === 'messages' || kind === 'changes' || kind === 'files' || kind === 'file' || kind === 'device' || kind === 'screen' || kind === 'window' || kind === 'agent-browser' || kind === 'council' || kind === 'plugin') return true;
  return kind === 'browser' ? inShell : owner;
}

/** Why a card cannot open: every card a device offers opens on the owner's app. */
export function unavailable(): string {
  return strings.rightPanel.ownerOnly;
}

export function label(surface: Surface): string {
  // A file tab reads as its name; the whole path is its tooltip.
  if (surface.kind === 'file') return surface.path ? baseName(surface.path) : strings.rightPanel.file;
  // A plugin tab reads as its script titled it, stored so it still reads so before the script loads.
  if (surface.kind === 'plugin') return surface.title ?? strings.pluginUi.tab;
  if (surface.kind === 'app') return surface.title ?? kindName('app');
  // A salon reads as the request of the council it shows: one tab serves every council of the thread.
  if (surface.kind === 'council') return surface.title ?? kindName('council');
  if (surface.kind !== 'browser') return kindName(surface.kind);
  if (surface.title) return surface.title;
  if (surface.url) {
    try {
      return new URL(surface.url).host || strings.rightPanel.untitled;
    } catch {
      return surface.url;
    }
  }
  return strings.rightPanel.untitled;
}

export function tooltip(surface: Surface): string {
  if (surface.kind === 'browser' && surface.profile !== undefined) {
    return `${label(surface)} · ${fill(strings.browserProfiles.profile, { name: browserProfiles.name(surface.profile) })}`;
  }
  if (surface.kind === 'council' && surface.title) return fill(strings.council.title, { topic: surface.title });
  return surface.kind === 'file' && surface.path ? surface.path : label(surface);
}
