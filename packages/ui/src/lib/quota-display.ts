import type { AccountQuota, GatewayQuotaCredit, QuotaWindow } from '@boite/contracts';

export interface ShownWindows {
  /** Shown first and largest, with its reset. Null when the reading has no window. */
  primary: QuotaWindow | null;
  /** The other windows, in the reading's order. */
  others: QuotaWindow[];
}

/**
 * A window over the whole account for a week: Claude's `seven_day`, Codex's
 * weekly window, Douane's `seven-day`. A per-model one (`seven-day-opus`,
 * `model:...`) is not.
 */
function weekly(window: QuotaWindow): boolean {
  const id = window.id.toLowerCase();
  if (id.startsWith('model:') || /^seven[-_]day[-_]./.test(id)) return false;
  return /week|seven|\b7\s*-?d/.test(`${id} ${window.label.toLowerCase()}`);
}

/**
 * The window Douane flagged primary, else the weekly one, else the first.
 * Which windows a Douane account sends is chosen in Douane, per provider.
 */
export function shownWindows(row: AccountQuota): ShownWindows {
  const primary = row.windows.find((window) => window.primary)
    ?? row.windows.find(weekly) ?? row.windows[0] ?? null;
  return { primary, others: row.windows.filter((window) => window !== primary) };
}

/**
 * A gateway credit as a bar, when the line says how much of it is used: a
 * share in percent (Mistral's monthly budget) or an amount against its limit
 * (an OpenRouter key with a spending cap). A balance with no ceiling has no
 * bar, and neither has a credit the gateway already sends as a window.
 */
export function creditWindow(credit: GatewayQuotaCredit, windows: readonly QuotaWindow[] = []): QuotaWindow | null {
  if (windows.some(window => window.id === credit.id)) return null;
  const { used, remaining, limit } = credit;
  const share = credit.unit === '%' ? used ?? (remaining === null ? null : 100 - remaining)
    : limit === null || !(limit > 0) ? null
      : used !== null ? used / limit * 100 : remaining !== null ? 100 - remaining / limit * 100 : null;
  if (share === null || !Number.isFinite(share)) return null;
  return { id: credit.id, label: credit.label, usedPercent: Math.max(0, Math.min(100, share)), resetsAt: credit.resetsAt ?? null };
}
