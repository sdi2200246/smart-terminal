# ---------------------------------------------------------------------
# Loading Ticker Animation ("thinking . . .") & Stream Handlers
# ---------------------------------------------------------------------
ai_stop_ticker() {
  if [[ -n "$AI_TICK_FD" ]]; then
    local fd=$AI_TICK_FD
    AI_TICK_FD=""
    zle -F $fd 2>/dev/null
    exec {fd}<&- 2>/dev/null
  fi
}

ai_tick_handler() {
  local fd=$1 chunk i dots
  if ! sysread -i $fd chunk 2>/dev/null; then
    ai_stop_ticker
    return
  fi

  if (( AI_FETCH_IS_AUTO )); then
    AI_PULSE_LEVEL=$(( (AI_PULSE_LEVEL + 1) % 5 ))
  else
    dots=""
    for ((i=0; i< AI_DOTS % 4; i++)); do dots+=" ."; done
    AI_LOADING="thinking${dots}"
  fi
  AI_DOTS=$(( AI_DOTS + 1 ))

  zle _ai_redisplay_ghost
}

ai_start_ticker() {
  local interval=0.3
  ai_stop_ticker
  AI_DOTS=1
  if (( AI_FETCH_IS_AUTO )); then
    AI_PULSE_LEVEL=0
    AI_LOADING="·"
    interval=0.45
  else
    AI_LOADING="thinking"
  fi
  exec {AI_TICK_FD}< <(while sleep $interval; do print tick; done)
  zle -F $AI_TICK_FD ai_tick_handler
}

_ai_abort_inflight_fetch() {
  if (( AI_FETCH_PID > 0 )); then
    kill -TERM $AI_FETCH_PID 2>/dev/null
    AI_FETCH_PID=0
  fi
  if [[ -n "$AI_FETCH_FD" ]]; then
    local fd=$AI_FETCH_FD
    AI_FETCH_FD=""
    zle -F $fd 2>/dev/null
    exec {fd}<&- 2>/dev/null
  fi
  ai_stop_ticker
  AI_FETCH_BUFFER=""
  AI_FETCH_LINES=()
  AI_LOADING=""
  AI_FETCH_IS_AUTO=0
}

_ai_cleanup_fetch() {
  local fd=$1
  local protocol
  local -i fetch_was_auto=$AI_FETCH_IS_AUTO
  zle -F $fd 2>/dev/null
  exec {fd}<&- 2>/dev/null
  AI_FETCH_FD=""
  AI_FETCH_PID=0

  [[ -n "$AI_FETCH_BUFFER" ]] && AI_FETCH_LINES+=("$AI_FETCH_BUFFER")
  AI_FETCH_BUFFER=""

  if (( ${#AI_FETCH_LINES} >= 3 )); then
    protocol="${AI_FETCH_LINES[1]}"
    if [[ "$protocol" != "SMART_TERMINAL_NEXT_CMD_V1" ]]; then
      AI_LAST_SUGGESTION=""
      AI_LAST_DESCRIPTION=""
      AI_LAST_REVERSIBILITY=""
      POSTDISPLAY=""
      zle -M "smart-terminal: outdated next-cmd output; rebuild/reinstall the current binary"
    else
      AI_LAST_DESCRIPTION="${AI_FETCH_LINES[2]}"
      AI_LAST_REVERSIBILITY="${AI_FETCH_LINES[3]}"
      AI_LAST_SUGGESTION="${(F)AI_FETCH_LINES[4,-1]}"
      if (( fetch_was_auto )) \
         && [[ "$AI_LAST_EVAL_BUFFER" != "$AI_BUFFER_OWNER" ]] \
         && [[ "$AI_LAST_SUGGESTION" != "$AI_LAST_EVAL_BUFFER"* ]]; then
        AI_LAST_SUGGESTION=""
        AI_LAST_DESCRIPTION=""
        AI_LAST_REVERSIBILITY=""
        AI_BUFFER_OWNER=""
      fi
    fi
  fi
  AI_FETCH_LINES=()
  AI_FETCH_IS_AUTO=0
  ai_stop_ticker
  AI_LOADING=""

  zle _ai_redisplay_ghost
}

ai_fetch_handler() {
  local fd=$1 event=$2 chunk

  if ! sysread -i $fd chunk 2>/dev/null; then
    _ai_cleanup_fetch $fd
    return
  fi

  AI_FETCH_BUFFER+="$chunk"
  while [[ "$AI_FETCH_BUFFER" == *$'\n'* ]]; do
    AI_FETCH_LINES+=("${AI_FETCH_BUFFER%%$'\n'*}")
    AI_FETCH_BUFFER="${AI_FETCH_BUFFER#*$'\n'}"
  done
}
