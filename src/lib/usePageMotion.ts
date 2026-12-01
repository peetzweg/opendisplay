import { useEffect } from "react"

// What the page does once it's there, as attributes on <html> that the CSS
// reads (styles/landing.css). Everything is already on the page without it;
// this only adds the bar's material, the bar's Download once the hero's has
// gone, and things rising into view. index.html sets data-ready itself,
// before the first paint, so the hero's arrival needs no script.
export function usePageMotion() {
  useEffect(() => {
    const root = document.documentElement
    const cleanups: (() => void)[] = []

    // The bar turns into a material once the page scrolls.
    const onScroll = () => root.toggleAttribute("data-scrolled", window.scrollY > 4)
    onScroll()
    window.addEventListener("scroll", onScroll, { passive: true })
    cleanups.push(() => window.removeEventListener("scroll", onScroll))

    // The bar's Download only once the hero's own has scrolled away: one per screen.
    const heroActions = document.querySelector(".hero .actions")
    if (heroActions) {
      root.setAttribute("data-cta-here", "")
      const io = new IntersectionObserver(([e]) =>
        root.toggleAttribute("data-cta-here", e.isIntersecting || e.boundingClientRect.top > 0)
      )
      io.observe(heroActions)
      cleanups.push(() => {
        io.disconnect()
        root.removeAttribute("data-cta-here")
      })
    }

    // Rise into view, once. What's already on screen is marked before the
    // hiding rule switches on, so nothing visible blinks out and back.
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
    const fold = window.innerHeight * 0.9
    for (const el of targets) {
      if (el.getBoundingClientRect().top < fold) el.setAttribute("data-in", "")
      else seen.observe(el)
    }
    root.setAttribute("data-reveal-on", "")
    cleanups.push(() => seen.disconnect())

    return () => cleanups.forEach((fn) => fn())
  }, [])
}
