# ---------------------------------------------------------------------
# Session Error Stream Capture & Self-Healing Terminal Stderr Tee
# ---------------------------------------------------------------------
export ERR_STREAM="/tmp/err_stream_$$.log"
export ERR_LAST="/tmp/last_err_$$.log"
touch "$ERR_STREAM" "$ERR_LAST"

typeset -g  _AI_ORIG_STDERR=""
typeset -gi _AI_ERR_TEE_PID=0

_ai_setup_stderr_tee() {
  [[ -o interactive ]] || return 0

  if [[ -z "$_AI_ORIG_STDERR" ]]; then
    exec {_AI_ORIG_STDERR}>&2 || return 0
  fi

  if (( _AI_ERR_TEE_PID > 0 )) && kill -0 $_AI_ERR_TEE_PID 2>/dev/null; then
    return 0
  fi

  exec 2>&$_AI_ORIG_STDERR

  local tee_pipe="$AI_HANDOFF_DIR/stderr-${$}-${RANDOM}.fifo"
  if ! command mkfifo -m 600 "$tee_pipe"; then
    print -u2 "smart-terminal: unable to create stderr capture pipe"
    return 1
  fi

  setopt localoptions nomonitor
  (
    trap '' INT QUIT TSTP HUP
    exec tee -a "$ERR_STREAM" < "$tee_pipe" >&$_AI_ORIG_STDERR
  ) &
  _AI_ERR_TEE_PID=$!
  disown %% 2>/dev/null

  if ! exec 2>"$tee_pipe"; then
    exec 2>&$_AI_ORIG_STDERR
    kill -TERM $_AI_ERR_TEE_PID 2>/dev/null
    _AI_ERR_TEE_PID=0
    rm -f "$tee_pipe"
    print -u2 "smart-terminal: unable to attach stderr capture"
    return 1
  fi
  rm -f "$tee_pipe"
}

_ai_setup_stderr_tee

_snapshot_err() {
  if (( _AI_ERR_TEE_PID <= 0 )) || ! kill -0 $_AI_ERR_TEE_PID 2>/dev/null; then
    _AI_ERR_TEE_PID=0
    _ai_setup_stderr_tee || return 1
  fi

  if [[ -s "$ERR_STREAM" ]]; then
    if (( $+builtins[zselect] )); then
      zselect -t 3
    else
      command sleep 0.03
    fi
    command cp "$ERR_STREAM" "$ERR_LAST" 2>/dev/null
    : > "$ERR_STREAM"
  elif [[ -f "$ERR_LAST" ]]; then
    : > "$ERR_LAST"
  fi
}

_ai_zshexit() {
  (( $+functions[ai_stop_debounce] )) && ai_stop_debounce
  (( $+functions[_ai_abort_inflight_fetch] )) && _ai_abort_inflight_fetch

  if [[ -n "$_AI_ORIG_STDERR" ]]; then
    exec 2>&$_AI_ORIG_STDERR 2>/dev/null
    exec {_AI_ORIG_STDERR}>&- 2>/dev/null
    _AI_ORIG_STDERR=""
  fi
  if (( _AI_ERR_TEE_PID > 0 )); then
    kill -TERM $_AI_ERR_TEE_PID 2>/dev/null
    _AI_ERR_TEE_PID=0
  fi

  rm -f "$ERR_STREAM" "$ERR_LAST" "$AI_HANDOFF_DIR/investigator-command"
  rmdir "$AI_HANDOFF_DIR" 2>/dev/null
}
