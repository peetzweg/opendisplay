// The hero's reach scene (components/PlatformPanel.tsx, styles/reach.css):
// one sender, many receivers, in both directions. A short loop of setups,
// switching in place around the sender in the middle. Each change is a
// little choreography: what leaves sinks below its line, what arrives rises
// onto it and lands with a small squash, and once it's standing the
// sender's desktop takes over its screen from the sender's side. The
// sender itself swaps by sinking out while the other rises in; the
// receivers that stay let go first and take the new desktop once it's
// there. Within a setup, a window (Mac) or a tile (Linux) moves across to a
// receiver, and an iPhone Duo arrives folded, at rest, and opens like a
// book before the desktop continues onto its big inner screen.
//
// The first state is the prerendered frame and the reduced-motion still,
// so the loop starts from exactly what's on screen. All motion is CSS
// transitions on transform and opacity keyed to data attributes set here;
// the squash is one short Web Animation. Nothing runs per frame. It waits
// while the scene is offscreen or the tab is hidden. Each device's name
// (its link) comes and goes with it.

export type Os = "mac" | "linux"
export type Rx = "ipad" | "android" | "duo" | "imac" | "linuxrx"
export type Slot = "L" | "R"
export type State = {
  sender: Os
  L: Rx | null
  R: Rx | null
  /** The Mac's window over on the iPad. */
  w?: boolean
  /** Linux's tile over on the iMac (or, where there's no iMac, the iPad). */
  t?: boolean
}

export const RECEIVERS: Rx[] = ["ipad", "android", "duo", "imac", "linuxrx"]
export const FIRST: State = { sender: "mac", L: "ipad", R: "android" }

export const NAME: Record<Os | Rx, string> = {
  mac: "Mac",
  linux: "Linux",
  ipad: "iPad",
  android: "Android",
  duo: "iPhone Duo",
  imac: "iMac",
  linuxrx: "Linux laptop",
}

type Beat = { state: State; hold?: number }
const LOOP: Beat[] = [
  { state: FIRST },
  { state: { ...FIRST, w: true } },
  { state: { sender: "linux", L: "ipad", R: "android" } },
  { state: { sender: "linux", L: "imac", R: "android" } },
  { state: { sender: "linux", L: "imac", R: "android", t: true } },
  { state: { sender: "mac", L: "duo", R: null } },
  { state: { sender: "mac", L: "linuxrx", R: null } },
]
/** On a narrow stage there's no room for the iMac at its true size: the
 * tile goes to the iPad instead. */
const LOOP_TALL: Beat[] = [
  ...LOOP.slice(0, 3),
  { state: { sender: "linux", L: "ipad", R: "android", t: true } },
  ...LOOP.slice(5),
]
/** Each receiver's width on the tall stage (styles/reach.css: --w × --kt),
 * so a pair there can stand centred: each is placed by the other's. */
export const TALL_WIDTH: Record<Rx, number> = { ipad: 12.6, android: 3.69, duo: 8.34, imac: 27.74, linuxrx: 18.24 }

/** The first frame stays a while longer on arrival, to be read. */
const FIRST_HOLD = 4400
const HOLD = 2500

