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
    actions: 'Actions de la carte',
    moveTo: 'Déplacer vers {column}',
    modelChanged: 'Le modèle ou le compte a changé. Déplacez à nouveau la carte pour confirmer.',
    goalPresent: 'Cette conversation a déjà un objectif. Ouvrez-la pour le consulter.',
    startTitle: 'Lancer un agent pour cette carte ?',
    startBody: '{card}\n\n{model} travaillera sur cette carte. {reviewer} relira le résultat. Les deux utilisent votre quota.',
    defaultModel: 'Modèle par défaut de {provider}',
    start: 'Lancer l\'agent',
    returnTitle: 'Remettre dans À faire ?',
    returnBody: '{card}\n\nL\'agent travaille encore. Si vous détachez la carte, le fil continue et utilise votre quota. Si vous l\'arrêtez, l\'objectif et sa relecture passent en pause.',
    detach: 'Détacher et laisser travailler',
    stop: 'Arrêter et déplacer',
    stopFailed: 'L\'agent travaille encore. La carte reste liée au fil.',
    openThread: 'Ouvrir son fil',
    remove: 'Supprimer la carte',
    reviewing: 'En relecture',
    awaiting: 'Vous attend',
    starting: 'Lancement',
    stalled: 'Objectif arrêté',
    resume: 'Relancer son objectif',
    pages: 'Colonnes',
    page: '{column}, {count}'
  }
} as const;
