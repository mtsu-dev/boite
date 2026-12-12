# Server browser as encoded video, 2026-12-07

A prototype prices streaming the server browser to its viewer as encoded
video instead of the JPEG screencast. Nothing is wired into Boite.
Measured with Bun 1.4.2 and Chrome 158 on Windows 11, an 8-core desktop
processor, every process of the bench held to four physical cores; the
browser draws in software at a scale of 1 unless `--mode gpu` (a desktop
GPU). Pages are the made-up pages of `bench/server-browser.ts`.

```sh
bun bench/server-browser-video.ts --scale 1 --paths "jpeg,h264-tab,vp8-tab,vp9-tab,av1-tab,h264-screencast" --captures <dir> --json software.jsonl
bun bench/server-browser-video.ts --mode gpu --scale 1 --pages "anim,text" --paths "jpeg,h264-tab,vp8-tab,vp9-tab,av1-tab,hevc-tab,h264-screencast" --json gpu.jsonl
bun bench/server-browser-video.ts --scale 1 --pages anim --widths 1920 --paths "h264-tab,vp9-tab,av1-tab" --decoder prefer-software --json decoder.jsonl
bun bench/server-browser-video.ts --scale 1 --theme dark --pages text --widths 418,1280 --paths "jpeg,h264-tab,vp9-tab,av1-tab" --captures <dir>
```

`jpeg` is the core's screencast through the production `PushStream` and
`StreamWire`. `<codec>-tab` captures the tab without JPEG (`getDisplayMedia`
in a second tab of the same Chromium, the tab picked by its title), reads it
with `MediaStreamTrackProcessor` and encodes it with WebCodecs at
`latencyMode: 'realtime'`, 800, 2000 and 3500 kbit/s at 418, 1280 and
1920 px, a key frame every 4 s. `h264-screencast` encodes the screencast's
JPEGs instead. The viewer is a hidden Chrome decoding with `VideoDecoder`.

## What works

- Tab capture without JPEG runs headless (`--headless=new`) at 30 pictures
  a second, once the window is sized to the view: in the core's 1280 × 800
  window a larger emulated view comes out squeezed.
- Without a GPU Chromium encodes H.264, VP8, VP9 and AV1 in software; HEVC
  needs hardware. VP8 collapses at 1920 × 1080 (6 to 17 s a picture, over
  95 % dropped). On the GPU H.264, AV1 and HEVC are encoded in hardware.
  `SystemInfo.getInfo` reports `video_encode: enabled` with an empty
  `videoEncoding` list: only `VideoEncoder.isConfigSupported` tells.
- Re-encoding the screencast keeps the JPEG step and its pace, for no gain
  over the tab capture.

## Bytes: video is 4 to 100 times lighter

KiB/s on the viewer's socket, software drawing:

| Page | Width | JPEG | H.264 | VP9 | AV1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| animated | 418 | 297 | 66 | 61 | 80 |
| animated | 1920 | 1245 | 245 | 214 | 283 |
| text scrolling | 418 | 1809 | 199 | 103 | 106 |
| text scrolling | 1920 | 4438 | 396 | 360 | 331 |
| busy page | 1920 | 2288 | 22 | 42 | 35 |

## Processor: video costs Chromium 40 to 90 % more without a GPU

Chromium's whole tree, % of one core:

| Page | Width | JPEG | H.264 | VP9 | AV1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| animated | 418 | 24 | 42 | 50 | 52 |
| animated | 1280 | 59 | 93 | 107 | 92 |
| animated | 1920 | 103 | 163 | 175 | 172 |
| text scrolling | 1920 | 82 | 149 | 183 | 158 |
| busy page | 1920 | 166 | 176 | 168 | 164 |

The capture copies the surface each frame and the encoder takes 3 ms a
picture at 418 px, 7 to 12 ms at 1920 px. On the GPU, at 1920 px, Chromium
takes 66 to 86 % of a core in video against 86 to 103 % in JPEG; at 418 px
the hardware path costs more than software.

## Delay, first picture, memory, sharpness

From the page's frame to the decoded picture, median: animated 418 px
6 ms JPEG and 10 ms H.264, 1920 px 46 and 57 ms; scrolling text at 1920 px
40 and 47 ms. Runs vary by tens of milliseconds at 1920 px, where Chromium
already fills its four cores. The first picture takes 140 to 520 ms in
video against 20 to 55 ms in JPEG (585 to 1500 ms with the hardware
encoder). Video adds about 350 MiB to Chromium at 1920 px. Text stays
readable while it scrolls, at 600 kbit/s and in the dark theme too, but
softer than JPEG at quality 70; VP9 renders the dark background almost
black.

## Recommendation

Keep JPEG as the default on a server without a GPU, where the processor is
what runs out. Video pays where bytes matter: a remote viewer or a phone
watching a wide view scroll would go from 2.7 to 4.3 MiB/s to 0.24 to
0.39 MiB/s. If it is built: tab capture, WebCodecs H.264 Constrained
Baseline, AV1 where `isConfigSupported` refuses H.264, a sharp JPEG still
at rest, and JPEG again on any refusal, error or slow first picture. No
native encoder: x264 is GPL, OpenH264 is covered only as Cisco's binary,
FFmpeg weighs over 16 MB. Headless tab capture was checked on Windows
only.
