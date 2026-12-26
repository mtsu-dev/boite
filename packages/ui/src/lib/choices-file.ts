/**
 * What the person chose in the app lives in the web view's storage, which only a web view reads.
 * The shell keeps a copy in `app-choices.json`, beside the core's data, for a window without one.
 * Only the keys below leave the page: never what opens a machine, nor a cache. A picture of a draft that the core has
 * not taken yet stays in IndexedDB: its text is here with the id of the picture.
 */
import { watchShellFocus } from './attention';
import { isDropped } from './endpoint-dropped';

const DOTTED = [
  'theme', 'theme-colors.v1', 'accent-hue', 'font', 'font-mono', 'glass', 'zoom', 'backdrop', 'locale', 'clock',
  'chatActivity', 'chatWidth', 'composer', 'layout', 'diffView', 'thread-view', 'work', 'agentMoves', 'features',
  'experiments', 'experiments.follow', 'notifications', 'notifications.muted', 'model-favorites.v1', 'model-favorites.v2',
  'machine-profiles', 'categoryFolds.v1', 'project-view.v1', 'rail.order', 'recent.v1', 'contacts-rail-folded',
  'pinned-quotas.v1', 'done.v1', 'onboarding', 'telemetryAsk', 'keepScreenOn', 'recording-codec', 'recording-frame-rate',
  'terminalCursor', 'terminalGpu', 'voice', 'presence.projects', 'presence.whips', 'updates-later',
  'app-update-dismissed', 'plugin-update-dismissed', 'appId'
];
const COLON = [
  'composer-stash:v1', 'right-panel:v1', 'right-panel-width', 'right-panel-width:previous', 'terminal-height',
  'thread-tabs:v1', 'agent-desk-seen'
];
const KEYS = new Set([...DOTTED.map((key) => 'boite.' + key), ...COLON.map((key) => 'boite:' + key)]);
/** One key per core, conversation or file: what follows names it. */
const FAMILIES = [
  'boite.foldedProjects.v1:', 'boite.lastProject.v1:', 'boite.pendingArchive.v1:', 'boite.unsent.v1:', 'boite:file-draft:v1:',
  'boite:terminal-layout:'
];

/** The machines this app knew and the one it showed last: which they are, without the key that opens them. */
const MACHINES = ['boite.envs', 'boite.core'];
const OF_A_MACHINE = new Set(['url', 'label', 'named', 'coreId', 'groupId']);

/** After the start's own work, and long before anyone updates. */
const START_MS = 20_000;
/** A disk that does not answer never holds a window that closes, nor an update. */
const PATIENCE_MS = 2_000;

export function isChoice(key: string): boolean {
  return KEYS.has(key) || MACHINES.includes(key) || FAMILIES.some((family) => key.startsWith(family));
}

function withoutKeys(raw: string): string | null {
  const which = (machine: unknown) => Object.fromEntries(Object.entries(machine ?? {}).filter(([name]) => OF_A_MACHINE.has(name)));
  // One that its group removed stays in the storage, marked, until the list is saved again.
  const isKept = (machine: unknown) => { const { url } = which(machine); return typeof url === 'string' && !isDropped(url); };
  try {
    const all: unknown = JSON.parse(raw);
    if (Array.isArray(all)) return JSON.stringify(all.filter(isKept).map(which));
    return isKept(all) ? JSON.stringify(which(all)) : null;
  } catch {
    return null;
  }
}

function readChoice(storage: Storage, key: string): string | null {
  const raw = isChoice(key) ? storage.getItem(key) : null;
  // Half of a character, which a cut text may end with, would have the shell refuse the whole copy.
  return raw !== null && MACHINES.includes(key) ? withoutKeys(raw) : raw?.replace(/\p{Surrogate}/gu, '\ufffd') ?? null;
}

export function readChoices(storage: Storage): Record<string, string> {
  const choices: Record<string, string> = {};
  for (let index = 0; index < storage.length; index++) {
    const key = storage.key(index);
    const value = key === null ? null : readChoice(storage, key);
    if (key !== null && value !== null) choices[key] = value;
  }
  return Object.fromEntries(Object.entries(choices).sort(([a], [b]) => (a < b ? -1 : 1)));
}

let kept = '';
let writing = Promise.resolve();

async function write(): Promise<void> {
  try {
    const choices = readChoices(window.localStorage);
    const text = JSON.stringify(choices);
    if (text === kept) return;
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('remember_choices', { choices });
    kept = text;
  } catch {
    // Refused storage, a full disk: the next leave tries again.
  }
}

/** Written only when a choice changed since the last write. Never rejects: the page's own storage stays the truth. */
export function writeChoices(): Promise<void> {
  return (writing = writing.then(write));
}

/** The same just before the app goes away. */
export async function writeChoicesBeforeEnd(): Promise<void> {
  let timer: number | undefined;
  await Promise.race([writeChoices(), new Promise<void>((resolve) => { timer = window.setTimeout(resolve, PATIENCE_MS); })]);
  window.clearTimeout(timer);
}

/** Once after the start, then each time the person leaves the window. Nothing polls. */
export function keepChoicesFile(): () => void {
  const leave = () => void writeChoices();
  const hidden = () => { if (document.visibilityState === 'hidden') leave(); };
  const start = window.setTimeout(leave, START_MS);
  // The page has no blur of its own when the window is left from a browser panel.
  const stop = watchShellFocus((focused) => { if (!focused) leave(); });
  window.addEventListener('blur', leave);
  document.addEventListener('visibilitychange', hidden);
  return () => {
    window.clearTimeout(start);
    stop();
    window.removeEventListener('blur', leave);
    document.removeEventListener('visibilitychange', hidden);
  };
}
