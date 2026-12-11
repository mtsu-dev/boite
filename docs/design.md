# Design canvas

Boite ships a native multi-artboard design canvas in the right panel, stored as
plain files inside the repository so any agent (Claude, Codex, ACP, pi) can
create, read, edit and iterate on designs with ordinary file tools and the
`boite design` CLI, with zero MCP server.

## On-disk layout

Each design lives under `.boite/designs/<slug>/` inside the thread's working
directory:

```
.boite/designs/<slug>/
  design.json        # manifest: title, frames, flow edges, live tweaks, pins, source metadata
  tokens.css         # shared CSS custom properties injected into every artboard
  frames/
    <frame-id>.html  # standalone HTML/CSS fragment per artboard
  assets/
    <hash>.png       # imported binary assets, served via ticketed /file/<ticket> URLs
```

`packages/core/src/design/store.ts` validates slugs, frame IDs and relative
paths so nothing can escape `.boite/designs/<slug>/`. A debounced `fs.watch`
watches the design folder and emits `design.updated` whenever an agent or editor
writes directly to `design.json`, `tokens.css` or `frames/*.html`.

## Navigation and tools

Desktop (≥ 720 px) opens an infinite pan/zoom canvas (`packages/ui/src/lib/design/camera.svelte.ts`)
with spring zoom, wheel/pinch zoom around the cursor, space-drag or hand pan,
fit-to-all (`1`), 100% (`0`), flow arrows between artboards and a live minimap.
Narrow screens (< 720 px) automatically switch to `DesignCarousel.svelte`, a
swipeable artboard deck with frame switcher pills and full access to Tweaks and
Pins.

| Tool / Shortcut | Behavior |
| --- | --- |
| Select (`V`) | Pan empty canvas, drag frame headers to reposition, drag bottom-right corner to resize |
| Hand (`H` or hold `Space`) | Pan anywhere |
| Pick (`C`) | Click any element inside an artboard to attach an `@element` reference to the chat composer |
| Pin (`P`) | Drop a numbered comment pin on an artboard; **Send to agent** compiles open pins into a structured prompt |
| Draw (`D`) | Sketch a freehand SVG annotation stroke attached to a feedback pin |
| Direct Edit (`E`, owner only) | Click text directly in an artboard to edit inline and save back to `frames/<id>.html` |

## Live Tweaks and design system extraction

The Inspector's **Tweaks** tab renders range sliders, color pickers, selects and
toggles declared in `design.json` (and auto-derived from `tokens.css` on
import). Changing a tweak updates `--var` CSS custom properties inside every
artboard in real time via `postMessage` and persists to `tokens.css` +
`design.json` on release.

**Extract from repo** (or `boite design extract <slug>`) scans the repository's
CSS/Svelte/Tailwind files for CSS custom properties and component symbols,
writing them into `tokens.css` and `design.json`.

## Importers

Importers live in `packages/core/src/design/importers.ts` and
`packages/core/src/design/figma-kiwi.ts` (lazy-loaded on first import so core
startup pays nothing):

- **Figma `.fig` file (offline)**: parses the ZIP archive, decodes the binary
  Kiwi `canvas.fig` payload, extracts `images/*` into `assets/`, translates
  auto-layout frames, fills, typography and strokes into Flexbox HTML/CSS, and
  derives design tokens.
- **Figma URL (REST API)**: fetches a file or specific `node-id` via
  `api.figma.com/v1/files/<key>` using the user's `FIGMA_TOKEN` (from Secret
  Drop or passed in the import modal, never logged or persisted in `design.json`).
- **Figma clipboard (`Ctrl+V`)**: paste directly onto the canvas; decodes
  Figma's clipboard HTML (`<!--(figma)...-->` / SVG fallback) into artboards.
- **Claude Design `.zip` / `.html`**: unpacks multi-screen HTML/CSS/asset
  exports or splits multi-artboard HTML (`<section data-artboard>`) into
  separate frames and extracts shared CSS variables into `tokens.css`.
- **Standalone HTML**: imports any local HTML file inside the workspace or
  pasted markup as an artboard.

## `boite design` CLI

Agents interact with designs via `boite design` (`packages/core/src/design/cli.ts`):

```
boite design help
boite design list
boite design create <title> [--slug <slug>] [--from-project]
boite design open [slug] [--frame <id>]
boite design inspect <slug>
boite design delete <slug>
boite design frame add <slug> <id> [title] [--title <t>] [--width <w>] [--height <h>] [--device desktop|tablet|mobile|none] [--file <path>]
boite design frame link <slug> <from-id> <to-id> [--label <text>]
boite design frame remove <slug> <id>
boite design import <path|url> [--slug <slug>] [--title <t>] [--kind figma-file|claude-design|figma-api|html] [--token <figma-token>]
boite design extract [slug] [--slug <slug>]
boite design resolve <slug> <pin-id> [--reopen]
```

## Security boundaries

- Every artboard iframe renders with `sandbox="allow-scripts"` (no
  `allow-same-origin`). Communication with the host UI uses `postMessage`
  tagged with a per-frame channel and random nonce.
- Binary assets under `assets/` are served through the core's short-lived
  ticketed `/file/<ticket>` route.
- `packages/core/src/access.ts` grants agents the 9 read/edit/import design
  methods on their own thread and keeps `design.delete` owner-only. Paired
  devices (`session`) can list, view and drop feedback pins (`design.list`,
  `design.get`, `design.annotate`) while edits, imports and deletion remain
  owner-only.
