# Server browser live view, 2026-12-07

Measured with Bun 1.4.2 and Chrome 158 on Windows 11, an 8-core desktop
processor, against `6a19ac100` (before) and this branch (after). The scratch
core and its Chromium are held to four physical cores and drawn in software
(`BOITE_BROWSER_GPU=off`), as on a server without a GPU; the viewer is the
production UI in a hidden Chrome, dark theme, on the same machine. Pages are
made up by the bench. No real site, account or profile was used.

```sh
bun bench/server-browser.ts --idle --json run.jsonl --label before
bun bench/server-browser.ts --sizes= --relay --json run.jsonl --label before
bun bench/server-browser.ts --sizes= --shapes shapes --json shapes.jsonl --label before
bun bench/server-browser.ts --gpu --idle --json gpu.jsonl --label gpu-before
# the same with this branch's core, then
bun bench/lib/server-browser-report.ts run.jsonl after.jsonl
```

The bench is the same on both sides; only the core's sources change.

Each size runs 5 clicks, 5 keys, a burst of keys, 5 wheel notches, 5 s of
scrolling, 5 s of drag on the form's pad, 5 s of watching a moving page and
5 s at rest. Panels: `narrow` the default panel of a 1920×1080 window,
`wide` a 900 px panel, `full` the panel maximized, `phone` 390×844 paired as
a phone; each at a screen density of 1 and 2. One run per side: medians of 5
gestures move by 5 to 10 ms between runs, and a p90 of 5 is the worst but
one, so single outliers are noise (see the click p90 note below).

## Changes

1. **Input lets the picture go at once.** A viewer's click, key, wheel or
   drag acknowledges the picture Chromium holds, and for a second after it
   the stream is paced at 33 ms instead of 100 ms.
2. **Scrolling stays sharp under 960 px.** Pictures shrink while the page
   moves only when they are wider than 960 px, and never under half.
3. **Software drawing at scale 1.** Without a GPU every page was drawn at
   twice its CSS size, four times the pixels; it is now drawn at its size.
   A probe of the animated page at 418×904: 137 % of a core at scale 2,
   42 % at scale 1; at 1264×705, 234 % against 85 %.
4. **No still loop between two viewers.** A repeated picture no longer
   counts as a dropped frame, so two viewers of one tab at rest stop taking
   stills for each other.
5. **A click is sent in one go.** Move, press and release leave together
   instead of the press waiting for the frame Chromium holds the move to.

## Gesture to picture (ms, median of 5)

Clicks:

| Panel, density | text | form | anim | video | scripts | wide |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| narrow 1 | 58 → 39 | 60 → 36 | 97 → 52 | 87 → 72 | 127 → 82 | 63 → 37 |
| narrow 2 | 68 → 36 | 65 → 31 | 124 → 36 | 81 → 57 | 125 → 80 | 72 → 36 |
| wide 1 | 65 → 49 | 75 → 39 | 188 → 35 | 82 → 57 | 135 → 75 | 68 → 40 |
| wide 2 | 78 → 41 | 90 → 41 | 158 → 43 | 134 → 109 | 187 → 112 | 84 → 44 |
| full 1 | 74 → 48 | 101 → 47 | 276 → 64 | 174 → 78 | 169 → 99 | 87 → 55 |
| full 2 | 108 → 49 | 142 → 53 | 208 → 68 | 150 → 73 | 155 → 91 | 119 → 48 |
| phone 1 | 38 → 16 | 38 → 17 | 75 → 16 | 69 → 46 | 103 → 76 | 38 → 23 |
| phone 2 | 42 → 21 | 40 → 17 | 59 → 17 | 60 → 37 | 100 → 59 | 49 → 21 |

Keys on the form: 27 → 20 (narrow 1), 40 → 32 (wide 1), 63 → 34 (full 1),
102 → 27 (full 2). Wheel notches: 48 → 47 (narrow 1 text), 109 → 51
(full 2 text), 132 → 59 (full 2 wide); the busy page stays at 115 to
160 ms.

