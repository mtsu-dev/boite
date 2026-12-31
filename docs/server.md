# Run Boite on a server

Run Boite without the desktop app on a computer or an Android phone. Agents
run under the account that starts the server. Use Docker for a container, [a
standalone installation](#without-docker) for a Linux user service or [Boite
Server](#on-an-android-phone) for Android.

## With Docker

The image holds the Boite web app, Git, ripgrep and the Claude Code, Codex,
OpenCode and pi agents, for Linux x64 and ARM64. Grok and Muse Code need an
image of your own. No sign-in is built in.

1. Download [compose.yaml](../compose.yaml) into an empty folder.
2. Start it and ask for a link:

   ```sh
   docker compose pull
   docker compose up -d
   docker compose exec boite-server boite-server pair --owner
   ```

3. Open the printed link in a browser that reaches the server: that browser
   then drives it as its owner. It works once: keep it out of logs. To drive
   the server from your desktop app instead, add it to your
   [group](machines.md): in the app, open Settings, Machines and updates,
   press Add a device and Copy link, then run
   `docker compose exec -i boite-server boite-server group join`, paste the
   link and end the input (Ctrl+D).
4. Sign the agents in from Settings, Providers, or in the container, such as
   `docker compose exec boite-server codex login --device-auth`.

The server answers on `http://127.0.0.1:7337` of the Docker host. Put your
repositories in `/workspace`; paths you type in Boite are the container's.

| Volume | Path | Holds |
| --- | --- | --- |
| `boite-data` | `/data` | Conversations, accounts, settings |
| `boite-home` | `/home/node` | Agent sign-ins and your own tools |
| `boite-workspace` | `/workspace` | Your repositories and worktrees |

- A bind mount must be writable by UID 1000. Do not mount the Docker socket
  or the host's whole home.
- The memory cap is 4 GB and there is no CPU cap. Set `BOITE_MEM=2g` or
  `BOITE_CPUS=2` in a `.env` file beside `compose.yaml` to change them.

To update, stop the server, back up the three volumes, then pull:

```sh
docker compose stop
docker compose pull
docker compose up -d
```

Running agents stop with the container. When it starts again within an hour, or
the time chosen under Go on by itself after an outage in Settings, General,
their turns go on from where they were.
Pin a release with `BOITE_IMAGE=ghcr.io/mtsu-dev/boite/boite-server:v<version>`
in `.env`. To roll back, restore the matching backup and set `BOITE_IMAGE` to
the old image: an older version may not read newer data. Do not update with
`docker compose down -v`, which deletes your data. Give a nightly its own volumes.

## Reach it from other devices

- On a private network or VPN, set `BOITE_BIND` in `.env` to the host's
  private address, and change the host of the printed link to that address.
- For HTTPS, put a reverse proxy in front that forwards WebSockets and keeps
  the `Host` and `Origin` headers, and add `BOITE_PUBLIC_URL`, set to its exact
  `https://` address, under `environment:` of the service in `compose.yaml`.
  A value in `.env` alone does not reach the server. Never expose plain HTTP
  to the internet.
- [Secret cards](secrets.md#from-a-phone-or-another-device) take a value over
  HTTPS and from your private network. With this `compose.yaml`, the server sees
  a proxy on the host, or in another container, come from Docker's network, so
  the card warns that the way from the proxy is not encrypted. Behind such a
  proxy it takes a value from a browser page only: the desktop app has no HTTPS
  page to show for itself.

## Without Docker

Every release on [GitHub](https://github.com/mtsu-dev/boite/releases) has a
server archive for Linux, `boite-server_<version>_x64.zip` or
`boite-server_<version>_arm64.zip`. Unpack it into a folder of its own, such as
`~/.local/lib/boite/`, so that `boite-core`, `boite` and `ui` lie in it, and
make both programs executable
(`chmod +x boite-core boite`) if they are not. Give it a private address and a
fixed port, never a public address: the connection is not encrypted. For
HTTPS, run a reverse proxy on the same machine that forwards WebSockets to that
address and keeps the `Host` and `Origin` headers, and add
`--public-url <its exact https:// address>` to `ExecStart`. A browser page
opened at that address can then fill secret cards; the desktop app can too
when the address is a name, such as `https://boite.example`, rather than an IP
address. Keep it running with
`loginctl enable-linger <account>` and a systemd user service:

```ini
# ~/.config/systemd/user/boite.service
[Service]
ExecStart=%h/.local/lib/boite/boite-core --host <private address> --port <port>
Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin
Environment=BOITE_MACHINE_NAME=build-server
Restart=on-failure
RestartSec=5
KillMode=mixed
TimeoutStopSec=60
OOMPolicy=continue

[Install]
WantedBy=default.target
```

`OOMPolicy=continue` keeps the server and its other agents running when the
system kills one process for lack of memory.

`BOITE_MACHINE_NAME` is the name your devices see, else the host name. Data
lives in `~/.local/share/boite2`, or `$XDG_DATA_HOME/boite2` when
`XDG_DATA_HOME` is set; `--data-dir` or `BOITE_DATA_DIR` picks another folder. On the server, run these with the path of
the install folder, here `~/.local/lib/boite/`:

- `~/.local/lib/boite/boite-core pair --owner` prints a one-time link that
  makes the browser opening it an owner of this server.
- `~/.local/lib/boite/boite-core group join` joins your [group](machines.md)
  instead, so every desktop of the group drives it. It reads the invitation
  on standard input: paste it, then end the input.
- `~/.local/lib/boite/boite-core tailscale on` serves it on its tailnet
  HTTPS address. Linux may first need `sudo tailscale set --operator=$USER`.

Such a server, and the Android one below, update from Settings, Machines and
updates with owner access: Update installs, Cancel stops a download, and a
failed update restores the previous version and its data. Update installs the
newest version of the server's channel, even one released after the version
shown. Agents keep working meanwhile ([what happens to running
agents](updates.md#what-happens-to-running-agents)), and while the server
restarts. Stopping it (`systemctl --user stop boite`, or `boite-server stop` on
a phone) ends them; when it starts again within an hour, or [the time you
chose](updates.md#during-an-app-update), their turns go on. The
systemd server updates only when it runs from the folder laid out above, and
only when its account can write that folder and the one around it. On the
server: `boite server check`, `boite server update`, `boite server cancel`.

### Choose a server channel

[See the channel controls under On each machine](images/updates.png).

In Settings, Machines and updates, open Updates and find the systemd
server under On each machine. Choose Release or Nightly. Confirm the
switch to Nightly when asked. You can also use the server's command line.

| Action | Command |
| --- | --- |
| Check the current channel | `boite server channel` |
| Follow stable releases | `boite server channel stable` |
| Confirm the switch to Nightly | `boite server channel nightly --yes` |

The server checks for updates immediately. The latest Release can have a
lower version number than Nightly. Boite waits for a version that can
read the data already on the server.

If a server followed Nightly without an explicit choice, it moves to
Release and waits for a compatible build. If you chose Nightly yourself,
with the channel buttons or `boite server channel nightly --yes`, Boite
keeps that choice.

Docker follows its image tag (`latest` or `nightly`). The Android server
follows its app setting. Neither shows the server channel buttons.

## On an Android phone

The Boite Server app runs Boite and its agents on the phone itself, in
[Termux](https://termux.dev); it is not the [phone app](phone.md). It needs a
64-bit ARM phone on Android 7 or later and Termux from F-Droid or GitHub.

1. Install Termux and Boite Server (`boite-server-android-<version>.apk` on
   each nightly release), then open Boite Server.
2. Allow it to run commands in Termux, then run the install command it shows.
3. Under Agents, press Sign in for Claude Code or Codex.
4. Run `boite-server pair` for a phone or browser link, or with `--owner` for
   a browser that drives it as its owner. The app also shows the link as a QR
   code.

`boite-server config host lan|tailscale|local` sets where it listens, and
`boite-server config name <text>` the name others see, from the next start.
Follow the app's Keep it running section: many phones stop background apps.

## The agent's browser

The agent's [browser](browser.md) runs on the server, headless, with a browser
installed there; the Docker image has none. Install Google Chrome. Chrome for
Testing, the build Playwright installs, and Chromium present themselves as
Chromium rather than Google Chrome, and some sites refuse them even where your
own Chrome, at the same address, opens the page. On Debian or Ubuntu on x64:

```sh
wget -q -O /tmp/chrome.deb https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb
sudo apt-get install -y /tmp/chrome.deb
```

Boite uses it when the agent's browser next starts, a minute after its last
tab closed, unless `BOITE_BROWSER` names another executable: remove that
variable from the server's environment, or point it at
`/opt/google/chrome/chrome`, then restart the server. To see which browser it
found, ask the agent. Run the server under an ordinary account: under root,
Chrome starts only without its sandbox, which Boite never turns off.

## What changes when Boite runs elsewhere

- Paths are the server's: the project picker lists the server's folders, or
  you type a path. Your computer's own folder dialog is not offered.
- Agents sign in on the server. Use the device-code sign-ins of
  [accounts](accounts.md), since a server has no browser.
- The CPU cap, focus guard and audio mute work on Windows only.

## Going further

- [Machines](machines.md): groups and switching between machines.
- [Phone](phone.md): HTTPS, installation and notifications.
- [Updates](updates.md): updating every machine.
- See the technical reference on [server](internals/server.md), [Android](internals/android-server.md).
