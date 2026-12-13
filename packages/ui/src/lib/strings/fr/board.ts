import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  board: {
    tabs: 'Tiroir',
    open: 'Tableau du projet',
    hide: 'Masquer le tableau',
    columns: { todo: 'À faire', doing: 'En cours', review: 'En revue', done: 'Fini' },
    doingHint: 'Une carte posée ici lance une nouvelle conversation où l\'agent y travaille jusqu\'au bout, puis un relecteur vérifie le travail. La barre de la carte montre ce qui est coché.',
    add: 'Ajouter une carte',
    addPlaceholder: 'Ce qu\'il faut faire',
    tooLong: 'Une carte compte au plus {max} caractères ; celle-ci en a {count}.',
    actions: 'Actions de la carte',
    moveTo: 'Déplacer vers {column}',
    modelChanged: 'Le modèle ou le compte a changé. Déplacez à nouveau la carte pour confirmer.',
    goalPresent: 'Cette conversation a déjà un objectif. Ouvrez-la pour le consulter.',
    startTitle: 'Lancer un agent pour cette carte ?',
    startBody: '{card}\n\n{model} travaillera sur cette carte. {reviewer} relira le résultat. Les deux utilisent votre quota.',
    defaultModel: 'Modèle par défaut de {provider}',
    start: 'Lancer l\'agent',
    returnTitle: 'Remettre dans À faire ?',
    returnBody: '{card}\n\nL\'agent travaille encore. Si vous détachez la carte, la conversation continue et utilise votre quota. Si vous l\'arrêtez, l\'objectif et sa relecture passent en pause.',
    detach: 'Détacher et laisser travailler',
    stop: 'Arrêter et déplacer',
    stopFailed: 'L\'agent travaille encore. La carte reste liée à la conversation.',
    openThread: 'Ouvrir sa conversation',
    remove: 'Supprimer la carte',
    removed: 'Carte « {text} » supprimée',
    reviewing: 'En relecture',
    awaiting: 'Vous attend',
    starting: 'Lancement',
    stalled: 'Objectif arrêté',
    resume: 'Relancer son objectif',
    goalPaused: 'Objectif en pause',
    goalComplete: 'Objectif terminé',
    pages: 'Colonnes',
    page: '{column}, {count}'
  }
} as const;
