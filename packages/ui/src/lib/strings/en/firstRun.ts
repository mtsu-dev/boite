export const strings = {
  firstRun: {
    welcome: 'Boite runs your AI agents on your own machines.',
    /** The folder dialog, named as the button that opens it (sidebar.addProject), and its confirm button. */
    heading: 'Add a project',
    add: 'Add',
    deviceOlderCore: 'This machine runs a Boite too old to add a project from this device. Update it in Settings, Machines and updates, or add the project from the app on that machine.',
    pathPlaceholder: 'Absolute path of the folder',
    /** Asked before the home folder or a whole disk becomes a project. {path} is the folder. */
    homeTitle: 'Add your whole home folder?',
    rootTitle: 'Add the whole disk?',
    wideBody: 'An agent working in this project could reach every file in {path}, your logins and settings included. A folder inside it is usually enough.',
    wideConfirm: 'Add anyway',
    /** The agents a first run offers, as one choice. */
    agents: 'Agents',
    /** The three steps a first run shows, the first one to take now. */
    steps: 'Getting started',
    stepConnect: 'Connect an agent you already use',
    stepProject: 'Open a project folder',
    stepTask: 'Describe a task, the agent does it',
    /** An agent whose program is already on this machine. */
    installed: 'Installed',
    /** The last row of the first run's agents: the connect dialog's whole list. */
    others: 'Other agents',
    otherMachine: 'Connect another computer or a phone',
    /** Over the marks the lists use, each shown beside its word. */
    marks: 'In your lists, each conversation wears its state',
    /** What each mark of the legend asks of you, beside its word. */
    marksWaiting: 'An answer or a permission waits for you',
    marksWorking: 'The agent is on it',
    marksFailed: 'It stopped: open it to see why',
  }
} as const;
