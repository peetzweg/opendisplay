import { useEffect, type RefObject } from "react"

// Ko-fi's marks wake up as you come near (components/KofiMarks.tsx). One
// small moment for the cup: it notices the pointer and leans its way, more
// the closer you are; on hover it boops, and on the wordmark the letters pass
// the hop along. Out of range it loses
// interest and settles. Phones have no pointer to notice: the cup wakes once
// as it scrolls into view, and boops when pressed. The heart stays as drawn.
//
// After Josh Comeau's cursor interactions: the distance from the pointer to a
// stable element (the link, which itself never moves; only the drawing's
// parts do), mapped into 0..1 with a clamp; springs for everything the
// pointer drives, so it never snaps (a CSS transition restarted every frame
// can't do that).
//
// Cheap when idle: one window pointermove listener for every mark, there only
// while a mark is on screen, with a mouse or trackpad, and motion allowed.
// Pointer events just note the position; one frame does the work, writing
// SVG transforms straight to the parts (no React render). The
// frame loop stops once everything is at rest. Nothing waits on it, and it
// never touches the link's behaviour.

const RANGE = 180 // px from the link's edge where the cup starts to notice
const LEAN = 8 // degrees at most, towards the pointer
const BOOP_TURN = 10 // degrees; the handbook's livelier boop
const BOOP_SCALE = 0.08
const BOOP_MS = 150
const HOP = 18 // drawing units (the wordmark is 202 tall, so about 2px)
const HOP_STAGGER = 40 // ms from one letter to the next

type Spring = { x: number; v: number; to: number; k: number; c: number }
const spring = (k: number, c: number): Spring => ({ x: 0, v: 0, to: 0, k, c })
const resting = (s: Spring) => Math.abs(s.x - s.to) < 0.001 && Math.abs(s.v) < 0.01

type Part = { els: SVGGElement[]; ox: number; oy: number }
type Mark = {
  root: HTMLElement
  svg: SVGSVGElement
  cup: Part
  letters: SVGGElement[][]
  near: Spring
  lean: Spring
  boop: Spring
  hops: Spring[]
  onScreen: boolean
  timers: number[]
}

/** How awake a mark wants to be (0..1), for tests: on the link element. */
type WithNear = HTMLElement & { kofiNear?: number }

const marks = new Set<Mark>()
let pointer: { x: number; y: number } | null = null
let dirty = false
let raf = 0
let last = 0
let listening = false
let fine: MediaQueryList | null = null
let reduced: MediaQueryList | null = null

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))
const origin = (el: Element) => (el.getAttribute("data-kf-origin") ?? "0 0").split(" ").map(Number)

function kick() {
  if (!raf) raf = requestAnimationFrame(frame)
}

function aim(m: Mark) {
  const p = pointer
  if (!p || !m.onScreen || m.root.closest("[inert]")) {
    m.near.to = 0
    m.lean.to = 0
    ;(m.root as WithNear).kofiNear = 0
    return
  }
  const r = m.root.getBoundingClientRect()
  const dx = Math.max(r.left - p.x, 0, p.x - r.right)
  const dy = Math.max(r.top - p.y, 0, p.y - r.bottom)
  const near = clamp(1 - Math.hypot(dx, dy) / RANGE, 0, 1)
  const s = m.svg.getBoundingClientRect()
  const side = clamp((p.x - (s.left + s.width / 2)) / 160, -1, 1)
  m.near.to = near
  m.lean.to = side * LEAN * near
  ;(m.root as WithNear).kofiNear = Math.round(near * 1000) / 1000
}

const f = (n: number) => Math.round(n * 1000) / 1000

function draw(m: Mark, still: boolean) {
  if (still) {
    for (const el of m.cup.els) el.removeAttribute("transform")
    m.letters.flat().forEach((el) => el.removeAttribute("transform"))
    return
  }
  const { ox, oy } = m.cup
  const turn = m.lean.x + m.boop.x * BOOP_TURN * (m.lean.to < 0 ? -1 : 1)
  const grow = 1 + m.boop.x * BOOP_SCALE
  const cup = `rotate(${f(turn)} ${ox} ${oy}) translate(${ox} ${oy}) scale(${f(grow)}) translate(${-ox} ${-oy})`
  for (const el of m.cup.els) el.setAttribute("transform", cup)
  m.letters.forEach((els, i) => {
    const t = `translate(0 ${f(-m.hops[i].x * HOP)})`
    for (const el of els) el.setAttribute("transform", t)
  })
}

function frame(t: number) {
  raf = 0
  const dt = Math.min(0.05, last ? (t - last) / 1000 : 1 / 60)
  last = t
  if (dirty) {
    dirty = false
    marks.forEach(aim)
  }
  let busy = false
  for (const m of marks) {
    const springs = [m.near, m.lean, m.boop, ...m.hops]
    // Small fixed steps keep the stiff boop spring stable at any frame rate.
    for (let left = dt; left > 0; left -= 0.004) {
      const h = Math.min(0.004, left)
      for (const s of springs) {
        s.v += (-s.k * (s.x - s.to) - s.c * s.v) * h
        s.x += s.v * h
      }
    }
    const still = springs.every(resting) && m.near.to === 0 && m.near.x < 0.002
    if (still) {
      for (const s of springs) (s.x = s.to), (s.v = 0)
    } else busy = true
    draw(m, still)
  }
  if (busy) kick()
  else last = 0
}

