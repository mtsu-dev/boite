# The agent's browser

An agent that needs a web page opens it in a headless browser on the machine
that runs its conversation. The core of that machine starts the browser and
drives it over the DevTools protocol; the agent reaches it with
`boite browser` ([CLI](cli.md#test-a-page-in-the-agent-browser)). Every client
of the conversation watches the same tabs and can act in them: the desktop on
that machine, the desktop of another machine connected to it, a plain browser,
a phone. Nothing depends on which client is open, and no setting turns it on.

`packages/core/src/browser.ts` owns the tabs, `browser/chromium.ts` finds the
browser and holds its flags, `browser/launch.ts` starts it, `browser/cdp.ts` is the protocol connection,
`browser/recorder.ts` records, `browser/frames.ts` takes a viewer's frames and `browser/scripts.ts` holds what is evaluated
in a page for viewers. `browser/automation.ts` runs agent-browser's commands
with `browser/page-kit.ts`, the script that reads a page into a snapshot with
refs and finds `@eN`, CSS and `text=` targets, and `browser/page-frames.ts`
reaches the frames of other origins.

## Which browser

The core looks for a Chromium-based browser where each installs:

| OS      | Looked at                                                                                     |
| ------- | --------------------------------------------------------------------------------------------- |
| Windows | Chrome, Edge, Chromium and Brave under `Program Files`, `Program Files (x86)` and `LOCALAPPDATA` |
| macOS   | Chrome, Chromium, Edge and Brave in `/Applications`                                           |
| Linux   | Chrome stable at `/opt/google/chrome/chrome`, then beta (`/opt/google/chrome-beta/chrome`) and dev (`/opt/google/chrome-unstable/chrome`) |
| any     | `google-chrome`, `google-chrome-stable`, `chromium`, `chromium-browser`, `microsoft-edge`, `brave-browser` on `PATH` |

Chrome stable comes first on every system, and on Linux before any command on
`PATH`: a `google-chrome` there can be Chrome for Testing. That build's brand
list (`navigator.userAgentData.brands`, `Sec-CH-UA`) says "Chromium" where
Chrome says "Google Chrome", and it never updates, so it falls behind the
version every other visitor of a site runs. Both are things a bot check reads.
A machine meant to browse the public web installs Chrome stable.

`browser status` names the browser found (`browser`: its path, then the brand
and full version its client hints give, once a launch has read them;
`browserBrand` in `browser/chromium.ts`). One that names only "Chromium", as
Chrome for Testing and Chromium builds do, gets a warning in the log when its
identity is read, a second line in `browser status`, and the same sentence
after the note of a Cloudflare or Akamai refusal page (`withBrowserAdvice` in
`browser/challenge.ts`): some sites refuse it, and Chrome stable, once
installed, is used unless `BOITE_BROWSER` names another.

The core never passes `--no-sandbox`. Chrome refuses to start as root without
it, so a browser that runs with it was given it by a wrapper on `PATH` or by
the executable `BOITE_BROWSER` names.

`BOITE_BROWSER` names the executable instead, and is then the only place
looked at. It names the browser of the Chrome engine only: while the desktop
app hosts a profile ([Engine of a profile](#engine-of-a-profile)) the core looks
for no browser at all and ignores the variable, so on Windows with the app it
matters for the profiles set to Chrome, a profile with a User-Agent, and a core
that runs without the app. Edge ships with Windows 10 and 11, so a Windows machine always has
one. A machine without any says so: `browser.remoteStatus` answers
`available: false` with the reason, the panel shows it, and `browser open`
fails with the same sentence. Nothing is installed or downloaded.

The browser runs with `--headless=new`, muted, without a first-run page, sync
or background downloads, in a 1280 × 800 window whose page measured
1280 × 720 on Chrome 153.

On a GPU every page is drawn at twice its CSS size
(`--force-device-scale-factor=2`), on Windows, Linux and macOS alike. That
comes from T3 Code's browser
([pingdotgg/t3code](https://github.com/pingdotgg/t3code), MIT License), whose
way of sending a page to a viewer Boite follows ([Watching it](#watching-it)):
a screencast ignores a device scale that DevTools emulates, so only a real
factor of 2 gives a dense screen sharp frames. A page sees `devicePixelRatio`
2, as on a laptop with a dense screen. Where the GPU is off (`renderScale` in
`browser/chromium.ts`) a page is drawn at its CSS size and sees
`devicePixelRatio` 1: on the CPU four times the pixels cost about three times
the processor. Measured on 2026-12-07 with Chrome 158 on Windows held to four
cores, `--disable-gpu`, an animation acknowledged at once: 42 % of a core at
418 × 904 against 137 % at a scale of 2, 85 % against 234 % at 1264 × 705. A
viewer on a dense screen enlarges such a page where it shows it at its own
size or larger. The agent's screenshots stay in CSS
pixels: the browser shrinks them itself (`browser/shrink.ts`), and recordings
keep the page's CSS size.

The browser draws on the machine's GPU where it has a usable one (`gpuArgs`
in `browser/chromium.ts`). A desktop Chrome has WebGL on a real GPU; a page
that finds no WebGL, or finds SwiftShader, takes the browser for a headless
one.

| OS      | GPU                                                                                           |
| ------- | --------------------------------------------------------------------------------------------- |
| Windows | Chrome's own choice                                                                           |
| macOS   | Chrome's own choice, off in a virtual machine (the processor's name says "Virtual")           |
| Linux   | On when this account may open a render node under `/dev/dri`: ANGLE over Vulkan (`--use-angle=vulkan`) when a Vulkan driver is installed, Chrome's default otherwise. Off (`--disable-gpu`) without a render node |

Software WebGL is off everywhere (`--disable-software-rasterizer`): where the
GPU is off or does not start, pages draw on the CPU and have no WebGL, never
SwiftShader, which names itself in the renderer string and takes every core.
`BOITE_BROWSER_GPU=off` turns the GPU off on a machine where it misbehaves.
Measured on 2026-11-14 with Chrome for Testing 157 on Linux, a Radeon 780M and
no system libEGL, reading `WEBGL_debug_renderer_info` in a page:

| Options                                              | WebGL renderer                                             |
| ---------------------------------------------------- | ---------------------------------------------------------- |
| `--disable-gpu` (before)                             | none, no WebGL context                                     |
| `--use-angle=vulkan --disable-software-rasterizer`   | `ANGLE (AMD, Vulkan 1.4.305 (AMD Radeon Graphics (RADV PHOENIX) (0x00001900)), radv)` |
| Chrome's default alone                               | `ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)` |
| Chrome's default with `--disable-software-rasterizer` | none                                                       |
| Vulkan without a driver, with or without that option | none                                                       |

Between 2026-11-11 and 2026-11-14 the GPU was off on every system, as in T3
Code's browser. Before that it was on (`--enable-gpu`, ANGLE over EGL on
Linux) except on a Mac in a virtual machine, where Chrome's GPU process lost
its Metal device on the paravirtual GPU and no DevTools command was answered
for 10 to 30 seconds: that exception stays.

Boite's other options differ from T3 Code's and were left as they are: T3
starts Chromium through Playwright (`headless: true`, without
`--enable-automation`), Boite starts it itself with `--headless=new`, speaks
DevTools directly, and passes the options under
[What sites see](#what-sites-see).
### What sites see

Headless Chrome names itself `HeadlessChrome` in its user agent, sets
`navigator.webdriver` and reports an 800 × 600 screen smaller than its own
window. Sites turn that away as a robot: on 2026-10-09 Google answered with
its "unusual traffic" page, leboncoin and Zillow with a captcha, ChatGPT with
Cloudflare's wait page and Indeed with "Blocked". The agent browser says what
the same browser says with a window instead, and all five opened.

`browser/launch.ts` reads that once per build of the executable, in a
throwaway browser started for it: the user agent without `Headless`, and the
client hints (`navigator.userAgentData`, the `Sec-CH-UA-*` headers) from a
`file:` page, the secure context they need. It took about 2 seconds on M2 and
is read again when the executable changes. Every browser then starts with
`--user-agent`, which gives every request, workers' included, the windowed
user agent, and each tab gets the same user agent and the high-entropy client
hints through `Emulation.setUserAgentOverride`: the flag alone sends those as
empty strings, `Sec-CH-UA-Platform-Version: ""` where Chrome with a window
sends `"19.0.0"` (measured on 2026-12-09 with Chrome stable 158 and Chrome for
Testing 156 and 158 on Windows). On Linux, Chrome with a window sends `""` for
the platform version too (`GetPlatformVersion` in Chromium's
`components/embedder_support/user_agent_utils.cc`), so a check that must tell
the two apart on every system reads `Sec-CH-UA-Full-Version-List`, which the
flag alone sends empty. The browser
also runs with `--disable-blink-features=AutomationControlled`, which leaves
`navigator.webdriver` false, `--test-type`, which hides the warning bar that
flag adds and that took 56 pixels of the page, and `--screen-info`: a page
sees a screen of 1920 × 1080 CSS pixels, as Chrome 157 divides the flag's size
by the forced scale twice (`{7680x4320}` at a scale of 2, `{1920x1080}` at 1).
A browser whose identity cannot be read starts as it is, with a warning in the
log. A page check of `boite view` skips the read.

A window a page opens, which joins that page's conversation as a tab, is a
target the core attaches to after
Chrome announced it, and its first request used to leave before its override:
on 2026-12-09, with Chrome for Testing 156 and 158 on Windows, a sign-in window
a script opened sent the high-entropy hints as `""` to a site that had asked
for them, or `HeadlessChrome` without `--user-agent`; Chrome stable 158 won
that race in the same runs, but nothing made it win. The core's own browser
now auto-attaches to every new page with `waitForDebuggerOnStart`
(`Target.setAutoAttach` in `browser/engines.ts`), so Chrome holds the page
before its first request. When a conversation's tab opened it,
`browser/popups.ts` sends that profile's override and the refusal of passkey
requests ([Passkeys](#passkeys)) on the session that holds it, then
`Runtime.runIfWaitingForDebugger`, without waiting for any answer: Chrome
applies a session's commands in the order they arrive. That session stays
until the window closes, since its detach would end the refusal. Any
other new page, the core's own tabs included, goes on at once. Nothing on that
path may wait: the page that opened the window is stopped too, its
`window.open` returning only once the window goes on, and a window that a link
opens in a new process answers no command before it goes on. Such a window,
`target=_blank` without an opener, began its navigation in the browser before
the hold: its first request has the override's user agent but the client hints
Chrome computed before it, empty high-entropy hints under `--user-agent`
(measured the same day); its later requests have the override's.

Measured the same day through the core against a header capture, the first
request of a page sent by Chrome stable 158 matched Chrome 158 with a window
header for header. Chrome for Testing 158 differed only in its brand list
(`"Not.A/Brand";v="24", "Chromium";v="158"`, without `"Google Chrome"`), and
Chrome for Testing 156 also in its version and in `Accept-Language`, which
lists only the system's language (`fr-FR,fr;q=0.9`, no `en-US` and `en`) and,
headless, comes earlier among the headers. A dedicated worker's script request
sends `User-Agent` in another place among its headers than Chrome with a
window, under every browser the core drives: an effect of the override, left
as it is.

Settings > Browser has a User-Agent editor on each custom profile whose engine
is Chrome ([Engine of a profile](#engine-of-a-profile)). Leave it empty for the
unchanged browser identity, append a suffix
such as a bug bounty program marker, or replace the complete value. The
setting is stored as `browserProfiles[].userAgent` (`mode: suffix | replace`,
`value`) and applies when that profile's agent browser next starts. Close its
agent tabs and wait for the idle process to end, or restart the core, to apply
a change to an already running profile. Default and private profiles keep the
browser identity; create a named profile to customize it.

A profile keeps its current engine until it closes, including when the desktop
app attaches or its engine or User-Agent setting changes. Its next engine starts after
the previous engine finishes saving cookies, so two engines never overwrite
the same profile's saved cookie snapshot. An engine that ended, closed by
the core or lost when its connection dropped, holds its profile until its
process exited: a browser started sooner would find the folder still locked.
A start that fails once its browser was spawned rejects only after that
browser exited, so the profile stays taken until then too.

A customized profile starts a separate Chromium process even while the desktop
app hosts other agent tabs: webviews cannot set per-profile process flags for
workers and popups. The panel displays its remote view. The process receives
the complete value through `--user-agent`; tab overrides use that same value
with the real browser's client hints. Replacing the value does not impersonate
another engine or OS in client hints. If the native identity cannot be read,
a customized profile refuses to start rather than omit its program marker.

A page can also see DevTools read it. With the runtime domain on, Chromium
describes every console argument for the client, and an error the page logs
formats its stack through the page's own `Error.prepareStackTrace`; a bot test
read that as automation on 2026-11-03, and the same browser without the
runtime passed. `browser/page-runtime.ts` keeps the runtime on only while the
top document comes from this machine or a private network (`localhost`,
loopback, private and Tailscale addresses, `.local`, `.internal`, a `file:`
page), the agent's own work. It runs on a second DevTools session of the tab,
never on the tab's own. `Fetch` holds every document request of the top
frame; the request of a public document waits until the core has left that
second session, then goes on, so the runtime is off before the page's scripts
run. Leaving also ends a `Runtime.enable` still waiting, as when a page of
this machine moves on to a public one at once. Leaving a session is answered by the browser alone,
while `Runtime.disable` or `Runtime.enable` got no answer as long as a
document request was held, and sent without a hold they came too late: a page
served from the cache commits about 2 ms after its request. The back-forward cache is off for the same reason
(`--disable-features=BackForwardCache` in `browser/chromium.ts`): a page it
restores makes no request to hold, so a back button now reloads the page,
from the HTTP cache when it can. The runtime turns on once a private document
committed, so a private link that turns into a download leaves a public page
as it was; it then reports what the page logged before. On public pages
`browser diagnostics` keeps network errors but no console message or
exception. A frame of another origin on the same site, which needs an
execution context, is reached through the isolated world `boite-kit`
(`Page.createIsolatedWorld`), the same one each time and invisible to the
page.

A tab of the desktop app's webviews has one DevTools session, the shell's,
and nothing can hold its requests or open a second session there. The shell
enables the runtime only on the user's own tabs
(`platform/browser_diagnostics.rs`); on an agent's tab the core turns it on
and off on that session by the same rule (`hostedRuntime`). It turns on once a
private document committed, and off before the core or a viewer in the panel
sends the tab to a public address (`#navigate` in `browser.ts`,
`remote-drive.ts`). A navigation the page starts itself is seen at its
request, which the app relays with its frame (`compactPageEvent` in
`packages/ui/src/lib/browser-host.ts`): `Runtime.disable` is sent then, but
it reaches only the page that leaves. Chromium gives the new document's
process the runtime as it was when the navigation began, so a page of this
machine that sends the tab to a public site, a link, a redirect or the back
button, still shows that public page the runtime for its first milliseconds.
A tab that never showed a page of this machine never has it, and the agent's
own `open` and `navigate` turn it off before the navigation begins.

This brings it level with the same Chrome running with a window on the same
network, not past it. Etsy, SeLoger and Reddit still asked for a captcha on
2026-10-09, and so did Chrome with a window under Xvfb on that address.

A site's bot check is passed the way a person's Chrome passes it, and never
answered for the browser: no value a page reads is changed, no puzzle is
solved, no outside service or proxy is used. After `open`, `navigate`, and a
`back`, `forward` or `reload`, `browser/challenge.ts` looks at the page once
(one evaluation, a few selectors; a page with no check waits for nothing) for:

| Check                                   | Recognised by                                                        | What the core does |
| --------------------------------------- | -------------------------------------------------------------------- | ------------------ |
| Cloudflare's wait page                  | `_cf_chl_opt`, the title "Just a moment", `#challenge-form` and kin  | waits; clicks its Turnstile box once after 4 s |
| Turnstile, reCAPTCHA, hCaptcha checkbox | the widget's frame or response field, on a page that holds little else | clicks the box once, waits |
| Akamai, AWS WAF, DataDome's device check | `#sec-if-cpt-container`, `awswaf.com` and `captcha-delivery.com` scripts | waits |
| HUMAN press and hold                    | `#px-captcha`                                                        | names it at once |
| reCAPTCHA or hCaptcha images, DataDome's slider, Amazon's captcha page | the puzzle's frame, `captcha-delivery.com`, `validateCaptcha` | names it at once |
| Cloudflare or Akamai refusal            | "Attention Required", "Access Denied" with `errors.edgesuite.net`    | names it at once |

A widget inside a form with fields (a sign-up, a comment) is that form's
business and is left alone. The wait looks again every 300 ms for at most
12 s, under the 15 s an agent's own `wait` may take; two looks in a row
without a check end it, and a page that cannot answer, as between the check
and the site, counts as still checking. The click is native input
(`Input.dispatchMouseEvent`): the pointer comes from outside the widget
through seven points and presses a little off the box's centre, once. Just
before the press it looks again with `elementFromPoint`: when a banner or a
button drawn over the widget would take the point, nothing is pressed and the
note ends `(something covers its checkbox, so nothing was clicked)`. The
reply's `note` says how it ended, `passed a Cloudflare check in 3.4 s` or
`still on a Cloudflare check after 12 s (its checkbox was clicked); take a
screenshot, act on the page, or ask the user to take over in the panel`, and
a reply that met no check has no note. A press and hold or a puzzle is named
so the agent tries it with its own commands; the user solves what is left in
the panel, which takes clicks and drags.

Clicking the box is not being trusted. On 2026-11-14, from this project's
build machine with Chrome for Testing 157 and a new profile,
deviceandbrowserinfo.com answered `isBot: false`, while Cloudflare's managed
check on scrapingcourse.com ticked the box, verified, and showed it again, and
nowsecure.nl stayed on its Turnstile: what passes there is Chrome stable, a
profile with the cookies of earlier visits, and an address sites trust.

### Passkeys

Headless Chrome cannot draw the dialog of a WebAuthn request. Until
2026-12-16 `navigator.credentials.get` and `create` waited there until the
page gave up: Microsoft's sign-in moved to its `fido/get` page ("Face,
fingerprint, PIN or security key") and stayed, so it never offered the
password, and neither the agent nor the person in the panel could answer or
cancel a dialog nobody saw.

`browser/passkeys.ts` gives each tab of the core's own browser Chrome's
virtual authenticator environment (`WebAuthn.enable`) on the tab's session
before the tab leaves `about:blank` for its first address, with five
authenticators, one per transport a site names: `internal`, `usb`, `nfc`,
`ble` and `cable`, which answers `hybrid`. None holds a credential and each fails user verification:
a sign-in finds no credential, and a registration fails because Chrome asks
an authenticator that verifies its user to do so before it makes a credential,
`userVerification: 'discouraged'` included. Every call settles within
milliseconds with `NotAllowedError`, what a person who cancels gets, and no
site is given a credential of a key that does not exist. Measured on
2026-12-16 with Chrome for Testing 157 on Linux, calls with a credential the
site knows on each transport, a discoverable one, conditional mediation and
four kinds of registration: with no authenticator every one waited, and a
single authenticator left out the transports it does not serve (a `usb` one
alone left a `hybrid` credential waiting), and one of this computer that
cannot verify its user made a credential. Chrome has no virtual authenticator
for `smart-card`, so a credential a site lists for that transport alone still
waits. A page's `isUserVerifyingPlatformAuthenticatorAvailable()` answers true.

Chrome ends a page's environment when any session of that page detaches, not
only the one that enabled it, and a request made before the next setting
waits as before: with no environment a discoverable request fails with
`NotSupportedError`, one for a known credential waits. A window a tab opens
gets the environment on the session that held it, before its first script,
and that session stays until the window closes. Headless Chrome cuts the
WebAuthn connection of some new windows, and every request of that page then
fails at once with `NotSupportedError` ("Error connecting to Web
Authentication service") rather than `NotAllowedError`. Measured on
2026-12-17 over raw CDP, it did so in 6 windows out of 60 with no environment
at all, where the 53 others waited, and in 10 out of 80 with the
environment; waiting for the setting's answers before the window ran did not
prevent it. A viewer's stream detaches
its session when it closes or once nobody looked for 3 seconds, and the core's own tabs start
with a hold that detaches: the tab's session sets the environment again on
each `Target.detachedFromTarget` of its target, all six commands sent at
once. Measured the same day with a request every 2 ms, 15 detaches in 200 let one
request through before the next setting. A tab the desktop app hosts keeps
its webview's own WebAuthn.

#### Requests that wait for an answer

A refusal at once still left no way to sign in with a passkey.
`browser/passkey-requests.ts` gives each tab of the core's own browser a
script, sent with `Page.addScriptToEvaluateOnNewDocument` before the tab's
first address, that wraps `navigator.credentials.get` and `create` as a
password manager's extension does. A request of the top frame waits there and
reaches the core; frames, autofill requests (`mediation: 'conditional'`), an
already aborted signal and a second request while one waits go to Chrome as
before and meet the refusing authenticators. The core never turns on
DevTools' runtime domain for this ([what sites see](#what-sites-see)):
it claims the script's channel with a call of the wrapped `get` that passes a
key only the core knows, then long-polls the channel with
`Runtime.callFunctionOn`, and claims it again after each navigation of the top
frame, trying a failed claim twice more. The page sees no new property. A
request the core has not heard within 5 seconds, from a page that replaced
`get` before the claim or one the core could not reach, goes to Chrome and is
refused at once, as before.

The core checks the request: the origin it gives must be the one Chrome's
`Page.frameNavigated` (or `Page.getFrameTree`, for a window's page already
there) reported for the top frame, since a page that replaced
`CredentialsContainer.prototype.get` before the claim learns the key and could
describe any site; its `rpId` must be that origin's host or a suffix of it,
with at most 64 allowed credential ids. The core shows it in `browser status`, in
the tab's `passkey` field of `browser.remoteChanged` and to the agent after
any action that led to it. A tab with a waiting request does not sleep.
`passkey` actions skip the conversation's command queue, so the agent can
answer while another command waits on that page:

- `cancel`, or a viewer's `browser.remotePasskeyCancel`, refuses it with the
  `NotAllowedError` of a person who closed the dialog;
- `use` takes the first given passkey of the request's site that the request
  accepts (one it names, or any with a `userHandle` when it names none), and
  refuses the action without taking the request when none fits. The passkey
  goes to Chrome under the request's `rpId`, since Chrome keys it by the name
  as written and a vault may write it in capitals; a key Chrome's
  `addCredential` refuses refuses the request too, so the page never waits
  with nobody left to answer it;
- `create` lets the site make one. Among the algorithms the site accepts, the
  script keeps only ES256 when it is one of them, since Bitwarden and
  Vaultwarden store only P-256 keys.

For `use` and `create` the core replaces the refusing authenticators with five
that verify their user, `addCredential`s the chosen passkey on each for a
sign-in, and lets the page's own call go to Chrome, which signs or makes the
key itself; after `create` it reads the new key with `WebAuthn.getCredentials`.
The refusing authenticators come back when the call settles, or after 15
seconds. These changes take turns with the refusal set again after a detach,
so neither undoes the other. A request nobody answered by its `until` is refused: 2 minutes
(`BROWSER_PASSKEY_WAIT_MS`), or the page's own `timeout` (10 seconds at least)
when that is shorter. The script refuses it by itself at that `timeout`, or
10 seconds after the 2 minutes, if the core never could. The
page's abort answers it with the signal's reason and drops it, as does a
navigation. Private keys go from the CLI to Chrome and back without being
logged; the CLI writes a made one to a new file only its owner reads.

## Processes and profiles

Each [browser profile](panel.md#browser-profiles) of the machine's settings is
one browser process with its own folder, `<data dir>/browser/<profile id>`,
which keeps its cookies and logins across restarts. A private tab gets a
process of its own in a throwaway folder, removed when its last tab closes.
A process starts with the first tab that needs it, and has 60 seconds to
answer: a profile's first start creates it, which took over 20 seconds on a
Windows CI runner. It is started through `procs.spawn` as a
tool process of `system:browser`, so [the trace](trace.md) shows it. It closes
60 seconds after its last tab, and with the core. Deleting a profile in
Settings closes its tabs and removes its folder; a folder whose browser had
already closed goes at the next settings change or the first use of the agent
browser after a restart. A folder that cannot be removed is logged.

The profile entry is removed only after the desktop app confirms that it erased
its local data. Web and phone clients keep the entry and explain that deletion
needs the desktop app. A failed erase also leaves the entry available to retry.

The browser downloads no components (`--disable-component-update`) and keeps
at most 64 MiB of HTTP cache (`--disk-cache-size`). Before a profile's first
start under those flags, the core removes what an older profile collected for
the browser itself (`trimProfile`): `component_crx_cache`, the
`ProvenanceData` folders, `Edge Wallet`, `Edge Entity Extraction`,
`Edge Shopping`, `Default/Cache` and `Default/Code Cache`, then writes
`boite-trimmed` so it happens once. Cookies, logins, preferences and
`Local State` stay.

Logins live on the machine that runs the agent, not on the device that shows
it. The core keeps each profile's cookies itself, in `boite-cookies.json` in
the profile folder, readable by its own account only: saved a second after a
page changes, every 30 seconds while a tab is open, when a tab closes and
before the browser process ends, handed back when it starts. The browser's
own cookie file was not enough: on the Windows and macOS CI runners of
2026-10-05 a cookie set in a tab was gone after the process closed, and a
cookie with no expiry date is never written by a browser at all. A private
tab's cookies are never saved. A core killed outright keeps what was saved
last, so a sign-in whose tab is still open is at most 30 seconds from the
disk.

### Copying a desktop profile's sign-ins

The desktop's own browser keeps its profiles in WebView2, on the PC. The
agent browser cannot read them, so Settings > Browser has
**Copy sign-ins to agents** on each profile, in the Windows desktop app. It
lists the connected machines the user owns; picking one reads that profile's
cookies on the PC (`browser_cookies`, through a blank view of the profile
made for the read and destroyed after) and sends them to that machine's core
(`browser.importCookies`, owner only). The core adds the profile to its own
list under the same id and name when it has none, and hands the cookies to its
browser. `boite browser open <url> --profile <name>` then opens signed in.

It is a copy at that moment, not a link: a later sign-in on the PC is copied
again by hand, and a session the site ties to the PC's address or device may
still ask again. A partitioned cookie (one tied to the site that embeds it)
is left out, since the copy cannot carry that scope. The cookies cross the connection to that machine, so the
action is the owner's alone and never automatic. Signing in directly works
too: show the agent's browser and sign in there.

An agent checks the current browser profile for an existing session before
asking with `boite ask --open <url> "<site and
why>" "Signed in" Skip`. The question card gets an Open button: it opens the
page as `boite browse` does, in a new tab of the conversation's browser and
its default profile, and shows the panel on the Browser tab, going to the
thread first from the Mochis page or another conversation. It calls
`questions.openPage`, which names the question rather than an address, so a
paired phone subscribed to the conversation opens the page too, and the core
reads and checks the address again. The address must
be http or https and carry no user name or password. Such a question never
goes to a delegated agent's parent: only the user can sign in.

A conversation has at most 8 tabs and a machine 24. A page that opens a
window, a sign-in popup for instance, adds a tab to the same conversation; past
the limit the window is closed. A script's `window.open` without a click opens
one too: neither the core's Chromium (`--disable-popup-blocking`) nor the
desktop app's webviews block popups, so the tab limit is the bound. The tab
shares the opener's profile and cookies and keeps `window.opener`, so the
sign-in can answer the page with `postMessage`; its page calling
`window.close()` closes the tab. A tab still attaching counts toward both
limits, so a burst of windows opened at once stops at the limit too. A command
that names no tab waits, up to 5 s, for the windows still attaching
(`browser/joining.ts`): the page printed after the click that opened a window is
that window's. Nobody can answer a dialog in a headless page.
One raised while an agent command runs follows `dialog accept|dismiss`
(accept until told otherwise) and is listed in that command's output; any
other alert is accepted and a confirm or prompt declined, so a person acting in
the panel never confirms by accident. All are noted in the diagnostics. Downloads go to a
[quarantine](#downloads). Archiving or removing the
conversation closes its tabs.

When a DevTools session detaches, its pending commands fail immediately with
their method and session identity; commands for the browser or another session
keep waiting for their own answers. A native click accepts detachment only
while releasing the mouse on its own tab, as happens when a popup closes itself.
It sends no remaining double-click input or navigation queries to that page.
Detachment identifies the lost session, not why it disappeared. Earlier input
failures, protocol errors and a closed browser connection still fail the click.

### A tab nobody uses sleeps

The browser runs every tab as shown (`--disable-renderer-backgrounding` and
the timer and occlusion flags beside it) and each tab emulates focus, so a
page left open runs at full speed. On 2026-10-17 one renderer of M2's agent
browser had run 16 hours at 38 % of a core with no agent on it. A tab
therefore sleeps (`browser/sleep.ts`): its page is frozen with
`Page.setWebLifecycleState`, which stops its timers, its animation frames and
its tasks. It sleeps once all of these hold for 30 seconds
(`SLEEP_AFTER_MS`): no agent command or viewer request runs on it, no viewer
is shown it, no recording runs in it, and its conversation has no running
turn that used it in the last 5 minutes (`TURN_HOLD_MS`). A viewer is shown it
while a screencast of it runs, a viewer asked for a frame within 3 seconds, or
a client said within 15 seconds that it shows the tab's own page
(`browser.remoteWatch`, `REMOTE_WATCH_MS`). The desktop app says so every 5
seconds while its panel shows a tab it hosts and its window is visible: that
page is the agent's own webview, which asks for no frames. The check runs
again every 30 seconds while something holds the tab. The wait covers the gap
after a turn ends or the last viewer leaves: a follow-up turn or a viewer
coming back within it finds the page as it left it, and an abandoned page runs
at most a minute. A turn that works elsewhere for half an hour lets its tab
sleep about 5 minutes after it last used it, and its next command wakes it.

Focus emulation keeps a page shown, and Chromium does not freeze a shown page:
the call answers but the page keeps running. Focus emulation goes off before
the freeze and back on after the wake. The tab wakes before every agent
command, every frame, input or copy of a viewer, and when its conversation
starts a turn, so the agent's pages run while it works, as they did when it
last looked. Freezing and waking take turns per tab: a command that arrives
while the page is being frozen waits for the freeze, wakes the page and only
then runs, and the page is visible and focused again when it does. The
browser draws one tab in front; the others are drawn only because focus
emulation keeps them shown, and the freeze hides them. A woken tab of the
core's own browser is therefore brought to the front last: before that, a page
that was not in front stayed hidden after its wake, and a screenshot of it
waited 30 seconds for a frame (measured on 2026-10-28 with two tabs in one
profile, of one conversation or two). An agent's screenshot and the first
picture of its recording raise the tab too, awake or not: of two awake tabs
captured in turn, the one behind waited up to 30 seconds, although its page
said it was visible and kept drawing (measured on Linux on 2026-12-23). A tab
the desktop app hosts is not raised, which could show its window. A tab
closed while asleep is woken first, and a freeze that fails is tried again after the wait. A page asleep keeps its state; its timers
resume where they stopped, and a page that reads the clock sees the time pass.
The browser answers the freeze once it has passed it to the renderer, not once
the renderer has applied it: a busy renderer runs the page until it gets to it
(a few hundred milliseconds on a loaded macOS runner on 2026-10-19), so a tab
counted asleep may still run that long. Its page's `freeze` event says when
the freeze landed.

Each call of a freeze or a wake has 5 seconds. A frozen page still answers
DevTools at once (measured on Windows on 2026-10-19), so a call that misses
them met a stalled renderer or browser, not a frozen page: a wake that fails
fails the command that asked for it, the tab stays asleep and the next use
wakes it again. The command fails at those 5 seconds; after it, a
`browser.sleep-stalled` warning says whether the browser itself still
answered (`Target.getTargetInfo` for the tab, within 1 second), and a
`browser.sleep-late` warning says when the page answered, or that it never did
within 30 seconds.

A tab whose renderer dies stays open. The memory guard never stops one of the
browser's processes by pid: the heaviest is mostly the renderer of the page
someone watches or drives, and the helpers every tab shares (network service,
storage, GPU) hold the pages' sessions. When the guard picks the browser, it
unloads the page of the tab that has slept longest by sending it to `chrome://kill`
(`memoryRelief` in `browser.ts`, applied by `MemoryGuard`). A tab a command, a viewer, a recording or its
conversation's running turn uses is never unloaded, nor a page or a window it
opened, directly or not, while another of them is in use, even after the first
page closed: Chrome can run them in one renderer (`linked` in `browser/sleep.ts`); with only such tabs left,
the guard counts the browser as protected and logs `memory.nothing-killable`
for `system:browser`. On 2026-12-14 the old rule killed the renderer of a
watched tab three times in six seconds on a machine under its reserve.
A renderer that died for another reason is handled the same way.
Chromium reports it (`Target.targetCrashed`) and a
`browser.tab-crashed` warning names its status. Nothing answers for that page
until it loads again: it is neither frozen nor woken, its screencast stops, and
its next use, a command or a viewer's frame, reloads it in a new renderer, as
Chrome reloads a discarded tab once it is shown. The browser process keeps the
profile's cookies, local storage and the tab's session storage across that
reload (`browser-memory.test.ts`).

The end that `chrome://kill` asks for comes seconds late on a busy machine, and
can take the page that loads again and every order given to it, which nobody
answers any more. So can that of another tab in the same process. The Rust core
then loads the page once more, and says so if that one ends too (`Tab::wake` in
`crates/browser/src/nap.rs`).

A tab the desktop app hosts gets the same calls through the relay: `Page` and
`Emulation` are among the domains an agent webview takes. The desktop's own
pages, the ones the user browses, are suspended once hidden
([panel](panel.md#surfaces)).

An open tab does not hold back an update of the core: the browser's processes
are not counted as work under way. The update closes them, the cookies are
saved first, and the tabs themselves are not reopened.

The agent's commands of one conversation run one after the other, in order.
The reads that only report state (`status`, `profiles`, `downloads`,
`recipes`, `recipe-get`) answer at once instead of waiting their turn. While a
command runs, `status` names it in `blocking`: its action, its tab, its step and
when the command and the step began (`BrowserBlockingCommand`); the CLI prints
it as a `running:` line.

Each step of a running command has a bound (`BROWSER_STEP_MS` in
`packages/core/src/browser.ts`): `start`, while the profile's browser starts,
90 seconds (the 60 seconds a browser gets to answer its start, then up to 30
to restore its cookies); `attach`, while a new tab is created and attached, 60
seconds; `wake`, while a sleeping tab wakes, 30 seconds; `act`, the action
itself, 60 seconds, twice a DevTools call's own 30 seconds, which covers a
navigation, an evaluate and the 15 seconds an agent may wait. The commands of a
recording get 110 seconds for their `act` step, under the 120 seconds the
agent's CLI waits; the recording itself runs between them and no bound touches
it. A step past its bound fails the command with its action and step named, and
the next command of the conversation runs. The work it waited on is not
stopped: a browser that starts late still serves the next `open`. A
`browser.command-stalled` warning, which `boite logs problems` lists, names the
thread, the tab, the action, the step, how long the step waited and how long the
command had run.

A command given up this way never reaches its next step, since the commands
after it already ran. An `open` given up while its browser started creates no
tab once the browser answers; one given up while its tab attached closes that
tab before the conversation sees it, so the page is never loaded and the active
tab does not change. An action given up in its `act` step may still change its
page: until its work ends, its tab refuses every command but `close` at once,
with a message that names the tab and the action and says to close the tab or
open another. `status` shows that tab's `stuck` field (`BrowserStuckAction`: the
action and when it was given up), and the CLI prints it under the tab. The mark
goes when the work ends, and that late end leaves the dialog handling of the
command after it alone.

A command whose caller closed its connection before the command's turn came
never runs; one already running finishes, since it may be changing the page.

A page whose own script never ends answers nobody, and would not before it is
closed. A read or an action of such a page fails after 8 seconds and says so;
when the page has still answered nothing 30 seconds after it was asked, that
script is ended with `Runtime.terminateExecution` and the page answers again.
An address, `reload`, `back` and `forward` end it after 1 second, since they
leave the page anyway, and so does the end of a command given up in its `act`
step. A page on its way to another document is left alone: it holds every
question too, and the first script of the next document would be ended instead
(`crates/browser/src/kit.rs`).

### Localhost of a BoiteOS thread

On BoiteOS an agent's processes run in a network namespace of their thread,
and the core and its browser on the host. The host's proxy on port 8070
reaches a thread's port as `http://<port>.<thread>.<project>.localhost:8070/`,
over plain http. The `boite` CLI sends `BOITEOS_THREAD` and `BOITEOS_PROJECT`
from its environment (`boiteos`) with `panel.open` and the `browser.command`
of each step, and `ThreadAddresses` (`boiteos/thread-address.ts`) keeps them
per conversation, in memory, until it is archived or removed. The addresses
that pass through `browser.command` (`open`, `navigate`, `wait`),
`browser.remoteInput` (`navigate`), `panel.open` and `questions.openPage` are
then rewritten when they are http, on `localhost`, `127.0.0.1` or `[::1]`, with
a port; the rest of the address is kept as written. The core's own port and its
HTML previews stay on the host. The names count only from an agent, for its own
conversation, and each must be one DNS label, lower-cased, or the pair is
dropped: they choose that address and nothing else. A `wait` on a URL is
rewritten too, since it is compared with the address the tab shows; a request
filter and a script of the page are not, and see that address.
`boiteos-thread-address.test.ts` covers each case, with a local server in
place of the proxy.

### Actions and input

A tab a viewer drives is theirs for `BROWSER_USER_HOLD_MS` (15 s) after
their last gesture (`browser/user-hold.ts`): a tap, a drag, a press or a drag
of the pointer, a key, text, a scroll, a navigation or a pick. A pointer that
only passes over the view and a panel resized on its own do not count. In
that window the agent's commands that would move the page's focus, scroll it
or change it (`click`, `fill`, `type`, `press`, `scroll`, `navigate`, `back`,
a resize and the rest of `MOVES_THE_PAGE`, `open` reusing the tab, and
`close` unless the panel's × sent it with `manual`, which counts only from
the owner or a paired device: `callerAction` drops it from an agent's or a
plugin's call) are
refused before the tab becomes the conversation's active one, with how long
the hold has left. Reads answer, `evaluate` included, since agents read
pages through it. Before 2026-12-16 an agent that asked the user to sign in
and went on working clicked and typed in the page the user was typing in.
The panel keeps the same tab: a pointer press in the page picks it, as a
click in the strip does, and each gesture `RemoteBrowser` forwards renews
that (`ondrive`, the same `isUserGesture` as the core), so the agent acting
in another tab no longer swaps the view and the keyboard away, and an
agent's `show` within the hold leaves it there (`AgentBrowserSurface.svelte`). A tab the desktop app hosts
gets its input in its own webview, which the core does not see: only the
panel's pick applies there.

A question's Open (`questions.openPage`) shows the tab it showed before,
else the conversation's tab already on that page (`browserTabFor`: the same
address, then the same host, port and path with every query parameter and
the fragment the question names, then a sign-in wall whose query names that
page to come back to, read against the wall's own origin; another page of
the same site, another video id or another port never matches; the active
tab on a tie), and opens a new tab only when none is. It answers the tab, which the panel
picks (`browserPicks`).

`open` and `navigate` wait up to 10 seconds for the next page's DOM, never for
the load event, which an image or a script that never finishes can hold back;
a page still loading by then is returned with `loading: true` rather than an
error. Once the DOM is there, and any bot check has ended, the page gets the
same settle as an action below, so a page that fetches its content as it loads
is read with it. A click, a key or a fill that starts a navigation waits the same way,
settles the page it reached and reports where the page went; `back`,
`forward` and `reload` settle it after any bot check.

An action that stays on its page returns once the page has settled
(`settle` in `browser/automation.ts`), `scroll` included, since a list
that loads more as it is scrolled answers after the scroll: at least 100 ms, then as soon as the
document has had no mutation for 100 ms and no document, fetch or XHR call
younger than 1.5 seconds is still loading or ended less than 100 ms ago, at
most one second (`history` waits 800 ms at least). The page kit counts
mutations with a `MutationObserver`; the tab counts calls from its `Network`
events (`busyCalls` in `browser/page-events.ts`), and a call that never ends
stops counting after 1.5 seconds, so a long poll or a stream holds no action
back. The 100 ms after a call ends cover the script that reads its answer and
may raise a passkey request. A navigation ends the wait at once, and so does a
passkey request the action led to (`asking`, compared with the one that waited
when it began). A `wait` fails at once, naming it, when the page makes one
meanwhile: what it waits for comes only after an answer. A request that
already waited holds back neither.

Clicks, keys and text are native input. The pointer travels to its target in
three to five eased `mouseMoved` steps from where it last was, lands at a
random point in the middle of the box that the element itself receives, and
holds each press 30 to 70 ms. `type` sends printable ASCII up to 200
characters key by key, so a page that listens for keys hears each one; longer
or other text goes in with `Input.insertText`. An element something covers
is not clicked: the command fails with nothing pressed, names the cover with
its ref and lists up to five controls of the fixed, sticky or dialog layer
around it (`cover` in the page kit), so the agent accepts a cookie banner or
closes a dialog the way a person would. `click --force` and `check --force`
click it through the DOM instead, with a note naming the cover.

Before pressing, a native click waits up to two seconds for trusted pointer
movement in the target's document and checks that the target and every enclosing
iframe still receive that point. This also works in popups whose CSS `:hover` state stays unset.
If movement misses the target, the command fails without pressing; it never
retries the click.

`click` and `dblclick` take agent-browser 0.44's `--button` and `--modifiers`.
`--button` presses `left` (the default), `right`, `middle`, `back` or
`forward`: a right click fires the page's `contextmenu` and `auxclick`, never
`click`, and a middle one `auxclick`. `--modifiers` holds `alt`, `control`
(`ctrl`), `meta` (`cmd`, `command`) and `shift`, in any case, joined by a comma
or a plus. They travel in the action as `button` and `modifiers`
(`BROWSER_MOUSE_BUTTONS`, `BROWSER_MODIFIERS` in the contract) and reach
`Input.dispatchMouseEvent` as its `button`, its `buttons` bit and its
`modifiers` mask on the last move, each press and each release; no key event
is sent for them. A double click is two whole clicks, the second pressed with a
`clickCount` of 2, so the page hears `mousedown`, `mouseup` and `click` twice,
then `dblclick`. A frame of another origin gets the same input, since it is sent
to the tab in the top document's coordinates. Through the DOM (`--force`, a
hidden tab) the kit fires the same events with the same `button` and keys, in
Chromium's order on Linux, of the same types: `click`, `auxclick` and
`contextmenu` are `PointerEvent`s from the mouse (`pointerType` `mouse`,
pointer 1), as are the press and release, beside plain `mousedown`, `mouseup`
and `dblclick`. The `click` it dispatches runs the element's own behaviour as
`click()` would, keys held or not. The back and forward buttons move the tab
through its history in the browser, which no page event can do, so a click
that would go through the DOM refuses them and nothing is clicked; `back` and
`forward` are the commands for that. The CLI reads `--modifiers` through a
`Map`, so a name an object inherits (`constructor`, `__proto__`) is refused as
unknown.

`K.point` in the page kit refuses a target input cannot reach, says why, and
nothing is clicked, typed or hovered. Disabled: the `disabled` attribute or a
disabled `<fieldset>` around it, an `inert` ancestor, an open modal `<dialog>`
that does not hold it, or `aria-disabled="true"` on it or an ancestor; that
last is the page's word, not the browser's, so `--force` still clicks it and
typing ignores it. Not visible: the `hidden` attribute, a closed `<details>`
(its summary aside), `display: none` or `content-visibility: hidden` on it, an
ancestor or a shadow host, named, `visibility: hidden` and the ancestor that
set it, or no size. Outside the viewport: a box scrolling does not bring into
view, as a skip link at `left: -9999px`. A covered target names what the click
would reach, or, when that is the element's own container, the ancestor whose
overflow or `clip-path` cuts it away at that point.

`select` on a `<select>` sets its options in the page (`K.select`). On a list
a page builds itself, `K.customList` reads a combobox (`role=combobox`, or
`aria-haspopup=listbox`) or a listbox: the options of the listboxes it names
with `aria-controls` or `aria-owns`, on it or on a combobox or input inside it,
else of a listbox inside it. A combobox tied to its list in none of these ways
is refused once opened: a list on screen may be another control's. The core clicks
a closed combobox open with native input, as a person would, waits up to 2 s
for it to say `aria-expanded="true"` and list options, then the kit matches
each value against every option: its `data-value` or `value`, its name, then
its name in any case with spaces evened out. All values are checked before the
first click: one no option matches is refused with the first 25 names, an
option marked `aria-disabled` or `data-disabled` is refused, and so are several
values for a list without `aria-multiselectable`. Each option is then clicked
with native input through a ref it gets; a list that closed after a pick is
opened again, and a failure after a pick names what was selected before it. An option a
multiple list has already selected is not clicked again, since a click would
drop it. A combobox that lists nothing once open may search: the error says to
fill it first.

## Frames from other origins

The page kit reads a frame of its own origin through the iframe, and measures
an element there in its own document, then moves the point out through each
iframe around it. The browser hides the document of another origin from the
page's script: a payment form, a captcha or an embedded sign-in would show only
its iframe. The kit lists each such iframe that has a size, and the core reads
its document in the frame's own context and sets the lines under the iframe
(`browser/page-frames.ts`):

- A frame of the same site runs in the page's renderer. The kit runs there in
  the frame's isolated world `boite-kit`, which needs no runtime.
- A frame of another site runs in a process of its own, a target whose id is
  the frame's. The command attaches to it, reaches its own frames of the same
  site through their isolated world on that session, and leaves it when it
  ends.
- The iframe's element names its frame through `DOM.describeNode`.

Refs are stable: the kit keeps, in each document's own window, the ref of
every element it listed, so an element has one ref for as long as it stays in
its document and a number is never given twice there. Numbers come in blocks
of 1000. The top document owns block 0, `e1` to `e999`; the core grants every
other block, to a frame of another origin or to a document that filled its
last one, and never grants one twice in a tab's life, so no two elements of a
page share a ref. For each block a frame holds, the core keeps the iframe refs
that lead to that frame from the top, 2000 blocks at most; a frame's claim to
a block granted to another document is ignored. A command on such a ref runs
in that frame's document. Native input is sent to
the tab in the top document's coordinates: each iframe around the element is
scrolled into its parent's view, and the point moves out through its content
box, scaled with it. A point outside a parent's view, or where something is
drawn over an iframe, is refused like any covered element, and `--force`
clicks it through the DOM. After a navigation of the top document the iframe refs of a route
name nothing, so an old frame ref is refused by name.

A CSS selector or a `text=` target names an element of the page first. Where
the page has none, the frames of its own origin are searched, then the 30 first
frames that only their own context can read, each for 1 second at most. A
selector that several frames match is refused like one that matches twice, a
text goes to the first frame that shows it, and `get count` adds the frames up.
`wait` for a target or a text looks into the frames of other origins every
250 ms (`crates/browser/src/hand.rs`, `wait.rs`).

A new top document numbers its refs from `e1` again, so the core keeps the
token and address of the top document its last snapshot read
(`SnapshotState.top`), and `K.check` refuses a top ref once the page holds
another document: `ref @e3 belongs to an earlier page, <url>; take a new
snapshot of this one`, even when the new page has given out refs of its own.
A page that draws an element again (a framework rendering a list anew) leaves
its ref on a detached node. The kit remembers, for the last 5000 refs it
listed, the role and name it printed; a stale ref whose role and name exactly
one visible element of the same document now has moves to that element (a
search past 20,000 elements proves nothing and refuses), and
the command's result carries `the page replaced @e8; the command went to the
button "Save" that took its place`. The element it named, put back later,
gets a new ref. With none or several such elements the
command is refused with the role and name, the count, and the advice to take a
new snapshot.

A control whose name is empty, or the same as another control's of the same
role in the snapshot of its document, carries a hint after its ref and flags,
as agent-browser 0.43 prints it: `- button [ref=e2] hint="icon:icon-trash; in:Blue mug"`.
`hintOf` in the page kit reads, in this order and joined by `; `: `icon:`, the
sprite id of an `<svg><use href="#...">` inside, else an SVG's `id` or
`data-icon`, else an icon font's class (`lucide-`, `fa-`, `bi-`, `mdi-`, `ri-`,
`ti-`, `icon-`); `img:`, the file name of the control's image without its
extension (a `data:` image has none); the first of `data-testid`, `name` and
`id` that does not look generated (three digits in a row); and `in:`, the text
of the closest table row, list item or article around the control without the
control's own. Each part keeps 48 characters. A control with nothing to read
gets no hint, a heading or an iframe never does. Names are counted per
document, as upstream reads each frame apart: a frame of the same origin,
walked with its page, counts its own. The page sends the hinted lines beside
the text (`hints` in its part), not in it: the core reads every frame of
another origin first with the size the plain text leaves, then puts hints in
from the top while the whole stays within the snapshot's size, and leaves out
the rest. Hints never take a frame's share, so 550 icon buttons above a frame
still leave its controls listed. The hint is computed from the page alone,
so a snapshot of an unchanged page prints the same lines and its diff stays
empty; a line changes only when its control's name stops or starts being
shared. The hint is not a name: targets match refs, selectors and `text=` as
before.

The core keeps, per tab, the last snapshot an agent was shown for each set
of options, four sets at most: its lines and document
(`browser/snapshot-diff.ts`), 40,000 characters at most.
Only a snapshot action with a `view` counts as shown: the CLI sends
`view: 'diff'`, `snapshot --full` and the page a failed script step left send
`view: 'full'`. A `diff` view of the same document with the same options
answers with the lines added and removed since, each run under the last
unchanged heading, landmark or iframe line. The whole text is sent instead for
a tab's first snapshot, a new document, other options, `view: 'full'`, a
snapshot cut short on either side, or a diff longer than half the text. A
snapshot identical to the last view answers `unchanged: true` with a one-line
diff, whatever the page's length. A
snapshot without a view, a script's `page.snapshot()` or a client's, is whole
and leaves the agent's last view alone: the agent never read it, so a diff
against it would hide lines.

A snapshot reads at most 30 frames of other origins, within its 40,000
characters; one past either is a note under its iframe. With `-i`, a frame with
nothing to act on is left out. The desktop app attaches to no frame's process:
a hosted tab reaches a frame of the same site through its isolated world, and
a frame of another site shows as a note.

## The desktop app hosts the tabs

On Windows, the desktop app connected to the core it started hosts new agent
browser sessions once a profile's previous engine has closed. Each hosted
agent tab is a webview of the app (WebView2), in the
same profiles as the user's own Browser tabs, so a site signed in there is
signed in for the agent too. The panel shows that webview itself, parked over
its slot: it scrolls, types and paints natively, and nothing is captured or
streamed. The app attaches with `browser.hostAttach` as soon as it is
connected; only the owner's desktop app on this machine's loopback may.

The core still drives the tab over the DevTools protocol, exactly as it drives
a browser it started (`browser/host.ts`). It sends each message to the app
(`browser.hostMessage`, one connection per profile) and the app answers as a
browser would (`packages/ui/src/lib/browser-host.ts`): a page command goes to
that webview's own DevTools channel, which WebView2 hands to the app without
any port; `Target.createTarget`, `attachToTarget` and `closeTarget` create,
name and close webviews; a page's events, its address and title, and the
windows it opens come back with `browser.hostReply`. Network events are cut
to what the core reads: a request's address, and a response only when it
failed, with its status and address (`compactPageEvent`). A call the page makes
to its servers (`Fetch`, `XHR`, a document, an event stream) also keeps its
method, headers, type and response headers, and its end comes back with the
bytes it took, so [`browser network`](#network-calls) lists hosted tabs too.
The shell lets an agent
webview (an id starting with `agent-`) take the Page, Runtime, Input,
Emulation, Network, Log and DOM domains, never the profile's cookies
(`apps/shell/src-tauri/src/browser_control.rs`). An agent webview out of sight
is moved outside the window rather than hidden, since a hidden WebView2 stops
painting and the agent screenshots and records pages nobody looks at.
An agent webview and every popup its pages open are muted by WebView2 from
creation (`ICoreWebView2_8::IsMuted`), which no page can undo; the user's own
tabs keep their sound.

The core keeps a copy of a hosted profile's cookies in the same
`boite-cookies.json` as for its own browser, with the same saves. The app
answers `Storage.getCookies` and `Storage.setCookies` through two commands of
their own, `browser_cookies` and `browser_set_cookies`, only from the main UI,
through a live agent webview of the profile or a blank one made for the call.
When the first hosted tab of a profile opens, the core hands the app the saved
cookies its profile lacks, compared by name, domain and path: a sign-in made
in the core's own browser while the app was closed, from the phone for
instance, or a session cookie WebView2 dropped when the app quit. A cookie the
app already holds stays as it is. The other way, a sign-in made in a hosted
tab is on the core's disk within a second of its page changing, so the core's
own browser still has it once the app is closed. A cookie deleted in the app
while no agent tab was open is still in the saved copy and comes back with
the next hosted tab.

The agent's `browser status` says `hosted: true` while an app hosts. Tabs
opened before the app attached stay in the core's own browser, and a tab
the app hosts closes with the app: quitting it, reloading its page or losing
the connection ends the relay, and the next tab opens in the core's own
browser again. Other clients of the conversation, a phone or another machine,
still watch a hosted tab as frames, taken through the app. The Linux and
macOS apps do not host; their webviews have no DevTools channel to relay.

### Engine of a profile

Each profile runs its agent tabs in one of two engines, which the owner picks
in Settings > Browser with the **Engine** button of the profile: **App window**
(`app`, the hosted WebView2 above) or **Chrome** (`chrome`, the browser the
core starts itself, [Which browser](#which-browser)). A custom profile stores
it as `browserProfiles[].engine`. The built-in `default` profile is not in that
list, so its engine has a key of its own, `browserBuiltinProfiles.default.engine`;
the object leaves room for another built-in setting without a second flat key.
`private` has no setting and runs in the app while hosted.

`BrowserEngines.get` hosts a profile only when an app is attached and its engine
is not `chrome`. An explicit engine wins over a stored User-Agent: the app keeps
the value without applying it, and Chrome applies it when the profile starts
there again. The Settings card shows the User-Agent editor on Chrome profiles
only. A missing engine reads as before the setting existed:
`chrome` for a profile with a User-Agent, `app` otherwise (`browserEngineOf` in
`packages/contracts/src/browser.ts`). Without an attached app, on Linux, macOS,
a phone-only core or a server, every profile runs in Chrome. A change applies
when the profile's browser next starts, like the User-Agent.

The engine is the owner's alone. `settings.set` is owner-only, and neither
`browserProfiles` nor `browserBuiltinProfiles` is among the settings an agent may
ask about (`REQUESTABLE_SETTINGS`); no CLI option or browser action picks or
overrides an engine, and a site that blocks one engine does not switch the
profile to the other. An agent may still open a tab in another profile by name,
which then runs in that profile's engine.

A sign-in follows the profile across engines through `boite-cookies.json`: the
hosted engine saves the app's cookies there and hands the app the ones it
lacks, and Chrome sets the whole saved copy when it starts. A cookie the app
already holds wins over the saved copy, so a sign-in renewed in Chrome reaches
the app only once the app's own cookie of the same name is gone.

## Network calls

`boite browser network` lists the calls a tab's page makes to its servers:
fetch and XHR calls, documents and event streams, never its scripts, styles,
images or fonts. Capture is off until an agent asks: every tab enables the
`Network` domain with no buffer for bodies, and the first `browser network`
in a tab enables it again with 20 MB for responses (4 MB each) and 64 KB of
request body, then lists only what the page does from there; reloading or
acting on the page fills the list. `browser network --filter <text>` keeps
the calls whose method, address or type contains the text. A tab keeps its
last 300 calls (`packages/core/src/browser/network.ts`).

`browser network <id>` shows one call: its headers, without the ones the
browser sets itself, its request and response bodies up to 50,000 characters,
and the `page.fetch` line that sends it again from the page. A binary
response is described, never sent. Credentials are hidden before anything
leaves the core: a header, a query parameter or a JSON or form field named
like a cookie, an authorization, a password, a secret, a key, a session, a
signature or a token reads `<hidden, N characters>`, after an acronym or in
the plural too (`APIToken`, `apiKeys`). A list or an object under such a name
is hidden whole, as is a value nested past 20 levels. The address in a
`Location`, `Content-Location` or `Referer` header has its query masked as a
call's address is. A body is masked whole, then cut. One that does not parse
as JSON (a guard prefix, a stream of values, a page's inline script) has each
`"name": value` pair masked on its own, a list or an object up to its closing
bracket. Only pagination tokens stay readable (`page_token`,
`next_page_token`, `continuation_token`, `next_token` and the like), since an
agent pages through results with them; `page_access_token` is hidden. The
note under a call with hidden values tells the agent to read them from the
page each time. `browser network stop` forgets the calls and gives Chromium's buffers
back.

`page.fetch(url, { method, headers, body })` in a script runs `fetch` in the
page, so the request carries the page's cookies and passes its CORS rules as
the site's own code would. It returns the status, final address, headers and
the body as `json` when the reply is typed JSON or starts with `{` or `[` and
parses, as `text` otherwise (a bare `42` stays text). It reads no further
than 2,000,000 characters and returns them with `truncated: true`. A status of 400 or more fails the step with
the start of the body. The step's label leaves the query and the body out. The
request travels as one page expression, so address, headers and body fit in
32,000 characters; a longer body is built in the page and sent from `page.eval`.

## Recipes

A recipe is a `browser run` script kept on the machine under a name, so the
next agent with the same task on the same site runs it in one call instead of
driving the pages again (`packages/core/src/browser-recipe.ts`).
`boite browser recipe save <name> <file|-> --about "<what it does>"
[--usage "<its args>"] [args...]` runs the script with those words first and
keeps it only if the run passes; its flags come before the script's first
word, and every word from there on is the script's own. It is kept under the sites it asked for, reached after
redirects or fetched, and the site its tab ended on. Saving a name again replaces the script and keeps its
`--about` and `--usage` unless new ones are given. `recipe list` shows each
recipe's command, sites, runs and last result; `recipe show <name>` adds its
script; `recipe delete <name>` removes it. `browser open` and `navigate` name
the recipes kept for the site they reach.

Scripts of one conversation can run at once. A step without a tab goes to the
tab of the script's last step, or to the window which that one opened, and only
the first one goes to the conversation's current tab. `page.open` does not take
the tab that another running script is in: it takes one that a script opened its
page in earlier and that no script is in now, else it opens a tab
(`crates/core/src/browser/tabs.rs`). The tab stays when its script ends, so
two scripts at a time leave two tabs, however often they run. A script run with
`--tab <id>` takes every step there, `page.open` included, until it asks for
another tab: `page.tab(id)`, `page.open(url, { profile })` or `tab new`.

`boite browser recipe run <name> [--tab <id>] [args...]` runs the script as
`browser run` would and records the result on the recipe. A run that fails
names the step and shows the page it stopped on, as any script does, then
says how to repair the recipe: show its script, fix it against that page and
save it again under the same name. The agent that ran it does the repair in
its own turn; `recipe list` marks the recipe broken, with the step and the
reason, until a save or a run passes.

The core only stores recipes: one JSON file each in
`<data>/browser-recipes/`, mode 0600, at most 200 of 64 KB each, outside
`browser/`, whose unknown folders the profile cleanup removes
(`packages/core/src/browser/recipes.ts`). A recipe runs in the agent's CLI
process with the agent's own rights, as any script it wrote would. Recipes
belong to the machine, not to one conversation, and any agent of the machine
may run, replace or delete one. A demo client keeps none.

## Downloads

A page can download a file, for the agent or for the user acting in the
panel. The browser the core starts writes it into `<data dir>/browser-downloads`
under a random name with no extension (`Browser.setDownloadBehavior`
`allowAndName`), never under the name the page offered and never in a
project, so nothing lands where it could be run or opened by accident.
`browser/downloads.ts` keeps the list:

- A download belongs to the conversation whose tab (or one of its frames)
  began it. A frame no conversation owns has its download cancelled.
- The reply of the command that started one lists it, so the agent learns of a
  file it did not expect. A click that downloads ends when the download begins,
  not at the 10 s a navigation is given, and `open` of an address that is a
  file leaves the page where it was instead of failing.
- At most 1 GiB per file and 2 GiB in the whole quarantine of a machine; past
  either, the browser cancels it. The size is checked at each progress event
  Chrome sends, about every 500 ms, so a file can pass the cap by what arrives
  in that time; a finished file over it is removed. A conversation keeps 20, the oldest finished
  one going for a new one.
- When it ends the core reads its sha256 and its first 512 bytes. Its `kind`
  is the riskier of what the bytes and the name say (executable, script,
  archive, document, image, media, text, other), and `warning` tells the agent
  what to check: a program or a script is never run unless the user asked for
  that exact file, an archive is unpacked into its own empty folder, a picture
  whose bytes are a program is flagged as disguised. The address is kept without
  its query and fragment, which can carry tokens.
- `boite browser download save <id> [path]` copies it into the working
  directory or a folder under it, never through a link that leaves it, in 4 MB chunks, with
  mode 644 so never executable, under a cleaned name (no path, no reserved
  character, no leading dot) that never replaces a file, checks the sha256,
  then removes it from the quarantine.
- An unsaved download goes an hour after it ends, when its conversation is
  archived or removed, and with the core: the folder is emptied at the first
  browser start and when the core closes.

A tab the desktop app hosts in a webview keeps that webview's own download
handling: the core sees none of those downloads.

## Recording

`recording-start` records the tab as a silent MP4 without any encoder on the
machine. The tab streams its frames (`Page.startScreencast`, at most
1920 × 1080), and a blank page of the same browser, in a throwaway context of
its own, draws them on a canvas that a `MediaRecorder` encodes. The take gets
every picture the page draws, and frames reach the canvas at most at the
take's rate; a frame that comes early waits its turn and the newest replaces
it. A frame is acknowledged when it leaves, not when it arrives, and one stays
unacknowledged while a frame waits, so Chrome encodes about one picture per
slot of the take: a 30 Hz animation keeps all its pictures, a 60 Hz one costs
about 30 encodes a second. Chrome skips the paints it makes while held back,
so when no picture follows within 150 ms the screencast restarts, which sends
the page as it is. The helper decodes each frame with
`Uint8Array.fromBase64`. A still page sends no frame, so the last one is drawn again each second and the video keeps
its length. An encoder stopped before its first picture loses everything it
was given, so a take asked to stop earlier than that ends with that picture,
after 10 s at most; the desktop app's recorder does the same
(`packages/ui/src/lib/browser-recording.ts`). H.264 is the default. Chrome 153 on Linux encodes H.264 and AV1 into MP4, not
HEVC; a codec the browser cannot encode is refused with the ones it can. The same 100 MB limit and turn rule
as before apply: a recording still running when the agent's turn ends is
stopped and thrown away.

No picture of a Google Cloud console page reaches the agent, as it can show
an OAuth client secret ([Mail trigger](mochis.md)). A screenshot there is
refused, and checked again once taken. A take stops as soon as its tab goes to
the console and is thrown away unread, without waiting for a picture: Chrome
can send the last pictures of a page after the tab has left it, when the
address no longer tells. Each frame is also checked against the tab's address
as it arrives, and the address once more at `recording-stop`. A take that
finished before the visit is kept. `recording-stop` fails saying so, or the next
`recording-start` when the agent never stopped that take; the agent never
gets a recording ID for it, so `recording-read` has nothing to find
(`browser/google-guard.ts`).

## Watching it

The panel's **Browser** surface looks like a browser: a strip of the
conversation's tabs, then a toolbar with back, forward, reload, the address
and two buttons, **Display** and pause, then the page. In the desktop app on
its own core, the one it started, the page shows at once: the app trusts the
core it started and the frames stay on that machine, so there is no cover. A
plain browser on the same machine is not told it is local and keeps the cover. Any other client first gets a card that names
the machine, "This agent controls a browser on m2", with the page's title, and
a **Show** button; nothing is captured or sent before that. Show starts the
live view and, while a page shows, the eye in the tab strip covers it again.
When the agent opens a tab in the conversation on screen, **Open page** appears
above its composer with the agent and host. Selecting that row or an explicit `show`
command reveals the live tab. On a phone, **Chat** or Back returns to the
conversation without closing any agent tabs. The
launcher's **B** opens it by hand, and `boite browse <url>` opens a page in a
new tab of it. On a client with a cover, it holds for the
conversation while the app stays open, and a reload covers it again.

The owner opens and closes tabs as in any browser. **+** adds a new tab page
with an address field, and Enter opens the page in the conversation's browser
(`browser.command` `open` with `manual: true`, the machine's default profile), live at once when
it opens since the owner asked for it; a refused address stays in the field
with the reason. A tab's **×** closes it (`close`), the agent's tabs
included. With no tab open the owner lands on that new tab page, which is where
to sign in to a site the agent then uses. A paired phone watches and drives the pages
but neither opens nor closes a tab: `browser.command` is not one of its methods.
The cookies pill reads the profile on the machine that owns the conversation.
From an owner client, `profile-switch` replaces a tab's renderer and loads its
address in the chosen profile. The tab keeps its ID and place in the strip.
The core invalidates old frame IDs during the switch. Document loading, main
document HTTP errors and script failures are tracked by navigation separately
from the stream.

Each viewer fits the picture to the space available. The page's size is shared
with the agent and every viewer, and each frame says who holds it
(`RemoteBrowserFrame.sizing`, also in the stream's `page` message): `free`
while nobody does, `fit` once a viewer fitted it to its panel, `pinned` once
someone chose a size. A viewer gives a page that is not `pinned` the size of
its panel in CSS pixels, from 240 to 3840 (`viewport` with `fit: true` and
`follow: true`): when its view opens, once its panel's size has held for 250 ms
(never during a drag), and when the page becomes `free` again. The core drops
such a follow when the page is `pinned` by the time it arrives or by the time
its resize's turn comes (resizes take turns in the order they were asked), so
a view that had not yet heard of the agent's or another viewer's chosen size
does not undo it. It never answers a change of
the page: when the page becomes `fit` through another viewer, it counts its own
panel as followed, so two viewers do not resize the page back and forth and
the last that acts keeps it. When a view receives its own fit, it remembers
the panel size it sent so a resize during delivery still takes effect.
A panel not laid out yet sends nothing. An
enlarged preview (`zoom > 0`) suspends following until **Fit** comes back. On
a touch screen the keyboard and a folding address bar change the screen's
height (`visualViewport`): a panel whose height alone changes with it is not
followed, while a turn (a new width) or the app's own layout on an unchanged
screen is. A closing view leaves the page at its size.

When Chromium activates a tab, the capture surface can revert to the window
size while the page still reports the fitted or pinned dimensions. The core
checks the screencast surface against the tab's viewport before delivering
a picture. Chromium announces the surface it has when the picture leaves, which
on a busy machine is not always the one it was drawn on, so a picture of other
proportions than its announced surface is a mismatch too. So is one smaller
than the pictures of a scrolled page: Chromium shrinks the page into the window
it had, 111 by 200 pixels for a page of 780 by 1400 asked for at 390. One in
between is shown, and the page is drawn again: a whole picture has the width
asked for, or that of the page at the scale the browser draws at.
`Picture::is_of` does the same in the Rust core
(`crates/browser/src/screen.rs`).
For stills it uses
the JPEG dimensions before shrinking, divided by the rendering scale. Viewers
drop mismatches and share a screen turn to reapply the current viewport. A pull
asks for a fresh frame. A push requests a still and reconnects if no matching
picture arrives within the first-frame timeout.

A size, an address, history or a reload sent from a view retires on the
agent's machine every frame of the tab that came before; the page comes again
on the stream once it is drawn at its new size or address. Until then the view
counts the frame it showed when the input left as retired (`RemoteBrowser.svelte`):
its screen takes no tap and queued input aimed at it is dropped, where a tap on
it would have been refused with "refresh the live browser". A follow sent as a
view opens makes that gap right when a person may tap, which the desktop check
in `tests/e2e/agent-browser-core.test.ts` first met on a Windows runner.

**Display** sends `viewport` without `fit` when the user picks a size (a
device, its width and height, or **Rotate**), and `reset-viewport` for
**Restore the browser window’s size**: both pin the page, and viewers leave it
alone. **Fit this screen** sends `viewport` with `fit: true` alone, which
applies even to a pinned page, and is pressed
while the page follows. The agent's `resize` and `preset` pin the page; its
`reset-viewport` gives it back `free`, at the size a viewer last fitted it to
(else the browser window's) until its viewers fit it again. The core keeps
`sizing` and the last fitted size on the tab beside its viewport and
appearance (`browser/view-settings.ts`), across a profile switch, until the
tab closes: a view opened again finds the page as it was left. A core from
before `sizing` sends no `sizing`, and its viewers leave its page's size alone.

A resize while the agent acts holds nothing: it waits for a screen turn like a
capture, so a capture in progress finishes at the old size and the next one
has the new size. Element refs name DOM elements and survive it; a responsive
page may lay itself out again, which the next snapshot shows, and a click
checks that the native pointer reached its element before it presses.

The core pushes the page to each viewer, the way T3 Code's server browser
does ([pingdotgg/t3code](https://github.com/pingdotgg/t3code), MIT License;
`browser/push-stream.ts` keeps its constants and its loop). A viewer asks once
(`browser.remoteStream`) and is answered a path, `/browser-stream/<ticket>`,
that it opens as a websocket of its own beside its RPC socket. On it the core
sends the page shown as JSON (`page`: its id, tab, title, address and CSS
size), then each picture as a binary JPEG, uncompressed by the socket: a JPEG
does not deflate. The viewer answers `{"type":"ack"}` for each picture and
`{"type":"size","maxWidth":n}` when the width it shows changes.

- Each viewer has a screencast of the tab on a DevTools session of its own, at
  the width its view shows in device pixels (at most 3840) and JPEG quality
  70. Chrome sends a picture only when the page draws, so a still page sends
  nothing.
- Chrome is acknowledged a picture 100 ms after it came, and only once the
  viewer acknowledged it. Chrome keeps two pictures unacknowledged, so a moving
  page comes at some twenty pictures a second on a link that carries them, and
  at the link's pace on one that does not: one picture is on the wire at a
  time and only the newest waits behind it. A viewer's input
  (`browser.remoteInput`) lets Chrome go at once: the pictures it waits on are
  acknowledged as soon as their viewers have, so the one that shows the input
  is not held behind them, and for a second after it the pace is 33 ms.
- While the viewer scrolls (four pictures within 300 ms of a scroll it sent),
  a picture wider than 960 pixels comes at the width that brings it to 960,
  never under half, and at quality 50 at most; a narrower one stays whole.
  Once nothing has come for 200 ms the screencast is back at full size and the
  page is sent whole, as a still at the quality of rest. A change of document
  or size is followed by a still too. The page shrinks a still wider than the
  viewer's `maxWidth` in an isolated world; when it cannot, the still goes as
  captured.
- A picture the same as the one before it is not taken for a burst: Chrome
  draws one on every screencast of the tab for a still any viewer takes, and
  two viewers of a page at rest took stills for each other, some eight
  pictures a second each, for as long as both watched.
- A viewer whose socket holds more than 8 MiB unsent is disconnected (close
  code 1013) rather than buffered for; pictures that wait for a socket not yet
  open are kept up to 64, the rest dropped and acknowledged.

The viewer sends only `ack` and `size`, never a frame request that chooses
size or quality. The viewer decodes one picture at a time off
the main thread (`createImageBitmap`), keeps only the newest one waiting, and
draws it on a canvas (`lib/remote-browser-stream.ts`).

The box around the canvas keeps the proportions of the picture painted in it,
never the page's: it is as wide as the page's CSS width at the view's scale,
and as tall as the picture makes it (`shownSize` in
`lib/remote-browser-view.ts`). The `page` message and the pictures come apart,
for a picture taken before a resize or one a screencast draws at another size,
and a box of the page's size stretched such a picture to fill it. A point on
the canvas is measured against the picture shown, which covers the page whole.
The width sent as `size` or `maxWidth` fits the page's CSS dimensions into the
viewer, or uses the chosen zoom, then applies the screen's density
(`devicePixelRatio`, at most 2). It never depends on the decoded picture's
dimensions, so integer JPEG rounding cannot trigger another size request.
A change of screen density or zoom asks for the new width.

The ticket is 24 random bytes, opens one socket within 30 seconds, and belongs
to the RPC connection that asked: the stream is refused or closed (1008) when
that connection is gone or no longer subscribed to the conversation, so the
socket reaches nothing its client could not already ask for frame by frame. It
closes with 4404 when the tab closes and 1012 when the browser restarts; the
viewer asks again with a growing pause, up to 10 seconds. The path sits under
the address the client reaches that core at, so it follows every way there:
directly, through the desktop's own core, or through another machine of the
group, whose relay carries `/browser-stream/<ticket>` as it carries the RPC
socket ([groups](groups.md)), binary and with the same 8 MiB bound. The
stream runs while the view shows and the app is visible; pausing, hiding the
page or leaving the panel closes it, and the tab sleeps again 3 s after its
last viewer left ([a tab nobody uses sleeps](#a-tab-nobody-uses-sleeps)).

Input names the page it was aimed at. The page a stream shows stays valid for
as long as the stream lasts, however long the page rests; a page it replaced,
like a frame asked for, stays valid five seconds. A tap on another page or
another viewport size is refused, and the address bar accepts only http and
https.

Two versions meet without guessing. A core that pushes says so
(`features.browserStream` in its hello). A viewer that does not read it there
asks for frames as before, and a core still answers them: `browser.remoteFrame`
gives one JPEG per request, from a screencast shared by the viewers that ask
the same width and quality (`browser/frames.ts`), with `after` and `unchanged`
on a still page. `unchanged` says that no picture came within a second, which a
busy machine can need after the page drew: the viewer asks again. A screencast
that has sent nothing yet never answers it: its first picture is waited for,
it is started again when none comes, and the request is refused when nothing
comes then either. So a new app on an old core, and an old app or an installed
phone app on a new core, both show the page the way they did before 2026-11-11.
A tab the desktop app hosts has one DevTools session, the agent's, and no
second one to stream on: `browser.remoteStream` answers `pull` for it, and its
viewers get one capture per request, shared within 150 ms. That webview is the
desktop's own and keeps its GPU; the options above are those of the core's
Chromium only.
A computer drives the page itself, with nothing under it; the page's tooltip
says how, and a copy shows a short note over the page. A click on the page gives it the keyboard until a click or a focus lands
elsewhere: characters, Enter, Tab, Escape, the arrows, Home, End, Page Up and
Down, Delete and Backspace leave as native key events (`press`), and the keys
typed while a request is in flight leave together in the next one, in order.
The wheel scrolls under the pointer. The mouse reaches the page as it moves
(`pointer`): hovering, then a press once it has moved past the click
threshold, each move while the button is held and the release, every one on
the frame shown at that moment, with moves made during a request in flight
sent as one at the latest point. A selection, a slider or a captcha's puzzle
piece follows the hand and sees its path and timing. Before 2026-11-02 a
mouse drag left only at the release, replayed in four instant steps, which a
captcha rejects, and a hold longer than the five seconds a frame takes input
was refused with "refresh the live browser". A held button is always let go:
the viewer sends the release to the machine of the press even after an error,
a pause or a closed panel, the core accepts a release from a viewer holding the
button once its frames expired, and lets go for a viewer that disconnects
mid-drag. The
older `drag` input stays for clients from before. A click without movement
stays a tap: a second click selects the word, a third the paragraph, and Shift
with a click extends the selection. A tap's move, press and release leave
together: DevTools hands them to the page in order, and the press no longer
waits some 17 ms for the frame Chromium answers a move after. Control or Command
with A selects all, with Z or Y undoes and redoes.

A `<select>` opens here, not on the agent's machine. Chrome draws a select's
list in a window of its own, which no frame shows, so a plain tap on one only
focuses it and answers its options (`picker`: labels, the selected one, the
disabled, hidden and grouped ones, and the field's box, at most 1,000 options),
and the viewer draws the list under the field, or over it when there is more
room there. The arrows, Home, End, Enter, Space and Escape work in it. A pick
goes back as `choose` at the tap's point with the option's index and label; the
core finds the select there again and sets the option as a person would, so the
page hears `input` and `change`, and refuses an option that is disabled, gone,
or reads another label there: the page changed the list meanwhile. A tap
elsewhere, the wheel or a resized page closes the list without choosing.

The clipboard is the viewer's own. Paste inserts this computer's text in the
focused field of the page. Copy and cut ask the core for the page's selection
(`browser.remoteSelection`) and write it to this computer's clipboard; cut then
erases it in the page. The selection is read in the focused field, else in the
document, through open shadow roots and same-origin frames, at most 100,000
characters. A password field answers nothing, and a selection inside a
cross-origin frame is not read. The other Control and Command chords and the
function keys stay with the app.

A touch screen (`pointer: coarse`) keeps the scroll buttons, the keys and the
text field under the page, with a **Copy** button for the selection: a double
tap selects a word first. Pasting there goes through the text field.
`lib/live-input.ts` holds the keyboard and clipboard rules for this view and
the Device panel.

These are JPEG frames, not an encoded video stream and without sound: every
picture is whole, so a lost or skipped one costs nothing after it, and nothing
needs an encoder on either machine.

## Who may do what

`browser.command` is the owner's and the conversation's own agent's, never
another conversation's: its token names one thread. A paired phone has
`browser.remoteStatus`, `browser.remoteFrame`, `browser.remoteStream` and
`browser.remoteInput` for a conversation it has subscribed to, with `browser.remoteSelection` for the text
selected there, and never `browser.command`, so it cannot run a script in the
page. It can act in the page as a person would, signed-in
sites included: pair only devices you would give that. `browser.remoteChanged`
goes to the clients subscribed to the conversation.

On Linux and macOS the core speaks the DevTools protocol to the browser over
`--remote-debugging-pipe` on the browser's descriptors 3 and 4, which
`procs.spawn` opens with `extraPipes`. Bun makes each a socket pair, and the
core opens both with `Bun.connect({ fd })`: a `Bun.file(fd).stream()` reader
on the replies stopped being polled under load (Bun 1.4.2 and 1.4.3 on Linux,
a one-shot epoll registration never armed again while answers waited in the
socket), and every command after it timed out. No port is open: another process
of the machine, another account included, cannot reach the browser through
it. It can still read the profile folder if its permissions let it, as with
any browser profile.

On Windows Bun cannot open those descriptors (`EBADF`, CI on 2026-10-05), so
the browser listens on a random port of 127.0.0.1 and the core connects to it.
The core reads that socket with its own WebSocket client on `Bun.connect`
(`packages/core/src/ws-client.ts`), as it does every socket it opens to
another core: Bun's client (1.4.2 and 1.4.3) lost frames of sound streams and
closed them with 1002 or 1011. That port has no authentication: a process of
the same PC that finds it can drive the browser, signed-in profiles included.
Do not copy sign-ins into the agent browser of a Windows machine other people
have an account on.

## Verification

`packages/core/test/browser.test.ts` and `browser-actions.test.ts` drive a real headless Chromium when the
machine has one: opening, reading, clicking and typing, agent-browser's
refs, fill, select, check, a form submitted with Enter, dialogs inside and
outside a command and a covered element, presets and color scheme, diagnostics without query strings, a token kept to its conversation,
a paired viewer's frames and taps, a popup becoming a tab, the user agent a
page, a worker, a request and a popup send without `Headless`, with
`navigator.webdriver` false and full client hints, cookies kept per
profile across a restart, a profile copied in by the owner, an MP4 recording
read back, a recording discarded at the end of a turn, a page that sleeps
once nobody uses it and meets the next command and viewer awake and focused
(its page busy 400 ms each time it is hidden, so each freeze lands late),
a background tab whose screenshot answers once it wakes, two awake tabs captured in turn, one picture each, and a recording of the one behind, one kept awake by `browser.remoteWatch`, and a machine without a browser. `browser-passkeys.test.ts` checks, in a real browser, that a top-frame passkey request waits and shows in `status` and the tab's `passkey` field, that a second one, one from a frame and an autofill one are refused at once, that `use` signs with the given key (checked against its public key) and is refused for another site without taking the request, that a key Chrome refuses refuses the request, that an action leading to a request ends with it waiting while one that already waited holds back neither an action's settle nor a `wait`, which fails at a new one, that a request counts only for the origin Chrome reports and ends at the page's own shorter timeout, that a passkey whose `rpId` is in capitals still signs, that a page which wrapped `get` before the claim sees its request refused within seconds, that `create` hands over a key whose public key the site received and that a discoverable sign-in with it works, that the agent's `cancel` and a subscribed viewer's `browser.remotePasskeyCancel` refuse it, and that the page's abort, the 2 minute wait (shortened), a navigation, a viewer's stream ending and a window the page opened each behave as described in [Passkeys](#passkeys). `browser-passkey-cli.test.ts` checks the CLI's reading and writing of vault items, that `create` refuses a file it cannot make before the site makes a key and leaves none behind after a failed answer, that `browser run` steps print a waiting request, and that no private key reaches its output. `browser-stuck.test.ts`, with no browser and a desktop app that never answers, checks that `status` answers and names the command stuck at its `start` step, that a step past its bound fails with the step named, logs `browser.command-stalled` and lets the next command run, and that a command whose caller left before its turn never runs. `browser-abandoned.test.ts` checks, with a real browser, that an `open` given up while a held desktop app started its browser leaves no tab, no request for its page and no change of active tab once the browser answers and the next `open` ran, and that an `evaluate` given up in its `act` step marks its tab: a `snapshot` on it is refused at once, `status` shows the mark until the evaluate ends, and `close` works while it runs. `browser-sleep.test.ts` checks, with the page
stubbed, that a command arriving during a freeze runs after the wake, and that
a held or closed tab never sleeps, that a running turn holds an unused
tab only 5 minutes, and that a wake call that misses its time fails at once and then names who stalled. `AgentBrowserSurface.test.ts` checks that the desktop app
reports a hosted tab it shows, only while its window is visible. `browser-cli.test.ts` checks the CLI's files and `browser run` scripts with the browser stubbed,
and recipes kept only after a run passes, a failed run recorded with the way to repair it and a repaired one saved again, against the core's own store.
`browser-network.test.ts` captures a page's API call in a real Chromium, reads its body after capture started, hides its authorization, password,
query token and session field, repeats it with `page.fetch`, and keeps and runs a recipe built on it. `browser-host.test.ts` checks the fields a
hosted tab relays for a call; the Windows app's relay of them runs only on Windows.
`browser-frames.test.ts` reads and drives a payment form in a frame of the
page's origin, one of another site, one of another origin of the same site
below the fold, and a frame of another site nested in the second: native clicks land in each (`isTrusted`),
fill and get reach them, and a frame ref is refused after the page moves on.
It checks that the refs read in those frames keep their numbers after an
element is added above them, stay unique on the page and still click.
`browser-actions.test.ts` checks, on a list of 100 rows, that a ref survives a row
inserted above it, that a removed row's ref is stale, and that a repeated
snapshot prints the added, removed and renamed lines alone, that a snapshot
without a view is whole and does not move the base of the next diff, and the
whole tree with `view: 'full'`, other options or a new document.
It reads agent-browser's own page of icon buttons, an image link, two Email
fields and two rows' Edit controls into hinted lines, checks that a repeated
snapshot prints no change, that an added row prints its line alone and that a
name no longer shared drops its hint. It counts a name in a frame of the same
origin apart from its page's, and lists all ten buttons of a frame of another
site below 550 hinted icon buttons, within the size and with a quiet repeat.
On a page of lists it selects in a combobox drawn as a portal after a delay,
refuses its disabled option, an unknown value, two values and a combobox tied
to no list, selects two
options of a multiple listbox, refuses a click on a target hidden each way,
disabled by a fieldset or `aria-disabled` (then clicks the latter forced), off
screen or clipped, follows a ref to a button drawn again, refuses one with two
twins, and refuses a ref of that page once the tab shows another.
It right-clicks, middle-clicks with Control and Shift held, double-clicks with
Shift held, right-clicks and double-clicks through a cover with `--force`,
checking the pointer type of each event, refuses back and forward there,
goes back with the native back button, and right-clicks a button in a frame of
another site, each against the events the page logged. The UI's fake client
counts taps as the core clicks: none for a right or middle click, two for a
double click, and back and forward move through its history.
It also clicks into a frame nested in an offset frame and into a scaled one,
and through the DOM when a button is drawn over the frame. The desktop app's
relay of frames is not covered.
`tests/e2e/agent-browser-core.test.ts` runs the whole path on a real core: the
owner's desktop at 1280 × 900 and a paired phone at 390 × 844 reveal a
background page and tap it. Both views get pictures over the stream; the
desktop's view gives the page nobody sized the size of its panel, and the
phone's follows the agent's preset. `browser-remote.test.ts`
covers the same views on the fake client, and `RemoteBrowser.fit.test.ts` the
rule for following a panel: once its size holds, not a size someone chose,
two views that do not answer each other (another view's **Fit this screen**
included), a phone keyboard, preview zoom, a
panel not laid out or outside 240 to 3840, and a view that closes.
`browser-push-stream.test.ts` plays Chromium's screencast against the stream:
the still that opens it, acknowledgements held to the pace and let go at once
by input, then held to the driven pace for a second, smaller pictures only
while the viewer scrolls a view wider than 960 pixels and the still that
follows, whole ones in a narrower view, two viewers of a page at rest that
take one still each after a burst and none for each other, the queue of 64 and
the single picture on the wire, a screencast that drew nothing yet, and a
picture of another shape than its announced surface or much smaller, pushed and
pulled.
`browser-profile-lifecycle.test.ts` checks the
scale of 2 on a GPU and of 1 without one. `browser-stream.test.ts` opens the socket on a
real core and browser: a ticket opens one socket and an unknown one none, the
pictures arrive as binary at the width the viewer shows and at the browser's
scale, a page at rest sends
nothing yet takes input, a held acknowledgement holds the next pictures back,
the stream ends with the tab, the subscription or the connection,
`browser.remoteFrame` still answers a client from before the stream beside it,
and a phone paired with another machine of the group is pushed the frames
through that machine's relay. Its pages also say who holds the page's size,
even when the size stays: a viewer's fit, the agent's `resize` and `preset`
and a viewer's chosen size or reset, which pin it, a `fit` other than `true`
and a `follow` without it refused, a view's follow that arrives once the agent
pinned the page, or while the agent's preset is still resizing it, dropped, and
the agent's `reset-viewport`, which gives the page
back free at the size the viewer last fitted or followed. `browser-tab-pages.test.ts` checks that a chosen size stays pinned
across a profile switch. `ws-client.test.ts` checks the binary socket
that relay opens. In the UI, `RemoteBrowser.test.ts` and `client.test.ts`
check the canvas, the decode of one picture at a time and the return to
polling on a core that announces no stream.
`bench/server-browser.ts` measures the live view of a browser drawn in
software, as on a server without a GPU, on four cores, from the real UI: the
delay from a click, key, wheel or drag to the picture that shows it, split by
step, pictures a second, bytes, processor and memory at each panel size and
density, through the group's relay, and with `--shapes` the proportions of
every picture painted across resizes, Display sizes, two viewers, zoom,
density, scrolling, a new document, a woken tab and a reconnected stream.
Results: `bench/results/2026-12-07-server-browser.md`; at the size of the
panel instead of the window's, `bench/results/2026-12-09-server-browser-fit.md`.
The same tests pass on the Linux, Windows and macOS CI jobs. Reading a
WebView2 profile's cookies in the Windows shell is covered by unit tests of
the bridge with the shell stubbed, not by a run on Windows.
