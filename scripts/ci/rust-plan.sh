#!/usr/bin/env bash
# What of rust.yml runs: `core` the checks and the tests on Linux, `systems` those on Windows and macOS too. A pull
# request that changes the core runs all of it, and one that changes the TypeScript core runs Linux, where its server
# becomes this one. The merge queue runs Linux on top of main: each head it takes has passed the others, which are three
# times as long. A run by hand and the workflows that call it run everything.
set -euo pipefail

# What the core and its tests are built from, and what they read elsewhere: rust-jobs.test.ts finds what the sources name.
readonly READS='^\.gitattributes$|^(crates|vendor|\.cargo|packages/contracts|scripts/port|scripts/dev|\.github/actions/setup)/|^Cargo\.|^(packages/core/)?package\.json$|^\.github/workflows/rust\.yml$|^scripts/ci/(rust-[a-z]+|ubuntu-apt)\.sh$|^scripts/ci/core-kind\.ts$|^packages/core/(bin|shims|vendor/scrcpy|src/server-update|src/providers/shipped)/|^packages/core/src/(core\.ts|builtin-skills\.ts|plugins/recommended\.json|announcements/version-note\.json)$|^packages/ui/src/lib/(keybindings\.ts|preview-picker\.js|question-text\.cases\.json|fake-client/device-stream\.ts)$|^apps/shell/src-tauri/(icons[a-z-]*/|tauri\.conf\.json$)|^apps/android-server/termux/|^examples/view-kit/'
# What `build:core:exe`, `scripts/port/update.ts` and the tests of `scripts/dev` are made of besides.
readonly SERVES='^(packages/core|tests/e2e/lib)/|^tests/preload\.ts$|^(bun\.lock|bunfig\.toml)$'

case ${GITHUB_EVENT_NAME:-} in
  # The checkout is the merge onto today's main. The base that the event names may be older: the changes of others. One
  # made for another branch than main can be moved to main later, and no run starts then: it answers for that branch too.
  pull_request) if [ "${GITHUB_BASE_REF:-main}" = main ]; then base=HEAD^1; else base=$(git merge-base origin/main HEAD); fi ;;
  merge_group) base=$BASE_SHA ;;
  *) base= ;;
esac

core=true systems=true
if [ -n "$base" ]; then
  # With -z, or a name with an accent comes between quotes.
  files=$(git diff --no-renames --name-only -z "$base" HEAD | tr '\0' '\n')
  if ! grep -qE "$READS" <<< "$files"; then
    systems=false
    grep -qE "$SERVES" <<< "$files" || core=false
  elif [ "$GITHUB_EVENT_NAME" = merge_group ]; then
    systems=false
  fi
fi
printf 'core=%s\nsystems=%s\n' "$core" "$systems"
