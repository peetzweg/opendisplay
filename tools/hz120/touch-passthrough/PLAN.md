# Touch passthrough: real touch events in debug Chrome

Written before the code (2026-12-02), after a spike on the user's staging 3D
viewer (`spike.mjs`).

**Spike result.** Trusted touches injected with `Input.dispatchTouchEvent`,
with touch emulation on, gave mobile behaviour: tap, double tap, hold,
two-finger pan, and, at finger-like speed (1.2 s), one-finger drag
(rotate) and pinch (zoom). A 0.4 s drag or pinch did not register. The
viewer's canvas has `touch-action: none`.

## How it works

1. **Launcher.** The user starts Chrome with `chrome-touch.sh`: a separate
   profile with the DevTools port on 127.0.0.1:9222.
2. **Mac connects.** `Mac/ChromeTouchBridge.swift` connects to that port,
   attaches to every page, and turns on touch emulation
   (`maxTouchPoints` 10).
3. **Regions.** Every 250 ms the bridge finds the frontmost debug-Chrome
   window's visible tab and its viewport on screen, plus the windows in front
   of it. The Mac sends these to each receiver that asked for them, as
   `touchRegions`, normalized to that receiver's display.
4. **The iPad decides per gesture.** When the first finger lands, inside an
   include rect and outside every exclude rect, the whole gesture is
   passthrough. Every finger goes raw as `touches` frames until the last one
   lifts, and no local gesture rules or recognizers run. Anywhere else,
   touch works as before.
5. **The Mac checks again and injects.** At the start of a sequence the Mac
   re-checks that the debug-Chrome tab is really topmost under the first
   finger. If it is, it fixes the target tab for the whole sequence and
   injects trusted touches with `Input.dispatchTouchEvent`. If it isn't, it
   drops the sequence and pushes fresh regions.

The Pencil is not part of passthrough. In Draw mode Chrome already reports
it as `pointerType: "pen"` with pressure. In Scroll mode it follows the
finger rules.

## Wire (additive, pv stays 3)

- **iPad hello.** `features: ["touchRegions"]`. The Mac sends
  `touchRegions` only to receivers that list it. The App Store app, the Mac
  receiver and Android never get it.
- **`touchRegions`, Mac → iPad.**
  `{include: [[x, y, w, h], …], exclude: [[x, y, w, h], …]}`, normalized
  0..1 to the receiver's display, top-left origin. Sent when the regions
  change; `include` is empty when there is nothing to touch.
- **`touches`, iPad → Mac.** Only if `welcome.input` has `"touches"`.
  - Shape: `{phase: "began" | "moved" | "ended" | "cancelled", points: [{id, x, y, r, f}, …]}`.
  - `points` is **every finger still down after this change**: normalized
    `x`, `y`; `r` is the radius in points; `f` is force 0..1. It is empty
    after the last lift.
  - `began`: a finger was added. `ended`: a finger lifted. `cancelled`:
    abort the sequence.
- **CDP mapping on the Mac** (corrected after the bridge was built and
  tested against Chrome 151):
  - Empty points: `touchEnd`, or `touchCancel` for `cancelled`.
  - A new id: `touchStart`.
  - A finger lifting while others stay: `touchEnd` carrying only the lifted
    finger(s) at their last position, then `touchMove` with the rest. A
    `touchMove` that just omits a finger does **not** lift it in Chrome.
  - Otherwise: `touchMove` with the full point list.

## How it could fail

| ID | Failure |
|----|---------|
| T1 | Taps land at the wrong page coordinates. Causes: viewport origin wrong (browser toolbar, side panel, docked DevTools), a page zoom other than 100%, a Retina scale, or a display at negative global coordinates. |
| T2 | Multi-touch is wrong: finger ids get swapped, a finger lifting while another stays ends the whole gesture, or `touches.length` is wrong. |
| T3 | Events reach the wrong tab or window: a background tab, another Chrome window, or a window covering Chrome. |
| T4 | Stale regions: the iPad commits to passthrough, but the tab has moved or is covered. A gesture is injected where the user didn't touch, or goes nowhere with no recovery. |
| T5 | Local gesture rules also run during passthrough: a scroll, magnify or click doubles the touch. |
| T6 | Without debug Chrome (not running, quit mid-gesture, port closed), touch breaks for everything else, or the Mac log fills with reconnects. |
| T7 | The page doesn't see a touch device (`maxTouchPoints` 0): emulation is off, or the page was loaded before the Mac attached and never reloaded. |
| T8 | An old receiver (App Store iPad app, Mac receiver, Android) gets `touchRegions`, or an old Mac gets `touches`. |
| T9 | Latency or coalescing: frames dropped or bunched, so a drag reads as a flick or a pinch doesn't register. The spike showed too-fast gestures fail. |
| T10 | Security: the port is reachable from outside the Mac, or the bridge drives a non-debug Chrome. |

## End-to-end test

`run-passthrough-e2e.sh`. The oracle is the page's own event log: trusted
events, finger counts and `pointerType`.

1. **Setup.** A fake receiver connects with the `touchRegions` feature. A
   separate test Chrome (own profile, port 9333) opens `touch-test.html` on
   the fake receiver's virtual display (that display sits at negative x on
   this Mac). The Mac app points at port 9333 through the `chromeDebugPort`
   default.
2. **Script.** The driver waits for non-empty `touchRegions`, then sends
   `touches` frames for: a tap at the centre; taps near the 4 corners (T1); a
   slow one-finger drag; a two-finger pinch, with distance rising (T2); a
   two-finger pan; one finger lifting while the other keeps moving (T2); a
   hold.
3. **Check.** It reads the page log through CDP and checks each step: trusted
   touch events, the finger counts, and client coordinates within 3 CSS px of
   the expected spot, derived from the region and the page's
   `innerWidth`/`innerHeight`.
4. **Negative run.** The `chromeDebugPort` points at a closed port, so there
   are no regions. The driver sends the same gestures as legacy `touch`, the
   page gets mouse events, and the touch checks must FAIL (oracle check).
5. **Cleanup.** It deletes `host`, `port` and `chromeDebugPort`, quits the
   test Chrome and restarts the Mac app.

**By hand** (the acceptance test), on the user's staging 3D viewer through
the iPad:

- drag to rotate, pinch to zoom, two-finger pan, tap, double tap, hold;
- a corner of the viewer;
- page zoom at 125%;
- a second Chrome window partly over the first;
- touch outside Chrome still working as before.
