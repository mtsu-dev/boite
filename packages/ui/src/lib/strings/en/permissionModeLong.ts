export const strings = {

  permissionModeLong: {
    default: 'Reads freely, asks before editing a file or running a command',
    acceptEdits: 'Edits files freely, asks before running a command',
    bypassPermissions: 'Runs all but what the agent flags as risky, anywhere on this computer',
    yolo: 'Approves every request, even the risky ones Auto still checks; your hooks still run',
    plan: 'Plan only, no changes',
    dontAsk: 'Deny anything that would need asking'
  }
} as const;
