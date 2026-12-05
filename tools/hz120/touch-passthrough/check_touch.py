#!/usr/bin/env python3
"""Check the touch-passthrough E2E from the page's own event log.

    python3 -I check_touch.py <run dir> [--port 9333]

Reads <run>/sent.jsonl (step marks written by drive_touch.py), dumps the page
log of the touch-test.html tab over CDP (cdp-dump.mjs, run with node), windows
the events per step by wall clock (page `w` = Date.now()), asserts P1-P8 and
writes <run>/report.txt (and <run>/pagelog.json). Exit 0 only if all PASS.

Expected client point = (u * innerWidth, v * innerHeight): the include rect IS
the page viewport. The same checker runs on the legacy (negative) run, where
it must FAIL because the page only sees mouse events.
"""
import json
import math
import os
import subprocess
import sys

TOL = 3.0          # CSS px
HERE = os.path.dirname(os.path.abspath(__file__))
PRE, POST = 0.10, 0.60   # window around a step's start/end marks, seconds


def dump(port):
    r = subprocess.run(["node", os.path.join(HERE, "cdp-dump.mjs"), "--port", str(port)],
                       capture_output=True, text=True, timeout=30)
    if r.returncode != 0:
        raise SystemExit(f"cdp-dump failed ({r.returncode}): {r.stderr.strip()}")
    return json.loads(r.stdout)


def windows(sent_path):
    w = {}
    for line in open(sent_path):
        m = json.loads(line)
        s = m.get("step")
        if m.get("mark") in ("start", "end") and s and s.startswith("P"):
            w.setdefault(s, {})[m["mark"]] = m["wall"]
    return w


class Report:
    def __init__(self):
        self.lines, self.ok = [], True

    def check(self, step, name, cond, detail=""):
        self.ok &= bool(cond)
        self.lines.append(f"{'PASS' if cond else 'FAIL'}  {step}  {name}" + (f"  [{detail}]" if detail else ""))

    def note(self, s):
        self.lines.append(s)


def near(p, exp, tol=TOL):
    return p is not None and math.hypot(p[0] - exp[0], p[1] - exp[1]) <= tol


def mono(vals, sign=1, slack=1.0):
    return all(sign * (b - a) >= -slack for a, b in zip(vals, vals[1:]))


def dist(p):
    return math.hypot(p[0][0] - p[1][0], p[0][1] - p[1][1])


