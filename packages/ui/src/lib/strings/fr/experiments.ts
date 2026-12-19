import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  experiments: {
    'work-details': {
      title: 'Suivi',
      hint: 'Consultez la progression depuis la liste des conversations. Ouvrez le suivi pour voir les tâches, les journaux et les captures'
    },
    'draft-backdrop': {
      title: 'Fond des nouvelles conversations',
      hint: 'Choisissez dans Apparence un fond animé pour les nouvelles conversations. Il reprend votre couleur d’accent et respecte la réduction des animations'
    },
    contacts: {
      title: 'Contacts',
      hint: 'Une page Accueil à côté des conversations, où vous reliez votre Boite à celle d’un autre propriétaire via Tailscale. Un mochi intégré, la Standardiste, porte chaque demande entre vos agents et les siens. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    teams: {
      title: 'Équipes',
      hint: 'Des mochis qui travaillent ensemble dans un salon commun, affiché au-dessus d’eux sur la page Mochis : un message réveille les mochis qu’il nomme, et chacun répond au groupe ou en privé. Vos mochis y écrivent avec boite team. Pas encore prêt pour un usage quotidien'
    },
    'auto-goal': {
      title: 'Objectifs automatiques',
      hint: 'Un long message lance un objectif relu sur lui-même, avec sa checklist et une carte sur le tableau du projet. Retirez l’objectif depuis la barre d’objectif pour l’abandonner. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    'session-import': {
      title: 'Import de sessions',
      hint: 'Ouvrez comme une conversation une session Claude Code ou Codex lancée hors de Boite, depuis la palette de commandes. Pas encore prêt pour un usage quotidien'
    },
    'background-compaction': {
      title: 'Compaction en arrière-plan',
      hint: 'Les compactions automatiques tournent sur une copie de la conversation pendant que l’agent continue, et la conversation passe dessus quand elle est prête. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    'device-stream': {
      title: 'Flux en direct de l’appareil',
      hint: 'Le panneau Appareil affiche en vidéo un téléphone Android branché à cette machine via scrcpy, et lui envoie les touchers, les touches, le texte et le presse-papiers. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    'codex-computer-use': {
      title: 'Codex Computer Use',
      hint: 'Permet aux agents d’utiliser le Codex Computer Use officiel de l’app ChatGPT sur Windows et macOS pour boite desktop ; sous Windows, il prend la souris et le clavier pendant qu’un agent agit. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    'raw-audio': {
      title: 'Audio brut',
      hint: 'Un modèle qui accepte le son reçoit l\'enregistrement lui-même en note vocale, et entend votre ton en plus de vos mots. Choisissez-le par appareil avec Audio brut dans Réglages, Voix. Pas encore prêt pour un usage quotidien'
    },
    'decisions-note': {
      title: 'Choix que vous n’avez pas demandés',
      hint: 'Quand une réponse repose sur un choix que vous n’avez pas demandé, l’agent ajoute une courte note : une pastille sous la réponse qui s’ouvre sur chaque choix et l’autre lecture, que vous mettez dans la zone de saisie d’un appui. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    'project-categories': {
      title: 'Catégories de projets',
      hint: 'Dans l\'ordre personnalisé, rangez vos projets dans des catégories que vous nommez et repliez, à la place des sections En cours, Inactifs et Aucune conversation. Les catégories sont gardées par chaque machine : vos autres appareils et vos agents voient les mêmes. Pas encore prêt pour un usage quotidien'
    },
    'dexter-pointer': {
      title: 'Pointeur Dexter',
      hint: 'Permet aux agents de demander à un serveur Dexter-1 que vous faites tourner de bouger la souris sur le bureau Linux privé de boite desktop, pour une cible que l’arbre d’accessibilité n’atteint pas. Les images de ce bureau partent vers le serveur. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    'panel-apps': {
      title: 'Applications du panneau',
      hint: 'Les agents peuvent créer et mettre à jour des applications HTML dans les onglets du panneau de droite. Chaque application conserve son état. Vous autorisez chaque source de données dans le panneau. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    incidents: {
      title: 'Incidents',
      hint: 'Une liste privée d’incidents par projet, que vous et vos agents signalez, prenez en charge, résolvez avec une explication et rouvrez. Écrivez !12 dans un message pour en désigner un. S’applique à cette machine. Pas encore prêt pour un usage quotidien'
    },
    design: {
      title: 'Canvas design',
      hint: 'Un canvas multi-écrans dans le panneau latéral pour relire des écrans HTML, ajuster les tokens CSS partagés, importer depuis Figma ou Claude Design et épingler des retours dans le chat. Pas encore prêt pour un usage quotidien'
    }
  }
};
