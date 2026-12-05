#!/usr/bin/env python3
"""Check a recorded run against PLAN.md.

    python3 -I check.py <run dir>            scripted run: PASS/FAIL/SKIP per step
    python3 -I check.py --manual <run dir>   hand test: list event classes seen

Reads <run>/sent.jsonl (driver) and <run>/trace.jsonl (recorder), windows the
trace by each step's start/end wall time (+0.5 s slack for injection latency)
and writes <run>/report.txt. Exit 0 iff no step FAILs.
"""

import json
import math
import os
import sys

SLACK_AFTER = 0.5
SLACK_BEFORE = 0.02
TOL = 0.02
PH = {"none": 0, "began": 1, "stationary": 2, "changed": 4, "ended": 8,
      "cancelled": 16, "maybegin": 32}


def load(path):
    out = []
    if not os.path.exists(path):
        return out
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line:
                try:
                    out.append(json.loads(line))
                except ValueError:
                    pass
    return out


def ph(v):
    if v is None:
        return 0
    if isinstance(v, str):
        return PH.get(v.lower(), 0)
    return int(v)


def near(ev, x, y):
    return (ev.get("nx") is not None and abs(ev["nx"] - x) <= TOL
            and abs(ev.get("ny", 9) - y) <= TOL)


def of(evs, *types):
    return [e for e in evs if e.get("type") in types]


def clicks(evs):
    return [e for e in evs if e.get("type") in (
        "leftMouseDown", "leftMouseUp", "rightMouseDown", "rightMouseUp",
        "otherMouseDown", "otherMouseUp")]


class Res:
    def __init__(self, status, ev, ids):
        self.status, self.ev, self.ids = status, ev, ids


def P(ev, ids):
    return Res("PASS", ev, ids)


def F(ev, ids):
    return Res("FAIL", ev, ids)


def verdict(problems, ok_ev, ids):
    return F("; ".join(problems) + f" [{ok_ev}]", ids) if problems else P(ok_ev, ids)


def sent_msgs(step, t=None):
    return [r["msg"] for r in step["msgs"] if t is None or r["msg"].get("type") == t]


# ---- step checks -------------------------------------------------------------

def s1(ev, st):
    m = sent_msgs(st, "touch")[0]
    x, y = m["x"], m["y"]
    d, u = of(ev, "leftMouseDown"), of(ev, "leftMouseUp")
    pr = []
    if len(d) != 1 or len(u) != 1:
        pr.append(f"want 1 down/1 up, got {len(d)}/{len(u)}")
    if d and d[0].get("clickCount") != 1:
        pr.append(f"clickCount {d[0].get('clickCount')} != 1")
    for e in d + u:
        if not near(e, x, y):
            pr.append(f"{e['type']} at ({e.get('nx')},{e.get('ny')}) not within {TOL} of ({x},{y})")
    if of(ev, "scrollWheel", "leftMouseDragged"):
        pr.append("tap produced scroll/drag events")
    return verdict(pr, f"down={len(d)} up={len(u)} clickCount={[e.get('clickCount') for e in d]}", "F1,F2")


def s2(ev, st):
    ts = sent_msgs(st, "touch")
    x, y = ts[0]["x"], ts[0]["y"]
    d = of(ev, "leftMouseDown")
    pr = []
    if len(d) != 2:
        pr.append(f"want 2 downs, got {len(d)}")
    elif d[1].get("clickCount") != 2:
        pr.append(f"second clickCount {d[1].get('clickCount')} != 2")
    for e in d:
        if not near(e, x, y):
            pr.append("down not at tap position")
            break
    return verdict(pr, f"clickCounts={[e.get('clickCount') for e in d]}", "F2")


