# Prevent duplicate loading when ~/.zshrc is re-sourced
(( ${+_SMART_TERMINAL_LOADED} )) && return 0

# Load low-level Zsh I/O module
zmodload zsh/system || return 1
zmodload zsh/datetime || return 1
zmodload zsh/parameter || return 1
zmodload zsh/zselect 2>/dev/null

# Resolve directory of this entrypoint file (symlink-safe, zero forks)
_ai_plugin_dir="${0:A:h}"

for _ai_module_file in "$_ai_plugin_dir"/lib/*.zsh(N); do
  source "$_ai_module_file" || {
    unset _ai_plugin_dir _ai_module_file
    return 1
  }
done
unset _ai_plugin_dir _ai_module_file

typeset -gi _SMART_TERMINAL_LOADED=1

# ---------------------------------------------------------------------
# Widget Registrations, Hooks, and Keybindings
# ---------------------------------------------------------------------
zle -N _ai_redisplay_ghost
zle -N _ai_auto_fetch_widget
zle -N _ai_line_init
zle -N _ai_line_finish
zle -N ai_fetch_suggestion
zle -N ai_accept_suggestion
zle -N ai_accept_or_forward
zle -N ai_clear_suggestion
zle -N ai_toggle_autosuggest
zle -N ai_ghost
zle -N ai_tick_handler
zle -N ai_fetch_handler
zle -N ai_debounce_handler

autoload -Uz add-zle-hook-widget add-zsh-hook
add-zle-hook-widget line-pre-redraw ai_ghost
add-zle-hook-widget line-pre-redraw _ai_autosuggest_hook
add-zle-hook-widget zle-line-init _ai_line_init
add-zle-hook-widget zle-line-finish _ai_line_finish

bindkey '^G' ai_fetch_suggestion  # Ctrl + G to request suggestions
bindkey '^F' ai_accept_suggestion # Ctrl + F to accept suggestions
bindkey '^B' ai_clear_suggestion  # Ctrl + B to dismiss suggestions
bindkey '^[a' ai_toggle_autosuggest # Alt + A to toggle auto-suggest ON/OFF
bindkey $'\e[C' ai_accept_or_forward
bindkey $'\eOC' ai_accept_or_forward
bindkey -M viins $'\e[C' ai_accept_or_forward
bindkey -M viins $'\eOC' ai_accept_or_forward

add-zsh-hook precmd _snapshot_err
add-zsh-hook precmd _ai_receive_investigator_suggestion
add-zsh-hook zshexit _ai_zshexit
