/// <reference types="vite/client" />
import type { Tweet } from "react-tweet/api"

// Tweets about OpenDisplay, saved by `pnpm tweets:pull <url>...` into
// ./tweets/<id>.json. Every saved tweet is shown, newest first; delete its
// file to drop it.
const saved = import.meta.glob<Tweet>("./tweets/*.json", { eager: true, import: "default" })

export const TWEETS: Tweet[] = Object.values(saved).sort((a, b) =>
  b.created_at.localeCompare(a.created_at),
)
