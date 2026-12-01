import { useCallback, useEffect, useRef, useState, type ReactNode } from "react"

// "How it works", drawn: the sender's window and the receiver's waiting
// screen, redrawn in HTML with the page's tokens (styles/how.css). Every word
// is the apps' own:
//   - the sender's ContentView and SessionRow (Mac/OpenSidecarMacApp.swift):
//     the header, "No devices found — …", a device row with "USB · WiFi" and
//     Connect, then "Disconnect" and "Disconnect All" once it's live;
//   - its status line "Extending to <device> (<w>×<h>)" (Mac/MacSender.swift);
//   - the receiver's ConnectView (iOS/OpenSidecarPhoneApp.swift) with
//     "Ready to connect" (Shared/StreamReceiver.swift).
//
// Two ways to show it, chosen with ?how= (index.html sets html[data-how]):
//   - "steps" (default): three visuals, each animating once in view; a tap
//     plays it again.
//   - "merged": one visual that plays the three steps as a sequence, with the
//     step labels in sync; once, with a replay.
// Under reduced motion both show their finished frame and nothing moves.

const DEVICE = "iPad"
const PANEL = "1640×2360" // an iPad Air in portrait, as the status line prints it
const PLATFORMS = "iPhone · iPad · Android · Mac · Linux (beta)"

type SenderStage = 0 | 1 | 2 // no device yet · found, with Connect · live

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

