import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  errors: {
    draftStorage: "Cet appareil n'a pas pu enregistrer votre brouillon. Gardez cette fenêtre ouverte et copiez votre texte avant de la fermer.",
    draftAttachment: "Une pièce jointe n'a pas pu être lue depuis le stockage. Rechargez pour la récupérer, ou retirez-la avant l'envoi.",
    draftOverLimit: "Ce brouillon porte plus qu'un message ne peut contenir ({count} pièces jointes, {max} au total), vos autres appareils ne peuvent donc pas le recevoir. Il reste sur cet appareil : retirez des pièces jointes ou découpez-le.",
    filesLoading: "Un fichier est encore en chargement. Répondez une fois qu'il est prêt.",
    prefix: 'Erreur',
    activityUnsupported: "Ce cœur ne gère pas les objectifs ni les boucles. Mettez Boite à jour sur {machine}, puis reconnectez-vous. Votre commande n'a pas été envoyée.",
    pullRequestUnsupported: "Mettez Boite à jour sur la machine qui héberge cette conversation pour afficher sa pull request. Ce cœur ne sait pas encore les chercher.",
    noEndpoint: "Aucun point de connexion n'a pu être résolu.",
    coreStart: "Le cœur de cet ordinateur n'a pas démarré : {reason}",
    coreRetrying: 'Boite réessaie tout seul.',
    coreUnresponsive: 'Boite ne répond plus sur cet ordinateur.',
    forceCoreRestart: 'Forcer le redémarrage',
    forceCoreRestartBody: 'Boite va relancer le moteur local et interrompre les tours en cours. Il reprendra les tours qu’il peut récupérer.',
    connect: 'Connexion au cœur impossible.',
    clipboard: 'Le presse-papiers a refusé le texte.',
    revoked: "Cet appareil a été retiré du groupe. Rajoutez-le avec un nouveau code depuis l'une de vos machines.",
    unpaired: "Cet appareil n'est pas encore dans le groupe de cette machine. Ajoutez-le avec le code d'Ajouter un appareil.",
    olderCore: "Boite sur {machine} est trop ancien pour cette action. Mettez-le à jour dans Réglages, Machines et mises à jour, puis réessayez.",
    olderCoreHere: "Cette machine a une version de Boite trop ancienne pour cette action. Mettez-la à jour dans Réglages, Machines et mises à jour, puis réessayez.",
    notConnected: "{machine} n'est pas connectée. Boite se reconnecte tout seul dès qu'elle répond.",
    notConnectedHere: "Cette machine n'est pas connectée. Boite se reconnecte tout seul dès qu'elle répond.",
    providerOff: "{name} est désactivé sur cette machine. Activez-le dans Réglages, Fournisseurs pour l'utiliser.",
    signedOut: "{name} n'est pas connecté sur cette machine. Connectez-le dans Réglages, Fournisseurs pour l'utiliser.",
    commandNotFound: 'Boite ne trouve pas {command} sur cette machine.',
    launcherScript: "{command} dans le PATH est le script de lancement {launcher} : indiquez le programme qu'il démarre.",
    unanswered: "{machine} n'a pas répondu à temps. Vérifiez la conversation avant de réessayer : c'est peut-être déjà fait.",
    unansweredHere: "Cette machine n'a pas répondu à temps. Vérifiez la conversation avant de réessayer : c'est peut-être déjà fait.",
    unansweredRead: "{machine} n'a pas répondu à temps : la lecture n'a pas abouti. Réessayez dans un instant.",
    unansweredReadHere: "Cette machine n'a pas répondu à temps : la lecture n'a pas abouti. Réessayez dans un instant.",
    dropped: "La connexion à {machine} a été perdue avant sa réponse. Vérifiez si c'est fait avant de réessayer.",
    droppedHere: "La connexion à cette machine a été perdue avant sa réponse. Vérifiez si c'est fait avant de réessayer.",
    threadArchived: 'Cette conversation est archivée. Restaurez-la pour vous en servir à nouveau.',
    deviceHomeFolder: "Un appareil associé ne peut pas ajouter comme projet le dossier personnel, un dossier qui le contient ou la racine d'un disque : ils contiennent toutes les connexions de la machine. Choisissez un dossier à l'intérieur, ou ajoutez celui-ci depuis la machine elle-même.",
    deviceSecretFolder: "Un appareil associé ne peut pas ajouter comme projet un dossier qui contient des clés ou des jetons. Choisissez un autre dossier, ou ajoutez celui-ci depuis la machine elle-même.",
    deviceDataFolder: "Un appareil associé ne peut pas ajouter comme projet le dossier de données de Boite, ni un dossier qu'il contient. Choisissez un autre dossier.",
    pairingLinkSpent: "Ce lien pour ajouter un appareil a déjà servi ou a expiré. Créez-en un nouveau avec Ajouter un appareil sur l'autre machine.",
    pairingLink: "Ce n'est pas un lien pour ajouter un appareil. Copiez le lien affiché par Ajouter un appareil sur l'autre machine ; il commence par http et contient ?grant=."
  }
};
