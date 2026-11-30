import { useMemo, type ComponentProps } from "react"
import {
  enrichTweet,
  QuotedTweet,
  TweetBody,
  TweetContainer,
  TweetHeader,
  TweetInfo,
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

// react-tweet's EmbeddedTweet without the like count and the replies link:
// those are frozen at the moment the tweet was saved and would only go stale.
// The Follow link is hidden in index.css, and videos play through TweetVideo
// (see there why). Everything else (avatar, name, text, pictures, quoted
// tweet, date) renders the way X shows it.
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
