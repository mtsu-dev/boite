import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  mobile: {
    clearSearch: 'Effacer la recherche',
    showBranch: 'Afficher la branche {branch}', hideBranch: 'Masquer la branche {branch}',
    atWork: '{count} en cours', atWorkFilter: 'Afficher seulement les conversations en cours',
    draftTitle: 'Que voulez-vous faire ?', draftHint: 'Lancez une tâche, posez une question ou reprenez votre travail.',
    pairTitle: 'Votre Boite, sur votre téléphone',
    pairBody: 'Sur l’une de vos machines, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil, puis scannez son QR code ici.',
    pairInstalled: 'Vous venez d’installer Boite ? Ajoutez-la ici aussi : sur iPhone, l’application garde sa connexion séparément du navigateur.',
    pairPrivacy: 'Le QR code ne sert qu’une fois et expire en quelques minutes. Ce téléphone atteint ensuite toutes les machines du groupe.',
    scanInApp: "Utilisez le bouton Scanner ici plutôt que l'app Appareil photo : celle-ci ouvre le lien dans Safari, qui garde sa propre connexion.",
    pairingRequired: 'Ajouter cette application à votre groupe',
    offlineTitle: 'En attente de votre ordinateur',
    offlineBody: 'Gardez Boite ouverte sur votre ordinateur et vérifiez votre connexion. Si vous utilisez Tailscale, gardez-le connecté sur les deux appareils.',
    troubleshoot: 'Dépanner', troubleshootSteps: 'Vérifications de la connexion',
    checkNearby: 'Appareils à proximité',
    checkNearbyHint: 'Dans les paramètres Android : Applications, puis votre navigateur ou l’app Boite, celle qui ouvre Boite, Autorisations, Appareils à proximité si la ligne existe, Autoriser.',
    checkReach: 'Joindre {host}', checkOpen: 'Ouvrir',
    checkReachHint: 'Ouvrez-la dans un onglet du navigateur. Si la page ne charge pas, ce téléphone ne joint pas la machine : vérifiez Tailscale, le VPN ou le Wi-Fi.',
    emptyTitle: 'Commencez une conversation',
    emptyBody: 'Confiez une tâche à un agent. Vos conversations apparaîtront ici.',
    emptyActivity: 'Rien en attente',
    nothingNeedsYou: 'Rien ne vous attend',
    computer: 'Ordinateur connecté',
    pairAgain: 'Rajouter',
    settingsPhone: 'Notifications',
    settingsLeave: 'Retour',
    contactsLeave: 'Retour',
    settingsBack: 'Retour aux réglages',
    /** Activity's second line: why the thread is listed. */
    feed: { needs: 'En attente de vous :', run: 'Veut lancer :', helperAsks: '{title} vous attend', updates: 'Terminés par leur agent', markAllRead: 'Marquer les actus lues', verb: { answer: 'Répondre', review: 'Examiner', deny: 'Refuser', skip: 'Passer' } },
    navigation: 'Navigation', activity: 'Activité',
    /** The bottom bar's quotas place, and what its dot says once an account runs low or out. */
    limits: 'Limites', limitsLow: 'Un compte est presque à court', limitsOut: 'Un compte est à court',
    waitingElsewhere: '{count} en attente de vous',
    search: 'Trouver une conversation', noThreads: 'Aucune conversation ne correspond.'
  }
};
