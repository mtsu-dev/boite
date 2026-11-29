import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  presence: {
    idle: 'Inactif',
    agent: '1 agent',
    agents: '{count} agents',
    subagent: '1 sous-agent',
    subagents: '{count} sous-agents',
    onProject: '{counts} sur {project}',
    onProjectMore: '{counts} sur {project} +{more}',
    tokensToday: '{tokens} tokens brûlés aujourd’hui',
    button: 'Découvrir Boite',
    showProjects: 'Afficher le nom des projets',
    showProjectsHint: 'Vos amis voient sur quel projet travaillent les agents. Désactivé : seulement combien d’agents et de sous-agents travaillent',
    preview: 'Ce que voient vos amis',
    playing: 'Joue à',
    elapsed: '{time} écoulées',
    none: 'Aucune application de discussion n’écoute sur cet ordinateur. Ouvrez Discord, Vesktop ou un autre client qui affiche ce statut : il apparaît en moins de 15 secondes',
    shownIn: 'Affiché dans {apps}',
    unnamed: 'un client sans nom de compte',
    elsewhere: 'S’affiche seulement depuis l’application de bureau, connectée au Boite de cet ordinateur'
  }
};
