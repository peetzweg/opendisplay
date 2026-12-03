# OpenDisplay Wire Protocol

**Protocol version (`pv`): 3** &nbsp;|&nbsp; Status: **normative** for `pv <= 3`

This document specifies the wire protocol spoken between an OpenDisplay
*sender* (the machine whose desktop is extended, the Mac app today) and an
OpenDisplay *receiver* (the device that shows the extra display, the
iPhone/iPad app today). It describes everything that crosses the socket and
nothing that happens on either side of it: display creation, capture,
encoding, decoding, rendering, and input injection are implementation
details of each end and are out of scope (see [Appendix B](#appendix-b-implementers-notes-non-normative)
for non-normative hints).

Two companion documents:

* [COMPATIBILITY.md](COMPATIBILITY.md) is the policy for *evolving* this
  protocol: version negotiation rationale, the additive-by-default rule, and
  the two-phase procedure for breaking changes. This document describes the
  wire as it is; that one describes how it changes.
* [README.md](README.md) gives the product-level overview.

### Naming

The protocol is named the **OpenDisplay protocol** after the product. For
historical reasons the Bonjour service type is `_opensidecar._tcp` (the
project's original name) and it stays that way: renaming it would break
every deployed peer for zero functional gain. Do not read anything into the
mismatch.

### No support commitment

This specification exists so that independent implementations can
interoperate with the official apps and with each other. Publishing it is
**not** a commitment to ship official apps for other platforms, to keep
the protocol frozen, or to support third-party implementations. Issues
caused by third-party clients should be reported to those projects.

### Conventions

The key words MUST, MUST NOT, SHOULD, SHOULD NOT, and MAY are to be
interpreted as described in [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119).
Every requirement applies to `pv` 3 unless a different version is called
out. "The official apps" means the Mac sender and iOS receiver in this
repository; their behavior is cited as illustration, not as requirement,
unless marked normative.

---

## 1. Roles and transport

* The **receiver listens** on TCP port **9000** and advertises itself.
* The **sender connects** to the receiver.

This role assignment is the most load-bearing decision in the protocol and
MUST be preserved: because the receiver is always the listening end, the
sender reaches it identically over WiFi (dial the discovered address) and
over USB (dial a tunneled port), and one code path serves both transports.

* The protocol runs over a **single TCP connection**. Video, control
  messages, and telemetry all share it, in both directions. The one
  optional exception is the UDP cursor side channel (section 6.3), which
  carries nothing a receiver cannot also get over TCP.
* There is no TLS and no authentication at `pv` 3. The protocol is designed
  for trusted local networks and direct cables. Implementations SHOULD
  disable Nagle's algorithm (TCP_NODELAY); input events are tiny packets and
  coalescing them reads as input lag.
* A receiver serves **one sender at a time**. When a new inbound connection
  arrives while one is active, the receiver MUST adopt the new connection
  and drop the old one once the newcomer proves itself with bytes: it
  greets the newcomer with a provisional `hello` (without `cursorPort`),
  keeps serving the live sender, and switches when the newcomer's first
  bytes arrive, handing those bytes to the new session. A newcomer that
  closes or stays silent is dropped and the live session is untouched; it
  may be the loser of a sender's dial race or a probe (6.4). Adopting
  cancels the old connection, resets decoder state and sends the full
  `hello`.

## 2. Transport bindings

The core protocol is transport-agnostic beyond "a TCP byte stream to port
9000 on the receiver". How the sender finds that port is a *binding*. Three
bindings exist today; ports to other platforms MAY define their own without
touching anything else in this document.

### 2.1 WiFi / LAN (Bonjour)

The receiver advertises a Bonjour (mDNS/DNS-SD) service:

* **Type:** `_opensidecar._tcp`
* **Name:** a human-readable, user-editable device name (defaults to the
  device's name). The name is display-only. It MUST NOT be used as a device
  identity: users rename devices, and two devices can share a name.
* **TXT record keys:**

| Key | Value | Since | Meaning |
|---|---|---|---|
| `id` | UUID string | pv 1 era | Stable per-install identity. MUST equal the `id` later sent in `hello`. Lets a sender recognize "same device, different transport/name". |
| `pv` | decimal integer as string, e.g. `"3"` | pv 2 | The receiver's protocol version. Absent means `pv` 1. Lets a sender evaluate compatibility before dialing. |

Senders MUST tolerate an absent TXT record and absent keys (pre-`pv` 2
receivers advertise neither).

### 2.2 USB (Apple devices)

For iPhones/iPads on a cable, the sender dials through **usbmuxd**, the
device-multiplexing daemon that ships with macOS and is available on Linux
and Windows via [libimobiledevice](https://libimobiledevice.org). The
sender asks usbmuxd to `Connect` to TCP port 9000 on the chosen device;
after the `OK` result the usbmuxd socket becomes a transparent byte pipe
and the protocol proceeds exactly as over WiFi.

Bonjour plays no role on this path. The official receiver classifies a
connection arriving from loopback as "USB" purely for its stats display;
this has no protocol significance.

### 2.3 USB (Android devices)

Android has no usbmuxd. The official sender reaches an Android receiver on
the cable through Android Open Accessory (AOA), which works on any Android
device with no developer settings. The byte stream is exactly the one
described in this document, and the receiver opens it with `hello`.

These control requests are vendor requests, and devices other than Android
may act on them: a USB Ethernet chip common in docks drops its network link
on `GET_PROTOCOL`. So a sender MUST NOT ask a device that has not answered
before unless it exposes an Android USB function: an adb interface
(`FF/42/01`) or an interface whose name contains `MTP` (`06/01/01`, or
`FF/FF/00` on older kernels). A stall during discovery is final for that
attachment.

The sender sends the Android Open Accessory control requests
(`GET_PROTOCOL` 51, `SEND_STRING` 52, `START` 53) with this identity:

| Index | String | Note |
|---|---|---|
| 0 manufacturer | `OpenDisplay` | MUST match the receiver's `accessory_filter.xml` |
| 1 model | `OpenDisplay Receiver` | MUST match the receiver's `accessory_filter.xml` |
| 2 description | `Second display over USB` | |
| 3 version | `1` | |
| 4 URI | `https://opendisplay.app` | Offered by Android when no app matches |
| 5 serial | `1` | |

The device re-enumerates as an accessory (vendor `0x18D1`, product
`0x2D00`, or `0x2D01` with USB debugging on) and Android launches the
matching app, asking the user once. The accessory interface's bulk OUT/IN
pair carries the stream, sender to receiver and back. Rules:

* One attachment is one session. The receiver MUST NOT reuse an attachment
  after its session ended: half a frame may still sit in the device's
  buffer. The sender ends a session by resetting the device, which returns
  it to its normal USB mode; the next session starts with a fresh
  handshake.
* The receiver MUST read with 16 KB buffers (the device keeps one 16 KB
  request in flight; shorter reads can lose data) and MUST treat a
  zero-length read as a zero-length packet, not as end of stream.
* The sender MUST follow every write whose length is a multiple of the
  endpoint's max packet size with a zero-length packet, or the end of that
  write waits in the device's request until more data arrives.
* Because every dial opens the app on the device, a receiver leaving the
  foreground while the screen is on announces `closing` rather than
  `sleeping` on this transport, so the sender does not redial it.

## 3. Framing

Every message in **both directions** is length-prefixed:

```
[4-byte payload length, unsigned, big-endian][payload]
```

* The length counts the payload only, not the 4 header bytes.
* A frame is either a **video frame** (section 5) or a **control message**
  (section 6), distinguished as described in section 4.
* **Receiver to sender**, the payload MUST be `1` to `2^20 - 1` bytes. The
  official sender treats a length of 0 or `>= 2^20` as a protocol error and
  stops reading control messages on that connection.
* **Sender to receiver**, no hard maximum is enforced, but control messages
  are constrained by the demux rule below and video frames SHOULD stay in
  the low megabytes (a keyframe of a large panel).
* TCP gives no message boundaries: receivers of either role MUST buffer and
  reassemble; a frame MAY arrive split across many socket reads or packed
  together with others in one read.

## 4. Channel demux (deprecated heuristic)

All receiver-to-sender frames are JSON control messages, so the sender
needs no demux.

Sender-to-receiver frames carry both video and JSON control messages
on the same connection. At `pv <= 3` the receiver distinguishes them
**heuristically**. A frame is a JSON control message if and only if all
three hold:

1. payload length `< 32768` bytes, and
2. the first byte is `{` (0x7B), and
3. the payload contains no NUL byte (0x00).

Anything else is a video frame. This works because Annex B start codes
(`00 00 00 01`) guarantee NUL bytes in every video frame, including video
frames that *begin* with `{` (the telemetry prefix, section 5.1).

Consequences that are **normative for senders**:

* A sender MUST NOT emit a control message that is 32768 bytes or longer,
  starts with anything but `{`, or contains a NUL byte. The largest
  official control message, the base64 cursor sprite (`cursorImg`), caps
  its PNG at 24000 bytes precisely to stay under this limit after base64
  expansion.
* A sender MUST NOT emit a video frame that satisfies the JSON test (this
  cannot happen with well-formed Annex B payloads, nor with ProRes frames,
  whose telemetry is always followed by a 0x00 byte; section 5.4).

**Deprecation.** This heuristic is a design debt, not a feature. It is
specified here so that `pv <= 3` implementations agree on it, and it is
**expected to be replaced by a typed frame header in `pv` 4** (a
discriminator between the length prefix and the payload). The change will
follow the two-phase procedure in COMPATIBILITY.md section 6: a release
that understands both framings, then, after adoption, a release that
requires the new one. Implementers SHOULD isolate the demux decision in
their code so the swap is cheap, and MUST NOT build features that depend on
the heuristic's edge cases (for example, deliberately sending binary
control data to route it to the video path).

## 5. Video

The implicit legacy video stream is **H.264 Annex B**. A sender may select
**HEVC Annex B** only after an affirmative `hello.videoCaps` offer and must
announce it in `streamConfig` before video. Each wire frame carries one
*access unit* (one encoded picture). A receiver that announces `"proresLT"` in
`hello.features` may also receive **ProRes frames** (section 5.4), each one a
self-contained picture with its own small header.

### 5.1 Frame layout

```
[optional telemetry prefix: JSON, no start codes]
[00 00 00 01][NALU] [00 00 00 01][NALU] ...
```

* **Telemetry prefix.** Everything before the first start code, if
  anything, is a JSON object stamped by the sender:
  `{"cap":<ms>,"snd":<ms>}` where `cap` is the capture timestamp and `snd`
  the send timestamp, both milliseconds since the Unix epoch on the
  sender's clock. Receivers MUST tolerate its absence and MUST ignore
  unknown fields; it exists only for latency measurement (combined with the
  clock offset from section 8.1). Senders SHOULD include it.
* **Start codes are always 4 bytes** (`00 00 00 01`). Senders MUST NOT emit
  3-byte start codes; receivers MAY therefore split on the 4-byte pattern
  only. (A receiver that also handles 3-byte codes works today by accident;
  do not rely on it in either direction.)
* **Keyframes carry their parameter sets.** Every H.264 IDR frame MUST be
  prefixed with SPS and PPS NALUs. Every HEVC IDR frame MUST be prefixed with
  VPS, SPS, and PPS NALUs. Non-keyframes carry picture data (plus optional
  SEI, which receivers MAY skip).
* All slices of one picture MUST travel in one wire frame; receivers SHOULD
  decode each wire frame as one sample.
* **No presentation timestamps** cross the wire. The stream is low-latency
  (no B-frames in the official sender); receivers display frames in arrival
  order, as fast as they arrive.

### 5.2 Stream changes

The encoded video size is chosen by the sender and MAY differ from the
panel size announced in `hello` (the official sender offers reduced-scale
quality presets). Receivers MUST take the video dimensions from the SPS,
never from `hello`.

When the stream changes size (device rotation, quality change), the sender
simply starts sending frames with new parameter sets. Receivers MUST detect the
parameter-set change, rebuild their decoder, and discard buffered frames
from the old format.

### 5.3 Keyframe recovery

A receiver that cannot decode (it joined mid-GOP, lost its decoder, or
resumed from background) requests a keyframe with the `kf` control message
(section 6.1). The sender MUST respond by making the next transmitted frame
an IDR (with SPS/PPS, per 5.1). Senders SHOULD also send an IDR unprompted
whenever a connection is (re)established, including replaying the last
captured frame if the screen is static and the capturer produces nothing.

### 5.4 ProRes frames (additive, `hello.features` `"proresLT"`)

An intra-only alternative to the Annex B stream, for lower latency where the
transport has the bandwidth. On the reference pair (M4 Pro hardware ProRes
engine, iPad hardware decode, USB 3 cable), a ProRes LT frame encodes in about
3 ms against 15–18 ms for HEVC. Frames are 130–830 KB at 2420×1668, against a
few KB for HEVC.

```
{"cap":<ms>,"snd":<ms>,"prores":"apcs","w":<px>,"h":<px>}  00  <ProRes frame>
```

* **Header.** A JSON object, then exactly one 0x00 byte.
  - `cap` and `snd` mean what they mean in 5.1. `cap` is the sender's clock
    immediately before the frame was handed to the encoder.
  - `prores` (string) is the frame's FourCC: `"apcs"` is ProRes 422 LT,
    the only one the reference sender sends to a `proresLT` receiver.
  - `w` and `h` (integers) are the encoded size in pixels. ProRes frames
    carry no parameter sets, so receivers MUST take the size from here.
* **Body.** Everything after the 0x00 is one ProRes frame, exactly as the
  encoder produced it. Every frame is self-contained: there are no
  keyframes, parameter sets or inter-frame dependencies.
* **Recognising one.** The 0x00 makes a ProRes frame video under the
  section 4 demux. A receiver tells it from an Annex B frame by parsing
  the JSON before the first 0x00 within the payload's first 256 bytes: a
  `prores` key means ProRes. An Annex B telemetry prefix never has one.
* **Codec choice, an exception to 6.5** ("take the codec from
  `streamConfig`"). `streamConfig.codec` keeps naming
  the stream's Annex B codec (HEVC or H.264), and ProRes frames are
  recognised per frame.
  - A sender MAY switch from ProRes to that codec mid-session, for example
    after an encoder error or when the transport changes. After switching,
    it MUST NOT return to ProRes in the same session, and its first Annex B
    frame MUST be an IDR.
  - Receivers MUST keep their Annex B decoder state separate from ProRes
    decoding, so they can take that switch at any frame.
  - `streamConfig.framesPerSecond` is the stream's ceiling either way.
* **Gating (normative).**
  - A sender MUST NOT send ProRes frames unless the receiver's
    `hello.features` contains `"proresLT"` (6.4).
  - A sender SHOULD send them only over a transport that can carry them.
    Busy content in LT is about 100 MB/s at 120 frames/s. The reference
    sender sends ProRes only over the USB cable, and switches back at once
    if the session leaves it.
* **Size.** The reference sender drops frames over 1,200,000 bytes, and
  switches back after three in a row. LT has not exceeded about 830 KB at
  2420×1668, even on dense content.
* **`kf`.** It needs no action while ProRes frames flow, since each one is
  decodable on its own. A sender still honours it for the Annex B stream
  it may switch to.

## 6. Control messages

Control messages are JSON objects encoded as UTF-8, each in its own frame
(section 3), each with a **`type`** field holding a string discriminator.
All other fields are type-specific.

Two rules make the protocol evolvable, and both are **normative**:

* **Unknown `type` values MUST be ignored** (logging is fine, but at most
  once per type, not per message: input types arrive at hundreds of
  messages per second). A newer peer may send types this implementation
  predates; that is normal, not an error.
* **Unknown fields on a known type MUST be ignored**, and optional fields
  MUST be tolerated when absent. New fields are added without a version
  bump.

An unparseable control payload (not JSON, or no `type`) MUST be ignored,
not treated as fatal.

Numbers are JSON numbers; nothing distinguishes int from float on the wire.
Coordinates use the conventions of section 7.

### 6.1 Receiver to sender

| `type` | Since | Fields | Purpose |
|---|---|---|---|
| `hello` | pv 1 | `pixelsWide`, `pixelsHigh`, `scale`, `device`?, `id`?, `pv`?, `displayMaxFrameRate`?, `videoCaps`?, `panel`?, `features`?, `brightness`?, `audioPort`?, `audioToken`? | Identify the panel and receiver video capabilities; (re)sent on connect and whenever the panel changes |
| `ping` | pv 1 | `t` | Liveness + clock sync probe |
| `touch` | pv 1 | `phase`, `x`, `y`, `t`?, `button`? | Finger input |
| `scroll` | pv 1 | `dx`, `dy`, `phase`? | Two-finger scroll |
| `pencil` | pv 3 | `phase`, `x`, `y`, `pressure`, `azimuth`, `altitude`, `rotation`, `t`?, `pred`? | Stylus input |
| `proximity` | pv 3 | `entering`, `x`, `y`, `tool`? | Stylus hover enter/leave |
| `magnify` | pv 3 (additive) | `phase`, `m` | Two-finger pinch |
| `rotate` | pv 3 (additive) | `phase`, `rotation` | Two-finger rotation |
| `touches` | pv 3 (additive) | `phase`, `points` | Raw multi-touch for touch passthrough |
| `gesture` | pv 3 (additive) | `action` | Ask for a system action |
| `kf` | pv 1 | none | Request an IDR (section 5.3) |
| `stats` | pv 1 | free-form | Receiver-side telemetry for the sender's log |
| `sleeping` | pv 2 | none | Device locked; session ends, reconnect on wake expected |
| `closing` | pv 2 | none | App quit; session ends for good |
| `brightness` | pv 3 (additive) | `value` | The panel's brightness changed on the device (6.9) |

**`hello`** MUST be the first message a receiver sends on every new
connection, because the sender sizes its virtual display from it and can do
nothing before it arrives.

* `pixelsWide`, `pixelsHigh` (int): **deprecated**, superseded by `panel`
  (section 6.7) and removed at the next `pv` bump. The desktop the receiver
  wants, as pixels of a 2x desktop, in the **current orientation**
  (portrait swaps them). On iOS these are the physical pixels of the
  app's window (the whole panel when it fills the screen); the Mac
  receiver sends its point size x 2, which is its physical pixels only on
  a Retina panel. A sender that receives a valid `panel` ignores them.
* `scale` (number): **deprecated** with them. The device's UI scale
  factor (2 or 3 on Apple hardware, at least 2 from the Mac receiver).
  Senders MUST NOT size the desktop from it; use `panel.scale`.
* `panel` (object, optional): facts about the panel in its current
  orientation, from which the sender decides the desktop (section 6.7).
  Additive at `pv` 3, no bump.
* `device` (string, optional): device kind for UI text, `"iPhone"` or
  `"iPad"` from the official receiver. Free-form.
* `id` (string, optional): stable per-install UUID. MUST match the Bonjour
  TXT `id`. Senders use it to recognize the same physical device across
  transports and renames.
* `pv` (int, optional): the receiver's protocol version. **Absent means
  1** (every pre-handshake install).
* `cursorPort` (int, optional): a UDP port on the receiver that accepts
  cursor datagrams (section 6.3). Present only while that listener is
  actually bound. Absent means the receiver takes cursor positions over
  TCP only. Additive at `pv` 3, no bump.
* `addrs` (array of strings, optional): every IP address the receiver is
  reachable on (section 6.4). Link-local IPv6 entries carry no zone id.
  The receiver SHOULD re-send `hello` when this set changes (a cable
  plugged mid-session creates the interface the sender must probe).
  Additive at `pv` 3, no bump.
* `maxEncodeWide` / `maxEncodeHigh` (int, optional): the receiver's decode
  ceiling in pixels (section 6.5) — the largest stream it can sustain,
  independent of the panel size it announced. Additive at `pv` 3, no bump.
* `displayMaxFrameRate` (int, optional): the highest rate the physical display
  can present. This is a display fact, not a decoder guarantee. Absent means
  the legacy sender default of 60 FPS.
* `videoCaps` (array, optional): codec-specific decoder/presentation envelopes
  (section 6.5). Absent means the legacy H.264 contract. Additive at `pv` 3,
  no bump.

A receiver MUST re-send `hello` on the live connection whenever its
announced dimensions change (rotation, a fold, a window resize). The
sender rebuilds the display in response; the official sender rebuilds
25 ms after a lone change (hellos within those 25 ms count as the same
change) and, for a burst (a change within 500 ms of the previous one),
waits until 150 ms after the last so it settles into one rebuild. It
replies to *every* `hello` with a fresh `welcome` (receivers treat
repeats idempotently).

**`ping`** carries `t` (number): milliseconds since the Unix epoch on the
receiver's clock. The sender MUST reply with `pong` echoing `t` (section
6.2, 8.1). Receivers SHOULD ping every ~2 s; see section 8.2 for why this
cadence is load-bearing.

**`touch`** carries `phase` (string): one of `"began"`, `"moved"`,
`"ended"`, `"cancelled"`; `x`, `y` (numbers): normalized position (section
7); `t` (number, optional): the event timestamp expressed **in the
sender's clock** (the receiver adds its measured clock offset before
stamping, so the sender can compute input latency without its own sync).
Senders MUST tolerate an absent `t` (it is omitted until the offset is
known). `button` (string, optional, additive at `pv` 3): `"left"` (the
default when absent) or `"right"`. It is read on `"began"`; the rest of that
press follows the button it began with. A receiver MUST NOT send `button`
unless `welcome.input` contains `"button"` (an older sender ignores the field
and would turn a secondary click into a primary one). The official receiver
sends `"right"` for a press held still for 0.5 s and released without moving,
and for a two-finger tap. With a sender that lists both `"button"` and
`"scrollPhase"` it also treats one finger like a touchscreen: dragging right
away sends phased `scroll` (the pointer is first moved to where the finger
landed), and only a drag that starts after a 0.5 s hold sends a
`"began"`/`"moved"`/`"ended"` press, for selecting and dragging.

**`scroll`** carries `dx`, `dy` (numbers): scroll deltas in **video
pixels** (section 7) with **natural-scrolling sign** (content follows the
fingers: fingers moving down produce positive `dy` and the scrolled content
moves down). `phase` (string, optional, additive at `pv` 3) makes the
scroll behave like a trackpad's: `"began"`, `"changed"`, `"ended"` while
fingers are down, then `"momentumBegan"`, `"momentumChanged"`,
`"momentumEnded"` while the content coasts after a flick. Each carries
`dx`/`dy` (0 on the ending phases). The receiver generates momentum, since
it has the real finger velocity; the official one decays it by 0.96 per
1/60 s and stops below 0.3 points per frame, and a new touch ends it with
`"momentumEnded"`. Senders map phases to the platform's trackpad scroll
phases and SHOULD close an open phase themselves if the receiver goes away
mid-gesture. A receiver MUST NOT send `phase` unless `welcome.input`
contains `"scrollPhase"`; without it, `scroll` is a plain delta.

**`pencil`** (pv 3) carries `phase` (string): `"down"`, `"move"`, `"up"`,
or `"hover"`; `x`, `y`: normalized position; `pressure` (number): 0 to 1;
`azimuth`, `altitude` (numbers): stylus orientation in radians (altitude
pi/2 = perpendicular to the screen); `rotation` (number): barrel roll in
radians (`UITouch.rollAngle`, Apple Pencil Pro on iPadOS 17.5+; 0 when the
stylus reports none); `pressure` spans the stylus's whole range (force over
the maximum possible force); `t`: as in `touch`. A `"move"` while the pen
is up is a hover move. `tool` (string, additive): `"pen"` or `"eraser"`,
absent meaning pen; see `proximity`.

`pred` (bool, additive): `true` on a *predicted* sample: where the
receiver's OS expects the stylus to be shortly (UIKit's
`predictedTouches(for:)`), not where it was measured. Absent means measured.
- **Receivers** send at most one per real `"move"` event, after that event's
  measured samples, and only while the pen is down: never on `"down"`,
  `"up"` or `"hover"`. The official receiver sends them only when the user
  turns on "Predict Pencil strokes", which is off by default.
