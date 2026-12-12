/** File activity, typing and resuming preferences belong to this device, like the conversation width. */
export interface ChatPrefs {
  groupChanges: boolean;
  expandDiffs: boolean;
  /** The message box lets the system check spelling, correct and capitalize what is typed. Off: the text stays as typed, with no underline. */
  typingCorrection: boolean;
  /**
   * A message to a long conversation whose prompt cache expired
   * (`lib/cold-resume.ts`): `ask` draws the question, `compact` compacts first
   * and sends after, `send` sends as is.
   */
  coldResume: ColdResume;
}

export const COLD_RESUME = ['ask', 'compact', 'send'] as const;
export type ColdResume = (typeof COLD_RESUME)[number];

export const CHAT_PREFS_STORAGE_KEY = 'boite.chatActivity';

export function readChatPrefs(): ChatPrefs {
  try {
    const raw = JSON.parse(localStorage.getItem(CHAT_PREFS_STORAGE_KEY) ?? 'null') as Partial<ChatPrefs> | null;
    const coldResume = COLD_RESUME.find(value => value === raw?.coldResume) ?? 'ask';
    return { groupChanges: raw?.groupChanges !== false, expandDiffs: raw?.expandDiffs === true, typingCorrection: raw?.typingCorrection !== false, coldResume };
  } catch {
    return { groupChanges: true, expandDiffs: false, typingCorrection: true, coldResume: 'ask' };
  }
}

export const chatPrefs = $state(readChatPrefs());

export function setChatPref<K extends keyof ChatPrefs>(key: K, value: ChatPrefs[K]): void {
  chatPrefs[key] = value;
  try { localStorage.setItem(CHAT_PREFS_STORAGE_KEY, JSON.stringify(chatPrefs)); }
  catch { /* The preference still applies when storage is unavailable. */ }
}

if (typeof window !== 'undefined') {
  window.addEventListener('storage', event => {
    if (event.key !== CHAT_PREFS_STORAGE_KEY && event.key !== null) return;
    Object.assign(chatPrefs, readChatPrefs());
  });
}
