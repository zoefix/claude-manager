# Takes the account's Claude Code out of Linux, as root, by the steps its documentation gives
# (https://code.claude.com/docs/en/setup, "Uninstall Claude Code"). It may run any number of
# times: what a run that was cut off leaves behind, the next one takes.
# Told: root (empty but in tests), uid and home of the account's user; only_ends: `yes` ends what
# runs of it and of Claude Desktop, and changes nothing else; deletes_records: `yes` deletes what
# the two keep in the home folder too, conversations, settings and sign-ins; otherwise that stays
# as it is.
# Exit 0: it is gone, or was never there. 3: what is to be deleted leads to another folder, and
# nothing was deleted. After any but 0 the reason is the last line on standard error; it names no
# file of the person's.
set -eu
export LC_ALL=C
set_up=$root/var/lib/cm/provisioned
# What the two keep in the home folder. Claude Desktop has the last one while it is signed in with
# no Claude account.
records=".claude .claude-desktop .config/Claude .config/Claude-3p"

# fail WHY [STATUS]
fail() {
    printf '%s\n' "$1" >&2
    exit "${2:-1}"
}

# The folder $1 as /proc names it: without links on the way.
real() {
    (cd -P "$1" 2>/dev/null && pwd -P) || printf '%s\n' "$1"
}

# is_mounted FOLDER: something is mounted on it or in it, such as this computer's conversations.
# FOLDER as /proc names it.
is_mounted() {
    [ -r "$root/proc/self/mountinfo" ] || return 1
    # Spaces and backslashes are written in octal there.
    written=$(printf '%s\n' "$1" | sed 's/\\/\\134/g; s/ /\\040/g')
    while read -r _ _ _ _ point _; do
        case $point/ in
        "$written"/*) return 0 ;;
        esac
    done <"$root/proc/self/mountinfo"
    return 1
}

# Of the processes given, those of Claude Code, of Claude Desktop and of the Claude Code that one
# keeps for itself. A program's name ends in " (deleted)" once the file is gone. In a container
# the same name is another program.
running() {
    for pid in "$@"; do
        process=$root/proc/$pid
        case "$(readlink "$process/exe" 2>/dev/null)" in
        "$programs"/* | "$root/usr/lib/claude-desktop"/* | "$copies"/* | "$copies-3p"/*) ;;
        *) continue ;;
        esac
        [ ! -e "$process/root" ] || [ "$process/root" -ef "$root/" ] || continue
        echo "$pid"
    done
}

# Asked first, forced after three seconds.
end_all() {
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

# delete FOLDER NAME: all that is in it; NAME is for the person.
delete() {
    if [ -L "$1" ] || [ ! -d "$1" ]; then
        rm -f -- "$1"
        return 0
    fi
    # The first thing `find` says, without the name of the file.
    why=$(cd "$1" && find . -xdev -mindepth 1 -delete 2>&1 | sed -n '1s/.*: //p')
    rmdir -- "$1" 2>/dev/null || fail "cannot delete all of $2: ${why:-something still writes there}"
}

# Settled before anything is touched.
place=
case $home in /*) place=$(real "$home") ;; esac
case $place in
*[!/]*) ;;
*) fail "will not remove Claude Code: the account's user has no home folder" ;;
esac
if [ -d "$place" ] && [ -z "$(find "$place" -prune -user "$uid" 2>/dev/null)" ]; then
    fail "will not remove Claude Code: the home folder is not the account's user's"
fi
launcher=$place/.local/bin/claude
releases=$place/.local/share/claude
programs=$(real "$releases")
copies=$(real "$place/.config")/Claude
if [ ! -L "$releases" ] && is_mounted "$programs"; then
    fail "will not delete ~/.local/share/claude: another folder is mounted there"
fi
if [ "$deletes_records" = yes ]; then
    for name in $records; do
        if [ -L "$place/$name" ] && [ -e "$place/$name" ]; then
            # Without the link, all of it would still be where that leads to.
            fail "will not delete ~/$name: it is a link to another folder" 3
        fi
        # The conversations leave only now that nothing runs any more.
        if [ "$only_ends" != yes ] && is_mounted "$(real "$place/$name")"; then
            fail "will not delete ~/$name: another folder is mounted there" 3
        fi
    done
fi

end_all
[ "$only_ends" != yes ] || exit 0

# A start that finds Claude Code recorded takes it for whole: this goes first. Everything else
# of the setup is still there.
[ ! -f "$set_up" ] || mv -f -- "$set_up" "$set_up-without-claude"
# The person may have a `claude` of their own there.
case "$(readlink "$launcher" 2>/dev/null)" in
*/share/claude/versions/*) rm -f -- "$launcher" ;;
esac
# Somebody may have started it again until just now.
end_all
# Of a link only the link goes.
rm -rf -- "$releases"

if [ "$deletes_records" = yes ]; then
    for name in $records; do
        delete "$place/$name" "~/$name"
    done
    # Beside it, and what Claude Code keeps of earlier ones.
    rm -rf -- "$place"/.claude.json*
fi
