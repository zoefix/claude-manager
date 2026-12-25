# Installs exactly Codex $version below $root/usr/local/lib/cm/codex, as root, and touches
# nothing else.
#
# Told: root (empty but in tests), version, earlier (the releases that will do as well: while
# `current` leads to one of them, this one only gets its place beside it, and `codex-renew`
# changes to it once nobody needs the other), downloads (the address the packages are at),
# protocols (all that curl may speak), unpacked (what a package takes at most once unpacked) and
# packages (a line for each: machine, kind, bytes, SHA-256).
# Says: "bytes <received> <all>" every second, "unpacking" and "installed <version>".
# Exit 20: the disk has no room. Exit 21: there is no package for this machine. Exit 22: something
# is mounted where it goes. After any other failure another attempt may do better; it goes on
# where this one stopped, to the byte.
set -u
umask 022
piece=4000000
spare=200000000
opt=$root/usr/local/lib/cm/codex
unpack=$opt/.unpack
work=
is_fetching=

fail() {
    echo "$1" >&2
    exit "${2:-1}"
}

# Ends the downloads: a worker either finds the mark or has left the number to end it by.
halt() {
    [ -n "$is_fetching" ] || return 0
    [ -e "$work/stop" ] || : >"$work/stop"
    for pid in "$work"/piece-*.pid; do
        [ ! -s "$pid" ] || kill "$(cat "$pid")"
    done 2>/dev/null
    wait
    is_fetching=
}
finish() {
    status=$?
    trap '' HUP INT PIPE TERM
    halt
    rm -rf "$unpack"
    exit "$status"
}

mounted=$(mounted_at "$(real "$opt")")
[ -z "$mounted" ] || fail "will not install Codex: something is mounted at $mounted" 22
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 141' PIPE
trap 'exit 143' TERM

received() {
    # A piece may get its final name between its name being read and its size.
    for look in 1 2 3; do
        files=$(ls -ln "$work" 2>/dev/null) && break
    done
    printf '%s\n' "$files" |
        awk '$NF ~ /^piece-[0-9]+(\.part)?$/ { sum += $5 } END { printf "%.0f\n", sum }'
}
tell() {
    # Once nobody listens, nobody wants the rest either.
    echo "bytes $(received) $bytes" || exit 141
}

free_on() {
    df -Pk "$1" 2>/dev/null | awk 'NR == 2 { printf "%.0f\n", $4 * 1024 }'
}
need_room() {
    free=$(free_on "$opt")
    [ -n "$free" ] || free=$(free_on "$root/")
    need=$((bytes - $(received) + unpacked + spare))
    [ "${free:-$need}" -lt "$need" ] || return 0
    need=$(((need + 999999) / 1000000))
    fail "not enough disk space for Codex: it needs $need MB, $((free / 1000000)) MB are free" 20
}

# Whether the release in use is one that will do as well.
has_another() {
    now=$(readlink "$opt/current") && [ -x "$opt/current/bin/codex" ] || return 1
    case " $earlier " in *" $now "*) return 0 ;; esac
    return 1
}
settle() {
    has_another || { ln -sfn "$version" "$opt/.current" && mv -T "$opt/.current" "$opt/current"; } ||
        fail "cannot make Codex $version the current one"
    sync -f "$opt" || fail "cannot write Codex $version to the disk"
    rm -rf "$opt/.download"
    echo "installed $version"
}

machine=$(uname -m)
case "$machine" in
arm64) machine=aarch64 ;;
amd64) machine=x86_64 ;;
esac
if command -v zstd >/dev/null 2>&1; then
    kind=tar.zst
    unpacker=zstd
else
    kind=tar.gz
    unpacker=gzip
fi
package=$(printf '%s\n' "$packages" |
    awk -v machine="$machine" -v kind="$kind" '$1 == machine && $2 == kind { print $3, $4 }')
