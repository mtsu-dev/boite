import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  permissionModeLine: {
    default: 'Lit librement, demande avant d\'écrire ou d\'exécuter',
    acceptEdits: 'Modifie librement, demande avant les commandes',
    bypassPermissions: 'Lance tout, sauf ce que l\'agent juge risqué',
    yolo: 'Approuve tout, même ce qui est risqué',
    plan: 'Planifie seulement, ne change rien',
    dontAsk: 'Refuse tout ce qui demanderait une autorisation'
  }
};
