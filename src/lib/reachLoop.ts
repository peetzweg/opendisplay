// The hero's reach scene (components/PlatformPanel.tsx, styles/reach.css):
// one sender, many receivers, in both directions. A short loop of setups,
// switching in place around the sender in the middle. Each change is a
// little choreography: what leaves sinks below its line, what arrives rises
// onto it and lands with a small squash, and once it's standing the
// sender's desktop takes over its screen from the sender's side. The
// sender itself swaps by sinking out while the other rises in; the
// receivers that stay let go first and take the new desktop once it's
// there. Within almost every setup the pointer carries something across:
// a Mac window (a document window, or a small checklist window, small
// enough for a phone) or a Hyprland tile, off the sender's screen and onto a
// receiver's, drawn on each at that screen's own scale (a window keeps its
// size in points, and a phone's points are smaller), so it lands smaller
// on a phone; on Linux the tiles left behind re-flow. Before a receiver
// leaves, what's on it comes home. An iPhone Duo arrives folded, at rest,
// and opens like a book before the desktop continues onto its big inner
// screen; and an iPad and an iPhone turn together, one to portrait, the
// other to landscape, their desktops (and the window on one) laying
// themselves out again the right way up.
//
// The first state is the prerendered frame and the reduced-motion still,
// so the loop starts from exactly what's on screen. All motion is CSS
// transitions on transform and opacity keyed to data attributes set here;
// the squash is one short Web Animation. Nothing runs per frame. It waits
// while the scene is offscreen or the tab is hidden. Each device's name
// (its link) comes and goes with it.

export type Os = "mac" | "linux"
export type Rx = "ipad" | "android" | "iphone" | "duo" | "imac" | "linuxrx"
export type Slot = "L" | "R"
/** What the pointer carries between screens: the Mac's document window and
 * its small checklist window ("mini"); Linux's two tiles on the right (c under b). */
export type Item = "doc" | "mini" | "tc" | "tb"
export type State = {
  sender: Os
  L: Rx | null
  R: Rx | null
  /** Which receiver each item is over on (home, on the sender, if none). */
  doc?: Rx
  mini?: Rx
  tc?: Rx
  tb?: Rx
  /** The iPad and the iPhone turned: the iPad to portrait, the iPhone to
   * landscape. */
  rot?: boolean
}
export const ITEMS: Item[] = ["doc", "mini", "tc", "tb"]
const OWNER: Record<Item, Os> = { doc: "mac", mini: "mac", tc: "linux", tb: "linux" }
/** What each receiver can be given (components/PlatformPanel.tsx draws
 * these on its desktops): the document window where it fits, the small
 * window on the phones, a tile wherever Linux sends one. */
export const TAKES: Record<Rx, Item[]> = {
  ipad: ["doc", "tb"],
  android: ["mini", "tc"],
  iphone: ["mini"],
  duo: ["mini"],
  imac: ["tb"],
  linuxrx: ["doc"],
}

export const RECEIVERS: Rx[] = ["ipad", "android", "iphone", "duo", "imac", "linuxrx"]
export const FIRST: State = { sender: "mac", L: "ipad", R: "android" }

export const NAME: Record<Os | Rx, string> = {
  mac: "Mac",
  linux: "Linux",
  ipad: "iPad",
  android: "Android",
  iphone: "iPhone",
  duo: "iPhone Duo",
  imac: "iMac",
  linuxrx: "Linux laptop",
}

type Beat = { state: State; hold?: number }
const LINUX: State = { sender: "linux", L: "ipad", R: "android" }
const DUO: State = { sender: "mac", L: "duo", R: null }
const LAPTOP: State = { sender: "mac", L: "linuxrx", R: null }
const TURNERS: State = { sender: "mac", L: "ipad", R: "iphone" }
const LOOP: Beat[] = [
  { state: FIRST },
  { state: { ...FIRST, doc: "ipad" } },
  { state: { ...FIRST, doc: "ipad", mini: "android" } },
  { state: LINUX },
  { state: { ...LINUX, tc: "android" } },
  { state: { sender: "linux", L: "imac", R: "android", tc: "android" } },
  { state: { sender: "linux", L: "imac", R: "android", tc: "android", tb: "imac" } },
  { state: DUO },
  { state: { ...DUO, mini: "duo" } },
  { state: LAPTOP },
  { state: { ...LAPTOP, doc: "linuxrx" } },
  { state: TURNERS },
  { state: { ...TURNERS, mini: "iphone" } },
  { state: { ...TURNERS, mini: "iphone", rot: true } },
]
/** On a phone the iMac at its true size would show too little of its
 * screen past the panel's side, and a tile (the whole screen) wouldn't fit
 * the part of the iPad that shows: Linux sends its one tile, to Android. */
const LOOP_PHONE: Beat[] = [...LOOP.slice(0, 5), ...LOOP.slice(7)]

