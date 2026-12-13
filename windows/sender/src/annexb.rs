//! The PROTOCOL.md §5.1 rules a receiver relies on, checked on one encoded
//! frame, so `od-sender probe` can validate a GPU's encoder without a
//! receiver. Ported from the Annex B checks of martinhoess/opendisplay-win
//! `tools/mock_receiver.py`. No Windows API, so it unit-tests anywhere.

use opendisplay_proto::video::{NalType, START_CODE, nal_units};

/// One access unit from the encoder, ready for the wire (§5.1).
pub struct Encoded {
    pub annexb: Vec<u8>,
    pub idr: bool,
}

/// What breaks §5.1 in the access unit `au`; empty when it conforms.
pub fn problems(au: &[u8]) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !au.starts_with(&START_CODE) {
        out.push("does not start with a 4-byte start code");
    }
    let three_byte = (0..au.len().saturating_sub(2))
        .any(|i| au[i..i + 3] == [0, 0, 1] && (i == 0 || au[i - 1] != 0));
    if three_byte {
        out.push("has a 3-byte start code");
    }
    let types: Vec<NalType> = nal_units(au).filter_map(NalType::of).collect();
    if !types.iter().any(|t| t.is_vcl()) {
        out.push("carries no picture data");
    }
    let has = |ts: &[NalType], t: NalType| ts.contains(&t);
    match types.iter().position(|&t| t == NalType::IdrSlice) {
        Some(idr) => {
            let front = &types[..idr];
            if !(has(front, NalType::Sps) && has(front, NalType::Pps)) {
                out.push("is a keyframe without SPS and PPS in front");
            }
        }
        None => {
            if has(&types, NalType::Sps) || has(&types, NalType::Pps) {
                out.push(
                    "carries SPS or PPS on a non-keyframe (the Android receiver rebuilds its decoder)",
                );
            }
        }
    }
    out
}

/// NAL units as Intel Quick Sync emits them, from arifburhan's report and
/// fix (arifburhan/opendisplay-win b257eb3), shared with `encoder`'s tests.
#[cfg(test)]
pub(crate) mod fixtures {
    pub const SPS: &[u8] = &[0x27, 0x64, 0x00, 0x28, 0xac];
    pub const PPS: &[u8] = &[0x28, 0xee, 0x3c, 0xb0];
    pub const AUD: &[u8] = &[0x09, 0xf0];
    pub const SEI: &[u8] = &[0x06, 0x05, 0x01];
    pub const SLICE: &[u8] = &[0x21, 0x9a, 0x00, 0x00, 0x03, 0x01, 0x42];
    pub const IDR: &[u8] = &[0x25, 0x88, 0x84, 0x00, 0x03, 0x21];

    /// An access unit of `nals` with 4-byte start codes.
    pub fn au(nals: &[&[u8]]) -> Vec<u8> {
        nals.iter()
            .flat_map(|n| [&[0u8, 0, 0, 1][..], n].concat())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::problems;

    #[test]
    fn a_keyframe_with_its_parameter_sets_and_a_plain_p_frame_conform() {
        assert!(problems(&au(&[SPS, PPS, IDR])).is_empty());
        assert!(problems(&au(&[AUD, SPS, PPS, SEI, IDR])).is_empty());
        assert!(problems(&au(&[AUD, SEI, SLICE])).is_empty());
    }

    #[test]
    fn the_quick_sync_pps_on_p_frames_is_caught() {
        let got = problems(&au(&[AUD, PPS, SEI, SLICE]));
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("non-keyframe"));
    }

    #[test]
    fn a_keyframe_without_parameter_sets_is_caught() {
        assert_eq!(
            problems(&au(&[IDR])),
            ["is a keyframe without SPS and PPS in front"]
        );
        // Behind the slice is too late for a decoder.
        assert_eq!(problems(&au(&[IDR, SPS, PPS])).len(), 1);
    }

    #[test]
    fn framing_mistakes_are_caught() {
        // A 3-byte start code in front of the slice.
        let mut three = au(&[SPS, PPS]);
        three.extend_from_slice(&[0, 0, 1]);
        three.extend_from_slice(IDR);
        assert!(problems(&three).contains(&"has a 3-byte start code"));
        // A control message is never a video frame (§4).
        let json = br#"{"type":"ping"}"#;
        assert!(problems(json).contains(&"does not start with a 4-byte start code"));
        assert!(problems(&au(&[SPS, PPS])).contains(&"carries no picture data"));
    }
}