def s3(ev, st):
    t = sent_msgs(st, "touch")[0]
    x, y = t["x"], t["y"]
    rd, ru, ld = of(ev, "rightMouseDown"), of(ev, "rightMouseUp"), of(ev, "leftMouseDown")
    pr = []
    if not rd or not ru:
        pr.append(f"rightMouseDown/Up {len(rd)}/{len(ru)}")
    for e in rd + ru:
        if not near(e, x, y):
            pr.append(f"{e['type']} not at ({x},{y})")
            break
    if ld:
        pr.append(f"{len(ld)} stray leftMouseDown")
    return verdict(pr, f"rightDown={len(rd)} rightUp={len(ru)} leftDown={len(ld)}", "F3,F4")


def s4(ev, st):
    sc = of(ev, "scrollWheel")
    pr = []
    ph_n = [ph(e.get("phase")) for e in sc]
    mo_n = [ph(e.get("momentumPhase")) for e in sc]
    cnt = lambda arr, v: sum(1 for a in arr if a == v)
    if cnt(ph_n, 1) < 1:
        pr.append("no phase=began")
    if cnt(ph_n, 4) < 5:
        pr.append(f"phase=changed x{cnt(ph_n, 4)} (<5)")
    if cnt(ph_n, 8) < 1:
        pr.append("no phase=ended")
    if cnt(mo_n, 1) < 1:
        pr.append("no momentumPhase=began")
    if cnt(mo_n, 4) < 5:
        pr.append(f"momentumPhase=changed x{cnt(mo_n, 4)} (<5)")
    if cnt(mo_n, 8) < 1:
        pr.append("no momentumPhase=ended")
    # ordering: finger phases begin before momentum begin
    try:
        if ph_n.index(1) > mo_n.index(1):
            pr.append("momentum began before finger phase began")
    except ValueError:
        pass
    if sc and not all(e.get("precise") for e in sc):
        pr.append("some deltas not precise")
    dys = [e.get("dy", 0) for e in sc if e.get("dy")]
    if not dys:
        pr.append("no non-zero dy")
    elif any(d > 0 for d in dys) or sum(dys) >= 0:
        pr.append(f"dy sign not preserved (sum {sum(dys):.1f}, positives {sum(1 for d in dys if d > 0)})")
    if clicks(ev):
        pr.append(f"{len(clicks(ev))} click events during scroll")
    return verdict(pr, f"scroll={len(sc)} phases(b/c/e)={cnt(ph_n,1)}/{cnt(ph_n,4)}/{cnt(ph_n,8)} "
                       f"momentum(b/c/e)={cnt(mo_n,1)}/{cnt(mo_n,4)}/{cnt(mo_n,8)} dySum={sum(dys):.1f}", "F5")


def gesture_phases(evs):
    p = [ph(e.get("phase")) for e in evs]
    problems = []
    if not p or p[0] != 1:
        problems.append("first phase is not began")
    if not p or p[-1] != 8:
        problems.append("last phase is not ended (gesture left open)")
    return p, problems


def s5(ev, st):
    mg = of(ev, "magnify")
    pr = []
    p, gp = gesture_phases(mg)
    pr += gp
    total = sum(e.get("magnification", 0) for e in mg)
    if total <= 0.3:
        pr.append(f"magnification sum {total:.3f} <= 0.3")
    if of(ev, "scrollWheel"):
        pr.append("pinch also scrolled")
    if clicks(ev):
        pr.append("pinch produced clicks")
    return verdict(pr, f"magnify={len(mg)} sum={total:.3f}", "F6,F8")


def s6(ev, st):
    ro = of(ev, "rotate")
    pr = []
    p, gp = gesture_phases(ro)
    pr += gp
    total = sum(e.get("gestureRotation", 0) for e in ro)
    if not (22.5 <= total <= 37.5):
        pr.append(f"rotation sum {total:.2f} not within +/-25% of +30")
    if of(ev, "scrollWheel"):
        pr.append("rotate also scrolled")
    if clicks(ev):
        pr.append("rotate produced clicks")
    return verdict(pr, f"rotate={len(ro)} sum={total:.2f} deg", "F7,F8")


