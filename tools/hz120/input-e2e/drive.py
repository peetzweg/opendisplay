#!/usr/bin/env python3
"""Fake OpenDisplay receiver that plays the scripted input steps S1-S12.

    python3 -I drive.py --port P --out <run dir> [--device "E2E Receiver"]
                        [--wait-ready <file>]

The Mac app dials this process (host/port user defaults), we send `hello`,
read its `welcome`, wait for the recorder (--wait-ready file) and then play
the steps of PLAN.md, one second apart. Everything sent after the handshake is
logged to <out>/sent.jsonl so check.py can window the recorder trace by time.

Framing, demux rule and hello shape follow tools/android/mock-receiver.py and
PROTOCOL.md: 4-byte big-endian length, JSON iff len < 32768 and first byte is
'{' and no NUL, anything else is a video frame (discarded here).

Exit 0 after S12 + 1 s, 1 on connection loss before finishing, 2 on timeouts.
"""

import argparse
import json
import math
import os
import socket
import struct
import sys
import threading
import time

STEP_GAP = 1.0
READY_SETTLE = 1.5
MOVE_DT = 0.008     # between touch/pencil moves
CHANGE_DT = 0.030   # between scroll / magnify / rotate changes


def log(*a):
    print("[drive]", *a, flush=True)


def now_ms():
    return int(time.time() * 1000)


def frame(obj):
    p = json.dumps(obj, separators=(",", ":")).encode()
    return struct.pack(">I", len(p)) + p


def is_json_frame(p):
    return len(p) < 32768 and p[:1] == b"{" and b"\x00" not in p


class Lost(Exception):
    pass


