import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  decisions: {
    heading: 'À vous de décider',
    goes: 'Voilà exactement ce qui part :',
    notDone: 'Pas fait : {text}',
    go: 'Allez-y',
    review: 'Voir',
    later: 'Pas encore',
    went: 'Feu vert donné',
    heldBack: 'Pas encore',
    dismissed: 'Écartée',
    closed: 'Fermée sans réponse',
    mail: {
      title: 'Installer un déclencheur Mail',
      clientCreate: 'Dans votre compte Google : un projet Google Cloud avec l\'API Gmail activée et un client OAuth Bureau en mode Personnel, créés dans le navigateur de Boite, en acceptant les conditions de Google pour cela',
      clientExisting: 'Le client OAuth Google que Boite détient déjà : rien de nouveau dans votre compte Google',
      scope: 'Accès Gmail en lecture seule (gmail.readonly), gardé par Boite sur cette machine : aucun mail n\'est jamais envoyé, supprimé, archivé ni marqué',
      mailboxConnected: 'Boîte : {address}, déjà connectée',
      mailboxNew: 'Boîte : le compte Google que vous choisirez sur la page de Google, depuis la carte suivante',
      trigger: 'Déclencheur Mail « {name} » : {filter}, au plus un réveil toutes les {cooldown}',
      filters: { all: 'tous les mails sauf spam, corbeille, brouillons et ce que la boîte envoie', 'no-bulk': 'tous les mails sauf promotions, newsletters, spam, corbeille, brouillons et ce que la boîte envoie' },
      prompt: 'Sa consigne ({count} caractères) : « {text} »',
      sorted: 'Tri par {model} : chaque mail est lu seul d\'abord ; dans le doute ou en cas d\'échec, il réveille le mochi. Les mails écartés sont listés et lui sont dits au réveil suivant ; le tri compte dans son budget',
      unsorted: 'Sans tri : chaque mail réveille le mochi',
      notDone: 'Rien d\'autre dans votre compte Google ; aucun mail envoyé, supprimé ni modifié',
    },
  }
};
