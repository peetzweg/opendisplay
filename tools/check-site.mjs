// Checks the built landing page (`pnpm build && pnpm check`): the sections in
// their order and the calm support path, every link and download the page has
// always had, images with their sizes (nothing shifts), the link previews and
// meta, the analytics tag and no other third-party script, light only, and the
// phone details. Then, where a Chrome is around, it loads the page at 390 and
// 1440 px and measures layout shift and sideways overflow, checks that a
// system in dark mode still gets exactly the light page, and holds the app
// back to prove the first paint is already right (nothing shows, then hides).
// Prints every check; exits 1 if any failed.
//
//   pnpm check              static checks, plus the browser pass if Chrome is found
//   pnpm check --no-browser static checks only
//   CHROME_PATH=…           a Chrome to use for the browser pass
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs"
import { join, dirname, extname } from "node:path"
import { fileURLToPath } from "node:url"
import { createServer } from "node:http"

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..")
const DIST = join(ROOT, "docs")
const SITE = "https://opendisplay.app"
const ANALYTICS = '<script defer data-domain="opendisplay.app" src="https://analytics.466920160.xyz/js/script.hash.outbound-links.js"></script>'

let failed = 0
const check = (what, ok, detail = "") => {
  console.log(`${ok ? "✓" : "✗"} ${what}${detail ? ` (${detail})` : ""}`)
  if (!ok) failed++
}
const read = (file) => (existsSync(join(DIST, file)) ? readFileSync(join(DIST, file), "utf8") : "")

const index = read("index.html")
if (!index) {
  console.log("✗ docs/index.html is missing: run `pnpm build` first")
  process.exit(1)
}
const meta = (attr, key) => index.match(new RegExp(`<meta ${attr}="${key.replace(/[.:]/g, "\\$&")}" content="([^"]*)"`))?.[1]

