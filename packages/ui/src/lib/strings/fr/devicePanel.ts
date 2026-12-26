import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  devicePanel: {
    cover: 'Cet agent contrôle un appareil sur {machine}', coverHint: 'Rien n\'est diffusé vers cet appareil avant que vous l\'affichiez.',
    show: 'Afficher', hide: 'Masquer', hideHint: 'Arrêter de regarder et recouvrir la vue',
    empty: "Aucun appareil n'est ouvert dans cette conversation. Appuyez sur Ouvrir sur un appareil ci-dessous, ou demandez à l'agent d'en ouvrir un.",
    emptyNone: "Aucun appareil n'est ouvert dans cette conversation.",
    missing: {
      'android-sdk': "Android : Android Studio n'est pas installé sur {machine}. Installez-le sur cette machine, puis appuyez sur Actualiser.",
      'android-platform-tools': "Android : le SDK Android de {machine} n'a pas les Platform-Tools. Ajoutez-les dans le SDK Manager d'Android Studio, puis appuyez sur Actualiser.",
      'android-emulator': "Android : pas d'Android Emulator sur {machine}, seuls les téléphones branchés et les émulateurs déjà lancés sont listés. Ajoutez-le dans le SDK Manager d'Android Studio.",
      macos: 'iOS : les simulateurs iOS ne tournent que sur un Mac avec Xcode.',
      xcode: "iOS : Xcode n'est pas installé sur {machine}. Installez-le sur ce Mac depuis l'App Store, puis appuyez sur Actualiser."
    },
    onMachine: 'Sur {machine}', add: 'Ouvrir un appareil',
    none: 'Aucun simulateur ni émulateur trouvé sur {machine}.',
    starting: 'Démarrage de {name}. Cela peut prendre une minute.', failed: "{name} n'a pas démarré",
    stopped: 'Éteint', running: 'Allumé', booting: 'Démarrage',
    viewOnly: "Lecture seule. L'agent pilote les simulateurs iOS avec xcrun simctl.",
    back: 'Retour', home: 'Accueil', recents: 'Applications récentes', rotate: 'Pivoter', power: "Bouton d'alimentation", enter: 'Entrée', backspace: 'Effacer le caractère précédent',
    text: 'Écrire dans le champ actif', send: 'Envoyer le texte', ascii: "Seuls les caractères ASCII imprimables atteignent l'appareil.",
    screenshot: "Enregistrer une capture d'écran", close: 'Fermer {name}', shutdown: 'Éteindre',
    interact: "Touchez ou glissez sur l'écran de l'appareil", interactDesk: "L'écran de l'appareil : cliquez dessus, puis écrivez",
    deskHint: "Cliquez sur l'écran, puis écrivez. Glissez pour balayer, défilez à la molette, Échap revient en arrière. Coller écrit le presse-papiers ; copier depuis l'appareil n'est pas disponible.", image: 'Vue en direct de {name}', gesture: 'Touchez pour appuyer. Glissez pour balayer.',
    deskHintLive: "Cliquez sur l'écran, puis écrivez. Glissez pour balayer, défilez à la molette, Échap revient en arrière. Coller envoie le contenu de votre presse-papiers à l'appareil et le colle ; Ctrl+C copie ici la sélection de l'appareil.",
    streamOff: "Captures d'écran : le flux en direct est désactivé dans Réglages > Système.",
    streamDecoder: "Captures d'écran : ce navigateur ne peut pas décoder la vidéo en direct.",
    streamFailed: "Captures d'écran : le flux en direct s'est arrêté. {reason}",
    copy: "Copier la sélection de l'appareil", copied: "Copié depuis l'appareil", copyEmpty: "Rien n'est sélectionné sur l'appareil"
  }
};
