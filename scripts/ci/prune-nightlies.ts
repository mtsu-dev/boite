/**
 * The nightly releases deleted once a new one is published, so GitHub's first
 * page of 100 releases stays small. A v2.0.0 server checks for updates on that
 * one page with a 4 MB cap (later builds read the desktop feed): a nightly
 * lists 26 assets, about 60 KB, and 100 of them passed the cap on 2026-12-14.
 * The tags stay, as the release tags ruleset keeps them.
 * docs/internals/releasing.md#nightly-retention
 */
type Listed = { tag_name: string; draft: boolean };

/** Published nightlies kept: about a month of them, under 2 MB with the stable releases. */
export const KEEP_NIGHTLIES = 30;

const NIGHTLY = /^v\d+\.\d+\.\d+-nightly\.\d+\.\d+$/;

/** The published nightlies past the newest `keep`, oldest last. Stable releases and drafts are never named. */
export function nightliesToPrune(releases: Listed[], keep = KEEP_NIGHTLIES): string[] {
  if (!Number.isSafeInteger(keep) || keep < 1) throw new Error(`keep: expected a positive integer, got ${keep}`);
  const nightlies = releases.filter(release => !release.draft && NIGHTLY.test(release.tag_name)).map(release => release.tag_name);
  nightlies.sort((a, b) => Bun.semver.order(b.slice(1), a.slice(1)));
  return nightlies.slice(keep);
}

if (import.meta.main) {
  const [file, mode] = process.argv.slice(2);
  if (!file || (mode !== undefined && mode !== '--delete')) throw new Error('usage: prune-nightlies.ts <releases.json from gh api --paginate --slurp> [--delete]');
  const pages = JSON.parse(await Bun.file(file).text()) as Listed[][];
  const tags = nightliesToPrune(pages.flat());
  for (const tag of tags) {
    if (mode === '--delete') {
      // Without --cleanup-tag: the tag stays.
      const result = Bun.spawnSync(['gh', 'release', 'delete', tag, '--yes'], { stdout: 'inherit', stderr: 'inherit' });
      if (result.exitCode !== 0) throw new Error(`gh release delete ${tag}: exit ${result.exitCode}`);
    }
    console.log(`${mode === '--delete' ? 'Deleted' : 'Would delete'} the release ${tag}`);
  }
  console.log(`${tags.length} nightly releases past the newest ${KEEP_NIGHTLIES}`);
}
