// The three small drawn screens in "How it works" (styles/drawn.css). Their
// words are the apps' own: the sender's ContentView and SessionRow
// (Mac/OpenSidecarMacApp.swift), its status line (Mac/MacSender.swift), and
// the receiver's waiting screen (iOS/OpenSidecarPhoneApp.swift,
// "Ready to connect" from Shared/StreamReceiver.swift).

function Lights() {
  return <span className="lights"><b /><b /><b /></span>
}

function Head({ live = false }: { live?: boolean }) {
  return (
    <div className="mini-head">
      <img src="logo.png" alt="" width="40" height="40" />
      <div>
        <b>OpenDisplay</b>
        <small>Your iPads, iPhones and Macs as extra displays</small>
      </div>
      {live && <span className="disconnect">Disconnect All</span>}
    </div>
  )
}

/** Step 1: the sender on the Mac, before any device is around. */
export function SenderArt() {
  return (
    <div className="mini" aria-hidden="true">
      <Lights />
      <Head />
      <div className="mini-body">
        <div className="mini-label">Devices</div>
        <p className="mini-empty">
          No devices found — plug one in via USB, or open the OpenDisplay app on a device on this WiFi network.
        </p>
        <div className="mini-setting">
          <span>Mode</span>
          <span className="seg"><span className="on">Extend</span><span>Mirror</span></span>
        </div>
        <div className="mini-setting">
          <span>Quality</span>
          <span>Best</span>
        </div>
      </div>
    </div>
  )
}

const CableIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 1.5v3M10 1.5v3M4.5 4.5h7v3a3.5 3.5 0 0 1-7 0v-3zM8 11v3.5" /></svg>
)
const WifiIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 6a9.5 9.5 0 0 1 13 0M3.8 8.6a6.2 6.2 0 0 1 8.4 0M6.1 11.1a2.9 2.9 0 0 1 3.8 0" /><circle cx="8" cy="13.4" r="0.6" /></svg>
)
const PlayIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6.5" /><path d="M6.6 5.6v4.8L10.4 8z" /></svg>
)

/** Step 2: the receiver, waiting to be picked. */
export function ReceiverArt() {
  return (
    <div className="mini phone" aria-hidden="true">
      <div className="phone-screen">
        <img src="logo.png" alt="" width="60" height="60" />
        <b>OpenDisplay</b>
        <span className="phone-status">Ready to connect</span>
        <ul className="hints">
          <li><CableIcon />Plug in the USB cable and open OpenDisplay on your computer</li>
          <li><WifiIcon />Or pick this iPhone under WiFi in OpenDisplay on your computer</li>
          <li><PlayIcon />Keep this app open. Streaming starts automatically.</li>
        </ul>
      </div>
    </div>
  )
}

/** Step 3: pick it, and it extends. Connect is pressed once the step is in view. */
export function ConnectArt() {
  return (
    <div className="mini mini-connect" aria-hidden="true">
      <Lights />
      <Head live />
      <div className="mini-body">
        <div className="mini-label">Devices</div>
        <div className="mini-row">
          <span className="dot" />
          <span className="dot live" />
          <span className="what">
            <b>iPad</b>
            <span className="swap">
              <small className="before">USB · WiFi</small>
              <small className="after">USB · Extending to iPad (2360×1640)</small>
            </span>
          </span>
          <span className="connect">Connect</span>
        </div>
        <div className="mini-setting">
          <span>Mode</span>
          <span className="seg"><span className="on">Extend</span><span>Mirror</span></span>
        </div>
      </div>
    </div>
  )
}
