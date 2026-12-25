"""Processes in the box, and the memory that a program takes with everything it started."""
import os


def table():
    """pid -> (parent, command line)"""
    found = {}
    for name in os.listdir("/proc"):
        if not name.isdigit():
            continue
        try:
            stat = open(f"/proc/{name}/stat").read()
            line = open(f"/proc/{name}/cmdline", "rb").read().replace(b"\0", b" ").decode().strip()
        except OSError:
            continue
        found[int(name)] = (int(stat.rsplit(")", 1)[1].split()[1]), line or stat.split("(")[1].split(")")[0])
    return found


def codex():
    """Every codex process, but not the box itself."""
    return {pid: line for pid, (_, line) in table().items()
            if "codex" in line and "bwrap" not in line and "python" not in line}


def own_memory(pid):
    """What the program and all that came from it take without the program's own file, in MB."""
    every, group, total = table(), {pid}, 0
    while more := {p for p, (parent, _) in every.items() if parent in group} - group:
        group |= more
    for each in group:
        try:
            with open(f"/proc/{each}/smaps_rollup", encoding="utf-8") as file:
                total += sum(int(line.split()[1]) for line in file if line.startswith("Pss_Anon:"))
        except OSError:
            pass
    return round(total / 1024)
