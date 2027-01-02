import { useEffect, useRef, useState, type CSSProperties, type MouseEvent, type ReactNode } from "react"

// Demo and community videos on YouTube, behind a facade: each is our own
// poster (public/demo/, from YouTube's 1280×720 thumbnail, never upscaled)
// in a link to the video, so it works without JS and nothing loads from
// YouTube or Google until a click. A plain click swaps the box, in place,
// for the youtube-nocookie player; a modifier or middle click still opens
// YouTube. One plays at a time: starting one returns the other to its poster.

type Demo = { id: string; title: string; from: string; to: string; seconds: number }
type CommunityVideo = { id: string; title: string; author: string; seconds: number; start?: number; short?: boolean }

/** Titles from YouTube (oEmbed); the first is the featured one. */
export const DEMOS: Demo[] = [
  { id: "wyEUkMgH3zw", title: "OpenDisplay demo", from: "MacBook", to: "iPad", seconds: 47 },
  { id: "W3dGq8yXOcA", title: "OpenDisplay Mac Receiver Demo", from: "MacBook", to: "MacBook", seconds: 12 },
  { id: "XHQ1IFU43_E", title: "OpenDisplay screen extension from MacBook M5Pro to 5K iMac2017", from: "MacBook", to: "5K iMac", seconds: 15 },
]

/** Community YouTube videos featuring OpenDisplay. */
export const COMMUNITY_VIDEOS: CommunityVideo[] = [
  { id: "-rePLGyx0TY", title: "Use iPhone or iPad as Second Monitor For Mac (FREE!)", author: "Ksk Royal", seconds: 300 },
  { id: "eTlPPfVw_28", title: "Mac Apps are Finally Fun", author: "Rogi", seconds: 716, start: 609 },
  { id: "nmG96Uf3ZZY", title: "OpenDisplay repurposes Android tablet as secondary monitor", author: "Simon T.V.", seconds: 46, short: true },
]

const WIDTHS = [640, 960, 1280]
const srcset = (id: string, ext: string) => WIDTHS.map((w) => `demo/${id}-${w}.${ext} ${w}w`).join(", ")
// The drawn width: the page column (1200px at most, 20px or 40px either
// side), the two under the featured one side by side from 720px, and the
// three community videos in a row from 860px.
const SIZES = {
  featured: "(min-width: 1280px) 1200px, (min-width: 760px) calc(100vw - 80px), calc(100vw - 40px)",
  pair: "(min-width: 1280px) 588px, (min-width: 760px) calc(50vw - 52px), (min-width: 720px) calc(50vw - 32px), calc(100vw - 40px)",
  trio: "(min-width: 1280px) 384px, (min-width: 860px) calc((100vw - 128px) / 3), (min-width: 760px) calc(100vw - 80px), calc(100vw - 40px)",
}

const time = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`
const embedUrl = (id: string, start?: number) =>
  `https://www.youtube-nocookie.com/embed/${id}?autoplay=1&mute=1&rel=0&playsinline=1${start ? `&start=${start}` : ""}`
const watchUrl = (id: string, start?: number, short?: boolean) =>
  short ? `https://www.youtube.com/shorts/${id}` : `https://www.youtube.com/watch?v=${id}${start ? `&t=${start}` : ""}`

function VideoCard({
  id,
  title,
  href,
  embed,
  ariaLabel,
  badge,
  sizes,
  className,
  revealIndex,
  playing,
  onPlay,
  caption,
}: {
  id: string
  title: string
  href: string
  embed: string
  ariaLabel: string
  badge: string
  sizes: string
  className: string
  revealIndex: number
  playing: boolean
  onPlay: () => void
  caption: ReactNode
}) {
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
    <figure className={className} data-reveal style={{ "--i": revealIndex } as CSSProperties}>
      <div className="demo-frame">
        {playing ? (
          <iframe
            ref={frame}
            src={embed}
            title={title}
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
            allowFullScreen
            referrerPolicy="strict-origin-when-cross-origin"
          />
        ) : (
          <a className="demo-link" href={href} aria-label={ariaLabel} onClick={play}>
            <picture>
              <source type="image/avif" srcSet={srcset(id, "avif")} sizes={sizes} />
              <img
                src={`demo/${id}-1280.webp`}
                srcSet={srcset(id, "webp")}
                sizes={sizes}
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
            <span className="demo-time" aria-hidden="true">{badge}</span>
          </a>
        )}
      </div>
      <figcaption>{caption}</figcaption>
    </figure>
  )
}

export default function Demos() {
  const [playing, setPlaying] = useState<string | null>(null)
  return (
    <>
      <div className="demos">
        {DEMOS.map((demo, i) => {
          const featured = i === 0
          return (
            <VideoCard
              key={demo.id}
              id={demo.id}
              title={demo.title}
              href={watchUrl(demo.id)}
              embed={embedUrl(demo.id)}
              ariaLabel={`Play “${demo.title}”: ${demo.from} to ${demo.to}, ${time(demo.seconds)}`}
              badge={time(demo.seconds)}
              sizes={featured ? SIZES.featured : SIZES.pair}
              className={featured ? "demo demo-featured" : "demo"}
              revealIndex={featured ? 0 : i - 1}
              playing={playing === demo.id}
              onPlay={() => setPlaying(demo.id)}
              caption={
                <>
                  {demo.from}
                  <span className="demo-arrow" aria-hidden="true"> → </span>
                  <span className="sr-only"> to </span>
                  {demo.to}
                </>
              }
            />
          )
        })}
      </div>

      <h3 className="demos-sub" data-reveal>Featured on YouTube</h3>
      <div className="demos demos-community">
        {COMMUNITY_VIDEOS.map((video, i) => (
          <VideoCard
            key={video.id}
            id={video.id}
            title={video.title}
            href={watchUrl(video.id, video.start, video.short)}
            embed={embedUrl(video.id, video.start)}
            ariaLabel={
              video.start
                ? `Play “${video.title}” by ${video.author}, starting at ${time(video.start)}`
                : video.short
                  ? `Play “${video.title}” by ${video.author}, Short, ${time(video.seconds)}`
                  : `Play “${video.title}” by ${video.author}, ${time(video.seconds)}`
            }
            badge={video.start ? `from ${time(video.start)}` : time(video.seconds)}
            sizes={SIZES.trio}
            className="demo"
            revealIndex={i}
            playing={playing === video.id}
            onPlay={() => setPlaying(video.id)}
            caption={
              <>
                <span className="demo-title">{video.title}</span>
                <span className="demo-meta">
                  {video.author}
                  {video.start ? ` · starts at ${time(video.start)}` : video.short ? " · Short" : ""}
                </span>
              </>
            }
          />
        ))}
      </div>
    </>
  )
}
