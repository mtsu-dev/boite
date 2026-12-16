import { expect, test } from 'bun:test';
import { KEEP_NIGHTLIES, nightliesToPrune } from './prune-nightlies.ts';

const REPO = 'https://github.com/mtsu-dev/boite';
const API = 'https://api.github.com/repos/mtsu-dev/boite';
const BOT = {
  login: 'github-actions[bot]', id: 41898282, node_id: 'MDM6Qm90NDE4OTgyODI=', avatar_url: 'https://avatars.githubusercontent.com/in/15368?v=4', gravatar_id: '',
  url: 'https://api.github.com/users/github-actions%5Bbot%5D', html_url: 'https://github.com/apps/github-actions',
  ...Object.fromEntries(['followers', 'following{/other_user}', 'gists{/gist_id}', 'starred{/owner}{/repo}', 'subscriptions', 'orgs', 'repos', 'events{/privacy}', 'received_events']
    .map(path => [`${path.split('{')[0]!.replace('orgs', 'organizations')}_url`, `https://api.github.com/users/github-actions%5Bbot%5D/${path}`])),
  type: 'Bot', user_view_type: 'public', site_admin: false,
};
const FILES = ['android.apk', 'server-android.apk', 'android.zip', 'android.zip.sig', 'arm64.zip', 'arm64.zip.sig', 'x64.zip', 'x64.zip.sig', 'aarch64.app.tar.gz',
  'aarch64.app.tar.gz.sig', 'aarch64.AppImage', 'aarch64.AppImage.sig', 'aarch64.dmg', 'amd64.AppImage', 'amd64.AppImage.sig', 'amd64.deb', 'amd64.deb.sig', 'arm64.deb',
  'arm64.deb.sig', 'x64-setup.exe', 'x64-setup.exe.sig', 'x64.app.tar.gz', 'x64.app.tar.gz.sig', 'x64.dmg', 'latest.json', 'SHA256SUMS.txt'];

/** A release as GitHub's listing returns it on 2026-12-14: 26 assets, the bot as uploader, about 5 KB of notes. */
function release(tag: string, id: number) {
  const assets = FILES.map((file, n) => ({
    url: `${API}/releases/assets/${id * 100 + n}`, id: id * 100 + n, node_id: 'RA_kwDOUSu_hc40jBbX', name: `Boite_${tag.slice(1)}_${file}`, label: '', uploader: BOT,
    content_type: 'application/octet-stream', state: 'uploaded', size: 8583755, digest: `sha256:${'0'.repeat(64)}`, download_count: 2,
    created_at: '2026-12-14T20:28:56Z', updated_at: '2026-12-14T20:28:57Z', browser_download_url: `${REPO}/releases/download/${tag}/Boite_${tag.slice(1)}_${file}`,
  }));
  return {
    url: `${API}/releases/${id}`, assets_url: `${API}/releases/${id}/assets`, upload_url: `https://uploads.github.com/repos/mtsu-dev/boite/releases/${id}/assets{?name,label}`,
    html_url: `${REPO}/releases/tag/${tag}`, id, author: BOT, node_id: 'RE_kwDOUSu_hc4cvlCG', tag_name: tag, target_commitish: 'a'.repeat(40), name: `boite ${tag}`,
    draft: false, immutable: false, prerelease: tag.includes('-nightly.'), created_at: '2026-12-14T20:20:00Z', updated_at: '2026-12-14T20:30:00Z',
    published_at: '2026-12-14T20:30:00Z', assets, tarball_url: `${API}/tarball/${tag}`, zipball_url: `${API}/zipball/${tag}`, body: 'x'.repeat(5300), mentions_count: 0,
  };
}

/** What a v2.0.0 server reads: the first page of 100, newest first, as GitHub prints it, and refused past 4 MB. */
const firstPage = (releases: ReturnType<typeof release>[]) => JSON.stringify(releases.slice(0, 100), null, 2);
const CAP = 4 * 1024 * 1024;

/** 103 nightlies, the newest 13 published after v2.0.0, as on 2026-12-14. */
function listing(nightlies: number, newerThanStable: number) {
  const tags = Array.from({ length: nightlies }, (_, n) => `v2.1.0-nightly.2026${String(1000 + Math.floor(n / 9)).slice(1)}${n % 9}.1`).reverse();
  const releases = tags.map((tag, n) => release(tag, n + 1));
  releases.splice(newerThanStable, 0, release('v2.0.0', 9999));
  return releases;
}

test('the first page a v2.0.0 server reads passed its 4 MB cap, and pruning the nightlies brings it back under with the Release on it', () => {
  const published = listing(103, 13);
  expect(firstPage(published).length).toBeGreaterThan(CAP);
  const pruned = new Set(nightliesToPrune(published));
  const kept = published.filter(release => !pruned.has(release.tag_name));
  expect(kept.filter(release => release.prerelease)).toHaveLength(KEEP_NIGHTLIES);
  expect(kept.map(release => release.tag_name)).toContain('v2.0.0');
  expect(firstPage(kept).length).toBeLessThan(CAP / 2);
  // The newest nightlies stay: the feed and the changelog name them.
  expect(kept[0]!.tag_name).toBe(published[0]!.tag_name);
});

test('only published nightlies past the newest ones are named, whatever the listing order', () => {
  const releases = [
    { tag_name: 'v2.1.0-nightly.20261214.1', draft: false }, { tag_name: 'v2.0.0', draft: false }, { tag_name: 'v2.1.0-nightly.20261213.2', draft: false },
    { tag_name: 'v2.1.0-nightly.20261213.10', draft: false }, { tag_name: 'v2.1.0-nightly.20261215.1', draft: true }, { tag_name: 'v2.0.0-beta.3', draft: false },
    { tag_name: 'v1.9.0-nightly.20260101.1', draft: false }, { tag_name: 'nightly-notes', draft: false },
  ];
  expect(nightliesToPrune(releases, 2)).toEqual(['v2.1.0-nightly.20261213.2', 'v1.9.0-nightly.20260101.1']);
  expect(nightliesToPrune(releases, 10)).toEqual([]);
  expect(() => nightliesToPrune(releases, 0)).toThrow('keep: expected a positive integer');
});
