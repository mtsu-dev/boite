import { experimentsShown } from './experiments.svelte';
import { isSettingExperiment } from '@boite/contracts';
import { desktopShell } from './shell-platform';

/** Every Settings page, so a value read from a link can be checked before it opens one. */
export const SETTINGS_TABS = ['home', 'advanced', 'brain', 'voice', 'general', 'machines', 'appearance', 'keyboard', 'accounts', 'plugins', 'mcp', 'browser', 'usage', 'limits', 'resources', 'task-manager', 'experiments', 'diagnostics'] as const;
export type SettingsTab = typeof SETTINGS_TABS[number];

interface SettingsPage {
  /** Its page calls something only the owner may call: a paired device lands on Home. */
  owner?: true;
  /** It changes one machine, picked from the bar above it. */
  machine?: true;
  /** Every setting on it is saved on this device. */
  device?: true;
  /**
   * What a phone shows for it: the page itself, a phone page for some of its
   * cards (`SECTION_PAGES`, the rest landing on its index), or Home,
   * where the phone has no such page.
   */
  phone: 'page' | 'sections' | 'home';
  /** Cards of this page that also appear on a phone. Omit on a whole page shared by both layouts. */
  phoneCards?: readonly string[];
}

/** The one table both layouts read a route from. */
const PAGES: Record<SettingsTab, SettingsPage> = {
  home: { phone: 'home' },
  general: { machine: true, phone: 'sections', phoneCards: ['discord-presence', 'privacy'] },
  appearance: { device: true, phone: 'page' },
  // keybindings.set is the owner's (packages/contracts/src/access.ts): a paired device lands on Home.
  keyboard: { owner: true, machine: true, phone: 'home' },
  voice: { machine: true, phone: 'page' },
  // A phone lists the providers, as the desktop does.
  accounts: { owner: true, machine: true, phone: 'page' },
  // Plugins run beside the core, so a phone turns them on and off, sets them
  // and installs them as well as the desktop; nothing there needs a right-click.
  plugins: { owner: true, machine: true, phone: 'page' },
  mcp: { owner: true, machine: true, phone: 'page' },
  // The built-in browser of this device: its profiles and the sign-ins it hands to a machine's agent browser.
  browser: { owner: true, device: true, phone: 'page' },
  brain: { owner: true, machine: true, phone: 'page' },
  usage: { phone: 'page' },
  limits: { machine: true, phone: 'page' },
  'task-manager': { phone: 'page' },
  resources: { owner: true, machine: true, phone: 'page', phoneCards: ['limits', 'tasks'] },
  machines: { phone: 'page', phoneCards: ['machines', 'group'] },
  advanced: { machine: true, phone: 'sections', phoneCards: ['auto-compact', 'background-compaction', 'cache-keepalive'] },
  diagnostics: { owner: true, machine: true, phone: 'page' },
  experiments: { machine: true, phone: 'page' }
};

/** The cards of a long desktop page that a phone shows on a page of their own, and that page. */
const SECTION_PAGES: Partial<Record<SettingsTab, Record<string, { page: PhoneSectionPage; owner?: true }>>> = {
  general: {
    conversations: { page: 'conversations' },
    // Quiet is a card of the conversations page.
    quiet: { page: 'conversations', owner: true },
    // What agents may do alone sits under Quiet, on the same page.
    'agents-alone': { page: 'conversations', owner: true },
    // How agents answer is the machine's card under the same page, under its bar.
    'agent-replies': { page: 'conversations', owner: true },
    archived: { page: 'archived' },
    'conversation-storage': { page: 'archived', owner: true },
    'thread-retention': { page: 'archived', owner: true },
    worktrees: { page: 'worktrees', owner: true }
  }
};

export type PhoneSectionPage = 'conversations' | 'archived' | 'worktrees';

/** Cards on shared pages that write to the owner's machine. */
const OWNER_CARDS = new Set(['privacy', 'discord-presence', 'execution', 'origins', 'auto-compact', 'background-compaction', 'cache-keepalive']);

/**
 * The families Settings lists, desktop nav and phone list alike, each page a
 * peer inside its family (a page indented under an unrelated one,
 * Usage under Limits or Plugins under Providers, was only found by guessing
 * its parent). Each family is named for what a person comes to change: the
 * app in front of them, the agents and what they may spend, what connects
 * outward, and the advanced pages last, Diagnostics at the very end.
 * Memory and processes and the task manager are pages of their own: folded
 * into Diagnostics, they made it a page nobody could read through.
 */
export const SETTINGS_FAMILIES = [
  { id: 'app', pages: ['general', 'keyboard', 'voice', 'appearance'] },
  { id: 'agents', pages: ['accounts', 'plugins', 'mcp', 'brain', 'limits', 'usage'] },
  { id: 'connections', pages: ['browser', 'machines'] },
  { id: 'advanced', pages: ['advanced', 'resources', 'task-manager', 'experiments', 'diagnostics'] }
] as const satisfies readonly { id: string; pages: readonly SettingsTab[] }[];

