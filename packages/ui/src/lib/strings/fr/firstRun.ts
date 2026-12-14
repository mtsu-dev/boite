import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  firstRun: {
    welcome: 'Boite fait travailler vos agents IA sur vos propres machines.',
    heading: 'Ajouter un projet',
    add: 'Ajouter',
    deviceOlderCore: "Cette machine a une version de Boite trop ancienne pour ajouter un projet depuis cet appareil. Mettez-la à jour dans Réglages, Machines et mises à jour, ou ajoutez le projet depuis l'application de cette machine.",
    pathPlaceholder: 'Chemin absolu du dossier',
    homeTitle: 'Ajouter tout votre dossier personnel ?',
    rootTitle: 'Ajouter tout le disque ?',
    wideBody: "Un agent qui travaille dans ce projet pourrait atteindre tous les fichiers de {path}, vos connexions et vos réglages compris. Un dossier à l'intérieur suffit en général.",
    wideConfirm: 'Ajouter quand même',
    agents: 'Agents',
    steps: 'Pour commencer',
    stepConnect: 'Connectez un agent que vous utilisez déjà',
    stepProject: 'Ouvrez un dossier de projet',
    stepTask: 'Décrivez une tâche, l\'agent s\'en charge',
    installed: 'Installé',
    others: 'Autres agents',
    otherMachine: 'Connecter un autre ordinateur ou un téléphone',
    marks: 'Dans vos listes, chaque conversation porte son état',
    /** What each mark of the legend asks of you, beside its word. */
    marksWaiting: 'Une réponse ou une permission vous attend',
    marksWorking: 'L\'agent y travaille',
    marksFailed: 'Il s\'est arrêté : ouvrez-le pour voir pourquoi',
  }
};
