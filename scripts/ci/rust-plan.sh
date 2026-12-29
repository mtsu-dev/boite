#!/usr/bin/env bash
# What of rust.yml runs: `core` the checks and the tests on Linux, `systems` those on Windows and macOS too. A pull
# request that changes the core runs all of it. The merge queue runs Linux on top of main: each head it takes has passed
# the others, which are three times as long. A run by hand and the workflows that call it run everything.
set -euo pipefail

# What the core and its tests are built from, and what they read elsewhere: rust-jobs.test.ts finds what the sources name.
readonly READS='^(crates|vendor|\.cargo|packages/contracts|scripts/port|scripts/dev|\.github/actions/setup)/|^Cargo\.|^package\.json$|^\.github/workflows/rust\.yml$|^scripts/ci/(rust-[a-z]+|ubuntu-apt)\.sh$|^scripts/ci/core-kind\.ts$|^packages/core/(shims|vendor/scrcpy|src/server-update|src/providers/shipped)/|^packages/core/src/(core\.ts|builtin-skills\.ts|plugins/recommended\.json|announcements/version-note\.json)$|^packages/ui/src/lib/(keybindings\.ts|preview-picker\.js|question-text\.cases\.json)$|^apps/shell/src-tauri/(icons[a-z-]*/|tauri\.conf\.json$)|^apps/android-server/termux/|^examples/view-kit/'

case ${GITHUB_EVENT_NAME:-} in
  # The checkout is the merge onto today's main. The base that the event names may be older: the changes of others.
  pull_request) base=HEAD^1 ;;
  merge_group) base=$BASE_SHA ;;
  *) base= ;;
esac

core=true systems=true
if [ -n "$base" ]; then
  files=$(git diff --no-renames --name-only "$base" HEAD)
  if ! grep -qE "$READS" <<< "$files"; then
    core=false systems=false
  elif [ "$GITHUB_EVENT_NAME" = merge_group ]; then
    systems=false
  fi
fi
printf 'core=%s\nsystems=%s\n' "$core" "$systems"