/** The first move comes this long after the navigation: just after the
 * hero's entrance (the panel rises in over its first ~1.3s from the first
 * paint), however long the script took to start. Seen later (scrolled to,
 * or back from another tab), it goes on after RESUME. */
const FIRST_HOLD = 1800
const RESUME = 700
const HOLD = 1500

const SLOTS: Slot[] = ["L", "R"]
const RISE = 580 // ms, styles/reach.css: the landing spring
const SINK = 300
const SQUASH_AT = 195 // into the rise: where it first reaches its line
const LET_GO = 160 // a receiver lets go of the desktop, then sinks
const MOVE = 900 // an item's whole trip (MOVE_RUN), and a breath
const CARRY = 260 // the pointer comes to an item before it moves it (Linux)
/** The Mac's pointer travelling to the next item: across the Mac's own
 * screen, or back from a receiver over the seam; then it takes the window
 * (a press) before it moves it. */
const HOP = 560 // the Mac's pointer to the next item on its own screen
const HOP_BACK = 820 // …or back across the seam from a receiver
const GRAB = 200 // its press on the window it takes
/** The small window fitting a phone's screen once it's there, or going
 * back to its own size before it leaves (styles/reach.css: data-fit). */
const FIT = 460 // FIT_RUN, and a beat
const FIT_RUN = 440
const FIT_EASE = "cubic-bezier(0.2, 0.7, 0.3, 1)" // the tiles re-flowing
const UNFOLD = 800 // styles/reach.css: the Duo opening
/** Folded and at rest a moment before it opens. */
const UNFOLD_AT = RISE + 160
const TURN = 720 // the iPad and the iPhone turning

/** Turning a device a quarter-turn on its line: each step of the way, the
 * offset that keeps its lowest corner on the line (never dipping under
 * it, where the stage is clipped), in its own units. w × h: its drawing
 * upright; dir: which way it turns. */
function turnFrames(w: number, h: number, dir: 1 | -1): Keyframe[] {
  const frames: Keyframe[] = []
  for (let deg = 0; deg <= 90; deg += 10) {
    const a = (deg * Math.PI) / 180
    const lift = h / 2 - ((w / 2) * Math.sin(a) + (h / 2) * Math.cos(a))
    // A hair up between the steps, where the corner travels on an arc.
    const y = deg % 90 ? lift - 0.06 : lift
    frames.push({ transform: `translateY(${y.toFixed(3)}em) rotate(${dir * deg}deg)` })
  }
  return frames
}
/** The turning devices: their drawings (styles/reach.css) and directions. */
const TURNS: Partial<Record<Rx, [number, number, 1 | -1]>> = { ipad: [14, 10, -1], iphone: [4.8, 10, 1] }
const reducedQuery = () => window.matchMedia("(prefers-reduced-motion: reduce)")

/* ---------- Carrying an item across: one window, two screens ----------
   The receivers extend the sender's desktop as they stand: a receiver to
   the sender's side continues it sideways, one under it (the stacked
   stage) continues it downwards. So an item crosses where the two screens
   meet: the pointer drags it along a gentle curve to the sender's edge at a
   height (or, stacked, a place along the edge) both screens share, it
   crosses there, its two parts on the two screens at the same height, and
   curves on into place. Each screen draws its part at its own scale (a
   phone's points are smaller), so the part on a phone is smaller; that
   step at the edge is real. Coming home is the same, the other way. */

type Box = { l: number; t: number; r: number; b: number }
type Pt = [number, number] // [along the crossing, across it]
const boxOf = (el: Element): Box => {
  const r = el.getBoundingClientRect()
  return { l: r.left, t: r.top, r: r.right, b: r.bottom }
}
const union = (bs: Box[]): Box => bs.reduce((a, b) => ({ l: Math.min(a.l, b.l), t: Math.min(a.t, b.t), r: Math.max(a.r, b.r), b: Math.max(a.b, b.b) }))
const clip = (a: Box, c: Box): Box => ({ l: Math.max(a.l, c.l), t: Math.max(a.t, c.t), r: Math.min(a.r, c.r), b: Math.min(a.b, c.b) })
/** A quadratic curve from a to b, leaving or arriving level (control c),
 * as points. */
const curve = (a: Pt, c: Pt, b: Pt, n = 8): Pt[] =>
  Array.from({ length: n + 1 }, (_, i) => {
    const t = i / n
    const u = 1 - t
    return [u * u * a[0] + 2 * u * t * c[0] + t * t * b[0], u * u * a[1] + 2 * u * t * c[1] + t * t * b[1]] as Pt
  })
const length = (ps: Pt[]) => ps.slice(1).reduce((s, p, i) => s + Math.hypot(p[0] - ps[i][0], p[1] - ps[i][1]), 0)

/** One end of a trip: its copies, where the first rests, its screen (the
 * part in view) and that screen's menu bar. */
