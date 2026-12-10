# Input portal on Linux: handoff

Notes for whoever adds the input portal to the Linux sender or the Linux
receiver. Written right after the Mac implementation shipped (PR 565),
while what it took was still fresh. `PROTOCOL.md` section 6.8 is the
specification; where this note and the spec disagree, the spec wins.

Most of this note is about the sender. The receiver has its own section
near the end, [Linux as the receiving side](#linux-as-the-receiving-side).

## What it is

A Mac that shows the stream runs macOS of its own. With the portal, the
sender's mouse and keyboard drive that Mac too: push the pointer past an
edge of the virtual display and it carries on across the Mac's own desktop,
as the Mac's own cursor, with the keyboard following. Move it back into the
picture and it is the sender's again. No second connection, no account.

Today only the Mac sender does this. A Linux sender connected to a Mac
receiver gets the same offer and ignores it.

## What is on this branch

- `crates/opendisplay-proto/src/portal.rs`: every `portal*` message as a
  type, with tests that read the exact JSON the Mac apps pin in
  `MacTests/PortalWireTests.swift` and pin what this crate writes.
- `ControlMessage` knows the ten types. `SenderSession::on_control` logs
  once that an offer arrived and does nothing else.
- This note.

Nothing here captures or forwards input. `cargo test -p opendisplay-proto
-p opendisplay-session` passes on macOS; the rest of the workspace was not
built for this branch.

## The conversation

```
receiver                                   sender
  hello                              ->
  portal {edges:["l","r","t","b"]}   ->    (remember the offer; do nothing yet)
                                           ... user pushes the pointer past an offered edge ...
                                     <-    portalLeave {s,cx,cy,f,x,y,edge}
  portalAlive                        ->    (at once, then every 0.5 s)
                                     <-    portalMove / portalButton / portalScroll / portalKey
  portalEnter {x,y}                  ->    (pointer is over the video again)
                                           put the pointer at x,y of the virtual display,
                                           deliver input locally again
```

The sender can also end a visit itself with `portalCancel`. The receiver
sends a new `portal` whenever its window moves, goes fullscreen or closes;
an empty list closes the portal.

## What the sender has to build

### 1. The gate: direct cable only

Normative in 6.8. The sender must ignore an offer unless the session runs
over a direct host-to-host cable, judged from its own side. The Mac's test
(`Shared/DirectCable.swift`): the path is wired, the far end's address is
link-local (169.254.0.0/16 or fe80::/10), and the local interface carrying
the connection holds only link-local addresses.

The Linux sender has no such check and does not implement `power` (6.6)
either, which uses the same one. It never reads its socket's local address
today (`od-sender/src/session.rs`, the `peer` it is given is all it knows).
So this is new: find the interface of the connected socket, check it is
not wireless, and check its addresses.

The Mac receiver applies the same test from its side before it offers at
all. In practice that means a cable between the two machines with no DHCP
on it. Two things to expect, neither tried:

- NetworkManager's default profile asks for DHCP and gives up; it does not
  fall back to a 169.254 address unless the connection is set to
  link-local. The Mac assigns itself one on its own.
- Discovery prefers IPv4 because a link-local IPv6 address needs a scope id
  (`od-sender/src/discover.rs:143`). On a bare cable IPv6 link-local is the
  address that always exists.

### 2. Knowing the pointer is being pushed out, and taking the input

This is the hard part on Linux, and the one the Mac code cannot help with.
On macOS an event tap sees every pointer move and can swallow input. Here
it depends on the session:

| Session | What exists today in od-sender | What the portal needs |
|---|---|---|
| X11 | Global pointer position by polling `query_pointer` at 120 Hz (`backend/x11/cursor.rs`), XTest for injection | A way to hold the pointer at the edge and take mouse and keyboard: pointer barriers (XFixes) with XInput2 raw events, or a grab. x11rb is built without XInput today. |
| GNOME, KDE | No pointer position at all. Injection through Mutter's RemoteDesktop D-Bus API and KDE's fake-input protocol | The InputCapture portal of xdg-desktop-portal: the compositor owns the barrier, and hands over relative motion, buttons, scroll and keys through libei while the capture is active. This is the interface made for exactly this job. Not used anywhere in the workspace yet (no `ashpd`, no `reis`). |
| Hyprland, Sway | One-off `cursorpos` on Hyprland, nothing on Sway. Injection through `zwlr_virtual_pointer_v1` | Unknown. Check whether their portal backends implement InputCapture. |

Which desktops implement InputCapture, and since which version, is from
memory and not checked: verify before planning around it.

Whatever the mechanism, the shape is the same: barriers along the offered
edges of the virtual display that have none of the sender's own outputs
beyond them. An edge that borders another output must keep leading to that
output.

### 3. The decision logic

`Mac/PortalSender.swift` and `Mac/PortalEdge.swift` are pure state machines
with no system calls, and `MacTests/PortalSenderTests.swift` and
`PortalEdgeDetectorTests.swift` cover every rule. They port almost line for
line and belong in `opendisplay-session` next to `SenderSession`, which is
already written the same way (events in, actions out). The rules:

- **The push.** The pointer has to push against the edge for a moment, not
  just reach it: 0.1 s at the left and right, 0.25 s at the top and bottom.
  On macOS the reason is the menu bar and the Dock at those edges; on Linux
  it is panels and hot corners. With a compositor-owned barrier the capture
  starts the instant the barrier is hit, so the push has to be judged while
  captured: keep the pointer held at the edge, and release it without ever
  sending `portalLeave` if the push stops early.
- A pointer with a button held does not leave.
- **The counter.** `s` grows over the whole connection, not per visit.
- **Travel is a running total** (`cx`, `cy` since `portalLeave`), not a
  step.
- **Keys and modifiers held when the pointer leaves stay the sender's.**
  Their release, and their auto-repeat, are delivered locally and not
  forwarded; held modifiers are left out of `f`.
- **Turned away.** A `portalEnter` right after `portalLeave`, with no
  `portalAlive`, means there was nothing beyond the edge at that spot. Wait
  about a second before trying again, or the cursor flickers at the mouse's
  rate.

### 4. Always getting the input back

Normative in 6.8, and the part to get right first. The sender takes its
input back when:

- no `portalAlive` arrived 0.5 s after `portalLeave`, or none for 1.5 s
  after that. Check on a timer, not only when the next mouse event comes:
  a hung receiver and a still hand would otherwise keep the pointer.
- the connection ends or is replaced, or the offer closes;
- the user presses the escape shortcut. On the Mac it is
  Control-Option-Command-Escape, handled on the sender before anything is
  forwarded. Pick one for Linux and never forward it;
- capture is lost for any reason (the compositor revoked it, the session
  locked).

Then send `portalCancel` if the connection is still there.

### 5. Coming back

On `portalEnter`, end the capture and put the pointer at the normalized
point of the virtual display. The InputCapture portal's release takes a
cursor position for this.

## Where it goes in this workspace

- **Types:** done, `opendisplay-proto/src/portal.rs`.
- **Session logic:** `opendisplay-session/src/sender.rs`. `on_control`
  (line 278) is where `Portal`, `PortalEnter` and `PortalAlive` arrive.
  Sending needs a public method that returns `SenderAction::Send`, like
  `cursor()`; `control()` is private.
- **The loop:** `od-sender/src/session.rs`, the `tokio::select!` in
  `session()`. One task owns the socket and there is no channel for "send
  this control message". Captured input needs its own channel and select
  arm, the way `CursorEvent` has one, and the liveness check needs a tick.
- **Backends:** `od-sender/src/backend/mod.rs` has `InputSink` for
  injection. Capture is the opposite direction and deserves its own trait,
  with a capability flag like `cursor_metadata` so a backend without it
  simply never takes an offer up.

## Turning Linux input into the wire

- **Motion:** relative, in the units the capture gives. The receiver
  treats `cx`, `cy` as points on its own desktop and stops at its screen
  edges.
- **Buttons:** `b` is 0 left, 1 right, 2 middle. From evdev: `BTN_LEFT`
  0x110, `BTN_RIGHT` 0x111, `BTN_MIDDLE` 0x112. `clicks` is the click count
  and matters: macOS needs 2 on the second press of a double click, and the
  sender has to count it (same button, within the double-click time, pointer
  barely moved).
- **Scroll:** whole numbers. `px: true` for pixels (touchpad), `px: false`
  for lines (a notched wheel). Vertical sign: on macOS positive is up, the
  opposite of Wayland's axis events. Horizontal sign is not checked: try
  it.
- **Keys:** `k` is a macOS virtual key code, which names a physical key
  position, like evdev codes do. There is no table for this anywhere in the
  workspace. Map by position through USB HID usages; Chromium's
  `dom_code_data.inc` lists evdev and macOS codes side by side. A few
  anchors to test a table against: A is 0, S is 1, Return 36, Tab 48, Space
  49, Backspace 51, Escape 53, Left Arrow 123, Right 124, Down 125, Up 126.
- **Modifiers:** when a modifier key changes, send `portalKey` with
  `mod: true` and the key's code (Command 55, Shift 56, Caps Lock 57,
  Option 58, Control 59; right-hand ones 54, 60, 61, 62). Every message
  carries the current modifiers in `f`, in the layout of `portal::flags`.
  macOS gives a PC keyboard's Alt to Option and its Super key to Command;
  doing the same keeps shortcuts where the hands expect them.