Where an animated page's click goes, narrow 2 and full 2:

| Step | narrow 2 | full 2 |
| --- | ---: | ---: |
| UI to `browser.remoteInput` | 10 → 11 | 15 → 12 |
| to the page's event | 18 → 2 | 35 → 2 |
| to the page's next frame | 15 → 15 | 27 → 13 |
| Chromium's picture at the core | 82 → 6 | 124 → 32 |
| core to the viewer | 1 → 1 | 2 → 1 |
| decode | 3 → 1 | 13 → 3 |

Sending the click in one go alone, against the same branch without it
(narrow 1 and 2): text 51 → 39 and 53 → 36, animated 68 → 52 and 51 → 36,
form 51 → 36 and 48 → 31; the step to the page's event 18 → 2.

A p90 of 5 clicks catches one slow click: the first after-run had narrow 1
at 264 ms (animated), 177 (video) and 489 (busy page) while another core
suite ran on the machine; run again alone (`--sizes narrow --dpr 1`), the
same views gave 53, 69 and 149 ms, medians 33, 52 and 83.

## Moving pages

Animated page, 5 s:

| Panel, density | page fps | pictures/s | age ms | KiB/s | width | Chromium % | viewer % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| narrow 1 | 60 → 60 | 24.8 → 25.3 | 18 → 24 | 344 → 329 | 418 → 418 | 89 → 32 | 14 → 14 |
| narrow 2 | 60 → 60 | 24.8 → 25.5 | 53 → 24 | 834 → 334 | 836 → 418 | 80 → 27 | 26 → 12 |
| wide 1 | 31 → 60 | 24.1 → 25.4 | 67 → 12 | 656 → 656 | 898 → 898 | 108 → 48 | 21 → 21 |
| wide 2 | 36 → 60 | 22.3 → 24.2 | 84 → 28 | 1528 → 627 | 1796 → 898 | 142 → 47 | 118 → 13 |
| full 1 | 20 → 60 | 19.8 → 24.9 | 113 → 36 | 804 → 955 | 1590 → 1590 | 115 → 76 | 18 → 24 |
| full 2 | 33 → 60 | 19.9 → 24.8 | 117 → 36 | 2117 → 949 | 3180 → 1590 | 176 → 73 | 90 → 23 |
| phone 1 | 60 → 60 | 24.6 → 25.5 | 27 → 6 | 257 → 262 | 390 → 390 | 61 → 20 | 9 → 13 |
| phone 2 | 60 → 60 | 24.5 → 25.7 | 13 → 5 | 597 → 265 | 780 → 390 | 49 → 19 | 20 → 9 |

Percentages are of one core. The video page follows the same shape
(Chromium 168 → 74 % at full 2, 64 → 21 % at narrow 1); the busy page's
own scripts keep Chromium near a core (245 → 133 % at full 2).

Drag on the pad: 12 to 20 pictures a second before, 33 to 39 after; age of
the picture shown 15 to 88 ms before, 7 to 20 ms after; Chromium 52 to
115 % before, 21 to 83 % after.

## Scrolling (5 s, text page)

