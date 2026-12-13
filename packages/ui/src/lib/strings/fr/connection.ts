import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  connection: {
    machine: 'Machine',
    local: 'Cet ordinateur',
    current: 'Machine actuelle',
    machines: 'machines connectées',
    issue: 'à vérifier',
    issues: 'à vérifier',
    manage: 'Gérer les machines',
    folder: 'Dossier',
    browse: 'Parcourir les dossiers',
    nativeBrowse: "Choisir dans l'explorateur Windows",
    parent: 'Dossier parent',
    emptyFolder: 'Aucun sous-dossier',
    folderRefused: {
      missing: "Ce dossier n'existe pas.", 'not-a-folder': "C'est un fichier, pas un dossier.", unreadable: "Boite ne peut pas ouvrir ce dossier.",
      relative: "Saisissez le chemin complet du dossier, depuis la racine du disque.",
      'device-kept': "Un appareil associé ne peut pas ajouter ce dossier : il contient des identifiants ou les données de Boite. Choisissez le dossier du projet lui-même, ou ajoutez celui-ci depuis l'application de cette machine."
    },
    unavailable: 'Connexion impossible',
    idle: 'Non connecté',
    connecting: 'Connexion',
    ready: 'Connecté',
    closed: 'Déconnecté',
    offline: 'Hors ligne',
    lost: 'Connexion perdue',
    /** The remedy beside an offline machine (MachinesPage.svelte): it tries now. */
    reconnect: 'Reconnecter',
    /** A machine named as a place, after a project or a thread (MachinePlace.svelte). */
    onMachine: 'sur {name}',
    nameOffline: '{name} hors ligne',
    label: 'Connexion'
  }
};
