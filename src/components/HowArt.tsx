import { useCallback, useEffect, useRef, useState, type ReactNode } from "react"

// "How it works", drawn (styles/how.css): three stages, each saying at a
// glance where it runs. A chip names the device; the sender is a macOS
// window (traffic lights, title bar), the receiver a full-screen canvas in a
// device's rounded corners, and step 3 shows both, joined by the link.
//
// Every word is the apps' own:
//   - the sender's ContentView, SessionRow and status bar
//     (Mac/OpenSidecarMacApp.swift): the header, "No devices found — …", a
//     device row with "USB · WiFi" and Connect, then "Disconnect" and
//     "1 device connected" (or "Idle");
//   - its status line "Extending to <device> (<w>×<h>)" (Mac/MacSender.swift);
//   - the receiver's ConnectView (iOS/OpenSidecarPhoneApp.swift) with
//     "Ready to connect" (Shared/StreamReceiver.swift).
// The connected green is the apps' too: SwiftUI's .green (systemGreen) in
// Mac/OpenSidecarMacApp.swift:1243 and :1173, iOS/OpenSidecarPhoneApp.swift:200
// and MacReceiver/ReceiverPanel.swift:54; Android's IdleView.kt:132 sets the
// same rgb(52, 199, 89).
//
// Each stage plays once when scrolled to; a tap plays it again. Under
// reduced motion each shows its finished frame and nothing moves.

const DEVICE = "iPad"
const PANEL = "1640×2360" // an iPad Air in portrait, as the status line prints it

function usePrefersReducedMotion() {
  const [reduced, setReduced] = useState(false)
  useEffect(() => {
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)")
    const update = () => setReduced(mq.matches)
    update()
    mq.addEventListener("change", update)
    return () => mq.removeEventListener("change", update)
  }, [])
  return reduced
}

/** True once the element has been well inside the viewport. */
function useSeen(ref: React.RefObject<Element | null>) {
  const [seen, setSeen] = useState(false)
  useEffect(() => {
    const el = ref.current
    if (!el || seen) return
    const io = new IntersectionObserver(
      ([e]) => {
        if (e.isIntersecting) {
          setSeen(true)
          io.disconnect()
        }
      },
      { rootMargin: "0px 0px -20% 0px", threshold: 0.4 }
    )
    io.observe(el)
    return () => io.disconnect()
  }, [ref, seen])
  return seen
}

/* ---------- Glyphs: one outline style, 16px grid, 1.5 stroke ---------- */

const Laptop = () => (
  <svg className="hw-glyph" viewBox="0 0 16 16" aria-hidden="true">
    <rect x="3" y="3.5" width="10" height="7" rx="1.2" />
    <path d="M1.5 12.5h13" />
  </svg>
)
const Tablet = () => (
  <svg className="hw-glyph" viewBox="0 0 16 16" aria-hidden="true">
    <rect x="3.5" y="1.75" width="9" height="12.5" rx="1.8" />
    <path d="M7 12h2" />
  </svg>
)
const Arrow = () => (
  <svg className="hw-glyph hw-glyph-arrow" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M3 8h10M9.5 4.5 13 8l-3.5 3.5" />
  </svg>
)

function Lights() {
  return (
    <span className="hw-lights" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  )
}

/** The device row: found with Connect, then live with Disconnect (CSS, on play). */
function DeviceRow() {
  return (
    <div className="hw-row">
      <span className="hw-dot" />
      <span className="hw-what">
        <b>{DEVICE}</b>
        <span className="hw-swap">
          <small className="hw-found">USB · WiFi</small>
          <small className="hw-live">USB · Extending to {DEVICE} ({PANEL})</small>
        </span>
      </span>
      <span className="hw-swap hw-row-btn">
        <span className="hw-btn hw-connect">Connect</span>
        <span className="hw-btn hw-disconnect">Disconnect</span>
      </span>
    </div>
  )
}

/** Step 1: the sender's window, nothing found yet. */
function SenderWindow() {
  return (
    <div className="hw-window">
      <div className="hw-titlebar">
        <Lights />
      </div>
      <div className="hw-head">
        <img src="logo.png" alt="" width="32" height="32" />
        <div className="hw-head-text">
          <b>OpenDisplay</b>
          <small>Your iPads, iPhones and Macs as extra displays</small>
        </div>
      </div>
      <div className="hw-body">
        <div className="hw-label">Devices</div>
        <p className="hw-empty">
          No devices found — plug one in via USB, or open the OpenDisplay app on a device on this WiFi network.
        </p>
        <div className="hw-setting">
          <span>Mode</span>
          <span className="hw-seg">
            <span className="on">Extend</span>
            <span>Mirror</span>
          </span>
        </div>
        <div className="hw-setting">
          <span>Quality</span>
          <span className="hw-value">Best</span>
        </div>
      </div>
    </div>
  )
}

const CableIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M6 1.5v3M10 1.5v3M4.5 4.5h7v3a3.5 3.5 0 0 1-7 0v-3zM8 11v3.5" />
  </svg>
)
const WifiIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M1.5 6a9.5 9.5 0 0 1 13 0M3.8 8.6a6.2 6.2 0 0 1 8.4 0M6.1 11.1a2.9 2.9 0 0 1 3.8 0" />
    <circle cx="8" cy="13.4" r="0.6" />
  </svg>
)
const PlayIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <circle cx="8" cy="8" r="6.5" />
    <path d="M6.6 5.6v4.8L10.4 8z" />
  </svg>
)

