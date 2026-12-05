import { useEffect, useRef, type CSSProperties, type ReactNode } from "react"
import { FIRST, NAME, lit, say, startReach, type Os, type Rx } from "../lib/reachLoop"

// The hero's picture: one sender, many receivers, in both directions.
// The names are the facts: real links to each download card, readable
// before anything moves; they light up with what's on stage, and hovering
// or focusing one plays that pairing. Beside them (under them on narrower
// screens) a small stage in "How it works"'s drawn world plays one setup
// after another, switching in place around the sender in the middle
// (styles/reach.css, lib/reachLoop.ts): receivers rise into the slots
// either side of it and sink away, the sender itself swaps, a window moves
// across, an iPhone Duo unfolds. Each device on stage has its name
// under it. Before a receiver connects it shows its own resting screen;
// connected, the sender's desktop takes it over.
//
// The prerendered frame is the loop's first and the reduced-motion still:
// a Mac extended onto an iPad (sideways) and an Android phone (upright).

type Pair = { name: string; href: string; pair: string }

const SENDERS: Pair[] = [
  { name: "Mac", href: "#dl-mac", pair: "s:mac" },
  { name: "Linux", href: "#dl-linux", pair: "s:linux" },
]

const RECEIVER_NAMES: Pair[] = [
  { name: "iPhone & iPad", href: "#dl-ios", pair: "r:ios" },
  { name: "Android", href: "#dl-android", pair: "r:android" },
  { name: "Mac", href: "#dl-mac-receiver", pair: "r:mac" },
  { name: "Linux", href: "#dl-linux-receiver", pair: "r:linux" },
]

const FIRST_LIT = lit({ sender: FIRST.sender, on: [FIRST.L, FIRST.R].filter((r): r is Rx => !!r) })

function Names({ items }: { items: Pair[] }) {
  return (
    <ul>
      {items.map((p) => (
        <li key={p.href}>
          <a href={p.href} data-pair={p.pair} data-on={FIRST_LIT.has(p.pair) ? "" : undefined}>
            <span className="reach-dot" aria-hidden="true"></span>
            <span className="reach-name">{p.name}</span>
          </a>
        </li>
      ))}
    </ul>
  )
}

/* ---------- What's on the screens ---------- */

/** macOS's menu bar: the Apple, a few menus, the clock. */
const MacBar = () => (
  <span className="rs-mbar"><i /><i /><i /><i /><b /></span>
)
/** Omarchy's top bar: workspaces, the clock, the tray. */
const LinuxBar = () => (
  <span className="rs-lbar"><span className="rs-ws"><i /><i /><i /></span><b /><span className="rs-tray"><i /><i /></span></span>
)

/** A Mac window, carried by the pointer when it moves between screens. */
const MacWin = () => (
  <span className="rs-w">
    <span className="rs-w-top"><i /><i /><i /></span>
    <span className="rs-w-lines"><i /><i /><i /><i /></span>
    <span className="rs-cursor" />
  </span>
)
/** A Hyprland tile: gaps, rounded, a thin border; a terminal in it. */
const Tile = ({ className = "" }: { className?: string }) => (
  <span className={`rs-tile ${className}`}><i /><i /><i /><i /></span>
)

/** The sender's own screen. */
function SenderDesk({ os }: { os: Os }) {
  return os === "mac" ? (
    <span className="rs-own rs-own-mac">
      <MacBar />
      <MacWin />
      <span className="rs-dock"><i /><i /><i /><i /><i /><i /></span>
    </span>
  ) : (
    <span className="rs-own rs-own-linux">
      <LinuxBar />
      <Tile className="rs-tile-a" />
      <Tile className="rs-t" />
    </span>
  )
}

/** The sender's desktop as a receiver shows it (no Dock: that stays home). */
function Desks({ id }: { id: Rx }) {
  return (
    <>
      <span className="rs-desk rs-desk-mac">
        <MacBar />
        {id === "ipad" && <MacWin />}
      </span>
      <span className="rs-desk rs-desk-linux">
        <LinuxBar />
        {(id === "imac" || id === "ipad") && <Tile className="rs-t" />}
      </span>
    </>
  )
}

/** A receiver's resting screen, before anything connects. */
function Idle({ id }: { id: Rx }) {
  if (id === "duo" || id === "ipad")
    return (
      <span className="rs-idle rs-idle-ios">
        <span className="rs-date">Saturday 5</span>
        <span className="rs-clock">9:41</span>
      </span>
    )
  if (id === "android")
    return (
      <span className="rs-idle rs-idle-android">
        <span className="rs-glance"><i /><i /></span>
        <span className="rs-aclock">10:08</span>
        <span className="rs-apps"><i /><i /><i /><i /></span>
        <span className="rs-search" />
      </span>
    )
  return (
    <span className="rs-idle rs-idle-app">
      <img src="logo.png" alt="" width="64" height="64" />
    </span>
  )
}

