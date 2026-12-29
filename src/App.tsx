import { useEffect, useState } from "react"
import { MotionConfig } from "motion/react"
import TweetWall from "./components/TweetWall"
import SiteFooter from "./components/SiteFooter"
import SupportNudge from "./components/SupportNudge"
import SupportToast from "./components/SupportToast"
import TextRotate from "./components/TextRotate"
import SupportButton from "./components/SupportButton"
import PlatformPanel from "./components/PlatformPanel"
import Demos from "./components/Demos"
import PlatformLogo from "./components/PlatformLogo"
import { HowSteps } from "./components/HowArt"
import { usePageMotion } from "./lib/usePageMotion"
import { ROTORS, wordsFor, type Platform } from "./lib/heroWords"
import { APP_STORE_QR, GOOGLE_PLAY_QR, type StoreQr } from "./lib/storeQr"

const APP_STORE_URL = "https://apps.apple.com/us/app/opendisplay/id6780264891"
const ANDROID_STORE_URL = "https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay"
const ANDROID_BETA_GROUP_URL = "https://groups.google.com/g/opendisplay"
const ANDROID_BETA_TESTER_URL = "https://play.google.com/apps/testing/com.peetzweg.opendisplay"
const OBTAINIUM_REPO_URL = "https://github.com/ImranR98/Obtainium"
const ANDROID_SIGNING_CERT_SHA256 =
  "19:48:31:ED:77:36:F3:6D:8B:4B:26:55:43:59:56:E6:E0:F2:46:ED:75:64:80:77:AC:E7:C7:F6:4F:97:E9:DD"
// The Linux sender (od-sender) and receiver (od-receiver) ship with the
// shared vX.Y.Z release: sender tarballs with an installer, receiver
// Flatpak bundles, and in-repo PKGBUILDs for Arch (the AUR package follows
// once AUR registration reopens). Docs: /docs/linux/ (content/docs/linux/,
// prerendered by tools/docs.mjs); linux/README.md mirrors them for GitHub.
const LINUX_DOCS_URL = "docs/linux/"
const LINUX_RECEIVER_URL = "docs/linux/receiver/"
// The latest release's files, every platform: under the Windows cards, and
// the Linux cards' Downloads link.
const LATEST_RELEASE_URL = "https://github.com/peetzweg/opendisplay/releases/latest"
// The Windows sender (OpenDisplay.exe, od-sender.exe) and receiver
// (od-receiver.exe) ship as a beta, as zips for x64 and Arm64 in the same
// vX.Y.Z release. Docs: /docs/windows/ (content/docs/windows/).
const WINDOWS_SENDER_URL = "docs/windows/sender/"
const WINDOWS_RECEIVER_URL = "docs/windows/receiver/"
const LATEST_DOWNLOAD = "https://github.com/peetzweg/opendisplay/releases/latest/download/"
// The Windows cards link the zips themselves, one per architecture. The
// Linux cards keep Get started to the docs (owner, 2026-12-15): Linux users
// pick between the installer, the Flatpak and the Arch package there.
const WINDOWS_X64_URL = LATEST_DOWNLOAD + "od-receiver-x86_64-pc-windows-msvc.zip"
const WINDOWS_ARM64_URL = LATEST_DOWNLOAD + "od-receiver-aarch64-pc-windows-msvc.zip"
const WINDOWS_SENDER_X64_URL = LATEST_DOWNLOAD + "od-sender-x86_64-pc-windows-msvc.zip"
const WINDOWS_SENDER_ARM64_URL = LATEST_DOWNLOAD + "od-sender-aarch64-pc-windows-msvc.zip"
// Beta testers' one place to report a problem (.github/ISSUE_TEMPLATE/windows-beta.yml).
const WINDOWS_REPORT_URL = "https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml"
const MAC_DMG_URL = "https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay.dmg"
const MAC_RECEIVER_DMG_URL = "https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplayReceiver.dmg"
const ANDROID_APK_URL = LATEST_DOWNLOAD + "OpenDisplay-Android.apk"
const GITHUB_URL = "https://github.com/peetzweg/opendisplay"
// Obtainium decodes additionalSettings separately. Skip tags that are
// still building and have no matching release APK yet.
const OBTAINIUM_ADD_URL =
  "obtainium://app/" +
  encodeURIComponent(
    JSON.stringify({
      id: "com.peetzweg.opendisplay",
      url: GITHUB_URL,
      author: "peetzweg",
      name: "OpenDisplay",
      additionalSettings: JSON.stringify({
        apkFilterRegEx: "^OpenDisplay-Android\\.apk$",
        fallbackToOlderReleases: true,
      }),
    })
  )
// Every release, older ones included: one line under the Download heading.
const ALL_RELEASES_URL = "https://github.com/peetzweg/opendisplay/releases"


/** A drawback in the comparison tables, OpenDisplay's own included: a red ✕
 *  and what's wrong in full-strength text. A bare ✕ is read out as "No". */
function No({ children, os = false }: { children?: React.ReactNode; os?: boolean }) {
  return (
    <td className={os ? "mark-no os" : "mark-no"}>
      <span className="x" aria-hidden="true">✕</span>
      {children ? <>{" "}{children}</> : <span className="sr-only">No</span>}
    </td>
  )
}

/** Once, under the Download heading and above every group: older versions
    of every platform live on GitHub. */
function AllReleases() {
  return (
    <p className="download-more" data-reveal>
      Looking for an older version? <a href={ALL_RELEASES_URL}>Browse all releases ↗</a>
    </p>
  )
}

/** A card's download, one button per CPU architecture: the common one
    first and primary, each with a plain-words hint at which PCs it fits,
    and under them the install guide and every file of the latest release. */
function ArchDownloads({ files, guide }: { files: { arch: string; hint: string; href: string }[]; guide: string }) {
  return (
    <>
      <div className="card-action arch">
        {files.map((f, i) => (
          <a key={f.arch} className={i === 0 ? "button primary" : "button"} href={f.href}>
            <span className="sr-only">Download for </span>{f.arch}<span className="arch-hint">{` ${f.hint}`}</span>
          </a>
        ))}
      </div>
      <p className="arch-guide"><a href={guide}>Install guide →</a><a href={LATEST_RELEASE_URL}>All downloads ↗</a></p>
    </>
  )
}

