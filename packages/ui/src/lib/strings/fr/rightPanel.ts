import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  rightPanel: {
    design: 'Design',
    backToChat: 'Revenir à la discussion',
    resize: 'Redimensionner le panneau. Double-clic pour la largeur par défaut, encore pour la vôtre',
    hide: 'Masquer le panneau',
    maximize: 'Agrandir le panneau',
    restore: 'Restaurer le panneau',
    scrollLeft: 'Faire défiler les onglets vers la gauche',
    scrollRight: 'Faire défiler les onglets vers la droite',
    closeTab: 'Fermer {title}',
    closeOthers: 'Fermer les autres',
    closeToRight: 'Fermer à droite',
    closeAll: 'Tout fermer',
    trace: 'Processus',
    browser: 'Navigateur',
    changes: 'Modifications',
    files: 'Fichiers',
    file: 'Fichier',
    tasks: 'Objectif et tâches',
    incidents: 'Incidents',
    apps: {
      heading: 'Applications du panneau', tab: 'Application', details: 'Détails de l\'application',
      maintained: 'Conversation responsable', pin: 'Épingler au projet', pinned: 'Épinglée au projet', unpin: 'Désépingler du projet',
      sources: 'Sources de données', pending: 'En attente d\'autorisation ({count})', errors: 'Erreurs de source ({count})',
      unavailable: 'Données indisponibles',
      file: 'Fichier du projet', ownFile: 'Fichier de cette conversation', https: 'Adresse HTTPS', thread: 'État et horodatages de la conversation',
      allow: 'Autoriser', revoke: 'Révoquer', decline: 'Refuser',
      allowTitle: 'Autoriser {name} à lire cette source ?',
      remove: 'Supprimer l\'application', removeTitle: 'Supprimer {name} ?',
      removeBody: 'Cette action supprime l\'application, toutes ses versions, son état enregistré et ses sources de données pour tous ceux qui la voient.'
    },
    device: 'Appareil',
    screen: 'Écran',
    window: 'Fenêtre',
    ownerOnly: "Seulement dans l'application du propriétaire",
    /** A tab an agent opened behind the one the person was writing in. */
    asked: 'L\'agent a ouvert ceci pendant que vous écriviez',
    launcher: 'Ouvrir un panneau',
    cardTitle: 'Ouvrir {name}, ou appuyer sur {key}',
    untitled: 'Navigateur',
    findPanel: 'Chercher un panneau',
    noPanelMatch: 'Aucun panneau ne correspond',
    hiddenPanel: 'Cette liste masque {name}.',
    roles: {
      design: 'Examiner les maquettes et envoyer les annotations dans la conversation',
      incidents: 'Les incidents créés ou résolus par cet agent',
      tasks: 'Objectif, boucle, tâches et suivis de cette conversation',
      trace: 'Les programmes que lance cette conversation', messages: 'Ce que cet agent et les autres agents se sont écrit',
      coordination: "Laisser d'autres agents trouver cette conversation et lui écrire",
      changes: 'Ce que cette conversation a changé dans le code, fichier par fichier', files: 'Parcourir et lire les fichiers du projet',
      browser: 'La page web que regardent cette conversation et son agent', device: "Un écran de téléphone ou d'émulateur que l'agent pilote",
      screen: "Le jeu ou le programme que l'agent lance, en direct",
      desk: 'Le travail en cours de ce mochi, ses routines et sa mémoire', agents: "Les agents d'aide que cette conversation a lancés",
      terminal: 'Une ligne de commande dans le dossier du projet', customize: 'Choisir les panneaux que cette liste propose'
    },
    groups: { used: 'Utilisés dans cette conversation', work: 'Travail', agents: 'Agents', tools: 'Outils' },
    formerly: {
      trace: '{name}, anciennement Trace', tasks: '{name}, anciennement Gestionnaire de tâches', messages: '{name}, anciennement Discussions',
      coordination: '{name}, anciennement Fils liés', customize: '{name}, anciennement Choisir les boutons'
    }
  }
};