export type SettingsFamily = typeof SETTINGS_FAMILIES[number]['id'];

/** The family a page stands under. */
export function familyOf(tab: SettingsTab): SettingsFamily | null {
  return SETTINGS_FAMILIES.find((family) => (family.pages as readonly SettingsTab[]).includes(tab))?.id ?? null;
}

/**
 * Cards that moved to another page, by their old page: a link to the old place
 * (a setting an agent asks for, a route kept from before) opens the new one.
 * General's odd cards live with the task they serve: the keys agents
 * ask for under Providers, the windows agents may see under Machines, the
 * browser logins under Browser.
 */
const MOVED: Partial<Record<SettingsTab, Record<string, SettingsTab>>> = {
  appearance: { workspace: 'general' },
  resources: { quiet: 'general' },
  // Memory and processes and the task manager were Diagnostics' last sections for a while.
  diagnostics: { resources: 'resources', limits: 'resources', tasks: 'resources', 'task-manager': 'task-manager' },
  advanced: { 'device-stream': 'experiments' },
  // The Discord rich presence left the experiments for a card of its own.
  experiments: { 'background-compaction': 'advanced', 'cache-keepalive': 'advanced', 'discord-presence': 'general' },
  // The browser has its own entry, out of Providers: its profiles are not a provider's.
  accounts: { 'browser-profiles': 'browser' },
  general: { secrets: 'accounts', 'browser-profiles': 'browser', windows: 'machines', 'window-exclusions': 'machines' }
};

/** The page a card lives on now, when a route still names its old one. */
export function movedTo(tab: SettingsTab, section: string | null | undefined): SettingsTab | undefined {
  return section ? MOVED[tab]?.[section] : undefined;
}

/** What the nav and Home list in a family, in its order: the pages this window may open. */
export function navOf(family: SettingsFamily, owner: boolean): SettingsTab[] {
  const pages: readonly SettingsTab[] = SETTINGS_FAMILIES.find((one) => one.id === family)?.pages ?? [];
  return pages.filter((tab) => pageAvailable(tab, owner));
}

/**
 * Whether this window has the page at all: an owner page needs the owner, and
 * Experiments exists only where the primary machine's build runs experiments
 * (a Nightly or a source build, never a Release).
 */
function pageAvailable(tab: SettingsTab, owner: boolean): boolean {
  return (owner || !ownerOnly(tab)) && (tab !== 'experiments' || experimentsShown());
}

export function ownerOnly(tab: SettingsTab): boolean {
  return PAGES[tab].owner === true;
}

export function machinePage(tab: SettingsTab): boolean {
  return PAGES[tab].machine === true;
}

/** Where a page's settings are saved, or null for a page that holds none of its own (Usage, Machines). */
export function pageScopeOf(tab: SettingsTab): 'device' | 'machine' | null {
  return PAGES[tab].machine ? 'machine' : PAGES[tab].device ? 'device' : null;
}

/**
 * Whether this window uses desktop settings: the desktop app always does,
 * a browser once wider than a phone.
 */
export function desktopSettings(phoneWidth: boolean): boolean {
  return !phoneWidth || desktopShell();
}

/**
 * The page a desktop shows for a route: its own, or Home
 * (`SettingsHome.svelte`, one tile per page) for Home itself and wherever this
 * window may not go.
 */
export function desktopPage(tab: SettingsTab, owner: boolean): SettingsTab {
  return pageAvailable(tab, owner) ? tab : 'home';
}

/** The page a phone shows for a route: a whole page, one card's page, or Home. */
export function phonePage(route: SettingsTab, section: string | null | undefined, owner: boolean): SettingsTab | PhoneSectionPage {
  const tab = movedTo(route, section) ?? route;
  const page = PAGES[tab];
  if (!pageAvailable(tab, owner)) return 'home';
  if (page.phone === 'page') return tab;
  if (page.phone === 'home') return 'home';
  // A card with a page of its own opens it; any other card lands on the group's index, a card it may not open on Home.
  const card = section ? SECTION_PAGES[tab]?.[section] : undefined;
  if (!card) return tab;
  return owner || !card.owner ? card.page : 'home';
}

/** Whether a shortcut reaches a page or card in this layout and role. */
export function settingsDestination(route: SettingsTab, section: string | null, { owner, phone }: { owner: boolean; phone: boolean }): boolean {
  const tab = movedTo(route, section) ?? route;
  const card = section ? SECTION_PAGES[tab]?.[section] : undefined;
  if (!pageAvailable(tab, owner) || (!owner && (card?.owner || (section && (OWNER_CARDS.has(section) || (tab === 'experiments' && isSettingExperiment(section))))))) return false;
  if (!phone) return desktopPage(tab, owner) !== 'home';
  if (phonePage(tab, section, owner) === 'home') return false;
  if (section === null || card) return true;
  const page = PAGES[tab];
  return page.phoneCards?.includes(section) ?? page.phone === 'page';
}
