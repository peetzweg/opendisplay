// The hero's rotating word: "Use your ___ as your Mac's second monitor."
// Every visitor gets every word; their own platform's come first.
// index.html detects the platform before the first paint (html[data-platform]:
// "android", "linux", "iphone" or "ipad"; none for Mac and everything else).
// The page carries a rotor for each (ROTORS) and CSS shows the visitor's, so
// their own first word is there from the first frame.

/** Today's list, in today's order: what a Mac (and everyone else) sees. */
const TODAY = [
  "partner's iPad",
  "5K iMac",
  "spare MacBook",
  "iPhone",
  "girlfriend's iPad",
  "mother's iPad",
  "kid's iPad",
  "dusty iPad",
  "Android tablet",
  "iPad",
]

// Android phones and tablets run the Android receiver (Android 7.0+).
export const ANDROID_WORDS = ["partner's Pixel", "old Galaxy Tab", "Android tablet", "kid's Galaxy Tab", "spare Pixel"]

// The Linux receiver turns a Linux machine into the display.
export const LINUX_WORDS = ["old ThinkPad", "spare ThinkPad", "Linux laptop", "dusty ThinkPad"]

const IPHONE_FIRST = ["iPhone", "partner's iPad", "girlfriend's iPad", "mother's iPad", "kid's iPad", "dusty iPad", "iPad"]
const IPAD_FIRST = ["partner's iPad", "girlfriend's iPad", "mother's iPad", "kid's iPad", "dusty iPad", "iPad", "iPhone"]
export const IOS_WORDS = IPHONE_FIRST

/** Every word, in today's order, then the Android and Linux additions. */
export const ALL_WORDS = [...new Set([...TODAY, ...ANDROID_WORDS, ...LINUX_WORDS])]

export type Platform = "android" | "linux" | "iphone" | "ipad" | undefined

/** Every platform the hero has a rotor for; undefined is the default. */
export const ROTORS: Platform[] = [undefined, "ipad", "iphone", "android", "linux"]

/** The platform's own words first, then all the rest in their usual order. */
export function wordsFor(platform: Platform): string[] {
  const first =
    platform === "android" ? ANDROID_WORDS
    : platform === "linux" ? LINUX_WORDS
    : platform === "iphone" ? IPHONE_FIRST
    : platform === "ipad" ? IPAD_FIRST
    : []
  return [...first, ...ALL_WORDS.filter((w) => !first.includes(w))]
}
