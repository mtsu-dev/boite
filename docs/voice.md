# Voice dictation

The microphone beside Send turns speech into text in the message box, for any
agent. The text waits there until you send it: dictation never sends a prompt
by itself.

## Set it up

1. Open Settings, Voice on the machine that hosts the conversation. The line
   at the top says whether dictation works now.
2. Press Set up dictation. Boite downloads the local engine and its model in
   one click. New setups use Local with Cohere Transcribe, or Parakeet v3 on
   a machine (or container) with less than 12 GB of memory, or Whistle on
   Windows ARM64.
3. To use an API instead, pick API under Engine, choose Groq or OpenRouter,
   paste your key and press Save keys. Boite sends nothing to check a key:
   the status line says the key is checked at the first dictation. If the
   provider refuses it then, the line and the key say so and dictation is not
   ready until you save another key. A key longer than 512 characters or with
   a space in it is refused under the key fields, with the reason.

The owner of the machine chooses the engine and keys. A paired phone dictates
through the same machine but cannot change its setup: its Voice page says
whether dictation is ready and, when it is not, to set it up on the computer.
If the settings cannot be read, the page says so with Retry.

Engine, Provider and the model lists are radio groups: Tab reaches the chosen
one and the arrow keys move to the others. On the model lists the arrows only
move, so that an arrow never starts a download.

## Dictate

1. Press the microphone (Dictate) beside Send. A small menu floats beside the
   message box with a live spectrum and the elapsed time.
2. Speak. A live preview shows what was heard so far.
3. Press the same button again (Finish dictation). The text goes after what
   is already in the box, including what you typed while recording.

- Escape or the bin (Discard recording) throws the recording away.
- A recording lasts two minutes at most.
- Switching conversations, leaving the page or hiding the app stops the
  microphone.
- If transcription fails, Retry transcription tries again with the same
  audio while the message box stays open.

## Local or API

| | Local | API |
| --- | --- | --- |
| Where audio goes | Stays on the machine running Boite | Sent to Groq or OpenRouter with your key |
| What it needs | A download, once | A key from the provider |
| Model | Your choice, below | Whisper Large v3 Turbo |
| Retention | None: Boite keeps no audio or transcript | The provider's own policy |

With both API keys saved, Fall back to the other provider retries on the
other one when the first fails. The switch turns on only once both keys are
saved, and removing either key turns it off. Local never falls back to an API.

### Local models

| Model | Size | Notes |
| --- | --- | --- |
| Cohere Transcribe | 2.9 GB | The fewest mistakes. 14 languages, French included. Needs about 3.4 GB of memory while in use |
| Parakeet v3 | 671 MB | Four times faster than Cohere, a few more mistakes. 25 European languages. About 1 GB of memory |
| Nemotron 3.5 Streaming | 682 MB | Writes the text while you speak, with more mistakes |
| Whistle | 17 MB | English, French, German, Spanish, Italian, Dutch and Polish |

Whisper Large v3 Turbo, Base and Small stay under Advanced for setups that
already use them.

- One model is in use at a time. Picking one that is not downloaded downloads
  it first: it shows as the pick, marked Downloading, until it lands. The
  size counts the engine too when it comes with the model. Cancel stops the download and keeps nothing of it, even when the
  last bytes came in just before the click. Each model has its own remove button, which asks before it
  deletes the download.
- Add from a link takes an https link to a whisper.cpp ggml model, such as
  one on Hugging Face.
- Advanced takes a Whisper executable and a Model file of your own. A model
  file set there wins over the list.
- Whisper downloads its own runtime on Windows x64. On other systems it needs
  `whisper-cli` on your PATH, or its path under Advanced.

### Language

Leave Language empty to detect the language. A two-letter code such as `en`
or `fr` fixes it. Parakeet v3 always detects the language and ignores this
setting. Cohere Transcribe cannot detect the language: when Language is
empty, it uses the language Boite is shown in. A code that names no
language, such as `zz`, is refused under the field.

## Microphone access

- In a browser, the microphone needs HTTPS or localhost. A plain HTTP address
  on your local network does not work: open the machine through its HTTPS
  address, as when you set up a phone.
- The Linux desktop app cannot dictate, since its webview does not grant
  the microphone: its microphone button and Test microphone stay off. You can
  still set up dictation there; it works when you open Boite in a browser or
  on a paired phone, and the line at the top says it is ready for them. Add a
  phone, beside the note, opens Settings, Machines and updates.
- Boite asks for permission only when you press Dictate or Test microphone.
  If you denied it, allow it in your browser or system settings, then try
  again.
- Microphone in Settings, Voice picks the input on this device, phones
  included. System default follows the system's input.
- Test microphone shows the input level. The test stays on your device.

## Turn it off

Voice dictation in Settings, Voice turns dictation off on this device. The
microphone leaves the message bar, and the installed model stays for later.

## Limits

- Silent or very short recordings are refused before they are sent.
- One local transcription, or two API ones, run at a time on a machine, and
  each device has one at a time. A request beyond that fails and can be
  retried.
- A machine running an older Boite asks you to update it first.

## Going further

- [Phone](phone.md): pair a phone and open Boite over HTTPS.
- [Server](server.md): run Boite on another machine.
- [Privacy](privacy.md): what leaves your machine.
- Technical reference: [voice](internals/voice.md).
