import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  app: {
    name: 'Boite',
    nightlyName: 'boite (de nuit)',
    channelDev: 'Dev',
    channelDevTitle: 'Le canal dev, sur son propre répertoire de données',
    loading: 'Démarrage',
    compacting: "Libération d'espace disque dans l'historique. Cela n'arrive qu'une fois et peut prendre quelques minutes.",
    noEndpointTitle: 'Aucun cœur à joindre',
    noEndpointBody:
      "Sur l'une de vos machines, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil, puis scannez ou tapez son code ici.",
    openSettings: 'Ouvrir les réglages',
    rail: {
      label: 'Boite',
      waitingOne: '1 a besoin de vous',
      waitingMany: '{count} ont besoin de vous',
      workingOne: '1 au travail',
      workingMany: '{count} au travail',
      subagentsOne: '1 sous-agent',
      subagentsMany: '{count} sous-agents',
      threadsWorkingOne: '1 conversation au travail',
      threadsWorkingMany: '{count} conversations au travail',
      mochisWorkingOne: '1 conversation ou mochi au travail',
      mochisWorkingMany: '{count} conversations et mochis au travail',
      atWork: 'Au travail',
      atWorkNone: 'Rien au travail',
      state: { waiting: 'a besoin de vous', failed: 'a échoué', working: 'travaille', paused: 'en pause' },
      unread: 'nouvelles réponses',
      unreadOne: '1 nouvelle réponse',
      unreadMany: '{count} nouvelles réponses',
      /** The rail's limits button, in its name card under the sentence (LimitsButton.svelte): how long until the first account serves again. */
      limitsBack: 'retour dans {time}',
      /** Activity's name card: a middle click on the button takes the finished rows off without opening it. */
      middleClickFinished: 'clic molette pour ranger dans Terminés ce que leur agent a fini et effacer les échecs',
    }
  }
};
