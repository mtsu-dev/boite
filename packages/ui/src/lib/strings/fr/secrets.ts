import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  secrets: {
    cardLabel: "Secret demandé par l'agent",
    fieldLabel: 'Valeur de {name}',
    save: 'Envoyer',
    saveFor: { once: 'pour un usage', turn: 'pour ce tour', hour: 'pour 1 heure', conversation: 'pour la conversation' },
    size: '{size} sur {max} Kio',
    tooLong: 'Trop long de {over} octets : {max} Kio au plus',
    neverShown: "Jamais montrée à l'agent",
    fieldPlaceholder: "Collez la valeur. Jamais montrée à l'agent.",
    decline: 'Refuser',
    plainLink: 'Réponds depuis le PC ou en HTTPS',
    saved: '{name} envoyé pour un usage unique',
    keptUntil: "{name} gardé jusqu'à {time}",
    keptTurn: '{name} gardé pour ce tour',
    keptConversation: '{name} gardé pour cette conversation',
    erased: '{name} effacé',
    revoke: 'Révoquer',
    revokeLabel: 'Effacer {name} maintenant',
    lifetimeLabel: "Combien de temps l'agent peut s'en servir",
    lifetimes: { once: 'Une fois', turn: 'Ce tour', hour: '1 heure', conversation: 'Conversation' },
    lifetimeNotes: {
      once: 'Un seul usage, dans les 10 minutes et pendant ce tour. En mémoire uniquement.',
      turn: "Autant d'usages que nécessaire jusqu'à la fin de ce tour. En mémoire uniquement.",
      hour: "Autant d'usages que nécessaire pendant une heure. En mémoire uniquement.",
      conversation: "Gardé jusqu'à ce que vous le révoquiez ou archiviez la conversation. En mémoire uniquement."
    },
    heldEmpty: "Aucune conversation ne détient de clé pour l'instant. Un agent en demande une par une carte dans sa conversation.",
    heldListLabel: 'Clés détenues par les conversations',
    heldUntil: "jusqu'à {time}",
    heldTurn: "jusqu'à la fin du tour",
    heldOnce: 'un usage',
    heldConversation: "jusqu'à révocation",
    heldUses: '{count} usages',
    heldUse: '1 usage',
    heldNoUse: '0 usage',
    unknownThread: 'Une autre conversation',
    declined: '{name} refusé',
    cancelled: "{name} : demande close, rien n'est gardé",
    timedOut: 'La demande de {name} a expiré',
    heading: 'Clés pour les agents',
    search: 'Secret Drop et secrets',
    transit: "En mémoire uniquement. Chaque carte fixe combien de temps l'agent peut utiliser sa clé ; l'arrêt de Boite les efface toutes.",
    info: "Secret Drop : quand un agent a besoin d'une clé, une carte vous la demande dans son fil, et vous choisissez combien de temps l'agent peut s'en servir : une fois, pour le tour, pendant une heure ou pour la conversation. L'agent reçoit une référence, jamais la valeur. Boite garde la clé en mémoire uniquement et l'efface à cette limite, quand vous la révoquez ici ou sur la carte, quand la conversation est archivée ou à l'arrêt de Boite. Rien ne reste pour le projet. Un agent peut toujours relire un fichier dans lequel il écrit le secret ; cette valeur peut alors parvenir à son fournisseur. Le masquage fonctionne uniquement dans Boite."
  }
};
