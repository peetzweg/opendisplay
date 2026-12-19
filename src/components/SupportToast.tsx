import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react"
import KofiPill from "./KofiPill"

// The Ko-fi nudge's second life: once the visitor has scrolled past the inline
// nudge beside the hero's Download button (above the screen, or tucked under the bar), a small
// toast slides up from the bottom with the same words and link. It goes away
// while the inline nudge, the Support section or the footer is on screen.
//
// A tap follows the link (down to the Support section, where the toast goes
// away) at once, on release (the click): that is what lets a press turn into
// a drag. Only a pointer that moved past the drag threshold
// (5px) keeps the click from following it; nothing else prevents or delays
// it. touch-action: none (styles/landing.css) gives the drag the vertical
// axis and, like manipulation, means no double-tap-zoom wait on the click.
//
// No close button: it can be swiped down and out (touch, mouse or trackpad),
// or dismissed with Esc while it has focus. That lasts for this page view
// only, in memory: nothing is stored, so a reload or a new visit shows it
// again under the same rules.
//
// Client only: not in the prerendered page, not on the docs pages. Fixed, so
// it never moves the layout. Showing and hiding run on CSS transitions
// (styles/landing.css), which retarget mid-way; the drag writes the
// transform straight to the element, and a release either springs back or
// carries on out at the speed it was let go.

const DISMISS_DISTANCE = 44 // px dragged down
const DISMISS_VELOCITY = 0.45 // px per ms, downwards

export default function SupportToast() {
  const ref = useRef<HTMLElement>(null)
  const [mounted, setMounted] = useState(false)
  const [wanted, setWanted] = useState(false)
  const [gone, setGone] = useState(false)
  const drag = useRef<{ id: number; y: number; t: number; dy: number; v: number; moved: boolean } | null>(null)
  const dragged = useRef(false)

  useEffect(() => {
    setMounted(true)
    const nudge = document.querySelector(".support-nudge")
    const support = document.querySelector("#support")
    const footer = document.querySelector("footer.foot")
    if (!nudge || !support) return
    // Positions, read on scroll (once a frame at most): a jump or a fling
    // past the nudge counts too, which an IntersectionObserver can miss when
    // the nudge never crosses the screen on the way.
    let raf = 0
    const check = () => {
      raf = 0
      const vh = window.innerHeight
      const bar = document.querySelector(".bar")?.getBoundingClientRect().bottom ?? 0
      const on = (el: Element | null) => {
        if (!el) return false
        const r = el.getBoundingClientRect()
        return r.bottom > 0 && r.top < vh
      }
      // Gone = above the screen or tucked under the sticky bar; not while
      // it's still below the fold on a phone.
      const pastNudge = nudge.getBoundingClientRect().bottom <= bar
      setWanted(pastNudge && !on(support) && !on(footer))
    }
    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(check)
    }
    check()
    window.addEventListener("scroll", onScroll, { passive: true })
    window.addEventListener("resize", onScroll, { passive: true })
    return () => {
      window.removeEventListener("scroll", onScroll)
      window.removeEventListener("resize", onScroll)
      if (raf) cancelAnimationFrame(raf)
    }
  }, [])

  if (!mounted) return null
  const visible = wanted && !gone
  const reduced = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches

  const set = (transform: string, transition: string, opacity?: string) => {
    const el = ref.current
    if (!el) return
    el.style.transition = transition
    el.style.transform = transform
    if (opacity !== undefined) el.style.opacity = opacity
  }
  const release = () => {
    const el = ref.current
    if (!el) return
    el.style.transition = ""
    el.style.transform = ""
    el.style.opacity = ""
  }

  /** Out of the bottom, carrying on at the speed it was let go (or a fade). */
  const dismiss = (from = 0, velocity = 0) => {
    const el = ref.current
    if (!el) return setGone(true)
    if (reduced()) {
      set(`translateY(${from}px)`, "opacity 200ms ease", "0")
    } else {
      const distance = el.offsetHeight + 24 + parseFloat(getComputedStyle(el).bottom) - from
      const ms = Math.max(140, Math.min(320, distance / Math.max(velocity, 0.6)))
      set(`translateY(${from + distance}px)`, `transform ${ms}ms cubic-bezier(0.2, 0.6, 0.35, 1), opacity ${ms}ms ease`, "0")
    }
    window.setTimeout(() => {
      setGone(true)
      release()
    }, 330)
  }

  const onPointerDown = (e: PointerEvent<HTMLElement>) => {
    if (!visible || (e.pointerType === "mouse" && e.button !== 0)) return
    drag.current = { id: e.pointerId, y: e.clientY, t: performance.now(), dy: 0, v: 0, moved: false }
    dragged.current = false
  }

  const onPointerMove = (e: PointerEvent<HTMLElement>) => {
    const d = drag.current
    if (!d || d.id !== e.pointerId) return
    const raw = e.clientY - d.y
    if (!d.moved && Math.abs(raw) < 5) return
    if (!d.moved) {
      d.moved = true
      dragged.current = true
      e.currentTarget.setPointerCapture(e.pointerId)
    }
    const now = performance.now()
    // Down follows the pointer; up resists, like a rubber band.
    const dy = raw > 0 ? raw : -Math.min(14, Math.sqrt(-raw) * 2)
    d.v = (dy - d.dy) / Math.max(1, now - d.t)
    d.dy = dy
    d.t = now
    set(`translateY(${dy}px)`, "none")
  }

  const onPointerUp = (e: PointerEvent<HTMLElement>) => {
    const d = drag.current
    drag.current = null
    if (!d || d.id !== e.pointerId || !d.moved) return
    if (d.dy > DISMISS_DISTANCE || d.v > DISMISS_VELOCITY) {
      dismiss(d.dy, Math.max(d.v, 0))
    } else {
      // Back to rest on the spring, then CSS takes over again.
      set("translateY(0)", "transform 420ms var(--spring)")
      window.setTimeout(release, 440)
    }
  }

  // A drag never follows the link; a tap does.
  const onClickCapture = (e: MouseEvent) => {
    if (dragged.current) {
      e.preventDefault()
      e.stopPropagation()
      dragged.current = false
    }
  }

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape" && visible) {
      e.preventDefault()
      dismiss()
    }
  }

  return (
    <aside
      ref={ref}
      className="support-toast"
      data-visible={visible ? "" : undefined}
      aria-label="Donate to OpenDisplay (swipe down or press Escape to hide)"
      aria-hidden={!visible}
      inert={!visible}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onClickCapture={onClickCapture}
      onKeyDown={onKeyDown}
    >
      <KofiPill className="toast-link" />
    </aside>
  )
}
