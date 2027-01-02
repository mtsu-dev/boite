# Voice dictation

The microphone beside Send records a draft, for any agent. The words are
written in the message box while they are spoken, from the caret on, in the
place of what was selected, and Finish writes those of the whole recording in
their place. It never sends a prompt. Escape or the bin discards the recording
and takes its words out again. A page that is hidden while it records, or a
window that is hidden or minimized, finishes when somebody spoke, else it
cancels. A failed transcription can be retried; audio stays in memory until
retry or cancel.

A dictation belongs to no screen. It goes on under a picture, a page or the
panel, and in another conversation, where its menu says "Written in" and the
name of its own. Its words go to the box it began in: `lib/dictation.svelte.ts`
holds it, `lib/dictations.svelte.ts` lists those that are not written yet, and
`DictationPanel.svelte` draws one beside the box in view, or at the corner where
the notices are when there is none. In the window these are `crates/app/src/voice.rs`
and `voice/pill.rs`. There is one microphone: a dictation that begins has the one
before finish in its own box, and so does a test of the microphone. Turning voice
off in Settings finishes it too. A draft that is left while somebody speaks in it
stays, though it holds no word yet, and a conversation that is removed ends its
dictation. Each machine keeps its own dictation: the window lends the one of a
machine that is not in front to the frame it draws (`lend_voice` in `app/hub.rs`).

It lasts as long as somebody speaks. Two minutes without a voice close the
microphone, and so do ten minutes of a voice that no engine gave words for: that
is what memory keeps of it. A voice note has two minutes in all. The core takes two minutes
of audio at once, so a longer dictation has the last hearing of its beginning
while the person goes on: a part is a hundred seconds at most, or thirty at a
pause, ends at a cut of the early hearings or where nobody spoke, and its audio
is let go once its words are written. `lib/speech-hearing.ts` has this order and
`crates/app/src/voice/{asks,tape,understood}.rs` in the window.

An engine that gives no words is asked again after 2, 4, then 8 seconds (in the
window after the usual pause, then these) for as long as the recording goes on, with
the configuration the core has by then. A recording made for this machine goes to no
API provider by itself: when the engine was changed to one meanwhile, the recording
stops there, and Retry transcription sends it. From
the second time on, a line under the box says so with the reason. The last
hearing is asked for twice. The core ends a local engine that failed on a
recording, so the next request reads the model again.

The files of the core named below are those of the TypeScript core. The Rust core has
this in `crates/core/src/speech/` ([dictation](rust.md#dictation)).

Raw audio, the `raw-audio` experiment (`nightly`, an app switch with no
bundle cut, see [experiments](experiments.md)) together with `rawAudio` in the
device's `boite.voice` preferences (on unless stored `false`, its switch shown
in Settings > Voice only while the experiment is on), replaces dictation with a voice note for a model that accepts
audio. `Dictation.svelte` then asks the thread's core `drafts.media` for the
chosen model and records in a format it lists; the stopped recording becomes an
attachment, never a transcription request. With the experiment or Raw audio
off it never asks and always dictates; when the answer lists no audio format, it dictates too. The idle button
keeps the attach button's face in both modes; only its icon (waveform or
microphone) and label say which one runs.

Pressing the microphone opens a small menu at the composer's corner beside it:
under the composer when the window has room below, above it otherwise. It holds
a bin that discards the recording, a live spectrum and the elapsed time, and it
floats over the page, so no control of the composer moves and the menu never
covers the draft. The box alone grows with its words. The microphone itself
turns into the Finish button, in place. Where that button is covered, or belongs
to another conversation, the menu has its own Finish button and says the reason of
a failure. The spectrum reads an analyser beside the recording
path, never on it, and draws on a canvas: voice bands between 90 Hz and
5.2 kHz, mirrored around the middle. While the microphone opens or the core
transcribes, it shows a slow wave instead; after a failure it rests, with a
retry button when the audio is kept, else a close button, plus a Voice
settings button for the owner when the engine is not set up.

With Nemotron Streaming, the decoder receives new audio every 400 ms, subject
to engine latency. Each sample is uploaded once, including
silence. Finish waits for the current chunk, sends the remaining audio and
drains the decoder's lookahead. It does not transcribe the recording again.
Its text grows in the box as it comes. After a hundred seconds, or eighty at a
pause, the decoder is finished and a new one begins.

