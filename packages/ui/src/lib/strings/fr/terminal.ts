import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  terminal: {
    title: 'Terminal',
    hide: 'Masquer le terminal',
    close: 'Fermer le shell',
    resize: 'Redimensionner le terminal',
    tab: 'Terminal {n}',
    tabs: 'Terminaux',
    new: 'Nouveau terminal',
    splitRight: 'Diviser à droite',
    splitDown: 'Diviser en bas',
    closeTab: "Fermer l'onglet",
    threadFull: 'Cette conversation fait déjà tourner {max} shells. Fermez-en un pour en ouvrir un autre.',
    tabFull: 'Un onglet contient {max} shells au plus. Ouvrez plutôt un nouveau terminal.',
    scrollLeft: 'Faire défiler les onglets vers la gauche',
    scrollRight: 'Faire défiler les onglets vers la droite',
    resizePanes: 'Redimensionner la division',
    find: 'Chercher dans le terminal',
    needsThread: 'Ouvrez une conversation pour utiliser le terminal.',
    /** The find counter's total once it reaches the highlight limit. */
    findMore: '{total}+',
    history: 'Commandes récentes',
    historySearch: 'Chercher une commande',
    historyEmpty: "Aucune commande dans l'historique de ce shell pour l'instant",
    historyNone: 'Aucune commande ne correspond',
    historyOld: 'Cette machine a une version de Boite trop ancienne pour les lister',
    historyLoading: "Lecture de l'historique",
    historyHint: 'Entrée la lance, Maj+Entrée la met au prompt',
    running: 'Une commande tourne',
    failed: 'La dernière commande a échoué (code {code})',
    run: {
      menu: 'Lancer une commande shell ici, sans l\'agent',
      hint: '<commande>',
      keywords: 'lancer exécuter commande shell terminal bash',
      intent: "S'exécute dans le dossier de cette conversation, sans l'agent",
      ran: 'Vous avez lancé',
      running: 'En cours',
      stop: 'Arrêter la commande',
      stopping: 'Arrêt en cours',
      stopped: 'Arrêtée',
      timedOut: 'Arrêtée : limite de temps atteinte',
      omitted: '{count} caractères précédents omis',
      ownerOnly: "Les commandes se lancent seulement depuis l'app de la machine, pas depuis un appareil associé.",
      needsThread: 'Envoyez un premier message dans cette conversation avant de lancer une commande.',
      commandRequired: 'Écrivez une commande après !.',
      textOnly: 'Les commandes acceptent seulement du texte. Retirez les pièces jointes et les références de prévisualisation.',
      editing: 'Terminez ou annulez la modification du message avant de lancer une commande.',
      busy: "Cette conversation fait déjà tourner {max} commandes. Attendez qu'une se termine.",
      offline: 'Reconnectez cette machine avant de lancer une commande.'
    }
  }
};
