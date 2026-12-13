import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  palette: {
    placeholder: 'Chercher un fil, un message, un fichier ou une commande',
    searchAll: 'Tout chercher',
    mentions: 'Mentions dans les messages',
    searching: 'Recherche dans les messages et pièces jointes',
    searchFailed: 'Messages et pièces jointes non recherchés sur {machines}.',
    speakers: { user: 'Vous :', assistant: 'Agent :' },
    matchFields: { project: 'Projet :', model: 'Modèle :', branch: 'Branche :', pr: 'Pull request :', machine: 'Machine :', parent: 'Fil parent :' },
    groups: { needs: 'Vous attend', running: 'En cours', finished: 'Finis', done: 'Terminés', archived: 'Archivés' },
    asks: { question: 'Répondre à sa question', permission: 'Autoriser ou refuser sa demande', questionWhat: 'Répondre : {what}', permissionWhat: 'Autoriser ou refuser : {what}' },
    projects: 'Projets',
    /** Extra words a project row answers to: picking one starts a thread there. */
    newThreadWords: 'nouveau fil nouvelle conversation démarrer brouillon new thread',
    find: 'Chercher dans ce fil',
    terminal: 'Afficher ou masquer le terminal',
    commands: 'Commandes',
    empty: 'Rien ne correspond.',
    newThread: 'Nouveau fil',
    subagentOf: 'dans {parent}',
    addProject: 'Ajouter un projet',
    importSession: 'Importer une session',
    settings: 'Ouvrir les réglages',
    appearance: 'Réglages d\'apparence',
    providers: 'Fournisseurs et comptes',
    pair: 'Ajouter un appareil',
    sidebar: 'Afficher ou masquer la barre latérale',
    panel: 'Afficher ou masquer le panneau',
    trace: 'Afficher la trace',
    changes: 'Afficher les modifications',
    files: 'Afficher les fichiers',
    tasks: 'Afficher les tâches',
    subagents: 'Afficher les sous-agents',
    agents: 'Ouvrir les mochis',
    pin: 'Épingler ce fil',
    unpin: 'Désépingler ce fil',
    rename: 'Renommer ce fil',
    retitle: 'Regénérer le titre de ce fil',
    archive: 'Archiver ce fil',
    themeDark: 'Thème : sombre',
    themeLight: 'Thème : clair',
    themeSystem: 'Thème : système'
  }
};
