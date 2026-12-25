# For the programs that look after Codex's shared server, and for which release it is of.
# Told before this: root (empty but in tests), uid and home of the account's user, and version,
# the release the app goes with.
#
# Below $releases every release has a folder by its name: the one in use, where `current` leads
# to; $version, which waits there while somebody still needs an earlier one; and the one that was
# in use before, to go back to until its successor has got through a turn. That one's name is in
# the file `previous`, which is as old as the change.
unit=cm-codex.service
releases=$root/usr/local/lib/cm/codex
socket=$root$home/.codex/app-server-control/app-server-control.sock
# When somebody was last told that it listens.
told=$root/run/cm-codex.told
# The release that did not start here, which is not tried again before Linux starts anew.
refused=$root/run/cm-codex.refused

# Where clients look for Codex.
place() {
    readlink -f "$socket" 2>/dev/null
}

# The inode of the socket somebody listens on there; nothing without one. The kernel's list
# tells, and the server hears nothing of the question.
listener() {
    at=$(place) || return 0
    awk -v at="$at" '$4 == "00010000" && $8 == at { print $7; exit }' "$root/proc/net/unix"
}

# Whether somebody was told so lately that it listens that they may still be about to join.
was_told_lately() {
    [ $(($(date +%s) - $(date -r "$told" +%s 2>/dev/null || echo 0))) -lt 30 ]
}

# What it says itself (`codex-busy`), asked as the account's user.
ask() {
    setpriv --reuid="$uid" --regid="$(id -g "$uid")" --init-groups \
        env -i HOME="$root$home" PATH=/usr/bin:/bin "$root/usr/local/libexec/cm/codex-busy" \
        "$socket" "$@" </dev/null
}

is_idle() {
    [ "$(ask)" = idle ]
}

# The release in use, if it is whole.
in_use() {
    [ ! -x "$releases/current/bin/codex" ] || readlink "$releases/current"
}

# The one there is to go back to; nothing without one.
previous() {
    before=$(cat "$releases/previous" 2>/dev/null)
    [ -z "$before" ] || [ "$before" = "$(in_use)" ] || [ ! -x "$releases/$before/bin/codex" ] ||
        echo "$before"
}

# Has release $1 in use from now on. A power cut leaves either that one or the other.
use() {
    ln -sfn "$1" "$releases/.current" && mv -T "$releases/.current" "$releases/current" &&
        sync -f "$releases"
}

# Goes back to the release before the one in use, which does not start here, and says its name.
# False without one.
go_back() {
    before=$(previous)
    [ -n "$before" ] || return 1
    in_use >"$refused"
    use "$before" && rm -f "$releases/previous" && echo "$before"
}
