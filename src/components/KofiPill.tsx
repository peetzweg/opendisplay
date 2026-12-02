import { useRef, type PointerEvent } from "react"
import { KOFI_URL } from "../lib/links"

// The Ko-fi link, one component for both places it appears: the inline nudge
// after the hero and the toast from the bottom (SupportToast), so they always
// match. It goes straight to Ko-fi (not down to #support, which made a tap
// from deep in the page glide through every section first), on the normal
// click: a tap opens it on release, with nothing held back. "Free, and built by one person." then "Buy Me a Coffee" then Ko-fi's
// cup. Narrower screens get a shorter sentence rather than a wrap: the full
// one from 420px, "Built by one person." from 360px, none below that.
//
// Hovering it (a mouse) makes the cup tingle, like a cup being clinked; a
// touch gets one tingle on press; reduced motion gets none. The tingle starts
// from wherever the cup is, so a re-hover mid-way never jumps. It's only
// decoration: it never waits on anything or holds the link back.

// Each swing eases in and out on its own; the timeline itself is linear.
const SWING = "cubic-bezier(0.45, 0, 0.55, 1)"
const TINGLE: Keyframe[] = [
  { transform: "rotate(-12deg)", offset: 0.18, easing: SWING },
  { transform: "rotate(9deg)", offset: 0.4, easing: SWING },
  { transform: "rotate(-6deg)", offset: 0.6, easing: SWING },
  { transform: "rotate(3deg)", offset: 0.8, easing: SWING },
  { transform: "rotate(0deg)", offset: 1 },
]

export default function KofiPill({ className }: { className: string }) {
  const cup = useRef<HTMLSpanElement>(null)

  const tingle = () => {
    const el = cup.current
    if (!el || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return
    const from = getComputedStyle(el).transform
    el.getAnimations().forEach((a) => a.cancel())
    el.animate([{ transform: from === "none" ? "rotate(0deg)" : from, offset: 0, easing: SWING }, ...TINGLE], {
      duration: 500,
      easing: "linear",
    })
  }

  const onPointerEnter = (e: PointerEvent) => {
    if (e.pointerType === "mouse" && window.matchMedia("(hover: hover)").matches) tingle()
  }
  const onPointerDown = (e: PointerEvent) => {
    if (e.pointerType !== "mouse") tingle()
  }

  return (
    <a className={`kofi-pill ${className}`} href={KOFI_URL} draggable={false} onPointerEnter={onPointerEnter} onPointerDown={onPointerDown}>
      <span className="kofi-pill-text">
        <span className="kofi-pill-long">Free, and built by one person.</span>
        <span className="kofi-pill-short">Built by one person.</span>
      </span>
      <span className="kofi-pill-cta">Buy Me a Coffee</span>
      <span className="kofi-pill-cup kofi-mark" ref={cup}>
        <img src="kofi-mark.webp" alt="" width="25" height="20" draggable={false} />
      </span>
    </a>
  )
}
