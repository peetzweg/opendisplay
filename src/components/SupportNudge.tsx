// A slim link down to #support, right after the hero: a quiet pill on a wide
// screen, a band on a phone. It stays put; once it has scrolled away, the
// toast (SupportToast) brings the same link up from the bottom. It carries
// the Ko-fi cup, so the bar doesn't repeat it (the bar keeps a plain
// "Support" link on wide screens).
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