/** Step 2: the receiver, full screen in a device's corners, waiting. */
function ReceiverDevice() {
  return (
    <div className="hw-device">
      <div className="hw-canvas">
        <img src="logo.png" alt="" width="36" height="36" />
        <b>OpenDisplay</b>
        <span className="hw-status">Ready to connect</span>
        <ul className="hw-hints">
          <li><CableIcon />Plug in the USB cable and open OpenDisplay on your computer</li>
          <li><WifiIcon />Or pick this {DEVICE} under WiFi in OpenDisplay on your computer</li>
          <li><PlayIcon />Keep this app open. Streaming starts automatically.</li>
        </ul>
      </div>
    </div>
  )
}

/** Step 3: both. The sender connects; the link lights; the iPad shows the desktop. */
function Connecting() {
  return (
    <div className="hw-both">
      <div className="hw-window hw-window-compact">
        <div className="hw-titlebar">
          <Lights />
          <span className="hw-title">OpenDisplay</span>
        </div>
        <div className="hw-compact-body">
          <DeviceRow />
        </div>
        <div className="hw-statusbar">
          <span className="hw-dot hw-dot-bar" />
          <span className="hw-swap">
            <span className="hw-idle">Idle</span>
            <span className="hw-connected">1 device connected</span>
          </span>
        </div>
      </div>
      <div className="hw-link" aria-hidden="true">
        <span className="hw-link-line" />
        <span className="hw-link-label">USB or WiFi</span>
      </div>
      <div className="hw-device hw-device-landscape">
        <div className="hw-canvas hw-canvas-small">
          <div className="hw-ready">
            <img src="logo.png" alt="" width="22" height="22" />
            <span className="hw-status">Ready to connect</span>
          </div>
          {/* Connected: the Mac's desktop, extended onto it, with its pointer. */}
          <div className="hw-desktop" aria-hidden="true">
            <span className="hw-menubar"><i /><i /><i /><i /></span>
            <span className="hw-doc">
              <Lights />
              <span className="hw-lines"><i /><i /><i /></span>
            </span>
            <svg className="hw-pointer" viewBox="0 0 24 24">
              <path d="M5 2.5v17.2l4.6-4.3 2.9 6.7 2.9-1.3-2.8-6.6H19L5 2.5z" fill="#000" stroke="#fff" strokeWidth="1.5" strokeLinejoin="round" />
            </svg>
          </div>
        </div>
      </div>
    </div>
  )
}

/**
 * One step's stage. It plays once when scrolled to; a tap plays it again.
 * "Playing" flips a data attribute that CSS transitions follow, so a replay
 * mid-way retargets from where things are instead of jumping.
 */
function StepStage({ label, chip, children, kind }: { label: string; chip: ReactNode; children: ReactNode; kind: string }) {
  const ref = useRef<HTMLButtonElement>(null)
  const reduced = usePrefersReducedMotion()
  const seen = useSeen(ref)
  // SSR and no-JS get the finished frame ("done"); the client starts at the
  // beginning and plays once the stage is in view.
  const [phase, setPhase] = useState<"done" | "start" | "play">("done")
  const raf = useRef(0)

  useEffect(() => {
    if (reduced) return setPhase("done")
    setPhase((p) => (p === "done" && !seen ? "start" : p))
  }, [reduced, seen])

  useEffect(() => {
    if (!seen || reduced) return
    raf.current = requestAnimationFrame(() => setPhase("play"))
    return () => cancelAnimationFrame(raf.current)
  }, [seen, reduced])

  const replay = useCallback(() => {
    if (reduced) return
    cancelAnimationFrame(raf.current)
    setPhase("start")
    // Two frames: let "start" paint (without transitions), then play.
    raf.current = requestAnimationFrame(() => {
      raf.current = requestAnimationFrame(() => setPhase("play"))
    })
  }, [reduced])

  return (
    <button
      ref={ref}
      type="button"
      className={`hw-stage hw-stage-${kind}`}
      data-phase={phase}
      onClick={replay}
      aria-label={`${label}: play again`}
    >
      <span className="hw-chip">{chip}</span>
      <span className="hw-art">{children}</span>
    </button>
  )
}

export function HowSteps() {
  return (
    <ol className="steps how-steps-list">
      <li className="step" data-reveal style={{ "--i": 0 } as React.CSSProperties}>
        <StepStage label="Sender, on your computer" kind="sender" chip={<><Laptop />Mac · Linux (beta)</>}>
          <SenderWindow />
        </StepStage>
        <span className="step-n">01 · On your computer</span>
        <h3>Sender</h3>
        <p>Install this on the computer whose desktop you want to extend.</p>
        <p className="step-for">macOS 14+ · Linux (beta)</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
        <StepStage label="Receiver, on the extra display" kind="receiver" chip={<><Tablet />iPad · iPhone · Android · Mac · Linux (beta)</>}>
          <ReceiverDevice />
        </StepStage>
        <span className="step-n">02 · On the extra display</span>
        <h3>Receiver</h3>
        <p>Install one on the device you want to use as your extra display.</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 2 } as React.CSSProperties}>
        <StepStage label="USB or WiFi, between the two" kind="connect" chip={<><Laptop />Mac<Arrow /><Tablet />iPad</>}>
          <Connecting />
        </StepStage>
        <span className="step-n">03 · Between the two</span>
        <h3>USB or WiFi</h3>
        <p>
          Plug in the USB cable, or pick the device under WiFi in OpenDisplay on your Mac (or
          let <code>od-sender</code> find it on Linux). No IP addresses to type.
        </p>
        <p className="step-for">Android connects over WiFi; a USB cable isn't supported yet.</p>
      </li>
    </ol>
  )
}
