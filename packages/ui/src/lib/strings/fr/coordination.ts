import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  coordination: {
    options: 'Réglages avancés',
    heading: 'Conversations liées', off: 'Désactivée', on: 'Activée',
    summaryOff: 'Les autres agents ne peuvent ni trouver, ni lire, ni contacter cette conversation.',
    summaryOn: 'Les agents de cette machine et des machines liées peuvent trouver cette conversation, la lire et lui écrire.',
    summaryLocal: 'Les agents de ce projet sur cette machine peuvent trouver cette conversation, la lire et lui écrire.',
    ownerOnly: 'Seul le propriétaire peut modifier la coordination. Cet appareil peut consulter les contacts et les échanges.',
    resources: 'Ressources et responsabilités', resourcesPlaceholder: "Ce que cet agent gère, peut expliquer ou doit éviter",
    remote: 'Entre projets et machines', remoteHint: 'Permettre aux agents des autres projets et des machines liées de trouver cette conversation, de la lire et de lui écrire. Les deux conversations doivent activer ce choix. Il ne fait que restreindre Réglages > Général > Autres conversations qu\'un agent atteint, sans jamais l\'élargir.',
    pause: 'Suspendre la coordination', resume: 'Reprendre la coordination', paused: 'Suspendue',
    headerPaused: 'Les conversations liées sont en pause. Ouvrez Conversations liées pour les reprendre.',
    pauseHint: 'Suspend la remise automatique des messages jusqu\'à ce que vous repreniez la coordination.',
    sends: '{used} envois sur {limit} cette heure', wakes: 'D\'autres agents ont réveillé cette conversation {used} fois sur {limit} cette heure', receives: "Les destinataires acceptent jusqu'à {limit} messages par heure.",
    sent: '{used} messages envoyés cette heure', woken: 'D\'autres agents ont réveillé cette conversation {used} fois cette heure',
    directory: 'Contacts autorisés', directoryEmpty: 'Aucun contact pour le moment. Les autres conversations que cette conversation peut atteindre apparaissent ici dès que leurs Conversations liées sont activées.', unavailable: 'Contacts indisponibles',
    machineNotConnected: 'Connectez cette machine dans les réglages pour ouvrir sa conversation.',
    status: {
      queued: "En attente d'envoi", received: 'Reçu par le cœur destinataire', delivered: "Transmis à l'agent destinataire",
      uncertain: 'Transmission incertaine. Boite ne la réessaiera pas.', expired: 'Expiré', rejected: 'Refusé'
    },
    bubbleStatus: {
      queued: 'En attente', received: 'En attente', delivered: 'Envoyé', uncertain: 'Non confirmé', expired: 'Expiré', rejected: 'Échec'
    }
  }
};