// ---------- The page's order and the support path ----------
// The idea, wall of love (between the hero and how it works), how it works,
// install, the demo videos (owner, 2026-12-06: after Download), then support
// (owner, 2026-12-01: higher up, it matters), then what you get, why,
// questions and contributing.
const ORDER = ["hero", "wall-of-love", "how", "download", "demo", "support", "features", "why", "faq", "contribute"]
const body = index.slice(index.indexOf('<main id="main">'))
const order = [...body.matchAll(/<section class="([\w-]+)"(?: id="([\w-]+)")?/g)].map((m) => m[2] ?? m[1])
check("the sections are all there, in order", order.join(" ") === ORDER.join(" "), order.join(" → "))
check("the nudge sits beside Download in the hero, before the panel, and goes to the Support section", /<a class="button big primary" href="#download">[\s\S]*?<\/a><a class="kofi-pill support-nudge" href="#support"/.test(index) && index.indexOf("support-nudge") > index.indexOf('<section class="hero">') && index.indexOf("support-nudge") < index.indexOf('<div class="reach"'))
{
  // One Ko-fi URL everywhere (src/lib/links.ts): the Support button and the
  // footer. The pill (the nudge; the toast, client only, is the same
  // KofiPill) goes to the Support section first, with more detail.
  const kofiLinks = [...index.matchAll(/href="(https?:\/\/(?:www\.)?ko-fi\.com[^"]*)"/g)].map((m) => m[1])
  check("every Ko-fi link is the one URL: Support button, footer", kofiLinks.length === 2 && kofiLinks.every((u) => u === "https://ko-fi.com/peetzweg") && !/kofi-pill[^>]*href="https?:/.test(index), kofiLinks.join(", "))
  const pillSrc = read("../src/components/KofiPill.tsx")
  check("the pill (nudge and toast) links to #support, the trip handled in JS (lib/goTo.ts); no new tab", /href="#support"/.test(pillSrc) && /goTo\("support"\)/.test(pillSrc) && !/target=/.test(pillSrc))
}
check("the nudge reads sentence, \"Buy Me a Coffee\", then the cup, with no arrow", /class="kofi-pill support-nudge"[^>]*><span class="kofi-pill-text">[\s\S]*?<\/span><span class="kofi-pill-cta">Buy Me a Coffee<\/span><span class="kofi-pill-cup kofi-mark"><svg viewBox="0 0 241 194"[^>]*>[\s\S]*?<\/svg><\/span><\/a>/.test(index) && !/nudge-arrow|↓<\/span><\/span><\/a>/.test(index.match(/<a class="kofi-pill support-nudge"[\s\S]*?<\/a>/)?.[0] ?? "↓"))
const bar = index.match(/<header class="bar">([\s\S]*?)<\/header>/)?.[1] ?? ""
check("the bar keeps a plain Donate link and no second Ko-fi cup (the sticky nudge carries it)", bar.includes('<a class="nav-link" href="#support">Donate</a>') && !bar.includes("kofi-mark"))
check("the toast isn't in the prerendered page (it's client only), and the nudge has no sticky scope", !/support-toast|nudge-scope/.test(index))
check("the footer's fine print doesn't repeat \"free\"", !/Free forever/.test(index))
check("the bar has one Download, to #download", (bar.match(/href="#download"/g) ?? []).length === 1)
const hero = index.match(/<section class="hero">([\s\S]*?)<\/section>/)?.[1] ?? ""
check("the hero has exactly one primary action", (hero.match(/class="button[^"]*primary/g) ?? []).length === 1)
check("the old hero art (duo, minis) is gone; the hero's picture is the reach panel", !index.includes('class="duo"') && !/class="mini[ "]/.test(index) && hero.includes('class="reach"'))
{
  // The reach (components/PlatformPanel.tsx): the scene is the whole
  // panel. The names live in it and nowhere else: under each device on
  // stage, "Sender" or "Receiver" over its name, a link to its download
  // card. The drawing is hidden from screen readers, which get one sentence
  // naming every platform (and no live updates). Its first frame is in the
  // markup: a Mac extended onto an iPad and an Android phone.
  const reach = hero.match(/<div class="reach"[\s\S]*$/)?.[0] ?? ""
  check("the reach has no separate list of names; one sentence tells screen readers every platform, and the panel never announces its changes", !/reach-names|data-pair=|reach-dot/.test(reach) && /<div class="reach"[^>]* aria-live="off"/.test(reach) && reach.includes('<p class="sr-only">Senders: Mac, Linux. Receivers: iPhone, iPad, Android, Mac, Linux.</p>'))
  const scene = reach.match(/<div class="reach-scene" aria-hidden="true">[\s\S]*/)?.[0] ?? ""
  const caps = [...scene.matchAll(/<a class="rs-cap rs-cap-(\w+)" href="#([\w-]+)" tabindex="-1" data-cap="\w+"(?: data-slot="([LR])")?( data-on="")?[^>]*><span class="rs-kicker">(Sender|Receiver)<\/span><span class="rs-cap-name">([^<]+)<\/span><\/a>/g)].map((m) => ({ id: m[1], href: m[2], slot: m[3], on: !!m[4], kicker: m[5], name: m[6] }))
  check("every device has its name under it, a link to its download card (\"Sender\" over a sender's, \"Receiver\" over a receiver's), out of the tab order", caps.length === 8 && caps.every((c) => index.includes(`<div class="card" id="${c.href}"`) && c.kicker === (["mac", "linux"].includes(c.id) ? "Sender" : "Receiver")), caps.map((c) => `${c.name}→${c.href}`).join(" "))
  check("…the first frame names its three: the Mac (sender), the iPad (left) and Android (right)", caps.filter((c) => c.on).map((c) => `${c.slot ?? "S"}:${c.name}`).join(" ") === "S:Mac L:iPad R:Android", caps.filter((c) => c.on).map((c) => c.name).join(" "))
  // Mirroring isn't shown (owner, 2026-12-05): not on the stage, in its
  // styles or in the loop.
  check("…no mirroring anywhere: not drawn, styled or played", !/mirror/i.test(reach) && !/mirror/i.test(read("../src/styles/reach.css")) && !/mirror/i.test(read("../src/lib/reachLoop.ts")))
  // What the pointer carries: the Mac's document window and small window at
  // home on the Mac, Linux's tiles (a, b over c) on the Linux laptop, and
  // on each receiver what it can take, drawn at its own scale.
  const holds = (id) => (scene.match(new RegExp(`data-dev="${id}"[\\s\\S]*?(?=<span class="rs-dev |<span class="rs-layer|$)`))?.[0] ?? "")
  const kinds = (id) => [...new Set([...holds(id).matchAll(/class="rs-item rs-(\w+)"/g)].map((m) => m[1]))].sort().join(" ")
  const carried = Object.fromEntries(["mac", "linux", "ipad", "android", "iphone", "duo", "imac", "linuxrx"].map((id) => [id, kinds(id)]))
  check("…the pointer has something to carry onto every receiver: a window (the document, or the small light window on the phones) or a tile", JSON.stringify(carried) === JSON.stringify({ mac: "mini w", linux: "tb tc", ipad: "rt w", android: "mini rt", iphone: "mini", duo: "mini", imac: "rt", linuxrx: "w" }), JSON.stringify(carried))
  check("…no hairline under the devices, and no crease on the iPhone Duo", !/rs-floor/.test(scene) && !/rs-floor|\.rs-half::after/.test(read("../src/styles/reach.css")))
  const dev = (id) => scene.match(new RegExp(`<span class="rs-dev rs-${id}[^"]*" data-dev="${id}" data-at="(on|off)"(?: data-slot="([LR])")?(?: data-link="(\\w+)")?(?: style="[^"]*")?>`))
  const at = Object.fromEntries(["mac", "linux", "ipad", "android", "iphone", "duo", "imac", "linuxrx"].map((id) => { const m = dev(id); return [id, m ? `${m[1]}${m[1] === "on" ? m[2] ?? "" : ""}${m[3] ? `+${m[3]}` : ""}` : "missing"] }))
  check("the stage is in the prerendered page, decoration only: both senders and six receivers drawn, the first frame set (the Mac in the middle; the iPad left and the Android phone right, both on its desktop)", JSON.stringify(at) === JSON.stringify({ mac: "on", linux: "off", ipad: "onL+mac", android: "onR+mac", iphone: "off", duo: "off", imac: "off", linuxrx: "off" }), JSON.stringify(at))
  check("…the receivers not connected show their own resting screens (lock screens, an Android home screen, the app waiting)", (scene.match(/class="rs-idle rs-idle-ios"/g) ?? []).length === 3 && (scene.match(/class="rs-idle rs-idle-duo"/g) ?? []).length === 2 && (scene.match(/class="rs-idle rs-idle-android"/g) ?? []).length === 1 && (scene.match(/class="rs-idle rs-idle-app"/g) ?? []).length === 2 && /<div class="reach"[^>]* data-doc="home" data-mini="home" data-tc="home" data-tb="home" data-carry="doc"/.test(reach))
  const duo = scene.match(/data-dev="duo"[\s\S]*?(?=<span class="rs-dev )/)?.[0] ?? ""
  check("…the iPhone Duo is drawn folded, a leaf with the outer screen on its front and half the inner screen on its back, over the inner screen's other half", /data-dev="duo" data-at="off" data-slot="R">/.test(scene) && !/data-dev="duo"[^>]*data-open/.test(scene) && ["rs-fold", "rs-duo-r", "rs-leaf", "rs-face rs-face-out", "rs-face rs-face-in"].every((c) => duo.includes(`class="${c}"`)) && (duo.match(/class="rs-inner"/g) ?? []).length === 2, duo.length)
  const laptop = (id) => scene.match(new RegExp(`data-dev="${id}"[\\s\\S]*?class="rs-deck"`))?.[0] ?? ""
  check("…the Linux laptops are the MacBook's slim build in black, with no notch", /class="rs-dev rs-linux rs-sender rs-laptop rs-black"/.test(scene) && /class="rs-dev rs-linuxrx rs-laptop rs-black"/.test(scene) && !laptop("linux").includes("rs-notch") && !laptop("linuxrx").includes("rs-notch") && laptop("mac").includes("rs-notch"))
  const reachCss = read("../src/styles/reach.css")
  const transitioned = [...reachCss.matchAll(/transition:\s*([^;]+);/g)].flatMap((m) => m[1].split(/,(?![^(]*\))/).map((t) => t.trim().split(/\s+/)[0]))
  check("the scene moves by transform and opacity alone (the names fade colour), and only for those who haven't asked for less motion", transitioned.every((t) => ["transform", "opacity", "color", "none"].includes(t)) && /@media \(prefers-reduced-motion: no-preference\) \{\s*(\/\*[^*]*\*\/\s*)?\.rs-dev \{/.test(reachCss) && !/transition:/.test(reachCss.split("@media (prefers-reduced-motion: no-preference)")[0]), [...new Set(transitioned)].join(", "))
  check("the reach carries no small print (requirements, licence)", !/reach-req|reach-foot|\(beta\)|GPL/.test(reach))
}
{
  // "How it works", drawn: a MacBook, an iPad, then both, connected.
  const how = index.match(/<section class="how" id="how">([\s\S]*?)<\/section>/)?.[1] ?? ""
  const card = (kind) => how.match(new RegExp(`class="hw-stage hw-stage-${kind}"[\\s\\S]*?(?=class="step-n")`))?.[0] ?? ""
  check("the three drawn steps are on the page, and nothing else of a second variant", (how.match(/class="hw-stage hw-stage-/g) ?? []).length === 3 && !/how-merged|hw-merged|data-how/.test(index))
  for (const text of ["No devices found — plug one in via USB, or open the OpenDisplay app on a device on this WiFi network.", "Your iPads, iPhones and Macs as extra displays", "Ready to connect", "Or pick this iPad under WiFi in OpenDisplay on your computer", "Keep this app open. Streaming starts automatically.", ">Idle<", "1 device connected"])
    check(`the drawings use the apps' own words: "${text.replace(/[<>]/g, "")}"`, how.includes(text))
  const macbook = (html, size) => new RegExp(`class="hw-macbook hw-macbook-${size}"><span class="hw-lid"><span class="hw-screen"><span class="hw-notch"[\\s\\S]*?class="hw-deck"`).test(html)
  const ipad = (html, size) => new RegExp(`class="hw-ipad hw-ipad-${size}"><span class="hw-camera"[^>]*></span><span class="hw-ipad-screen">`).test(html)
  check("step 1 is the sender's window on a MacBook (lid, notch, deck)", macbook(card("sender"), "large") && /class="hw-screen"[\s\S]*?class="hw-window"/.test(card("sender")))
  check("step 2 is the receiver's waiting screen on an iPad (camera, no island, no home button)", ipad(card("receiver"), "large") && card("receiver").includes("Ready to connect") && !/hw-island|hw-home/.test(how))
  check("step 3 is a MacBook and an iPad side by side, the desktop continuing (one wallpaper) and a window dragged across (drawn on both screens, with the cursor)", macbook(card("connect"), "small") && ipad(card("connect"), "small") && card("connect").includes('class="hw-wall hw-wall-mac"') && card("connect").includes('class="hw-wall hw-wall-ipad"') && /class="hw-drag hw-drag-mac"[\s\S]*?class="hw-cursor"/.test(card("connect")) && /class="hw-drag hw-drag-ipad"[\s\S]*?class="hw-cursor"/.test(card("connect")) && card("connect").includes('class="hw-dock"'))
  check("step 3 says one thing, once: the sender's status, no captions or resolution strings", (card("connect").match(/class="hw-state"/g) ?? []).length === 1 && !/×|USB or WiFi|hw-link|Ready to connect/.test(card("connect")))
  check("no monitors, phones or stands are left", !/hw-monitor|hw-phone|hw-neck|hw-island/.test(how))
  check("How it works carries no small print: no chips, no step-for lines, no Linux or Android asides", !/hw-chip|step-for|od-sender|\(beta\)|Linux|Android/.test(how))
  check("the step labels say where: on your Mac, on your iPad, together", how.includes("01 · On your Mac") && how.includes("02 · On your iPad") && how.includes("03 · Together"))
}
{
  // One home per fact (owner, 2026-12-02): free and open source said once,
  // in the hero's lede ("Forever free and open source."); platforms and Android in Download; the
  // licence in the footer and the FAQ.
  check("the hero says \"Forever free and open source\" once, in its lede, with no kicker or small print repeating it", /Your next monitor is probably already in a drawer\.[\s\S]*?Forever free and open source\./.test(hero) && (index.match(/Forever free and open source/g) ?? []).length === 1 && !/Free &amp; open source|class="kicker"|class="small-print"/.test(hero.replace(/<div class="reach"[\s\S]*$/, "")))
  check("the hero leaves platform details to Download", !/Google Play|beta|Linux sender/i.test(hero.replace(/<div class="reach"[\s\S]*$/, "")))
  const body = index.slice(index.indexOf("<body"))
  const footer = body.match(/<footer[\s\S]*?<\/footer>/)?.[0] ?? ""
  const faq = body.match(/<section class="faq-sec" id="faq">[\s\S]*?<\/section>/)?.[0] ?? ""
  // The wall of love quotes people's own posts; their words aren't our copy.
  const wall = body.match(/<section class="wall" id="wall-of-love">[\s\S]*?<\/section>/)?.[0] ?? ""
  const elsewhere = body.replace(footer, "").replace(faq, "").replace(wall, "")
  check("GPL-3.0 is on the page only in the footer and the FAQ (people's quoted posts aside)", footer.includes("GPL-3.0") && faq.includes("GPL-3.0") && !elsewhere.includes("GPL-3.0"), `${(elsewhere.match(/GPL-3\.0/g) ?? []).length} elsewhere`)
  check("the comparison and Contribute don't restate it (\"Free, open source, auditable\", \"OpenDisplay is GPL-3.0\")", !/Free, open source, auditable|OpenDisplay is GPL-3\.0/.test(body))
  check("feature 011 keeps Android without the store and beta details", /<h3>Android phones &amp; tablets<\/h3><p>An Android phone or tablet works as a display too, over WiFi, with touch and scrolling\.<\/p>/.test(body))
}
check("the support section keeps the costs and the Ko-fi button", /\$99 a year/.test(index) && /\$11 a year/.test(index) && /class="button big support-button" href="https:\/\/ko-fi\.com\/peetzweg"/.test(index))

// ---------- Links ----------
// Every address the page had before the redesign. Losing one is a regression.
const REQUIRED = [
  "https://apps.apple.com/us/app/opendisplay/id6780264891",
  "https://apps.apple.com/app/id6780264891",
  "https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay",
  "https://groups.google.com/g/opendisplay",
  "https://play.google.com/apps/testing/com.peetzweg.opendisplay",
  "https://testflight.apple.com/join/3NYaY11c",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay.dmg",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplayReceiver.dmg",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay-Android.apk",
  "https://github.com/ImranR98/Obtainium",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/od-receiver-x86_64-pc-windows-msvc.zip",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/od-receiver-aarch64-pc-windows-msvc.zip",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/od-sender-x86_64-pc-windows-msvc.zip",
  "https://github.com/peetzweg/opendisplay/releases/latest/download/od-sender-aarch64-pc-windows-msvc.zip",
  "https://github.com/peetzweg/opendisplay/releases/latest",
  "https://github.com/peetzweg/opendisplay/releases",
  "https://github.com/peetzweg/opendisplay",
  "https://github.com/peetzweg/opendisplay#quick-start",
  "https://github.com/peetzweg/opendisplay/issues",
  "https://github.com/peetzweg/opendisplay/blob/main/LICENSE",
  "https://ko-fi.com/peetzweg",
  "https://x.com/peetzweg",
  "https://support.apple.com/en-us/HT210380",
  "https://www.duetdisplay.com/",
  "https://astropad.com/product/lunadisplay/",
  "https://github.com/swellweb/targetBridge",
  "https://github.com/amineross/sharp",
  "https://www.retinarelay.com/",
  "docs/",
  "docs/linux/",
  "docs/linux/receiver/",
  "docs/windows/sender/",
  "docs/windows/receiver/",
  "docs/mac/mac-to-mac/",
  "privacy.html",
]
const hrefs = new Set([...index.matchAll(/href="([^"]*)"/g)].map((m) => m[1].replace(/&amp;/g, "&")))
const missing = REQUIRED.filter((h) => !hrefs.has(h))
check("every link and download the page had is still there", missing.length === 0, missing.join(", "))
// The repo has no "good first issue" label, so that link led to an empty list (owner, 2026-12-02).
check("no \"good first issue\" link", !/good[+ %20]*first[+ %20]*issue/i.test(index))
check("Contribute asks for issues and PRs, in a real sentence", /<section class="contribute" id="contribute">[\s\S]*?Issues and pull requests help more than you&#x27;d think\. OpenDisplay doesn&#x27;t track usage/.test(index) || /Issues and pull requests help more than you'd think\. OpenDisplay doesn't track usage/.test(index))
const anchors = [...hrefs].filter((h) => h.startsWith("#")).map((h) => h.slice(1))
const lost = anchors.filter((id) => !index.includes(`id="${id}"`))
check("every #link has its target", lost.length === 0, lost.join(", ") || anchors.join(", "))
const local = [...hrefs].filter((h) => !/^(https?:|mailto:|obtainium:|#)/.test(h) && h !== "./")
const unresolved = local.filter((h) => {
  const path = join(DIST, h.split("#")[0])
  return !(existsSync(path) && (statSync(path).isFile() || existsSync(join(path, "index.html"))))
})
check("every link inside the site resolves to a built file", unresolved.length === 0, unresolved.join(", "))
{
  const obtainiumLinks = [...hrefs].filter((h) => h.startsWith("obtainium://app/"))
  let payloadOk = false
  let detail = "missing"
  if (obtainiumLinks.length === 1) {
    try {
      const cfg = JSON.parse(decodeURIComponent(obtainiumLinks[0].slice("obtainium://app/".length)))
      const add = typeof cfg.additionalSettings === "string" ? JSON.parse(cfg.additionalSettings) : null
      const re = add && typeof add.apkFilterRegEx === "string" ? new RegExp(add.apkFilterRegEx) : null
      payloadOk =
        cfg.id === "com.peetzweg.opendisplay" &&
        cfg.url === "https://github.com/peetzweg/opendisplay" &&
        cfg.author === "peetzweg" &&
        cfg.name === "OpenDisplay" &&
        typeof cfg.additionalSettings === "string" &&
        add?.apkFilterRegEx === "^OpenDisplay-Android\\.apk$" &&
        add?.fallbackToOlderReleases === true &&
        Boolean(re?.test("OpenDisplay-Android.apk")) &&
        !re?.test("OpenDisplay-Android-legacy.apk") &&
        !re?.test("debug-OpenDisplay-Android.apk")
      detail = JSON.stringify({ id: cfg.id, additionalSettings: add })
    } catch (e) {
      detail = String(e)
    }
  } else {
    detail = `${obtainiumLinks.length} distinct links`
  }
  check("the Obtainium deep link encodes a valid config with JSON-string additionalSettings, exact APK regex and fallbackToOlderReleases", payloadOk, detail)
  check("no apps.obtainium.imranr.dev analytics redirect or hotlinked Obtainium badge", !/apps\.obtainium\.imranr\.dev|raw\.githubusercontent\.com\/ImranR98\/Obtainium/.test(index))
}
check('the brew lines are the casks ("opendisplay", "opendisplay-receiver")', index.includes("<code>brew install --cask opendisplay</code>") && index.includes("<code>brew install --cask opendisplay-receiver</code>"))
check("GPL-3.0 is named on the page and linked", /GPL-3\.0/.test(index) && hrefs.has("https://github.com/peetzweg/opendisplay/blob/main/LICENSE"))

// ---------- Images: sized, served, sharp, at their own proportions ----------
/** A PNG's, WebP's or SVG's size, from its header or root element. */
function naturalSize(file) {
  const buf = readFileSync(file)
  if (buf.subarray(1, 4).toString() === "PNG") return [buf.readUInt32BE(16), buf.readUInt32BE(20)]
  if (buf.subarray(0, 4).toString() === "RIFF" && buf.subarray(8, 12).toString() === "WEBP") {
    const kind = buf.subarray(12, 16).toString()
    if (kind === "VP8L") {
      const b = buf.readUInt32LE(21)
      return [(b & 0x3fff) + 1, ((b >> 14) & 0x3fff) + 1]
    }
    if (kind === "VP8X") return [buf.readUIntLE(24, 3) + 1, buf.readUIntLE(27, 3) + 1]
    if (kind === "VP8 ") return [buf.readUInt16LE(26) & 0x3fff, buf.readUInt16LE(28) & 0x3fff]
  }
  if (buf.subarray(4, 12).toString() === "ftypavif") {
    const i = buf.indexOf("ispe")
    if (i > 0) return [buf.readUInt32BE(i + 8), buf.readUInt32BE(i + 12)]
  }
  if (extname(file) === ".svg") {
    const svg = buf.toString("utf8").match(/<svg[^>]*>/)?.[0] ?? ""
    const vb = svg.match(/viewBox="[\d.\s-]*?([\d.]+)\s+([\d.]+)"/)
    if (vb) return [Number(vb[1]), Number(vb[2]), true]
  }
}
// The page's own images (not the posts on the wall, which are X's).
const imgs = [...index.matchAll(/<img ([^>]*)>/g)].map((m) => m[1]).filter((a) => !/pbs\.twimg\.com|abs\.twimg\.com/.test(a))
const unsized = imgs.filter((a) => !/ width="\d+"/.test(a) || !/ height="\d+"/.test(a))
check("every image of the page's own has a width and a height (nothing shifts)", unsized.length === 0, unsized.map((a) => a.match(/src="([^"]*)"/)?.[1]).join(", "))
for (const a of imgs) {
  const src = a.match(/src="([^"]*)"/)?.[1] ?? ""
  if (/^https?:/.test(src) || src.startsWith("demo/")) continue
  const file = join(DIST, src)
  const w = Number(a.match(/ width="(\d+)"/)?.[1])
  const h = Number(a.match(/ height="(\d+)"/)?.[1])
  if (!existsSync(file)) {
    check(`${src} is served`, false)
    continue
  }
  const [nw, nh, vector] = naturalSize(file) ?? [0, 0]
  const ratio = Math.abs(w / h - nw / nh) / (nw / nh)
  check(`${src} at ${w}×${h}: its own proportions${vector ? "" : `, sharp at 2x (${nw}×${nh})`}`, nw > 0 && ratio < 0.03 && (vector || (nw >= 2 * w && nh >= 2 * h)))
}
// The demo videos (components/Demos.tsx), after Download and before
// Support: the featured one first, then the two others, followed by three
// community YouTube videos ("Featured on YouTube"). Each a link to the
// video with our own poster (YouTube's 1280×720 thumbnail as AVIF and WebP at
// 640, 960 and 1280, never upscaled); no player in the page until a click.
{
  const DEMO_IDS = ["wyEUkMgH3zw", "W3dGq8yXOcA", "XHQ1IFU43_E"]
  const COMMUNITY_IDS = ["-rePLGyx0TY", "eTlPPfVw_28", "nmG96Uf3ZZY"]
  const ALL_VIDEO_IDS = [...DEMO_IDS, ...COMMUNITY_IDS]
  const order = ["download", "demo", "support"].map((id) => index.indexOf(`<section class="${id === "demo" ? "demo-sec" : id}" id="${id}">`))
  const sec = index.slice(order[1], order[2])
  const figs = [...sec.matchAll(/<figure class="(demo(?: demo-featured)?)"[^>]*>([\s\S]*?)<\/figure>/g)].map((m) => ({
    cls: m[1],
    id: m[2].match(/(?:watch\?v=|shorts\/)([\w-]{11})/)?.[1],
    href: m[2].match(/class="demo-link" href="([^"]+)"/)?.[1]?.replace(/&amp;/g, "&"),
    cap: m[2].match(/<figcaption>([\s\S]*?)<\/figcaption>/)?.[1].replace(/<span class="sr-only">[^<]*<\/span>/, "").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim(),
  }))
  const ownFigs = figs.slice(0, 3)
  const commFigs = figs.slice(3)
  check("the demo section sits between Download and Support: \"Demo\", \"See it in action.\", three official demos (MacBook → iPad featured) plus three Featured on YouTube videos", order.every((x, i) => x > 0 && (i === 0 || x > order[i - 1])) && /<p class="kicker"[^>]*>Demo<\/p>/.test(sec) && /<h2[^>]*>See it in action\.<\/h2>/.test(sec) && !/class="lede"/.test(sec) && /<h3 class="demos-sub"[^>]*>Featured on YouTube<\/h3>/.test(sec) && ownFigs.map((f) => f.id).join() === DEMO_IDS.join() && ownFigs[0].cls === "demo demo-featured" && figs.slice(1).every((f) => f.cls === "demo") && ownFigs.map((f) => f.cap).join(" | ") === "MacBook → iPad | MacBook → MacBook | MacBook → 5K iMac" && commFigs.map((f) => f.id).join() === COMMUNITY_IDS.join() && commFigs[1].href === "https://www.youtube.com/watch?v=eTlPPfVw_28&t=609" && commFigs[2].href === "https://www.youtube.com/shorts/nmG96Uf3ZZY", JSON.stringify({ order, figs }))
  check("the bar links follow the page's order: Wall of love, Demo, Donate", /<nav aria-label="Sections"><a class="nav-link" href="#wall-of-love">Wall of love<\/a><a class="nav-link" href="#demo">Demo<\/a><a class="nav-link" href="#support">/.test(index))
  check("no player in the prerendered page: no iframe, nothing from YouTube's player or image hosts in the markup", !/<iframe/i.test(index) && !/youtube-nocookie\.com\/embed\/[\w-]+\?|i\.ytimg\.com|googlevideo/.test(index.replace(/<script type="application\/ld\+json">[\s\S]*?<\/script>/g, "")))
  const files = ALL_VIDEO_IDS.flatMap((id) => [640, 960, 1280].flatMap((w) => ["avif", "webp"].map((ext) => ({ f: `demo/${id}-${w}.${ext}`, w }))))
  const wrong = files.filter(({ f, w }) => { const p = join(DIST, f); if (!existsSync(p)) return true; const [nw, nh] = naturalSize(p) ?? []; return nw !== w || nh !== (w * 9) / 16 || statSync(p).size > 90_000 })
  const tags = [...sec.matchAll(/<picture>([\s\S]*?)<\/picture>/g)].map((m) => m[1])
  const wired = tags.length === ALL_VIDEO_IDS.length && tags.every((t, i) => { const id = ALL_VIDEO_IDS[i]; const set = (ext) => [640, 960, 1280].map((w) => `demo/${id}-${w}.${ext} ${w}w`).join(", "); return t.toLowerCase().includes(`<source type="image/avif" srcset="${set("avif")}"`.toLowerCase()) && t.toLowerCase().includes(`srcset="${set("webp")}"`.toLowerCase()) && t.includes(`src="demo/${id}-1280.webp"`) && / width="1280" height="720"/.test(t) && / loading="lazy"/.test(t) && / alt=""/.test(t) })
  check("demo posters are our own files: AVIF and WebP at 640, 960 and 1280 wide, 16:9, under 90 KB each; each <picture> offers all three, lazy, sized 1280×720", wrong.length === 0 && wired, JSON.stringify({ wrong: wrong.map((x) => x.f), tags: tags.map((t) => t.slice(0, 160)) }).slice(0, 600))
  // Sharp at 2x where the thumbnail allows: the two side by side are drawn
  // 588px wide at most (1176 device px ≤ 1280), the three community cards
  // 384px wide at most (768 device px ≤ 1280). The featured one is drawn up
  // to 1200px: 1280 is YouTube's largest thumbnail, so it gets that, about
  // 1.07 at 1x, as sharp as the source goes, not upscaled.
  check("demo posters sharp at 2x side by side (588px and 384px ≤ 1280/2 = 640); the featured one gets YouTube's largest thumbnail, 1280, not upscaled", /\(min-width: 1280px\) 588px/.test(sec) && /\(min-width: 1280px\) 384px/.test(sec) && /\(min-width: 1280px\) 1200px/.test(sec) && files.every(({ w }) => w <= 1280))
  const ld = [...readFileSync(join(DIST, "index.html"), "utf8").matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)].map((m) => JSON.parse(m[1])).flatMap((j) => j["@graph"] ?? [j]).filter((j) => j["@type"] === "VideoObject")
  check("VideoObject data for all six videos: name, a description (Search Console flags it missing), our poster, the nocookie embed (with start=609 on Rogi), the upload date and length YouTube shows", ld.length === ALL_VIDEO_IDS.length && ld.every((v, i) => {
    const id = ALL_VIDEO_IDS[i]
    const wantEmbed = id === "eTlPPfVw_28" ? `https://www.youtube-nocookie.com/embed/${id}?start=609` : `https://www.youtube-nocookie.com/embed/${id}`
    return v.embedUrl === wantEmbed && v.thumbnailUrl === `https://opendisplay.app/demo/${id}-1280.webp` && /^\d{4}-\d{2}-\d{2}T\d\d:\d\d:\d\d-0[78]:00$/.test(v.uploadDate) && /^PT(?:\d+M)?(?:\d+S)?$/.test(v.duration) && v.duration.length > 2 && v.name && typeof v.description === "string" && v.description.length >= 40
  }), JSON.stringify(ld).slice(0, 400))
}
check("the Ko-fi cup is in the nudge; the wordmark only in the Support button", (index.match(/viewBox="0 0 241 194"/g) ?? []).length === 1 && (index.match(/viewBox="0 0 738 202"/g) ?? []).length === 1 && !/kofi-mark\.webp|kofi-logo\.png/.test(index))
{
  // Ko-fi's marks are drawn inline (components/KofiMarks.tsx), from Ko-fi's
  // brand kit, so they're in the first frame with nothing to load: the cup,
  // its handle and heart and each letter in groups of their own, in Ko-fi's
  // colours only, with no ids to clash and nothing moved yet.
  const svgs = [...index.matchAll(/<svg[^>]*viewBox="0 0 (?:241 194|738 202)"[\s\S]*?<\/svg>/g)].map((m) => m[0])
  const parts = (svg) => ["cup", "handle", "heart"].every((p) => svg.includes(`data-kf="${p}"`))
  const fills = new Set(svgs.flatMap((svg) => [...svg.matchAll(/fill="([^"]+)"/g)].map((m) => m[1])))
  const letters = svgs[1]?.match(/data-kf-letter="(\d)"/g)?.map((m) => m.slice(-2, -1)) ?? []
  check("Ko-fi's cup and wordmark are inline SVG in the prerendered page, cup, handle and heart in groups of their own", svgs.length === 2 && svgs.every(parts) && svgs.every((svg) => (svg.match(/<path /g) ?? []).length >= 6), `${svgs.length} marks`)
  check("the wordmark's five letters (K, o, -, f, i) are groups of their own, each with its outline", [...new Set(letters)].join("") === "01234" && letters.length === 10)
  check("only Ko-fi's colours (#202020, white, #FF5A16), nothing moved in the markup", [...fills].sort().join(" ") === "#202020 #FF5A16 #fff" && !svgs.some((svg) => / transform=/.test(svg)), [...fills].join(" "))
  check("no ids in the marks, so each can appear more than once; nothing but Ko-fi's drawing (no steam, no extras)", !svgs.some((svg) => / id="|<defs|data-kf="steam"|data-kf-wisp/.test(svg)))
  check("the cup is decoration beside its words; the wordmark is named \"Ko-fi\"", /^<svg viewBox="0 0 241 194"[^>]*aria-hidden="true"/.test(svgs[0] ?? "") && /^<svg class="support-wordmark" viewBox="0 0 738 202"[^>]*role="img" aria-label="Ko-fi"/.test(index.match(/<svg class="support-wordmark"[^>]*>/)?.[0] ?? ""))
}
{
  // The Support section leads with its heading; Ko-fi's wordmark sits in the
  // button: "Buy me a coffee on" + the wordmark (alt "Ko-fi").
  const sup = index.match(/<section class="support" id="support">[\s\S]*?<\/section>/)?.[0] ?? ""
  const top = sup.slice(0, sup.indexOf("<h2"))
  check("no Ko-fi wordmark at the top of the Support section", !/kofi-logo|viewBox="0 0 738 202"/.test(top) && /<h2 tabindex="-1">If OpenDisplay saved you a monitor/.test(sup))
  check("the Support button is \"Buy me a coffee on\" + Ko-fi's wordmark", /<a class="button big support-button" href="https:\/\/ko-fi\.com\/peetzweg"><span>Buy me a coffee on<\/span><svg class="support-wordmark" viewBox="0 0 738 202"[^>]*aria-label="Ko-fi"[^>]*>[\s\S]*?<\/svg><\/a>/.test(sup))
}
{
  // The star count, as the live site shows it: from the GitHub API, here
  // baked in at build time and refreshed in the browser, in a slot that
  // holds its width so nothing moves when it arrives.
  const stars = bar.match(/<span class="gh-stars">([^<]*)<\/span>/)
  check("the bar has the GitHub star count's slot", Boolean(stars) && /\.gh-stars\s*\{[^}]*min-width/.test(readdirSync(join(DIST, "assets")).filter((f) => f.endsWith(".css")).map((f) => readFileSync(join(DIST, "assets", f), "utf8")).join("")))
  // Its name says the count it shows (Lighthouse's label-content-name-mismatch).
  const ghLabel = bar.match(/<a class="nav-link gh"[^>]*aria-label="([^"]*)"/)?.[1] ?? ""
  check("the GitHub link's name includes the star count it shows", stars && stars[1] ? ghLabel === `OpenDisplay on GitHub, ${stars[1]} stars` : ghLabel === "OpenDisplay on GitHub", ghLabel)
  if (stars && /^\d[\d,]*$/.test(stars[1])) console.log(`✓ the star count is baked into the page (${stars[1]})`)
  else console.log("– the star count wasn't baked in (no GitHub API at build time); the browser fetches it")
}
check("no thiings images", !/thiings/i.test(index))

// ---------- Meta and link previews ----------
check("a title and a description", /<title>[^<]{20,}<\/title>/.test(index) && Boolean(meta("name", "description")))
check('<link rel="canonical"> is the site', index.includes(`<link rel="canonical" href="${SITE}/"`))
for (const tag of ["og:type", "og:site_name", "og:title", "og:description", "og:url", "og:image", "og:image:width", "og:image:height", "og:image:alt"])
  check(`${tag} is there and not empty`, Boolean(meta("property", tag)))
check("og:image is an absolute https address on the site", meta("property", "og:image") === `${SITE}/og.png`)
const og = join(DIST, "og.png")
const ogSize = existsSync(og) ? naturalSize(og) : null
check("og.png is 1200×630, as og:image:width/height say", ogSize?.[0] === 1200 && ogSize?.[1] === 630 && meta("property", "og:image:width") === "1200" && meta("property", "og:image:height") === "630")
// What the page is called and says about itself (owner, 2026-12-05): any
// screen, Mac or Linux; the Sidecar/Duet comparison stays as a search term
// at the end of the description and in the keywords, not in the titles.
{
  const title = index.match(/<title>([^<]*)<\/title>/)?.[1] ?? ""
  const titles = [title, meta("property", "og:title"), meta("name", "twitter:title")]
  check('the title, og:title and twitter:title are "OpenDisplay: turn any screen into a second monitor", no Sidecar or Duet in them', titles.every((t) => t === "OpenDisplay: turn any screen into a second monitor") && !titles.some((t) => /Sidecar|Duet/i.test(t ?? "")), JSON.stringify(titles))
  const metas = [...index.matchAll(/<meta [^>]*content="([^"]*)"/g)].map((m) => m[1]).join(" | ") + " | " + title
  check('no "macOS & iOS" anywhere in the head\'s meta (the site is Mac and Linux, any screen)', !/macOS (&amp;|&) iOS|MACOS &|partner's iPad/i.test(metas))
  const desc = meta("name", "description") ?? ""
  check("the description names any screen, Mac, Linux and Windows, and ends on Sidecar and Duet; og/twitter:description the same without that line", /old laptop/.test(desc) && /Mac, Linux or Windows computer/.test(desc) && /An alternative to Apple Sidecar and Duet Display\.$/.test(desc) && meta("property", "og:description") === desc.replace(/ An alternative to Apple Sidecar and Duet Display\.$/, "") && meta("name", "twitter:description") === meta("property", "og:description"))
  check("the keywords keep Sidecar and Duet, and name Linux and laptops", /Sidecar alternative/.test(meta("name", "keywords") ?? "") && ["Linux second monitor", "use laptop as second monitor", "Android phone as second monitor", "Linux Wayland virtual display"].every((k) => (meta("name", "keywords") ?? "").includes(k)))
  const alt = "OpenDisplay: turn any screen into a second display. Free and open source."
  check("og.png is the og:video's end card, as its alt says (og:image:alt and twitter:image:alt)", meta("property", "og:image:alt") === alt && meta("name", "twitter:image:alt") === alt && ogSize?.[0] === 1200 && statSync(og).size < 300_000, JSON.stringify([meta("property", "og:image:alt"), ogSize, existsSync(og) && statSync(og).size]))
}
check('twitter:card is "summary_large_image", with an image', meta("name", "twitter:card") === "summary_large_image" && Boolean(meta("name", "twitter:image")))
check("the Smart App Banner for the iOS receiver", index.includes('<meta name="apple-itunes-app" content="app-id=6780264891"'))
{
  const ld = index.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)?.[1] ?? ""
  let ok = false
  try {
    ok = JSON.parse(ld)["@type"] === "SoftwareApplication"
  } catch {}
  check("the JSON-LD parses and describes the app", ok)
}
check("the analytics tag, exactly as before", index.includes(ANALYTICS))
const scripts = [...index.matchAll(/<script[^>]*src="([^"]+)"/g)].map((m) => m[1])
check("no third-party script but the analytics", scripts.every((s) => s.startsWith("./assets/") || s === "https://analytics.466920160.xyz/js/script.hash.outbound-links.js"), scripts.join(", "))
check("the Ko-fi link is a plain link, with no Ko-fi script", !/ko-fi\.com\/[^"]*\.js|storage\.ko-fi\.com/.test(index))

// ---------- Phone details, light only ----------
const css = readdirSync(join(DIST, "assets")).filter((f) => f.endsWith(".css")).map((f) => readFileSync(join(DIST, "assets", f), "utf8")).join("\n")
// The small window the pointer carries onto the phones is a light Mac
// window like the document one (owner, 2026-12-05: the dark player read as
// a black contact window): white, no gradient, none of the player's parts.
{
  const rule = (sel) => [...css.matchAll(new RegExp(`(?:^|[}\\s])${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^}]*)\\}`, "g"))].map((m) => m[1]).join(";")
  const mini = rule(".rs-box .rs-mini")
  check("the small window on the phones is a light Mac window (white, the document window's edge and shadow, no dark fill or gradient)", /background:#fff\b/.test(mini) && !/gradient/.test(mini) && rule(".rs-box .rs-w").includes(mini.match(/box-shadow:[^;]+/)?.[0] ?? "∅") && !/rs-mini-meta|Music/.test(css + index), mini.slice(0, 200))
}
// The hero's scene is one line at every width (owner, 2026-12-05: the
// stacked phone layout read oddly): no tall arrangement left in its styles
// or its script.
{
  const reachSrc = readFileSync(join(ROOT, "src/lib/reachLoop.ts"), "utf8") + readFileSync(join(ROOT, "src/components/PlatformPanel.tsx"), "utf8")
  check("the hero's scene has no stacked (tall) layout left: one line everywhere, a phone sees it closer (--V), cut by the panel", !/--ow\b|data-alone|--kt\b/.test(css) && !/TALL_WIDTH|LOOP_TALL|tall\(\)/.test(reachSrc) && /--V:43/.test(css.replace(/\s+/g, "")))
}
// The store QR codes are inline SVG (an SVG <img> is drawn at a rounded size
// and rescaled, greying every module edge), named, sized by the stylesheet
// from their module count, never cut at their box edge.
{
  const qr = (store, n, label) => new RegExp(`<span class="qr ${store}"><svg viewBox="0 0 ${n} ${n}" shape-rendering="crispEdges" role="img" aria-label="${label}"><path fill="#000" d="M[^"]+"></path></svg></span>`).test(index)
  // Declarations of every rule for a selector (the minifier may reorder them).
  const decl = (sel, scope = css) => [...scope.matchAll(new RegExp(`(?:^|[}\\s])${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^}]*)\\}`, "g"))].map((m) => m[1].split(";").map((d) => d.replace(/\s+/g, "")))
  const has = (sel, want, scope) => decl(sel, scope).some((ds) => want.every((w) => ds.includes(w)))
  const hiDpi = css.match(/@media \((?:min-resolution:\s*2dppx|resolution>=2x)\)\{([^@]*?\})\}/)?.[1] ?? ""
  check("the App Store and Google Play QR codes are inline SVG (29 and 37 modules), named, sized per module by the stylesheet (4px/3px, 4.5px/3.5px at 2x), never cut at their box edge, with no QR <img> left", qr("apple", 29, "QR code for OpenDisplay in the App Store") && qr("google", 37, "QR code for OpenDisplay on Google Play") && !/<img[^>]*qr\.svg/.test(index) && has(".qr", ["--n:29", "--m:4px"]) && has(".qr.google", ["--n:37", "--m:3px"]) && has(".qr", ["--m:4.5px"], hiDpi) && has(".qr.google", ["--m:3.5px"], hiDpi) && has(".qr svg", ["width:calc(var(--n)*var(--m))", "height:calc(var(--n)*var(--m))", "overflow:visible"]), JSON.stringify({ qr: decl(".qr"), svg: decl(".qr svg"), hiDpi }).slice(0, 400))
}
check("the viewport reaches under the notch (viewport-fit=cover) and the CSS keeps clear of it", index.includes("viewport-fit=cover") && css.includes("safe-area-inset-top") && css.includes("safe-area-inset-bottom"))
{
  // Drawbacks in the comparison tables: a red ✕ first, then the text (or a
  // "No" for screen readers on a bare ✕); OpenDisplay's own included.
  const cells = [...index.matchAll(/<td class="mark-no( os)?">([\s\S]*?)<\/td>/g)]
  const wrong = cells.filter((m) => !/^<span class="x" aria-hidden="true">✕<\/span>(?: (?:<!-- -->)?\S|<span class="sr-only">No<\/span>$)/.test(m[2])).map((m) => m[2])
  check(`every drawback cell (${cells.length}) starts with the ✕ mark, text drawbacks included`, cells.length === 30 && wrong.length === 0 && /<span class="x" aria-hidden="true">✕<\/span> (<!-- -->)?Subscription</.test(index) && /✕<\/span> (<!-- -->)?Same Apple(&nbsp;|\u00a0)ID</.test(index), wrong.join(" | ").slice(0, 200))
  check("the drawback mark is Apple's accessible red, on the mark only", /--red:\s*#d70015/.test(css) && /\.mark-no \.x\{[^}]*color:\s*var\(--red\)/.test(css.replace(/\s*\{/g, "{")))
  // Screen readers can tell which row and column a cell is in (Lighthouse's
  // td-has-header): every row is named by a th scope="row", every column by
  // a th scope="col", and the empty corner is a plain cell, not an empty th.
  const tables = [...index.matchAll(/<table[^>]*>([\s\S]*?)<\/table>/g)].map((m) => m[1])
  const rows = tables.flatMap((t) => [...(t.match(/<tbody>([\s\S]*?)<\/tbody>/)?.[1] ?? "").matchAll(/<tr>([\s\S]*?)<\/tr>/g)].map((r) => r[1]))
  const heads = tables.map((t) => t.match(/<thead>\s*<tr>([\s\S]*?)<\/tr>/)?.[1] ?? "")
  check(`the comparison tables (${tables.length}) name every row (${rows.length}) and column with th scope`, tables.length === 2 && rows.length === 21 && rows.every((r) => /^<th scope="row">[^<]/.test(r)) && heads.every((h) => h.startsWith("<td></td>") && !/<th(?! scope="col")/.test(h)))
}
check("the footer's small print is readable (--label-2, not --label-3)", /\.foot \.fine\{[^}]*color:\s*var\(--label-2\)/.test(css.replace(/\s*\{/g, "{")))
{
  // Light only (owner, round 9): one colour scheme, one theme colour, and no
  // dark rules anywhere, on the page, the docs or privacy.
  const themeColours = [...index.matchAll(/<meta name="theme-color"[^>]*>/g)].map((m) => m[0])
  // react-tweet's own stylesheet keeps its system-dark block; the wall sets
  // data-theme="light", which outranks it (the dark-mode run below proves
  // it never applies). Everything else carries no dark rule.
  const ours = css.replace(/@media \(prefers-color-scheme:\s*dark\)\{:where\(\.react-tweet-theme\)\{[^}]*\}\}/, "")
  check("light only: color-scheme \"only light\", one theme colour (#ffffff), no dark rules", index.includes('<meta name="color-scheme" content="only light"') && themeColours.length === 1 && /^<meta name="theme-color" content="#ffffff" ?\/?>$/.test(themeColours[0]) && /color-scheme:\s*(only light|light only)/.test(css) && !/prefers-color-scheme:\s*dark/.test(ours + index), themeColours.join(" "))
}
{
  // The logo blue is the one accent, and only the hero uses it.
  const uses = [...css.matchAll(/([^{}]+)\{[^{}]*var\(--blue\)[^{}]*\}/g)].map((m) => m[1].trim())
  check("the logo blue (#0090fc) is the one accent, used only in the hero", /--blue:\s*#0090fc/.test(css) && uses.length > 0 && uses.every((sel) => /\.hero|\.rotator-pill/.test(sel)), uses.join(" | "))
}
{
  // The hero's wallpapers (styles/wallpapers.css): small, and inlined into
  // the stylesheet, so they're on the screens in the first frame (the
  // first-paint checks below compare that frame with the settled page).
  const inline = (type) => (css.match(new RegExp(`--wall-[a-z]+:[^;]*data:image/${type};base64,`, "g")) ?? []).length
  const sizes = [...css.matchAll(/data:image\/(?:avif|webp);base64,([A-Za-z0-9+/=]+)/g)].map((m) => Math.round((m[1].length * 3) / 4))
  check("the hero's wallpapers are inlined into the stylesheet (Golden Gate, Celosia ×2 as AVIF; Omarchy as WebP), each under 15 KB", inline("avif") === 3 && inline("webp") === 1 && sizes.length === 4 && sizes.every((n) => n < 15360), sizes.join(", "))
  // The iMac's own crops: files, preloaded on wide screens (not in the first frame).
  const imacWalls = [...index.matchAll(/<link rel="preload" as="image" type="image\/(avif|webp)" href="\.\/assets\/((?:mac-golden-gate|linux-omarchy)-imac-[\w-]+\.(?:avif|webp))" media="\(min-width: 600px\)" \/>/g)].map((m) => m[2])
  check("…the iMac's sharp crops (Golden Gate, Omarchy) are files, preloaded on wide screens, drawn over the inlined ones", imacWalls.length === 2 && imacWalls.every((f) => existsSync(join(DIST, "assets", f)) && css.includes(f)), imacWalls.join(", "))
}
check("no tap-highlight flash", /-webkit-tap-highlight-color:\s*transparent/.test(css))
check("button labels aren't selectable", /user-select:\s*none/.test(css) && /-webkit-touch-callout:\s*none/.test(css))
check("no 100vh (it's wrong on phones; svh/dvh instead)", !/100vh/.test(css))
check("inputs don't zoom the page (16px or more)", /input,\s*select,\s*textarea\s*\{\s*font-size:\s*max\(16px/.test(css))
check("the drawn cards have fixed heights and one design box (nothing shifts as they play)", /\.hw-stage\s*\{[^}]*height:\s*\d+px/.test(css) && /\.hw-art\s*\{[^}]*width:\s*352px[^}]*height:\s*224px/.test(css))
{
  // The apps' "connected" green (SwiftUI .green = systemGreen; Android
  // rgb(52, 199, 89)), and only on status dots.
  const uses = [...css.matchAll(/([^{}]+)\{[^{}]*var\(--status-green\)[^{}]*\}/g)].map((m) => m[1].trim())
  check("the connected green is the apps' systemGreen, #34c759", /--status-green:\s*#34c759/i.test(css) && !/#30d158/i.test(css))
  check("…and it's only on status dots: step 3's", uses.length === 1 && uses.includes(".hw-stage .hw-dot"), uses.join(" | "))
  const colours = [...css.matchAll(/#34c759/gi)].length
  check("…and nowhere else as a literal", colours === 1, `${colours}`)
}
check("the inline Ko-fi nudge stays put (not sticky); the toast is fixed above the home indicator", !/\.support-nudge\s*\{[^}]*position:\s*sticky/.test(css) && /\.support-toast\s*\{[^}]*bottom:\s*calc\(env\(safe-area-inset-bottom/.test(css))
check("motion respects reduced motion", /prefers-reduced-motion:\s*no-preference/.test(css) && /prefers-reduced-motion:\s*reduce/.test(css))
// The browser may style an element before the stylesheet arrives; the
// stylesheet then started its transitions from the browser's own look (the
// hero's Download faded in from a transparent pill, 2026-12-05). Nothing
// transitions until the page has painted with its stylesheet.
{
  const settle = index.indexOf('setAttribute("data-settling", "")'), sheet = index.indexOf('rel="stylesheet"')
  check("nothing transitions until the first paint has its stylesheet: data-settling set in the head before the stylesheet, lifted two frames after the page's last script, and the stylesheet holds every transition while it's set", settle > 0 && settle < sheet && /requestAnimationFrame\(function \(\) \{ requestAnimationFrame\(function \(\) \{ r\.removeAttribute\("data-settling"\) \}\) \}\)/.test(index) && /html\[data-settling\]\*,html\[data-settling\]\*?::?before,html\[data-settling\]\*?::?after\{transition:none!important\}/.test(css.replace(/\s+/g, "")))
}
check("the arrival is keyed before the first paint, and skipped for less motion", /<script>if \(!matchMedia\("\(prefers-reduced-motion: reduce\)"\)\.matches\) document\.documentElement\.setAttribute\("data-ready", ""\)<\/script>/.test(index))

// ---------- The rest of the site ----------
check("CNAME names the domain", read("CNAME").trim() === new URL(SITE).host)
check("robots.txt and sitemap.xml are there", read("robots.txt").includes("User-agent") && read("sitemap.xml").includes("<urlset"))
const privacy = read("privacy.html")
check("privacy.html is there, light only (one theme colour), and keeps the analytics out", privacy.length > 0 && privacy.includes('<meta name="color-scheme" content="only light" />') && /color-scheme:\s*only light/.test(privacy) && (privacy.match(/name="theme-color"/g) ?? []).length === 1 && !/prefers-color-scheme/.test(privacy) && !privacy.includes("analytics.466920160.xyz"))
// What it says about this website is true: the site counts visits with a
// self-hosted, cookieless Plausible (the apps have no analytics); the
// description's no-analytics claim is about the apps.
{
  const site = privacy.match(/<h2>This website<\/h2>\s*<p>([\s\S]*?)<\/p>/)?.[1].replace(/\s+/g, " ") ?? ""
  check("privacy.html no longer says the site runs no analytics: it names the self-hosted, cookieless Plausible, says the apps have none, and keeps GitHub's logging and link", /self-hosted, cookieless Plausible instance/.test(site) && /The apps contain no analytics\./.test(site) && !/runs no analytics|no analytics or tracking/i.test(privacy) && /GitHub may log standard web-server/.test(site) && /github-general-privacy-statement/.test(site) && /content="OpenDisplay's privacy policy: the apps collect no data, with no analytics/.test(privacy) && privacy.includes("<h1>No accounts. No analytics. No servers.</h1>"), site.slice(0, 300))
}
check("privacy.html says where the demo videos come from: nothing from YouTube until play, then youtube-nocookie.com under Google's privacy policy (linked)", /The demo videos come from YouTube: nothing loads from YouTube until you press play, and they then play from youtube-nocookie\.com under <a href="https:\/\/policies\.google\.com\/privacy">Google's privacy policy<\/a>\./.test((privacy.match(/<h2>This website<\/h2>\s*<p>([\s\S]*?)<\/p>/)?.[1] ?? "").replace(/\s+/g, " ")))
const docsPages = []
const walk = (dir) => {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.isDirectory()) walk(join(dir, e.name))
    else if (e.name === "index.html") docsPages.push(join(dir, e.name))
  }
}
if (existsSync(join(DIST, "docs"))) walk(join(DIST, "docs"))
const badDocs = docsPages.filter((p) => {
  const html = readFileSync(p, "utf8")
  return !/<link rel="stylesheet"/.test(html) || !html.includes('<meta name="color-scheme" content="only light" />') || (html.match(/name="theme-color"/g) ?? []).length !== 1 || /prefers-color-scheme/.test(html)
})
check(`the ${docsPages.length} docs pages share the stylesheet and are light only (one theme colour)`, docsPages.length > 0 && badDocs.length === 0, badDocs.join(", "))
{
  const guide = readFileSync(join(DIST, "docs/android/index.html"), "utf8")
  check("the Android FAQ links to the Obtainium instructions and the guide links back to the download card",
    index.includes('href="docs/android/#install-with-obtainium"') && guide.includes('id="install-with-obtainium"') &&
    guide.includes('href="../../#dl-android"') && index.includes('id="dl-android"'))
}
{
  // Each Download card names its platform with its logo (Simple Icons, CC0),
  // inline and in currentColor: Apple, the Android robot, Tux, and the
  // Windows squares.
  const want = { "dl-mac": "apple", "dl-linux": "linux", "dl-ios": "apple", "dl-android": "android", "dl-mac-receiver": "apple", "dl-linux-receiver": "linux", "dl-windows": "windows", "dl-windows-receiver": "windows" }
  const got = Object.keys(want).map((id) => index.match(new RegExp(`<div class="card" id="${id}"[\\s\\S]*?<div class="platform"><svg class="platform-logo"[^>]*data-logo="(\\w+)"><path fill="currentColor"`))?.[1] ?? "none")
  check("every Download card carries its platform's logo, in currentColor", got.join(",") === Object.values(want).join(","), got.join(", "))
}
{
  // The two Linux cards share one structure (title, one line, Get started to
  // the docs, one note with the format), and the copy matches main's Linux
  // apps: X11, GNOME 48+, USB to iPhone and iPad. Linux keeps the docs as its
  // way in (owner, 2026-12-15). Windows links its zips per architecture
  // (owner, 2026-12-14): x64 first and solid, then the install guide and all
  // of the latest release's files under them. The sender card has the same
  // shape, with "mirror only" as its Arm64 hint: the Arm64 sender has no
  // virtual display driver.
  const card = (id) => index.match(new RegExp(`<div class="card" id="${id}"[\\s\\S]*?(?=<div class="card"|</div></div></div>)`))?.[0] ?? ""
  const shape = (html) => [...html.matchAll(/class="(platform|dl-sub|card-action(?: arch)?|brew|arch-guide|note)"/g)].map((m) => m[1]).join(",")
  const sender = card("dl-linux"), receiver = card("dl-linux-receiver"), windows = card("dl-windows-receiver"), windowsSender = card("dl-windows")
  check("the two Linux cards have the same structure", shape(sender) === "platform,dl-sub,card-action,note" && shape(sender) === shape(receiver), `${shape(sender)} | ${shape(receiver)}`)
  check("…and say how each installs: an installer or Flatpak, or the Arch package", /Installer for any distribution, or the Arch package\./.test(sender) && /Flatpak for any distribution, or the Arch package\./.test(receiver) && /href="docs\/linux\/"/.test(sender) && /href="docs\/linux\/receiver\/"/.test(receiver))
  check("the Windows card: its line, a download per architecture, the guide, one note", shape(windows) === "platform,dl-sub,card-action arch,arch-guide,note", shape(windows))
  const LATEST = "https://github.com/peetzweg/opendisplay/releases/latest/download/"
  const arch = (html) => [...html.matchAll(/<a class="(button(?: primary)?)" href="([^"]*)"><span class="sr-only">Download for <\/span>([^<]+)<span class="arch-hint"> ([^<]+)<\/span><\/a>/g)].map((m) => [m[1], m[2], m[3], m[4]].join("|"))
  check("…x64 (Intel or AMD) first and solid, then Arm64 (Snapdragon), both straight to the zips", arch(windows).join(" ") === [`button primary|${LATEST}od-receiver-x86_64-pc-windows-msvc.zip|x64|Intel or AMD`, `button|${LATEST}od-receiver-aarch64-pc-windows-msvc.zip|Arm64|Snapdragon`].join(" "), arch(windows).join(" "))
  check("…with the install guide and All downloads under the buttons, its Beta badge and Report a problem", /<p class="arch-guide"><a href="docs\/windows\/receiver\/">Install guide →<\/a><a href="https:\/\/github\.com\/peetzweg\/opendisplay\/releases\/latest">All downloads ↗<\/a><\/p>/.test(windows) && /<span class="badge">Beta<\/span>/.test(windows) && /issues\/new\?template=windows-beta\.yml">Report a problem ↗<\/a>/.test(windows))
  check("the Windows sender card has the receiver card's shape: its line, a download per architecture, the guide, one note", shape(windowsSender) === "platform,dl-sub,card-action arch,arch-guide,note" && shape(windowsSender) === shape(windows), shape(windowsSender))
  check("…x64 (Intel or AMD) first and solid, then Arm64 (mirror only), both straight to the sender zips", arch(windowsSender).join(" ") === [`button primary|${LATEST}od-sender-x86_64-pc-windows-msvc.zip|x64|Intel or AMD`, `button|${LATEST}od-sender-aarch64-pc-windows-msvc.zip|Arm64|mirror only`].join(" "), arch(windowsSender).join(" "))
  check("…with the sender's install guide and All downloads under the buttons, its Beta badge, its line and Report a problem", /<p class="arch-guide"><a href="docs\/windows\/sender\/">Install guide →<\/a><a href="https:\/\/github\.com\/peetzweg\/opendisplay\/releases\/latest">All downloads ↗<\/a><\/p>/.test(windowsSender) && /<span class="badge">Beta<\/span>/.test(windowsSender) && /class="dl-sub">Extends a Windows desktop onto any receiver\. Windows[\u00a0 ]10 or[\u00a0 ]11\.<\/p>/.test(windowsSender) && /issues\/new\?template=windows-beta\.yml">Report a problem ↗<\/a>/.test(windowsSender) && !/Get started/.test(windowsSender))
  check("the Linux copy is current: a Linux (not Wayland-only) desktop, GNOME 48+, X11, USB to iPhone and iPad", /Extends a Linux desktop onto any receiver/.test(sender) && /GNOME 48\+/.test(index) && /X11/.test(index) && /USB cable to an iPhone or iPad/.test(index) && !/GNOME 50|Wayland desktop onto/.test(index))
}
{
  // The Download cards follow one pattern (owner, round 8): logo and name,
  // one line (with the requirement folded in), the action, at most one short
  // note. No "compile it yourself" (open source implies it); older versions
  // get one line under the section heading, above every group and outside
  // the cards, to every release (owner, 2026-12-14: under the last group it
  // read as if it belonged to the last card).
  const cardIds = ["dl-mac", "dl-linux", "dl-ios", "dl-android", "dl-mac-receiver", "dl-linux-receiver", "dl-windows", "dl-windows-receiver"]
  const cardOf = (id) => index.match(new RegExp(`<div class="card" id="${id}"[\\s\\S]*?(?=<div class="card"|</div></div></div>)`))?.[0] ?? ""
  const cards = Object.fromEntries(cardIds.map((id) => [id, cardOf(id)]))
  const noteText = (html) => [...html.matchAll(/<p class="note">([\s\S]*?)<\/p>/g)].map((m) => m[1].replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim())
  const many = cardIds.filter((id) => noteText(cards[id]).length > 1 || (cards[id].match(/class="dl-sub"/g) ?? []).length !== 1)
  check("every Download card has one line and at most one note", cardIds.every((id) => cards[id]) && many.length === 0, many.join(", "))
  check("no \"compile\" or \"Build from source\" on the Download cards", !cardIds.some((id) => /compile|build from source|quick-start/i.test(cards[id])))
  check("the requirements sit in each card's line, not in a note", /Captures a virtual display and streams it\. macOS[\u00a0 ]14 or later\./.test(cards["dl-mac"]) && /macOS[\u00a0 ]12 or later\./.test(cards["dl-mac-receiver"].match(/class="dl-sub">[^<]*/)?.[0] ?? "") && /APK 5\.0\+, Google Play 7\.0\+, Obtainium 8\.0\+\./.test(cards["dl-android"].match(/class="dl-sub">[^<]*/)?.[0] ?? "") && !cardIds.some((id) => noteText(cards[id]).some((n) => /\d\+|or later/.test(n))))
  check("the iOS note is exactly \"Want early builds? Join the TestFlight beta\"", noteText(cards["dl-ios"]).join("|") === "Want early builds? Join the TestFlight beta" && /<a id="testflight" href="https:\/\/testflight\.apple\.com\/join\/3NYaY11c">Join the TestFlight beta<\/a>/.test(cards["dl-ios"]))
  check("the Android card offers Google Play, Obtainium (self-hosted badge + obtainium:// link), Download APK, Get Obtainium, fingerprint FAQ link, and Google Group", /class="store-badge google" href="https:\/\/play\.google\.com\/store\/apps\/details\?id=com\.peetzweg\.opendisplay"/.test(cards["dl-android"]) && /class="store-badge obtainium" href="obtainium:\/\/app\/[^"]+"[^>]*><img src="obtainium-badge\.png" alt="" width="187" height="72"/.test(cards["dl-android"]) && /class="button" href="https:\/\/github\.com\/peetzweg\/opendisplay\/releases\/latest\/download\/OpenDisplay-Android\.apk">Download APK<\/a>/.test(cards["dl-android"]) && /<a href="https:\/\/github\.com\/ImranR98\/Obtainium">Get Obtainium ↗<\/a>/.test(cards["dl-android"]) && /<a href="#faq-android">Signing fingerprint &amp; updates<\/a>/.test(cards["dl-android"]) && /<a href="https:\/\/groups\.google\.com\/g\/opendisplay">Android beta group<\/a>/.test(cards["dl-android"]))
  check("the Android FAQ publishes the signing cert SHA-256 fingerprint, channel compatibility, release-window fallback, and drops the stale \"direct download is coming\" line", index.includes("19:48:31:ED:77:36:F3:6D:8B:4B:26:55:43:59:56:E6:E0:F2:46:ED:75:64:80:77:AC:E7:C7:F6:4F:97:E9:DD") && /cannot update each other/.test(index) && /falls back to the previous release/.test(index) && !/direct download is coming/i.test(index))
  const download = index.match(/<section class="download" id="download">[\s\S]*?<\/section>/)?.[0] ?? ""
  const groups = [...download.matchAll(/<div class="download-group">[\s\S]*?(?=<div class="download-group">|<\/section>)/g)].map((m) => m[0])
  const allReleases = [...download.matchAll(/<a href="([^"]*)">Browse all releases ↗<\/a>/g)]
  check("exactly one \"Browse all releases\" link, to /releases", allReleases.length === 1 && allReleases.every((m) => m[1] === "https://github.com/peetzweg/opendisplay/releases"), allReleases.map((m) => m[1]).join(", "))
  check("…under the heading, above the groups, outside the cards", groups.length === 2 && /Install both to get going\.<\/h2><p class="download-more"[^>]*>Looking for an older version\? <a href="https:\/\/github\.com\/peetzweg\/opendisplay\/releases">Browse all releases ↗<\/a><\/p><div class="download-group">/.test(download) && !groups.some((g) => /Browse all releases|older version/.test(g)))
}
{
  // No "beta" on the Linux sender or receiver anywhere (owner, 2026-12-02):
  // not on the page, not in the meta or the JSON-LD, not in the docs pages.
  // The iOS TestFlight and the Google Play beta track are a different beta
  // and stay; people's quoted posts on the wall are theirs. The Windows
  // receiver does ship as a beta (owner, 2026-12-13): its docs pages and
  // sentences that name Windows may say so.
  const text = (html) => html.replace(/<section class="wall" id="wall-of-love">[\s\S]*?<\/section>/, "").replace(/<\/(td|th|tr|li|p|h\d|summary|dt|dd)>|<br\s*\/?>/gi, " . ").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ")
  // Sentences end at ". ", "! " or "? " (not inside "7.0+").
  const linuxBeta = (t) => t.split(/(?<=[.!?])\s+/).filter((sentence) => /\bbeta\b/i.test(sentence) && !/Windows/.test(sentence)).filter((sentence) => /Linux|od-sender|od-receiver|Flatpak|Hyprland/i.test(sentence) || !/TestFlight|Android|Google Play|enrollment|tester/i.test(sentence))
  const onPage = linuxBeta(text(index))
  check("no \"beta\" on Linux on the page, in the meta or in the JSON-LD (TestFlight and the Play beta track aside)", onPage.length === 0 && !/beta-tag/.test(index), onPage.join(" | ").slice(0, 200))
  const docsBeta = docsPages.filter((p) => !/[\\/]docs[\\/]windows[\\/]/.test(p)).flatMap((p) => linuxBeta(text(readFileSync(p, "utf8"))).map((x) => `${p.replace(DIST, "")}: ${x.trim()}`))
  check("no \"beta\" on Linux in the docs pages", docsBeta.length === 0, docsBeta.join(" | ").slice(0, 200))
}

// ---------- In a browser: layout shift and sideways overflow ----------

// In the page: each hero screen's top wallpaper layer, its natural size
// against the size it's drawn at (CSS px).
const SHARP = async () => {
  const split = (s) => { const out = []; let d = 0, cur = ""; for (const ch of s) { if (ch === "(") d++; if (ch === ")") d--; if (ch === "," && !d) { out.push(cur.trim()); cur = "" } else cur += ch } if (cur.trim()) out.push(cur.trim()); return out }
  const nat = new Map()
  const size = (src) => nat.get(src) ?? nat.set(src, new Promise((res) => { const i = new Image(); i.onload = () => res([i.naturalWidth, i.naturalHeight]); i.onerror = () => res(null); i.src = src })).get(src)
  const rows = []
  for (const el of document.querySelectorAll(".reach *")) {
    const cs = getComputedStyle(el)
    const layers = split(cs.backgroundImage)
    const top = layers[0]
    if (!top || !/url\(/.test(top)) continue
    const src = top.match(/url\("?([^")]+)"?\)/)[1]
    const n = await size(src)
    if (!n) { rows.push({ el: el.className, src: src.slice(0, 40), bad: "no load" }); continue }
    const W = el.offsetWidth, H = el.offsetHeight
    if (!W || !H) continue
    const bs = split(cs.backgroundSize)[0]
    let s
    if (bs === "cover") s = Math.max(W / n[0], H / n[1])
    else if (bs === "contain") s = Math.min(W / n[0], H / n[1])
    else {
      const [a, b = "auto"] = bs.split(" ")
      const px = (v, box) => (v.endsWith("%") ? (parseFloat(v) / 100) * box : parseFloat(v))
      if (a !== "auto") s = px(a, W) / n[0]
      else if (b !== "auto") s = px(b, H) / n[1]
      else s = 1
    }
    const sharp = 1 / s
    const name = (el.closest("[data-dev]")?.dataset.dev ?? "?") + " " + el.className.toString().replace(/\s+/g, ".")
    rows.push({ el: name, nat: n.join("×"), box: `${W}×${H}`, perCss: +sharp.toFixed(2), file: src.startsWith("data:") ? src.slice(5, 15) + " inline" : src.split("/").pop() })
  }
  return rows
}

const CHROMES = [
  process.env.CHROME_PATH,
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/usr/bin/google-chrome",
  "/usr/bin/google-chrome-stable",
  "/usr/bin/chromium",
].filter(Boolean)
const chrome = CHROMES.find((p) => existsSync(p))
if (process.argv.includes("--no-browser")) {
  console.log("– browser pass skipped (--no-browser)")
} else if (!chrome && !process.env.CI) {
  console.log("– browser pass skipped: no Chrome found (set CHROME_PATH)")
} else {
  // On CI the browser pass never skips: with none of the paths above, it
  // asks Playwright for the installed Google Chrome (channel "chrome"), and
  // fails if there is none.
  const { chromium } = await import("playwright-core")
  const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".png": "image/png", ".svg": "image/svg+xml", ".webp": "image/webp", ".avif": "image/avif", ".json": "application/json", ".mp4": "video/mp4", ".xml": "application/xml", ".txt": "text/plain" }
  // Serve docs/ locally; the outside world (GitHub API, analytics, X's
  // images) is cut off so the run measures only the page.
  const server = createServer((req, res) => {
    let path = decodeURIComponent(new URL(req.url, "http://x").pathname)
    if (path.endsWith("/")) path += "index.html"
    const file = join(DIST, path)
    if (!file.startsWith(DIST) || !existsSync(file)) return res.writeHead(404).end()
    res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file))
  })
  await new Promise((r) => server.listen(0, "127.0.0.1", r))
  const url = `http://127.0.0.1:${server.address().port}/`
  const browser = await chromium.launch(chrome ? { executablePath: chrome, headless: true } : { channel: "chrome", headless: true })
  console.log(`– browser: ${chrome ?? 'channel "chrome"'} (${browser.version()})`)
  for (const width of [390, 1440]) {
    for (const scheme of ["light"]) {
      const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, colorScheme: scheme, isMobile: width < 600, hasTouch: width < 600 })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      const errors = []
      page.on("pageerror", (e) => errors.push(e.message))
      await page.addInitScript(() => {
        window.__cls = 0
        new PerformanceObserver((list) => {
          for (const e of list.getEntries()) if (!e.hadRecentInput) window.__cls += e.value
        }).observe({ type: "layout-shift", buffered: true })
      })
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(1200)
      const loadCls = await page.evaluate(() => window.__cls)
      // Scroll through the page as a visitor would.
      await page.evaluate(async () => {
        for (let y = 0; y < document.documentElement.scrollHeight; y += innerHeight * 0.7) {
          scrollTo({ top: y, behavior: "instant" })
          await new Promise((r) => setTimeout(r, 60))
        }
      })
      await page.waitForTimeout(400)
      const r = await page.evaluate(() => ({
        cls: window.__cls,
        // Against the device's width: on a phone, something too wide makes
        // the browser zoom out, which widens innerWidth along with it.
        overflow: Math.max(document.documentElement.scrollWidth, innerWidth) - visualViewport.width * visualViewport.scale,
        bg: getComputedStyle(document.body).backgroundColor,
        tap: getComputedStyle(document.documentElement).webkitTapHighlightColor,
        buttonSelect: getComputedStyle(document.querySelector(".button")).userSelect,
        wordmark: (() => {
          // The link's name from its text and the wordmark's label; the button's
          // own background behind the wordmark must be light.
          const a = document.querySelector(".support-button")
          const name = [...a.childNodes].map((n) => (n.nodeType === 3 ? n.textContent : n.getAttribute("aria-label") ?? n.getAttribute("alt") ?? n.textContent)).join(" ").replace(/\s+/g, " ").trim()
          const bg = getComputedStyle(a).backgroundColor
          const [r, g, b] = bg.match(/\d+(\.\d+)?/g).map(Number)
          return { name, bg, light: 0.2126 * r + 0.7152 * g + 0.0722 * b > 200 }
        })(),
        support: (() => {
          const sec = document.querySelector("#support").getBoundingClientRect()
          const btn = document.querySelector(".support-button").getBoundingClientRect()
          const bar = document.querySelector(".bar").getBoundingClientRect().height
          return { height: sec.height, room: innerHeight - bar, offCentre: Math.abs(btn.left + btn.width / 2 - (sec.left + sec.width / 2)) }
        })(),
      }))
      const tag = `${width}px ${scheme}`
      check(`${tag}: no layout shift while loading (CLS ${loadCls.toFixed(3)})`, loadCls < 0.01)
      check(`${tag}: no layout shift scrolling through (CLS ${r.cls.toFixed(3)})`, r.cls < 0.02)
      check(`${tag}: nothing sticks out sideways`, r.overflow <= 0, `${r.overflow}px`)
      check(`${tag}: the page is white`, r.bg === "rgb(255, 255, 255)", r.bg)
      check(`${tag}: no script errors`, errors.length === 0, errors.join(" | "))
      check(`${tag}: the support section fits on one screen below the bar (${Math.round(r.support.height)} ≤ ${Math.round(r.support.room)} px)`, r.support.height <= r.support.room)
      check(`${tag}: the Support button is named "Buy me a coffee on Ko-fi" and the wordmark sits on a light background`, r.wordmark.name === "Buy me a coffee on Ko-fi" && r.wordmark.light, `${r.wordmark.name} on ${r.wordmark.bg}`)
      check(`${tag}: "Buy me a coffee on Ko-fi" is centred in its section`, r.support.offCentre < 2, `${r.support.offCentre.toFixed(1)}px off`)

      if (width < 600 && scheme === "light") {
        check(`${tag}: no tap highlight, button labels not selectable`, r.tap === "rgba(0, 0, 0, 0)" && r.buttonSelect === "none", `${r.tap}, ${r.buttonSelect}`)
      }
      await ctx.close()
    }
  }
  // Light only: a system in dark mode gets exactly the light page. Every
  // element's computed colours (text, background, border, shadow, and the
  // used colour scheme, which also keeps controls, scrollbars and <details>
  // markers light) match the light run, on the landing page, a docs page
  // and privacy.
  {
    const paint = () => {
      const els = [document.documentElement, ...document.body.querySelectorAll("*")]
      return {
        scheme: getComputedStyle(document.documentElement).colorScheme,
        bg: getComputedStyle(document.body).backgroundColor,
        fg: getComputedStyle(document.body).color,
        all: els.map((el) => {
          const c = getComputedStyle(el)
          return `${el.tagName.toLowerCase()}.${el.className?.baseVal ?? el.className} ${c.color} ${c.backgroundColor} ${c.borderTopColor} ${c.boxShadow} ${c.colorScheme}`
        }),
      }
    }
    for (const path of ["", "docs/linux/", "privacy.html"]) {
      const runs = {}
      for (const scheme of ["light", "dark"]) {
        const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: scheme, reducedMotion: "reduce" })
        await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
        const page = await ctx.newPage()
        await page.goto(url + path, { waitUntil: "load" })
        await page.waitForTimeout(800)
        runs[scheme] = await page.evaluate(paint)
        await ctx.close()
      }
      const { light, dark } = runs
      const diffs = light.all.map((l, i) => (l === dark.all[i] ? null : `${l} ≠ ${dark.all[i]}`)).filter(Boolean)
      const name = path || "landing page"
      check(`${name}, system in dark mode: the light page (${dark.bg} on ${dark.fg}, color-scheme ${dark.scheme})`, dark.bg === light.bg && dark.fg === light.fg && dark.bg === "rgb(255, 255, 255)" && /^light/.test(dark.scheme) && !/dark/.test(dark.scheme) && light.all.length === dark.all.length, `${light.bg}/${light.fg} vs ${dark.bg}/${dark.fg}`)
      check(`${name}, system in dark mode: every element's colours match the light run (${light.all.length} elements)`, diffs.length === 0, diffs.slice(0, 3).join(" | ").slice(0, 300))
    }
  }

  // The comparison tables: a drawback reads as one. Every .mark-no cell
  // starts with the red ✕ (AA on its own background, the OpenDisplay
  // column's fill included) and its text is at least 4.5:1; plain cells are
  // quieter than both. At 390 (in the scroll box) and 1440.
  for (const width of [390, 1440]) {
    const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, isMobile: width < 600, hasTouch: width < 600, reducedMotion: "reduce" })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.waitForTimeout(500)
    const t = await page.evaluate(() => {
      const rgba = (c) => { const [r, g, b, a = 1] = c.match(/[\d.]+/g).map(Number); return [r, g, b, a] }
      const over = ([r, g, b, a], [R, G, B]) => [r * a + R * (1 - a), g * a + G * (1 - a), b * a + B * (1 - a)]
      // The colour actually behind an element: its own and its ancestors'
      // backgrounds, laid over the white page.
      const behind = (el) => {
        const layers = []
        for (let e = el; e; e = e.parentElement) {
          const c = rgba(getComputedStyle(e).backgroundColor)
          if (c[3] > 0) layers.push(c)
        }
        return layers.reverse().reduce((acc, c) => over(c, acc), [255, 255, 255])
      }
      const lum = (rgb) => { const [r, g, b] = rgb.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4 }); return 0.2126 * r + 0.7152 * g + 0.0722 * b }
      const contrast = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05) }
      const ink = (el) => { const bg = behind(el); return contrast(over(rgba(getComputedStyle(el).color), bg), bg) }
      const no = [...document.querySelectorAll("td.mark-no")]
      const bad = no.filter((td) => {
        const x = td.firstElementChild
        return !x || !x.classList.contains("x") || x.textContent !== "✕" || getComputedStyle(x).color !== "rgb(215, 0, 21)" || ink(x) < 4.5 || ink(td) < 4.5
      }).map((td) => td.textContent)
      const minMark = Math.min(...no.map((td) => ink(td.firstElementChild)))
      const minText = Math.min(...no.map(ink))
      const plain = [...document.querySelectorAll("tbody td:not(:first-child):not(.mark-yes):not(.mark-no)")]
      const yes = document.querySelector("td.mark-yes:not(.os)")
      const quiet = plain.length > 0 && plain.every((td) => ink(td) < ink(yes) && ink(td) < ink(no[0]))
      const os = [...document.querySelectorAll("td.mark-no.os")].map((td) => td.textContent)
      const scroll = document.querySelector(".tbl-scroll")
      return { count: no.length, bad, minMark: minMark.toFixed(2), minText: minText.toFixed(2), quiet, os, scrolls: scroll.scrollWidth > scroll.clientWidth, bg: [...document.querySelectorAll("td.mark-no:not(.os)")].every((td) => getComputedStyle(td).backgroundColor === "rgba(0, 0, 0, 0)") }
    })
    check(`comparison ${width}px: every drawback (${t.count}) has the red ✕ and readable text (mark ≥ ${t.minMark}:1, text ≥ ${t.minText}:1)`, t.count === 30 && t.bad.length === 0, t.bad.join(" | "))
    check(`comparison ${width}px: OpenDisplay's own drawbacks get the same treatment, and no cell backgrounds`, t.os.join("|") === "✕ Planned|✕No" && t.bg, t.os.join(", "))
    check(`comparison ${width}px: plain cells are quieter than a ✓ and a drawback`, t.quiet)
    if (width < 600) check(`comparison ${width}px: the table scrolls in its box`, t.scrolls)
    await ctx.close()
  }

  // The Ko-fi pill, inline and in the toast: the same markup, the cup last,
  // even padding at both ends, and one line at 320–1440.
  for (const width of [320, 360, 390, 1440]) {
    const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, isMobile: width < 600, hasTouch: width < 600 })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.waitForTimeout(500)
    await page.evaluate(() => scrollTo({ top: document.querySelector("#download").offsetTop, behavior: "instant" }))
    await page.waitForTimeout(800)
    const r = await page.evaluate(() => {
      const measure = (pill, box) => {
        const kids = [...pill.children].filter((el) => getComputedStyle(el).display !== "none" && el.getBoundingClientRect().width > 0)
        const b = box.getBoundingClientRect()
        const first = kids[0].getBoundingClientRect(), last = kids.at(-1).getBoundingClientRect()
        return {
          order: kids.map((k) => k.className.split(" ")[0]).join(","),
          left: Math.round((first.left - b.left) * 10) / 10,
          right: Math.round((b.right - last.right) * 10) / 10,
          oneLine: pill.getBoundingClientRect().height <= 52 && pill.scrollWidth <= pill.clientWidth + 1,
          fits: b.left >= 0 && b.right <= innerWidth,
        }
      }
      const inline = document.querySelector(".support-nudge")
      const toast = document.querySelector(".support-toast")
      const tPill = toast.querySelector(".kofi-pill")
      // The inline band spans a phone's width; its content sits centred.
      return {
        // The same tree, tags, attributes and text (attribute order aside:
        // the prerendered nudge and the client-drawn toast list them
        // differently; and what the cup's motion writes, which is where
        // each part is drawn right now, not the markup).
        same: (() => {
          const live = (n, x) => n.closest?.("svg") && x.name === "transform"
          const tree = (el) => [...el.childNodes].map((n) => n.nodeType === 3 ? n.textContent : n.nodeType === 1 ? `<${n.tagName} ${[...n.attributes].filter((x) => !live(n, x)).map((x) => `${x.name}=${x.value}`).sort().join(" ")}>${tree(n)}</>` : "").join("")
          return tree(inline) === tree(tPill)
        })(),
        inline: measure(inline, inline),
        toast: measure(tPill, toast),
      }
    })
    const ok = (m) => m.order.endsWith("kofi-pill-cup") && m.order.includes("kofi-pill-cta") && Math.abs(m.left - m.right) <= 2 && m.oneLine && m.fits
    // At rest in the hero: beside Download on a wide screen (one row),
    // below it on a phone when they don't fit; above the panel either way.
    const spot = await page.evaluate(() => {
      const d = document.querySelector(".hero .actions .button").getBoundingClientRect()
      const n = document.querySelector(".support-nudge").getBoundingClientRect()
      const panel = document.querySelector(".hero .reach").getBoundingClientRect()
      return { row: Math.abs((d.top + d.bottom) / 2 - (n.top + n.bottom) / 2) < 2 && n.left > d.right, below: n.top >= d.bottom, abovePanel: n.bottom <= panel.top }
    })
    check(`Ko-fi pill ${width}px: at rest in the hero, ${width >= 600 ? "beside Download" : "beside or below Download"}, above the panel`, (width >= 600 ? spot.row : spot.row || spot.below) && spot.abovePanel, JSON.stringify(spot))
    check(`Ko-fi pill ${width}px: inline and toast share the same markup`, r.same)
    check(`Ko-fi pill ${width}px: cup last, even padding (inline ${r.inline.left}/${r.inline.right}, toast ${r.toast.left}/${r.toast.right}), one line`, ok(r.inline) && ok(r.toast) && r.toast.left >= 12, `${r.inline.order} | ${r.toast.order}`)
    await ctx.close()
  }

  // Ko-fi's marks wake as a mouse comes near (lib/kofiWake.ts): how awake a
  // mark wants to be (the link's kofiNear, 0..1) rises as the pointer comes
  // in and drops to 0 as it leaves, and then every part comes to rest with
  // nothing left moved. One window pointermove listener at most, and none at
  // all while no mark is on screen, with less motion, or on a phone. Phones
  // get one wake-up as the mark scrolls in, and a boop on press; less motion
  // keeps every mark still.
  {
    const counting = () => {
      window.__pm = 0
      const add = window.addEventListener, rem = window.removeEventListener
      window.addEventListener = function (t, ...a) { if (t === "pointermove") window.__pm++; return add.call(this, t, ...a) }
      window.removeEventListener = function (t, ...a) { if (t === "pointermove") window.__pm--; return rem.call(this, t, ...a) }
    }
    const centre = (sel) => (el => { const r = el.getBoundingClientRect(); scrollTo({ top: scrollY + r.top - innerHeight / 2, behavior: "instant" }) })(document.querySelector(sel))
    const moved = (sel) => [...document.querySelectorAll(`${sel} [data-kf], ${sel} [data-kf-letter]`)].filter((g) => g.hasAttribute("transform")).length
    const state = (sel) => ({
      near: document.querySelector(sel).kofiNear ?? null,
      moved: [...document.querySelectorAll(`${sel} [data-kf], ${sel} [data-kf-letter]`)].filter((g) => g.hasAttribute("transform")).length,
      heart: document.querySelector(`${sel} [data-kf="heart"]`).getAttribute("transform") ?? "",
      cup: document.querySelector(`${sel} [data-kf="cup"]`).getAttribute("transform") ?? "",
      listeners: window.__pm,
    })
    for (const reducedMotion of ["no-preference", "reduce"]) {
      const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      await ctx.addInitScript(counting)
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(500)
      const tag = `Ko-fi marks 1440px${reducedMotion === "reduce" ? " reduced motion" : ""}`
      // At the end of the page no mark is on screen (the toast stays down
      // over the footer): no listener.
      await page.evaluate(() => scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" }))
      await page.waitForTimeout(500)
      await page.mouse.move(700, 300)
      await page.mouse.move(720, 320)
      await page.waitForTimeout(200)
      const away = await page.evaluate(() => ({ listeners: window.__pm, shown: [...document.querySelectorAll(".support-nudge, .support-button, .support-toast[data-visible] .kofi-pill")].filter((el) => { const r = el.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight }).length }))
      for (const [sel, name] of [[".support-button", "the Support button's wordmark"], [".support-nudge", "the nudge's cup"]]) {
        await page.evaluate(centre, sel)
        await page.waitForTimeout(500)
        const box = await page.locator(sel).boundingBox()
        const cx = box.x + box.width - 24, cy = box.y + box.height / 2
        await page.mouse.move(cx - 360, cy + 220)
        await page.waitForTimeout(100)
        const near = []
        for (let i = 1; i <= 12; i++) {
          await page.mouse.move(cx - 360 + 30 * i, cy + 220 - (220 / 12) * i)
          await page.waitForTimeout(50)
          near.push((await page.evaluate(state, sel)).near)
        }
        await page.waitForTimeout(40)
        const hovered = await page.evaluate(state, sel)
        await page.waitForTimeout(300)
        const held = await page.evaluate(state, sel)
        // Off to the side of the cup, still near: it leans that way.
        const mark = await page.locator(`${sel} svg`).boundingBox()
        await page.mouse.move(mark.x + mark.width + 70, mark.y + mark.height / 2)
        await page.waitForTimeout(450)
        const aside = await page.evaluate(state, sel)
        await page.mouse.move(cx + 520, cy - 380)
        await page.waitForTimeout(80)
        const left = await page.evaluate(state, sel)
        await page.waitForTimeout(2000)
        const rest = await page.evaluate(state, sel)
        const turnOf = (r) => Math.abs(Number(r.cup.match(/rotate\(([-\d.]+)/)?.[1] ?? 0))
        const turn = turnOf(hovered), lean = turnOf(aside)
        if (reducedMotion === "reduce") {
          check(`${tag}: ${name} stays still as the pointer comes, hovers and goes (no listener)`, [hovered, held, aside, left, rest].every((r) => r.moved === 0 && !r.near && r.listeners === 0), JSON.stringify(held))
        } else {
          const rising = near.every((v, i) => v !== null && (i === 0 || v >= near[i - 1] - 0.001))
          check(`${tag}: ${name} wakes as the pointer comes (${near.map((v) => v.toFixed(2)).join(" ")}), one listener; the cup leans its way (${lean.toFixed(1)}°), the heart stays as drawn`, rising && near[0] < 0.1 && near.at(-1) > 0.99 && held.moved > 0 && lean > 0.5 && held.heart === "" && held.listeners === 1, JSON.stringify(held))
          check(`${tag}: ${name} boops on hover (the cup turns ${turn.toFixed(1)}°)`, turn > 4, hovered.cup)
          check(`${tag}: ${name} lets go as the pointer leaves, and comes to rest with nothing moved`, left.near === 0 && rest.moved === 0, `${left.near} → ${rest.moved} moved`)
        }
      }
      check(`${tag}: no pointer listener while no Ko-fi mark is on screen`, away.listeners === 0 && away.shown === 0, JSON.stringify(away))
      await ctx.close()
    }
    // A phone: no pointer to notice, so one wake-up as the mark comes into
    // view, and a boop on press; never a listener.
    for (const reducedMotion of ["no-preference", "reduce"]) {
      const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, reducedMotion })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      await ctx.addInitScript(counting)
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(500)
      await page.evaluate(() => scrollTo({ top: document.querySelector("#support").getBoundingClientRect().top + scrollY - 900, behavior: "instant" }))
      await page.waitForTimeout(300)
      await page.evaluate(centre, ".support-button")
      const seen = []
      for (let t = 0; t < 3400; t += 50) {
        seen.push(await page.evaluate(moved, ".support-button"))
        await page.waitForTimeout(50)
      }
      await page.waitForTimeout(400)
      const rest = await page.evaluate(state, ".support-button")
      await page.evaluate(() => document.querySelector(".support-button").dispatchEvent(new PointerEvent("pointerdown", { pointerType: "touch", bubbles: true })))
      await page.waitForTimeout(60)
      const pressed = await page.evaluate(state, ".support-button")
      const tag = `Ko-fi marks 390px phone${reducedMotion === "reduce" ? " reduced motion" : ""}`
      const woke = seen.filter((n) => n > 0).length
      if (reducedMotion === "reduce") check(`${tag}: still as it scrolls in and when pressed`, woke === 0 && pressed.moved === 0 && rest.listeners === 0, `${woke} frames moved`)
      else {
        check(`${tag}: the wordmark wakes once as it scrolls into view, then rests (no listener)`, woke > 3 && seen.at(-1) === 0 && rest.moved === 0 && rest.listeners === 0, `${woke} of ${seen.length} samples awake`)
        check(`${tag}: a press boops it`, pressed.moved > 0 && /rotate/.test(pressed.cup), pressed.cup)
      }
      await ctx.close()
    }
  }

  // The Ko-fi toast: hidden at the top; up once the inline nudge has scrolled
  // above the screen; away over the Support section, the footer and back at
  // the nudge; never over the Support button; swipe or Esc hides it for the
  // visit. A tap on the pill (toast or nudge) takes you to the Support
  // section, quickly from anywhere (lib/goTo.ts), never off to Ko-fi.
  for (const width of [390, 1440]) {
    const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, isMobile: width < 600, hasTouch: width < 600 })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    // Ko-fi answers with a stub page (the later route wins), so anything that
    // goes there shows up here.
    const kofi = []
    await ctx.route(/^https:\/\/ko-fi\.com\//, (route) => {
      kofi.push({ url: route.request().url(), at: Date.now() })
      route.fulfill({ contentType: "text/html", body: "<!doctype html><title>Ko-fi</title>" })
    })
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.waitForTimeout(500)
    // A plain tap (touch at 390, a click at 1440) on the pill: down (or up)
    // to the Support section. Timed in the page, from the click to the frame
    // the section sits at its resting place (top at the scroll padding).
    const trip = async (sel, after) => {
      kofi.length = 0
      await page.evaluate(() => {
        const w = (window.__trip = { clicked: null, arrived: null, frames: 0 })
        addEventListener("click", () => { w.clicked = performance.now() }, { capture: true, once: true })
        const pad = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0
        const max = document.documentElement.scrollHeight - innerHeight
        const look = () => {
          if (w.clicked !== null) {
            w.frames++
            const top = document.querySelector("#support").getBoundingClientRect().top
            const rest = Math.min(pad, top + scrollY - max) // the section's resting top, if the page can't scroll that far
            if (Math.abs(top - Math.max(pad, rest)) <= 2 || Math.abs(scrollY - max) <= 1 && top < innerHeight / 2) { w.arrived = performance.now(); return }
            if (w.frames > 240) return
          }
          requestAnimationFrame(look)
        }
        requestAnimationFrame(look)
      })
      const from = await page.evaluate(() => scrollY)
      const opts = { timeout: 2000 }
      const ok = await (width < 600 ? page.tap(sel, opts) : page.click(sel, opts)).then(() => true, () => false)
      if (!ok) return { ms: null, tapped: false }
      if (after) await after()
      await page.waitForTimeout(800)
      const r = await page.evaluate(() => {
        const t = document.querySelector(".support-toast")
        return {
          ms: window.__trip.arrived === null ? null : Math.round(window.__trip.arrived - window.__trip.clicked),
          y: scrollY,
          hash: location.hash,
          focus: document.activeElement?.matches("#support h2[tabindex='-1']") ?? false,
          ring: document.activeElement ? getComputedStyle(document.activeElement).outlineStyle : "",
          toast: !!t && t.hasAttribute("data-visible"),
          top: Math.round(document.querySelector("#support").getBoundingClientRect().top),
        }
      })
      await page.waitForTimeout(300)
      r.settled = await page.evaluate((y) => Math.abs(scrollY - y) < 1, r.y)
      r.from = Math.round(from)
      r.kofi = kofi.length
      r.url = page.url().replace(/^https?:\/\/[^/]+/, "")
      return r
    }
    const landed = (r) => r.ms !== null && r.ms < 600 && r.hash === "#support" && r.url === "/#support" && r.focus && !r.toast && r.settled && r.kofi === 0
    const at = async (where) => {
      await page.evaluate((where) => {
        const y = (sel, off = 0) => document.querySelector(sel).getBoundingClientRect().top + scrollY + off
        const top = where === "top" ? 0
          : where === "past" ? y("#how", 120)
          : where === "download" ? y("#download")
          : where === "nudge" ? y(".support-nudge", -innerHeight / 2)
          : where === "supportButton" ? y(".support-button", -innerHeight + 70)
          : where === "deep" ? y("#faq")
          : y("#support", -80)
        scrollTo({ top, behavior: "instant" })
      }, where)
      await page.waitForTimeout(700)
      return page.evaluate(() => {
        const t = document.querySelector(".support-toast")
        const shown = !!t && t.hasAttribute("data-visible") && getComputedStyle(t).visibility === "visible"
        const b = document.querySelector(".support-button").getBoundingClientRect()
        const r = t ? t.getBoundingClientRect() : null
        const covers = shown && r && b.bottom > r.top && b.top < r.bottom && b.right > r.left && b.left < r.right
        return { shown, covers, fixed: !!t && getComputedStyle(t).position === "fixed" }
      })
    }
    const top = await at("top")
    const past = await at("past")
    const support = await at("support")
    const button = await at("supportButton")
    const back = await at("nudge")
    const again = await at("download")
    check(`Ko-fi toast ${width}px: hidden at the top, up past the inline nudge (fixed)`, !top.shown && past.shown && again.shown && past.fixed)
    check(`Ko-fi toast ${width}px: away over the Support section and back at the inline nudge`, !support.shown && !back.shown)
    check(`Ko-fi toast ${width}px: never covers the Support button`, !button.covers && !support.covers)
    // Swipe it away (a mouse drag; pointer events are the same for touch).
    const box = async () => page.locator(".support-toast").boundingBox()
    const drag = async (dy) => {
      const b = await box()
      const x = b.x + b.width / 2, y = b.y + b.height / 2
      await page.mouse.move(x, y)
      await page.mouse.down()
      await page.mouse.move(x, y + dy, { steps: 8 })
      await page.mouse.up()
      await page.waitForTimeout(600)
    }
    await at("download")
    const before = await page.evaluate(() => ({ y: scrollY, hash: location.hash }))
    await drag(18)
    const springs = await page.evaluate(() => {
      const t = document.querySelector(".support-toast")
      return { shown: t.hasAttribute("data-visible"), rest: t.style.transform === "" }
    })
    const afterShort = await page.evaluate(() => ({ y: scrollY, hash: location.hash }))
    await drag(90)
    const swiped = await page.evaluate(() => document.querySelector(".support-toast").hasAttribute("data-visible"))
    const afterSwipe = await page.evaluate(() => ({ y: scrollY, hash: location.hash }))
    const dragRequests = kofi.length
    const stillAway = await at("past")
    check(`Ko-fi toast ${width}px: a short drag springs back`, springs.shown && springs.rest)
    check(`Ko-fi toast ${width}px: a drag down past the threshold swipes it away, for the rest of the page view`, !swiped && !stillAway.shown)
    check(`Ko-fi toast ${width}px: a drag doesn't follow the link (stays on the page, nothing sent to Ko-fi)`, dragRequests === 0 && page.url().startsWith(url) && afterShort.hash === before.hash && afterSwipe.hash === before.hash && Math.abs(afterShort.y - before.y) < 2 && Math.abs(afterSwipe.y - before.y) < 2, `${dragRequests} request(s)`)
    // A reload brings it back; a tap follows the link; Esc dismisses it.
    await page.reload({ waitUntil: "load" })
    await page.waitForTimeout(500)
    const reloaded = await at("download")
    await page.focus(".support-toast .toast-link")
    await page.keyboard.press("Escape")
    await page.waitForTimeout(600)
    const escaped = await page.evaluate(() => document.querySelector(".support-toast").hasAttribute("data-visible"))
    await page.reload({ waitUntil: "load" })
    await page.waitForTimeout(500)
    // From the top, so the scroll restored by the reload can't leave it
    // without a scroll event to react to.
    await at("top")
    const upForTap = await at("download")
    const stored = await page.evaluate(() => [...Object.keys(sessionStorage), ...Object.keys(localStorage)].filter((k) => /toast|support|kofi|nudge/i.test(k)))
    check(`Ko-fi toast ${width}px: nothing stored for it (sessionStorage, localStorage)`, stored.length === 0, stored.join(", "))
    // The pill's click is never held back: a tap navigates (so nothing
    // prevented the default), straight away, from the toast and the nudge.
    // No double-tap-zoom wait on the toast: touch-action none (the drag's)
    // or manipulation, on the toast and its link.
    const touch = await page.evaluate(() => [".support-toast", ".support-toast .toast-link", ".support-nudge"].map((sel) => getComputedStyle(document.querySelector(sel)).touchAction))
    check(`Ko-fi pill ${width}px: no tap delay (touch-action ${touch.join(", ")})`, touch.join() === "none,none,manipulation")
    check(`Ko-fi toast ${width}px: back after a reload; Esc dismisses it`, reloaded.shown && !escaped && upForTap.shown)
    // Deep in the page (the FAQ, near the end; the toast steps aside over the
    // footer): up to Support. Just past the nudge: down to it. And the
    // nudge itself, in the hero. Each lands within 600ms, the
    // address says #support, focus is on its heading (no ring for a pointer)
    // and the toast has gone.
    const name = width < 600 ? "tap" : "click"
    const deep = await at("deep")
    const fromDeep = await trip(".support-toast .toast-link")
    check(`Ko-fi toast ${width}px: a ${name} from deep in the page lands on the Support section in ${fromDeep.ms}ms (#support, heading focused, toast gone, nothing to Ko-fi)`, deep.shown && landed(fromDeep) && fromDeep.ring === "none" && fromDeep.from > fromDeep.y, JSON.stringify(fromDeep))
    await page.evaluate(() => history.replaceState(null, "", location.pathname))
    const near = await at("past")
    const fromNear = await trip(".support-toast .toast-link")
    check(`Ko-fi toast ${width}px: a ${name} just past the nudge goes down to Support in ${fromNear.ms}ms`, near.shown && landed(fromNear) && fromNear.from < fromNear.y, JSON.stringify(fromNear))
    await page.evaluate(() => history.replaceState(null, "", location.pathname))
    await at("nudge")
    const nudged = await trip(".support-nudge")
    check(`Ko-fi nudge ${width}px: a ${name} in the hero goes down to Support in ${nudged.ms}ms`, landed(nudged) && nudged.from < nudged.y, JSON.stringify(nudged))
    // Any input stops the trip where it is: a wheel (a touch, at 390) just
    // after the tap leaves it short of the section, at rest.
    await page.evaluate(() => history.replaceState(null, "", location.pathname))
    await at("deep")
    const stopped = await trip(".support-toast .toast-link", async () => {
      await page.waitForTimeout(90)
      if (width < 600) await page.evaluate(() => dispatchEvent(new TouchEvent("touchstart")))
      else await page.mouse.wheel(0, 40)
    })
    check(`Ko-fi toast ${width}px: input during the trip stops it short, at rest (${stopped.top}px from the top, not ${fromDeep.top})`, stopped.ms === null && stopped.settled && Math.abs(stopped.top - fromDeep.top) > 40 && stopped.hash === "#support", JSON.stringify(stopped))
    await ctx.close()
  }

  // Reduced motion: the pill jumps straight to the Support section, no settle.
  for (const width of [390, 1440]) {
    const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, isMobile: width < 600, hasTouch: width < 600, reducedMotion: "reduce" })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.waitForTimeout(400)
    await page.evaluate(() => scrollTo({ top: document.querySelector("#faq").getBoundingClientRect().top + scrollY, behavior: "instant" }))
    await page.waitForTimeout(600)
    await page.evaluate(() => {
      window.__ys = []
      // Bubbling up to the window: after the pill's own click handler.
      addEventListener("click", () => {
        const off = () => Math.round(document.querySelector("#support").getBoundingClientRect().top - (parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0))
        window.__ys.push(off())
        requestAnimationFrame(() => window.__ys.push(off()))
      }, { once: true })
    })
    if (width < 600) await page.tap(".support-toast .toast-link")
    else await page.click(".support-toast .toast-link")
    await page.waitForTimeout(300)
    const r = await page.evaluate(() => ({ ys: window.__ys, hash: location.hash, focus: document.activeElement?.matches("#support h2") ?? false }))
    check(`Ko-fi toast ${width}px reduced motion: the pill jumps straight to Support (${r.ys.join(" → ")}px off), #support, heading focused`, r.ys.length === 2 && r.ys.every((v) => Math.abs(v) <= 2) && r.hash === "#support" && r.focus, JSON.stringify(r))
    await ctx.close()
  }

  // The bar on a phone: at the top (Download hidden), the star count sits
  // flush right; scrolled, Download is there and everything fits.
  {
    const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.waitForTimeout(800)
    const edge = () => page.evaluate(() => {
      const inner = document.querySelector(".bar-inner")
      const pad = parseFloat(getComputedStyle(inner).paddingRight)
      const right = inner.getBoundingClientRect().right - pad
      const vis = (el) => getComputedStyle(el).visibility === "visible"
      const gh = document.querySelector(".nav-link.gh").getBoundingClientRect()
      const dl = document.querySelector(".bar .button.small")
      return { ghGap: Math.round(right - gh.right), dlShown: vis(dl), dlGap: Math.round(right - dl.getBoundingClientRect().right) }
    })
    const atTop = await edge()
    await page.evaluate(() => scrollTo({ top: document.querySelector("#download").offsetTop, behavior: "instant" }))
    await page.waitForTimeout(800)
    const scrolled = await edge()
    check("390px bar: at the top the star count sits flush right; scrolled, Download takes the edge", !atTop.dlShown && Math.abs(atTop.ghGap) <= 2 && scrolled.dlShown && Math.abs(scrolled.dlGap) <= 2, `${JSON.stringify(atTop)} → ${JSON.stringify(scrolled)}`)
    await ctx.close()
  }

  // The hero's rotating word: the prerender starts on today's first word,
  // which is what no-JS and search engines get (per platform: the first-paint
  // checks below).
  const { ALL_WORDS } = await import("../src/lib/heroWords.ts")
  check("the prerendered hero keeps today's first word (no-JS and search engines)", /<span class="sr-only">partner&#x27;s iPad<\/span>|<span class="sr-only">partner's iPad<\/span>/.test(index))

  // Phones: nothing sticks out of any section at 320, 360 and 390, and every
  // rotating word fits the hero's column at 320.
  for (const width of [320, 360, 390]) {
    const ctx = await browser.newContext({ viewport: { width, height: 740 }, isMobile: true, hasTouch: true, reducedMotion: "reduce" })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.waitForTimeout(400)
    const r = await page.evaluate((words) => {
      const vw = document.documentElement.clientWidth
      const out = [...document.querySelectorAll("main > section, main .support-nudge, header.bar, footer")]
        .filter((el) => { const b = el.getBoundingClientRect(); return b.right > vw + 0.5 || b.left < -0.5 || el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).overflowX === "visible" })
        .map((el) => el.className || el.tagName)
      const pill = document.querySelector(".rotator-pill")
      const cs = getComputedStyle(pill)
      const c = document.createElement("canvas").getContext("2d")
      c.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`
      c.letterSpacing = cs.letterSpacing
      const room = document.querySelector(".hero-text").getBoundingClientRect().right - pill.closest(".line").getBoundingClientRect().left
      const pad = parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight)
      const tooWide = words.filter((t) => c.measureText(t).width + pad > room)
      // Inside the platform panel, every name fits its own cell.
      const cramped = [...document.querySelectorAll(".reach li a")].filter((a) => a.scrollWidth > a.clientWidth + 1).map((a) => a.textContent.trim())
      const support = document.querySelector("#support").getBoundingClientRect().height
      const room2 = innerHeight - document.querySelector(".bar").getBoundingClientRect().height
      return { overflow: document.documentElement.scrollWidth - vw, out, tooWide, cramped, room: Math.round(room), support: Math.round(support), room2: Math.round(room2) }
    }, ALL_WORDS)
    check(`${width}px phone: no section sticks out sideways`, r.overflow <= 0 && r.out.length === 0, r.out.join(", "))
    check(`${width}px phone: every platform in the hero's panel fits its cell`, r.cramped.length === 0, r.cramped.join(", "))
    // A screen-height budget, set in a phone's own font (SF, Roboto): a Mac
    // draws it in SF. Elsewhere (Linux CI: DejaVu Sans, a size wider and
    // taller) it says nothing about a phone, so it only reports there.
    if (width === 360 && process.platform === "darwin") check(`360×740 phone: the support section fits one screen below the bar (${r.support} ≤ ${r.room2} px)`, r.support <= r.room2)
    else if (width === 360) console.log(`– 360×740 phone: the support section's one-screen budget is checked on macOS only (here ${r.support} of ${r.room2} px, in this machine's font)`)
    if (width === 320) check(`320px phone: all ${ALL_WORDS.length} rotating words fit the hero's column (${r.room}px)`, r.tooWide.length === 0, r.tooWide.join(", "))
    await ctx.close()
  }

  // The reach scene (lib/reachLoop.ts): it plays its loop from the
  // prerendered frame while on screen, waits offscreen and in a hidden tab,
  // and holds still for less motion. Each name comes and goes with its
  // device; a tap on one goes to its card.
  {
    const sceneState = () => {
      const devs = Object.fromEntries([...document.querySelectorAll(".rs-dev")].map((d) => [d.dataset.dev, `${d.dataset.at}${d.dataset.at === "on" && d.dataset.slot ? d.dataset.slot : ""}${d.dataset.link ? `+${d.dataset.link}` : ""}${d.hasAttribute("data-open") ? "/open" : ""}`]).sort((x, y) => x[0].localeCompare(y[0])))
      const root = document.querySelector(".reach")
      const lit = [...root.querySelectorAll(".rs-cap[data-on]")].map((c) => c.dataset.cap).join(" ")
      const standing = [...root.querySelectorAll('.rs-dev[data-at="on"]')].map((d) => d.dataset.dev).sort().join(" ")
      const items = ["doc", "mini", "tc", "tb", "carry"].map((k) => root.getAttribute(`data-${k}`)).join(" ")
      return { devs: JSON.stringify(devs), w: root.dataset.doc, items, lit, named: lit.split(" ").sort().join(" ") === standing, playing: root.hasAttribute("data-playing") }
    }
    const devsOf = (o) => JSON.stringify(Object.fromEntries(Object.entries(o).sort((x, y) => x[0].localeCompare(y[0]))))
    const FIRST_DEVS = devsOf({ mac: "on", linux: "off", ipad: "onL+mac", android: "onR+mac", iphone: "off", duo: "off", imac: "off", linuxrx: "off" })
    const centreReach = () => { const r = document.querySelector(".reach").getBoundingClientRect(); scrollTo({ top: scrollY + r.top + r.height / 2 - innerHeight / 2, behavior: "instant" }) }
    for (const reducedMotion of ["no-preference", "reduce"]) {
      const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.evaluate(centreReach)
      await page.waitForTimeout(600)
      const start = await page.evaluate(sceneState)
      const tag = `reach 1440px${reducedMotion === "reduce" ? " reduced motion" : ""}`
      if (reducedMotion === "reduce") {
        await page.waitForTimeout(7000)
        const later = await page.evaluate(sceneState)
        const still = await page.evaluate(() => [...document.querySelectorAll(".rs-dev, .rs-desk, .rs-turn, .rs-item, .rs-tile, .rs-cursor, .rs-cap")].every((el) => getComputedStyle(el).transitionDuration.split(",").every((d) => parseFloat(d) === 0)))
        check(`${tag}: one still frame, the first (a Mac on a sideways iPad and an upright Android phone), not playing, no transitions`, start.devs === FIRST_DEVS && later.devs === FIRST_DEVS && later.lit === "mac ipad android" && later.w === "home" && !later.playing && still, later.devs)
        await ctx.close()
        continue
      }
      check(`${tag}: starts from the prerendered frame, playing while on screen`, start.devs === FIRST_DEVS && start.lit === "mac ipad android" && start.playing, JSON.stringify(start))
      // The loop moves on: a window goes over to the iPad; then Linux takes
      // over the same iPad and Android phone.
      let moved = null
      let linux = null
      const unnamed = []
      for (let t = 0; t < 14000 && !linux; t += 200) {
        await page.waitForTimeout(200)
        const st = await page.evaluate(sceneState)
        if (!st.named) unnamed.push(st.lit)
        if (!moved && st.w !== "home") moved = st
        if (st.devs === devsOf({ mac: "off", linux: "on", ipad: "onL+linux", android: "onR+linux", iphone: "off", duo: "off", imac: "off", linuxrx: "off" })) linux = st
      }
      check(`${tag}: the loop plays on: a window goes over to the iPad, the setup unchanged`, !!moved && moved.devs === FIRST_DEVS, JSON.stringify(moved))
      check(`${tag}: …then Linux takes the same iPad and Android phone, named under it`, !!linux && linux.lit === "linux ipad android" && linux.w === "home", JSON.stringify(linux))
      check(`${tag}: each name comes and goes with its device (every frame sampled)`, unnamed.length === 0, unnamed.join(" | "))
      // Offscreen: it waits, nothing changes; back on screen it goes on.
      await page.evaluate(() => scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" }))
      await page.waitForTimeout(500)
      const away = await page.evaluate(sceneState)
      await page.waitForTimeout(7000)
      const awayLater = await page.evaluate(sceneState)
      check(`${tag}: offscreen the loop waits (nothing changes in 7s)`, !away.playing && !awayLater.playing && away.devs === awayLater.devs, `${away.devs} → ${awayLater.devs}`)
      await page.evaluate(centreReach)
      await page.waitForTimeout(400)
      const onAgain = await page.evaluate(sceneState)
      // Back on screen it goes on soon (lib/reachLoop.ts RESUME, 0.7s),
      // not after a whole hold.
      const back = Date.now()
      let goes = 0
      for (let t = 0; t < 8000 && !goes; t += 100) {
        await page.waitForTimeout(100)
        const st = await page.evaluate(sceneState)
        if (st.devs !== onAgain.devs || st.items !== onAgain.items) goes = Date.now() - back
      }
      check(`${tag}: back on screen it plays on within 1.5s (${goes}ms)`, onAgain.playing && goes > 0 && goes <= 1500)
      // A hidden tab: it waits too.
      await page.evaluate(() => { Object.defineProperty(document, "hidden", { configurable: true, get: () => true }); document.dispatchEvent(new Event("visibilitychange")) })
      const hidden = await page.evaluate(sceneState)
      await page.evaluate(() => { Object.defineProperty(document, "hidden", { configurable: true, get: () => false }); document.dispatchEvent(new Event("visibilitychange")) })
      const shown = await page.evaluate(sceneState)
      check(`${tag}: a hidden tab pauses it, showing it again resumes`, !hidden.playing && shown.playing)
      await ctx.close()
    }
    // A phone: the iMac at its true size would show too little past the
    // panel's side, and a tile wouldn't fit the part of the iPad that shows:
    // the iMac never stands, Linux sends its one tile to Android.
    {
      const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.evaluate(centreReach)
      let tile = null
      let imac = false
      let tb = false
      let duo = false
      for (let t = 0; t < 30000 && !duo; t += 250) {
        await page.waitForTimeout(250)
        const st = await page.evaluate(() => ({ tb: !!document.querySelector('[data-has~="tb"]'), tc: document.querySelector('[data-has~="tc"]')?.dataset.dev ?? null, imac: document.querySelector('[data-dev="imac"]').dataset.at, duo: document.querySelector('[data-dev="duo"]').dataset.at === "on" }))
        if (st.imac === "on") imac = true
        if (st.tb) tb = true
        if (st.tc) tile = st.tc
        if (st.duo) duo = true
      }
      check("reach 390px: the phone loop leaves the iMac out; Linux sends its one tile to Android (none to the iPad)", duo && !imac && !tb && tile === "android", JSON.stringify({ imac, tb, tile, duo }))
      await ctx.close()
    }
    // The whole loop, watched from the first paint at 1440 and 390, with
    // the panel in view and no pointer anywhere:
    // - it starts on its own and soon (the first change ≤ 2.2s from the
    //   navigation; it never waits on a hover);
    // - the pointer carries a window or a tile onto every kind of receiver
    //   (the iMac only where it fits), one move at a time, and some come
    //   home again; each lands wholly on its receiver's screen, the
    //   pointer on it;
    // - while the Mac sends, its pointer never leaves: at every frame from
    //   its first carry to its last it is on some screen (it travels back
    //   to the next window rather than vanishing and reappearing), and when
    //   it travels across to the Mac its two parts meet at the seam as a
    //   window's do;
    // - on a phone (Android, the Duo, the iPhone upright and on its side)
    //   the small window then fills the screen's width under the status bar;
    // - the turn: the iPad (landscape → portrait) and the iPhone (portrait
    //   → landscape) turn together, each on its line; the names stay where
    //   they are, nothing in the panel shifts (no layout shift at all), and
    //   each desktop is laid out again for its new shape.
    {
      const WATCH = () => {
        window.__reach = { first: 0, firstWhat: "", lands: [], backs: 0, rot: [], shifts: [], cross: [], pcross: [], fits: [], frames: [], has: [] }
        const R = window.__reach
        new PerformanceObserver((list) => {
          for (const e of list.getEntries()) if (!e.hadRecentInput && e.sources?.some((s) => s.node && s.node.closest?.(".reach"))) R.shifts.push({ t: Math.round(e.startTime), v: e.value })
        }).observe({ type: "layout-shift", buffered: true })
        // Where an item has landed: the copy on the desktop that's showing
        // (on a turned iPhone, the one laid out for its side), against the
        // screen it's on (the Duo's inner screen is its two halves).
        const landed = (dev, k) => {
          const sel = k === "tc" || k === "tb" ? ".rs-rt" : `[data-k="${k}"], .rs-desk [data-fit-of="${k}"]`
          const copy = [...dev.querySelectorAll(`.rs-desk ${sel}`)].find((el) => getComputedStyle(el).visibility === "visible" && getComputedStyle(el.closest(".rs-desk")).opacity === "1")
          if (!copy) return { dev: dev.dataset.dev, k, shown: false }
          const r = copy.getBoundingClientRect()
          const screens = dev.dataset.dev === "duo" ? [...dev.querySelectorAll(".rs-half")] : [copy.closest(".rs-screen")]
          // The part of the screen that shows: on a phone a receiver may run
          // off the panel's side.
          const panel = document.querySelector(".reach").getBoundingClientRect()
          const whole = screens.map((el) => el.getBoundingClientRect()).reduce((a, b) => ({ left: Math.min(a.left, b.left), top: Math.min(a.top, b.top), right: Math.max(a.right, b.right), bottom: Math.max(a.bottom, b.bottom) }))
          // (The iMac's top runs off the panel on purpose; its tile reads from the bottom.)
          const s = { left: Math.max(whole.left, panel.left), right: Math.min(whole.right, panel.right), top: whole.top, bottom: whole.bottom }
          const inside = r.left >= s.left - 0.5 && r.right <= s.right + 0.5 && r.top >= s.top - 0.5 && r.bottom <= s.bottom + 0.5
          const cur = copy.querySelector(".rs-cursor"), cr = cur.getBoundingClientRect()
          const pointer = +getComputedStyle(cur).opacity === 1 && cr.left >= s.left - 0.5 && cr.left <= s.right && cr.top >= s.top - 0.5 && cr.top <= s.bottom
          // Its name: the link inside the panel, its words 4px in, under the
          // part of the device that shows.
          const b = dev.getBoundingClientRect(), capEl = document.querySelector(`.rs-cap[data-cap="${dev.dataset.dev}"]`), cap = capEl.getBoundingClientRect(), cc = (cap.left + cap.right) / 2
          const ws = [capEl.querySelector(".rs-kicker"), capEl.querySelector(".rs-cap-name")].map((el) => el.getBoundingClientRect())
          const named = cap.left >= panel.left - 0.5 && cap.right <= panel.right + 0.5 && Math.min(...ws.map((w) => w.left)) >= panel.left + 4 && Math.max(...ws.map((w) => w.right)) <= panel.right - 4 && cc >= Math.max(b.left, panel.left) && cc <= Math.min(b.right, panel.right)
          return { dev: dev.dataset.dev, k, shown: true, inside, pointer, named, size: [Math.round(r.width), Math.round(r.height)], screen: [Math.round(s.right - s.left), Math.round(s.bottom - s.top)], shownOf: +((s.right - s.left) / (whole.right - whole.left)).toFixed(2) }
        }
        // The middle of a crossing (lib/reachLoop.ts carryAcross names it in
        // the trip's animation id, with the axis the parts line up on): the
        // window half on each screen, its two parts at the same height side
        // by side (or the same place along the edge, stacked).
        const crossing = (dev, prefix = "rs-move ") => {
          const anims = document.getAnimations().filter((a) => String(a.id).startsWith(prefix) && a.playState === "running")
          if (!anims.length) return null
          const [, mid, axis] = anims[0].id.split(" ")
          const saved = anims.map((a) => a.currentTime)
          const d = anims[0].effect.getTiming().duration
          let lo = 0, hi = d
          for (let i = 0; i < 40; i++) { const m = (lo + hi) / 2; anims[0].currentTime = m; if (anims[0].effect.getComputedTiming().progress < Number(mid)) lo = m; else hi = m }
          for (const a of anims) a.currentTime = (lo + hi) / 2
          const part = (el) => {
            const r = el.getBoundingClientRect()
            const s = (el.closest(".rs-half") ?? el.closest(".rs-screen")).getBoundingClientRect()
            const out = axis === "y" ? r.left < s.left || r.right > s.right : r.top < s.top || r.bottom > s.bottom
            const shown = r.right > s.left && r.left < s.right && r.bottom > s.top && r.top < s.bottom
            return { c: axis === "y" ? (r.top + r.bottom) / 2 : (r.left + r.right) / 2, straddles: out && shown }
          }
          const own = anims.find((a) => a.effect.target.closest(".rs-own"))
          const there = anims.find((a) => !a.effect.target.closest(".rs-own"))
          const res = own && there ? (() => { const a = part(own.effect.target), b = part(there.effect.target); return { dev, axis, off: +Math.abs(a.c - b.c).toFixed(2), straddles: a.straddles && b.straddles } })() : { dev, axis, off: Infinity, straddles: false }
          anims.forEach((a, i) => (a.currentTime = saved[i]))
          return res
        }
        // The small window fitted to a phone's screen: its box against the
        // screen (the Duo's two halves together), gaps either side even and
        // small, under the status bar and down to near the bottom.
        R.fitOf = (dev) => {
          const m = [...dev.querySelectorAll(".rs-desk-mac .rs-mini")].find((el) => getComputedStyle(el).visibility === "visible" && +getComputedStyle(el.closest(".rs-desk")).opacity === 1)
          if (!m) return { dev: dev.dataset.dev, ok: false }
          const r = m.getBoundingClientRect()
          const s = (dev.dataset.dev === "duo" ? [...dev.querySelectorAll(".rs-half")] : [m.closest(".rs-screen")]).map((el) => el.getBoundingClientRect()).reduce((a, b) => ({ left: Math.min(a.left, b.left), top: Math.min(a.top, b.top), right: Math.max(a.right, b.right), bottom: Math.max(a.bottom, b.bottom) }))
          const w = s.right - s.left, h = s.bottom - s.top
          const gl = r.left - s.left, gr = s.right - r.right, gt = r.top - s.top, gb = s.bottom - r.bottom
          const ok = gl >= 0 && gr >= 0 && Math.abs(gl - gr) <= 1.5 && Math.max(gl, gr) <= 0.1 * w && gt > 0 && gt <= 0.2 * h && gb >= 0 && gb <= 0.1 * h
          return { dev: dev.dataset.dev, rot: dev.hasAttribute("data-rot"), ok, box: [r.width, r.height].map(Math.round), screen: [w, h].map(Math.round), gaps: [gl, gr, gt, gb].map((g) => +g.toFixed(1)) }
        }
        // Every frame: is the Mac sending, and is a pointer on some screen
        // (shown, on a device that stands, some of it inside a screen that
        // shows, inside the panel)?
        const seenPtr = new WeakSet()
        const frame = () => {
          const root = document.querySelector(".reach")
          if (root) {
            const mac = document.querySelector('[data-dev="mac"]')?.dataset.at === "on"
            let vis = false
            if (mac) {
              const pan = root.getBoundingClientRect()
              for (const c of root.querySelectorAll(".rs-cursor")) {
                const cs = getComputedStyle(c)
                if (+cs.opacity <= 0.5 || cs.visibility !== "visible") continue
                const desk = c.closest(".rs-desk, .rs-own")
                if (desk && +getComputedStyle(desk).opacity <= 0.5) continue
                const d = c.closest("[data-dev]")
                if (d && d.dataset.at !== "on") continue
                const scr = (c.closest(".rs-half") ?? c.closest(".rs-screen"))?.getBoundingClientRect()
                if (!scr) continue
                const r = c.getBoundingClientRect()
                const l = Math.max(r.left, scr.left, pan.left), rt = Math.min(r.right, scr.right, pan.right), t = Math.max(r.top, scr.top, pan.top), b = Math.min(r.bottom, scr.bottom, pan.bottom)
                if (rt - l > 0.5 && b - t > 0.5) { vis = true; break }
              }
              for (const a of document.getAnimations()) {
                if (!String(a.id).startsWith("rs-ptr ") || a.playState !== "running" || seenPtr.has(a)) continue
                seenPtr.add(a)
                const c = crossing("ptr", "rs-ptr ")
                if (c) R.pcross.push(c)
              }
            }
            R.frames.push([Math.round(performance.now()), mac ? 1 : 0, vis ? 1 : 0])
          }
          requestAnimationFrame(frame)
        }
        requestAnimationFrame(frame)
        const watch = () => {
          const root = document.querySelector(".reach")
          if (!root) return
          root.scrollIntoView({ block: "center", behavior: "instant" })
          new MutationObserver((records) => {
            const now = performance.now()
            const snapped = records.some((r) => r.attributeName === "data-snap")
            for (const r of records) {
              if (r.attributeName === "data-playing" || r.attributeName === "data-snap") continue
              if (!R.first) { R.first = Math.round(now); R.firstWhat = `${r.target.dataset.dev ?? "root"} ${r.attributeName}` }
              if (r.attributeName === "data-fit" && r.target.hasAttribute("data-fit")) { const dev = r.target; setTimeout(() => R.fits.push(R.fitOf(dev)), 700) }
              if (r.attributeName === "data-rot") R.rot.push({ dev: r.target.dataset.dev, on: r.target.hasAttribute("data-rot"), t: Math.round(now) })
              if (r.attributeName === "data-has") {
                const was = (r.oldValue ?? "").split(" ").filter(Boolean)
                const is = (r.target.dataset.has ?? "").split(" ").filter(Boolean)
                for (const k of is.filter((x) => !was.includes(x))) {
                  const t = Math.round(now)
                  const dev = r.target
                  setTimeout(() => R.lands.push({ ...landed(dev, k), t }), 1000)
                }
                if (!snapped && is.join() !== was.join()) R.has.push([Math.round(now), document.querySelector('[data-dev="mac"]').dataset.at === "on" ? 1 : 0])
                if (!snapped && was.some((x) => !is.includes(x))) R.backs++
                if (!snapped && is.join() !== was.join()) { const c = crossing(r.target.dataset.dev); if (c) R.cross.push(c) }
              }
            }
          }).observe(root, { subtree: true, attributes: true, attributeOldValue: true })
        }
        if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watch)
        else watch()
      }
      const capsAt = () => Object.fromEntries([...document.querySelectorAll(".rs-cap[data-on]")].map((c) => { const r = c.getBoundingClientRect(); return [c.dataset.cap, [r.left, r.top, r.width, r.height].map((n) => Math.round(n * 10) / 10)] }))
      const loopAt = async (width) => {
        const phone = width < 600
        const ctx = await browser.newContext({ viewport: { width, height: phone ? 844 : 900 }, isMobile: phone, hasTouch: phone })
        await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
        await ctx.addInitScript(WATCH)
        const page = await ctx.newPage()
        await page.goto(url, { waitUntil: "load" })
        const tag = `reach ${width}px`
        // The beat before the turn: the Mac on an iPad (left, landscape)
        // and an iPhone (right, upright), the small window on the iPhone.
        let pre = null
        for (let t = 0; t < 70000 && !pre; t += 100) {
          await page.waitForTimeout(100)
          pre = await page.evaluate(() => {
            const d = (id) => document.querySelector(`[data-dev="${id}"]`)
            return d("ipad").dataset.link === "mac" && d("iphone").dataset.link === "mac" && /\bmini\b/.test(d("iphone").dataset.has ?? "") && !d("ipad").hasAttribute("data-rot")
          })
        }
        await page.waitForTimeout(1100)
        const before = await page.evaluate(capsAt)
        const boxBefore = await page.evaluate(() => Object.fromEntries(["ipad", "iphone"].map((id) => { const r = document.querySelector(`[data-dev="${id}"] .rs-rot`).getBoundingClientRect(); return [id, { w: r.width, h: r.height, b: r.bottom }] })))
        let turned = false
        for (let t = 0; t < 8000 && !turned; t += 100) {
          await page.waitForTimeout(100)
          turned = await page.evaluate(() => ["ipad", "iphone"].every((id) => document.querySelector(`[data-dev="${id}"]`).hasAttribute("data-rot")))
        }
        await page.waitForTimeout(1200)
        const after = await page.evaluate(capsAt)
        const res = await page.evaluate(() => {
          const box = Object.fromEntries(["ipad", "iphone"].map((id) => { const r = document.querySelector(`[data-dev="${id}"] .rs-rot`).getBoundingClientRect(); return [id, { w: r.width, h: r.height, b: r.bottom }] }))
          // The desktop on each turned screen is the one laid out for it (menu bar along the new top).
          const desks = ["ipad", "iphone"].every((id) => {
            const op = (sel) => [...document.querySelectorAll(`[data-dev="${id}"] ${sel}`)].map((el) => +getComputedStyle(el).opacity)
            return op(".rs-desk-mac.rs-r").every((o) => o === 1) && op(".rs-desk-mac:not(.rs-r)").every((o) => o === 0)
          })
          // The small window, on the iPhone on its side, still wholly on its
          // screen (fitted, it fills the screen, so where a narrow panel cuts
          // the screen it cuts the window with it).
          const mini = [...document.querySelectorAll('[data-dev="iphone"] .rs-desk.rs-r .rs-mini')].find((el) => getComputedStyle(el).visibility === "visible").getBoundingClientRect()
          const scr = document.querySelector('[data-dev="iphone"] .rs-screen').getBoundingClientRect()
          const sideways = mini.left >= scr.left - 0.5 && mini.right <= scr.right + 0.5 && mini.top >= scr.top - 0.5 && mini.bottom <= scr.bottom + 0.5
          return { box, desks, sideways, turnedFit: window.__reach.fitOf(document.querySelector('[data-dev="iphone"]')), R: window.__reach }
        })
        const R = res.R
        const moved = Object.keys(before).filter((k) => JSON.stringify(before[k]) !== JSON.stringify(after[k]))
        const ons = R.rot.filter((r) => r.on)
        const together = ons.length >= 2 && Math.abs(ons.find((r) => r.dev === "ipad")?.t - ons.find((r) => r.dev === "iphone")?.t) <= 20
        const { box } = res
        const kinds = [...new Set(R.lands.map((l) => l.dev))].sort().join(" ")
        const want = phone ? "android duo ipad iphone linuxrx" : "android duo imac ipad iphone linuxrx"
        const bad = R.lands.filter((l) => !l.shown || !l.inside || !l.pointer || !l.named || l.shownOf < 0.35)
        const gaps = R.lands.slice(1).map((l, i) => l.t - R.lands[i].t)
        check(`${tag}: the loop starts on its own and soon: first change ${R.first}ms from the navigation (${R.firstWhat}), no pointer needed`, R.first > 0 && R.first <= 2200, JSON.stringify({ first: R.first, what: R.firstWhat }))
        check(`${tag}: the pointer carries something onto every kind of receiver (${kinds}), ${R.lands.length} moves, one at a time, and ${R.backs} come home again`, kinds === want && Math.min(...gaps) >= 600 && R.backs >= 2, JSON.stringify({ lands: R.lands.map((l) => `${l.k}→${l.dev}`), gaps, backs: R.backs }))
        const askew = R.cross.filter((c) => !(c.off <= 2) || !c.straddles)
        check(`${tag}: every move is one window crossing between the screens: mid-crossing its two parts line up (same height, side by side; ${R.cross.length} crossings, most off ${Math.max(...R.cross.map((c) => c.off))}px)`, R.cross.length === R.lands.length + R.backs && askew.length === 0 && R.cross.every((c) => c.axis === "y"), JSON.stringify({ askew, n: R.cross.length, lands: R.lands.length, backs: R.backs }))
        check(`${tag}: each lands wholly on the part of its receiver's screen that shows (at least 35% of it), the pointer on it, the receiver's name inside the panel under it (also the small window on the iPhone on its side)`, R.lands.length > 0 && bad.length === 0 && res.sideways, JSON.stringify({ bad, sideways: res.sideways, sizes: R.lands.map((l) => `${l.k}→${l.dev} ${l.size} in ${l.screen}`) }))
        // The Mac's stretches: its moves in a row while it stands (frames
        // where it doesn't split them), each watched from its pointer's
        // first trip (a carry starts with one, up to 1.2s before the window
        // leaves; never before 0.7s after the Mac has risen) to its last move.
        const stretches = []
        for (const [t, mac] of R.has) {
          const cur = stretches.at(-1)
          if (!mac) { stretches.push(null); continue }
          const gap = cur && R.frames.some(([ft, m]) => ft > cur[1] && ft < t && !m)
          if (cur && !gap) cur[1] = t
          else {
            const rose = Math.max(0, ...R.frames.filter(([ft, m]) => ft < t && !m).map(([ft]) => ft))
            stretches.push([Math.max(t - 1200, rose + 700, R.frames[0][0]), t])
          }
        }
        const spans = stretches.filter(Boolean)
        const watched = spans.map(([a, b]) => R.frames.filter(([t, m]) => t >= a && t <= b && m))
        const lost = spans.map(([a, b], i) => ({ span: [a, b], frames: watched[i].length, lost: watched[i].filter(([, , v]) => !v).map(([t]) => t) })).filter((s) => s.lost.length)
        const n = watched.reduce((a, w) => a + w.length, 0)
        check(`${tag}: while the Mac sends, its pointer is on some screen at every frame from its first carry to its last (${spans.length} stretches, ${n} frames, none without it)`, spans.length >= 2 && n > 600 && lost.length === 0, JSON.stringify({ lost: lost.map((s) => ({ ...s, lost: s.lost.slice(0, 12) })), spans }))
        const pAskew = R.pcross.filter((c) => !(c.off <= 2) || !c.straddles)
        check(`${tag}: when the pointer travels across to the Mac, mid-way its two parts line up at the seam as a window's do (${R.pcross.length} trips, most off ${Math.max(0, ...R.pcross.map((c) => c.off))}px)`, R.pcross.length >= 2 && pAskew.length === 0 && R.pcross.every((c) => c.axis === "y"), JSON.stringify({ pAskew, n: R.pcross.length }))
        const fits = [...R.fits, res.turnedFit]
        const fitKinds = [...new Set(fits.map((f) => `${f.dev}${f.rot ? " turned" : ""}`))].sort().join(", ")
        check(`${tag}: the small window then fills each phone's screen (${fitKinds}): even gaps either side, each ≤ 10% of the width, under the status bar (${fits.map((f) => `${f.dev}${f.rot ? "↻" : ""} ${f.box?.join("×")} in ${f.screen?.join("×")}`).join(", ")})`, fitKinds === "android, duo, iphone, iphone turned" && fits.every((f) => f.ok), JSON.stringify(fits.filter((f) => !f.ok)))
        check(`${tag}: the iPad and the iPhone turn together (landscape → portrait, portrait → landscape), each on its line, its desktop laid out again for the new shape`, !!pre && turned && together && boxBefore.ipad.w > boxBefore.ipad.h && box.ipad.h > box.ipad.w && boxBefore.iphone.h > boxBefore.iphone.w && box.iphone.w > box.iphone.h && Math.abs(box.ipad.b - boxBefore.ipad.b) < 1 && Math.abs(box.iphone.b - boxBefore.iphone.b) < 1 && res.desks, JSON.stringify({ pre, turned, rot: R.rot, boxBefore, box, desks: res.desks }))
        check(`${tag}: through the turn every name stays where it is, and nothing in the panel shifts the whole loop (no layout shift)`, Object.keys(before).length === 3 && moved.length === 0 && JSON.stringify(Object.keys(before).sort()) === JSON.stringify(Object.keys(after).sort()) && R.shifts.length === 0, JSON.stringify({ moved, before, after, shifts: R.shifts }))
        await ctx.close()
      }
      await Promise.all([loopAt(1440), loopAt(390), loopAt(320)])
    }
    // Touch: a tap on a name goes to its card.
    {
      const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.evaluate(centreReach)
      // After the hero's arrival (the panel rises in for ~1.3s).
      await page.waitForTimeout(1800)
      // The page's own scroll-spy rewrites the address on the way down, so
      // what counts is the navigation and where the page comes to rest.
      const navs = []
      page.on("framenavigated", (f) => navs.push(new URL(f.url()).hash))
      await page.tap('.rs-cap-android')
      await page.waitForTimeout(2500)
      const r = await page.evaluate(() => { const c = document.querySelector("#dl-android").getBoundingClientRect(); return { inView: c.top >= 0 && c.top < innerHeight, top: Math.round(c.top) } })
      check("reach 390px: a tap on \"Android\" goes to its download card", navs[0] === "#dl-android" && r.inView, JSON.stringify({ navs, ...r }))
      await ctx.close()
    }
    // Sharp at 1440: every wallpaper on the stage's screens (the top layer;
    // under the iMac's, the small inlined one waits as a stand-in) has at
    // least two of its pixels per CSS pixel it's drawn at, so at 2× it's
    // never upscaled. Natural size from the image itself, drawn size from
    // the screen's box and its background-size.
    {
      const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, reducedMotion: "reduce" })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(400)
      const rows = await page.evaluate(SHARP)
      const soft = rows.filter((r) => r.bad || r.perCss < 2)
      const devs = new Set(rows.map((r) => r.el.split(" ")[0]))
      check(`reach 1440px: every wallpaper is drawn from at least 2× its pixels (${rows.length} screens on ${devs.size} devices; least ${Math.min(...rows.map((r) => r.perCss))}×)`, soft.length === 0 && ["mac", "linux", "ipad", "android", "iphone", "duo", "imac", "linuxrx"].every((d) => devs.has(d)), JSON.stringify(soft))
      await ctx.close()
    }
    // Layout: designed at 1440, 1024, 768, 390 and 320: no sideways scroll;
    // the names on one line each, ≥44px targets that don't overlap; the
    // stage inside the panel, every device on it and every word written on
    // it inside, nothing written over anything else, and the first setup
    // centred in the panel.
    for (const width of [1440, 1024, 768, 390, 320]) {
      const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, isMobile: width < 600, hasTouch: width < 600, reducedMotion: "reduce" })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(400)
      const r = await page.evaluate(() => {
        const rect = (el) => { const b = el.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: b.width, h: b.height } }
        const hit = (a, b) => a.l < b.r - 0.5 && b.l < a.r - 0.5 && a.t < b.b - 0.5 && b.t < a.b - 0.5
        const panel = rect(document.querySelector(".reach"))
        const box = rect(document.querySelector(".rs-box"))
        const links = [...document.querySelectorAll(".rs-cap[data-on]")].map((a) => ({ name: a.dataset.cap, ...rect(a), lines: Math.round(a.querySelector(".rs-cap-name").getBoundingClientRect().height / parseFloat(getComputedStyle(a.querySelector(".rs-cap-name")).lineHeight)) }))
        // The words themselves (kicker and name), without the link's padding.
        const words = [...document.querySelectorAll(".rs-cap[data-on]")].map((a) => { const k = rect(a.querySelector(".rs-kicker")), n = rect(a.querySelector(".rs-cap-name")); return { name: a.dataset.cap, l: Math.min(k.l, n.l), r: Math.max(k.r, n.r), t: k.t, b: n.b } })
        const devs = [...document.querySelectorAll('.rs-dev[data-at="on"]')].map((d) => ({ name: d.dataset.dev, ...rect(d) }))
        const clash = []
        const all = [...words, ...devs]
        all.forEach((a, i) => all.slice(i + 1).forEach((b) => { if (hit(a, b)) clash.push(`${a.name}/${b.name}`) }))
        links.forEach((a, i) => links.slice(i + 1).forEach((b) => { if (hit(a, b)) clash.push(`link ${a.name}/${b.name}`) }))
        const group = { l: Math.min(...devs.map((d) => d.l)), r: Math.max(...devs.map((d) => d.r)) }
        // A phone: one line seen closer, the receivers that don't fit cut
        // by the panel's sides (never the page); what each shows of its
        // screen, its name under that part, the sender's share and place.
        const stage = getComputedStyle(document.querySelector(".rs-box"))
        const phone = parseFloat(stage.getPropertyValue("--V")) > 0
        const seen = devs.map((d) => {
          const el = document.querySelector(`.rs-dev[data-dev="${d.name}"]`), s = el.querySelector(".rs-screen").getBoundingClientRect()
          const cap = document.querySelector(`.rs-cap[data-cap="${d.name}"]`).getBoundingClientRect(), cc = (cap.left + cap.right) / 2
          return { name: d.name, sender: !!el.closest(".rs-layer-s"), bottom: d.b, shown: +((Math.min(s.right, panel.r) - Math.max(s.left, panel.l)) / s.width).toFixed(2), under: cc >= Math.max(d.l, panel.l) && cc <= Math.min(d.r, panel.r), share: +(d.w / panel.w).toFixed(3), off: +((d.l + d.r) / 2 - (panel.l + panel.r) / 2).toFixed(1) }
        })
        const edge = (d) => d.l < panel.l + 4 || d.r > panel.r - 4 || d.t < panel.t + 4 || d.b > panel.b - 4
        return {
          overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
          panel, box, phone, W: stage.getPropertyValue("--W").trim(), seen,
          small: links.filter((l) => l.h < 44 || l.w < 44 || l.lines > 1).map((l) => `${l.name} ${Math.round(l.w)}×${Math.round(l.h)}`),
          clash,
          outside: (phone ? [...words, ...devs.map((d) => ({ ...d, l: panel.l + 5, r: panel.r - 5 }))] : all).filter(edge).map((d) => `${d.name} ${[d.l, d.r, d.t, d.b].map(Math.round)} in ${[panel.l, panel.r, panel.t, panel.b].map(Math.round)}`),
          offCentre: Math.abs((group.l + group.r) / 2 - (panel.l + panel.r) / 2),
        }
      })
      if (r.phone) {
        const sender = r.seen.find((d) => d.sender)
        const rx = r.seen.filter((d) => !d.sender)
        check(`reach ${width}px: one line as on a desktop, seen closer (no stacked layout): the sender ${Math.round(sender.share * 100)}% of the panel and centred (off ${sender.off}px), the receivers either side on the same line, cut by the panel's sides where they don't fit (each shows ${rx.map((d) => `${d.name} ${Math.round(d.shown * 100)}%`).join(", ")} of its screen); the panel ${Math.round(r.panel.h)}px tall; no sideways scroll`, r.W === "70" && r.overflow <= 0 && sender.share >= 0.5 && sender.share <= 0.6 && Math.abs(sender.off) <= 12 && r.seen.length === 3 && r.seen.every((d) => Math.abs(d.bottom - sender.bottom) <= 1) && rx.some((d) => d.off < 0) && rx.some((d) => d.off > 0) && rx.every((d) => d.shown >= 0.35), JSON.stringify(r.seen))
        check(`reach ${width}px: names on one line with ≥44px targets, each wholly inside the panel and under the part of its device that shows; nothing over anything else`, r.small.length === 0 && r.clash.length === 0 && r.outside.length === 0 && r.seen.every((d) => d.under), JSON.stringify({ small: r.small, clash: r.clash, outside: r.outside, under: r.seen.map((d) => [d.name, d.under]) }))
      } else {
        check(`reach ${width}px: fits (no sideways scroll); names on one line with ≥44px targets; the stage ${Math.round(r.box.w)}×${Math.round(r.box.h)}, its devices and its words inside the panel (${Math.round(r.panel.h)}px tall), nothing over anything else; the first setup centred (off by ${r.offCentre.toFixed(1)}px)`, r.overflow <= 0 && r.small.length === 0 && r.clash.length === 0 && r.outside.length === 0 && r.box.l >= r.panel.l - 0.5 && r.box.r <= r.panel.r + 0.5 && r.offCentre <= 4, JSON.stringify({ small: r.small, clash: r.clash, outside: r.outside, overflow: r.overflow }))
      }
      await ctx.close()
    }
  }

  // "How it works": plays with motion, a finished still frame without, no
  // layout shift, at 390 and 1440.
  const howState = () => {
    const how = document.querySelector("#how")
    const dot = document.querySelector(".hw-stage-connect .hw-state .hw-dot")
    const op = (sel) => Number(getComputedStyle(document.querySelector(sel)).opacity)
    const tr = (sel) => getComputedStyle(document.querySelector(sel)).translate
    return {
      phases: [...document.querySelectorAll(".hw-stage")].map((el) => el.dataset.phase).join(","),
      dot: getComputedStyle(dot).backgroundColor,
      // Green means the iPad shows the Mac's desktop, never "waiting"; the
      // window has arrived on the iPad (the Mac's copy past its screen's
      // edge) and the cursor has gone.
      consistent: op(".hw-stage-connect .hw-connected") === 1 && op(".hw-stage-connect .hw-desktop") === 1 && op(".hw-stage-connect .hw-ready") === 0 && /^0px( 0px)?$|^none$/.test(tr(".hw-stage-connect .hw-drag-ipad")) && tr(".hw-stage-connect .hw-drag-mac") === "112px 2px" && [...document.querySelectorAll(".hw-stage-connect .hw-cursor")].every((c) => Number(getComputedStyle(c).opacity) === 0),
      moving: document.getAnimations().filter((a) => a.playState === "running" && how.contains(a.effect?.target)).length,
    }
  }
  // Opened on #how, or reloaded there: a card never goes from its finished
  // frame back to the start while it's on screen (a snap back). Cards
  // already on screen keep the finished frame (a tap plays them); cards the
  // page only scrolls to afterwards (the browser takes a #link after the app
  // has started) start off screen and play once seen.
  for (const width of [390, 1440]) {
    for (const how of ["hash", "reload"]) {
      const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, isMobile: width < 600, hasTouch: width < 600 })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.addInitScript(() => {
        window.__snaps = []
        window.__changes = 0
        new MutationObserver((list) => {
          for (const m of list) {
            if (m.attributeName !== "data-phase") continue
            window.__changes++
            const b = m.target.getBoundingClientRect()
            if (m.oldValue === "done" && m.target.dataset.phase === "start" && b.bottom > 0 && b.top < innerHeight) window.__snaps.push(m.target.className.match(/hw-stage-(\w+)/)?.[1])
          }
        }).observe(document, { subtree: true, attributes: true, attributeOldValue: true, attributeFilter: ["data-phase"] })
      })
      if (how === "hash") await page.goto(url + "#how", { waitUntil: "load" })
      else {
        await page.goto(url, { waitUntil: "load" })
        await page.evaluate(() => scrollTo({ top: document.querySelector("#how").getBoundingClientRect().top + scrollY, behavior: "instant" }))
        await page.waitForTimeout(400)
        await page.reload({ waitUntil: "load" })
      }
      await page.waitForTimeout(3800)
      const r = await page.evaluate(() => ({
        snaps: window.__snaps,
        end: [...document.querySelectorAll(".hw-stage")].filter((st) => { const b = st.getBoundingClientRect(); return b.bottom > 0 && b.top < innerHeight }).map((st) => `${st.className.match(/hw-stage-(\w+)/)[1]}:${st.dataset.phase}`),
      }))
      check(`"How it works" ${width}px ${how === "hash" ? "opened on #how" : "reloaded on How"}: no card snaps back on screen (${r.end.join(", ")})`, r.snaps.length === 0 && r.end.length > 0, r.snaps.join(", "))
      await ctx.close()
    }
  }
  // Step 3's drag, as painted: every compositor frame of a replay, read back
  // from a screencast. In the strip between the two screens (the bezels and
  // the gap, across the window's height) there's never window-white: each
  // copy is cut by its own screen while it moves, not only once it rests.
  for (const width of [320, 390, 1440]) {
    const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, deviceScaleFactor: 2, isMobile: width < 600, hasTouch: width < 600 })
    await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
    const page = await ctx.newPage()
    await page.goto(url, { waitUntil: "load" })
    await page.evaluate(() => {
      const el = document.querySelector(".hw-stage-connect")
      scrollTo({ top: el.getBoundingClientRect().top + scrollY - 160, behavior: "instant" })
    })
    await page.waitForTimeout(4000)
    const strip = await page.evaluate(() => {
      const s = document.querySelector(".hw-stage-connect")
      const m = s.querySelector(".hw-screen").getBoundingClientRect(), i = s.querySelector(".hw-ipad-screen").getBoundingClientRect()
      const d = s.querySelector(".hw-drag-ipad .hw-doc").getBoundingClientRect()
      return { x0: m.right + 0.6, x1: i.left - 0.6, y0: d.top + 3, y1: d.bottom - 3, vw: innerWidth }
    })
    const shots = []
    const cdp = await ctx.newCDPSession(page)
    cdp.on("Page.screencastFrame", (f) => {
      shots.push(f.data)
      cdp.send("Page.screencastFrameAck", { sessionId: f.sessionId }).catch(() => {})
    })
    await cdp.send("Page.startScreencast", { format: "png", everyNthFrame: 1 })
    await page.waitForTimeout(200)
    await page.evaluate(() => document.querySelector(".hw-stage-connect").click())
    await page.waitForTimeout(3300)
    await cdp.send("Page.stopScreencast")
    const white = await page.evaluate(async ({ shots, g }) => {
      const out = []
      for (const b64 of shots) {
        const img = new Image()
        img.src = `data:image/png;base64,${b64}`
        await img.decode()
        const k = img.width / g.vw
        const c = new OffscreenCanvas(img.width, img.height).getContext("2d")
        c.drawImage(img, 0, 0)
        const x0 = Math.ceil(g.x0 * k), y0 = Math.ceil(g.y0 * k)
        const d = c.getImageData(x0, y0, Math.max(1, Math.floor(g.x1 * k) - x0), Math.max(1, Math.floor(g.y1 * k) - y0)).data
        let n = 0
        for (let p = 0; p < d.length; p += 4) if (d[p] > 250 && d[p + 1] > 250 && d[p + 2] > 250) n++
        out.push(n / (d.length / 4))
      }
      return out
    }, { shots, g: strip })
    const bad = white.filter((v) => v > 0.02).length
    check(`"How it works" ${width}px: step 3's window never paints over the bezels or the gap (${white.length} frames of the drag)`, white.length > 60 && bad === 0, `${bad} frames, up to ${Math.round(Math.max(0, ...white) * 100)}% white`)
    await ctx.close()
  }
  for (const width of [390, 1440]) {
    for (const reducedMotion of ["no-preference", "reduce"]) {
      for (const scheme of ["light"]) {
        const ctx = await browser.newContext({ viewport: { width, height: width < 600 ? 844 : 900 }, reducedMotion, colorScheme: scheme, isMobile: width < 600, hasTouch: width < 600 })
        await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
        const page = await ctx.newPage()
        const errors = []
        page.on("pageerror", (e) => errors.push(e.message))
        await page.addInitScript(() => {
          window.__cls = 0
          new PerformanceObserver((list) => {
            for (const e of list.getEntries()) if (!e.hadRecentInput) window.__cls += e.value
          }).observe({ type: "layout-shift", buffered: true })
        })
        await page.goto(url, { waitUntil: "load" })
        await page.waitForTimeout(600)
        await page.evaluate(() => {
          const el = document.querySelector(".hw-stage-connect")
          scrollTo({ top: el.getBoundingClientRect().top + scrollY - 200, behavior: "instant" })
        })
        const tag = `"How it works" ${width}px ${scheme}${reducedMotion === "reduce" ? " reduced motion" : ""}`
        const green = "rgb(52, 199, 89)"
        if (reducedMotion === "reduce") {
          await page.waitForTimeout(800)
          const a = await page.evaluate(howState)
          await page.waitForTimeout(1500)
          const b = await page.evaluate(howState)
          check(`${tag}: a finished frame that holds still, connected and extended`, a.phases === "done,done,done" && a.consistent && JSON.stringify(a) === JSON.stringify(b) && a.moving === 0, JSON.stringify(b))
          check(`${tag}: the connected dot is the apps' green (${green})`, b.dot === green, b.dot)
        } else {
          await page.waitForTimeout(250)
          const playing = await page.evaluate(howState)
          // Mid-drag: the one window crosses. Both copies sit at the same
          // spot, each cut by its own screen, the cursor on the title bar.
          await page.waitForFunction(() => {
            const x = parseFloat(getComputedStyle(document.querySelector(".hw-stage-connect .hw-drag-mac")).translate)
            return x > 40 && x < 75
          }, null, { timeout: 4000, polling: "raf" }).catch(() => {})
          const cross = await page.evaluate(() => {
            const r = (sel) => document.querySelector(`.hw-stage-connect ${sel}`).getBoundingClientRect()
            const mac = r(".hw-drag-mac .hw-doc"), ipad = r(".hw-drag-ipad .hw-doc"), macScreen = r(".hw-screen"), ipadScreen = r(".hw-ipad-screen")
            const cursors = [...document.querySelectorAll(".hw-stage-connect .hw-cursor")].map((c) => Number(getComputedStyle(c).opacity))
            // What's actually drawn: in the strip between the two screens
            // (the bezels, the gap) there's no window, only the frames.
            const y = (mac.top + mac.bottom) / 2
            const inGap = [macScreen.right + 1, (macScreen.right + ipadScreen.left) / 2, ipadScreen.left - 1].map((x) => document.elementFromPoint(x, y))
            return {
              aligned: Math.abs(mac.left - ipad.left) < 0.5 && Math.abs(mac.top - ipad.top) < 0.5,
              clipped: inGap.every((el) => el && !el.closest(".hw-drag")),
              split: mac.left < macScreen.right && mac.right > macScreen.right && ipad.right > ipadScreen.left && ipad.left < ipadScreen.left,
              cursor: cursors.every((o) => o === 1),
              at: Math.round(mac.left - macScreen.left),
            }
          })
          check(`${tag}: step 3's window crosses as one, split between the two screens (none of it over the bezels), the cursor holding it`, cross.aligned && cross.split && cross.clipped && cross.cursor, JSON.stringify(cross))
          await page.waitForTimeout(3500)
          const after = await page.evaluate(howState)
          check(`${tag}: step 3 plays when it's in view, goes green with the desktop on the iPad, and comes to rest`, playing.phases.split(",")[2] === "play" && after.dot === green && after.consistent && after.moving === 0, `${playing.phases} → ${after.dot}`)
          await page.evaluate(async () => {
            for (let y = 0; y < document.documentElement.scrollHeight; y += innerHeight * 0.7) {
              scrollTo({ top: y, behavior: "instant" })
              await new Promise((r) => setTimeout(r, 40))
            }
          })
          await page.waitForTimeout(300)
          const r = await page.evaluate(() => ({ cls: window.__cls, overflow: document.documentElement.scrollWidth - innerWidth }))
          check(`${tag}: no layout shift (CLS ${r.cls.toFixed(3)}) and nothing sticks out`, r.cls < 0.02 && r.overflow <= 0, `${r.overflow}px`)
          // The frames: the MacBooks' decks rest on the card's bottom edge, the
          // step-2 iPad runs off it; steps 1 and 2 start on one line; the
          // iPads have an iPad Air's 2360×1640 screen; nothing pokes out.
          const frames = await page.evaluate(() => {
            const r = (el) => el.getBoundingClientRect()
            return [...document.querySelectorAll(".hw-stage")].map((st) => {
              const card = r(st)
              const lead = st.querySelector(".hw-lid, .hw-ipad")
              const els = [...st.querySelectorAll(".hw-lid, .hw-deck, .hw-ipad")]
              return {
                clipped: getComputedStyle(st).overflow === "hidden",
                top: Math.round(r(lead).top - card.top),
                decks: [...st.querySelectorAll(".hw-deck")].map((el) => Math.round(card.bottom - r(el).bottom)),
                ipadsOff: [...st.querySelectorAll(".hw-ipad")].filter((el) => r(el).bottom > card.bottom + 2).length,
                sides: els.every((el) => r(el).left >= card.left && r(el).right <= card.right),
                screens: [...st.querySelectorAll(".hw-ipad-screen")].map((el) => +(r(el).width / r(el).height).toFixed(3)),
              }
            })
          })
          check(`${tag}: steps 1 and 2 start on one line`, Math.abs(frames[0].top - frames[1].top) <= 1, frames.map((f) => f.top).join(", "))
          check(`${tag}: the MacBooks rest on the card's bottom edge (steps 1 and 3)`, [frames[0], frames[2]].every((f) => f.decks.length === 1 && Math.abs(f.decks[0]) <= 1), frames.map((f) => f.decks.join("/")).join(" | "))
          check(`${tag}: step 2's iPad runs off the card, which crops it`, frames[1].clipped && frames[1].ipadsOff === 1)
          check(`${tag}: nothing pokes out at the sides`, frames.every((f) => f.sides))
          check(`${tag}: the iPads' screens are an iPad Air's (2360×1640)`, frames.flatMap((f) => f.screens).length === 2 && frames.flatMap((f) => f.screens).every((x) => Math.abs(x - 2360 / 1640) < 0.03), frames.flatMap((f) => f.screens).join(", "))
        }
        check(`${tag}: no script errors`, errors.length === 0, errors.join(" | "))
        await ctx.close()
      }
    }
  }
  // ---------- First paint: nothing shows and then hides ----------
  // The app's module is held back ~2s, so what's on screen is the true
  // first paint, before React. Then it's let through and the page settles.
  // Everything painted on screen at first paint must still be painted
  // after (not hidden, not removed and redrawn) and look the same (colour,
  // type), the boxes must not move (CLS), and hydration must take the
  // markup as is (no React errors). Arriving later is fine only as an
  // entrance that never showed the thing first. Desktop and phones, at the
  // top, after a reload mid-page and on a #link, with and without reduced
  // motion, plus two CPU-throttled runs; then the docs and privacy.
  {
    const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1"
    const ANDROID = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"
    const LINUX = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    const HOLD = 2000
    // What's painted, per element: on screen, a size, visible, and not faded
    // out by itself or an ancestor. Text snippets name them in a failure.
    const snapshot = (first) => {
      const painted = (el) => {
        if (!el.isConnected) return { on: false, why: "removed" }
        const r = el.getBoundingClientRect()
        if (r.width < 1 || r.height < 1) return { on: false, why: "no size" }
        const c = getComputedStyle(el)
        if (c.visibility !== "visible") return { on: false, why: `visibility ${c.visibility}` }
        let o = 1
        for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
          const s = getComputedStyle(e)
          if (s.display === "none") return { on: false, why: "display none" }
          o *= Number(s.opacity)
        }
        return o > 0.05 ? { on: true, r } : { on: false, why: `opacity ${o.toFixed(2)}` }
      }
      const look = (el) => { const c = getComputedStyle(el); return [c.color, c.backgroundColor, c.fontFamily, c.fontSize, c.fontWeight, c.letterSpacing].join(" | ") }
      const name = (el) => `${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? "." + el.className.trim().split(/\s+/).slice(0, 2).join(".") : ""} "${(el.textContent || el.getAttribute("alt") || "").trim().slice(0, 30)}"`
      // Things that change on purpose after the first paint: the rotating
      // word (it rotates), the How it works cards (they play), the toast.
      const moving = ".rotator-pill, .hw-stage, .support-toast"
      const root = document.documentElement
      const bar = ["data-cta-here", "data-nav-logo", "data-scrolled"].map((a) => root.hasAttribute(a) ? a : "").join(" ").trim()
      if (first) {
        const vh = innerHeight, vw = innerWidth
        const els = [...document.querySelectorAll("body *")].filter((el) => !el.closest(moving) && !["SCRIPT", "STYLE", "NOSCRIPT", "BR"].includes(el.tagName))
        const shown = []
        // What's moving on each at that moment (transitions, animations,
        // with their keyframes), and the page's state: if one restyles, the
        // failure says why.
        const motion = (el) => el.getAnimations().map((a) => `${a.constructor.name} ${a.transitionProperty ?? a.animationName ?? a.id} @${Math.round(a.currentTime)}ms ${JSON.stringify(a.effect.getKeyframes().map(({ offset, computedOffset, easing, composite, ...k }) => k))}`).join("; ")
        const state = (el) => ["hover", "active", "focus"].filter((s) => el.matches(`:${s}`)).join(",")
        for (const el of els) {
          const p = painted(el)
          if (p.on && p.r.bottom > 0 && p.r.top < vh && p.r.right > 0 && p.r.left < vw) shown.push({ el, look: look(el), name: name(el), motion: motion(el), state: state(el) })
        }
        window.__fpHtml = [...root.attributes].filter((a) => a.name.startsWith("data-")).map((a) => a.name).join(" ")
        window.__fp = { shown, y: scrollY, bar }
        return { count: shown.length, y: scrollY, bar }
      }
      const fp = window.__fp
      const hidden = [], restyled = []
      for (const s of fp.shown) {
        const p = painted(s.el)
        if (!p.on) hidden.push(`${s.name}: ${p.why}`)
        else if (look(s.el) !== s.look && !s.el.closest(".bar") ) restyled.push(`${s.name}: ${s.look} → ${look(s.el)} [first paint: ${s.motion || "nothing moving"}${s.state ? `, :${s.state}` : ""}; html ${window.__fpHtml} → ${[...root.attributes].filter((a) => a.name.startsWith("data-")).map((a) => a.name).join(" ")}]`)
      }
      return { count: fp.shown.length, hidden, restyled, y: scrollY, firstY: fp.y, bar, firstBar: fp.bar }
    }
    const firstPaint = async ({ path = "", width, where = "top", reducedMotion = "no-preference", throttle = 0, app = true }) => {
      const height = width < 600 ? (width < 360 ? 640 : 844) : 900
      const userAgent = width < 360 ? ANDROID : width < 600 ? IPHONE : undefined
      const ctx = await browser.newContext({ viewport: { width, height }, isMobile: width < 600, hasTouch: width < 600, reducedMotion, ...(userAgent ? { userAgent } : {}) })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      let hold = false
      await ctx.route(/\/assets\/index-[\w-]+\.js$/, async (route) => {
        if (hold) await new Promise((r) => setTimeout(r, HOLD))
        route.continue()
      })
      const page = await ctx.newPage()
      const errors = []
      page.on("pageerror", (e) => errors.push(e.message))
      page.on("console", (m) => { if (m.type() === "error" && /hydrat|#41[89]|#42[35]/i.test(m.text())) errors.push(m.text()) })
      await page.addInitScript(() => {
        window.__cls = 0
        new PerformanceObserver((list) => {
          for (const e of list.getEntries()) if (!e.hadRecentInput) window.__cls += e.value
        }).observe({ type: "layout-shift", buffered: true })
      })
      if (throttle) {
        const cdp = await ctx.newCDPSession(page)
        await cdp.send("Emulation.setCPUThrottlingRate", { rate: throttle })
      }
      if (where === "mid") {
        // Scrolled to the wall, then reloaded: the browser restores the spot.
        await page.goto(url + path, { waitUntil: "load" })
        await page.waitForTimeout(400)
        await page.evaluate(() => {
          const wall = document.querySelector("#wall-of-love")
          scrollTo({ top: wall.getBoundingClientRect().top + scrollY - 120, behavior: "instant" })
        })
        await page.waitForTimeout(400)
        hold = app
        await page.reload({ waitUntil: "commit" })
      } else {
        hold = app
        await page.goto(url + path + (where === "hash" ? "#download" : ""), { waitUntil: "commit" })
      }
      // The first paint: parsed, the module still held (or no app at all).
      await page.waitForFunction(() => document.readyState !== "loading" && document.querySelector("footer"))
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
      const first = await page.evaluate(snapshot, true)
      const appEarly = await page.evaluate(() => document.documentElement.hasAttribute("data-app"))
      await page.waitForLoadState("load")
      await page.waitForTimeout(throttle ? 3000 : 1500)
      const after = await page.evaluate(snapshot, false)
      const cls = await page.evaluate(() => window.__cls)
      await ctx.close()
      return { first, after, cls, errors, appEarly }
    }
    const report = (tag, r, app = true) => {
      check(`${tag}: ${app ? "the app was held, so this is the page before React" : "first paint captured"} (${r.first.count} things on screen)`, (!app || !r.appEarly) && r.first.count > 5, `${r.first.count}`)
      check(`${tag}: nothing on screen at first paint hides after`, r.after.hidden.length === 0, r.after.hidden.slice(0, 4).join(" | ").slice(0, 400))
      check(`${tag}: nothing restyles (colour, type)`, r.after.restyled.length === 0, r.after.restyled.slice(0, 3).join(" | ").slice(0, 1200))
      check(`${tag}: no layout shift (CLS ${r.cls.toFixed(4)})`, r.cls < 0.005)
      if (app) check(`${tag}: hydration takes the markup as is (no React errors)`, r.errors.length === 0, r.errors.join(" | ").slice(0, 300))
      // Same spot, same bar: its Download, icon and material were right in
      // the first frame.
      if (app && r.after.y === r.after.firstY) check(`${tag}: the bar was already right at first paint (${r.after.firstBar || "top"})`, r.after.bar === r.after.firstBar, `${r.after.firstBar} → ${r.after.bar}`)
    }
    const runs = []
    for (const width of [1440, 390, 320]) {
      for (const where of ["top", "mid", "hash"]) {
        for (const reducedMotion of width === 320 ? ["no-preference"] : ["no-preference", "reduce"]) runs.push({ width, where, reducedMotion })
      }
    }
    runs.push({ width: 390, where: "top", throttle: 6 }, { width: 1440, where: "mid", throttle: 6 })
    for (const run of runs) {
      const r = await firstPaint(run)
      report(`first paint ${run.width}px ${run.where}${run.reducedMotion === "reduce" ? " reduced motion" : ""}${run.throttle ? ` CPU ÷${run.throttle}` : ""}`, r)
    }
    // Visitors far from where the page was built: the prerender holds no
    // time-zone, locale or platform text of its own, so hydration takes the
    // markup as is wherever the visitor is (a tweet's local time once made
    // React throw the whole page away outside the build's time zone).
    for (const [timezoneId, locale, userAgent] of [["Pacific/Auckland", "en-NZ"], ["America/Los_Angeles", "en-US"], ["Asia/Kolkata", "hi-IN", LINUX]]) {
      const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, timezoneId, locale, reducedMotion: "reduce", ...(userAgent ? { userAgent } : {}) })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      const errors = []
      page.on("pageerror", (e) => errors.push(e.message))
      page.on("console", (m) => { if (m.type() === "error" && /hydrat|#41[89]|#42[35]/i.test(m.text())) errors.push(m.text()) })
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(800)
      check(`hydration in ${timezoneId} (${locale}${userAgent ? ", Linux" : ""}) takes the markup as is`, errors.length === 0, errors.join(" | ").slice(0, 300))
      await ctx.close()
    }
    // The stylesheet arriving late, after the browser has styled the hero's
    // Download once without it (as it may while parsing): no transition
    // starts, the first paint has its final look, and the page goes on
    // transitioning normally after (data-settling lifted).
    for (const width of [390, 1440]) {
      const ctx = await browser.newContext({ viewport: { width, height: 844 }, isMobile: width < 600, hasTouch: width < 600, reducedMotion: "reduce" })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      await ctx.route(/\/assets\/index-[\w-]+\.css$/, async (route) => { await new Promise((r) => setTimeout(r, 400)); route.continue() })
      const page = await ctx.newPage()
      await page.addInitScript(() => {
        new MutationObserver((ms, o) => { const b = document.querySelector(".hero a.button.big.primary"); if (b) { window.__early = getComputedStyle(b).backgroundColor; o.disconnect() } }).observe(document, { childList: true, subtree: true })
      })
      await page.goto(url, { waitUntil: "commit" })
      await page.waitForFunction(() => document.readyState !== "loading" && document.querySelector("footer"))
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
      const first = await page.evaluate(() => { const b = document.querySelector(".hero a.button.big.primary"); return { early: window.__early, bg: getComputedStyle(b).backgroundColor, moving: b.getAnimations().map((a) => a.transitionProperty ?? a.animationName) } })
      await page.waitForLoadState("load")
      await page.waitForTimeout(800)
      const after = await page.evaluate(() => { const b = document.querySelector(".hero a.button.big.primary"); return { bg: getComputedStyle(b).backgroundColor, settling: document.documentElement.hasAttribute("data-settling"), transition: getComputedStyle(b).transitionProperty } })
      check(`first paint ${width}px, the stylesheet late and the Download styled before it: no fade, already its final look, and transitions back after`, first.early === "rgba(0, 0, 0, 0)" && first.moving.length === 0 && first.bg === after.bg && after.bg === "rgb(29, 29, 31)" && !after.settling && /background-color/.test(after.transition), JSON.stringify({ first, after }))
      await ctx.close()
    }
    // The store QR codes on the Download cards: big enough to scan from a
    // laptop screen, decoding to the badge's own link, sharp (every module a
    // whole number of device pixels, no grey edge), a quiet zone of 4+
    // modules, and the cards still in order around them. From 1024px the
    // code spans the words and the badge; below, the badge goes under it.
    for (const [width, dpr] of [[820, 2], [1023, 2], [1024, 2], [1440, 2], [1440, 1]]) {
      const ctx = await browser.newContext({ viewport: { width, height: 900 }, deviceScaleFactor: dpr, reducedMotion: "reduce" })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.addInitScript(() => { window.__cls = 0; new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__cls += e.value }).observe({ type: "layout-shift", buffered: true }) })
      await page.goto(url + "#dl-ios", { waitUntil: "load" })
      await page.waitForTimeout(400)
      const geo = await page.evaluate(async () => {
        const R = (el) => el.getBoundingClientRect()
        const inside = (a, b) => a.left >= b.left - 0.5 && a.right <= b.right + 0.5 && a.top >= b.top - 0.5 && a.bottom <= b.bottom + 0.5
        const meet = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
        // Decoded where the browser can (BarcodeDetector: macOS, not desktop
        // Linux); elsewhere the drawn code must be the store's reference code
        // (public/*-qr.svg, which decodes to the link) module for module.
        const det = "BarcodeDetector" in window ? new BarcodeDetector({ formats: ["qr_code"] }) : null
        const grid = async (src, total, margin) => {
          const im = new Image(); im.src = src; await im.decode()
          const S = 12, c = document.createElement("canvas"); c.width = c.height = total * S; const x = c.getContext("2d"); x.fillStyle = "#fff"; x.fillRect(0, 0, c.width, c.height); x.drawImage(im, 0, 0, c.width, c.height)
          const d = x.getImageData(0, 0, c.width, c.height).data, n = total - 2 * margin; let g = ""
          for (let r = 0; r < n; r++) for (let k = 0; k < n; k++) g += d[(((r + margin) * S + S / 2) * c.width + (k + margin) * S + S / 2) * 4] < 128 ? "1" : "0"
          return g
        }
        const REF = { "dl-ios": ["app-store-qr.svg", 37, 4], "dl-android": ["android-play-qr.svg", 47, 5] }
        const out = {}
        for (const id of ["dl-ios", "dl-android"]) {
          const c = document.getElementById(id), qr = c.querySelector(".qr"), svg = qr.querySelector("svg"), text = c.querySelector(".card-head > div"), badge = c.querySelector(".store-badge"), alt = c.querySelector(".card-alt"), note = c.querySelector(".note")
          const cs = getComputedStyle(c), cr = R(c), inner = { left: cr.left + parseFloat(cs.paddingLeft), right: cr.right - parseFloat(cs.paddingRight), top: cr.top + parseFloat(cs.paddingTop), bottom: cr.bottom - parseFloat(cs.paddingBottom) }
          const n = svg.viewBox.baseVal.width, q = R(qr), i = R(svg), m = i.width / n, b = R(badge), inset = badge.classList.contains("google") ? (b.height * 42) / 250 : 0
          const vis = { left: b.left + inset, right: b.right - inset, top: b.top + inset, bottom: b.bottom - inset }
          const altBoxes = alt ? [...alt.children].map((el) => {
            const r = R(el), pad = el.classList.contains("obtainium") ? (r.height * 41) / 250 : 0
            return { left: r.left + pad, right: r.right - pad, top: r.top + pad, bottom: r.bottom - pad }
          }) : []
          const img = new Image(); img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(new XMLSerializer().serializeToString(svg)); await img.decode()
          const cv = document.createElement("canvas"); cv.width = cv.height = 480; const x = cv.getContext("2d"); x.fillStyle = "#fff"; x.fillRect(0, 0, 480, 480); x.drawImage(img, 60, 60, 360, 360)
          const [refFile, refTotal, refMargin] = REF[id]
          const same = (await grid(img.src, n, 0)) === (await grid(`/${refFile}`, refTotal, refMargin))
          const decoded = det ? (await det.detect(cv))[0]?.rawValue ?? null : same ? `(no BarcodeDetector; module for module ${refFile})` : null
          const altOk = altBoxes.every((ab, idx) => inside(ab, inner) && !meet(q, ab) && !meet(vis, ab) && !meet(R(note), ab) && altBoxes.slice(idx + 1).every((ab2) => !meet(ab, ab2)))
          out[id] = { n, code: +i.width.toFixed(2), m: +m.toFixed(3), quiet: +(Math.min(i.left - q.left, q.right - i.right, i.top - q.top, q.bottom - i.bottom) / m).toFixed(2), decoded, same, viaDetector: !!det, href: badge.href, fits: inside(q, inner) && inside(R(text), inner) && inside(vis, inner) && inside(R(note), inner) && altOk, clear: !meet(q, R(text)) && !meet(q, vis) && !meet(q, R(note)) && altOk, top: +cr.top.toFixed(1), height: +cr.height.toFixed(1), grid: cs.display === "grid", badgeBeside: vis.top < q.bottom && vis.left < q.left, badgeUnder: vis.top >= q.bottom, box: [i.x, i.y, i.width, i.height] }
        }
        return { cards: out, cls: +window.__cls.toFixed(4) }
      })
      // The pixels as drawn: every dark run a whole number of modules, no grey.
      for (const id of ["dl-ios", "dl-android"]) {
        const [bx, by, bw, bh] = geo.cards[id].box
        const png = await page.screenshot({ clip: { x: Math.floor(bx) - 3, y: Math.floor(by) - 3, width: Math.ceil(bw) + 7, height: Math.ceil(bh) + 7 } })
        geo.cards[id].px = await page.evaluate(async ({ b64, m }) => {
          const bmp = await createImageBitmap(await (await fetch("data:image/png;base64," + b64)).blob())
          const c = new OffscreenCanvas(bmp.width, bmp.height), x = c.getContext("2d"); x.drawImage(bmp, 0, 0)
          const d = x.getImageData(0, 0, bmp.width, bmp.height).data, W = bmp.width, H = bmp.height
          let grey = 0, runs = 0, off = 0
          for (let p = 0; p < W * H; p++) if (d[p * 4] > 40 && d[p * 4] < 215) grey++
          for (const across of [true, false]) for (let a = 0; a < (across ? H : W); a++) { let run = 0; for (let b = 0; b <= (across ? W : H); b++) { const dark = b < (across ? W : H) && d[((across ? a : b) * W + (across ? b : a)) * 4] < 128; if (dark) run++; else if (run) { runs++; if (run % m) off++; run = 0 } } }
          return { devModule: m, grey, runs, off }
        }, { b64: png.toString("base64"), m: geo.cards[id].m * dpr })
      }
      const [ios, android] = [geo.cards["dl-ios"], geo.cards["dl-android"]]
      const both = [ios, android]
      const want = dpr >= 2 ? { "dl-ios": 4.5, "dl-android": 3.5 } : { "dl-ios": 4, "dl-android": 3 }
      check(`QR ${width}px @${dpr}x: each decodes to its badge's link (App Store, Google Play), and is the store's reference code module for module${both[0].viaDetector ? "" : " (no BarcodeDetector here: the module match only)"}`, both.every((c) => c.same && (!c.viaDetector || c.decoded === c.href)), JSON.stringify(both.map((c) => [c.decoded, c.href, c.same])))
      check(`QR ${width}px @${dpr}x: big enough to scan from a laptop (${dpr >= 2 ? "128–144px" : "a whole px per module, 110px+"}), a whole number of device pixels per module, a quiet zone of 4+ modules`, ios.m === want["dl-ios"] && android.m === want["dl-android"] && both.every((c) => (dpr >= 2 ? c.code >= 128 && c.code <= 144 : c.code >= 110) && Number.isInteger(c.m * dpr) && c.quiet >= 4), JSON.stringify(both.map(({ n, code, m, quiet }) => ({ n, code, m, quiet }))))
      check(`QR ${width}px @${dpr}x: sharp as drawn: no grey pixel, every dark run a whole number of modules`, both.every((c) => c.px.grey === 0 && c.px.off === 0 && c.px.runs > 500), JSON.stringify(both.map((c) => c.px)))
      check(`QR ${width}px @${dpr}x: the code, the words, the badge and the note all inside the card, none over another; the two cards level and the same height; no layout shift`, both.every((c) => c.fits && c.clear) && Math.abs(ios.top - android.top) <= 1 && Math.abs(ios.height - android.height) <= 1 && geo.cls === 0, JSON.stringify({ cls: geo.cls, cards: both.map(({ fits, clear, top, height }) => ({ fits, clear, top, height })) }))
      check(`QR ${width}px @${dpr}x: ${width >= 1024 ? "the code spans the words and the badge (the badge beside it, not pushed below)" : "the badge under the code, the words beside it"}`, both.every((c) => (width >= 1024 ? c.grid && c.badgeBeside : !c.grid && c.badgeUnder)), JSON.stringify(both.map(({ grid, badgeBeside, badgeUnder }) => ({ grid, badgeBeside, badgeUnder }))))
      await ctx.close()
    }
    for (const [name, opts] of [["390px phone", { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true }], ["1024px touch tablet", { viewport: { width: 1024, height: 1366 }, isMobile: true, hasTouch: true }], ["819px window", { viewport: { width: 819, height: 900 } }]]) {
      const ctx = await browser.newContext({ ...opts, reducedMotion: "reduce" })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      const page = await ctx.newPage()
      await page.goto(url + "#dl-ios", { waitUntil: "load" })
      const shown = await page.evaluate(() => [...document.querySelectorAll(".qr")].map((q) => getComputedStyle(q).display))
      check(`QR codes hidden on a ${name} (no phone to point at it)`, shown.length === 2 && shown.every((d) => d === "none"), JSON.stringify(shown))
      await ctx.close()
    }
    // The demo videos (components/Demos.tsx): nothing from YouTube or Google
    // on load or with the section on screen; a plain click swaps the poster,
    // in place, for the nocookie player (autoplay, the focus moved to it, no
    // layout shift); starting another returns the first to its poster; a
    // modifier click is left to the browser (it opens YouTube).
    const VIDEO_HOSTS = /youtube\.com|youtube-nocookie\.com|ytimg\.com|googlevideo\.com|google\.com|gstatic\.com|doubleclick\.net/
    for (const [width, phone] of [[1440, false], [390, true]]) {
      const ctx = await browser.newContext({ viewport: { width, height: phone ? 844 : 900 }, isMobile: phone, hasTouch: phone, deviceScaleFactor: 2 })
      await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
      await ctx.route(/youtube-nocookie\.com\/embed\//, (route) => route.fulfill({ contentType: "text/html", body: "<!doctype html><title>player</title>" }))
      const page = await ctx.newPage()
      const asked = []
      page.on("request", (r) => { if (VIDEO_HOSTS.test(new URL(r.url()).hostname)) asked.push(r.url()) })
      await page.addInitScript(() => { window.__cls = 0; new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__cls += e.value }).observe({ type: "layout-shift", buffered: true }) })
      await page.goto(url, { waitUntil: "load" })
      await page.waitForTimeout(400)
      const onLoad = asked.length
      for (const sel of ["#demo .demo-featured", "#demo .demos:not(.demos-community) .demo:last-child", "#demo .demos-community .demo:first-child", "#demo .demos-community .demo:last-child"]) {
        await page.evaluate((q) => document.querySelector(q).scrollIntoView({ block: "center", behavior: "instant" }), sel)
        await page.waitForTimeout(900)
      }
      const posters = await page.evaluate(() => [...document.querySelectorAll("#demo img")].map((i) => ({ src: i.currentSrc.split("/").slice(-2).join("/"), done: i.complete && i.naturalWidth > 0, w: Math.round(i.getBoundingClientRect().width) })))
      check(`demo ${width}px: nothing from YouTube or Google on load or with the section on screen (${asked.length} requests); all six posters our own, loaded`, asked.length === 0 && posters.length === 6 && posters.every((p) => p.done && /^demo\/[\w-]{11}-(640|960|1280)\.(avif|webp)$/.test(p.src)), JSON.stringify({ onLoad, asked: asked.slice(0, 3), posters }))
      // Play the featured one: a plain click.
      await page.evaluate(() => document.querySelector("#demo .demo-featured").scrollIntoView({ block: "center", behavior: "instant" }))
      await page.waitForTimeout(300)
      const before = await page.evaluate(() => { const b = document.querySelector("#demo .demo-featured .demo-frame").getBoundingClientRect(); window.__cls = 0; return [b.x, b.y, b.width, b.height].map(Math.round).join(",") })
      const name = await page.locator("#demo .demo-featured .demo-link").getAttribute("aria-label")
      await page.locator("#demo .demo-featured .demo-link").click()
      await page.waitForTimeout(500)
      const played = await page.evaluate(() => {
        const f = document.querySelector("#demo .demo-featured"), fr = f.querySelector("iframe"), b = f.querySelector(".demo-frame").getBoundingClientRect()
        return { src: fr?.getAttribute("src") ?? null, link: !!f.querySelector(".demo-link"), box: [b.x, b.y, b.width, b.height].map(Math.round).join(","), frame: fr ? [fr.offsetWidth, fr.offsetHeight] : null, focus: document.activeElement === fr, cls: window.__cls, href: location.href }
      })
      check(`demo ${width}px: the play link names its video ("${name}")`, /^Play “OpenDisplay demo”: MacBook to iPad, 0:47$/.test(name ?? ""))
      check(`demo ${width}px: a click swaps the featured poster, in place, for the nocookie player (autoplay, muted, the focus on it, no layout shift)`, played.src === "https://www.youtube-nocookie.com/embed/wyEUkMgH3zw?autoplay=1&mute=1&rel=0&playsinline=1" && !played.link && played.box === before && played.focus && played.cls === 0 && !/youtube/.test(played.href), JSON.stringify({ before, ...played }))
      // Start the timestamped community video (Rogi, starting at 10:09): the featured one returns to its poster and the embed includes start=609.
      await page.evaluate(() => document.querySelector("#demo .demos-community .demo:nth-child(2)").scrollIntoView({ block: "center", behavior: "instant" }))
      await page.waitForTimeout(300)
      await page.locator("#demo .demos-community .demo:nth-child(2) .demo-link").click()
      await page.waitForTimeout(400)
      const swapped = await page.evaluate(() => ({ srcs: [...document.querySelectorAll("#demo iframe")].map((f) => f.getAttribute("src")), featuredPoster: !!document.querySelector("#demo .demo-featured .demo-link img") }))
      check(`demo ${width}px: starting the timestamped community video returns the first to its poster and passes start=609`, swapped.srcs.length === 1 && swapped.srcs[0] === "https://www.youtube-nocookie.com/embed/eTlPPfVw_28?autoplay=1&mute=1&rel=0&playsinline=1&start=609" && swapped.featuredPoster, JSON.stringify(swapped))
      // A modifier or middle click on the Short is the browser's: not taken over.
      const left = await page.evaluate(() => {
        const a = document.querySelector("#demo .demos-community .demo:last-child .demo-link")
        return [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { button: 1 }].map((o) => { const e = new MouseEvent("click", { bubbles: true, cancelable: true, ...o }); let taken = null; document.addEventListener("click", (x) => { taken = x.defaultPrevented; x.preventDefault() }, { once: true }); a.dispatchEvent(e); return taken !== false || !!document.querySelector("#demo .demos-community .demo:last-child iframe") })
      })
      check(`demo ${width}px: a modifier or middle click is left to the browser (no player swapped in)`, left.every((t) => t === false), JSON.stringify(left))
      await ctx.close()
    }
    // The hero's word, per platform (src/lib/heroWords.ts): with the app
    // held, the first frame already shows the visitor's own first word, in a
    // pill of its own width; hydration keeps that very pill and word (no
    // remount, no resize); then it rotates on to the platform's second word,
    // or, for less motion, holds still. iPad is a Mac user agent with touch;
    // ChromeOS and the Mac get the default.
    const { wordsFor } = await import("../src/lib/heroWords.ts")
    const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15"
    const PLATFORMS = [
      ["iPhone", IPHONE, "iphone", { width: 390, isMobile: true, hasTouch: true }],
      ["iPad", MAC, "ipad", { width: 820, hasTouch: true, touchPoints: 5 }],
      ["Android", ANDROID, "android", { width: 390, isMobile: true, hasTouch: true }],
      ["Linux", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36", "linux", { width: 1440 }],
      ["Mac", MAC, undefined, { width: 1440 }],
      ["ChromeOS", "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36", undefined, { width: 1440 }],
    ]
    const rotorNow = () => {
      const shown = [...document.querySelectorAll(".rotator-pill")].filter((p) => p.getClientRects().length > 0)
      const pill = shown[0]
      if (!pill) return { count: 0 }
      if (!window.__pill) window.__pill = pill
      const r = pill.getBoundingClientRect(), c = getComputedStyle(pill)
      // What's drawn: the characters' own text (the sr-only copy says the same).
      const drawn = [...pill.querySelectorAll('[aria-hidden="true"] .inline-block')].map((e) => e.textContent).join("").replace(/\s+/g, "")
      return {
        count: shown.length,
        word: pill.querySelector(".sr-only").textContent,
        drawn,
        visible: c.visibility === "visible" && Number(c.opacity) > 0.95,
        box: [Math.round(r.left * 10) / 10, Math.round(r.width * 10) / 10, Math.round(r.height * 10) / 10].join(" "),
        same: window.__pill === pill,
        platform: document.documentElement.dataset.platform ?? "",
        app: document.documentElement.hasAttribute("data-app"),
      }
    }
    for (const [name, userAgent, platform, o] of PLATFORMS) {
      for (const reducedMotion of name === "iPhone" || name === "Mac" ? ["no-preference", "reduce"] : ["no-preference"]) {
        const ctx = await browser.newContext({ viewport: { width: o.width, height: o.width < 600 ? 844 : 900 }, userAgent, isMobile: !!o.isMobile, hasTouch: !!o.hasTouch, reducedMotion })
        await ctx.route(/^https?:\/\/(?!127\.0\.0\.1)/, (route) => route.abort())
        await ctx.route(/\/assets\/index-[\w-]+\.js$/, async (route) => { await new Promise((r) => setTimeout(r, HOLD)); route.continue() })
        const page = await ctx.newPage()
        const errors = []
        page.on("pageerror", (e) => errors.push(e.message))
        page.on("console", (m) => { if (m.type() === "error" && /hydrat|#41[89]|#42[35]/i.test(m.text())) errors.push(m.text()) })
        if (o.touchPoints) await page.addInitScript((n) => Object.defineProperty(Navigator.prototype, "maxTouchPoints", { get: () => n }), o.touchPoints)
        await page.goto(url, { waitUntil: "commit" })
        await page.waitForFunction(() => document.readyState !== "loading" && document.querySelector("footer"))
        await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
        const first = await page.evaluate(rotorNow)
        await page.waitForFunction(() => document.documentElement.hasAttribute("data-app"), null, { timeout: 10000 })
        await page.waitForTimeout(300)
        const hydrated = await page.evaluate(rotorNow)
        await page.waitForTimeout(2600)
        const later = await page.evaluate(rotorNow)
        await ctx.close()
        const want = wordsFor(platform)
        const tag = `hero word on ${name}${reducedMotion === "reduce" ? " (reduced motion)" : ""}`
        check(`${tag}: "${want[0]}" is there in the first frame, before the app (data-platform=${first.platform || "none"})`, !first.app && first.count === 1 && first.visible && first.word === want[0] && first.drawn === want[0].replace(/\s+/g, ""), JSON.stringify(first))
        check(`${tag}: hydration keeps that pill and word as they were (box ${first.box})`, hydrated.count === 1 && hydrated.same && hydrated.word === want[0] && hydrated.box === first.box && errors.length === 0, `${JSON.stringify(hydrated)} ${errors.join(" | ").slice(0, 200)}`)
        if (reducedMotion === "reduce") check(`${tag}: and it holds still`, later.same && later.word === want[0], later.word)
        else check(`${tag}: then it rotates on to "${want[1]}"`, later.same && later.word === want[1], later.word)
      }
    }
    for (const path of ["docs/linux/", "privacy.html"]) {
      for (const width of [1440, 390]) {
        const r = await firstPaint({ path, width, app: false })
        report(`first paint ${path} ${width}px`, r, false)
      }
    }
  }

  await browser.close()
  server.close()
}

process.exit(failed ? 1 : 0)
