import { KOFI_URL } from "../lib/links"

// Shared by the landing page and the prerendered docs pages. `base` is the
// relative path back to the site root ("" on the landing page, "../../" on
// /docs/linux/), so the links work on the custom domain and under a subpath.
export default function SiteFooter({ base = "" }: { base?: string }) {
  return (
    <footer className="foot">
      <div className="foot-inner">
        <a className="wordmark" href={base || "./"}>
          <img src={`${base}logo.png`} alt="" width="34" height="34" />
          OpenDisplay
        </a>
        <ul>
          <li><a href="https://github.com/peetzweg/opendisplay">GitHub</a></li>
          <li><a href="https://github.com/peetzweg/opendisplay/releases/latest">Releases</a></li>
          <li><a href={`${base}docs/`}>Docs</a></li>
          <li><a href="https://github.com/peetzweg/opendisplay/issues">Issues</a></li>
          <li><a href={KOFI_URL}>Support / Ko-fi</a></li>
          <li><a href={`${base}privacy.html`}>Privacy</a></li>
          <li><a href="https://github.com/peetzweg/opendisplay/blob/main/LICENSE">GPL-3.0 License</a></li>
        </ul>
        <p className="fine">OpenDisplay — use your iPhone or iPad as a second monitor for your Mac.</p>
      </div>
    </footer>
  )
}