def evaluate(ev, win, info, R):
    iw, ih = info["iw"], info["ih"]
    P = lambda u, v: (u * iw, v * ih)

    def step_events(s):
        w = win.get(s)
        if not w or "start" not in w or "end" not in w:
            return None
        lo, hi = (w["start"] - PRE) * 1000, (w["end"] + POST) * 1000
        return [e for e in ev if lo <= e["w"] <= hi]

    def of(es, *types):
        return [e for e in es if e["type"] in types]

    def summary(es):
        c = {}
        for e in es:
            k = e["type"] + ("" if e["trusted"] else "(untrusted)")
            c[k] = c.get(k, 0) + 1
        mice = sorted({e.get("pointerType") for e in es if e["type"].startswith("pointer")} - {None})
        return f"events={c} pointerTypes={mice}"

    R.note(f"page: innerWidth={iw} innerHeight={ih} dpr={info['dpr']} maxTouchPoints={info['maxTouchPoints']}")
    R.check("setup", "page sees a touch device (maxTouchPoints > 0)", info["maxTouchPoints"] > 0,
            f"maxTouchPoints={info['maxTouchPoints']}")

    def need(s):
        es = step_events(s)
        if es is None:
            R.check(s, "step marks present in sent.jsonl", False)
        else:
            R.note(f"{s}: {summary(es)}")
        return es

    # P1 tap
    es = need("P1")
    if es is not None:
        ts, te = of(es, "touchstart"), of(es, "touchend")
        R.check("P1", "exactly one trusted touchstart and one trusted touchend",
                len(ts) == 1 and len(te) == 1 and ts[0]["trusted"] and te[0]["trusted"], f"{len(ts)} start, {len(te)} end")
        if ts:
            R.check("P1", "touchstart n=1", ts[0]["n"] == 1, f"n={ts[0]['n']}")
            R.check("P1", "touchstart within 3 px of centre", near(ts[0]["pts"][0] if ts[0]["pts"] else None, P(.5, .5)),
                    f"got {ts[0]['pts']} want {P(.5, .5)}")
        pe = of(es, "pointerdown", "pointermove", "pointerup")
        R.check("P1", "pointer events present and all pointerType touch",
                bool(pe) and all(e["pointerType"] == "touch" for e in pe),
                f"types={sorted({e['pointerType'] for e in pe})}")

    # P2 corners
    es = need("P2")
    if es is not None:
        ts = of(es, "touchstart")
        want = [P(.08, .08), P(.92, .08), P(.08, .92), P(.92, .92)]
        R.check("P2", "four trusted touchstarts", len(ts) == 4 and all(e["trusted"] for e in ts), f"{len(ts)}")
        for i, (e, w) in enumerate(zip(ts, want)):
            got = e["pts"][0] if e["pts"] else None
            R.check("P2", f"corner {i + 1} within 3 px", near(got, w), f"got {got} want {tuple(round(x, 1) for x in w)}")

    # P3 one-finger drag
    es = need("P3")
    if es is not None:
        ts = of(es, "touchstart")
        tm = of(es, "touchmove")
        R.check("P3", "touchstart at drag origin within 3 px",
                bool(ts) and near(ts[0]["pts"][0] if ts[0]["pts"] else None, P(.3, .5)),
                f"got {ts[0]['pts'] if ts else None} want {P(.3, .5)}")
        R.check("P3", "many trusted touchmoves", len(tm) >= 10 and all(e["trusted"] for e in tm), f"{len(tm)}")
        R.check("P3", "touchmoves all n=1", bool(tm) and all(e["n"] == 1 for e in tm))
        xs = [e["pts"][0][0] for e in tm if e["pts"]]
        R.check("P3", "clientX increasing", len(xs) > 1 and mono(xs) and xs[-1] - xs[0] > 0.25 * iw,
                f"first={xs[0] if xs else None} last={xs[-1] if xs else None} want delta~{0.4 * iw:.0f}")

    # P4 pinch out
    es = need("P4")
    if es is not None:
        tm = [e for e in of(es, "touchmove") if e["n"] == 2]
        R.check("P4", "many trusted touchmoves with n=2", len(tm) >= 10 and all(e["trusted"] for e in tm), f"{len(tm)}")
        R.check("P4", "two distinct finger ids", bool(tm) and all(len(set(e["ids"])) == 2 for e in tm))
        ds = [dist(e["pts"]) for e in tm if len(e["pts"]) == 2]
        R.check("P4", "inter-touch distance increasing (>=2x)", len(ds) > 1 and mono(ds) and ds[-1] >= 2 * ds[0],
                f"first={ds[0]:.0f} last={ds[-1]:.0f} want {0.1 * iw:.0f}->{0.6 * iw:.0f}" if ds else "no data")

    # P5 two-finger pan
    es = need("P5")
    if es is not None:
        tm = [e for e in of(es, "touchmove") if e["n"] == 2]
        R.check("P5", "many trusted touchmoves with n=2", len(tm) >= 10 and all(e["trusted"] for e in tm), f"{len(tm)}")
        for k in (0, 1):
            ys = [e["pts"][k][1] for e in tm if len(e["pts"]) == 2]
            R.check("P5", f"finger {k + 1} y increasing", len(ys) > 1 and mono(ys) and ys[-1] - ys[0] > 0.2 * ih,
                    f"first={ys[0] if ys else None} last={ys[-1] if ys else None} want delta~{0.4 * ih:.0f}")

    # P6 staggered lift
    es = need("P6")
    if es is not None:
        ts = of(es, "touchstart")
        B = ts[-1]["cids"][0] if len(ts) >= 2 and ts[-1]["cids"] else None
        A = ts[0]["cids"][0] if ts and ts[0]["cids"] else None
        te = of(es, "touchend")
        lift = next((e for e in te if e["changed"] == 1 and e["n"] == 1), None)
        R.check("P6", "two touchstarts, second with n=2", len(ts) == 2 and ts[-1]["n"] == 2,
                f"starts={[(e['n'], e['cids']) for e in ts]}")
        R.check("P6", "touchend with changed=1 while n=1 remains", lift is not None,
                f"ends={[(e['n'], e['changed'], e['cids']) for e in te]}")
        if lift:
            R.check("P6", "the finger that lifted is A, the one left is B",
                    A is not None and lift["cids"] == [A] and lift["ids"] == [B],
                    f"A={A} B={B} lifted={lift['cids']} left={lift['ids']}")
            after = [e for e in of(es, "touchmove") if e["t"] > lift["t"]]
            R.check("P6", "further touchmoves with n=1 after the lift (>=5)",
                    len(after) >= 5 and all(e["n"] == 1 for e in after) and all(e["ids"] == [B] for e in after),
                    f"{len(after)} moves")
            ys = [e["pts"][0][1] for e in after if e["pts"]]
            R.check("P6", "B keeps moving down after the lift", len(ys) > 1 and ys[-1] - ys[0] > 0.1 * ih,
                    f"first={ys[0] if ys else None} last={ys[-1] if ys else None}")
            last = te[-1]
            R.check("P6", "final touchend has n=0", last is not lift and last["n"] == 0,
                    f"final n={last['n']}")
        else:
            R.check("P6", "final touchend has n=0", bool(te) and te[-1]["n"] == 0)

    # P7 hold
    es = need("P7")
    if es is not None:
        ts, te = of(es, "touchstart"), of(es, "touchend")
        R.check("P7", "trusted touchstart then touchend", len(ts) == 1 and len(te) == 1 and ts[0]["trusted"] and te[0]["trusted"],
                f"{len(ts)} start, {len(te)} end")
        if ts and te:
            held = te[0]["t"] - ts[0]["t"]
            R.check("P7", "touchend >= 600 ms after touchstart", held >= 600, f"held {held:.0f} ms")

    # P8 cancel
    es = need("P8")
    if es is not None:
        tc = of(es, "touchcancel")
        R.check("P8", "a trusted touchcancel", bool(tc) and tc[0]["trusted"], f"{len(tc)} touchcancel")


def main():
    args = sys.argv[1:]
    if not args:
        raise SystemExit(__doc__)
    run = args[0]
    port = int(args[args.index("--port") + 1]) if "--port" in args else 9333
    win = windows(os.path.join(run, "sent.jsonl"))
    d = dump(port)
    with open(os.path.join(run, "pagelog.json"), "w") as f:
        json.dump(d, f)
    R = Report()
    R.note(f"run: {run}  page events: {len(d['log'])}")
    evaluate(d["log"], win, d["info"], R)
    R.note("RESULT: " + ("ALL PASS" if R.ok else "FAIL"))
    text = "\n".join(R.lines) + "\n"
    with open(os.path.join(run, "report.txt"), "w") as f:
        f.write(text)
    print(text, end="")
    sys.exit(0 if R.ok else 1)


if __name__ == "__main__":
    main()
