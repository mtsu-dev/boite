/**
 * The host holds one lock across all its Boite cores while osd admits and
 * runs the job. A project configured for host execution also goes through
 * agent exec, so require a thread before asking for a job. The admitted
 * job also locks the shared read-only agent directory. That lock outlives
 * the host relay if the requesting core exits while osd still runs the job.
 */
export const ADMIT = `[ -n "$BOITEOS_THREAD" ] || exit 70
exec /usr/bin/os job run --no-share --ram 4G --wait -- /usr/bin/flock -n -E 73 -o /usr/lib/boiteos/agents /usr/bin/timeout -k 15s 30m /bin/bash -c "$1" build "$2"`;

/**
 * Only the admitted job sees the repository. Read the object we checked,
 * never the moving branch or its worktree. A dirty checkout cannot contribute
 * untracked files, build output or local edits. No tests, installs or fetches.
 */
export const CARGO_BUILD = `set -eu -o pipefail
umask 077
export PATH=/usr/bin:/bin LC_ALL=C GIT_NO_REPLACE_OBJECTS=1 GIT_NO_LAZY_FETCH=1 GIT_TERMINAL_PROMPT=0
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
[ -e .git ] && [ "$(git rev-parse --verify 'HEAD^{commit}')" = "$1" ] || exit 71
# Limit the linker and build scripts too. Stay within osd's CPU set.
cpus=$(awk '/^Cpus_allowed_list:/ {
  split($2, ranges, ","); split(ranges[1], cpu, "-")
  print cpu[1] (cpu[2] > cpu[1] ? "-" (cpu[1]+1) : "")
}' /proc/self/status) || exit 75
taskset -pc "$cpus" "$$" >/dev/null || exit 75
df -Pk /var/tmp | awk 'NR == 2 && $4 >= 16777216 { ok=1 } END { exit !ok }' || exit 72
work=$(mktemp -d /var/tmp/boite-build.XXXXXXXX) || exit 72
trap 'rm -rf -- "$work"' EXIT
ulimit -f 4194304
tree=$1
if ! git cat-file -e "$tree:Cargo.toml" 2>/dev/null; then
  # A single immediate child may own the Cargo project. Select by object,
  # never by a folder from the caller or an uncommitted manifest.
  dir=$(git ls-tree -r --name-only "$tree" | awk -F/ '
    NF == 2 && $2 == "Cargo.toml" { dir=$1; n++ }
    END { if (n != 1 || dir !~ /^[A-Za-z0-9_.-]+$/) exit 1; print dir }
  ') || exit 76
  tree=$(git rev-parse --verify "$tree:$dir") || exit 76
fi
git ls-tree -r "$tree" | awk '/^(120000|160000) / { exit 1 }' || exit 74
# git archive can silently drop sources marked export-ignore. Use a fresh
# index and disable checkout conversions, including project filters.
objects=$(git rev-parse --path-format=absolute --git-path objects)
git init -q --bare --template= --object-format="$(git rev-parse --show-object-format)" "$work/repo"
mkdir -p "$work/repo/info" "$work/src"
echo '* -text -crlf -ident -filter !working-tree-encoding' > "$work/repo/info/attributes"
GIT_OBJECT_DIRECTORY="$objects" git --git-dir="$work/repo" --work-tree="$work/src" read-tree -mu "$tree" || exit 74
cd "$work/src"
[ -f Cargo.toml ] && [ -f Cargo.lock ] || exit 76
nice -n 10 env -i PATH="$PATH" HOME="$HOME" RUSTC_WRAPPER= CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 \
  cargo build --locked --offline --jobs 2 --target-dir "$work/target"`;

/** The service supplies the socket or the agent shims. No non-BoiteOS fallback. */
export function linuxLinkedBuild(revision: string, env: NodeJS.ProcessEnv = process.env) {
  const { BOITEOS_AGENTS_SOCKET, BOITEOS_THREAD, PATH } = env;
  if (env.BOITE_HOST_AGENTS === '0' || BOITEOS_THREAD || !(BOITEOS_AGENTS_SOCKET || PATH?.split(':').includes('/usr/lib/boiteos/agents/bin'))) return null;
  return {
    command: '/usr/bin/flock',
    args: ['-n', '-E', '73', '/run/boiteos', '/usr/bin/os', 'agent', 'exec', '--', '/bin/sh', '-c', ADMIT, 'admit', CARGO_BUILD, revision],
    env: { BOITEOS_AGENTS_SOCKET, PATH: '/usr/bin:/bin' },
  };
}
