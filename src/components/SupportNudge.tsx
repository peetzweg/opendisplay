import KofiPill from "./KofiPill"

// A slim link down to #support, right after the hero: a quiet pill on a wide
// screen, a band on a phone. It stays put; once it has scrolled away, the
// toast (SupportToast) brings the same link up from the bottom. Both are
// KofiPill, so they always match. It carries the Ko-fi cup, so the bar
// doesn't repeat it (the bar keeps a plain "Support" link on wide screens).
export default function SupportNudge() {
  return <KofiPill className="support-nudge" />
}
