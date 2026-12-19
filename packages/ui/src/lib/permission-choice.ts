import { folderName, ROOT_COMMAND_TOOL, type Chord } from '@boite/contracts';
import { chordLabel, isMac } from './keybindings';
import { fill, strings } from './strings';

/**
 * An answer to a permission card: once, always this call (`true`), always
 * this tool in the request's folder (`'folder'`), or deny.
 */
export type PermissionAlways = boolean | 'folder';

/**
 * A request only its own card may allow: a root command on BoiteOS, whose card alone shows the
 * whole command, its folder and any warning about it. Elsewhere (the foot's pill, Activity, the
 * composer's keys) it can be denied or opened, never allowed.
 */
export function allowedOnItsCard(toolName: string): boolean {
  return toolName === ROOT_COMMAND_TOOL;
}

/** Mod+Shift+Enter: Enter allows once and Shift+Enter always, so the widest grant takes the most keys. */
const FOLDER_CHORD: Chord = { mod: true, ctrl: false, alt: false, shift: true, meta: false, key: 'enter' };

/**
 * The choice a key gives a waiting permission, where Enter allows: Enter once,
 * Shift+Enter always, Mod+Shift+Enter always in its folder (only when the
 * request has one), Escape denies. Null for any other key.
 */
export function permissionKeyChoice(event: KeyboardEvent, hasFolder: boolean, mac: boolean = isMac()): { decision: 'allow' | 'deny'; always: PermissionAlways } | null {
  const mod = mac ? event.metaKey : event.ctrlKey;
  const other = mac ? event.ctrlKey : event.metaKey;
  if (event.altKey || other) return null;
  if (event.key === 'Escape') return mod || event.shiftKey ? null : { decision: 'deny', always: false };
  if (event.key !== 'Enter') return null;
  if (mod) return event.shiftKey && hasFolder ? { decision: 'allow', always: 'folder' } : null;
  return { decision: 'allow', always: event.shiftKey };
}

/** The folder button's words around its name, so the name alone is cut short: `['Always in ', 'reports', '']`. */
export function folderButtonWords(folder: string): [string, string, string] {
  const [before = '', after = ''] = strings.chat.alwaysInFolder.split('{folder}');
  return [before, folderName(folder), after];
}

/** The folder button's tooltip: the tool, the full path and its keys. */
export function folderButtonHint(toolName: string, folder: string): string {
  return fill(strings.chat.alwaysInFolderKey, { tool: toolName, path: folder, keys: chordLabel(FOLDER_CHORD) });
}
