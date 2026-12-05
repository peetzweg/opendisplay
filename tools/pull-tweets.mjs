// Saves tweets for the wall of love on the website. Each one lands in
// src/content/tweets/<id>.json and the site renders it from there with
// react-tweet, so the build never talks to X and a deleted tweet stays up.
// Every saved tweet is shown; delete its file to drop it.
//
//   pnpm tweets:pull <id or URL>...
//
// Tweets already saved are skipped; pass --refresh to pull them again.
import { access, mkdir, writeFile } from "node:fs/promises"
import { setTimeout as sleep } from "node:timers/promises"
import { getTweet } from "react-tweet/api"

const dir = new URL("../src/content/tweets/", import.meta.url)
const args = process.argv.slice(2)
const refresh = args.includes("--refresh")
const ids = args
  .filter((arg) => !arg.startsWith("--"))
  .map((arg) => (arg.match(/\/status(?:es)?\/(\d+)/) ?? arg.match(/^(\d+)$/))?.[1])

if (!ids.length || ids.includes(undefined)) {
  console.error("Usage: pnpm tweets:pull [--refresh] <id or URL>...")
  process.exit(1)
}

await mkdir(dir, { recursive: true })
const missing = []
for (const id of ids) {
  const file = new URL(`${id}.json`, dir)
  if (!refresh && (await exists(file))) {
    console.log(`${id}: already saved`)
    continue
  }
  const tweet = await pull(id)
  if (!tweet) {
    missing.push(id)
    continue
  }
  await writeFile(file, `${JSON.stringify(tweet, null, 2)}\n`)
  console.log(`${id}: @${tweet.user.screen_name}, ${tweet.created_at.slice(0, 10)}: ${tweet.text.slice(0, 60).replace(/\s+/g, " ")}`)
}

if (missing.length) {
  console.error(`\nNot found (deleted, protected or age-restricted): ${missing.join(" ")}`)
  process.exitCode = 1
}

/** One tweet from X's embed API, waiting and retrying when it's rate limited. */
async function pull(id) {
  for (let attempt = 0; attempt < 4; attempt++) {
    try {
      const tweet = await getTweet(id)
      await sleep(300)
      return tweet
    } catch (error) {
      const wait = 15_000 * 2 ** attempt
      console.error(`${id}: ${error.message}; trying again in ${wait / 1000}s`)
      await sleep(wait)
    }
  }
  return undefined
}

async function exists(file) {
  return access(file).then(() => true, () => false)
}