def s7(ev, st):
    hv = [m for m in sent_msgs(st, "pencil") if m.get("phase") == "hover"]
    xs = [m["x"] for m in hv]
    ent = [e for e in of(ev, "tabletProximity") if e.get("entering") and e.get("device") == "pen"]
    mv = [e for e in of(ev, "mouseMoved") if e.get("subtype") == "tabletPoint"]
    pr = []
    if not ent:
        pr.append("no tabletProximity entering device=pen")
    if len(mv) < 10:
        pr.append(f"only {len(mv)} tabletPoint mouseMoved (<10 of {len(hv)})")
    elif xs:
        lo, hi = min(e["nx"] for e in mv), max(e["nx"] for e in mv)
        if lo < min(xs) - TOL or hi > max(xs) + TOL or hi - lo < (max(xs) - min(xs)) * 0.6:
            pr.append(f"hover x range {lo:.3f}..{hi:.3f} vs sent {min(xs)}..{max(xs)}")
    if clicks(ev):
        pr.append("hover produced clicks")
    return verdict(pr, f"proximity_enter_pen={len(ent)} hoverMoves={len(mv)}/{len(hv)}", "P7")


def tablet_stroke(ev):
    return [e for e in ev if e.get("type") in ("leftMouseDown", "leftMouseDragged", "leftMouseUp")
            and e.get("subtype") == "tabletPoint"]


