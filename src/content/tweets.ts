/// <reference types="vite/client" />
import type { Tweet } from "react-tweet/api"

// Tweets about OpenDisplay, saved by `pnpm tweets:pull <url>...` into
// ./tweets/<id>.json. Every saved tweet is shown, most liked first (as of the
// pull; `pnpm tweets:pull --refresh <url>...` updates the counts). Delete a
// file to drop its tweet.
const saved = import.meta.glob<Tweet>("./tweets/*.json", { eager: true, import: "default" })

export const TWEETS: Tweet[] = Object.values(saved).sort(
  (a, b) => b.favorite_count - a.favorite_count || b.created_at.localeCompare(a.created_at),
)
