import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  presence: {
    title: 'Statut Discord',
    hint: 'Affiche « Joue à Boite » dans votre profil Discord, avec ce que font vos agents : combien d\'agents et de sous-agents travaillent, les jetons dépensés aujourd\'hui et depuis combien de temps. Marche avec Discord, Vesktop, Legcord et les autres clients qui lisent ce statut, et avec toute application qui lit le même canal, comme les passerelles vers Fluxer. Application de bureau seulement',
    show: 'Afficher dans Discord',
    effect: 'Votre profil Discord montre ce que font vos agents tant que l\'application de bureau est ouverte',
    showProjects: 'Afficher le nom des projets',
    showProjectsHint: 'Vos amis voient sur quel projet travaillent les agents. Désactivé : seulement combien d\'agents et de sous-agents travaillent',
    showWhips: 'Afficher les coups de fouet du jour',
    showWhipsHint: 'Vos amis voient combien de fois vous avez fait claquer le fouet aujourd\'hui, sur toutes vos machines. Le compteur repart à zéro à minuit ; Consommation, Fouet garde chaque jour',
    preview: 'Ce que voient vos amis, toujours en anglais',
    playing: 'Joue à',
    elapsed: '{time} écoulées',
    none: 'Aucune application de discussion n\'écoute sur cet ordinateur. Ouvrez Discord, Vesktop ou un autre client qui affiche ce statut : il apparaît en moins de 15 secondes.',
    shownIn: 'Affiché dans {apps}',
    unnamed: 'un client sans nom de compte',
    elsewhere: 'S\'affiche seulement depuis l\'application de bureau, connectée au Boite de cet ordinateur'
  }
};
