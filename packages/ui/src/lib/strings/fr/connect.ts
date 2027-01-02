import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  connect: {
    button: 'Connecter un agent',
    title: 'Connecter un agent',
    intro: "Un agent est le programme d'IA qui travaille dans vos conversations, comme Claude Code ou Codex. Choisissez celui d'un abonnement que vous avez déjà : Boite installe ce qu'il faut et ouvre sa page de connexion.",
    more: 'Autres agents',
    plan: {
      antigravity: "Google personnel ou Gemini Enterprise",
      claude: 'Avec un forfait Claude Pro ou Max',
      codex: 'Avec un forfait ChatGPT',
      opencode: 'Modèles gratuits, sans compte',
      'opencode-v2': 'Modèles gratuits, sans compte',
      dsh: "Avec les modèles DeepSeek de votre Douane"
    },
    otherPlan: 'Avec votre compte {provider}',
    install: 'Installer {provider}',
    repair: 'Réparer {provider}',
    installNote: 'Taille du téléchargement : {size}.',
    signIn: 'Se connecter à {provider}',
    signInNote: 'Votre navigateur ouvre la page de connexion. Revenez ici une fois connecté.',
    manual: "{provider} s'installe avec son propre installateur. Lancez-le, puis vérifiez à nouveau ici.",
    manualOpen: "Ouvrir la page d'installation",
    external: '{provider} se connecte depuis sa propre fenêtre. Connectez-vous là-bas, puis vérifiez à nouveau.',
    gateway: '{provider} passe uniquement par Douane. Activez Douane dans Fournisseurs, puis revenez.',
    gatewayOpen: 'Configurer Douane',
    checkAgain: 'Vérifier à nouveau',
    stillMissing: 'Boite ne trouve toujours pas {provider} sur cette machine.',
    stillSignedOut: 'Boite ne trouve toujours pas de compte connecté pour {provider}.',
    gatewayPending: 'Boite n\'a pas encore trouvé de compte pour {name}. Vérifiez à nouveau pour actualiser la liste des comptes.',
    ready: '{provider} est connecté.',
    readyFree: '{provider} est prêt avec ses modèles gratuits. Aucun compte nécessaire.',
    signInMore: 'Se connecter pour plus de modèles',
    use: 'Utiliser {provider}',
    back: 'Retour',
    device: "Aucun agent n'est encore connecté sur l'ordinateur qui fait tourner Boite. Connectez-en un depuis cet ordinateur.",
    reconnect: 'Se reconnecter',
    signedOut: "{provider} n'est plus connecté"
  }
};
