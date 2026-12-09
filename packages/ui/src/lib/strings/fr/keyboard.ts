import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  keyboard: {
    heading: 'Raccourcis',
    escapeKey: 'Échap',
    wheelKey: 'Molette',
    intro: 'Cliquez sur un raccourci, puis appuyez sur les touches voulues. Le changement s\'applique aussitôt sur cette machine.',
    search: 'Filtrer les commandes',
    groups: { general: 'Général', surfaces: 'Panneau latéral', thread: 'Fil et message', jump: 'Aller à un fil', theme: 'Thème', terminal: 'Terminal' },
    record: 'Appuyez sur les touches',
    recordWheel: 'Tenez les touches et tournez la molette',
    change: 'Changer le raccourci',
    reset: 'Revenir au défaut',
    resetAll: 'Tout réinitialiser',
    resetAllAsk: 'Remettre les {count} raccourcis modifiés à leur valeur par défaut ?',
    resetAllAskOne: 'Remettre le raccourci modifié à sa valeur par défaut ?',
    cancelled: 'Enregistrement annulé. Le raccourci n\'a pas changé.',
    reserved: {
      quit: '{keys} quitte l\'appli de bureau quand on le maintient et ne peut pas être changé.',
      zoom: '{keys} règle la taille de l\'interface dans l\'appli de bureau et ne peut pas être changé.'
    },
    duplicate: '{keys} pour « {command} » : « {other} » utilise déjà ces touches. « {command} » garde sa valeur par défaut.',
    clear: 'Retirer le raccourci',
    conflict: '{chord} lance déjà "{command}". Le déplacer ici ?',
    replace: 'Le déplacer ici',
    needsModifier: "Tenez Ctrl, Alt ou Win avec la touche. Une touche seule, ou avec Maj seulement, c'est de la frappe.",
    wheelNeedsModifier: 'Tenez Ctrl, Alt ou Win en tournant la molette. La molette seule, ou avec Maj seulement, fait défiler.',
    wheelOnly: 'Celle-ci se lance à la molette : tenez les touches, puis tournez-la.',
    wheelHint: "Dans l'appli de bureau. Molette vers le haut pour agrandir, vers le bas pour réduire.",
    noMatch: 'Aucune commande ne correspond.',
    file: 'Fichier des raccourcis',
    openFile: 'Ouvrir le fichier',
    copyPath: 'Copier le chemin',
    openFailed: 'Impossible d’ouvrir le fichier : {reason}',
    fileHint:
      'Des identifiants de commande associés à des raccourcis comme "mod+shift+k", ou null pour retirer une touche. mod vaut Ctrl ici et Cmd sur un Mac. Les entrées absentes gardent leur valeur par défaut.',
    id: 'Identifiant',
    none: 'Non défini',
    custom: 'modifié',
    problems: 'Refusé',
    problemsHint: 'Ces lignes du fichier n\'ont pas été appliquées. Corrigez-les et enregistrez.',
    commands: {
      palette: 'Ouvrir la palette de commandes',
      browser: 'Ouvrir la surface navigateur',
      changes: 'Ouvrir la surface des modifications',
      files: "Ouvrir l'arbre des fichiers",
      tasks: 'Ouvrir la surface des tâches',
      closeSurface: 'Fermer la surface active',
      stash: 'Mettre le message de côté, ou le reprendre',
      sendAndDraft: 'Envoyer le message',
      pin: 'Épingler ou désépingler ce fil',
      reopenThread: 'Rouvrir le dernier fil archivé',
      copyAnswer: 'Copier la dernière réponse',
      find: 'Chercher dans ce fil, ou choisir le projet d\'un nouveau',
      terminalNew: 'Nouveau terminal',
      terminalSplit: 'Diviser le terminal à droite',
      terminalSplitVertical: 'Diviser le terminal en bas',
      terminalClose: 'Fermer le terminal',
      terminalFind: 'Chercher dans le terminal',
      terminalHistory: 'Commandes récentes du shell',
      terminalPreviousCommand: 'Aller à la commande précédente',
      terminalNextCommand: 'Aller à la commande suivante',
      zoomWheel: "Taille de l'interface à la molette",
      thread: 'Aller au fil {n}'
    }
  }
};
