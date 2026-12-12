import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  folderRecovery: {
    title: 'Le dossier de cette conversation a disparu',
    body: "Rien ne s'exécute ici tant qu'il ne travaille pas de nouveau dans un dossier.",
    info: "Boite a cherché {path} sans le trouver : il a été supprimé, déplacé ou renommé.",
    stillMissing: 'Toujours introuvable.',
    subThread: 'Sa conversation parente peut le rétablir.',
    check: 'Vérifier à nouveau',
    choose: 'Choisir un autre dossier',
    worktree: 'Continuer dans un nouveau worktree',
    noWorktree: "Le dossier du projet n'est pas un dépôt git : Boite ne peut pas y créer de worktree.",
    projectGone: 'Le dossier du projet a disparu lui aussi.',
    pickLabel: 'Continuer dans',
    noProject: 'Aucun projet avec un dossier sur cette machine'
  }
};
