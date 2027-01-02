import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  contextMode: {
    light: 'Léger',
    neutral: 'Neutre',
    custom: 'Sur mesure',
    rules: 'règles',
    heading: 'Contexte {label}',
    without: 'Démarré sans : {parts}.',
    partly: "Démarré avec une partie de ses {parts} : l'agent ne peut pas retirer le reste.",
    instructions: "fichiers d'instructions",
    guides: 'guides Boite et cerveau',
    mcp: 'serveurs MCP',
    hooks: 'hooks',
    tools: 'Outils : {tools}.',
    optionalTools: 'Outils : tous sauf les optionnels.',
    withRules: 'Ses règles : {rules}'
  }
};
