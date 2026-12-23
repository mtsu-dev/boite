# Context modes

A conversation normally starts with everything the user set up: the
instruction files (`CLAUDE.md`, `AGENTS.md`), the Boite and brain guides Boite
adds to the first message, the MCP servers, the hooks and every built-in tool.
A context mode starts it without some of that, and can give it rules of its
own. It suits a small worker that only needs its brief, a review that must not
know the house rules, or a benchmark that compares models on equal footing.

The mode is fixed when the conversation is created. Moving it to an account
of another provider resolves it again on that provider (`resolveContextOn`): a
preset becomes that provider's preset, a custom mode keeps its parts and rules,
and a custom tool list, which names the previous agent's tools, refuses the
move. A conversation with a mode shows a badge in its header and on its row in
the Subagents tab: the preset's name, `+ rules` when it has rules, and a tip
listing what it left out, in full or in part, its tools and the start of its
rules. In the header the badge's icon opens the tip on hover, keyboard focus or
a tap (`InfoTip`); the row, itself a button, keeps it as a tooltip. A phone
shows the badge's icon alone in the header. `boite delegate list` adds `context=<label>` to the child's route.

## Presets

| Preset | Instruction files | Guides | MCP servers | Hooks | Tools |
| --- | --- | --- | --- | --- | --- |
| `full` (default) | yes | yes | yes | yes | all |
| `light` | no | no | no | yes | Bash, PowerShell, Read, Write, Edit, Glob, Grep |
| `neutral` | no | no | no | no | all |

`light` keeps the user's hooks, so their guards still run. On Windows with
Claude Haiku and a 100k compaction window, `/context` measured 34.9k at startup
with the whole setup and 12.7k with `light` (2026-10-13). `neutral` runs no
hook of the user's at all; Boite's own permission and reporting callbacks
still run.

## Asking for one

Every field is optional, and nothing at all means `full`:

| Field | Meaning |
| --- | --- |
| `preset` | `full`, `light` or `neutral` |
| `keep` | Parts kept on top of the preset: `instructions`, `guides`, `mcp`, `hooks` |
| `drop` | Parts left out on top of the preset |
| `tools` | Built-in tools to keep, by the agent's own names. Left out: the preset's |
| `rules` | Up to 4,000 characters. They open every fresh session, before anything else the agent is told, and say they take precedence |

A mode that matches a preset carries its name; anything else reads `custom`.
A bad field is refused with its name, for example
`context.drop: expected a list of instructions, guides, mcp, hooks`.

From an agent:

```sh
boite delegate spawn "Count the parser lines" --context light
boite delegate spawn "Review the diff" --context neutral --rules-file review-rules.md
boite delegate spawn "Benchmark" --context neutral --keep mcp --tools Read,Grep,Bash
boite thread new my-project "Audit the API" --context neutral --rules "No prior decisions."
```

`--keep` and `--drop` take a comma-separated list, and `--rules-file` reads
the file from where the command runs. The same object goes in
`delegation.spawn`, `threads.create`, `agent.spawn` and a workflow step's
`context` field, as an object or a preset name.

## What each provider honours

Boite writes the guides and the rules itself, so every provider takes `guides`
and `rules`. The rest depends on what each agent can be told at launch:
`contextAbility` in `packages/contracts/src/context-mode.ts` lists it per
provider, and `resolveContextFor` applies it.

- A preset starts with what the provider can leave out. A part it cannot
  leave out reads kept in the thread's mode; a part it leaves out only in part
  is listed in the mode's `partly`, and the badge's tooltip says "Started with
  part of". `light`'s tools become the agent's own names.
- A part named in `drop`, or a `tools` list, that the provider cannot honour
  in full is refused with its field and what stays, for example `context.hooks:
  Antigravity always starts with its own hooks; on it, drop only guides` or
  `context.instructions: Codex keeps the global AGENTS.md of its CODEX_HOME; on
  it, drop only guides, mcp, hooks`. A preset still drops such a part in part.

