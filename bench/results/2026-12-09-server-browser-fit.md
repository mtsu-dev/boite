# Server browser at the size of its panel, 2026-12-09

A viewer now gives the page it shows the size of its panel instead of leaving
it at the browser window's (1264×705 for Chromium's 1280×800 window). What
that costs the core's browser, measured with Bun 1.4.2 and Chrome 158 on
Windows 11, an 8-core desktop processor, the core and its Chromium held to
four physical cores and drawn in software (`BOITE_BROWSER_GPU=off`), as on a
server without a GPU. The viewer is the production UI in a hidden Chrome at a
density of 1, in a 1920×1080 window. Pages are made up by the bench.

```sh
bun bench/server-browser.ts --cores 4 --sizes narrow --dpr 1 --pages anim,text --fit off
bun bench/server-browser.ts --cores 4 --sizes narrow --dpr 1 --pages anim,text --fit on
bun bench/server-browser.ts --cores 4 --sizes full --dpr 1 --pages anim,text --fit off
bun bench/server-browser.ts --cores 4 --sizes full --dpr 1 --pages anim,text --fit on
bun bench/server-browser.ts --cores 4 --sizes full --dpr 1 --pages anim,text --fit 1900x1000
```

`--fit off` pins the page at the window's size, as it stayed before; `on` is
the panel's size, which the viewer now gives it on its own. One run each.

## Animated page, 5 s watched

| Panel | Page | Chromium % of a core | pictures/s | KiB/s | picture width | page fps | picture age ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| default (418×904) | window, 1264×705 | 51 | 23.9 | 151 | 418 | 60 | 30 |
| default (418×904) | panel, 418×904 | 37 | 23.7 | 308 | 418 | 60 | 43 |
| maximized (1590×904) | window, 1264×705 | 67 | 25 | 700 | 1264 | 60 | 49 |
| maximized (1590×904) | panel, 1590×904 | 79 | 19 | 720 | 1590 | 60 | 58 |
| maximized (1590×904) | 1900×1000 | 100 | 19.1 | 685 | 1590 | 53 | 58 |

In the default panel the page is smaller than the window's and costs less;
its pictures are as wide but four times as tall (the window's page showed as
a 418×233 strip), hence about twice the bytes. Maximized, the panel's size costs
12 points of a core more than the window's, and pictures drop from 25 to 19 a
second at 1590 px. A page of 1900×1000, as a 1920×1080 screen would give a
maximized panel, takes a whole core and holds the page under 60 fps.

## Calm page (text)

| Panel | Page | Chromium at rest | Chromium, 3 s of scrolling |
| --- | --- | ---: | ---: |
| default | window, 1264×705 | 4 % | 47 % |
| default | panel, 418×904 | 3 % | 35 % |
| maximized | window, 1264×705 | 2 % | 78 % |
| maximized | panel, 1590×904 | 2 % | 64 % |
| maximized | 1900×1000 | 3 % | 82 % |

A page at rest costs nothing at any size. Scrolling moves with the bench's
noise (one run each, 960 px pictures while it moves).
