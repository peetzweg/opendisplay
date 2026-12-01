import { defineConfig } from "vite"
import react from "@vitejs/plugin-react"

// The site is served from https://peetzweg.github.io/opendisplay/ via GitHub Pages
// (Pages "deploy from branch" → /docs). Relative base keeps asset URLs working
// under the /opendisplay/ subpath without hardcoding it, and the build emits
// straight into docs/ so the published folder stays the same.
// The star count in the top bar, from the same GitHub API the page asks at
// runtime, baked in at build time so the page ships with a number: nothing
// pops in, and a visitor whose GitHub API quota is used up still sees one.
// GITHUB_TOKEN (set in CI) avoids the anonymous rate limit; without a token
// or a network the count is simply left for the browser to fetch.
async function starCount(): Promise<number | null> {
  try {
    const headers: Record<string, string> = { Accept: "application/vnd.github+json" }
    // Read without Node's types (the tsconfig is the browser's).
    const token = (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env.GITHUB_TOKEN
    if (token) headers.Authorization = `Bearer ${token}`
    const res = await fetch("https://api.github.com/repos/peetzweg/opendisplay", {
      headers,
      signal: AbortSignal.timeout(4000),
    })
    if (!res.ok) return null
    const data = await res.json()
    return typeof data.stargazers_count === "number" ? data.stargazers_count : null
  } catch {
    return null
  }
}

export default defineConfig(async () => ({
  base: "./",
  plugins: [react()],
  define: { __STAR_COUNT__: JSON.stringify(await starCount()) },
  build: {
    outDir: "docs",
    emptyOutDir: true,
  },
  // react-tweet imports its own CSS modules; bundle it into the prerender
  // build so Node never has to load a .css file.
  ssr: { noExternal: ["react-tweet"] },
}))