| Provider | Instruction files | MCP servers | Hooks | Tools |
| --- | --- | --- | --- | --- |
| Claude | all | all | all | any list |
| pi | part: `SYSTEM.md` stays | all | all, or part when its launch arguments name an `--extension` | any list |
| dsh | all | all | all | any list |
| OpenCode 1 | part: AGENTS.md and config `instructions` stay | all | all | any list of its own names |
| OpenCode 2 | part: AGENTS.md and config `instructions` stay | all | all | none: every tool stays |
| Codex | part: the global `AGENTS.md` stays | all | all | `light`: its optional tools go, no list |
| Antigravity | none | part: its own `mcp_config.json` stays | none | any list of its own names |
| Others (Grok, Hermes, Vibe, Muse) | none | none | none | none |

How each one does it:

- **Claude**: instruction files through `CLAUDE_CODE_DISABLE_CLAUDE_MDS`, MCP
  servers through `strictMcpConfig` and an empty server list, hooks through
  `disableAllHooks`, tools through the SDK's `tools` list. The user's settings
  still load, so a per-model compaction window or permission rule applies.
- **pi** (`contextArgs` in `drivers/pi/mapping.ts`): instructions through
  `--no-context-files --no-skills --no-prompt-templates` and an empty
  `--append-system-prompt`, which stands in for `APPEND_SYSTEM.md` (pi reads
  that file only when no such flag is given). MCP through `--no-mcp`, which
  turns off pi's built-in MCP extension alone, so `light` keeps the user's hook
  extensions. Hooks through `--no-extensions`; Boite's own `--extension`
  modules still load. Tools through `--tools`; `light` keeps `bash, powershell,
  read, write, edit, find, grep`. A third-party MCP bridge installed as an
  extension goes only with hooks. pi has no switch for `SYSTEM.md`, which
  replaces its system prompt (the agent folder's, or a trusted project's
  `.pi/SYSTEM.md`), and loads an extension the launch arguments of any of
  its profiles name even under `--no-extensions`: both read as `partly`.
- **OpenCode** (`drivers/acp/opencode-context.ts`). OpenCode 1.19.3 reads
  config from `$XDG_CONFIG_HOME/opencode` (OpenCode 2's profile points
  `XDG_CONFIG_HOME` at its own home), the file `OPENCODE_CONFIG` names, each
  `opencode.json(c)` from the folder up to the repository root and each
  `.opencode` folder on that way, `~/.opencode`, the folder
  `OPENCODE_CONFIG_DIR` names, the inline config (JSONC) and last
  `OPENCODE_PERMISSION`. The mode leaves every config where it is.
  Instructions only in part: `OPENCODE_DISABLE_CLAUDE_CODE` and
  `OPENCODE_DISABLE_EXTERNAL_SKILLS`. The AGENTS.md files and each config's
  `instructions` stay, hence `partly`: the only switch for the project's,
  `OPENCODE_DISABLE_PROJECT_CONFIG`, drops the whole project config, its
  servers, plugins and models with it, and moving the global config home
  breaks under a sandbox whose `/tmp` the core does not share. MCP servers go
  off by name in `OPENCODE_CONFIG_CONTENT`, each one a config names in the
  syntax of the version: version 1 `mcp.<name>` gets `enabled: false`,
  version 2 `mcp.servers.<name>` gets `disabled` beside its definition, since
  OpenCode 2 drops an entry without one. Hooks run as plugins: version 1
  `OPENCODE_PURE` and `OPENCODE_DISABLE_DEFAULT_PLUGINS`, version 2
  `plugins: ["-*", "opencode.*"]`. Version 2 reads that list in order after
  the plugins it found: `-*` turns every one of them off, including its own
  providers, tools and model list, which are plugins named `opencode.*`, and
  `opencode.*` turns those built-ins back on. Without it the agent has no
  model at all. Tools, version 1 only: a `deny` permission for each
  built-in left out, which removes its schema from the model request
  (`PermissionNext.disabled`). OpenCode takes the last rule that matches a
  tool, a merge keeps a key where it first came, and an agent's own rules come
  after the config's, so each denial takes a key no config holds
  (`webfetch*`, or `webfetch**` when one does), added last to the inline
  config, to `OPENCODE_PERMISSION` and to each agent a config or a markdown
  agent file names. Its `edit` permission covers `write` and `apply_patch`,
  so keeping one keeps the three. Version 2 still sends a denied tool's
  schema to the model, so it keeps every tool. Protected execution has its
  own shadow configuration and ignores the mode.
