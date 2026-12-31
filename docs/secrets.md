# Secrets

When an agent needs a key, ask it to open Secret Drop. Check the reason on
the card and choose how long the key should last. Enter the value only in the
masked field. Keep it out of the conversation.

## Paste a key into a message

When Boite recognizes an API key in pasted text, **API key detected** opens
before the paste enters your draft. Check the masked preview. The eye button
shows one key at a time. If you paste several keys, the list shows each
distinct value once, in the order you pasted them.

Pick a lifetime (1 hour by default) and choose **Protect the key** or
**Protect the keys**. The same lifetime applies to the whole list, up to 64
keys per paste. Boite replaces every occurrence it recognizes with a reference
and leaves your other words intact. The agent chooses the variable name when
it uses the key.

Send or queue the message within ten minutes. While it waits, the key
stays in memory and the agent cannot use it. The lifetime starts when
the conversation receives the message. If the key expires or you switch
projects, paste it again in the right conversation. You can
revoke the key in **Keys for agents**.

Escape or the close button discards the paste. **Paste anyway (not good)**
inserts the original text, which can be saved on disk and sent to the agent.
Boite checks common key formats, assignments such as `API_KEY=...`,
authorization headers and some random-looking values on their own lines.
Check the draft before sending it. A key with no distinctive format can
look like an ordinary identifier, and typing a key bypasses the paste check.
When in doubt, ask the agent to open a Secret Drop card.

## Give an agent a key

1. The agent opens Secret Drop when it needs a secret or you tell it you're
   ready to provide one. The card above the message box shows its name and
   why it's needed.
2. Type or paste the value in the field, up to 16 KiB. It is a password
   field: masked on screen and for screen readers, and never shown to the
   agent. Your password manager may offer to save it. Near the limit the card
   counts the size; a longer value is marked and cannot be sent.
3. Pick how long the agent may use it: Once, This turn, 1 hour (the default)
   or Conversation. The arrow keys move between the four.
4. Press Send, or Decline to refuse. On a wide screen Send names the time you
   picked, such as Send for 1 hour.
5. The conversation shows a receipt, such as "API_KEY kept until 14:32", with
   a Revoke button while the key is held. The value itself never enters the
   history.

The card waits ten minutes by default, up to an hour when the agent asks for
longer. Stop, the end of the turn or the timeout close an unanswered card.

![An empty Secret Drop card with the one-hour lifetime selected](images/secret-drop.png)

[See the card on a phone](images/secret-drop-phone.png).

## Where the value goes

Each use goes one of three ways:

- as an environment variable for one command;
- on the standard input of one command;
- written as `NAME=value` in an env file inside the conversation's folder.
  The file must be untracked by git, and ignored by git unless the agent asks
  otherwise. Other lines of the file stay as they were.

Command output comes back with the value masked.

## How long it lasts

Boite keeps the value in memory only, never on disk, in the system's
password vault or in the logs. The choice on the card sets when it is erased:

| Choice | Uses | Erased |
| --- | --- | --- |
| Once | one | after its use, 10 minutes after you send it or at the end of the turn |
| This turn | any number | at the end of the turn that asked for it |
| 1 hour | any number | one hour after you send it |
| Conversation | any number | when you revoke it |

Whatever the choice, Boite also erases it when you revoke it, when the
conversation is archived or removed, when its project is removed, and when
Boite stops or restarts.

A use that Boite refuses before the value reaches the command, such as a
folder outside the conversation or a program that does not exist, does not
spend a Once key: the agent fixes the call and uses the same key again.

## See and revoke keys

The receipt in the conversation says until when the key is kept, and its
Revoke button erases it at once; the receipt then reads "API_KEY erased". A
card closed unanswered reads "API_KEY: request closed, nothing kept". Settings,
Providers, Keys for agents (search "secret" in Settings) lists
every key a conversation holds, with the conversation, its limit and how many
times it was used, each with its own Revoke. The agent sees the same list for
its own conversation with `boite secret list` and can revoke a key it no
longer needs.

## No project secrets

Boite keeps nothing for the project. There is no key store and no option to
keep a value.
A project's menu, Manage project, Keys for agents, opens that same list: a line
above it says the keys are shared by every project, with a Back button to the
view you came from.

## From a phone or another device

A paired phone or browser can answer the card. On the machine itself, over
Tailscale or over HTTPS, nobody can read the value on its way.

Over plain HTTP inside a private network, the card takes the value too and says
that someone on your network could read it. That is a page opened at a private
address such as `http://192.168.1.60:3773`, or at a local name such as `nas` or
`nas.local`. It is also an HTTPS page whose proxy, on another machine or in
another container, passes it on to Boite as plain HTTP.

Over plain HTTP from anywhere else, the card has no field. It can only be
declined: open Boite over HTTPS, Tailscale or its local address, or answer on
the computer it runs on.

HTTPS hides the value all the way when it is served on the machine that runs
Boite, by `tailscale serve` or a reverse proxy there, whether Boite listens on
loopback or on a private address. When Boite listens on a private address, a
page opened over HTTPS counts, and the desktop app counts only when that HTTPS
address is a name, such as `https://boite.example`, not an IP address.

## What masking does not cover

Boite replaces the value with `•••• (NAME)` in the text, reasoning, tool
output and terminal of every conversation, the one that asked and any other
that reads the file, and in logs and diagnostic exports, as long as
Boite runs. Masking works only inside Boite, and it has gaps:

- A value shorter than eight bytes is not masked.
- The command that receives the value is not sandboxed. It can print it,
  store it or send it elsewhere.
- An agent can read a file the secret was written to. That value then reaches
  the agent's model provider.
- Boite does not erase the env file it wrote to. Delete it yourself when you
  no longer need it.
- Memory-only storage does not protect against swap, crash dumps or a
  compromised machine.

## Going further

- [Permissions](permissions.md): what the agent may do without asking.
- [Phone](phone.md): pair a phone and open Boite over HTTPS.
- [Privacy](privacy.md): what leaves your machine.
- See the technical reference on [secrets](internals/secrets.md).
