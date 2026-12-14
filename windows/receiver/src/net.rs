//! Sockets, `hello` and input as the wire wants them (PROTOCOL.md §6.1) and Bonjour (§2.1).
//! The session itself is run by [`crate::owner`].

use opendisplay_proto::control::{
    ControlMessage, Hello, Panel, Pencil, PencilPhase, Touch, TouchPhase,
};
use opendisplay_proto::{SERVICE_TYPE, version};
use socket2::{Domain, Socket, Type};
use std::io;
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch on this machine's clock, as `t`, `mt`, `cap` and `snd` use it.
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}

/// The `hello` this receiver sends (§6.1): the panel in its current orientation and the
/// encode limit in that orientation too (§6.5, §6.7). `cursor_port` 0 means no UDP channel.
pub fn hello(
    id: &str,
    (width, height, scale): (u32, u32, f64),
    refresh_hz: u32,
    max_encode: (u32, u32),
    cursor_port: u16,
) -> Hello {
    let max = if height > width {
        (max_encode.1, max_encode.0)
    } else {
        max_encode
    };
    Hello {
        // Deprecated in favor of `panel`; still sent for older senders (physical pixels).
        pixels_wide: width,
        pixels_high: height,
        scale,
        panel: Some(Panel {
            pixels_wide: Some(width),
            pixels_high: Some(height),
            scale: Some(scale),
            ..Default::default()
        }),
        device: Some("Windows".into()),
        id: Some(id.into()),
        pv: Some(version::PV),
        display_max_frame_rate: Some(refresh_hz),
        max_encode_wide: Some(max.0),
        max_encode_high: Some(max.1),
        cursor_port: (cursor_port != 0).then_some(cursor_port.into()),
        ..Default::default()
    }
}

/// Input as this sender takes it: `t` in its clock (§8.1, None until the offset is known), and
/// the stylus as `touch` for senders below pv 3 (§6.1). None when such a sender has no use for
/// it (hover, proximity).
pub fn for_sender(
    msg: ControlMessage,
    accepts_pencil: bool,
    t: Option<f64>,
) -> Option<ControlMessage> {
    let mut msg = match msg {
        ControlMessage::Pencil(p) if !accepts_pencil => ControlMessage::Touch(Touch {
            phase: match p.phase {
                PencilPhase::Down => TouchPhase::Began,
                PencilPhase::Move => TouchPhase::Moved,
                PencilPhase::Up => TouchPhase::Ended,
                PencilPhase::Hover => return None,
            },
            x: p.x,
            y: p.y,
            t: None,
        }),
        ControlMessage::Proximity(_) if !accepts_pencil => return None,
        m => m,
    };
    if let ControlMessage::Touch(Touch { t: at, .. })
    | ControlMessage::Pencil(Pencil { t: at, .. }) = &mut msg
    {
        *at = t;
    }
    Some(msg)
}

/// Dual-stack listener, so senders reach us on whichever address Bonjour resolved.
pub fn listen(port: u16) -> io::Result<TcpListener> {
    let sock = Socket::new(Domain::IPV6, Type::STREAM, None)?;
    sock.set_only_v6(false)?;
    // Unlock listens again on the port whose last connection we closed, still in TIME_WAIT;
    // Linux refuses that bind without this. Only for a fixed port: macOS hands a port-0 bind
    // with it a port another program's loopback listener holds. Never on Windows, where it
    // lets another socket take over a port in use.
    #[cfg(unix)]
    if port != 0 {
        sock.set_reuse_address(true)?;
    }
    sock.bind(&SocketAddr::from(([0u16; 8], port)).into())?;
    sock.listen(8)?;
    Ok(sock.into())
}

/// Dual-stack UDP socket for the cursor side channel (§6.3).
pub fn bind_udp(port: u16) -> io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV6, Type::DGRAM, None)?;
    sock.set_only_v6(false)?;
    sock.bind(&SocketAddr::from(([0u16; 8], port)).into())?;
    Ok(sock.into())
}

/// The `_opensidecar._tcp` service with TXT `id` and `pv` (§2.1). Registered while the receiver
/// listens, withdrawn while it does not (locked, quitting).
pub struct Advert {
    daemon: mdns_sd::ServiceDaemon,
    info: mdns_sd::ServiceInfo,
}

impl Advert {
    /// Starts the mDNS daemon; nothing is advertised until [`Advert::set`].
    pub fn new(name: &str, id: &str, port: u16) -> Result<Self, mdns_sd::Error> {
        let daemon = mdns_sd::ServiceDaemon::new()?;
        // A sender resolving our ::1 would dial its own loopback.
        daemon.disable_interface(vec![
            mdns_sd::IfKind::LoopbackV4,
            mdns_sd::IfKind::LoopbackV6,
        ])?;
        let host = format!(
            "{}.local.",
            std::env::var("COMPUTERNAME")
                .unwrap_or_else(|_| "od-receiver".into())
                .to_lowercase()
        );
        let pv = version::PV.to_string();
        let info = mdns_sd::ServiceInfo::new(
            &format!("{SERVICE_TYPE}.local."),
            name,
            &host,
            "",
            port,
            &[("id", id), ("pv", pv.as_str())][..],
        )?
        .enable_addr_auto();
        Ok(Self { daemon, info })
    }

    /// Registers (true) or withdraws (false) the service; failures are logged.
    pub fn set(&self, on: bool) {
        let r = if on {
            self.daemon.register(self.info.clone())
        } else {
            self.daemon.unregister(self.info.get_fullname()).map(drop)
        };
        match r {
            Ok(()) => log::info!("Bonjour {}", if on { "advertised" } else { "withdrawn" }),
            Err(e) => log::warn!("Bonjour {}: {e}", if on { "advertise" } else { "withdraw" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn hello_wire_shape() {
        let h = hello("abc", (2560, 1440, 1.5), 144, (4096, 2304), 9001);
        let payload = ControlMessage::Hello(h.clone()).to_payload().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&payload).unwrap(),
            json!({"type":"hello","pixelsWide":2560,"pixelsHigh":1440,"scale":1.5,
                   "panel":{"pixelsWide":2560,"pixelsHigh":1440,"scale":1.5},
                   "device":"Windows","id":"abc","pv":3,"displayMaxFrameRate":144,
                   "maxEncodeWide":4096,"maxEncodeHigh":2304,"cursorPort":9001})
        );
        // What a sender's parser makes of it (§6.7).
        let ControlMessage::Hello(parsed) = ControlMessage::parse(&payload).unwrap() else {
            panic!("not a hello");
        };
        assert_eq!(parsed, h);
        assert!(parsed.panel_facts().is_some());
    }

    #[test]
    fn hello_in_portrait_without_cursor_port() {
        let h = hello("abc", (1440, 2560, 1.0), 60, (4096, 2304), 0);
        assert_eq!(
            (h.max_encode_wide, h.max_encode_high),
            (Some(2304), Some(4096))
        );
        assert_eq!(h.cursor_port, None);
    }
}
