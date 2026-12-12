import type { StaleDataBind } from './platform/types.ts';

/** The first look waits for startup to settle; the next ones are hourly, while a stale sandbox lives on. */
const FIRST_MS = 60_000;
const EVERY_MS = 60 * 60_000;

/** The event `boite logs --search` finds the full record by. */
export const STALE_BIND_EVENT = 'sandbox.stale-data-bind';

/**
 * What a problem record says about the stale binds of one pass. A sandbox
 * started before a server update rollback keeps the directory it bound, now
 * moved aside: its writes never reach this core. Restarting it stops its jobs
 * and services, so the record names the restart that waits for them.
 *
 * The summary of `boite logs problems` keeps one message per event, cut at 500
 * characters, and rewrites a name equal to a project's. So the message names
 * no sandbox: it holds the count and the search that finds the detail of
 * each, which the owner's `boite logs` prints as it is.
 */
export function staleBindMessage(binds: StaleDataBind[]): string {
  const sandboxes = new Set(binds.map(bind => bind.thread ?? bind.unit ?? `pid ${bind.pid}`)).size;
  return `${sandboxes} ${sandboxes === 1 ? 'sandbox still mounts' : 'sandboxes still mount'} data a rollback moved aside, so what runs there writes where this core no longer reads. \`boite logs --search ${STALE_BIND_EVENT}\` names each. Once its jobs and services end, restart it: a BoiteOS thread as the host operator with \`os thread reclaim <thread> --yes\`, another unit with systemctl. A restart now stops what runs there.`;
}

type Log = (level: 'info' | 'warn', message: string, context: { source: string; event: string; data: Record<string, string | number | null> }) => void;

/**
 * Looks for sandboxes left on the data directory a rollback moved aside and
 * files each pass as one warning, so `boite logs problems` shows it, then one
 * detail per sandbox: a record's data is cut at 300 characters, so a list of
 * long thread names would lose some. Returns the stop.
 */
export function watchStaleDataBinds(
  read: ((dataDir: string) => Promise<StaleDataBind[]>) | undefined,
  dataDir: string,
  log: Log,
  timing: { firstMs: number; everyMs: number } = { firstMs: FIRST_MS, everyMs: EVERY_MS },
): () => void {
  if (!read) return () => undefined;
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const pass = async () => {
    let binds: StaleDataBind[] = [];
    try { binds = await read(dataDir); } catch { /* A /proc that cannot be read has nothing to report. */ }
    if (stopped) return;
    if (binds.length > 0) {
      log('warn', staleBindMessage(binds), { source: 'sandbox', event: STALE_BIND_EVENT, data: { mounts: binds.length } });
      const sandboxes = new Map<string, { thread: string | null; unit: string | null; mounts: number }>();
      for (const bind of binds) {
        const key = bind.thread ?? bind.unit ?? `pid ${bind.pid}`;
        const sandbox = sandboxes.get(key) ?? { thread: bind.thread, unit: bind.unit ?? `pid ${bind.pid}`, mounts: 0 };
        sandbox.mounts++;
        sandboxes.set(key, sandbox);
      }
      // Names only, no path: a mount's source is the owner's to read in /proc.
      for (const sandbox of sandboxes.values()) {
        log('info', sandbox.thread ? `BoiteOS thread ${sandbox.thread} mounts data a rollback moved aside` : `${sandbox.unit} mounts data a rollback moved aside`,
          { source: 'sandbox', event: `${STALE_BIND_EVENT}.sandbox`, data: { ...sandbox } });
      }
    }
    timer = setTimeout(() => void pass(), timing.everyMs);
    timer.unref?.();
  };
  timer = setTimeout(() => void pass(), timing.firstMs);
  timer.unref?.();
  return () => { stopped = true; clearTimeout(timer); };
}
