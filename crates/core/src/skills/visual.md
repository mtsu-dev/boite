---
name: boite-visual
description: "A visual beyond a mermaid fence: a boite view page (simulator, animation, controls) or an HTML file to keep, what to draw and how to check it."
---

# Show it visually

Six ways, six jobs:

| Way | For |
|---|---|
| A ```mermaid fence or TeX in your answer | A diagram, a chart or a formula. No command: chat draws it. The default. |
| A ```view fence of HTML in your answer | What Mermaid cannot draw, kept small: a slider, an animation, a simulator. No command and no file: chat draws it in the app's look. |
| `boite view <page.html>` | A larger page, or one kept as a file, drawn in your answer after the paragraph it explains, in the app's look. |
| `boite attach <file>` | A file the user keeps or opens elsewhere: a capture, a clip, a PDF, a standalone HTML page. A line `![caption](file)` alone in your answer draws it under the paragraph it illustrates. |
| `boite preview <file.html>` | The project's own HTML, opened in the panel to try. |
| `boite design` (`boite-design` skill) | Editable UI mockups, multi-screen flows, Figma/HTML imports and pinned feedback in the Design panel. |

Read `boite view help` before your first page: it gives the page rules,
classes and colors, which a view block shares. This skill is about what to draw.

## Start from the question

Name the one question the reader has, then draw what answers it:

| Question | Drawing |
|---|---|
| In what order? | A connected sequence with inputs, outputs and failure branches |
| What belongs where? | A map with boundaries and what crosses them |
| What if I pick this? | A switch that changes the diagram and its consequence together |
| Why did it fail? | The expected path and the point where the real one stopped |
| Which option? | The options side by side, the deciding difference marked |
| How much? | A chart with real values, units and a baseline |

A row of cards shows no cause and effect: draw the arrows and label what
travels along them.

## Keep it honest and small

- Separate what was done and checked, what is proposed and what is unknown.
  Mark invented example values as examples.
- The first screen carries the answer; optional depth goes in `<details>`.
- A control earns its place when using it changes what the reader sees. No
  tabs that only split paragraphs.
- Use the user's language and words, and define a term the first time.
- Keep your written answer short and do not repeat what the page shows.

## A file to keep

When the user wants something to keep, share or print, write one
self-contained HTML file (inline CSS and JavaScript, embedded images, nothing
loaded from the network) and send it with `boite attach`. Check the same
file as below, then run `boite view` to show it in the chat as well.

## Check

Run `boite view check <page.html>` before publishing. It embeds the local
assets and loads the page with the view's kit and sandbox at desktop and
phone content widths (816 and 330 px), without creating any message,
artifact, tab or panel. It saves uniquely named PNGs in your current
directory. Open both captures, fix what you see and rerun the check.

For controls, write a local `checks.js` and run
`boite view check <page.html> --script checks.js`. The file is the body of
an async function, without a function wrapper. It runs after a fresh page
load at each width. Use DOM clicks and input/change events to exercise every
control, await updates, throw an Error when an assertion fails, and return
JSON values that show the resulting state. The captures show that state
after the script, even when it throws. Open those captures too.

The check uses the app's fallback palettes and fonts, not the connected
client's custom theme or selected fonts. Use `--scheme light` to check the
light palette; dark is the default. Errors or an unavailable browser exit
nonzero after saving available captures; `--json` returns capture paths.
Fix errors and advice before publishing with `boite view <page.html>`,
then place the page in your answer with the printed image line.
