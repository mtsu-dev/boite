import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  announcements: {
    heading: 'Nouvelles de Boite',
    unreadOne: 'Nouvelles de Boite, 1 non lue',
    unreadMany: 'Nouvelles de Boite, {count} non lues',
    blocked: 'Votre organisation a désactivé les vérifications de mises à jour, donc Boite ne récupère pas ces messages.',
    failed: 'Impossible de vérifier les nouveaux messages. Les derniers reçus sont affichés.',
    open: 'En savoir plus',
    dismiss: 'Ignorer',
    versions: {
      history: 'Historique',
      historyHeading: 'Historique des versions',
      noteHeading: 'Notes de version',
      back: 'Retour',
      nightly: 'Nightly du {date}',
      release: 'Release {version}',
      other: 'Version {version}',
      sameDay: '{title} · {n}',
      build: 'Boite {version}',
      released: 'Boite · {date}',
      hide: 'Masquer cette note',
      hidden: 'Note masquée',
      undo: 'Annuler',
      moreOne: 'Voir le dernier changement',
      moreMany: 'Voir les {count} autres changements',
      less: 'Replier',
    },
  },
};