function Screen({ id, children }: { id: Rx; children?: ReactNode }) {
  return (
    <span className="rs-screen">
      <Idle id={id} />
      <Desks id={id} />
      {children}
    </span>
  )
}

/* ---------- The devices ---------- */

function Device({ id, className = "", children }: { id: Os | Rx; className?: string; children: ReactNode }) {
  const slot = FIRST.L === id ? "L" : FIRST.R === id ? "R" : undefined
  const sender = id === "mac" || id === "linux"
  const on = sender ? FIRST.sender === id : !!slot
  return (
    <span
      className={`rs-dev rs-${id} ${className}`}
      data-dev={id}
      data-at={on ? "on" : "off"}
      data-slot={sender ? undefined : slot ?? "R"}
      data-link={!sender && on ? FIRST.sender : undefined}
    >
      <span className="rs-body">{children}</span>
    </span>
  )
}

function Laptop({ kind, children }: { kind: "mbp" | "linux"; children: ReactNode }) {
  return (
    <>
      <span className="rs-lid">
        <span className="rs-screen">{children}</span>
        {kind === "mbp" ? <span className="rs-notch" /> : <span className="rs-cam" />}
      </span>
      <span className="rs-deck" />
    </>
  )
}

/** The iPhone Duo (styles/reach.css): the half that stays, and the leaf
 * that turns over, the folded phone on its front, the inner screen's
 * other half on its back. */
function Duo() {
  const inner = (
    <span className="rs-half">
      <span className="rs-inner">
        <span className="rs-idle rs-idle-duo" />
        <Desks id="duo" />
      </span>
    </span>
  )
  return (
    <span className="rs-fold">
      <span className="rs-duo-r">{inner}</span>
      <span className="rs-leaf">
        <span className="rs-face rs-face-out">
          <span className="rs-screen">
            <Idle id="duo" />
            <span className="rs-hole" />
          </span>
        </span>
        <span className="rs-face rs-face-in">{inner}</span>
      </span>
    </span>
  )
}

function Scene() {
  const cap = (slot: "L" | "S" | "R") => {
    const id = slot === "S" ? FIRST.sender : FIRST[slot]
    return (
      <span className={`rs-cap rs-cap-${slot}`} data-on={id ? "" : undefined}>
        {id ? NAME[id] : ""}
      </span>
    )
  }
  return (
    <span className="rs-box">
      <span className="rs-say"><span className="rs-say-text">{say(FIRST)}</span></span>
      <span className="rs-floor" />
      <span className="rs-layer rs-layer-r">
        <Device id="ipad">
          <span className="rs-slab">
            <Screen id="ipad" />
            <span className="rs-cam" />
          </span>
        </Device>
        <Device id="android" className="rs-phone">
          <span className="rs-slab">
            <Screen id="android"><span className="rs-hole" /></Screen>
          </span>
        </Device>
        <Device id="duo">
          <Duo />
        </Device>
        <Device id="imac">
          <span className="rs-panel">
            <Screen id="imac" />
          </span>
          <span className="rs-chin" />
          <span className="rs-neck" />
          <span className="rs-foot" />
        </Device>
        <Device id="linuxrx" className="rs-laptop rs-black">
          <Laptop kind="linux"><Screen id="linuxrx" /></Laptop>
        </Device>
      </span>
      <span className="rs-layer rs-layer-s">
        <Device id="mac" className="rs-sender rs-laptop">
          <Laptop kind="mbp"><SenderDesk os="mac" /></Laptop>
        </Device>
        <Device id="linux" className="rs-sender rs-laptop rs-black">
          <Laptop kind="linux"><SenderDesk os="linux" /></Laptop>
        </Device>
      </span>
      {cap("L")}
      {cap("S")}
      {cap("R")}
    </span>
  )
}

export default function PlatformPanel() {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!ref.current) return
    return startReach(ref.current)
  }, [])

  return (
    <div className="reach" ref={ref} style={{ "--i": 10 } as CSSProperties} data-w="home" data-t="home" data-wdir="L" data-tdir="L" data-tto="imac">
      <div className="reach-names">
        <div className="reach-group">
          <p className="kicker">Sender</p>
          <Names items={SENDERS} />
        </div>
        <div className="reach-group">
          <p className="kicker">Receiver</p>
          <Names items={RECEIVER_NAMES} />
        </div>
      </div>
      <div className="reach-scene" aria-hidden="true">
        <Scene />
      </div>
    </div>
  )
}
