import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  whips: {
    button: 'Fouet',
    show: 'Voir le compteur du fouet',
    hide: 'Retour à la consommation',
    total: { one: '{count} coup de fouet en {days} jours', many: '{count} coups de fouet en {days} jours' },
    today: 'Aujourd\'hui',
    bestDay: 'Record',
    streak: 'Série',
    streakDays: { one: '{count} jour', many: '{count} jours' },
    allTime: 'Depuis toujours',
    none: 'Aucun',
    series: 'Coups',
    chartLabel: 'Coups de fouet par jour',
    threads: 'Conversations les plus fouettées',
    models: 'Modèles les plus fouettés',
    top: 'Cible préférée',
    cracks: { one: '{count} coup', many: '{count} coups' },
    lastCrack: 'dernier {when}',
    unattributed: { one: '{count} coup sans conversation ouverte', many: '{count} coups sans conversation ouverte' },
    empty: 'Aucun coup en {days} jours. Lancez le fouet depuis les commandes du bas et faites-le claquer sur une conversation : chaque coup arrive ici.',
    loading: 'Lecture des coups',
    unsupported: 'Cette machine ne compte pas encore les coups de fouet. Mettez Boite à jour dessus.',
    open: 'Ouvrir {thread}'
  }
};
