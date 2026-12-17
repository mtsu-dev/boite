# Design canvas

Use Design to compare screens and point out changes without describing their
location in words. In a Nightly or Dev build, open Settings, Experiments and
turn on [Design canvas](experiments.md).

Open the [right panel](panel.md) and choose Design, or press G while the
panel menu is open. Pick a design by name, create one or choose Import.

![Two artboards, a minimap and shared design tokens](images/design.png)

[See one artboard at a time on a phone](images/design-phone.png).

## Review a design

Drag the background to pan. Roll the wheel or pinch to zoom around the pointer.
Click the minimap to move to another area. Press 1 to fit every artboard or 0
for actual size. On a phone, swipe across the artboard, tap its name or use
the arrows at the bottom to switch screens.

| Tool | What to do |
| --- | --- |
| Select (V) | Drag an artboard to move it. Drag its lower right corner to resize it. |
| Hand (H) | Drag anywhere to pan. Holding Space also works. |
| Pick (C) | Click an element to reference it in the conversation. |
| Pin (P) | Click a spot and type a comment. |
| Draw (D) | Draw a stroke and add a comment to it. |
| Direct edit (E) | Select text or change the selected element in the inspector. |

In Direct edit, the inspector shows a contrast ratio for opaque text on an
opaque background. It leaves out the ratio when either color is transparent
because the layers underneath affect the result. Direct edit is disabled on
artboards that include scripts so live DOM state is not saved over the source
file.

Open Pins in the inspector to review, resolve or reopen comments. Attach the
open pins to your message to put cards above the text box. Click a card to
preview the comment and its location, or use its close button to remove it.
Attaching the same pins again refreshes the cards. Send the message with or
without extra text. Click a sent card to return to the artboard. Copying the
message includes your text and the numbered pin comments.

Paired devices can read designs and add new pins. Use the owning machine to
resolve or remove pins, import designs, change artboards or delete a design.
If someone else saves first, the canvas reloads their changes and asks you to
retry your edit.

## Import artboards

- Open a local Figma `.fig` file for offline conversion. When the converter
  cannot read the frames, it uses the embedded thumbnail if available.
- Use a Figma file or node URL to fetch it from the Figma API. Enter a Figma
  token in the dialog or set `FIGMA_TOKEN` for the core. The project keeps the
  file link and optional node ID. The token stays out of the design files.
- Paste a Figma selection or HTML, or drop an HTML file or a Claude Design
  ZIP export. HTML sections marked `data-artboard` become separate screens.

Figma imports approximate the source in HTML and CSS. Check layout, fonts
and images after conversion. The [remote resources policy](internals/enterprise.md)
can disable URL imports and remote resources in artboards.

## Edit the files

Designs live under `.boite/designs/<slug>/` in the conversation's working
directory. Each folder contains a `design.json` manifest, shared `tokens.css`,
HTML artboards in `frames/` and imported images in `assets/`. Changes to these
files reload the open canvas.

Use Tweaks in the inspector to adjust shared CSS variables across artboards.
Extract from repo reads CSS variables and component names from the project.
If it finds no variables, your current styles stay in place.
The [design commands](internals/cli.md#design-canvas) let an agent open a
specific frame, add screens, connect them with arrows and resolve pins.
