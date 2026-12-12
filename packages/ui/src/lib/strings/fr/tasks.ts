import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  tasks: {
    goalSection: 'Objectif et boucle',
    noActivity: "Aucun objectif ni boucle sur cette conversation : /goal fixe un objectif, /loop répète une consigne",
    nextRun: 'Prochain passage {time}',
    iterations: '{count} itérations',
    agentSection: "Tâches de l'agent",
    todoSection: 'Tâches du projet',
    noTodos: 'Aucune tâche sur ce projet',
    headOpen: '{count} à faire',
    headWaiting: '{count} en attente de vous',
    headDone: '{count} faites',
    headDoneOne: '{count} faite',
    addPlaceholder: 'Ajouter une tâche',
    add: 'Ajouter',
    tooLong: 'Une tâche compte au plus {max} caractères ; celui-ci en a {count}.',
    awaiting: 'Vous attend',
    awaitingHint: 'Cette carte attend votre confirmation',
    markOpen: 'Remettre à faire',
    markClaimed: 'Marquer comme vous attendant',
    markDone: 'Confirmer que c\'est fait',
    removeTodo: 'Supprimer cette tâche',
    collapse: 'Replier cette section',
    expand: 'Déplier cette section',
    watchSection: 'PR surveillées',
    watchHint: 'Boite lit la PR sur GitHub environ une fois par minute et réveille l’agent quand un check échoue, que les checks passent, qu’une review ou un commentaire arrive, que la branche entre en conflit ou qu’elle sort de la file de merge sans être mergée',
    watchNotRead: 'Pas encore lue',
    watchNoChecks: 'Aucun check',
    watchChecks: '{total} checks',
    watchRunning: '{count} en cours',
    watchFailed: '{count} en échec',
    watchConflict: 'En conflit avec {base}',
    watchQueued: 'File de merge, position {position}',
    watchRateLimited: 'Limite GitHub · reprise {time}',
    watchUnreachable: 'GitHub injoignable · reprise {time}',
    stopWatch: 'Arrêter la surveillance',
    stopWatchOf: 'Ne plus surveiller #{number}'
  }
};