const SLOTS: Slot[] = ["L", "R"]
const RISE = 720 // ms, styles/reach.css: the landing spring
const SINK = 380
const SQUASH_AT = 240 // into the rise: where it first reaches its line
const MOVE = 900 // a window's whole trip, leaving and arriving
const UNFOLD = 980 // styles/reach.css: the Duo opening
/** Folded and at rest a moment before it opens. */
const UNFOLD_AT = RISE + 200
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
      { duration: 340, easing: "ease-out" }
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
  const go = (to: State) => {
    steps.forEach(clearTimeout)
    steps = []
    const shows = (id: Rx, os: Os) => dev(id).dataset.link === os
    const wanted = new Map<Rx, Slot>()
    for (const s of SLOTS) if (to[s]) wanted.set(to[s]!, s)
    const senders: Os[] = ["mac", "linux"]
    const swap = senders.some((os) => standing(os) !== (os === to.sender))

    // What's on stage and shouldn't be (or is in the wrong slot) leaves.
    const leaving = RECEIVERS.filter((id) => standing(id) && wanted.get(id) !== slotOf(id))
    for (const id of leaving) {
      at(0, () => disconnect(id))
      at(200, () => sink(id))
    }
    const staying = [...wanted.keys()].filter((id) => standing(id) && slotOf(id) === wanted.get(id))
    const arriving = [...wanted.keys()].filter((id) => !staying.includes(id))

    // The window and the tile go home, and the Duo shuts, where nobody sees.
    const w = root.dataset.w === "out"
    const t = root.dataset.t === "out"
    const wGone = w && (swap || leaving.includes("ipad"))
    const tTo: Rx = wanted.has("imac") || dev("imac").dataset.at === "on" ? "imac" : "ipad"
    const tGone = t && (swap || leaving.includes("imac") || leaving.includes("ipad"))
    const shut = leaving.includes("duo") && dev("duo").hasAttribute("data-open")
    if (wGone || tGone || shut)
      at(200 + SINK + 40, () =>
        snap(() => {
          if (wGone) root.dataset.w = "home"
          if (tGone) root.dataset.t = "home"
          if (shut) dev("duo").removeAttribute("data-open")
        })
      )

    let ready = 0
    if (swap) {
      // The receivers let go of the old desktop first.
      for (const id of staying) at(0, () => disconnect(id))
      for (const os of senders) if (os !== to.sender && standing(os)) at(200, () => sink(os))
      if (!standing(to.sender)) {
        at(560, () => rise(to.sender))
        ready = 560 + RISE - 200
      } else ready = 300
    }

    // Arrivals: after whatever left their place has gone.
    const first = leaving.length ? 200 + SINK + 120 : swap ? 640 : 120
    const due: [Rx, number][] = []
    arriving.forEach((id, k) => {
      const at0 = first + k * 180
      // On its own (the other place empty), a receiver stands under the
      // sender, centred, where the receivers have a line of their own.
      const slot = wanted.get(id)!
      at(at0, () => rise(id, slot, to[slot === "L" ? "R" : "L"]))
      // The Duo arrives folded, opens, and only then takes the desktop,
      // onto its inner screen as it settles flat.
      if (id === "duo") {
        at(at0 + UNFOLD_AT, () => dev("duo").setAttribute("data-open", ""))
        due.push([id, at0 + UNFOLD_AT + UNFOLD - 180])
      } else due.push([id, at0 + RISE - 260])
    })
    // A Duo caught folded (a change cut in before it opened) opens first.
    const folded = staying.includes("duo") && !dev("duo").hasAttribute("data-open")
    if (folded) {
      at(0, () => dev("duo").setAttribute("data-open", ""))
      due.push(["duo", Math.max(ready, UNFOLD - 180)])
    }
    for (const id of staying) if (!(folded && id === "duo") && (swap || !shows(id, to.sender))) due.push([id, ready])
    due.sort((a, b) => a[1] - b[1] || (wanted.get(a[0]) === "L" ? -1 : 1))

    // Connect, one after the other: the desktop continues onto each.
    let end = Math.max(ready, leaving.length ? 200 + SINK : 0)
    due.forEach(([id, when], k) => {
      end = Math.max(when, ready, k ? end + 220 : 0)
      at(end, () => connect(id, to.sender))
    })
    if (due.length) end += 520

    // Then, one at a time, what moves within the screens.
    if (to.sender === "mac" && wanted.has("ipad") && !!to.w !== (w && !wGone)) {
      at(end, () => {
        root.dataset.wdir = wanted.get("ipad")!
        root.dataset.w = to.w ? "out" : "home"
      })
      end += MOVE
    }
    if (to.sender === "linux" && wanted.has(tTo) && !!to.t !== (t && !tGone)) {
      at(end, () => {
        root.dataset.tto = tTo
        root.dataset.tdir = wanted.get(tTo)!
        root.dataset.t = to.t ? "out" : "home"
      })
      end += MOVE
    }
    return end + 300
  }

  const schedule = (ms: number) => {
    clearTimeout(next)
    remaining = ms
    if (!onScreen || !visible || reduced) return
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
    if (playing) schedule(remaining)
    else pause()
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
      root.dataset.w = "home"
      root.dataset.t = "home"
      index = 0
      remaining = FIRST_HOLD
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
