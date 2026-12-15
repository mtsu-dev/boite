import { readFileSync, statSync } from 'node:fs';
import type { Protocol } from '@boite/contracts';

/**
 * BoiteOS ships one agent guide for its `os` command. Claude Code reads it on
 * its own as managed policy (`/etc/claude-code/CLAUDE.md`); every other
 * harness that BoiteOS runs never sees that file, so their agents fell back to
 * hand-made build and wait loops. The core passes the same text to them with
 * Boite's guide. `agent-guide.md` is the harness-neutral name newer images
 * ship; the Claude Code file counts only while it is that guide.
 */
export const BOITEOS_GUIDE_PATHS = ['/usr/share/boiteos/agent-guide.md', '/etc/claude-code/CLAUDE.md'] as const;

/** `BOITE_BOITEOS_GUIDE` names another file, or turns the guide off when empty (tests). */
export function guidePaths(env: NodeJS.ProcessEnv = process.env): readonly string[] {
  const own = env.BOITE_BOITEOS_GUIDE;
  if (own === undefined) return BOITEOS_GUIDE_PATHS;
  return own ? [own] : [];
}
const HEADING = '# BoiteOS agent guide';
/** The guide is about 3.5 KiB; a larger file is not that guide. */
const MAX_BYTES = 16 * 1024;

let cached: { path: string; mtimeMs: number; size: number; text: string } | null = null;

/** Harnesses that read the guide by themselves, and the test agent. */
function readsItAlone(protocol: Protocol): boolean {
  return protocol === 'claude-sdk' || protocol === 'echo';
}

/**
 * The BoiteOS guide for an agent of `protocol` on this machine, with a blank
 * line after it, or '' off BoiteOS, for Claude Code and when no file holds it.
 */
export function boiteosGuide(protocol: Protocol, paths: readonly string[] = guidePaths(), platform: NodeJS.Platform = process.platform): string {
  if (platform !== 'linux' || readsItAlone(protocol)) return '';
  for (const path of paths) {
    let stat;
    try { stat = statSync(path); } catch { continue; }
    if (!stat.isFile() || stat.size === 0 || stat.size > MAX_BYTES) continue;
    if (cached?.path === path && cached.mtimeMs === stat.mtimeMs && cached.size === stat.size) return cached.text;
    let text: string;
    try { text = readFileSync(path, 'utf8').trim(); } catch { continue; }
    if (!text.startsWith(HEADING)) continue;
    cached = { path, mtimeMs: stat.mtimeMs, size: stat.size, text: `${text}\n\n` };
    return cached.text;
  }
  return '';
}