/** A store's QR code on its Download card, for the phone in your hand
    (pointer screens only). The white tile is the quiet zone; the size per
    module is in landing.css. */
function QrCode({ code, store, label }: { code: StoreQr; store: "apple" | "google"; label: string }) {
  return (
    <span className={`qr ${store}`}>
      <svg viewBox={`0 0 ${code.n} ${code.n}`} shapeRendering="crispEdges" role="img" aria-label={label}>
        <path fill="#000" d={code.d} />
      </svg>
    </span>
  )
}

function GitHubLogo() {
  return (
    <svg className="gh-logo" viewBox="0 0 16 16" aria-hidden="true">
      <path
        fillRule="evenodd"
        d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"
      />
    </svg>
  )
}

/** A Homebrew line with a copy button. The line itself stays selectable. */
function Brew({ command }: { command: string }) {
  const [copied, setCopied] = useState(false)
  const copy = () => {
    navigator.clipboard?.writeText(command).then(
      () => {
        setCopied(true)
        setTimeout(() => setCopied(false), 1600)
      },
      () => {}
    )
  }
  return (
    <p className="brew">
      <code>{command}</code>
      <button type="button" className="copy" onClick={copy} data-copied={copied ? "" : undefined} aria-label={`Copy ${command}`}>
        {copied ? "Copied" : "Copy"}
      </button>
    </p>
  )
}

