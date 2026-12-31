# Supported agents

Find your agent in the table before installing it. Open Settings, Providers
to check what Boite found on this machine. If your agent already says Ready,
you can [choose a model](models.md) and start a conversation.

## The list

| Agent | Made by | On Windows | On macOS | On Linux | Sign in |
| --- | --- | --- | --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/setup) | Anthropic | Boite installs it | Boite installs it | Install it yourself | From Boite |
| [Codex](https://developers.openai.com/codex/cli) | OpenAI | Boite installs it | Boite installs it | Install it yourself | From Boite |
| [OpenCode 2](https://opencode.ai/v2/docs/) | OpenCode | Boite installs it | Boite installs it | Install it yourself | Not needed for its free models; from Boite for the others |
| [OpenCode 1](https://opencode.ai/docs/) (obsolete, replaced by OpenCode 2) | OpenCode | Boite installs it | Boite installs it | Install it yourself | Not needed for its free models; from Boite for the others |
| [Muse Code](https://developer.meta.com/ai/products/muse-code/) | Meta | Boite installs it | Boite installs it | Install it yourself | From Boite |
| Antigravity | Google | Boite installs it on x64 | Boite installs it on Apple Silicon | Boite installs it on x64 | Personal Google account or [Gemini Enterprise](accounts.md#gemini-enterprise) |
| [Grok](https://grok.com/build) | xAI | Install it yourself | Install it yourself | Install it yourself | From Boite |
| [Hermes Agent](https://hermes-agent.nousresearch.com/docs/getting-started/installation) | Nous Research | Install it yourself | Install it yourself | Install it yourself | From Boite, by choosing a model and its key |
| [Mistral Vibe](https://github.com/mistralai/mistral-vibe#installation) | Mistral AI | Install it yourself | Install it yourself | Install it yourself | From Boite, in a browser or with a Vibe key |
| [pi](https://github.com/earendil-works/pi) | Earendil Works | Install it yourself | Install it yourself | Install it yourself | Type `/login` in Boite's sign-in terminal |
| [DeepSeek Harness](https://www.npmjs.com/package/@deepseek-ai/dsh) | DeepSeek | Use a connected Linux or Mac host | Install it yourself | Install it yourself | A subscription with DeepSeek in Douane |

## Connect an agent

In Settings, Providers, look under **Add an agent** for agents you can
install. For example, open Antigravity to choose between a personal Google
account and [Gemini Enterprise](accounts.md#gemini-enterprise).

![Antigravity sign-in options in Settings](images/provider-connect.png)

[See Providers on a phone](images/provider-connect-phone.png).

1. With no agent connected, press Connect an agent under the message box and
   pick your agent. In Settings, Providers, each agent's row shows its next
   step, such as Set up or Sign in. Until the agent is ready, the
   row also says what it needs, such as a Claude plan or an Anthropic API key.
2. Boite installs the agent when it can and tells you the download size
   first. Otherwise it opens the agent's own installer page.
3. Follow the agent's sign-in prompts in the browser or in Boite's terminal.
   For pi, type `/login` in that terminal and choose your sign-in method. For
   Hermes Agent, choose a model and enter its key in Boite.
4. Start a conversation and pick the agent and model under the message box.

Most agents you already use in a terminal show up as ready with your existing
sign-in. For Antigravity, choose **Already signed in? Use terminal login**
to link that account.

OpenCode needs no account for its free models. Once its row reads
**Ready · free models**, you can start a conversation. Press **Sign in**
to add the models of your own plan or key. [Accounts](accounts.md) explains
how to add a second account for the same agent.

OpenCode 2 is on by default when you have made no choice in Providers. OpenCode
1 still runs. In Providers, open the OpenCode row to see both versions and their
individual switches.

## What each agent can do in Boite

| Agent | Attach images | Plan mode | Asks before acting | Automatic titles | Side questions | Native fork and rewind |
| --- | --- | --- | --- | --- | --- | --- |
| Claude Code | Yes | Yes | Yes | Yes | Yes | Yes |
| Codex | Yes | Yes | Yes | Yes | No | Yes |
| OpenCode 2 | Yes | Yes | Yes | No | No | No |
| OpenCode 1 (obsolete) | No | Yes | Yes | No | No | No |
| Muse Code | Yes | Yes | Yes | No | No | Yes |
| Antigravity | Yes | No | Yes | No | No | No |
| Grok | No | Yes | Yes | No | No | No |
| Hermes Agent | Yes | No | Yes | No | No | No |
| Mistral Vibe | Yes | No | Yes | No | No | No |
| pi | On models that read images | No | No | Yes | Yes | Yes |
| DeepSeek Harness | Yes | Yes | Yes | Yes | Yes | Yes |

- On a pi model that takes text only, you can still attach other files. If
  you switch to that model with an image in your draft, or add an image while
  pi picks that model from its settings, remove the image or switch
  models to send.
- Plan mode: the agent proposes a plan and waits for your approval before it
  changes anything.
- Asks before acting: the agent requests permission in the chat before it runs
  a command or edits a file. pi never asks.
- Native fork and rewind can resume the agent's saved session at a turn
  boundary. Other cuts carry the retained conversation into a new session.

Antigravity starts without its own subagents, as Claude and Codex do: Boite's
[subagents](subagents.md) take their place, so `/swarm` cannot add workers
either. A release older than 1.4.2 keeps them: when it starts helpers and pauses
to wait for them, the conversation keeps working until they report and
Antigravity writes its answer. Stop ends Antigravity and its helpers.

Every agent keeps its conversation when you close and reopen Boite, and you can
[switch agent or model](models.md) in the middle of a conversation.

## Use an agent that is not listed

Any agent that speaks the Agent Client Protocol (ACP) works. In Settings,
Providers, fill the Local ACP command card with a name and the command that
starts the agent, then press Add provider. A field still empty is named
under the form, and a command this machine cannot find is refused. The agent
then appears in the model picker like the others.

## Hide an agent you do not use

In Settings, Providers, open the agent and expand **Advanced settings**.
Turn off its switch. An agent that is turned off
disappears from the model picker. Nothing is uninstalled and your sign-in stays.
To enable it again, find its switch under **Turned off**. The picker lists
an enabled agent once it is installed.
A conversation on an agent that is turned off shows Turn on below it, which
turns the agent back on if you own the machine. You can also pick another
model in the agent chip to continue.

## Going further

- [Accounts](accounts.md): several accounts for one agent.
- [Models](models.md): change agent or model inside a conversation.
- [Usage](usage.md): tokens, cost and subscription limits per agent.
- [Updates](updates.md): how Boite keeps the agents up to date.
- See the technical reference on [providers](internals/providers.md), for contributors
  and for adding an agent to Boite.