def s8(ev, st):
    stroke = tablet_stroke(ev)
    pts = [e for e in stroke if e["type"] != "leftMouseUp" and e.get("pressure") is not None]
    types = {e["type"] for e in stroke}
    pr = []
    for t in ("leftMouseDown", "leftMouseDragged", "leftMouseUp"):
        if t not in types:
            pr.append(f"no tablet {t}")
    if len(pts) < 20:
        pr.append(f"only {len(pts)} tablet pressure samples (<20)")
    ps = [e["pressure"] for e in pts]
    if ps:
        if ps[0] <= 0:
            pr.append(f"first pressure {ps[0]} not > 0")
        if max(ps) < 0.95:
            pr.append(f"max pressure {max(ps):.3f} < 0.95 (saturating?)")
        drops = [ps[i] - ps[i + 1] for i in range(len(ps) - 1) if ps[i + 1] < ps[i] - 0.02]
        if drops:
            pr.append(f"pressure not monotonic ({len(drops)} drops > 0.02, worst {max(drops):.3f})")
    tm = [math.hypot(e.get("tiltX", 0), e.get("tiltY", 0)) for e in pts]
    tmid = sorted(tm)[len(tm) // 2] if tm else 0
    if not (0.35 <= tmid <= 0.80):
        pr.append(f"median tilt magnitude {tmid:.3f} outside 0.35..0.80 (altitude pi/4)")
    rs = [e["rotation"] for e in pts if e.get("rotation") is not None]
    if rs:
        n = max(1, len(rs) // 4)
        early, late = sum(rs[:n]) / n, sum(rs[-n:]) / n
        if max(rs) < 70:
            pr.append(f"rotation max {max(rs):.1f} < 70 deg")
        if late <= early + 30:
            pr.append(f"rotation not rising ({early:.1f} -> {late:.1f})")
    else:
        pr.append("no rotation values in trace")
    ev_txt = (f"samples={len(pts)} pressure={ps[0]:.3f}..{max(ps):.3f} tilt~{tmid:.3f} "
              f"rotation={rs[0]:.1f}..{max(rs):.1f}" if ps and rs else f"samples={len(pts)}")
    return verdict(pr, ev_txt, "P1,P2,P3,P4")


def s9(ev, st):
    prox = of(ev, "tabletProximity")
    er = [e for e in prox if e.get("entering") and e.get("device") == "eraser"]
    leave = [e for e in prox if not e.get("entering")]
    stroke = tablet_stroke(ev)
    pr = []
    if not er:
        pr.append("no tabletProximity entering device=eraser")
    if not leave:
        pr.append("no tabletProximity leave (P7)")
    if len(stroke) < 3:
        pr.append(f"only {len(stroke)} tablet stroke events")
    return verdict(pr, f"eraser_enter={len(er)} leaves={len(leave)} stroke={len(stroke)}", "P5,P7")


def s10(ev, st):
    prox = of(ev, "tabletProximity")
    pe = [e for e in prox if e.get("entering") and e.get("device") == "pen"]
    stroke = tablet_stroke(ev)
    bad = [e for e in prox if e.get("entering") and e.get("device") == "eraser"]
    pr = []
    if not pe:
        pr.append("no tabletProximity entering device=pen (stuck on eraser?)")
    if bad:
        pr.append("eraser proximity in the pen step")
    if len(stroke) < 3:
        pr.append(f"only {len(stroke)} tablet stroke events")
    return verdict(pr, f"pen_enter={len(pe)} stroke={len(stroke)}", "P5")


def s11(ev, st):
    sc = of(ev, "scrollWheel")
    pr = []
    if len(sc) != 1:
        pr.append(f"want exactly 1 scrollWheel, got {len(sc)}")
    elif (sc[0].get("dy") or 0) >= 0:
        pr.append(f"dy {sc[0].get('dy')} not negative")
    if clicks(ev):
        pr.append("legacy scroll produced clicks")
    return verdict(pr, f"scrollWheel={len(sc)} dy={[e.get('dy') for e in sc]}", "W2")


def s12(ev, st):
    pts = [e for e in tablet_stroke(ev) if e.get("rotation") is not None]
    pr = []
    if len(pts) < 10:
        pr.append(f"only {len(pts)} tablet samples with rotation (<10)")
    rs = [e["rotation"] for e in pts]
    bad = [r for r in rs if not (0 <= r < 360)]
    if bad:
        pr.append(f"{len(bad)} rotation values outside 0..360 (e.g. {bad[0]:.1f})")
    if rs:
        n = max(1, len(rs) // 4)
        late = sum(rs[-n:]) / n
        if not (250 <= late <= 290):
            pr.append(f"final rotation {late:.1f} not ~270 (a -90 deg roll)")
    return verdict(pr, f"samples={len(pts)} rotation={min(rs):.1f}..{max(rs):.1f} final~{rs[-1]:.1f}"
                   if rs else f"samples={len(pts)}", "P4")


CHECKS = {"S1": s1, "S2": s2, "S3": s3, "S4": s4, "S5": s5, "S6": s6, "S7": s7,
          "S8": s8, "S9": s9, "S10": s10, "S11": s11, "S12": s12}
IDS = {"S1": "F1,F2", "S2": "F2", "S3": "F3,F4", "S4": "F5", "S5": "F6,F8", "S6": "F7,F8",
       "S7": "P7", "S8": "P1,P2,P3,P4", "S9": "P5,P7", "S10": "P5", "S11": "W2", "S12": "P4"}


def load_steps(sent):
    steps = {}
    for r in sent:
        name = r.get("step")
        if not name or name == "done":
            continue
        s = steps.setdefault(name, {"msgs": [], "start": None, "end": None, "skipped": None})
        if "msg" in r:
            s["msgs"].append(r)
        elif r.get("mark") == "start":
            s["start"] = r["wall"]
        elif r.get("mark") == "end":
            s["end"] = r["wall"]
        elif "skipped" in r:
            s["skipped"] = r["skipped"]
    return steps


def scripted(run):
    sent = load(os.path.join(run, "sent.jsonl"))
    trace = load(os.path.join(run, "trace.jsonl"))
    steps = load_steps(sent)
    lines, nfail = [], 0
    lines.append(f"run: {run}")
    lines.append(f"sent messages: {sum(len(s['msgs']) for s in steps.values())}; trace events: {len(trace)}")
    if not trace:
        lines.append("WARNING: trace.jsonl is empty or missing")
    for name in [f"S{i}" for i in range(1, 13)]:
        s = steps.get(name)
        if s is None:
            lines.append(f"{name}: FAIL  driver never reached this step  [{IDS[name]}]")
            nfail += 1
            continue
        if s["skipped"]:
            lines.append(f"{name}: SKIP  {s['skipped']}  [{IDS[name]}]")
            continue
        if s["start"] is None or s["end"] is None:
            lines.append(f"{name}: FAIL  step did not complete (no start/end mark)  [{IDS[name]}]")
            nfail += 1
            continue
        lo, hi = s["start"] - SLACK_BEFORE, s["end"] + SLACK_AFTER
        win = [e for e in trace if lo <= e.get("wall", -1) <= hi]
        try:
            r = CHECKS[name](win, s)
        except Exception as ex:  # a malformed trace must read as FAIL, not crash
            r = F(f"checker error {type(ex).__name__}: {ex} (window had {len(win)} events)", IDS[name])
        if r.status == "FAIL":
            nfail += 1
        lines.append(f"{name}: {r.status}  {r.ev}  [{r.ids}]  (events in window: {len(win)})")
    lines.append(f"OVERALL: {'FAIL' if nfail else 'PASS'} ({nfail} failing step(s))")
    return lines, nfail


def manual(run):
    trace = load(os.path.join(run, "trace.jsonl"))
    L = [f"hand test summary: {run}", f"trace events: {len(trace)}"]
    if not trace:
        L.append("no trace.jsonl events")
        return L, 1
    ld = of(trace, "leftMouseDown")
    L.append(f"taps (left down, clickCount 1): {sum(1 for e in ld if e.get('clickCount') == 1)}")
    L.append(f"double-click (clickCount >= 2): {sum(1 for e in ld if (e.get('clickCount') or 0) >= 2)}")
    L.append(f"right-click (rightMouseDown): {len(of(trace, 'rightMouseDown'))}")
    sc = of(trace, "scrollWheel")
    fing = [e for e in sc if ph(e.get("phase")) and not ph(e.get("momentumPhase"))]
    mom = [e for e in sc if ph(e.get("momentumPhase"))]
    plain = [e for e in sc if not ph(e.get("phase")) and not ph(e.get("momentumPhase"))]
    L.append(f"scroll: {len(fing)} phased finger events, {len(mom)} momentum events, {len(plain)} without phase")
    mg = of(trace, "magnify")
    L.append(f"magnify: {len(mg)} events, sum {sum(e.get('magnification', 0) for e in mg):.3f}")
    ro = of(trace, "rotate")
    L.append(f"rotate: {len(ro)} events, sum {sum(e.get('gestureRotation', 0) for e in ro):.1f} deg")
    prox = of(trace, "tabletProximity")
    L.append(f"pen proximity enter: {sum(1 for e in prox if e.get('entering') and e.get('device') == 'pen')}, "
             f"leave: {sum(1 for e in prox if not e.get('entering'))}")
    L.append(f"eraser proximity enter: {sum(1 for e in prox if e.get('entering') and e.get('device') == 'eraser')}")
    tp = [e for e in trace if e.get("pressure") is not None and e.get("subtype") == "tabletPoint"]
    L.append(f"tablet points: {len(tp)}; max pressure: {max((e['pressure'] for e in tp), default=0):.3f}")
    tl = [math.hypot(e.get("tiltX", 0), e.get("tiltY", 0)) for e in tp]
    L.append(f"max |tilt|: {max(tl, default=0):.3f}")
    rs = [e["rotation"] for e in tp if e.get("rotation") is not None]
    L.append(f"tablet rotation range: {min(rs):.1f}..{max(rs):.1f} deg" if rs else "tablet rotation range: none")
    return L, 0


def main():
    args = sys.argv[1:]
    is_manual = "--manual" in args
    args = [a for a in args if a != "--manual"]
    if len(args) != 1:
        print(__doc__)
        return 2
    run = args[0]
    lines, nfail = manual(run) if is_manual else scripted(run)
    text = "\n".join(lines) + "\n"
    with open(os.path.join(run, "report.txt"), "w") as f:
        f.write(text)
    print(text, end="")
    return 1 if nfail else 0


if __name__ == "__main__":
    sys.exit(main())
