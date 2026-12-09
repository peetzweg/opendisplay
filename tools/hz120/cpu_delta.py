"""CPU cost between two `ps -A -o pid=,time=,comm=` snapshots (tools/hz120/measure.sh).

argv: snapshot-before snapshot-after wall-seconds. Prints cores (CPU seconds
per wall second) per process name: the app, and VideoToolbox's encoder and
decoder services (a software ProRes encoder runs in VTEncoderXPCService).
A process that started during the window counts all of its CPU time.
"""
import sys


def parse(path):
    seen = {}
    for line in open(path):
        parts = line.split(None, 2)
        if len(parts) < 3:
            continue
        pid, t, comm = parts
        name = comm.strip().rsplit("/", 1)[-1]
        # ps time: [[dd-]hh:]mm:ss.ss
        days, _, rest = t.rpartition("-")
        fields = [float(x) for x in rest.split(":")]
        secs = 0.0
        for f in fields:
            secs = secs * 60 + f
        secs += float(days or 0) * 86400
        seen[pid] = (name, secs)
    return seen


before, after, wall = parse(sys.argv[1]), parse(sys.argv[2]), float(sys.argv[3])
cores = {}
for pid, (name, secs) in after.items():
    start = before.get(pid, (name, 0.0))[1]
    cores[name] = cores.get(name, 0.0) + max(secs - start, 0.0) / wall
for name in sorted(cores):
    print(f"{name:>22}: {cores[name]:.2f} cores")
