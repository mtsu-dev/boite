export const strings = {
  /** The Device panel: simulators and emulators an agent opened with `boite device`. */
  devicePanel: {
    cover: 'This agent controls a device on {machine}', coverHint: 'Nothing streams to this device until you show it.',
    show: 'Show', hide: 'Hide', hideHint: 'Stop watching and cover the view again',
    /** `empty` with devices listed under it to open; `emptyNone` when none is, the lines below saying what the machine lacks. */
    empty: 'No device is open in this conversation. Press Open on a device below, or ask the agent to open one.',
    emptyNone: 'No device is open in this conversation.',
    /** What the machine lacks for a platform, `{machine}` its name, in the user's words; Refresh reads it again once installed. */
    missing: {
      'android-sdk': 'Android: Android Studio is not installed on {machine}. Install it there, then press Refresh.',
      'android-platform-tools': "Android: the Android SDK on {machine} has no Platform-Tools. Add them in Android Studio's SDK Manager, then press Refresh.",
      'android-emulator': "Android: {machine} has no Android Emulator, so only connected phones and running emulators are listed. Add it in Android Studio's SDK Manager.",
      macos: 'iOS: iOS Simulators run only on a Mac with Xcode.',
      xcode: 'iOS: Xcode is not installed on {machine}. Install it there from the App Store, then press Refresh.'
    },
    onMachine: 'On {machine}', add: 'Open a device',
    none: 'No simulators or emulators were found on {machine}.',
    starting: 'Starting {name}. This can take a minute.', failed: '{name} did not start',
    stopped: 'Off', running: 'Running', booting: 'Starting',
    viewOnly: 'View only. The agent drives iOS Simulators with xcrun simctl.',
    back: 'Back', home: 'Home', recents: 'Recent apps', rotate: 'Rotate', power: 'Power button', enter: 'Enter', backspace: 'Delete the previous character',
    text: 'Type into the focused field', send: 'Send the text', ascii: 'Only printable ASCII characters reach the device.',
    screenshot: 'Save a screenshot', close: 'Close {name}', shutdown: 'Power off',
    interact: 'Tap or swipe the device screen', interactDesk: 'The device screen: click it, then type',
    deskHint: 'Click the screen, then type. Drag to swipe, scroll with the wheel, Esc goes back. Paste types the clipboard; copying from the device is not available.', image: 'Live view of {name}', gesture: 'Tap to touch. Drag to swipe.',
    deskHintLive: 'Click the screen, then type. Drag to swipe, scroll with the wheel, Esc goes back. Paste sends your clipboard to the device and pastes it; Ctrl+C copies the device\'s selection here.',
    streamOff: 'Screenshots: the live stream is off in Settings > System.',
    streamDecoder: 'Screenshots: this browser cannot decode the live video.',
    streamFailed: 'Screenshots: the live stream stopped. {reason}',
    copy: 'Copy the device\'s selection', copied: 'Copied from the device', copyEmpty: 'Nothing is selected on the device'
  }
} as const;
