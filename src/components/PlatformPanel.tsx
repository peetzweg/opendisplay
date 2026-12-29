import { useEffect, useRef, type CSSProperties, type ReactNode } from "react"
import { FIRST, NAME, TAKES, startReach, type Os, type Rx } from "../lib/reachLoop"

// The hero's picture: one sender, many receivers, in both directions. A
// stage in "How it works"'s drawn world plays one setup after another,
// switching in place around the sender in the middle (styles/reach.css,
// lib/reachLoop.ts): receivers rise in right beside it, as they'd stand on
// a desk, and sink away; the sender itself swaps; in almost every setup
// the pointer carries a window or a tile across onto a receiver, phones
// too; an iPhone Duo unfolds, an iPad and an iPhone turn together. Before
// a receiver connects it shows its own resting screen; connected, the
// sender's desktop takes it over.
//
// The names live in the scene, nowhere else: under each device on stage,
// "Sender" or "Receiver" over its name, a link to its download card (a tap
// goes there). The drawing itself is hidden from screen readers, which get
// one sentence naming every platform instead; Download is the full list.
//
// The prerendered frame is the loop's first and the reduced-motion still:
// a Mac extended onto an iPad (sideways) and an Android phone (upright).

/** Each device's download card. */
const CARD: Record<Os | Rx, string> = {
  mac: "#dl-mac",
  linux: "#dl-linux",
  ipad: "#dl-ios",
  duo: "#dl-ios",
  android: "#dl-android",
  iphone: "#dl-ios",
  imac: "#dl-mac-receiver",
  linuxrx: "#dl-linux-receiver",
}

const DESCRIPTION = "Senders: Mac, Linux. Receivers: iPhone, iPad, Android, Mac, Linux."

const isSender = (id: Os | Rx): id is Os => id === "mac" || id === "linux"
const slotOf = (id: Os | Rx) => (FIRST.L === id ? "L" : FIRST.R === id ? "R" : undefined)
const onStage = (id: Os | Rx) => (isSender(id) ? FIRST.sender === id : !!slotOf(id))

/* ---------- What's on the screens ---------- */

/** macOS's menu bar: the Apple, a few menus, the clock. */
const MacBar = () => (
  <span className="rs-mbar"><i /><i /><i /><i /><b /></span>
)
/** Omarchy's top bar: workspaces, the clock, the tray. */
const LinuxBar = () => (
  <span className="rs-lbar"><span className="rs-ws"><i /><i /><i /></span><b /><span className="rs-tray"><i /><i /></span></span>
)

/** The pointer, on whatever it's carrying (styles/reach.css shows it on
 * the item named by the stage's data-carry). */
const Cursor = () => <span className="rs-cursor" />
/** The Mac's pointer between items (lib/reachLoop.ts travel): one on each
 * Mac screen, shown while it travels from one item to the next, so it never
 * vanishes and reappears; it hands over to the item's own at the same spot. */
const Pointer = () => (
  <span className="rs-ptr">
    <Cursor />
  </span>
)
/** A Mac document window: the traffic lights (grey), a few lines. */
const MacWin = () => (
  <span className="rs-item rs-w" data-k="doc">
    <span className="rs-w-top"><i /><i /><i /></span>
    <span className="rs-w-lines"><i /><i /><i /><i /></span>
    <Cursor />
  </span>
)
/** A small Mac window, a checklist: 300 points square, so it fits a phone.
 * On a phone a second copy (`fit`) is laid out filling the screen and
 * shows once the window has landed (lib/reachLoop.ts fit): the swap moves
 * no layout, so nothing in the panel shifts. */
const MiniWin = ({ fit }: { fit?: boolean }) => (
  <span className={fit ? "rs-item rs-mini rs-mini-fit" : "rs-item rs-mini"} data-k={fit ? undefined : "mini"} data-fit-of={fit ? "mini" : undefined}>
    <span className="rs-w-top"><i /><i /><i /></span>
    <span className="rs-mini-list"><i /><b /><b /><b /></span>
    <Cursor />
  </span>
)
/** A Hyprland tile: gaps, rounded, a thin border; a terminal in it. */
const Tile = ({ className = "" }: { className?: string }) => (
  <span className={`rs-tile ${className}`}><i /><i /><i /><i /></span>
)
/** A tile the pointer can carry to another monitor (on a receiver, the one
 * it lands as). */
const Carried = ({ className, k }: { className: string; k?: "tc" | "tb" }) => (
  <span className={`rs-item ${className}`} data-k={k}>
    <Tile />
    <Cursor />
  </span>
)

