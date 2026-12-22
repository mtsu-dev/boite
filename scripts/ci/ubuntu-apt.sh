#!/usr/bin/env bash
# Installs packages from Ubuntu's own sources, independent of the runner's other feeds.
# Usage: bash scripts/ci/ubuntu-apt.sh [apt-get install option...] package...
# BOITE_APT_SECONDS is the time the whole script may take, 190 seconds when unset.
# Every apt-get call has a time limit. On 2026-12-22 the image's mirror sent files at a
# trickle in the desktop jobs: apt's own timeout only ends a silent connection. The same
# likely held the X11 step of ci.yml until its job was cancelled.
# scripts/ci/linux-shell-dependencies.test.ts runs this file against a local signed archive.
set -euo pipefail

# Seconds since the script started. The default is for the X11 step of ci.yml: it began with
# 230 left in its job on the slowest run measured that day, and its tests take 13.
total_limit=${BOITE_APT_SECONDS:-190}
network_limit=$((total_limit - 45)) # the installation gets what the network leaves, at least 40
# Seconds for one attempt. An arm64 desktop download normally takes up to 44.
index_limit=30
package_limit=60
retry_limit=20 # the second attempt at the image's sources, which keeps what the first got
# The same for a mirror outside ubuntu.com. Measured from the runners on 2026-12-22: the desktop
# packages take 4 to 24 seconds from Ubuntu's servers and 8 to 125 from the other mirrors,
# whose indexes take up to 30.
slow_limit=150
kill_grace=5
SECONDS=0

ubuntu_sources=/etc/apt/sources.list.d/ubuntu.sources
if [ ! -s "$ubuntu_sources" ]; then ubuntu_sources=/etc/apt/sources.list; fi
test -s "$ubuntu_sources"
apt_sources=(-o "Dir::Etc::sourcelist=$ubuntu_sources" -o "Dir::Etc::sourceparts=-")
request=("$@")
mirror="the image's sources"
fallback=
failure=
log=$(mktemp)

# fetch WHAT LIMIT APT_ARGUMENT...
# Returns 0 when it worked, 1 when the mirror stalled, 2 when another mirror may do better,
# and 3 when the step must fail: an unknown package anywhere, or a missing index or a bad
# signature in the image's sources.
fetch() {
  local what=$1 label="$1 from $mirror" limit=$2 started=$SECONDS left=$((network_limit - SECONDS)) status=0 cut=
  shift 2
  if [ "$left" -lt "$limit" ]; then limit=$left; fi
  if [ "$limit" -le 0 ]; then return 1; fi
  echo "ubuntu-apt: $label, at most ${limit}s"
  # timeout runs as root and signals its whole process group: apt and its download processes.
  sudo timeout -k "$kill_grace" "$limit" apt-get "${apt_sources[@]}" "$@" < /dev/null 2>&1 | tee "$log" || status=${PIPESTATUS[0]}
  if [ "$status" -eq 0 ]; then echo "ubuntu-apt: $label: done in $((SECONDS - started))s"; return 0; fi
  if [ "$status" -eq 124 ] || [ "$status" -eq 137 ]; then
    cut=1
    failure="$label: cut after $((SECONDS - started))s, last seen: $(grep -E '^(Get|Hit|Ign|Err):' "$log" | tail -n 1 || true)"
  else
    failure="$label: apt-get exit $status after $((SECONDS - started))s: $(grep -E '^E: ' "$log" | head -n 1 || true)"
  fi
  echo "ubuntu-apt: $failure"
  if [ -n "$fallback" ]; then
    # A mirror can be out of reach or half synchronized. Without a failed download, apt
    # refused the request itself, and the next mirror would get the same answer.
    if [ "$what" = index ] || [ -n "$cut" ] || grep -q '^Err:' "$log"; then return 2; fi
    return 3
  fi
  if grep -A 1 '^Err:' "$log" | grep -Eq "signatures (were|couldn't)|404 +Not Found|File not found"; then return 3; fi
  if [ -n "$cut" ] || grep -Eiq 'connection timed out' "$log"; then return 1; fi
  if grep -Eq "Temporary failure resolving|Could not resolve" "$log"; then return 2; fi
  return 3
}

# The image's sources get a second attempt when they stall, on a new connection.
attempt() {
  local code=0
  fetch "$@" || code=$?
  if [ "$code" -eq 1 ] && [ -z "$fallback" ]; then
    code=0
    fetch "$1" "$retry_limit" "${@:3}" || code=$?
  fi
  return "$code"
}

# Nothing here changes an installed package, so it is safe to cut and repeat. -q=1 names each
# file in the log, even when the caller passes -qq.
download() {
  local index=$index_limit packages=$package_limit
  if [ -n "$fallback" ] && [[ $mirror != *.ubuntu.com/* ]]; then index=$slow_limit packages=$slow_limit; fi
  attempt index "$index" -o APT::Update::Error-Mode=any update || return
  attempt packages "$packages" install -y --download-only "${request[@]}" -q=1
}

code=0
download || code=$?
if [ "$code" -eq 1 ] || [ "$code" -eq 2 ]; then
  # The image's mirror list starts with Azure's mirror. Only a resolution failure or a stall
  # leaves the image's sources; a missing index or a bad signature there fails. Ubuntu's own
  # archive comes first, then mirrors on other domains, for days like 2026-11-11: no
  # ubuntu.com name resolved on the runners for hours, and apt spent 20 seconds on each
  # request before it said so. On arm64 Ubuntu's server comes last: it is the one the image
  # reads, so it has just failed. One of these mirrors that fails gives way to the next. apt
  # checks every index against Ubuntu's archive key, whatever the mirror.
  # shellcheck source=/dev/null
  . /etc/os-release
  if [ "$(dpkg --print-architecture)" = amd64 ]; then
    mirrors=(http://archive.ubuntu.com/ubuntu https://mirrors.edge.kernel.org/ubuntu https://mirrors.mit.edu/ubuntu)
  else
    mirrors=(https://mirrors.mit.edu/ubuntu-ports https://mirrors.dotsrc.org/ubuntu-ports http://ports.ubuntu.com/ubuntu-ports)
  fi
  components='main restricted universe multiverse'
  fallback=1
  for mirror in "${mirrors[@]}"; do
    ubuntu_sources=$(mktemp --suffix=.list)
    for suite in "$VERSION_CODENAME" "$VERSION_CODENAME-updates" "$VERSION_CODENAME-backports" "$VERSION_CODENAME-security"; do
      echo "deb $mirror $suite $components"
    done > "$ubuntu_sources"
    apt_sources=(-o "Dir::Etc::sourcelist=$ubuntu_sources" -o "Dir::Etc::sourceparts=-" -o Acquire::Languages=none)
    code=0
    download || code=$?
    if [ "$code" -eq 0 ] || [ "$code" -eq 3 ]; then break; fi
  done
fi
if [ "$code" -ne 0 ]; then
  echo "ubuntu-apt: gave up after ${SECONDS}s: $failure" >&2
  exit 1
fi

# Every package is on disk. Cutting dpkg can leave the system half configured: no second try.
left=$((total_limit - SECONDS))
echo "ubuntu-apt: installing, at most ${left}s"
sudo timeout -k "$kill_grace" "$left" apt-get "${apt_sources[@]}" install -y --no-download "${request[@]}" < /dev/null || code=$?
if [ "$code" -ne 0 ]; then
  echo "ubuntu-apt: the installation failed after ${SECONDS}s, exit $code (124 or 137: it was cut)" >&2
  exit "$code"
fi
echo "ubuntu-apt: installed in ${SECONDS}s"
