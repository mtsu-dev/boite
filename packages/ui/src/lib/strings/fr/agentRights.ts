import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  agentRights: {
    title: 'Ce qu\'il a le droit de faire',
    hint: 'Une règle par ligne : 8 par liste, 120 caractères par règle au plus. Vous seul les changez ; le mochi les lit comme des consignes.',
    alone: 'Seul',
    ask: 'Vous montre et attend',
    never: 'Jamais, même avec votre feu vert',
    placeholder: 'Une règle par ligne',
    empty: 'Aucune règle pour l\'instant : il fait comme avant.',
    propose: 'Partir des listes proposées',
    problems: {
      count: '{count} règles ici : gardez-en {max} au plus, une par ligne.',
      long: 'Une règle tient en {max} caractères au plus : raccourcissez la plus longue.',
      twice: '« {line} » figure deux fois : gardez-la une seule fois.',
    },
    proposed: {
      alone: ['lire', 'chercher', 'préparer un correctif ou un brouillon', 'commiter en local'],
      ask: ['pousser', 'fusionner', 'envoyer un message ou un mail', 'écrire sur un service extérieur', 'toucher un serveur', 'dépenser'],
      never: ['force-push', 'supprimer une conversation', 'lire un mot de passe'],
    },
  }
};
