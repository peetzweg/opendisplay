import { useRef } from "react"

// The hero's picture: a Mac extending its desktop onto an iPad, drawn in HTML
// with the page's tokens (styles/drawn.css). The OpenDisplay window carries
// the sender's own words: the header and the device row of ContentView in
// Mac/OpenSidecarMacApp.swift, and the status line "Extending to <device>
// (<w>×<h>)" from Mac/MacSender.swift. A window is carried from the Mac onto
// the iPad, the pointer comes along (the receiver draws the cursor), and a
// finger taps it there (touch comes back as a click).
//
// It plays once on arrival, from CSS alone. Touching or clicking the drawing
// plays it again. Nothing moves for anyone who asked for less motion.

function Pointer() {
  return (
    <span className="pointer">
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path
          d="M5 2.5v17.2l4.6-4.3 2.9 6.7 2.9-1.3-2.8-6.6H19L5 2.5z"
          fill="#000"
          stroke="#fff"
          strokeWidth="1.4"
          strokeLinejoin="round"
        />
      </svg>
    </span>
  )
}

function Trip({ where }: { where: "on-mac" | "on-ipad" }) {
  return (
    <span className={`win trip ${where}`}>
      <span className="lights"><b /><b /><b /></span>
      <span className="page"><i /><i /><i /><i /><i /><i /><i /></span>
      <Pointer />
      {where === "on-ipad" && <span className="tap" />}
    </span>
  )
}

function MenuBar() {
  return <span className="menubar"><i /><i /><i /><i /><i /><i /><i /></span>
}

export default function DrawnDisplays() {
  const ref = useRef<HTMLDivElement>(null)

  const replay = () => {
    const el = ref.current
    if (!el || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return
    for (const animation of el.getAnimations({ subtree: true })) {
      // Restart from the top, delay included, but without the wait: start at
      // the moment the pointer arrives.
      animation.cancel()
      animation.currentTime = 1100
      animation.play()
    }
  }

  return (
    <div
      ref={ref}
      className="duo"
      role="img"
      aria-label="Drawing: a Mac running OpenDisplay, extending to an iPad over USB or WiFi. A window is dragged off the Mac's screen onto the iPad."
      onPointerDown={replay}
    >
      <div className="duo-art" aria-hidden="true">
        <span className="mac-lid">
          <span className="mac-screen">
            <MenuBar />
            <span className="win od-win">
              <span className="lights"><b /><b /><b /></span>
              <span className="od-head">
                <img src="logo.png" alt="" width="34" height="34" />
                <span className="flow">
                  <span className="od-title">OpenDisplay</span>
                  <span className="od-sub">Your iPads, iPhones and Macs as extra displays</span>
                </span>
              </span>
              <span className="od-rule" />
              <span className="od-section">Devices</span>
              <span className="od-row">
                <span className="dot" />
                <span className="name">iPad</span>
                <span className="status">USB · Extending to iPad (2360×1640)</span>
              </span>
              <span className="od-mode">
                <span>Mode</span>
                <span className="seg"><span className="on">Extend</span><span>Mirror</span></span>
              </span>
              <span className="od-quality">
                <span>Quality</span>
                <span>Best</span>
              </span>
            </span>
            <Trip where="on-mac" />
          </span>
        </span>
        <span className="mac-base" />

        <span className="ipad">
          <span className="ipad-screen">
            <MenuBar />
            <Trip where="on-ipad" />
          </span>
        </span>

        <svg className="lead" viewBox="0 0 100 51" preserveAspectRatio="none">
          <path d="M66.5 43.4 C 69 47.5, 72.5 47.5, 74.5 43.9" />
        </svg>
        <span className="lead-label">USB or WiFi</span>
      </div>
    </div>
  )
}
