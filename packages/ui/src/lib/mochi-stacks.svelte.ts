/**
 * The mochis whose conversations the user unfolded under their card in the desktop's list (MochiStack.svelte). Each
 * entry is `machineId:bot:id`, as in lib/rail-order.svelte.ts; this device keeps them. Nothing else unfolds one: a
 * click on a mochi or on a conversation never moves the list.
 */
const STORAGE_KEY = 'boite.mochis.open';

function read(): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]');
    return Array.isArray(stored) ? stored.filter((entry): entry is string => typeof entry === 'string') : [];
  } catch {
    // Damaged, every stack is folded again.
    return [];
  }
}

class MochiStacks {
  open = $state<string[]>(read());

  /** Folds or unfolds one; a full or blocked storage keeps it for this session only. */
  toggle(key: string): void {
    this.open = this.open.includes(key) ? this.open.filter(entry => entry !== key) : [key, ...this.open];
    try { localStorage.setItem(STORAGE_KEY, JSON.stringify(this.open.slice(0, 500))); } catch { /* Storage full or off. */ }
  }
}

export const mochiStacks = new MochiStacks();
