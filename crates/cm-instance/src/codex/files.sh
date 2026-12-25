# Puts Claude Manager's files for the account's Codex in place, as root: the settings for the
# whole machine, the service and what looks after it. Only what differs is written, so a boot
# with nothing new changes nothing. After these functions, and those of `common.sh`, come one
# `put` for each file and `finish`, all of them in braces: a script that arrives cut short does
# nothing. `codex-settings` has them too.
# root: empty in Linux, a scratch folder in the tests.
# Its last line is `installed <version>`, the release `current` leads to, or `missing`.
# Exit 0; any other is a failure, whose file is the last thing on standard error.
umask 022
export LC_ALL=C
owner=$(id -u)
current="$root/usr/local/lib/cm/codex/current"
temporary=
trap '[ -z "$temporary" ] || rm -f -- "$temporary"' EXIT
trap 'exit 1' HUP INT TERM

fail() {
    echo "cannot write $1" >&2
    exit 1
}

# is_in_place FILE MODE CONTENT [GROUP]: never through a link.
is_in_place() {
    [ -n "$(find "$1" -prune -type f -perm "$2" -user "$owner" ${4:+-group "$4"} 2>/dev/null)" ] &&
        printf '%s' "$3" | cmp -s - "$1"
}

# put PATH MODE CONTENT [GROUP]
put() {
    target="$root$1"
    if [ "$1" = /usr/local/bin/codex ]; then
        # Before the program is there, it would have nothing to start.
        [ -x "$current/bin/codex" ] || return 0
        if is_foreign "$target"; then
            echo "$1 is somebody else's and stays as it is" >&2
            return 0
        fi
    fi
    is_in_place "$target" "$2" "$3" "${4:-}" && return 0
    # `mv` would put it into a folder, or into the one a link leads to.
    if [ -d "$target" ] && [ ! -L "$target" ]; then
        echo "a folder is in the way" >&2
        fail "$1"
    fi
    # What a power cut left of an earlier one goes first.
    unfinished="${target%/*}/.${1##*/}.cm-"
    rm -f -- "$unfinished"??????
    # `cat` says why it cannot write; the shell's own `printf` may not.
    mkdir -p "${target%/*}" &&
        temporary=$(mktemp "${unfinished}XXXXXX") &&
        printf '%s' "$3" | cat >"$temporary" &&
        { [ -z "${4:-}" ] || chgrp "$4" "$temporary"; } &&
        chmod "$2" "$temporary" || fail "$1"
    case "$1" in
    /etc/codex/*)
        # Anybody's settings for the whole machine belong there: `remove.sh` puts these back.
        if is_foreign "$target"; then
            rm -f -- "$target.before-claude-manager" &&
                mv -- "$target" "$target.before-claude-manager" || fail "$1"
            echo "$1 was somebody else's and is now $1.before-claude-manager" >&2
        fi
        ;;
    esac
    [ ! -L "$target" ] || rm -f -- "$target"
    mv -f -- "$temporary" "$target" || fail "$1"
    temporary=
    if [ "$1" = /etc/systemd/system/cm-codex.service ] && ! systemctl daemon-reload; then
        # No longer as wanted, so the next time writes it and tells systemd again.
        chmod 0600 "$target"
        echo "systemd did not read $1" >&2
        exit 1
    fi
}

finish() {
    # Made from what was just put in place.
    maker="$root/usr/local/libexec/cm/codex-settings"
    [ ! -x "$maker" ] || "$maker" >&2 || fail /etc/codex/config.toml
    version=$(readlink "$current") || version=
    if [ -n "$version" ] && [ -x "$current/bin/codex" ] &&
        [ -r "$current/codex-package.json" ]; then
        echo "installed ${version##*/}"
    else
        echo missing
    fi
}
