#!/usr/bin/env bash
# The tests of the Rust core in parts that run at once, each on a runner of its own: `rust-part.sh 1/3`.
# A module of the program tests (crates/cli/tests/it) goes whole to the part with the fewest tests so far, so a new one
# is in some part and no list has to name it.
# shellcheck disable=SC2046,SC2086 # The name of a module holds no space.
set -euo pipefail
part=${1%/*} parts=${1#*/}

# The tests of the crates themselves take as long to build and run as so many of the program's: those of the window
# build a window, which is most of the time of a part.
readonly UNITS=800

# Runs the tests of a program that these words name, or all of them: `tests "<words>" <command>`. In the merge queue, with
# AGAIN, those that failed run once more by their name. A program that died named none, and an example of the
# documentation has a name that cargo does not take back: nothing runs again then. One that starts itself for a test says
# its failure twice, and can die after it: cargo says how a program ended when it is not as one with a failed test does.
tests() {
  local words=$1 log named
  shift
  log=$(mktemp)
  "$@" -- $words 2>&1 | tee "$log" && return
  [ -n "${AGAIN:-}" ] || return 1
  named=$(sed $'s/\e\\[[0-9;]*m//g; s/\r$//' "$log" | awk '
    /^failures:$/ { delete names; count = 0; unnamed = 0; lists = 1; next }
    lists && /^    / { if (NF == 1) names[++count] = $1; else unnamed = 1; next }
    /^test result: FAILED/ { told = 1; for (one = 1; one <= count; one++) print names[one]; died += unnamed; count = 0; lists = 0 }
    /^error: (doc)?test failed, to rerun pass/ { if (!told) died = 1; told = 0; failed = 1 }
    /^  process didn.t exit successfully/ { died = 1 }
    END { exit died || !failed }' | sort -u) || return 1
  echo "::warning title=Failed once, run again::"$named
  "$@" -- --exact $named
}

it=(cargo test --locked --quiet --package boite-cli --test it --no-fail-fast)
named=$("${it[@]}" -- --list --format terse | sed -n 's/: test$//p' | sed 's/::.*/::/' | sort | uniq -c)
mine=$(printf '%s units\n%s\n' "$UNITS" "$named" | sort -k1,1nr -k2 | awk -v part="$part" -v parts="$parts" '
  { least = 1
    for (one = 2; one <= parts; one++) if (tests[one] < tests[least]) least = one
    tests[least] += $1
    if (least == part) print $2 }')
echo "Part $part of $parts:" $mine

code=0
if grep -qx units <<< "$mine"; then
  # APART names what a release does not wait for. A program apart draws the pages of the window on Linux, on a screen.
  screen=
  if [ "$(uname)" = Linux ] && [[ " ${APART:-} " != *' boite-app '* ]]; then
    cargo build --locked --quiet --package boite-page --features webkit || code=1
    screen='xvfb-run -a dbus-run-session'
  fi
  tests '' $screen cargo test --locked --quiet --workspace $(printf -- '--exclude %s ' boite-cli ${APART:-}) --no-fail-fast || code=1
  tests '' cargo test --locked --quiet --package boite-cli --bins --no-fail-fast || code=1
fi
modules=$(grep -vx units <<< "$mine" || true)
# With no name after it, this would run them all.
[ -z "$modules" ] || tests "$modules" "${it[@]}" || code=1
exit $code
