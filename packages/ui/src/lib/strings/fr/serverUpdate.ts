import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  serverUpdate: {
    heading: 'Serveur',
    updates: 'Mises à jour',
    current: 'À jour',
    waiting: 'En attente de la fin du travail',
    installing: 'Redémarrage du serveur',
    reconnecting: 'Reconnexion',
    progress: 'Téléchargement de la mise à jour du serveur',
    release: 'Nouveautés',
    details: 'Détails',
    timing: 'Le serveur se met à jour et redémarre, et les agents poursuivent leur travail. Une mise à jour d\'agent en cours se termine d\'abord.',
    backup: 'Les conversations et les réglages restent tels quels. Si le démarrage échoue, la version précédente revient.',
    reconnect: 'Les appareils connectés se reconnectent automatiquement.',
    confirmTitle: 'Mettre à jour {machine} ?',
    confirmBody: 'La version {version} s\'installe et le serveur redémarre. Les agents poursuivent leur travail et vos conversations restent telles quelles.',
    manualTitle: 'Mise à jour manuelle',
    docker: 'Après la fin des agents, exécutez ceci dans le dossier Compose :',
    manual: 'Consultez le guide pour mettre à jour cette installation.',
    legacy: 'Une première mise à jour manuelle est nécessaire pour activer ce bouton.',
    guide: 'Guide de mise à jour',
    moved: 'Passé en Release depuis {version} : Nightly demande votre confirmation.',
    movedInstalls: 'La Release s\'installe toute seule.',
    movedWaits: 'Il garde cette version et attend la prochaine Release.'
  }
};
