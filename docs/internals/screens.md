# Screens

On BoiteOS the programs that an agent starts with `os play` have a screen of their
own. Their person watches it live in the Screen panel and takes its mouse and its
keyboard ([the page for users](../devices.md#the-screen-of-an-agent-on-boiteos)).
Only the Rust core has this: `crates/core/src/screens/`.

## What the system says

The core connects to the socket of the [root requests](root-requests.md), found the
same way, and only on a machine that has it. `BOITE_ROOT_REQUESTS=0` turns both
off. Each connection begins with a line of JSON.

- `{"op":"screen","screen":{"do":"watch"}}` is answered by
  `{"watching":{"v":1}}`, then by `{"screens":[...]}`: all the screens, again at
  each change. `boite_thread` names the conversation. A screen without one, or with
  one that makes no sense, is nobody's here.
- `{"op":"screen","screen":{"do":"view","id":"...","max_fps":24,"max_side":1280}}`
  is answered by `{"viewing":{...}}`, with the codec (`h264` or `jpeg`) and the
  sizes of the film and of the screen. Then come `{"frame":{...,"bytes":n}}` lines,
  each followed by that many bytes, and `{"ended":{"why":"..."}}`.
- On that second connection the core writes `{"input":{...}}`,
  `{"key_frame":true}` and `{"release":true}`. The coordinates are pixels of the
  screen, whatever the size of the film. The wheel turns by whole notches, and the
  keys have their X11 names.

When this connection ends, nobody knows what runs. The list stays for about 17
seconds, longer than BoiteOS takes to start again, and whoever watches reads that
BoiteOS does not answer. Once it is back, `screens.changed` is sent even if the
list is the same, for the clients to watch again. If it is not, the list empties.

A system from before this answers something else than `watching`. It is asked again
ten minutes later.

## Watching

- `screens.list` and the event `screens.changed` say which screens a conversation
  has. `screens.stream` waits up to a second for what comes after the chunk a client
  has, as `mobiles.stream` does. `core/src/reel.rs` keeps the film for both, from
  its last whole picture on.
- One view is open per screen (`view.rs`) while somebody asks, and closes about
  three seconds after the last question. Nothing is filmed before.
- A view that fails says why for fifteen seconds. The next question after that opens
  another. So it goes for one that only ended while its program is still in the list:
  it is `failed` without a reason, for `ended` means that the program is over.
- A client reads `screens.list` again each time its connection comes back: a program
  may have ended or begun meanwhile. Until the next picture, the last one is not
  live.
- A client that plays no H.264 sends `pictures: true` and gets JPEG
  (`pictures.rs`): `ffmpeg` on the machine of the conversation makes them, one for
  each picture of the film. It runs while such a client asks. Without `ffmpeg` the
  answer says so. The desktop window is such a client: it carries no decoder of
  video.

## Control

- `screens.take` gives a hand, an id that `screens.input` and `screens.release`
  need. The last one who takes it has it, and what the one before held comes up.
  `Screen.hand` says to everybody who watches whose it is. Only the client that took
  it can use it: from any other one it is refused, and its release does nothing.
- A client whose connection was cut may read its own hand in `Screen.hand` until the
  core lets go of it. It keeps the id of its last hand and does not say that
  another device has the control.
- The system marks a screen as held at the first input. The core sends one that does
  nothing as a hand is taken, a Shift that goes up, for the agent to know at once.
- The core keeps which keys and buttons are down (`hand.rs`). It lets go of them when
  the hand is given back, when the connection of its client ends and when that
  client asked for no picture for about six seconds.
- The system takes a hand back after five minutes without input. `held` then turns
  false and the person watches again.
- `screens.input` and `screens.release` run in the order they were sent
  (`router::in_turn`), four of them on their way at most. The moves of one frame
  become one.
- Where there is no keyboard, both panels draw keys. One finger on the picture is the
  mouse, the first that lands there, while others hold these keys: each comes up with
  its own finger, and not when the picture loses the keyboard.
- A client gives its hand up at the first input that fails, whatever the reason: a
  key that came up there may still be down here.
- Why the system refused an input is not logged, for it may quote what was typed.

These calls need the scope that Device needs. An agent has none of them, and a
screen answers only for its own conversation.

## The two panels

| | `packages/ui` | `crates/app` |
| --- | --- | --- |
| The surface | `components/ScreenSurface.svelte` | `panel/screens.rs`, `screens/view.rs` |
| The film | `lib/screen-watch.ts`, `lib/device-stream.ts` | pictures |
| The hand | `lib/screen-hand.ts` | `screens/hand.rs` |
| The names of the keys | `lib/screen-keys.ts` | `screens/keys.rs` |

A key goes by its place on the keyboard, under the name it has on one of the United
States. Repeats are not sent: the program makes its own. Two presses of Escape
within 600 ms give control back. The first one reaches the program.

The first screen of a conversation brings the surface to the front, as an agent that
opens a device does. Those that follow do not, for a play lasts a minute.

## Tests

- `crates/cli/tests/it/screens.rs` is the system for a real core: one film for all
  who watch, pictures, keys that come up, a hand that is taken.
- `crates/app/tests/window/screens.rs` is the system for the real window.
- `packages/ui`: `ScreenSurface.test.ts`, `screen-hand.test.ts`.
- `tests/contract/screens.ts` holds the client in memory to the contract.
