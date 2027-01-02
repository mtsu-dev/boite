# Accounts

Open Settings, Providers on the machine that runs the agent. Expand the
agent's row to check its accounts. You can reuse [a command-line
login](#your-command-line-login), [add another
account](#add-a-second-account-for-the-same-agent) or use [a subscription
proxy](#the-subscription-proxy).

## Sign in to an agent

[See Providers on desktop](images/provider-connect.png) or [on a phone with owner access](images/provider-connect-phone.png).

1. Find the agent in Providers. If it is missing, look under **Add an agent**.
2. Press **Sign in** beside the agent. If you see **Set up**, follow the
   [installation steps](supported-agents.md#connect-an-agent) first.
3. Choose a sign-in method. **Use terminal login** links an existing login
   on this computer when available. **Install and sign in** downloads the
   agent before starting sign-in.
4. For a browser sign-in, press **Open the sign-in page**. If the page gives
   you a code, paste it in Boite and press **Send**. For Codex, enter the
   code Boite shows you on the ChatGPT sign-in page instead.

For OpenCode, choose **Set up**, then **Install** to use the free models
without an account. Sign in only to use your own plan or key.
If Boite reports that installed files are missing, choose **Reinstall**.

If Boite is waiting for a gateway account, choose **Check again** to refresh
the list. The gateway handles sign-in.

OpenCode, Grok, Hermes Agent, Mistral Vibe and pi open a terminal under the
row. In pi, type `/login` and choose your sign-in method. In Hermes Agent,
choose a model and enter its key. Follow the terminal's prompts, then press
Close the terminal once you are signed in.

- The Antigravity copy Boite installs uses a personal Google account.
  For a work account, see [Gemini Enterprise](#gemini-enterprise).
- On a phone connected as the owner, Settings, Providers works as on a
  computer. Other paired devices cannot open it.

## Gemini Enterprise

1. Install the Antigravity CLI (`agy`) on the computer that runs your
   agents. You can skip the download for personal Google accounts.
2. In Settings, Providers, choose **Sign in** beside Antigravity. If you
   already have a personal account, open Antigravity and choose **Add
   another account**.
3. Choose **Connect my work account**. In the terminal, select Gemini
   Enterprise and finish in the browser with your work account. Close the
   terminal when you finish. If already signed in, choose **Already signed
   in? Use terminal login** to skip opening the terminal.
4. In the model picker, open Antigravity and choose the account you linked.
   New links are named **Gemini Enterprise**. Older links may still be named
   **Antigravity CLI**.

If Boite cannot find `agy`, enter its full path and try again. On Windows,
run `(Get-Command agy.exe).Source` in PowerShell to see the path.

**CLI linked** means Boite found the program. Check the active Google account
in the terminal before starting a conversation. Changing it there changes the
login used by the next CLI process. Choose **Open terminal** in the account
menu to check it again. Removing the link leaves the CLI signed in.

For a personal account, choose **Add another account**, then **Sign in with
Google**. Boite installs its own copy if needed.

If you use the Douane gateway for Antigravity, turn it off before adding
or using the CLI account.

## Your command-line login

Most agents already signed in on this computer show up on their own as
Your command-line login. Antigravity asks you to choose this explicitly.
Boite uses the login where it is and moves nothing.

Removing it only tells Boite to stop using it: the agent stays signed in on
your computer, and Boite does not pick it up again by itself. Choose **Use terminal login** to bring it back.

## Add a second account for the same agent

1. Open Settings, Providers and find the agent's row.
2. Press Add another account.
3. Sign in as above, with the other account.
4. Open the account menu and choose **Rename** to give it a name you
   will recognize. You can also check the connection or remove the account
   from this menu.

A second account is a Boite account: it keeps its own configuration and
login files, in Boite's data folder, apart from your terminal login. Pick it
for a conversation from the account chips in the model picker. Antigravity
keeps each Boite account separate from the local CLI.

pi can also use API keys from the environment or from the account's own
`models.json`. Then open its terminal once and close it: the account is ready.

Settings shows each account's name and its email. Boite asks Claude and
Codex for the email of a signed-in account on its own, a few seconds after
opening, so you do not need to press Check connection. Emails stay blurred until
you hover them, tap them on a phone, or press Reveal email.
Everywhere else in the app, in the limits, menus and dialogs, an email in an
account's name is blurred the same way and shows when you point at it. A system
notification cannot blur, so it leaves the address out.

## What isolated accounts share

A Boite account still runs with your own settings, instructions and skills.
Before each start, Boite takes them from your usual agent folder:

- A folder, such as `skills` or `plugins`, is linked. The account sees your
  current files, and an edit through it changes your own folder.
- A file, such as `settings.json`, is copied. If the agent edits its copy,
  your file wins again at the next start.
- Login files are never shared. Each account keeps its own sign-in.
- Something Boite did not put there is set aside with `.own-<date>` added to
  its name, never deleted.

| Agent | What it shares from your own folder |
| --- | --- |
| Claude Code | `settings.json`, `CLAUDE.md`, `skills`, `plugins`, `agents`, `commands`, `hooks`, `output-styles`, and the MCP servers of `.claude.json` |
| Codex | `config.toml`, `hooks.json`, `AGENTS.md`, `skills`, `rules`, `prompts`, `plugins` |
| Grok | `config.toml`, `hooks`, `AGENTS.md`, `AGENT.md`, `skills`, `trusted_folders.toml`, `installed-plugins` |
| pi | `settings.json`, `AGENTS.md`, `APPEND_SYSTEM.md`, `SYSTEM.md`, `extensions`, `skills`, `prompts`, `themes` |
| DeepSeek Harness | The hooks folder only |
| OpenCode | `opencode.json`, `opencode.jsonc`, `AGENTS.md`, `package.json`, its plugin, agent, command and skill folders, and `node_modules`; OpenCode 2 also shares `cli.json` |
| Antigravity | Your user skills from `~/.gemini`; its MCP servers and settings stay out |
| Hermes Agent | `skills`, `SOUL.md` |
| Mistral Vibe | `config.toml`, `AGENTS.md`, `agents`, `prompts`, `skills`, `skills.toml`, `tools`, `plugins`, `hooks.toml`, `trusted_folders.toml` |

An API key set inside a shared settings file applies to every account that
uses the file. A path Boite could not share is shown under the account in
Settings, Instructions and skills, Scripts your agents run; the agent starts
without it.

## When an account is signed out or removed

- If the account signs out or you remove it, Boite keeps the conversation
  and waits for you to sign in again or select another account. This keeps
  work conversations from continuing under a personal login.
- Press Sign in again or Account removed in the message box to reconnect or
  pick another account. Switching accounts shares the conversation context
  with the account you choose.
- Removing a Boite account signs it out of Boite and deletes its files. The
  confirmation says how many conversations still use it. You cannot remove
  an account while one of its turns runs or waits in the queue, or while a
  mochi uses it as its account, an allowed route or a subagent profile.
- Boite never rotates accounts by itself. [Plugins](plugins.md) can manage
  pools of accounts.

## The subscription proxy

As an option, Claude Code, Codex and both OpenCode versions can go through a
gateway you run, and Grok and Antigravity too when the gateway is Douane.
Muse Code goes through Douane when Douane pools a Meta subscription with at
least one account that is not disabled.
Antigravity then uses the Google accounts Douane pools, with no Google sign-in
in Boite. Antigravity's models, Gemini among them, run only in Antigravity:
Google bans an account used anywhere else, so the other agents are never
offered them through the gateway. Boite supports
Douane and CLIProxyAPI.

1. Open Settings, Providers, Subscription proxy.
2. Under Where the gateway runs, pick Remote gateway or Douane on this
   machine (the Douane plugin, from Settings, Plugins).
3. For a remote gateway, choose Douane or CLIProxyAPI and enter the API URL,
   the Limits dashboard URL and, if needed, the API key (optional). Both
   URLs start with http:// or https://; one that does not is pointed out
   under its field. Switching gateways keeps a dashboard URL you typed.
4. Turn on Use a subscription proxy and press Save proxy.

While it is on:

- Each proxied agent shows one account named after the gateway, and this
  machine's own sign-ins are not used for it. OpenCode is the exception: it
  adds the gateway beside its own providers, and this machine's OpenCode Go
  sign-in still serves `opencode-go/` models.
- Limits shows the gateway's limits, or opens its dashboard inside Boite.
  The Use Douane (or Use CLIProxyAPI) switch there turns the gateway on and
  off, from a phone too.
- Under an account's limit, a red line such as "40% used outside Douane"
  means part of that limit was spent without going through Douane: someone
  used the account directly, from the official app, another device or a
  leaked token.
- Other agents keep their own configuration.

Turning the proxy off brings your local accounts back unchanged. Use HTTPS
when the key crosses a network you do not trust.

Move my connections to Douane, under the proxy settings, sends the sign-ins
and OpenCode API keys you tick to Douane, so nobody signs in again. Claude,
Codex and Grok tokens rotate: once Douane holds one, this machine's copy stops
working, so turning the gateway off later means signing in again here. API
keys are copied as they are.

## DeepSeek Harness

Install DeepSeek Harness on the machine that runs your conversations. On Linux
it needs Landlock and a recent `setpriv` with Landlock support. On a Mac it
needs the system sandbox. Keep projects outside Boite's data directory.

On a BoiteOS version that supports it, DeepSeek Harness also runs in the sandbox
of its conversation, like Claude and Codex, when the conversation is in a
project. If that sandbox refuses it, the turn stops and shows the reason. A
program it leaves running there ends with it.

In Settings, Providers, choose **Set up Douane** beside DeepSeek Harness.
Connect a Douane gateway with at least one subscription that serves DeepSeek,
such as OpenCode Go, and enable it. There is no separate DeepSeek sign-in.
Turning off Douane makes this agent unavailable.

![Set up Douane beside DeepSeek Harness on a phone](images/dsh-account.png)

Pick DeepSeek Harness in the composer. Effort starts at Max. You can attach
images or ask the agent to read an image file in the project. If you need
the agent to inspect an earlier image again, attach it again or give its
path. Only the images of the current request are sent.

The picker lists the DeepSeek models from V4 on that Douane serves, the newest
version of each, under the name of the subscription or service behind it:

- **Auto** has the models you make in Douane, on its Models page. Douane picks
  the subscription for each request, in the order you gave there. A new one
  appears here by itself, under the name you gave it, even if it uses
  another model than DeepSeek. The limits of an Auto are in Douane: Boite does
  not know which subscription answers.
- Any other row stays on its own source, and stops when that source has no
  quota left.

You can change source in the middle of a conversation.

![The DeepSeek Harness tab with Auto and its sources](images/dsh-picker.png)

## Going further

- [Supported agents](supported-agents.md): every agent and how to connect it.
- [Usage](usage.md): limits and quotas per account.
- [Models](models.md): picking an agent, model and account.
- [Plugins](plugins.md): the Douane plugin and account pools.
- See the technical reference on [accounts](internals/accounts.md),
  [providers](internals/providers.md#subscription-proxy).
