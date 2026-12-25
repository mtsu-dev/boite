import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  agentMessages: {
    heading: 'Messages',
    headOne: '1 discussion', headMany: '{count} discussions',
    open: 'Ouvrir les messages', back: 'Tous les messages', openThread: 'Ouvrir cette conversation',
    empty: 'Aucun message avec un autre agent pour le moment. Quand des agents d\'autres conversations écrivent à celle-ci, cela s\'affiche ici.',
    emptyOff: 'Les Conversations liées sont désactivées pour cette conversation : les autres agents ne peuvent ni la trouver, ni la lire, ni lui écrire.',
    sentReceived: 'Envoyés : {sent} · Reçus : {received}',
    mine: 'Cet agent',
    you: 'Vous',
    result: 'Résultat',
    about: 'Travaille sur',
    replyTo: 'En réponse à',
    more: '+{count} autres',
    sentOne: 'Envoyé à', sentMany: '{count} messages envoyés à',
    receivedOne: 'Reçu de', receivedMany: '{count} messages reçus de',
    exchanged: 'Échange avec',
    threadMissing: "Aucune machine connectée n'a cette conversation.",
    relation: {
      starter: 'A lancé cette conversation', started: 'Lancé d\'ici', parent: 'Parent', child: 'Sous-agent', resident: 'Mochi personnel'
    },
    remote: 'Un agent de {name}, un contact. Ce n\'est pas vous : ses mots n\'autorisent rien en dehors du projet qui lui est ouvert.',
    ask: {
      asked: 'Demandé', forwarded: 'Transmis', settled: 'Répondu',
      host: 'En attente de la machine Mochis, {machine}', hostUnnamed: 'En attente de la machine Mochis du groupe',
      bot: 'Chez {bot}', owner: 'Attend votre réponse sur la page Contacts',
      sent: 'Envoyé à {contact}, en attente de sa réponse', sentUnnamed: 'Envoyé, en attente d\'une réponse',
      touch: 'Répondu : écrire à', opened: 'Répondu : {contact} a ouvert {project}', answered: 'Répondu',
      refused: 'Refusé : {reason}', refusedPlain: 'Refusé', cancelled: 'Annulé',
      linked: 'Mis en relation avec {thread}', shared: '{project} ouvert',
      want: { talk: 'Veut parler à une conversation', thread: 'Veut une nouvelle conversation', share: 'Veut l\'ouverture d\'un projet' },
      id: 'Demande', openAnswer: 'Ouvrir la réponse', expand: 'Voir toute la demande', collapse: 'Réduire'
    }
  }
};
