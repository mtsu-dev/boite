import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  mailAccess: {
    heading: 'Accès à la boîte mail',
    title: 'Connecter votre boîte mail',
    body: 'Boite lit cette boîte en lecture seule et réveille le mochi à chaque nouveau mail. Rien n\'est envoyé, supprimé ni modifié.',
    hint: 'Vous vous connectez sur la page de Google ; le mochi ne voit jamais votre mot de passe.',
    connect: 'Connecter',
    later: 'Pas maintenant',
    opened: 'Terminez sur la page de Google, dans votre navigateur : cette carte se ferme une fois la boîte connectée.',
    elsewhere: 'Connectez-la depuis l\'ordinateur où tourne Boite : la page de Google y renvoie.',
    connected: 'Connectée',
    heldBack: 'Pas maintenant',
    closed: 'Fermée sans réponse',
  }
};