/** The sender's own screen. */
function SenderDesk({ os }: { os: Os }) {
  return os === "mac" ? (
    <span className="rs-own rs-own-mac">
      <MacBar />
      <MacWin />
      <MiniWin />
      <Pointer />
      <span className="rs-dock"><i /><i /><i /><i /><i /><i /></span>
    </span>
  ) : (
    // Hyprland's layout: a tile on the left, two stacked on the right. As
    // c and then b go to other monitors, the rest re-flow into the room
    // (b down the whole right side, then a across the screen).
    <span className="rs-own rs-own-linux">
      <LinuxBar />
      <Tile className="rs-tile-a" />
      <Tile className="rs-tile-a2" />
      <Tile className="rs-tile-b" />
      <Carried className="rs-tb" k="tb" />
      <Carried className="rs-tc" k="tc" />
    </span>
  )
}

/** The sender's desktop as a receiver shows it (no Dock: that stays home),
 * with what can be carried onto it (lib/reachLoop.ts TAKES), drawn at its
 * scale. Turned (`turned`): laid out for the screen on its side, the bar
 * along what is then its top. */
function Desks({ id, turned }: { id: Rx; turned?: boolean }) {
  const takes = TAKES[id]
  const mac = (
    <>
      <MacBar />
      {takes.includes("doc") && !turned && <MacWin />}
      {takes.includes("mini") && <MiniWin />}
      {takes.includes("mini") && <MiniWin fit />}
      {!turned && <Pointer />}
    </>
  )
  return (
    <>
      <span className={`rs-desk rs-desk-mac${turned ? " rs-r" : ""}`}>{mac}</span>
      <span className={`rs-desk rs-desk-linux${turned ? " rs-r" : ""}`}>
        <LinuxBar />
        {!turned && (takes.includes("tc") || takes.includes("tb")) && <Carried className="rs-rt" />}
      </span>
    </>
  )
}

/** A receiver's resting screen, before anything connects. */
function Idle({ id }: { id: Rx }) {
  if (id === "duo" || id === "ipad" || id === "iphone")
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

function Screen({ id, turns, children }: { id: Rx; turns?: boolean; children?: ReactNode }) {
  return (
    <span className="rs-screen">
      <Idle id={id} />
      <Desks id={id} />
      {turns && <Desks id={id} turned />}
      {children}
    </span>
  )
}

/* ---------- The devices ---------- */

function Device({ id, className = "", children }: { id: Os | Rx; className?: string; children: ReactNode }) {
  const sender = isSender(id)
  const on = onStage(id)
  return (
    <span
      className={`rs-dev rs-${id} ${className}`}
      data-dev={id}
      data-at={on ? "on" : "off"}
      data-slot={sender ? undefined : slotOf(id) ?? "R"}
      data-link={!sender && on ? FIRST.sender : undefined}
    >
      <span className="rs-body">{id === "ipad" || id === "iphone" ? <span className="rs-rot">{children}</span> : children}</span>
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

/** A device's name under it, "Sender" or "Receiver" over it: a link to its
 * card for pointer and touch (the scene is hidden from screen readers and
 * out of the tab order; Download has every card). Shown while it's on. */
function Caption({ id }: { id: Os | Rx }) {
  const sender = isSender(id)
  return (
    <a
      className={`rs-cap rs-cap-${id}`}
      href={CARD[id]}
      tabIndex={-1}
      data-cap={id}
      data-slot={sender ? undefined : slotOf(id) ?? "R"}
      data-on={onStage(id) ? "" : undefined}
    >
      <span className="rs-kicker">{sender ? "Sender" : "Receiver"}</span>
      <span className="rs-cap-name">{NAME[id]}</span>
    </a>
  )
}

const ALL: (Os | Rx)[] = ["mac", "linux", "ipad", "android", "iphone", "duo", "imac", "linuxrx"]

function Scene() {
  return (
    <span className="rs-box">
      <span className="rs-layer rs-layer-r">
        <Device id="ipad">
          <span className="rs-slab">
            <Screen id="ipad" turns />
            <span className="rs-cam" />
          </span>
        </Device>
        <Device id="android" className="rs-phone">
          <span className="rs-slab">
            <Screen id="android"><span className="rs-hole" /></Screen>
          </span>
        </Device>
        <Device id="iphone" className="rs-phone">
          <span className="rs-slab">
            <Screen id="iphone" turns><span className="rs-island" /></Screen>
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
      {ALL.map((id) => <Caption key={id} id={id} />)}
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
    <div className="reach" ref={ref} style={{ "--i": 10 } as CSSProperties} aria-live="off" data-doc="home" data-mini="home" data-tc="home" data-tb="home" data-carry="doc">
      <p className="sr-only">{DESCRIPTION}</p>
      <div className="reach-scene" aria-hidden="true">
        <Scene />
      </div>
    </div>
  )
}
