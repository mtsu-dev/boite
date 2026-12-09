import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  workflow: {
    status: { running: 'En cours', paused: 'En pause', done: 'Terminé', failed: 'En échec', stopped: 'Arrêté' },
    stepStatus: { waiting: 'En attente', running: 'En cours', done: 'Terminée', failed: 'En échec', skipped: 'Sautée', stopped: 'Arrêtée' },
    steps: '{done} sur {total} faites',
    runLine: '{steps} · lancé {time}',
    runTitle: '{name} · lancé le {time} · {id}',
    stepFailed: '{step} : {error}',
    phase: 'Phase {n}',
    pause: 'Pause',
    resume: 'Reprendre',
    stop: 'Arrêter',
    retry: 'Relancer',
    stopTitle: 'Arrêter « {name} » ?',
    stopBody: "Les étapes en cours s'arrêtent et les suivantes ne démarrent pas. Les étapes finies gardent leurs résultats.",
    errors: {
      stopped: 'Arrêté à votre demande.',
      stoppedWithThread: 'Arrêté avec sa conversation.',
      archived: 'Arrêté : la conversation a été archivée.',
      deleted: 'Arrêté : la conversation a été supprimée.',
      notStarted: "Pas démarrée : une autre étape du workflow a échoué.",
      noJson: "Sa réponse ne contenait pas de résultat au format attendu.",
      output: 'Sa réponse ne correspond pas au format attendu ({detail}).',
      outputRetry: 'La correction de sa réponse a échoué : {detail}'
    },
    forEach: 'Une par élément de {path}',
    after: 'Après {steps}',
    condition: 'Seulement si {condition}',
    loop: "Reprend depuis {step} jusqu'à {condition}, {max} tours au plus",
    inLoop: 'Repasse dans la boucle de {step}',
    round: 'Tour {round} sur {max}',
    loopTitle: "Tour {round} sur {max} : retour à {from} jusqu'à {condition}",
    loopsBack: 'Repart vers {step}',
    task: 'Tâche',
    result: 'Résultat',
    output: 'Sortie',
    items: 'Exécutions',
    openThread: 'Ouvrir le fil',
    back: 'Retour au graphe',
    close: 'Fermer le détail',
    notStarted: 'Pas encore démarrée.',
    skipped: "Sautée : sa condition n'était pas remplie.",
    show: 'Voir le workflow',
    tokens: '{tokens} jetons',
    tokensPartial: '{tokens} jetons (partiel)',
    tokensUnknown: 'Jetons inconnus',
    contextRequested: '{label} (demandé)',
    routeRequested: 'Demandé',
    tokensHelp: 'Usage transmis par les tours terminés, lectures et écritures du cache et nouvelles tentatives comprises.'
  }
};