- **Senders** inject a predicted sample like any other move. A drawing app
  can't take ink back, so a wrong prediction stays as a small overshoot
  (measured 1.4 pt median and 4.3 pt p95 at one 120 Hz frame ahead). Senders
  SHOULD leave predicted samples out of input-latency telemetry: their `t` is
  a send time like any sample's, but the position is ahead of it.
- **An older sender** ignores the field and draws the sample as an ordinary
  move, which is the same behaviour.

**`proximity`** (pv 3) carries `entering` (bool) and the normalized `x`,
`y` where the stylus entered or left hover range, and optionally `tool`
(`"pen"` or `"eraser"`). The sender reports the tool to the platform the way
a tablet does when its pen is turned over: an exit for the old end and an
entry for the new one, so drawing apps switch to their eraser. A `proximity`
`entering` with a different `tool` while already in range is such a flip; a
flip never happens mid-stroke. A receiver MUST NOT send `tool` unless
`welcome.input` contains `"eraser"`.

**`magnify`** (additive at `pv` 3) carries `phase` (string): `"began"`,
`"changed"`, `"ended"` or `"cancelled"`, and `m` (number): the relative
scale change since the previous message (a pinch from scale 1.0 to 1.1 is
`m` = 0.1; the product of all `1 + m` equals the pinch scale), the
semantics of `NSEvent.magnification`. The sender applies it to whatever
sits under the pointer, so receivers move the pointer to the pinch first
(a `touch` `"moved"`). A receiver MUST NOT send `magnify` unless
`welcome.input` contains `"magnify"`; an older sender would drop it.

