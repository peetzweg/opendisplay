// Curated from GitHub issue #220. Keep this as link metadata, not a hand-made
// imitation of the source site: titles can be long, multilingual, or change
// without breaking the layout. `tools/collect-coverage.mjs` refreshes fields
// from Open Graph metadata when a publication supplies it. Posts on X live in
// ./tweets.ts instead and render as real tweets.
export type Coverage = {
  kind: "coverage"
  url: string
  site: string
  title: string
  description: string
  image?: string
}

export const COVERAGE: Coverage[] = [
  {
    kind: "coverage",
    url: "https://www.macgadget.de/index.php/News/2026/08/12/OpenDisplay-iPhone-oder-iPad-als-Zusatzmonitor-fuer-den-Mac-nutzen",
    site: "MacGadget",
    title: "OpenDisplay: iPhone oder iPad als Zusatzmonitor für den Mac nutzen",
    description: "News and background on Apple, Mac, iPhone and iPad.",
  },
  {
    kind: "coverage",
    url: "https://applech2.com/archives/20260809-opendisplay-support-apple-pencil-pressure.html",
    site: "Applech2",
    title: "iPadにMacの画面を映しセカンドモニターとして利用できるようにするアプリ「OpenDisplay」がApple Pencilの筆圧とチルト、ホバーに対応。",
    description: "OpenDisplayはドイツのPhilip Poloczekさんがオープンソースで開発しているAppleデバイス用モニターアプリで、iPadにMacの画面を映し出しMacのセカンドモニターとして使用できるようにしてくれますが、このOpenDisplayがバージョン1.15.0でApple Pencilの機能に対応しています。",
    image: "https://applech2.com/wp-content/uploads/2026/08/Opendisplay-support-Apple-Pencil-pressure-and-tilt-Hero-v2.webp",
  },
  {
    kind: "coverage",
    url: "https://www.ifun.de/opendisplay-kostenlose-sidecar-alternative-aus-deutschland-283401",
    site: "ifun.de",
    title: "OpenDisplay: kostenlose Sidecar-Alternative aus Deutschland",
    description: "Wer ein iPhone oder iPad als zusätzlichen Bildschirm für den Mac verwenden möchte, ist bislang meist auf Apples Sidecar angewiesen. Mit OpenDisplay steht nun eine Alternative bereit, die einen anderen Ansatz verfolgt und dabei auf eine Reihe von Einschränkungen verzichtet, die Apples Lösung mit sich bringt.",
    image: "https://images.ifun.de/wp-content/uploads/2026/07/opensidecar-feature.jpg",
  },
  {
    kind: "coverage",
    url: "https://www.sir-apfelot.de/opendisplay-70912/",
    site: "Sir Apfelot",
    title: "Statt Sidecar: OpenDisplay erweitert Mac-Display auf iPhone und iPad",
    description: "Mit OpenDisplay lässt sich das iPhone oder iPad als zusätzliches Mac-Display nutzen. Dafür müssen die Geräte noch nichtmal den gleichen Apple Account nutzen.",
    image: "https://www.sir-apfelot.de/wp-content/uploads/2026/07/opendisplay-sidecar-alternative.jpg",
  },
  {
    kind: "coverage",
    url: "https://www.appgefahren.de/opendisplay-kostenlose-open-source-app-nutzt-ipad-als-zweites-mac-display-403961.html",
    site: "appgefahren.de",
    title: "OpenDisplay: Kostenlose Open-Source-App nutzt iPad als zweites Mac-Display",
    description: "Mit der OpenDisplay-App des unabhängigen Entwicklers Philip Polosczek lassen sich kostenlos iPads und iPhones als zweiter Bildschirm nutzen.",
    image: "https://www.appgefahren.de/wp-content/uploads/2026/08/OpenDisplay-Mac-iPad.jpg",
  },
]
