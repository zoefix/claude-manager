# Takes the account's Codex out of Linux, as root. It may run any number of times: what a run
# that was cut off leaves behind, the next one takes.
# Told: root (empty but in tests), uid and home of the account's user, and deletes_records:
# `yes` deletes ~/.codex too, conversations and sign-in, all but worktrees with files in them;
# otherwise nothing in there changes.
# Exit 0: it is gone, or was never there. 3: ~/.codex leads to another folder, and nothing was
# touched. After any but 0 the reason is the last line on standard error; it names no file of
# the person's.
set -eu
export LC_ALL=C
service=$root/etc/systemd/system/cm-codex.service
launcher=$root/usr/local/bin/codex
releases=$root/usr/local/lib/cm/codex

# fail WHY [STATUS]
fail() {
    printf '%s\n' "$1" >&2
    exit "${2:-1}"
}

# There may be no such service, or no systemd.
tell_systemd() {
    systemctl "$@" </dev/null >/dev/null 2>&1 || true
}

# Of the processes given, those that run a program from the folders that go. Its name ends in
# " (deleted)" once the file is gone. In a container the same name is another program.
running() {
    for pid in "$@"; do
        process=$root/proc/$pid
        case "$(readlink "$process/exe" 2>/dev/null)" in
        "$programs"/* | "$copies"/*) ;;
        *) continue ;;
        esac
        [ ! -e "$process/root" ] || [ "$process/root" -ef "$root/" ] || continue
        echo "$pid"
    done
}

# Ends the service and every program that still runs: asked first, forced after three seconds.
end_all() {
    tell_systemd stop cm-codex.service
    tell_systemd reset-failed cm-codex.service
    left=$(running $(cd "$root/proc" 2>/dev/null && echo [0-9]*))
    for signal in TERM KILL; do
        [ -n "$left" ] || return 0
        kill -s "$signal" $left 2>/dev/null || true
        looks=0
        while left=$(running $left) && [ -n "$left" ] && [ "$looks" -lt 15 ]; do
            sleep 0.2
            looks=$((looks + 1))
        done
    done
}

# Settled before anything is touched. What is mounted there is not Codex's.
programs=$(real "${releases%/*}")/codex
copies=$programs
if [ ! -L "$releases" ] && [ -n "$(mounted_at "$programs")" ]; then
    fail "will not delete ${releases#"$root"}: another folder is mounted there"
fi
if [ "$deletes_records" = yes ]; then
    place=
    case $home in /*) place=$(real "$home") ;; esac
    case $place in
    *[!/]*) ;;
    *) fail "will not delete ~/.codex: the account's user has no home folder" ;;
    esac
    if [ -d "$place" ] && [ -z "$(find "$place" -prune -user "$uid" 2>/dev/null)" ]; then
        fail "will not delete ~/.codex: the home folder is not the account's user's"
    fi
    records=$place/.codex
    if [ -L "$records" ] && [ -e "$records" ]; then
        # Without the link, all of it would still be where that leads to.
        fail "will not delete ~/.codex: it is a link to another folder" 3
    fi
    [ -z "$(mounted_at "$records")" ] ||
        fail "will not delete ~/.codex: another folder is mounted there" 3
    # Codex runs its own background server from a copy of itself there.
    copies=$records/packages
fi

end_all

# What starts it goes first and the program last, so that a run that is cut off leaves no
# command without its program.
if [ -e "$service" ] || [ -L "$service" ]; then
    rm -f -- "$service"
    tell_systemd daemon-reload
fi
# The person may have a `codex` of their own there.
is_foreign "$launcher" || rm -f -- "$launcher"
for name in codex-serve codex-service codex-settings codex-renew codex-busy; do
    rm -f -- "$root/usr/local/libexec/cm/$name"
done
rm -f -- "$root/etc/cm/codex-servers.json"
for settings in "$root/etc/codex/config.toml" "$root/etc/codex/requirements.toml"; do
    is_foreign "$settings" && continue
    rm -f -- "$settings"
    # What `files.sh` found there.
    earlier=$settings.before-claude-manager
    if [ -e "$earlier" ] || [ -L "$earlier" ]; then
        mv -- "$earlier" "$settings"
    fi
done
rmdir "$root/etc/codex" 2>/dev/null || true

# Somebody may have started it again until just now.
end_all
# A release with its `bin/codex` is taken for a whole one (`install.sh`): that goes first. Of a
# link only the link goes.
[ -L "$releases" ] || rm -rf -- "$releases/current" "$releases"/*/bin/codex
rm -rf -- "$releases"
rmdir "${releases%/*}" 2>/dev/null || true

if [ "$deletes_records" = yes ]; then
    if [ -L "$records" ] || [ ! -d "$records" ]; then
        rm -f -- "$records"
    else
        # `codex --worktree` works there: what is not committed yet is nowhere else.
        set --
        if [ -n "$(find "$records/worktrees" ! -type d 2>/dev/null | head -n 1)" ]; then
            set -- ! -path ./worktrees ! -path './worktrees/*'
        fi
        # The first thing `find` says, without the name of the file.
        why=$(cd "$records" && find . -xdev -mindepth 1 "$@" -delete 2>&1 | sed -n '1s/.*: //p')
        rmdir -- "$records" 2>/dev/null ||
            { [ $# != 0 ] && [ "$(ls -A "$records")" = worktrees ]; } ||
            fail "cannot delete all of ~/.codex: ${why:-something still writes there}"
    fi
fi
