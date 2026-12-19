export const strings = {

  /** The title and hint of each experiment with a switch, by its id (`lib/experiment-copy.ts`). */
  experiments: {
    'work-details': {
      title: 'Work details',
      hint: 'Preview progress from the conversation list. Open the activity button to see tasks, logs and captures'
    },
    'draft-backdrop': {
      title: 'New conversation background',
      hint: 'Choose an animated scene for new conversations in Appearance. It uses your accent colour and respects reduced motion'
    },
    contacts: {
      title: 'Contacts',
      hint: 'A Home page beside Conversations where you link your Boite with another owner\'s through Tailscale. A built-in mochi, the Operator, carries every request between your agents and theirs. Applies to this machine. Not ready for everyday use'
    },
    teams: {
      title: 'Teams',
      hint: 'Mochis that work together in a shared chat, listed above them on the Mochis page: a post wakes the mochis it names, and each answers in the group or privately. Your mochis post with boite team. Not ready for everyday use'
    },
    'auto-goal': {
      title: 'Automatic goals',
      hint: 'A long prompt starts a reviewed goal on itself, with its checklist and a card on the project board. Remove the goal from the goal bar to drop it. Applies to this machine. Not ready for everyday use'
    },
    'session-import': {
      title: 'Session import',
      hint: 'Open a Claude Code or Codex session started outside Boite as a conversation, from the command palette. Not ready for everyday use'
    },
    'background-compaction': {
      title: 'Background compaction',
      hint: 'Automatic compactions run on a copy of the conversation while the agent keeps working, and the conversation moves to it when it is ready. Applies to this machine. Not ready for everyday use'
    },
    'device-stream': {
      title: 'Live device stream',
      hint: 'The Device panel plays an Android phone plugged into this machine as live video through scrcpy, and sends touches, keys, text and the clipboard through it. Applies to this machine. Not ready for everyday use'
    },
    'codex-computer-use': {
      title: 'Codex Computer Use',
      hint: 'Lets agents use the official Codex Computer Use from the ChatGPT app on Windows and macOS for boite desktop; on Windows it takes the mouse and keyboard while an agent acts. Applies to this machine. Not ready for everyday use'
    },
    'raw-audio': {
      title: 'Raw audio',
      hint: 'A model that accepts audio gets your recording itself as a voice note, so it hears your tone as well as your words. Choose it per device with Raw audio in Settings, Voice. Not ready for everyday use'
    },
    'decisions-note': {
      title: "Choices you didn't ask for",
      hint: 'Agents end a reply that rests on a choice you did not ask for with a short note: a pill under the answer that opens on each choice and the other reading, which goes into the message box in one press. Applies to this machine. Not ready for everyday use'
    },
    'project-categories': {
      title: 'Project categories',
      hint: 'In the custom order, put your projects in categories you name and fold, instead of the Working, Inactive and No conversations sections. Categories live on each machine, so your other devices and your agents see the same ones. Not ready for everyday use'
    },
    'dexter-pointer': {
      title: 'Dexter pointer',
      hint: 'Lets agents ask a Dexter-1 server you run to move the mouse on the private Linux desktop of boite desktop, for a target the accessibility tree does not reach. Frames of that desktop go to the server. Applies to this machine. Not ready for everyday use'
    },
    'panel-apps': {
      title: 'Panel apps',
      hint: 'Agents can create and update HTML apps in tabs in the right panel. Each app keeps its state. You approve each data source in the panel. Applies to this machine. Not ready for everyday use'
    },
    incidents: {
      title: 'Incidents',
      hint: 'A private list of incidents per project, which you and your agents report, take, resolve with an explanation and reopen. Write !12 in a message to point at one. Applies to this machine. Not ready for everyday use'
    },
    design: {
      title: 'Design canvas',
      hint: 'A multi-artboard canvas in the right panel to review HTML screens, adjust shared CSS tokens, import from Figma or Claude Design, and pin feedback to chat. Not ready for everyday use'
    }
  }
} as const;
