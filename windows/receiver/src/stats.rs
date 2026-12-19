//! The receiver's `stats` message (PROTOCOL.md §6.1): free-form telemetry, about every 5 s.

use opendisplay_proto::ControlMessage;
use serde::Serialize;

/// Times in ms.
#[derive(Debug, Serialize, Default, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub transport: &'static str,
    pub fps: f64,
    pub mbps: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dec50: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ph50: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ph95: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub e2e50: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub e2e95: Option<f64>,
    pub offset_known: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtt: Option<f64>,
    /// Decoded frames never shown because a newer one replaced them first.
    pub stalls: u64,
    pub kf: u64,
    pub drops: u64,
}

impl Stats {
    pub fn message(&self) -> ControlMessage {
        ControlMessage::Stats(serde_json::to_value(self).expect("stats serialize"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn wire_shape() {
        let m = Stats {
            transport: "wifi",
            fps: 60.0,
            dec50: Some(0.2),
            stalls: 1,
            ..Default::default()
        }
        .message();
        let v: Value = serde_json::from_slice(&m.to_payload().unwrap()).unwrap();
        assert_eq!(
            v,
            json!({"type":"stats","transport":"wifi","fps":60.0,"mbps":0.0,"dec50":0.2,"offsetKnown":false,"stalls":1,"kf":0,"drops":0})
        );
    }
}
