import { useCallback, useEffect, useRef, useState, type ReactNode } from "react"

// "How it works", drawn (styles/how.css): three cards, each saying at a
// glance where it runs. A chip names the device; the sender sits on a
// display (a thin bezel and a stand), the receiver is a phone (9:19.5, thin
// bezel, Dynamic Island), and step 3 shows both, joined by the link. Every
// frame starts on the same line and runs off the card's bottom edge.
//
// Every word is the apps' own:
//   - the sender's ContentView, SessionRow and status bar
//     (Mac/OpenSidecarMacApp.swift): the header, "No devices found — …", a
//     device row with "USB · WiFi" and Connect, then "Disconnect" and
//     "1 device connected" (or "Idle");
//   - its status line "Extending to <device> (<w>×<h>)" (Mac/MacSender.swift);
//   - the receiver's IdleView on iPhone (iOS/OpenSidecarPhoneApp.swift) with
//     "Ready to connect" (Shared/StreamReceiver.swift). Its column is lifted a
//     little so the hints show above the card's edge; "Settings & Help" and
//     the shake tip sit below it, as on the phone.
// The connected green is the apps' too: SwiftUI's .green (systemGreen) in
// Mac/OpenSidecarMacApp.swift:1243 and :1173, iOS/OpenSidecarPhoneApp.swift:200
// and MacReceiver/ReceiverPanel.swift:54; Android's IdleView.kt:132 sets the
// same rgb(52, 199, 89).
//
// Each card plays once when scrolled to; a tap plays it again. Under
// reduced motion each shows its finished frame and nothing moves.