- **Auto-repeat:** the Mac sender forwards the repeats macOS generates,
  with `rep: true`. libei does not send repeats, so a Linux sender most
  likely has to generate them from the keymap's repeat settings. Whether a
  key held by injected events repeats on its own on the Mac was not tried.
- **Gestures (`portalGesture`):** optional. The Mac sender forwards the
  swipes the Dock acts on, zoom and rotate. Nothing requires a Linux
  sender to.

## What cost time on the Mac

- **Do not send forwarded input through the video path.** The first
  version queued it behind the encoder and a 5K frame took 27 ms: pointer
  moves arrived 14 ms late at the median. Written straight to the socket
  from the input thread it was 0.6 ms. In `session()` the input arm must
  not wait behind an encode.
- **A real hand does not push in a straight line.** A push that resets on
  every sideways event never completes. Only motion away from the edge
  resets it.
- **Coalesce nothing that has an order.** Moves can be merged (the total
  makes that free); buttons and keys cannot overtake them.
- **Losing permission while capturing must end the capture**, not stall
  the pointer. On macOS a revoked permission froze pointer moves for every
  app until the taps were removed. Find out what the Linux equivalent does
  when the user revokes the capture mid-visit.
- **Password prompts.** macOS hides keystrokes from capture while a
  password field has the keyboard, so the pointer is not allowed to leave
  then. Check what the capture API does on Linux during a polkit or lock
  screen prompt.

