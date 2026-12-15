#!/bin/sh
# Installs the Boite desktop app on Linux or macOS from a GitHub release of mtsu-dev/boite.
#
#   curl -fsSL https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.sh | sh -s -- --nightly --dry-run
#
# Options: --nightly (or BOITE_CHANNEL=nightly) takes the newest nightly instead of the latest stable release;
# --appimage installs the Linux AppImage in your home even where apt could install the .deb;
# --dry-run downloads and checks the file, then prints the steps without installing anything.
# Every line below sits in a function and the braced last line calls main, so a download cut short runs nothing.
# BOITE_INSTALL_API_BASE, BOITE_INSTALL_DOWNLOAD_BASE, BOITE_INSTALL_OS, BOITE_INSTALL_ARCH and BOITE_INSTALL_APPS_DIR
# exist for the tests only.

set -eu

say() {
  printf 'boite-install: %s\n' "$*"
}

fail() {
  printf 'boite-install: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: install.sh [--nightly] [--appimage] [--dry-run]
  --nightly   the newest nightly prerelease instead of the latest stable release (or BOITE_CHANNEL=nightly)
  --appimage  Linux: the AppImage in ~/.local/bin instead of the .deb through apt
  --dry-run   download and check the file, print the steps, install nothing
EOF
}

# Fetches $1 into the file $2 with curl or wget.
fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 -H 'Accept: application/vnd.github+json' -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q --header='Accept: application/vnd.github+json' -O "$2" "$1"
  else
    fail "needs curl or wget to download; found neither"
  fi
}

# Reads GitHub release JSON on stdin and prints the tag, then one asset name per line, of the first release that
# matches: any for "first", a published nightly for "nightly". A nightly is a prerelease whose tag holds "-nightly.",
# as the app's updater decides; a beta is a prerelease too. Keys are found by their unescaped quotes, so text inside
# release notes never matches.
pick_release() {
  awk -v want="$1" '
    function value(text) {
      sub(/^"[a-z_]+"[ \t]*:[ \t]*/, "", text)
      if (text ~ /^"/) { text = substr(text, 2); sub(/".*/, "", text); return text }
      sub(/[], \t}].*/, "", text)
      return text
    }
    function finish() {
      if (tag == "") return
      if (want == "first" || (want == "nightly" && draft == "false" && pre == "true" && index(tag, "-nightly.") > 0)) {
        print tag
        printf "%s", assets
        found = 1
        exit
      }
    }
    { json = json $0 " " }
    END {
      gsub(/"(tag_name|draft|prerelease|browser_download_url)"[ \t]*:/, "\n&", json)
      n = split(json, parts, "\n")
      for (i = 2; i <= n && !found; i++) {
        part = parts[i]
        if (part ~ /^"tag_name"/) { finish(); if (found) break; tag = value(part); draft = ""; pre = ""; assets = "" }
        else if (part ~ /^"draft"/) draft = value(part)
        else if (part ~ /^"prerelease"/) pre = value(part)
        else if (part ~ /^"browser_download_url"/) { url = value(part); sub(/.*\//, "", url); assets = assets url "\n" }
      }
      if (!found) finish()
    }'
}

# Writes the chosen release of channel $1 to $2: the tag on the first line, then its asset names.
release_of() {
  if [ "$1" = stable ]; then
    fetch "$api_base/releases/latest" "$tmp/release-$1.json" ||
      return 1
    pick_release first < "$tmp/release-$1.json" > "$2"
  else
    fetch "$api_base/releases?per_page=20" "$tmp/release-$1.json" ||
      return 1
    pick_release nightly < "$tmp/release-$1.json" > "$2"
  fi
  [ -s "$2" ]
}

# Prints the asset of release file $1 ending with $2, if any.
asset_in() {
  sed 1d "$1" | while IFS= read -r name; do
    case "$name" in
      Boite_*"$2") printf '%s\n' "$name"; break ;;
    esac
  done
}

detect_system() {
  os=${BOITE_INSTALL_OS:-}
  if [ -z "$os" ]; then
    case $(uname -s) in
      Linux) os=linux ;;
      Darwin) os=macos ;;
      *) fail "runs on Linux and macOS, not $(uname -s); on Windows use install.ps1" ;;
    esac
  fi
  arch=${BOITE_INSTALL_ARCH:-}
  if [ -z "$arch" ]; then
    case $(uname -m) in
      x86_64 | amd64) arch=x64 ;;
      aarch64 | arm64) arch=arm64 ;;
      *) fail "Boite is built for x64 and ARM64 processors, not $(uname -m)" ;;
    esac
    # An Intel shell under Rosetta reports x86_64 on Apple Silicon.
    if [ "$os" = macos ] && [ "$arch" = x64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
      arch=arm64
    fi
  fi
  case "$os" in linux | macos) ;; *) fail "BOITE_INSTALL_OS must be linux or macos, not $os" ;; esac
  case "$arch" in x64 | arm64) ;; *) fail "BOITE_INSTALL_ARCH must be x64 or arm64, not $arch" ;; esac
}

