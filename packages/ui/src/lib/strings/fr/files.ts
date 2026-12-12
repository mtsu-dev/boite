import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  files: {
    tree: 'Fichiers du répertoire de travail',
    noRoot: 'Aucun répertoire de travail',
    filter: 'Filtrer',
    filterHint: 'Restreindre les lignes des dossiers ouverts : un dossier fermé n’est pas parcouru',
    reading: 'Lecture de ce dossier',
    empty: 'Le dossier de cette conversation est vide',
    noMatch: 'Aucune ligne des dossiers ouverts ne correspond. Ouvrez un dossier pour le parcourir aussi.',
    failed: 'Ce dossier est illisible. {reason}',
    capped: 'Seules les {count} premières entrées de ce dossier sont listées.',
    readFailed: 'Ce fichier est illisible. {reason}',
    notFound: 'Fichier introuvable',
    notFoundDetail: 'Boite a cherché {path} dans {folder}.',
    notRegular: 'Ce fichier ne peut pas être ouvert',
    notRegularDetail: "{path} n’est pas un fichier ordinaire : un socket, un tube ou un périphérique n’a pas de texte à montrer.",
    writeFailed: "Ce fichier n'a pas pu être enregistré. {reason}",
    writeDenied: "Votre compte n'a pas le droit de le modifier.",
    readDenied: "Votre compte n'a pas le droit de le lire.",
    readingFile: 'Lecture de ce fichier',
    noFile: 'Cet onglet ne porte aucun chemin',
    truncated: "Ce fichier a été coupé à sa limite de taille : ce qui suit n'est pas le fichier entier et ne peut pas être enregistré.",
    readOnly: "Enregistrer un fichier appartient au propriétaire, celui-ci s'ouvre donc en lecture seule.",
    saving: 'Enregistrement',
    unsaved: 'Modifications non enregistrées',
    discardOne: 'Fermer {name} sans enregistrer ?',
    discardMany: 'Fermer {count} fichiers sans enregistrer ?',
    discardBody: 'Le texte saisi depuis le dernier enregistrement sera perdu.',
    discardConfirm: 'Fermer sans enregistrer',
    editorLabel: 'Contenu du fichier',
    zoomIn: 'Agrandir',
    zoomOut: 'Réduire',
    fit: 'Ajuster',
    actual: '1:1',
    natural: '{width} x {height}',
    picture: "L'image de ce fichier",
    download: 'Télécharger ce fichier',
    binary: 'Rien ici ne se lit comme du texte.',
    archive: 'Un fichier compressé : téléchargez-le pour le décompresser.'
  }
};
