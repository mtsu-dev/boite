/**
 * The Boite team's announcements on the fake core (packages/core/src/announcements/).
 * Nothing is fetched: `?announcements=seed` stands for a fetched file of
 * three messages, one already read, and `?announcements=failed` for a last
 * fetch that failed with that list cached. An admin policy can block the
 * fetch while leaving the cached list visible. The read marks live in memory only.
 */
import { announcementApplies, buildKindOf, newestAnnouncementsFirst, RpcErrorCode, versionNoteId, type Announcement, type AnnouncementsState, type ListedVersionNote } from '@boite/contracts';
import { RpcFailure } from '../client';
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

/** ?announcements=versions shows one installed nightly and a past release. */
function versionHistory() {
  return [
    { version: '2.1.0-nightly.20261211.1', at: '2026-12-11', current: true, read: false, text: {
      en: [
        { heading: 'Activity', changes: ['News from Boite now sits below finished threads.', 'Dismiss a message once to hide it on all paired devices.'] },
        { heading: 'Mochis', changes: ['After a merge, you can edit the role and rules of each domain.', 'Filter projects by name or folder.'] },
        { heading: 'Startup', changes: ['Boite asks before quitting while the machine list is loading.'] },
      ],
      fr: [
        { heading: 'Activité', changes: ['Les nouvelles de Boite passent sous les fils terminés.', 'La croix masque une nouvelle sur tous les appareils associés.'] },
        { heading: 'Mochis', changes: ['Après une fusion, vous pouvez modifier le rôle et les règles de chaque domaine.', 'Vous pouvez filtrer les projets par nom ou par dossier.'] },
        { heading: 'Démarrage', changes: ['Boite demande confirmation si vous quittez pendant le chargement des machines.'] },
      ],
    } },
    { version: '2.0.0', at: '2026-12-04', current: false, read: true, text: {
      en: [{ heading: 'Conversations', changes: ['Switch agents during a conversation.', 'Review code changes beside the thread.'] }],
      fr: [{ heading: 'Conversations', changes: ['Vous pouvez changer d’agent en cours de conversation.', 'Les modifications du code s’affichent à côté du fil.'] }],
    } },
  ];
}

function fixture(): string | null {
  return typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('announcements');
}

export function announcementMethods(ctx: FakeContext, seed: string | null = fixture()): Pick<FakeMethods, 'announcements.list' | 'announcements.markRead' | 'announcements.translate'> {
  const items = seed === 'seed' || seed === 'failed' ? seededAnnouncements(Date.now()) : [];
  const fixtures = seed === 'versions' ? versionHistory() : [];
  const versions: ListedVersionNote[] = fixtures.map(note => ({ ...note, text: { en: note.text.en } }));
  const read = new Set<string>(seed === 'seed' || seed === 'failed' ? ['seed-news'] : []);
  const fetchedAt = items.length > 0 ? Date.now() - 2 * 60 * 60_000 : null;
  const error = seed === 'failed' ? 'Could not fetch https://raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json: HTTP 503' : null;

  const state = (): AnnouncementsState => {
    const updates = ctx.policy.values.updates;
    const key = updates?.app === 'off' ? 'updates.app' : updates?.server === 'off' ? 'updates.server' : null;
    const build = { kind: buildKindOf(ctx.core.version), version: ctx.core.version, now: Date.now() };
    return {
      ...(versions.length ? { versions: structuredClone(versions) } : {}),
      items: newestAnnouncementsFirst(items.filter(item => announcementApplies(item, build))).map(item => ({ ...structuredClone(item), read: read.has(item.id) })),
      fetchedAt,
      error,
      blocked: key ? { policy: key, message: policyRefusal(ctx, key, 'the announcements fetch').message } : null,
    };
  };

  return {
    'announcements.list': async () => state(),
    'announcements.translate': async ({ version, locale }) => {
      const fixture = fixtures.find(note => note.version === version);
      if (!fixture) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'version must name an installed note', data: { field: 'version' } });
      return structuredClone(fixture.text[locale]);
    },
    'announcements.markRead': async ({ ids, undo = false }) => {
      const known = new Set(items.map(item => item.id));
      const added = undo ? [] : ids.filter(id => known.has(id) && !read.has(id));
      const changed = versions.find(note => note.current && ids.includes(versionNoteId(note.version)) && note.read === undo);
      if (changed) changed.read = !undo;
      for (const id of added) read.add(id);
      const next = state();
      if (changed || added.length > 0) ctx.emit('announcements.changed', next);
      return next;
    },
  };
}
