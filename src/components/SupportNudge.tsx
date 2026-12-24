import KofiPill from "./KofiPill"

// A slim link to Ko-fi in the hero, beside the Download button (below it on a
// phone when the two don't fit one row), above the platform panel. A quiet
// pill. It stays put; once it has scrolled away, the toast (SupportToast)
// brings the same link up from the bottom. Both are
// KofiPill, so they always match. It carries the Ko-fi cup, so the bar
// doesn't repeat it (the bar keeps a plain "Donate" link on wide screens).
export default function SupportNudge() {
  return <KofiPill className="support-nudge" />
}
