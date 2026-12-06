# Touch and Apple Pencil: failure modes and end-to-end test plan

Written before the code (2026-12-02). Every check in the scripted run and the
hand test below exists to catch one of these.

## How it could fail

### Touch (upstream PR #420, never run on an iPad before)

| ID | Failure |
|----|---------|
| F1 | A tap clicks at the wrong place (normalized→screen mapping, letterbox, rotation). |
| F2 | A tap turns into a drag or scroll; a double tap arrives as two single clicks (clickCount stays 1). |
| F3 | A long press gives no right-click, or a stray left-click first. |
| F4 | A two-finger tap gives no right-click, or also clicks or scrolls. |
| F5 | One-finger scroll carries no phases (no rubber-band), momentum never starts or never ends, direction is inverted, or scrolling clicks what is under the finger. |
| F6 | Pinch: no magnify events on this macOS (private CGEvent fields), wrong sign, or a gesture left open (began without ended). |
| F7 | Rotate (new): no rotate events (wrong private field), sign inverted (UIKit is clockwise-positive radians, NSEvent counterclockwise-positive degrees), or left open. |
| F8 | Pinch, rotate and two-finger scroll fight: one steals the others' touches, or a pinch also scrolls. |
| F9 | The new "one-finger drag scrolls" setting, when off, does not bring back pointer drag. |
| F10 | Pointer handoff: the real mouse is not restored or the cursor jumps. |

### Apple Pencil

| ID | Failure |
|----|---------|
| P1 | Pressure saturates early: `force` is clamped at 1.0, but a Pencil reaches ~4.17 (`maximumPossibleForce`). This bug exists today. |
| P2 | Pressure is 0 on the first sample (dots vanish) or not monotonic for a steady ramp. |
| P3 | Tilt on the wrong axis or with the wrong sign. |
| P4 | Barrel roll (new): wrong units (radians vs degrees), a neutral offset, or a non-Pro Pencil reading as rotated. |
| P5 | Eraser toggle (new): proximity does not report `pointingDeviceType == .eraser`; a toggle mid-stroke corrupts the stroke; the iPad indicator and the Mac disagree (e.g. after a reconnect). |
| P6 | Squeeze toggles twice (began and ended), or squeeze and double-tap interfere. |
| P7 | Hover: the pointer doesn't follow, or proximity never leaves, so apps think the pen is still in range. |
| P8 | Palm rejection: fingers on the glass during a stroke click or scroll. |
| P9 | In one-finger-scroll mode the Pencil scrolls instead of drawing or dragging. |

### Pencil scroll mode (added after the first hand test)

Squeeze switches the Pencil between Scroll mode (it acts like a finger:
drag scrolls with momentum, tap clicks, hold then drag presses) and Draw mode
(tablet). Double-tap stays the eraser. A setting picks the mode the app starts in.

| ID | Failure |
|----|---------|
| P10 | Squeeze switches the mode and also flips the eraser (double effect), or switches twice. |
| P11 | A switch mid-stroke changes the stroke already in progress. |
| P12 | In Scroll mode a resting palm plus the Pencil reads as a two-finger scroll or pinch. Two-finger gestures must be fingers only. |
| P13 | Scroll mode is ignored when "One-finger drag scrolls" is off for fingers. |
| P14 | Hover stops moving the pointer in Scroll mode, or proximity is left open after a scroll. |
| P15 | The start-mode setting is not applied, or the label doesn't match the mode. |

The Mac side of Scroll mode is the `touch` and `scroll` messages S1–S4
already cover. What is new is iPad-side, so the hand test covers it (item 11).

### Protocol

| ID | Failure |
|----|---------|
| W1 | New messages or fields are sent to a Mac that didn't announce them in `welcome.input`. |
| W2 | An App Store (older) iPad app loses something with the new Mac app. |

## Wire additions (additive, pv stays 3)

- `welcome.input` gains `"rotate"` and `"eraser"`.
- `rotate {phase: began|changed|ended|cancelled, rotation: <degrees since the
  previous message, counterclockwise positive>}`. Sent only if `welcome.input`
  has `"rotate"`.
- `pencil` and `proximity` may carry `tool: "pen" | "eraser"`; absent means
  pen. Sent only if `welcome.input` has `"eraser"`.
- `pencil.rotation`: barrel roll in radians (field exists since pv 3, was
  always 0). Now `UITouch.rollAngle` on iPadOS 17.5+, else 0. The Mac posts it
  as `tabletEventRotation` in degrees.

## Scripted run (Mac half, automated)

`run-e2e.sh` pretends to be the iPad. It runs these pieces together:

- **`drive.py`** is a fake receiver. The Mac Dev app dials it through the
  `host`/`port` defaults, and it sends a scripted list of input messages.
- **`recorder`** is a window filling the fake receiver's virtual display. It
  logs every `NSEvent` it receives.
- **`check.py`** matches what was sent with what arrived and writes a report.

The iPad's own gesture rules (when a hold is a right-click and so on) are not
covered here. The hand test covers them.

Artifacts per run, in `tools/hz120/input-e2e/runs/<timestamp>/`:

- `sent.jsonl`: what the driver sent.
- `trace.jsonl`: what the recorder received.
- `canvas.png`: what it drew.
- `report.txt`: PASS or FAIL per step.

### Recorder interface

```
recorder --display <substring of NSScreen.localizedName> --out <dir> [--duration <s>] [--manual]
```

