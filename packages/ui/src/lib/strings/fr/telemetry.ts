import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  "telemetry": {
    "heading": "Confidentialité et statistiques",
    "description": "Les statistiques améliorées restent facultatives. Aucun message, nom de projet, chemin, compte ou enregistrement n'est collecté.",
    "choiceNotice": "Votre choix est compté anonymement (sauf pour le refus).",
    "basic": "Compteurs anonymes",
    "basicHint": "Compter les installations actives, lancements, conversations et résultats des tours. Les identifiants d'usage changent chaque jour ; un identifiant distinct compte uniquement les installations.",
    "enhanced": "Statistiques améliorées",
    "enhancedHint": "Partager les modèles publics choisis, le niveau de raisonnement, les modes de vitesse et de permission, les durées et les volumes de jetons avec un identifiant aléatoire stable. Les modèles privés sont regroupés sous « autre ». Désactiver demande la suppression du profil et de ses événements.",
    "unconfigured": "Cette version n'a pas de relais statistique configuré. Rien n'est envoyé.",
    "undecided": "Rien n'est envoyé tant que vous n'avez pas choisi.",
    "pending": "Suppression en attente. Boite réessaie en arrière-plan. Une fois la demande acceptée par le relais, la suppression peut prendre un moment.",
    "export": "Exporter mes statistiques",
    "retry": "Réessayer la suppression",
    "relayDown": "Le relais statistique n'a pas répondu. Boite continue d'essayer en arrière-plan ; réessayez plus tard.",
    "ask": {
      "title": "Aider à améliorer Boite ?",
      "body": "Des compteurs anonymes nous disent quoi corriger en premier. Vos messages, fichiers et comptes ne quittent jamais cet ordinateur. Rien n'est envoyé tant que vous n'avez pas choisi.",
      "label": "Statistiques d'usage",
      "basic": "Compteurs seulement",
      "enhanced": "Compteurs et modèles",
      "off": "Aucune statistique"
    }
  }
};
