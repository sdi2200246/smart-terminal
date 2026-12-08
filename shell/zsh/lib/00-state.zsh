# ---------------------------------------------------------------------
# Global State Variables & Handoff Directory Setup
# ---------------------------------------------------------------------
typeset -g  AI_LAST_SUGGESTION=""
typeset -g  AI_LAST_REVERSIBILITY=""
typeset -g  AI_LAST_DESCRIPTION=""
typeset -g  AI_BUFFER_OWNER=""
typeset -gi AI_EMPTY_BUFFER_ONLY=0
typeset -g  AI_LOADING=""
typeset -gi AI_DOTS=0
typeset -gi AI_PULSE_LEVEL=0
typeset -g  AI_FETCH_FD=""
typeset -gi AI_FETCH_PID=0
typeset -g  AI_FETCH_BUFFER=""
typeset -ga AI_FETCH_LINES=()
typeset -g  AI_TICK_FD=""

# Explicit '?' Auto-Trigger State
typeset -gi AI_AUTO_SUGGEST=${SMART_TERMINAL_AUTO:-1}
typeset -g  AI_QUERY_PREFIX="${AI_QUERY_PREFIX:-;}"
typeset -g  AI_DEBOUNCE_FD=""
typeset -g  AI_LAST_EVAL_BUFFER=""
typeset -g  AI_LAST_AUTO_BUFFER=""
typeset -gi AI_FETCH_IS_AUTO=0

if [[ -z "$AI_HANDOFF_DIR" || ! -d "$AI_HANDOFF_DIR" || "$SMART_TERMINAL_SUGGESTION_DIR" != "$AI_HANDOFF_DIR" ]]; then
  AI_HANDOFF_DIR="$(mktemp -d "${TMPDIR:-/tmp}/smart-terminal-${UID}-XXXXXXXXXX")" || {
    print -u2 "smart-terminal: unable to create a private suggestion handoff directory"
    return 1
  }
  export SMART_TERMINAL_SUGGESTION_DIR="$AI_HANDOFF_DIR"
fi