// The phone is an iPhone 15 in portrait: its status line prints 1179×2556.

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
const Phone = () => (
  <svg className="hw-glyph" viewBox="0 0 16 16" aria-hidden="true">
    <rect x="4.5" y="1.5" width="7" height="13" rx="1.8" />
    <path d="M7 3.6h2" />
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

/* ---------- Frames: one bezel colour, one radius scale ---------- */

/** A display on a stand; its screen shows the Mac's desktop with a menu bar. */
function Monitor({ children, size }: { children: ReactNode; size: "large" | "small" }) {
  return (
    <span className={`hw-monitor hw-monitor-${size}`}>
      <span className="hw-neck" aria-hidden="true" />
      <span className="hw-monitor-body">
        <span className="hw-screen">
          <span className="hw-menubar" aria-hidden="true"><i /><i /><i /><i /></span>
          {children}
        </span>
      </span>
    </span>
  )
}

/** A phone at 9:19.5 with a thin bezel and the Dynamic Island. */
function PhoneFrame({ children, size }: { children: ReactNode; size: "large" | "small" }) {
  return (
    <span className={`hw-phone hw-phone-${size}`}>
      <span className="hw-phone-screen">
        <span className="hw-island" aria-hidden="true" />
        {children}
      </span>
    </span>
  )
}

/* ---------- Step 1: the sender, on a display, nothing found yet ---------- */

function SenderWindow() {
  return (
    <span className="hw-window">
      <span className="hw-titlebar">
        <Lights />
      </span>
      <span className="hw-head">
        <img src="logo.png" alt="" width="28" height="28" />
        <span className="hw-head-text">
          <b>OpenDisplay</b>
          <small>Your iPads, iPhones and Macs as extra displays</small>
        </span>
      </span>
      <span className="hw-body">
        <span className="hw-label">Devices</span>
        <span className="hw-empty">
          No devices found — plug one in via USB, or open the OpenDisplay app on a device on this WiFi network.
        </span>
        <span className="hw-setting">
          <span>Mode</span>
          <span className="hw-seg">
            <span className="on">Extend</span>
            <span>Mirror</span>
          </span>
        </span>
      </span>
    </span>
  )
}

/* ---------- Step 2: the receiver, on a phone, waiting ---------- */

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

function ReceiverIdle() {
  return (
    <span className="hw-idle-view">
      <span className="hw-statusline" aria-hidden="true">
        <span>9:41</span>
        <span className="hw-battery" />
      </span>
      <img src="logo.png" alt="" width="46" height="46" />
      <b>OpenDisplay</b>
      <span className="hw-status">Ready to connect</span>
      <span className="hw-hints">
        <span><CableIcon />Plug in the USB cable and open OpenDisplay on your computer</span>
        <span><WifiIcon />Or pick this iPhone under WiFi in OpenDisplay on your computer</span>
        <span><PlayIcon />Keep this app open. Streaming starts automatically.</span>
      </span>
    </span>
  )
}

/* ---------- Step 3: both, joined by the link ---------- */

function ConnectWindow() {
  return (
    <span className="hw-window hw-window-compact">
      <span className="hw-titlebar">
        <Lights />
        <span className="hw-title">OpenDisplay</span>
      </span>
      <span className="hw-row">
        <span className="hw-dot" />
        <span className="hw-what">
          <b>iPhone</b>
          <span className="hw-swap">
            <small className="hw-found">USB · WiFi</small>
            <small className="hw-live">USB · Extending to iPhone (1179×2556)</small>
          </span>
        </span>
        <span className="hw-swap hw-row-btn">
          <span className="hw-btn hw-connect">Connect</span>
          <span className="hw-btn hw-disconnect">Disconnect</span>
        </span>
      </span>
      <span className="hw-statusbar">
        <span className="hw-dot hw-dot-bar" />
        <span className="hw-swap">
          <span className="hw-idle">Idle</span>
          <span className="hw-connected">1 device connected</span>
        </span>
      </span>
    </span>
  )
}

function Connecting() {
  return (
    <span className="hw-both">
      <Monitor size="small">
        <ConnectWindow />
      </Monitor>
      <span className="hw-link" aria-hidden="true">
        <span className="hw-link-line" />
        <span className="hw-link-label">USB<br />or WiFi</span>
      </span>
      <PhoneFrame size="small">
        <span className="hw-ready">
          <img src="logo.png" alt="" width="24" height="24" />
          <span className="hw-status">Ready to connect</span>
        </span>
        {/* Connected: the Mac's desktop, extended onto it, with its pointer. */}
        <span className="hw-desktop" aria-hidden="true">
          <span className="hw-menubar"><i /><i /><i /></span>
          <span className="hw-doc">
            <Lights />
            <span className="hw-lines"><i /><i /><i /><i /></span>
          </span>
          <svg className="hw-pointer" viewBox="0 0 24 24">
            <path d="M5 2.5v17.2l4.6-4.3 2.9 6.7 2.9-1.3-2.8-6.6H19L5 2.5z" fill="#000" stroke="#fff" strokeWidth="1.5" strokeLinejoin="round" />
          </svg>
        </span>
      </PhoneFrame>
    </span>
  )
}

/**
 * One step's card. It plays once when scrolled to; a tap plays it again.
 * "Playing" flips a data attribute that CSS transitions follow, so a replay
 * mid-way retargets from where things are instead of jumping.
 */
function StepStage({ label, chip, children, kind }: { label: string; chip: ReactNode; children: ReactNode; kind: string }) {
  const ref = useRef<HTMLButtonElement>(null)
  const reduced = usePrefersReducedMotion()
  const seen = useSeen(ref)
  // SSR and no-JS get the finished frame ("done"); the client starts at the
  // beginning and plays once the card is in view.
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
          <Monitor size="large">
            <SenderWindow />
          </Monitor>
        </StepStage>
        <span className="step-n">01 · On your computer</span>
        <h3>Sender</h3>
        <p>Install this on the computer whose desktop you want to extend.</p>
        <p className="step-for">macOS 14+ · Linux (beta)</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
        <StepStage label="Receiver, on the extra display" kind="receiver" chip={<><Phone />iPad · iPhone · Android · Mac · Linux (beta)</>}>
          <PhoneFrame size="large">
            <ReceiverIdle />
          </PhoneFrame>
        </StepStage>
        <span className="step-n">02 · On the extra display</span>
        <h3>Receiver</h3>
        <p>Install one on the device you want to use as your extra display.</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 2 } as React.CSSProperties}>
        <StepStage label="USB or WiFi, between the two" kind="connect" chip={<><Laptop />Mac<Arrow /><Phone />iPhone</>}>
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
