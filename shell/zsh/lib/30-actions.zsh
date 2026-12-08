# ---------------------------------------------------------------------
# Primary Interactive Actions & Handoff Receiver
# ---------------------------------------------------------------------
ai_fetch_suggestion() {
  if [[ -n "$AI_FETCH_FD" ]]; then
    [[ "$1" == "auto" ]] && return
    _ai_abort_inflight_fetch
  fi
  (( AI_FETCH_PID > 0 )) && _ai_abort_inflight_fetch
  (( $+functions[ai_stop_debounce] )) && ai_stop_debounce

  if [[ "$1" == "auto" ]]; then
    AI_FETCH_IS_AUTO=1
  else
    AI_FETCH_IS_AUTO=0
  fi

  AI_BUFFER_OWNER="$BUFFER"
  AI_LAST_SUGGESTION=""
  AI_LAST_DESCRIPTION=""
  AI_LAST_REVERSIBILITY=""
  AI_EMPTY_BUFFER_ONLY=0
  AI_FETCH_BUFFER=""
  AI_FETCH_LINES=()
  export AI_CONTEXT_HISTORY="$(history -n -20)"

  # Normalize the explicit query before sending it to smart-terminal.
  local fetch_query="$BUFFER"
  fetch_query="${fetch_query#"${fetch_query%%[![:space:]]*}"}"
  if [[ -n "$AI_QUERY_PREFIX" && "$fetch_query" == "${AI_QUERY_PREFIX}"* ]]; then
    fetch_query="${fetch_query#${AI_QUERY_PREFIX}}"
    fetch_query="${fetch_query#"${fetch_query%%[![:space:]]*}"}"
  fi
  fetch_query="${fetch_query%"${fetch_query##*[![:space:]]}"}"
  if [[ "$fetch_query" == *"?" ]]; then
    fetch_query="${fetch_query%\?}"
    fetch_query="${fetch_query%"${fetch_query##*[![:space:]]}"}"
  fi
  if [[ -z "$fetch_query" && "$1" == "auto" ]]; then
    AI_FETCH_IS_AUTO=0
    AI_LOADING=""
    return
  fi

  # A FIFO lets this fetch run as a tracked child without replacing a user's coprocess.
  local fetch_pipe="$AI_HANDOFF_DIR/next-cmd-${$}-${RANDOM}.fifo"
  if ! command mkfifo -m 600 "$fetch_pipe"; then
    AI_FETCH_IS_AUTO=0
    print -u2 "smart-terminal: unable to create the next-cmd response pipe"
    zle -M "smart-terminal: unable to start suggestion request"
    return 1
  fi

  setopt localoptions nomonitor
  ( exec smart-terminal next-cmd "$fetch_query" < /dev/null > "$fetch_pipe" 2>/dev/null ) &
  AI_FETCH_PID=$!
  disown %% 2>/dev/null
  if ! exec {AI_FETCH_FD}<"$fetch_pipe"; then
    kill -TERM $AI_FETCH_PID 2>/dev/null
    AI_FETCH_PID=0
    AI_FETCH_IS_AUTO=0
    rm -f "$fetch_pipe"
    zle -M "smart-terminal: unable to read suggestion response"
    return 1
  fi
  rm -f "$fetch_pipe"
  zle -F $AI_FETCH_FD ai_fetch_handler

  if (( ! AI_FETCH_IS_AUTO )); then
    ai_start_ticker
    _ai_redisplay_ghost
  else
    AI_LOADING="·"
    ai_start_ticker
    _ai_redisplay_ghost
  fi
}

ai_accept_suggestion() {
  if [[ -n "$AI_LAST_SUGGESTION" ]]; then
    if (( AI_EMPTY_BUFFER_ONLY )) && [[ -n "$BUFFER" ]]; then
      ai_clear_suggestion
      return
    fi

    BUFFER="$AI_LAST_SUGGESTION"
    CURSOR=${#BUFFER}
    AI_LAST_AUTO_BUFFER="$BUFFER"
    AI_LAST_EVAL_BUFFER="$BUFFER"
    AI_LAST_SUGGESTION=""
    AI_LAST_REVERSIBILITY=""
    AI_LAST_DESCRIPTION=""
    AI_BUFFER_OWNER=""
    AI_EMPTY_BUFFER_ONLY=0
    POSTDISPLAY=""
    region_highlight=()
    zle redisplay
  fi
}

ai_accept_or_forward() {
  if [[ -n "$AI_LAST_SUGGESTION" ]]; then
    local previous_buffer="$BUFFER"
    ai_accept_suggestion
    [[ "$BUFFER" != "$previous_buffer" ]] && return
  fi

  zle forward-char
}

ai_clear_suggestion() {
  (( $+functions[ai_stop_debounce] )) && ai_stop_debounce

  _ai_abort_inflight_fetch
  AI_LAST_SUGGESTION=""
  AI_LAST_REVERSIBILITY=""
  AI_LAST_DESCRIPTION=""
  AI_BUFFER_OWNER=""
  AI_EMPTY_BUFFER_ONLY=0
  POSTDISPLAY=""
  region_highlight=()
  zle redisplay
}

_ai_receive_investigator_suggestion() {
  [[ -n "$AI_HANDOFF_DIR" ]] || return

  local handoff_file="$AI_HANDOFF_DIR/investigator-command"
  [[ -f "$handoff_file" ]] || return

  local -a suggestion_data
  suggestion_data=("${(@f)$(<"$handoff_file")}")
  rm -f "$handoff_file"

  (( ${#suggestion_data} >= 4 )) || return
  [[ "${suggestion_data[1]}" == "SMART_TERMINAL_NEXT_CMD_V1" ]] || return
  [[ -n "${suggestion_data[2]}" ]] || return
  case "${suggestion_data[3]}" in
    Full|Mostly|Partial|Hard|Irreversible) ;;
    *) return ;;
  esac

  AI_LAST_SUGGESTION="${(F)suggestion_data[4,-1]}"
  [[ -n "$AI_LAST_SUGGESTION" ]] || return
  AI_LAST_DESCRIPTION="${suggestion_data[2]}"
  AI_LAST_REVERSIBILITY="${suggestion_data[3]}"
  AI_BUFFER_OWNER=""
  AI_EMPTY_BUFFER_ONLY=1
}

_ai_set_autosuggest_state() {
  local -i target=$1
  AI_AUTO_SUGGEST=$target
  export SMART_TERMINAL_AUTO=$target
  if (( ! AI_AUTO_SUGGEST )); then
    (( $+functions[ai_stop_debounce] )) && ai_stop_debounce
    if (( AI_FETCH_IS_AUTO )); then
      _ai_abort_inflight_fetch
    fi
  else
    AI_LAST_AUTO_BUFFER=""
  fi
}

# ZLE Hotkey Widget (bound to Alt+A)
ai_toggle_autosuggest() {
  if (( AI_AUTO_SUGGEST )); then
    _ai_set_autosuggest_state 0
    zle -M "smart-terminal: '?' auto-trigger OFF (Ctrl+G still active)"
  else
    _ai_set_autosuggest_state 1
    zle -M "smart-terminal: '?' auto-trigger ON"
  fi
  _ai_redisplay_ghost
}

# CLI Command: st-auto [on|off|toggle|status]
st-auto() {
  case "${1:-toggle}" in
    on|1|enable)
      _ai_set_autosuggest_state 1
      print "smart-terminal: auto-suggest ON"
      ;;
    off|0|disable)
      _ai_set_autosuggest_state 0
      print "smart-terminal: auto-suggest OFF (use Ctrl+G for manual suggestions)"
      ;;
    status)
      if (( AI_AUTO_SUGGEST )); then
        print "smart-terminal: auto-suggest is ON"
      else
        print "smart-terminal: auto-suggest is OFF"
      fi
      ;;
    toggle|*)
      if (( AI_AUTO_SUGGEST )); then
        _ai_set_autosuggest_state 0
        print "smart-terminal: auto-suggest OFF (use Ctrl+G for manual suggestions)"
      else
        _ai_set_autosuggest_state 1
        print "smart-terminal: auto-suggest ON"
      fi
      ;;
  esac
}
