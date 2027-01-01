#!/usr/bin/env bash
# Keeps what macOS wrote of the programs that died since the checkout of this job.
# Usage: bash scripts/ci/mac-crash-logs.sh <folder>
# ci.yml runs it when a Mac part of the Core tests failed (docs/internals/ci.md#a-program-killed-on-a-mac).
# system.log: when the Chromes that had started ended, whatever the reason, and what the kernel and
# the code signature daemon refused or killed.
# reports/: the crash reports. A SIGKILL that another program sent leaves neither a report nor a name.
set -u
out=$1
mkdir -p "$out/reports"

since=$(date -r .git/HEAD '+%Y-%m-%d %H:%M:%S')
said='eventType == logEvent AND (
  (process == "kernel" AND (eventMessage CONTAINS "CODE SIGNING" OR eventMessage CONTAINS "AMFI: " OR eventMessage CONTAINS[c] "memorystatus" OR eventMessage CONTAINS[c] "jetsam")
    AND NOT eventMessage CONTAINS "[non-fatal]" AND NOT eventMessage CONTAINS "dirty-tracking" AND NOT eventMessage CONTAINS "opted in to")
  OR (process == "amfid" AND subsystem != "com.apple.xpc")
  OR (process == "runningboardd" AND eventMessage CONTAINS "Chrome" AND eventMessage CONTAINS "termination reported"))'
# macOS has no timeout command.
perl -e 'alarm shift; exec @ARGV' 90 log show --start "$since" --style compact --predicate "$said" | head -c 8000000 > "$out/system.log"

# A report was still being written 39 seconds after the death on an Intel runner (2027-01-01).
# ReportCrash stays once it is done: it only tells that something crashed.
SECONDS=0
while pgrep -x ReportCrash > /dev/null && [ "$SECONDS" -lt 60 ]; do sleep 5; done
# Those of the system belong to root.
sudo -n find "$HOME/Library/Logs/DiagnosticReports" /Library/Logs/DiagnosticReports -type f -newer .git/HEAD -size -4096k | head -n 50 |
  while IFS= read -r report; do sudo -n cp "$report" "$out/reports/"; done
sudo -n chown -R "$(id -u)" "$out"
echo "since $since:"
find "$out" -type f -exec ls -l {} +