## Testing

- **Without a Mac:** the pure parts. The Mac's test files above are the
  list of cases; the JSON in `portal.rs` is the wire.
- **With a Mac:** install OpenDisplay Receiver from the release that has
  the feature, turn on *Shared mouse and keyboard* in its window, grant it
  Accessibility, connect over a direct cable. Its log
  (`~/Library/Logs/OpenDisplay Receiver/opendisplay.log`) says what it
  makes of each step:
  - `portal: offering edges [blrt]`: the switch is on, Accessibility is
    granted and there is desktop beyond those edges. It does not mean the
    offer was sent: on a session that fails its gate the receiver stays
    silent. If the line is there and no `portal` message arrives, the Mac
    did not take the link for a direct cable.
  - `portal: sender pointer on this desktop, over edge t` and
    `portal: sender pointer left this desktop (reason)`.
  - `ignored portalMove: not offered on this session`: input arrived on a
    session it does not trust.
- Start with one edge, moves only. A pointer that crosses and comes back
  proves the gate, the offer, the counter, liveness and the return. Buttons
  and keys are small after that.

## Linux as the receiving side

The other direction: a Linux machine shows the stream with `od-receiver`,
and the sender's pointer (a Mac's, today) visits the Linux desktop. Lower
priority than the sender, and nothing of it exists: `od-receiver` injects
no input into its own machine and has no keyboard path at all.

### What is different from the Mac receiver

- **The window is always fullscreen** (`od-receiver/src/gtk_ui.rs`), so
  there is no desktop around the picture. That is the Mac receiver's
  fullscreen case: offer `"t"` alone and land the pointer on the top row.
  On a Mac that row brings up the menu bar. On Linux nothing appears
  there, but the keyboard has followed the pointer, so Super, Alt-Tab and
  workspace shortcuts now act on the Linux machine, and once another
  window is in front the pointer has a desktop to move on.
- **Several monitors are the natural case**: the picture fullscreen on
  one, the Linux desktop on the others. Offer the edges of the picture's
  monitor that border another monitor. This needs the monitor layout,
  which GDK gives.