class Driver:
    def __init__(self, args):
        self.a = args
        self.conn = None
        self.wlock = threading.Lock()
        self.alive = threading.Event()
        self.welcome = None
        self.welcome_evt = threading.Event()
        self.sent = open(os.path.join(args.out, "sent.jsonl"), "w", buffering=1)
        self.step = None
        self.video_frames = 0

    # ---- wire -------------------------------------------------------------
    def _raw(self, obj):
        with self.wlock:
            try:
                self.conn.sendall(frame(obj))
            except OSError:
                self.alive.clear()
                raise Lost()

    def hello(self):
        w, h = 1600, 1000
        msg = {"type": "hello", "pixelsWide": w, "pixelsHigh": h, "scale": 2,
               "device": self.a.device, "id": "E2E-RECEIVER-0001", "pv": 3,
               "displayMaxFrameRate": 60,
               "panel": {"pixelsWide": w, "pixelsHigh": h, "scale": 2},
               "videoCaps": [{"codec": "h264", "maxWidth": w, "maxHeight": h,
                              "maxFrameRate": 60}]}
        self._raw(msg)

    def pinger(self):
        while self.alive.is_set():
            time.sleep(2)
            try:
                self._raw({"type": "ping", "t": now_ms()})
            except Lost:
                return

    def reader(self):
        c = self.conn
        buf = bytearray()
        try:
            while self.alive.is_set():
                d = c.recv(1 << 20)
                if not d:
                    break
                buf += d
                while len(buf) >= 4:
                    n = struct.unpack(">I", buf[:4])[0]
                    if len(buf) < 4 + n:
                        break
                    p = bytes(buf[4:4 + n])
                    del buf[:4 + n]
                    if n and is_json_frame(p):
                        self.on_control(p)
                    else:
                        self.video_frames += 1  # discard
        except OSError:
            pass
        self.alive.clear()

    def on_control(self, p):
        try:
            m = json.loads(p)
        except ValueError:
            return
        t = m.get("type")
        if t == "welcome":
            self.welcome = m
            self.welcome_evt.set()
            with open(os.path.join(self.a.out, "welcome.json"), "w") as f:
                json.dump(m, f)
            log("welcome", m)
        elif t == "ping":
            try:
                self._raw({"type": "pong", "t": m.get("t"), "mt": now_ms()})
            except Lost:
                pass

    # ---- logging / sending ------------------------------------------------
    def rec(self, **kw):
        kw["wall"] = time.time()
        self.sent.write(json.dumps(kw, separators=(",", ":")) + "\n")

    def send(self, msg):
        if not self.alive.is_set():
            raise Lost()
        self.rec(step=self.step, msg=msg)
        self._raw(msg)

    def sleep(self, s):
        time.sleep(s)
        if not self.alive.is_set():
            raise Lost()

    # ---- steps ------------------------------------------------------------
    def tap(self, x, y, button=None, hold=0.04):
        m = {"type": "touch", "phase": "began", "x": x, "y": y}
        if button:
            m["button"] = button
        self.send(m)
        self.sleep(hold)
        self.send({"type": "touch", "phase": "ended", "x": x, "y": y})

    def s1(self):
        self.tap(0.25, 0.30)

    def s2(self):
        self.tap(0.35, 0.30)
        self.sleep(0.110)
        self.tap(0.35, 0.30)

    def s3(self):
        self.tap(0.45, 0.30, button="right", hold=0.06)

    def s4(self):
        # Like the iPad app: put the pointer on the gesture first, so the
        # events land in the recorder even if the real mouse moved it away.
        self.send({"type": "touch", "phase": "moved", "x": 0.5, "y": 0.5})
        self.sleep(0.1)
        def sc(phase, dy):
            self.send({"type": "scroll", "dx": 0, "dy": dy, "phase": phase})
        sc("began", -20)
        for _ in range(10):
            self.sleep(CHANGE_DT)
            sc("changed", -20)
        self.sleep(CHANGE_DT)
        sc("ended", 0)
        self.sleep(0.05)
        sc("momentumBegan", -12)
        dy = -12.0
        for _ in range(10):
            self.sleep(CHANGE_DT)
            dy *= 0.85
            sc("momentumChanged", round(dy, 3))
        self.sleep(CHANGE_DT)
        sc("momentumEnded", 0)

    def s5(self):
        # PROTOCOL.md: the pinch applies at the pointer, so move it first.
        self.send({"type": "touch", "phase": "moved", "x": 0.5, "y": 0.5})
        self.sleep(0.1)
        # wire field is `m` (PROTOCOL.md, Mac/MacSender.swift)
        def mg(phase, v):
            self.send({"type": "magnify", "phase": phase, "m": v})
        mg("began", 0.0)
        for _ in range(10):
            self.sleep(CHANGE_DT)
            mg("changed", 0.05)
        self.sleep(CHANGE_DT)
        mg("ended", 0.0)

    def s6(self):
        # Like the iPad app: put the pointer on the gesture first, so the
        # events land in the recorder even if the real mouse moved it away.
        self.send({"type": "touch", "phase": "moved", "x": 0.5, "y": 0.5})
        self.sleep(0.1)
        def ro(phase, v):
            self.send({"type": "rotate", "phase": phase, "rotation": v})
        ro("began", 0.0)
        for _ in range(10):
            self.sleep(CHANGE_DT)
            ro("changed", 3.0)
        self.sleep(CHANGE_DT)
        ro("ended", 0.0)

    def prox(self, entering, x, y, tool=None):
        m = {"type": "proximity", "entering": entering, "x": x, "y": y}
        if tool:
            m["tool"] = tool
        self.send(m)

    def pen(self, phase, x, y, pressure, rotation=0.0, tool=None,
            azimuth=0.0, altitude=math.pi / 4):
        m = {"type": "pencil", "phase": phase, "x": round(x, 5), "y": round(y, 5),
             "pressure": round(pressure, 4), "azimuth": azimuth,
             "altitude": altitude, "rotation": round(rotation, 5)}
        if tool:
            m["tool"] = tool
        self.send(m)

    def s7(self):
        self.prox(True, 0.2, 0.6)
        self.sleep(0.05)
        for i in range(20):
            self.pen("hover", 0.2 + 0.2 * i / 19, 0.6, 0.0)
            self.sleep(MOVE_DT)

    def s8(self):
        n = 30
        x0, x1, y = 0.2, 0.6, 0.7
        self.pen("down", x0, y, 0.05, 0.0)
        for i in range(1, n + 1):
            f = i / n
            self.sleep(MOVE_DT)
            self.pen("move", x0 + (x1 - x0) * f, y, 0.05 + 0.95 * f,
                     rotation=(math.pi / 2) * f)
        self.sleep(MOVE_DT)
        self.pen("up", x1, y, 0.0, rotation=math.pi / 2)

    def stroke(self, tool, y):
        self.pen("down", 0.3, y, 0.4, tool=tool)
        for i in range(1, 9):
            self.sleep(MOVE_DT)
            self.pen("move", 0.3 + 0.02 * i, y, 0.4, tool=tool)
        self.sleep(MOVE_DT)
        self.pen("up", 0.46, y, 0.0, tool=tool)

    def s9(self):
        self.prox(False, 0.6, 0.7, tool="pen")
        self.sleep(0.1)
        self.prox(True, 0.3, 0.8, tool="eraser")
        self.sleep(0.1)
        self.stroke("eraser", 0.8)
        self.sleep(0.1)
        self.prox(False, 0.46, 0.8, tool="eraser")

    def s10(self):
        self.prox(True, 0.3, 0.85, tool="pen")
        self.sleep(0.1)
        self.stroke("pen", 0.85)
        self.sleep(0.1)
        self.prox(False, 0.46, 0.85, tool="pen")

    def s11(self):
        # Like the iPad app: put the pointer on the gesture first, so the
        # events land in the recorder even if the real mouse moved it away.
        self.send({"type": "touch", "phase": "moved", "x": 0.5, "y": 0.5})
        self.sleep(0.1)
        self.send({"type": "scroll", "dx": 0, "dy": -40})

    def s12(self):
        # Barrel roll the other way, 0 -> -pi/2: a negative roll must reach
        # apps as 0..<360 (found by the 2026-12-02 hand test: -0.1 deg showed
        # as 1023.9).
        n = 20
        x0, x1, y = 0.2, 0.5, 0.75
        self.pen("down", x0, y, 0.5, rotation=0.0)
        for i in range(1, n + 1):
            f = i / n
            self.sleep(MOVE_DT)
            self.pen("move", x0 + (x1 - x0) * f, y, 0.5, rotation=-(math.pi / 2) * f)
        self.sleep(MOVE_DT)
        self.pen("up", x1, y, 0.0, rotation=-math.pi / 2)

    STEPS = [
        ("S1", s1, None), ("S2", s2, None), ("S3", s3, "button"),
        ("S4", s4, "scrollPhase"), ("S5", s5, "magnify"), ("S6", s6, "rotate"),
        ("S7", s7, "pencil"), ("S8", s8, "pencil"), ("S9", s9, "eraser"),
        ("S10", s10, "eraser"), ("S11", s11, None), ("S12", s12, "pencil"),
    ]

    def available(self, feature):
        w = self.welcome or {}
        if feature is None:
            return True
        if feature == "pencil":
            return int(w.get("pv", 0) or 0) >= 3
        return feature in (w.get("input") or [])

    def play(self):
        for i, (name, fn, feature) in enumerate(self.STEPS):
            self.step = name
            if not self.available(feature):
                self.rec(step=name, skipped=f"{feature} not announced")
                log(name, "skipped:", feature, "not announced")
            else:
                log(name)
                self.rec(step=name, mark="start")
                fn(self)
                self.rec(step=name, mark="end")
            if i < len(self.STEPS) - 1:
                self.sleep(STEP_GAP)
        self.step = "done"
        self.sleep(1.0)

    # ---- lifecycle --------------------------------------------------------
    def run(self):
        a = self.a
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        srv.bind(("127.0.0.1", a.port))
        srv.listen(1)
        log(f"listening on 127.0.0.1:{a.port}")
        deadline = time.time() + a.connect_timeout
        # Accept until a connection survives to a welcome (the Mac may redial).
        while True:
            srv.settimeout(max(0.1, deadline - time.time()))
            try:
                conn, addr = srv.accept()
            except socket.timeout:
                log("no connection / welcome before timeout")
                return 2
            conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.conn = conn
            self.alive.set()
            self.welcome_evt.clear()
            log("Mac connected from", addr)
            threading.Thread(target=self.reader, daemon=True).start()
            try:
                self.hello()
            except Lost:
                continue
            threading.Thread(target=self.pinger, daemon=True).start()
            while self.alive.is_set() and not self.welcome_evt.is_set():
                if time.time() > deadline:
                    log("no welcome before timeout")
                    return 2
                time.sleep(0.05)
            if self.welcome_evt.is_set():
                break
            log("connection dropped before welcome; waiting for a redial")
        srv.close()

        if a.wait_ready:
            end = time.time() + a.ready_timeout
            while not os.path.exists(a.wait_ready):
                if not self.alive.is_set():
                    return 1
                if time.time() > end:
                    log("ready file never appeared:", a.wait_ready)
                    return 2
                time.sleep(0.05)
        self.sleep_checked(READY_SETTLE)
        try:
            self.play()
        except Lost:
            log("connection lost before the script finished")
            return 1
        log("done; video frames discarded:", self.video_frames)
        return 0

    def sleep_checked(self, s):
        try:
            self.sleep(s)
        except Lost:
            pass


def main():
    p = argparse.ArgumentParser(description="Fake receiver + scripted input for the E2E.")
    p.add_argument("--port", type=int, required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--device", default="E2E Receiver")
    p.add_argument("--wait-ready", help="file whose existence means the recorder is up")
    p.add_argument("--connect-timeout", type=float, default=180)
    p.add_argument("--ready-timeout", type=float, default=120)
    a = p.parse_args()
    os.makedirs(a.out, exist_ok=True)
    d = Driver(a)
    rc = d.run()
    d.sent.close()
    sys.exit(rc)


if __name__ == "__main__":
    main()
