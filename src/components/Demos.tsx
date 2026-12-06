import { useEffect, useRef, useState, type CSSProperties, type MouseEvent } from "react"

// The owner's demo videos on YouTube, behind a facade: each is our own
// poster (public/demo/, from YouTube's 1280×720 thumbnail, never upscaled)
// in a link to the video, so it works without JS and nothing loads from
// YouTube or Google until a click. A plain click swaps the box, in place,
// for the youtube-nocookie player; a modifier or middle click still opens
// YouTube. One plays at a time: starting one returns the other to its poster.

type Demo = { id: string; title: string; from: string; to: string; seconds: number }

/** Titles from YouTube (oEmbed); the first is the featured one. */
export const DEMOS: Demo[] = [
  { id: "wyEUkMgH3zw", title: "OpenDisplay demo", from: "MacBook", to: "iPad", seconds: 47 },
  { id: "W3dGq8yXOcA", title: "OpenDisplay Mac Receiver Demo", from: "MacBook", to: "MacBook", seconds: 12 },
  { id: "XHQ1IFU43_E", title: "OpenDisplay screen extension from MacBook M5Pro to 5K iMac2017", from: "MacBook", to: "5K iMac", seconds: 15 },
]

const WIDTHS = [640, 960, 1280]
const srcset = (id: string, ext: string) => WIDTHS.map((w) => `demo/${id}-${w}.${ext} ${w}w`).join(", ")
// The drawn width: the page column (1200px at most, 20px or 40px either
// side), the two under the featured one side by side from 720px.
const SIZES = {
  featured: "(min-width: 1280px) 1200px, (min-width: 760px) calc(100vw - 80px), calc(100vw - 40px)",
  pair: "(min-width: 1280px) 588px, (min-width: 760px) calc(50vw - 52px), (min-width: 720px) calc(50vw - 32px), calc(100vw - 40px)",
}

const time = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`

function Video({ demo, i, playing, onPlay }: { demo: Demo; i: number; playing: boolean; onPlay: () => void }) {
  const featured = i === 0
  const frame = useRef<HTMLIFrameElement>(null)
  // The player takes the focus from the link it replaced, so a keyboard
  // stays with the video.
  useEffect(() => {
    if (playing) frame.current?.focus()
  }, [playing])
  const play = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
    e.preventDefault()
    onPlay()
  }
  return (
    <figure className={featured ? "demo demo-featured" : "demo"} data-reveal style={{ "--i": featured ? 0 : i - 1 } as CSSProperties}>
      <div className="demo-frame">
        {playing ? (
          <iframe
            ref={frame}
            src={`https://www.youtube-nocookie.com/embed/${demo.id}?autoplay=1&mute=1&rel=0&playsinline=1`}
            title={demo.title}
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
            allowFullScreen
            referrerPolicy="strict-origin-when-cross-origin"
          />
        ) : (
          <a
            className="demo-link"
            href={`https://www.youtube.com/watch?v=${demo.id}`}
            aria-label={`Play “${demo.title}”: ${demo.from} to ${demo.to}, ${time(demo.seconds)}`}
            onClick={play}
          >
            <picture>
              <source type="image/avif" srcSet={srcset(demo.id, "avif")} sizes={featured ? SIZES.featured : SIZES.pair} />
              <img
                src={`demo/${demo.id}-1280.webp`}
                srcSet={srcset(demo.id, "webp")}
                sizes={featured ? SIZES.featured : SIZES.pair}
                width={1280}
                height={720}
                alt=""
                loading="lazy"
                decoding="async"
              />
            </picture>
            <span className="demo-play" aria-hidden="true">
              <svg viewBox="0 0 24 24">
                <path d="M8 5.6v12.8a1 1 0 0 0 1.5.86l10.2-6.4a1 1 0 0 0 0-1.72L9.5 4.74A1 1 0 0 0 8 5.6Z" />
              </svg>
            </span>
            <span className="demo-time" aria-hidden="true">{time(demo.seconds)}</span>
          </a>
        )}
      </div>
      <figcaption>
        {demo.from}
        <span className="demo-arrow" aria-hidden="true"> → </span>
        <span className="sr-only"> to </span>
        {demo.to}
      </figcaption>
    </figure>
  )
}

export default function Demos() {
  const [playing, setPlaying] = useState<string | null>(null)
  return (
    <div className="demos">
      {DEMOS.map((demo, i) => (
        <Video key={demo.id} demo={demo} i={i} playing={playing === demo.id} onPlay={() => setPlaying(demo.id)} />
      ))}
    </div>
  )
}
