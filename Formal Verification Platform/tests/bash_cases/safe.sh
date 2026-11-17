#!/usr/bin/env bash
# safe.sh

safe_exec() {
    local arg="$1"
    printf '%s\n' "$arg"
}

safe_vars() {
    local src="$1"
    local dst="$2"
    cp "$src" "$dst" || return 1
}

safe_exit() {
    mkdir -p "$1" || return 1
    if ! cp "$2" "$3"; then
        return 1
    fi
}
