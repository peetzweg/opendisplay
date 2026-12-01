// A slim link down to #support, right after the hero: a quiet pill on a wide
// screen, a band between two hairlines on a phone. It no longer pins under the
// bar: the Ko-fi cup in the bar is the always-there path, so this one can stay
// where it is and stay calm.
export default function SupportNudge() {
  return (
    <a className="support-nudge" href="#support">
      <span className="nudge-left">
        <span className="kofi-mark">
          <img src="kofi-mark.webp" alt="" width="30" height="24" />
        </span>
        <span className="nudge-text">Free, and built by one person.</span>
      </span>
      <span className="nudge-cta">
        Buy Me a Coffee<span className="nudge-arrow" aria-hidden="true">↓</span>
      </span>
    </a>
  )
}