export type Side = { items: HTMLElement[]; rest: Box; screen: Box; bar: number }
export const MOVE_RUN = 860
const MOVE_EASE = "cubic-bezier(0.45, 0, 0.25, 1)"

/** Plays one item's trip from `from` to `to` (each: its copies there, the
 * screen they're on and its menu bar's height). The animations' id says
 * where in the trip the crossing's middle is and on which axis the two
 * parts line up ("y" side by side, "x" stacked), for pnpm check. */
export function carryAcross(from: Side, to: Side, opts: { duration?: number; id?: string; fill?: FillMode } = {}) {
  const f = from.rest
  const t = to.rest
  const fs = from.screen
  const ts = to.screen
  const stacked = ts.t >= fs.b - 1 || fs.t >= ts.b - 1
  // [along, across]: x then y side by side; y then x stacked.
  const P = (b: Box) => (stacked ? { lo: b.t, hi: b.b, xlo: b.l, xhi: b.r } : { lo: b.l, hi: b.r, xlo: b.t, xhi: b.b })
  const F = P(f), T = P(t), FS = P(fs), TS = P(ts)
  const dir = TS.lo + TS.hi > FS.lo + FS.hi ? 1 : -1
  const fw = F.hi - F.lo, fh = F.xhi - F.xlo, tw = T.hi - T.lo, th = T.xhi - T.xlo
  const fc: Pt = [(F.lo + F.hi) / 2, (F.xlo + F.xhi) / 2]
  const tc: Pt = [(T.lo + T.hi) / 2, (T.xlo + T.xhi) / 2]
  // Where they cross: a height both screens have room for (under the menu
  // bars), as near the straight way as it can be.
  const fb = stacked ? 0 : from.bar
  const tb = stacked ? 0 : to.bar
  let lo = Math.max(FS.xlo + fb + fh / 2, TS.xlo + tb + th / 2)
  let hi = Math.min(FS.xhi - fh / 2, TS.xhi - th / 2)
  if (lo > hi) {
    lo = Math.max(FS.xlo + fb, TS.xlo + tb)
    hi = Math.min(FS.xhi, TS.xhi)
  }
  const y = lo > hi ? (lo + hi) / 2 : Math.min(hi, Math.max(lo, (fc[1] + tc[1]) / 2))
  const se = dir > 0 ? FS.hi : FS.lo
  const re = dir > 0 ? TS.lo : TS.hi
  const p1: Pt = [se - (dir * fw) / 2, y]
  const p2: Pt = [se + (dir * fw) / 2, y]
  const q1: Pt = [re - (dir * tw) / 2, y]
  const q2: Pt = [re + (dir * tw) / 2, y]
  const lead = curve(fc, [fc[0] + (p1[0] - fc[0]) / 2, y], p1)
  const land = curve(q2, [q2[0] + (tc[0] - q2[0]) / 2, y], tc)
  const a = length(lead), c = length(land), x = (fw + tw) / 2
  const total = a + x + c || 1
  const oa = a / total, ob = (a + x) / total
  const at = (ps: Pt[], from0: number, span: number, len: number) => {
    let run = 0
    return ps.map((p, i) => {
      if (i) run += Math.hypot(p[0] - ps[i - 1][0], p[1] - ps[i - 1][1])
      return { p, o: from0 + (len ? (run / len) * span : (i / (ps.length - 1)) * span) }
    })
  }
  const frames = (stops: { p: Pt; o: number }[], rest: Pt): Keyframe[] =>
    stops.map(({ p, o }) => {
      const dx = p[0] - rest[0], dy = p[1] - rest[1]
      const [tx, ty] = stacked ? [dy, dx] : [dx, dy]
      return { offset: Math.min(1, Math.max(0, o)), transform: `translate(${tx.toFixed(2)}px, ${ty.toFixed(2)}px)` }
    })
  const timing: KeyframeAnimationOptions = { duration: opts.duration ?? MOVE_RUN, easing: MOVE_EASE, fill: opts.fill ?? "none", id: `${opts.id ?? "rs-move"} ${((oa + ob) / 2).toFixed(4)} ${stacked ? "x" : "y"}` }
  const leave = frames([...at(lead, 0, oa, a), { p: p2, o: ob }, { p: p2, o: 1 }], fc)
  const arrive = frames([{ p: q1, o: 0 }, { p: q1, o: oa }, ...at(land, ob, 1 - ob, c)], tc)
  // Every copy moves the same way from where it rests (the Duo's two
  // halves draw one screen between them).
  for (const el of from.items) el.animate(leave, timing)
  for (const el of to.items) el.animate(arrive, timing)
}

