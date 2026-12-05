// The hero's reach scene (components/PlatformPanel.tsx, styles/reach.css):
// one sender, many receivers, in both directions. A short loop of setups,
// switching in place around the sender in the middle. Each change is a
// little choreography: what leaves sinks below its line, what arrives rises
// onto it and lands with a small squash, and once it's standing the
// sender's desktop takes over its screen from the sender's side. The
// sender itself swaps by sinking out while the other rises in; the
// receivers that stay let go first and take the new desktop once it's
// there. Within almost every setup the pointer carries something across:
// a Mac window (a document window, or the Music mini player, small enough
// for a phone) or a Hyprland tile, off the sender's screen and onto a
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
 * its mini player; Linux's two tiles on the right (c under b). */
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
 * these on its desktops): the document window where it fits, the mini
 * player on the phones, a tile wherever Linux sends one. */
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
/** On a narrow stage there's no room for the iMac at its true size: the
 * second tile goes to the iPad instead. */
const LOOP_TALL: Beat[] = [
  ...LOOP.slice(0, 5),
  { state: { ...LINUX, tc: "android", tb: "ipad" } },
  ...LOOP.slice(7),
]
/** Each receiver's width on the tall stage (styles/reach.css: --w × --kt),
 * so a pair there can stand centred: each is placed by the other's. */
export const TALL_WIDTH: Record<Rx, number> = { ipad: 12.6, android: 3.69, iphone: 7.6, duo: 8.34, imac: 27.74, linuxrx: 18.24 }

/** The first move comes this long after the scene starts: just after the
 * hero's entrance (the panel rises in over its first ~1.3s). Seen later
 * (scrolled to, or back from another tab), it goes on after RESUME. */
const FIRST_HOLD = 1800
const RESUME = 700
const HOLD = 1900

const SLOTS: Slot[] = ["L", "R"]
const RISE = 580 // ms, styles/reach.css: the landing spring
const SINK = 300
const SQUASH_AT = 195 // into the rise: where it first reaches its line
const LET_GO = 160 // a receiver lets go of the desktop, then sinks
const MOVE = 720 // an item's whole trip, leaving one screen and landing on the other
const CARRY = 260 // the pointer comes to an item before it moves it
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

  // The tall stage (styles/reach.css) is the one under 50em wide.
  const born = performance.now()
  let started = false
  const tall = () => parseFloat(getComputedStyle(scene).getPropertyValue("--W")) < 50
  const standing = (id: string) => dev(id).dataset.at === "on"
  const slotOf = (id: string) => dev(id).dataset.slot as Slot
  const at = (ms: number, fn: () => void) => steps.push(window.setTimeout(fn, ms))

  /** A device and its name: where they stand, whether they're on. */
  const place = (id: string, attrs: { slot?: Slot; alone?: boolean; other?: Rx | null }) => {
    for (const el of [dev(id), caption(id)]) {
      if (attrs.slot) el.dataset.slot = attrs.slot
      el.toggleAttribute("data-alone", !!attrs.alone)
      el.style.setProperty("--ow", String(attrs.other ? TALL_WIDTH[attrs.other] : 0))
    }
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
  const rise = (id: string, slot?: Slot, other?: Rx | null) => {
    const el = dev(id)
    if (slot) place(id, { slot, alone: !other, other })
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
  /** Who holds an item now (a receiver), and handing it over. The sender's
   * copy leaves towards the receiver's side (data-<item>: L or R) and the
   * receiver's lands from the sender's; home, the other way round. */
  const holder = (k: Item) => RECEIVERS.find((id) => has(id).includes(k))
  const has = (id: Rx) => (dev(id).dataset.has ?? "").split(" ").filter(Boolean)
  const hold = (id: Rx, k: Item, on: boolean) => {
    const keep = has(id).filter((x) => x !== k)
    const now = on ? [...keep, k] : keep
    if (now.length) dev(id).dataset.has = now.join(" ")
    else delete dev(id).dataset.has
  }
  const send = (k: Item, id: Rx) => {
    root.setAttribute(`data-${k}`, slotOf(id))
    hold(id, k, true)
  }
  const bring = (k: Item) => {
    const id = holder(k)
    if (id) hold(id, k, false)
    root.setAttribute(`data-${k}`, "home")
  }
  /** A quarter-turn, on its line (or back). */
  const turn = (id: Rx, on: boolean) => {
    const el = dev(id)
    const [w, h, dir] = TURNS[id]!
    el.toggleAttribute("data-rot", on)
    const frames = turnFrames(w, h, dir)
    el.querySelector<HTMLElement>(".rs-rot")?.animate(on ? frames : frames.reverse(), { duration: TURN, easing: "cubic-bezier(0.45, 0, 0.2, 1)" })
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
    /** The pointer goes to an item (a moment), then carries it. */
    const carry = (k: Item, t: number) => {
      if (carrying === k) return t
      carrying = k
      at(t, () => (root.dataset.carry = k))
      return t + CARRY
    }

    // With the same sender, what's out on a screen that's leaving (or
    // isn't wanted there any more) comes home first, one at a time.
    let b = 0
    const held = new Map(ITEMS.map((k) => [k, holder(k)]))
    if (!swap)
      for (const k of ITEMS) {
        const h = held.get(k)
        if (!h || to[k] === h) continue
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
        later(460, () => rise(to.sender))
        ready = 460 + RISE - 160
      } else ready = 240
    }

    // Arrivals: after whatever left their place has gone.
    const first = leaving.length ? LET_GO + SINK + 100 : swap ? 520 : 100
    const due: [Rx, number][] = []
    arriving.forEach((id, k) => {
      const at0 = first + k * 150
      // On its own (the other place empty), a receiver stands under the
      // sender, centred, where the receivers have a line of their own.
      const slot = wanted.get(id)!
      later(at0, () => rise(id, slot, to[slot === "L" ? "R" : "L"]))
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
      const loop = tall() ? LOOP_TALL : LOOP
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
      if (!next) schedule(started ? Math.min(remaining, RESUME) : Math.max(RESUME, born + FIRST_HOLD - performance.now()))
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
      for (const id of [...RECEIVERS, "mac", "linux"] as (Os | Rx)[]) {
        const el = dev(id)
        const slot = FIRST.L === id ? "L" : FIRST.R === id ? "R" : undefined
        el.dataset.at = slot || id === FIRST.sender ? "on" : "off"
        if (slot) place(id, { slot, other: FIRST[slot === "L" ? "R" : "L"] })
        caption(id).toggleAttribute("data-on", el.dataset.at === "on")
        if (id !== "mac" && id !== "linux") {
          if (slot) el.dataset.link = FIRST.sender
          else delete el.dataset.link
        }
      }
      dev("duo").removeAttribute("data-open")
      for (const id of Object.keys(TURNS)) dev(id).removeAttribute("data-rot")
      for (const id of RECEIVERS) delete dev(id).dataset.has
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
