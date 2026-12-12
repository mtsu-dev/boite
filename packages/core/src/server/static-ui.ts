import { existsSync } from 'node:fs';
import { join, normalize, resolve, sep } from 'node:path';

/** The file under `uiDir` a request for `pathname` reads, or null outside it or where there is none. */
export function staticFile(uiDir: string, pathname: string): string | null {
  if (!existsSync(uiDir)) return null;
  const relative = pathname === '/' ? 'index.html' : pathname.replace(/^\/+/, '');
  const full = normalize(join(uiDir, relative));
  const root = resolve(uiDir);
  if (!resolve(full).startsWith(root + sep) && resolve(full) !== root) return null;
  return existsSync(full) ? full : null;
}