**`touches`** (additive at `pv` 3): raw multi-touch for *touch passthrough*,
where the sender delivers the fingers to an app as real touches instead of
interpreting them (the macOS sender injects them into a Chrome tab running
with the DevTools port, as trusted touch events). `phase` (string):
`"began"` (a finger was added), `"moved"`, `"ended"` (a finger lifted) or
`"cancelled"` (abort the gesture); `points` (array): every finger still
down after this change, each `{id, x, y, r, f}` with a small integer `id`
stable for the gesture, normalized `x`/`y`, contact radius `r` in points and
force `f` 0..1; empty after the last lift. A receiver sends a whole gesture
as `touches` or none of it, decided when its first finger lands, by
`touchRegions` (below), and runs no local gesture rules on it. A receiver
MUST NOT send `touches` unless `welcome.input` contains `"touches"`.

**`rotate`** (additive at `pv` 3) carries `phase` (string): `"began"`,
`"changed"`, `"ended"` or `"cancelled"`, and `rotation` (number): degrees
since the previous message, counterclockwise positive, the semantics of
`NSEvent.rotation`. It may run alongside `magnify` (one two-finger
gesture). Receivers SHOULD hold it back until the fingers have turned about
10°, so a pinch does not also rotate. A receiver MUST NOT send `rotate`
unless `welcome.input` contains `"rotate"`.

