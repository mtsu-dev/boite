import { DEFAULT_THREAD_DELETION_RETENTION_DAYS, DEFAULT_THREAD_DONE_RETENTION_DAYS, type ConversationStorage, type Settings } from './settings';
import { transcriptPolicy } from './transcripts';

/*
 * How long conversations stay is one choice, where there were three settings
 * of days and modes. `crates/core/src/settings/storage.rs` is the same in Rust.
 */
export const CONVERSATION_STORAGE: readonly ConversationStorage[] = ['persistent', 'thirty-days'];

const MONTH = 30;
/** The settings the choice replaced. */
const OLDER = ['threadDoneRetentionDays', 'threadDeletionRetentionDays', 'transcriptStorage'] as const;
const isOlder = (key: string): boolean => (OLDER as readonly string[]).includes(key);

/**
 * The choice nearest to the older settings, that erases nothing sooner than
 * they do: thirty days only for whom all of a conversation left as soon as
 * that. The machines that follow this one had its days and not what it did
 * with the files of agents: both have to say so.
 */
function nearest(settings: Settings): ConversationStorage {
  const done = settings.threadDoneRetentionDays ?? DEFAULT_THREAD_DONE_RETENTION_DAYS;
  const deletion = settings.threadDeletionRetentionDays ?? DEFAULT_THREAD_DELETION_RETENTION_DAYS;
  const erased = transcriptPolicy(settings.transcriptStorage, deletion).deletedEraseDays;
  const isSoon = (days: number): boolean => days >= 1 && days <= MONTH;
  return isSoon(done) && isSoon(deletion) && erased !== null && erased <= MONTH ? 'thirty-days' : 'persistent';
}

/** The choice in force on a machine, one whose core is older than the choice included. */
export const conversationStorageOf = (settings: Settings): ConversationStorage => settings.conversationStorage ?? nearest(settings);

/**
 * `before` with what a client asks for in `patch`, and whether the choice was
 * made by then (`isChosen`: before it). From then on the older settings change
 * nothing. A machine that gives the choice back to the one it follows makes
 * what was found for it its choice, or it would be found again and never
 * follow.
 */
export function mergedStorage(before: Settings, patch: Partial<Settings>, isChosen: boolean): { settings: Settings; isChosen: boolean } {
  const isMade = isChosen || patch.conversationStorage !== undefined;
  const settings = { ...before, ...Object.fromEntries(Object.entries(patch).filter(([key]) => !isMade || !isOlder(key))) } as Settings;
  if (isChosen) return { settings, isChosen };
  // It may be found in the older settings alone that this machine keeps its own.
  const own = withConversationStorage(before, false).syncOverrides;
  if (isMade) return { settings: patch.syncOverrides === undefined && own !== undefined ? { ...settings, syncOverrides: own } : settings, isChosen: true };
  const isOwn = (keys: readonly string[] = []): boolean => keys.some(key => key === 'conversationStorage' || isOlder(key));
  const isGivenBack = patch.syncOverrides !== undefined && isOwn(own) && !isOwn(patch.syncOverrides);
  return isGivenBack ? { settings: { ...settings, conversationStorage: nearest(settings) }, isChosen: true } : { settings, isChosen };
}

/**
 * What a core answers for the four settings: the older ones do what the choice
 * says, for the apps that read those. Until it was made (`isChosen`), it is
 * read from them.
 */
export function withConversationStorage(settings: Settings, isChosen: boolean): Settings {
  const conversationStorage = isChosen ? conversationStorageOf(settings) : nearest(settings);
  const next: Settings = { ...settings, conversationStorage };
  // A machine that had one of them for itself has the choice for itself. So has one that kept everything by what it did
  // with the files of agents: each machine said that for itself, and none followed another in it.
  const own = settings.syncOverrides ?? [];
  const isOwn = !isChosen && settings.transcriptStorage !== undefined && conversationStorage === 'persistent';
  if (isOwn || own.some(isOlder)) next.syncOverrides = [...new Set([...own.filter(key => !isOlder(key)), 'conversationStorage'])];
  const days = conversationStorage === 'persistent' ? 0 : MONTH;
  next.threadDoneRetentionDays = days;
  next.threadDeletionRetentionDays = days;
  // Of the mode somebody picked for the files of agents, only what it did with those nobody writes to goes on.
  if (settings.transcriptStorage !== undefined) {
    const { idleCompactDays } = transcriptPolicy(settings.transcriptStorage, days);
    next.transcriptStorage = { mode: 'custom', custom: { idleCompactDays, deletedCompactDays: null, deletedEraseDays: days === 0 ? null : days, imagesEraseDays: null } };
  }
  return next;
}
