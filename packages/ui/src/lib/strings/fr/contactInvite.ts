import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  contactInvite: {
    start: 'Inviter',
    startTip: 'Crée un lien à usage unique. Boite demande d\'abord où est la personne, et ne partage ni ne publie rien sans votre accord.',
    where: 'Où est la personne ?',
    recommended: 'Recommandé',
    tailnet: 'Déjà sur mon Tailscale',
    tailnetDetail: 'Privé : le lien seul. Rien n\'est partagé ni publié.',
    lan: 'Sur le même Wi-Fi ou réseau filaire',
    lanDetail: 'Privé, sans Tailscale : le lien joint cette machine sur ce réseau local uniquement, chiffré. Il vous faut tous deux cette version de Boite, et rester sur ce réseau pour échanger.',
    other: 'Ailleurs',
    otherDetail: 'Sur un autre tailnet, ou sans Tailscale.',
    noTailnet: 'Cette machine n\'est pas sur Tailscale.',
    lanBlocked: {
      policy: 'Votre administrateur tient cette machine hors du réseau local.',
      bound: 'Cette Boite ne répond que sur l\'adresse avec laquelle elle a été lancée.',
      firewall: 'Windows ferme le réseau local à Boite : autorisez Boite sur les réseaux privés, ou marquez ce réseau comme privé dans les paramètres de Windows.',
      none: 'Cette machine n\'est sur aucun réseau de maison ou de bureau (Wi-Fi ou Ethernet) pour le moment.'
    },
    lanOld: 'Cette Boite est trop ancienne pour inviter quelqu\'un sur le réseau local : mettez-la à jour d\'abord.',
    who: 'Qui a Tailscale ?',
    back: 'Retour',
    both: 'Tous les deux',
    bothDetail: 'La personne a son propre tailnet tailscale.com.',
    me: 'Moi seulement',
    meDetail: 'La personne n\'a pas Tailscale.',
    them: 'La personne seulement',
    themDetail: 'Cette machine n\'a pas Tailscale, ou son tailnet n\'est pas sur tailscale.com.',
    neither: 'Aucun de vous deux n\'a Tailscale : invitez la personne sur le même Wi-Fi ou réseau filaire, ou installez d\'abord Tailscale sur une machine.',
    download: 'Télécharger Tailscale',
    shareOptIn: 'Partager cette machine avec son tailnet via Tailscale. Les ports qu\'elle peut atteindre dépendent de la politique de votre tailnet ; vous pouvez retirer le partage à tout moment dans la console d\'administration de Tailscale.',
    shareMake: 'Partager et copier le lien',
    funnelOptIn: 'Publier les routes de contact de Boite sur internet avec Tailscale Funnel. Rien d\'autre de cette machine n\'est publié, et Boite coupe Funnel dès qu\'aucun contact ni aucune invitation n\'en a besoin.',
    funnelMake: 'Publier et copier le lien',
    theyInvite: 'C\'est la personne qui vous invite : demandez-lui de choisir Inviter, puis Ailleurs, puis Moi seulement, et collez le lien qu\'elle envoie sous Rejoindre un contact.',
    lanMade: 'Joignable sur ce réseau local uniquement, tant que cette invitation ou un contact venu d\'elle en a besoin'
  }
};