# The packages are built on Ubuntu 22.04: an older glibc cannot start them.
check_glibc() {
  version=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{ print $2 }') || version=
  if [ -z "$version" ]; then
    version=$(ldd --version 2>&1 | awk 'NR == 1 && /GLIBC|GNU libc/ { print $NF }') || version=
  fi
  [ -n "$version" ] || fail "Boite needs glibc 2.35 or newer; this system reports no glibc (a musl distribution cannot run it)"
  awk -v have="$version" 'BEGIN { split(have, h, "."); exit !(h[1] + 0 > 2 || (h[1] + 0 == 2 && h[2] + 0 >= 35)) }' ||
    fail "Boite needs glibc 2.35 or newer; this system has glibc $version"
}

choose_kind() {
  if [ "$os" = macos ]; then
    kind=dmg
    if [ "$arch" = arm64 ]; then suffix=_aarch64.dmg; else suffix=_x64.dmg; fi
    return
  fi
  check_glibc
  if [ "$appimage" = 0 ] && command -v dpkg >/dev/null 2>&1 && command -v apt-get >/dev/null 2>&1; then
    kind=deb
    if [ "$arch" = arm64 ]; then suffix=_arm64.deb; else suffix=_amd64.deb; fi
  else
    kind=appimage
    if [ "$arch" = arm64 ]; then suffix=_aarch64.AppImage; else suffix=_amd64.AppImage; fi
    if ! command -v fusermount3 >/dev/null 2>&1; then
      say "warning: FUSE 3 (fusermount3) is missing; the AppImage starts once the fuse3 package is installed"
    fi
  fi
}

# Names the option that finds a file for this system when the chosen channel has none.
missing_asset() {
  if [ "$channel" = stable ]; then other=nightly; hint="--nightly finds it in the newest nightly"; else other=stable; hint="running without --nightly finds it in the stable release"; fi
  if release_of "$other" "$tmp/other.txt" && [ -n "$(asset_in "$tmp/other.txt" "$suffix")" ]; then
    fail "the $channel release $tag has no *$suffix for $os $arch; $hint"
  fi
  if [ "$kind" = deb ]; then
    fail "the $channel release $tag has no *$suffix for $os $arch; --appimage looks for the AppImage instead"
  fi
  fail "the $channel release $tag has no *$suffix for $os $arch, and no channel has one"
}

# Checks the file against SHA256SUMS.txt of the same release before anything runs it.
verify() {
  fetch "$download_base/$tag/SHA256SUMS.txt" "$tmp/SHA256SUMS.txt" ||
    fail "could not download SHA256SUMS.txt of $tag from $download_base/$tag/SHA256SUMS.txt"
  expected=$(awk -v name="$file" '$2 == name || $2 == "./" name || $2 == "*" name || $2 == "*./" name { print $1; exit }' "$tmp/SHA256SUMS.txt")
  [ -n "$expected" ] || fail "SHA256SUMS.txt of $tag lists no $file; nothing was installed"
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$file" | awk '{ print $1 }')
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$tmp/$file" | awk '{ print $1 }')
  else
    fail "needs sha256sum or shasum to check the download; found neither"
  fi
  [ "$expected" = "$actual" ] ||
    fail "checksum mismatch for $file: SHA256SUMS.txt says $expected, the download is $actual; nothing was installed"
  say "sha256 checked: $actual"
}

# The last line: where to start Boite, or that a dry run changed nothing.
finished() {
  if [ "$dry_run" = 1 ]; then say "dry run done; nothing was installed"; else say "installed; $*"; fi
}

# Prints a step, then runs it unless this is a dry run.
step() {
  if [ "$dry_run" = 1 ]; then
    say "would run: $*"
  else
    say "running: $*"
    "$@"
  fi
}

as_root() {
  if [ "$(id -u)" = 0 ]; then
    step "$@"
  elif command -v sudo >/dev/null 2>&1; then
    step sudo "$@"
  else
    fail "installing the .deb needs root and sudo is missing; run this as root, or pass --appimage to install in your home"
  fi
}

install_deb() {
  # apt reads a local package as its _apt user, which cannot enter a private temporary directory.
  chmod 755 "$tmp"
  chmod 644 "$tmp/$file"
  as_root apt-get install -y "$tmp/$file"
  finished "start Boite from your applications menu or run boite-shell"
}

desktop_entry() {
  cat <<EOF
[Desktop Entry]
Type=Application
Name=Boite
Comment=Boite desktop shell: window, tray, and the local core
Exec="$1"
Icon=boite-shell
Terminal=false
Categories=Development;
StartupWMClass=boite-shell
EOF
}

