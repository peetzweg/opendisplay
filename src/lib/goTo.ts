// A quick trip to a section, the same length from anywhere on the page. The
// browser's own smooth scroll to an anchor glides through everything in
// between, so a tap deep in the page took ages to arrive. Here: an instant
// jump to half a screen short of the section, then a short ease-out settle
// onto it. Any wheel, touch, press or key stops it where it is. Reduced
// motion: just the jump.
//
// The address becomes the section's hash (no second scroll: pushState never
// scrolls), and focus moves to the section's heading (tabindex=-1 in the
// markup), so keyboard and screen-reader users land there too. The browser
// draws a ring on it only if they came by keyboard (:focus-visible).

const SETTLE_MS = 420
const LEAD = 0.5 // of a screen, at most 480px

let stop: (() => void) | null = null

const easeOut = (t: number) => 1 - Math.pow(1 - t, 3)
const to = (top: number) => window.scrollTo({ top, behavior: "instant" })

/** Takes the visitor to #id; false if there is no such section. */
export function goTo(id: string): boolean {
  const section = document.getElementById(id)
  if (!section) return false
  stop?.()
  const root = document.documentElement
  const pad = parseFloat(getComputedStyle(root).scrollPaddingTop) || 0
  const max = root.scrollHeight - window.innerHeight
  const dest = Math.round(Math.min(max, Math.max(0, section.getBoundingClientRect().top + window.scrollY - pad)))

  if (location.hash === `#${id}`) history.replaceState(history.state, "", `#${id}`)
  else history.pushState(null, "", `#${id}`)
  const heading = section.querySelector<HTMLElement>("[tabindex='-1']") ?? section
  heading.focus({ preventScroll: true })

  const from = window.scrollY
  const lead = Math.min(Math.abs(dest - from), window.innerHeight * LEAD, 480)
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches || lead < 2) {
    to(dest)
    return true
  }
  const start = dest - Math.sign(dest - from) * lead
  to(start)
  const t0 = performance.now()
  let raf = 0
  const halt = () => {
    cancelAnimationFrame(raf)
    for (const t of ["wheel", "touchstart", "pointerdown", "keydown"]) window.removeEventListener(t, halt, true)
    if (stop === halt) stop = null
  }
  const step = (now: number) => {
    const k = Math.min(1, (now - t0) / SETTLE_MS)
    to(start + (dest - start) * easeOut(k))
    if (k < 1) raf = requestAnimationFrame(step)
    else halt()
  }
  for (const t of ["wheel", "touchstart", "pointerdown", "keydown"]) window.addEventListener(t, halt, { capture: true, passive: true })
  stop = halt
  raf = requestAnimationFrame(step)
  return true
}
