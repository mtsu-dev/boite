import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {
  resources: {
    memory: 'Mémoire',
    bar: 'Mémoire de cette machine : {total}',
    barBudget: 'Plafond des agents',
    barCap: 'Une conversation',
    barReserve: 'Gardé libre',
    barHint: "Le plafond est le maximum de mémoire que tous les agents peuvent occuper ensemble, une conversation au plus sa propre limite. La réserve est la mémoire laissée libre pour le reste de la machine : en dessous, Boite intervient.",
    resolved: (mb: number) => `${Math.round(mb)} Mo`,
    auto: (mb: number) => `Auto : ${Math.round(mb)} Mo`,
    agents: 'Agents / budget',
    available: 'Disponible / réserve',
    unknown: 'Indisponible',
    state: 'État de la protection',
    states: { ok: 'Mémoire suffisante', critical: 'Limite de mémoire dépassée' },
    killTitle: 'Un processus a été arrêté pour libérer de la mémoire',
    killCount: (count: number) => `${count} processus ont été arrêtés pour libérer de la mémoire`,
    memorySettings: 'Réglages mémoire',
    protectionOff: 'Protection mémoire désactivée',
    killReason: {
      'thread-quota': (limit: string) => `Ce fil a dépassé sa limite mémoire de ${limit}.`,
      budget: (limit: string) => `Les agents ont dépassé leur budget mémoire commun de ${limit}.`,
      machine: (limit: string) => `La mémoire disponible est passée sous la réserve de ${limit}.`,
    },
    threadCap: 'Ce fil a atteint sa limite de mémoire. Boite a refusé de lui en accorder davantage.',
    budget: "Les agents ont atteint leur budget mémoire commun. Boite a refusé de leur en accorder davantage.",
    throttled: (limit: string) => `Les processus de ce fil sont ralentis par leur limite mémoire de ${limit}. Ils se figent au lieu d'échouer.`,
    empty: 'Rien ne tourne en ce moment.',
    processes: 'processus',
    killTree: "Tuer l'arborescence",
    killConfirm: 'Tuer tous les processus de ce fil ?',
    killConfirmYes: 'Tuer',
  }
};
