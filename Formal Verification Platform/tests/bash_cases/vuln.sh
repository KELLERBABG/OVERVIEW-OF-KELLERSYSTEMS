#!/usr/bin/env bash
# vuln.sh

vuln_injection() {
    local arg="$1"
    eval "echo $arg"
}

vuln_unquoted() {
    local src="$1"
    local dst="$2"
    cp $src $dst
}

vuln_unchecked() {
    curl -s "$1"
    rm -f "$2"
}