install_appimage() {
  bin_dir=${XDG_BIN_HOME:-$HOME/.local/bin}
  apps_dir=${XDG_DATA_HOME:-$HOME/.local/share}/applications
  icon_dir=${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/128x128/apps
  target=$bin_dir/Boite.AppImage
  step mkdir -p "$bin_dir" "$apps_dir"
  # The app updates this file in place, so it stays owned and writable by the user.
  step cp "$tmp/$file" "$target.part"
  step chmod 755 "$target.part"
  step mv -f "$target.part" "$target"
  if [ "$dry_run" = 1 ]; then
    say "would write: $apps_dir/boite.desktop, starting $target"
  else
    say "writing: $apps_dir/boite.desktop"
    desktop_entry "$target" > "$apps_dir/boite.desktop"
    # The icon is copied out of the image without mounting it; a launcher shows a generic one otherwise.
    if (cd "$tmp" && "$target" --appimage-extract 'usr/share/icons/hicolor/128x128/apps/*' >/dev/null 2>&1); then
      for icon in "$tmp"/squashfs-root/usr/share/icons/hicolor/128x128/apps/*.png; do
        [ -f "$icon" ] || continue
        mkdir -p "$icon_dir"
        cp "$icon" "$icon_dir/boite-shell.png"
        break
      done
    fi
    if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database "$apps_dir" >/dev/null 2>&1 || true; fi
  fi
  case ":${PATH:-}:" in
    *":$bin_dir:"*) ;;
    *) say "note: $bin_dir is not on PATH; start Boite from your applications menu or run $target" ;;
  esac
  finished "start Boite from your applications menu or run $target"
}

# Runs a step through sudo when the Applications folder is not writable by this user.
admin() {
  if [ -w "$apps_dir" ]; then step "$@"; else step sudo "$@"; fi
}

install_dmg() {
  apps_dir=${BOITE_INSTALL_APPS_DIR:-/Applications}
  app=$apps_dir/Boite.app
  # Siblings in the same folder, so each swap is a rename and the old app stays until the new one is complete.
  staged=$apps_dir/.Boite.app.installing
  previous=$apps_dir/.Boite.app.previous
  mount_point=$tmp/mount
  step mkdir -p "$mount_point"
  step hdiutil attach -nobrowse -noautoopen -readonly -quiet -mountpoint "$mount_point" "$tmp/$file"
  [ "$dry_run" = 1 ] || mounted=1
  admin rm -rf "$staged" "$previous"
  if ! admin ditto "$mount_point/Boite.app" "$staged"; then
    admin rm -rf "$staged" || true
    fail "could not copy Boite.app to $apps_dir; the installed Boite is unchanged"
  fi
  had_app=0
  if [ -e "$app" ]; then
    had_app=1
    admin mv "$app" "$previous"
  fi
  if ! admin mv "$staged" "$app"; then
    if [ "$had_app" = 1 ]; then admin mv "$previous" "$app" || true; fi
    admin rm -rf "$staged" || true
    fail "could not move the new Boite.app into $apps_dir; the installed Boite is unchanged"
  fi
  admin rm -rf "$previous"
  step hdiutil detach -quiet "$mount_point"
  mounted=0
  finished "start Boite from Applications or run: open -a Boite"
}

cleanup() {
  if [ "${mounted:-0}" = 1 ]; then hdiutil detach -quiet -force "$tmp/mount" >/dev/null 2>&1 || true; fi
  if [ -n "${tmp:-}" ]; then rm -rf "$tmp"; fi
}

main() {
  api_base=${BOITE_INSTALL_API_BASE:-https://api.github.com/repos/mtsu-dev/boite}
  download_base=${BOITE_INSTALL_DOWNLOAD_BASE:-https://github.com/mtsu-dev/boite/releases/download}
  channel=${BOITE_CHANNEL:-stable}
  appimage=0
  dry_run=0
  mounted=0
  tmp=
  for option in "$@"; do
    case "$option" in
      --nightly) channel=nightly ;;
      --appimage) appimage=1 ;;
      --dry-run) dry_run=1 ;;
      -h | --help) usage; return 0 ;;
      *) fail "unknown option $option; expected --nightly, --appimage, --dry-run or --help" ;;
    esac
  done
  case "$channel" in stable | nightly) ;; *) fail "BOITE_CHANNEL must be stable or nightly, not $channel" ;; esac

  detect_system
  command -v awk >/dev/null 2>&1 || fail "needs awk to read release information; found none"
  choose_kind
  tmp=$(mktemp -d 2>/dev/null || mktemp -d -t boite-install)
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  if ! release_of "$channel" "$tmp/release.txt"; then
    if [ "$channel" = stable ]; then
      fail "found no stable release at $api_base/releases/latest (none published yet, or no connection); --nightly takes the newest nightly"
    fi
    fail "found no nightly release at $api_base/releases (none published yet, or no connection)"
  fi
  tag=$(sed -n 1p "$tmp/release.txt")
  file=$(asset_in "$tmp/release.txt" "$suffix")
  [ -n "$file" ] || missing_asset
  url=$download_base/$tag/$file
  say "channel $channel, release $tag"
  say "file $file for $os $arch"
  say "url $url"

  say "downloading $file"
  fetch "$url" "$tmp/$file" || fail "could not download $url"
  verify

  [ "$dry_run" = 1 ] && say "dry run: nothing below is changed"
  case "$kind" in
    deb) install_deb ;;
    appimage) install_appimage ;;
    dmg) install_dmg ;;
  esac
}

# Braces: any cut inside this line leaves them open, a syntax error, so a partial download never runs main.
{ main "$@"; }