- **Display:** waits up to 30 s for the screen to appear, then opens a borderless
  window covering it, at a level above normal windows, and activates it.
- **Logging:** logs every event to `<out>/trace.jsonl`, one JSON object per line.
- **Drawing:** pen strokes in black at width `1 + 12 × pressure`; eraser strokes
  clear. A HUD shows the last pressure, tilt, rotation and tool.
- **Exit:** on `--duration`, on Esc, or on SIGTERM/SIGINT it writes
  `<out>/canvas.png` and exits 0.
- **`--manual`:** shows the hand-test checklist on the canvas.

Trace line fields (absent when not applicable):

| Field | Meaning |
|-------|---------|
| `wall` | `Date().timeIntervalSince1970`, used to correlate with `sent.jsonl` |
| `type` | `NSEvent.EventType` name: `leftMouseDown`, `rightMouseUp`, `scrollWheel`, `magnify`, `rotate`, `tabletPoint`, `tabletProximity`, `mouseMoved`, `leftMouseDragged`, … |
| `nx`, `ny` | location normalized to the window, 0..1, top-left origin |
| `button`, `clickCount` | as on `NSEvent` |
| `subtype` | `tabletPoint`, `tabletProximity` or `mouse`, for mouse events |
| `pressure`, `tiltX`, `tiltY`, `rotation` | tablet data (`rotation` in degrees) |
| `device` | `pen`, `eraser`, `cursor` or `unknown`, from `pointingDeviceType` on proximity |
| `entering` | `isEnteringProximity` |
| `phase`, `momentumPhase` | raw values of `NSEvent.Phase` |
| `dx`, `dy`, `precise` | `scrollingDeltaX/Y`, `hasPreciseScrollingDeltas` |
| `magnification` | for `magnify` |
| `gestureRotation` | `NSEvent.rotation` for `rotate` |

### Script and what `check.py` asserts

The display is 1600×1000 px at @2 (800×500 pt). Steps are 1 s apart.

| Step | Driver sends | Check | Catches |
|---|---|---|---|
| S1 | tap at (0.25, 0.30): `touch began` + `ended` | one leftMouseDown/Up, clickCount 1, within 0.02 of the point | F1, F2 |
| S2 | two taps 150 ms apart at (0.35, 0.30) | second down has clickCount 2 | F2 |
| S3 | `touch began` + `ended` with `button: "right"` at (0.45, 0.30) | rightMouseDown/Up there, no leftMouseDown in the step | F3, F4 |
| S4 | `scroll` with phase began, 10 × changed (dy −20), ended, then momentum began, 10 × changed, ended | scrollWheel events with those phases and momentum phases, precise deltas, sign preserved, no clicks in the step | F5 |
| S5 | `magnify` began, 10 × changed (`m` +0.05), ended, at (0.5, 0.5) | magnify events began…ended, summed magnification > 0.3 | F6 |
| S6 | `rotate` began, 10 × changed (+3.0), ended | rotate events began…ended, summed rotation ≈ +30 (counterclockwise) | F7 |
| S7 | `proximity` entering (pen), 20 × `pencil hover` across (0.2..0.4, 0.6) | tabletProximity entering with device `pen`; mouseMoved with subtype tabletPoint | P7 |
| S8 | `pencil` down, 30 × move with pressure 0.05→1.0, azimuth 0, altitude π/4, rotation 0→π/2, then up | leftMouseDown/Dragged/Up with subtype tabletPoint; pressure rises monotonically to ≥ 0.95; first pressure > 0; tilt magnitude ≈ 0.5; rotation rises ~0→90° | P1, P2, P3, P4 |
| S9 | `proximity` leave (pen), `proximity` entering with `tool: "eraser"`, a stroke with `tool: "eraser"`, `proximity` leave | tabletProximity entering with device `eraser`; the stroke's tablet points | P5 |
| S10 | `proximity` entering (pen) again, a short stroke, leave | device back to `pen` | P5 |
| S11 | `scroll` without phase (legacy), dy −40 | one scrollWheel event (old receivers still work) | W2 |
| S12 | a stroke rolling the barrel 0 → −π/2 | every rotation in 0..<360, ending ≈ 270° | P4 |

S12 was added after the first hand test: a negative roll of −0.1° reached apps
as 1023.9°, because the tablet rotation field is unsigned. S8 only covered a
positive roll.

## Hand test (iPad half)

Run `run-hand-test.sh`. It puts the recorder in `--manual` mode on the iPad's
virtual display. Then, on the iPad, in order:

1. Tap once, then double tap.
2. Hold one finger still for about half a second and lift: right-click.
3. Two-finger tap: right-click.
4. Drag one finger to scroll, flick, then let it coast.
5. Pinch out, then in.
6. Rotate with two fingers.
7. Pencil: hover without touching, draw a line pressing lightly then hard,
   draw while tilted, roll the barrel while drawing.
8. Double-tap the Pencil (eraser) and erase; squeeze it (back to pen) and draw.
9. Rest your palm while drawing.
10. In the iPad app's settings, turn off "One-finger drag scrolls", then drag
    a finger: it should move or drag the pointer.
11. Squeeze the Pencil: "Pencil: Scroll" shows. Drag with the Pencil to
    scroll, then flick; tap a link; hold still, then drag to select text. Rest
    your palm while scrolling. Squeeze again: "Pencil: Draw" shows, and the
    Pencil draws with pressure.

`check.py --manual` lists which event classes appeared in the hand-test trace.
