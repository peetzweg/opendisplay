import { useCallback, useEffect, useRef, useState, type ReactNode } from "react"

// "How it works", drawn (styles/how.css): a MacBook, an iPad, then both.
//   1. The sender's window on a MacBook (the lid with its notch, thin even
//      bezels, the deck seen edge-on).
//   2. The receiver's waiting screen on an iPad in landscape (thin even
//      bezels, the front camera on the long edge).
//   3. Both, connected: one label goes green, the iPad takes the Mac's
//      desktop, and a cursor drags a window across, off the Mac's screen and
//      onto the iPad's, one desktop over two screens.
// One graphite, one radius scale; steps 1 and 2 start on the same line and
// sit on the card's bottom edge (the iPad runs off it).
//
// Every word is the apps' own:
//   - the sender's ContentView (Mac/OpenSidecarMacApp.swift): the header and
//     "No devices found — …"; its status bar's "Idle" and "1 device
//     connected" (line 1176);
//   - the receiver's IdleView (iOS/OpenSidecarPhoneApp.swift) with
//     "Ready to connect" (Shared/StreamReceiver.swift); on an iPad its hint
//     says "Or pick this iPad under WiFi…".
// The connected green is the apps' too: SwiftUI's .green (systemGreen) in
// Mac/OpenSidecarMacApp.swift:1173 (the status-bar dot) and :1243,
// iOS/OpenSidecarPhoneApp.swift:200, MacReceiver/ReceiverPanel.swift:54;
// Android's IdleView.kt:132 sets the same rgb(52, 199, 89).
//
// Each card plays once when scrolled to; a tap plays it again. Under
// reduced motion each shows its finished frame and nothing moves.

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

function Lights() {
  return (
    <span className="hw-lights" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  )
}

function MenuBar() {
  return <span className="hw-menubar" aria-hidden="true"><i /><i /><i /><i /></span>
}

/* ---------- Frames: one graphite, one radius scale ---------- */

/** A MacBook: the lid (thin even bezels, the notch) and the deck, edge-on. */
function MacBook({ children, size }: { children: ReactNode; size: "large" | "small" }) {
  return (
    <span className={`hw-macbook hw-macbook-${size}`}>
      <span className="hw-lid">
        <span className="hw-screen">
          <span className="hw-notch" aria-hidden="true" />
          {children}
        </span>
      </span>
      <span className="hw-deck" aria-hidden="true" />
    </span>
  )
}

/** An iPad in landscape: thin even bezels, the front camera on the long edge. */
function IPad({ children, size }: { children: ReactNode; size: "large" | "small" }) {
  return (
    <span className={`hw-ipad hw-ipad-${size}`}>
      <span className="hw-camera" aria-hidden="true" />
      <span className="hw-ipad-screen">{children}</span>
    </span>
  )
}

/* ---------- Step 1: the sender, nothing found yet ---------- */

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

/* ---------- Step 2: the receiver, waiting ---------- */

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
      <img src="logo.png" alt="" width="36" height="36" />
      <b>OpenDisplay</b>
      <span className="hw-status">Ready to connect</span>
      <span className="hw-hints">
        <span><CableIcon />Plug in the USB cable and open OpenDisplay on your computer</span>
        <span><WifiIcon />Or pick this iPad under WiFi in OpenDisplay on your computer</span>
        <span><PlayIcon />Keep this app open. Streaming starts automatically.</span>
      </span>
    </span>
  )
}

/* ---------- Step 3: both, the desktop extended ---------- */

/** The macOS arrow, dark with a white edge. */
const Cursor = () => (
  <svg className="hw-cursor" viewBox="0 0 12 17" aria-hidden="true">
    <path d="M1 1v13.4l3.2-3.1 2.2 5.1 2.1-.9-2.2-5H11z" />
  </svg>
)

/**
 * The window being dragged, with the cursor on its title bar. It's drawn on
 * both screens, at the same place in the drawing, and both copies make the
 * same move: each screen clips its own, so mid-way the part still on the
 * Mac and the part already on the iPad read as one window crossing over.
 */
