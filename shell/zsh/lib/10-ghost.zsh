# ---------------------------------------------------------------------
# UI and Color Formatting Helpers
# ---------------------------------------------------------------------
ai_reversibility_color() {
  case "$1" in
    Full)         echo "fg=46"  ;;
    Mostly)       echo "fg=39"  ;;
    Partial)      echo "fg=226" ;;
    Hard)         echo "fg=202" ;;
    Irreversible) echo "fg=196" ;;
    *)            echo "fg=8"   ;;
  esac
}

# Ghost text injection engine (called by the Zsh line redraw hook)
ai_ghost() {
  region_highlight=("${(@)region_highlight:#*ghost_highlight*}")

  if [[ "$AI_LOADING" == "·" ]]; then
    POSTDISPLAY="  ·"
    local start=$#BUFFER
    local end=$(( start + ${#POSTDISPLAY} ))
    local -a pulse_colors=(240 241 242 241 240)
    region_highlight+=("$start $end fg=${pulse_colors[AI_PULSE_LEVEL + 1]} # ghost_highlight")
    return
  fi

  if [[ -n "$AI_LOADING" ]]; then
    POSTDISPLAY="  # $AI_LOADING"
    local start=$#BUFFER
    local end=$(( start + ${#POSTDISPLAY} ))
    region_highlight+=("$start $end fg=242,italic # ghost_highlight")
    return
  fi

  if [[ -n "$AI_LAST_SUGGESTION" ]]; then
    if (( AI_EMPTY_BUFFER_ONLY )) && [[ -n "$BUFFER" ]]; then
      AI_LAST_SUGGESTION=""
      AI_LAST_REVERSIBILITY=""
      AI_LAST_DESCRIPTION=""
      AI_BUFFER_OWNER=""
      AI_EMPTY_BUFFER_ONLY=0
      POSTDISPLAY=""
      return
    fi
    if [[ "$BUFFER" != "$AI_BUFFER_OWNER" && "$AI_LAST_SUGGESTION" != "$BUFFER"* ]]; then
      AI_LAST_SUGGESTION=""
      AI_LAST_REVERSIBILITY=""
      AI_LAST_DESCRIPTION=""
      AI_EMPTY_BUFFER_ONLY=0
      POSTDISPLAY=""
      return
    fi
  fi

  if [[ -n "$AI_LAST_SUGGESTION" ]]; then
    local display_text="" desc_text="" desc_separator="  # "
    if [[ "$AI_LAST_SUGGESTION" == "$BUFFER"* ]]; then
      display_text="${AI_LAST_SUGGESTION#$BUFFER}"
    else
      display_text=" -> $AI_LAST_SUGGESTION"
    fi
    [[ "$AI_LAST_SUGGESTION" == *$'\n'* ]] && desc_separator=$'\n  # '
    [[ -n "$AI_LAST_DESCRIPTION" ]] && desc_text="${desc_separator}${AI_LAST_DESCRIPTION}"
    if [[ -n "$display_text" ]]; then
      POSTDISPLAY="${display_text}${desc_text}"
      local start=$#BUFFER
      local cmd_end=$(( start + ${#display_text} ))
      local desc_end=$(( cmd_end + ${#desc_text} ))
      local desc_color="$(ai_reversibility_color "$AI_LAST_REVERSIBILITY")"
      region_highlight+=("$start $cmd_end fg=242 # ghost_highlight")
      region_highlight+=("$cmd_end $desc_end $desc_color # ghost_highlight")
    else
      POSTDISPLAY=""
    fi
  else
    POSTDISPLAY=""
  fi
}

# Zsh Line Editor (ZLE) asynchronous display bridge
_ai_redisplay_ghost() {
  ai_ghost
  zle -R
}
