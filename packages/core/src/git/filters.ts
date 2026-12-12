/**
 * `-c` settings that empty every filter driver `keys` (`git config --null
 * --name-only --list`, split) names, so the next command runs none of the
 * repository's `filter.<driver>.clean`, `.smudge` or `.process` commands.
 */
export function noFilterConfig(keys: readonly string[]): string[] {
  const drivers = new Set(keys.flatMap(key => /^(filter\..+)\.(?:process|smudge|clean|required)$/is.exec(key)?.[1] ?? []));
  return [...drivers].flatMap(driver => ['-c', `${driver}.process=`, '-c', `${driver}.smudge=`, '-c', `${driver}.clean=`, '-c', `${driver}.required=false`]);
}