**`gesture`** (additive at `pv` 3) carries `action` (string): one of the
names the sender listed in `welcome.actions`. The name says what, never
which keys: each sender decides how. Defined names: `"missionControl"`,
`"appExpose"` (the front app's windows), `"showDesktop"`, `"apps"` (the app
launcher), `"spotlight"`, `"spaceLeft"`, `"spaceRight"` (previous / next
Space on the receiver's display). Senders MUST ignore names they don't know.
A receiver MUST NOT send `gesture` unless `welcome.input` contains
`"gesture"`, and SHOULD offer only the listed actions.

**Pencil fallback (normative):** a receiver MUST NOT send `pencil` or
`proximity` to a sender whose `pv` is below 3; it MUST degrade the stylus
to `touch` events instead. (An old sender would ignore the unknown types
and the stylus would go dead; the fallback keeps it usable.)

**`stats`** is free-form telemetry the sender only logs, so both ends stay
diagnosable from one log file. The official receiver sends it every ~5 s
with fields like `transport`, `fps`, `mbps`, `e2e50`, `e2e95`, `enc50`,
`rtt`, `stalls`, `dec50`, `ph50`, `ph95`, `offsetKnown`. No field is
normative; senders MUST accept any object.

**`sleeping`** and **`closing`** let the
sender distinguish "device locked, it will come back" (keep listening for a
wake, tear the display down in the meantime) from "user quit the app" (end
the session, stop redialing). Both are courtesy messages sent best-effort
right before the receiver closes the connection; senders MUST NOT rely on
receiving them (a cut cable produces neither).

### 6.2 Sender to receiver

These ride the same connection as video and MUST satisfy the demux rule of
section 4.

| `type` | Since | Fields | Purpose |
|---|---|---|---|
| `pong` | pv 1 | `t`, `mt` | Clock-sync reply |
| `ping` | pv 1 | `drops`?, `encDrops`?, `netDrops`?, `pending`?, `inp50`?, `inp95`?, `capFps`? | Liveness + sender health |
| `cursor` | pv 1 | `x`?, `y`?, `v` | Cursor position/visibility |
| `cursorImg` | pv 1 | `nw`, `nh`, `ax`, `ay`, `png` | Cursor sprite |
| `welcome` | pv 2 | `pv`, `min`, `input`?, `actions`? | Sender's side of the version handshake |
| `updateRequired` | pv 2 | `target`, `store`, `message` | Peer must update to continue |
| `streamConfig` | pv 3 (additive) | `codec`, `width`, `height`, `framesPerSecond` | Selected video operating point |
| `power` | pv 3 (additive) | `action` | Ask the receiver to power off (6.6) |
| `touchRegions` | pv 3 (additive) | `include`, `exclude` | Where a touch is passed through (receivers that ask in `hello.features`) |
| `brightness` | pv 3 (additive) | `value` | Set the receiver panel's brightness (6.9) |

**`pong`** echoes the `t` from the receiver's `ping` unchanged and adds
`mt`: milliseconds since the Unix epoch on the sender's clock at the moment
of the reply. See section 8.1.

**`ping`** (sender-to-receiver) is primarily a liveness beat (section
8.2). The official sender piggybacks send-side health counters on it for
the receiver's performance overlay: `encDrops`/`netDrops` (frames dropped
at the encoder / network stage), `drops` (legacy combined counter, superseded
by `encDrops`), `pending` (in-flight sends), `inp50`/`inp95` (input latency
percentiles, ms), `capFps` (capture rate). All fields optional,
informational only. Note the asymmetry: the receiver's `ping` solicits a
`pong`; the sender's does not.

**`cursor`**: `v` is 1 (visible) or 0 (hidden). When visible, `x`, `y`
give the normalized position (section 7); when hidden they MAY be absent.
The cursor rides the control path rather than being baked into the video
so it moves at input rate, not at video latency; the official sender emits
up to 120 updates/s, deduplicated by movement threshold. Receivers without
cursor rendering MAY ignore both cursor messages.

