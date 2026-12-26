import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  agentBrowser: {
    openPage: 'Ouvrir la page',
    background: 'Navigateur Boite en arrière-plan',
    cookies: 'Cookies : {name}',
    changeCookies: 'Changer de cookies et recharger',
    pageLoading: 'Chargement de la page',
    pageError: 'La page a renvoyé HTTP {status}',
    scriptsFailed: 'Scripts en échec : {count}',
    cover: 'Cet agent contrôle un navigateur sur {machine}', coverHint: 'Rien n\'est diffusé vers cet appareil avant que vous l\'affichiez.',
    show: 'Afficher', hide: 'Masquer', hideHint: 'Arrêter de regarder et recouvrir la vue',
    none: 'L\'agent n\'a pas de navigateur ouvert', noneHint: 'Il apparaît ici quand l\'agent ouvre une page.',
    unavailable: 'Pas de navigateur d\'agent sur {machine}', tabs: 'Onglets de l\'agent', untitled: 'Page sans titre',
    newTab: 'Nouvel onglet', closeTab: 'Fermer {name}', newTabHint: 'Ouvrez une page dans le navigateur de cette conversation sur {machine}. L\'agent la voit et peut s\'en servir.',
    tabLimit: 'Une conversation a au plus {count} onglets de navigateur. Fermez-en un pour en ouvrir un autre.',
    passkeyWaits: 'La page attend une passkey',
    passkeySignIn: '{site} demande une connexion par passkey', passkeyCreate: '{site} veut créer une passkey', passkeyFor: 'Pour {name}',
    passkeySignInHint: 'L\'agent peut se connecter avec une passkey de votre coffre. Annuler la refuse, et le site propose un autre moyen.',
    passkeyCreateHint: 'L\'agent peut laisser le site la créer et la garder dans votre coffre. Annuler la refuse, et le site propose un autre moyen.',
    passkeyLeft: 'Refusée dans {seconds} s sans réponse'
  }
};
