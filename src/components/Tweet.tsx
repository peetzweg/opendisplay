import { useMemo } from "react"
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

// react-tweet's EmbeddedTweet without the like count and the replies link:
// those are frozen at the moment the tweet was saved and would only go stale.
// Everything else (avatar, name, text, pictures, video, quoted tweet, date)
// renders the way X shows it.
export default function Tweet({ tweet: data }: { tweet: TweetData }) {
  const tweet = useMemo(() => enrichTweet(data), [data])
  return (
    <TweetContainer>
      <TweetHeader tweet={tweet} />
      {tweet.in_reply_to_status_id_str ? <TweetInReplyTo tweet={tweet} /> : null}
      <TweetBody tweet={tweet} />
      {tweet.mediaDetails?.length ? <TweetMedia tweet={tweet} /> : null}
      {tweet.quoted_tweet ? <QuotedTweet tweet={tweet.quoted_tweet} /> : null}
      <TweetInfo tweet={tweet} />
    </TweetContainer>
  )
}