| Panel, density | pictures/s | half-size share | age ms | KiB/s | sharp again ms | Chromium % | viewer % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| narrow 1 | 23.8 → 54 | 1 → 0 | 36 → 36 | 395 → 3721 | 350 → 339 | 69 → 46 | 18 → 41 |
| narrow 2 | 23.9 → 44.8 | 1 → 0 | 43 → 40 | 1227 → 3193 | 342 → 310 | 76 → 38 | 13 → 33 |
| wide 1 | 23.6 → 53 | 1 → 0 | 41 → 44 | 724 → 6698 | 388 → 294 | 82 → 63 | 12 → 51 |
| wide 2 | 30.5 → 43.7 | 1 → 0 | 53 → 44 | 2877 → 4360 | 605 → 370 | 111 → 64 | 40 → 41 |
| full 1 | 23.8 → 48.7 | 1 → 1 | 59 → 45 | 780 → 2125 | 722 → 306 | 109 → 66 | 21 → 36 |
| full 2 | 31.9 → 47.3 | 1 → 0 | 87 → 53 | 3349 → 5100 | 872 → 424 | 128 → 92 | 38 → 53 |
| phone 1 | 23.3 → 52.6 | 1 → 0 | 25 → 36 | 263 → 2365 | 454 → 264 | 32 → 29 | 18 → 26 |
| phone 2 | 23.2 → 52.6 | 1 → 0 | 36 → 30 | 769 → 2342 | 490 → 284 | 33 → 24 | 16 → 33 |

Scrolling now costs bytes: twice the pictures, each at full size under
960 px. The stream keeps one picture on the wire, so a slower link gets
fewer pictures rather than a queue; on this machine's loopback nothing
held them back.

## At rest and nobody watching

A page at rest sends no picture before or after. Chromium's memory with a
viewer: 564 to 873 MiB before (median 678), 514 to 669 MiB after (median
589). With nobody watching, an awake tab cost 22 % of a core before and
10 % after (598 → 571 MiB); asleep, 0 % both.

## Through the group relay

A scripted viewer of a second core, animated page, directly and through the
first core's relay: 24.6 → 25.6 and 25 → 25.4 pictures a second,
676 → 652 and 684 → 647 KiB/s, input round trip 22 → 16 and 11 → 16 ms.

## Distortion

`--shapes` watches a circle and four corner squares from a desktop viewer
and a phone viewer through 28 steps (resizes, Display sizes, zoom,
density, scrolling, a new document, a woken tab, a reconnected stream). No
picture lost its proportions before or after, except a 2400×600 page
squeezed into the panel (2.4 %, both). Two viewers of one tab at rest
painted 12 to 40 pictures a step before, against 3 to 5 after; scrolling
painted 65 → 119 pictures, worst shape off by 2.4 % → 0.6 %.

## On the GPU

The same runs with `--gpu` (Direct3D 11 through ANGLE on a desktop GPU), where
the page stays drawn at a scale of 2, so only changes 1, 2, 4 and 5 apply:

| Median | Before | After |
| --- | ---: | ---: |
| Click, animated page, narrow 1 / wide 1 / full 1 | 74 / 68 / 57 ms | 25 / 39 / 32 ms |
| Click, animated page, phone 1 / phone 2 | 31 / 55 ms | 16 / 26 ms |
| Click, text page, narrow 1 / full 2 | 23 / 69 ms | 16 / 58 ms |
| Click, animated page, full 2 (3180 px pictures) | 86 ms | 137, then 95 ms |
| Key on the form, any panel | 14 to 49 ms | 13 to 49 ms |
| Finger scroll step, phone 1 / phone 2 | 89 / 157 ms | 25 / 33 ms |
| Wheel notch, text page, desktop panels | 282 to 318 ms | 314 to 355 ms |
| Scrolling, pictures a second | 24 to 31 | 60 to 75 |
| Scrolling, KiB/s | 282 to 3184 | 2910 to 10655 |
| Scrolling, Chromium | 24 to 61 % | 51 to 114 % |
| Drag, pictures a second | 17 to 21 | 37 to 40 |
| Awake tab, nobody watching | 41 % | 45 % |

Moving pages are unchanged on the GPU (the page at 243 to 260 frames a
second, 21 to 27 pictures, Chromium 62 to 139 %), and so is memory. The
wheel on the desktop panels is slow on the GPU before and after: the page's
`scroll` event fires 8 ms after the notch, and Chromium's next picture that
shows a change the page made then comes 270 to 720 ms later; in software it
comes in 8 to 24 ms. A touch scroll does not wait. Scrolling on the GPU runs
past 60 pictures a second because each wheel step lets the held pictures go.
