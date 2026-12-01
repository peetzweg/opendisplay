// The hero's picture is the reach itself, set in type: where the sender runs
// and where the desktop can go. Every entry jumps to its download card. The
// names and requirements are the site's and the README's own; the Linux apps
// say "beta" wherever the live site does.
const SENDERS = [
  { name: "Mac", req: "macOS 14+", href: "#dl-mac" },
  { name: "Linux", req: "Sender (beta)", href: "#dl-linux" },
]

const RECEIVERS = [
  { name: "iPhone & iPad", req: "iOS 15+ · iPadOS 15+", href: "#dl-ios" },
  { name: "Android", req: "Android 7.0+", href: "#dl-android" },
  { name: "Mac", req: "Receiver Mac 12+", href: "#dl-mac-receiver" },
  { name: "Linux", req: "Receiver (beta)", href: "#dl-linux-receiver" },
]

function List({ items }: { items: typeof SENDERS }) {
  return (
    <ul>
      {items.map((p) => (
        <li key={p.href}>
          <a href={p.href}>
            <span className="reach-name">{p.name}</span>
            <span className="reach-req">
              {p.req.split(" · ").map((part, i) => (
                <span key={part}>{i > 0 && " · "}<span className="no-break">{part}</span></span>
              ))}
            </span>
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
      <p className="reach-foot">Free · open source · GPL-3.0</p>
    </div>
  )
}
