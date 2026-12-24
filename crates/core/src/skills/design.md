---
name: boite-design
description: "UI mockups, multi-screen flows, Figma/HTML imports and pinned canvas feedback in the Design panel."
---

# Design canvas

Use the Design panel when the user wants UI mockups, multi-screen flows,
editable prototypes, Figma or HTML imports, or iterations on pinned feedback.
For diagrams, charts or small interactive chat widgets, use `boite-visual`
instead.

## Start or inspect

```sh
boite design list
boite design create "<title>" [--slug <slug>] [--from-project]
boite design extract [slug]
boite design import <path-or-figma-url> [--slug <slug>] [--title "<title>"]
boite design inspect <slug>
boite design open [slug] [--frame <id>]
```

- `--from-project` (or `boite design extract`) pulls CSS variables and component
  names from the repo into `tokens.css` so artboards match the project.
- `import` accepts a local `.fig` file, a Figma URL (set `FIGMA_TOKEN` via
  Secret Drop or env; avoid `--token` on the command line), a Claude Design
  `.zip`/`.html` export, or plain HTML (`data-artboard` sections become separate
  frames).

## Add, connect and edit artboards

```sh
boite design frame add <slug> <id> [title] [--file <path>] [--width 1280] [--height 800] [--device desktop|tablet|mobile|none]
boite design frame link <slug> <from> <to> [--label "<text>"]
boite design frame remove <slug> <id>
```

Files live in `.boite/designs/<slug>/` (`design.json`, shared `tokens.css`,
`frames/*.html`, `assets/*`). Edit `tokens.css` and `frames/*.html` directly
on disk: the open Design panel live-reloads every change. Use `boite design`
for `design.json` updates (frames, links, annotations) so concurrent edits do
not conflict. Run `boite design open <slug>` so the user sees the canvas.

## Handle user pins

User messages with attached Design pins include the slug, frame, selector,
coordinates and comment. Inspect `.boite/designs/<slug>/` (or run
`boite design inspect <slug>`), edit the frame HTML or `tokens.css`, and mark
each addressed pin resolved:

```sh
boite design resolve <slug> <annotation-id> [--reopen]
```
