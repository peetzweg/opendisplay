import { useState } from "react"
import type { Tweet as TweetData } from "react-tweet/api"
import { TWEETS } from "../content/tweets"
import Tweet from "./Tweet"

// Tweets are a masonry wall: wide screens get three columns, each tweet going
// into the shortest one so far. Heights can't be measured in the prerender, so
// they're estimated from the text and the media sizes; close is good enough.
// Narrower screens drop the columns and show the tweets newest first (see
// index.css).
//
// A long wall starts folded to the newest tweets so the page stays short:
// six on wide screens and three on narrow ones. The fold is CSS, so it works
// before React loads. The six are placed first, so the folded wall is even too.
const COLUMNS = 3
const FOLDED = 6
const FOLDED_PHONE = 3

export default function TweetWall() {
  const [folded, setFolded] = useState(true)
  if (!TWEETS.length) return null
  return (
    <div className={`tweet-wall${folded ? " is-folded" : ""}`} data-theme="light">
      <div className="tweet-columns">
        {placeInColumns(TWEETS, COLUMNS).map((column, c) => (
          <div className="tweet-column" key={c}>
            {column.map(({ tweet, index }) => (
              <div
                key={tweet.id_str}
                className={`tweet-cell${index >= FOLDED ? " is-extra" : ""}${index >= FOLDED_PHONE ? " is-extra-phone" : ""}`}
                style={{ order: index }}
              >
                <Tweet tweet={tweet} />
              </div>
            ))}
          </div>
        ))}
      </div>
      {TWEETS.length > FOLDED_PHONE && (
        <div className={`tweet-more${TWEETS.length <= FOLDED ? " is-phone-only" : ""}`}>
          <button type="button" aria-expanded={!folded} onClick={() => setFolded(!folded)}>
            {folded ? `Show all ${TWEETS.length} posts` : "Show fewer"}
          </button>
        </div>
      )}
    </div>
  )
}

function placeInColumns(tweets: TweetData[], count: number) {
  const columns = Array.from({ length: count }, () => ({ height: 0, items: [] as { tweet: TweetData; index: number }[] }))
  tweets.forEach((tweet, index) => {
    const shortest = columns.reduce((a, b) => (b.height < a.height ? b : a))
    shortest.items.push({ tweet, index })
    shortest.height += estimateHeight(tweet) + 20
  })
  return columns.map((column) => column.items)
}

// Roughly react-tweet's layout at a 315px column: 283px of content width,
// about 38 Latin or 18 CJK characters per 22px line.
const CONTENT_WIDTH = 283
function estimateHeight(tweet: TweetData, quoted = false): number {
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
  if ("quoted_tweet" in tweet && tweet.quoted_tweet) height += estimateHeight(tweet.quoted_tweet as TweetData, true) + 12
  return height
}
