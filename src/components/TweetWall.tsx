import { useEffect, useMemo, useRef, useState } from "react"
import type { Tweet as TweetData } from "react-tweet/api"
import { TWEETS } from "../content/tweets"
import Tweet from "./Tweet"

// The tweets as a masonry wall, most liked at the top. Folded, the wall is a
// window one screen tall that the columns drift up through, each at its own
// pace, endlessly (every column is drawn twice, so it loops without a seam).
// It keeps going under the pointer and holds while a video plays.
// "Show all" unfolds it into the whole wall, to scroll through on your own.
//
// Tweets go into the shortest column so far. Heights can't be measured before
// the tweets render, so they're estimated from the text and the media sizes.
const GAP = 20
const MIN_COLUMN = 290
const MAX_COLUMNS = 5
const SPEED = 16 // px per second
const PHONE_SPEED = 30 // one column on a small screen shows little at once, so it moves faster

export default function TweetWall() {
  const wallRef = useRef<HTMLDivElement>(null)
  const trackRefs = useRef<(HTMLDivElement | null)[]>([])
  const [count, setCount] = useState(3)
  // Placed for the real column count: until then the columns are unseen
  // (styles/landing.css), so the prerendered three never re-flow on screen.
  const [placed, setPlaced] = useState(false)
  const [open, setOpen] = useState(false)
  // The loop's second copy is drawn in the browser only, to keep the
  // prerendered page half the size.
  const [looping, setLooping] = useState(false)
  useEffect(() => setLooping(true), [])
  const columns = useMemo(() => placeInColumns(TWEETS, count), [count])

  // As many columns of at least MIN_COLUMN as fit.
  useEffect(() => {
    const wall = wallRef.current
    if (!wall) return
    const observer = new ResizeObserver(([entry]) => {
      const width = entry.contentRect.width
      setCount(Math.max(1, Math.min(MAX_COLUMNS, Math.floor((width + GAP) / (MIN_COLUMN + GAP)))))
      setPlaced(true)
    })
    observer.observe(wall.querySelector(".tweet-columns")!)
    return () => observer.disconnect()
  }, [])

  // The drift. Stops off screen and for reduced motion.
  useEffect(() => {
    const wall = wallRef.current
    const tracks = trackRefs.current.slice(0, count)
    if (!wall || open) {
      tracks.forEach((track) => track && (track.style.transform = ""))
      return
    }
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return

    let visible = false
    const io = new IntersectionObserver(([entry]) => { visible = entry.isIntersecting })
    io.observe(wall)
    // Someone watching a video, or tabbing through with the keyboard, gets a
    // wall that holds still.
    const holdStill = () =>
      !!wall.querySelector(":focus-visible") ||
      [...wall.querySelectorAll<HTMLIFrameElement>(".tweet-video iframe")].some((frame) => {
        const video = frame.contentDocument?.querySelector("video")
        return !!video && !video.paused && !video.ended
      })

    const offsets = tracks.map(() => 0)
    // A slightly different pace per column, so they float rather than march.
    const base = count === 1 ? PHONE_SPEED : SPEED
    const speeds = tracks.map((_, i) => base * (0.8 + 0.4 * ((i * 0.618) % 1)))
    let previous = performance.now()
    let frame = 0
    const tick = (now: number) => {
      const dt = Math.min(now - previous, 100) / 1000
      previous = now
      if (visible && !holdStill()) {
        tracks.forEach((track, i) => {
          const height = (track?.firstElementChild as HTMLElement | null)?.offsetHeight
          if (!track || !height) return
          offsets[i] = (offsets[i] + dt * speeds[i]) % height
          track.style.transform = `translate3d(0, ${-offsets[i]}px, 0)`
        })
      }
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
    return () => {
      cancelAnimationFrame(frame)
      io.disconnect()
    }
  }, [count, open])

  if (!TWEETS.length) return null

  const fold = () => {
    setOpen(false)
    requestAnimationFrame(() => wallRef.current?.scrollIntoView({ block: "start" }))
  }

  return (
    <div ref={wallRef} className={`tweet-wall${open ? " is-open" : ""}`} data-theme="light" data-placed={placed ? "" : undefined}>
      <div className="tweet-columns">
        {columns.map((column, c) => (
          <div className="tweet-column" key={c}>
            <div className="tweet-track" ref={(el) => { trackRefs.current[c] = el }}>
              <div className="tweet-copy">
                {column.map((tweet) => <Tweet key={tweet.id_str} tweet={tweet} />)}
              </div>
              {looping && !open && (
                <div className="tweet-copy" aria-hidden="true" inert>
                  {column.map((tweet) => <Tweet key={tweet.id_str} tweet={tweet} />)}
                </div>
              )}
            </div>
          </div>
        ))}
      </div>
      {!open && (
        <>
          <div className="tweet-edge is-top" aria-hidden="true"><i /><i /><i /><i /><i /><i /></div>
          <div className="tweet-edge is-bottom" aria-hidden="true"><i /><i /><i /><i /><i /><i /></div>
        </>
      )}
      <div className="tweet-more">
        <button type="button" aria-expanded={open} onClick={open ? fold : () => setOpen(true)}>
          {open ? "Show fewer" : `Show all ${TWEETS.length} posts`}
        </button>
      </div>
    </div>
  )
}

function placeInColumns(tweets: TweetData[], count: number) {
  const columns = Array.from({ length: count }, () => ({ height: 0, tweets: [] as TweetData[] }))
  for (const tweet of tweets) {
    const shortest = columns.reduce((a, b) => (b.height < a.height ? b : a))
    shortest.tweets.push(tweet)
    shortest.height += estimateHeight(tweet) + GAP
  }
  return columns.map((column) => column.tweets)
}

// Roughly react-tweet's layout in a 300px column: about 38 Latin or 18 CJK
// characters per 22px line, and media at its own aspect ratio.
const CONTENT_WIDTH = 270
type Measurable = Pick<TweetData, "text" | "display_text_range" | "mediaDetails"> & { quoted_tweet?: Measurable }
function estimateHeight(tweet: Measurable, quoted = false): number {
  const [start, end] = tweet.display_text_range ?? [0, tweet.text.length]
  const text = [...tweet.text].slice(start, end).join("")
  const lines = text.split("\n").reduce((sum, line) => {
    const units = [...line].reduce((n, ch) => n + (ch.codePointAt(0)! >= 0x2e80 ? 2 : 1), 0)
    return sum + Math.max(1, Math.ceil(units / 38))
  }, 0)
  let height = (quoted ? 60 : 150) + lines * 22
  const media = tweet.mediaDetails ?? []
  if (media.length === 1) {
    const { width, height: h } = media[0].original_info
    height += Math.min(CONTENT_WIDTH * (h / width), 360) + 12
  } else if (media.length > 1) {
    height += CONTENT_WIDTH * 0.5625 + 12
  }
  if (tweet.quoted_tweet) height += estimateHeight(tweet.quoted_tweet, true) + 12
  return height
}
