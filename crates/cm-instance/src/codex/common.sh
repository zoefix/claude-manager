# For the scripts that put Codex into Linux and take it out. root: empty but in tests.

# is_foreign FILE: somebody else put it there. One of ours can be empty after a power cut.
is_foreign() {
    [ -L "$1" ] || [ -d "$1" ] ||
        { [ -s "$1" ] && ! grep -q 'Written by Claude Manager' "$1"; }
}

# The folder $1 as /proc names it: without links on the way.
real() {
    (cd -P "$1" 2>/dev/null && pwd -P) || printf '%s\n' "$1"
}

# mounted_at FOLDER: the first place on it or in it where something is mounted, which is not
# ours to fill or to empty; nothing without one. FOLDER as /proc names it.
mounted_at() {
    [ -r "$root/proc/self/mountinfo" ] || return 0
    # Spaces and backslashes are written in octal there.
    written=$(printf '%s\n' "$1" | sed 's/\\/\\134/g; s/ /\\040/g')
    while read -r _ _ _ _ point _; do
        case $point/ in
        "$written"/*)
            printf '%s\n' "$point"
            return 0
            ;;
        esac
    done <"$root/proc/self/mountinfo"
}

