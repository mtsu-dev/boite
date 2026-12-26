import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  /** Finished features, each switched from the Settings page it belongs to. */
  features: {
    chatArtifacts: { title: 'Fichiers et aperçus dans le chat', hint: 'Faire des chemins de fichiers des réponses des liens qui ouvrent le fichier, et afficher les fichiers envoyés par un agent dans la conversation' },
    openChatLinks: { title: 'Ouvrir les liens du chat dans leurs applications', hint: 'Sur ce bureau, un clic sur un document ou un dossier d\'une conversation de cet ordinateur l\'ouvre dans son application au lieu du panneau latéral. Un programme demande toujours avant.' },
    previewComments: { title: 'Commentaires sur les aperçus', hint: 'Sélectionner un élément dans le navigateur intégré et l\'ajouter au brouillon de la conversation' },
    edgeScrollbars: {
      title: 'Masquer les barres de défilement loin du pointeur',
      hint: 'Elles ne prennent pas de place et restent déplaçables. Souris et stylet uniquement'
    },
    whip: {
      title: 'Fouet',
      hint: 'Un bouton Fouet à côté des autres commandes : un fouet animé suit le pointeur ou le doigt. Un geste vif le fait claquer, un clic ou un appui le lâche',
      action: 'Sortir le fouet',
      drop: 'Lâcher le fouet',
      off: "Le fouet a besoin des animations, désactivées dans les réglages du système (Windows : Accessibilité > Effets visuels > Effets d'animation)"
    },
  }
};