export function startReach(root: HTMLElement): () => void {
  const scene = root.querySelector<HTMLElement>(".rs-box")
  if (!scene) return () => {}
  const dev = (id: string) => scene.querySelector<HTMLElement>(`[data-dev="${id}"]`)!
  const caption = (id: string) => scene.querySelector<HTMLElement>(`[data-cap="${id}"]`)!

  let steps: number[] = []
  let index = 0
  let next = 0
  let due = 0
  let remaining = FIRST_HOLD
  let onScreen = false
  let visible = !document.hidden
  let reduced = reducedQuery().matches

  // A phone's stage (styles/reach.css) is the one seen closer (--V).
  let started = false
  const phone = () => parseFloat(getComputedStyle(scene).getPropertyValue("--V")) > 0
  const standing = (id: string) => dev(id).dataset.at === "on"
  const slotOf = (id: string) => dev(id).dataset.slot as Slot
  const at = (ms: number, fn: () => void) => steps.push(window.setTimeout(fn, ms))

  /** A device and its name: which side of the sender they stand. */
  const place = (id: string, slot: Slot) => {
    for (const el of [dev(id), caption(id)]) el.dataset.slot = slot
  }

  const squash = (el: HTMLElement) => {
    el.querySelector<HTMLElement>(".rs-body")?.animate(
      [
        { transform: "scale(1, 1)" },
        { transform: "scale(1.035, 0.95)", offset: 0.35 },
        { transform: "scale(0.99, 1.015)", offset: 0.7 },
        { transform: "scale(1, 1)" },
      ],
      { duration: 280, easing: "ease-out" }
    )
  }
  const rise = (id: string, slot?: Slot) => {
    const el = dev(id)
    if (slot) place(id, slot)
    // Let a new place (a jump in `left`, hidden below the line) take effect
    // before the rise, so it rises straight up where it stands.
    void el.offsetWidth
    el.dataset.at = "on"
    caption(id).toggleAttribute("data-on", true)
    window.setTimeout(() => squash(el), SQUASH_AT)
  }
  const sink = (id: string) => {
    dev(id).dataset.at = "off"
    caption(id).toggleAttribute("data-on", false)
  }
  const connect = (id: Rx, os: Os) => {
    dev(id).dataset.link = os
  }
  const disconnect = (id: Rx) => {
    delete dev(id).dataset.link
  }
  /** Who holds an item now (a receiver), and handing it over: the state
   * (styles/reach.css draws each copy where it rests: data-<item> L or R
   * puts the sender's off its screen on that side, data-has puts the
   * receiver's in place), and the trip between (carryAcross). */
  const holder = (k: Item) => RECEIVERS.find((id) => has(id).includes(k))
  const has = (id: Rx) => (dev(id).dataset.has ?? "").split(" ").filter(Boolean)
  const hold = (id: Rx, k: Item, on: boolean) => {
    const keep = has(id).filter((x) => x !== k)
    const now = on ? [...keep, k] : keep
    if (now.length) dev(id).dataset.has = now.join(" ")
    else delete dev(id).dataset.has
  }
  const move = (k: Item, id: Rx, out: boolean) => {
    const own = scene.querySelector<HTMLElement>(`.rs-own-${OWNER[k]} [data-k="${k}"]`)!
    const sel = k === "tc" || k === "tb" ? ".rs-rt" : `[data-k="${k}"]`
    const theirs = [...dev(id).querySelectorAll<HTMLElement>(`.rs-desk ${sel}`)].filter((el) => parseFloat(getComputedStyle(el.closest(".rs-desk")!).opacity) > 0.5)
    // Where each copy rests, measured before the state moves them.
    const copies = [own, ...theirs]
    for (const el of copies) el.style.transform = "none"
    const panel = boxOf(root)
    const bar = (el: Element) => (el.closest(".rs-own, .rs-desk")!.querySelector(".rs-mbar, .rs-lbar") as HTMLElement | null)?.getBoundingClientRect().height ?? 0
    const mine: Side = { items: [own], rest: boxOf(own), screen: clip(boxOf(own.closest(".rs-screen")!), panel), bar: bar(own) }
    const there: Side | null = theirs.length
      ? { items: theirs, rest: boxOf(theirs[0]), screen: clip(id === "duo" ? union([...dev(id).querySelectorAll(".rs-half")].map(boxOf)) : boxOf(theirs[0].closest(".rs-screen")!), panel), bar: bar(theirs[0]) }
      : null
    const plan = there && (() => (out ? carryAcross(mine, there) : carryAcross(there, mine)))
    for (const el of copies) el.style.transform = ""
    if (out) {
      root.setAttribute(`data-${k}`, slotOf(id))
      hold(id, k, true)
    } else {
      hold(id, k, false)
      root.setAttribute(`data-${k}`, "home")
    }
    plan?.()
  }
  const send = (k: Item, id: Rx) => move(k, id, true)
  const bring = (k: Item) => {
    const id = holder(k)
    if (id) move(k, id, false)
    else root.setAttribute(`data-${k}`, "home")
  }
  /** A quarter-turn, on its line (or back). */
  const turn = (id: Rx, on: boolean) => {
    const el = dev(id)
    const [w, h, dir] = TURNS[id]!
    el.toggleAttribute("data-rot", on)
    const frames = turnFrames(w, h, dir)
    el.querySelector<HTMLElement>(".rs-rot")?.animate(on ? frames : frames.reverse(), { duration: TURN, easing: "cubic-bezier(0.45, 0, 0.2, 1)" })
  }

  /* ---------- The Mac's pointer between items ----------
     It never vanishes: from the cursor on what it last carried (on the Mac
     or, over the seam, on a receiver) the travelling pointer (.rs-ptr, one
     on each Mac screen) takes over at the same spot, goes to the next
     item's cursor (across the seam the way an item crosses: carryAcross),
     and hands over to it there. */
  const panelBox = () => boxOf(root)
  const barOf = (el: Element) => (el.closest(".rs-own, .rs-desk")!.querySelector(".rs-mbar, .rs-lbar") as HTMLElement | null)?.getBoundingClientRect().height ?? 0
  const macPtr = () => scene.querySelector<HTMLElement>(".rs-own-mac .rs-ptr")!
  const ptrs = () => [...scene.querySelectorAll<HTMLElement>(".rs-ptr")]
  /** A pointer's arrow: what travels (its pointer is placed, by transform
   * alone so no layout moves, where a trip starts or ends). */
  const arrow = (ptr: HTMLElement) => ptr.firstElementChild as HTMLElement
  /** Puts a pointer (still) where a box is, on its own screen. */
  const placeAt = (ptr: HTMLElement, b: Box) => {
    for (const a of arrow(ptr).getAnimations()) a.cancel()
    ptr.style.transform = "none"
    const p = boxOf(ptr)
    ptr.style.transform = `translate(${(b.l - p.l).toFixed(2)}px, ${(b.t - p.t).toFixed(2)}px)`
  }
  const showPtrs = (on: HTMLElement[]) => {
    for (const el of ptrs()) el.toggleAttribute("data-on", on.includes(el))
    root.dataset.carry = "ptr"
  }
  /** The cursor showing now: on the item last carried (where it rests), or
   * the travelling one. */
  const shownCursor = () => {
    const k = root.dataset.carry
    if (k === "ptr") return macPtr().querySelector<HTMLElement>(".rs-cursor")!
    const id = holder(k as Item)
    const copy = id
      ? [...dev(id).querySelectorAll<HTMLElement>(`.rs-desk-mac [data-k="${k}"], .rs-desk-mac [data-fit-of="${k}"]`)].find((el) => getComputedStyle(el).visibility === "visible" && parseFloat(getComputedStyle(el.closest(".rs-desk")!).opacity) > 0.5)
      : scene.querySelector<HTMLElement>(`.rs-own-mac [data-k="${k}"]`)
    return copy?.querySelector<HTMLElement>(".rs-cursor") ?? null
  }
  /** The pointer goes from where it shows to item k, at home on the Mac. */
  const travel = (k: Item, run: number) => {
    const target = scene.querySelector<HTMLElement>(`.rs-own-mac [data-k="${k}"] .rs-cursor`)!
    const dest = boxOf(target)
    const from = shownCursor()
    const mine = macPtr()
    const rx = from?.closest<HTMLElement>(".rs-desk-mac")
    if (from && rx) {
      // Over the seam: its two parts, each on its screen, cross where the
      // screens meet, as a window does.
      const theirs = rx.querySelector<HTMLElement>(".rs-ptr")!
      placeAt(theirs, boxOf(from))
      placeAt(mine, dest)
      const panel = panelBox()
      const there: Side = { items: [arrow(theirs)], rest: boxOf(arrow(theirs)), screen: clip(boxOf(rx.closest(".rs-screen")!), panel), bar: barOf(theirs) }
      const home: Side = { items: [arrow(mine)], rest: boxOf(arrow(mine)), screen: clip(boxOf(mine.closest(".rs-screen")!), panel), bar: barOf(mine) }
      showPtrs([theirs, mine])
      carryAcross(there, home, { duration: run, id: "rs-ptr", fill: "forwards" })
      return
    }
    // On the Mac: a gentle arc from where it is to the item.
    const start = from ? boxOf(from) : dest
    placeAt(mine, dest)
    showPtrs([mine])
    const dx = start.l - dest.l, dy = start.t - dest.t
    const lift = Math.min(18, Math.hypot(dx, dy) * 0.12)
    const ps = curve([dx, dy], [dx / 2, dy / 2 - lift], [0, 0])
    arrow(mine).animate(ps.map(([x, y], i) => ({ offset: i / (ps.length - 1), transform: `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px)` })), { duration: run, easing: MOVE_EASE, fill: "forwards", id: "rs-hop" })
  }
  /** It takes the window: the pointer's own press. */
  const grab = (k: Item) => {
    root.dataset.carry = k
    for (const el of ptrs()) el.removeAttribute("data-on")
    scene.querySelector<HTMLElement>(`.rs-own-mac [data-k="${k}"] .rs-cursor`)?.animate(
      [{ transform: "scale(1)" }, { transform: "scale(0.86)", offset: 0.4 }, { transform: "scale(1)" }],
      { duration: 220, easing: "ease-out" }
    )
  }
  /** The Mac rising: its pointer rests in the middle of its screen. */
  const park = () => {
    const mine = macPtr()
    const s = boxOf(mine.closest(".rs-screen")!)
    placeAt(mine, { l: (s.l + s.r) / 2, t: (s.t + s.b) / 2, r: 0, b: 0 })
    showPtrs([mine])
  }
  /** The small window fitting the phone's screen, or back to its size: the
   * other copy shows in its place (styles/reach.css: data-fit; no layout
   * moves) and plays from where the first one was, by transform alone (the
   * Linux tiles re-flow the same way): the box grows, its checklist drawn
   * at its own size all the way (counter-scaled), and the pointer holds
   * still where it let go. Dense keyframes keep box and content in step. */
  const fit = (id: Rx, on: boolean, play = true) => {
    const el = dev(id)
    if (el.hasAttribute("data-fit") === on) return
    const shown = () => [...el.querySelectorAll<HTMLElement>(".rs-desk-mac .rs-mini")].filter((c) => getComputedStyle(c).visibility === "visible" && parseFloat(getComputedStyle(c.closest(".rs-desk")!).opacity) > 0.5)
    const parts = (c: HTMLElement) => [c, ...(c.children as unknown as HTMLElement[])]
    for (const c of el.querySelectorAll<HTMLElement>(".rs-desk-mac .rs-mini")) for (const p of parts(c)) for (const a of p.getAnimations()) if (a.id === "rs-fit") a.cancel()
    const from = play && !reduced ? shown() : []
    const before = from.map((c) => ({ desk: c.closest(".rs-desk"), box: c.getBoundingClientRect(), cur: c.querySelector(".rs-cursor")!.getBoundingClientRect() }))
    el.toggleAttribute("data-fit", on)
    if (!before.length) return
    for (const c of shown()) {
      const was = before.find((b) => b.desk === c.closest(".rs-desk"))
      if (!was) continue
      const b0 = was.box
      const b1 = c.getBoundingClientRect()
      const cur = c.querySelector<HTMLElement>(".rs-cursor")!
      const c1 = cur.getBoundingClientRect()
      const kids = [...(c.children as unknown as HTMLElement[])].filter((k) => k !== cur).map((k) => ({ k, ox: k.offsetLeft, oy: k.offsetTop }))
      const box: Keyframe[] = [], cfr: Keyframe[] = [], kfr: Keyframe[][] = kids.map(() => [])
      const n = 16
      for (let j = 0; j <= n; j++) {
        const q = j / n
        const x = b0.left + (b1.left - b0.left) * q, y = b0.top + (b1.top - b0.top) * q
        const sx = (b0.width + (b1.width - b0.width) * q) / b1.width, sy = (b0.height + (b1.height - b0.height) * q) / b1.height
        box.push({ offset: q, transform: `translate(${(x - b1.left).toFixed(2)}px, ${(y - b1.top).toFixed(2)}px) scale(${sx.toFixed(4)}, ${sy.toFixed(4)})` })
        kids.forEach(({ ox, oy }, m) => kfr[m].push({ offset: q, transform: `translate(${(ox / sx - ox).toFixed(2)}px, ${(oy / sy - oy).toFixed(2)}px) scale(${(1 / sx).toFixed(4)}, ${(1 / sy).toFixed(4)})` }))
        const lx = c1.left - b1.left, ly = c1.top - b1.top
        cfr.push({ offset: q, transform: `translate(${((was.cur.left - x) / sx - lx).toFixed(2)}px, ${((was.cur.top - y) / sy - ly).toFixed(2)}px) scale(${(1 / sx).toFixed(4)}, ${(1 / sy).toFixed(4)})` })
      }
      const timing: KeyframeAnimationOptions = { duration: FIT_RUN, easing: FIT_EASE, id: "rs-fit" }
      c.animate(box, timing)
      kids.forEach(({ k }, m) => k.animate(kfr[m], timing))
      cur.animate(cfr, timing)
    }
  }

  /** Out of sight, things go back where they started, without moving. */
  const snap = (fn: () => void) => {
    root.setAttribute("data-snap", "")
    fn()
    void root.offsetWidth
    root.removeAttribute("data-snap")
  }

  /**
   * From what's drawn now to `to`. It reads the stage itself (who's
   * standing where, which screens are connected), so a change that lands
   * mid-way through another (a hover) picks up from there, and nothing is
   * left half-done. Returns how long the change takes.
   */
  /**
   * From what's drawn now to `to`. It reads the stage itself (who's
   * standing where, which screens are connected, who holds what), so
   * nothing is left half-done. Returns how long the change takes.
   */
  const go = (to: State) => {
    steps.forEach(clearTimeout)
    steps = []
    const shows = (id: Rx, os: Os) => dev(id).dataset.link === os
    const wanted = new Map<Rx, Slot>()
    for (const s of SLOTS) if (to[s]) wanted.set(to[s]!, s)
    const senders: Os[] = ["mac", "linux"]
    const swap = senders.some((os) => standing(os) !== (os === to.sender))
    let carrying = root.dataset.carry
    const held = new Map(ITEMS.map((k) => [k, holder(k)]))
    /** The pointer goes to an item, then carries it. On Linux it's on the
     * tile it takes; on the Mac it travels there, from what it last
     * carried, visibly (back over the seam if that's on a receiver), and
     * takes the window. */
    const carry = (k: Item, t: number) => {
      if (carrying === k) return t
      const was = carrying
      carrying = k
      if (OWNER[k] !== "mac") {
        at(t, () => (root.dataset.carry = k))
        return t + CARRY
      }
      const back = !!was && was !== "ptr" && OWNER[was as Item] === "mac" && !!held.get(was as Item)
      const run = back ? HOP_BACK : HOP
      at(t, () => travel(k, run))
      at(t + run, () => grab(k))
      return t + run + GRAB
    }

    // With the same sender, what's out on a screen that's leaving (or
    // isn't wanted there any more) comes home first, one at a time.
    let b = 0
    if (!swap)
      for (const k of ITEMS) {
        const h = held.get(k)
        if (!h || to[k] === h) continue
        // Fitted to a phone, the small window goes back to its size first.
        if (dev(h).hasAttribute("data-fit")) {
          at(b, () => fit(h, false))
          b += FIT
        }
        b = carry(k, b)
        at(b, () => bring(k))
        b += MOVE
        held.set(k, undefined)
      }
    /** Everything else, after that. */
    const later = (ms: number, fn: () => void) => at(b + ms, fn)

    // What's on stage and shouldn't be (or is in the wrong slot) leaves.
    const leaving = RECEIVERS.filter((id) => standing(id) && wanted.get(id) !== slotOf(id))
    for (const id of leaving) {
      later(0, () => disconnect(id))
      later(LET_GO, () => sink(id))
    }
    const staying = [...wanted.keys()].filter((id) => standing(id) && slotOf(id) === wanted.get(id))
    const arriving = [...wanted.keys()].filter((id) => !staying.includes(id))

    // A new sender: what was out goes home, the Duo shuts and the turned
    // devices turn back, where nobody sees.
    const out = swap && ITEMS.some((k) => root.getAttribute(`data-${k}`) !== "home")
    const shut = leaving.includes("duo") && dev("duo").hasAttribute("data-open")
    const unturn = leaving.filter((id) => id in TURNS && dev(id).hasAttribute("data-rot"))
    if (out) for (const k of ITEMS) held.set(k, undefined)
    if (out || shut || unturn.length)
      later(LET_GO + SINK + 40, () =>
        snap(() => {
          if (out) {
            for (const id of RECEIVERS) delete dev(id).dataset.has
            for (const id of RECEIVERS) fit(id, false, false)
            for (const k of ITEMS) root.setAttribute(`data-${k}`, "home")
          }
          if (shut) dev("duo").removeAttribute("data-open")
          for (const id of unturn) dev(id).removeAttribute("data-rot")
        })
      )
    // Turned devices that stay turn back at once.
    for (const id of staying) if (id in TURNS && dev(id).hasAttribute("data-rot") && !to.rot) later(0, () => turn(id, false))

    let ready = 0
    if (swap) {
      // The receivers let go of the old desktop first.
      for (const id of staying) later(0, () => disconnect(id))
      for (const os of senders) if (os !== to.sender && standing(os)) later(LET_GO, () => sink(os))
      if (!standing(to.sender)) {
        later(460, () => {
          // The Mac's pointer comes with it, in the middle of its screen.
          if (to.sender === "mac") park()
          rise(to.sender)
        })
        if (to.sender === "mac") carrying = "ptr"
        ready = 460 + RISE - 160
      } else ready = 240
    }

    // Arrivals: after whatever left their place has gone.
    const first = leaving.length ? LET_GO + SINK + 100 : swap ? 520 : 100
    const due: [Rx, number][] = []
    arriving.forEach((id, k) => {
      const at0 = first + k * 150
      later(at0, () => rise(id, wanted.get(id)!))
      // The Duo arrives folded, opens, and only then takes the desktop,
      // onto its inner screen as it settles flat.
      if (id === "duo") {
        later(at0 + UNFOLD_AT, () => dev("duo").setAttribute("data-open", ""))
        due.push([id, at0 + UNFOLD_AT + UNFOLD - 150])
      } else due.push([id, at0 + RISE - 210])
    })
    // A Duo caught folded (a change cut in before it opened) opens first.
    const folded = staying.includes("duo") && !dev("duo").hasAttribute("data-open")
    if (folded) {
      later(0, () => dev("duo").setAttribute("data-open", ""))
      due.push(["duo", Math.max(ready, UNFOLD - 150)])
    }
    for (const id of staying) if (!(folded && id === "duo") && (swap || !shows(id, to.sender))) due.push([id, ready])
    due.sort((x, y) => x[1] - y[1] || (wanted.get(x[0]) === "L" ? -1 : 1))

    // Connect, one after the other: the desktop continues onto each.
    let end = Math.max(ready, leaving.length ? LET_GO + SINK : 0)
    due.forEach(([id, when], k) => {
      end = Math.max(when, ready, k ? end + 180 : 0)
      later(end, () => connect(id, to.sender))
    })
    if (due.length) end += 420

    // Then, one at a time, the pointer carries an item across.
    for (const k of ITEMS) {
      const id = to[k]
      if (!id || OWNER[k] !== to.sender || !wanted.has(id) || !TAKES[id].includes(k) || held.get(k) === id) continue
      end = carry(k, b + end) - b
      later(end, () => send(k, id))
      end += MOVE
      // On a phone the small window then fills the screen.
      if (k === "mini") {
        later(end - 40, () => fit(id, true))
        end += FIT - 40
      }
    }
    // Both turn together.
    const turning = (Object.keys(TURNS) as Rx[]).filter((id) => to.rot && wanted.has(id) && !dev(id).hasAttribute("data-rot"))
    if (turning.length) {
      later(end, () => turning.forEach((id) => turn(id, true)))
      end += TURN
    }
    return b + end + 300
  }

  const schedule = (ms: number) => {
    clearTimeout(next)
    remaining = ms
    if (!onScreen || !visible || reduced) return
    started = true
    due = performance.now() + ms
    next = window.setTimeout(() => {
      const loop = phone() ? LOOP_PHONE : LOOP
      index = (index + 1) % loop.length
      const beat = loop[index]
      const took = go(beat.state)
      schedule(took + (beat.hold ?? HOLD))
    }, ms)
  }
  const pause = () => {
    if (next) remaining = Math.max(0, due - performance.now())
    clearTimeout(next)
    next = 0
  }
  const update = () => {
    const playing = onScreen && visible && !reduced
    root.toggleAttribute("data-playing", playing)
    // The first time: just after the entrance (or soon, if it's long over);
    // back from a pause: soon, not after the rest of a long hold.
    if (playing) {
      const entrance = FIRST_HOLD - performance.now()
      if (!next) schedule(started ? Math.min(remaining, RESUME) : entrance > 0 ? entrance : RESUME)
    } else pause()
  }

  const io = new IntersectionObserver(
    ([e]) => {
      onScreen = e.isIntersecting
      update()
    },
    { threshold: 0.15 }
  )
  io.observe(scene)
  const onVisibility = () => {
    visible = !document.hidden
    update()
  }
  document.addEventListener("visibilitychange", onVisibility)

  // Less motion, asked for mid-way: back to the first frame, still (the
  // transitions are off under reduced motion, so this is instant).
  const mq = reducedQuery()
  const onPrefs = () => {
    reduced = mq.matches
    if (reduced) {
      steps.forEach(clearTimeout)
      steps = []
      for (const el of scene.querySelectorAll(".rs-item")) for (const a of el.getAnimations()) a.cancel()
      for (const id of [...RECEIVERS, "mac", "linux"] as (Os | Rx)[]) {
        const el = dev(id)
        const slot = FIRST.L === id ? "L" : FIRST.R === id ? "R" : undefined
        el.dataset.at = slot || id === FIRST.sender ? "on" : "off"
        if (slot) place(id, slot)
        caption(id).toggleAttribute("data-on", el.dataset.at === "on")
        if (id !== "mac" && id !== "linux") {
          if (slot) el.dataset.link = FIRST.sender
          else delete el.dataset.link
        }
      }
      dev("duo").removeAttribute("data-open")
      for (const id of Object.keys(TURNS)) dev(id).removeAttribute("data-rot")
      for (const id of RECEIVERS) delete dev(id).dataset.has
      for (const id of RECEIVERS) fit(id, false, false)
      for (const el of ptrs()) {
        el.removeAttribute("data-on")
        for (const a of arrow(el).getAnimations()) a.cancel()
      }
      for (const k of ITEMS) root.setAttribute(`data-${k}`, "home")
      root.dataset.carry = "doc"
      index = 0
      started = false
      root.setAttribute("data-still", "")
    } else root.removeAttribute("data-still")
    update()
  }
  mq.addEventListener("change", onPrefs)

  return () => {
    steps.forEach(clearTimeout)
    clearTimeout(next)
    io.disconnect()
    document.removeEventListener("visibilitychange", onVisibility)
    mq.removeEventListener("change", onPrefs)
  }
}
