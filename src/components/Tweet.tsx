import { useMemo, type ComponentProps } from "react"
import {
  enrichTweet,
  QuotedTweet,
  TweetBody,
  TweetContainer,
  TweetHeader,
  TweetInReplyTo,
  TweetMedia,
} from "react-tweet"
import type { Tweet as TweetData } from "react-tweet/api"
import TweetVideo from "./TweetVideo"

// react-tweet loads every image right away; the wall holds dozens of tweets,
// so only the ones near the screen should.
const components = {
  AvatarImg: (props: ComponentProps<"img">) => <img {...props} loading="lazy" decoding="async" />,
  MediaImg: (props: ComponentProps<"img">) => <img {...props} loading="lazy" decoding="async" />,
}

// The date in UTC, without the time: react-tweet formats the time in the
// visitor's time zone, so the prerender (built in one zone) and the visitor's
// first render disagree in every other zone, and React throws the page's
// markup away. A date in UTC reads the same for the build and every visitor.
const DATE = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" })

/** react-tweet's TweetInfo, with the date the same in every time zone. */
function TweetInfo({ tweet }: { tweet: ReturnType<typeof enrichTweet> }) {
  const at = new Date(tweet.created_at)
  const date = DATE.format(at)
  return (
    <div className="tweet-info">
      <a className="tweet-date" href={tweet.url} target="_blank" rel="noopener noreferrer" aria-label={date}>
        <time dateTime={at.toISOString()}>{date}</time>
      </a>
      <a
        className="tweet-info-link"
        href="https://help.x.com/en/x-for-websites-ads-info-and-privacy"
        target="_blank"
        rel="noopener noreferrer"
        aria-label="Twitter for Websites, Ads Information and Privacy"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M13.5 8.5c0 .83-.67 1.5-1.5 1.5s-1.5-.67-1.5-1.5S11.17 7 12 7s1.5.67 1.5 1.5zM13 17v-5h-2v5h2zm-1 5.25c5.66 0 10.25-4.59 10.25-10.25S17.66 1.75 12 1.75 1.75 6.34 1.75 12 6.34 22.25 12 22.25zM20.25 12c0 4.56-3.69 8.25-8.25 8.25S3.75 16.56 3.75 12 7.44 3.75 12 3.75s8.25 3.69 8.25 8.25z" />
        </svg>
      </a>
    </div>
  )
}

// react-tweet's EmbeddedTweet without the like count and the replies link:
// those are frozen at the moment the tweet was saved and would only go stale.
// The Follow link is hidden in index.css, and videos play through TweetVideo
// (see there why). Everything else (avatar, name, text, pictures, quoted
// tweet, date) renders the way X shows it,
// the date in UTC and without the time (TweetInfo above).
export default function Tweet({ tweet: data }: { tweet: TweetData }) {
  const tweet = useMemo(() => enrichTweet(data), [data])
  const video = tweet.mediaDetails?.find((media) => media.type === "video" || media.type === "animated_gif")
  return (
    <TweetContainer>
      <TweetHeader tweet={tweet} components={components} />
      {tweet.in_reply_to_status_id_str ? <TweetInReplyTo tweet={tweet} /> : null}
      <TweetBody tweet={tweet} />
      {video ? <TweetVideo media={video} /> : tweet.mediaDetails?.length ? <TweetMedia tweet={tweet} components={components} /> : null}
      {tweet.quoted_tweet ? <QuotedTweet tweet={tweet.quoted_tweet} components={components} /> : null}
      <TweetInfo tweet={tweet} />
    </TweetContainer>
  )
}
