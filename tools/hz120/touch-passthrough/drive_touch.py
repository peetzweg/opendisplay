#!/usr/bin/env python3
"""Fake receiver for the touch-passthrough E2E: plays steps P1-P8.

    python3 -I drive_touch.py --port P --out <run dir> [--mode touches|legacy]
                              [--wait-ready <file>] [--regions-timeout 30]

Reuses the framing/handshake/pinger of ../input-e2e/drive.py (imported, not
copied). Differences: the hello carries features ["touchRegions"], and we keep
the latest Mac->receiver `touchRegions`.

--mode touches  wait (regions-timeout s, started after --wait-ready) for a
                welcome whose input has "touches" AND a touchRegions with a
                non-empty include; then send `touches` frames, positions
                normalized inside the first include rect.
--mode legacy   negative run: same gestures as legacy single-finger `touch`
                messages (first finger only; two-finger steps send nothing),
                over the whole display, no waiting for regions.

Every frame sent is logged to <out>/sent.jsonl with step marks (drive.py
style). Exit 0 done, 1 connection lost, 2 timeout / not announced.
"""
import argparse
import json
import os
import sys
import threading
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "input-e2e"))
import drive  # noqa: E402

MOVE_DT = 0.008
GESTURE_S = 1.2
STEP_GAP = 1.0
log = drive.log