- **A Wayland client does not know where the pointer is** outside its own
  window, so it cannot ask "is the pointer over the video again". It does
  not have to: GTK delivers enter and motion events to the picture exactly
  when the pointer is over it with the window on top
  (`attach_input` in `gtk_ui.rs`). During a visit those events are the
  return signal. Two things follow:
  - Today those same events are sent to the sender as `touch`
    (`od-receiver/src/lib.rs`, the `recv_input` arm). During a visit they
    must not be: the pointer that causes them is the sender's own.
  - Right after `portalLeave` the pointer sits on the top row of our own
    fullscreen window and events arrive at once. Keep the Mac's rule: the
    pointer is not back while it is within a few points of the top edge
    (`PortalVisit.fullscreenStrip`, 12 pt).
- **The local cursor is hidden over the picture** already
  (`set_cursor_from_name("none")`), because the stream carries the
  sender's cursor. While the pointer is out on the top row it has to be
  visible: it is this machine's cursor then.

### What to build

1. **The logic.** `MacReceiver/PortalVisit.swift` is pure and
   `MacTests/PortalVisitTests.swift` covers it: where the pointer starts,
   what each message turns into, which keys and buttons are held, what is
   released when the visit ends, when the pointer counts as back. Port it
   into `opendisplay-session` next to `ReceiverSession`.
2. **The rules of 6.8 for a receiver**, all normative:
   - offer only on a direct cable, judged from this side (the same test as
     in the sender section, on the accepted socket), and ignore every
     `portal*` message on any other session;
   - ignore a message whose `s` is not above the last one taken on this
     connection, `portalLeave` included;
   - drop a message with a field out of range instead of acting on it
     (the ranges are in 6.8 and in the doc comments of `portal.rs`);
   - answer `portalLeave` with `portalAlive` at once and then every 0.5 s,
     from the code path that injects, so a stuck injector stops the beat;
   - a `portalLeave` over an edge that was not offered is answered with
     `portalEnter` at once and no `portalAlive`;
   - when the visit ends for any reason, release every key and button the
     sender still holds.
3. **Injection, with keys.** The sender crate already injects pointer
   input on every desktop it supports, through APIs that need no
   screen-sharing dialog: Mutter's RemoteDesktop D-Bus API on GNOME, KDE's
   fake-input protocol, `zwlr_virtual_pointer_v1` on Sway and Hyprland,
   XTest on X11 (`od-sender/src/backend/*/input.rs`,
   `od-sender/src/wayland/input.rs`). Moving those into a crate both
   binaries use is most of the pointer work. Keys are new everywhere:
   KDE's protocol has `keyboard_key` (unused so far), Mutter's API has a
   keycode call, XTest takes keycodes, and wlroots needs the virtual
   keyboard protocol with a keymap. None of the key paths was tried.
4. **Key codes, the other way round.** `k` arrives as a macOS virtual key
   code and has to become an evdev code: the same table as in the sender
   section, read backwards. One decision to make on purpose: whether the
   Mac's Command becomes Super (same position) or Control (same meaning
   for copy and paste). The Mac sender forwards what was pressed and has
   no opinion.
5. **A setting that is off by default.** These messages are full control
   of the machine. The Mac receiver has a switch plus the system's
   Accessibility permission; here a command-line flag is the least there
   should be, and on GNOME and KDE the compositor's own consent for
   injected input comes on top.

### Testing it without Linux hardware

None of this needs a Linux machine on the desk to get most of the way:

- **The logic** is pure and runs under `cargo test` anywhere, macOS
  included, like the wire tests on this branch.
- **Injection** can run in CI. `.github/workflows/linux.yml` already
  starts a headless Sway, a headless KWin, a headless Mutter, an Xorg with
  the dummy driver and an Xvfb, and runs sender and receiver against each
  other in them (`linux/testbench/*.sh`), input included. A portal test
  fits that pattern: `od-fake-sender` plays a scripted visit (leave, a few
  moves, a click, a key, wait for `portalEnter`), and a small client in the
  same session records what arrived. X11 is the easiest to assert on,
  because the pointer position can be read back.
- **The gate** fails on loopback by design, so a test needs either a real
  link-local link or a way round the gate that cannot ship. A veth pair
  between two network namespaces with 169.254 addresses is a real
  link-local, non-wireless link and would exercise the gate itself. Not
  tried.
- **By hand, with a Mac as the sender:** a Linux virtual machine on the
  Mac would do, except that the Mac sender's own gate refuses the virtual
  network (it is not a bare cable). That needs a switch in Debug builds of
  the Mac sender to waive the gate, which does not exist yet.
- **On real hardware:** the people who brought the Linux sender this far
  have the machines. A branch that passes the headless tests is something
  they can try in minutes.

## Not covered here

- **WiFi.** Waits for paired sessions on every platform.
