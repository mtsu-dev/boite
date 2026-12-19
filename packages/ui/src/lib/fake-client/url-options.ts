import type { FakeClientOptions } from './context';

/** The fake core a `?fake=1` address asks for, one option per query parameter. */
// `&long=1` adds the four-hundred-message thread the windowed list is
// looked at on (`&copies=<n>` n more for the reading cache), `&heavy=1` the forty messages and 11.5 MiB of tool calls
// a long agent session leaves, `&run=<n>` one turn of n calls in a single run, `&diagrams=1` an answer with diagrams and formulas, `&readability=1` a few days of narration, compactions and wakes, `&markdown=1` twenty long Markdown answers, `&reasoning=1` a long finished reasoning step,
// `&working=<n>` n more threads at work, `&principal=session` answers as a paired
// phone, so the screens a device is refused can be walked without pairing one,
// `&missing=<method>,...` answers those methods like an older machine,
// `&version=2.0.0` answers as a Release core, where no experiment runs,
// `&load=<n>` adds n threads that stream without end (`&loadtick=<ms>`),
// and `&coreid=<id>` keeps the core's id across reloads, as a real machine does.
export function fakeOptionsFromUrl(params: URLSearchParams): FakeClientOptions {
  return {
    long: params.get('long') === '1',
    ...(params.get('copies') ? { longCopies: Number(params.get('copies')) } : {}),
    heavy: params.get('heavy') === '1',
    ...(params.get('run') ? { longRun: Number(params.get('run')) } : {}),
    diagrams: params.get('diagrams') === '1',
    readability: params.get('readability') === '1',
    markdown: params.get('markdown') === '1',
    reasoning: params.get('reasoning') === '1',
    ...(params.get('working') ? { working: Number(params.get('working')) } : {}),
    ...(params.get('load') ? { load: Number(params.get('load')) } : {}),
    ...(params.get('loadtick') ? { loadTickMs: Number(params.get('loadtick')) } : {}),
    delegationDemo: params.get('team') === '1',
    loopDemo: params.get('loop') === '1',
    checkpointDemo: params.get('checkpoint') === '1',
    agentsDemo: params.get('agents') === '1',
    subagentsDemo: params.get('subagents') === '1',
    boardDemo: params.get('board') === '1',
    watchDemo: params.get('watch') === '1',
    secretDemo: params.get('secret') === '1',
    hostDemo: params.get('host') === '1',
    suggestDemo: params.get('suggest') === '1',
    windowsDemo: params.get('windows') === '1',
    councilDemo: params.get('council') === '1',
    pluginArchiveDemo: params.get('pluginArchive') === '1',
    activityDemo: params.get('activity') === '1',
    folderGoneDemo: params.get('folderGone') === '1',
    uninstalled: params.get('uninstalled') === '1',
    freeAgent: params.get('free') === '1',
    foundAgents: params.get('found') === '1',
    ...(params.get('version') ? { version: params.get('version')! } : {}),
    ...(params.get('coreid') ? { coreId: params.get('coreid')! } : {}),
    ...(params.get('principal') === 'session' ? { principal: 'session' as const } : {}),
    ...(params.get('missing') ? { missing: params.get('missing')!.split(',') } : {})
  };
}
