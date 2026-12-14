import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  controls: {
    heading: 'Boutons',
    headingHint: 'Choisissez un ensemble en haut, ou activez et masquez un bouton ci-dessous, un par un. Un bouton masqué reste accessible depuis la palette de commandes et les raccourcis clavier.',
    preset: 'Afficher',
    everyday: 'L\'essentiel',
    developer: 'Tous les boutons',
    custom: 'Mes choix',
    presetResult: {
      everyday: 'Les boutons les plus utilisés. Les autres restent dans les menus et la palette.',
      developer: 'Chaque bouton optionnel, à chaque endroit ci-dessous.',
      custom: 'Votre propre sélection, réglée ci-dessous. Choisissez un ensemble pour repartir de zéro.'
    },
    shownCount: '{shown} sur {total} affichés',
    header: 'En-tête de la conversation',
    composer: 'Barre de saisie',
    sidebar: 'Barre latérale',
    panel: 'Menu du panneau latéral',
    branch: 'Branche',
    context: 'Jauge de contexte',
    hide: 'Masquer ce bouton',
    customize: 'Personnaliser',
    allHidden: 'Toutes les cartes sont masquées sur cet appareil.'
  }
};
