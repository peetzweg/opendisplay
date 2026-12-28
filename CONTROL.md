# OpenDisplay control interface

**Version (`v`): 1** &nbsp;|&nbsp; Mac sender only

The Mac sender has a local interface for other apps and scripts on the same
Mac. Through it they can:

* list the devices the sender is showing, with each device's display and
  backlight level;
* set a device's backlight.

It exists for brightness apps and for scripts. A brightness app already
changes the display under the pointer with the brightness keys (see
[#104](https://github.com/peetzweg/opendisplay/issues/104)). With the list
it knows which display is one of OpenDisplay's devices, and with `set` it
can change that one too. The interface is not part of the wire protocol in
[PROTOCOL.md](PROTOCOL.md) and never leaves the Mac. Backlight control itself
is PROTOCOL.md 6.9.

## Endpoint

A Unix domain stream socket:

| App | Socket |
| --- | --- |
| OpenDisplay | `~/Library/Application Support/OpenDisplay/control.sock` |
| OpenDisplay Dev (Debug build) | `~/Library/Application Support/OpenDisplay/control-dev.sock` |

* The folder is mode 0700 and the socket 0600: only processes of the same
  user can connect.
* The socket exists while the app runs. The app removes it at quit, and
  removes a stale one left by a crash at the next start.
* Each app lists only its own devices. A client that wants both connects to
  both and merges the lists.
* A client never starts OpenDisplay. It connects when the socket appears and
  reconnects when the app is started again.
* Limits: 8 clients at once, a further connection is closed at once. A
  client whose line grows past 16 KiB is disconnected.

## Framing

One JSON object per line, UTF-8, ending in `\n`. Both sides ignore an unknown
`op` and unknown fields, so the interface can grow without breaking
clients. The server ignores a line that is not a JSON object, has no `op`, or
has a known `op` whose fields do not fit.

## Messages

| From | Message | Meaning |
| --- | --- | --- |
| client | `{"op":"hello","v":1,"client":"Example"}` | First line on every connection. The server ignores everything before it. |
| server | `{"op":"welcome","v":1,"app":"OpenDisplay","version":"1.38.0"}` | The answer to `hello`. |
| server | `{"op":"state","displays":[…]}` | The whole list. Sent after `welcome` and again whenever anything in it changes. |
| client | `{"op":"set","id":"…","level":0.4}` | Set one device's backlight. |

`set` gets no answer of its own. What it changes shows in the next `state`,
and when it changes nothing no line follows, so a client never waits for a
reply.

### hello

`v` is the version the client speaks, an integer. `client` is a name for
people: it shows in OpenDisplay's log. The server removes
control characters and cuts it to 64 characters. A second `hello` on the same
connection is ignored.

### welcome

`v` is the version the server speaks. A client that does not know that
version disconnects. `version` is the app's version, for logs.

### state

```json
{"op":"state","displays":[
  {"id":"6F1C…","name":"iPad mini","kind":"iPad","displayID":180,"mode":"extend","brightness":0.6200}
]}
```

| Field | Meaning |
| --- | --- |
| `id` | The receiver's install id, `hello.id` in PROTOCOL.md. The same over cable and WiFi and after a rename. A device is listed once its `hello` has named it. |
| `name` | The name OpenDisplay's menu shows. |
| `kind` | `hello.device`, such as `"iPad"` or `"iPhone"`; `"device"` when the receiver did not say. |
| `displayID` | The `CGDirectDisplayID` of the device's virtual display in extend mode. `null` in mirror mode and while the display is rebuilt (rotation, a new size, a recovery). It changes during a session: never keep it past the next `state`. |
| `mode` | `"extend"` or `"mirror"`. |
| `brightness` | The backlight level, 0 to 1 with four decimals: the level the device reported, or the one last set from the Mac. `null` when the receiver does not offer backlight control (PROTOCOL.md 6.9), as older receivers and the Mac receiver do not. |

Every `state` is complete. A client's picture is simply the last `state` it
received; there are no partial updates to put in order. A client that reads
slowly gets only the newest `state` once it catches up.

### set

Sets the backlight of the device with this `id`. A level outside 0 to 1 is
clamped. An unknown `id`, or a device whose `brightness` is `null`, is
ignored. A `set` acts like the slider in OpenDisplay's menu:

* the level is shown at once, and the next `state` carries it;
* it becomes the device's level at this desk, which OpenDisplay sends again
  each time the device connects;
* a run of `set` lines reaches the device at most 15 times a second, the
  last one always.

## Example

```text
→ {"op":"hello","v":1,"client":"Example"}
← {"op":"welcome","v":1,"app":"OpenDisplay","version":"1.38.0"}
← {"op":"state","displays":[{"id":"6F1C…","name":"iPad mini","kind":"iPad","displayID":180,"mode":"extend","brightness":0.6200}]}
→ {"op":"set","id":"6F1C…","level":0.4}
← {"op":"state","displays":[{"id":"6F1C…","name":"iPad mini","kind":"iPad","displayID":180,"mode":"extend","brightness":0.4000}]}
```

## Trying it

[`tools/control-client.swift`](tools/control-client.swift) is a small client:

```sh
swiftc tools/control-client.swift -o /tmp/control-client
/tmp/control-client state                 # print the devices once
/tmp/control-client watch                 # print every line until Ctrl-C
/tmp/control-client set 6F1C… 0.4         # set a backlight
```

Add `--dev` before the command for the Debug build. `nc -U` on the socket path
works too: type the lines by hand.

## Versions

This is version 1. A new `op` or a new field keeps version 1: clients ignore
what they do not know. Only a change that would break a version 1 client
raises the version, and the server then says so in `welcome`.