The Cohere models, Parakeet, TinyASR, Whistle, Whisper and API mode use
separate preview transcriptions. Whistle refreshes approximately every second
over at most four seconds. Cohere Nano, TinyASR, Parakeet and Whisper refresh
every 1.5 seconds over at most twelve seconds, Cohere Transcribe every 5
seconds, since it takes more than three for twelve on four threads, with the
silence added after them; API mode every 2.5 seconds. Only one request runs at a
time and silence skips batch previews.
Finish cancels and drains a batch preview before transcribing the full
recording. API mode sends these additional requests while recording.

Once a local preview has heard the language, the next previews and the final
request pass it back, which skips whisper's language detection. A language set
in Voice settings wins over the one heard.

On phones, the composer keeps one row for message options, model, microphone
and Send. The plus button opens image attachments, reasoning, permissions and
the draft's worktree switch. While recording, the row keeps its controls and
the menu floats above the composer. Back or Escape closes the options panel
without losing the draft.

## Words in the box

`lib/spoken-words.ts` and, in the window, `crates/app/src/voice/spoken.rs` keep
where the words of a dictation are in the text. Each better hearing replaces
them there, and all of them are one step to undo, with what was typed between
two of them. What the person writes before or after moves that place along. A
caret at the end of the words goes along with them; anywhere else it stays
beside the letters it was with. Once the person changes the words themselves,
they are theirs: nothing writes over them again, and only what was said after
them is written, after them. A preview waits while a keyboard composes a letter
in the box. When `[Image 1]` is selected, the words come after it: its picture
would go with a message that no longer names it.

Models that hear one recording at a time get the last seconds only. When more
was said than they take, the recording is cut in the quietest moment of its
second half, the words before the cut stay as they are until Finish, and the
next preview begins at the cut (`speech-hearing.ts`, `voice/understood.rs`).

On Android the question about the microphone is a screen of the system and hides
the page. `pageShows` (`lib/microphone.ts`) waits for the page to be back before
it takes a hidden page for one that was left.

## Set it up

Open Settings, Voice on the machine hosting the conversation. The line at the
top says whether dictation works now and, when it does not, offers the one
action that fixes it: Set up dictation downloads the local engine, Try again
restarts a failed download, Save to repair rewrites an unreadable
`speech.json`, Update replaces a runtime installed before whisper-server was
part of it. New configurations use Local with Cohere Nano, and TinyASR where
sherpa-onnx has no build (Windows ARM64); existing choices remain selected. On supported platforms a single click downloads the
model and native runtime. The microphone beside Send links to this page
when the engine is not ready. Explanations sit behind the (i) beside each
label.

Voice dictation can be turned off on each device from this page, even when the
core has an installed model. Turning it off removes the microphone from the
message bar and finishes what is being said on that device.
The model and engine configuration remain available for turning it back on.

The engine, the API provider, the fallback, the language and the model apply as
soon as they change, and a local path when its field loses focus. API keys
have their own Save button, so a half-typed key is never sent. The Save keys
button shows only once a key is typed. A machine whose core predates dictation answers
`speech.status` with MethodNotFound; the page and the microphone then name that
machine and ask to update Boite there, instead of showing the RPC error.

Its owner chooses the engine and credentials. Paired phones dictate through
that same core, but cannot change its configuration, install executables or
read local paths.

## Engines

