#!/usr/bin/env bash
# Installs packages from Ubuntu's own sources, independent of the runner's other feeds.
# Usage: bash scripts/ci/ubuntu-apt.sh [apt-get install option...] package...
# scripts/ci/linux-shell-dependencies.test.ts runs this file against a local signed archive.
set -euo pipefail

# Seconds the image's mirror gets for its indexes, then again for the packages: it usually takes 1 to 10.
limit=60
apt() { sudo timeout -k 5 "$limit" apt-get "${apt_sources[@]}" "$@"; }
fetch() { apt -o APT::Update::Error-Mode=any update && apt install -y --download-only "$@"; }

ubuntu_sources=/etc/apt/sources.list.d/ubuntu.sources
if [ ! -s "$ubuntu_sources" ]; then ubuntu_sources=/etc/apt/sources.list; fi
test -s "$ubuntu_sources"
apt_sources=(-o "Dir::Etc::sourcelist=$ubuntu_sources" -o "Dir::Etc::sourceparts=-")
fetch_log=$(mktemp)
set +e
fetch "$@" 2>&1 | tee "$fetch_log"
fetch_status=${PIPESTATUS[0]}
set -e
if [ "$fetch_status" -ne 0 ]; then
  # The image's mirror list starts with Azure's mirror. On 2026-11-11 no ubuntu.com name
  # resolved on the runners for hours, archive.ubuntu.com included; on 2026-12-22 it stopped
  # sending packages twice, and apt waited until the job's limit. Only a resolution failure
  # or the time limit (124, or 137 once killed) moves on, through Ubuntu's own archive, then
  # mirrors on other domains; apt still checks every index against Ubuntu's archive key, and
  # a missing index or a bad signature on the image's mirror fails.
  if [ "$fetch_status" -eq 124 ] || [ "$fetch_status" -eq 137 ]; then
    echo "The image's Ubuntu mirror did not answer in full within $limit s: trying the others."
  else
    grep -Eq "Temporary failure resolving|Could not resolve" "$fetch_log" || exit "$fetch_status"
  fi
  # shellcheck source=/dev/null
  . /etc/os-release
  if [ "$(dpkg --print-architecture)" = amd64 ]; then
    mirrors=(http://archive.ubuntu.com/ubuntu https://mirrors.edge.kernel.org/ubuntu https://mirrors.mit.edu/ubuntu)
  else
    mirrors=(http://ports.ubuntu.com/ubuntu-ports https://mirrors.mit.edu/ubuntu-ports https://mirrors.dotsrc.org/ubuntu-ports)
  fi
  components='main restricted universe multiverse'
  fetched=
  for mirror in "${mirrors[@]}"; do
    ubuntu_sources=$(mktemp --suffix=.list)
    for suite in "$VERSION_CODENAME" "$VERSION_CODENAME-updates" "$VERSION_CODENAME-backports" "$VERSION_CODENAME-security"; do
      echo "deb $mirror $suite $components"
    done > "$ubuntu_sources"
    apt_sources=(-o "Dir::Etc::sourcelist=$ubuntu_sources" -o "Dir::Etc::sourceparts=-")
    if fetch "$@"; then fetched=$mirror; break; fi
    # Measured on 2026-12-22: Ubuntu's own archive sends the desktop packages in 4 to 24 s, the others in 8 to 125 s.
    # Every mirror stalling at once would take 20 minutes: the core jobs' limit then cuts the step, as it did before.
    limit=240
  done
  test -n "$fetched"
fi
sudo apt-get "${apt_sources[@]}" install -y "$@"
