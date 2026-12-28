import { useEffect } from "react"

// What the page does once it's there, as attributes on <html> that the CSS
// reads (styles/landing.css). Everything is already on the page without it;
// this only adds things rising into view as they're scrolled to.
// index.html does the rest before the first paint, so it's right in the
// very first frame: data-ready (the hero's arrival, on CSS alone), and the
// bar's material, Download and icon, which follow the scroll from the start.
export function usePageMotion() {
  useEffect(() => {
    const root = document.documentElement
    const cleanups: (() => void)[] = []

    // The bar's state is index.html's; in development the markup arrives
    // after that script ran, so bring it up to date once.
    ;(window as { __odSync?: () => void }).__odSync?.()

    // Rise into view, once. Everything that's on screen now, or above it,
    // even by a sliver at the bottom, is marked before the hiding rule
    // switches on, so nothing visible blinks out and back.
    const targets = Array.from(document.querySelectorAll("[data-reveal]"))
    const seen = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue
          e.target.setAttribute("data-in", "")
          seen.unobserve(e.target)
        }
      },
      { rootMargin: "0px 0px -10% 0px" }
    )
    const fold = window.innerHeight
    for (const el of targets) {
      if (el.getBoundingClientRect().top < fold) el.setAttribute("data-in", "")
      else seen.observe(el)
    }
    root.setAttribute("data-reveal-on", "")
    cleanups.push(() => seen.disconnect())

    return () => cleanups.forEach((fn) => fn())
  }, [])
}