/** The sender's window. Stage 0: nothing found; 1: the iPad, with Connect; 2: live. */
function SenderWindow({ stage }: { stage: SenderStage }) {
  return (
    <div className="hw-window" data-stage={stage}>
      <div className="hw-titlebar">
        <Lights />
      </div>
      <div className="hw-head">
        <img src="logo.png" alt="" width="32" height="32" />
        <div className="hw-head-text">
          <b>OpenDisplay</b>
          <small>Your iPads, iPhones and Macs as extra displays</small>
        </div>
        <span className="hw-btn hw-disconnect-all">Disconnect All</span>
      </div>
      <div className="hw-body">
        <div className="hw-label">Devices</div>
        <div className="hw-slot">
          <p className="hw-empty">
            No devices found — plug one in via USB, or open the OpenDisplay app on a device on this WiFi network.
          </p>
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
        </div>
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

/** The receiver. Stage 0: waiting, "Ready to connect"; 1: showing the extended desktop. */
function ReceiverScreen({ stage }: { stage: 0 | 1 }) {
  return (
    <div className="hw-receiver">
      <div className="hw-screen" data-stage={stage}>
        <div className="hw-waiting">
          <img src="logo.png" alt="" width="36" height="36" />
          <b>OpenDisplay</b>
          <span className="hw-status">Ready to connect</span>
          <ul className="hw-hints">
            <li><CableIcon />Plug in the USB cable and open OpenDisplay on your computer</li>
            <li><WifiIcon />Or pick this {DEVICE} under WiFi in OpenDisplay on your computer</li>
            <li><PlayIcon />Keep this app open. Streaming starts automatically.</li>
          </ul>
        </div>
        {/* The extended desktop arrives: the Mac's menu bar and a window. */}
        <div className="hw-desktop" aria-hidden="true">
          <span className="hw-menubar"><i /><i /><i /><i /></span>
          <span className="hw-doc">
            <Lights />
            <span className="hw-lines"><i /><i /><i /><i /><i /></span>
          </span>
          <svg className="hw-pointer" viewBox="0 0 24 24">
            <path d="M5 2.5v17.2l4.6-4.3 2.9 6.7 2.9-1.3-2.8-6.6H19L5 2.5z" fill="#000" stroke="#fff" strokeWidth="1.5" strokeLinejoin="round" />
          </svg>
        </div>
      </div>
      <p className="hw-platforms">{PLATFORMS}</p>
    </div>
  )
}

/* ---------- A · Three steps ---------- */

/**
 * One step's stage. It plays once when scrolled to; a tap plays it again.
 * "Playing" flips a data attribute that CSS transitions follow, so a replay
 * mid-way retargets from where things are instead of jumping.
 */
function StepStage({ label, children, kind }: { label: string; children: ReactNode; kind: string }) {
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
      {children}
    </button>
  )
}

export function HowSteps() {
  return (
    <ol className="steps how-steps-list">
      <li className="step" data-reveal style={{ "--i": 0 } as React.CSSProperties}>
        <StepStage label="Sender" kind="sender">
          <SenderWindow stage={0} />
        </StepStage>
        <span className="step-n" aria-hidden="true">01</span>
        <h3>Sender</h3>
        <p>Install this on the computer whose desktop you want to extend.</p>
        <p className="step-for">macOS 14+ · Linux (beta)</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
        <StepStage label="Receiver" kind="receiver">
          <ReceiverScreen stage={0} />
        </StepStage>
        <span className="step-n" aria-hidden="true">02</span>
        <h3>Receiver</h3>
        <p>Install one on the device you want to use as your extra display.</p>
      </li>
      <li className="step" data-reveal style={{ "--i": 2 } as React.CSSProperties}>
        <StepStage label="USB or WiFi" kind="connect">
          {/* Found, then Connect is pressed and it goes live (CSS, on play). */}
          <SenderWindow stage={1} />
        </StepStage>
        <span className="step-n" aria-hidden="true">03</span>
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

/* ---------- B · Merged ---------- */

// 0: the sender looks · 1: the receiver is ready, the sender finds it ·
// 2: Connect is pressed, it goes live · 3: the desktop is extended.
type Stage = 0 | 1 | 2 | 3
const STAGE_MS: Record<Stage, number> = { 0: 1500, 1: 1700, 2: 1400, 3: 1600 }
const LABELS = [
  { n: "01", title: "Sender", text: "Install this on the computer whose desktop you want to extend.", stages: [0] },
  { n: "02", title: "Receiver", text: "Install one on the device you want to use as your extra display.", stages: [1] },
  { n: "03", title: "USB or WiFi", text: "Plug in the USB cable, or pick the device under WiFi. No IP addresses to type.", stages: [2, 3] },
] as const

export function HowMerged() {
  const ref = useRef<HTMLDivElement>(null)
  const reduced = usePrefersReducedMotion()
  const seen = useSeen(ref)
  // SSR, no-JS and reduced motion: the finished frame. Otherwise it starts at
  // the beginning and plays once, when it's in view.
  const [stage, setStage] = useState<Stage>(3)
  const [running, setRunning] = useState(false)
  const [done, setDone] = useState(true)
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)

  const stop = () => clearTimeout(timer.current)

  const runFrom = useCallback((from: Stage) => {
    stop()
    setDone(false)
    setRunning(true)
    setStage(from)
    const next = (s: Stage) => {
      timer.current = setTimeout(() => {
        if (s === 3) {
          setRunning(false)
          setDone(true)
          return
        }
        const n = (s + 1) as Stage
        setStage(n)
        next(n)
      }, STAGE_MS[s])
    }
    next(from)
  }, [])

  useEffect(() => {
    if (reduced) {
      stop()
      setStage(3)
      setRunning(false)
      setDone(true)
      return
    }
    if (!seen) {
      setStage(0)
      setDone(false)
      return
    }
    runFrom(0)
    return stop
  }, [seen, reduced, runFrom])

  useEffect(() => stop, [])

  // A label jumps to its step (interrupting the sequence); step 3 plays the
  // press and the extended desktop.
  const jump = (i: number) => {
    if (reduced) {
      setStage(LABELS[i].stages[LABELS[i].stages.length - 1] as Stage)
      return
    }
    if (i === 2) return runFrom(2)
    stop()
    setRunning(false)
    setDone(false)
    setStage(LABELS[i].stages[0] as Stage)
  }

  const active = LABELS.findIndex((l) => (l.stages as readonly number[]).includes(stage))
  const senderStage: SenderStage = stage === 0 ? 0 : stage === 1 ? 1 : 2

  return (
    <div className="how-merged-inner" ref={ref} data-reveal>
      <div
        className="hw-stage hw-merged"
        data-stage={stage}
        data-done={done ? "" : undefined}
        data-running={running ? "" : undefined}
        role="img"
        aria-label="OpenDisplay on a Mac finds an iPad running the receiver, connects over USB, and extends the desktop onto it."
      >
        <div className="hw-pair">
          <div className="hw-side hw-side-sender">
            <SenderWindow stage={senderStage} />
          </div>
          <div className="hw-link" aria-hidden="true">
            <span className="hw-link-line" />
            <span className="hw-link-label">USB or WiFi</span>
          </div>
          <div className="hw-side hw-side-receiver">
            <ReceiverScreen stage={stage === 3 ? 1 : 0} />
          </div>
        </div>
        {!running && !reduced && (
          <button type="button" className="hw-replay" onClick={() => runFrom(0)}>
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2.5v3h-3" />
            </svg>
            Replay
          </button>
        )}
      </div>
      <ol className="hw-labels">
        {LABELS.map((l, i) => {
          const state = done ? "done" : i < active ? "done" : i === active ? "active" : "next"
          const ms = (l.stages as readonly number[]).reduce((sum: number, s) => sum + STAGE_MS[s as Stage], 0)
          return (
            <li key={l.n} data-state={state}>
              <button type="button" onClick={() => jump(i)} aria-current={state === "active" ? "step" : undefined}>
                <span className="hw-progress" aria-hidden="true">
                  <i
                    style={{ "--ms": `${state === "active" && running ? ms : 0}ms` } as React.CSSProperties}
                    key={`${state}-${running}`}
                  />
                </span>
                <span className="step-n">{l.n}</span>
                <span className="hw-label-title">{l.title}</span>
                <span className="hw-label-text">{l.text}</span>
              </button>
            </li>
          )
        })}
      </ol>
      <p className="step-for hw-merged-for">
        Sender: macOS 14+ · Linux (beta). Receiver: {PLATFORMS}. Android connects over WiFi; a USB cable isn't supported yet.
      </p>
    </div>
  )
}
