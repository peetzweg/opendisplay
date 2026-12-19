import { useRef } from "react"
import { KOFI_URL } from "../lib/links"
import { useKofiWake } from "../lib/kofiWake"
import { KofiWordmark } from "./KofiMarks"

// The Support section's button: "Buy me a coffee on" and Ko-fi's own wordmark
// (cup and name) as one label, named "Buy me a coffee on Ko-fi". The wordmark
// is drawn inline (KofiMarks.tsx), so it's there in the first frame, and its
// cup wakes as a mouse comes near, boops on hover and passes the hop along the
// letters (lib/kofiWake.ts). The link itself is untouched by any of it.
export default function SupportButton() {
  const link = useRef<HTMLAnchorElement>(null)
  useKofiWake(link)
  return (
    <a className="button big support-button" href={KOFI_URL} ref={link}>
      <span>Buy me a coffee on</span>
      <KofiWordmark className="support-wordmark" />
    </a>
  )
}