class TouchDriver(drive.Driver):
    def __init__(self, args):
        super().__init__(args)
        self.regions = None
        self.rect = None            # last non-empty include rect
        self.rlock = threading.Lock()
        self.fail = 0
        self.last_xy = (0.5, 0.5)   # legacy: last position of finger 1
        self.multi = False          # legacy: current step needs 2 fingers

    # hello gets the extra feature; everything else is drive.py's.
    def _raw(self, obj):
        if obj.get("type") == "hello":
            obj = dict(obj, features=["touchRegions"])
        super()._raw(obj)

    def on_control(self, p):
        try:
            m = json.loads(p)
        except ValueError:
            return
        if m.get("type") == "touchRegions":
            with self.rlock:
                self.regions = m
                inc = m.get("include") or []
                if inc:
                    self.rect = [float(v) for v in inc[0]]
            with open(os.path.join(self.a.out, "regions.jsonl"), "a") as f:
                f.write(json.dumps({"wall": time.time(), "msg": m}) + "\n")
            log("touchRegions", m)
        super().on_control(p)

    # ---- frames -----------------------------------------------------------
    def region(self):
        with self.rlock:
            return list(self.rect) if self.rect else [0.0, 0.0, 1.0, 1.0]

    def norm(self, u, v):
        rx, ry, rw, rh = self.region()
        return rx + u * rw, ry + v * rh

    def emit(self, phase, fingers):
        """fingers: [(id, u, v)] still down after this change (region-relative)."""
        if self.a.mode == "touches":
            pts = []
            for k, u, v in fingers:
                x, y = self.norm(u, v)
                pts.append({"id": k, "x": round(x, 5), "y": round(y, 5), "r": 10, "f": 0.5})
            self.send({"type": "touches", "phase": phase, "points": pts})
            return
        # legacy: first finger only
        if self.multi:
            return
        if fingers:
            self.last_xy = self.norm(fingers[0][1], fingers[0][2])
        x, y = self.last_xy
        ph = "ended" if phase == "cancelled" else phase
        self.send({"type": "touch", "phase": ph, "x": round(x, 5), "y": round(y, 5)})

    def move(self, a, b, dur, ids):
        """Linear move of fingers a -> b (lists of (u,v)) in ~8 ms frames."""
        n = max(1, int(round(dur / MOVE_DT)))
        for i in range(1, n + 1):
            f = i / n
            self.sleep(MOVE_DT)
            self.emit("moved", [(ids[k], a[k][0] + (b[k][0] - a[k][0]) * f,
                                 a[k][1] + (b[k][1] - a[k][1]) * f) for k in range(len(a))])

    def tap(self, u, v, hold=0.060):
        self.emit("began", [(1, u, v)])
        self.sleep(hold)
        self.emit("ended", [])

    # ---- steps ------------------------------------------------------------
    def p1(self):
        self.tap(0.5, 0.5)

    def p2(self):
        for i, (u, v) in enumerate([(0.08, 0.08), (0.92, 0.08), (0.08, 0.92), (0.92, 0.92)]):
            if i:
                self.sleep(0.25)
            self.tap(u, v)

    def p3(self):
        a, b = (0.3, 0.5), (0.7, 0.5)
        self.emit("began", [(1, *a)])
        self.move([a], [b], GESTURE_S, [1])
        self.emit("ended", [])

    def p4(self):
        a = [(0.45, 0.5), (0.55, 0.5)]
        b = [(0.2, 0.5), (0.8, 0.5)]
        self.emit("began", [(1, *a[0]), (2, *a[1])])
        self.move(a, b, GESTURE_S, [1, 2])
        self.emit("ended", [])

    def p5(self):
        a = [(0.4, 0.3), (0.6, 0.3)]
        b = [(0.4, 0.7), (0.6, 0.7)]
        self.emit("began", [(1, *a[0]), (2, *a[1])])
        self.move(a, b, GESTURE_S, [1, 2])
        self.emit("ended", [])

    def p6(self):
        A, B = (0.3, 0.4), (0.7, 0.4)
        self.emit("began", [(1, *A)])
        self.sleep(0.05)
        self.emit("began", [(1, *A), (2, *B)])
        A2, B2 = (0.3, 0.6), (0.7, 0.6)
        self.move([A, B], [A2, B2], 0.3, [1, 2])
        self.emit("ended", [(2, *B2)])            # A lifts, B stays
        B3 = (0.7, 0.8)
        self.move([B2], [B3], 0.4, [2])
        self.emit("ended", [])

    def p7(self):
        self.tap(0.5, 0.6, hold=0.7)

    def p8(self):
        a, b = (0.5, 0.4), (0.6, 0.4)
        self.emit("began", [(1, *a)])
        self.move([a], [b], 0.2, [1])
        self.emit("cancelled", [])

    STEPS = [("P1", p1, False), ("P2", p2, False), ("P3", p3, False), ("P4", p4, True),
             ("P5", p5, True), ("P6", p6, True), ("P7", p7, False), ("P8", p8, False)]

    # ---- lifecycle --------------------------------------------------------
    def ready_for_touches(self):
        w = self.welcome or {}
        with self.rlock:
            has = bool(self.regions and self.regions.get("include"))
        return "touches" in (w.get("input") or []) and has

    def play(self):
        if self.a.mode == "touches":
            end = time.time() + self.a.regions_timeout
            while not self.ready_for_touches():
                if not self.alive.is_set():
                    raise drive.Lost()
                if time.time() > end:
                    w = self.welcome or {}
                    log("TIMEOUT: welcome.input =", w.get("input"), "regions =", self.regions)
                    self.fail = 2
                    return
                time.sleep(0.05)
            log("regions ready:", self.region())
            self.rec(step="setup", mark="regions", rect=self.region(), welcome_input=self.welcome.get("input"))
            time.sleep(0.3)
        for i, (name, fn, two) in enumerate(self.STEPS):
            self.step = name
            self.multi = two
            if self.a.mode == "legacy" and two:
                log(name, "(legacy: two fingers, nothing sent)")
            else:
                log(name, "rect", self.region())
            self.rec(step=name, mark="start", rect=self.region())
            fn(self)
            self.rec(step=name, mark="end")
            if i < len(self.STEPS) - 1:
                self.sleep(STEP_GAP)
        self.step = "done"
        self.sleep(1.0)


def main():
    p = argparse.ArgumentParser(description="Fake receiver for the touch-passthrough E2E.")
    p.add_argument("--port", type=int, required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--mode", choices=["touches", "legacy"], default="touches")
    p.add_argument("--device", default="E2E Touch Receiver")
    p.add_argument("--wait-ready", help="file whose existence means the test Chrome is up")
    p.add_argument("--regions-timeout", type=float, default=30)
    p.add_argument("--connect-timeout", type=float, default=180)
    p.add_argument("--ready-timeout", type=float, default=120)
    a = p.parse_args()
    os.makedirs(a.out, exist_ok=True)
    d = TouchDriver(a)
    rc = d.run()
    d.sent.close()
    sys.exit(rc or d.fail)


if __name__ == "__main__":
    main()
