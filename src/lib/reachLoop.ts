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
// while the scene is offscreen or the tab is hidden, and holds a pairing
// while its name is hovered (mouse) or focused (keyboard).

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

/** The narration: who drives what. */
export function say(s: State) {
  const to = [s.L, s.R].filter((r): r is Rx => !!r).map((r) => NAME[r])
  return `${NAME[s.sender]} → ${to.join(" + ")}`
}

type Beat = { state: State; say?: string; hold?: number }
const LOOP: Beat[] = [
  { state: FIRST },
  { state: { ...FIRST, w: true }, say: "A window over to the iPad" },
  { state: { sender: "linux", L: "ipad", R: "android" } },
  { state: { sender: "linux", L: "imac", R: "android" } },
  { state: { sender: "linux", L: "imac", R: "android", t: true }, say: "A tile over to the iMac" },
  { state: { sender: "mac", L: null, R: "duo" } },
  { state: { sender: "mac", L: "linuxrx", R: null } },
]
/** On a narrow stage there's no room for the iMac at its true size: the
 * tile goes to the iPad instead. */
const LOOP_TALL: Beat[] = [
  ...LOOP.slice(0, 3),
  { state: { sender: "linux", L: "ipad", R: "android", t: true }, say: "A tile over to the iPad" },
  ...LOOP.slice(5),
]
/** The first frame stays a while longer on arrival, to be read. */
const FIRST_HOLD = 4400
const HOLD = 2500

