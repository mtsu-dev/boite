# Boite shell integration: marks prompts and commands for the terminal and
# saves each command to the history file as soon as it runs.
if [ -r ~/.bashrc ]; then . ~/.bashrc; fi
if [ -n "${__boite_integration-}" ]; then return 0 2>/dev/null; fi
__boite_integration=1
shopt -s histappend 2>/dev/null
__boite_first=1
__boite_precmd() {
  local code=$?
  if [ -z "$__boite_first" ]; then builtin printf '\e]133;D;%s\a' "$code"; fi
  __boite_first=
  builtin history -a 2>/dev/null
  return $code
}
__boite_postcmd() {
  local code=$?
  builtin printf '\e]633;P;Cwd=%s\a' "$PWD"
  case "$PS1" in *'133;A'*) ;; *) PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]' ;; esac
  case "${PS0-}" in *'133;C'*) ;; *) PS0="${PS0-}"$'\e]133;C\a' ;; esac
  return $code
}
if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
  PROMPT_COMMAND=(__boite_precmd "${PROMPT_COMMAND[@]}" __boite_postcmd)
else
  PROMPT_COMMAND=$'__boite_precmd\n'"${PROMPT_COMMAND-}"$'\n__boite_postcmd'
fi
builtin printf '\e]633;P;HistoryFile=%s\a' "${HISTFILE-$HOME/.bash_history}"
