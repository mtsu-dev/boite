export const strings = {

  workflow: {
    status: { running: 'Running', paused: 'Paused', done: 'Done', failed: 'Failed', stopped: 'Stopped' },
    stepStatus: { waiting: 'Waiting', running: 'Running', done: 'Done', failed: 'Failed', skipped: 'Skipped', stopped: 'Stopped' },
    steps: '{done} of {total} done',
    stepsOne: '{done} of {total} done',
    /** A run's row in the Subagents tab: its progress and when it started, since runs of one plan share a name. */
    runLine: '{steps} · started {time}',
    /** The row's hover title: name, full start date and run id. */
    runTitle: '{name} · started {time} · ID {id}',
    /** The run header and the chat card: when the run started. */
    started: 'started {time}',
    /** Under a failed run's row in the chat: the step that failed and the first line of its error. */
    stepFailed: '{step}: {error}',
    phase: 'Phase {n}',
    pause: 'Pause',
    resume: 'Resume',
    stop: 'Stop',
    retry: 'Retry',
    /** Lets the steps after a checkpoint start: on the run header for every checkpoint that holds, on a step for its own. */
    continue: 'Continue',
    /** On a step that has not started: it ends skipped and the steps after it go on without it. */
    skip: 'Skip',
    /** Above a run's graph while checkpoints hold it: their titles. */
    heldNotice: 'Waiting after {steps}. The steps that follow start when the run continues.',
    /** A checkpoint step that ended and holds the steps after it. */
    held: 'Waiting to continue',
    /** A step's detail: what its checkpoint does. */
    checkpoint: 'Checkpoint: the steps after it wait until the run continues',
    stopTitle: 'Stop "{name}"?',
    stopTitleMany: 'Stop {count} workflows?',
    /** The chat divider of a run's summary, and of a step asked to correct its answer. */
    delivered: { done: 'Workflow "{name}" finished', failed: 'Workflow "{name}" failed' },
    outputMismatch: 'Workflow output did not match',
    /** The chat divider of a checkpoint handed to the conversation that started the run. */
    checkpointReached: 'Workflow "{name}" waits after {steps}',
    stopBody: 'Running steps are stopped and the rest never starts. Finished steps keep their results.',
    /** What the core records as a run's or step's error, said for people: each workflowError maps one core reason. */
    errors: {
      stopped: 'Stopped on request.',
      stoppedWithThread: 'Stopped with its conversation.',
      archived: 'Stopped: the conversation was archived.',
      deleted: 'Stopped: the conversation was deleted.',
      notStarted: 'Not started: another step of the run failed.',
      skippedOnRequest: 'Skipped on request.',
      noJson: 'Its answer did not include a result in the expected format.',
      /** The same, naming the fields of the step's output shape. */
      noJsonFields: 'Its answer did not include a result in the expected format, with {fields}.',
      output: 'Its answer does not match the expected format ({detail}).',
      outputRetry: 'Correcting its answer failed: {detail}',
      loopSpent: '{condition} still did not hold after {rounds} rounds of the loop from {from}; a retry runs one more round.',
      limit: "{count} executions would pass this run's limit of {max} ({used} used); raise limits.maxSteps up to {cap}{list}.",
      limitOne: "1 execution would pass this run's limit of {max} ({used} used); raise limits.maxSteps up to {cap}{list}.",
      limitList: ' or narrow the list'
    },
    forEach: 'One per item of {path}',
    after: 'After {steps}',
    condition: 'Only if {condition}',
    /** A `when` or `until` condition: the path as the plan wrote it. */
    conditions: { notEmpty: '{path} is not empty', empty: '{path} is empty', in: '{path} is one of {values}', notEquals: '{path} ≠ {value}', equals: '{path} = {value}' },
    loop: 'Repeats from {step} until {condition}, {max} rounds at most',
    inLoop: 'Runs again in the loop of {step}',
    round: 'Round {round} of {max}',
    loopTitle: 'Round {round} of {max}: back to {from} until {condition}',
    loopsBack: 'Loops back to {step}',
    task: 'Task',
    result: 'Result',
    output: 'Output',
    items: 'Executions',
    openThread: 'Open conversation',
    back: 'Back to the graph',
    close: 'Close details',
    notStarted: 'Not started yet.',
    skipped: 'Skipped: its condition did not hold.',
    show: 'Show the workflow',
    tokens: '{tokens} tokens',
    tokensPartial: '{tokens} tokens (partial)',
    tokensUnknown: 'Tokens unknown',
    contextRequested: '{label} (requested)',
    routeRequested: 'Requested',
    tokensHelp: 'Reported usage from completed turns, including cache reads, cache writes and retries.'
  }
} as const;
