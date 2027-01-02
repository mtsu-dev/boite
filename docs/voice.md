# Voice notes and dictation

Look beside Send. A microphone means you can dictate text, which is the
default. A waveform means the model gets the recording itself as a voice
note. Boite also uses dictation when you answer a question.

Raw audio is a Nightly [experiment](experiments.md). Turn it on in Settings,
Experiments, and a Raw audio switch appears in Settings, Voice. The switch is
kept on this device and is on by default. With both on, a model that accepts
audio gets the recording, so it hears your tone and emphasis as well as the
words. Boite asks the conversation's computer which audio formats the model
accepts and records in one of them. Other models still get the transcript.
With Raw audio off, Boite does not ask.

## Record a voice note

1. Press Record a voice note. Speak for up to two minutes. The timer and
   live sound level take the place of the text field while you record.
2. Press the square to stop and attach the recording. To discard it instead,
   press the bin or Escape.
3. Press Play voice note to listen. You can remove the note, type a message
   alongside it or send it by itself. The player shows the length and how far
   you have played. You can listen again in the conversation, even after
   reopening it.

Boite saves voice notes with other attachments on the computer running
the conversation. The model receives the audio when you send the message.
Voice notes need no transcription setup. Switching to a model without
audio input before sending keeps the recording as a file. You can still
play it. The new model gets a file reference without a transcript.

## Set up dictation

1. Open Settings, Voice on the machine that hosts the conversation. The line
   at the top says whether dictation works now.
2. Press Set up dictation. Boite downloads the local engine and its model in
   one click. New setups use Local with Cohere Nano, or TinyASR on Windows
   ARM64.
3. To use an API instead, pick API under Engine, choose Groq or OpenRouter,
   paste your key and press Save keys. Boite sends nothing to check a key:
   the status line says the key is checked at the first dictation. If the
   provider refuses it then, the line and the key say so and dictation is not
   ready until you save another key. A key longer than 512 characters or with
   a space in it is refused under the key fields, with the reason. Remove
   asks first: dictation through that provider stops without its key.

The owner of the machine chooses the engine and keys. A paired phone dictates
through the same machine but cannot change its setup: its Voice page says
whether dictation is ready and, when it is not, to set it up on the computer.
If the settings cannot be read, the page says so with Retry.

Engine, Provider and the model lists are radio groups: Tab reaches the chosen
one and the arrow keys move to the others. On the model lists the arrows only
move, so that an arrow never starts a download.

![Voice settings with a microphone test and local dictation models](images/settings-voice.png)

## Dictate

1. Press the microphone (Dictate) beside Send. A small menu floats beside the
   message box with a live spectrum and the elapsed time.
2. Speak. Your words are written in the message box as you say them, where the
   caret was, and are corrected as more is heard. What you had selected gives
   its place to them.
3. Press the same button again (Finish dictation). The words take their final
   form. You send the message yourself.

- You can type around the words while you speak. If you change one of them, all
  those written so far stay as you left them, and what you say next follows.
- Escape or the bin (Discard recording) throws the recording away, with its
  words, and the box is as it was before.
- Speak for as long as you like. The microphone closes by itself after two
  minutes without a voice, or after ten minutes that the model gave no words
  for, and what you said is written.
- Click anything in Boite while you speak: a picture, the settings, the panel,
  another conversation. The recording goes on and the small menu stays in
  view. The check there (Finish dictation) ends it.
- In another conversation, the menu says where your words go: "Written in" and
  the name of the conversation. Press it to go back there. To dictate in the
  new conversation, finish the first dictation: its words are written in its own.
- In the native window on a phone, the screen stays on until the recording ends,
  whether Keep the screen on is turned on or not.
- Leaving the page, or hiding or minimizing the app, closes the microphone. So
  do turning voice off in Settings and testing the microphone there. What you
  said until then is written. An incognito conversation is erased when you leave
  it, and what you were saying there with it.
- If the model gives no words, Boite starts it again and keeps listening. A
  line under the box says so, and why. Nothing you said is lost: the words
  come once the model works again.
- If transcription still fails at the end, the menu says why and Retry
  transcription tries again with the same audio.
- If you change Local to API while you speak, the recording stops and stays on
  your machine until you press Retry transcription.

## Dictation engines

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
| Cohere Nano | 518 MB | The fewest mistakes. 14 languages, French included. About 0.8 GB of memory while in use |
| Parakeet v3 | 671 MB | As fast, a few more mistakes. Detects 25 European languages. About 1.3 GB of memory |
| Nemotron 3.5 Streaming | 682 MB | Writes the text while you speak, with more mistakes |
| TinyASR | 70 MB | The smallest and the fastest, with about as many mistakes as Parakeet in French. Detects English, Spanish, Italian, Portuguese, French and German. Often writes nothing for one short word said alone |

Cohere Transcribe (2.9 GB), Whistle and Whisper Large v3 Turbo, Base and Small
stay under Advanced for setups that already use them. To move from Cohere
Transcribe to Cohere Nano, pick Cohere Nano in the list, then remove the old
download.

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
setting. The Cohere models cannot detect the language: when Language is
empty, they use the language Boite is shown in. If you speak another one, set
it here. A code that names no language, such as `zz`, is refused under the
field.

## Microphone access

- In a browser, the microphone needs HTTPS or localhost. A plain HTTP address
  on your local network does not work: open the machine through its HTTPS
  address, as when you set up a phone.
- The Linux desktop app cannot access the microphone, since its webview does
  not grant it: its microphone button and Test microphone stay off. Open Boite
  in a browser or on a paired phone to record voice notes or dictate. You can
  still set up dictation on Linux, and the line at the top says it is ready
  for them. Add a phone, beside the note, opens Settings, Machines and updates.
- Boite asks for permission only when you press Record a voice note, Dictate or Test microphone.
  If you denied it, allow it in your browser or system settings, then try
  again. In the Android app, Android asks the same question the first time.
- Microphone in Settings, Voice picks the input on this device, phones
  included. System default follows the system's input.
- Test microphone shows the input level. The test stays on your device.

## Turn it off

Turn off Voice notes and dictation in Settings, Voice on this device.
The button disappears. Any installed dictation model stays available for later.

## Limits

- Silent dictation and very short recordings are refused before they are sent.
- One local transcription, or two API ones, run at a time on a machine, and
  each device has one at a time. A request beyond that fails and can be
  retried.
- A machine running an older Boite asks you to update it first.

## Going further

- [Phone](phone.md): pair a phone and open Boite over HTTPS.
- [Server](server.md): run Boite on another machine.
- [Privacy](privacy.md): what leaves your machine.
- See the technical reference on [voice](internals/voice.md).
