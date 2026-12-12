export const strings = {

  /** The menu row's one line under the mode's word: what the agent then does, as a consequence. Its tooltip, `permissionModeLong`, says the same at more length. */
  permissionModeLine: {
    default: 'Reads freely, asks before edits and commands',
    acceptEdits: 'Edits files freely, asks before commands',
    bypassPermissions: 'Runs all but what the agent flags as risky',
    yolo: 'Approves every request, even the risky ones',
    plan: 'Plans only, changes nothing',
    dontAsk: 'Refuses anything that needs asking'
  }
} as const;
