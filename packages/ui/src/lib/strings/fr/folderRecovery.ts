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
    lastPlace: 'Dernier emplacement :',
    meansOf: '{name} :',
    chooseMeans: 'travaille dans un dossier de projet existant, avec les fichiers qui y sont déjà.',
    worktreeMeans: 'une nouvelle copie de {branch} depuis git ; seul le travail commité revient.',
    worktreeMeansDefault: 'une nouvelle copie de la branche par défaut du projet depuis git ; seul le travail commité revient.',
    notBack: "Les fichiers qui n'étaient que dans le dossier disparu ne reviennent pas seuls : remettez le dossier en place, puis Vérifier à nouveau.",
    pickLabel: 'Continuer dans',
    noProject: 'Aucun projet avec un dossier sur cette machine'
  }
};
