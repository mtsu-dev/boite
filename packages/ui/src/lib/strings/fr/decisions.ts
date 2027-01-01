import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  decisions: {
    diff: 'Modifications',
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
    withdrawn: 'Retirée par le mochi',
    mail: {
      title: 'Installer un déclencheur Mail',
      clientCreate: 'Dans votre compte Google : un projet Google Cloud avec les API Gmail et Gmail MCP activées, et un client OAuth de type « Application Web » pour un agent IA en mode Personnel. Le tout est créé dans le navigateur de Boite, selon les conditions de Google',
      clientExisting: 'Le client OAuth Google que le connecteur Gmail utilise déjà : rien de nouveau dans votre compte Google',
      scope: 'Gmail dans Serveurs MCP, désactivé pour vos conversations. Accès en lecture seule (gmail.readonly) : pas d\'envoi, de suppression ni de modification des libellés',
      scopeConnector: 'Votre connecteur Gmail « {name} », en lecture seule (gmail.readonly) : pas d\'envoi, de suppression ni de modification des libellés',
      mailboxConnected: 'Boîte : le compte Google déjà relié au connecteur Gmail',
      mailboxNew: 'Boîte : le compte Google que vous choisirez sur la page de Google, depuis la carte suivante',
      trigger: 'Déclencheur Mail « {name} » : {filter}, au plus un réveil toutes les {cooldown}',
      filters: { all: 'tous les mails sauf spam, corbeille, brouillons et ce que la boîte envoie', 'no-bulk': 'tous les mails sauf ceux de l\'onglet Promotions de Gmail, les spams, les mails à la corbeille, les brouillons et les mails envoyés depuis cette boîte' },
      prompt: 'Sa consigne ({count} caractères) : « {text} »',
      sorted: 'Tri par {model} : chaque mail est lu seul d\'abord ; dans le doute ou en cas d\'échec, il réveille le mochi. Les mails écartés sont listés et lui sont dits au réveil suivant ; le tri compte dans son budget',
      unsorted: 'Sans tri : chaque mail réveille le mochi',
      notDone: 'Rien d\'autre dans votre compte Google ; aucun mail envoyé, supprimé ni modifié',
    },
  }
};
