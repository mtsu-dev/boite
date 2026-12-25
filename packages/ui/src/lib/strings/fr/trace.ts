import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  trace: {
    exact: 'Tous les processus enfants suivis',
    limited: 'Suivi des processus limité',
    finished: 'Terminé',
    parent: 'PID parent',
    cpuTime: 'Temps CPU',
    currentMemory: 'Mémoire actuelle',
    active: (count: number) => `${count} ${count <= 1 ? 'actif' : 'actifs'}`,
    recorded: (count: number) => `${count} ${count <= 1 ? 'enregistré' : 'enregistrés'}`,
    exe: 'Exécutable',
    pid: 'PID',
    duration: 'Durée',
    cpu: 'CPU',
    memory: 'Mémoire maximale',
    io: 'E/S',
    exit: 'Sortie',
    live: 'en cours',
    empty: "Cette conversation n'a lancé aucun processus.",
    reason: {
      jobs: 'Chaque processus que lance cette conversation est signalé à son départ et à sa fin, y compris ceux que lancent ses propres processus.',
      'port-failed': 'Chaque processus que lance cette conversation est regroupé, mais leurs départs et leurs fins sont vérifiés toutes les demi-secondes : un processus très court peut échapper.',
      'jobs-unavailable': "Windows n'a pas pu regrouper les processus ici : seuls ceux que la conversation lance directement sont vus, et un processus très court peut échapper.",
      children: 'Sur ce système, seuls les programmes que la conversation lance elle-même sont listés, pas ceux que ces programmes lancent à leur tour.',
    },
    build: { waits: 'en attente', machine: 'Machine', failed: 'Échec' },
    runs: '{count} lancements',
    runsTitle: 'La même commande a fini de la même façon {count} fois ; le dernier lancement est affiché.',
  }
};
