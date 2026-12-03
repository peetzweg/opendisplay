"""Summarise PHONE-STATS log lines read from stdin.

fps     frames the receiver got per second (arrival rate)
capFps  frames ScreenCaptureKit delivered to the sender per second
enc50   median capture-to-socket time on the Mac, ms
enc↓    captures the sender skipped because the encoder was busy
dec50   median iPad decode time, ms
e2e50   median capture → decoded on the iPad, ms (Mac clock, via ping offset)
ph50    median capture → on the iPad's glass, ms (Metal renderer only)
net↓    frames the sender dropped because the link was still busy
maxKB   largest coded frame the Mac sent in the window, KB (and % of a raw frame)

Pencil probe rows (tools/hz120/pencil-probe.sh), all on the iPad's clock unless noted:
pen50   median Pencil sample sent → first on glass, ms (every sample, including
        ones whose own frame was skipped: they are credited to the next frame shown)
penCap50  median sample sent → Mac encoder submit, ms (approximate: ping clock offset)
penSent / penMatched / penLost   samples tagged / credited / dropped from the table
penUnread   decoded frames whose barcode could not be read
penViol     frames where pen-to-glass < capture-to-glass (should be 0)
penMean     mean of the same per-sample values. Glass times land on the 120 Hz
            refresh grid (8.33 ms steps), so compare settings by the mean and
            the refresh histogram (penBins), not by a median alone
penNew50    median for the newest sample each frame shows (no wait for a frame)
penRealDropped  real Pencil samples ignored during a synthetic run

Real mode (-pencilProbe real), the user drawing; latency starts at the
Pencil sample's own UITouch.timestamp:
penDeliver50/95   ms from the sample's timestamp to the app sending it
penPredOn50/Off50 per-sample latency for strokes with prediction on / off
                  (-pencilProbePredictAlternate YES alternates per stroke)
predErr50/95/Max  points between a predicted position and where the Pencil
                  really was at that time: the pass condition for prediction
penNewOn50/Off50  the newest sample each frame shows, prediction on / off: how
                  far the drawn tip trails the pen (what prediction changes)
predAhead50       how far ahead of the newest real sample a prediction reached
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
    big = re.search(r"maxFrame=(\d+)KB(?: \(([\d.]+)% of raw\))?", line)
    if big:
        stats["maxKB"] = int(big.group(1))
        if big.group(2):
            stats["max%raw"] = float(big.group(2))
    rows.append(stats)

if not rows:
    print("no PHONE-STATS rows in the sample window")
    sys.exit(0)

cols = ["transport", "fps", "capFps", "enc50", "dec50", "e2e50", "e2e95", "ph50", "ph95", "int50",
        "int95", "hitch", "mbps", "encDrops", "netDrops", "maxKB", "max%raw"]
print("  ".join(f"{c:>8}" for c in cols))
for r in rows:
    print("  ".join(f"{round(r[c], 1) if isinstance(r.get(c), float) else r.get(c, ''):>8}" for c in cols))
print()
print("transport:", ", ".join(sorted({str(r.get("transport")) for r in rows})))
for c in ["fps", "capFps", "enc50", "dec50", "e2e50", "ph50", "ph95", "int50", "mbps", "encDrops", "netDrops"]:
    values = [r[c] for r in rows if isinstance(r.get(c), (int, float))]
    if values:
        print(f"median {c:>8}: {statistics.median(values)}")
big = [r["maxKB"] for r in rows if isinstance(r.get("maxKB"), int)]
if big:
    pct = [r["max%raw"] for r in rows if isinstance(r.get("max%raw"), float)]
    print(f"largest frame: {max(big)} KB" + (f" ({max(pct)}% of raw)" if pct else ""))

pen = [r for r in rows if "penSent" in r]
if pen:
    print()
    print("== Pencil probe (iPad clock: sample sent -> first on glass)")
    pcols = ["penMode", "penSent", "penMatched", "penLost", "penUnread", "penViol",
             "pen50", "penMean", "penNew50", "pen95", "penMin", "penMax", "penCap50", "ph50",
             "penRealDropped"]
    print("  ".join(f"{c:>10}" for c in pcols))
    for r in pen:
        print("  ".join(f"{r.get(c, ''):>10}" for c in pcols))
    total = {c: sum(r.get(c, 0) for r in pen)
             for c in ["penSent", "penMatched", "penLost", "penUnread", "penViol", "penRealDropped"]}
    print()
    print("pencil probe totals: " + ", ".join(f"{k} {v}" for k, v in total.items()))
    for c in ["pen50", "penMean", "penNew50", "penCap50", "ph50"]:
        values = [r[c] for r in pen if isinstance(r.get(c), (int, float)) and r.get("penMatched", 0) > 0]
        if values:
            print(f"pencil probe median of window {c}: {round(statistics.median(values), 1)} ms")
    p95 = [r["pen95"] for r in pen if isinstance(r.get("pen95"), (int, float)) and r.get("penMatched", 0) > 0]
    if p95:
        print(f"pencil probe worst window pen95: {max(p95)} ms")
    # Per-sample latency in whole 120 Hz refreshes, summed over all windows.
    bins = {}
    for r in pen:
        for part in str(r.get("penBins", "")).split():
            n, _, count = part.partition(":")
            if n.isdigit() and count.isdigit():
                bins[int(n)] = bins.get(int(n), 0) + int(count)
    if bins:
        n_all = sum(bins.values())
        mean = sum(k * v for k, v in bins.items()) / n_all
        print("pencil probe refreshes (8.33 ms each, sample count, share): "
              + "  ".join(f"{k}:{v} ({100 * v / n_all:.0f}%)" for k, v in sorted(bins.items()))
              + f"  mean {mean:.2f} refreshes")
    problems = []
    # The synthetic generator makes at most 240 samples a second (~1200 per
    # 5 s window); more means something else was on the wire.
    busy = [r["penSent"] for r in pen if r.get("penMode") == "synthetic" and r.get("penSent", 0) > 1250]
    if busy:
        problems.append(f"{len(busy)} window(s) sent more than the generator can make ({max(busy)})")
    if total["penSent"] == 0:
        problems.append("no samples sent (generator never saw a readable canvas?)")
    elif total["penMatched"] < 0.9 * total["penSent"]:
        problems.append(f"only {total['penMatched']} of {total['penSent']} samples credited")
    if total["penViol"]:
        problems.append(f"{total['penViol']} frames broke pen >= capture-to-glass")
    print("pencil probe validity: " + ("OK" if not problems else "CHECK: " + "; ".join(problems)))

real = [r for r in rows if r.get("penMode") == "real"]
if real:
    print()
    print("== Real Pencil (touch timestamp -> first on glass)")
    rcols = ["penSent", "penMatched", "pen50", "penMean", "pen95", "penDeliver50", "penDeliver95",
             "penPredOnN", "penPredOn50", "penPredOn95", "penPredOffN", "penPredOff50", "penPredOff95",
             "penNewOnN", "penNewOn50", "penNewOffN", "penNewOff50", "predAhead50",
             "predN", "predErr50", "predErr95", "predErrMax", "codec"]
    print("  ".join(f"{c:>12}" for c in rcols))
    for r in real:
        print("  ".join(f"{r.get(c, ''):>12}" for c in rcols))
    def med(key, weight=None):
        vals = [(r[key], r.get(weight, 1) if weight else 1) for r in real
                if isinstance(r.get(key), (int, float)) and (not weight or r.get(weight, 0) > 0)]
        return round(statistics.median(v for v, _ in vals), 1) if vals else None
    print()
    for key, w in [("pen50", "penMatched"), ("penDeliver50", None), ("penPredOn50", "penPredOnN"),
                   ("penPredOff50", "penPredOffN"), ("penNewOn50", "penNewOnN"), ("penNewOff50", "penNewOffN"),
                   ("predAhead50", "predN"), ("predErr50", "predN"), ("predErr95", "predN")]:
        m = med(key, w)
        if m is not None:
            print(f"real pencil median of window {key}: {m}")
    n_on = sum(r.get("penPredOnN", 0) for r in real)
    n_off = sum(r.get("penPredOffN", 0) for r in real)
    n_err = sum(r.get("predN", 0) for r in real)
    print(f"real pencil samples: prediction on {n_on}, off {n_off}; predictions scored {n_err}")