**`cursorImg`** delivers the current cursor sprite: `png` is the base64 of
a PNG (kept under 24000 bytes pre-encoding, see section 4); `nw`, `nh` are
the sprite's width/height **normalized to the display size**, so the
receiver can scale it without knowing the sender's HiDPI factor; `ax`, `ay`
are the hotspot **normalized within the sprite** (0..1 of its own size).
Sent when the sprite changes and re-sent after reconnects.

### 6.3 Cursor side channel (UDP)

Cursor positions share the TCP connection with video frames of several
hundred KB. Over WiFi one late frame holds every cursor update queued
behind it (head-of-line blocking), and the cursor stutters while the video
is fine. The side channel moves the position messages, and only those, onto
UDP where a lost or late datagram costs nothing: the next one supersedes it.

* **Capability-gated and optional.** A receiver that offers it binds a UDP
  listener (the official receiver uses TCP port + 1, so 9001 by default)
  and advertises the port as `hello.cursorPort`. A sender that sees no
  `cursorPort`, or cannot reach it, MUST keep sending `cursor` over TCP.
  Either side may lack the feature with no loss beyond cursor smoothness.
* **Bindings.** WiFi/LAN only. usbmuxd (section 2.2) tunnels TCP streams
  and cannot carry UDP; a sender on the USB binding MUST ignore
  `cursorPort`. The sender dials the same host the TCP connection reached.
* **Datagram format.** One datagram is one `cursor` message (section 6.2)
  as UTF-8 JSON, without the 4-byte length prefix, plus `s` (unsigned
  integer): a sequence number that starts at 1 and increments by one per
  datagram sent, e.g. `{"type":"cursor","x":0.4210,"y":0.7735,"v":1,"s":88}`.
  Nothing but `cursor` messages travel here; `cursorImg` stays on TCP
  because a sprite must arrive intact.
* **Sequence semantics.** The receiver keeps the highest `s` seen and MUST
  drop any `cursor` message — datagram or TCP frame — whose `s` is not
  greater than it (UDP reorders, and around a path switch a TCP frame
  queued behind video can arrive after a newer datagram). The sequence is
  per TCP session: it restarts when the TCP connection is (re-)established
  and runs across both paths. The receiver resets its tracker on every new
  TCP connection and on every new UDP flow, and accepts datagrams only
  from the most recently seen flow. A TCP `cursor` frame without `s` (an
  older sender) applies unconditionally.
* **Delivery confirmation.** `.ready` on a UDP socket proves only a local
  route — a firewalled port would swallow the cursor silently. On the
  first accepted datagram of a flow the receiver sends `cursorAck` (a
  control message with no other fields) over TCP. Until it arrives the
  sender MUST keep mirroring every position onto TCP (same `s`, so the
  receiver deduplicates); if no ack arrives within a few seconds the
  sender SHOULD drop the UDP flow and stay on TCP. A receiver that stops
  listening mid-session SHOULD re-send `hello` without `cursorPort` to
  withdraw the offer.
* **Mixing.** A sender MAY switch between UDP and TCP for `cursor` at any
  time. Both deliver into the same cursor state on the receiver.
* **Firewall note.** A receiver offering the channel now also listens on
  UDP (port + 1 for the official receiver). The official Mac receiver
  therefore needs UDP 9001 open in addition to TCP 9000.

### 6.4 Cable upgrade (`hello.addrs`)

A Mac-to-Mac cable — Thunderbolt/USB4 (Thunderbolt Bridge) or plain USB-C
on recent macOS (host-to-host networking, gated by the "allow accessory"
consent on each Mac) — appears as a network interface on both ends. It is
always the better path than WiFi, but nothing guarantees a Bonjour dial
lands on it: mDNS resolution under an interface-restricted dial can stall,
and an unrestricted dial races all resolved addresses and often keeps
WiFi.

`hello.addrs` closes the gap. A receiver that can carry a session over a
host-to-host cable (today: a Mac — a cabled phone reaches the sender over
usbmuxd instead, and a phone's advertised WiFi address would only invite
a false "upgrade" onto a path that still crosses its radio) lists the
addresses it is reachable on; a sender whose live TCP session runs over WiFi SHOULD
periodically probe those addresses (link-local IPv6 re-scoped to each of
its own plausible interfaces) with WiFi forbidden, and on the first probe
that connects over a non-WiFi path, move the session onto it: the probe
connection simply becomes the session connection, and the receiver's
newcomer handling (a newcomer proves itself with bytes before it may
replace a live session) swaps it in cleanly. The abandoned WiFi socket is closed
by the sender. A sender already on a wired path, or on the USB (usbmuxd)
binding, does not probe.

The upgrade is one-way by design. When the sender judges that a session
rides the direct host-to-host cable — a wired path, to a link-local peer
address (fe80::/10 or 169.254/16), on a receiver class that can be cabled
(today: a Mac; all three conditions, since link-local peers also occur on
bridged or DHCP-less LANs where no cable joins the two machines) — it
SHOULD treat the death of that connection as intent and end the session
rather than redial over WiFi: pulling the cable is how a person
deliberately ends a session, and a WiFi fallback would resurrect what
they just closed. Every other session death keeps the reconnect loop: a
radio drop is never intent, and a routed wired path (a docked sender
streaming to a receiver on WiFi) going quiet says nothing about a cable.
Once a sender decides to redial, the dial's own failures follow the
normal reconnect rules — only the death of the live cable connection
itself is intent.

**`welcome`**: the sender's `pv` and `min` (the oldest receiver `pv` it
still supports). Sent in response to every `hello`. A receiver whose own
`pv` policy is not met by the sender (`welcome.pv < ` its minimum) is the
only party that can detect an outdated sender and SHOULD tell its user to
update the sender. A receiver that never gets a `welcome` at all is talking
to a pre-pv-2 sender and MUST assume sender `pv` 1.

`input` (array of strings, optional, additive at `pv` 3): input features the
sender handles beyond the `pv` baseline. Absent means none. Receivers MUST
ignore names they don't know and MUST NOT use a feature the sender didn't
list. Defined names: `"button"` (`touch.button`, section 6.1),
`"scrollPhase"` (`scroll.phase`, section 6.1), `"magnify"` (`magnify`,
section 6.1), `"gesture"` (`gesture`, section 6.1).

`actions` (array of strings, optional, additive at `pv` 3): the `gesture`
actions this sender can perform, in the order it suggests showing them.

**`updateRequired`**: the sender declares the pairing unsupported until the
receiver updates. `target` names the end that must act (`"ios"` today),
`store` is a platform-appropriate update URL, `message` is user-facing
prose. Receivers SHOULD surface it prominently and stop expecting video —
but MUST NOT depend on the video actually stopping: the official sender
currently keeps streaming after sending it and relies on the receiver to
block its own UI. At `pv` 3 this is only sent when
`hello.pv < welcome.min`, which never happens while `min` is 1; the
machinery exists so a future floor raise degrades into a clear message
instead of a silent failure.

**`touchRegions`** (additive at `pv` 3) tells a receiver where a touch is
passed through as a real touch (see `touches`): `include` and `exclude`
(arrays of `[x, y, w, h]`, normalized to the receiver's display, top-left
origin). A point is passed through when it lies in an `include` rect and in
no `exclude` rect (a window in front). Sent when the regions change; an
empty `include` means nothing is. A sender MUST NOT send it unless the
receiver's `hello.features` contains `"touchRegions"`. The sender re-checks
at the start of each passed-through gesture and drops it if the regions
were stale, then sends fresh ones.

`hello.features` (array of strings, additive): what the receiver asks the
sender for. Defined:

- `"touchRegions"`: send `touchRegions`.
- `"p3Video"`: the receiver presents a Display P3 stream exactly, so the
  sender may make its display, capture and stream Display P3 for a receiver
  whose `hello.gamut` is `"p3"`.
- `"proresLT"`: the receiver can decode ProRes 422 LT frames (section 5.4)
  at stream rate, so the sender may send them. The official iOS receiver
  announces it only on its Metal display path, and only when the device
  decodes ProRes LT in hardware (`VTIsHardwareDecodeSupported`).