/** Which names a state lights: the sender, and every receiver it drives. */
export function lit(state: { sender: Os | null; on: Rx[] }) {
  const on = new Set<string>()
  if (state.sender) on.add(`s:${state.sender}`)
  for (const r of state.on) on.add(`r:${r === "ipad" || r === "duo" ? "ios" : r === "imac" ? "mac" : r === "linuxrx" ? "linux" : r}`)
  return on
}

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
  const sayText = root.querySelector<HTMLElement>(".rs-say-text")
  if (!scene || !sayText) return () => {}
  const dev = (id: string) => scene.querySelector<HTMLElement>(`[data-dev="${id}"]`)!
  const caption = (slot: Slot | "S") => scene.querySelector<HTMLElement>(`.rs-cap-${slot}`)!
  const links = [...root.querySelectorAll<HTMLAnchorElement>("a[data-pair]")]

  let current: State = { ...FIRST }
  let steps: number[] = []
  let index = 0
  let next = 0
  let due = 0
  let remaining = FIRST_HOLD
  let onScreen = false
  let visible = !document.hidden
  let holding = false
  let reduced = reducedQuery().matches

  const tall = () => getComputedStyle(scene).getPropertyValue("--W").trim() === "44"
  const standing = (id: string) => dev(id).dataset.at === "on"
  const slotOf = (id: string) => dev(id).dataset.slot as Slot
  const names = () => {
    const sender = (["mac", "linux"] as Os[]).find((os) => standing(os)) ?? null
    const on = lit({ sender, on: RECEIVERS.filter((id) => dev(id).hasAttribute("data-link")) })
    for (const a of links) a.toggleAttribute("data-on", on.has(a.dataset.pair!))
  }
  const at = (ms: number, fn: () => void) => steps.push(window.setTimeout(fn, ms))

  let sayTimer = 0
  const narrate = (text: string) => {
    if (sayText.textContent === text) return
    clearTimeout(sayTimer)
    sayText.dataset.swap = ""
    sayTimer = window.setTimeout(() => {
      sayText.textContent = text
      delete sayText.dataset.swap
    }, 160)
  }
  const label = (slot: Slot | "S", id: string | null) => {
    const c = caption(slot)
    if (id) {
      c.textContent = NAME[id as Os | Rx]
      c.toggleAttribute("data-on", true)
    } else c.toggleAttribute("data-on", false)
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
  const rise = (id: string, slot?: Slot) => {
    const el = dev(id)
    if (slot) el.dataset.slot = slot
    // Let a new slot (a jump in `left`, hidden below the line) take effect
    // before the rise, so it rises straight up where it stands.
    void el.offsetWidth
    el.dataset.at = "on"
    label(slot ?? "S", id)
    window.setTimeout(() => squash(el), SQUASH_AT)
  }
  const sink = (id: string) => {
    const el = dev(id)
    el.dataset.at = "off"
    label((el.dataset.slot as Slot) ?? "S", null)
  }
  const connect = (id: Rx, os: Os) => {
    dev(id).dataset.link = os
    names()
  }
  const disconnect = (id: Rx) => {
    delete dev(id).dataset.link
    names()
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
  const go = (to: State, text = say(to)) => {
    steps.forEach(clearTimeout)
    steps = []
    current = to
    narrate(text)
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
        at(560, () => {
          rise(to.sender)
          names()
        })
        ready = 560 + RISE - 200
      } else ready = 300
    }

    // Arrivals: after whatever left their place has gone.
    const first = leaving.length ? 200 + SINK + 120 : swap ? 640 : 120
    const due: [Rx, number][] = []
    arriving.forEach((id, k) => {
      const at0 = first + k * 180
      at(at0, () => rise(id, wanted.get(id)))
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
    if (!onScreen || !visible || holding || reduced) return
    due = performance.now() + ms
    next = window.setTimeout(() => {
      const loop = tall() ? LOOP_TALL : LOOP
      index = (index + 1) % loop.length
      const beat = loop[index]
      const took = go(beat.state, beat.say)
      schedule(took + (beat.hold ?? HOLD))
    }, ms)
  }
  const pause = () => {
    if (next) remaining = Math.max(0, due - performance.now())
    clearTimeout(next)
    next = 0
  }
  const update = () => {
    const playing = onScreen && visible && !holding && !reduced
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

  // A name hovered (mouse) or focused (keyboard): play that pairing, hold it.
  const pairFor = (pair: string): State => {
    const cur = current
    const [kind, name] = pair.split(":")
    if (kind === "s") return { sender: name as Os, L: cur.L, R: cur.R ?? (cur.L ? null : "ipad") }
    if (name === "ios") return { sender: cur.sender, L: "ipad", R: "duo" }
    const rx: Rx = name === "mac" ? "imac" : name === "linux" ? "linuxrx" : "android"
    return { sender: cur.sender, L: null, R: rx }
  }
  let release = 0
  const hold = (a: HTMLAnchorElement) => {
    if (reduced) return
    clearTimeout(release)
    holding = true
    pause()
    root.toggleAttribute("data-playing", false)
    go(pairFor(a.dataset.pair!))
  }
  const letGo = () => {
    clearTimeout(release)
    release = window.setTimeout(() => {
      holding = false
      remaining = 1400
      update()
    }, 200)
  }
  const fine = window.matchMedia("(hover: hover) and (pointer: fine)")
  const onEnter = (e: PointerEvent) => {
    if (e.pointerType === "mouse" && fine.matches) hold(e.currentTarget as HTMLAnchorElement)
  }
  const onFocus = (e: FocusEvent) => {
    const a = e.currentTarget as HTMLAnchorElement
    if (a.matches(":focus-visible")) hold(a)
  }
  for (const a of links) {
    a.addEventListener("pointerenter", onEnter)
    a.addEventListener("pointerleave", letGo)
    a.addEventListener("focus", onFocus)
    a.addEventListener("blur", letGo)
  }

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
        if (slot) el.dataset.slot = slot
        if (id !== "mac" && id !== "linux") {
          if (slot) el.dataset.link = FIRST.sender
          else delete el.dataset.link
        }
      }
      dev("duo").removeAttribute("data-open")
      root.dataset.w = "home"
      root.dataset.t = "home"
      label("L", FIRST.L)
      label("S", FIRST.sender)
      label("R", FIRST.R)
      clearTimeout(sayTimer)
      delete sayText.dataset.swap
      sayText.textContent = say(FIRST)
      current = { ...FIRST }
      index = 0
      names()
      remaining = FIRST_HOLD
      root.setAttribute("data-still", "")
    } else root.removeAttribute("data-still")
    update()
  }
  mq.addEventListener("change", onPrefs)

  return () => {
    steps.forEach(clearTimeout)
    clearTimeout(next)
    clearTimeout(release)
    clearTimeout(sayTimer)
    io.disconnect()
    document.removeEventListener("visibilitychange", onVisibility)
    mq.removeEventListener("change", onPrefs)
    for (const a of links) {
      a.removeEventListener("pointerenter", onEnter)
      a.removeEventListener("pointerleave", letGo)
      a.removeEventListener("focus", onFocus)
      a.removeEventListener("blur", letGo)
    }
  }
}
