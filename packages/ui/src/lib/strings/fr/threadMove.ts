import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  threadMove: {
    machine: {
      menu: 'Déplacer vers une autre machine',
      search: 'Rechercher une machine',
      noMatch: 'Aucune machine trouvée',
      loading: 'Recherche des projets correspondants',
      empty: 'Aucune autre machine ne peut recevoir ce projet',
      confirmTitle: 'Déplacer cette conversation vers {machine} ?',
      confirmBody: 'Boite transfère le travail Git et les échanges récents. Si un tour est en cours, le déplacement attend sa fin. Envoyer un nouveau message pendant cette attente annule le déplacement.',
      confirm: 'Déplacer la conversation',
      proposed: 'L\'agent propose de déplacer cette conversation',
      waiting: 'Passe sur {machine} à la fin de ce tour',
      moving: 'Transfert des échanges et du travail vers {machine}',
      confirming: 'En attente de la confirmation de {machine}',
      failed: 'Déplacement vers {machine} impossible',
      moved: 'Cette conversation continue sur {machine}',
      choose: 'Choisir une machine',
      dismiss: 'Fermer',
      open: 'Ouvrir la conversation',
    },
    moveTo: 'Déplacer vers un projet',
    makeProject: 'Faire de son dossier un projet',
    archivedProject: '{project} (archivé)',
    noOtherProject: 'Aucun autre projet',
    stopFirst: 'Un sous-agent travaille ; arrêtez-le avant de déplacer cette conversation',
    runningTitle: 'Déplacer à la fin de ce tour',
    runningBody: "L'agent travaille dans {folder}. La conversation passe dans {project} quand le tour en cours se termine.",
    runningConfirm: 'Déplacer après ce tour',
    runningBackgroundBody: "L'agent travaille dans {folder}. La conversation passe dans {project} quand le tour en cours se termine. Quelque chose qu'il a lancé tourne encore en arrière-plan : arrêtez-le à ce moment-là, ou laissez-le tourner là-bas jusqu'à ce que l'agent commence son prochain tour dans {project}.",
    pending: 'Passe dans {project} après ce tour',
    cancelMove: 'Annuler le déplacement',
    monitorsTitle: 'Des moniteurs tournent encore',
    backgroundTitle: 'Du travail tourne encore en arrière-plan',
    backgroundBody: "L'agent fait encore tourner quelque chose dans {folder}. Arrêtez-le maintenant, ou laissez-le tourner là-bas jusqu'à ce que l'agent commence son prochain tour dans {project}.",
    stopMonitors: 'Arrêter les moniteurs',
    stopWork: "L'arrêter",
    keep: 'Les garder',
    dropHere: 'Déplacer la conversation vers {project}',
    dragHint: 'Déposer sur un autre projet'
  }
};