Absent means nothing extra. A receiver that changes `p3Video` mid-session
reconnects, because the sender fixes a display's colours when it creates it.

`hello.gamut` (string, additive): `"p3"` or `"srgb"`, the panel's colour gamut.
`hello.panelMillimeters` (array of 2 numbers, additive): the panel's physical
size in the current orientation; the sender uses it when the OS accepts it.

`streamConfig.colorSpace` (string, additive): `"displayP3"` or `"sRGB"`, what
the stream's (untagged) values are. A receiver presenting P3 switches to it
only when the stream says so.

**`streamConfig`** announces the sender's selected video configuration before
the first video frame and again after a reconnect or stream reconfiguration.
`codec` is a lowercase token (`"h264"` or `"hevc"`); `width` and `height` are
encoded pixels; `framesPerSecond` is the maximum submission rate. Receivers MUST ignore
unknown fields. A receiver that gets video without `streamConfig` MUST assume
the legacy H.264 stream. A sender MUST NOT select a non-H.264 codec unless the
receiver affirmatively advertised it in `videoCaps`.

### 6.5 Video capabilities and legacy decode ceiling

Each `hello.videoCaps` entry is an object with a required lowercase `codec`
token and these optional positive integer limits:

| Field | Meaning |
|---|---|
| `maxWidth`, `maxHeight` | Maximum encoded raster for that entry |
| `maxFrameRate` | Maximum stream rate for that entry |
| `maxPixelsPerSecond` | Maximum encoded pixel throughput for that entry |

All limits present in one entry apply **together**. Multiple entries for the
same codec are alternative supported envelopes; they are not maxima that may
be freely combined. Unknown codecs and fields MUST be ignored. The sender
intersects a receiver entry with its own encoder constraints and the requested
desktop/quality policy, then reports the result with `streamConfig`.

Every official receiver advertises H.264. A receiver with a hardware HEVC
decoder also advertises HEVC: the Mac receiver up to 5120×2880 at 60 FPS, the
iOS receiver up to its window's long side on either axis at 60 FPS, within any
decode budget. HEVC is additive: a peer that ignores the new capability keeps
H.264.

Codec choice is the sender's, with no user setting. The official sender picks
HEVC whenever the receiver offers it and the sender can create a hardware
HEVC encoder at the stream size (Apple silicon today), and H.264 otherwise.
If the HEVC encoder fails later, the sender falls back to H.264 for the rest
of that session. On a reconnect it neither announces nor sends HEVC until the new
connection's `hello` offers it. Receivers MUST take the codec from
`streamConfig`, not from the bitstream.

The current H.264 sender also enforces the High@L5.2 frame-size and
macroblock-rate limits locally. For a 16:9 5K source that codec rule selects
4096×2304 at 55 FPS; it is not a receiver-model or 5K-iMac exception. The
HEVC raster is bounded by the receiver's HEVC entry instead, so a 5K source
goes out at 5120×2880 when both peers offer HEVC. `framesPerSecond` stays a
ceiling: the encoder's real throughput decides the delivered rate.

`hello.maxEncodeWide` / `maxEncodeHigh` is the legacy H.264 decode ceiling:

`hello.pixelsWide/High` sets the desired desktop size, and without further
information it also sets the stream size — but a big panel says nothing
about the decoder behind it. Measured end to end, H.264 hardware decode
stops below 5120 pixels wide on every Mac tested, current models
included: a 5K panel asking for a 5K H.264 stream gets a session the
receiver cannot sustain, which degrades confusingly instead of failing
cleanly.