function Dragged({ on }: { on: "mac" | "ipad" }) {
  return (
    <span className={`hw-drag hw-drag-${on}`}>
      <Doc />
      <Cursor />
    </span>
  )
}

function Doc() {
  return (
    <span className="hw-doc">
      <Lights />
      <span className="hw-lines"><i /><i /><i /><i /></span>
    </span>
  )
}

function Extended() {
  return (
    <span className="hw-both">
      {/* The one label: the sender's own status, going green. */}
      <span className="hw-state">
        <span className="hw-dot" />
        <span className="hw-swap">
          <span className="hw-idle">Idle</span>
          <span className="hw-connected">1 device connected</span>
        </span>
      </span>
      <MacBook size="small">
        <span className="hw-wall hw-wall-mac" aria-hidden="true" />
        <MenuBar />
        {/* A window that stays, and the Dock: macOS keeps it on the Mac. */}
        <span className="hw-doc-at hw-doc-stay"><Doc /></span>
        <Dragged on="mac" />
        <span className="hw-dock" aria-hidden="true"><i /><i /><i /><i /><i /></span>
      </MacBook>
      <IPad size="small">
        {/* Waiting, then the Mac's desktop continuing onto it. */}
        <span className="hw-ready" aria-hidden="true">
          <img src="logo.png" alt="" width="22" height="22" />
        </span>
        <span className="hw-desktop" aria-hidden="true">
          <span className="hw-wall hw-wall-ipad" />
          <MenuBar />
          <Dragged on="ipad" />
        </span>
      </IPad>
    </span>
  )
}

/**
 * One step's card. It plays once when scrolled to; a tap plays it again.
 * "Playing" flips a data attribute that CSS transitions follow, so a replay
 * mid-way retargets from where things are instead of jumping.
 */
function StepStage({ label, children, kind }: { label: string; children: ReactNode; kind: string }) {
  const ref = useRef<HTMLButtonElement>(null)
  const reduced = usePrefersReducedMotion()
  const seen = useSeen(ref)
  // SSR and no-JS get the finished frame ("done"); the client starts at the
  // beginning and plays once the card is in view. A card that's already on
  // screen when the app arrives keeps its finished frame (a tap still plays
  // it): resetting it would blink out what the visitor is looking at.
  const [phase, setPhase] = useState<"done" | "start" | "play">("done")
  const raf = useRef(0)
  const kept = useRef<boolean | null>(null)

  useEffect(() => {
    if (kept.current === null) {
      const r = ref.current?.getBoundingClientRect()
      kept.current = !!r && r.bottom > 0 && r.top < window.innerHeight
    }
    if (reduced || kept.current) return setPhase("done")
    setPhase((p) => (p === "done" && !seen ? "start" : p))
  }, [reduced, seen])

  useEffect(() => {
    if (!seen || reduced || kept.current) return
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
      <span className="hw-art">{children}</span>
    </button>
  )
}

export function HowSteps() {
  return (
    <ol className="steps how-steps-list">
      <li className="step" data-reveal style={{ "--i": 0 } as React.CSSProperties}>
        <StepStage label="Sender, on your Mac" kind="sender">
          <MacBook size="large">
            <span className="hw-wall" aria-hidden="true" />
            <MenuBar />
            <SenderWindow />
          </MacBook>
        </StepStage>
        <span className="step-n">01 · On your Mac</span>
        <h3>Sender</h3>
        <p>Install this on the computer whose desktop you want to extend.</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
        <StepStage label="Receiver, on your iPad" kind="receiver">
          <IPad size="large">
            <ReceiverIdle />
          </IPad>
        </StepStage>
        <span className="step-n">02 · On your iPad</span>
        <h3>Receiver</h3>
        <p>Install one on the device you want to use as your extra display.</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 2 } as React.CSSProperties}>
        <StepStage label="Connected, the desktop extended" kind="connect">
          <Extended />
        </StepStage>
        <span className="step-n">03 · Together</span>
        <h3>USB or WiFi</h3>
        <p>
          Plug in the USB cable, or pick the device under WiFi in OpenDisplay on your Mac. No IP
          addresses to type.
        </p>
      </li>
    </ol>
  )
}