function boop(m: Mark) {
  m.timers.forEach(clearTimeout)
  m.boop.to = 1
  m.timers = [window.setTimeout(() => ((m.boop.to = 0), kick()), BOOP_MS)]
  m.hops.forEach((h, i) => {
    m.timers.push(window.setTimeout(() => ((h.to = 1), kick()), 60 + i * HOP_STAGGER))
    m.timers.push(window.setTimeout(() => ((h.to = 0), kick()), 60 + i * HOP_STAGGER + BOOP_MS))
  })
  kick()
}

/** Phones: one gentle wake-up (a boop, a lean), then rest. */
function wake(m: Mark) {
  boop(m)
  m.near.to = 0.85
  m.lean.to = LEAN / 2
  m.timers.push(window.setTimeout(() => ((m.lean.to = 0), kick()), 900))
  m.timers.push(window.setTimeout(() => ((m.near.to = 0), kick()), 1600))
  kick()
}

const onMove = (e: PointerEvent) => {
  if (e.pointerType !== "mouse") return
  pointer = { x: e.clientX, y: e.clientY }
  dirty = true
  kick()
}
const onScroll = () => {
  dirty = true
  kick()
}
const onLeave = () => {
  pointer = null
  dirty = true
  kick()
}

/** The window listeners exist only while they can matter. */
function listen() {
  const want = !!fine?.matches && !reduced?.matches && [...marks].some((m) => m.onScreen)
  if (want === listening) return
  listening = want
  const op = want ? "addEventListener" : "removeEventListener"
  window[op]("pointermove", onMove as EventListener, { passive: true } as AddEventListenerOptions)
  window[op]("scroll", onScroll, { passive: true } as AddEventListenerOptions)
  document.documentElement[op]("mouseleave", onLeave)
  if (!want) onLeave()
}

function onPrefs() {
  if (reduced?.matches) {
    for (const m of marks) {
      m.timers.forEach(clearTimeout)
      for (const s of [m.near, m.lean, m.boop, ...m.hops]) (s.x = s.to = 0), (s.v = 0)
      draw(m, true)
    }
  }
  listen()
}

function register(root: HTMLElement) {
  const svg = root.querySelector<SVGSVGElement>("svg")
  const cups = svg ? [...svg.querySelectorAll<SVGGElement>('[data-kf="cup"]')] : []
  if (!svg || !cups.length) return () => {}
  fine ??= window.matchMedia("(hover: hover) and (pointer: fine)")
  reduced ??= window.matchMedia("(prefers-reduced-motion: reduce)")
  if (!marks.size) {
    fine.addEventListener("change", onPrefs)
    reduced.addEventListener("change", onPrefs)
  }
  const letters: SVGGElement[][] = []
  svg.querySelectorAll<SVGGElement>("[data-kf-letter]").forEach((el) => {
    const i = Number(el.getAttribute("data-kf-letter"))
    ;(letters[i] ??= []).push(el)
  })
  const [ox, oy] = origin(cups[0])
  const m: Mark = {
    root,
    svg,
    cup: { els: cups, ox, oy },
    letters,
    near: spring(120, 22),
    lean: spring(200, 20),
    boop: spring(300, 10),
    hops: letters.map(() => spring(300, 10)),
    onScreen: false,
    timers: [],
  }
  marks.add(m)
  let woken = false
  let wakeTimer = 0
  const io = new IntersectionObserver(
    ([entry]) => {
      m.onScreen = entry.isIntersecting
      if (!m.onScreen) m.near.to = m.lean.to = 0
      dirty = true
      kick()
      listen()
      // No mouse: wake once, a moment after it's well in view.
      clearTimeout(wakeTimer)
      if (!woken && entry.intersectionRatio >= 0.6 && !fine?.matches && !reduced?.matches) {
        wakeTimer = window.setTimeout(() => {
          if (m.onScreen && !root.closest("[inert]")) (woken = true), wake(m)
        }, 450)
      }
    },
    { threshold: [0, 0.6] },
  )
  io.observe(root)
  const onEnter = (e: PointerEvent) => {
    if (e.pointerType === "mouse" && fine?.matches && !reduced?.matches) boop(m)
  }
  const onDown = (e: PointerEvent) => {
    if (e.pointerType !== "mouse" && !reduced?.matches) boop(m)
  }
  root.addEventListener("pointerenter", onEnter)
  root.addEventListener("pointerdown", onDown, { passive: true })
  return () => {
    io.disconnect()
    clearTimeout(wakeTimer)
    m.timers.forEach(clearTimeout)
    root.removeEventListener("pointerenter", onEnter)
    root.removeEventListener("pointerdown", onDown)
    draw(m, true)
    marks.delete(m)
    listen()
    if (!marks.size) {
      fine?.removeEventListener("change", onPrefs)
      reduced?.removeEventListener("change", onPrefs)
    }
  }
}

/** Wakes the Ko-fi mark inside this link (it holds the svg; it's measured). */
export function useKofiWake(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    if (!ref.current) return
    return register(ref.current)
  }, [ref])
}
