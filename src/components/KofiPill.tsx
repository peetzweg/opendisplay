import { useRef, type MouseEvent } from "react"
import { goTo } from "../lib/goTo"
import { useKofiWake } from "../lib/kofiWake"
import { KofiCup } from "./KofiMarks"

// The Ko-fi pill, one component for both places it appears: the inline nudge
// beside the hero's Download button and the toast from the bottom (SupportToast), so they always
// match. It takes you to the Support section (more about where the money
// goes than Ko-fi's page says), whose button then goes on to Ko-fi. The trip
// is lib/goTo.ts: the same short length from anywhere, never a glide through
// every section; it starts on the normal click, with nothing held back.
// Without JS the plain #support link does the same. "Free, and built by one
// person." then "Buy Me a Coffee" then Ko-fi's cup. Narrower screens get a
// shorter sentence rather than a wrap: the full one from 420px, "Built by
// one person." from 360px, none below that.
//
// Ko-fi's cup is drawn inline (KofiMarks.tsx) and wakes as a mouse comes near:
// it leans your way and boops on hover; a phone gets one wake-up as it
// scrolls into view and a boop on press (lib/kofiWake.ts). Reduced motion
// keeps it still. It's only decoration: it never holds the link back.

export default function KofiPill({ className }: { className: string }) {
  const link = useRef<HTMLAnchorElement>(null)
  useKofiWake(link)

  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
    if (goTo("support")) e.preventDefault()
  }

  return (
    <a className={`kofi-pill ${className}`} href="#support" draggable={false} ref={link} onClick={onClick}>
      <span className="kofi-pill-text">
        <span className="kofi-pill-long">Free, and built by one person.</span>
        <span className="kofi-pill-short">Built by one person.</span>
      </span>
      <span className="kofi-pill-cta">Buy Me a Coffee</span>
      <span className="kofi-pill-cup kofi-mark">
        <KofiCup />
      </span>
    </a>
  )
}
