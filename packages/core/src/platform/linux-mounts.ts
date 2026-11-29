import { readdir, readFile } from 'node:fs/promises';
import { realpathSync } from 'node:fs';
import { basename, dirname } from 'node:path';
import type { StaleDataBind } from './types.ts';

/** One line of `/proc/<pid>/mountinfo`: the filesystem, the path inside it that is mounted, and where. */
export interface MountEntry { device: string; root: string; mountPoint: string }

/** `mountinfo` writes a space, tab, newline and backslash of a path as three octal digits. */
const escape = (path: string) => path.replace(/[ \t\n\\]/g, char => `\\${char.charCodeAt(0).toString(8).padStart(3, '0')}`);
const unescape = (field: string) => field.replace(/\\([0-7]{3})/g, (_, octal: string) => String.fromCharCode(parseInt(octal, 8)));

export function parseMountinfo(text: string): MountEntry[] {
  const entries: MountEntry[] = [];
  for (const line of text.split('\n')) {
    const fields = line.split(' ');
    if (fields.length < 5) continue;
    entries.push({ device: fields[2]!, root: unescape(fields[3]!), mountPoint: unescape(fields[4]!) });
  }
  return entries;
}

const within = (path: string, parent: string) => path === parent || path.startsWith(parent === '/' ? '/' : `${parent}/`);
const join = (parent: string, rest: string) => rest === '' ? parent : parent === '/' ? rest : `${parent}${rest}`;

/**
 * Where the data directory's parent lies inside its filesystem, as another
 * namespace's `mountinfo` names it: a bind's `root` field is a path from the
 * root of the filesystem, not from `/` of the host (btrfs names it from the
 * top-level subvolume).
 */
export function dataAnchor(own: MountEntry[], dataDir: string): { device: string; hostParent: string; fsParent: string; name: string } | null {
  const hostParent = dirname(dataDir);
  let best: MountEntry | null = null;
  for (const entry of own) if (within(hostParent, entry.mountPoint) && (!best || entry.mountPoint.length >= best.mountPoint.length)) best = entry;
  if (!best) return null;
  const rest = best.mountPoint === '/' ? hostParent : hostParent.slice(best.mountPoint.length);
  return { device: best.device, hostParent, fsParent: join(best.root, rest === '/' ? '' : rest), name: basename(dataDir) };
}

/** The names a server update rollback gives the data it moves aside (`server-update/restore.ts`). */
const UUID = '[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}';
/** `setAside` adds `-<n>` when the name is taken. */
const ASIDE = new RegExp(`^\\.(?:(?:failed|restore)-${UUID}|unused-(?:data|restore-${UUID})(?:-\\d+)?)(?=/|$)`);
const DELETED = '//deleted';

/**
 * The mounts of one process whose source was the data directory or inside it
 * and is no longer at that path: renamed aside by a rollback, or deleted. The
 * mount keeps the old directory, so what runs there writes where the core
 * never reads. Returns the mount point, the old source on the host and the path it stood for.
 */
export function staleMounts(entries: MountEntry[], anchor: NonNullable<ReturnType<typeof dataAnchor>>, dataDir: string): Omit<StaleDataBind, 'pid' | 'unit' | 'thread'>[] {
  const found: Omit<StaleDataBind, 'pid' | 'unit' | 'thread'>[] = [];
  const data = join(anchor.fsParent, `/${anchor.name}`);
  for (const entry of entries) {
    if (entry.device !== anchor.device || !entry.root.startsWith(data)) continue;
    // A source deleted after it moved aside keeps its last path, `//deleted` added.
    const deleted = entry.root.endsWith(DELETED);
    const root = deleted ? entry.root.slice(0, -DELETED.length) : entry.root;
    const aside = ASIDE.exec(root.slice(data.length))?.[0] ?? '';
    if (!aside && !deleted) continue;
    const rest = root.slice(data.length + aside.length);
    if (rest !== '' && !rest.startsWith('/')) continue;
    found.push({ mountPoint: entry.mountPoint, source: `${dataDir}${aside}${rest}${deleted ? ' (deleted)' : ''}`, live: `${dataDir}${rest}` });
  }
  return found;
}

/** The unit a process runs in, from its cgroup, and the BoiteOS thread when it is one's sandbox. */
export function unitOf(cgroup: string): { unit: string | null; thread: string | null } {
  const path = cgroup.split('\n').find(line => line.startsWith('0::'))?.slice(3) ?? '';
  const segments = path.split('/');
  const thread = segments.map(segment => /^boiteos-(?:thread|agent)-(.+?)(?:-\d+)?\.(?:service|scope)$/.exec(segment)?.[1]).find(Boolean) ?? null;
  const unit = [...segments].reverse().find(segment => segment.endsWith('.service') || segment.endsWith('.scope')) ?? null;
  return { unit, thread };
}

/**
 * Every process's mounts read for one left on the data directory moved aside.
 * Another user's `mountinfo` is readable without ptrace rights; a process
 * that ends or refuses is skipped. Reads run a few at a time, off the event loop.
 */
export async function linuxStaleDataBinds(dataDir: string, proc = '/proc'): Promise<StaleDataBind[]> {
  let real: string;
  try { real = realpathSync(dataDir); } catch { return []; }
  let own: string;
  try { own = await readFile(`${proc}/self/mountinfo`, 'utf8'); } catch { return []; }
  const anchor = dataAnchor(parseMountinfo(own), real);
  if (!anchor) return [];
  // Cheap filter before parsing: a stale bind names the data directory's parent in its root.
  const needle = ` ${escape(join(anchor.fsParent, `/${anchor.name}`))}`;
  const pids = (await readdir(proc).catch(() => [] as string[])).filter(name => /^\d+$/.test(name) && Number(name) !== process.pid);
  const found = new Map<string, StaleDataBind>();
  let next = 0;
  const worker = async () => {
    while (next < pids.length) {
      const pid = pids[next++]!;
      const text = await readFile(`${proc}/${pid}/mountinfo`, 'utf8').catch(() => '');
      if (!text.includes(needle)) continue;
      const stale = staleMounts(parseMountinfo(text), anchor, real);
      if (stale.length === 0) continue;
      const { unit, thread } = unitOf(await readFile(`${proc}/${pid}/cgroup`, 'utf8').catch(() => ''));
      for (const mount of stale) {
        const key = `${unit ?? pid}\0${mount.mountPoint}\0${mount.source}`;
        // Reads finish in any order: the lowest pid of a unit stands for it, the same on every pass.
        const prior = found.get(key);
        if (!prior || Number(pid) < prior.pid) found.set(key, { pid: Number(pid), unit, thread, ...mount });
      }
    }
  };
  await Promise.all(Array.from({ length: 8 }, worker));
  return [...found.values()];
}
