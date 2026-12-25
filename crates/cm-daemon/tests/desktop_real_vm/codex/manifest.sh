# What is in this Linux and what runs there, into the folder it is told: `files.txt` (kind, mode,
# owner, size, name), `packaged.txt` (package, name), `digests.txt`, `services.txt`,
# `processes.txt`, `memory.txt` (KiB: Linux's own count, then what each program takes),
# `settings.txt`.
# Told: out.
set -u
export LC_ALL=C
mkdir -p "$out"
left_out="-path /proc -o -path /sys -o -path /dev -o -path /run -o -path /tmp -o -path /var/tmp"
sudo -n find / -xdev \( $left_out \) -prune -o -printf '%y %m %u:%g %s %p%l\n' 2>/dev/null |
    sort -k5 >"$out/files.txt"
# Google Chrome comes in meanwhile, as far as the network lets it: its packages are told apart.
(
    cd /var/lib/dpkg/info || exit
    for list in *.list; do sed "s|^|${list%.list} |" "$list"; done
) | sort >"$out/packaged.txt"
sudo -n find /etc /usr/local /opt /home /root /srv /usr/lib/systemd -xdev -type f \
    -exec sha256sum {} + 2>/dev/null | sort -k2 >"$out/digests.txt"
{
    systemctl list-unit-files --no-legend --no-pager --plain
    echo ---
    systemctl list-units --all --no-legend --no-pager --plain | awk '{ print $1, $2, $3, $4 }'
} >"$out/services.txt"
ps -eo user:20=,comm= | sort | uniq -c >"$out/processes.txt"
{
    awk '/^(MemTotal|MemAvailable|AnonPages|Shmem|Slab):/ { sub(":", "", $1); print $1, $2 }' /proc/meminfo
    echo ---
    sudo -n grep -H '^Pss:' /proc/[0-9]*/smaps_rollup 2>/dev/null |
        sed 's|^/proc/\([0-9]*\)/.*Pss: *\([0-9]*\) kB|\1 \2|' |
        while read -r id size; do
            name=$(cat "/proc/$id/comm" 2>/dev/null) && echo "$size $name"
        done |
        awk '{ size = $1; sub(/^[0-9]+ /, ""); taken[$0] += size } END { for (name in taken) print name, taken[name] }' |
        sort
} >"$out/memory.txt"
{
    env | cut -d= -f1 | sort
    echo ---
    getent passwd
    echo ---
    dpkg-query -W -f '${Package} ${Version}\n'
    echo ---
    systemd-analyze 2>/dev/null
} >"$out/settings.txt"