- Local runs the selected engine on the core's machine, with no cloud fallback.
  The Cohere models, Parakeet and Nemotron share one sherpa-onnx 1.13.8 runtime
  on Windows x64, Linux x64/ARM64 and macOS x64/ARM64; the first of them
  downloads it. TinyASR is part of the core's own program on every system, so
  only its models are downloaded. Whistle downloads Needle on Windows x64/ARM64, Linux x64/ARM64 and
  macOS ARM64. Whisper downloads its pinned CPU runtime v1.9.2 on Windows x64;
  other platforms use `whisper-cli` on PATH or the executable under Advanced.
  A model path set by hand always uses Whisper. Paths refer to the core,
  never the phone. See [Models](#models) and [Resident server](#resident-server).
- API supports Groq `whisper-large-v3-turbo` and OpenRouter
  `openai/whisper-large-v3-turbo`. Groq accepts multipart audio; OpenRouter accepts
  JSON with base64 `input_audio`. Optionally try the other provider on failure
  when both keys are configured. There is no speculative duplicate request.
  Calls have a 60-second provider deadline.

## Models

The Model card offers four main choices, from the fewest errors to the
smallest download: Cohere Nano, Parakeet v3, Nemotron Streaming and TinyASR.
Cohere Transcribe, Whistle and Whisper Large v3 Turbo, Base and Small remain
under Advanced once selected or installed, which opens when one is selected. Their files, saved
selections and removal controls remain available; new configurations do not
offer them as main choices.
Each artifact is pinned by immutable revision or version, size and SHA-256:

| Model | Files | Size | French WER | Resident |
| --- | --- | --- | --- | --- |
| Cohere Transcribe 2 Nano (int8) | Encoder and decoder, each with its weights, tokens | 518 MB | 5.8 % | 0.8 GiB |
| Parakeet TDT 0.6B v3 (int8) | Encoder, decoder, joiner, tokens | 671 MB | 8.1 % | 1.3 GiB |
| Nemotron 3.5 Streaming (int8) | Encoder, decoder, joiner, tokens | 682 MB | not measured | |
| TinyASR | One model for French and German, one for English, Spanish, Italian and Portuguese, tinylid, Silero VAD | 70 MB | 8.5 % | 0.2 GiB |
| Whistle | `whistle.cact` | 17 MB | 20.2 % | |
| Cohere Transcribe 03-2026 (int8) | Encoder and its weights, decoder, tokens | 2888 MB | 6.9 % | 3.7 GiB |
| Whisper Large v3 Turbo (q5_0) | `ggml-large-v3-turbo-q5_0.bin` | 574 MB | not measured | |

French word error rates and peak memory were measured on Linux x64 with four
threads (2026-12-30), on FLEURS test clips: 60 for Cohere Nano, Parakeet and
TinyASR, the first 30 of them for Cohere Transcribe and 20 for Whistle, so
only the first three compare to a point. On an 11-second clip Cohere Nano took
0.55 s, Parakeet 0.53 s, TinyASR 0.14 s and Cohere Transcribe 2.2 s. TinyASR
wrote nothing for 42 of 80 single English words ("up", "left") of the Speech
Commands test set, with the language told or detected. The earlier Base and
Small models weigh 60 MB and 190 MB.

The sherpa-onnx models and TinyASR run in a separate traced process, `boite
speech`, limited to four CPU threads, so inference cannot block the core's RPC
event loop. It loads lazily, stays resident between dictations and stops
after 150 seconds idle, on cancel, disconnect, model changes or core shutdown.
One process holds one model; picking another replaces it.

Nemotron decodes incrementally with a 560 ms acoustic window. Cohere and
Parakeet decode the whole recording when it ends, plus the preview windows.
A recording longer than 28 seconds goes to them in windows of 18 to 28
seconds, each cut at the quietest 100 ms of its last ten seconds: in one
decode of a two-minute French reading, Cohere wrote 81 of about 290 words and
Parakeet's text degraded past 30 seconds.
Parakeet detects 25 European languages. Cohere transcribes 14 languages (ar,
de, el, en, es, fr, it, ja, ko, nl, pl, pt, vi, zh) and cannot detect which:
it uses the configured language, else the client's interface language, which
`speech.transcribe` carries as `appLanguage`, else English. A configured
language outside its 14 is refused with the list, when it is saved with
Cohere or when Cohere is installed; when a finished download or a removal
still makes Cohere the model in use, the status is not ready and names the
problem. Parakeet is CC-BY-4.0 by
NVIDIA, both Cohere models Apache 2.0 by Cohere Labs. Cohere Nano comes as the
int8 export `Sporer/sherpa-onnx-cohere-transcribe-2.0-nano-int8`, whose files
are named `encoder.onnx` and `decoder.onnx`: `os/sherpa.rs` takes those names
where the folder has them. sherpa-onnx 1.13.8 decodes it like the model before
it: it is told the language, although the model could detect it, and it writes
at most six tokens per second of sound. That cut the end of fast speech, and of
languages that take more tokens, so `boite speech` adds half as much silence
after each piece it gives to Cohere. Word errors of Cohere Nano went from 13.2 %
to 6.4 % on 40 French clips played 1.35 times faster, from 8.2 % to 5.9 % in
Polish, 16.2 % to 8.5 % in Greek and 8.2 % to 3.7 % in Arabic (24 clips each,
2026-12-30), and moved by less than a point in German, English and Japanese and
on pieces of 28 seconds. Cohere Transcribe went from 15.8 % to 6.5 % on 24 of the
same French clips. The silence can go with a sherpa-onnx that has
k2-fsa/sherpa-onnx#4481.

[TinyASR](https://github.com/dkaraush/tinyasr) is a Rust crate without
dependencies, under Apache-2.0, that `boite speech` runs itself
(`crates/host/src/speech/tiny.rs`). `vendor/tinyasr` holds its sources at one
commit: its repository carries more than a gigabyte of models, and the
`tinyasr` of crates.io is an older one under GPL-3.0. Its models come from
`TelegramMessenger/TinyASR` on Hugging Face. Each writes in a few languages, and
tinylid, 4 MB, says which one is spoken unless Language is set: it was right on
124 of 124 French and English clips. A model is read at the first recording in
one of its languages. TinyASR cuts long recordings itself, at pauses. A
configured language outside its six is refused as with Cohere.

[Whistle](https://cactuscompute.com/blog/whistle) supports English, German,
French, Spanish, Italian, Dutch and Polish. It is a batch engine rather than
a causal streaming model. Long recordings use 25-second windows with a
one-second overlap, joining shared words. Each window runs with at most four
threads. Whistle does not need a resident server.

One model is in use at a time. Picking one already downloaded uses it at once;
picking one that is not downloads it, then makes it the model in use. Engines
have separate runtimes, so downloading another engine keeps the installed
choice usable until the new model takes over. Each
downloaded model has its own remove button; removing the model in use hands over
to another downloaded one, or back to the default when none remains.

Add from a link takes an `https://` URL to any whisper.cpp ggml model, such as
a Hugging Face `resolve` link. A link has no known size or digest, so the core
checks what it can instead: the file must start with the ggml magic and a
Whisper header (audio context 1500, text context 448, 80 or 128 mel bands),
must not redirect to plain HTTP, and must weigh at most 4 GiB. A Hugging Face
`blob` page, a GGUF file, a voice activity model or an HTTP error is refused
with the reason in Voice settings, and leaves no entry behind. The link is
downloaded under `<dataDir>/speech/custom/`, named `custom-` plus the first 12
hex digits of the URL's SHA-256, and resumes like the catalogue models.

A model path set by hand under Advanced wins over the list, which then shows
no model in use.

`speech.install {model}` or `speech.install {url}` starts a download,
`speech.uninstall {model}` removes one model and `speech.uninstall {}` removes
the runtime and every model Boite downloaded. `speech.installCancel` aborts the
download and drops its part; when the download finished while the Cancel was on
its way, and nothing changed the configuration since, it removes the model that
download brought and restores the model chosen before it.

## Resident server

When the runtime has `whisper-server` beside `whisper-cli`, the core keeps one
loaded model instead of starting a process per request:

- It listens on 127.0.0.1 only, on a random port, under a random request path,
  so another local process cannot reach it by guessing.
- It opens its port once its model is read. When another program took that port
  meanwhile, it is started again on another one, three starts in all.
- It starts when recording starts (`speech.warm`, available to paired devices),
  so the model loads while the user speaks, and stops after 150 s without a
  request, when the model or runtime changes, and when the core stops.
- It runs with `max(min(4, cores), min(8, cores / 2))` threads, no GPU, and no
  timestamps. A preview limits the encoder to the audio it holds
  (`audio_ctx = seconds * 50 + 64`, at most 1500); the final request keeps the
  full window.
- A disconnect or a cancel aborts the decode on the server.
- Starting, replacing and stopping it, like the Nemotron decoder, are admitted
  one at a time (`packages/core/src/speech-engine.ts`): a request for one model
  never gets the engine a request for another model started meanwhile. A
  request whose engine is replaced before it loads is refused, and a Nemotron
  request names the engine it was given, so it is refused once another
  replaced it.

A runtime without `whisper-server`, and any `whisper-cli` set by path, runs one
process per request as before, with the same thread count.

Measured on 2026-09-26 on a 16-thread Ryzen 7 9800X3D with Whisper Small Q5_1,
median of five runs over RPC: the final transcription after Stop went from
5514 ms to 1419 ms for an 11 s English clip, and from 5914 ms to 1518 ms for an
8 s French clip. A preview with the heard language takes about 0.6 s.

## Language

An empty language selects automatic detection, except with the Cohere
models, which use the interface language (see [Models](#models)). A
two-letter code such as `fr` or `en` requests that language. Every change is written to this core at once.
Changing it invalidates recordings started under the previous configuration, so
a local recording cannot silently become a cloud request.

Keys live in `<dataDir>/speech.json`, outside the journal, with restrictive file
creation permissions. Configuration reads never return key values. An empty
key field preserves the saved key; Remove key deletes it on Save keys. Cloud mode
sends audio to the provider, whose own retention policy applies.
An invalid `speech.json` disables dictation and reports its error in Voice
settings without preventing core startup. Save to repair writes the choices
shown; the invalid file is left untouched until then.

## Microphone and HTTPS

Capture uses Web Audio and a same-origin AudioWorklet, with mono 16 kHz PCM WAV
sent over authenticated RPC. The UI and server both enforce the size limit.
The browser fetches the worklet's file once the composer's microphone is there
and the page idle, so a first press during a short cut does not need the core
for it. The microphone is never played through speakers. No browser
speech-recognition service is used.

Browser microphone access requires the [secure origin](phone.md#https-and-installation)
used for phone setup; a LAN HTTP address does not qualify, while localhost does
for development. Permission is requested only after pressing Dictate or Test
microphone. A denial explains how to retry. Silent
or very short recordings are refused before uploading.

Settings > Voice also selects the microphone on the current device, including
paired phones. System default follows the OS input; an explicit choice uses
that input for dictation and the test. An unavailable selected input reports an
error instead of silently recording a different one. The input level meter
reads local audio without recording, uploading or transcribing it. Stop test,
turning off Voice, leaving the page or hiding the app releases capture.

## Lifecycle and limits

`speech.status`, `speech.transcribe`, `speech.cancel`, `speech.warm` and the
stream start/chunk/finish methods are
available to paired devices. Configuration, download and removal methods are
owner-only. Cancellation is
scoped to a connection and request ID. Disconnecting aborts its active request.
At most two API transcriptions or one local transcription run at once; extra
requests fail visibly and can be retried. A stream holds the same local decoder
reservation, requires ordered sequence numbers and accepts at most two seconds
per chunk. Its final tail may be longer. Both paths enforce two minutes of
audio for each request and invalidate old configuration revisions. The full request expires after three
minutes. Transcription does not occupy an agent turn or alter a native session.

The core validates audio before spawning or calling a provider. It does not
journal audio or transcripts. Local WAV and output files are removed in a
`finally` block; a restarted core removes its own abandoned audio directories.
Local processes, the resident server included, use `procs.spawn` under a
synthetic speech ID. Catalogue downloads check byte length and SHA-256, links
check the Whisper header; all write partial files and only publish completed
artifacts. A download has no total deadline: it gives up after 60 s without a
byte. A dropped or silent connection keeps the partial file, and installing
again asks the server for the rest with a `Range` header; a server that sends
the whole file instead starts the file over. A retry keeps a runtime already
unpacked. A wrong size or digest, and a cancel, remove the partial file.
No model loads at core startup; the first `speech.warm` or local transcription
loads it.

## Verification

```sh
bun test packages/core/test/speech.test.ts
bun test packages/core/test/speech-streams.test.ts packages/core/test/speech-assets.test.ts
bun test tests/e2e/speech.test.ts
```

Core tests cover both API payloads, fallback, credential redaction, phone
authorization, stale configuration and cancellation over real RPC, plus the
model list, link refusals and the resident server against a fake
`whisper-server` (`packages/core/test/fixtures/whisper-server.ts`); no test
downloads anything. Browser
tests drive the actual recorder, AudioWorklet and resampler with a synthetic
microphone, capturing desktop and phone layouts. Hardware permissions and
mobile OS suspension still need device testing.

`BOITE_E2E_SPEECH_LOCAL=1 bun test packages/core/test/speech.local.live.test.ts`
downloads the real runtime/model into a temporary directory, transcribes the
upstream JFK fixture, checks the text and removes the managed files. It does
not call a cloud API. Cloud tests use substituted responses and do not
establish live credentials or provider availability.

`BOITE_E2E_SPEECH_NATIVE=1 bun test packages/core/test/speech.native.live.test.ts`
downloads and verifies the real Nemotron, Whistle, Parakeet and Cohere
artifacts in a fresh temporary data directory, transcribes a public French
fixture, checks Nemotron's text arriving before Finish, transcribes the
fixture and 118 seconds of a public-domain LibriVox reading (fetched from
archive.org, decoded by `ffmpeg`, which the test needs) with Parakeet and
Cohere, checks phrases from its start, middle and end, and removes the
managed files. It prints
`NATIVE_SPEECH_MEASURED` with first-text and finalization latency. On 2026-10-03,
the 6.85-second fixture produced first text after 1842 ms and finalized in
211 ms after Finish on Linux x64. These are one-clip observations, not a
language accuracy benchmark. Native Windows/macOS decoding and physical-phone
microphone permissions need separate device testing.