export default function App() {
  // Baked in at build time (vite.config.ts) so the version is there from the
  // first paint, then refreshed from the GitHub API.
  const [macVer, setMacVer] = useState<string | null>(__MAC_VERSION__)
  // Baked in at build time (vite.config.ts), then refreshed from the GitHub
  // API like the live site did. The last good count is remembered, for
  // visitors whose anonymous GitHub quota is used up.
  const [starCount, setStarCount] = useState<string | null>(
    __STAR_COUNT__ === null ? null : __STAR_COUNT__.toLocaleString("en-US")
  )
  // The rotating word holds still for anyone who asked for less motion.
  const [rotate, setRotate] = useState(true)
  // The visitor's platform words first (lib/heroWords.ts). index.html sets
  // html[data-platform] before the first paint, but the prerender can't know
  // it: so the page carries one rotor per platform, each starting on its own
  // first word, and CSS shows the one for html[data-platform] (none: the
  // default, also what no-JS and search engines get). The first client render
  // is the same set, so hydration matches; then only the visitor's rotor is
  // kept, mounted as it was, and it rotates from the word already showing.
  const [platform, setPlatform] = useState<Platform | null>(null)
  useEffect(() => {
    setPlatform((document.documentElement.dataset.platform as Platform) ?? undefined)
  }, [])

  usePageMotion()

  useEffect(() => {
    setRotate(!window.matchMedia("(prefers-reduced-motion: reduce)").matches)
  }, [])

  // Open a linked FAQ <details> (e.g. #faq-android from the Android card).
  useEffect(() => {
    const openDetailsTarget = () => {
      const id = window.location.hash.slice(1)
      if (!id) return
      const el = document.getElementById(id)
      if (el instanceof HTMLDetailsElement) el.open = true
    }
    openDetailsTarget()
    window.addEventListener("hashchange", openDetailsTarget)
    return () => window.removeEventListener("hashchange", openDetailsTarget)
  }, [])

  // Progressive enhancement: current release version + live star count.
  // Fails silent (offline / rate-limited): the page works without it.
  useEffect(() => {
    fetch("https://api.github.com/repos/peetzweg/opendisplay/releases/latest", {
      headers: { Accept: "application/vnd.github+json" },
    })
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        if (data && data.tag_name) setMacVer(data.tag_name)
      })
      .catch(() => {})

    fetch("https://api.github.com/repos/peetzweg/opendisplay", {
      headers: { Accept: "application/vnd.github+json" },
    })
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        if (data && typeof data.stargazers_count === "number") {
          setStarCount(data.stargazers_count.toLocaleString("en-US"))
          try {
            localStorage.setItem("od-stars", String(data.stargazers_count))
          } catch {}
          return
        }
        throw new Error("no count")
      })
      .catch(() => {
        try {
          const cached = Number(localStorage.getItem("od-stars"))
          if (cached > 0) setStarCount(cached.toLocaleString("en-US"))
        } catch {}
      })
  }, [])

  // Scroll-spy: keep the URL fragment in sync with the section at the top of
  // the viewport so any section is directly shareable. replaceState avoids
  // both a scroll jump and flooding the back button with history entries.
  useEffect(() => {
    const sections = Array.from(document.querySelectorAll("main > section"))
    if (!sections.length) return
    let raf = 0
    const sync = () => {
      raf = 0
      // Trigger line just below the sticky bar.
      const line = 80
      let current = ""
      for (const s of sections) {
        if (s.getBoundingClientRect().top <= line) current = s.id
      }
      const hash = current ? `#${current}` : ""
      if (hash !== window.location.hash) {
        // Empty hash → drop the fragment entirely (keeps the base path/query).
        const url = hash || window.location.pathname + window.location.search
        window.history.replaceState(null, "", url)
      }
    }
    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(sync)
    }
    sync()
    window.addEventListener("scroll", onScroll, { passive: true })
    return () => {
      window.removeEventListener("scroll", onScroll)
      if (raf) cancelAnimationFrame(raf)
    }
  }, [])

  return (
    // motion's springs (the rotating word) follow the visitor's
    // reduced-motion setting too.
    <MotionConfig reducedMotion="user">
      <a className="skip" href="#main">Skip to content</a>

      <header className="bar">
        <div className="bar-inner">
          {/* The icon "hands off" from the hero to the bar once the hero's has
              scrolled under it: html[data-nav-logo], set by index.html's
              first-paint script from the first frame (styles/landing.css). */}
          <a className="wordmark" href="./">
            <img className="nav-logo" src="logo.png" alt="" width={34} height={34} />
            <span className="wordmark-name">OpenDisplay</span>
          </a>
          <nav aria-label="Sections">
            <a className="nav-link" href="#demo">Demo</a>
            <a className="nav-link" href="#support">Donate</a>
            <a className="nav-link" href="#features">Features</a>
            <a className="nav-link" href="#wall-of-love">Wall of love</a>
            <a className="nav-link" href="#why">Compare</a>
            <a className="nav-link" href="#faq">FAQ</a>
            <a className="nav-link" href="docs/">Docs</a>
            <a className="nav-link" href="#contribute">Contribute</a>
            {/* The name says the count it shows, so voice control ("click 6,764") finds it. */}
            <a className="nav-link gh" href={GITHUB_URL} title="Star OpenDisplay on GitHub" aria-label={starCount ? `OpenDisplay on GitHub, ${starCount} stars` : "OpenDisplay on GitHub"}>
              <GitHubLogo />
              {/* Room for the count is kept from the start, so its arrival shifts nothing. */}
              <span className="gh-stars">{starCount}</span>
            </a>
            <a className="button small primary" href="#download">Download</a>
          </nav>
        </div>
      </header>

      <main id="main">
        {/* 1 · The idea */}
        <section className="hero">
          <div className="hero-text">
            <img
              className="hero-logo"
              src="logo.png"
              alt="OpenDisplay"
              width="88"
              height="88"
            />
            <h1>
              <span className="pair">
              <span className="line" style={{ "--i": 2 } as React.CSSProperties}>Use your</span>{" "}
              <span className="line" style={{ "--i": 3 } as React.CSSProperties}>
                {ROTORS.filter((p) => platform === null || p === platform).map((p) => (
                  <span key={p ?? "default"} className="rotor" data-for={p ?? ""}>
                    <TextRotate
                      as="span"
                      texts={wordsFor(p)}
                      auto={rotate && platform !== null}
                      mainClassName="rotator-pill"
                      splitLevelClassName="rotator-line"
                      staggerFrom="last"
                      staggerDuration={0.025}
                      rotationInterval={2200}
                      transition={{ type: "spring", damping: 30, stiffness: 400 }}
                      initial={{ y: "100%", opacity: 0 }}
                      animate={{ y: 0, opacity: 1 }}
                      exit={{ y: "-120%", opacity: 0 }}
                    />
                  </span>
                ))}
              </span>
              </span>
              <span className="pair">
                <span className="line" style={{ "--i": 4 } as React.CSSProperties}>as your Mac's</span>{" "}
                <span className="line" style={{ "--i": 5 } as React.CSSProperties}><span className="u">second monitor</span>.</span>
              </span>
            </h1>
            <p className="lede" style={{ "--i": 6 } as React.CSSProperties}>
              Your next monitor is probably already in a drawer. OpenDisplay turns an iPhone,
              iPad, Android device or old laptop into a real extended display for your Mac, Linux
              or Windows computer, over USB or WiFi. Forever free and open source.
            </p>
            <p className="hook" style={{ "--i": 7 } as React.CSSProperties}><span className="no-break">No subscription.</span>{" "}
              <span className="no-break">No dongle.</span>{" "}
              <span className="no-break">No account.</span>{" "}
              <span className="no-break">No analytics.</span>
            </p>
            <div className="actions" style={{ "--i": 8 } as React.CSSProperties}>
              <a className="button big primary" href="#download">
                Download <span className="arrow down" aria-hidden="true">↓</span>
              </a>
              {/* The calm support path: a slim link beside Download, above the panel. */}
              <SupportNudge />
            </div>
          </div>
          <PlatformPanel />
        </section>

        {/* 2 · How it works */}
        <section className="how" id="how">
          <p className="kicker" data-reveal>How it works</p>
          <h2 data-reveal>Two apps that work together.</h2>
          <p className="lede" data-reveal>
            OpenDisplay is <strong>two apps that work together</strong> — the <strong>Sender</strong> on
            your Mac and a <strong>Receiver</strong> on the device you want to use as a
            display. Install both to get going.
          </p>
          <HowSteps />
        </section>

        {/* 3 · Install */}
        <section className="download" id="download">
          <p className="kicker" data-reveal>Download</p>
          <h2 data-reveal>Install both to get going.</h2>
          <AllReleases />

          <div className="download-group">
            <div className="download-role" data-reveal>
              <h3>Sender</h3>
              <p>Install this on the computer whose desktop you want to extend.</p>
            </div>
            <div className="cards">
              <div className="card" id="dl-mac" data-reveal>
                <div className="platform"><PlatformLogo name="apple" />macOS{macVer && <span className="ver">{macVer}</span>}</div>
                <p className="dl-sub">Captures a virtual display and streams it. macOS&nbsp;14 or later.</p>
                <div className="card-action">
                  <a className="button primary" href={MAC_DMG_URL}>Download</a>
                </div>
                <Brew command="brew install --cask opendisplay" />
                <p className="note">Signed &amp; notarized, so it opens normally.</p>
              </div>
              <div className="card" id="dl-linux" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
                <div className="platform"><PlatformLogo name="linux" />Linux</div>
                <p className="dl-sub">Extends a Linux desktop onto any receiver.</p>
                <div className="card-action">
                  <a className="button" href={LINUX_DOCS_URL}>Get started</a>
                </div>
                <p className="note">
                  Installer for any distribution, or the Arch package.{" "}
                  <a href={LATEST_RELEASE_URL}>Downloads ↗</a>
                </p>
              </div>
              <div className="card" id="dl-windows" data-reveal>
                <div className="platform"><PlatformLogo name="windows" />Windows<span className="badge">Beta</span></div>
                <p className="dl-sub">Extends a Windows desktop onto any receiver. Windows&nbsp;10 or&nbsp;11.</p>
                <ArchDownloads
                  guide={WINDOWS_SENDER_URL}
                  files={[
                    { arch: "x64", hint: "Intel or AMD", href: WINDOWS_SENDER_X64_URL },
                    { arch: "Arm64", hint: "mirror only", href: WINDOWS_SENDER_ARM64_URL },
                  ]}
                />
                <p className="note">
                  Unsigned zip, no installer.{" "}
                  <a href={WINDOWS_REPORT_URL}>Report a problem ↗</a>
                </p>
              </div>
            </div>
          </div>

          <div className="download-group">
            <div className="download-role" data-reveal>
              <h3>Receiver</h3>
              <p>Install one on the device you want to use as your extra display.</p>
            </div>
            <div className="cards">
              <div className="card" id="dl-ios" data-reveal>
                <div className="card-head">
                  <div>
                    {/* <wbr>: a wider font (Linux) breaks after the "&" rather than push the QR code out of the card. */}
                    <div className="platform"><PlatformLogo name="apple" />iOS<span className="amp">&amp;</span><wbr />iPadOS</div>
                    <p className="dl-sub">The receiver app for your iPhone and iPad.</p>
                  </div>
                  <QrCode code={APP_STORE_QR} store="apple" label="QR code for OpenDisplay in the App Store" />
                </div>
                <div className="card-action">
                  <a className="store-badge apple" href={APP_STORE_URL} aria-label="Download on the App Store">
                    <img src="app-store-badge.svg" alt="" width="144" height="48" />
                  </a>
                </div>
                <p className="note">
                  Want early builds? <a id="testflight" href="https://testflight.apple.com/join/3NYaY11c">Join the TestFlight beta</a>
                </p>
              </div>
              <div className="card" id="dl-android" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
                <div className="card-head">
                  <div>
                    <div className="platform"><PlatformLogo name="android" />Android</div>
                    <p className="dl-sub">Android phone or tablet. APK 5.0+, Google Play 7.0+, Obtainium 8.0+.</p>
                  </div>
                  <QrCode code={GOOGLE_PLAY_QR} store="google" label="QR code for OpenDisplay on Google Play" />
                </div>
                <div className="card-action">
                  <a className="store-badge google" href={ANDROID_STORE_URL} aria-label="Get it on Google Play">
                    <img src="google-play-badge.png" alt="" width="187" height="72" />
                  </a>
                </div>
                <div className="card-alt">
                  {/* Official self-hosted badge from ImranR98/Obtainium (assets/graphics/badge_obtainium.png, GPL-3.0). */}
                  <a className="store-badge obtainium" href={OBTAINIUM_ADD_URL} aria-label="Get it on Obtainium">
                    <img src="obtainium-badge.png" alt="" width="187" height="72" />
                  </a>
                  <a className="button" href={ANDROID_APK_URL}>Download APK</a>
                </div>
                <p className="note">
                  <a href={OBTAINIUM_REPO_URL}>Get Obtainium ↗</a> ·{" "}
                  <a
                    href="#faq-android"
                    onClick={() => {
                      const el = document.getElementById("faq-android")
                      if (el instanceof HTMLDetailsElement) el.open = true
                    }}
                  >
                    Signing fingerprint &amp; updates
                  </a>{" "}
                  · <a href={ANDROID_BETA_GROUP_URL}>Android beta group</a>
                </p>
              </div>
              <div className="card" id="dl-mac-receiver" data-reveal>
                <div className="platform"><PlatformLogo name="apple" />macOS</div>
                <p className="dl-sub">Turns an older Mac into a second display. macOS&nbsp;12 or later.</p>
                <div className="card-action">
                  <a className="button primary" href={MAC_RECEIVER_DMG_URL}>Download</a>
                </div>
                <Brew command="brew install --cask opendisplay-receiver" />
              </div>
              <div className="card" id="dl-linux-receiver" data-reveal style={{ "--i": 1 } as React.CSSProperties}>
                <div className="platform"><PlatformLogo name="linux" />Linux</div>
                <p className="dl-sub">Turns a Linux machine into an extra display.</p>
                <div className="card-action">
                  <a className="button" href={LINUX_RECEIVER_URL}>Get started</a>
                </div>
                <p className="note">
                  Flatpak for any distribution, or the Arch package.{" "}
                  <a href={LATEST_RELEASE_URL}>Downloads ↗</a>
                </p>
              </div>
              <div className="card" id="dl-windows-receiver" data-reveal>
                <div className="platform"><PlatformLogo name="windows" />Windows<span className="badge">Beta</span></div>
                <p className="dl-sub">Turns a Windows PC into an extra display. Windows&nbsp;10 or&nbsp;11.</p>
                <ArchDownloads
                  guide={WINDOWS_RECEIVER_URL}
                  files={[
                    { arch: "x64", hint: "Intel or AMD", href: WINDOWS_X64_URL },
                    { arch: "Arm64", hint: "Snapdragon", href: WINDOWS_ARM64_URL },
                  ]}
                />
                <p className="note">
                  Unsigned zip, no installer.{" "}
                  <a href={WINDOWS_REPORT_URL}>Report a problem ↗</a>
                </p>
              </div>
            </div>
          </div>
        </section>

        {/* 4 · See it in action, once the downloads are in reach (components/Demos.tsx). */}
        <section className="demo-sec" id="demo">
          <p className="kicker" data-reveal>Demo</p>
          <h2 data-reveal>See it in action.</h2>
          <Demos />
        </section>

        {/* 5 · Support, right after the downloads and the demo */}
        <section className="support" id="support">
          <div className="support-inner" data-reveal>
            <p className="kicker">Support the project</p>
            <h2 tabIndex={-1}>If OpenDisplay saved you a monitor, consider buying me a coffee.</h2>
            <div className="support-note">
              <p>
                OpenDisplay is a one-person labour of love, built and maintained by me,
                Philip. It's not a company. It's just me.
              </p>
              <p>
                It's free, and funded out of my own pocket. The fixed costs
                are modest but real: <strong>$99 a year</strong> for the Apple Developer
                membership behind the signed, one-click installs, and <strong>$11 a year</strong>{" "}
                for the domain. On top of that go a lot of unpaid evenings and weekends.
              </p>
              <p>
                Donating on Ko-fi keeps OpenDisplay well maintained and free for
                everyone, including the people who can't afford to chip in. My goal is to
                make this the greatest display companion app there is, for any device, so the
                hardware we already own, new and old, gets a second life.
              </p>
              <p>
                If it saved you from buying a monitor, a small tip helps keep it going.
                Thank you.
              </p>
            </div>
            <SupportButton />
          </div>
        </section>

        {/* What you get */}
        <section className="features" id="features">
          <p className="kicker" data-reveal>Features</p>
          <h2 data-reveal>A true extended display, the way it should be.</h2>
          <div className="fgrid">
            <div className="fcell" data-reveal><span className="n">001</span><h3>No account, ever</h3><p>No sign-up, no email, no login. And unlike Apple Sidecar — which only works between devices on the <em>same</em> Apple ID — OpenDisplay pairs across different Apple IDs, so you can use a partner's or friend's iPad. Download both apps and go.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 1 } as React.CSSProperties}><span className="n">002</span><h3>Low-latency pipeline</h3><p>Up to 60 FPS over USB. Hardware H.264 or HEVC (VideoToolbox real-time mode), TCP_NODELAY, and frame-dropping backpressure with instant keyframe recovery keep it responsive.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 2 } as React.CSSProperties}><span className="n">003</span><h3>Two, even three screens</h3><p>You're not limited to one device. Run several iPads and iPhones at once, each as its own extended display — up to three has been tested, and you can freely mix iPads and iPhones. Arrange them all in System Settings like real monitors.</p></div>
            <div className="fcell" data-reveal><span className="n">004</span><h3>Retina sharp</h3><p>Native Retina resolution — the virtual display matches your device panel pixel-for-pixel at HiDPI (@2x), so text looks exactly like it should.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 1 } as React.CSSProperties}><span className="n">005</span><h3>USB-wired, lowest latency</h3><p>Streams over your charging cable via usbmux. No network, no jitter — and your phone charges while it works.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 2 } as React.CSSProperties}><span className="n">006</span><h3>WiFi, zero config</h3><p>The phone advertises itself with Bonjour; pick it from a dropdown. No IP addresses to type.</p></div>
            <div className="fcell" data-reveal><span className="n">007</span><h3>Touch &amp; scroll</h3><p>Tap to click, drag to drag, two-finger pan to scroll. A tiny touchscreen for your Mac.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 1 } as React.CSSProperties}><span className="n">008</span><h3>Portrait mode</h3><p>Rotate the phone and the virtual display rebuilds as a vertical monitor — perfect for chat, logs, or docs.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 2 } as React.CSSProperties}><span className="n">009</span><h3>Private by design</h3><p>One direct TCP connection between your devices. No servers, no accounts, no telemetry. Read the code.</p></div>
            <div className="fcell" data-reveal><span className="n">010</span><h3>A spare Mac as a display</h3><p>Install the small <em>OpenDisplay Receiver</em> app (macOS 12+) on an old Mac and another Mac extends onto it — a real Retina extended display, over WiFi or a Thunderbolt or Ethernet cable. An old MacBook becomes a second monitor. Over a cable, one mouse and keyboard work on both Macs.</p></div>
            <div className="fcell" data-reveal style={{ "--i": 1 } as React.CSSProperties}><span className="n">011</span><h3>Android phones &amp; tablets</h3><p>An Android phone or tablet works as a display too, over WiFi, with touch and scrolling.</p></div>
          </div>
        </section>

        <section className="wall" id="wall-of-love">
          <div className="wall-head">
            <p className="kicker" data-reveal>Wall of love</p>
            <h2 data-reveal>What people are saying.</h2>
            <p className="lede" data-reveal>
              Using OpenDisplay in the wild?{" "}
              <a href="https://x.com/peetzweg">Tag @peetzweg on X</a> and your post might
              end up here.
            </p>
          </div>
          <TweetWall />
        </section>

        {/* Why it's open */}
        <section className="why" id="why">
          <p className="kicker" data-reveal>Why OpenDisplay</p>
          <h2 data-reveal>The device you already own becomes a real additional display.</h2>
          <div className="compare">
            <div className="row" data-reveal>
              <div className="name"><a href="https://support.apple.com/en-us/HT210380">Apple Sidecar</a></div>
              <p>Free, but iPad-only, requires both devices on the same Apple&nbsp;ID, and only on
              blessed hardware pairs. iPhones need not apply.</p>
            </div>
            <div className="row" data-reveal>
              <div className="name"><a href="https://www.duetdisplay.com/">Duet Display</a></div>
              <p>Pioneered the idea — now behind a subscription.</p>
            </div>
            <div className="row" data-reveal>
              <div className="name"><a href="https://astropad.com/product/lunadisplay/">Luna Display</a></div>
              <p>Great latency, but you're buying a hardware dongle.</p>
            </div>
            <div className="row highlight" data-reveal>
              <div className="name">OpenDisplay</div>
              <p>The device you already own becomes a real additional display, and every line of
              how it does that is yours to read. If you were about to build your own — contribute
              here instead.</p>
            </div>
          </div>

          <h3 className="tbl-head" data-reveal>How it stacks up</h3>
          <div className="tbl-scroll">
            <table>
              <thead>
                <tr><td></td><th scope="col" className="os">OpenDisplay</th><th scope="col">Apple Sidecar</th><th scope="col">Duet</th><th scope="col">Luna</th></tr>
              </thead>
              <tbody>
                <tr><th scope="row">Price</th><td className="mark-yes os">Free &amp; open source</td><td>Free</td><No>Subscription</No><No>$$$ + dongle</No></tr>
                <tr><th scope="row">iPhone as display</th><td className="mark-yes os">✓</td><No /><td className="mark-yes">✓</td><No /></tr>
                <tr><th scope="row">Android as display</th><td className="mark-yes os">✓</td><No /><td className="mark-yes">✓</td><No /></tr>
                <tr><th scope="row">Mac as display</th><td className="mark-yes os">✓</td><No /><td className="mark-yes">✓</td><td className="mark-yes">✓</td></tr>
                <tr><th scope="row">Different Apple IDs</th><td className="mark-yes os">✓</td><No /><td className="mark-yes">✓</td><td className="mark-yes">✓</td></tr>
                <tr><th scope="row">No account / sign-up</th><td className="mark-yes os">✓</td><td>Apple&nbsp;ID</td><No /><td>?</td></tr>
                <tr><th scope="row">Wired USB</th><td className="mark-yes os">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td></tr>
                <tr><th scope="row">Open source</th><td className="mark-yes os">✓</td><No /><No /><No /></tr>
              </tbody>
            </table>
          </div>

          <h3 className="tbl-head" data-reveal>A spare Mac as the display</h3>
          <p className="tbl-note">For a Mac receiver, Apple's answer is AirPlay to Mac, not Sidecar. Luna and Duet have
          Mac-to-Mac modes, and a few newer apps do only this, mostly for a 5K iMac next to an Apple silicon laptop.</p>
          <div className="tbl-scroll">
            <table className="wide">
              <thead>
                <tr><td></td><th scope="col" className="os">OpenDisplay</th><th scope="col">AirPlay to Mac</th><th scope="col">Luna</th><th scope="col">Duet Air</th><th scope="col"><a href="https://github.com/swellweb/targetBridge">TargetBridge</a></th><th scope="col"><a href="https://github.com/amineross/sharp">Sharp</a></th><th scope="col"><a href="https://www.retinarelay.com/">RetinaRelay</a></th></tr>
              </thead>
              <tbody>
                <tr><th scope="row">Price</th><td className="mark-yes os">Free &amp; open source</td><td>Free</td><No>$89.99 + dongle</No><No>Subscription</No><td className="mark-yes">Free &amp; open source</td><td className="mark-yes">Free &amp; open source</td><td>$49 one-time</td></tr>
                <tr><th scope="row">Receiving Mac</th><td className="mark-yes os">macOS&nbsp;12+</td><No>iMac 2019+, MacBook 2018+</No><td>macOS&nbsp;10.13+</td><td>macOS&nbsp;10.14.6+</td><td>macOS&nbsp;11+</td><td>macOS&nbsp;10.15+</td><td>iMac 2012+</td></tr>
                <tr><th scope="row">Intel Mac as sender</th><td className="mark-yes os">✓</td><td>2018+</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td><No /><td className="mark-yes">✓</td><td className="mark-yes">✓</td></tr>
                <tr><th scope="row">Wi-Fi</th><td className="mark-yes os">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td>Experimental</td><No /><td>Fallback</td></tr>
                <tr><th scope="row">Cable</th><td className="mark-yes os">Thunderbolt, USB-C, Ethernet</td><td>USB</td><td className="mark-yes">✓</td><td>?</td><td>Thunderbolt</td><td>Ethernet</td><td className="mark-yes">Thunderbolt, USB&nbsp;3, Ethernet</td></tr>
                <tr><th scope="row">Native 5K on a 5K iMac</th><td className="mark-yes os">✓ ~30&nbsp;fps</td><td>?</td><td className="mark-yes">✓</td><td>?</td><td className="mark-yes">✓ 48&nbsp;fps</td><td>Experimental</td><td className="mark-yes">✓ 60&nbsp;fps</td></tr>
                <tr><th scope="row">No account, any Apple&nbsp;ID</th><td className="mark-yes os">✓</td><No>Same Apple&nbsp;ID</No><td className="mark-yes">✓</td><No /><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td></tr>
                <tr><th scope="row">Keyboard &amp; mouse at the receiver</th><No os>Planned</No><No /><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td>?</td><td>?</td></tr>
                <tr><th scope="row">Audio</th><No os /><td className="mark-yes">✓</td><td>?</td><td>?</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td><td className="mark-yes">✓</td></tr>
                <tr><th scope="row">Shut down the receiver from the sender</th><td className="mark-yes os">✓ over a cable</td><td>?</td><td>?</td><td>?</td><td>?</td><td>?</td><td>?</td></tr>
                <tr><th scope="row">Use the receiver itself with the sender&rsquo;s mouse &amp; keyboard</th><td className="mark-yes os">✓ over a cable</td><td>?</td><td>?</td><td>?</td><td>?</td><td>?</td><td>?</td></tr>
                <tr><th scope="row">iPhone &amp; iPad too</th><td className="mark-yes os">✓</td><No /><td>iPad only</td><td className="mark-yes">✓</td><No /><No /><No /></tr>
                <tr><th scope="row">Open source</th><td className="mark-yes os">✓</td><No /><No /><No /><td className="mark-yes">✓</td><td className="mark-yes">✓</td><No /></tr>
              </tbody>
            </table>
          </div>
          <p className="tbl-note">? means the project doesn't document it. Taken from each project's own site or README,
          October 2026.</p>
        </section>

        <section className="faq-sec" id="faq">
          <p className="kicker" data-reveal>FAQ</p>
          <h2 data-reveal>Questions, answered.</h2>
          <div className="faq">
            <details>
              <summary>How does it actually work?</summary>
              <p>The Mac creates a virtual display with the private <code>CGVirtualDisplay</code> API
              (the same technique used by BetterDisplay and DeskPad), captures it with ScreenCaptureKit,
              hardware-encodes H.264 with VideoToolbox, and streams it over a single TCP connection —
              through the USB cable via usbmux, or over WiFi. The phone decodes and renders with{" "}
              <code>AVSampleBufferDisplayLayer</code> and sends touch coordinates back, which the Mac
              injects as mouse events.</p>
            </details>
            <details>
              <summary>Is this on the App Store?</summary>
              <p>Yes — the iPhone &amp; iPad receiver is{" "}
              <a href="https://apps.apple.com/app/id6780264891">live on the App Store</a>. The Mac
              app ships as a signed, notarized direct download rather than through the Mac App Store
              because it relies on <code>CGVirtualDisplay</code>, a private API — that's the deal for
              every virtual-display product: use it or ship a dongle. You can also build either app
              from source with your own (free) Apple developer account in a few minutes.</p>
            </details>
            <details>
              <summary>Why do I see the purple screen-recording indicator on my Mac?</summary>
              <p>macOS shows that privacy indicator for <em>every</em> app that captures the screen —
              Duet, Luna, OBS and Zoom included. Apple Sidecar avoids it only because it's built into
              the OS. It's a feature, not a bug: you always know a capture is running.</p>
            </details>
            <details>
              <summary>Can I smooth Bluetooth mouse motion?</summary>
              <p>On the sending Mac, enable Smooth mouse motion over USB and optionally Also use mouse pacing on WiFi and reconnect.
              The experimental option spaces out batched movements on the receiver.</p>
            </details>
            <details>
              <summary>Why don't I get notifications while a device is connected?</summary>
              <p>For the same reason: macOS treats any app that captures the screen as sharing it, and
              by default hides notifications while the screen is shared. Luna Display and DisplayLink
              run into the same thing, and no app can opt out. To keep notifications, turn on System
              Settings → Notifications → <strong>Allow notifications when mirroring or sharing the
              display</strong>. That setting covers real screen sharing too, such as in a video
              call.</p>
            </details>
            <details>
              <summary>WiFi mode can't find my iPhone — why?</summary>
              <p>WiFi discovery needs the <strong>Local Network</strong> permission on <em>both</em>
              sides, and macOS/iOS deny it silently if the prompt was missed: check System Settings →
              Privacy &amp; Security → Local Network on the Mac, and Settings → Privacy &amp; Security →
              Local Network on the iPhone. Both devices must be on the same WiFi and the iPhone app
              must be open. The Mac app shows a live permission panel, and the iPhone app has a settings
              screen (shake the phone) that links straight there. USB mode needs none of this.</p>
            </details>
            <details>
              <summary>iPad support?</summary>
              <p>The receiver is a universal iOS app — it runs on iPad today. Run the Mac, an iPhone{" "}
              <em>and</em> an iPad at once for a second and a third screen. iPad-specific features
              (Apple Pencil, pressure) are on the roadmap.</p>
            </details>
            <details id="faq-android">
              <summary>How do I get the Android app?</summary>
              <p>On Android 5.0 and later, <a href={ANDROID_APK_URL}>download the APK</a> directly
              from GitHub. On Android 7.0 and later, you can also install from{" "}
              <a href={ANDROID_STORE_URL}>Google Play</a>. For early Play builds, join the{" "}
              <a href={ANDROID_BETA_GROUP_URL}>OpenDisplay Google Group</a>, then{" "}
              <a href={ANDROID_BETA_TESTER_URL}>join the Android beta</a>.</p>
              <p>On Android 8.0 and later, install <a href={OBTAINIUM_REPO_URL}>Obtainium</a> and{" "}
              <a href={OBTAINIUM_ADD_URL}>add OpenDisplay</a> to get updates from GitHub.
              You can also paste <code>{GITHUB_URL}</code> into Obtainium.
              While a new APK is building, Obtainium falls back to the previous release.{" "}
              <a href="docs/android/#install-with-obtainium">Follow the step-by-step Obtainium guide</a>.</p>
              <p>GitHub and Obtainium deliver the same signed APK. Google Play uses a different key,
              so the two versions cannot update each other. Uninstalling to switch clears local settings.</p>
              <p>Check the GitHub APK's signing certificate with AppVerifier or <code>apksigner</code>.
              Its SHA-256 fingerprint is <code className="fingerprint">{ANDROID_SIGNING_CERT_SHA256}</code>.</p>
              <p>Open the receiver and select your device in the sender over WiFi.
              Mac and Windows senders also support USB.</p>
            </details>
            <details>
              <summary>Does it work on Linux?</summary>
              <p>Yes. The OpenDisplay Linux sender (<code>od-sender</code>)
              adds a virtual display to a Linux desktop and shows it on any OpenDisplay receiver,
              with touch coming back as pointer input. It is tested on Omarchy / Hyprland 0.56 on
              Apple silicon (Asahi), and x86_64 is expected to work; Sway 1.10+, KDE Plasma 6.8+,
              GNOME 48+ and X11 desktops (Linux Mint, Kubuntu and others on Xorg) should work but
              are less tested. It streams over Wi-Fi, or over a USB cable to an iPhone or iPad
              (Android over Wi-Fi only). It encodes on the CPU for now (VA-API is planned). The
              stream is not encrypted, so use a network you trust. See the{" "}
              <a href={LINUX_DOCS_URL}>Linux docs</a> for setup and known issues.</p>
              <p>There's a Linux <em>receiver</em> too, which turns a Linux machine into the
              display, on Wayland or in an X11 session. See the{" "}
              <a href={LINUX_RECEIVER_URL}>Linux receiver docs</a>.</p>
              <p>Why two formats? The sender talks to your desktop directly, to add a display and
              pass touch back as a pointer, and runs as a user service, which a Flatpak's sandbox
              doesn't allow: it comes as an installer for any distribution, or the Arch package.
              The receiver is just a window playing the stream, so it comes as a Flatpak, or the
              Arch package.</p>
            </details>
            <details>
              <summary>Does it work on Windows?</summary>
              <p>Yes. The Windows sender and receiver are a beta, for Windows 10 and 11. Both run on
              x64 and Arm64, though Arm64 has only run in a virtual machine so far.</p>
              <p>The Windows sender extends a PC's desktop onto any OpenDisplay receiver, over Wi-Fi
              or a USB cable to an iPhone, iPad or Android device, and onto several devices at once,
              each with its own display size. On x64 it extends or mirrors a screen; the virtual
              display driver that Extend needs comes in the x64 zip. On Arm64 (Windows on Arm) it
              mirrors only. See the{" "}
              <a href={WINDOWS_SENDER_URL}>Windows sender docs</a>.</p>
              <p>The Windows receiver (<code>od-receiver.exe</code>) turns a PC into the display for
              a Mac, Linux or Windows sender, with mouse and touch going back, and the pen too on a
              Mac or Windows sender. See the <a href={WINDOWS_RECEIVER_URL}>Windows receiver docs</a>.</p>
              <p>Both come as a zip with no installer and run from the notification area; the sender
              has a window like the Mac app's. The Windows beta is not signed
              yet: SmartScreen warns before the first start, and with Smart App Control on, Windows
              blocks it outright.</p>
              <p>Something wrong, or does it work on your PC? Either way, tell us with the{" "}
              <a href={WINDOWS_REPORT_URL}>Windows beta report</a>.</p>
            </details>
            <details>
              <summary>Can another Mac be the display?</summary>
              <p>Yes. Install <em>OpenDisplay Receiver</em>, a separate small app from the same release, on
              the spare Mac. It needs only macOS 12 Monterey or newer (the sending Mac needs 14), so Macs
              from around 2015 onward qualify. It appears on the sending Mac like a phone would and
              becomes a real extended Retina display. WiFi works out of the box. For a cable, use a{" "}
              <em>Thunderbolt or USB4</em> cable (macOS sets up a Thunderbolt Bridge network between
              the two), Ethernet, or — on recent macOS on both Macs — a plain USB-C data cable (approve
              the "allow accessory" prompt on each Mac). The sender moves the session onto the cable
              automatically, even one plugged in mid-session. Keyboard and mouse
              input from the receiving Mac is a follow-up.</p>
            </details>
            <details>
              <summary>Can I use the spare Mac itself with the same mouse and keyboard?</summary>
              <p>Yes, over a direct cable between the two Macs. In OpenDisplay Receiver turn on{" "}
              <em>Shared mouse and keyboard</em> and allow it under Privacy &amp; Security, Accessibility;
              the sending Mac needs the same permission. Then push the pointer against an edge of the
              OpenDisplay window for a moment: the spare Mac's own cursor carries on from there, and your
              mouse and keyboard work on that Mac until you move back into the window. In full screen,
              push against the top edge. Control-Option-Command-Escape takes them back at any time. No
              Apple ID is involved.</p>
              <p>It is off by default and waits for pairing before it works over WiFi: forwarded
              keystrokes are full control of the other Mac. <a href="docs/mac/mac-to-mac/">The guide</a> has the
              setup, the limits and what to check when it does not work.</p>
            </details>
            <details>
              <summary>Which settings give the best picture?</summary>
              <p>The defaults are already the sharpest setup: the sender on Best, the receiver at its Default
              display setting, and the video fullscreen. A cable gives steadier latency than WiFi, but it
              doesn't need to be fast: the stream uses at most 18 Mb/s, so any USB data cable works for iPhone
              and iPad. For Mac to Mac, a Thunderbolt, USB4, Ethernet or USB-C data cable all give the same picture.
              Balanced and Fast send fewer pixels: softer, but smoother, with lower latency.</p>
              <p>On WiFi, set AirDrop on the sending Mac to Contacts Only or No One. With Everyone, the Mac's
              WiFi pauses for about 75 ms twice a second to look for nearby devices, and the picture hitches each
              time. In our measurements this one setting removed almost all WiFi hitches.</p>
              <p>On a Mac receiver, the display setting sets the desktop's size, sent 1:1 up to what the codec
              allows. With an Apple silicon sender and a receiver that decodes HEVC (Apple silicon, most Intel
              Macs from 2017 on) that is up to 5120×2880, so a 5K iMac at Default gets its full 2560×1440 desktop.
              Otherwise H.264 tops out at 4096×2304 (a 2048×1152 desktop). More Space gives more room, scaled once on the sender, so a little softer.
              A non-Retina receiver, such as a 2013 iMac, gets its own 2560×1440 desktop at 1x, sent 1:1 at 60 fps.
              Measured from an M5 Pro to a 5K iMac: Default + Best is the sharpest at about 30 fps; one or two
              steps toward Larger Text (1600×900) keeps text crisp at about 55 fps; Default + Fast is soft but
              about 58 fps for video. The README has the full table.</p>
            </details>
            <details>
              <summary>How do I switch between touch and a local mouse?</summary>
              <p>Use Separate local and forwarded pointer input over USB on the sending Mac
              and reconnect to refresh the pointer when control changes hands.</p>
            </details>
            <details>
              <summary>Is any of my screen data sent to a server?</summary>
              <p>No. One direct TCP connection between your Mac and your device. No accounts, no
              analytics, no cloud. The full story — what the apps store locally, which permissions they
              use and why, and the one current caveat about unencrypted WiFi transport — is on the{" "}
              <a href="privacy.html">privacy page</a>.</p>
            </details>
            <details>
              <summary>What's the license? Can I fork it or use it commercially?</summary>
              <p>OpenDisplay is licensed under{" "}
              <a href="https://github.com/peetzweg/opendisplay/blob/main/LICENSE">GPL-3.0</a>. You can
              use, study, and adapt it freely — including commercially. If you distribute a modified
              version, it must remain open source under the same license with the original attribution
              intact, so improvements flow back to everyone instead of into closed forks. (Releases up
              to v0.4.x were MIT-licensed and remain available under those terms.)</p>
            </details>
          </div>
        </section>

        <section className="contribute" id="contribute">
          <p className="kicker" data-reveal>Contribute</p>
          <h2 data-reveal>Open source, and built in the open.</h2>
          <p className="lede" data-reveal>
            OpenDisplay is developed entirely on GitHub — the whole stack, from Mac
            capture and H.264 encoding to the iOS receiver, is yours to read, build, and improve.
            The <a href="https://github.com/peetzweg/opendisplay#quick-start">README quick-start</a> builds
            both apps.
          </p>
          <p className="lede" data-reveal>
            Issues and pull requests help more than you'd think. OpenDisplay doesn't track usage, so
            they're how I learn what breaks and what you'd like next.
          </p>
          <div className="actions" data-reveal>
            <a className="button big primary" href={GITHUB_URL}>View on GitHub <span className="arrow out" aria-hidden="true">↗</span></a>
            <a className="button big" href="https://github.com/peetzweg/opendisplay/issues">Open an issue <span className="arrow out" aria-hidden="true">↗</span></a>
          </div>
        </section>

      </main>

      <SiteFooter />
      <SupportToast />
    </MotionConfig>
  )
}
