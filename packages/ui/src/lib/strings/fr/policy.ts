import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  policy: {
    managed: 'Géré par votre organisation',
    lockedHint: 'Géré par votre organisation. La clé {key} de {file} fixe ce réglage, seul un administrateur peut la changer.',
    heading: 'Géré par votre organisation',
    info: 'Un administrateur a posé une politique sur cette machine. Chaque réglage listé ici est verrouillé sur la valeur affichée. Tout le reste reste à vous.',
    file: 'Fichier de politique',
    lockedOne: '1 verrouillé',
    lockedMany: '{count} verrouillés',
    groups: {
      privacy: 'Confidentialité',
      updates: 'Mises à jour',
      providers: 'Fournisseurs',
      tools: 'Outils',
      network: 'Réseau'
    },
    none: 'Le fichier ne verrouille rien.',
    failedClosed: 'Le fichier est illisible : chaque réglage qu\'il peut verrouiller prend sa valeur la plus stricte jusqu\'à sa correction.',
    problemsOne: 'La politique de votre organisation a un problème',
    problemsMany: 'La politique de votre organisation a {count} problèmes',
    closedTitle: 'La politique de votre organisation est illisible',
    problemsInfo: 'Boite applique chaque clé valide et garde la valeur la plus stricte pour les autres. Envoyez le détail à votre administrateur.',
    details: 'Détails',
    expected: 'attendu {expected}',
    providerOff: 'Désactivé par votre organisation',
    quotasOff: 'Votre organisation a désactivé la lecture des quotas sur cette machine : aucune limite n\'est lue pour vos comptes.',
    browserOff: 'Votre organisation a désactivé le navigateur des agents sur {machine}.',
    keys: {
      analytics: 'Statistiques d\'usage',
      'updates.app': 'Mises à jour de l\'app',
      'updates.server': 'Mises à jour du serveur',
      'updates.agents': 'Mises à jour des agents',
      'providers.allow': 'Fournisseurs autorisés',
      'providers.deny': 'Fournisseurs bloqués',
      gateway: 'Passerelle d\'abonnement',
      'gateway.allowedBaseUrls': 'Adresses de passerelle autorisées',
      quotaReads: 'Lecture des quotas',
      'plugins.install': 'Installation d\'extensions',
      'plugins.recommended': 'Vérification des extensions recommandées',
      issueReports: 'Signalements de bug',
      dictation: 'Dictée',
      'previews.remoteResources': 'Ressources distantes dans les aperçus',
      agentBrowser: 'Navigateur des agents',
      'agentBrowser.searchUrl': 'Recherche de la barre d\'adresse',
      agentDesktop: 'Bureau des agents',
      'network.lan': 'Accès au réseau local',
      'network.tailscaleServe': 'HTTPS Tailscale',
      'network.groups': 'Groupes',
      'network.contacts': 'Contacts',
      'network.push': 'Notifications push',
      pullRequests: 'Pull requests',
      mcp: 'Serveurs MCP gérés par Boite',
      modelPrices: 'Mise à jour des prix des modèles',
      mailTriggers: 'Déclencheurs Mail',
      mochiRemoteAccess: 'Accès à distance aux mochis'
    },
    values: {
      // Beside labels of every gender and number ("Mises à jour de l'app", "Fournisseurs autorisés"): a word that agrees with all.
      on: 'Oui',
      off: 'Non',
      basic: 'Basiques au plus',
      check: 'Vérification seule',
      auto: 'Automatique',
      local: 'Moteurs locaux seulement',
      none: 'Aucun',
      locked: 'Verrouillé'
    }
  }
};
