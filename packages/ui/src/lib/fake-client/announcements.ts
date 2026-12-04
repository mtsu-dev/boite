/**
 * The Boite team's announcements on the fake core (packages/core/src/announcements/).
 * Nothing is fetched: `?announcements=seed` stands for a fetched file of
 * three messages, one already read, and `?announcements=failed` for a last
 * fetch that failed with that list cached. The admin policy blocks the list as
 * the core's does. The read marks live in memory only.
 */
import { announcementApplies, buildKindOf, newestAnnouncementsFirst, type Announcement, type AnnouncementsState } from '@boite/contracts';
import type { FakeContext, FakeMethods } from './context';
import { policyRefusal } from './policy';

const DAY = 24 * 60 * 60_000;

/** Invented messages for captures and tests: a release, a warning and some news. */
export function seededAnnouncements(now: number): Announcement[] {
  const at = (days: number) => new Date(now - days * DAY).toISOString();
  return [
    { id: 'seed-release', at: at(1), url: 'https://example.com/boite/release-notes',
      text: { en: { title: 'Boite 2.1 is out', body: 'Mochis can now share a desk.\nThe panel opens twice as fast on large projects.' },
        fr: { title: 'Boite 2.1 est sortie', body: 'Les mochis peuvent maintenant partager un bureau.\nLe panneau s\'ouvre deux fois plus vite sur les gros projets.' } } },
    { id: 'seed-warning', at: at(3), channels: ['nightly'],
      text: { en: { title: 'Nightly maintenance on Sunday', body: 'Update checks may fail for an hour on Sunday morning. Nothing to do on your side.' } } },
    { id: 'seed-news', at: at(9),
      text: { en: { title: 'A new guide for phones', body: 'The phone page now explains pairing step by step.' },
        fr: { title: 'Un nouveau guide pour les téléphones', body: 'La page Téléphone explique maintenant l\'appairage pas à pas.' } } },
  ];
}

function fixture(): string | null {
  return typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('announcements');
}

export function announcementMethods(ctx: FakeContext, seed: string | null = fixture()): Pick<FakeMethods, 'announcements.list' | 'announcements.markRead'> {
  const items = seed === 'seed' || seed === 'failed' ? seededAnnouncements(Date.now()) : [];
  const read = new Set<string>(seed === 'seed' || seed === 'failed' ? ['seed-news'] : []);
  const fetchedAt = items.length > 0 ? Date.now() - 2 * 60 * 60_000 : null;
  const error = seed === 'failed' ? 'Could not fetch https://raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json: HTTP 503' : null;

  const state = (): AnnouncementsState => {
    const updates = ctx.policy.values.updates;
    const key = updates?.app === 'off' ? 'updates.app' : updates?.server === 'off' ? 'updates.server' : null;
    const build = { kind: buildKindOf(ctx.core.version), version: ctx.core.version, now: Date.now() };
    return {
      // A policy that forbids the fetch leaves only what an earlier fetch cached: none on the fake machine.
      items: key ? [] : newestAnnouncementsFirst(items.filter(item => announcementApplies(item, build))).map(item => ({ ...structuredClone(item), read: read.has(item.id) })),
      fetchedAt: key ? null : fetchedAt,
      error: key ? null : error,
      blocked: key ? { policy: key, message: policyRefusal(ctx, key, 'the announcements fetch').message } : null,
    };
  };

  return {
    'announcements.list': async () => state(),
    'announcements.markRead': async ({ ids }) => {
      const known = new Set(items.map(item => item.id));
      const added = ids.filter(id => known.has(id) && !read.has(id));
      for (const id of added) read.add(id);
      const next = state();
      if (added.length > 0) ctx.emit('announcements.changed', next);
      return next;
    },
  };
}
