// A slim link down to #support, right after the hero: a quiet pill on a wide
// screen, a band on a phone. Sticky, as on the original site: it pins under
// the bar through how it works and the downloads, and lets go where
// <div class="nudge-scope"> ends, right before the support section. It
// carries the Ko-fi cup, so the bar doesn't repeat it (the bar keeps a plain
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
