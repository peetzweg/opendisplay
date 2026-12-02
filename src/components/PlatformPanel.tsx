// The hero's picture is the reach itself, set in type: where the sender runs
// and where the desktop can go. Names and a glyph only; the requirements and
// the beta status live with each download card, and every entry jumps there.
type Glyph = "laptop" | "monitor" | "tablet" | "phone"

const SENDERS: { name: string; glyph: Glyph; href: string }[] = [
  { name: "Mac", glyph: "laptop", href: "#dl-mac" },
  { name: "Linux", glyph: "monitor", href: "#dl-linux" },
]

const RECEIVERS: { name: string; glyph: Glyph; href: string }[] = [
  { name: "iPhone & iPad", glyph: "tablet", href: "#dl-ios" },
  { name: "Android", glyph: "phone", href: "#dl-android" },
  { name: "Mac", glyph: "laptop", href: "#dl-mac-receiver" },
  { name: "Linux", glyph: "monitor", href: "#dl-linux-receiver" },
]

// One outline style on a 20px grid, 1.5 stroke.
const GLYPHS: Record<Glyph, React.ReactNode> = {
  laptop: (
    <>
      <rect x="4" y="4.5" width="12" height="8.5" rx="1.4" />
      <path d="M2 15.5h16" />
    </>
  ),
  monitor: (
    <>
      <rect x="2.5" y="3.5" width="15" height="10" rx="1.6" />
      <path d="M8 16.5h4M10 13.5v3" />
    </>
  ),
  tablet: (
    <>
      <rect x="4.5" y="2.5" width="11" height="15" rx="2" />
      <circle cx="10" cy="4.6" r="0.5" />
    </>
  ),
  phone: (
    <>
      <rect x="6" y="2.5" width="8" height="15" rx="2" />
      <path d="M9 4.6h2" />
    </>
  ),
}

function List({ items }: { items: typeof SENDERS }) {
  return (
    <ul>
      {items.map((p) => (
        <li key={p.href}>
          <a href={p.href}>
            <svg className="reach-glyph" viewBox="0 0 20 20" aria-hidden="true">{GLYPHS[p.glyph]}</svg>
            <span className="reach-name">{p.name}</span>
          </a>
        </li>
      ))}
    </ul>
  )
}

export default function PlatformPanel() {
  return (
    <div className="reach" style={{ "--i": 10 } as React.CSSProperties}>
      <div className="reach-col">
        <p className="kicker">Sender</p>
        <List items={SENDERS} />
      </div>
      <span className="reach-arrow" aria-hidden="true">→</span>
      <div className="reach-col receivers">
        <p className="kicker">Receiver</p>
        <List items={RECEIVERS} />
      </div>
    </div>
  )
}
