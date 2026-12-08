# ---------------------------------------------------------------------
# Explicit Trailing '?' Trigger & On/Off Controls (Zero Predictive Math)
# ---------------------------------------------------------------------
ai_stop_debounce() {
  if [[ -n "$AI_DEBOUNCE_FD" ]]; then
    local fd=$AI_DEBOUNCE_FD
    AI_DEBOUNCE_FD=""
    zle -F $fd 2>/dev/null
    exec {fd}<&- 2>/dev/null
  fi
}

_ai_should_autotrigger() {
  emulate -L zsh
  local buf="$1"
  (( AI_AUTO_SUGGEST )) || return 1

  local trimmed="${buf#"${buf%%[![:space:]]*}"}"
  trimmed="${trimmed%"${trimmed##*[![:space:]]}"}"
  [[ -z "$trimmed" || "$trimmed" == "#"* ]] && return 1
  [[ "$trimmed" == *"?" ]] || return 1

  local -i has_space_before_q=0 is_explicit=0
  [[ "$trimmed" == *[[:space:]]"?" ]] && has_space_before_q=1
  if [[ -n "$AI_QUERY_PREFIX" && "$trimmed" == "${AI_QUERY_PREFIX}"* ]]; then
    is_explicit=1
  fi

  local body="${trimmed%\?}"
  body="${body%"${body##*[![:space:]]}"}"
  if (( is_explicit )); then
    body="${body#${AI_QUERY_PREFIX}}"
    body="${body#"${body%%[![:space:]]*}"}"
  fi
  [[ -z "$body" || "$body" == *"?" ]] && return 1

  local -a words=(${=body})
  local -i word_count=${#words}
  local first_word="${words[1]}"
  local last_word="${words[-1]}"

  if (( is_explicit || has_space_before_q )); then
    (( word_count >= 1 )) && return 0
    return 1
  fi

  (( word_count < 2 )) && return 1
  [[ "$last_word" == */* || "$last_word" == *"://"* ]] && return 1

  # A two-token file command with an attached '?' is most likely a shell glob.
  if (( word_count == 2 )); then
    case "$first_word" in
      ls|rm|cp|mv|cat|touch|mkdir|rmdir|stat|file|head|tail|less|more|open)
        return 1 ;;
    esac
  fi

  return 0
}

_ai_auto_fetch_widget() {
  [[ -n "$AI_FETCH_FD" || -n "$AI_LAST_SUGGESTION" ]] && return
  [[ "$BUFFER" == "$AI_LAST_AUTO_BUFFER" ]] && return
  _ai_should_autotrigger "$BUFFER" || return

  AI_LAST_AUTO_BUFFER="$BUFFER"
  ai_fetch_suggestion auto
}

ai_debounce_handler() {
  local fd=$1 chunk
  sysread -i $fd chunk 2>/dev/null
  ai_stop_debounce
  zle _ai_auto_fetch_widget
}

ai_schedule_debounce() {
  ai_stop_debounce
  exec {AI_DEBOUNCE_FD}< <(
    if (( $+builtins[zselect] )); then
      zselect -t 15
    else
      LC_NUMERIC=C command sleep 0.15
    fi
    print fire
  )
  zle -F $AI_DEBOUNCE_FD ai_debounce_handler
}

_ai_autosuggest_hook() {
  [[ "$BUFFER" == "$AI_LAST_EVAL_BUFFER" ]] && return
  AI_LAST_EVAL_BUFFER="$BUFFER"

  case "$LASTWIDGET" in
    *history*|*search*|up-line*|down-line*)
      ai_stop_debounce
      AI_LAST_AUTO_BUFFER="$BUFFER"
      return ;;
  esac

  if [[ -n "$AI_FETCH_FD" ]] && (( AI_FETCH_IS_AUTO )) && [[ "$BUFFER" != "$AI_BUFFER_OWNER" ]]; then
    _ai_abort_inflight_fetch
    ai_ghost
  fi

  if [[ "$BUFFER" != *"?" ]]; then
    AI_LAST_AUTO_BUFFER=""
    ai_stop_debounce
    return
  fi

  [[ -n "$AI_FETCH_FD" || -n "$AI_LAST_SUGGESTION" ]] && return
  [[ "$BUFFER" == "$AI_LAST_AUTO_BUFFER" ]] && return

  if _ai_should_autotrigger "$BUFFER"; then
    ai_schedule_debounce
  else
    ai_stop_debounce
  fi
}

ai_toggle_autosuggest() {
  if (( AI_AUTO_SUGGEST )); then
    _ai_set_autosuggest_state 0
    zle -M "smart-terminal: '?' auto-trigger OFF (Ctrl+G still active)"
  else
    _ai_set_autosuggest_state 1
    zle -M "smart-terminal: '?' auto-trigger ON"
  fi
}

st-auto() {
  case "${1:-toggle}" in
    on|1|true)
      _ai_set_autosuggest_state 1
      print "smart-terminal: '?' auto-trigger ON"
      ;;
    off|0|false)
      _ai_set_autosuggest_state 0
      print "smart-terminal: '?' auto-trigger OFF (Ctrl+G still active)"
      ;;
    status)
      if (( AI_AUTO_SUGGEST )); then
        print "smart-terminal: '?' auto-trigger is ON"
      else
        print "smart-terminal: '?' auto-trigger is OFF"
      fi
      ;;
    toggle|*)
      if (( AI_AUTO_SUGGEST )); then
        st-auto off
      else
        st-auto on
      fi
      ;;
  esac
}

_ai_line_init() {
  ai_stop_debounce
  _ai_abort_inflight_fetch
  AI_LAST_EVAL_BUFFER=""
  AI_LAST_AUTO_BUFFER=""
  if (( ! AI_EMPTY_BUFFER_ONLY )); then
    AI_LAST_SUGGESTION=""
    AI_LAST_DESCRIPTION=""
    AI_LAST_REVERSIBILITY=""
  fi
  _ai_redisplay_ghost
}

_ai_line_finish() {
  ai_stop_debounce
  _ai_abort_inflight_fetch
  AI_LAST_SUGGESTION=""
  AI_LAST_REVERSIBILITY=""
  AI_LAST_DESCRIPTION=""
  AI_BUFFER_OWNER=""
  AI_EMPTY_BUFFER_ONLY=0
  POSTDISPLAY=""
  region_highlight=("${(@)region_highlight:#*ghost_highlight*}")
  zle -R
}
