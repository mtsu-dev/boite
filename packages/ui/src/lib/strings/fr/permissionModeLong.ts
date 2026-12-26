import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  permissionModeLong: {
    default: 'Lit librement, demande avant de modifier un fichier ou de lancer une commande',
    acceptEdits: 'Modifie les fichiers librement, demande avant de lancer une commande',
    bypassPermissions: 'Lance tout, sauf ce que l\'agent juge risqué, partout sur cet ordinateur',
    yolo: 'Approuve tout, même ce qui est risqué et qu\'Auto vérifie encore ; vos hooks tournent toujours',
    plan: 'Plan seulement, aucune modification',
    dontAsk: 'Refuser tout ce qui demanderait une autorisation'
  }
};
