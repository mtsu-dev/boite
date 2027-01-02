import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  screenPanel: {
    empty: "Rien à l'écran pour l'instant. Dès que l'agent lance un jeu ou un programme, il s'affiche ici.",
    ended: "{title} est terminé. Le suivant s'affichera ici tout seul.",
    starting: "L'image arrive",
    failed: "L'écran ne s'affiche pas : {reason}. Boite réessaie tout seul.",
    image: 'Écran en direct de {title}',
    watching: 'Vous regardez', yours: 'Vous avez la main', theirs: 'Piloté depuis un autre appareil',
    take: 'Prendre la main', give: 'Rendre la main',
    desk: "Toutes les touches vont à l'écran. Appuyez deux fois sur Échap pour rendre la main.",
    away: "Cliquez sur l'écran pour y écrire de nouveau.",
    touch: "Touchez l'écran pour cliquer, glissez pour déplacer.",
    escape: 'Échap', space: 'Espace', up: 'Haut', down: 'Bas', left: 'Gauche', right: 'Droite'
  }
};
