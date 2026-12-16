import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  providerSettings: {
    heading: 'Fournisseurs',
    intro: "Un agent est le programme d'IA qui travaille dans vos conversations, comme Claude Code ou Codex ; chaque fournisseur ici en apporte un. Un agent déjà connecté sur cet ordinateur est repris tout seul.",
    step: {
      installing: 'Installation',
      install: 'Pas installé',
      repair: 'Des fichiers installés manquent',
      manual: 'Pas installé',
      'signing-in': 'Connexion',
      'sign-in': 'Pas connecté',
      external: 'Pas connecté',
      ready: 'Prêt'
    },
    accountsCount: '{count} comptes',
    freeModels: 'modèles gratuits',
    freeHint: '{provider} répond avec ses modèles gratuits, sans compte. Connectez-vous pour utiliser votre abonnement ou votre clé.',
    thenSignIn: 'La connexion démarre à la fin du téléchargement.',
    manualHint: '{provider} vient avec son propre installateur. Lancez-le, puis revenez : Boite le trouve tout seul.',
    externalHint: '{provider} se connecte depuis sa propre application. Connectez-vous là-bas, puis vérifiez à nouveau.',
    needs: {
      claude: 'Demande un abonnement Claude ou une clé d\'API Anthropic.',
      codex: 'Demande un abonnement ChatGPT ou une clé d\'API OpenAI.',
      opencode: 'Fait tourner des modèles gratuits sans compte. Une connexion ou une clé en ajoute d\'autres.',
      'opencode-v2': 'Fait tourner des modèles gratuits sans compte. Une connexion ou une clé en ajoute d\'autres.',
      muse: 'Demande une connexion, lancée depuis Boite.',
      antigravity: 'Connexion avec un compte Google personnel.',
      grok: 'Demande une connexion xAI, lancée depuis Boite.',
      hermes: 'Demande un modèle et sa clé, saisis dans Boite.',
      vibe: 'Demande une connexion Mistral dans un navigateur, ou une clé Vibe.',
      pi: 'Demande une connexion ou une clé, choisie avec /login dans le terminal de Boite.',
      echo: 'Ne demande rien : il répète votre message, pour essayer Boite.'
    } as Record<string, string>,
    setup: "Instructions d'installation",
    refresh: 'Vérifier à nouveau',
    details: 'Détails',
    isolated: 'Compte Boite',
    default: 'Votre connexion en ligne de commande',
    reconnect: 'Se reconnecter',
    check: 'Vérifier la connexion',
    connectionOk: 'Connecté',
    checking: 'Vérification',
    accountName: 'Nom du compte',
    revealEmail: 'Afficher le mail',
    deviceHint: 'Saisissez ce code sur la page de connexion. Boite attend la fin de la connexion.',
    addAccount: 'Ajouter un autre compte',
    useCli: 'Utiliser mon login en ligne de commande',
    useLocalCli: 'Utiliser le CLI local',
    enterprise: 'Gemini Enterprise',
    enterpriseHint: "Connectez-vous d'abord à Gemini Enterprise avec agy sur cette machine. Boite lance agy acp avec cette connexion et ses réglages. Vos comptes personnels restent séparés.",
    agyPath: 'Chemin complet vers agy',
    executable: 'Lancé depuis',
    accounts: 'Comptes',
    installation: 'Installation',
    managedCopy: 'Copie de Boite',
    addHeading: 'Ajouter un agent',
    offHeading: 'Désactivés',
    off: 'Désactivé',
    experimental: 'Expérimental',
    obsolete: 'Obsolète',
    replacedBy: 'Remplacé par {name}',
    /** The switch's accessible name: `{provider}` is the provider's own name. */
    enable: 'Utiliser {provider}',
    enableHint: "Désactivé, Boite ne lance rien de ce fournisseur et aucune liste ne le propose. Ses comptes et ses conversations sont conservés.",
    /** Beside the switch of an agent turned on but not installed yet. */
    offeredOnceInstalled: 'Proposé une fois installé',
    /** A thread whose provider is off: the owner's composer chip and the sentence behind it. */
    turnOn: 'Activer',
    threadOff: '{provider} est désactivé. Activez-le, ou choisissez un autre modèle, pour continuer cette conversation.',
    /** The same chip where nobody here may turn it on (a paired device, the admin policy). */
    threadOffLocked: '{provider} est désactivé sur cette machine. Choisissez un autre modèle pour continuer cette conversation.',
    defaultModel: 'Modèle par défaut',
    checkUpdates: 'Rechercher des mises à jour',
    updating: 'Mise à jour en cours'
  }
};
