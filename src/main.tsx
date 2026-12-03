import { hydrateRoot } from "react-dom/client"
import App from "./App"
import "./index.css"

// The page is prerendered (tools/prerender.mjs), so React takes over the
// markup that's already on screen instead of drawing it again: nothing is
// replaced, so nothing blinks or replays its entrance when the script lands.
// data-app says the app's code has run (index.html's fallbacks wait on it).
document.documentElement.setAttribute("data-app", "")
hydrateRoot(document.getElementById("root")!, <App />)
