import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  board: {
    tabs: 'Tiroir',
    open: 'Tableau du projet',
    hide: 'Masquer le tableau',
    columns: { todo: 'À faire', doing: 'En cours', review: 'En revue', done: 'Fini' },
    doingHint: 'Une carte posée ici lance un fil /goal2 avec la carte pour objectif. Sa barre est la checklist de cet objectif.',
    add: 'Ajouter une carte',
    addPlaceholder: 'Ce qu\'il faut faire',
    tooLong: 'Une carte compte au plus {max} caractères ; celle-ci en a {count}.',
    actions: 'Actions de la carte',
    moveTo: 'Déplacer vers {column}',
    openThread: 'Ouvrir son fil',
    remove: 'Supprimer la carte',
    removed: 'Carte « {text} » supprimée',
    reviewing: 'En relecture',
    awaiting: 'Vous attend',
    starting: 'Lancement',
    stalled: 'Objectif arrêté',
    resume: 'Relancer son objectif',
    pages: 'Colonnes',
    page: '{column}, {count}'
  }
} as const;