[ -n "$package" ] || fail "there is no Codex package for $machine" 21
bytes=${package% *}
sum=${package#* }
name=codex-package-$machine-unknown-linux-musl.$kind

rm -rf "$unpack"
# A release is only ever put in place whole.
if [ -x "$opt/$version/bin/codex" ]; then
    settle
    exit 0
fi

work=$opt/.download/$(printf %.12s "$sum")
for other in "$opt"/.download/*; do
    [ "$other" = "$work" ] || rm -rf "$other"
done
mkdir -p "$work" 2>/dev/null
need_room
[ -d "$work" ] || fail "cannot create $work"
rm -f "$work/stop" "$work/unpacked" "$work"/piece-*.pid "$work"/piece-*.said

# One connection is slow, and some stand still: small pieces, several at once. Each is appended
# to, so curl must not try again by itself: it would add what is there already.
fetch_piece='
file=$work/piece-$(printf %04d "$1")
from=$(($1 * piece))
size=$((bytes - from))
[ "$size" -le "$piece" ] || size=$piece
length() {
    if [ -f "$1" ]; then echo $(($(wc -c <"$1"))); else echo 0; fi
}
finish() {
    rm -f "$file.pid" "$file.said"
}
halt() {
    kill "$!"
    wait "$!"
    exit 1
}
give_up() {
    echo "$1" >"$file.said"
    mv -f "$file.said" "$work/stop"
    exit 1
}
trap finish EXIT
trap halt TERM
echo "$$" >"$file.pid"
# After a power cut a file may have its new name but not all of its content.
if [ -f "$file" ] && [ "$(length "$file")" -ne "$size" ]; then
    mv -f "$file" "$file.part"
fi
failures=0
while [ ! -e "$work/stop" ] && [ ! -f "$file" ]; do
    had=$(length "$file.part")
    code=0
    if [ "$had" -lt "$size" ]; then
        # More than was asked for can only be the whole package, sent from its start.
        curl --proto "$protocols" --proto-redir "$protocols" -fsSL --connect-timeout 30 \
            --speed-limit 1000 --speed-time 30 --max-filesize "$((size - had))" \
            -r "$((from + had))-$((from + size - 1))" "$url" >>"$file.part" 2>"$file.said" &
        wait "$!"
        code=$?
    fi
    has=$(length "$file.part")
    if [ "$code" -eq 63 ] || [ "$has" -gt "$size" ]; then
        rm -f "$file.part"
        give_up "the server sends the whole package when it is asked for a part"
    fi
    if [ "$has" -eq "$size" ]; then
        mv -f "$file.part" "$file" || give_up "cannot rename $file.part"
        continue
    fi
    if [ "$code" -eq 0 ]; then
        # All of the answer, and too short for the piece: a page of somebody on the way.
        rm -f "$file.part"
        give_up "the server sends something else than the package"
    fi
    [ "$has" -eq "$had" ] || failures=0
    failures=$((failures + 1))
    if [ "$failures" -ge 5 ] || [ "$code" -eq 23 ]; then
        said=$(grep "^curl: (" "$file.said" | tail -n 1)
        give_up "${said:-curl ended with $code}"
    fi
    sleep 3 &
    wait "$!"
done
[ -f "$file" ]
'
url=$downloads/$name
count=$(((bytes + piece - 1) / piece))
export work piece bytes url protocols
tell
is_fetching=yes
seq 0 $((count - 1)) | xargs -P 8 -n 1 sh -c "$fetch_piece" sh >/dev/null 2>&1 &
while kill -0 "$!" 2>/dev/null; do
    sleep 1
    tell
    [ ! -e "$work/stop" ] || halt
done
is_fetching=
tell
if [ "$(ls "$work" | grep -c '^piece-[0-9]*$')" -lt "$count" ]; then
    need_room
    why=$(cat "$work/stop" 2>/dev/null)
    fail "${why:-the download of $name ended early}"
fi

if [ "$(cat "$work"/piece-???? | sha256sum | cut -d ' ' -f 1)" != "$sum" ]; then
    rm -rf "$work"
    fail "$name does not have the expected SHA-256; the download was deleted"
fi

echo unpacking
mkdir "$unpack"
# Each part of the pipe says that it got through; the last one reads what tar leaves unread.
{
    { cat "$work"/piece-???? && echo done >&3; } |
        { "$unpacker" -dc && echo done >&3; } |
        { tar -xf - -C "$unpack" --no-same-owner && cat >/dev/null && echo done >&3; }
} 3>"$work/unpacked"
if [ "$(grep -c done "$work/unpacked" 2>/dev/null)" != 3 ] ||
    ! chmod -R u+rwX,go+rX,go-w,ug-s "$unpack"; then
    rm -rf "$unpack"
    need_room
    fail "cannot unpack $name"
fi
found=$(tr -d ' \t\r\n' <"$unpack/codex-package.json" |
    sed -n 's/.*[{,]"version":"\([^"]*\)".*/\1/p')
[ "$found" = "$version" ] || fail "$name holds Codex ${found:-of an unknown version}, not $version"
{ [ -f "$unpack/bin/codex" ] && [ -x "$unpack/bin/codex" ]; } ||
    fail "$name has no bin/codex to run"

# On the disk before it gets its name: a power cut must not leave empty files behind that name.
sync -f "$unpack" || fail "cannot write Codex $version to the disk"
rm -rf "${opt:?}/${version:?}"
mv -T "$unpack" "$opt/$version" || fail "cannot put Codex $version in place"
settle
