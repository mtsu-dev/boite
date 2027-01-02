import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  changes: {
    clean: 'Copie de travail propre',
    noBranch: 'Aucune branche',
    ahead: '{count} en avance',
    behind: '{count} en retard',
    files: '{count} fichiers',
    oneFile: '1 fichier',
    noFile: '0 fichier',
    staged: 'Indexé',
    binary: 'Fichier binaire, rien à montrer ligne par ligne',
    truncated: "Ce fichier a été tronqué : le diff ci-dessous n'est pas le fichier entier.",
    loading: 'Lecture de la copie de travail',
    outsideRepository: 'Ce dossier se trouve hors d\'un dépôt Git.',
    agentChanges: 'Pas de dépôt Git ici : voici les fichiers que cette conversation a modifiés.',
    agentClean: 'Cette conversation n\'a encore modifié aucun fichier',
    partial: 'Ce fichier a changé après les modifications de l\'agent : voici ses modifications seules, pas le fichier entier.',
    executable: 'Ce fichier peut maintenant être exécuté comme un programme.',
    notExecutable: 'Ce fichier ne peut plus être exécuté comme un programme.',
    renamedFrom: 'Renommé depuis {path}',
    fileList: 'Fichiers modifiés',
    review: 'Relire',
    reviewTitle: "Demander à l'agent de relire ces modifications. La demande va dans la zone de message, à vous de l'envoyer.",
    reviewPrompt: "Relis les modifications non validées de cette copie de travail : lis git status et git diff, nouveaux fichiers compris. Liste chaque problème sur sa propre ligne, du plus important au moins important, avec son fichier et sa ligne : bogues, régressions, tests manquants, code peu clair. Ne modifie, ne crée ni ne supprime aucun fichier, et ne fais pas de commit.",
    status: {
      added: 'Ajouté',
      modified: 'Modifié',
      deleted: 'Supprimé',
      renamed: 'Renommé',
      copied: 'Copié',
      untracked: 'Non suivi',
      conflict: 'Conflit'
    }
  }
};