Both fields are optional and additive (no `pv` bump). A receiver MAY
advertise the largest stream, in pixels, it can actually decode at
frame rate; a sender that understands the fields SHOULD, when the
stream it would encode exceeds the ceiling, scale the stream down to fit
inside it, preserving aspect. The sender MAY then size the desktop to
that stream instead of the announced panel, so capture is 1:1 and the
picture is scaled only once, on the receiver; the reference sender does
(#322). Receivers need no change either way: `streamConfig` announces
the stream, and the desktop size is the sender's choice. A ceiling the stream already fits inside changes
nothing, and a receiver that omits the fields gets the previous
behavior (stream size follows the announced pixels and the sender's
quality setting). Derive advertised ceilings from measured playback: a
decode session that merely creates successfully proves nothing.

All limits, `videoCaps` and the legacy ceiling alike, are the raster as
presented **in the current orientation**. A receiver that rotates MUST
re-send `hello` with its limits swapped (the Mac receiver does for a
portrait display). A square envelope is valid in either orientation.

During migration, a receiver MAY send both the legacy ceiling and
`videoCaps`. For H.264, a sender that understands both MUST satisfy both. The
legacy ceiling does not limit HEVC. Receiver limits do not replace sender
validation: the sender must independently check that its encoder accepts the
selected codec's raster and rate.

### 6.6 Power actions (`hello.power`)

A receiver used only as a screen often has no keyboard or mouse, so the
sender can ask it to power off.

* A receiver that can carry out power actions lists them in its `hello`:
  `"power": ["shutdown"]`. It lists them **only on a session it would
  obey them on**, and re-evaluates on every `hello`; absent means none.
  Senders MUST NOT offer an action the current `hello` does not list.
* The sender sends `{"type":"power","action":"shutdown"}`.
* **Gate (normative).** Until the stream is authenticated, a receiver
  MUST accept `power` only on a session that rides the direct host-to-host
  cable, judged from its own side of the accepted connection: the path
  uses no WiFi, cellular or loopback interface, the remote address is
  link-local (`169.254/16` or `fe80::/10`), and the local interface
  carrying the path holds no routable address (every Ethernet segment has
  `fe80` addresses; only the host-to-host link has nothing else). Nothing
  the sender sends can change this. A `power` message on any other session
  MUST be ignored. Known gap: a switch with no DHCP server and no IPv6
  router looks the same as the cable.
* The message says **what**, the receiver decides **how** (the official
  macOS receiver sends loginwindow `kAEShutDown`; a Linux receiver might
  call `systemctl poweroff`). It powers off right away, without a
  confirmation on the receiver; the sender confirms with its user first.
* Before powering off, the receiver SHOULD announce `closing` (6.1) so the
  sender ends the session instead of redialing.
* Receivers that cannot power the device off (iOS, iPadOS) never list it.

### 6.7 Panel facts (`hello.panel`)

The **sender decides the size of the extended desktop**: the user's
keyboard and mouse are on the sender, so the user's choice lives there.
The receiver reports facts only:

```json
"panel": { "pixelsWide": 5120, "pixelsHigh": 2880, "scale": 2, "pointsWide": 2560, "pointsHigh": 1440 }
```

All values describe the panel in its **current orientation** (portrait
swaps every pair).

* `pixelsWide`, `pixelsHigh` (int, required): the **physical** pixels the
  receiver can light up 1:1, minus any strip it never shows (the menu-bar
  strip beside a notch). No stream needs to be larger. This is not the
  backing store of a scaled mode: a 5K Mac at "More Space" (3200x1800
  points) renders 6400x3600 pixels but still reports 5120x2880.
* `scale` (number, required): the device's real backing scale: 1 on a
  non-Retina Mac, 2 on Retina Macs and iPads, 3 on most iPhones. MAY be
  fractional. A fact, not a request.
* `pointsWide`, `pointsHigh` (int, optional, both or neither): the desktop
  size the receiver itself currently runs (a Mac's "looks like" display
  setting). Absent means the receiver has no such setting.

A receiver that runs in a window smaller than its screen (iPad Split View
or Stage Manager, one half of a foldable's split) reports that window's
pixels, and a foldable reports the screen it is currently on.

The receiver MUST re-send `hello` whenever any `panel` value changes
(rotation, a fold or unfold, a window resize, a display-mode change on a
Mac), even if the deprecated fields did not change.

A sender uses `panel` only when `pixelsWide/High` are integers of at least
2, `scale` is a finite number above 0, and `pointsWide/High` are both
absent or both integers of at least 2. Otherwise it ignores the whole
object (never part of it) and falls back to the deprecated fields. A
malformed `panel` MUST NOT fail the `hello`.

What the official sender builds from it (non-normative): a 2x desktop for
`scale` 1.5 and above, else 1x; of `points` when present, else half the
pixels at 2x, else the pixels at 1x. A default desktop larger than the best
stream is shrunk to that stream so capture is 1:1 (6.5); every stream,
mirror included, is bounded by `pixelsWide/High`. A receiver needs no
change for any of this: `streamConfig` announces the stream.

In mirror sessions `panel` only bounds the stream; the desktop is the
sender's own display.

### 6.8 Audio side channel (`hello.audioPort`)

Additive at `pv` 3: the sender's system sound, played on the receiver. In
the official Mac sender this is whatever plays to the "iPad (OpenDisplay)"
Core Audio output device (`tools/audio-driver`). The device applies the
Mac's volume and mute before samples leave the Mac, so the Mac's own volume
controls set the level.

* **Announcing it.** A receiver that can play sound listens on its own TCP
  port and puts it in `hello`:
  - `audioPort` (integer): the official receivers use the main port + 2,
    so 9002;
  - `audioToken` (string): fresh per receiver start.

  A sender MUST NOT dial the port unless both are present. Audio has its own
  connection so a sample block never waits behind a large video frame on
  the main one (ProRes frames reach 830 KB; 5.4).
* **Reaching it.** The sender dials the port the same way it reaches the
  main port: over usbmux on the USB cable, at the same address on Wi-Fi.
* **Framing.** As in section 3: 4-byte big-endian length, then the
  payload.
  - The first frame is JSON:
    `{"type":"audioHello","rate":48000,"channels":2,"format":"s16le","token":"<audioToken>"}`.
    A receiver MUST close the connection if the token isn't the one in its
    current `hello`, or if it can't play the format.
  - Every later frame is one audio block: a 16-byte little-endian header,
    then `frames × channels` interleaved signed 16-bit little-endian
    samples.

  | Offset | Field | Meaning |
  |---|---|---|
  | 0 | `magic` u32 | `0x3141444F` (the bytes `O D A 1`) |
  | 4 | `sequence` u32 | +1 per block; a gap means blocks were dropped |
  | 8 | `frames` u32 | sample frames in the block (240 = 5 ms at 48 kHz) |
  | 12 | `captureMsLow` u32 | capture time, sender wall-clock ms modulo 2^32, for latency logs |
* **Playing it (non-normative).** The official receiver uses a pull-based
  output with a bounded jitter buffer:
  - it starts once 40 ms is queued (80 ms over Wi-Fi);
  - above 80 ms (160 ms over Wi-Fi) it drops the *oldest* audio back to the
    start level, rather than flushing it all;
  - an empty queue plays silence.

  The receiver's own volume buttons set its output level. Its `stats` add
  `audioQ` (ms queued), and `audioUnder`, `audioTrim`, `audioGaps` and
  `audioBlocks`, counted from the start of the audio connection.
* **Only one connection at a time.** A receiver accepts one audio
  connection; a newer valid one replaces the old. A sender reconnects if
  the connection drops while the session lives, and closes it when the
  session ends.

Like the rest of the protocol, this channel is unauthenticated. The token
only stops a stray or stale connection from attaching to the wrong session.

### 6.9 Brightness (`hello.brightness`)

Additive at `pv` 3.

* A receiver that can set its panel's brightness puts the current value in
  `hello` as `brightness` (number, 0...1).
* The sender sets it with `{"type":"brightness","value":<0...1>}`.
* The receiver sends the same message back when the brightness changes on
  the device itself, so both ends show one value. It MUST NOT echo a value
  the sender just set.
* A sender MUST NOT send `brightness` to a receiver whose `hello` had none.

The official Mac sender (non-normative) moves it with the Mac's
brightness keys while the pointer is on that receiver's display, in steps of
1/16, or 1/64 with Option+Shift, and shows a brightness overlay on that
display.

## 7. Coordinate spaces and units

The most common third-party bug is a unit mismatch, so here is every space
in one table. "Video space" is the decoded video image; its pixel size
comes from the SPS (section 5.2), and it always fills the receiver's
display area (the receiver letterboxes/scales as it sees fit; input is
normalized against the video, not the screen, so this never affects the
sender).

| What | Space | Units | Origin / sign |
|---|---|---|---|
| `hello.pixelsWide/High` (deprecated) | desired desktop | pixels of a 2x desktop | current orientation |
| `hello.scale` (deprecated) | none | UI scale factor | n/a |
| `hello.panel.pixelsWide/High` | physical panel | pixels | current orientation |
| `hello.panel.pointsWide/High` | receiver's own desktop | points | current orientation |
| `hello.panel.scale` | none | real backing scale, may be fractional | n/a |
| `touch.x/y`, `pencil.x/y`, `proximity.x/y` | video | normalized 0..1 | top-left, x right, y down |
| `scroll.dx/dy` | video | **pixels** (not normalized) | natural-scrolling sign |
| `cursor.x/y` | video | normalized 0..1 | top-left |
| `cursorImg.nw/nh` | display | normalized to display width/height | n/a |
| `cursorImg.ax/ay` | sprite | normalized to sprite width/height | top-left of sprite |
| `pencil.azimuth/altitude/rotation` | physical | radians | altitude pi/2 = perpendicular |
| `ping.t`, `pong.t/mt`, telemetry `cap`/`snd`, `touch.t` | wall clock | ms since Unix epoch | see 8.1 for whose clock |

## 8. Time and liveness

### 8.1 Clock synchronization

The receiver measures the clock offset to the sender NTP-style over
`ping`/`pong`:

1. Receiver sends `ping` with `t = t1` (its clock).
2. Sender replies `pong` with the same `t` and `mt` (its clock).
3. Receiver, at arrival time `t2`, computes `rtt = t2 - t1` and
   `offset = mt - (t1 + t2) / 2`.

The official receiver discards samples with `rtt < 0` or `rtt >= 2000` ms,
keeps the last 15, and uses the offset of the **minimum-RTT sample** (the
sample least distorted by queueing). The offset feeds two things: mapping
the video telemetry prefix (`cap`, `snd`) onto the receiver's clock for
end-to-end latency, and stamping `touch.t`/`pencil.t` in the sender's
clock. All of this is measurement plumbing: an implementation that skips it
loses latency numbers and input timestamps, nothing else.

### 8.2 Liveness (normative)

Each end treats prolonged silence as a dead link:

* The official sender reconnects after **more than 5 s** without any bytes
  from the receiver.
* The official receiver drops the connection after **more than 5 s**
  without any bytes from the sender (a static screen produces no video
  frames, so this matters).

Therefore each end MUST transmit *something* at least every ~5 s while the
connection is up. The `ping` messages exist for exactly this; both official
apps send theirs every **2 s**. An implementation MAY use different
timeouts but SHOULD keep the 2 s ping cadence so it stays comfortably
inside its peer's window.

Reconnection policy is the dialing sender's business, not the protocol's.
For the record, the official sender: redials ~1 s after a failure, gives
each dial attempt 5 s (a dial to a withdrawn Bonjour name hangs forever
otherwise), and gives a previously connected device a **10 s grace**
before declaring the session over. It ends sooner when the evidence is
unambiguous: after `closing`, after a few actively refused dials in a row
(reachable device, nothing listening), or when the receiver's Bonjour
service withdraws while the connection is down. `sleeping` also ends the
session, but the sender keeps waiting for the device to come back.

## 9. Session lifecycle

```mermaid
sequenceDiagram
    participant R as Receiver
    participant S as Sender
    Note over R: listen on TCP :9000, advertise (id, pv)
    Note over S: discover via Bonjour, or pick a USB device
    S->>R: TCP connect
    R->>S: hello (panel, scale, id, pv)
    Note over S: size and create the display, start capture
    S->>R: welcome (pv, min) [pv 2+]
    alt hello.pv below welcome.min
        S->>R: updateRequired (target, store, message)
        Note over R: blocking update screen, ignore any video
    else compatible
        S->>R: video frames (IDR first: SPS + PPS + slices)
        S->>R: cursorImg, cursor (as the cursor changes)
        par every 2 s, both directions
            R->>S: ping (t)
            S->>R: pong (t, mt)
            S->>R: ping (sender health)
        end
        R->>S: touch / scroll / pencil / proximity
        R->>S: kf (when decode is lost)
        S->>R: IDR video frame
        R->>S: stats (every ~5 s)
        R->>S: hello with swapped dimensions (rotation)
        Note over S: rebuild display, stream restarts with new SPS/PPS + IDR
    end
    R->>S: sleeping or closing (best-effort)
    Note over R,S: connection closes
```

Rules already stated elsewhere, gathered:

* `hello` first, on every connection (6.1). Video starts only after it.
* First frame after (re)connect is an IDR (5.3).
* Rotation is a re-`hello` on the live connection, not a reconnect (6.1).
* A new inbound connection replaces the current one once it sends bytes
  (section 1).
* Silence over ~5 s is death (8.2); `sleeping`/`closing` are best-effort
  courtesies, absence of them means nothing (6.1).

## 10. Versioning and evolution

Mechanics at a glance (the policy behind them lives in COMPATIBILITY.md):

* `pv` is a single integer, bumped **only when the wire changes**, never
  per release. Current: **3**.
* A peer that advertises no `pv` anywhere (TXT, `hello`, `welcome`) **is**
  protocol 1.
* Each side declares the oldest peer it supports (`welcome.min` on the
  wire; both official apps currently declare 1). `hello.pv < welcome.min`
  triggers `updateRequired`; `welcome.pv` below the receiver's own floor
  triggers a "update the sender" surface on the receiver.
* **Additive changes are free**: new optional fields and new message types
  need no bump, because unknown types and fields MUST be ignored (section
  6). Features that need both ends (like `pencil`) gate on the peer's `pv`
  and degrade below it.
* **Breaking changes are two-phase** (support both, saturate, then raise
  the floor and drop the old path). Never silent.

### State of the wire

| `pv` | Introduced |
|---|---|
| 1 | Baseline: framing, demux heuristic, video format, `hello`, `ping`/`pong`, `touch`, `scroll`, `kf`, `stats`, `cursor`, `cursorImg`, Bonjour TXT `id` |
| 2 | Version handshake: `pv` in `hello` and TXT, `welcome`, `updateRequired`, `sleeping`, `closing` |
| 3 | `pencil`, `proximity`; below pv 3 the receiver degrades stylus to `touch` |
| 3 (additive) | `hello.cursorPort` and the UDP cursor side channel (6.3); optional, no bump |
| 3 (additive) | `hello.videoCaps`, `displayMaxFrameRate`, and `streamConfig` (6.5); legacy peers remain implicit H.264 |
| 3 (additive) | `hello.power` and `power` (6.6); direct cable only |
| 3 (additive) | `hello.panel` (6.7); `pixelsWide/High/scale` deprecated, removed at the next bump |
| 3 (additive) | `hello.features` `"proresLT"` and ProRes frames (5.4), sent only to receivers that announce it; `pencil.pred` (6.1) |
| 3 (additive) | `hello.audioPort`/`audioToken` and the audio side channel (6.8); `hello.brightness` and `brightness` (6.9) |
| 4 (reserved) | Typed frame header replacing the section 4 demux heuristic (two-phase migration) |

---

## Appendix A: Minimal implementations

What a third-party client actually has to do, distilled. MUSTs from the
body of the spec apply; this is the checklist form.

**A minimal receiver** (turn a device into a display, no input):
listen on 9000 (advertise via Bonjour if WiFi discovery is wanted), send
`hello` on connect, send `ping` every 2 s, deframe, apply the section 4
demux, feed video frames to an H.264 decoder honoring section 5 (skip the
telemetry prefix, watch for SPS/PPS changes), send `kf` when decode is
lost, ignore every control message it does not care about. `pong`
handling, stats, cursor rendering, and input are all optional layers on
top. The 74-line `tools/fake-receiver.swift` in this repository is a
working (video-discarding) example of the skeleton.

**A minimal sender**: discover or be told an address, dial 9000, wait for
`hello`, reply `welcome`, encode H.264 per section 5 (4-byte start codes,
SPS/PPS on every IDR, one picture per frame), send an IDR on connect and on
`kf`, send `ping` every 2 s, ignore unknown control types. Input injection
(`touch`, `scroll`, `pencil`) and cursor forwarding are optional layers.

## Appendix B: Implementer's notes (non-normative)

How the official apps fill in the parts the spec deliberately leaves open,
recorded as hints for porters:

* **Sender, display:** macOS `CGVirtualDisplay` (private API) sized from
  `hello`, captured with ScreenCaptureKit, encoded with VideoToolbox in
  real-time mode, no B-frames, periodic keyframes off (IDRs only on demand).
  Linux equivalents that third parties have used: a headless Wayland
  output; on Windows, an indirect display driver.
* **Sender, input:** `CGEvent` for touch-as-mouse and scroll, tablet
  events for pencil.
* **Receiver, decode/present:** VideoToolbox decode into
  `AVSampleBufferDisplayLayer` (or a Metal layer). Android ports use
  `MediaCodec` + `SurfaceView`.
* **USB from non-Mac senders:** libimobiledevice's usbmuxd implementation;
  `iproxy` demonstrates the tunnel. For non-Apple *receivers*, defining an
  analogous binding (e.g. `adb forward tcp:9100 tcp:9000`, the sender dialing
  `127.0.0.1:9100`) is enough. It must be `forward`, not `reverse`: the
  sender dials the receiver.
* The sender logs receiver `stats` lines prefixed `PHONE-STATS`, so one
  log file tells the whole story when debugging a session.
* **ProRes (5.4), in the hz120 fork's Mac sender:** a "Low-latency Pencil"
  setting.
  - It uses the hardware ProRes encoder (`AppleProResHW`), never the HEVC
    engine.
  - It runs only on the USB cable, with the stream and the virtual display
    capped at 110 fps. At a full 120 the iPad's two-refresh display queue
    held one extra frame.
  - A marker file is flushed to disk before each ProRes session. Found at
    launch, it means the last session crashed, and the setting switches off.
  - The iPad decodes with VideoToolbox in hardware into 8-bit `420v` for the
    same Metal renderer as HEVC. The decoder's own output is a 4:2:2 format.
  - Measurements are in `tools/hz120/README.md`.

## Appendix C: Document history

This file is versioned by git; the authoritative change log is
`git log -- PROTOCOL.md`. Substantive revisions:

| Date | Change |
|---|---|
| 2026-08-19 | Initial specification, written against `pv` 3 |
| 2026-08-26 | Additive: `hello.cursorPort` and the UDP cursor side channel (section 6.3) |
| 2026-09-30 | Additive: `hello.power` and `power`, direct cable only (section 6.6) |
| 2026-10-01 | Additive: `hello.panel`, the sender decides the desktop (section 6.7); limits are in the current orientation (6.5); `pixelsWide/High/scale` deprecated |
| 2026-12-03 | Additive: ProRes frames for receivers that announce `hello.features` `"proresLT"` (section 5.4; `streamConfig.codec` keeps naming the Annex B codec it may switch to); `pencil.pred` for predicted stylus samples (6.1) |
| 2026-12-03 | Additive: the audio side channel (6.8, `hello.audioPort`/`audioToken`) and receiver brightness (6.9, `hello.brightness`, `brightness`) |