- **Codex** (`contextConfig` and `contextArgs` in `drivers/codex/protocol.ts`):
  the mode goes in the thread's own
  [`config`](providers.md#codex-settings), and on the command line only what
  the app-server reads outside a thread. Instructions through
  `project_doc_max_bytes=0` and the skills switches
  (`skills.include_instructions=false`, `features.skip_host_skill_discovery=true`,
  and `skills.bundled.enabled=false` at launch). The user's global
  `$CODEX_HOME/AGENTS.md` has no switch and stays, hence `partly`. MCP servers
  go off by name in the thread's `config`, plugins and apps at launch.
  Hooks through `features.hooks=false`. The thread's `config` beats a launch
  argument's `--enable`, unlike `--config`: Codex 0.174.0 applies a launch
  argument's `--enable` after every `--config`, so a feature the user enables
  there and Boite's own arguments turn off also gets `--disable`
  (`overUserEnables`), only then, since `--disable` of a feature an older
  Codex does not know stops it. A feature the user's own arguments both turn
  off and on stays as Codex settles it.
  Codex keeps no tool list by name: `light`
  turns off its optional tools as a block (`NO_OPTIONAL_TOOLS`: web search,
  browser use, computer use, the in-app browser, image generation, `view_image`
  and memories) and keeps its shell, `apply_patch` and the checklist; the mode
  records every tool with `tools` in `partly`. An explicit `tools` list is
  refused.
- **Antigravity** (`antigravitySessionMeta` in `drivers/antigravity.ts`): a
  tool list goes as `_meta.antigravity.enabledTools` on `session/new` and
  `session/load`, from 1.4.2; an older or unnamed release refuses the session
  rather than start with every tool. `light` keeps `run_command, view_file,
  create_file, edit_file, find_file, search_directory, list_directory`;
  `invoke_subagent` is off in every session and no list can name it. The
  agent always reads the workspace's `AGENTS.md`, `.agents/rules/` and skills, and has no switch for its `config/mcp_config.json` or
  `hooks.json`. Its `GEMINI_HOME` is the account's own folder, so only a shadow
  one per thread could drop them, which Boite does not build. Boite's own MCP
  servers still go, hence `partly`.
- **Other ACP agents and Muse**: guides and rules alone. Their presets keep the
  rest and say so.

### Measured saving

One `reply ok` turn in `full` and in `light`, reading the input tokens the
provider reported, in this repository's root:

| Provider | Full | Light | Saved | Date | Command |
| --- | --- | --- | --- | --- | --- |
| Claude Haiku (Windows) | 34.9k | 12.7k | 22.2k | 2026-10-13 | `/context` at startup |
| Codex 0.174.0 (ChatGPT plan) | 24,343 | 15,926 | 8,417 | 2026-12-08 | `codex exec --json` with `light`'s settings, all as `--config` arguments then, and the user's three MCP servers off |

The Codex `light` turn still carries the 14 KB global `AGENTS.md` of the
machine it ran on. pi, OpenCode and Antigravity were not measured: pi was not
installed, the OpenCode accounts reachable had no working subscription key,
and Antigravity was not reachable from the machine that ran the check.

The core has one mode of its own that no request asks for:
`TOOL_FREE_CONTEXT`, no instruction file, guide, MCP server, hook or built-in
tool (an empty `tools` list). The memory pass of a mochi runs in it
([mochis](mochis.md)). Claude honours all of it; Codex, pi, OpenCode and
Antigravity leave out what they can (see the memory pass in
[mochis](mochis.md)), the thread's `plan` mode restricts the rest, and any
tool such a thread asks for is denied without a card.

A conversation with a mode carries `BOITE_CONTEXT=<label>` in its environment,
and `BOITE_GUIDES=0` when it drops guides: a hook that adds a guide of its own,
such as a shared instruction set, can check it and print nothing
([hooks](hooks.md#isolated-accounts)).

For Claude, a context mode's guides and instruction-file choices override
`BOITE_GUIDES` and `CLAUDE_CODE_DISABLE_CLAUDE_MDS` from the provider profile.
Keeping a feature unsets its flag; dropping it forces the disabling value.
Conversations without a mode keep the profile values. A `full` request without
rules resolves to no mode.
