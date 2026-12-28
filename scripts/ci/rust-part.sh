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

it=(cargo test --locked --quiet --package boite-cli --test it --no-fail-fast --)
named=$("${it[@]}" --list --format terse | sed -n 's/: test$//p' | sed 's/::.*/::/' | sort | uniq -c)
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
  $screen cargo test --locked --quiet --workspace $(printf -- '--exclude %s ' boite-cli ${APART:-}) --no-fail-fast || code=1
  cargo test --locked --quiet --package boite-cli --bins --no-fail-fast || code=1
fi
modules=$(grep -vx units <<< "$mine" || true)
# With no name after it, this would run them all.
[ -z "$modules" ] || "${it[@]}" $modules || code=1
exit $code
