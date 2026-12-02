"""Summarise PHONE-STATS log lines read from stdin.

fps     frames the receiver got per second (arrival rate)
capFps  frames ScreenCaptureKit delivered to the sender per second
enc50   median capture-to-socket time on the Mac, ms
enc↓    captures the sender skipped because the encoder was busy
"""
import json
import re
import statistics
import sys

rows = []
for line in sys.stdin:
    m = re.search(r"PHONE-STATS (\{.*?\}) \| mac enc↓=(\d+) net↓=(\d+)", line)
    if not m:
        continue
    stats = json.loads(m.group(1))
    stats["encDrops"] = int(m.group(2))
    stats["netDrops"] = int(m.group(3))
    rows.append(stats)

if not rows:
    print("no PHONE-STATS rows in the sample window")
    sys.exit(0)

cols = ["transport", "fps", "capFps", "enc50", "e2e50", "e2e95", "int50", "int95", "hitch", "mbps",
        "encDrops"]
print("  ".join(f"{c:>8}" for c in cols))
for r in rows:
    print("  ".join(f"{r.get(c, ''):>8}" for c in cols))
print()
print("transport:", ", ".join(sorted({str(r.get("transport")) for r in rows})))
for c in ["fps", "capFps", "enc50", "e2e50", "int50", "encDrops"]:
    values = [r[c] for r in rows if isinstance(r.get(c), (int, float))]
    if values:
        print(f"median {c:>8}: {statistics.median(values)}")
